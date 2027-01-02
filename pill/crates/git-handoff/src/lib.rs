//! Git branch handoffs between places, through the system's `git`.
//!
//! A thread's committed branch is handed to another thread wherever it
//! runs (a cloud sandbox, a Mac, a Linux node) through the hub, never
//! through `origin`:
//!
//! - **Export** ([`Git::export`], on the publisher's node): the branch's
//!   delta since its base, `<base_commit>..refs/heads/<branch>`, as a Git
//!   bundle, with its SHA-256 and what it holds.
//! - **Checkpoint list** ([`Git::list_checkpoint_candidates`], on a cloud
//!   sandbox's node): every local branch and detached worktree HEAD with
//!   commits origin lacks, each exported as above for the hub to keep.
//! - **Base check** ([`Git::check_prerequisites`], on the receiver's node):
//!   whether the receiver holds the bundle's base commit and each other
//!   commit its header needs (a merge's older parent), and its shallow
//!   boundary.
//! - **Bridge** ([`Git::build_bridge_for`], on the hub): for a receiver
//!   (a `--depth=1` sandbox) whose history lacks the base or another commit
//!   the bundle needs, a pack of the history up to each of them (several,
//!   when it is past what one carries: [`BridgeLimits`]), cut from the
//!   hub's own cache of `origin`, and how the receiver's shallow boundary moves, so both
//!   `git diff <base>..<commit>` and `git merge-base` work there.
//! - **Apply** ([`Git::apply`], on the receiver's node): the bundle and any
//!   bridge checked against their digests, the bridge installed, the bundle
//!   verified and fetched onto a handoff ref, its commit checked.
//! - **Push** ([`Git::push_fast_forward`], on the hub): a handoff pushed to
//!   `origin` as a fast-forward alone, never forced, with the key on the
//!   hub only ([`Remote`], [`Auth`]); for a repository whose project set
//!   `no_ai_attribution` ([`PushOptions`]), only when none of its own
//!   commits carries AI attribution ([`Git::no_ai_attribution`]).
//! - **Replace or delete a branch** ([`Git::push_with_lease`],
//!   [`Git::delete_branch`], [`Git::delete_branches`], on the hub): any
//!   branch but a protected one ([`wip::is_protected_branch`]: `main`, a
//!   release, origin's own default branch, read from origin first and
//!   refused when it cannot be), only while origin's branch is still at the
//!   commit leased (`--force-with-lease=<ref>:<sha>`, checked by origin
//!   itself), never a bare `--force` or a `+` refspec.
//! - **Stacked handoffs** ([`Git::join_bundles`],
//!   [`Git::import_bundle_chain`], on the hub): one built on others never
//!   pushed is bridged from the cache with those joined to it in a private
//!   repository ([`Joined`]), the cache itself never written; and pushed
//!   with them, each held to what a handoff on its own is.
//! - **Read and fetch origin** ([`Git::ls_remote`],
//!   [`Git::fetch_origin_ref`], [`Git::bundle_commit`], on the hub): its
//!   default branch, branches and tags; a branch or tag taken into the
//!   hub's cache and bundled for a receiver, bridged as a handoff is.
//! - **Tags** ([`Git::push_tag`], [`Git::delete_tag`], on the hub): a new
//!   tag alone, never one origin has; a deletion leased to what it is at.
//!
//! Every name handed to Git is checked first
//! ([`pill_proto::wire::check_git_ref_name`],
//! [`pill_proto::wire::check_commit_sha`]): never an option, a range or a
//! reflog. Every command runs with no terminal to ask on, within a time,
//! and its key (when it has one) only ever in a file of the hub's user's
//! that Git reads through a one-shot askpass for its own forge alone.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pill_proto::wire::{check_commit_sha, check_git_ref_name, check_handoff_target_ref, check_sha256_hex, git_url_without_credentials, GitCheckpointBranch, GitExportInfo, GIT_CHECKPOINT_BRANCHES_MOST, GIT_CHECKPOINT_OMITTED_MOST, GIT_HANDOFF_BRIDGE_MOST, GIT_HANDOFF_BRIDGE_PACKS_MOST, GIT_HANDOFF_BRIDGE_SINGLE_MOST, GIT_HANDOFF_BRIDGE_TOTAL_MOST, GIT_HANDOFF_FILES_MOST, GIT_HANDOFF_LEGACY_BUNDLE_MOST, GIT_HANDOFF_PREREQUISITES_MOST, GIT_HANDOFF_REF_PREFIX, GIT_HANDOFF_SHALLOW_ROOTS_MOST, GIT_HANDOFF_SUBJECTS_MOST};
use sha2::{Digest, Sha256};

mod walls;
pub mod wip;

pub use wip::{is_protected_branch, is_protected_tag};

/// Git's all-zero commit id: no commit. The hub's push ledger keeps it as
/// a deleted branch's new commit.
pub const ZERO_OID: &str = "0000000000000000000000000000000000000000";

/// How long one git command may take by default.
pub const GIT_WAIT: Duration = Duration::from_secs(120);
/// How long a read of origin (or a fast-forward to it) that failed for a
/// while (a 5xx, 408 or 429, a connection cut) is waited on before each
/// try again ([`is_transient_remote_error`]), at most.
pub const RETRY_DELAYS: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4)];
/// The most time a read of origin spends on its tries again, all told: a
/// wait that would end past it is never begun.
pub const RETRY_BUDGET: Duration = Duration::from_secs(60);
/// Below how many bytes a second curl counts a listing of origin's refs as
/// stalled ([`LS_REMOTE_STALL_SECS`]).
const LOW_SPEED_BYTES: u32 = 1000;
/// How long a listing of origin's refs may stall before curl gives its
/// connection up, for a try again on a new one: one small answer. Never
/// said of a fetch or a push: run `--quiet`, origin may say nothing for
/// minutes as it packs or runs its hooks, and a push cut off then may have
/// landed all the same. Those are bounded by their run's wait alone.
const LS_REMOTE_STALL_SECS: u32 = 15;
/// What a push cut off is told ([`push_failed`], [`may_have_landed`]).
const PUSH_MAY_HAVE_LANDED: &str = " (it may still have landed: check origin with git_remote_refs before pushing again)";
/// What a deletion cut off is told ([`deletion_failed`],
/// [`may_have_landed`]).
const DELETION_MAY_HAVE_LANDED: &str = " (it may still have landed: check origin with git_remote_refs before deleting again)";
/// Git's own words for a ref sent whose outcome origin never said, its
/// connection cut first.
const NEVER_REPORTED: &str = "(remote failed to report status)";
/// How often a wait before a try again looks for a cancel.
const CANCEL_POLL: Duration = Duration::from_millis(25);
/// The least that must be left of a whole wait ([`Git::with_total_wait`])
/// for a try again to be begun: with less it could only run out too.
const RETRY_LEAST: Duration = Duration::from_secs(1);
/// The most a clean-up of the hub's cache may take ([`Git::clean_up`]): its
/// caller holds the cache meanwhile. Longer than whoever asks for a fetch
/// waits for it, so none is done as part of one.
const CLEAN_UP_WAIT: Duration = Duration::from_secs(300);
/// How long after one that did not do its work the next is begun: what git
/// leaves between its own (`gc.logExpiry`).
const CLEAN_UP_AGAIN: Duration = Duration::from_secs(24 * 60 * 60);
/// How long a command ended gently ([`Git::ends_gently`]) has to take its
/// locks and half-made files away.
const END_GRACE: Duration = Duration::from_secs(5);
/// How long a look at what was done may take however little of the time for it
/// all is left, or none ([`Git::last_look`]).
const LAST_LOOK: Duration = Duration::from_secs(5);
/// The most that is done past a [`Git::with_deadline`]: the command under way
/// ended (asked first, then made to, each with its grace), and one last look at
/// what it left. Where none had to be ended, at most two such looks.
pub const PAST_DEADLINE_MOST: Duration = Duration::from_secs(2 * END_GRACE.as_secs() + LAST_LOOK.as_secs());
const _: () = assert!(2 * LAST_LOOK.as_secs() <= PAST_DEADLINE_MOST.as_secs(), "a checkout that ended in time is looked at twice");
/// The least of the time for it all that a checkout is begun with in a working
/// tree that was there before ([`Git::with_undo`]): one cut short leaves it
/// half changed.
const CHECKOUT_LEAST: Duration = Duration::from_secs(30);
/// What a run ended for its time says of itself ([`timed_out`]).
const TOOK_LONGER: &str = " took longer than ";
/// How many commits a shallow checkout's bridge may carry at most.
pub const BRIDGE_COMMITS_MOST: usize = 1000;
/// How many commits an unshallowing bridge ([`Git::build_unshallow_bridge`])
/// may carry at most, and the hub's to a full checkout: a checkout's whole
/// history, its pack still held to the bridge's bytes and git's wait.
pub const UNSHALLOW_COMMITS_MOST: usize = 50_000;
/// How many commits a full checkout reports it shares with origin.
pub const KNOWN_COMMITS_MOST: usize = pill_proto::wire::GIT_HANDOFF_KNOWN_COMMITS_MOST;
/// Why a full checkout that shares no commit with the hub's cache is not
/// bridged: it is never made shallow instead.
pub const FULL_UNKNOWN: &str = "this full checkout shares no fetched origin commit with the hub; fetch on a machine with origin credentials (git fetch origin) or start from a fresh checkout";
/// The most a command's output is read into memory.
const OUTPUT_MOST: usize = 256 << 20;
/// The most of a command's error output kept.
const ERR_MOST: usize = 64 << 10;
/// The most `.git/shallow` lines a base check looks at for the
/// [`GIT_HANDOFF_SHALLOW_ROOTS_MOST`] it reports.
const SHALLOW_LINES_MOST: usize = GIT_HANDOFF_SHALLOW_ROOTS_MOST * 4;
/// The most of a bundle's header read before its pack.
const BUNDLE_HEADER_MOST: u64 = 1 << 20;

/// What a pack of no object takes: its header and its trailing digest.
const EMPTY_PACK_BYTES: u64 = 32;

/// Set on every `git bundle create`. Its `pack-objects --thin`, given a
/// reachability bitmap (`repack -b`, a bare repository's `gc`, or a
/// multi-pack-index one), takes everything reachable from a prerequisite,
/// all its ancestors too, as held by the receiver. A shallow or new
/// receiver bridged with the prerequisite alone holds none of those
/// ancestors, so the bundle would carry deltas against objects it lacks
/// (`pack has N unresolved deltas`) and omit what the bundled commits
/// restore from below the prerequisite (`bad tree object`). Without the
/// bitmap the walk takes only the prerequisites' own trees as held.
///
/// Set on a thin bridge too ([`Git::pack_one`]): given a bitmap, git copies
/// what it sends as it lies in the pack, a file's newest version whole, and
/// never looks for a delta against the older one its receiver has.
const BUNDLE_NO_BITMAPS: &str = "pack.useBitmaps=false";

/// In a bundle that may be large, git compares each file with one other for
/// a delta, not its usual ten: for large binaries that share nothing, that
/// search is most of the time a bundle takes (up to 269 s for 18 of 26 MiB,
/// against 25 s) and makes it no smaller. One is enough for a file changed a
/// little, most often next to its older self, to go as a delta still.
const BUNDLE_ONE_NEIGHBOUR: &str = "pack.window=1";
/// The same, said to `git pack-objects` itself.
const PACK_ONE_NEIGHBOUR: &str = "--window=1";

/// What `git bundle create` is set to for a bundle of at most `max_bytes`.
/// One kept to what an older hub or a checkpoint takes has git's usual ten:
/// it is short of room, not of time.
fn bundle_settings(max_bytes: u64) -> &'static [&'static str] {
    if max_bytes > GIT_HANDOFF_LEGACY_BUNDLE_MOST {
        &["-c", BUNDLE_NO_BITMAPS, "-c", BUNDLE_ONE_NEIGHBOUR]
    } else {
        &["-c", BUNDLE_NO_BITMAPS]
    }
}

/// Whether git is to compare each file with one other alone
/// ([`BUNDLE_ONE_NEIGHBOUR`]) where it packs what takes `disk` bytes in the
/// hub's cache for a receiver that takes `most`: a lot of it, and what fits
/// as it lies there. Past that, or where git cannot say, its usual ten, for
/// the room they may save.
fn one_neighbour(disk: Option<u64>, most: u64) -> bool {
    disk.is_some_and(|disk| disk > GIT_HANDOFF_LEGACY_BUNDLE_MOST && disk <= most)
}

/// Set where git reads a thread's objects from a repository of ours, whose
/// config is not [`pill_git_confine`]'s: a `multi-pack-index` among them may
/// name another repository's pack, and git would open it.
const NO_MULTI_PACK_INDEX: &str = "core.multiPackIndex=false";

/// Answers Git's questions on the hub, for the forge `$PILL_GIT_ORIGIN`
/// alone: its user, and the key read from its file. Any other question,
/// or one for another address, gets nothing. (As the seeding's own,
/// `pill-hub::sandbox_git`.)
pub const ASKPASS: &str = r#"#!/bin/sh
case "$1" in
  *"://$PILL_GIT_ORIGIN'"*|*"@$PILL_GIT_ORIGIN'"*) ;;
  *) exit 1 ;;
esac
case "$1" in
  [Uu]sername*) printf '%s\n' "$PILL_GIT_USER" ;;
  [Pp]assword*) cat "$PILL_GIT_KEY" ;;
  *) exit 1 ;;
esac
"#;

/// The system's `git`, run within a time.
#[derive(Clone, Debug)]
pub struct Git {
    bin: PathBuf,
    wait: Duration,
    /// When all it runs must be done by, every command together
    /// ([`Git::with_deadline`]); none: each has `wait` to itself.
    deadline: Option<Instant>,
    /// The waits before each try again of a read of origin (or a
    /// fast-forward) that failed for a while ([`RETRY_DELAYS`]).
    retry_delays: Vec<Duration>,
    /// The most all of them take ([`RETRY_BUDGET`]).
    retry_budget: Duration,
    /// The most one command against origin takes with every try again
    /// ([`Git::with_total_wait`]); none: only each run is bounded.
    total_wait: Option<Duration>,
    /// Set by whoever no longer waits for it ([`Git::with_cancel`]).
    cancel: Option<Arc<AtomicBool>>,
    /// A repository of the hub's own making that borrows its cache's
    /// objects ([`Joined`]): run in as the cache is, by no config but its
    /// own ([`OWN_SETTINGS`]). [`pill_git_confine`] refuses one that borrows
    /// objects, as someone else's may not; every other folder is still held
    /// by it.
    own: Option<PathBuf>,
    /// The folder it is kept to ([`Git::within`]).
    within: Option<PathBuf>,
    /// It only reads there, and nothing else ([`Git::reading_within`]).
    reading: bool,
    /// A folder of ours it may write as well as those ([`Git::writing`]).
    writing: Option<PathBuf>,
    /// Files of ours it may read as well ([`Git::reading_file`]).
    read_files: Vec<PathBuf>,
    /// The objects a repository of ours borrows for one bundle, held open
    /// ([`Git::bundle_detached`]): all it reads beside `writing`.
    borrows: Option<Arc<pill_git_confine::Folder>>,
    /// Out of time or cancelled, it is asked to end before it is made to
    /// ([`END_GRACE`]): git then removes its locks. A `packed-refs.lock` left
    /// in the hub's cache would fail every clean-up and ref deletion after.
    #[cfg_attr(not(unix), allow(dead_code))]
    ends_gently: bool,
    /// Asked before a bridge is split ([`Git::with_split_room`]).
    split_room: Option<SplitRoom>,
    /// What fails is taken away whole by whoever runs it ([`Git::with_undo`]).
    undone: bool,
}

/// Given the bytes a bridge split into several packs may take on disk: room
/// for them, held until the packs are written (what it gives back is dropped
/// then), or why there is none.
#[derive(Clone)]
struct SplitRoom(Arc<AskRoom>);

/// What [`Git::with_split_room`] is given.
pub type AskRoom = dyn Fn(u64) -> Result<Box<dyn std::any::Any>, String> + Send + Sync;

impl std::fmt::Debug for SplitRoom {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SplitRoom")
    }
}

/// Set on every run in a [`Joined`] repository: nothing of anyone's run,
/// nothing kept up in a folder about to go, nothing reached but what a run
/// itself allows, and its cache's packs read by their own indexes, with no
/// bitmap ([`BUNDLE_NO_BITMAPS`]).
const OWN_SETTINGS: [&str; 12] = [
    NO_HOOKS,
    NO_MULTI_PACK_INDEX,
    BUNDLE_NO_BITMAPS,
    "gc.auto=0",
    "maintenance.auto=false",
    "protocol.allow=never",
    "credential.helper=",
    "core.fsmonitor=false",
    "core.pager=cat",
    "submodule.recurse=false",
    "fetch.recurseSubmodules=false",
    "log.showSignature=false",
];

/// No upkeep begun by a command that is not asked for it: git leaves it
/// running behind (2.54 after nearly any fetch, however small the
/// repository), packing loose objects and removing their folders under
/// whatever reads them next.
const NO_AUTO_UPKEEP: [&str; 2] = ["gc.auto=0", "maintenance.auto=false"];

/// A fetch into the hub's cache keeps the pack origin sent. Git takes one of
/// under 100 objects apart, however large they are, and a bridge cut from
/// loose files has each read, compressed and compared anew: 12 s for 140 MiB
/// of video, against 1 s copied out of a pack.
const KEEP_FETCHED_PACK: &str = "fetch.unpackLimit=1";

/// `gc --auto` done by the time it returns, never left running behind. (All
/// `gc` itself goes by: `maintenance.autoDetach` is for `git maintenance`.)
/// And files of 16 MiB and more joined into one pack as they are, never
/// compared for a delta (one they came with is kept): with each fetch a pack
/// ([`KEEP_FETCHED_PACK`]) it has those of many to join (17 s for seven packs
/// of 28 MiB, against 1 s).
const UPKEEP_WAITED_FOR: [&str; 2] = ["gc.autoDetach=false", "core.bigFileThreshold=16m"];

/// Where git says, in a repository, why its last upkeep in the background
/// did not do its work. One that does it removes the file.
const UPKEEP_LOG: &str = "gc.log";

/// Where the hub's cache keeps a commit a branch of origin's was at and none
/// has any more, as `<prefix><unix seconds>-<commit>`: the cache holding it
/// is how it is known for dropped ([`Git::none_dropped`]). Never read as
/// origin's.
const DROPPED_PREFIX: &str = "refs/pill/dropped/";

/// Where it keeps origin's branches, as last synced ([`Git::sync_cache`]).
const ORIGIN_PREFIX: &str = "refs/remotes/origin/";

/// Where it keeps what `git_fetch` fetched of origin's branches and tags by
/// name ([`Git::fetch_origin_ref`]).
const HEAD_COPIES_PREFIX: &str = "refs/pill/origin/heads/";
const TAG_COPIES_PREFIX: &str = "refs/pill/origin/tags/";

/// The file in the hub's cache that lists, one to a line, the commits a fetch
/// under way may take the last ref off: written ahead of it, and gone once
/// each that was dropped is pinned. One left behind (the hub stopped, or a
/// pin could not be made) is the next sync's to judge, and none is cleaned
/// up until then ([`Git::clean_up`]).
const UNPINNED: &str = "pill-unpinned";

/// How `cat-file` is asked, one to a line, what each object is.
const OBJECTS_ASKED: &str = "--batch-check=%(objectname) %(objecttype)";

/// How long a sync waits for origin to list its tags, asked only when the
/// cache holds a copy of one.
const TAG_COPIES_WAIT: Duration = Duration::from_secs(30);

/// Where a commit fetched by its id is held for the call that fetches it
/// ([`Git::fetch_origin_commit`]), under a name of that call's own.
const FETCH_PREFIX: &str = "refs/pill/fetch/";

/// How long it is kept there from when it was seen dropped: longer than a
/// handoff published before then is. After, git cleans it up as it does
/// anything no ref has, so what was purged from origin is not kept for good.
/// (Git's own `gc.pruneExpire` cannot say this: it counts from when the pack
/// a commit came in was written.)
pub const DROPPED_PIN_TTL: Duration = Duration::from_secs(16 * 24 * 60 * 60);

/// What the folder of a [`Joined`] repository is named by, beside the cache
/// it borrows from: one left behind is swept by this.
pub const JOINED_PREFIX: &str = ".pill-joined-";

impl Default for Git {
    fn default() -> Git {
        Git::new("git")
    }
}

/// Whether `lower` (in lowercase, with no address in it) holds GitHub's own
/// word that it is asked too often for now. It answers that with a 403, as
/// it does a refusal: only that code is then no refusal, and any other word
/// of one (a 401, bad credentials, `forbidden`) still is.
pub fn is_rate_limit_error(lower: &str) -> bool {
    ["api rate limit exceeded", "secondary rate limit"].iter().any(|limit| lower.contains(limit))
}

/// Whether what origin (or the way to it) said of a failed read or push
/// is a failure for a while, worth trying again: an HTTP 5xx, 408 or 429, a
/// 403 origin says is its rate limit ([`is_rate_limit_error`]), or the
/// connection cut, timed out or refused (TLS and DNS too). Never a
/// refusal that would say the same again: any other 4xx, a sign-in that
/// failed, a repository, ref or commit not found, a commit origin gives by
/// no id, or a push refused as not a fast-forward or by a hook.
pub fn is_transient_remote_error(said: &str) -> bool {
    const REFUSED: [&str; 19] = [
        "non-fast-forward",
        "not a fast-forward",
        "rejected",
        "fetch first",
        "stale info",
        "hook declined",
        "authentication failed",
        "invalid username or token",
        "invalid username or password",
        "could not read username",
        "could not read password",
        "repository not found",
        "permission denied",
        "denied to",
        "couldn't find remote ref",
        "could not find remote ref",
        "not our ref",
        "server does not allow request for unadvertised object",
        "access denied",
    ];
    const CUT: [&str; 21] = [
        "rpc failed",
        "the remote end hung up unexpectedly",
        "connection reset by peer",
        "connection timed out",
        "operation timed out",
        "failed to connect",
        "couldn't connect to server",
        "could not resolve host",
        "ssl_error_syscall",
        "gnutls recv error",
        "empty reply from server",
        "recv failure",
        "transfer closed with outstanding read data",
        "early eof",
        "connection refused",
        "operation too slow",
        "curl 28 ",
        "http/2 stream",
        "ssl connection timeout",
        "tls connect error",
        "server aborted the ssl handshake",
    ];
    let text = said.to_ascii_lowercase();
    if REFUSED.iter().any(|word| text.contains(word)) {
        return false;
    }
    // Read with no address in it: a repository named for a limit is none.
    let words: Vec<&str> = text.split_whitespace().filter(|word| !word.contains("://")).collect();
    let rate_limited = is_rate_limit_error(&words.join(" "));
    let codes = http_codes(&text);
    if codes.iter().any(|code| (400..500).contains(code) && !matches!(code, 408 | 429) && !(rate_limited && *code == 403)) {
        return false;
    }
    rate_limited || codes.iter().any(|code| (500..600).contains(code) || matches!(code, 408 | 429)) || CUT.iter().any(|word| text.contains(word))
}

/// Whether a run failed for its own time alone ([`Git::run`]): never for a
/// cancel, nor for anything git said.
fn timed_out(why: &str) -> bool {
    why.starts_with("git ") && why.contains(TOOK_LONGER)
}

/// A time as a person reads it: whole seconds as such, else to a tenth.
fn seconds(wait: Duration) -> String {
    format!("{} s", (wait.as_secs_f64() * 10.0).round() / 10.0)
}

/// The HTTP statuses `text` (lowercased) names as git and curl say them:
/// `returned error: <code>`, `http <code>`, `http/<v> <code>`.
fn http_codes(text: &str) -> Vec<u16> {
    let mut codes = Vec::new();
    for marker in ["returned error: ", "http ", "http/1.1 ", "http/2 "] {
        let mut from = 0;
        while let Some(at) = text[from..].find(marker) {
            let start = from + at + marker.len();
            let digits: String = text[start..].chars().take_while(char::is_ascii_digit).collect();
            if digits.len() == 3 {
                if let Ok(code) = digits.parse::<u16>() {
                    codes.push(code);
                }
            }
            from = start;
        }
    }
    codes
}

/// What a push's run said: its error output and its porcelain lines.
fn push_said(ran: &Ran) -> String {
    format!("{} {}", said(&ran.stderr), said(&String::from_utf8_lossy(&ran.stdout)))
}

/// Whether a push or deletion was cut off (its connection dropped, a 5xx):
/// it may have landed before origin could say so.
fn cut_off(ran: &Ran) -> bool {
    let all = format!("{} {}", ran.stderr, String::from_utf8_lossy(&ran.stdout));
    all.contains(NEVER_REPORTED) || is_transient_remote_error(&all)
}

/// Why a push failed that origin did not refuse. One [`cut_off`] may have
/// landed: said, so it is looked for before it is sent again.
fn push_failed(ran: &Ran) -> String {
    format!("the push failed: {}{}", push_said(ran).trim(), if cut_off(ran) { PUSH_MAY_HAVE_LANDED } else { "" })
}

/// [`push_failed`], of a deletion.
fn deletion_failed(ran: &Ran) -> String {
    format!("the deletion failed: {}{}", push_said(ran).trim(), if cut_off(ran) { DELETION_MAY_HAVE_LANDED } else { "" })
}

/// Why a push or deletion did not run to its end, with `hint` when it ran
/// out of its own time ([`timed_out`]): it may have landed all the same.
fn may_have_landed(why: String, hint: &str) -> String {
    if timed_out(&why) {
        why + hint
    } else {
        why
    }
}

/// What git said of each ref a push or deletion named, by its full name on
/// origin: its porcelain line's flag and summary
/// (`<flag>\t<from>:<to>\t<summary>`, one line per ref).
fn ref_answers(ran: &Ran) -> HashMap<String, (char, String)> {
    ran.text()
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let flag = parts.next()?.chars().next()?;
            let to = parts.next()?.rsplit(':').next()?.to_owned();
            Some((to, (flag, parts.next().unwrap_or_default().trim().to_owned())))
        })
        .collect()
}

/// Why a push or deletion of one ref did not go through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NotTaken {
    /// The ref is not where it was read ([`ref_moved`]).
    Moved,
    /// Origin's own refusal: a ruleset, a protected branch, a hook, a name
    /// that clashes with another ref's.
    Refused,
    /// Nothing was said of the ref: the push itself failed.
    Failed,
}

/// Why `remote_ref` (its full name) was not taken, read from its own
/// summary, never from its name or from what a hook printed.
fn not_taken(ran: &Ran, remote_ref: &str) -> NotTaken {
    match ref_answers(ran).get(remote_ref) {
        Some((_, summary)) if ref_moved(summary, &ran.stderr, remote_ref) => NotTaken::Moved,
        Some((_, summary)) if summary.starts_with("[rejected]") || summary.starts_with("[remote rejected]") => NotTaken::Refused,
        _ => NotTaken::Failed,
    }
}

/// Whether a ref's `summary` says it moved: git here held it back
/// (`[rejected]`) as its lease no longer held or as no fast-forward of what
/// origin has now, or origin lost a race for it at its own lock. The same
/// words after `[remote rejected]` are a rule of origin's: nothing moved.
fn ref_moved(summary: &str, stderr: &str, remote_ref: &str) -> bool {
    if let Some(why) = summary.strip_prefix("[rejected]") {
        return ["(stale info)", "(non-fast-forward)", "(fetch first)"].contains(&why.trim());
    }
    match summary {
        // Git 2.51 and on, which says no more of it up to 2.53.
        "[remote rejected] (incorrect old value provided)" => true,
        // Why is on a `remote:` line: git up to 2.50 says the first of any
        // failure at the lock, and 2.52 and on the second of a lock left
        // behind too. Without that line (2.51 to 2.53) it stays a refusal.
        "[remote rejected] (failed to update ref)" | "[remote rejected] (reference already exists)" => stderr.lines().any(|line| lost_at_the_lock(line, remote_ref)),
        // Other servers say why in the summary.
        _ => summary.starts_with("[remote rejected]") && lost_at_the_lock(summary, remote_ref),
    }
}

/// Whether `line` says origin found `remote_ref` elsewhere, or made, as it
/// went to lock it. `cannot lock ref` alone does not: a name that clashes
/// (`other` with `other/sub`) and a lock left behind say it too.
fn lost_at_the_lock(line: &str, remote_ref: &str) -> bool {
    let Some((_, why)) = line.split_once(&format!("cannot lock ref '{remote_ref}': ")) else { return false };
    why.starts_with("reference already exists") || why.starts_with("is at ") && why.contains(" but expected ")
}

/// Whether an error line of origin's is about `remote_ref`: the first ref it
/// names, and by its whole name. A clash names the other ref after its own.
fn is_about(line: &str, remote_ref: &str) -> bool {
    let Some((before, named)) = line.find("refs/").map(|at| line.split_at(at)) else { return false };
    let Some(rest) = named.strip_prefix(remote_ref) else { return false };
    // Quoted, or bare with a full stop after it, which no ref ends in.
    let rest = if before.ends_with('\'') { rest.strip_prefix('\'') } else { Some(rest.strip_prefix('.').unwrap_or(rest)) };
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with([':', ' ']))
}

/// Origin's own error line about `remote_ref`, of all it said of a push of
/// many refs, short: never another ref's, nor a line that names none. After
/// one of GitHub's (`GH013: ...`), what it says of it too: its address, then
/// its reasons, listed (`- ...`) or on error lines of their own that name no
/// ref. The reasons are cut apart from the rest, which names the branch
/// twice: a long name never takes their place.
fn ref_reason(stderr: &str, remote_ref: &str) -> Option<String> {
    const GITHUBS: &str = "remote: error: GH";
    let mut lines = stderr.lines().map(str::trim_end).skip_while(|line| !(line.starts_with("remote: error:") && is_about(line, remote_ref)));
    let mut head = vec![lines.next()?];
    let mut reasons = Vec::new();
    if head[0].starts_with(GITHUBS) {
        for line in lines.filter(|line| *line != "remote:") {
            if line.starts_with("remote: Review ") && line.contains("://") {
                head.push(line);
            } else if line.starts_with("remote: - ") || line.starts_with("remote: error:") && !line.starts_with(GITHUBS) && !line.contains("refs/") {
                reasons.push(line);
            } else {
                break;
            }
        }
    }
    let short = |words: Vec<&str>| words.join(" / ").chars().take(400).collect::<String>();
    let head = short(head);
    Some(if reasons.is_empty() { head } else { format!("{head} / {}", short(reasons)) })
}

/// What a command's standard input is.
enum Input<'a> {
    Null,
    Bytes(Vec<u8>),
    File(&'a Path),
    /// A file from a byte on, streamed: never read into memory.
    FileAt(&'a Path, u64),
}

/// What a command's standard output goes to.
enum Output<'a> {
    Capture,
    /// A file never written past so many bytes: past them the command is
    /// ended at once, the file left short of them, and its run said to
    /// have overflowed ([`Ran::overflowed`]).
    FileMost(&'a Path, u64),
}

/// A file for a command's output: made new or emptied, its owner's alone.
fn create_private(path: &Path) -> Result<std::fs::File, String> {
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(0o600);
    }
    open.open(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// How a command ended.
struct Ran {
    ok: bool,
    /// What it ended with; none where it was made to end.
    code: Option<i32>,
    stdout: Vec<u8>,
    /// Its words: those that may be passed on, where it failed in a folder it
    /// is kept to.
    stderr: String,
    /// Those that may be, where it did not and they are not all of them
    /// ([`pill_git_confine::Held::told`]).
    told: Option<String>,
    /// Its output went past an [`Output::FileMost`] cap, and it was ended.
    overflowed: bool,
    /// A repository was found for it to run in
    /// ([`pill_git_confine::Held::in_repository`]); never told of an isolated run.
    in_repository: bool,
}

impl Ran {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    fn line(&self) -> String {
        self.text().trim().to_owned()
    }
}

/// Where a remote is reached from the hub, and the key for it.
#[derive(Clone)]
pub struct Remote {
    /// A plain `https://` address with no user or key in it.
    pub url: String,
    pub auth: Option<Auth>,
    /// Tests alone: a `file://` or local path remote is taken.
    pub allow_local: bool,
}

impl std::fmt::Debug for Remote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Remote").field("url", &self.url).field("auth", &self.auth.as_ref().map(|auth| auth.user.as_str())).field("allow_local", &self.allow_local).finish()
    }
}

/// A forge's user and key: used on the hub alone, never kept or logged.
#[derive(Clone)]
pub struct Auth {
    pub user: String,
    pub token: String,
}

/// A repository found from a folder.
#[derive(Clone, Debug)]
pub struct RepoInfo {
    pub root: PathBuf,
    pub git_dir: PathBuf,
    pub is_shallow: bool,
}

/// What a bundle is made from.
#[derive(Clone, Debug)]
pub struct ExportRequest<'a> {
    pub folder: &'a Path,
    pub branch: Option<&'a str>,
    /// Bundle this commit as `branch`, a name no ref here need have: a
    /// detached HEAD. The repository's own refs are never written.
    pub commit: Option<&'a str>,
    pub base: Option<&'a str>,
    pub max_bytes: u64,
    /// Whether the working tree has changes is known already: never looked
    /// at, said clean ([`GitExportInfo::dirty`]).
    pub skip_dirty: bool,
    /// Where the bundle is written.
    pub out: &'a Path,
}

/// What a checkpoint of a repository keeps
/// ([`Git::list_checkpoint_candidates`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CheckpointCandidates {
    /// At most [`GIT_CHECKPOINT_BRANCHES_MOST`], the first to keep first.
    pub branches: Vec<GitCheckpointBranch>,
    /// Others with commits origin lacks (or that cannot be read), not
    /// listed: at most
    /// [`GIT_CHECKPOINT_OMITTED_MOST`].
    pub omitted: Vec<String>,
    /// More were left out than `omitted` names.
    pub partial: bool,
    pub origin_url: Option<String>,
}

impl CheckpointCandidates {
    /// Names `branch` as one not listed, so an earlier checkpoint of it
    /// still stands.
    fn leave_out(&mut self, branch: &str) {
        if self.omitted.len() < GIT_CHECKPOINT_OMITTED_MOST {
            self.omitted.push(branch.to_owned());
        } else {
            self.partial = true;
        }
    }
}

/// Which of some commits hold history not reached from elsewhere
/// ([`Git::not_reached`]).
#[derive(Debug, Default)]
struct Walked {
    /// Those, each with its committer's time.
    past: HashMap<String, i64>,
    /// Those whose history cannot be read.
    damaged: HashSet<String>,
    /// Some of what they are measured from could not be read, so one said
    /// past may be reached from there all the same.
    unsure: bool,
}

/// What [`Git::not_reached`] measures commits from, beside its cuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Known {
    /// Every `refs/remotes/origin/*`.
    Origin,
    /// Nothing more.
    Nothing,
    /// Nothing at all: each is only looked at, its history not walked.
    Itself,
}

impl Known {
    /// As `rev-list` takes it, after `--not`.
    fn args(self) -> &'static [&'static str] {
        match self {
            Known::Origin => &["--remotes=origin"],
            Known::Nothing => &[],
            Known::Itself => &["--no-walk"],
        }
    }
}

/// The most times what commits are measured from is split to find which of
/// it cannot be read: past it the rest is not measured from.
const ISOLATE_SPLITS_MOST: usize = 64;

/// The most of origin's newest commits looked through for one that may be a
/// branch's, where its history is damaged below them.
const ORIGIN_COMMITS_LOOKED_MOST: &str = "100000";

/// None of the user's own hooks run for a git started with it (`-c`): a
/// folder of hooks that is none.
#[cfg(windows)]
const NO_HOOKS: &str = "core.hooksPath=NUL";
#[cfg(not(windows))]
const NO_HOOKS: &str = "core.hooksPath=/dev/null";

/// The name a detached HEAD at `commit` is kept under: made of its commit,
/// and none of `taken`.
fn detached_name(commit: &str, taken: &HashSet<String>) -> String {
    let (short, full) = (format!("detached-{}", &commit[..12]), format!("detached-{commit}"));
    let mut name = if taken.contains(&short) { full.clone() } else { short };
    let mut n = 2u32;
    while taken.contains(&name) {
        name = format!("{full}-{n}");
        n += 1;
    }
    name
}

/// One working tree of a repository, as `git worktree list` says it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Worktree {
    path: PathBuf,
    head: String,
    /// Its branch (no `refs/heads/`); none: its HEAD is detached.
    branch: Option<String>,
}

/// The longest all of a checkpoint list's looks for uncommitted changes
/// take: past it the rest are said clean, so a large worktree never holds
/// up the list itself.
const CHECKPOINT_DIRTY_WAIT: Duration = Duration::from_secs(3);

/// The folder a bundle is made in ([`Git::export`]), beside where it goes: one
/// a node that stopped midway left is swept with the bundles there.
pub const DETACHED_SCRATCH_PREFIX: &str = "detached-gh-";

/// What a receiver said of its repository.
#[derive(Clone, Debug, Default)]
pub struct BaseCheck {
    pub has_base: bool,
    pub head_commit: Option<String>,
    pub is_shallow: bool,
    pub shallow_roots: Vec<String>,
    /// Commits the checkout holds that origin has too (its
    /// `refs/remotes/origin/*` tips, what `git_fetch` landed under
    /// `refs/pill/handoffs/`, and where its HEAD meets origin's), at most
    /// [`KNOWN_COMMITS_MOST`]: with all their history in a full one, down to
    /// its boundary in a shallow one. What a bridge for it is measured from,
    /// for a full one when its HEAD is its own. None from a shallow one that
    /// leaves a boundary commit unsaid or lacks a commit between them and its
    /// boundary, or whose node is from before it said them.
    pub known_commits: Vec<String>,
    /// The prerequisites asked of it ([`Git::check_prerequisites`]) it does
    /// not hold as connected commits; empty when none were asked or none
    /// are missing.
    pub missing_prerequisites: Vec<String>,
    pub origin_url: Option<String>,
    pub root_dir: String,
}

/// What one bridge may carry: how many commits, and how many packs of what
/// size.
#[derive(Clone, Copy, Debug)]
pub struct BridgeLimits {
    pub max_commits: usize,
    /// The most one pack takes, and the size a larger bridge is split at
    /// (git splits at 1 MiB at the least).
    pub max_pack_bytes: u64,
    /// The most a pack of a split bridge takes: past `max_pack_bytes` only
    /// when one object in it is.
    pub max_single_pack_bytes: u64,
    /// The most every pack takes together.
    pub max_total_bytes: u64,
    pub max_packs: usize,
}

impl BridgeLimits {
    /// One pack of at most `max_bytes`: for a receiver from before
    /// [`pill_proto::wire::GIT_BRIDGE_MULTIPACK_FEATURE`].
    pub fn single(max_commits: usize, max_bytes: u64) -> BridgeLimits {
        BridgeLimits { max_commits, max_pack_bytes: max_bytes, max_single_pack_bytes: max_bytes, max_total_bytes: max_bytes, max_packs: 1 }
    }

    /// As many packs as a receiver with
    /// [`pill_proto::wire::GIT_BRIDGE_MULTIPACK_FEATURE`] takes.
    pub fn multipack(max_commits: usize) -> BridgeLimits {
        BridgeLimits {
            max_commits,
            max_pack_bytes: GIT_HANDOFF_BRIDGE_MOST,
            max_single_pack_bytes: GIT_HANDOFF_BRIDGE_SINGLE_MOST,
            max_total_bytes: GIT_HANDOFF_BRIDGE_TOTAL_MOST,
            max_packs: GIT_HANDOFF_BRIDGE_PACKS_MOST,
        }
    }
}

/// How each refusal of a bridge past its [`BridgeLimits`] ends, in bytes or
/// in the packs they take.
const PAST_SENT: &str = " the hub sends";

/// Whether a bridge was refused for its bytes: it is past what its
/// [`BridgeLimits`] carry.
pub fn is_past_bridge_bytes(why: &str) -> bool {
    why.contains(PAST_SENT) || why.contains(" MiB the hub carries")
}

/// What comes before the MiB a refused bridge takes on the hub's disk, where
/// its refusal says them.
const ABOUT: char = '\u{2248}';

/// The bytes (rounded up to a MiB) a bridge refused for them
/// ([`is_past_bridge_bytes`]) takes on the hub's disk, where its refusal says
/// so: git may still pack them smaller, so a bridge is refused for them alone
/// only past twice what it may take.
pub fn bridge_disk_said(why: &str) -> Option<u64> {
    let (mib, _) = why.split_once(ABOUT)?.1.split_once(" MiB")?;
    mib.parse::<u64>().ok()?.checked_mul(1 << 20)
}

/// One pack of a bridge, as the hub keeps it until it is sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BridgePack {
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
}

/// Where a primary base lies from a shallow receiver's history, when a
/// bridge did not join it to all a reader would count on: it came alone, the
/// way between them past what a bridge may carry ([`BridgePlan::unjoined`]),
/// or it was joined to a side root and not to the receiver's HEAD
/// ([`BridgePlan::unjoined_head`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnjoinedBridge {
    /// On a branch beside it.
    Beside,
    /// Under its boundary: an older commit its history drifted past.
    Drifted,
    /// Over its boundary: a newer commit it is behind.
    Behind,
}

/// A bridge built on the hub for a receiver.
#[derive(Clone, Debug, Default)]
pub struct BridgePlan {
    /// Its packs, one at the least: every commit in the first, which is
    /// installed last ([`Git::apply_prechecked`]).
    pub packs: Vec<BridgePack>,
    pub new_shallow_roots: Vec<String>,
    pub drop_shallow_roots: Vec<String>,
    pub commits: usize,
    /// What its packs take together.
    pub bytes: u64,
    /// Its first pack's digest.
    pub sha256: String,
    /// The base is an ancestor of what the receiver holds (its history
    /// drifted past the base): the whole way between them is carried.
    pub ancestor: bool,
    /// The way between the primary base and the receiver's history is past
    /// what the bridge may carry: it came alone, and once the bridge is
    /// installed it shares no commit with any boundary commit the receiver
    /// held (`git merge-base` finds none). Where it lies from them.
    pub unjoined: Option<UnjoinedBridge>,
    /// `unjoined`, and [`UnjoinedBridge::Beside`].
    pub unjoined_beside: bool,
    /// The primary base is joined to a boundary commit the receiver held,
    /// but to none its HEAD reaches: a side root's way was taken, and once
    /// the bridge is installed `git merge-base HEAD <base>` finds nothing,
    /// though the two share history on origin. Where the base lies from what
    /// it was bridged to, [`UnjoinedBridge::Beside`] or
    /// [`UnjoinedBridge::Drifted`]; the latter too of one over a side root
    /// and under the boundary HEAD is on. Never said of a base only ahead of
    /// what the receiver held, nor with `unjoined`. Of a HEAD the cache does
    /// not know, it is a doubt alone ([`BridgePlan::head_unknown`]).
    pub unjoined_head: Option<UnjoinedBridge>,
    /// With `unjoined_head`: the cache does not know the receiver's HEAD (a
    /// local commit never pushed), so which of its boundary commits HEAD is
    /// on cannot be told here. The base is joined to none of one or more that
    /// origin's commits there reach ([`BaseCheck::known_commits`]), so HEAD
    /// may be off it: only the receiver's own `git merge-base` can say.
    pub head_unknown: bool,
}

/// A bridge to install on the receiver before its bundle.
#[derive(Clone, Debug)]
pub struct BridgeFiles<'a> {
    /// The pack that holds every commit of the bridge.
    pub pack: &'a Path,
    pub sha256: &'a str,
    /// Its other packs: all installed before `pack`, the last first.
    pub extra_packs: &'a [BridgePackFile<'a>],
    pub new_shallow_roots: &'a [String],
    pub drop_shallow_roots: &'a [String],
}

/// One more pack of a bridge, and the digest it must have.
#[derive(Clone, Copy, Debug)]
pub struct BridgePackFile<'a> {
    pub pack: &'a Path,
    pub sha256: &'a str,
}

impl<'a> BridgeFiles<'a> {
    /// Every pack, the one with the commits first.
    fn packs(&self) -> impl DoubleEndedIterator<Item = BridgePackFile<'a>> + 'a {
        std::iter::once(BridgePackFile { pack: self.pack, sha256: self.sha256 }).chain(self.extra_packs.iter().copied())
    }
}

/// A handoff to fetch into a repository.
#[derive(Clone, Debug)]
pub struct ApplyRequest<'a> {
    pub folder: &'a Path,
    pub branch: &'a str,
    pub bundle: &'a Path,
    pub bundle_sha256: &'a str,
    pub bridge: Option<BridgeFiles<'a>>,
    pub target_ref: &'a str,
    pub expected_commit: &'a str,
    pub checkout: bool,
    /// The thread only reads: it is never checked out for it.
    pub reads_only: bool,
}

/// What [`ApplyRequest::precheck`] found sound before any repository was
/// touched: the files it hashed, with the digests they matched. Made by it
/// alone, so [`Git::apply_prechecked`] never takes an unhashed file.
#[derive(Clone, Debug)]
pub struct Prechecked {
    bundle: PathBuf,
    bundle_sha256: String,
    /// Every pack of the bridge, in order.
    bridge: Option<Vec<(PathBuf, String)>>,
}

impl ApplyRequest<'_> {
    /// Every refusal that needs no repository: the names and commits it
    /// gives, a reader asking to check out, the bundle's digest, and the
    /// size and digest of every pack of the bridge. A caller that makes a repository for a handoff
    /// (`branch_fetch` into a new folder) asks this first, so a request
    /// sure to be refused never touches the disk.
    pub fn precheck(&self) -> Result<Prechecked, String> {
        self.check_names()?;
        if sha256_file(self.bundle)? != self.bundle_sha256 {
            return Err("the bundle's digest does not match what was published: it was changed on the way, and nothing was fetched".into());
        }
        let bridge = match &self.bridge {
            Some(bridge) => {
                // Every one sized before any is read whole.
                let mut total = 0u64;
                for BridgePackFile { pack, .. } in bridge.packs() {
                    let bytes = std::fs::metadata(pack).map_err(|e| format!("the bridge pack: {e}"))?.len();
                    total = total.saturating_add(bytes);
                    if bytes > GIT_HANDOFF_BRIDGE_SINGLE_MOST {
                        return Err(format!("a bridge pack is {} MiB, past the {} MiB one may be: nothing was fetched", bytes.div_ceil(1 << 20), GIT_HANDOFF_BRIDGE_SINGLE_MOST >> 20));
                    }
                }
                if total > GIT_HANDOFF_BRIDGE_TOTAL_MOST {
                    return Err(format!("the bridge's packs are {} MiB, past the {} MiB one bridge may be: nothing was fetched", total.div_ceil(1 << 20), GIT_HANDOFF_BRIDGE_TOTAL_MOST >> 20));
                }
                let mut packs = Vec::new();
                for BridgePackFile { pack, sha256 } in bridge.packs() {
                    if sha256_file(pack)? != sha256 {
                        return Err("the bridge pack's digest does not match what the hub sent: nothing was fetched".into());
                    }
                    packs.push((pack.to_path_buf(), sha256.to_owned()));
                }
                Some(packs)
            }
            None => None,
        };
        Ok(Prechecked { bundle: self.bundle.to_path_buf(), bundle_sha256: self.bundle_sha256.to_owned(), bridge })
    }

    /// The names and commits a request gives, and the reader rule: cheap,
    /// no file read.
    fn check_names(&self) -> Result<(), String> {
        check_git_ref_name(self.branch)?;
        check_handoff_target_ref(self.target_ref)?;
        check_commit_sha(self.expected_commit)?;
        check_sha256_hex(self.bundle_sha256)?;
        if self.checkout && self.reads_only {
            return Err("this thread only reads: a handoff is fetched for it, never checked out (leave `checkout` off)".into());
        }
        if let Some(bridge) = &self.bridge {
            let packs = 1 + bridge.extra_packs.len();
            if packs > GIT_HANDOFF_BRIDGE_PACKS_MOST {
                return Err(format!("a bridge comes in at most {GIT_HANDOFF_BRIDGE_PACKS_MOST} packs, not {packs}"));
            }
            for pack in bridge.packs() {
                check_sha256_hex(pack.sha256)?;
            }
            for root in bridge.new_shallow_roots.iter().chain(bridge.drop_shallow_roots) {
                check_commit_sha(root)?;
            }
        }
        Ok(())
    }

    /// Whether `checked` is this request's own: the same files, with the
    /// same digests.
    fn is_prechecked_by(&self, checked: &Prechecked) -> bool {
        let bridge = match (&self.bridge, &checked.bridge) {
            (None, None) => true,
            (Some(bridge), Some(checked)) => bridge.packs().map(|p| (p.pack, p.sha256)).eq(checked.iter().map(|(pack, sha256)| (pack.as_path(), sha256.as_str()))),
            _ => false,
        };
        bridge && self.bundle == checked.bundle.as_path() && self.bundle_sha256 == checked.bundle_sha256
    }
}

/// How a handoff was fetched.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    pub target_ref: String,
    pub commit: String,
    pub checked_out: bool,
    pub bridged: bool,
    pub root_dir: String,
    /// Whether a shallow boundary is left once it is done (`.git/shallow`
    /// names a root): what the repository holds, never a bridge's plan
    /// (its new roots a ref already reaches are left out). False for a
    /// full checkout, never asked; none when it could not be read.
    pub shallow: Option<bool>,
}

/// How a push went.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pushed {
    /// What the remote branch was before: none, it was made.
    pub old: Option<String>,
    pub new: String,
    /// False: the remote branch was at the commit already.
    pub pushed: bool,
}

/// How a deletion went.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Deleted {
    /// What the remote branch was at: none, it was not there.
    pub old: Option<String>,
    /// False: there was no such branch, and nothing was asked of origin.
    pub deleted: bool,
}

/// Whether `sha` may be a lease: a full commit id (40 lowercase hex),
/// never the all-zero one.
pub fn check_lease(sha: &str) -> Result<(), String> {
    check_commit_sha(sha).map_err(|why| format!("a lease is a full commit id: {why}"))?;
    if sha == ZERO_OID {
        return Err("a lease is a commit, never the all-zero id".into());
    }
    Ok(())
}

/// The most branches one batch deletion takes ([`Git::delete_branches`]).
pub const DELETE_BATCH_MOST: usize = 50;
/// The longest annotated tag message ([`Git::push_tag`]): 16 KiB.
pub const TAG_MESSAGE_MOST: usize = 16 << 10;

/// `remote_branch` (`<name>` or `refs/heads/<name>`) as a branch name, its
/// syntax alone: never an option, a range, a tag, another ref, a
/// remote-tracking name or a forced refspec. Read before origin is asked
/// anything; [`rewritable_branch`] then holds it to origin's protected
/// branches.
pub fn named_branch(remote_branch: &str) -> Result<String, String> {
    let named = remote_branch.trim();
    if named.starts_with('+') {
        return Err(format!("`{named}` is a forced refspec: name the branch alone, never `+`"));
    }
    check_git_ref_name(named)?;
    if named.starts_with("refs/") && !named.starts_with("refs/heads/") {
        return Err(format!("`{named}` is not a branch"));
    }
    let short = named.strip_prefix("refs/heads/").unwrap_or(named);
    check_git_ref_name(short)?;
    check_git_ref_name(&format!("refs/heads/{short}"))?;
    // Without case, as git's own lookup of a short name (`heads/main` is
    // `refs/heads/main`) and a case-folding filesystem read them.
    let lower = short.to_ascii_lowercase();
    if ["tags/", "origin/", "remotes/", "refs/", "heads/"].iter().any(|prefix| lower.starts_with(prefix)) {
        return Err(format!("`{short}` reads as a tag, another ref or a remote-tracking ref: name the branch itself"));
    }
    if let Some(slug) = short.strip_prefix("wip/") {
        // A wip branch is held to `wip-push.sh`'s slug rules.
        return Ok(wip::wip_slug(&format!("wip/{slug}"))?.branch());
    }
    Ok(short.to_owned())
}

/// `branch` (`<name>` or `refs/heads/<name>`) as a branch of origin's to
/// read ([`Git::fetch_origin_ref`]): any name git takes as a branch, as
/// origin lists it (`wip/Feat`, `wip/v1`, `origin/x`), never an option, a
/// range, another ref or a forced refspec. A write names its branch with
/// [`named_branch`], held to more.
pub fn origin_branch(branch: &str) -> Result<String, String> {
    let named = branch.trim();
    if named.starts_with('+') {
        return Err(format!("`{named}` is a forced refspec: name the branch alone, never `+`"));
    }
    if named.starts_with("refs/") && !named.starts_with("refs/heads/") {
        return Err(format!("`{named}` is not a branch"));
    }
    let short = named.strip_prefix("refs/heads/").unwrap_or(named);
    check_git_ref_name(short)?;
    check_git_ref_name(&format!("refs/heads/{short}"))?;
    Ok(short.to_owned())
}

/// `remote_branch` as a branch a lease-guarded push or a deletion may
/// touch: any [`named_branch`] but a protected one ([`wip::is_protected_branch`]:
/// `main`, a release, and origin's own default branch `default_branch`,
/// as origin said it just now). Whoever asks: the Hive's call too.
pub fn rewritable_branch(remote_branch: &str, default_branch: Option<&str>) -> Result<String, String> {
    let branch = named_branch(remote_branch)?;
    if wip::is_protected_branch(&branch, default_branch) {
        let why = match default_branch {
            Some(default) if default.eq_ignore_ascii_case(&branch) => "origin's default branch",
            _ => "a protected branch (main, master, trunk, develop, gh-pages or a release)",
        };
        return Err(format!("`{branch}` is {why}: it is never replaced or deleted through Pill, the Hive's call too"));
    }
    Ok(branch)
}

/// A ref on origin, as `git ls-remote` says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteRef {
    /// The full ref: `refs/heads/<branch>` or `refs/tags/<tag>`.
    pub name: String,
    /// What it points at: a commit, or an annotated tag's own object.
    pub sha: String,
    /// An annotated tag's commit (`<ref>^{}`), when it is one.
    pub peeled: Option<String>,
}

impl RemoteRef {
    /// The branch or tag name, without its `refs/heads/` or `refs/tags/`.
    pub fn short(&self) -> &str {
        self.name.strip_prefix("refs/heads/").or_else(|| self.name.strip_prefix("refs/tags/")).unwrap_or(&self.name)
    }

    /// Whether it is a tag.
    pub fn is_tag(&self) -> bool {
        self.name.starts_with("refs/tags/")
    }

    /// The commit it names: the peeled one for an annotated tag.
    pub fn commit(&self) -> &str {
        self.peeled.as_deref().unwrap_or(&self.sha)
    }
}

/// What origin says of itself (`git ls-remote --symref`): its default
/// branch, the commit its `HEAD` is at, and its branches and tags, each
/// once, sorted by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteRefs {
    pub default_branch: Option<String>,
    pub head: Option<String>,
    pub refs: Vec<RemoteRef>,
}

impl RemoteRefs {
    /// The ref named in full (`refs/heads/<b>`, `refs/tags/<t>`), if origin has it.
    pub fn get(&self, name: &str) -> Option<&RemoteRef> {
        self.refs.iter().find(|r| r.name == name)
    }
}

/// `git ls-remote --symref` output, read: only the branches (`heads`) and
/// tags (`tags`) asked for, each a safe ref name with a full object id;
/// a tag's peeled line (`<ref>^{}`) folded into its own row.
pub fn parse_ls_remote(text: &str, heads: bool, tags: bool) -> RemoteRefs {
    let mut out = RemoteRefs::default();
    let mut peeled: HashMap<String, String> = HashMap::new();
    let mut seen: HashSet<String> = HashSet::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("ref: ") {
            if let Some((target, name)) = rest.split_once('\t') {
                if name.trim() == "HEAD" {
                    out.default_branch = target.trim().strip_prefix("refs/heads/").filter(|b| check_git_ref_name(b).is_ok()).map(str::to_owned);
                }
            }
            continue;
        }
        let Some((sha, name)) = line.split_once('\t') else { continue };
        let (sha, name) = (sha.trim(), name.trim());
        if check_commit_sha(sha).is_err() {
            continue;
        }
        if name == "HEAD" {
            out.head = Some(sha.to_owned());
        } else if let Some(tag) = name.strip_suffix("^{}") {
            peeled.insert(tag.to_owned(), sha.to_owned());
        } else if ((heads && name.starts_with("refs/heads/")) || (tags && name.starts_with("refs/tags/"))) && check_git_ref_name(name).is_ok() && seen.insert(name.to_owned()) {
            out.refs.push(RemoteRef { name: name.to_owned(), sha: sha.to_owned(), peeled: None });
        }
    }
    for r in &mut out.refs {
        r.peeled = peeled.remove(&r.name).filter(|p| *p != r.sha);
    }
    out.refs.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Origin's default branch as `refs` say it: none for an empty repository
/// (no `HEAD` at all), and an error when its `HEAD` is at a commit but
/// names no branch (a detached `HEAD`, or a server that sends no symref),
/// so whatever must know it (a push, a replace, a deletion, a handoff's
/// tag) refuses rather than guesses.
pub fn known_default(refs: &RemoteRefs) -> Result<Option<String>, String> {
    match (&refs.default_branch, &refs.head) {
        (None, Some(_)) => Err("remote default branch could not be determined: origin's HEAD names no branch (a detached HEAD?), so nothing is pushed, tagged, replaced or deleted".into()),
        (default, _) => Ok(default.clone()),
    }
}

/// How a batch deletion went ([`Git::delete_branches`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BatchDeleted {
    /// Each branch deleted, with the commit it was at.
    pub deleted: Vec<(String, String)>,
    /// Each branch origin did not have: nothing asked of it.
    pub already_absent: Vec<String>,
    /// Each branch left as it was, and why (its lease did not hold, or
    /// origin refused it).
    pub failed: Vec<(String, String)>,
}

/// An origin ref fetched into the hub's cache ([`Git::fetch_origin_ref`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchedRef {
    /// Origin's ref: `refs/heads/<branch>` or `refs/tags/<tag>`.
    pub remote_ref: String,
    /// Where the cache holds it: `refs/pill/origin/heads/<branch>` or
    /// `refs/pill/origin/tags/<tag>`.
    pub cache_ref: String,
    /// The commit it names (an annotated tag's, peeled).
    pub commit: String,
}

/// A tag that may be pushed ([`Git::check_push_tag`]).
#[derive(Clone, Debug)]
pub struct TagChecked {
    /// Its short name.
    tag: String,
    /// None for a lightweight one.
    noted: Option<TagNote>,
}

/// What an annotated tag says, and who tags it.
#[derive(Clone, Debug)]
struct TagNote {
    message: String,
    name: String,
    email: String,
}

/// How a tag push went ([`Git::push_tag`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagPushed {
    pub tag: String,
    /// What `refs/tags/<tag>` points at now: the commit, or the annotated
    /// tag's own object.
    pub object: String,
    pub commit: String,
    pub annotated: bool,
}

/// How a tag deletion went ([`Git::delete_tag`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagDeleted {
    /// What `refs/tags/<tag>` pointed at; none: it was not there.
    pub old: Option<String>,
    pub deleted: bool,
}

/// `tag` as a tag name Pill hands to git: `<tag>` or `refs/tags/<tag>`,
/// never an option, a range or another ref.
pub fn named_tag(tag: &str) -> Result<String, String> {
    let named = tag.trim();
    if named.starts_with('+') {
        return Err(format!("`{named}` is a forced refspec: name the tag alone"));
    }
    check_git_ref_name(named)?;
    if named.starts_with("refs/") && !named.starts_with("refs/tags/") {
        return Err(format!("`{named}` is not a tag"));
    }
    let short = named.strip_prefix("refs/tags/").unwrap_or(named);
    check_git_ref_name(short)?;
    check_git_ref_name(&format!("refs/tags/{short}"))?;
    Ok(short.to_owned())
}

/// Why a release tag ([`wip::is_protected_tag`]) is refused: never
/// `what` (pushed, deleted) through Pill, whoever asks.
pub fn release_tag_refused(tag: &str, what: &str) -> String {
    format!("`{tag}` is a release tag (v and a digit, not a -redpill. build's): it is never {what} through Pill, the Hive's call too; a stable release is tagged and signed by a maintainer")
}

/// `tag` as a tag Pill may push ([`named_tag`]): never a release tag
/// ([`wip::is_protected_tag`]), nor one named as a protected branch
/// ([`wip::is_protected_branch`]), which it would shadow. Origin's own
/// branches are checked when the push reads origin ([`Git::push_tag`]).
pub fn pushable_tag(tag: &str) -> Result<String, String> {
    let tag = named_tag(tag)?;
    if wip::is_protected_tag(&tag) {
        return Err(release_tag_refused(&tag, "pushed"));
    }
    if wip::is_protected_branch(&tag, None) {
        return Err(format!("`{tag}` is a protected branch's name: a tag never takes it (it would shadow the branch); name the tag otherwise"));
    }
    Ok(tag)
}

/// What a push holds its commits to, beyond a fast-forward: the
/// repository's own settings. The default holds them to nothing more.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PushOptions {
    /// Refuse a push when a commit of its own carries an AI trailer, author
    /// or committer ([`Git::no_ai_attribution`]), on any branch: the
    /// project's `no_ai_attribution` for the repository.
    pub no_ai_attribution: bool,
}

/// A bundle's prerequisites as a base check takes them: each once, in the
/// order first named, every one a commit, at most
/// [`GIT_HANDOFF_PREREQUISITES_MOST`]. Shared by [`Git::check_prerequisites`]
/// and a node's check of a folder with no repository yet.
pub fn checked_prerequisites(prerequisites: &[String]) -> Result<Vec<String>, String> {
    let wanted = unique(prerequisites);
    if wanted.len() > GIT_HANDOFF_PREREQUISITES_MOST {
        return Err(format!("a bundle names {} prerequisite commits, past the {GIT_HANDOFF_PREREQUISITES_MOST} a base check takes", wanted.len()));
    }
    for sha in &wanted {
        check_commit_sha(sha)?;
    }
    Ok(wanted)
}

/// The SHA-256 of a file, as 64 lowercase hex.
pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

/// Bytes as lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A name no other call in this process makes: for files and folders of
/// one's own (never a secret).
pub fn unique_name(prefix: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let mut hasher = Sha256::new();
    hasher.update(format!("{prefix}:{}:{nanos}:{n}:{:p}", std::process::id(), &NEXT).as_bytes());
    format!("{prefix}{}", &hex(&hasher.finalize())[..24])
}

/// Text with every key it might hold hidden, and any user or key in an
/// address taken out.
pub fn redact(text: &str, secrets: &[&str]) -> String {
    let mut out = text.to_owned();
    for secret in secrets.iter().map(|s| s.trim()).filter(|s| s.len() >= 4) {
        out = out.replace(secret, "[redacted]");
    }
    // `https://user:key@host` anywhere in it.
    let mut cleaned = String::with_capacity(out.len());
    for word in out.split_inclusive(char::is_whitespace) {
        let trimmed = word.trim_end();
        if trimmed.contains("://") && trimmed.contains('@') {
            cleaned.push_str(&git_url_without_credentials(trimmed));
            cleaned.push_str(&word[trimmed.len()..]);
        } else {
            cleaned.push_str(word);
        }
    }
    cleaned
}

/// The last words of a command's error output, short: its last 4 lines.
/// Where origin's own `remote: error:` line comes before them (GitHub's
/// `GH013: Repository rule violations found`, its reasons listed after), it
/// is said first, with the address that follows it, if one does.
fn said(stderr: &str) -> String {
    let lines: Vec<&str> = stderr.trim().lines().collect();
    let (before, last) = lines.split_at(lines.len().saturating_sub(4));
    let words: String = last.join(" / ").chars().take(400).collect();
    let is_error = |line: &&str| line.starts_with("remote: error:");
    let Some(at) = before.iter().position(is_error).filter(|_| !last.iter().any(is_error)) else { return words };
    let mut head = before[at].trim_end().to_owned();
    if let Some(address) = before.get(at + 1).filter(|line| line.contains("://")) {
        head = format!("{head} / {}", address.trim_end());
    }
    format!("{} / {words}", head.chars().take(300).collect::<String>())
}

/// Why origin at `url` gave no `commit` asked of it by its id, from what git
/// said of it.
fn commit_fetch_error(commit: &str, url: &str, stderr: &str) -> String {
    let text = stderr.to_ascii_lowercase();
    if text.contains("server does not allow request for unadvertised object") {
        format!("origin does not allow fetching raw commit `{commit}`: name a `branch` or `tag` instead")
    } else if ["not our ref", "couldn't find remote ref", "could not find remote ref"].iter().any(|word| text.contains(word)) {
        format!("origin has no commit `{commit}` (or does not allow fetching raw commit hashes): name a `branch` or `tag` instead")
    } else {
        format!("the hub could not fetch commit `{commit}` from {}: {}", git_url_without_credentials(url), said(stderr))
    }
}

/// The packs (and their indexes) git began to write in `cache` and has not
/// put in place: `objects/pack/tmp_*`, and `.tmp-*`, as `git repack` names a
/// pack it has written whole but not yet moved. None where it cannot be read.
fn half_written_packs(cache: &Path) -> BTreeSet<PathBuf> {
    let entries = std::fs::read_dir(cache.join("objects/pack")).into_iter().flatten().flatten();
    let half = |name: &str| name.starts_with("tmp_") || name.starts_with(".tmp-");
    entries.filter(|entry| half(&entry.file_name().to_string_lossy())).map(|entry| entry.path()).collect()
}

/// A fetch's failure, with why the shallow recovery after it failed too.
fn recovery_failed(failed: &str, why: &str) -> String {
    format!("{failed} (shallow hidden-parent recovery failed: {why})")
}

/// Writes a file that must not be there yet, with `mode` from the start;
/// removed again when it was made but could not be written whole.
pub fn write_private(path: &Path, bytes: &[u8], mode: u32) -> Result<(), String> {
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = mode;
    let mut file = open.open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // Made here (never one that was there): taken out unless written whole.
    let mut made = LockFile(Some(path.to_path_buf()));
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    std::mem::drop(file);
    written.map_err(|e| format!("{}: {e}", path.display()))?;
    made.0 = None;
    Ok(())
}

/// Makes a folder only this user reads (0700), and its parents.
pub fn private_dir(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

/// Removes a folder git wrote packs in (they are read-only, which keeps
/// Windows from removing them until they are not), as far as it can.
pub fn remove_packs_dir(path: &Path) {
    #[cfg(windows)]
    {
        #[allow(clippy::permissions_set_readonly_false)] // not Unix: opens it to no one else
        fn writable(dir: &Path) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                // A link is removed as it is: what it leads to is left alone.
                let Ok(kind) = entry.file_type() else { continue };
                if kind.is_symlink() {
                    continue;
                }
                let Ok(meta) = entry.metadata() else { continue };
                if meta.is_dir() {
                    writable(&entry.path());
                } else if meta.permissions().readonly() {
                    let mut permissions = meta.permissions();
                    permissions.set_readonly(false);
                    let _ = std::fs::set_permissions(entry.path(), permissions);
                }
            }
        }
        writable(path);
    }
    let _ = std::fs::remove_dir_all(path);
}

/// A `git_fetch` copy a sync lets go of ([`Git::stale_copies`]).
struct StaleCopy {
    name: String,
    /// What the ref itself is at (an annotated tag's own object).
    object: String,
    /// The commit that is, or leads to: none for a tag on something else.
    commit: Option<String>,
}

/// When the pin `name` ([`DROPPED_PREFIX`]) was made, in unix seconds; none
/// when it does not say.
fn pinned_at(name: &str) -> Option<u64> {
    name.strip_prefix(DROPPED_PREFIX)?.split('-').next()?.parse().ok()
}

/// The time, in unix seconds.
fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// How git says it could not stash the changes a merge had put aside: their
/// commit is named after it.
const NOT_STORED: &str = "error: cannot store ";

/// Whether a checkout's `complaint` says it was kept from a file: that git
/// could not make, write or remove one, or was not let. (git says it in these
/// words, in the C locale.) Not that a folder was left, as a submodule's no
/// longer tracked is, nor that a config file of the member's cannot be read:
/// where the line begins so, as a file may be named by any of these words.
fn kept_from(complaint: &str) -> bool {
    const SAYS: [&str; 12] = [NOT_STORED, "unable to create", "unable to unlink", "unable to open", "unable to write", "unable to stat just-written", "cannot create", "cannot unlink", "already exists, no checkout", "Permission denied", "Operation not permitted", "Read-only file system"];
    const BUT: [&str; 2] = ["unable to rmdir", "unable to access"];
    let is_but = |line: &str| ["error: ", "warning: ", "fatal: "].iter().filter_map(|kind| line.strip_prefix(kind)).any(|said| BUT.iter().any(|but| said.starts_with(but)));
    complaint.lines().any(|line| SAYS.iter().any(|says| line.contains(says)) && !is_but(line))
}

/// The linked worktree a checkout kept to its folders is run in. The common
/// folder of the repository it is of is not one of them ([`pill_git_confine`]
/// says why), and git wants a lock there all the same: a ref it takes away is
/// to be taken out of `packed-refs` too. As it checks a commit out, that is
/// each of [`UNDER_WAY`], and from git 2.54 on `AUTO_MERGE` whether it is there
/// or not. Refused the lock, it says so, leaves the ref, and ends well.
struct Linked {
    /// The worktree's own Git folder, held open since before the checkout.
    git_dir: pill_git_confine::Folder,
    common_dir: PathBuf,
}

/// The refs of a pick, a revert or a merge under way that git takes away once
/// it has checked another commit out: files of the worktree's own Git folder,
/// never in `packed-refs`. (What else it takes away then are no refs, and need
/// no lock. `BISECT_HEAD` it leaves. `MERGE_AUTOSTASH` is changes put aside,
/// for `refs/stash`: never ours to take away, and said by [`kept_from`].)
const UNDER_WAY: [&str; 3] = ["CHERRY_PICK_HEAD", "REVERT_HEAD", "AUTO_MERGE"];

impl Linked {
    /// The one at `root`, for a checkout kept to `within` (a path as it really
    /// is); none for any other repository, whose common folder git writes in,
    /// nor where no folder is held open ([`pill_git_confine::Folder`]), and
    /// nothing is refused git either.
    ///
    /// Refused where the worktree found is not in `within`: a link may have been
    /// put at `root` since that was last looked at, and what is taken away here
    /// is by our own hand, which the system does not hold. It is this look that
    /// is asked, as another may find another one.
    fn at(root: &Path, within: &Path) -> Result<Option<Linked>, String> {
        // (Asked of `within` alone: what a `.git` elsewhere says is not told.)
        let Some(repo) = pill_git_confine::find_repo_in(root, Some(within))?.filter(|repo| cfg!(unix) && repo.git_dir != repo.common_dir) else { return Ok(None) };
        if !repo.work_tree.as_ref().is_some_and(|work_tree| work_tree.starts_with(within)) {
            return Err(format!("{} is outside {}, which a checkout is kept to", repo.work_tree.as_ref().unwrap_or(&repo.git_dir).display(), within.display()));
        }
        let git_dir = pill_git_confine::Folder::open(&repo.git_dir).map_err(|e| format!("{}: {e}", repo.git_dir.display()))?;
        Ok(Some(Linked { git_dir, common_dir: repo.common_dir }))
    }

    /// Whether `line` says that the system refused git the lock of this
    /// repository's `packed-refs`, and nothing else: the whole line, and that
    /// one file, by its path as it is or through links (`/var` is one on a Mac).
    fn is_lock_refused(&self, line: &str) -> bool {
        let said = line.strip_prefix("error: ").and_then(|said| said.strip_prefix("Unable to create '").or_else(|| said.strip_prefix("unable to create '")));
        let Some(at) = said.and_then(|said| ["Permission denied", "Operation not permitted"].iter().find_map(|why| said.strip_suffix(why)?.strip_suffix("': "))) else { return false };
        // (By its text: a path does not tell `packed-refs.lock/` from it.)
        let folder = at.strip_suffix("/packed-refs.lock").map(Path::new).filter(|folder| folder.is_absolute());
        folder.and_then(|folder| folder.canonicalize().ok()).is_some_and(|folder| folder == self.common_dir)
    }

    /// A checkout's `complaint` without that ([`Linked::is_lock_refused`]);
    /// none when it does not say it.
    fn but_for_the_lock(&self, complaint: &str) -> Option<String> {
        let rest: Vec<&str> = complaint.lines().filter(|line| !self.is_lock_refused(line)).collect();
        (rest.len() < complaint.lines().count()).then(|| rest.join("\n"))
    }

    /// Takes away what git left of [`UNDER_WAY`] for want of the lock, as it
    /// does where it has it, or a `git status` would say that the pick goes on,
    /// and the next commit be made as its. For a checkout that is complete.
    fn end_under_way(&self) -> Result<(), String> {
        UNDER_WAY.iter().try_for_each(|name| match self.git_dir.remove(OsStr::new(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", self.git_dir.path().join(name).display())),
            _ => Ok(()),
        })
    }
}

/// A folder removed with everything in it when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A file removed when dropped, while it is named here.
struct Unkept<'a>(Option<&'a Path>);

impl Drop for Unkept<'_> {
    fn drop(&mut self) {
        if let Some(path) = self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// A handoff's bundle as the hub keeps it: the file, already checked against
/// its digest, and the `branch` it carries at `commit`.
#[derive(Clone, Copy, Debug)]
pub struct BundleImport<'a> {
    pub bundle: &'a Path,
    pub branch: &'a str,
    pub commit: &'a str,
}

/// The hub's cache of origin with handoffs never pushed joined to it
/// ([`Git::join_bundles`]): a private bare repository of its own (0700,
/// removed with everything in it when dropped) that borrows the cache's
/// objects and names its refs, the handoffs' own objects in it alone.
/// Nothing is ever written in the cache.
pub struct Joined {
    git: Git,
    at: Scratch,
}

impl Joined {
    /// The git to run in it: any other refuses it, for the objects it
    /// borrows.
    pub fn git(&self) -> &Git {
        &self.git
    }

    pub fn path(&self) -> &Path {
        &self.at.0
    }

    /// The ref the `nth` bundle is taken in under.
    fn name(nth: usize) -> String {
        format!("refs/pill/chain/{nth}")
    }

    /// Takes a bundle in as the `nth`, everything it needs here already.
    fn take(&self, nth: usize, part: &BundleImport<'_>) -> Result<(), String> {
        let (git, at) = (&self.git, self.path());
        let (file, name) = (part.bundle.to_string_lossy(), Joined::name(nth));
        let short = part.commit.get(..12).unwrap_or(part.commit);
        let verified = git.hub_git(at, &["bundle", "verify", &file])?;
        if !verified.ok {
            return Err(format!("the handoff at {short} is built on commits that are not on origin nor in the handoffs under it: {}", said(&verified.stderr)));
        }
        let fetched = git.hub_git(at, &["fetch", "--no-tags", "--no-recurse-submodules", "--quiet", &file, &format!("+refs/heads/{}:{name}", part.branch)])?;
        if !fetched.ok {
            return Err(format!("the handoff at {short} could not be joined to origin's history: {}", said(&fetched.stderr)));
        }
        if git.resolve(at, &name).as_deref() != Some(part.commit) {
            return Err(format!("the bundle of the handoff at {short} does not carry its commit"));
        }
        Ok(())
    }
}

/// A lock file of one's own, removed when dropped unless it was renamed
/// into place (`None` then).
struct LockFile(Option<PathBuf>);

impl Drop for LockFile {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The most of a repository's `shallow` that is read.
const SHALLOW_MOST: u64 = 64 << 20;

/// The commits a `shallow` file names.
fn shallow_lines(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| check_commit_sha(l).is_ok()).map(str::to_owned).collect()
}

/// [`LockFile`] by its name in a folder held open.
struct LockIn<'a>(&'a pill_git_confine::Folder, Option<&'a OsStr>);

impl Drop for LockIn<'_> {
    fn drop(&mut self) {
        if let Some(name) = self.1.take() {
            let _ = self.0.remove(name);
        }
    }
}

/// An `https://` address's authority (`host[:port]`), or none.
fn https_authority(url: &str) -> Option<&str> {
    let rest = url.get(..8).filter(|s| s.eq_ignore_ascii_case("https://")).map(|_| &url[8..])?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    Some(&rest[..end])
}

/// Whether a remote's address may be reached from the hub: `https://`, no
/// user or key in it, no space or control character; or, for tests, a
/// local one.
fn check_remote(remote: &Remote) -> Result<(), String> {
    let url = remote.url.as_str();
    if url.is_empty() || url.starts_with('-') || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("a remote's address is plain: no space, no leading `-`".into());
    }
    match https_authority(url) {
        Some(authority) if !authority.is_empty() && !authority.contains('@') => Ok(()),
        Some(_) => Err("a remote's address names no user or key".into()),
        None if remote.allow_local && (url.starts_with("file://") || url.starts_with('/')) => Ok(()),
        None => Err("a remote is reached over https:// alone".into()),
    }
}

/// Network URL schemes a remote's address may name.
const NETWORK_SCHEMES: [&str; 6] = ["https", "http", "ssh", "git", "git+ssh", "ssh+git"];

/// A URL's scheme, when it names one (`scheme://...`): letters first, then
/// letters, digits, `+`, `-` or `.`.
fn url_scheme(url: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let mut chars = scheme.chars();
    let first = chars.next()?;
    (first.is_ascii_alphabetic() && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))).then_some((scheme, rest))
}

/// Whether a repository's `origin` address is a local one, not a network
/// remote: anything but a known network scheme with a host (`https://`,
/// `http://`, `ssh://`, `git://`, `git+ssh://`, `ssh+git://`) or the
/// SCP-like `[user@]host:path`. A path (absolute, relative, `~/`), a
/// `file://` address, a Windows drive path, and an empty one are local.
pub fn is_local_origin_url(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty() {
        return true;
    }
    if let Some((scheme, rest)) = url_scheme(url) {
        let network = NETWORK_SCHEMES.iter().any(|s| s.eq_ignore_ascii_case(scheme));
        let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
        return !(network && !authority.is_empty() && !rest.starts_with('/'));
    }
    if url.contains("://") {
        return true;
    }
    // SCP-like: `host:path` or `user@host:path`, never `C:` (a drive) nor a
    // path with a `/` or `\` before its `:`.
    let Some((host, path)) = url.split_once(':') else { return true };
    let drive = host.len() == 1 && host.chars().all(|c| c.is_ascii_alphabetic());
    let scp = !host.is_empty() && !host.contains(['/', '\\']) && !drive && !path.is_empty() && !path.starts_with("//");
    !scp
}

/// Percent-decodes `%XX` octets (a stray `%` stays as it is); none when one
/// decodes to NUL.
fn percent_decoded(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex_at = |j: usize| bytes.get(j).and_then(|b| (*b as char).to_digit(16));
        match (bytes[i], hex_at(i + 1), hex_at(i + 2)) {
            (b'%', Some(hi), Some(lo)) => {
                let byte = (hi * 16 + lo) as u8;
                if byte == 0 {
                    return None;
                }
                out.push(byte);
                i += 3;
            }
            (b, _, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    Some(out)
}

#[cfg(unix)]
fn path_of_bytes(bytes: Vec<u8>) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Some(PathBuf::from(OsString::from_vec(bytes)))
}

#[cfg(not(unix))]
fn path_of_bytes(bytes: Vec<u8>) -> Option<PathBuf> {
    String::from_utf8(bytes).ok().map(PathBuf::from)
}

/// The folder a local `origin` address ([`is_local_origin_url`]) names: a
/// `file://` address on this host (`file:///...`, `file://localhost/...`,
/// percent-decoded), an absolute path as it is, or a relative one under
/// `repo_root`. None for a network remote, an empty address, one with a
/// control character, another host's `file://`, or any other scheme.
pub fn local_origin_path(url: &str, repo_root: &Path) -> Option<PathBuf> {
    let url = url.trim();
    if !is_local_origin_url(url) || url.is_empty() || url.chars().any(char::is_control) {
        return None;
    }
    if let Some((scheme, rest)) = url_scheme(url) {
        if !scheme.eq_ignore_ascii_case("file") {
            return None;
        }
        let path = if rest.starts_with('/') {
            rest
        } else {
            let host = rest.get(..10).filter(|h| h.eq_ignore_ascii_case("localhost/"))?;
            &rest[host.len() - 1..]
        };
        let path = path_of_bytes(percent_decoded(path)?)?;
        return path.is_absolute().then_some(path);
    }
    let path = Path::new(url);
    Some(if path.is_absolute() { path.to_path_buf() } else { repo_root.join(path) })
}

impl Git {
    pub fn new(bin: impl Into<PathBuf>) -> Git {
        Git { bin: bin.into(), wait: GIT_WAIT, deadline: None, retry_delays: RETRY_DELAYS.to_vec(), retry_budget: RETRY_BUDGET, total_wait: None, cancel: None, own: None, within: None, reading: false, writing: None, read_files: Vec::new(), borrows: None, ends_gently: false, split_room: None, undone: false }
    }

    pub fn with_wait(mut self, wait: Duration) -> Git {
        self.wait = wait;
        self
    }

    /// All it runs is done by `until`, every command together and those of any
    /// git made from it: each has what is left by then (`wait` at most), and
    /// none is begun after. One ended for it is asked to end first
    /// ([`END_GRACE`]): a fetch or a checkout cut short leaves no lock in the
    /// repository. Past `until`, [`PAST_DEADLINE_MOST`] is all that is added.
    pub fn with_deadline(mut self, until: Instant) -> Git {
        self.deadline = Some(until);
        self.ends_gently = true;
        self
    }

    /// When all it runs must be done by ([`Git::with_deadline`]).
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    /// Whether the time for all it runs is up: what a question answered with
    /// a yes or no, or with none, said since may be no answer at all.
    pub fn out_of_time(&self) -> bool {
        self.deadline.is_some_and(|until| Instant::now() >= until)
    }

    /// Refused once the time for all it runs is up ([`Git::out_of_time`]).
    fn in_time(&self) -> Result<(), String> {
        if self.out_of_time() {
            return Err("the time for all of it together was up".into());
        }
        Ok(())
    }

    /// `said`, of something git did not find; or that the time was up, when it
    /// may not have looked.
    fn or_late(&self, said: String) -> String {
        self.in_time().err().unwrap_or(said)
    }

    /// The same git for a look at what was done, past its deadline too:
    /// whether a ref landed is known however the time went. It has the time
    /// that is left, and [`LAST_LOOK`] where that is less. It changes nothing,
    /// so it has no lock to take away: out of time, it is ended at once.
    fn last_look(&self) -> Git {
        let left = self.deadline.map_or(self.wait, |until| until.saturating_duration_since(Instant::now()).max(LAST_LOOK));
        Git { deadline: None, ends_gently: false, ..self.clone() }.with_wait_at_most(left)
    }

    /// A handoff is fetched by it into a repository made for that alone, which
    /// is taken away whole should the fetch fail: a checkout there is begun
    /// with whatever time is left.
    pub fn with_undo(mut self) -> Git {
        self.undone = true;
        self
    }

    /// Each run's wait held to at most `most`: a shorter one stands.
    pub fn with_wait_at_most(mut self, most: Duration) -> Git {
        self.wait = self.wait.min(most);
        self
    }

    /// The waits before each try again of a read of origin, or a
    /// fast-forward, that failed for a while: none, no try again.
    pub fn with_retry_delays(mut self, delays: impl Into<Vec<Duration>>) -> Git {
        self.retry_delays = delays.into();
        self
    }

    /// The most the tries again of one read of origin wait, all told.
    pub fn with_retry_budget(mut self, budget: Duration) -> Git {
        self.retry_budget = budget;
        self
    }

    /// The most one command against origin takes, every try again and the
    /// waits between them included: each run's own wait is cut to what is
    /// left of it.
    pub fn with_total_wait(mut self, total: Duration) -> Git {
        self.total_wait = Some(total);
        self
    }

    /// Ends what git runs, with every helper it started, once `cancel` is
    /// set, and starts nothing more: for a caller that no longer waits.
    /// Of what it writes to the hub's cache, only these are let finish
    /// ([`Git::uncancelled`]): its making ([`Git::ensure_cache`]), the pins
    /// a sync or a fetch by name keeps of what origin dropped, the copies a
    /// sync lets go of, older pins let go of, origin's default branch kept
    /// there, and the ref [`Git::fetch_origin_commit`] fetched onto let go
    /// of. Any other write (a fetch,
    /// [`Git::import_bundle`], [`Git::delete_ref`] called for itself, a
    /// deleted branch forgotten) is ended partway like the rest: let it
    /// finish too before a flow that makes one is given a cancel.
    pub fn with_cancel(mut self, cancel: Arc<AtomicBool>) -> Git {
        self.cancel = Some(cancel);
        self
    }

    /// Asks `room` before it splits a bridge into several packs: refused as
    /// `room` says, with nothing written.
    pub fn with_split_room(mut self, room: Arc<AskRoom>) -> Git {
        self.split_room = Some(SplitRoom(room));
        self
    }

    /// Kept to the folder `own` (a path as it really is), where someone else
    /// may write: refused in a repository that is not in it (nor it in the
    /// repository), and git writes in that repository alone, and reads in it
    /// and in `own` alone, whatever a link put in a folder's place leads to by
    /// the time git goes there. The system holds it to that where it can
    /// (`walls`).
    pub fn within(mut self, own: &Path) -> Git {
        self.within = Some(own.to_path_buf());
        self
    }

    /// [`Git::within`] for a git that only reads there, and whose words are
    /// passed on (a branch published, what a repository holds): none of
    /// another repository's is said to be this one's, whatever a link put in a
    /// folder's place leads to by then. It writes in none of them.
    pub fn reading_within(self, own: &Path) -> Git {
        Git { reading: true, ..self.within(own) }
    }

    /// The same git, which may write in `at` too, a folder of ours.
    fn writing(&self, at: &Path) -> Result<Git, String> {
        let at = at.canonicalize().map_err(|e| format!("{}: {e}", at.display()))?;
        Ok(Git { writing: Some(at), ..self.clone() })
    }

    /// The same git, which may read the file at `path` too, one of ours: that
    /// one alone, and nothing of the folder it is in (where other threads'
    /// bundles are staged).
    fn reading_file(&self, path: &Path) -> Result<Git, String> {
        let at = path.canonicalize().map_err(|e| format!("{}: {e}", path.display()))?;
        if !at.is_file() {
            return Err(format!("{}: not a regular file", path.display()));
        }
        let mut git = self.clone();
        git.read_files.push(at);
        Ok(git)
    }

    /// The same git, let finish whatever it was given to cancel it: for a
    /// quick local write that, ended partway, would leave the hub's cache
    /// half made or a ref's `.lock` behind.
    fn uncancelled(&self) -> Git {
        Git { cancel: None, ..self.clone() }
    }

    fn cancelled(&self) -> bool {
        self.cancel.as_ref().is_some_and(|cancel| cancel.load(Ordering::Acquire))
    }

    /// Waits `delay`, or until it is cancelled: whether it was.
    fn sleep_or_cancelled(&self, delay: Duration) -> bool {
        let until = Instant::now() + delay;
        loop {
            if self.cancelled() {
                return true;
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            std::thread::sleep(if self.cancel.is_some() { left.min(CANCEL_POLL) } else { left });
        }
    }

    /// Runs git with `args` in `cwd`: no terminal to ask on, none of the
    /// caller's `GIT_DIR`-like variables, in the C locale, within the time,
    /// and until it is cancelled ([`Git::with_cancel`]).
    fn run(&self, cwd: Option<&Path>, args: &[OsString], input: Input<'_>, output: Output<'_>, env: &[(OsString, OsString)], isolated: bool) -> Result<Ran, String> {
        // Named by its command: never by the path a `--git-dir` or a
        // `--shallow-file` names.
        let mut after_path_flag = false;
        let what = args
            .iter()
            .map(|arg| arg.to_string_lossy())
            .find(|arg| {
                let skip = std::mem::replace(&mut after_path_flag, arg == "--git-dir" || arg == "--shallow-file");
                !skip && !arg.starts_with('-') && arg != "-c" && !arg.contains('=')
            })
            .map(|arg| arg.into_owned())
            .unwrap_or_else(|| "git".into());
        if self.cancelled() {
            return Err(format!("git {what} was cancelled"));
        }
        if self.out_of_time() {
            return Err(format!("git {what} was not begun: the time for all of it together was up"));
        }
        // One git for all of this run, by its whole path: a bare name would be
        // looked for in `cwd` too, where `PATH` has a relative entry.
        let bin = pill_git_confine::resolved(&self.bin);
        // In a repository of the hub's own that borrows its cache's objects.
        let own = cwd.is_some() && cwd == self.own.as_deref();
        let isolated = isolated || own;
        let settled: Vec<OsString>;
        let args = if own {
            settled = OWN_SETTINGS.iter().flat_map(|setting| [OsString::from("-c"), OsString::from(setting)]).chain(args.iter().cloned()).collect();
            &settled[..]
        } else {
            args
        };
        // In a repository of someone else's (a thread's folder, which an
        // Isolated VM's guest may write), git is kept from its config, which
        // may name programs to run. (`isolated`: the hub's own cache.)
        // (Those run to look for other repositories there are kept as it is.)
        let wall = |bin: &Path, reads: &[&pill_git_confine::Folder], writes: &[&pill_git_confine::Folder]| walls::reading_only(bin, reads, &[], writes);
        let held = match cwd {
            Some(dir) if !isolated => Some(
                match &self.within {
                    Some(within) if self.reading => pill_git_confine::hold_reading_walled(&bin, within, dir, args, &wall),
                    Some(within) => pill_git_confine::hold_within_walled(&bin, within, dir, args, &wall),
                    None => pill_git_confine::hold(&bin, dir, args),
                }
                .map_err(|e| format!("git {what}: {e}"))?,
            ),
            _ => None,
        };
        // Kept to its folders by the system too: git goes to them by their
        // paths, which may be links elsewhere once it does.
        // (What is made here holds each open itself, until git is started.)
        let ours = || self.writing.as_deref().map(|at| pill_git_confine::Folder::open(at).map_err(|e| format!("git {what}: {}: {e}", at.display()))).transpose();
        let borrowed = self.borrows.as_deref().filter(|_| isolated).map(std::slice::from_ref);
        let reads = held.as_ref().and_then(|held| held.reads()).or(borrowed);
        // (An `init` alone is told none to read in: it is run in a folder of
        // ours, which no one else can reach.)
        let mut command = match (held.as_ref().and_then(|held| held.writes()), reads) {
            (writes, Some(reads)) => walls::reading_only(&bin, &reads.iter().collect::<Vec<_>>(), &self.read_files, &writes.into_iter().flatten().chain(&ours()?).collect::<Vec<_>>()).map_err(|e| format!("git {what}: {e}"))?,
            (Some(writes), None) => walls::writing_only(&bin, &writes.iter().chain(&ours()?).collect::<Vec<_>>()).map_err(|e| format!("git {what}: {e}"))?,
            (None, None) => Command::new(&bin),
        };
        command.args(held.as_ref().map_or(args, |held| &held.args));
        if isolated {
            command.env_clear();
        }
        // Nor is a helper of git's (`ssh`, `git-lfs`) looked for in `cwd`, or
        // a library (isolated, it is given no variable that says where).
        command.env("PATH", pill_git_confine::search_path());
        for (key, value) in pill_git_confine::loader_vars().into_iter().filter(|_| !isolated) {
            match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            };
        }
        if let Some(home) = cwd.filter(|_| own) {
            command.env("HOME", home).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null");
        }
        for var in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR", "GIT_NAMESPACE", "GIT_CEILING_DIRECTORIES", "GIT_ASKPASS", "SSH_ASKPASS"] {
            command.env_remove(var);
        }
        command.env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C").env("LANGUAGE", "C").env("GIT_NO_LAZY_FETCH", "1").env("GIT_OPTIONAL_LOCKS", "0");
        // (A repository made here is one git can be run in, confined.)
        for (key, value) in pill_git_confine::MADE_WITH {
            match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            };
        }
        for (key, value) in held.iter().flat_map(|held| &held.env) {
            match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            };
        }
        for (key, value) in env {
            command.env(key, value);
        }
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        // A group of its own: a run that runs out of time is ended with
        // every helper it started (`git-remote-https`, `index-pack`).
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        command.stdin(match &input {
            Input::Null => Stdio::null(),
            Input::Bytes(_) => Stdio::piped(),
            Input::File(path) => Stdio::from(std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?),
            Input::FileAt(path, offset) => {
                let mut file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
                file.seek(SeekFrom::Start(*offset)).map_err(|e| format!("{}: {e}", path.display()))?;
                Stdio::from(file)
            }
        });
        // A capped file is written here, never by git: so it never holds
        // a byte past its cap.
        let mut capped = None;
        command.stdout(match &output {
            Output::Capture => Stdio::piped(),
            Output::FileMost(path, most) => {
                capped = Some((create_private(path)?, *most));
                Stdio::piped()
            }
        });
        command.stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|e| format!("git could not be run ({}): {e}", bin.display()))?;
        let writer = match input {
            Input::Bytes(bytes) => {
                let mut stdin = child.stdin.take();
                Some(std::thread::spawn(move || {
                    if let Some(stdin) = stdin.as_mut() {
                        let _ = stdin.write_all(&bytes);
                    }
                }))
            }
            _ => None,
        };
        let overflowed = Arc::new(AtomicBool::new(false));
        let out_reader = child.stdout.take().map(|mut out| {
            let overflowed = Arc::clone(&overflowed);
            std::thread::spawn(move || -> Result<Vec<u8>, String> {
                if let Some((mut file, most)) = capped {
                    let mut chunk = vec![0u8; 64 << 10];
                    let mut written = 0u64;
                    loop {
                        let n = match out.read(&mut chunk) {
                            Ok(0) => return Ok(Vec::new()),
                            Ok(n) => n,
                            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                            Err(e) => return Err(e.to_string()),
                        };
                        // Past the cap: nothing more written, and the pipe
                        // dropped as the command is ended.
                        if written.saturating_add(n as u64) > most {
                            overflowed.store(true, Ordering::SeqCst);
                            return Ok(Vec::new());
                        }
                        file.write_all(&chunk[..n]).map_err(|e| e.to_string())?;
                        written += n as u64;
                    }
                }
                let mut buf = Vec::new();
                let _ = (&mut out).take(OUTPUT_MOST as u64 + 1).read_to_end(&mut buf);
                // Whatever is past the limit is drained, so git never blocks.
                let _ = std::io::copy(&mut out, &mut std::io::sink());
                Ok(buf)
            })
        });
        let err_reader = child.stderr.take().map(|mut err| {
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = (&mut err).take(ERR_MOST as u64).read_to_end(&mut buf);
                let _ = std::io::copy(&mut err, &mut std::io::sink());
                String::from_utf8_lossy(&buf).into_owned()
            })
        });
        // Ends the command and every helper it started.
        let end = |child: &mut std::process::Child| {
            #[cfg(unix)]
            let all_ended = || {
                // Until none of them holds its error output: a helper may
                // still be at its files once the command has ended.
                let until = Instant::now() + END_GRACE;
                while err_reader.as_ref().is_some_and(|reader| !reader.is_finished()) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(5));
                }
            };
            #[cfg(unix)]
            if let Ok(pid) = i32::try_from(child.id()) {
                if self.ends_gently {
                    // SAFETY: as below. (Not reaped until after the kill, so
                    // the group is still its own.)
                    unsafe {
                        libc::killpg(pid, libc::SIGTERM);
                    }
                    all_ended();
                }
                // SAFETY: killpg takes a group id and a signal and touches no memory.
                unsafe {
                    libc::killpg(pid, libc::SIGKILL);
                }
            }
            let _ = child.kill();
            let _ = child.wait();
            #[cfg(unix)]
            if self.ends_gently {
                all_ended();
            }
        };
        // Its own wait, or what is left for all of it together when that is
        // less.
        let (began, mut wait, mut whole) = (Instant::now(), self.wait, "");
        if let Some(left) = self.deadline.map(|until| until.saturating_duration_since(began)).filter(|left| *left < wait) {
            (wait, whole) = (left, " left for all of it together");
        }
        let deadline = began + wait;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                // Past its cap: ended now, never left to run to its end.
                Ok(None) if overflowed.load(Ordering::SeqCst) => {
                    end(&mut child);
                    break None;
                }
                Ok(None) if self.cancelled() => {
                    end(&mut child);
                    return Err(format!("git {what} was cancelled"));
                }
                Ok(None) if Instant::now() >= deadline => {
                    end(&mut child);
                    return Err(format!("git {what}{TOOK_LONGER}{}{whole}", seconds(wait)));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(e) => return Err(format!("git {what}: {e}")),
            }
        };
        if let Some(writer) = writer {
            let _ = writer.join();
        }
        let stdout = match out_reader.map(|r| r.join().unwrap_or_else(|_| Err("its reader stopped".into()))) {
            Some(Ok(stdout)) => stdout,
            Some(Err(e)) => return Err(format!("git {what}: its output could not be kept: {e}")),
            None => Vec::new(),
        };
        if stdout.len() > OUTPUT_MOST {
            return Err(format!("git {what} said more than {} MiB", OUTPUT_MOST >> 20));
        }
        let stderr = err_reader.map(|r| r.join().unwrap_or_default()).unwrap_or_default();
        let (stdout, stderr) = match &held {
            Some(held) => (held.answer(stdout), held.finish(&stderr).map_err(|e| format!("git {what}: {e}"))?),
            None => (stdout, stderr),
        };
        // It may have ended by itself just as its cap was passed: overflowed
        // all the same.
        let overflowed = overflowed.load(Ordering::SeqCst);
        let ok = !overflowed && status.is_some_and(|status| status.success());
        // Its folder may have been a link elsewhere as it ran: what it says of
        // another repository is not passed on. (Where it ended well, its words
        // are read here first, whole.)
        let told = held.as_ref().zip(self.within.as_deref()).and_then(|(held, within)| held.told(&stderr, within));
        let (stderr, told) = match told {
            Some(told) if !ok => (told, None),
            told => (stderr, told),
        };
        let in_repository = held.as_ref().is_some_and(|held| held.in_repository());
        Ok(Ran { ok, code: status.and_then(|status| status.code()), stdout, stderr, told, overflowed, in_repository })
    }

    /// Runs git in `dir` (a working tree or a bare repository), its output
    /// captured.
    fn git(&self, dir: &Path, args: &[&str]) -> Result<Ran, String> {
        self.run(Some(dir), &os(args), Input::Null, Output::Capture, &[], false)
    }

    /// As [`Git::git`], failing on a non-zero exit with git's own words.
    fn git_ok(&self, dir: &Path, args: &[&str]) -> Result<Ran, String> {
        let ran = self.git(dir, args)?;
        if ran.ok {
            Ok(ran)
        } else {
            Err(format!("git {} failed: {}", args.iter().find(|a| !a.starts_with('-') && **a != "-c" && !a.contains('=')).copied().unwrap_or("git"), said(&ran.stderr)))
        }
    }

    // ------------------------------------------------------------ reading

    /// The repository a folder is in.
    pub fn repo_info(&self, folder: &Path) -> Result<RepoInfo, String> {
        if !folder.is_dir() {
            return Err(format!("{} is not a folder", folder.display()));
        }
        let top = self.git(folder, &["rev-parse", "--show-toplevel"])?;
        if !top.ok {
            return Err(format!("{} is in no Git working tree", folder.display()));
        }
        let root = PathBuf::from(top.line());
        let git_dir = PathBuf::from(self.git_ok(&root, &["rev-parse", "--absolute-git-dir"])?.line());
        let is_shallow = self.git_ok(&root, &["rev-parse", "--is-shallow-repository"])?.line() == "true";
        Ok(RepoInfo { root, git_dir, is_shallow })
    }

    /// The top of the working tree `dir` is in; none when it is in none.
    /// Refused only when git could not be run.
    pub fn toplevel(&self, dir: &Path) -> Result<Option<PathBuf>, String> {
        let top = self.git(dir, &["rev-parse", "--show-toplevel"])?;
        Ok(top.ok.then(|| PathBuf::from(top.line())).filter(|p| !p.as_os_str().is_empty()))
    }

    /// The Git folder the working trees of `dir`'s repository share
    /// (`--git-common-dir`: its objects, refs and `shallow`), absolute;
    /// none when it is in none, or git is too old to say it absolute
    /// (before 2.31 it echoes `--path-format=absolute` back). Refused only
    /// when git could not be run.
    pub fn common_dir(&self, dir: &Path) -> Result<Option<PathBuf>, String> {
        let ran = self.git(dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"])?;
        Ok(ran.ok.then(|| PathBuf::from(ran.line())).filter(|p| p.is_absolute()))
    }

    /// Whether `dir` is in a repository at all: a working tree, or a
    /// repository's own Git folder. Refused where it is in one that git cannot
    /// use (its `HEAD` is damaged, say), or git could not be run.
    pub fn in_repository(&self, dir: &Path) -> Result<bool, String> {
        let ran = self.git(dir, &["rev-parse", "--git-dir"])?;
        if !ran.ok && ran.in_repository {
            // (Where git takes it for none, what it names is not told of a git
            // kept to a folder, [`pill_git_confine::Held::told`]: said here.)
            let why = if ran.stderr.contains("not a git repository") { "it may be damaged (its `HEAD`, say)".to_owned() } else { said(&ran.stderr) };
            return Err(format!("{} is in a Git repository that git cannot use: {why}", dir.display()));
        }
        Ok(ran.ok)
    }

    /// Makes `dir` (an existing folder) a new, empty repository.
    pub fn init(&self, dir: &Path) -> Result<(), String> {
        self.git_ok(dir, &["init", "--quiet"]).map(drop)
    }

    /// A revision's commit, 40 hex; none when it names none.
    pub fn resolve(&self, dir: &Path, rev: &str) -> Option<String> {
        self.resolve_told(dir, rev).ok().flatten()
    }

    /// [`Git::resolve`]; refused when git did not say: it could not be run, was
    /// ended, or failed. (That a revision names none is its exit 1.)
    fn resolve_told(&self, dir: &Path, rev: &str) -> Result<Option<String>, String> {
        let ran = self.git(dir, &["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")])?;
        let sha = ran.line();
        if ran.ok && check_commit_sha(&sha).is_ok() {
            return Ok(Some(sha));
        }
        if ran.code == Some(1) {
            return Ok(None);
        }
        Err(format!("git rev-parse failed: {}", said(&ran.stderr)))
    }

    /// Whether the repository holds the commit itself.
    pub fn has_commit(&self, dir: &Path, sha: &str) -> bool {
        check_commit_sha(sha).is_ok() && self.git(dir, &["cat-file", "-e", &format!("{sha}^{{commit}}")]).is_ok_and(|ran| ran.ok)
    }

    /// Whether `a` is an ancestor of (or is) `b`.
    pub fn is_ancestor(&self, dir: &Path, a: &str, b: &str) -> bool {
        self.git(dir, &["merge-base", "--is-ancestor", a, b]).is_ok_and(|ran| ran.ok)
    }

    /// The best common ancestor of two commits, if they have one here.
    pub fn merge_base(&self, dir: &Path, a: &str, b: &str) -> Option<String> {
        let ran = self.git(dir, &["merge-base", a, b]).ok()?;
        let sha = ran.line();
        (ran.ok && check_commit_sha(&sha).is_ok()).then_some(sha)
    }

    /// Every best common ancestor of `shas` (`git merge-base --all`; of
    /// them all at once with `octopus`): none when they share no history
    /// here.
    fn merge_bases(&self, dir: &Path, shas: &[&str], octopus: bool) -> Result<Vec<String>, String> {
        let mut args = vec!["merge-base", "--all"];
        if octopus {
            args.push("--octopus");
        }
        args.extend_from_slice(shas);
        let ran = self.git(dir, &args)?;
        if !ran.ok {
            // Exit 1, said nothing: no common ancestor. Anything else failed.
            return if ran.stderr.trim().is_empty() { Ok(Vec::new()) } else { Err(format!("git merge-base failed: {}", said(&ran.stderr))) };
        }
        let mut bases: Vec<String> = Vec::new();
        for sha in ran.text().lines().map(str::trim).filter(|sha| !sha.is_empty()) {
            check_commit_sha(sha)?;
            if !bases.iter().any(|b| b == sha) {
                bases.push(sha.to_owned());
            }
        }
        Ok(bases)
    }

    /// A commit's parents.
    fn parents(&self, dir: &Path, sha: &str) -> Result<Vec<String>, String> {
        let line = self.git_ok(dir, &["rev-list", "--parents", "-n", "1", sha])?.line();
        Ok(line.split_whitespace().skip(1).map(str::to_owned).collect())
    }

    /// The file git keeps a repository's shallow boundary in.
    pub fn shallow_file(&self, root: &Path) -> Result<PathBuf, String> {
        let said = self.git_ok(root, &["rev-parse", "--git-path", "shallow"])?.line();
        let path = PathBuf::from(said);
        Ok(if path.is_absolute() { path } else { root.join(path) })
    }

    /// Whether the repository at `root` holds no commit at all (a fresh
    /// `git init`): its HEAD names none and no ref reaches one. A repository
    /// on an unborn (`--orphan`) branch whose other refs hold commits is not
    /// empty, so it is never made shallow.
    pub fn is_empty_repo(&self, root: &Path) -> Result<bool, String> {
        if self.resolve(root, "HEAD").is_some() {
            return Ok(false);
        }
        let ran = self.git(root, &["rev-list", "--all", "--max-count=1"])?;
        if !ran.ok {
            return Err(format!("git rev-list failed: {}", said(&ran.stderr)));
        }
        Ok(ran.text().trim().is_empty())
    }

    /// The commits of a repository's shallow boundary.
    pub fn shallow_roots(&self, root: &Path) -> Result<Vec<String>, String> {
        if self.within.is_some() {
            return Ok(shallow_lines(&String::from_utf8_lossy(&self.shallow_bytes(root)?.unwrap_or_default())));
        }
        let file = self.shallow_file(root)?;
        let text = match std::fs::read_to_string(&file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(format!("{}: {e}", file.display())),
        };
        Ok(shallow_lines(&text))
    }

    /// What a repository's `shallow` holds, if it has one, read in the folder
    /// it is in, held open: never another repository's, where a link put in
    /// its place leads.
    fn shallow_bytes(&self, root: &Path) -> Result<Option<Vec<u8>>, String> {
        Git::shallow_in(&pill_git_confine::common_folder(root, self.within.as_deref())?)
    }

    /// [`Git::shallow_bytes`] of the common folder held open.
    fn shallow_in(folder: &pill_git_confine::Folder) -> Result<Option<Vec<u8>>, String> {
        match folder.read(OsStr::new("shallow"), SHALLOW_MOST) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", folder.path().join("shallow").display())),
        }
    }

    /// The repository's own Git folder `dir` is in (`rev-parse
    /// --absolute-git-dir`: a working tree's, or a bare repository's
    /// itself); none when it is in none.
    pub fn absolute_git_dir(&self, dir: &Path) -> Option<PathBuf> {
        let ran = self.git(dir, &["rev-parse", "--absolute-git-dir"]).ok()?;
        let line = ran.line();
        (ran.ok && !line.is_empty()).then(|| PathBuf::from(line))
    }

    /// The repository's common Git folder `dir` is in (`rev-parse
    /// --git-common-dir`, where its config, objects and refs are kept: a
    /// linked worktree's or a `commondir` file's main one), resolved
    /// against `dir` when git says it relative; none when it is in none.
    pub fn git_common_dir(&self, dir: &Path) -> Option<PathBuf> {
        let ran = self.git(dir, &["rev-parse", "--git-common-dir"]).ok()?;
        let line = ran.line();
        if !ran.ok || line.is_empty() {
            return None;
        }
        let path = PathBuf::from(line);
        Some(if path.is_absolute() { path } else { dir.join(path) })
    }

    /// `origin`'s address as the repository's own config file says it,
    /// never through an `[include]` (which may name a file anywhere) nor
    /// the user's or system's config; with no user or key in it.
    pub fn origin_url_no_includes(&self, root: &Path) -> Option<String> {
        let ran = self.git(root, &["config", "--no-includes", "--local", "--get", "remote.origin.url"]).ok()?;
        let url = ran.line();
        (ran.ok && !url.is_empty()).then(|| git_url_without_credentials(&url))
    }

    /// `origin`'s address, with no user or key in it: the repository's own
    /// (never through an `[include]`), else the member's.
    pub fn origin_url(&self, root: &Path) -> Option<String> {
        let ran = self.git(root, &["config", "--get", "remote.origin.url"]).ok()?;
        let url = ran.line();
        (ran.ok && !url.is_empty()).then(|| git_url_without_credentials(&url))
    }

    /// Whether the working tree has changes to tracked files.
    pub fn dirty(&self, root: &Path) -> Result<bool, String> {
        Ok(!self.git_ok(root, &["status", "--porcelain", "--untracked-files=no"])?.text().trim().is_empty())
    }

    /// Whether a checkout that ended well, saying `complaint`, left the
    /// working tree at `root` other than it was to make it: git said it could
    /// not write or remove a file ([`kept_from`]; one left behind is tracked no
    /// more, and no change), or a file is missing, or no file.
    ///
    /// One that only reads as changed is no fault of the checkout: so does a
    /// file whose line endings its repository's attributes would have
    /// otherwise, however well it was checked out. Submodules are not looked
    /// at: a checkout leaves each as it was.
    fn left_undone(&self, root: &Path, complaint: &str) -> Result<bool, String> {
        if kept_from(complaint) {
            return Ok(true);
        }
        let status = self.git_ok(root, &["status", "--porcelain", "--untracked-files=no", "--ignore-submodules=all"])?.text();
        Ok(status.lines().any(|line| !line.starts_with(" M")))
    }

    // ------------------------------------------------------------- export

    /// Bundles a branch's commits since its base into `req.out`, and says
    /// what it holds. Refused for a branch with no commits past its base,
    /// or a bundle larger than `req.max_bytes` (removed then).
    pub fn export(&self, req: &ExportRequest<'_>) -> Result<GitExportInfo, String> {
        if let Some(branch) = req.branch {
            check_git_ref_name(branch)?;
        }
        if let Some(base) = req.base {
            check_git_ref_name(base).map_err(|why| why.replace("branch name", "base"))?;
        }
        if let Some(commit) = req.commit {
            check_commit_sha(commit)?;
            if req.branch.is_none() {
                return Err("a commit is bundled as a `branch`: name it".into());
            }
        }
        let repo = self.repo_info(req.folder)?;
        let root = repo.root.as_path();
        let branch = match req.branch {
            Some(branch) => branch.strip_prefix("refs/heads/").unwrap_or(branch).to_owned(),
            None => {
                let ran = self.git(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
                if !ran.ok {
                    return Err("HEAD is detached here: name the `branch` to publish".into());
                }
                ran.line()
            }
        };
        check_git_ref_name(&branch)?;
        let head = match req.commit {
            Some(commit) if self.has_commit(root, commit) => commit.to_owned(),
            Some(commit) => return Err(self.or_late(format!("the commit {commit} is not held here"))),
            None => self.resolve(root, &format!("refs/heads/{branch}")).ok_or_else(|| self.or_late(format!("there is no branch `{branch}` here")))?,
        };
        let (base_commit, base_ref) = self.base_of(root, &branch, &head, req.base)?;
        let count: u64 = self.git_ok(root, &["rev-list", "--count", &format!("{base_commit}..{head}")])?.line().parse().map_err(|_| "git rev-list --count said no number".to_owned())?;
        if count == 0 || head == base_commit {
            return Err(format!("`{branch}` has no commits past its base ({base_ref} at {}): commit first", &base_commit[..12]));
        }
        let _ = std::fs::remove_file(req.out);
        // Written in a folder of its own, all of ours git may write (and read)
        // for it: beside it are the bundles of others.
        let room = Scratch(req.out.parent().ok_or("a bundle is written in a folder")?.join(unique_name(DETACHED_SCRATCH_PREFIX)));
        private_dir(&room.0)?;
        let bundle = room.0.join("bundle");
        // No reachability bitmap (see `BUNDLE_NO_BITMAPS`): a publisher
        // checkout repacked with one would otherwise bundle a pack a
        // receiver holding the base alone cannot index or connect.
        let settings = bundle_settings(req.max_bytes);
        let made = match req.commit {
            Some(commit) => self.bundle_detached(root, &branch, commit, &base_commit, &room.0, &bundle, settings),
            None => self.writing(&room.0)?.git(root, &[settings, &["bundle", "create", &bundle.to_string_lossy(), &format!("refs/heads/{branch}"), &format!("^{base_commit}")]].concat()),
        };
        let made = made?;
        if !made.ok {
            return Err(format!("git bundle create failed: {}", said(&made.stderr)));
        }
        std::fs::rename(&bundle, req.out).map_err(|e| format!("the bundle: {e}"))?;
        drop(room);
        // Of no use to anyone unless all that is said with it is told too.
        let mut kept = Unkept(Some(req.out));
        let bytes = std::fs::metadata(req.out).map(|m| m.len()).map_err(|e| format!("the bundle: {e}"))?;
        if bytes > req.max_bytes {
            return Err(format!("the bundle of `{branch}` is {} MiB, past the {} MiB a handoff carries: publish fewer or smaller commits", bytes.div_ceil(1 << 20), req.max_bytes >> 20));
        }
        // (Up to a gigabyte read, for nothing once the time is up.)
        self.in_time()?;
        let bundle_sha256 = sha256_file(req.out)?;
        let range = format!("{base_commit}..{head}");
        let subjects = self.git_ok(root, &["log", "--format=%s", "-n", &GIT_HANDOFF_SUBJECTS_MOST.to_string(), &range])?.text().lines().map(|s| s.chars().take(200).collect()).collect();
        let files_changed = self.git_ok(root, &["diff", "--name-only", "--no-renames", &base_commit, &head])?.text().lines().take(GIT_HANDOFF_FILES_MOST).map(str::to_owned).collect();
        let info = GitExportInfo {
            branch,
            commit: head,
            base_commit,
            base_ref,
            origin_url: self.origin_url(root),
            commit_count: count,
            subjects,
            files_changed,
            // (One that cannot be told is not said to be clean.)
            dirty: !req.skip_dirty && self.dirty(root).unwrap_or(true),
            is_shallow: repo.is_shallow,
            bundle_bytes: bytes,
            bundle_sha256,
        };
        // An `origin` not asked for in time would read as none.
        if self.out_of_time() {
            return Err("the bundle was made, but the time for all of it together was up before what it holds was told".into());
        }
        kept.0 = None;
        Ok(info)
    }

    /// Bundles `commit` as `refs/heads/<branch>` past `base` into `out`, from
    /// a bare repository made for it in `room` (a folder of ours, `out` in it)
    /// that borrows the objects at `root` (and its shallow boundary) and holds
    /// that one ref: nothing is written in the repository itself. git is set
    /// to `settings` ([`bundle_settings`]) for it.
    #[allow(clippy::too_many_arguments)]
    fn bundle_detached(&self, root: &Path, branch: &str, commit: &str, base: &str, room: &Path, out: &Path, settings: &[&str]) -> Result<Ran, String> {
        // (Both of the one repository.)
        let common = pill_git_confine::common_folder(root, self.within.as_deref())?;
        // (Looked at here too: git goes on to what those borrow, and only one
        // that is kept in what it reads is kept from that.)
        pill_git_confine::borrows_none(&common)?;
        let objects = common.inner(OsStr::new("objects")).map_err(|e| format!("the repository's objects: {e}"))?;
        let borrowed = objects.path().to_str().filter(|path| !path.contains('\n')).ok_or("the repository's objects are in a folder Git cannot borrow from")?.to_owned();
        let bare = room.join("bare");
        private_dir(&bare)?;
        // (It is ours, and in no thread's folder.)
        let ours = Git { within: None, reading: false, ..self.clone() };
        // (A newer git, 2.55 for one, runs the user's `reference-transaction`
        // hook for the `HEAD` it makes.)
        ours.git_ok(&bare, &["-c", "core.hooksPath=/dev/null", "init", "--quiet", "--bare", "--template="])?;
        std::fs::create_dir_all(bare.join("objects/info")).map_err(|e| format!("{}: {e}", bare.display()))?;
        write_private(&bare.join("objects/info/alternates"), format!("{borrowed}\n").as_bytes(), 0o600)?;
        if let Some(shallow) = Git::shallow_in(&common)? {
            write_private(&bare.join("shallow"), &shallow, 0o600)?;
        }
        let name = format!("refs/heads/{branch}");
        // git goes to those objects by their path: kept, where it is to be, to
        // the folder they are in now.
        let ours = Git { borrows: self.within.is_some().then(|| Arc::new(objects)), ..ours.writing(room)? };
        // By no one's config but its own, which is ours: none of the user's
        // hooks (`reference-transaction`) for it. (It borrows objects, which a
        // repository of someone else's may not.)
        let env = [("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_GLOBAL", "/dev/null")].map(|(var, value)| (OsString::from(var), OsString::from(value)));
        let own = |args: &[&str]| ours.run(Some(&bare), &os(&[&["-c", NO_MULTI_PACK_INDEX], args].concat()), Input::Null, Output::Capture, &env, true);
        let made = own(&["-c", NO_HOOKS, "update-ref", &name, commit])?;
        if !made.ok {
            return Err(format!("git update-ref failed: {}", said(&made.stderr)));
        }
        own(&[settings, &["bundle", "create", &out.to_string_lossy(), &name, &format!("^{base}")]].concat())
    }

    // --------------------------------------------------- checkpoint list

    /// Every local branch of the repository `folder` is in, and every
    /// working tree's detached HEAD, with commits its origin lacks: what a
    /// checkpoint keeps, those checked out first, then the newest. Read
    /// only.
    ///
    /// On origin is reached from a `refs/remotes/origin/*`, or at a shallow
    /// boundary (a commit only a fetch cuts there). With no such ref, a
    /// branch past its base ([`Git::base_of`]) is listed. A detached HEAD a
    /// local branch reaches is that branch's.
    ///
    /// Nothing outside `own` (the thread's own folder) is looked in: a
    /// working tree there is listed by the refs and HEAD kept in the
    /// repository itself, said clean; a repository whose Git folder is
    /// itself outside has the HEAD of `folder` listed alone.
    ///
    /// A branch whose history is damaged is left out by name, the others
    /// listed all the same; the list is said partial where one cannot even
    /// be named, or where what they are measured from is damaged in part
    /// (one listed may be on origin already).
    pub fn list_checkpoint_candidates(&self, folder: &Path, own: &Path) -> Result<CheckpointCandidates, String> {
        struct Found {
            branch: String,
            commit: String,
            at: i64,
            checked_out: Option<PathBuf>,
            detached: bool,
        }
        let own = own.canonicalize().map_err(|e| format!("{}: {e}", own.display()))?;
        let root = self.repo_info(folder)?.root;
        let common = self.common_dir(&root)?.or_else(|| self.git_common_dir(&root)).and_then(|dir| dir.canonicalize().ok()).ok_or("the repository's Git folder was not found")?;
        let whole = common.starts_with(&own);
        let trees = if whole {
            parse_worktrees(&self.git_ok(&root, &["worktree", "list", "--porcelain"])?.text())
        } else {
            let branch = self.git(&root, &["symbolic-ref", "--quiet", "HEAD"])?;
            let branch = branch.ok.then(|| branch.line().strip_prefix("refs/heads/").map(str::to_owned)).flatten();
            self.resolve(&root, "HEAD").map(|head| Worktree { path: root.clone(), head, branch }).into_iter().collect()
        };
        let mut listed = CheckpointCandidates { origin_url: self.origin_url(&root), ..CheckpointCandidates::default() };
        // A HEAD that names no commit held here: unborn, or damaged.
        listed.partial = !whole && trees.is_empty();
        let mut found: Vec<Found> = Vec::new();
        let mut names: HashSet<String> = HashSet::new();
        // Each with a branch it is the tip of.
        let mut tips: BTreeMap<String, String> = BTreeMap::new();
        // Its commits' dates are read below, one that is damaged apart: here
        // one missing would fail them all.
        let refs = self.git_ok(&root, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads/"])?;
        // A ref whose file is unreadable is left out with a warning alone.
        listed.partial |= !refs.stderr.trim().is_empty();
        for line in refs.text().lines() {
            let Some((name, commit)) = line.split_once(' ').and_then(|(name, commit)| Some((name.strip_prefix("refs/heads/")?, commit))) else { continue };
            names.insert(name.to_owned());
            if check_commit_sha(commit).is_err() {
                listed.partial = true;
                continue;
            }
            let checked_out = trees.iter().find(|tree| tree.branch.as_deref() == Some(name)).map(|tree| tree.path.clone());
            if !whole && checked_out.is_none() {
                continue;
            }
            tips.entry(commit.to_owned()).or_insert_with(|| name.to_owned());
            // A name Pill never hands to Git is one no export takes.
            if check_git_ref_name(name).is_err() {
                listed.partial = true;
                continue;
            }
            found.push(Found { branch: name.to_owned(), commit: commit.to_owned(), at: 0, checked_out, detached: false });
        }
        let has_origin = !self.git_ok(&root, &["for-each-ref", "--count=1", "--format=%(refname)", "refs/remotes/origin/"])?.text().trim().is_empty();
        let mut cuts: Vec<String> = self.shallow_roots(&root)?.into_iter().take(SHALLOW_LINES_MOST).collect();
        // With no origin each is measured from its base below: only looked
        // at here, its history not walked.
        let walked = if has_origin { self.not_reached(&root, &tips, &cuts, Known::Origin)? } else { self.not_reached(&root, &tips, &[], Known::Itself)? };
        listed.partial |= walked.unsure;
        found.retain_mut(|f| {
            if walked.damaged.contains(&f.commit) {
                listed.leave_out(&f.branch);
            }
            walked.past.get(&f.commit).is_some_and(|at| {
                f.at = *at;
                true
            })
        });
        let loose: BTreeMap<String, &Worktree> = trees.iter().rev().filter(|tree| tree.branch.is_none()).map(|tree| (tree.head.clone(), tree)).collect();
        if !loose.is_empty() {
            if whole {
                cuts.extend(tips.into_keys().filter(|tip| !walked.damaged.contains(tip)));
            }
            let mut named: BTreeMap<String, String> = BTreeMap::new();
            for commit in loose.keys() {
                let name = detached_name(commit, &names);
                check_git_ref_name(&name)?;
                names.insert(name.clone());
                named.insert(commit.clone(), name);
            }
            let walked = self.not_reached(&root, &named, &cuts, if has_origin { Known::Origin } else { Known::Nothing })?;
            listed.partial |= walked.unsure;
            for (commit, tree) in loose {
                let Some(branch) = named.remove(&commit) else { continue };
                if walked.damaged.contains(&commit) {
                    listed.leave_out(&branch);
                } else if let Some(at) = walked.past.get(&commit) {
                    found.push(Found { branch, at: *at, checked_out: Some(tree.path.clone()), detached: true, commit });
                }
            }
        }
        found.sort_by(|a, b| b.checked_out.is_some().cmp(&a.checked_out.is_some()).then(b.at.cmp(&a.at)).then_with(|| a.branch.cmp(&b.branch)));
        let until = Instant::now() + CHECKPOINT_DIRTY_WAIT;
        for f in found {
            let base = if listed.branches.len() < GIT_CHECKPOINT_BRANCHES_MOST { Some(self.base_of(&root, &f.branch, &f.commit, None)) } else { None };
            // (None is left out for want of time: then nothing is listed.)
            self.in_time()?;
            match base {
                Some(Ok((base_commit, _))) => {
                    let dirty = f.checked_out.is_some_and(|path| self.dirty_inside(&path, &own, &common, until));
                    listed.branches.push(GitCheckpointBranch { branch: f.branch, commit: f.commit, base_commit, detached: f.detached, dirty });
                }
                // With no origin to be past, a branch level with its base
                // has nothing to keep.
                Some(Err(why)) if !has_origin && why.contains("has no commits past its base") => {}
                _ => listed.leave_out(&f.branch),
            }
        }
        // An `origin`, a HEAD or a change not looked for in time would read as
        // none.
        self.in_time()?;
        Ok(listed)
    }

    /// Of `tips` (each with a name to measure it by), those reached neither
    /// from `known` nor from `cuts`, and those whose history cannot be read
    /// (a commit missing or corrupt), told apart so that one never hides
    /// the others. What they are measured from damaged below its own tips
    /// is found apart too ([`Git::measure_apart`]); refused when one of
    /// those tips itself cannot be read.
    fn not_reached(&self, root: &Path, tips: &BTreeMap<String, String>, cuts: &[String], known: Known) -> Result<Walked, String> {
        let mut walked = Walked::default();
        if tips.is_empty() {
            return Ok(walked);
        }
        // A tip not held is passed over by the walk itself, as if reached.
        let lines: String = tips.keys().map(|tip| format!("{tip}\n")).collect();
        let ran = self.run(Some(root), &os(&["cat-file", "--batch-check=%(objectname) %(objecttype)"]), Input::Bytes(lines.into_bytes()), Output::Capture, &[], false)?;
        if !ran.ok {
            return Err(format!("git cat-file failed: {}", said(&ran.stderr)));
        }
        let held: HashSet<String> = ran.text().lines().filter_map(|line| line.strip_suffix(" commit")).map(str::to_owned).collect();
        let (whole, gone): (Vec<&String>, Vec<&String>) = tips.keys().partition(|tip| held.contains(*tip));
        walked.damaged.extend(gone.into_iter().cloned());
        let excluded: String = cuts.iter().map(|cut| format!("^{cut}\n")).collect();
        // A cut or a ref whose commit is not held is passed over.
        let mut args = vec!["rev-list", "--timestamp", "--ignore-missing", "--stdin", "--not"];
        args.extend_from_slice(known.args());
        let walk = |some: &[&String]| {
            let input = some.iter().map(|tip| format!("{tip}\n")).collect::<String>() + &excluded;
            self.run(Some(root), &os(&args), Input::Bytes(input.into_bytes()), Output::Capture, &[], false)
        };
        // All at once; when that fails, by halves down to those it fails for.
        let mut shared_read = false;
        let mut suspects: Vec<&String> = Vec::new();
        let mut left: Vec<&[&String]> = vec![whole.as_slice()];
        while let Some(some) = left.pop().filter(|some| !some.is_empty()) {
            let ran = walk(some)?;
            if ran.ok {
                walked.past.extend(ran.text().lines().filter_map(|line| line.split_once(' ')).filter(|(_, sha)| tips.contains_key(*sha)).map(|(at, sha)| (sha.to_owned(), at.parse().unwrap_or(0))));
                continue;
            }
            if !std::mem::replace(&mut shared_read, true) && !walk(&[])?.ok {
                // It would fail for each of them.
                let mut args = vec!["rev-list", "--no-walk", "--ignore-missing", "--stdin"];
                args.extend_from_slice(known.args());
                let input: String = cuts.iter().map(|cut| format!("{cut}\n")).collect();
                let shared = self.run(Some(root), &os(&args), Input::Bytes(input.into_bytes()), Output::Capture, &[], false)?;
                if !shared.ok {
                    return Err(format!("git rev-list failed: {}", said(&shared.stderr)));
                }
                suspects.extend(some.iter().chain(left.drain(..).flatten()).copied());
                break;
            }
            match some {
                [one] => suspects.push(one),
                _ => {
                    let (first, second) = some.split_at(some.len() / 2);
                    left.extend([second, first]);
                }
            }
        }
        if known == Known::Itself {
            walked.damaged.extend(suspects.into_iter().cloned());
        } else if !suspects.is_empty() {
            self.measure_apart(root, tips, &suspects, cuts, known, &mut walked)?;
        }
        Ok(walked)
    }

    /// Tells the `suspects` of [`Git::not_reached`], whose walk failed,
    /// whose own history past their base ([`Git::base_of`]) reads from
    /// those damaged: the first are measured from each cut and origin ref
    /// whose history reads, and said unsure where one does not.
    fn measure_apart(&self, root: &Path, tips: &BTreeMap<String, String>, suspects: &[&String], cuts: &[String], known: Known, walked: &mut Walked) -> Result<(), String> {
        let mut from: BTreeSet<String> = cuts.iter().cloned().collect();
        if known == Known::Origin {
            from.extend(self.git_ok(root, &["for-each-ref", "--format=%(objectname)", "refs/remotes/origin/"])?.text().lines().filter(|sha| check_commit_sha(sha).is_ok()).map(str::to_owned));
        }
        // One that is itself what they are measured from is reached, however
        // damaged below; so is one origin's own history comes to before it
        // meets the damage: git names each commit on its way down, with its
        // parents, and dies only then.
        let mut reached: HashSet<String> = suspects.iter().filter(|tip| from.contains(**tip)).map(|tip| (*tip).clone()).collect();
        if known == Known::Origin {
            let ran = self.git(root, &["rev-list", "--parents", "--ignore-missing", "-n", ORIGIN_COMMITS_LOOKED_MOST, "--remotes=origin"])?;
            reached.extend(ran.text().split_whitespace().filter(|sha| tips.contains_key(*sha)).map(str::to_owned));
        }
        let suspects: Vec<&String> = suspects.iter().copied().filter(|tip| !reached.contains(*tip)).collect();
        let mut from: Vec<String> = from.into_iter().collect();
        let mut splits = 0;
        for tip in suspects {
            // The time of `tip` when it is past `base` and `group`, none
            // when reached; no answer when one of them cannot be read.
            let past = |base: Option<&String>, group: &[String]| -> Result<Option<Option<i64>>, String> {
                let input: String = std::iter::once(format!("{tip}\n")).chain(base.into_iter().chain(group).map(|sha| format!("^{sha}\n"))).collect();
                let ran = self.run(Some(root), &os(&["rev-list", "--timestamp", "--ignore-missing", "--stdin"]), Input::Bytes(input.into_bytes()), Output::Capture, &[], false)?;
                Ok(ran.ok.then(|| ran.text().lines().filter_map(|line| line.split_once(' ')).find(|(_, sha)| sha == tip).map(|(at, _)| at.parse().unwrap_or(0))))
            };
            let (base, at) = match self.base_of(root, &tips[tip], tip, None) {
                Ok((base, _)) => {
                    let range = self.git(root, &["rev-list", "--timestamp", &format!("{base}..{tip}")])?;
                    let at = range.text().lines().filter_map(|line| line.split_once(' ')).find(|(_, sha)| sha == tip).map(|(at, _)| at.parse().unwrap_or(0));
                    match at.filter(|_| range.ok) {
                        Some(at) => (Some(base), Some(at)),
                        None => {
                            walked.damaged.insert(tip.clone());
                            continue;
                        }
                    }
                }
                // It is an ancestor of that base, one of origin's own.
                Err(why) if why.contains("has no commits past its base (origin/") => continue,
                // It reads down to that base, which reaches it.
                Err(why) if why.contains("has no commits past its base") => (None, None),
                Err(_) => {
                    walked.damaged.insert(tip.clone());
                    continue;
                }
            };
            let mut reached = false;
            let mut unread: HashSet<String> = HashSet::new();
            let mut groups: Vec<&[String]> = vec![from.as_slice()];
            while let Some(group) = groups.pop().filter(|_| !reached) {
                match past(base.as_ref(), group)? {
                    Some(at) => reached = at.is_none(),
                    None => {
                        walked.unsure = true;
                        if let [one] = group {
                            unread.insert(one.clone());
                        } else if splits < ISOLATE_SPLITS_MOST && !group.is_empty() {
                            splits += 1;
                            let (first, second) = group.split_at(group.len() / 2);
                            groups.extend([second, first]);
                        }
                    }
                }
            }
            if !reached {
                match at {
                    Some(at) => {
                        walked.past.insert(tip.clone(), at);
                    }
                    None => {
                        walked.damaged.insert(tip.clone());
                    }
                }
            }
            // Never asked of the next.
            from.retain(|sha| !unread.contains(sha));
        }
        Ok(())
    }

    /// Whether the working tree at `path` has changes not committed, by
    /// `until`. False for one outside `own` once every link is followed,
    /// not there, or no longer of the repository whose Git folder is
    /// `common`: none is looked in. One git cannot tell in that time is not
    /// said to be clean.
    fn dirty_inside(&self, path: &Path, own: &Path, common: &Path, until: Instant) -> bool {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        let Some(real) = path.canonicalize().ok().filter(|real| real.starts_with(own) && real.is_dir()) else { return false };
        let git = self.clone().with_wait(left);
        let of = git.common_dir(&real).ok().flatten().or_else(|| git.git_common_dir(&real)).and_then(|dir| dir.canonicalize().ok());
        of.as_deref() == Some(common) && git.dirty(&real).unwrap_or_else(|_| Instant::now() < until)
    }

    /// Where a branch is measured from: the merge base with `base` when
    /// given; else with the first of `origin/HEAD`, `origin/main`,
    /// `origin/master`, `main`, `master` that has one short of the head;
    /// else the shallow root under the head.
    fn base_of(&self, root: &Path, branch: &str, head: &str, base: Option<&str>) -> Result<(String, String), String> {
        if let Some(base) = base {
            let at = self.resolve(root, base).ok_or_else(|| self.or_late(format!("`{base}` names no commit here")))?;
            let merge = self.merge_base(root, &at, head).ok_or_else(|| self.or_late(format!("`{branch}` and `{base}` share no history here")))?;
            return Ok((merge, base.to_owned()));
        }
        let own = format!("refs/heads/{branch}");
        // A base the branch is not past: said as such if nothing better is found.
        let mut level: Option<String> = None;
        let candidates = [("origin/HEAD", "refs/remotes/origin/HEAD"), ("origin/main", "refs/remotes/origin/main"), ("origin/master", "refs/remotes/origin/master"), ("main", "refs/heads/main"), ("master", "refs/heads/master")];
        for (label, name) in candidates {
            if name == own {
                continue;
            }
            let Some(at) = self.resolve(root, name) else { continue };
            match self.merge_base(root, &at, head) {
                Some(merge) if merge != head => return Ok((merge, label.to_owned())),
                Some(_) => level = level.or_else(|| Some(label.to_owned())),
                None => {}
            }
        }
        for shallow in self.shallow_roots(root)? {
            if shallow != head && self.is_ancestor(root, &shallow, head) {
                return Ok((shallow, "shallow".to_owned()));
            }
        }
        // (A base not looked for in time is not one that is not there.)
        self.in_time()?;
        if let Some(label) = level {
            return Err(format!("`{branch}` has no commits past its base ({label}): commit first"));
        }
        Err(format!("found nothing `{branch}` is measured from (no origin/main, main or shallow root under it): give `base`"))
    }

    // --------------------------------------------------------- base check

    /// Whether the repository at `folder` holds `base_commit`, and what
    /// else the hub needs to bridge it when not.
    pub fn check_base(&self, folder: &Path, base_commit: &str) -> Result<BaseCheck, String> {
        self.check_prerequisites(folder, base_commit, &[])
    }

    /// [`Git::check_base`], and which of a bundle's `prerequisites` (its
    /// header's `-<sha>` lines, at most [`GIT_HANDOFF_PREREQUISITES_MOST`])
    /// the repository lacks as connected commits: a bundle may need commits
    /// older than, or beside, its base (a merge's second parent), and the
    /// hub bridges every one missing, not the base alone.
    ///
    /// Asked of the all-zero commit ([`ZERO_OID`]) and no prerequisite, the
    /// caller wants only which repository this is: its root, `origin` and
    /// whether it is shallow are said, and its history is not walked.
    pub fn check_prerequisites(&self, folder: &Path, base_commit: &str, prerequisites: &[String]) -> Result<BaseCheck, String> {
        check_commit_sha(base_commit)?;
        let wanted = checked_prerequisites(prerequisites)?;
        let repo = self.repo_info(folder)?;
        if base_commit == ZERO_OID && wanted.is_empty() {
            let checked = BaseCheck {
                has_base: false,
                head_commit: None,
                is_shallow: repo.is_shallow,
                shallow_roots: Vec::new(),
                known_commits: Vec::new(),
                missing_prerequisites: Vec::new(),
                origin_url: self.origin_url(&repo.root),
                root_dir: repo.root.to_string_lossy().into_owned(),
            };
            self.in_time()?;
            return Ok(checked);
        }
        // Only boundary commits the repository can walk are said to be
        // held: one an interrupted bridge or a hand edit left in
        // `.git/shallow` without its objects is bridged again, never
        // counted on. Each is a few git runs: no more are asked than are
        // said, and a boundary file of stray lines is read only so far.
        let boundary = unique(&self.shallow_roots(&repo.root)?);
        let roots: Vec<String> = boundary.iter().take(SHALLOW_LINES_MOST).filter(|sha| self.has_connected_commit(&repo.root, sha)).take(GIT_HANDOFF_SHALLOW_ROOTS_MOST).cloned().collect();
        let head_commit = self.resolve(&repo.root, "HEAD");
        let has_base = self.has_connected_commit(&repo.root, base_commit);
        let missing_prerequisites = wanted.into_iter().filter(|sha| if sha == base_commit { !has_base } else { !self.has_connected_commit(&repo.root, sha) }).collect();
        // A repository with no commit at all (a fresh `git init`) has no
        // history to keep whole: it is bridged as a shallow one, from
        // nothing.
        let empty_repo = !repo.is_shallow && head_commit.is_none() && self.is_empty_repo(&repo.root)?;
        let is_shallow = repo.is_shallow || empty_repo;
        let checked = BaseCheck {
            has_base,
            // With a boundary commit left unsaid, the hub would take what lies
            // under it for held: then nothing above the boundary is said.
            known_commits: if empty_repo || (is_shallow && roots.len() < boundary.len()) {
                Vec::new()
            } else if is_shallow {
                self.known_above_boundary(&repo.root, head_commit.as_deref())
            } else {
                self.known_commits(&repo.root, head_commit.as_deref())?
            },
            missing_prerequisites,
            head_commit,
            is_shallow,
            shallow_roots: roots,
            origin_url: self.origin_url(&repo.root),
            root_dir: repo.root.to_string_lossy().into_owned(),
        };
        // (What was not looked for in time would read as not held.)
        self.in_time()?;
        Ok(checked)
    }

    /// Whether the repository holds `sha` as a commit it can walk: the
    /// commit, its tree, and its parents (or its being a shallow root). A
    /// commit an interrupted bridge left disconnected (its pack in, its
    /// shallow boundary not) reads as missing, so it is bridged again.
    pub fn has_connected_commit(&self, dir: &Path, sha: &str) -> bool {
        self.has_commit(dir, sha)
            && self.git(dir, &["cat-file", "-e", &format!("{sha}^{{tree}}")]).is_ok_and(|ran| ran.ok)
            && self.git(dir, &["rev-list", "-n", "2", sha]).is_ok_and(|ran| ran.ok && ran.stderr.trim().is_empty())
    }

    /// [`Git::known_commits`] of a shallow checkout, as the hub leaves what
    /// they reach out of what it sends: a ref left on a commit it cannot walk
    /// is passed over, as such a boundary commit is, and none is said unless
    /// every commit from the others down to its boundary is there.
    fn known_above_boundary(&self, root: &Path, head: Option<&str>) -> Vec<String> {
        let mut known = self.known_commits(root, head).unwrap_or_default();
        known.retain(|sha| self.has_connected_commit(root, sha));
        if known.is_empty() {
            return known;
        }
        let walk: Vec<&str> = ["rev-list", "--count"].into_iter().chain(known.iter().map(String::as_str)).collect();
        if self.git(root, &walk).is_ok_and(|ran| ran.ok && ran.stderr.trim().is_empty()) {
            known
        } else {
            Vec::new()
        }
    }

    /// The commits a checkout shares with origin, at most
    /// [`KNOWN_COMMITS_MOST`]: first where its HEAD meets `origin/HEAD` (or
    /// the newest of `refs/remotes/origin/*`), then by turns, newest first,
    /// the tips of `refs/remotes/origin/*` (`origin/HEAD`'s before the
    /// rest) and the commits `git_fetch` landed on its own refs
    /// (`refs/pill/handoffs/commits/*`, `refs/pill/handoffs/origin/*`), so
    /// that many of one never leave out the other. The rest of
    /// `refs/pill/handoffs/` holds handoffs, which origin may lack: never
    /// named.
    fn known_commits(&self, root: &Path, head: Option<&str>) -> Result<Vec<String>, String> {
        let tips = |under: &[&str]| -> Result<Vec<String>, String> {
            let mut args = vec!["for-each-ref", "--sort=-committerdate", "--format=%(if:equals=commit)%(objecttype)%(then)%(objectname)%(end)"];
            args.extend_from_slice(under);
            Ok(self.git_ok(root, &args)?.text().lines().map(str::trim).filter(|sha| check_commit_sha(sha).is_ok()).map(str::to_owned).collect())
        };
        let mut origin = tips(&["refs/remotes/origin/"])?;
        let fetched = tips(&["refs/pill/handoffs/commits/", "refs/pill/handoffs/origin/"])?;
        if let Some(default) = self.resolve(root, "refs/remotes/origin/HEAD") {
            origin.insert(0, default);
        }
        // Where HEAD meets origin is the likeliest shared commit: always
        // first, so a cut to the most never drops it.
        let meet = head.zip(origin.first()).and_then(|(head, tip)| self.merge_base(root, tip, head));
        let turns = (0..origin.len().max(fetched.len())).flat_map(|n| [origin.get(n), fetched.get(n)]).flatten().cloned();
        let mut known = unique(&meet.into_iter().chain(turns).collect::<Vec<_>>());
        known.truncate(KNOWN_COMMITS_MOST);
        Ok(known)
    }

    // -------------------------------------------------------------- apply

    /// Fetches a verified handoff bundle into the repository at
    /// `req.folder`, a bridge pack installed first when one comes, and
    /// checks its commit; checks it out when asked (never for a thread
    /// that only reads, nor over changes).
    ///
    /// A bundle from a shallow repository can carry commits whose own
    /// parents lie below its publisher's boundary: its header never names
    /// them, so they are bridged by no one. A shallow receiver (or one with
    /// no commit at all) whose fetch fails for them has them cut off as
    /// new shallow roots ([`Git::hidden_parent_cuts`]) and fetches again,
    /// its boundary put back as it was if that fails too. A full checkout
    /// is never made shallow: its failure is said as it is.
    ///
    /// A shallow receiver whose boundary cuts through the bundle's own
    /// history (an earlier handoff's base bridged alone, or a tip fetched
    /// before its parents) has that boundary deepened past it from the
    /// bundle's commits (`deepen_shallow_from_bundle`): `git fetch`
    /// alone never moves it, and skips the pack when the tip is held.
    pub fn apply(&self, req: &ApplyRequest<'_>) -> Result<Applied, String> {
        let checked = req.precheck()?;
        self.apply_prechecked(req, &checked)
    }

    /// [`Git::apply`] for a request [`ApplyRequest::precheck`] passed
    /// already (`checked` its own): its files are not hashed again.
    pub fn apply_prechecked(&self, req: &ApplyRequest<'_>, checked: &Prechecked) -> Result<Applied, String> {
        req.check_names()?;
        if !req.is_prechecked_by(checked) {
            return Err("the handoff's files are not the ones checked: nothing was fetched".into());
        }
        let repo = self.repo_info(req.folder)?;
        let root = repo.root.as_path();
        let current = self.git(root, &["symbolic-ref", "--quiet", "HEAD"])?.line();
        if current == req.target_ref {
            return Err(format!("`{}` is checked out here: fetch the handoff onto another ref (`ref_name`)", req.target_ref));
        }
        // Said before anything is fetched; [`pill_git_confine`] refuses it too.
        if let (true, Some(own)) = (req.checkout, &self.within) {
            pill_git_confine::may_check_out(root, own).map_err(|why| format!("a handoff is fetched here, never checked out (leave `checkout` off): {why}"))?;
        }
        if req.checkout && self.dirty(root)? {
            return Err("this working tree has changes: commit or stash them before a handoff is checked out".into());
        }
        // Whether this repository may be given shallow roots: a shallow one,
        // or one with no commit at all (a fresh `git init`), bridged from
        // nothing. Asked of git only when it matters: a full checkout's thin
        // bridge, or its fetch, never spawns the question.
        let mut can_shallow = repo.is_shallow;
        let mut bridged = false;
        if let Some(bridge) = &req.bridge {
            // A full checkout is never made shallow, whatever a bridge says.
            let moves_boundary = !bridge.new_shallow_roots.is_empty() || !bridge.drop_shallow_roots.is_empty();
            if moves_boundary && !can_shallow {
                if !self.is_empty_repo(root)? {
                    return Err("refused: this checkout is full and a bridge may not make it shallow; nothing was fetched".into());
                }
                can_shallow = true;
            }
            // The pack with the commits last: `rev-list --objects` lists
            // them before all else, so a split puts them in the first pack
            // ([`Git::pack_several`]). An install that ends midway then
            // leaves files no commit names, and the commits still read as
            // missing ([`Git::has_connected_commit`] looks for no file under
            // them), so asked again they are bridged again, whole. The
            // boundary moves once every pack is in.
            for BridgePackFile { pack, .. } in bridge.packs().rev() {
                let ran = self.run(Some(root), &os(&["index-pack", "--stdin", "--fix-thin"]), Input::File(pack), Output::Capture, &[], false)?;
                if !ran.ok {
                    return Err(format!("the bridge pack could not be installed: {}", said(&ran.stderr)));
                }
            }
            let new_roots = self.roots_not_held_below(root, bridge.new_shallow_roots);
            // One git had no time to judge is kept, and would cut off history
            // that is held: the boundary is left as it is.
            if self.out_of_time() {
                return Err("the bridge was installed, but the time for all of it together was up before the handoff was fetched".into());
            }
            self.move_shallow(root, &new_roots, bridge.drop_shallow_roots)?;
            bridged = true;
        }
        let bundle = req.bundle.to_string_lossy();
        let reads_bundle = self.reading_file(req.bundle)?;
        let verified = reads_bundle.git(root, &["bundle", "verify", &bundle])?;
        if !verified.ok {
            return Err(format!("the bundle does not fit this repository: {}", said(&verified.stderr)));
        }
        let heads = reads_bundle.git_ok(root, &["bundle", "list-heads", &bundle])?.text();
        let wanted = format!("refs/heads/{}", req.branch);
        let carried = heads.lines().filter_map(|line| line.split_once(' ')).find(|(_, name)| name.trim() == wanted).map(|(sha, _)| sha.trim().to_owned());
        match carried {
            Some(sha) if sha == req.expected_commit => {}
            Some(sha) => return Err(format!("the bundle carries `{}` at {}, not {}", req.branch, &sha[..sha.len().min(12)], &req.expected_commit[..12])),
            None => return Err(format!("the bundle does not carry `{}`", req.branch)),
        }
        // A handoff ref is the publisher's to move (a fix round may rewrite
        // it), and a remote-tracking ref is origin's, as `git fetch` moves
        // one; a branch of the receiver's own only ever fast-forwards, and a
        // tag it holds is never moved (`git fetch` refuses to clobber it).
        let force = if req.target_ref.starts_with(GIT_HANDOFF_REF_PREFIX) || req.target_ref.starts_with("refs/remotes/") { "+" } else { "" };
        let refspec = format!("{force}{wanted}:{}", req.target_ref);
        let fetched = self.fetch_bundle(root, req.bundle, &refspec)?;
        let mut just_cut: Vec<String> = Vec::new();
        if !fetched.ok {
            let failed = format!("the handoff could not be fetched: {}", said(&fetched.stderr));
            if !can_shallow && !bridged {
                can_shallow = self.is_empty_repo(root)?;
            }
            if !can_shallow {
                return Err(failed);
            }
            just_cut = self.fetch_past_hidden_parents(root, req, &refspec, failed)?;
        }
        let landed = self.last_look().resolve_told(root, req.target_ref).map_err(|why| format!("the handoff was fetched, but whether it is at `{}` could not be told: {why}", req.target_ref))?;
        let landed = landed.ok_or("the handoff ref is not there after the fetch")?;
        if landed != req.expected_commit {
            return Err(format!("`{}` is at {}, not the handoff's {}", req.target_ref, &landed[..12], &req.expected_commit[..12]));
        }
        // A full checkout has no boundary to deepen: never asked. The roots
        // just cut for hidden parents lack them: never deepened.
        if can_shallow {
            self.deepen_shallow_from_bundle(root, req.bundle, req.expected_commit, &just_cut).map_err(|why| format!("the handoff was fetched onto `{}`, but the shallow history under it could not be deepened: {why}", req.target_ref))?;
        }
        let mut checked_out = false;
        if req.checkout {
            let not_out = |why: String| format!("the handoff was fetched onto `{}` but could not be checked out: {why}", req.target_ref);
            let linked = self.within.as_deref().map_or(Ok(None), |within| Linked::at(root, within)).map_err(not_out)?;
            // Git changes a working tree file by file: one that was there
            // before is not begun on without the time to end it.
            let left = self.deadline.map(|until| until.saturating_duration_since(Instant::now())).filter(|left| !self.undone && *left < CHECKOUT_LEAST);
            if let Some(left) = left {
                return Err(not_out(format!("{} was left of the time for all of it together, and no checkout is begun with less than {}. The working tree is as it was: fetch again", seconds(left), seconds(CHECKOUT_LEAST))));
            }
            let cut_short = |why: String| not_out(if self.undone { why } else { format!("{why}. The working tree may be changed in part: `git status` says how") });
            // (No submodule is gone into, whatever any config asks for: the git
            // started there would run what that one's own config names.)
            let ran = match req.target_ref.strip_prefix("refs/heads/") {
                Some(short) => {
                    // The short name is a branch, never an option.
                    check_git_ref_name(short)?;
                    self.git(root, &["-c", NO_HOOKS, "checkout", "--quiet", "--no-recurse-submodules", short, "--"])
                }
                None => self.git(root, &["-c", NO_HOOKS, "checkout", "--quiet", "--no-recurse-submodules", "--detach", req.expected_commit, "--"]),
            };
            let ran = ran.map_err(cut_short)?;
            if !ran.ok {
                return Err(not_out(said(&ran.stderr)));
            }
            // git ends as if all went well where the system kept it from a
            // file: a link put in a folder's place led out of those it writes.
            let untold = |why: String| format!("the handoff was fetched onto `{}` and checked out, but whether all of it was could not be told: {why}", req.target_ref);
            let but_for_the_lock = linked.as_ref().and_then(|linked| linked.but_for_the_lock(&ran.stderr));
            let complaint = but_for_the_lock.as_deref().unwrap_or(&ran.stderr);
            if self.within.is_some() && self.last_look().left_undone(root, complaint).map_err(untold)? {
                let why = if complaint.trim().is_empty() { "files are missing".to_owned() } else { said(ran.told.as_deref().unwrap_or(complaint)) };
                let put_aside = complaint.lines().filter_map(|line| line.strip_prefix(NOT_STORED)).find(|id| check_commit_sha(id).is_ok());
                let hint = put_aside.map(|id| format!(". Changes a merge had put aside could not be stashed: `git stash apply {id}` brings them back")).unwrap_or_default();
                return Err(format!("the handoff was fetched onto `{}`, but its checkout is incomplete (`git status` says what is missing or changed): {why}{hint}", req.target_ref));
            }
            if let (Some(linked), Some(_)) = (&linked, &but_for_the_lock) {
                linked.end_under_way().map_err(|why| format!("the handoff was fetched onto `{}` and checked out, but what was under way there before could not be ended: {why}", req.target_ref))?;
            }
            checked_out = true;
        }
        // A full checkout is never made shallow: not asked again.
        let shallow = if can_shallow { self.last_look().shallow_roots(root).ok().map(|roots| !roots.is_empty()) } else { Some(false) };
        Ok(Applied { target_ref: req.target_ref.to_owned(), commit: landed, checked_out, bridged, root_dir: root.to_string_lossy().into_owned(), shallow })
    }

    /// Fetches `refspec` from a bundle (a file, which git fetches from only
    /// when told it may: `bundle` is a path of ours, never one the repository
    /// names): no hook run, no submodule fetched (one that fails after the ref
    /// moved would fail the fetch), and no `FETCH_HEAD` written, which git
    /// writes over as it is (a hard link put there leads to another file).
    fn fetch_bundle(&self, root: &Path, bundle: &Path, refspec: &str) -> Result<Ran, String> {
        self.reading_file(bundle)?.git(root, &["-c", NO_HOOKS, "-c", "protocol.file.allow=always", "fetch", "--no-tags", "--no-recurse-submodules", "--no-write-fetch-head", "--quiet", &bundle.to_string_lossy(), refspec])
    }

    /// After a fetch into a repository that may be shallow failed
    /// (`failed`, what it said): the bundle's commits whose parents neither
    /// it nor the repository holds are made new shallow roots, and the
    /// bundle fetched again. `failed` is said unchanged when there is
    /// nothing to cut (the fetch failed for another reason), and with why
    /// when the cut could not be worked out or made. When the fetch fails
    /// again, the boundary is put back as it was, unless the handoff's ref
    /// landed at its commit all the same, or git could not say whether it did:
    /// that commit needs the new roots, and without it they hide nothing held.
    /// Says the roots it put in when the fetch went through.
    fn fetch_past_hidden_parents(&self, root: &Path, req: &ApplyRequest<'_>, refspec: &str, failed: String) -> Result<Vec<String>, String> {
        let cuts = self.hidden_parent_cuts(root, req.bundle, req.expected_commit).map_err(|why| recovery_failed(&failed, &why))?;
        let held: HashSet<String> = self.shallow_roots(root).map_err(|why| recovery_failed(&failed, &why))?.into_iter().collect();
        let to_add: Vec<String> = cuts.into_iter().filter(|sha| !held.contains(sha)).collect();
        if to_add.is_empty() {
            return Err(failed);
        }
        self.move_shallow(root, &to_add, &[]).map_err(|why| recovery_failed(&failed, &why))?;
        let why = match self.fetch_bundle(root, req.bundle, refspec) {
            Ok(ran) if ran.ok => return Ok(to_add),
            Ok(ran) => format!("the handoff could not be fetched, even with the parents its publisher's shallow history left out cut off: {}", said(&ran.stderr)),
            Err(why) => why,
        };
        // (Asked though the time is up: the commit may have landed on them.)
        if self.last_look().resolve_told(root, req.target_ref).is_ok_and(|at| at.as_deref() != Some(req.expected_commit)) {
            // Only the roots put in are taken out: the boundary is as it was.
            let _ = self.move_shallow(root, &[], &to_add);
        }
        Err(why)
    }

    /// The commits of a bundle, reached from `tip` through its own commits
    /// (never past its prerequisites), that have a parent neither the
    /// bundle nor the repository at `root` holds: where its publisher's
    /// shallow history cut off. Read from the bundle's pack indexed into a
    /// private bare repository of its own (removed however it ends), its
    /// thin deltas resolved against `root`'s objects; nothing in `root` is
    /// written. Refused when the pack does not hold `tip`.
    ///
    /// The repository's own objects say whether it holds a parent, never a
    /// bundle commit: a failed fetch leaves the bundle's pack in it.
    pub fn hidden_parent_cuts(&self, root: &Path, bundle: &Path, tip: &str) -> Result<Vec<String>, String> {
        let BundlePack { prerequisites, commits, parents, .. } = self.inspect_bundle_pack(root, bundle, tip)?;
        // Which parents outside the bundle (and beside its prerequisites,
        // which `git bundle verify` found here) the repository holds.
        let outside: BTreeSet<&str> = parents.values().flatten().map(String::as_str).filter(|p| !commits.contains(*p) && !prerequisites.contains(*p)).collect();
        let held = self.commits_held(root, &outside)?;
        let mut cuts: BTreeSet<String> = BTreeSet::new();
        let mut seen: HashSet<&str> = HashSet::from([tip]);
        let mut queue: VecDeque<&str> = VecDeque::from([tip]);
        while let Some(c) = queue.pop_front() {
            for p in parents.get(c).into_iter().flatten() {
                if prerequisites.contains(p) {
                    continue;
                }
                if commits.contains(p) {
                    if seen.insert(p.as_str()) {
                        queue.push_back(p.as_str());
                    }
                } else if !held.contains(p.as_str()) {
                    cuts.insert(c.to_owned());
                }
            }
        }
        Ok(cuts.into_iter().collect())
    }

    /// After a bundle was fetched into the shallow repository at `root`
    /// (its ref at `tip`): every shallow root of `root` that is one of the
    /// bundle's own commits under `tip` (never a prerequisite, nor one of
    /// `skip`: the roots just cut for its hidden parents) is taken out of
    /// the boundary when the bundle carries the history under it, so
    /// `git merge-base` and `git log` walk past it. Those that the bundle's
    /// commits connect to its prerequisites, or to commits a ref or HEAD of
    /// `root` reaches, are dropped, and so is any lower root met on the way
    /// that is connected likewise; a commit on the way with a parent
    /// neither the bundle nor `root` holds so (its shallow publisher's own
    /// cut, or one `root` holds only off every ref, on a history that may
    /// be missing) becomes a new shallow root in its place. When `root` lacks any
    /// commit or tree of that way, or of a root on it that stays (a fetch
    /// skips the pack when its tip is held already), the bundle's pack is
    /// indexed into `root` first; the boundary moves only after, at once,
    /// and is left as it was when anything fails.
    ///
    /// Trusts the bundle's prerequisites as connected: only after
    /// `git bundle verify` found them in `root` ([`Git::apply`]). Any other
    /// parent outside the bundle counts only when a ref or HEAD reaches it
    /// ([`Git::reached_from_refs`]), as for a bridge's new roots: a commit
    /// off every ref can stand on a missing history however many commits
    /// down. Run after the fetch, so the handoff's own ref is among them:
    /// what it reaches above the boundary the fetch's connectivity check
    /// found whole.
    ///
    /// What is reached is judged once, before the boundary moves, and
    /// still holds after: (a) under every root dropped, the way down to
    /// those parents is walked and found held, commits and trees; (b) a new
    /// root lands only on a commit no ref reached before the move (a
    /// reached commit above the boundary has every parent outside the
    /// bundle reached too, so connected), so no walk that reached a parent
    /// before is cut short of it after. A parent outside the bundle can
    /// itself lie over one of the bundle's commits (a publisher cut at two
    /// commits, one over the other's descendant): neither of these needs
    /// it not to.
    ///
    /// Cheap when there is nothing to do: no boundary (a full checkout), or
    /// no root among the commits `tip` reaches past the prerequisites (one
    /// `git rev-list`), reads no pack.
    fn deepen_shallow_from_bundle(&self, root: &Path, bundle: &Path, tip: &str, skip: &[String]) -> Result<(), String> {
        check_commit_sha(tip)?;
        let roots = self.shallow_roots(root)?;
        let open: HashSet<&str> = roots.iter().map(String::as_str).filter(|s| !skip.iter().any(|k| k == s)).collect();
        if open.is_empty() {
            return Ok(());
        }
        // The roots `tip` reaches past the bundle's prerequisites: those
        // below a prerequisite are never the bundle's own commits.
        let (needs, _) = bundle_header(bundle)?;
        let mut args = vec!["rev-list", tip, "--not"];
        args.extend(needs.iter().map(String::as_str));
        let reached = self.git_ok(root, &args)?.text();
        let candidates: Vec<&str> = reached.lines().map(str::trim).filter_map(|c| open.get(c).copied()).collect();
        if candidates.is_empty() {
            return Ok(());
        }
        let BundlePack { prerequisites, commits, parents, offset, .. } = self.inspect_bundle_pack(root, bundle, tip)?;
        let no_parents: Vec<String> = Vec::new();
        let parents_of = |c: &str| parents.get(c).unwrap_or(&no_parents);
        // Parents outside the bundle that `root` holds walkable: its
        // prerequisites (`git bundle verify` found them), or any commit a
        // ref or HEAD reaches (one `cat-file`, one walk). A commit off every
        // ref is never counted on, however many commits under it are held;
        // nor any when git cannot say which it holds.
        let outside: BTreeSet<&str> = parents.values().flatten().map(String::as_str).filter(|p| !commits.contains(*p)).collect();
        let (trusted, others): (BTreeSet<&str>, BTreeSet<&str>) = outside.into_iter().partition(|p| prerequisites.contains(*p));
        let mut connected: HashSet<&str> = self.reached_from_refs(root, &self.commits_held(root, &others).unwrap_or_default());
        // (Nor said to be deepened when there was no time to ask.)
        self.in_time()?;
        connected.extend(trusted);
        // A bundle commit whose every parent the bundle or `root` holds.
        let droppable = |c: &str| !parents_of(c).is_empty() && parents_of(c).iter().all(|p| commits.contains(p) || connected.contains(p.as_str()));
        let mut to_drop: Vec<&str> = candidates.into_iter().filter(|s| commits.contains(*s) && droppable(s)).collect();
        if to_drop.is_empty() {
            return Ok(());
        }
        // The way under the roots dropped, through the bundle's commits,
        // down to its prerequisites, commits held connected, or a root that
        // stays; a lower root met on it that the bundle connects is dropped
        // too, and walked on from.
        let mut stays: HashSet<&str> = roots.iter().map(String::as_str).filter(|r| !to_drop.contains(r)).collect();
        let mut needed: BTreeSet<&str> = to_drop.iter().copied().collect();
        let mut queue: VecDeque<&str> = to_drop.iter().copied().collect();
        let mut to_add: Vec<String> = Vec::new();
        while let Some(c) = queue.pop_front() {
            if !to_drop.contains(&c) && parents_of(c).iter().any(|p| !commits.contains(p) && !connected.contains(p.as_str())) {
                // Its shallow publisher's own cut, or a parent held only off
                // every ref: a new root, walked no further.
                to_add.push(c.to_owned());
                continue;
            }
            for p in parents_of(c).iter().map(String::as_str) {
                if !commits.contains(p) {
                    continue;
                }
                if stays.contains(p) {
                    // A lower root: held whole either way, before the one
                    // above it goes.
                    needed.insert(p);
                    if droppable(p) {
                        stays.remove(p);
                        to_drop.push(p);
                        queue.push_back(p);
                    }
                } else if needed.insert(p) {
                    queue.push_back(p);
                }
            }
        }
        if !self.commits_and_trees_held(root, &needed)? {
            let ran = self.run(Some(root), &os(&["index-pack", "--stdin", "--fix-thin"]), Input::FileAt(bundle, offset), Output::Capture, &[], false)?;
            if !ran.ok {
                return Err(format!("the bundle's pack could not be installed: {}", said(&ran.stderr)));
            }
            if !self.commits_and_trees_held(root, &needed)? {
                return Err("the bundle's pack does not hold the history under its shallow root".into());
            }
        }
        let to_drop: Vec<String> = to_drop.into_iter().map(str::to_owned).collect();
        self.move_shallow(root, &to_add, &to_drop)
    }

    /// Whether the repository at `root` holds every one of `commits` and
    /// its tree, asked in one `cat-file --batch-check`.
    fn commits_and_trees_held(&self, root: &Path, commits: &BTreeSet<&str>) -> Result<bool, String> {
        if commits.is_empty() {
            return Ok(true);
        }
        let asked: String = commits.iter().map(|c| format!("{c}\n{c}^{{tree}}\n")).collect();
        let ran = self.run(Some(root), &os(&["cat-file", "--batch-check=%(objecttype)"]), Input::Bytes(asked.into_bytes()), Output::Capture, &[], false)?;
        if !ran.ok {
            return Err(format!("git cat-file failed: {}", said(&ran.stderr)));
        }
        let text = ran.text();
        let kinds: Vec<&str> = text.lines().map(str::trim).collect();
        Ok(kinds.len() == commits.len() * 2 && kinds.chunks(2).all(|pair| pair == ["commit", "tree"]))
    }

    /// What a bundle's pack holds, looked into without writing to `root`:
    /// its prerequisites (its header's `-<sha>` lines), its commits, each
    /// one's raw parents, and where its pack starts. The pack is indexed
    /// into a private bare repository of its own (removed however it
    /// ends), its thin deltas resolved against `root`'s objects. Refused
    /// when the pack does not hold `tip`.
    fn inspect_bundle_pack(&self, root: &Path, bundle: &Path, tip: &str) -> Result<BundlePack, String> {
        check_commit_sha(tip)?;
        let (needs, _) = bundle_header(bundle)?;
        let prerequisites: HashSet<String> = needs.into_iter().collect();
        let offset = bundle_pack_offset(bundle)?;
        let scratch = Scratch(std::env::temp_dir().join(unique_name("pill-gh-inspect-")));
        private_dir(&scratch.0)?;
        let made = self.run(None, &[OsString::from("init"), OsString::from("--bare"), OsString::from("--quiet"), scratch.0.as_os_str().to_owned()], Input::Null, Output::Capture, &[], true)?;
        if !made.ok {
            return Err(format!("a bundle's pack could not be looked into: {}", said(&made.stderr)));
        }
        let pack = scratch.0.join("objects").join("pack").join("bundle.pack");
        let mut index = vec![OsString::from("index-pack"), OsString::from("--stdin"), OsString::from("--fix-thin")];
        index.push(pack.as_os_str().to_owned());
        let indexed = self.writing(&scratch.0)?.run(Some(root), &index, Input::FileAt(bundle, offset), Output::Capture, &[], false)?;
        if !indexed.ok {
            return Err(format!("a bundle's pack could not be indexed: {}", said(&indexed.stderr)));
        }
        let idx = pack.with_extension("idx");
        // (The scratch repository is ours, and in no thread's folder.)
        let ours = Git { within: None, ..self.clone() };
        let listed = ours.run(Some(&scratch.0), &[OsString::from("verify-pack"), OsString::from("-v"), idx.into_os_string()], Input::Null, Output::Capture, &[], false)?;
        if !listed.ok {
            return Err(format!("a bundle's pack could not be read: {}", said(&listed.stderr)));
        }
        let (commits, own) = listed_commits(&listed.text(), pack_object_count(bundle, offset)?)?;
        if !commits.contains(tip) {
            return Err("the bundle's pack does not hold its commit".into());
        }
        let parents = ours.commit_parents(&scratch.0, &commits)?;
        Ok(BundlePack { prerequisites, commits, own, parents, offset })
    }

    /// Each commit's raw parents (its `parent` lines), read in one
    /// `cat-file --batch` in `dir`.
    fn commit_parents(&self, dir: &Path, commits: &BTreeSet<String>) -> Result<HashMap<String, Vec<String>>, String> {
        let asked: String = commits.iter().map(|c| format!("{c}\n")).collect();
        let ran = self.run(Some(dir), &os(&["cat-file", "--batch"]), Input::Bytes(asked.into_bytes()), Output::Capture, &[], false)?;
        if !ran.ok {
            return Err(format!("a bundle's commits could not be read: {}", said(&ran.stderr)));
        }
        let mut out = HashMap::new();
        let mut rest = ran.stdout.as_slice();
        while !rest.is_empty() {
            // `<oid> <type> <size>\n<body>\n`, or `<name> missing\n`.
            let end = rest.iter().position(|b| *b == b'\n').ok_or("git cat-file said a line with no end")?;
            let head = String::from_utf8_lossy(&rest[..end]).into_owned();
            rest = &rest[end + 1..];
            let words: Vec<&str> = head.split_whitespace().collect();
            let [oid, kind, size] = words[..] else { return Err(format!("git cat-file said `{}`", head.chars().take(80).collect::<String>())) };
            let size: usize = size.parse().map_err(|_| "git cat-file said no size".to_owned())?;
            let body = rest.get(..size).ok_or("git cat-file said less than it sized")?;
            rest = rest.get(size + 1..).unwrap_or_default();
            if kind != "commit" {
                continue;
            }
            let mut parents = Vec::new();
            for line in body.split(|b| *b == b'\n') {
                if line.is_empty() {
                    break;
                }
                if let Some(sha) = line.strip_prefix(b"parent ").and_then(|sha| std::str::from_utf8(sha).ok()) {
                    check_commit_sha(sha)?;
                    parents.push(sha.to_owned());
                }
            }
            out.insert(oid.to_owned(), parents);
        }
        Ok(out)
    }

    /// Which of `shas` the repository at `root` holds as commits, asked in
    /// one `cat-file --batch-check`.
    fn commits_held<'s>(&self, root: &Path, shas: &BTreeSet<&'s str>) -> Result<HashSet<&'s str>, String> {
        if shas.is_empty() {
            return Ok(HashSet::new());
        }
        let asked: String = shas.iter().map(|sha| format!("{sha}\n")).collect();
        let ran = self.run(Some(root), &os(&["cat-file", "--batch-check=%(objectname) %(objecttype)"]), Input::Bytes(asked.into_bytes()), Output::Capture, &[], false)?;
        if !ran.ok {
            return Err(format!("git cat-file failed: {}", said(&ran.stderr)));
        }
        let text = ran.text();
        let commits: HashSet<&str> = text.lines().filter_map(|line| line.split_once(' ')).filter(|(_, kind)| kind.trim() == "commit").map(|(oid, _)| oid.trim()).collect();
        Ok(shas.iter().copied().filter(|sha| commits.contains(sha)).collect())
    }

    /// Of a bridge's new shallow roots (`roots`), each the repository
    /// still needs: all but one whose every parent its refs or HEAD
    /// already reach (its own commits, which the hub never saw, can hold
    /// them), as cutting there would hide history it has. Only what a ref
    /// or HEAD reaches is sure to be whole below it: a commit an earlier
    /// bridge or a failed fetch left dangling can stand on a missing
    /// history however many commits down, so it holds nothing here. A root
    /// with no parents, or one git cannot judge, is kept.
    fn roots_not_held_below(&self, root: &Path, roots: &[String]) -> Vec<String> {
        if roots.is_empty() {
            return Vec::new();
        }
        let Ok(parents_of) = self.commit_parents(root, &roots.iter().cloned().collect()) else { return roots.to_vec() };
        let below: BTreeSet<&str> = parents_of.values().flatten().map(String::as_str).collect();
        let Ok(present) = self.commits_held(root, &below) else { return roots.to_vec() };
        let held = self.reached_from_refs(root, &present);
        roots
            .iter()
            .filter(|r| match parents_of.get(r.as_str()) {
                Some(ps) if !ps.is_empty() => !ps.iter().all(|p| held.contains(p.as_str())),
                _ => true,
            })
            .cloned()
            .collect()
    }

    /// Which of `commits` (held here) the repository's refs or its HEAD
    /// reach, with all their history (as git keeps it for what a ref
    /// reaches): one walk for them all; when that one fails (a commit over
    /// a missing one stops it), each walked alone, so one broken commit
    /// never costs another its answer. One whose walk fails, or that the
    /// walk lists, is not reached. `--all` names HEAD beside every ref, a
    /// detached one too: nothing is asked of it alone.
    fn reached_from_refs<'s>(&self, root: &Path, commits: &HashSet<&'s str>) -> HashSet<&'s str> {
        if commits.is_empty() {
            return HashSet::new();
        }
        let args = os(&["rev-list", "--stdin", "--not", "--all"]);
        // Listed: past every ref and HEAD; else (on a walk that ended well)
        // reached.
        let walk = |asked: &[&str]| -> Option<HashSet<String>> {
            let revs: String = asked.iter().map(|sha| format!("{sha}\n")).collect();
            let ran = self.run(Some(root), &args, Input::Bytes(revs.into_bytes()), Output::Capture, &[], false).ok()?;
            ran.ok.then(|| ran.text().lines().map(|line| line.trim().to_owned()).collect())
        };
        let asked: Vec<&'s str> = commits.iter().copied().collect();
        if let Some(listed) = walk(&asked) {
            return asked.into_iter().filter(|sha| !listed.contains(*sha)).collect();
        }
        asked.into_iter().filter(|sha| walk(&[*sha]).is_some_and(|listed| listed.is_empty())).collect()
    }

    /// Moves a repository's shallow boundary: `add` put in, `drop` taken
    /// out, written whole through `shallow.lock` as git itself does. The
    /// lock is taken before the boundary is read, so no other git moves it
    /// in between; it is removed however this ends.
    fn move_shallow(&self, root: &Path, add: &[String], drop: &[String]) -> Result<(), String> {
        // By the folder it is in, held open: never where a link put in its
        // place leads.
        let folder = pill_git_confine::common_folder(root, self.within.as_deref())?;
        Git::move_shallow_in(&folder, add, drop)
    }

    /// [`Git::move_shallow`] in the common folder held open: read there too,
    /// so none of another repository's roots are put in this one.
    fn move_shallow_in(folder: &pill_git_confine::Folder, add: &[String], drop: &[String]) -> Result<(), String> {
        let (file, lock) = (OsStr::new("shallow"), OsStr::new("shallow.lock"));
        let failed = |name: &OsStr, why: std::io::Error| format!("{}: {why}", folder.path().join(name).display());
        let mut out = folder.create(lock).map_err(|why| format!("another git is changing this repository's shallow boundary ({})", failed(lock, why)))?;
        let mut held = LockIn(folder, Some(lock));
        let mut roots: BTreeSet<String> = match folder.read(file, SHALLOW_MOST) {
            Ok(text) => shallow_lines(&String::from_utf8_lossy(&text)).into_iter().collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeSet::new(),
            Err(e) => return Err(failed(file, e)),
        };
        for sha in drop {
            roots.remove(sha);
        }
        for sha in add {
            roots.insert(sha.clone());
        }
        if roots.is_empty() {
            std::mem::drop(out);
            return match folder.remove(file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(failed(file, e)),
                _ => Ok(()),
            };
        }
        let text: String = roots.iter().map(|sha| format!("{sha}\n")).collect();
        out.write_all(text.as_bytes()).and_then(|()| out.sync_all()).map_err(|e| failed(lock, e))?;
        std::mem::drop(out);
        folder.rename(lock, file).map_err(|e| failed(file, e))?;
        // Renamed into place: nothing is left to remove.
        held.1 = None;
        Ok(())
    }

    // ------------------------------------------------------- hub's cache

    /// Makes a bare cache repository at `cache` if there is none, only the
    /// hub's user's. Never cancelled: one ended partway could keep a `HEAD`
    /// and no objects, and be taken for made from then on.
    pub fn ensure_cache(&self, cache: &Path) -> Result<(), String> {
        if cache.join("HEAD").is_file() {
            return Ok(());
        }
        if let Some(parent) = cache.parent() {
            private_dir(parent)?;
        }
        private_dir(cache)?;
        let ran = self.uncancelled().run(None, &[OsString::from("init"), OsString::from("--bare"), OsString::from("--quiet"), cache.as_os_str().to_owned()], Input::Null, Output::Capture, &[], true)?;
        if !ran.ok {
            return Err(format!("the hub's cache could not be made: {}", said(&ran.stderr)));
        }
        Ok(())
    }

    /// Runs git against `remote` from the hub's cache: none of anyone's
    /// settings or credential helpers, redirects off, `https` alone, a
    /// stalled listing given up ([`LS_REMOTE_STALL_SECS`]), and the key (if
    /// any) through a one-shot askpass for the remote's own address, its
    /// file removed as soon as git is done.
    fn with_remote(&self, cache: &Path, remote: &Remote, args: &[&str]) -> Result<Ran, String> {
        check_remote(remote)?;
        let scratch = Scratch(cache.with_file_name(unique_name(".pill-askpass-")));
        private_dir(&scratch.0)?;
        let mut full: Vec<OsString> = Vec::new();
        full.push("--git-dir".into());
        full.push(cache.as_os_str().to_owned());
        for setting in ["credential.helper=", "http.followRedirects=false", "protocol.allow=never", "protocol.https.allow=always", NO_HOOKS, "core.askPass="] {
            full.push("-c".into());
            full.push(setting.into());
        }
        if args.first() == Some(&"ls-remote") {
            for setting in [format!("http.lowSpeedLimit={LOW_SPEED_BYTES}"), format!("http.lowSpeedTime={LS_REMOTE_STALL_SECS}")] {
                full.push("-c".into());
                full.push(setting.into());
            }
        }
        // No clean-up by a fetch itself: it may move the last ref off a
        // commit that is to be kept first ([`Git::clean_up`] is the cache's
        // holder's to run, apart from any fetch).
        if args.first() == Some(&"fetch") {
            for setting in NO_AUTO_UPKEEP.into_iter().chain([KEEP_FETCHED_PACK]) {
                full.push("-c".into());
                full.push(setting.into());
            }
        }
        if remote.allow_local {
            full.push("-c".into());
            full.push("protocol.file.allow=always".into());
        }
        full.extend(args.iter().map(OsString::from));
        let mut env: Vec<(OsString, OsString)> = vec![
            ("HOME".into(), scratch.0.clone().into_os_string()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
        ];
        let mut secrets: Vec<&str> = Vec::new();
        if let Some(auth) = &remote.auth {
            let origin = https_authority(&remote.url).ok_or("a key goes over https:// alone")?;
            if auth.token.trim().is_empty() || auth.token.chars().any(char::is_control) || auth.user.chars().any(char::is_control) {
                return Err("the key kept for this repository is not one".into());
            }
            let (askpass, key) = (scratch.0.join("askpass"), scratch.0.join("key"));
            write_private(&key, auth.token.trim().as_bytes(), 0o600)?;
            write_private(&askpass, ASKPASS.as_bytes(), 0o700)?;
            env.push(("GIT_ASKPASS".into(), askpass.into_os_string()));
            env.push(("PILL_GIT_KEY".into(), key.into_os_string()));
            env.push(("PILL_GIT_USER".into(), auth.user.clone().into()));
            env.push(("PILL_GIT_ORIGIN".into(), origin.into()));
            secrets.push(auth.token.as_str());
        }
        let ran = self.run(None, &full, Input::Null, Output::Capture, &env, true);
        drop(scratch);
        let mut ran = ran.map_err(|why| redact(&why, &secrets))?;
        ran.stderr = redact(&ran.stderr, &secrets);
        Ok(ran)
    }

    /// [`Git::with_remote`], tried again after each of the retry delays
    /// while it fails and `again` holds of how, within the retry budget (a
    /// wait that would end past it is never begun) and the whole wait
    /// ([`Git::with_total_wait`]: each run's own wait cut to what is left).
    /// Each try is a run of its own: its key's file made and removed, its
    /// words redacted. Says the last run and how many tries again there were.
    fn with_remote_retried(&self, cache: &Path, remote: &Remote, args: &[&str], again: impl Fn(&Result<Ran, String>) -> bool) -> Result<(Ran, usize), String> {
        let started = Instant::now();
        let left = || self.total_wait.map(|total| total.saturating_sub(started.elapsed()));
        let mut tried = 0;
        loop {
            let ran = match left() {
                Some(left) => Git { wait: self.wait.min(left), ..self.clone() }.with_remote(cache, remote, args),
                None => self.with_remote(cache, remote, args),
            };
            let delay = match &ran {
                Ok(ran) if ran.ok => None,
                failed if again(failed) => self.retry_delays.get(tried).copied(),
                _ => None,
            };
            let Some(delay) = delay.filter(|delay| started.elapsed() + *delay <= self.retry_budget && left().is_none_or(|left| left >= *delay + RETRY_LEAST)) else {
                return match ran {
                    Ok(ran) => Ok((ran, tried)),
                    Err(why) if tried > 0 && timed_out(&why) => Err(format!("{why} (tried {} times in {})", tried + 1, seconds(started.elapsed()))),
                    Err(why) => Err(why),
                };
            };
            if self.sleep_or_cancelled(delay) {
                return Err(format!("git {} was cancelled", args.first().copied().unwrap_or("git")));
            }
            tried += 1;
        }
    }

    /// [`Git::with_remote_retried`] for a read: tried again while what it
    /// said is a failure for a while ([`is_transient_remote_error`]), or it
    /// ran out of its own time. A read alone is: a push or a deletion ended
    /// for its time may have landed.
    fn read_remote(&self, cache: &Path, remote: &Remote, args: &[&str]) -> Result<Ran, String> {
        let again = |ran: &Result<Ran, String>| match ran {
            Ok(ran) => is_transient_remote_error(&ran.stderr),
            Err(why) => timed_out(why),
        };
        self.with_remote_retried(cache, remote, args, again).map(|(ran, _)| ran)
    }

    /// Brings the hub's cache up to `remote`'s branches
    /// (`refs/remotes/origin/*`), keeping for a while what none of them has
    /// any more ([`DROPPED_PIN_TTL`]), and lets go of the `git_fetch` copies
    /// origin no longer stands behind ([`Git::stale_copies`]).
    pub fn sync_cache(&self, cache: &Path, remote: &Remote) -> Result<(), String> {
        self.sync_cache_at(cache, remote, unix_now())
    }

    /// [`Git::sync_cache`], the time being `now` (unix seconds).
    pub fn sync_cache_at(&self, cache: &Path, remote: &Remote, now: u64) -> Result<(), String> {
        self.ensure_cache(cache)?;
        let before: BTreeSet<String> = self.refs_under(cache, &[ORIGIN_PREFIX])?.into_iter().map(|(sha, _)| sha).collect();
        // With what an earlier fetch left unpinned.
        let left = self.unpinned(cache)?;
        self.set_unpinned(cache, &before.union(&left).cloned().collect())?;
        let ran = self.read_remote(cache, remote, &["fetch", "--no-tags", "--prune", "--quiet", "--", &remote.url, "+refs/heads/*:refs/remotes/origin/*"]);
        // Only by what origin just said: a copy may be newer than a tracking
        // ref that a failed fetch left as it was.
        let stale = if ran.as_ref().is_ok_and(|ran| ran.ok) { self.stale_copies(cache, remote) } else { Ok(Vec::new()) };
        // Whatever the fetch came to: one that failed may have moved some.
        let kept = self.uncancelled().keep_dropped(cache, &before, &left, stale.as_deref().unwrap_or_default(), now).and_then(|()| self.set_unpinned(cache, &BTreeSet::new()));
        let ran = ran?;
        if !ran.ok {
            return Err(format!("the hub could not fetch {}: {}", git_url_without_credentials(&remote.url), said(&ran.stderr)));
        }
        kept?;
        stale?;
        Ok(())
    }

    /// The commits [`UNPINNED`] lists: none when there is no such file.
    fn unpinned(&self, cache: &Path) -> Result<BTreeSet<String>, String> {
        let path = cache.join(UNPINNED);
        match std::fs::read_to_string(&path) {
            Ok(text) => Ok(text.lines().filter(|sha| check_commit_sha(sha).is_ok()).map(str::to_owned).collect()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeSet::new()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Has [`UNPINNED`] list `shas`, whole or not at all; no file for none.
    fn set_unpinned(&self, cache: &Path, shas: &BTreeSet<String>) -> Result<(), String> {
        let path = cache.join(UNPINNED);
        let gone = |path: &Path| match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", path.display())),
            _ => Ok(()),
        };
        if shas.is_empty() {
            return gone(&path);
        }
        let new = cache.join(format!("{UNPINNED}.new"));
        gone(&new)?;
        write_private(&new, shas.iter().map(|sha| format!("{sha}\n")).collect::<String>().as_bytes(), 0o600)?;
        std::fs::rename(&new, &path).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The `git_fetch` copies origin no longer stands behind, the cache's
    /// branches just synced: a branch's that is gone from origin or no longer
    /// has the copy's commit, and a tag's that is gone or at another object.
    /// No sync fetches tags, so origin is asked for them, when there is a copy
    /// of one: could it not be, that is said in the hub's log, and those copies
    /// are left for the next sync.
    fn stale_copies(&self, cache: &Path, remote: &Remote) -> Result<Vec<StaleCopy>, String> {
        let git = self.uncancelled();
        let (copies, live): (Vec<_>, Vec<_>) = git.refs_under(cache, &[HEAD_COPIES_PREFIX, TAG_COPIES_PREFIX, ORIGIN_PREFIX])?.into_iter().partition(|(_, name)| !name.starts_with(ORIGIN_PREFIX));
        let live: HashMap<&str, &str> = live.iter().filter_map(|(sha, name)| Some((name.strip_prefix(ORIGIN_PREFIX)?, sha.as_str()))).collect();
        let tags = if copies.iter().any(|(_, name)| name.starts_with(TAG_COPIES_PREFIX)) {
            let listed = self.clone().with_retry_delays(Vec::new()).with_wait_at_most(TAG_COPIES_WAIT).remote_tags(cache, remote);
            listed.map_err(|why| eprintln!("pill-hub: what was fetched of origin's tags by name is kept until they can be listed: {why}")).ok()
        } else {
            None
        };
        let mut stale = Vec::new();
        for (object, name) in copies {
            let gone = if let Some(branch) = name.strip_prefix(HEAD_COPIES_PREFIX) {
                live.get(branch).is_none_or(|tip| *tip != object && !git.is_ancestor(cache, &object, tip))
            } else if let (Some(tag), Some(tags)) = (name.strip_prefix(TAG_COPIES_PREFIX), &tags) {
                tags.get(&format!("refs/tags/{tag}")).is_none_or(|there| there.sha != object)
            } else {
                false
            };
            if gone {
                let commit = git.commit_at(cache, &name)?;
                stale.push(StaleCopy { name, object, commit });
            }
        }
        Ok(stale)
    }

    /// The commit the cache's ref `name` is at, an annotated tag peeled: none
    /// when there is no such ref, or it is at no commit. Unlike
    /// [`Git::resolve`], a git that fails, or that cannot read what the ref is
    /// at, is an error.
    fn commit_at(&self, cache: &Path, name: &str) -> Result<Option<String>, String> {
        let peeled = format!("{name}^{{}}");
        let ran = self.hub_git_with(cache, &["cat-file", OBJECTS_ASKED], Input::Bytes(format!("{peeled}\n").into_bytes()))?;
        let line = ran.line();
        match line.split_once(' ') {
            Some((sha, "commit")) if ran.ok && check_commit_sha(sha).is_ok() => Ok(Some(sha.to_owned())),
            Some((_, "tree" | "blob")) if ran.ok => Ok(None),
            // (Git says the same of a ref there is, at what it cannot read.)
            _ if ran.ok && ran.stderr.trim().is_empty() && line == format!("{peeled} missing") && self.live_ref(cache, name)?.is_none() => Ok(None),
            _ => Err(format!("git could not read `{name}`: {}", if ran.stderr.trim().is_empty() { line } else { said(&ran.stderr) })),
        }
    }

    /// Of `shas`, those the cache holds as commits. Only one in `left` (listed
    /// in [`UNPINNED`] by an earlier fetch, and on no ref seen since) may be
    /// gone. Any other was on a ref a moment ago, and git says `missing` of
    /// what it cannot read for a moment too, often with no word of why: an
    /// error, so that it stays listed for the next sync.
    fn commits_kept<'s>(&self, cache: &Path, shas: &BTreeSet<&'s str>, left: &BTreeSet<&str>) -> Result<BTreeSet<&'s str>, String> {
        let mut kept = BTreeSet::new();
        if shas.is_empty() {
            return Ok(kept);
        }
        let asked: String = shas.iter().map(|sha| format!("{sha}\n")).collect();
        let ran = self.hub_git_with(cache, &["cat-file", OBJECTS_ASKED], Input::Bytes(asked.into_bytes()))?;
        if !ran.ok {
            return Err(format!("git cat-file failed: {}", said(&ran.stderr)));
        }
        let text = ran.text();
        let mut lines = text.lines();
        for &sha in shas {
            // (One line each, in the order asked.)
            match lines.next().and_then(|line| line.strip_prefix(sha)).map(str::trim) {
                Some("commit") => {
                    kept.insert(sha);
                }
                Some("missing" | "tag" | "tree" | "blob") if left.contains(sha) && ran.stderr.trim().is_empty() => {}
                _ => return Err(format!("git could not read `{sha}`, which origin had, to keep it: {}", if ran.stderr.trim().is_empty() { "it says no commit is there".into() } else { said(&ran.stderr) })),
            }
        }
        Ok(kept)
    }

    /// Of `before`, where origin's branches were, of `left`, what an earlier
    /// fetch left unpinned, and of what the `stale` copies are at, pins what
    /// no branch of origin's has now; lets go of those copies, and of each pin
    /// that is back on a branch, or past its time. All of it is done, or none.
    fn keep_dropped(&self, cache: &Path, before: &BTreeSet<String>, left: &BTreeSet<String>, stale: &[StaleCopy], now: u64) -> Result<(), String> {
        let (live, pins): (Vec<_>, Vec<_>) = self.refs_under(cache, &[ORIGIN_PREFIX, DROPPED_PREFIX])?.into_iter().partition(|(_, name)| name.starts_with(ORIGIN_PREFIX));
        let live: HashSet<&str> = live.iter().map(|(sha, _)| sha.as_str()).collect();
        let seen: BTreeSet<&str> = before.iter().map(String::as_str).chain(stale.iter().filter_map(|copy| copy.commit.as_deref())).collect();
        let left: BTreeSet<&str> = left.iter().map(String::as_str).filter(|sha| !seen.contains(sha)).collect();
        let moved: BTreeSet<&str> = seen.union(&left).copied().filter(|sha| !live.contains(sha)).collect();
        // One the cache has lost since it was listed is past keeping.
        let moved = self.commits_kept(cache, &moved, &left)?;
        if moved.is_empty() && pins.is_empty() && stale.is_empty() {
            return Ok(());
        }
        let asked: BTreeSet<&str> = moved.iter().copied().chain(pins.iter().map(|(sha, _)| sha.as_str())).collect();
        let mut dropped: HashSet<&str> = HashSet::new();
        if !asked.is_empty() {
            let revs: String = asked.iter().map(|sha| format!("{sha}\n")).collect();
            let ran = self.hub_git_with(cache, &["rev-list", "--stdin", "--not", "--remotes=origin"], Input::Bytes(revs.into_bytes()))?;
            if !ran.ok {
                return Err(format!("git rev-list failed: {}", said(&ran.stderr)));
            }
            dropped.extend(ran.text().lines().filter_map(|line| asked.get(line.trim()).copied()));
        }
        let mut edits: BTreeMap<String, String> = BTreeMap::new();
        for (sha, name) in &pins {
            let over = pinned_at(name).is_none_or(|since| now.saturating_sub(since) > DROPPED_PIN_TTL.as_secs());
            // (One dropped again is pinned anew.)
            if over || !dropped.contains(sha.as_str()) || moved.contains(sha.as_str()) {
                edits.insert(name.clone(), format!("delete {name}\n"));
            }
        }
        for sha in moved.iter().filter(|sha| dropped.contains(*sha)) {
            let name = format!("{DROPPED_PREFIX}{now}-{sha}");
            edits.insert(name.clone(), format!("update {name} {sha}\n"));
        }
        for StaleCopy { name, object, .. } in stale {
            edits.insert(name.clone(), format!("delete {name} {object}\n"));
        }
        if edits.is_empty() {
            return Ok(());
        }
        let edits: String = edits.into_values().collect();
        let ran = self.hub_git_with(cache, &["update-ref", "--stdin"], Input::Bytes(edits.into_bytes()))?;
        if !ran.ok {
            return Err(format!("git update-ref failed: {}", said(&ran.stderr)));
        }
        Ok(())
    }

    /// Pins `sha`, which origin had and a ref of the cache's is about to
    /// leave or just left: an error when git finds no commit there, as it may
    /// of one it cannot read for a moment. The next sync lets go of it where a
    /// branch of origin's has it still.
    ///
    /// Pinned again, it keeps its newest pin alone, and is never without
    /// one: the new is made before any older is let go of, and the newest is
    /// never let go of here, whichever call made it. (Letting go is best
    /// effort: an older pin left is the next sync's to judge.)
    fn pin_dropped(&self, cache: &Path, sha: &str) -> Result<(), String> {
        if self.object_kind(cache, sha)?.as_deref() != Some("commit") {
            return Err(format!("the hub's cache has no commit `{sha}` to keep, or git could not read it"));
        }
        let ran = self.hub_git(cache, &["update-ref", &format!("{DROPPED_PREFIX}{}-{sha}", unix_now()), sha])?;
        if !ran.ok {
            return Err(format!("git update-ref failed: {}", said(&ran.stderr)));
        }
        let pins = self.refs_under(cache, &[&format!("{DROPPED_PREFIX}*-{sha}")]).unwrap_or_default();
        let mut pins: Vec<(Option<u64>, String)> = pins.into_iter().map(|(_, name)| (pinned_at(&name), name)).collect();
        pins.sort();
        pins.pop();
        if !pins.is_empty() {
            let edits: String = pins.iter().map(|(_, name)| format!("delete {name}\n")).collect();
            // Let finish, cancelled or not: ended partway, it would leave
            // `packed-refs.lock` behind, and no ref could be deleted since.
            let _ = self.uncancelled().hub_git_with(cache, &["update-ref", "--stdin"], Input::Bytes(edits.into_bytes()));
        }
        Ok(())
    }

    /// Lets git clean the hub's cache up when it finds it due (best effort),
    /// and waits for it: it removes objects' folders, which only the caller,
    /// who holds the cache, keeps from under the next to read there.
    ///
    /// No sync or fetch does this: each leaves the cache a pack
    /// ([`KEEP_FETCHED_PACK`]), so every fifty or so git finds them due to be
    /// joined, all the cache written anew while whoever asked for the fetch
    /// waits. It is for when nobody does, and to be cancelled once somebody
    /// wants the cache.
    ///
    /// Out of time ([`CLEAN_UP_WAIT`]) or cancelled, it is ended gently, and
    /// leaves the cache whole. The pack git was writing is then removed here:
    /// git leaves it, as big as it had got, and looks for such only at the
    /// end of a clean-up that did its work. One that did not do its work (it
    /// failed, ran out of time, or left the cache as due as before) would be
    /// begun again each time, for nothing: it is said in git's own
    /// [`UPKEEP_LOG`], which git heeds only in the background, and none is
    /// begun for [`CLEAN_UP_AGAIN`]. One cancelled is the next call's to do,
    /// and so is one due while a dropped commit may have no pin yet
    /// ([`UNPINNED`]).
    pub fn clean_up(&self, cache: &Path) {
        let log = cache.join(UPKEEP_LOG);
        let lately = std::fs::metadata(&log).is_ok_and(|log| log.len() > 0 && log.modified().is_ok_and(|at| at.elapsed().is_ok_and(|age| age < CLEAN_UP_AGAIN)));
        if lately || self.cancelled() || cache.join(UNPINNED).exists() {
            return;
        }
        let before = half_written_packs(cache);
        let git = Git { ends_gently: true, ..self.clone().with_wait_at_most(CLEAN_UP_WAIT) };
        let ran = git.hub_git(cache, &["gc", "--auto", "--quiet"]);
        if !ran.as_ref().is_ok_and(|ran| ran.ok) {
            // Its own alone: what was there before is not ours to judge.
            for left in half_written_packs(cache).difference(&before) {
                let _ = std::fs::remove_file(left);
            }
        }
        let why = match ran {
            Ok(ran) if ran.ok && ran.stderr.trim().is_empty() => return,
            Ok(ran) => said(&ran.stderr),
            Err(_) if self.cancelled() => return,
            Err(why) => why,
        };
        let _ = create_private(&log).map(|mut log| writeln!(log, "{}", if why.is_empty() { "git gc failed" } else { &why }));
    }

    /// Every ref under `prefixes`: the object it is at, and its name.
    fn refs_under(&self, cache: &Path, prefixes: &[&str]) -> Result<Vec<(String, String)>, String> {
        let mut args = vec!["for-each-ref", "--format=%(objectname) %(refname)"];
        args.extend(prefixes);
        let ran = self.hub_git(cache, &args)?;
        if !ran.ok {
            return Err(format!("git for-each-ref failed: {}", said(&ran.stderr)));
        }
        Ok(ran.text().lines().filter_map(|line| line.split_once(' ')).filter(|(sha, _)| check_commit_sha(sha).is_ok()).map(|(sha, name)| (sha.to_owned(), name.to_owned())).collect())
    }

    /// Whether `commit` is on origin as the cache last synced it
    /// ([`Git::sync_cache`]): reached from a live `refs/remotes/origin/*`.
    /// Never merely held: a sync prunes the refs origin dropped or moved but
    /// leaves their commits in the cache's objects, so one from before
    /// origin's history was replaced is still there ([`Git::has_commit`])
    /// and must never go up again. A commit the cache lacks is not on it.
    pub fn is_on_origin(&self, cache: &Path, commit: &str) -> Result<bool, String> {
        check_commit_sha(commit)?;
        if !self.has_commit(cache, commit) {
            return Ok(false);
        }
        let ran = self.hub_git(cache, &["for-each-ref", "--count=1", &format!("--contains={commit}"), "refs/remotes/origin/"])?;
        if !ran.ok {
            return Err(format!("git for-each-ref failed: {}", said(&ran.stderr)));
        }
        Ok(!ran.line().is_empty())
    }

    /// Whether the cache holds any live branch of origin's, as last synced:
    /// none for an empty repository alone. A ref git cannot read is an
    /// error, never no branch.
    fn has_origin_branches(&self, cache: &Path) -> Result<bool, String> {
        self.live_ref(cache, "refs/remotes/origin/").map(|at| at.is_some())
    }

    /// The object the first ref `pattern` names (a whole ref, or everything
    /// under a `<prefix>/`) is at: none only when git read the refs and
    /// there is none. Unlike [`Git::resolve`], a git that fails, or that
    /// passes over a broken ref (which it only warns of), is an error.
    fn live_ref(&self, cache: &Path, pattern: &str) -> Result<Option<String>, String> {
        let ran = self.hub_git(cache, &["for-each-ref", "--count=1", "--format=%(objectname) %(refname)", pattern])?;
        let line = ran.line();
        if !ran.ok || (line.is_empty() && !ran.stderr.trim().is_empty()) {
            return Err(format!("git for-each-ref failed: {}", said(&ran.stderr)));
        }
        // Git takes a whole ref as a prefix too (`release` names `release/1`).
        let Some((sha, name)) = line.split_once(' ') else { return Ok(None) };
        if !pattern.ends_with('/') && name != pattern {
            return Ok(None);
        }
        check_commit_sha(sha)?;
        Ok(Some(sha.to_owned()))
    }

    /// Refuses `commit` unless all its history is that of origin's default
    /// branch (`default_branch`, as origin named it, at its synced
    /// `refs/remotes/origin/<default>`): they share a commit, and it brings
    /// in no root commit the default branch does not have. So neither work
    /// on a history origin has since replaced, nor a merge that joins such a
    /// history to the new one, is put on origin whole by a push or a tag.
    ///
    /// Nothing to hold it to only while origin has no branch at all (an
    /// empty repository's first push). An origin that has some, but names no
    /// default branch or one the cache lacks (renamed meanwhile, or its
    /// `HEAD` at a branch not made yet), is refused: never guessed.
    pub fn check_shares_history_with_default(&self, cache: &Path, default_branch: Option<&str>, commit: &str) -> Result<(), String> {
        check_commit_sha(commit)?;
        if !self.has_origin_branches(cache)? {
            return Ok(());
        }
        let Some(default) = default_branch else {
            return Err("refused: origin has branches but names no default branch among them (its HEAD is at a branch it does not have), so whether this shares its history cannot be told; nothing was pushed — set origin's default branch to one it has, and push again".into());
        };
        let tracking = format!("refs/remotes/origin/{default}");
        check_git_ref_name(&tracking)?;
        let Some(at) = self.live_ref(cache, &tracking)? else {
            return Err(format!("refused: origin's default branch `{default}` is not among its branches just fetched (renamed or deleted meanwhile?), so whether this shares its history cannot be told; nothing was pushed — push again"));
        };
        if !self.merge_bases(cache, &[commit, &at], false)?.is_empty() {
            // One shared commit is not enough: a merge can join a whole
            // other history to it, and that history's root comes with it.
            let ran = self.hub_git(cache, &["rev-list", "--max-parents=0", commit, "--not", &at, "--"])?;
            if !ran.ok {
                return Err(format!("git rev-list failed: {}", said(&ran.stderr)));
            }
            let text = ran.text();
            let Some(root) = text.lines().map(str::trim).find(|sha| !sha.is_empty()) else { return Ok(()) };
            check_commit_sha(root)?;
            return Err(format!(
                "refused: commit {} joins an unrelated history (its root commit {}) to origin's default branch `{default}` (at {}), and would put all of it on origin; nothing was pushed — fetch origin's `{default}` with `git_fetch`, replay your own changes alone onto it (`git rebase --onto origin/{default} <old-base>` or `git cherry-pick`, never a merge of the old history), publish a new handoff, and push again",
                &commit[..12],
                &root[..12],
                &at[..12]
            ));
        }
        Err(format!(
            "refused: commit {} shares no history with origin's default branch `{default}` (at {}); nothing was pushed — fetch origin's `{default}` with `git_fetch`, replay your changes onto it (`git rebase --onto origin/{default} <old-base>` or `git cherry-pick`), publish a new handoff, and push again",
            &commit[..12],
            &at[..12]
        ))
    }

    /// Takes a stored handoff bundle into the hub's cache, onto `into_ref`,
    /// checking it carries `branch` at `expected`. The cache is synced
    /// first: every commit the bundle is built on (its header's
    /// prerequisites) must be on origin now ([`Git::is_on_origin`]), and
    /// every other commit it would put there must be in its own pack. `git
    /// bundle verify` and the fetch alone take either from whatever the
    /// cache holds, commits origin no longer has among them. Refused, it
    /// leaves no `into_ref`.
    ///
    /// A commit origin dropped that the bundle does carry reads as new work:
    /// from a full checkout, or a shallow one a bridge gave it
    /// ([`Git::build_bridge_for`] cuts from whatever the cache holds). Only
    /// [`Git::check_shares_history_with_default`] refuses it then, and only
    /// when it comes with a root commit of its own.
    pub fn import_bundle(&self, cache: &Path, bundle: &Path, branch: &str, into_ref: &str, expected: &str) -> Result<(), String> {
        self.import_bundle_chain(cache, &[BundleImport { bundle, branch, commit: expected }], into_ref)
    }

    /// [`Git::import_bundle`] of the last of `chain`, a handoff built on
    /// those before it, none of them pushed: each after what it needs. Held
    /// to the same: every commit a bundle of it needs is on origin now, or
    /// one an earlier bundle carries itself; and every commit the last would
    /// put on origin is one of theirs. Checked whole in a repository of its
    /// own ([`Joined`]) before the cache is given any of it.
    ///
    /// The handoffs under the last were found, not named by whoever pushes:
    /// so a commit of theirs that would go up, and that the cache holds and
    /// origin does not (one origin dropped, as a purged secret is), is never
    /// put back with it ([`Git::none_dropped`]). What the last one's own
    /// bundle carries reads as new work, as [`Git::import_bundle`] says.
    pub fn import_bundle_chain(&self, cache: &Path, chain: &[BundleImport<'_>], into_ref: &str) -> Result<(), String> {
        self.import_bundle_chain_if(cache, chain, into_ref, |_, _| Ok(()))
    }

    /// [`Git::import_bundle_chain`], a chain of more than one taken in only
    /// if `fits` says so: asked last, of the repository it was checked in
    /// (the git to run there, and its folder), which holds all the cache
    /// would. So a push or tag that would be refused leaves none of the
    /// lower handoffs' commits in the cache, where [`Git::none_dropped`]
    /// would refuse the next try over them. Not asked of a single bundle,
    /// whose own commits are never refused so: a push or tag of it that then
    /// fails leaves them in the cache, and a handoff stacked on it is refused
    /// over them until it is pushed itself or git cleans them up.
    pub fn import_bundle_chain_if(&self, cache: &Path, chain: &[BundleImport<'_>], into_ref: &str, fits: impl FnOnce(&Git, &Path) -> Result<(), String>) -> Result<(), String> {
        check_git_ref_name(into_ref)?;
        for part in chain {
            check_git_ref_name(part.branch)?;
            check_commit_sha(part.commit)?;
        }
        let taken = match chain {
            [] => return Err("there is no handoff to take in".into()),
            [only] => self.take_bundle(cache, only.bundle, only.branch, into_ref, only.commit),
            [.., last] => self.take_chain(cache, chain, last.commit, into_ref, fits),
        };
        if taken.is_err() {
            let _ = self.delete_ref(cache, into_ref);
        }
        taken
    }

    /// [`Git::import_bundle_chain_if`] of more than one, their names checked;
    /// `into_ref` may be left when it is refused.
    fn take_chain(&self, cache: &Path, chain: &[BundleImport<'_>], tip: &str, into_ref: &str, fits: impl FnOnce(&Git, &Path) -> Result<(), String>) -> Result<(), String> {
        let joined = self.join(cache)?;
        let mut own: BTreeSet<String> = BTreeSet::new();
        // Those the last does not carry itself.
        let mut under: BTreeSet<String> = BTreeSet::new();
        for (nth, part) in chain.iter().enumerate() {
            for need in unique(&bundle_header(part.bundle)?.0) {
                if !own.contains(&need) && !self.is_on_origin(cache, &need)? {
                    return Err(base_not_on_origin(&need));
                }
            }
            joined.take(nth, part)?;
            let carried = joined.git.inspect_bundle_pack(joined.path(), part.bundle, part.commit)?.own;
            if nth + 1 < chain.len() {
                under.extend(carried.iter().cloned());
            } else {
                under.retain(|sha| !carried.contains(sha));
            }
            own.extend(carried);
        }
        // Of those, the ones that would go up: a lower handoff may carry
        // others, past the commit this one is built on.
        let new = joined.git.not_on_origin(joined.path(), tip)?;
        self.none_dropped(cache, &new.iter().map(String::as_str).filter(|sha| under.contains(*sha)).collect())?;
        joined.git.carries_all_new(joined.path(), tip, || Ok(own.clone()))?;
        fits(&joined.git, joined.path())?;
        let from = joined.path().to_string_lossy();
        let fetched = self.hub_git(cache, &["fetch", "--no-tags", "--quiet", &from, &format!("+{}:{into_ref}", Joined::name(chain.len() - 1))])?;
        if !fetched.ok {
            return Err(format!("the handoff could not be taken into the hub's cache: {}", said(&fetched.stderr)));
        }
        if self.resolve(cache, into_ref).as_deref() != Some(tip) {
            return Err("the handoff's bundle does not carry its commit".into());
        }
        // Again of the cache itself, which is what is pushed from.
        self.carries_all_new(cache, tip, || Ok(own))
    }

    /// Refuses `new` (the commits a push would put on origin that handoffs
    /// under the one pushed carry, none on a branch of origin's) when the
    /// cache, just synced, holds one. The cache is given commits by a sync
    /// or fetch of origin, and keeps those for a while once origin drops them
    /// ([`DROPPED_PIN_TTL`]) or where they were fetched by their id
    /// ([`Git::fetch_origin_commit`]), and by a push or tag taken in: so
    /// origin had it and dropped it, gives it by its id with no branch at
    /// it, or a push of it failed. Which of them is not told, so it never
    /// goes up unasked. One origin had and dropped between two
    /// syncs, or dropped longer ago than it is kept (a handoff published
    /// since from an old checkout may still carry it), is not told from new
    /// work.
    fn none_dropped(&self, cache: &Path, new: &BTreeSet<&str>) -> Result<(), String> {
        let held = self.commits_held(cache, new)?;
        match new.iter().find(|sha| held.contains(**sha)) {
            None => Ok(()),
            Some(dropped) => Err(format!(
                "the handoff is stacked on commit {}, of an earlier handoff, which the hub's cache holds but which is not on origin: it was dropped or rewritten there, is on a tag alone, was fetched by its commit id with no branch there holding it, or an earlier push of it failed, so it is not put on origin along with this one: push the handoff that carries it first, by name (branch_push), if it belongs there; else fetch origin's default branch with `git_fetch`, replay your own changes alone onto it (`git rebase --onto` or `git cherry-pick`), publish again, and push",
                dropped.get(..12).unwrap_or(dropped)
            )),
        }
    }

    /// The hub's cache with `chain` (handoffs' bundles, each after those it
    /// is built on) joined to it, the cache itself left as it is: what a
    /// bridge to a handoff built on others never pushed is cut from
    /// ([`Git::build_bridge_for`]), with [`Joined::git`]. A commit a bundle
    /// needs is taken from an earlier one, or from whatever the cache holds,
    /// as a bridge is.
    pub fn join_bundles(&self, cache: &Path, chain: &[BundleImport<'_>]) -> Result<Joined, String> {
        for part in chain {
            check_git_ref_name(part.branch)?;
            check_commit_sha(part.commit)?;
        }
        let joined = self.join(cache)?;
        for (nth, part) in chain.iter().enumerate() {
            joined.take(nth, part)?;
        }
        Ok(joined)
    }

    /// Every commit `part`'s own pack carries, its bundle built on origin or
    /// on `under` (each after those it is built on). Nothing is written in
    /// the cache.
    pub fn bundle_commits(&self, cache: &Path, under: &[BundleImport<'_>], part: &BundleImport<'_>) -> Result<BTreeSet<String>, String> {
        if under.is_empty() {
            return Ok(self.inspect_bundle_pack(cache, part.bundle, part.commit)?.own);
        }
        let joined = self.join_bundles(cache, under)?;
        Ok(joined.git.inspect_bundle_pack(joined.path(), part.bundle, part.commit)?.own)
    }

    /// A [`Joined`] repository with no bundle in it yet.
    fn join(&self, cache: &Path) -> Result<Joined, String> {
        let cache = std::path::absolute(cache).map_err(|e| format!("{}: {e}", cache.display()))?;
        let objects = cache.join("objects");
        let borrowed = alternate_line(&objects).ok_or("the hub's cache is in a folder Git cannot borrow from")?;
        let at = Scratch(cache.parent().ok_or("the hub's cache is in a folder")?.join(unique_name(JOINED_PREFIX)));
        private_dir(&at.0)?;
        let git = Git { own: Some(at.0.clone()), ..self.clone() };
        git.git_ok(&at.0, &["init", "--quiet", "--bare", "--template="])?;
        std::fs::create_dir_all(at.0.join("objects/info")).map_err(|e| format!("{}: {e}", at.0.display()))?;
        write_private(&at.0.join("objects/info/alternates"), format!("{borrowed}\n").as_bytes(), 0o600)?;
        // The cache's refs under their own names, so what is on origin is
        // told here as it is there.
        let refs = self.hub_git(&cache, &["for-each-ref", "--format=%(objectname) %(refname)"])?;
        if !refs.ok {
            return Err(format!("git for-each-ref failed: {}", said(&refs.stderr)));
        }
        write_private(&at.0.join("packed-refs"), &refs.stdout, 0o600)?;
        Ok(Joined { git, at })
    }

    /// [`Git::import_bundle`], its names checked; `into_ref` may be left
    /// when it is refused.
    fn take_bundle(&self, cache: &Path, bundle_file: &Path, branch: &str, into_ref: &str, expected: &str) -> Result<(), String> {
        let (needs, _) = bundle_header(bundle_file)?;
        let bundle = bundle_file.to_string_lossy().into_owned();
        let verified = self.hub_git(cache, &["bundle", "verify", &bundle])?;
        if !verified.ok {
            return Err(format!("the handoff's base is not on origin, so it cannot be pushed from the hub: {}", said(&verified.stderr)));
        }
        for need in unique(&needs) {
            if !self.is_on_origin(cache, &need)? {
                return Err(base_not_on_origin(&need));
            }
        }
        let fetched = self.hub_git(cache, &["fetch", "--no-tags", "--quiet", &bundle, &format!("+refs/heads/{branch}:{into_ref}")])?;
        if !fetched.ok {
            return Err(format!("the handoff could not be taken into the hub's cache: {}", said(&fetched.stderr)));
        }
        if self.resolve(cache, into_ref).as_deref() != Some(expected) {
            return Err("the handoff's bundle does not carry its commit".into());
        }
        self.carries_all_new(cache, expected, || Ok(self.inspect_bundle_pack(cache, bundle_file, expected)?.own))
    }

    /// Refuses `tip`, taken into `dir`, unless every commit of its history
    /// that is not on origin is among `own`, those its handoffs carry (asked
    /// only when there is one). A shallow publisher's commits name parents
    /// it never had, and a header may leave a prerequisite out: the fetch
    /// joins either to what the cache still holds of a history origin has
    /// replaced.
    fn carries_all_new(&self, dir: &Path, tip: &str, own: impl FnOnce() -> Result<BTreeSet<String>, String>) -> Result<(), String> {
        let new = self.not_on_origin(dir, tip)?;
        if new.is_empty() {
            return Ok(());
        }
        let own = own()?;
        match new.iter().find(|sha| !own.contains(*sha)) {
            None => Ok(()),
            Some(stale) => Err(format!(
                "the handoff is built on commit {}, which it does not carry and which is not on origin (only stale in the hub's cache), so it cannot be pushed from the hub: fetch origin's default branch with `git_fetch`, replay your own changes alone onto it (`git rebase --onto` or `git cherry-pick`, never a merge of the old history), publish again, and push",
                stale.get(..12).unwrap_or(stale)
            )),
        }
    }

    /// The commits of `tip`'s history, in `dir`, that no branch of origin's
    /// has: what a push of it would put there.
    fn not_on_origin(&self, dir: &Path, tip: &str) -> Result<Vec<String>, String> {
        let ran = self.hub_git(dir, &["rev-list", tip, "--not", "--remotes=origin", "--"])?;
        if !ran.ok {
            return Err(format!("git rev-list failed: {}", said(&ran.stderr)));
        }
        Ok(ran.text().lines().map(str::trim).filter(|sha| !sha.is_empty()).map(str::to_owned).collect())
    }

    /// Takes a ref out of the hub's cache (a handoff taken in to push).
    pub fn delete_ref(&self, cache: &Path, name: &str) -> Result<(), String> {
        check_git_ref_name(name)?;
        let ran = self.hub_git(cache, &["update-ref", "-d", name])?;
        if ran.ok {
            Ok(())
        } else {
            Err(format!("git update-ref failed: {}", said(&ran.stderr)))
        }
    }

    /// Runs git in the hub's cache as its remote runs are: none of anyone's
    /// settings, hooks or credential helpers, and no upkeep of git's own but
    /// when it is what is asked for ([`Git::clean_up`]).
    fn hub_git(&self, cache: &Path, args: &[&str]) -> Result<Ran, String> {
        self.hub_git_with(cache, args, Input::Null)
    }

    /// [`Git::hub_git`], its standard input `input`.
    fn hub_git_with(&self, cache: &Path, args: &[&str], input: Input<'_>) -> Result<Ran, String> {
        let mut full: Vec<OsString> = Vec::new();
        for setting in ["credential.helper=", NO_HOOKS, "protocol.allow=never", "protocol.file.allow=always"] {
            full.push("-c".into());
            full.push(setting.into());
        }
        // (`gc.auto=0` would have `gc --auto` itself do nothing.)
        let upkeep: &[&str] = if args.first() == Some(&"gc") { &UPKEEP_WAITED_FOR } else { &NO_AUTO_UPKEEP };
        for setting in upkeep {
            full.push("-c".into());
            full.push((*setting).into());
        }
        full.extend(args.iter().map(OsString::from));
        let env: Vec<(OsString, OsString)> = vec![
            ("HOME".into(), cache.as_os_str().to_owned()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
        ];
        self.run(Some(cache), &full, input, Output::Capture, &env, true)
    }

    /// The commit `remote`'s branch is at, asked of the remote itself.
    pub fn remote_head(&self, cache: &Path, remote: &Remote, branch: &str) -> Result<Option<String>, String> {
        check_git_ref_name(branch)?;
        self.ensure_cache(cache)?;
        let wanted = format!("refs/heads/{branch}");
        let ran = self.read_remote(cache, remote, &["ls-remote", "--heads", "--", &remote.url, &wanted])?;
        if !ran.ok {
            return Err(format!("the hub could not read {}: {}", git_url_without_credentials(&remote.url), said(&ran.stderr)));
        }
        Ok(ran.text().lines().filter_map(|line| line.split_once('\t')).find(|(_, name)| name.trim() == wanted).map(|(sha, _)| sha.trim().to_owned()).filter(|sha| check_commit_sha(sha).is_ok()))
    }

    /// Pushes `commit` (in the cache) to `remote`'s `remote_branch` as a
    /// fast-forward alone: refused when the branch is not an ancestor of
    /// it, and never forced, so the remote refuses it too if the branch
    /// moved meanwhile. Holds the commits to nothing more
    /// ([`PushOptions::default`]); see [`Git::push_fast_forward_with`].
    pub fn push_fast_forward(&self, cache: &Path, remote: &Remote, commit: &str, remote_branch: &str) -> Result<Pushed, String> {
        self.push_fast_forward_with(cache, remote, commit, remote_branch, PushOptions::default())
    }

    /// [`Git::push_fast_forward`], with the repository's `options`: with
    /// `no_ai_attribution`, refused (nothing pushed, nothing changed) when
    /// a commit of its own carries AI attribution.
    pub fn push_fast_forward_with(&self, cache: &Path, remote: &Remote, commit: &str, remote_branch: &str, options: PushOptions) -> Result<Pushed, String> {
        check_commit_sha(commit)?;
        check_git_ref_name(remote_branch)?;
        let remote_branch = remote_branch.strip_prefix("refs/heads/").unwrap_or(remote_branch);
        check_git_ref_name(remote_branch)?;
        if !self.has_commit(cache, commit) {
            return Err("the hub does not hold the handoff's commit".into());
        }
        // The repository's own rule, whoever pushes and to whichever
        // branch: no AI trailer, author or committer on its own commits.
        if options.no_ai_attribution {
            self.no_ai_attribution(cache, commit, remote_branch)?;
        }
        let old = self.remote_head(cache, remote, remote_branch)?;
        self.push_seen(cache, remote, commit, remote_branch, old)
    }

    /// [`Git::push_fast_forward_with`], origin's `remote_branch` read just
    /// now as at `old` (none: origin has no such branch), so origin is not
    /// asked again ([`Git::remote_branch_state`] read it).
    pub fn push_fast_forward_seen(&self, cache: &Path, remote: &Remote, commit: &str, remote_branch: &str, old: Option<String>, options: PushOptions) -> Result<Pushed, String> {
        let remote_branch = self.may_go_up(cache, commit, remote_branch, old.as_deref(), options)?;
        self.push_seen(cache, remote, commit, remote_branch, old)
    }

    /// Whether [`Git::push_fast_forward_seen`] would push `commit`, held by
    /// `dir` (the hub's cache just synced, or one joined to it), as far as
    /// can be told before it does: refused as it would be, nothing asked of
    /// origin.
    pub fn check_fast_forward_seen(&self, dir: &Path, commit: &str, remote_branch: &str, old: Option<&str>, options: PushOptions) -> Result<(), String> {
        let remote_branch = self.may_go_up(dir, commit, remote_branch, old, options)?;
        old.map_or(Ok(()), |old| self.fast_forwards(dir, commit, remote_branch, old))
    }

    /// What a fast-forward of `remote_branch` (its short name said) to
    /// `commit` is held to whatever origin's branch is at.
    fn may_go_up<'b>(&self, dir: &Path, commit: &str, remote_branch: &'b str, old: Option<&str>, options: PushOptions) -> Result<&'b str, String> {
        check_commit_sha(commit)?;
        check_git_ref_name(remote_branch)?;
        let remote_branch = remote_branch.strip_prefix("refs/heads/").unwrap_or(remote_branch);
        check_git_ref_name(remote_branch)?;
        if let Some(old) = old {
            check_commit_sha(old)?;
        }
        if !self.has_commit(dir, commit) {
            return Err("the hub does not hold the handoff's commit".into());
        }
        if options.no_ai_attribution {
            self.no_ai_attribution(dir, commit, remote_branch)?;
        }
        Ok(remote_branch)
    }

    /// Refuses `commit` unless it is, or is built on, `old`, where origin's
    /// `remote_branch` is.
    fn fast_forwards(&self, dir: &Path, commit: &str, remote_branch: &str, old: &str) -> Result<(), String> {
        if old == commit || (self.has_commit(dir, old) && self.is_ancestor(dir, old, commit)) {
            return Ok(());
        }
        let replace = if !wip::is_protected_branch(remote_branch, None) { format!(" (or, rewritten on purpose, replace it: force_with_lease {old})") } else { String::new() };
        Err(format!("not a fast-forward: origin's `{remote_branch}` is at {}, which {} is not built on; merge or rebase onto it, publish, and push again{replace}", &old[..12], &commit[..12]))
    }

    /// The fast-forward itself, origin's branch at `old`. A branch origin
    /// did not have is made leased as absent
    /// (`--force-with-lease=refs/heads/<branch>:`), so one made meanwhile
    /// (even at an ancestor of `commit`) is refused by origin rather than
    /// moved on and taken; one it had is pushed unforced, so origin refuses
    /// it if it moved.
    fn push_seen(&self, cache: &Path, remote: &Remote, commit: &str, remote_branch: &str, old: Option<String>) -> Result<Pushed, String> {
        if let Some(old) = &old {
            if old == commit {
                return Ok(Pushed { old: Some(old.clone()), new: commit.to_owned(), pushed: false });
            }
            if !self.has_commit(cache, old) {
                self.sync_cache(cache, remote)?;
            }
            self.fast_forwards(cache, commit, remote_branch, old)?;
        }
        let refspec = format!("{commit}:refs/heads/{remote_branch}");
        let absent = format!("--force-with-lease=refs/heads/{remote_branch}:");
        let mut args = vec!["push", "--porcelain", "--no-verify", "--quiet"];
        if old.is_none() {
            args.push(absent.as_str());
        }
        args.extend(["--", remote.url.as_str(), refspec.as_str()]);
        // A fast-forward is tried again only while origin failed for a
        // while, never once it refused it; one that landed before origin
        // failed to say so is found there after. Neither for one that failed
        // past the retry budget or ran out of its own time: what happened is
        // said, and that it may have landed ([`push_failed`],
        // [`may_have_landed`]).
        let pushed = self.with_remote_retried(cache, remote, &args, |ran| {
            let Ok(ran) = ran else { return false };
            let all = format!("{} {}", ran.stderr, String::from_utf8_lossy(&ran.stdout));
            !all.contains("non-fast-forward") && !all.contains("rejected") && !all.contains("fetch first") && is_transient_remote_error(&all)
        });
        let (ran, tried) = pushed.map_err(|why| may_have_landed(why, PUSH_MAY_HAVE_LANDED))?;
        if !ran.ok {
            // Where origin's branch is after an earlier try was cut off. Not
            // at `commit`, or not to be read, whether that try landed is not
            // known, and never denied: someone may have moved the branch on
            // since.
            let now_at = (tried > 0).then(|| self.remote_head(cache, remote, remote_branch));
            if let Some(Ok(Some(head))) = &now_at {
                if head == commit {
                    return Ok(Pushed { old, new: commit.to_owned(), pushed: true });
                }
            }
            let why = push_said(&ran);
            let not_taken = not_taken(&ran, &format!("refs/heads/{remote_branch}"));
            // Origin's branch still where it was before the first try, and
            // nothing said of it having moved: no try landed.
            let unsure = match &now_at {
                None => false,
                Some(Err(_)) => true,
                Some(Ok(head)) => matches!(not_taken, NotTaken::Moved) || *head != old,
            };
            let mut failed = match not_taken {
                NotTaken::Moved if old.is_none() => match &now_at {
                    None => format!("origin's `{remote_branch}` was made meanwhile (it was not there a moment ago): nothing was pushed; read it again (git_remote_refs) and push to a branch of your own"),
                    Some(Err(unread)) => format!("origin has `{remote_branch}` now (it was not there a moment ago), and could not be read to tell whether this push made it: {unread}"),
                    Some(Ok(Some(head))) => format!("origin has `{remote_branch}` now (it was not there a moment ago), at {} and not {}: an earlier try of this push was cut off, so either it made the branch and someone moved it since, or someone else made it", &head[..12], &commit[..12]),
                    Some(Ok(None)) => format!("origin had `{remote_branch}` a moment ago (it was not there before) and has it no more: an earlier try of this push was cut off, so either it made the branch and someone deleted it since, or someone else made it"),
                },
                NotTaken::Moved => format!("origin refused the push as not a fast-forward (its `{remote_branch}` moved): {}", why.trim()),
                NotTaken::Refused => format!("origin refused the push to `{remote_branch}`: {}", why.trim()),
                NotTaken::Failed => push_failed(&ran),
            };
            if unsure && !failed.ends_with(PUSH_MAY_HAVE_LANDED) {
                failed.push_str(PUSH_MAY_HAVE_LANDED);
            }
            return Err(failed);
        }
        Ok(Pushed { old, new: commit.to_owned(), pushed: true })
    }

    /// Replaces origin's `remote_branch` (any branch but a protected one:
    /// [`rewritable_branch`], origin's default branch read from origin
    /// first and refused when it cannot be, never guessed) with `commit`,
    /// whatever their history, only while origin's branch is at `expected`
    /// (a full commit id): read first, and leased to origin
    /// (`--force-with-lease=refs/heads/<branch>:<expected>`) so a branch
    /// moved meanwhile is refused by origin itself. Never makes a branch,
    /// never a bare `--force`. With `no_ai_attribution`, every commit of
    /// its own not on the base is checked, origin's branch tip no
    /// exception (it is being replaced). Never a commit sharing no history
    /// with origin's default branch
    /// ([`Git::check_shares_history_with_default`]; the cache synced first).
    /// Origin already at `commit`, as leased: nothing to do.
    pub fn push_with_lease(&self, cache: &Path, remote: &Remote, commit: &str, remote_branch: &str, expected: &str, options: PushOptions) -> Result<Pushed, String> {
        let remote_branch = self.check_push_with_lease(cache, remote, commit, remote_branch, expected, options)?;
        if expected == commit {
            return Ok(Pushed { old: Some(expected.to_owned()), new: commit.to_owned(), pushed: false });
        }
        let lease = format!("--force-with-lease=refs/heads/{remote_branch}:{expected}");
        let refspec = format!("{commit}:refs/heads/{remote_branch}");
        let ran = self.with_remote(cache, remote, &["push", "--porcelain", "--no-verify", "--quiet", &lease, "--", &remote.url, &refspec]).map_err(|why| may_have_landed(why, PUSH_MAY_HAVE_LANDED))?;
        if !ran.ok {
            let why = push_said(&ran);
            return Err(match not_taken(&ran, &format!("refs/heads/{remote_branch}")) {
                NotTaken::Moved => format!("lease mismatch: origin refused the replace (its `{remote_branch}` moved off {}): {}", &expected[..12], why.trim()),
                NotTaken::Refused => format!("origin refused the replace of `{remote_branch}`: {}", why.trim()),
                NotTaken::Failed => push_failed(&ran),
            });
        }
        Ok(Pushed { old: Some(expected.to_owned()), new: commit.to_owned(), pushed: true })
    }

    /// All [`Git::push_with_lease`] holds `commit` to before it pushes,
    /// origin's branch read as at `expected` among it: of `dir`, the hub's
    /// cache just synced or one joined to it. Says the branch's short name.
    pub fn check_push_with_lease(&self, dir: &Path, remote: &Remote, commit: &str, remote_branch: &str, expected: &str, options: PushOptions) -> Result<String, String> {
        check_commit_sha(commit)?;
        check_lease(expected)?;
        named_branch(remote_branch)?;
        if !self.has_commit(dir, commit) {
            return Err("the hub does not hold the handoff's commit".into());
        }
        // Origin's own default branch, asked of origin: fail-closed.
        let default = self.remote_default_branch(dir, remote)?;
        let remote_branch = rewritable_branch(remote_branch, default.as_deref())?;
        // First: on an unrelated history the commits at fault are mostly
        // not the caller's to rewrite.
        self.check_shares_history_with_default(dir, default.as_deref(), commit)?;
        if options.no_ai_attribution {
            self.no_ai_attribution_with(dir, commit, &remote_branch, false)?;
        }
        match self.remote_head(dir, remote, &remote_branch)? {
            None => Err(format!("lease mismatch: origin has no branch `{remote_branch}`, so there is nothing to replace; push it without force_with_lease to make it")),
            Some(actual) if actual != expected => Err(format!("lease mismatch: origin's `{remote_branch}` is at {}, not the expected {}; nothing was pushed", &actual[..12], &expected[..12])),
            Some(_) => Ok(remote_branch),
        }
    }

    /// Deletes origin's `remote_branch` (any branch but a protected one,
    /// as [`Git::push_with_lease`] holds it, origin's default branch read
    /// first, fail-closed), always leased to the commit it is at (`lease`
    /// when given, else the one just read), so a branch moved meanwhile is
    /// refused by origin. A branch already gone: nothing to do when
    /// `missing_ok`, else (a lease the caller named) refused. The hub's
    /// cache forgets the branch too.
    pub fn delete_branch(&self, cache: &Path, remote: &Remote, remote_branch: &str, lease: Option<&str>, missing_ok: bool) -> Result<Deleted, String> {
        named_branch(remote_branch)?;
        if let Some(lease) = lease {
            check_lease(lease)?;
        }
        let default = self.remote_default_branch(cache, remote)?;
        let remote_branch = rewritable_branch(remote_branch, default.as_deref())?;
        let Some(actual) = self.remote_head(cache, remote, &remote_branch)? else {
            return match lease {
                Some(lease) if !missing_ok => Err(format!("lease mismatch: origin has no branch `{remote_branch}` (expected at {})", &lease[..12])),
                _ => Ok(Deleted { old: None, deleted: false }),
            };
        };
        if let Some(lease) = lease.filter(|lease| *lease != actual) {
            return Err(format!("lease mismatch: origin's `{remote_branch}` is at {}, not the expected {}; nothing was deleted", &actual[..12], &lease[..12]));
        }
        let leased = format!("--force-with-lease=refs/heads/{remote_branch}:{actual}");
        let refspec = format!(":refs/heads/{remote_branch}");
        let ran = self.with_remote(cache, remote, &["push", "--porcelain", "--no-verify", "--quiet", &leased, "--", &remote.url, &refspec]).map_err(|why| may_have_landed(why, DELETION_MAY_HAVE_LANDED))?;
        if !ran.ok {
            let why = push_said(&ran);
            return Err(match not_taken(&ran, &format!("refs/heads/{remote_branch}")) {
                NotTaken::Moved => format!("lease mismatch: origin refused the deletion (its `{remote_branch}` moved off {}): {}", &actual[..12], why.trim()),
                NotTaken::Refused => format!("origin refused the deletion of `{remote_branch}`: {}", why.trim()),
                NotTaken::Failed => deletion_failed(&ran),
            });
        }
        // The cache's copies of it go too (best effort).
        self.forget_branch(cache, &remote_branch, &actual);
        Ok(Deleted { old: Some(actual), deleted: true })
    }

    /// Deletes each of `branches` (a branch, and the commit the caller
    /// leases it at, if any) on origin in one push, every one leased to the
    /// commit it is at. The whole batch is checked before origin is changed
    /// at all: 1 to [`DELETE_BATCH_MOST`] distinct names, each a branch
    /// ([`named_branch`]), none protected nor origin's default branch (read
    /// from origin in the same one `ls-remote` that reads every tip,
    /// fail-closed): one that is, and nothing is deleted. A branch origin
    /// does not have is `already_absent` (refused, `failed`, when the
    /// caller leased it and `missing_ok` is off); one whose lease does not
    /// hold is `failed` and left as it is; the rest go in one push, each
    /// said as origin answered it, with origin's error line about that
    /// branch and never another's. The hub's cache forgets each deleted.
    pub fn delete_branches(&self, cache: &Path, remote: &Remote, branches: &[(String, Option<String>)], missing_ok: bool) -> Result<BatchDeleted, String> {
        if branches.is_empty() || branches.len() > DELETE_BATCH_MOST {
            return Err(format!("a batch deletion names 1 to {DELETE_BATCH_MOST} branches, not {}", branches.len()));
        }
        let mut named: Vec<(String, Option<String>)> = Vec::with_capacity(branches.len());
        for (branch, lease) in branches {
            let branch = named_branch(branch)?;
            if let Some(lease) = lease {
                check_lease(lease).map_err(|why| format!("`{branch}`: {why}"))?;
            }
            if named.iter().any(|(seen, _)| *seen == branch) {
                return Err(format!("`{branch}` is named twice: name each branch once"));
            }
            named.push((branch, lease.clone()));
        }
        let refs = self.ls_remote(cache, remote, true, false)?;
        let default = known_default(&refs).map_err(|why| format!("nothing was deleted: {why}"))?;
        for (branch, _) in &named {
            rewritable_branch(branch, default.as_deref()).map_err(|why| format!("nothing was deleted: {why}"))?;
        }
        let mut out = BatchDeleted::default();
        let mut planned: Vec<(String, String)> = Vec::new();
        for (branch, lease) in named {
            match (refs.get(&format!("refs/heads/{branch}")).map(|r| r.sha.clone()), lease) {
                (None, Some(lease)) if !missing_ok => out.failed.push((branch.clone(), format!("lease mismatch: origin has no branch `{branch}` (expected at {})", &lease[..12]))),
                (None, _) => out.already_absent.push(branch),
                (Some(actual), Some(lease)) if lease != actual => {
                    out.failed.push((branch.clone(), format!("lease mismatch: origin's `{branch}` is at {}, not the expected {}; it was not deleted", &actual[..12], &lease[..12])));
                }
                (Some(actual), _) => planned.push((branch, actual)),
            }
        }
        if planned.is_empty() {
            return Ok(out);
        }
        // Never `--quiet`: it drops the porcelain lines when every ref goes,
        // and each one's outcome is read from them.
        let mut args: Vec<String> = ["push", "--porcelain", "--no-verify"].iter().map(|a| (*a).to_owned()).collect();
        args.extend(planned.iter().map(|(branch, actual)| format!("--force-with-lease=refs/heads/{branch}:{actual}")));
        args.push("--".into());
        args.push(remote.url.clone());
        args.extend(planned.iter().map(|(branch, _)| format!(":refs/heads/{branch}")));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let ran = self.with_remote(cache, remote, &args).map_err(|why| may_have_landed(why, DELETION_MAY_HAVE_LANDED))?;
        let answers = ref_answers(&ran);
        for (branch, actual) in planned {
            let remote_ref = format!("refs/heads/{branch}");
            let why = |summary: &str| ref_reason(&ran.stderr, &remote_ref).map_or_else(|| summary.to_owned(), |reason| format!("{summary} / {reason}"));
            match answers.get(&remote_ref) {
                Some(('-', _)) => {
                    self.forget_branch(cache, &branch, &actual);
                    out.deleted.push((branch, actual));
                }
                Some((_, summary)) if ref_moved(summary, &ran.stderr, &remote_ref) => out.failed.push((branch.clone(), format!("lease mismatch: origin refused the deletion (its `{branch}` moved off {}): {}", &actual[..12], why(summary)))),
                Some((_, summary)) if summary.contains(NEVER_REPORTED) => out.failed.push((branch.clone(), format!("the deletion failed: {}{DELETION_MAY_HAVE_LANDED}", why(summary)))),
                Some((_, summary)) => out.failed.push((branch.clone(), format!("origin refused the deletion of `{branch}`: {}", why(summary)))),
                None if ran.ok => out.failed.push((branch.clone(), format!("origin said nothing of `{branch}`: check it with git_remote_refs"))),
                None => out.failed.push((branch.clone(), deletion_failed(&ran))),
            }
        }
        Ok(out)
    }

    /// Forgets a branch deleted on origin in the hub's cache (best effort):
    /// its tracking ref, at the commit it was, and its `git_fetch` copy
    /// (`refs/pill/origin/heads/<branch>`), wherever that was. What they were
    /// at is pinned first ([`Git::pin_dropped`]): a ref whose commit cannot be
    /// stays, for the next sync to.
    fn forget_branch(&self, cache: &Path, branch: &str, was: &str) {
        let fetched = format!("{HEAD_COPIES_PREFIX}{branch}");
        for (name, at) in [(format!("{ORIGIN_PREFIX}{branch}"), Some(was.to_owned())), (fetched.clone(), self.resolve(cache, &fetched))] {
            let Some(at) = at else { continue };
            if self.pin_dropped(cache, &at).is_ok() {
                let _ = self.hub_git(cache, &["update-ref", "-d", &name, &at]);
            }
        }
    }

    /// What origin says of itself ([`RemoteRefs`]), asked of origin with
    /// one `git ls-remote --symref` (its key through the one-shot askpass):
    /// its default branch and `HEAD` always, its branches with `heads`, its
    /// tags with `tags`. Its pull-request and other refs are never asked.
    pub fn ls_remote(&self, cache: &Path, remote: &Remote, heads: bool, tags: bool) -> Result<RemoteRefs, String> {
        self.ensure_cache(cache)?;
        let mut args = vec!["ls-remote", "--symref", "--", remote.url.as_str(), "HEAD"];
        if heads {
            args.push("refs/heads/*");
        }
        if tags {
            args.push("refs/tags/*");
        }
        let ran = self.read_remote(cache, remote, &args)?;
        if !ran.ok {
            return Err(format!("the hub could not read {}: {}", git_url_without_credentials(&remote.url), said(&ran.stderr)));
        }
        let refs = parse_ls_remote(&ran.text(), heads, tags);
        self.remember_default_branch(cache, refs.default_branch.as_deref());
        Ok(refs)
    }

    /// Origin's tags alone. `--tags` has origin send no other ref; the name of
    /// one would not have it send fewer, as git picks those out of its answer.
    fn remote_tags(&self, cache: &Path, remote: &Remote) -> Result<RemoteRefs, String> {
        let ran = self.read_remote(cache, remote, &["ls-remote", "--tags", "--", &remote.url])?;
        if !ran.ok {
            return Err(format!("the hub could not read {}: {}", git_url_without_credentials(&remote.url), said(&ran.stderr)));
        }
        Ok(parse_ls_remote(&ran.text(), false, true))
    }

    /// Keeps origin's default branch, as origin just named it, in the
    /// hub's cache (`refs/remotes/origin/HEAD`), for
    /// [`Git::cached_default_branch`] when origin cannot be read (best
    /// effort). Written from reads that hold no cache lock (the hub's
    /// `git_remote_refs`) on purpose: one `symbolic-ref` is atomic under
    /// git's own ref lock, and a race leaves whichever write lands last
    /// (not always the newer answer): the next read of origin writes it
    /// again. Never cancelled: a `symbolic-ref` ended partway could leave its
    /// `HEAD.lock` and refuse every write after it.
    fn remember_default_branch(&self, cache: &Path, branch: Option<&str>) {
        let Some(branch) = branch.and_then(|b| origin_branch(b).ok()) else { return };
        let target = format!("refs/remotes/origin/{branch}");
        let git = self.uncancelled();
        if check_git_ref_name(&target).is_ok() && git.cached_default_branch(cache).as_deref() != Some(branch.as_str()) {
            let _ = git.hub_git(cache, &["symbolic-ref", "refs/remotes/origin/HEAD", &target]);
        }
    }

    /// Origin's default branch (what its `HEAD` names), asked of origin
    /// itself: an error when origin cannot be read, so a caller that
    /// rewrites or deletes refuses rather than guesses; none when origin
    /// names none (an empty repository).
    pub fn remote_default_branch(&self, cache: &Path, remote: &Remote) -> Result<Option<String>, String> {
        let refs = self.ls_remote(cache, remote, false, false).map_err(|why| format!("{why} (origin's default branch must be known before a branch is replaced or deleted, or a handoff tagged)"))?;
        known_default(&refs)
    }

    /// Origin's default branch (as [`Git::remote_default_branch`] reads
    /// it, fail-closed) and the commit its `branch` is at (none: origin has
    /// no such branch), both from one `git ls-remote --symref -- <url> HEAD
    /// refs/heads/<branch>`: what a fast-forward reads of origin before it
    /// pushes.
    pub fn remote_branch_state(&self, cache: &Path, remote: &Remote, branch: &str) -> Result<(Option<String>, Option<String>), String> {
        let wanted = format!("refs/heads/{branch}");
        check_git_ref_name(&wanted)?;
        self.ensure_cache(cache)?;
        let ran = self.read_remote(cache, remote, &["ls-remote", "--symref", "--", &remote.url, "HEAD", &wanted])?;
        if !ran.ok {
            return Err(format!("the hub could not read {}: {} (origin's default branch must be known before a push)", git_url_without_credentials(&remote.url), said(&ran.stderr)));
        }
        let refs = parse_ls_remote(&ran.text(), true, false);
        self.remember_default_branch(cache, refs.default_branch.as_deref());
        Ok((known_default(&refs)?, refs.get(&wanted).map(|r| r.sha.clone())))
    }

    /// Fetches origin's `branch` or `tag` (one alone) into the hub's cache
    /// (`+refs/heads/<b>:refs/pill/origin/heads/<b>`,
    /// `+refs/tags/<t>:refs/pill/origin/tags/<t>`), and says the commit it
    /// names. Never another ref, and never into `refs/remotes/origin/*`
    /// (what [`Git::sync_cache`] keeps). The copy stays until a sync finds
    /// origin no longer stands behind it ([`Git::stale_copies`]).
    pub fn fetch_origin_ref(&self, cache: &Path, remote: &Remote, branch: Option<&str>, tag: Option<&str>) -> Result<FetchedRef, String> {
        let (remote_ref, cache_ref, what) = match (branch, tag) {
            (Some(branch), None) => {
                let branch = origin_branch(branch)?;
                (format!("refs/heads/{branch}"), format!("{HEAD_COPIES_PREFIX}{branch}"), format!("branch `{branch}`"))
            }
            (None, Some(tag)) => {
                let tag = named_tag(tag)?;
                (format!("refs/tags/{tag}"), format!("{TAG_COPIES_PREFIX}{tag}"), format!("tag `{tag}`"))
            }
            _ => return Err("name a branch or a tag, one alone".into()),
        };
        check_git_ref_name(&cache_ref)?;
        self.ensure_cache(cache)?;
        let refspec = format!("+{remote_ref}:{cache_ref}");
        let was = self.commit_at(cache, &cache_ref)?;
        let unpinned = self.unpinned(cache)?;
        if let Some(was) = &was {
            self.set_unpinned(cache, &unpinned.iter().chain([was]).cloned().collect())?;
        }
        let ran = self.read_remote(cache, remote, &["fetch", "--no-tags", "--no-write-fetch-head", "--quiet", "--", &remote.url, &refspec]);
        // Whatever the fetch came to, as a sync's.
        let git = self.uncancelled();
        let at = git.resolve(cache, &cache_ref);
        let kept = was.map_or(Ok(()), |was| {
            // Moved off it, not on from it: dropped, as far as this ref tells.
            if !at.as_ref().is_some_and(|at| *at == was || git.is_ancestor(cache, &was, at)) {
                git.pin_dropped(cache, &was)?;
            }
            // (What an earlier fetch left there is still the next sync's.)
            self.set_unpinned(cache, &unpinned)
        });
        let ran = ran?;
        if !ran.ok {
            let why = said(&ran.stderr);
            return Err(if why.contains("couldn't find remote ref") || why.contains("could not find remote ref") {
                match branch {
                    // A commit's id, asked for as a branch.
                    Some(id) if id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit()) => format!("origin has no {what} (to fetch a commit id directly, pass `commit` instead of `branch`)"),
                    _ => format!("origin has no {what}"),
                }
            } else {
                format!("the hub could not fetch {what} from {}: {why}", git_url_without_credentials(&remote.url))
            });
        }
        kept?;
        let commit = at.ok_or_else(|| format!("origin's {what} names no commit"))?;
        Ok(FetchedRef { remote_ref, cache_ref, commit })
    }

    /// Fetches `commit` (a full id) from origin into the hub's cache, and
    /// says it. Origin is always asked: one the cache holds already (dropped
    /// from origin since, or taken in for a push that failed) is never said
    /// to be origin's for that alone. A tag, tree or file by its id is
    /// refused, never peeled.
    ///
    /// No branch need reach it, so it is pinned as what origin dropped is
    /// ([`DROPPED_PIN_TTL`]): kept while it is sent on, and let go of by a
    /// later sync, at once where a branch of origin's has it.
    pub fn fetch_origin_commit(&self, cache: &Path, remote: &Remote, commit: &str) -> Result<String, String> {
        check_commit_sha(commit)?;
        if commit == ZERO_OID {
            return Err("the all-zero commit id names no commit".into());
        }
        self.ensure_cache(cache)?;
        // Git asks origin nothing of what is held and reached from a ref
        // here, so what is held is asked for from a repository without it.
        let held = self.object_kind(cache, commit)?.as_deref() == Some("commit");
        if held {
            self.check_origin_gives(remote, commit)?;
        }
        if held && self.has_connected_commit(cache, commit) {
            self.pin_dropped(cache, commit)?;
        } else {
            let temp_ref = format!("{FETCH_PREFIX}{}", unique_name("commit-"));
            check_git_ref_name(&temp_ref)?;
            let fetched = self.fetch_commit_onto(cache, remote, commit, &temp_ref);
            // However it ended, its call cancelled too.
            let deleted = self.uncancelled().delete_ref(cache, &temp_ref);
            fetched?;
            deleted?;
        }
        Ok(commit.to_owned())
    }

    /// Fetches `commit` from origin onto the cache's `temp_ref`, checks it
    /// is that commit, and pins it before the caller lets go of the ref.
    fn fetch_commit_onto(&self, cache: &Path, remote: &Remote, commit: &str, temp_ref: &str) -> Result<(), String> {
        let refspec = format!("+{commit}:{temp_ref}");
        let ran = self.read_remote(cache, remote, &["fetch", "--no-tags", "--no-write-fetch-head", "--quiet", "--", &remote.url, &refspec])?;
        if !ran.ok {
            return Err(commit_fetch_error(commit, &remote.url, &ran.stderr));
        }
        match self.object_kind(cache, temp_ref)?.as_deref() {
            Some("commit") if self.resolve(cache, temp_ref).as_deref() == Some(commit) => self.pin_dropped(cache, commit),
            Some("commit") | None => Err(format!("origin gave the hub no commit `{commit}`")),
            Some(kind) => Err(format!("origin's `{commit}` is a {kind}, not a commit")),
        }
    }

    /// Refuses `commit` unless origin gives it now, asked from an empty
    /// repository of this call's own: the commit alone where origin can
    /// leave out its files, else with them, never its history.
    fn check_origin_gives(&self, remote: &Remote, commit: &str) -> Result<(), String> {
        // The repository inside a private folder: a key's file goes beside it.
        let scratch = Scratch(std::env::temp_dir().join(unique_name("pill-gh-commit-probe-")));
        private_dir(&scratch.0)?;
        let probe = scratch.0.join("probe.git");
        self.ensure_cache(&probe)?;
        let refspec = format!("+{commit}:refs/pill/probe");
        let ran = self.read_remote(&probe, remote, &["fetch", "--no-tags", "--no-write-fetch-head", "--depth=1", "--filter=tree:0", "--quiet", "--", &remote.url, &refspec])?;
        if ran.ok {
            Ok(())
        } else {
            Err(commit_fetch_error(commit, &remote.url, &ran.stderr))
        }
    }

    /// What kind of object `name` is in `dir` (`commit`, `tag`, `tree` or
    /// `blob`), an annotated tag never peeled; none only when git says it is
    /// not there and nothing else. (It says the same of one it could not
    /// read, after why: an error here, never none.)
    fn object_kind(&self, dir: &Path, name: &str) -> Result<Option<String>, String> {
        let ran = self.hub_git_with(dir, &["cat-file", "--batch-check=%(objecttype)"], Input::Bytes(format!("{name}\n").into_bytes()))?;
        let line = ran.line();
        match line.as_str() {
            "commit" | "tag" | "tree" | "blob" if ran.ok => Ok(Some(line)),
            _ if ran.ok && ran.stderr.trim().is_empty() && line == format!("{name} missing") => Ok(None),
            _ => Err(format!("git cat-file failed: {}", if ran.stderr.trim().is_empty() { line } else { said(&ran.stderr) })),
        }
    }

    /// Origin's default branch as the hub's cache last heard it from origin
    /// (`refs/remotes/origin/HEAD`, kept by [`Git::ls_remote`]): none when
    /// it never did, or names no branch a read takes.
    pub fn cached_default_branch(&self, cache: &Path) -> Option<String> {
        if !cache.join("HEAD").is_file() {
            return None;
        }
        let ran = self.hub_git(cache, &["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"]).ok()?;
        let line = ran.line();
        let branch = line.strip_prefix("refs/remotes/origin/").filter(|_| ran.ok)?;
        origin_branch(branch).ok()
    }

    /// The commit the hub's cache last held of origin's `branch`, for a
    /// read served from it when origin cannot be reached: the newer of its
    /// `git_fetch` copy (`refs/pill/origin/heads/<branch>`) and its synced
    /// tracking ref (`refs/remotes/origin/<branch>`): the one built on the
    /// other, else the later committed (the `git_fetch` copy on a tie).
    /// Says the ref origin names it by (`refs/heads/<branch>`) and its
    /// commit; none when the cache holds neither (or is none).
    pub fn cached_branch_commit(&self, cache: &Path, branch: &str) -> Result<Option<(String, String)>, String> {
        let branch = origin_branch(branch)?;
        if !cache.join("HEAD").is_file() {
            return Ok(None);
        }
        let fetched = self.resolve(cache, &format!("{HEAD_COPIES_PREFIX}{branch}"));
        let synced = self.resolve(cache, &format!("refs/remotes/origin/{branch}"));
        let commit = match (fetched, synced) {
            (None, None) => return Ok(None),
            (Some(one), None) | (None, Some(one)) => one,
            (Some(fetched), Some(synced)) if fetched == synced => fetched,
            (Some(fetched), Some(synced)) => {
                let synced_newer = if self.is_ancestor(cache, &synced, &fetched) {
                    false
                } else {
                    self.is_ancestor(cache, &fetched, &synced) || self.committed_at(cache, &synced)? > self.committed_at(cache, &fetched)?
                };
                if synced_newer {
                    synced
                } else {
                    fetched
                }
            }
        };
        Ok(Some((format!("refs/heads/{branch}"), commit)))
    }

    /// When a commit was committed (`%ct`, seconds).
    fn committed_at(&self, dir: &Path, sha: &str) -> Result<i64, String> {
        check_commit_sha(sha)?;
        let line = self.hub_git(dir, &["show", "-s", "--format=%ct", sha]).and_then(|ran| if ran.ok { Ok(ran.line()) } else { Err(format!("git show failed: {}", said(&ran.stderr))) })?;
        line.parse().map_err(|_| format!("git show said no time for {}", &sha[..12]))
    }

    /// Bundles `commit` (in the hub's cache) for a receiver as
    /// `refs/heads/<branch>`, cut at its parents: the commit alone, its
    /// parents the bundle's prerequisites (none for a root commit), so
    /// whatever history the receiver lacks goes to it as a bridge
    /// ([`Git::build_bridge_for`]). The ref it is bundled under is the
    /// cache's for the moment it takes, and goes however it ends. `most`:
    /// the bytes its receiver takes, held to by the caller; a large one is
    /// made in less time where it fits either way ([`one_neighbour`]). Says
    /// the commit the bundle is measured from: its first parent, else itself.
    pub fn bundle_commit(&self, cache: &Path, commit: &str, branch: &str, most: u64, out: &Path) -> Result<String, String> {
        check_commit_sha(commit)?;
        check_git_ref_name(branch)?;
        let name = format!("refs/heads/{branch}");
        check_git_ref_name(&name)?;
        if !self.has_commit(cache, commit) {
            return Err("the hub does not hold that commit".into());
        }
        let parents = self.parents(cache, commit)?;
        let alone: String = std::iter::once(format!("{commit}\n")).chain(parents.iter().map(|p| format!("^{p}\n"))).collect();
        let near = one_neighbour(self.disk_usage(cache, &alone), most);
        let made = self.hub_git(cache, &["update-ref", &name, commit, ""])?;
        if !made.ok {
            return Err(format!("git update-ref failed: {}", said(&made.stderr)));
        }
        // No reachability bitmap (see `BUNDLE_NO_BITMAPS`): the cache is
        // bare, so `git gc` writes one by default.
        let mut args: Vec<String> = vec!["-c".into(), BUNDLE_NO_BITMAPS.into()];
        if near {
            args.extend(["-c".into(), BUNDLE_ONE_NEIGHBOUR.into()]);
        }
        args.extend(["bundle".into(), "create".into(), "--quiet".into(), out.to_string_lossy().into_owned(), name.clone()]);
        args.extend(parents.iter().map(|p| format!("^{p}")));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let _ = std::fs::remove_file(out);
        let bundled = self.hub_git(cache, &args);
        let _ = self.hub_git(cache, &["update-ref", "-d", &name, commit]);
        let bundled = bundled?;
        if !bundled.ok {
            let _ = std::fs::remove_file(out);
            return Err(format!("the commit could not be bundled: {}", said(&bundled.stderr)));
        }
        Ok(parents.first().cloned().unwrap_or_else(|| commit.to_owned()))
    }

    /// Pushes a new tag `tag` to origin at `commit` (in the cache):
    /// lightweight, or annotated with `message` (tagged by the commit's own
    /// committer). Never over a tag origin has (delete it first), and, with
    /// `no_ai_attribution`, never for a commit whose history (not on the
    /// base) or a message that carries AI attribution. Origin refuses a tag
    /// made meanwhile itself (no `+`, no `--force`).
    pub fn push_tag(&self, cache: &Path, remote: &Remote, tag: &str, commit: &str, message: Option<&str>, options: PushOptions) -> Result<TagPushed, String> {
        let TagChecked { tag, noted } = self.check_push_tag(cache, remote, tag, commit, message, options)?;
        let remote_ref = format!("refs/tags/{tag}");
        let annotated = noted.is_some();
        let object = match noted {
            None => commit.to_owned(),
            Some(TagNote { message, name, email }) => {
                let at = unix_now();
                let body = format!("object {commit}\ntype commit\ntag {tag}\ntagger {name} <{email}> {at} +0000\n\n{message}\n");
                let made = self.hub_git_with(cache, &["mktag"], Input::Bytes(body.into_bytes()))?;
                let sha = made.line();
                if !made.ok || check_commit_sha(&sha).is_err() {
                    return Err(format!("the tag could not be made: {}", said(&made.stderr)));
                }
                sha
            }
        };
        let refspec = format!("{object}:{remote_ref}");
        let ran = self.with_remote(cache, remote, &["push", "--porcelain", "--no-verify", "--quiet", "--", &remote.url, &refspec]).map_err(|why| may_have_landed(why, PUSH_MAY_HAVE_LANDED))?;
        if !ran.ok {
            let why = push_said(&ran);
            return Err(if why.contains("already exists") || why.contains("rejected") {
                format!("origin refused tag `{tag}` (made meanwhile, or held by a rule): {}", why.trim())
            } else {
                push_failed(&ran)
            });
        }
        Ok(TagPushed { tag, object, commit: commit.to_owned(), annotated })
    }

    /// All [`Git::push_tag`] holds a tag to before it makes and pushes it,
    /// origin's own tags and branches read among it: of `dir`, the hub's
    /// cache just synced or one joined to it.
    pub fn check_push_tag(&self, dir: &Path, remote: &Remote, tag: &str, commit: &str, message: Option<&str>, options: PushOptions) -> Result<TagChecked, String> {
        let tag = pushable_tag(tag)?;
        check_commit_sha(commit)?;
        if !self.has_commit(dir, commit) {
            return Err("the hub does not hold that commit: publish it, or name one on origin".into());
        }
        let message = message.map(str::trim).filter(|m| !m.is_empty());
        if let Some(message) = message {
            if message.len() > TAG_MESSAGE_MOST || message.contains('\0') {
                return Err(format!("a tag's message is at most {} KiB of text", TAG_MESSAGE_MOST >> 10));
            }
        }
        if options.no_ai_attribution {
            if let Some(line) = message.and_then(|m| m.lines().find(|line| wip::ai_trailer(line))) {
                return Err(format!(
                    "refused: the tag's message carries AI attribution (`{}`), and this repository has `no_ai_attribution` enabled in its project repository settings; nothing was pushed",
                    line.trim().chars().take(120).collect::<String>()
                ));
            }
        }
        // Read before the commit's history is: it is held to origin's default
        // branch, which the cache may not have heard yet.
        let remote_ref = format!("refs/tags/{tag}");
        let refs = self.ls_remote(dir, remote, true, true)?;
        if options.no_ai_attribution {
            self.no_ai_attribution_tag(dir, commit, &tag)?;
        }
        if let Some(there) = refs.get(&remote_ref) {
            return Err(format!("origin has tag `{tag}` already (at {}): a tag is never overwritten; delete it first (git_tag action delete), then push it again", &there.commit()[..12]));
        }
        // Never a tag that would shadow a branch in every clone that
        // fetches tags (`git log main` reading `refs/tags/main`).
        if refs.get(&format!("refs/heads/{tag}")).is_some() || wip::is_protected_branch(&tag, refs.default_branch.as_deref()) {
            return Err(format!("`{tag}` names a branch on origin (or a protected one): a tag never takes a branch's name; name the tag otherwise"));
        }
        let Some(message) = message else { return Ok(TagChecked { tag, noted: None }) };
        let who = self.hub_git(dir, &["log", "-1", "--no-show-signature", "--format=%cn%x00%ce", commit, "--"])?;
        if !who.ok {
            return Err(format!("the commit's committer could not be read: {}", said(&who.stderr)));
        }
        let who = who.line();
        let (name, email) = who.split_once('\0').ok_or("the commit's committer could not be read")?;
        if name.trim().is_empty() || name.contains(['<', '>', '\n']) || email.contains(['<', '>', '\n']) {
            return Err("the commit's committer cannot tag it: name it plainly".into());
        }
        if options.no_ai_attribution && wip::ai_identity(name, email) {
            return Err("refused: the commit's committer, who would tag it, is an AI identity, and this repository has `no_ai_attribution` enabled; nothing was pushed".into());
        }
        Ok(TagChecked { tag, noted: Some(TagNote { message: message.to_owned(), name: name.to_owned(), email: email.to_owned() }) })
    }

    /// Deletes origin's tag `tag`, leased to what it points at: `expected`
    /// when given (its own object, or for an annotated tag the commit it
    /// names), else what was just read, so a tag moved meanwhile is refused
    /// by origin. A tag already gone: nothing to do unless `expected` was
    /// named (refused then). The hub's cache forgets the tag too.
    pub fn delete_tag(&self, cache: &Path, remote: &Remote, tag: &str, expected: Option<&str>) -> Result<TagDeleted, String> {
        let tag = named_tag(tag)?;
        if wip::is_protected_tag(&tag) {
            return Err(release_tag_refused(&tag, "deleted"));
        }
        if let Some(expected) = expected {
            check_lease(expected)?;
        }
        let remote_ref = format!("refs/tags/{tag}");
        let refs = self.ls_remote(cache, remote, false, true)?;
        let Some(there) = refs.get(&remote_ref).cloned() else {
            return match expected {
                Some(expected) => Err(format!("lease mismatch: origin has no tag `{tag}` (expected at {})", &expected[..12])),
                None => Ok(TagDeleted { old: None, deleted: false }),
            };
        };
        if let Some(expected) = expected.filter(|e| *e != there.sha && Some(*e) != there.peeled.as_deref()) {
            return Err(format!("lease mismatch: origin's tag `{tag}` is at {}, not the expected {}; nothing was deleted", &there.commit()[..12], &expected[..12]));
        }
        let leased = format!("--force-with-lease={remote_ref}:{}", there.sha);
        let refspec = format!(":{remote_ref}");
        let ran = self.with_remote(cache, remote, &["push", "--porcelain", "--no-verify", "--quiet", &leased, "--", &remote.url, &refspec]).map_err(|why| may_have_landed(why, DELETION_MAY_HAVE_LANDED))?;
        if !ran.ok {
            let why = push_said(&ran);
            return Err(match not_taken(&ran, &remote_ref) {
                NotTaken::Moved => format!("lease mismatch: origin refused the deletion (its tag `{tag}` moved): {}", why.trim()),
                NotTaken::Refused => format!("origin refused the deletion of tag `{tag}`: {}", why.trim()),
                NotTaken::Failed => deletion_failed(&ran),
            });
        }
        self.forget_tag(cache, &tag, there.commit());
        Ok(TagDeleted { old: Some(there.sha), deleted: true })
    }

    /// Forgets a tag deleted on origin, where it was at the commit `was`, in
    /// the hub's cache (best effort): its `git_fetch` copy, wherever that was.
    /// Both commits are pinned first, as [`Git::forget_branch`] does (origin's
    /// where the cache has it: it may never have been fetched): a copy
    /// whose commit cannot be stays, for the next sync to.
    fn forget_tag(&self, cache: &Path, tag: &str, was: &str) {
        let _ = self.pin_dropped(cache, was);
        let copy = format!("{TAG_COPIES_PREFIX}{tag}");
        if self.commit_at(cache, &copy).and_then(|at| at.map_or(Ok(()), |at| self.pin_dropped(cache, &at))).is_ok() {
            let _ = self.hub_git(cache, &["update-ref", "-d", &copy]);
        }
    }

    // ------------------------------------------------------------- bridge

    /// Builds, in `cache` (a full repository holding `base`), a pack that
    /// gives a receiver lacking `base` the history it needs for a handoff
    /// based on it, and says how the receiver's shallow boundary moves:
    /// [`Git::build_bridge_for`] with `base` its one target.
    pub fn build_bridge(&self, cache: &Path, base: &str, receiver: &BaseCheck, max_commits: usize, max_bytes: u64, out: &Path) -> Result<BridgePlan, String> {
        self.build_bridge_for(cache, &[base.to_owned()], Some(base), receiver, max_commits, max_bytes, out)
    }

    /// Builds, in `cache` (a full repository holding every target), a pack
    /// that gives a receiver every commit of `targets` (the prerequisites
    /// of a handoff's bundle it lacks; `primary_base` the handoff's base,
    /// when it is among them), and says how the receiver's shallow
    /// boundary moves. For each target `t`:
    ///
    /// - A shallow receiver whose boundary `R` descends from `t` (its
    ///   history drifted past it): every commit from `t` to `R`, with `t`'s
    ///   parents cut off, so `git merge-base R <commit>` is `t`. Of several
    ///   such boundary commits, all of them while they fit the budget, else
    ///   the one [`Git::drifted_way`] picks, the others left as they were.
    ///   One with boundary commits under it too is joined to either side, as
    ///   [`Git::linear_way`] picks.
    /// - A shallow receiver behind `t`: every commit up to `t` from what it
    ///   holds above its boundary (its HEAD, its `known_commits`, the base
    ///   it holds: [`ReceiverView`]), else from the boundary itself. A merge
    ///   among them with a parent below the boundary has that parent brought
    ///   alone ([`Git::joined_below`]).
    /// - A shallow receiver whose boundary is neither (`t` on a branch
    ///   beside it, such as a pushed `wip/*` branch): every commit from `t`
    ///   and from one boundary commit `R` down to where they meet (their
    ///   merge bases, whose parents are cut off), so `git merge-base t R`
    ///   works there and `t`'s own history is never severed. Of several
    ///   boundary commits, one whose way fits the budget first (with a
    ///   slot for each later target it does not hold), then one the
    ///   receiver's HEAD reaches there ([`HeadLine`]), then the fewest
    ///   commits added, as [`Git::diverged_way`] ranks them.
    /// - A shallow receiver whose boundary shares no history with `t` (an
    ///   orphan branch, or no boundary at all: a fresh `git init`): `t`
    ///   alone, as a new shallow root.
    /// - A full receiver: every commit since what it shares with the cache
    ///   (its head, else its `known_commits`), as a thin pack, never a
    ///   shallow root; refused ([`FULL_UNKNOWN`]) when it shares none.
    ///
    /// Every target's commits go in one pack, the primary base's first; a
    /// target an earlier one's commits hold already is skipped. A target
    /// whose commits would take a shallow receiver's bridge past
    /// `max_commits` (an old merge parent far below the boundary, a primary
    /// base far under, over or beside it), less a slot kept for each later
    /// target not yet held, comes alone instead, as a new shallow root; of
    /// a primary base the receiver's history is then not joined to, the plan
    /// says so ([`BridgePlan::unjoined`]), as it does of one joined to a side
    /// root and not to HEAD ([`BridgePlan::unjoined_head`]), or maybe not to
    /// a HEAD the cache does not know. Refused past `max_commits` (all
    /// targets together) or `max_bytes`.
    #[allow(clippy::too_many_arguments)]
    pub fn build_bridge_for(&self, cache: &Path, targets: &[String], primary_base: Option<&str>, receiver: &BaseCheck, max_commits: usize, max_bytes: u64, out: &Path) -> Result<BridgePlan, String> {
        self.build_bridge_for_with_limits(cache, targets, primary_base, receiver, BridgeLimits::single(max_commits, max_bytes), out, Path::new(""))
    }

    /// [`Git::build_bridge_for`] within `limits`: one pack at `out` when it
    /// fits, else (where `limits` allow several) split into packs that each
    /// stand alone, in a folder made in `packs_dir`, which is the caller's to
    /// remove ([`remove_packs_dir`]).
    #[allow(clippy::too_many_arguments)]
    pub fn build_bridge_for_with_limits(&self, cache: &Path, targets: &[String], primary_base: Option<&str>, receiver: &BaseCheck, limits: BridgeLimits, out: &Path, packs_dir: &Path) -> Result<BridgePlan, String> {
        let max_commits = limits.max_commits;
        let targets = unique(targets);
        if targets.is_empty() {
            return Err(NOTHING_BETWEEN.into());
        }
        for t in &targets {
            check_commit_sha(t)?;
            if !self.has_commit(cache, t) {
                return Err(if primary_base == Some(t.as_str()) {
                    format!("the handoff's base {} is not on origin, so the hub cannot bridge it", &t[..12])
                } else {
                    format!("the handoff's prerequisite {} is not on origin, so the hub cannot bridge it", &t[..12])
                });
            }
        }
        if !receiver.is_shallow {
            // A full checkout is never made shallow: the bridge is every
            // commit since what it shares with the cache, thin against it,
            // and its boundary is left alone.
            let mut against: Vec<String> = Vec::new();
            for sha in receiver.head_commit.iter().chain(receiver.known_commits.iter().take(KNOWN_COMMITS_MOST)) {
                if check_commit_sha(sha).is_ok() && !against.contains(sha) && self.has_commit(cache, sha) {
                    against.push(sha.clone());
                }
            }
            if against.is_empty() {
                return Err(FULL_UNKNOWN.to_owned());
            }
            let revs: String = targets.iter().map(|t| format!("{t}\n")).chain(against.iter().map(|sha| format!("^{sha}\n"))).collect();
            let count = self.count_commits(cache, &revs, max_commits, "bridge")?;
            if count == 0 {
                return Err(NOTHING_BETWEEN.into());
            }
            if count > max_commits {
                return Err(full_too_far(max_commits));
            }
            let packs = self.pack_bridge(cache, &["--revs"], true, &revs, || self.disk_usage(cache, &revs), limits, out, packs_dir)?;
            return Ok(BridgePlan::of(packs, Vec::new(), Vec::new(), count, false));
        }
        // A boundary commit the receiver names but is itself asked for (a
        // target), or the base it says it lacks, is not held: an older node
        // reports `.git/shallow` raw, and one left there without its objects
        // must not strip the bridge of the very tree it needs.
        let lacked: Vec<String> = targets.iter().cloned().chain(primary_base.filter(|_| !receiver.has_base).map(str::to_owned)).collect();
        // One the cache never had is no boundary of anything it knows.
        let named: Vec<String> = unique(&receiver.shallow_roots).into_iter().take(GIT_HANDOFF_SHALLOW_ROOTS_MOST).filter(|sha| check_commit_sha(sha).is_ok() && self.has_commit(cache, sha)).collect();
        let held: Vec<String> = named.iter().filter(|sha| !lacked.contains(sha)).cloned().collect();
        let mut view = ReceiverView::new(self, cache, receiver, &named, &held, primary_base, out)?;
        view.settle(&lacked, &[]);
        let mut merged: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut ancestor = false;
        // Where the primary base lies, when it came alone for its distance.
        let mut primary_alone: Option<UnjoinedBridge> = None;
        // And where it lies, alone or not.
        let mut primary_lies: Option<UnjoinedBridge> = None;
        // The primary base first: it has the budget's first claim, and the
        // prerequisites beside it give way before it does.
        let is_primary = |t: &str| primary_base == Some(t);
        // The receiver's HEAD, when the cache knows it: a way beside it
        // goes through the boundary under it first.
        let head = receiver.head_commit.as_deref().filter(|h| check_commit_sha(h).is_ok() && self.has_commit(cache, h));
        let lines = Ancestry::new(self, cache);
        let line = HeadLine::new(head, &lines, &view);
        let ordered: Vec<&String> = targets.iter().filter(|t| is_primary(t)).chain(targets.iter().filter(|t| !is_primary(t))).collect();
        for (i, &t) in ordered.iter().enumerate() {
            if merged.contains_key(t.as_str()) {
                // An earlier target's commits hold it, connected already.
                continue;
            }
            let after = &ordered[i + 1..];
            let (lies, set) = if let Some((lies, set)) = self.linear_way(&line, t, &held, &merged, after, max_commits)? {
                (Some(lies), set)
            } else if let Some(set) = self.diverged_way(&line, t, &held, &merged, after, max_commits)? {
                (Some(UnjoinedBridge::Beside), set)
            } else {
                (None, self.rev_list(cache, &one_commit(t))?)
            };
            if is_primary(t) {
                primary_lies = lies;
            }
            // A slot kept for each target after this one that neither the
            // bridge nor this target's commits hold yet: what it needs at
            // the least (itself, alone).
            let added = set.iter().filter(|(c, _)| !merged.contains_key(c)).count();
            let remaining = after.iter().filter(|u| !merged.contains_key(u.as_str()) && !set.iter().any(|(c, _)| c.as_str() == u.as_str())).count();
            let past = max_commits >= 1 && merged.len() + added + remaining > max_commits;
            let mut alone = false;
            let part = if is_primary(t) && lies.is_some() && (set.len() > max_commits || past) {
                // No other checkout is sure to be nearer, and a sandbox
                // cannot clone one: the base comes alone, as a new shallow
                // root. What is built on it reads whole, and a later handoff
                // near it is bridged through it.
                alone = true;
                primary_alone = lies;
                within(self.rev_list(cache, &one_commit(t))?, max_commits)?
            } else if is_primary(t) {
                within(set, max_commits)?
            } else if past {
                // A prerequisite beside the base that would take the bridge
                // past what it carries (an old merge parent, far below the
                // boundary), or leave a later one no room even alone, comes
                // alone, as a new shallow root: the bundle still verifies
                // and fetches.
                alone = true;
                within(self.rev_list(cache, &one_commit(t))?, max_commits)?
            } else if set.is_empty() {
                return Err(NOTHING_BETWEEN.into());
            } else {
                set
            };
            if lies == Some(UnjoinedBridge::Drifted) && !alone {
                ancestor = true;
            }
            merged.extend(part);
        }
        if merged.len() > max_commits {
            return Err(too_far(merged.len(), max_commits));
        }
        let in_set: HashSet<&str> = merged.keys().map(String::as_str).collect();
        let held_set: HashSet<&str> = held.iter().map(String::as_str).collect();
        // A parent neither carried nor held is cut off; those outside the
        // bridge judged in one walk.
        let outside: Vec<String> = unique(&merged.values().flatten().filter(|p| !in_set.contains(p.as_str())).cloned().collect::<Vec<_>>());
        view.judge(&outside);
        let reached = |p: &String| in_set.contains(p.as_str()) || view.is_held(p);
        let new_roots: Vec<String> = merged.iter().filter(|(_, parents)| !parents.iter().all(reached)).map(|(c, _)| c.clone()).collect();
        let mut drop_roots = Vec::new();
        for r in &held {
            if in_set.contains(r.as_str()) && !new_roots.contains(r) && self.parents(cache, r)?.iter().all(reached) {
                drop_roots.push(r.clone());
            }
        }
        // Whether the base that came alone meets what the receiver holds
        // once this is installed: asked of the history as git will read it,
        // since a prerequisite under the base may have come alone too (the
        // base then no root itself, and still joined to nothing).
        let cut: HashSet<&str> = new_roots.iter().map(String::as_str).chain(held_set.iter().copied().filter(|r| !drop_roots.iter().any(|d| d == r))).collect();
        let unjoined = primary_alone.filter(|_| {
            primary_base.is_some_and(|base| {
                let theirs = reachable(&merged, &cut, held_set.iter().copied().chain(outside.iter().filter(|p| view.is_held(p)).map(String::as_str)));
                reachable(&merged, &cut, [base]).is_disjoint(&theirs)
            })
        });
        // Joined to something it holds, but maybe to a side root alone.
        let unjoined_head = primary_lies.filter(|_| unjoined.is_none()).and_then(|lies| {
            let base = primary_base?;
            // Ahead of a side root: said only when it is also under a boundary
            // commit HEAD is on. One ahead of all it holds goes on from a
            // root already said when that was given.
            let behind = lies == UnjoinedBridge::Behind;
            let above: Vec<&String> = if behind { held.iter().filter(|r| lines.is_ancestor(base, r)).collect() } else { Vec::new() };
            if behind && above.is_empty() {
                return None;
            }
            let ours = reachable(&merged, &cut, [base]);
            // With no history in common on origin either, nothing could join
            // them: not the bridge's doing.
            let shares = |with: &str| self.merge_bases(cache, &[base, with], false).is_ok_and(|bases| !bases.is_empty());
            let apart = if let Some(head) = head {
                // What HEAD reaches as the receiver reads it, never by the
                // cache's whole history: a side root may lie under HEAD there
                // and be cut off from it here. In doubt, nothing is said.
                let on_head = line.reached()?;
                if behind && !above.iter().any(|r| on_head.contains(*r)) {
                    return None;
                }
                ours.is_disjoint(&reachable(&merged, &cut, on_head.iter().map(String::as_str))) && shares(head)
            } else {
                // A HEAD the cache does not know is on a boundary commit it
                // cannot name. One that origin's commits there reach is where
                // work on a branch of origin's starts: a base joined to them
                // all is taken for joined to HEAD, one that is not may be off
                // it. A root no such commit reaches (an earlier handoff's
                // base) is no sign of where HEAD is, and with none of them
                // named, nothing is said.
                receiver.head_commit.as_deref().filter(|h| check_commit_sha(h).is_ok())?;
                let on_known = view.reached_from(&view.anchors)?;
                // What the base reaches through a commit held above the
                // boundary, the bridge carries nothing of.
                let through: Vec<&str> = ours.iter().copied().filter(|c| !in_set.contains(c) && view.is_held(c)).collect();
                let through = view.reached_from(&through)?;
                let joined = |r: &str| reachable(&merged, &cut, [r]).iter().any(|c| ours.contains(c) || through.contains(*c));
                held.iter().any(|r| on_known.contains(r) && (!behind || above.contains(&r)) && !joined(r) && shares(r))
            };
            // From HEAD's boundary, one under it is older.
            apart.then_some(if behind { UnjoinedBridge::Drifted } else { lies })
        });
        // Every object of the set's commits, but those the receiver holds
        // already: its boundary commits and its anchors, and their whole trees.
        let listed = self.run(Some(cache), &os(&["rev-list", "--objects", "--no-walk", "--stdin"]), Input::Bytes(merged.keys().map(|c| format!("{c}\n")).collect::<String>().into_bytes()), Output::Capture, &[], false)?;
        if !listed.ok {
            return Err(format!("the bridge's objects could not be listed: {}", said(&listed.stderr)));
        }
        let owned = self.objects_of(cache, &held.iter().chain(&view.anchors).cloned().collect::<Vec<_>>())?;
        let wanted: String = listed.text().lines().filter(|line| line.split_whitespace().next().is_some_and(|oid| !owned.contains(oid))).map(|line| format!("{line}\n")).collect();
        let packs = self.pack_bridge(cache, &[], false, &wanted, || self.objects_disk(cache, &wanted), limits, out, packs_dir)?;
        Ok(BridgePlan { unjoined, unjoined_beside: unjoined == Some(UnjoinedBridge::Beside), unjoined_head, head_unknown: unjoined_head.is_some() && head.is_none(), ..BridgePlan::of(packs, new_roots, drop_roots, merged.len(), ancestor) })
    }

    /// For a target `t` in line with the boundary of a shallow receiver
    /// (`held`): the way between them, and which side of it `t` lies. Under
    /// some boundary commit, [`Git::drifted_way`]; over one, every commit up
    /// to `t` from what it holds. With both (a far base fetched before left
    /// a side root past `t`), the one that fits the budget with a slot for
    /// each target `after`, then alone, then the one that joins `t` to what
    /// the receiver's HEAD reaches there (`line`), then the one adding the
    /// fewest commits, then the drifted. Listed no further than one past
    /// what the budget could take, as in [`Git::diverged_way`]. None when
    /// `t` is in line with none.
    fn linear_way(&self, line: &HeadLine<'_>, t: &str, held: &[String], merged: &BTreeMap<String, Vec<String>>, after: &[&String], max_commits: usize) -> Result<Option<(UnjoinedBridge, Commits)>, String> {
        let (lines, view) = (line.lines, line.view);
        let cache = lines.cache;
        let tips: Vec<String> = held.iter().filter(|r| lines.is_ancestor(t, r)).cloned().collect();
        let drifted = if tips.is_empty() {
            None
        } else {
            let set = self.drifted_way(line, t, &tips, merged, after, max_commits)?;
            let on_head = tips.iter().any(|r| set.iter().any(|(c, _)| c == r) && line.reaches(r));
            if on_head && way_fits(&set, merged, after, max_commits).0 {
                // Nothing ranks before it.
                return Ok(Some((UnjoinedBridge::Drifted, set)));
            }
            Some((on_head, set))
        };
        let over = |r: &&String| !tips.contains(r) && lines.is_ancestor(r, t);
        if !held.iter().any(|r| over(&r)) {
            return Ok(drifted.map(|(_, set)| (UnjoinedBridge::Drifted, set)));
        }
        let most = max_commits.saturating_add(merged.len()).saturating_add(1);
        let mut args = vec!["rev-list".to_owned(), "--parents".to_owned(), format!("--max-count={most}"), t.to_owned()];
        // Past its boundary and its anchors both, in the cache's whole
        // history: a commit an anchor reaches that lies under no boundary
        // commit is reached without passing one, so the receiver holds it.
        // (Cut at the boundary, the walk would list all that lies below it
        // whenever a branch forked there is merged.) With a boundary commit
        // over `t`, all of the way lies under that one: only those `t`
        // descends from say what is held of it.
        let known = held.iter().chain(&view.anchors);
        if tips.is_empty() {
            args.extend(known.map(|sha| format!("^{sha}")));
        } else {
            args.extend(known.filter(over).map(|sha| format!("^{sha}")));
        }
        let behind = self.joined_below(cache, self.rev_list(cache, &args)?, merged, view, after, max_commits)?;
        let Some((drifted_on_head, drifted)) = drifted else { return Ok(Some((UnjoinedBridge::Behind, behind))) };
        // Where only the cache's whole history says what HEAD reaches, a HEAD
        // over a boundary commit past `t` is taken for cut off by it from
        // those under `t`.
        let behind_on_head = (line.reached().is_some() || !tips.iter().any(|r| line.reaches(r))) && held.iter().any(|r| over(&r) && line.reaches(r));
        let rank = |set: &Commits, on_head: bool| {
            let (fits, fits_alone) = way_fits(set, merged, after, max_commits);
            let added = set.iter().filter(|(c, _)| !merged.contains_key(c)).count();
            (!fits, !fits_alone, line.head.is_some() && !on_head, added, set.len())
        };
        if rank(&behind, behind_on_head) < rank(&drifted, drifted_on_head) {
            return Ok(Some((UnjoinedBridge::Behind, behind)));
        }
        Ok(Some((UnjoinedBridge::Drifted, drifted)))
    }

    /// `set`, the commits a shallow receiver behind a target lacks, and with
    /// them each parent below its boundary of a merge that has another one
    /// carried or held, alone: cut off at the merge instead, the target
    /// would be joined to nothing the receiver holds. `set` as it is when
    /// they do not fit the budget too (as [`way_fits`] counts it); a target
    /// `after` this one comes its own way. With no room for even one more,
    /// nothing is judged: no parent could be taken, and the walk that finds
    /// them is slow on a long history.
    fn joined_below(&self, cache: &Path, mut set: Commits, merged: &BTreeMap<String, Vec<String>>, view: &ReceiverView<'_>, after: &[&String], max_commits: usize) -> Result<Commits, String> {
        if set.len() >= max_commits || !way_fits(&set, merged, after, max_commits - 1).0 {
            return Ok(set);
        }
        let listed: HashSet<&str> = set.iter().map(|(c, _)| c.as_str()).collect();
        let coming = |p: &String| listed.contains(p.as_str()) || merged.contains_key(p) || after.contains(&p);
        let outside: Vec<String> = unique(&set.iter().flat_map(|(_, parents)| parents).filter(|p| !coming(p)).cloned().collect::<Vec<_>>());
        view.judge(&outside);
        let reached = |p: &String| coming(p) || view.is_held(p);
        let below: BTreeSet<String> = set.iter().filter(|(_, parents)| parents.iter().any(reached)).flat_map(|(_, parents)| parents).filter(|p| !reached(p)).cloned().collect();
        if below.is_empty() || set.len() + below.len() > max_commits {
            return Ok(set);
        }
        let alone = self.commit_parents(cache, &below)?;
        if alone.len() < below.len() {
            return Err("a commit below the receiver's boundary could not be read".into());
        }
        let mut joined = set.clone();
        joined.extend(alone);
        if way_fits(&joined, merged, after, max_commits).0 {
            set = joined;
        }
        Ok(set)
    }

    /// Packs a bridge of what `input` names (`pack-objects` with `args`)
    /// into one pack at `out` where it fits (against what the receiver holds,
    /// if `thin`), else into several in `packs_dir` for a receiver that takes
    /// them. What takes twice one pack's bytes in the cache already (`disk`)
    /// is not tried in one first: all git packed until it passed them would
    /// be thrown away, and packed again. Where `thin`, it always is: the
    /// cache holds a file's newest version whole, but against the older one
    /// its receiver has, an edit of it is a few bytes, and no other way sends
    /// it as that (git never splits a thin pack). Each file is compared with
    /// one other alone there once they are a lot ([`BUNDLE_ONE_NEIGHBOUR`]),
    /// however much they take.
    #[allow(clippy::too_many_arguments)]
    fn pack_bridge(&self, cache: &Path, args: &[&str], thin: bool, input: &str, disk: impl FnOnce() -> Option<u64>, limits: BridgeLimits, out: &Path, packs_dir: &Path) -> Result<Vec<BridgePack>, String> {
        let mut one = args.to_vec();
        if thin {
            one.push("--thin");
        }
        if limits.max_packs <= 1 {
            return self.pack_one(cache, &one, input, limits.max_pack_bytes, out)?.map(|pack| vec![pack]).ok_or_else(|| past_one_pack(limits.max_pack_bytes, disk()));
        }
        let disk = disk();
        if thin || disk.is_none_or(|disk| disk <= limits.max_pack_bytes.saturating_mul(2)) {
            if one_neighbour(disk, if thin { u64::MAX } else { limits.max_total_bytes }) {
                one.push(PACK_ONE_NEIGHBOUR);
            }
            if let Some(pack) = self.pack_one(cache, &one, input, limits.max_pack_bytes, out)? {
                return Ok(vec![pack]);
            }
        }
        self.pack_several(cache, args, input, disk, limits, packs_dir)
    }

    /// Packs what `input` names (`pack-objects` with `args`) into `out`,
    /// never written past `max_bytes`: git is ended the moment its pack would
    /// pass them, `out` removed, and none given back. A thin one is made with
    /// no reachability bitmap ([`BUNDLE_NO_BITMAPS`]), which a clean-up of the
    /// cache leaves there; all a history, whole, is quicker with it.
    fn pack_one(&self, cache: &Path, args: &[&str], input: &str, max_bytes: u64, out: &Path) -> Result<Option<BridgePack>, String> {
        let _ = std::fs::remove_file(out);
        let settings: &[&str] = if args.contains(&"--thin") { &["-c", BUNDLE_NO_BITMAPS] } else { &[] };
        let packed = self.run(Some(cache), &os(&[settings, &["pack-objects"], args, &["--stdout", "-q"]].concat()), Input::Bytes(input.as_bytes().to_vec()), Output::FileMost(out, max_bytes), &[], false);
        let made = match packed {
            Ok(packed) if packed.overflowed => Ok(None),
            Ok(packed) if !packed.ok => Err(format!("the bridge could not be packed: {}", said(&packed.stderr))),
            Ok(_) => std::fs::metadata(out).map_err(|e| format!("the bridge pack: {e}")).and_then(|meta| Ok(Some(BridgePack { path: out.to_path_buf(), bytes: meta.len(), sha256: sha256_file(out)? }))),
            Err(e) => Err(e),
        };
        if !matches!(made, Ok(Some(_))) {
            let _ = std::fs::remove_file(out);
        }
        made
    }

    /// Packs what `input` names, past what one pack carries, into several in
    /// a folder of its own in `packs_dir`: each of whole objects or deltas on
    /// its own (git never splits a thin pack), so any one installs without
    /// the others. git packs in the order it is told: `input` names every
    /// commit first, and so the first pack holds them all, as its receiver
    /// counts on ([`Git::apply_prechecked`]). What an earlier try left there goes
    /// first: room is asked for as if it had never been. Refused before
    /// anything is written when `disk` (what it takes in the cache, where git
    /// can say) is past twice what they may take together, and after when they
    /// are past `limits`; nothing is left then.
    fn pack_several(&self, cache: &Path, args: &[&str], input: &str, disk: Option<u64>, limits: BridgeLimits, packs_dir: &Path) -> Result<Vec<BridgePack>, String> {
        let absolute = |path: &Path| std::path::absolute(path).map_err(|e| format!("{}: {e}", path.display()));
        let dir = absolute(packs_dir)?.join("split");
        // What an earlier try left: before room is asked for, which counts
        // what lies there.
        remove_packs_dir(&dir);
        let total_most = limits.max_total_bytes >> 20;
        if let Some(why) = past_on_disk(limits.max_total_bytes, disk) {
            return Err(why);
        }
        let _room = match &self.split_room {
            Some(SplitRoom(room)) => Some(room(disk.unwrap_or(limits.max_total_bytes).max(limits.max_pack_bytes))?),
            None => None,
        };
        private_dir(packs_dir)?;
        let made = (|| -> Result<Vec<BridgePack>, String> {
            private_dir(&dir)?;
            // git writes each pack among the repository's objects before it
            // moves it here: among objects of our own that borrow the
            // cache's, so a run ended midway leaves nothing in the cache.
            let ours = dir.join("objects");
            std::fs::create_dir_all(ours.join("info")).map_err(|e| format!("{}: {e}", ours.display()))?;
            let objects = absolute(cache)?.join("objects");
            let borrowed = alternate_line(&objects).ok_or("the hub's cache is in a folder Git cannot borrow from")?;
            write_private(&ours.join("info/alternates"), format!("{borrowed}\n").as_bytes(), 0o600)?;
            let split = format!("--max-pack-size={}", limits.max_pack_bytes);
            let near: &[&str] = if one_neighbour(disk, limits.max_total_bytes) { &[PACK_ONE_NEIGHBOUR] } else { &[] };
            let mut command = os(&[&["pack-objects"], args, near, &[&split, "-q"]].concat());
            command.push(dir.join("p").into_os_string());
            let packed = self.run(Some(cache), &command, Input::Bytes(input.as_bytes().to_vec()), Output::Capture, &[("GIT_OBJECT_DIRECTORY".into(), ours.into_os_string())], false)?;
            if !packed.ok {
                return Err(format!("the bridge could not be packed: {}", said(&packed.stderr)));
            }
            let names: Vec<String> = packed.text().lines().map(str::to_owned).collect();
            if names.is_empty() {
                return Err("the bridge could not be packed: git named no pack".into());
            }
            if names.len() > limits.max_packs {
                return Err(format!("the bridge takes {} packs, past the {} the hub sends", names.len(), limits.max_packs));
            }
            let mut packs = Vec::new();
            for name in &names {
                check_commit_sha(name).map_err(|_| "the bridge could not be packed: git named a pack oddly".to_owned())?;
                let path = dir.join(format!("p-{name}.pack"));
                let bytes = std::fs::metadata(&path).map_err(|e| format!("the bridge pack: {e}"))?.len();
                if bytes > limits.max_single_pack_bytes {
                    return Err(format!("one file in the bridge packs to {} MiB, past the {} MiB the hub sends in one pack", bytes.div_ceil(1 << 20), limits.max_single_pack_bytes >> 20));
                }
                packs.push(BridgePack { path, bytes, sha256: String::new() });
            }
            let total: u64 = packs.iter().map(|pack| pack.bytes).sum();
            if total > limits.max_total_bytes {
                return Err(format!("the bridge's packs are {} MiB, past the {total_most} MiB the hub sends", total.div_ceil(1 << 20)));
            }
            for pack in &mut packs {
                pack.sha256 = sha256_file(&pack.path)?;
            }
            Ok(packs)
        })();
        if made.is_err() {
            remove_packs_dir(&dir);
        }
        made
    }

    /// What the objects `wanted` names (`<oid> <path>` a line) take on disk
    /// in `cache`; none when git cannot say.
    fn objects_disk(&self, cache: &Path, wanted: &str) -> Option<u64> {
        let asked: String = wanted.lines().filter_map(|line| line.split(' ').next()).map(|oid| format!("{oid}\n")).collect();
        let ran = self.run(Some(cache), &os(&["cat-file", "--batch-check=%(objectsize:disk)"]), Input::Bytes(asked.into_bytes()), Output::Capture, &[], false).ok().filter(|ran| ran.ok)?;
        ran.text().lines().map(|line| line.parse::<u64>().ok()).sum()
    }

    /// For a target `t` the boundary commits `tips` (one at least) of a
    /// shallow receiver descend from: the way from `t` up to them, `t`'s
    /// parents cut off, with each commit's parents, listed no further than
    /// one past what the budget could take (as in [`Git::diverged_way`]).
    /// Several are taken together while that fits the budget with a
    /// slot for each target `after`; else the one [`Git::way_rank`] puts
    /// first is taken alone if it fits, and the others stay as they were: a
    /// side root an earlier bridge left (a base beside the receiver's own
    /// branch) never keeps out what the receiver's own line can take. None
    /// fitting, the way to them all, past the budget.
    fn drifted_way(&self, line: &HeadLine<'_>, t: &str, tips: &[String], merged: &BTreeMap<String, Vec<String>>, after: &[&String], max_commits: usize) -> Result<Commits, String> {
        let cache = line.lines.cache;
        let cut: Vec<String> = self.parents(cache, t)?.iter().map(|p| format!("^{p}")).collect();
        // As in `diverged_way`: a way within the budget is never cut.
        let most = max_commits.saturating_add(merged.len()).saturating_add(1);
        let way = |tips: &[String]| {
            let mut args = vec!["rev-list".to_owned(), "--parents".to_owned(), format!("--max-count={most}")];
            args.extend(tips.iter().chain(&cut).cloned());
            self.rev_list(cache, &args)
        };
        let all = way(tips)?;
        if tips.len() > 1 && !way_fits(&all, merged, after, max_commits).0 {
            let mut best: Option<(WayRank, Commits)> = None;
            for r in tips {
                let set = way(std::slice::from_ref(r))?;
                let rank = self.way_rank(line, r, &set, merged, after, max_commits);
                if best.as_ref().is_none_or(|(least, _)| rank < *least) {
                    best = Some((rank, set));
                }
            }
            if let Some((_, set)) = best.filter(|(_, set)| way_fits(set, merged, after, max_commits).1) {
                return Ok(set);
            }
        }
        Ok(all)
    }

    /// How the way `set` through the boundary commit `r` ranks among others
    /// for one target, the lowest first: past the budget with a slot for
    /// each target `after` it, past it alone, `r` not reached by the
    /// receiver's HEAD there (`line`), the commits it adds to `merged`, its
    /// size.
    fn way_rank(&self, line: &HeadLine<'_>, r: &str, set: &[(String, Vec<String>)], merged: &BTreeMap<String, Vec<String>>, after: &[&String], max_commits: usize) -> WayRank {
        let (fits, fits_alone) = way_fits(set, merged, after, max_commits);
        let off_head = line.head.is_some() && !line.reaches(r);
        let added = set.iter().filter(|(c, _)| !merged.contains_key(c)).count();
        (!fits, !fits_alone, off_head, added, set.len())
    }

    /// For a target `t` beside every boundary commit of a shallow receiver
    /// (neither under nor over any of `held`): the way from `t` and from
    /// one boundary commit `r` down to their merge bases, those bases'
    /// parents cut off, with each commit's parents. Of every `r` sharing
    /// history with `t`, one whose way fits the budget first (`merged`, the
    /// commits it adds and a slot for each target `after` it that neither
    /// holds, within `max_commits`, as [`Git::build_bridge_for`] counts
    /// them), then one whose way fits without those slots (`merged` and
    /// what it adds alone), then one the receiver's HEAD reaches there
    /// (`line`: its own line of work kept whole before a side root's, one
    /// under HEAD on origin alone included), then the one adding
    /// the fewest commits `merged` lacks, then the smallest way, then the
    /// first in `held`. So a nearer side root that fits is taken over a
    /// HEAD whose way would not, rather than bringing `t` alone; and a way
    /// that leaves the later targets room over one that does not. Several
    /// merge bases (a criss-cross merge) are cut below their own common
    /// floor (`git merge-base --octopus`, again while more than one is
    /// left), so a recursive merge finds the virtual base it builds from
    /// them. Listed no further than one past what the budget could take
    /// (`max_commits` beyond `merged`), so a far fork never lists its whole
    /// history, while a way within the budget is counted exactly. None when
    /// no `r` shares history with `t`.
    fn diverged_way(&self, line: &HeadLine<'_>, t: &str, held: &[String], merged: &BTreeMap<String, Vec<String>>, after: &[&String], max_commits: usize) -> Result<Option<Commits>, String> {
        let cache = line.lines.cache;
        let most = max_commits.saturating_add(merged.len()).saturating_add(1);
        let mut best: Option<(WayRank, Commits)> = None;
        for r in held {
            let bases = self.merge_bases(cache, &[t, r], false)?;
            if bases.is_empty() {
                continue;
            }
            let mut floor = bases;
            while floor.len() > 1 {
                let shas: Vec<&str> = floor.iter().map(String::as_str).collect();
                let next = self.merge_bases(cache, &shas, true)?;
                // None in common: each base is its own floor, as a full
                // checkout's merge finds them.
                if next.is_empty() || next == floor {
                    break;
                }
                floor = next;
            }
            let mut cut: Vec<String> = Vec::new();
            for m in &floor {
                for p in self.parents(cache, m)? {
                    if !cut.contains(&p) {
                        cut.push(p);
                    }
                }
            }
            let mut args = vec!["rev-list".to_owned(), "--parents".to_owned(), format!("--max-count={most}"), t.to_owned(), r.clone()];
            args.extend(cut.iter().map(|p| format!("^{p}")));
            let set = self.rev_list(cache, &args)?;
            let rank = self.way_rank(line, r, &set, merged, after, max_commits);
            if best.as_ref().is_none_or(|(least, _)| rank < *least) {
                best = Some((rank, set));
            }
        }
        Ok(best.map(|(_, set)| set))
    }

    /// Whether the hub's cache already holds all a bridge for `receiver` is
    /// cut from, so origin need not be asked first: every one of `targets`
    /// and `primary_base`, and what the receiver holds is known to it: for
    /// a shallow receiver each of its boundary commits (none, a new or
    /// empty one), for a full one at least one commit it shares with
    /// origin (its HEAD or one of its `known_commits`).
    pub fn cache_holds_bridge_inputs_for(&self, cache: &Path, targets: &[String], primary_base: Option<&str>, receiver: &BaseCheck) -> bool {
        if !self.cache_holds_targets(cache, targets, primary_base) {
            return false;
        }
        self.cache_knows_receiver(cache, receiver)
    }

    /// The part of [`Git::cache_holds_bridge_inputs_for`] that is the
    /// receiver's alone: each boundary commit of a shallow one, a commit a
    /// full one shares.
    pub fn cache_knows_receiver(&self, cache: &Path, receiver: &BaseCheck) -> bool {
        if receiver.is_shallow {
            receiver.shallow_roots.iter().take(GIT_HANDOFF_SHALLOW_ROOTS_MOST).all(|root| check_commit_sha(root).is_ok() && self.has_commit(cache, root))
        } else {
            self.cache_shares_with(cache, receiver)
        }
    }

    /// Whether what the cache knows of `receiver` is all origin could tell it,
    /// so that a bridge cut from it past its [`BridgeLimits`] would be past
    /// them after a sync too: each boundary commit of a shallow one, every
    /// commit it shares with origin, and its HEAD (the cache behind on one
    /// may carry what that one would leave out). A HEAD of its own, which
    /// origin never had, reads as one the cache is behind on: only origin
    /// could tell the two apart.
    pub fn cache_knows_all_of(&self, cache: &Path, receiver: &BaseCheck) -> bool {
        self.cache_knows_receiver(cache, receiver) && receiver.head_commit.iter().chain(receiver.known_commits.iter().take(KNOWN_COMMITS_MOST)).all(|sha| check_commit_sha(sha).is_ok() && self.has_commit(cache, sha))
    }

    /// Whether a bridge for `receiver` can still be cut from what the hub's
    /// cache holds when origin cannot be reached: every one of `targets` and
    /// `primary_base` held, and a full receiver sharing a commit with it
    /// (never cut blind, as [`FULL_UNKNOWN`] holds); a shallow one's
    /// boundary commits the cache lacks are bridged past, as when it drifted.
    pub fn cache_can_build_bridge_for(&self, cache: &Path, targets: &[String], primary_base: Option<&str>, receiver: &BaseCheck) -> bool {
        self.cache_holds_targets(cache, targets, primary_base) && (receiver.is_shallow || self.cache_shares_with(cache, receiver))
    }

    fn cache_holds_targets(&self, cache: &Path, targets: &[String], primary_base: Option<&str>) -> bool {
        cache.join("HEAD").is_file() && !targets.is_empty() && targets.iter().map(String::as_str).chain(primary_base).all(|sha| check_commit_sha(sha).is_ok() && self.has_commit(cache, sha))
    }

    /// Whether the hub's cache holds all an unshallowing bridge for
    /// `receiver` is cut from ([`Git::build_unshallow_bridge`]): every one
    /// of `targets` (none at all, when the receiver holds the fetched
    /// commit's parents and lacks only what lies below its boundary) and
    /// every one of its boundary commits.
    pub fn cache_holds_unshallow_inputs(&self, cache: &Path, targets: &[String], receiver: &BaseCheck) -> bool {
        let held = |sha: &String| check_commit_sha(sha).is_ok() && self.has_commit(cache, sha);
        cache.join("HEAD").is_file() && targets.iter().all(held) && receiver.shallow_roots.iter().take(GIT_HANDOFF_SHALLOW_ROOTS_MOST).all(held)
    }

    /// Builds, in `cache` (a full repository holding every target and every
    /// boundary commit of a shallow `receiver`), a self-contained pack of
    /// the whole history of `targets` and of what lies below each boundary
    /// commit, and drops every one of those boundary commits: the receiver
    /// ends with no shallow boundary at all (`.git/shallow` gone). A
    /// boundary commit the cache lacks is refused, never dropped blind; a
    /// receiver with commits that names no boundary commit is refused too.
    /// Never a thin pack: whole, it installs whatever the receiver already
    /// has.
    ///
    /// A history past `max_commits`, or past `max_bytes` (its objects on
    /// disk past twice that, or its pack the moment it would pass it: git
    /// ended, the file gone), is deepened a window at a time instead
    /// ([`Git::deepen_unshallow`]): every target and, under as many boundary
    /// commits as fit, their parents and as much below as fits, less what
    /// the receiver holds; the window's lowest commits become its new
    /// boundary, and each call deepens on until none is left. Refused only
    /// when not even one boundary commit's parents fit beside the targets.
    pub fn build_unshallow_bridge(&self, cache: &Path, targets: &[String], receiver: &BaseCheck, max_commits: usize, max_bytes: u64, out: &Path) -> Result<BridgePlan, String> {
        self.build_unshallow_bridge_from(cache, targets, receiver, None, max_commits, max_bytes, out)
    }

    /// [`Git::build_unshallow_bridge`] for a bundle cut at `base`: when the
    /// receiver holds it connected (`receiver.has_base`), what it reaches
    /// is held as what its HEAD reaches is, so no window is ever cut there.
    #[allow(clippy::too_many_arguments)]
    pub fn build_unshallow_bridge_from(&self, cache: &Path, targets: &[String], receiver: &BaseCheck, base: Option<&str>, max_commits: usize, max_bytes: u64, out: &Path) -> Result<BridgePlan, String> {
        self.build_unshallow_bridge_from_with_limits(cache, targets, receiver, base, BridgeLimits::single(max_commits, max_bytes), out, Path::new(""))
    }

    /// [`Git::build_unshallow_bridge_from`] within `limits`. Each window is
    /// still one pack at `out`; only when not even the least one (the targets,
    /// and one boundary commit's parents) fits in one does it come in several,
    /// in `packs_dir` as [`Git::build_bridge_for_with_limits`] leaves them.
    #[allow(clippy::too_many_arguments)]
    pub fn build_unshallow_bridge_from_with_limits(&self, cache: &Path, targets: &[String], receiver: &BaseCheck, base: Option<&str>, limits: BridgeLimits, out: &Path, packs_dir: &Path) -> Result<BridgePlan, String> {
        let (max_commits, max_bytes) = (limits.max_commits, limits.max_pack_bytes);
        if !receiver.is_shallow {
            return Err("this checkout is not shallow: it has no boundary to unshallow".into());
        }
        let targets = unique(targets);
        for t in &targets {
            check_commit_sha(t)?;
            if !self.has_commit(cache, t) {
                return Err(format!("the handoff's prerequisite {} is not on origin, so the hub cannot unshallow it", &t[..12]));
            }
        }
        let held = unique(&receiver.shallow_roots.iter().take(GIT_HANDOFF_SHALLOW_ROOTS_MOST).cloned().collect::<Vec<_>>());
        for r in &held {
            check_commit_sha(r)?;
            if !self.has_commit(cache, r) {
                return Err(format!("cannot unshallow: shallow root {} is not on origin", &r[..12]));
            }
        }
        // A checkout with commits always has a boundary under them: one
        // that names none is never trusted to be made whole. A fresh `git
        // init` (no commit, nothing held) takes the whole history.
        if held.is_empty() && (receiver.head_commit.is_some() || receiver.has_base) {
            return Err("cannot unshallow: this shallow checkout has no connected boundary commits (stale entries in .git/shallow?); inspect .git/shallow or re-clone".into());
        }
        // Every target, and below each boundary commit its parents (itself,
        // when asked for): a root commit adds none, though its line in
        // `.git/shallow` still goes.
        let mut tips = targets.clone();
        for r in &held {
            if targets.contains(r) {
                tips.push(r.clone());
            } else {
                tips.extend(self.parents(cache, r)?);
            }
        }
        let tips = unique(&tips);
        let revs: String = tips.iter().map(|t| format!("{t}\n")).collect();
        // Whole, in one pack, when it fits: counted, sized on disk, then
        // packed under the cap. Past any of them, deepened a window at a
        // time instead ([`Git::deepen_unshallow`]).
        let count = if tips.is_empty() {
            0
        } else {
            self.count_commits(cache, &revs, max_commits, "unshallow")?
        };
        if count <= max_commits {
            // Sized first, in a moment, from what the cache holds on disk: a
            // history far past the bytes the hub carries is never packed
            // whole under the cache's lock. Twice the cap, so loose objects
            // never gathered into a pack never pass over what fits. An older
            // git that cannot say leaves it to the cap on the pack itself.
            let disk = if max_bytes > 0 && !tips.is_empty() { self.disk_usage(cache, &revs) } else { None };
            if disk.is_none_or(|disk| disk <= max_bytes.saturating_mul(2)) {
                if let Some(pack) = self.pack_one(cache, &["--revs"], &revs, max_bytes, out)? {
                    return Ok(BridgePlan::of(vec![pack], Vec::new(), held, count, false));
                }
            }
        }
        // Counted from here: the boundary's parents are judged under the
        // cache's lock too, before any pack is cut.
        self.deepen_unshallow(cache, &targets, &held, receiver, base, limits, out, packs_dir, Tries::new(self.wait))
    }

    /// How many commits `revs` (one a line, `^` before those left out) name
    /// in `cache`, counted no further than one past `most`: the history to
    /// `what`, when git cannot say.
    fn count_commits(&self, cache: &Path, revs: &str, most: usize, what: &str) -> Result<usize, String> {
        let most = format!("--max-count={}", most.saturating_add(1));
        let counted = self.run(Some(cache), &os(&["rev-list", "--count", &most, "--stdin"]), Input::Bytes(revs.as_bytes().to_vec()), Output::Capture, &[], false)?;
        if !counted.ok {
            return Err(format!("the history to {what} could not be counted: {}", said(&counted.stderr)));
        }
        counted.line().parse::<usize>().map_err(|_| format!("git rev-list counted no commits: {}", counted.line()))
    }

    /// What a history's objects take on disk in `cache`, from `revs` (one
    /// commit a line): through its bitmap when it has one, else walked;
    /// none when git cannot say (older than `--disk-usage`).
    fn disk_usage(&self, cache: &Path, revs: &str) -> Option<u64> {
        let sized = |args: &[&str]| -> Option<u64> {
            let ran = self.run(Some(cache), &os(args), Input::Bytes(revs.as_bytes().to_vec()), Output::Capture, &[], false).ok()?;
            ran.ok.then(|| ran.line().parse::<u64>().ok()).flatten()
        };
        sized(&["rev-list", "--objects", "--disk-usage", "--use-bitmap-index", "--stdin"]).or_else(|| sized(&["rev-list", "--objects", "--disk-usage", "--stdin"]))
    }

    /// An unshallowing bridge for a history past what one carries
    /// (`max_commits`, `max_bytes`): every one of `targets`, and under as
    /// many boundary commits (`held`) as fit, whole, their parents and as
    /// much of the history below as fits, oldest last. What the receiver
    /// holds is never carried nor cut: the objects of each boundary commit
    /// that is not a target, and every commit it holds as it sees its own
    /// history ([`ReceiverView`]). The window's commits with a parent it
    /// neither carries nor holds are its new boundary; the boundary commits
    /// whose parents it carries or holds are dropped. Asked again, it
    /// deepens on until the receiver has no boundary left. Refused when no
    /// boundary commit's parents fit beside `targets`, in commits or in
    /// bytes, or when no window is cut within [`DEEPEN_PACK_TRIES_MOST`]
    /// packs and the git's own wait (`tries`, counted from before the
    /// boundary commits' parents are judged). Where `limits` allow several
    /// packs, bytes refuse the parents of a boundary commit only past what
    /// those carry together.
    #[allow(clippy::too_many_arguments)]
    fn deepen_unshallow(&self, cache: &Path, targets: &[String], held: &[String], receiver: &BaseCheck, base: Option<&str>, limits: BridgeLimits, out: &Path, packs_dir: &Path, mut tries: Tries) -> Result<BridgePlan, String> {
        let (max_commits, max_bytes) = (limits.max_commits, limits.max_pack_bytes);
        let too_many = || format!("unshallowing this repository would carry more than {max_commits} commits (the hub's bridge limit); clone with full history where origin's key is (e.g., CI fetch-depth: 0)");
        let carried = max_bytes >> 20;
        if targets.len() > max_commits {
            return Err(too_many());
        }
        let target_set: HashSet<&str> = targets.iter().map(String::as_str).collect();
        // A boundary commit the receiver says it lacks (a target) holds
        // nothing to leave out.
        let owned_roots: Vec<String> = held.iter().filter(|r| !target_set.contains(r.as_str())).cloned().collect();
        let owned = self.objects_of(cache, &owned_roots)?;
        let parents_of = self.commit_parents(cache, &held.iter().cloned().collect())?;
        let parents = |sha: &str| parents_of.get(sha).cloned().unwrap_or_default();
        let mut view = ReceiverView::new(self, cache, receiver, held, &owned_roots, base, out)?;
        // Every boundary commit's parents judged held or not in one walk,
        // not one walk each: through `--shallow-file` git reads no
        // commit-graph, so each walk is slow on a long history.
        let below: Vec<String> = unique(&owned_roots.iter().flat_map(|r| parents(r)).collect::<Vec<_>>());
        // The base it says it lacks is no anchor either, asked for or not.
        let lacked: Vec<String> = unique(&targets.iter().cloned().chain(base.filter(|b| !receiver.has_base && self.has_commit(cache, b)).map(str::to_owned)).collect::<Vec<_>>());
        view.settle(&lacked, &below);
        // Each boundary commit with all its parents the receiver lacks,
        // beside the targets, within the most commits; in the order the
        // receiver named them.
        let mut groups: Vec<&String> = Vec::new();
        let mut seeded: HashSet<String> = targets.iter().cloned().collect();
        for r in &owned_roots {
            let fresh: BTreeSet<String> = parents(r).into_iter().filter(|p| !seeded.contains(p) && !view.is_held(p)).collect();
            if seeded.len() + fresh.len() <= max_commits {
                seeded.extend(fresh);
                groups.push(r);
            }
        }
        if !owned_roots.is_empty() && groups.is_empty() {
            return Err(too_many());
        }
        // As many groups as fit in bytes: all first, then fewer.
        let mut take = groups.len();
        loop {
            // The fewest there are: in several packs, if it takes them.
            let several = (take <= 1 && limits.max_packs > 1).then_some(packs_dir);
            let disk = match self.deepen_window(cache, targets, held, &groups[..take], &parents, &owned, &view, limits, out, several, &mut tries)? {
                Ok(plan) => return Ok(plan),
                Err(disk) => disk,
            };
            if tries.out {
                let _ = std::fs::remove_file(out);
                return Err(format!("unshallowing this repository would take more than the hub spends on one fetch (at most {DEEPEN_PACK_TRIES_MOST} packs in {} s, judging its history included), and no window within the {carried} MiB it carries was cut in that: unshallow where origin's key is (e.g., CI fetch-depth: 0)", self.wait.as_secs()));
            }
            if take <= 1 {
                let _ = std::fs::remove_file(out);
                return Err(match disk {
                    Some(disk) if disk > max_bytes.saturating_mul(2) => format!("unshallowing this repository would exceed the {carried} MiB the hub carries ({ABOUT}{} MiB on disk): unshallow where origin's key is (e.g., CI fetch-depth: 0)", disk.div_ceil(1 << 20)),
                    _ => format!("unshallowing this repository would exceed the {carried} MiB the hub carries: unshallow where origin's key is (e.g., CI fetch-depth: 0)"),
                });
            }
            take /= 2;
        }
    }

    /// One try of [`Git::deepen_unshallow`] with the boundary commits of
    /// `groups` deepened: the bridge (`Ok(Ok)`), or, when even its least
    /// window (every target and every parent of `groups` the receiver
    /// lacks) passes one pack, or `tries` run out first, what that window
    /// takes on disk where git said (`Ok(Err)`). With `several` (a folder for
    /// them), a least window past one pack comes in several instead.
    #[allow(clippy::too_many_arguments)]
    fn deepen_window(
        &self,
        cache: &Path,
        targets: &[String],
        held: &[String],
        groups: &[&String],
        parents: &dyn Fn(&str) -> Vec<String>,
        owned: &HashSet<String>,
        view: &ReceiverView<'_>,
        limits: BridgeLimits,
        out: &Path,
        several: Option<&Path>,
        tries: &mut Tries,
    ) -> Result<Result<BridgePlan, Option<u64>>, String> {
        let (max_commits, max_bytes) = (limits.max_commits, limits.max_pack_bytes);
        // First every target, then every parent of each group's boundary
        // commit the receiver lacks: any window at least this long carries
        // them all.
        let mut seed: Vec<String> = targets.to_vec();
        for r in groups {
            for p in parents(r) {
                if !seed.contains(&p) && !view.is_held(&p) {
                    seed.push(p);
                }
            }
        }
        let least = seed.len();
        let mut window: Commits = Vec::new();
        // Every commit below the seed the receiver lacks, when the walk
        // ended within the most (`whole`): a parent of the window that is
        // not one is held.
        let mut lacked: HashSet<String> = HashSet::new();
        let mut whole = false;
        if !seed.is_empty() {
            let seeded = self.commit_parents(cache, &seed.iter().cloned().collect())?;
            for c in &seed {
                window.push((c.clone(), seeded.get(c).cloned().ok_or_else(|| format!("the commit {} could not be read", &c[..12]))?));
            }
            // Then the history below them, newest first, past what the
            // receiver holds as it sees it.
            let listed = view.walk(&seed, max_commits.saturating_add(1))?;
            whole = listed.len() <= max_commits;
            let mut seen: HashSet<String> = seed.iter().cloned().collect();
            for (c, ps) in listed {
                lacked.insert(c.clone());
                if window.len() < max_commits && seen.insert(c.clone()) {
                    window.push((c, ps));
                }
            }
        }
        // Each commit's objects, after the first commit to name them, less
        // what the receiver holds; sized from the cache's disk.
        let sized = self.window_objects(cache, &window, owned)?;
        let (mut k, least_disk) = match &sized {
            Some((_, cumulative)) => {
                let at = |k: usize| if k == 0 { 0 } else { cumulative[k - 1] };
                let least_disk = at(least);
                if least_disk > max_bytes.saturating_mul(2) && several.is_none() {
                    return Ok(Err(Some(least_disk)));
                }
                // The longest window whose objects fit on disk, at least the
                // least one.
                let mut k = least;
                while k < window.len() && at(k + 1).saturating_add(EMPTY_PACK_BYTES) <= max_bytes {
                    k += 1;
                }
                (k, Some(least_disk))
            }
            None => (window.len(), None),
        };
        let lines = sized.map(|(lines, _)| lines);
        // Far past one pack: not tried in one.
        let far_past = least_disk.is_some_and(|disk| disk > max_bytes.saturating_mul(2));
        let packs = loop {
            if !tries.take() {
                return Ok(Err(least_disk));
            }
            // Sized: the objects the first `k` commits name; else listed
            // afresh for them, fewer commits when that listing fails.
            let input: String = match &lines {
                Some(lines) => lines.iter().filter(|(at, _)| *at < k).map(|(_, line)| format!("{line}\n")).collect(),
                None => match self.window_lines(cache, &window[..k], owned) {
                    Ok(listed) => listed.iter().map(|line| format!("{line}\n")).collect(),
                    Err(_) if k > least => {
                        k = least + (k - least) / 2;
                        continue;
                    }
                    Err(e) => return Err(e),
                },
            };
            // A pack of its own objects alone (never thin), never written
            // past the bytes one carries.
            if !far_past {
                if let Some(pack) = self.pack_one(cache, &[], &input, max_bytes, out)? {
                    break vec![pack];
                }
            }
            if k > least {
                k = least + (k - least) / 2;
                continue;
            }
            let Some(packs_dir) = several else { return Ok(Err(least_disk)) };
            let disk = least_disk.or_else(|| self.objects_disk(cache, &input));
            // Listed commit by commit, each before its files: the commits
            // moved before them all, for the first pack.
            let commits: HashSet<&str> = window[..k].iter().map(|(c, _)| c.as_str()).collect();
            let (mut input, files): (Vec<&str>, Vec<&str>) = input.lines().partition(|line| commits.contains(line.split(' ').next().unwrap_or_default()));
            input.extend(files);
            let input: String = input.iter().map(|line| format!("{line}\n")).collect();
            break self.pack_several(cache, &[], &input, disk, limits, packs_dir).map_err(|why| if why.contains(PAST_SENT) { format!("unshallowing this repository: {why}; unshallow where origin's key is (e.g., CI fetch-depth: 0)") } else { why })?;
        };
        let window = &window[..k];
        let in_window: HashSet<&str> = window.iter().map(|(c, _)| c.as_str()).collect();
        // Carried, or held: a boundary commit of its own, or (past the
        // window's own walk, when it ended whole) any commit it holds.
        let reached = |p: &String, below_seed: bool| {
            in_window.contains(p.as_str()) || view.owns(p) || (!lacked.contains(p) && ((whole && below_seed) || view.is_held(p)))
        };
        let grouped: HashSet<&str> = groups.iter().map(|r| r.as_str()).collect();
        let new_shallow_roots: Vec<String> = window.iter().filter(|(_, ps)| !ps.iter().all(|p| reached(p, true))).map(|(c, _)| c.clone()).collect();
        let drop_shallow_roots: Vec<String> = held.iter().filter(|r| !new_shallow_roots.contains(r) && parents(r).iter().all(|p| reached(p, grouped.contains(r.as_str())))).cloned().collect();
        Ok(Ok(BridgePlan::of(packs, new_shallow_roots, drop_shallow_roots, window.len(), false)))
    }

    /// Every object of `commits` (each commit and its whole tree, no
    /// history), in one `rev-list`.
    fn objects_of(&self, cache: &Path, commits: &[String]) -> Result<HashSet<String>, String> {
        if commits.is_empty() {
            return Ok(HashSet::new());
        }
        let revs: String = commits.iter().map(|c| format!("{c}\n")).collect();
        let ran = self.run(Some(cache), &os(&["rev-list", "--objects", "--no-walk", "--stdin"]), Input::Bytes(revs.into_bytes()), Output::Capture, &[], false)?;
        if !ran.ok {
            return Err(format!("what the receiver holds could not be listed: {}", said(&ran.stderr)));
        }
        Ok(ran.text().lines().filter_map(|line| line.split(' ').next()).filter(|oid| is_object_id(oid)).map(str::to_owned).collect())
    }

    /// Each object `window`'s commits carry the receiver lacks (`owned` left
    /// out), as `pack-objects` reads it (`<oid> <path>`), with the index of
    /// the first commit to name it; and the bytes they would take in a pack
    /// up to each commit, from what they take on disk: an object kept as a
    /// delta on a base the pack will not hold by then (one the receiver
    /// holds, or one a later commit names) counted at no less than half its
    /// whole size, as it will be stored afresh. None when this git cannot
    /// say (older than `--in-commit-order`, or `%(objectsize:disk)`).
    #[allow(clippy::type_complexity)]
    fn window_objects(&self, cache: &Path, window: &[(String, Vec<String>)], owned: &HashSet<String>) -> Result<Option<(Vec<(usize, String)>, Vec<u64>)>, String> {
        if window.is_empty() {
            return Ok(Some((Vec::new(), Vec::new())));
        }
        let at: HashMap<&str, usize> = window.iter().enumerate().map(|(i, (c, _))| (c.as_str(), i)).collect();
        let revs: String = window.iter().map(|(c, _)| format!("{c}\n")).collect();
        let Ok(ran) = self.run(Some(cache), &os(&["rev-list", "--objects", "--in-commit-order", "--no-walk=unsorted", "--stdin"]), Input::Bytes(revs.into_bytes()), Output::Capture, &[], false) else { return Ok(None) };
        if !ran.ok {
            return Ok(None);
        }
        let mut lines: Vec<(usize, String)> = Vec::new();
        let mut current: Option<usize> = None;
        for line in ran.text().lines() {
            let oid = line.split(' ').next().unwrap_or_default();
            // A path git printed with a line break in it: its tail names no
            // object.
            if !is_object_id(oid) {
                continue;
            }
            if !line.contains(' ') {
                if let Some(&i) = at.get(oid) {
                    // In the order asked, or this git cannot be read so.
                    if current.is_some_and(|c| i != c + 1) || (current.is_none() && i != 0) {
                        return Ok(None);
                    }
                    current = Some(i);
                    if !owned.contains(oid) {
                        lines.push((i, line.to_owned()));
                    }
                    continue;
                }
            }
            let Some(i) = current else { return Ok(None) };
            if !owned.contains(oid) {
                lines.push((i, line.to_owned()));
            }
        }
        if current != Some(window.len() - 1) {
            return Ok(None);
        }
        let first: HashMap<&str, usize> = lines.iter().map(|(i, line)| (line.split(' ').next().unwrap_or_default(), *i)).collect();
        let asked: String = first.keys().map(|oid| format!("{oid}\n")).collect();
        // `<oid> <disk> <size> <delta base>`, or (an older git) `<oid> <disk>`.
        let sized = |format: &str| -> Option<String> {
            let ran = self.run(Some(cache), &[OsString::from("cat-file"), OsString::from(format!("--batch-check={format}"))], Input::Bytes(asked.clone().into_bytes()), Output::Capture, &[], false).ok()?;
            ran.ok.then(|| ran.text())
        };
        let Some(text) = sized("%(objectname) %(objectsize:disk) %(objectsize) %(deltabase)").or_else(|| sized("%(objectname) %(objectsize:disk)")) else { return Ok(None) };
        let mut sizes: HashMap<&str, u64> = HashMap::new();
        for line in text.lines() {
            let words: Vec<&str> = line.split(' ').collect();
            let (Some(oid), Some(disk)) = (words.first().and_then(|oid| first.get_key_value(oid)), words.get(1).and_then(|disk| disk.parse::<u64>().ok())) else { continue };
            let (oid, at) = (*oid.0, *oid.1);
            let size = match (words.get(2).and_then(|size| size.parse::<u64>().ok()), words.get(3)) {
                // Its base in the pack, by the time it is: its delta carries.
                (Some(_), Some(base)) if base.bytes().all(|b| b == b'0') || first.get(base).is_some_and(|b| *b <= at) => disk,
                (Some(whole), Some(_)) => disk.max(whole / 2),
                _ => disk,
            };
            sizes.insert(oid, size);
        }
        let mut cumulative = vec![0u64; window.len()];
        for (i, line) in &lines {
            let oid = line.split(' ').next().unwrap_or_default();
            let Some(size) = sizes.get(oid) else { return Ok(None) };
            cumulative[*i] = cumulative[*i].saturating_add(*size);
        }
        let mut sum = 0u64;
        for at in cumulative.iter_mut() {
            sum = sum.saturating_add(*at);
            *at = sum;
        }
        Ok(Some((lines, cumulative)))
    }

    /// The objects `window`'s commits name (each commit and its whole
    /// tree), less `owned`, as `pack-objects` reads them: for a git that
    /// cannot size them by commit ([`Git::window_objects`]).
    fn window_lines(&self, cache: &Path, window: &[(String, Vec<String>)], owned: &HashSet<String>) -> Result<Vec<String>, String> {
        if window.is_empty() {
            return Ok(Vec::new());
        }
        let revs: String = window.iter().map(|(c, _)| format!("{c}\n")).collect();
        let ran = self.run(Some(cache), &os(&["rev-list", "--objects", "--no-walk", "--stdin"]), Input::Bytes(revs.into_bytes()), Output::Capture, &[], false)?;
        if !ran.ok {
            return Err(format!("the history to unshallow could not be listed: {}", said(&ran.stderr)));
        }
        Ok(ran.text().lines().filter(|line| line.split(' ').next().is_some_and(|oid| is_object_id(oid) && !owned.contains(oid))).map(str::to_owned).collect())
    }

    fn cache_shares_with(&self, cache: &Path, receiver: &BaseCheck) -> bool {
        receiver.head_commit.iter().chain(receiver.known_commits.iter().take(KNOWN_COMMITS_MOST)).any(|sha| check_commit_sha(sha).is_ok() && self.has_commit(cache, sha))
    }

    /// Which of a bundle's prerequisites (`needs`) a receiver lacks when
    /// its node answered the base check from before prerequisites were
    /// asked (it said `has_base` alone), judged in `cache` from what it
    /// did say:
    ///
    /// - The base is missing exactly when the receiver said it lacks it.
    /// - A full receiver holds every ancestor of what it shares with the
    ///   cache (its head, the base it holds, its `known_commits`); anything
    ///   else is missing.
    /// - A shallow receiver holds its boundary commits and, its whole
    ///   boundary named, what its HEAD, the base it holds or its
    ///   `known_commits` reach above it; a prerequisite below its boundary,
    ///   or under none of them, is missing.
    ///
    /// In doubt, a prerequisite reads as missing, so it is bridged.
    pub fn infer_missing_prerequisites(&self, cache: &Path, needs: &[String], base_commit: &str, has_base: bool, receiver: &BaseCheck) -> Result<Vec<String>, String> {
        check_commit_sha(base_commit)?;
        let needs = unique(needs);
        if needs.len() > GIT_HANDOFF_PREREQUISITES_MOST {
            return Err(format!("the bundle needs {} commits, past the {GIT_HANDOFF_PREREQUISITES_MOST} a handoff bridges", needs.len()));
        }
        for sha in &needs {
            check_commit_sha(sha)?;
        }
        let head = receiver.head_commit.as_deref().filter(|sha| check_commit_sha(sha).is_ok() && self.has_commit(cache, sha));
        // A base the receiver holds connected is as good an anchor as its
        // HEAD (often a commit of its own the cache never saw): what lies
        // under it, above the boundary, is held too.
        let base = (has_base && self.has_commit(cache, base_commit)).then_some(base_commit);
        let mut missing = Vec::new();
        if !receiver.is_shallow {
            let mut against: Vec<&str> = Vec::new();
            for sha in head.into_iter().chain(base).chain(receiver.known_commits.iter().take(KNOWN_COMMITS_MOST).map(String::as_str)) {
                if check_commit_sha(sha).is_ok() && !against.contains(&sha) && self.has_commit(cache, sha) {
                    against.push(sha);
                }
            }
            for p in needs {
                let holds = if p == base_commit { has_base } else { against.iter().any(|a| self.is_ancestor(cache, &p, a)) };
                if !holds {
                    missing.push(p);
                }
            }
            return Ok(missing);
        }
        // The base it says it lacks is never held, even named in its
        // boundary (left there without its objects).
        let held: Vec<&str> = receiver.shallow_roots.iter().take(GIT_HANDOFF_SHALLOW_ROOTS_MOST).map(String::as_str).filter(|sha| check_commit_sha(sha).is_ok() && self.has_commit(cache, sha) && (has_base || *sha != base_commit)).collect();
        // What lies below the boundary: each boundary commit's parents.
        let mut below: Vec<String> = Vec::new();
        for r in &held {
            for p in self.parents(cache, r)? {
                if !below.contains(&p) {
                    below.push(p);
                }
            }
        }
        // What they reach is held only when its boundary is known whole (as
        // [`ReceiverView`] has it): at least one boundary commit, none left
        // unnamed or unheld. And never by a known commit that reaches the
        // base it says it lacks.
        let whole = !held.is_empty() && receiver.shallow_roots.len() < GIT_HANDOFF_SHALLOW_ROOTS_MOST && (has_base || !receiver.shallow_roots.iter().any(|sha| sha == base_commit));
        let anchors: Vec<&str> = if whole {
            let known = receiver.known_commits.iter().take(KNOWN_COMMITS_MOST).map(String::as_str);
            let known = known.filter(|sha| check_commit_sha(sha).is_ok() && self.has_commit(cache, sha) && (has_base || !self.is_ancestor(cache, base_commit, sha)));
            head.into_iter().chain(base).chain(known).collect()
        } else {
            Vec::new()
        };
        for p in needs {
            let lacks = if p == base_commit {
                !has_base
            } else if held.contains(&p.as_str()) {
                false
            } else {
                below.iter().any(|b| self.is_ancestor(cache, &p, b)) || !anchors.iter().any(|anchor| self.is_ancestor(cache, &p, anchor))
            };
            if lacks {
                missing.push(p);
            }
        }
        Ok(missing)
    }

    /// Each commit `rev-list --parents` lists, with its parents.
    fn rev_list(&self, cache: &Path, args: &[String]) -> Result<Vec<(String, Vec<String>)>, String> {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let text = self.git_ok(cache, &args)?.text();
        Ok(text
            .lines()
            .filter_map(|line| {
                let mut words = line.split_whitespace();
                let commit = words.next()?.to_owned();
                Some((commit, words.map(str::to_owned).collect()))
            })
            .collect())
    }
}

impl BridgePlan {
    /// A bridge of `packs`, one at the least.
    fn of(packs: Vec<BridgePack>, new_shallow_roots: Vec<String>, drop_shallow_roots: Vec<String>, commits: usize, ancestor: bool) -> BridgePlan {
        let bytes = packs.iter().map(|pack| pack.bytes).sum();
        let sha256 = packs.first().map(|pack| pack.sha256.clone()).unwrap_or_default();
        BridgePlan { packs, new_shallow_roots, drop_shallow_roots, commits, bytes, sha256, ancestor, unjoined: None, unjoined_beside: false, unjoined_head: None, head_unknown: false }
    }
}

/// Why a bridge that must be one pack is refused past `max_bytes`: with what
/// it takes on disk (`disk`, where git can say) when that is what says so
/// ([`past_on_disk`]), since git is ended before it says what it packs to.
fn past_one_pack(max_bytes: u64, disk: Option<u64>) -> String {
    past_on_disk(max_bytes, disk).unwrap_or_else(|| format!("the bridge pack is past the {} MiB the hub sends", max_bytes >> 20))
}

/// Why a bridge that takes `disk` in the cache is past `max_bytes` whatever
/// git packs it to: none unless it is past twice them.
fn past_on_disk(max_bytes: u64, disk: Option<u64>) -> Option<String> {
    let disk = disk.filter(|disk| *disk > max_bytes.saturating_mul(2))?;
    Some(format!("the bridge would be {ABOUT}{} MiB, past the {} MiB the hub sends", disk.div_ceil(1 << 20), max_bytes >> 20))
}

/// Commits `rev-list --parents` listed, each with its parents.
type Commits = Vec<(String, Vec<String>)>;

/// [`Git::way_rank`]'s answer.
type WayRank = (bool, bool, bool, usize, usize);

/// The most packs [`Git::deepen_unshallow`] cuts for one bridge, every
/// window and every number of boundary commits it tries together: the
/// hub's cache is held while it does.
const DEEPEN_PACK_TRIES_MOST: usize = 8;

/// What [`Git::deepen_unshallow`] may still spend: packs, and time.
struct Tries {
    left: usize,
    until: Instant,
    /// One more was wanted once none was left.
    out: bool,
}

impl Tries {
    fn new(wait: Duration) -> Tries {
        Tries { left: DEEPEN_PACK_TRIES_MOST, until: Instant::now() + wait, out: false }
    }

    /// Spends one pack, when one is left within the time.
    fn take(&mut self) -> bool {
        if self.left == 0 || Instant::now() >= self.until {
            self.out = true;
            return false;
        }
        self.left -= 1;
        true
    }
}

/// Which commits of the hub's cache are ancestors of which, each pair asked
/// of git once for all the ways one bridge weighs: a receiver names up to
/// [`GIT_HANDOFF_SHALLOW_ROOTS_MOST`] boundary commits, each asked about
/// again for every target. The history is the cache's whole one, and it
/// never changes what was asked of it.
struct Ancestry<'a> {
    git: &'a Git,
    cache: &'a Path,
    asked: std::cell::RefCell<HashMap<(String, String), bool>>,
}

impl<'a> Ancestry<'a> {
    fn new(git: &'a Git, cache: &'a Path) -> Ancestry<'a> {
        Ancestry { git, cache, asked: Default::default() }
    }

    /// [`Git::is_ancestor`] in the cache.
    fn is_ancestor(&self, a: &str, b: &str) -> bool {
        *self.asked.borrow_mut().entry((a.to_owned(), b.to_owned())).or_insert_with(|| self.git.is_ancestor(self.cache, a, b))
    }
}

/// A shallow receiver's history as it sees it, judged in the hub's cache:
/// cut at its boundary commits (`owned`, in a shallow file of the hub's
/// own that git reads through `--shallow-file`), and held above them as far
/// as its HEAD, the base it holds connected, or one of its `known_commits`
/// (`anchors`) reaches. Its anchors are trusted only where that view is the
/// receiver's own: every boundary commit it has named (fewer than
/// [`GIT_HANDOFF_SHALLOW_ROOTS_MOST`]), none of them a commit it lacks, and
/// each anchor in the cache; else it holds its boundary commits alone. The
/// shallow file is removed when it is dropped.
struct ReceiverView<'a> {
    git: &'a Git,
    cache: &'a Path,
    owned: HashSet<String>,
    anchors: Vec<String>,
    /// It named as many boundary commits as it may: there may be more.
    boundary_capped: bool,
    shallow: Option<PathBuf>,
    /// Removes `shallow` when dropped.
    _removed: LockFile,
    held: std::cell::RefCell<HashMap<String, bool>>,
}

impl<'a> ReceiverView<'a> {
    fn new(git: &'a Git, cache: &'a Path, receiver: &BaseCheck, held: &[String], owned_roots: &[String], base: Option<&str>, out: &Path) -> Result<ReceiverView<'a>, String> {
        let shallow = if owned_roots.is_empty() {
            None
        } else {
            let dir = out.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
            let path = std::path::absolute(dir.join(unique_name("unshallow-view-"))).map_err(|e| format!("the receiver's boundary: {e}"))?;
            let text: String = owned_roots.iter().map(|r| format!("{r}\n")).collect();
            write_private(&path, text.as_bytes(), 0o600)?;
            Some(path)
        };
        let boundary_capped = receiver.shallow_roots.len() >= GIT_HANDOFF_SHALLOW_ROOTS_MOST;
        let whole = !owned_roots.is_empty() && owned_roots.len() == held.len() && !boundary_capped;
        let mut anchors: Vec<String> = Vec::new();
        if whole {
            let based = base.filter(|_| receiver.has_base);
            for sha in receiver.head_commit.as_deref().into_iter().chain(based).chain(receiver.known_commits.iter().take(KNOWN_COMMITS_MOST).map(String::as_str)) {
                if check_commit_sha(sha).is_ok() && !anchors.iter().any(|a| a == sha) && git.has_commit(cache, sha) {
                    anchors.push(sha.to_owned());
                }
            }
        }
        Ok(ReceiverView { git, cache, owned: owned_roots.iter().cloned().collect(), anchors, boundary_capped, _removed: LockFile(shallow.clone()), shallow, held: Default::default() })
    }

    /// One of its boundary commits.
    fn owns(&self, sha: &str) -> bool {
        self.owned.contains(sha)
    }

    /// Judges `asked` ([`ReceiverView::judge`]) once its anchors are settled
    /// against `lacked`, the commits it says it lacks: one of those is no
    /// anchor, and when an anchor still reaches one above its boundary (its
    /// history damaged there), or git cannot say, none is trusted.
    fn settle(&mut self, lacked: &[String], asked: &[String]) {
        self.anchors.retain(|a| !lacked.contains(a));
        self.judge(&[lacked, asked].concat());
        if !self.anchors.is_empty() && lacked.iter().any(|sha| self.holds(sha) != Some(false)) {
            self.anchors.clear();
            self.held.borrow_mut().clear();
        }
    }

    /// Whether it holds `sha`: a boundary commit, or a commit an anchor
    /// reaches without passing its boundary. In doubt (git failing), not.
    fn is_held(&self, sha: &str) -> bool {
        self.holds(sha) == Some(true)
    }

    /// [`ReceiverView::is_held`], none when git cannot say.
    fn holds(&self, sha: &str) -> Option<bool> {
        if self.owns(sha) {
            return Some(true);
        }
        if self.anchors.is_empty() {
            return Some(false);
        }
        if let Some(held) = self.held.borrow().get(sha) {
            return Some(*held);
        }
        let mut revs = format!("{sha}\n");
        for a in &self.anchors {
            revs.push_str(&format!("^{a}\n"));
        }
        // Listed: no anchor reaches it.
        let held = self.rev_list(&["rev-list", "--max-count=1"], revs).ok()?.is_empty();
        self.held.borrow_mut().insert(sha.to_owned(), held);
        Some(held)
    }

    /// Judges at once whether it holds each of `shas` (as
    /// [`ReceiverView::is_held`] would, one walk for them all rather than
    /// one each), remembered for `is_held`: one the walk past its anchors
    /// lists it lacks, one it never lists it holds. The walk is never cut
    /// short: each commit it left unjudged would take one of its own, and
    /// through `--shallow-file` git reads no commit-graph, so any of them
    /// may read the whole history. When git fails, every one is left to
    /// `is_held` to judge alone.
    fn judge(&self, shas: &[String]) {
        if self.anchors.is_empty() {
            return;
        }
        let asked: Vec<&String> = shas.iter().filter(|sha| !self.owns(sha) && !self.held.borrow().contains_key(sha.as_str())).collect();
        if asked.is_empty() {
            return;
        }
        let mut revs: String = asked.iter().map(|sha| format!("{sha}\n")).collect();
        for not in self.anchors.iter().chain(self.owned.iter()) {
            revs.push_str(&format!("^{not}\n"));
        }
        let Ok(listed) = self.rev_list(&["rev-list"], revs) else { return };
        let listed: HashSet<String> = listed.into_iter().map(|(c, _)| c).collect();
        let mut held = self.held.borrow_mut();
        for sha in asked {
            held.insert(sha.clone(), !listed.contains(sha.as_str()));
        }
    }

    /// Every commit `from` reach without passing its boundary, themselves
    /// too; none of none. None when git cannot say, or when it named as many
    /// boundary commits as it may: one left out would not stop the walk.
    fn reached_from(&self, from: &[impl AsRef<str>]) -> Option<HashSet<String>> {
        if self.boundary_capped {
            return None;
        }
        if from.is_empty() {
            return Some(HashSet::new());
        }
        let listed = self.rev_list(&["rev-list"], from.iter().map(|c| format!("{}\n", c.as_ref())).collect()).ok()?;
        Some(listed.into_iter().map(|(c, _)| c).collect())
    }

    /// Every commit below `seed` it lacks, with its parents, newest first,
    /// at most `most`: past its anchors and its boundary commits.
    fn walk(&self, seed: &[String], most: usize) -> Result<Commits, String> {
        let mut revs: String = seed.iter().map(|c| format!("{c}\n")).collect();
        for not in self.anchors.iter().chain(if self.shallow.is_some() { self.owned.iter().collect::<Vec<_>>() } else { Vec::new() }) {
            revs.push_str(&format!("^{not}\n"));
        }
        self.rev_list(&["rev-list", "--parents", "--topo-order", &format!("--max-count={most}")], revs)
    }

    /// `rev-list` of `revs` (one a line) in the cache, cut at its boundary.
    fn rev_list(&self, args: &[&str], revs: String) -> Result<Commits, String> {
        let mut all: Vec<OsString> = Vec::new();
        if let Some(shallow) = &self.shallow {
            all.push(OsString::from("--shallow-file"));
            all.push(shallow.as_os_str().to_owned());
        }
        all.extend(args.iter().map(OsString::from));
        all.push(OsString::from("--stdin"));
        let ran = self.git.run(Some(self.cache), &all, Input::Bytes(revs.into_bytes()), Output::Capture, &[], false)?;
        if !ran.ok {
            return Err(format!("the history to unshallow could not be listed: {}", said(&ran.stderr)));
        }
        Ok(ran
            .text()
            .lines()
            .filter_map(|line| {
                let mut words = line.split_whitespace();
                let commit = words.next()?.to_owned();
                Some((commit, words.map(str::to_owned).collect()))
            })
            .collect())
    }
}

/// A shallow receiver's HEAD, when the hub's cache knows it, and which of its
/// boundary commits HEAD reaches as the receiver reads its history: never by
/// the cache's whole one, where a side root may lie under HEAD past the
/// boundary that cuts it off there.
struct HeadLine<'a> {
    head: Option<&'a str>,
    lines: &'a Ancestry<'a>,
    view: &'a ReceiverView<'a>,
    /// [`HeadLine::reached`], walked once.
    reached: std::cell::OnceCell<Option<HashSet<String>>>,
}

impl<'a> HeadLine<'a> {
    fn new(head: Option<&'a str>, lines: &'a Ancestry<'a>, view: &'a ReceiverView<'a>) -> HeadLine<'a> {
        HeadLine { head, lines, view, reached: Default::default() }
    }

    /// Every commit HEAD reaches there ([`ReceiverView::reached_from`]). None
    /// when that cannot be told, or the cache does not know HEAD.
    fn reached(&self) -> Option<&HashSet<String>> {
        self.reached.get_or_init(|| self.view.reached_from(&[self.head?])).as_ref()
    }

    /// Whether HEAD reaches its boundary commit `r` there. By the cache's
    /// whole history where [`HeadLine::reached`] cannot be told. Walked only
    /// for one under HEAD on origin that another boundary commit may cut off.
    fn reaches(&self, r: &str) -> bool {
        let Some(head) = self.head else { return false };
        r == head || (self.lines.is_ancestor(r, head) && (self.view.owned.len() < 2 || self.reached().is_none_or(|reached| reached.contains(r))))
    }
}

/// A bundle's header: the commits it needs, and each ref it carries with
/// its commit (`(commit, ref)`).
pub type BundleHeader = (Vec<String>, Vec<(String, String)>);

/// What a bundle's pack holds ([`Git::inspect_bundle_pack`]).
struct BundlePack {
    /// Its header's `-<sha>` lines.
    prerequisites: HashSet<String>,
    /// Every commit in its pack, as indexed: its own, and any of the
    /// repository's a delta in it is on.
    commits: BTreeSet<String>,
    /// Those of them the bundle itself carries.
    own: BTreeSet<String>,
    /// Each of those commits' raw parents.
    parents: HashMap<String, Vec<String>>,
    /// Where its pack starts in the file.
    offset: u64,
}

/// What a bundle's header says: the commits it needs (`-<sha>` lines)
/// and the refs it carries (`<sha> <ref>`), read without git or a
/// repository. Refused for a file that is no v2 or v3 bundle.
pub fn bundle_header(path: &Path) -> Result<BundleHeader, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("the bundle: {e}"))?;
    let mut lines = std::io::BufReader::new(file.take(BUNDLE_HEADER_MOST)).split(b'\n');
    let first = lines.next().and_then(Result::ok).unwrap_or_default();
    if first != b"# v2 git bundle" && first != b"# v3 git bundle" {
        return Err("the file is not a Git bundle".into());
    }
    let (mut needs, mut carries) = (Vec::new(), Vec::new());
    for line in lines {
        let line = line.map_err(|e| format!("the bundle: {e}"))?;
        if line.is_empty() {
            return Ok((needs, carries));
        }
        let line = String::from_utf8_lossy(&line).into_owned();
        if line.starts_with('@') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('-') {
            let sha = rest.split_whitespace().next().unwrap_or_default();
            check_commit_sha(sha)?;
            needs.push(sha.to_owned());
        } else {
            let (sha, name) = line.split_once(' ').ok_or("the bundle's header is not one Git writes")?;
            check_commit_sha(sha)?;
            carries.push((sha.to_owned(), name.trim().to_owned()));
        }
    }
    Err("the bundle's header has no end".into())
}

/// Where a bundle's pack starts: just past its header's blank line, read
/// at most [`BUNDLE_HEADER_MOST`] in, and refused unless a pack (`PACK`)
/// starts there.
pub fn bundle_pack_offset(path: &Path) -> Result<u64, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("the bundle: {e}"))?;
    let mut reader = std::io::BufReader::new(file.take(BUNDLE_HEADER_MOST));
    let mut line = Vec::new();
    let mut offset = 0u64;
    let mut first = true;
    loop {
        line.clear();
        let n = reader.read_until(b'\n', &mut line).map_err(|e| format!("the bundle: {e}"))?;
        if n == 0 || line.last() != Some(&b'\n') {
            return Err("the bundle's header has no end".into());
        }
        offset += n as u64;
        if first {
            if line != b"# v2 git bundle\n" && line != b"# v3 git bundle\n" {
                return Err("the file is not a Git bundle".into());
            }
            first = false;
        } else if line == b"\n" {
            break;
        }
    }
    let mut file = std::fs::File::open(path).map_err(|e| format!("the bundle: {e}"))?;
    file.seek(SeekFrom::Start(offset)).map_err(|e| format!("the bundle: {e}"))?;
    let mut magic = [0u8; 4];
    file.read_exact(&mut magic).map_err(|_| "the bundle holds no pack".to_owned())?;
    if &magic != b"PACK" {
        return Err("the bundle holds no pack".into());
    }
    Ok(offset)
}

/// How many objects the pack at `offset` in `path` says it holds, by its own
/// header: `PACK`, a version (2 or 3) and the count, each number 4 bytes,
/// big-endian.
fn pack_object_count(path: &Path, offset: u64) -> Result<usize, String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("the bundle: {e}"))?;
    file.seek(SeekFrom::Start(offset)).map_err(|e| format!("the bundle: {e}"))?;
    let mut header = [0u8; 12];
    file.read_exact(&mut header).map_err(|_| "the bundle's pack has no whole header".to_owned())?;
    let [b'P', b'A', b'C', b'K', 0, 0, 0, 2 | 3, count @ ..] = header else {
        return Err("the bundle's pack is not one Git writes".into());
    };
    usize::try_from(u32::from_be_bytes(count)).map_err(|e| format!("the bundle's pack: {e}"))
}

/// The commits `git verify-pack -v` lists (`listing`) of a pack indexed
/// with `--fix-thin`: all of them, and those among the `sent` objects the
/// pack was sent with. `--fix-thin` puts the delta bases it took from the
/// repository after those, so they are the first `sent` by offset: counted,
/// never told by the file's length, which bytes after the pack would add to.
/// Refused when an object's offset cannot be read, or fewer are listed.
fn listed_commits(listing: &str, sent: usize) -> Result<(BTreeSet<String>, BTreeSet<String>), String> {
    let mut objects: Vec<(u64, &str, bool)> = Vec::new();
    for line in listing.lines() {
        // `<oid> <type> <size> <size in the pack> <offset> [<depth> <base>]`,
        // then lines that count them.
        let words: Vec<&str> = line.split_whitespace().collect();
        let [oid, kind @ ("commit" | "tree" | "blob" | "tag"), ref rest @ ..] = words[..] else { continue };
        if check_commit_sha(oid).is_err() {
            continue;
        }
        let at = rest.get(2).and_then(|at| at.parse::<u64>().ok()).ok_or("git verify-pack said no offset for an object of the bundle's pack")?;
        objects.push((at, oid, kind == "commit"));
    }
    if objects.len() < sent {
        return Err(format!("the bundle's pack says it holds {sent} objects, and git lists {}", objects.len()));
    }
    objects.sort_unstable();
    let commits_of = |objects: &[(u64, &str, bool)]| objects.iter().filter(|(_, _, commit)| *commit).map(|(_, oid, _)| (*oid).to_owned()).collect();
    Ok((commits_of(&objects), commits_of(&objects[..sent])))
}

/// `objects` as a line of `objects/info/alternates` that git reads as that
/// very path: none when it would read another (a line's end in it, or what
/// begins a quoted one or a comment).
fn alternate_line(objects: &Path) -> Option<&str> {
    objects.to_str().filter(|path| !path.contains(['\n', '\r']) && !path.starts_with(['"', '#']))
}

/// Why a handoff needing `need`, on no branch of origin's, is not pushed.
fn base_not_on_origin(need: &str) -> String {
    format!(
        "the handoff's base ({}) is not on origin: it is not on any branch on origin (stale in the hub's cache or on a tag alone), so it cannot be pushed from the hub: fetch origin's default branch with `git_fetch`, rebase or cherry-pick your changes onto it, publish again, and push",
        need.get(..12).unwrap_or(need)
    )
}

/// A set of commits a shallow receiver's bridge carries, refused past
/// `most` or empty.
fn within(set: Vec<(String, Vec<String>)>, most: usize) -> Result<Vec<(String, Vec<String>)>, String> {
    if set.len() > most {
        return Err(too_far(set.len(), most));
    }
    if set.is_empty() {
        return Err(NOTHING_BETWEEN.into());
    }
    Ok(set)
}

/// Whether the commits `set` adds to `merged` stay within `max_commits`:
/// with a slot for each target `after` that neither holds, and alone.
fn way_fits(set: &[(String, Vec<String>)], merged: &BTreeMap<String, Vec<String>>, after: &[&String], max_commits: usize) -> (bool, bool) {
    let added = set.iter().filter(|(c, _)| !merged.contains_key(c)).count();
    let remaining = after.iter().filter(|u| !merged.contains_key(u.as_str()) && !set.iter().any(|(c, _)| c.as_str() == u.as_str())).count();
    let alone = merged.len().saturating_add(added);
    (alone.saturating_add(remaining) <= max_commits, alone <= max_commits)
}

/// The commits reached from `from` (themselves too) through the parents
/// `commits` names, as git reads them past a shallow boundary: one in `cut`
/// has none.
fn reachable<'a>(commits: &'a BTreeMap<String, Vec<String>>, cut: &HashSet<&str>, from: impl IntoIterator<Item = &'a str>) -> HashSet<&'a str> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut next: Vec<&str> = from.into_iter().collect();
    while let Some(sha) = next.pop() {
        if seen.insert(sha) && !cut.contains(sha) {
            next.extend(commits.get(sha).into_iter().flatten().map(String::as_str));
        }
    }
    seen
}

/// Why a bridge with no commit to carry is not cut.
const NOTHING_BETWEEN: &str = "there is nothing between the receiver and the handoff's base to bridge";

/// Why a shallow receiver's bridge of `commits` is refused past `most`.
fn too_far(commits: usize, most: usize) -> String {
    format!("the receiver is {commits} commits from the handoff's base, past the {most} the hub bridges: run git_fetch with unshallow: true, or start from a newer checkout")
}

/// Why a full receiver's bridge is refused past `most`: its commits are
/// counted no further ([`Git::count_commits`]).
fn full_too_far(most: usize) -> String {
    format!("the receiver is more than {most} commits from the handoff's base, the most the hub bridges: fetch on a machine with origin credentials (git fetch origin), or start from a newer checkout")
}

/// `rev-list` of a commit alone, with its parents.
fn one_commit(sha: &str) -> Vec<String> {
    vec!["rev-list".to_owned(), "--parents".to_owned(), "-n".to_owned(), "1".to_owned(), sha.to_owned()]
}

/// Whether `word` is an object id as git prints one (SHA-1 or SHA-256 hex).
fn is_object_id(word: &str) -> bool {
    matches!(word.len(), 40 | 64) && word.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The commits named, each once, in the order first named.
fn unique(shas: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    shas.iter().filter(|sha| seen.insert(sha.as_str())).cloned().collect()
}

/// The working trees `git worktree list --porcelain` says, but a bare
/// repository, one whose folder is gone (`prunable`) and one on a branch
/// with no commit yet.
fn parse_worktrees(text: &str) -> Vec<Worktree> {
    text.split("\n\n")
        .filter_map(|entry| {
            let (mut path, mut head, mut branch, mut detached) = (None, None, None, false);
            for line in entry.lines() {
                let (key, value) = line.split_once(' ').unwrap_or((line, ""));
                match key {
                    "worktree" => path = Some(PathBuf::from(value)),
                    "HEAD" => head = Some(value.trim().to_owned()),
                    "branch" => branch = value.trim().strip_prefix("refs/heads/").map(str::to_owned),
                    "detached" => detached = true,
                    "bare" | "prunable" => return None,
                    _ => {}
                }
            }
            let head = head.filter(|sha| check_commit_sha(sha).is_ok() && sha != ZERO_OID)?;
            (detached || branch.is_some()).then_some(Worktree { path: path?, head, branch })
        })
        .collect()
}

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(|a| OsStr::new(a).to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::wire::GIT_HANDOFF_BUNDLE_MOST;

    /// The boundary is moved in the folder that was held, and none of another
    /// repository's is read, though a link to that one is in its place by then;
    /// and it is not moved at all where one is there already.
    #[cfg(unix)]
    #[test]
    fn a_shallow_boundary_is_moved_in_the_folder_held_open_alone() {
        let tmp = Scratch(std::env::temp_dir().join(unique_name("pill-gh-boundary-")));
        std::fs::create_dir_all(tmp.0.join("own")).unwrap();
        let root = tmp.0.canonicalize().unwrap();
        let (own, repo, outside) = (root.join("own"), root.join("own/repo"), root.join("outside"));
        let [was, theirs, added] = ["a", "b", "c"].map(|c| c.repeat(40));
        for (dir, sha) in [(&repo, &was), (&outside, &theirs)] {
            std::fs::create_dir(dir).unwrap();
            Git::default().init(dir).unwrap();
            std::fs::write(dir.join(".git/shallow"), format!("{sha}\n")).unwrap();
        }
        let git = Git::default().within(&own);
        let held = pill_git_confine::common_folder(&repo, Some(&own)).unwrap();
        std::fs::rename(&repo, own.join("aside")).unwrap();
        std::os::unix::fs::symlink(&outside, &repo).unwrap();

        Git::move_shallow_in(&held, std::slice::from_ref(&added), &[]).unwrap();
        assert_eq!(std::fs::read_to_string(own.join("aside/.git/shallow")).unwrap(), format!("{was}\n{added}\n"), "its own, and none of the other's");
        // Emptied: the file goes, there alone.
        Git::move_shallow_in(&held, &[], &[was, added.clone()]).unwrap();
        assert!(!own.join("aside/.git/shallow").exists());
        assert!(git.move_shallow(&repo, &[added], &[]).is_err(), "a link there already");
        assert_eq!(std::fs::read_to_string(outside.join(".git/shallow")).unwrap(), format!("{theirs}\n"));
        for dir in [own.join("aside"), outside] {
            assert!(!dir.join(".git/shallow.lock").exists());
        }
    }

    /// A shallow boundary is read in the folder held open, and never where a
    /// link in its place leads.
    #[cfg(unix)]
    #[test]
    fn a_shallow_boundary_is_read_in_the_folder_held_open() {
        let tmp = Scratch(std::env::temp_dir().join(unique_name("pill-gh-boundary-read-")));
        std::fs::create_dir_all(tmp.0.join("own")).unwrap();
        let root = tmp.0.canonicalize().unwrap();
        let (own, repo, outside) = (root.join("own"), root.join("own/repo"), root.join("outside"));
        let [ours, theirs] = ["a", "b"].map(|c| c.repeat(40));
        for (dir, sha) in [(&repo, &ours), (&outside, &theirs)] {
            std::fs::create_dir(dir).unwrap();
            Git::default().init(dir).unwrap();
            std::fs::write(dir.join(".git/shallow"), format!("{sha}\n")).unwrap();
        }
        let git = Git::default().reading_within(&own);
        assert_eq!(git.shallow_roots(&repo).unwrap(), std::slice::from_ref(&ours));
        let held = pill_git_confine::common_folder(&repo, Some(&own)).unwrap();
        std::fs::rename(&repo, own.join("aside")).unwrap();
        std::os::unix::fs::symlink(&outside, &repo).unwrap();
        assert_eq!(Git::shallow_in(&held).unwrap().unwrap(), format!("{ours}\n").into_bytes());
        assert!(git.shallow_bytes(&repo).is_err() && git.shallow_roots(&repo).is_err(), "a link there already");
        // One that is a link itself is not gone through; none is none.
        let file = own.join("aside/.git/shallow");
        std::fs::remove_file(&file).unwrap();
        assert_eq!(Git::shallow_in(&held).unwrap(), None);
        std::os::unix::fs::symlink(outside.join(".git/shallow"), &file).unwrap();
        assert!(Git::shallow_in(&held).is_err());
    }

    #[test]
    fn a_ref_moved_is_told_from_one_origin_refused() {
        let main = "refs/heads/main";
        let lock = |ref_name: &str, why: &str| format!("remote: error: cannot lock ref '{ref_name}': {why}        \nerror: failed to push some refs to 'x'");
        let (x, y) = ("a".repeat(40), "b".repeat(40));
        let at = format!("is at {x} but expected {y}");
        let failed = "[remote rejected] (failed to update ref)";
        // As git says them from 2.51 on.
        let (old_value, exists, clash) = ("[remote rejected] (incorrect old value provided)", "[remote rejected] (reference already exists)", "[remote rejected] (refname conflict)");
        // Git's own words here, a race origin lost, and one said in the summary.
        for (summary, stderr) in [
            ("[rejected] (stale info)", String::new()),
            ("[rejected] (non-fast-forward)", String::new()),
            ("[rejected] (fetch first)", String::new()),
            (failed, lock(main, &at)),
            (failed, lock(main, "reference already exists")),
            (old_value, String::new()),
            (old_value, lock(main, &at)),
            (exists, lock(main, "reference already exists")),
            (format!("[remote rejected] (cannot lock ref '{main}': {at})").as_str(), String::new()),
        ] {
            assert!(ref_moved(summary, &stderr, main), "{summary}: {stderr}");
        }
        // A rule of origin's in the same words, a name that clashes, a lock
        // left behind, another ref's race, and a hook's words for its own.
        for (summary, stderr) in [
            ("[remote rejected] (non-fast-forward)", "remote: error: denying non-fast-forward refs/heads/main".to_owned()),
            (failed, lock(main, "'refs/heads/main/sub' exists; cannot create 'refs/heads/main'")),
            (failed, lock(main, "Unable to create '/o.git/refs/heads/main.lock': File exists.")),
            (failed, lock("refs/heads/main-2", &at)),
            (failed, String::new()),
            (clash, String::new()),
            (clash, lock(main, "'refs/heads/main/sub' exists; cannot create 'refs/heads/main'")),
            ("[remote rejected] (failed to update refs)", String::new()),
            (exists, String::new()),
            (exists, lock(main, "Unable to create '/o.git/refs/heads/main.lock': File exists.")),
            (exists, lock("refs/heads/main-2", "reference already exists")),
            ("[remote rejected] (pre-receive hook declined)", lock(main, &at)),
            ("[remote rejected] (cannot lock ref 'refs/heads/main': 'refs/heads/main/non-fast-forward' exists)", String::new()),
            ("[remote failure] (remote failed to report status)", String::new()),
        ] {
            assert!(!ref_moved(summary, &stderr, main), "{summary}: {stderr}");
        }
    }

    #[test]
    fn what_origin_answered_is_read_from_the_refs_own_line() {
        let ran = |stdout: &str| Ran { ok: false, code: Some(1), stdout: stdout.as_bytes().to_vec(), stderr: "error: failed to push some refs to 'x' (non-fast-forward, rejected)".into(), told: None, overflowed: false, in_repository: true };
        let said = "To x\n!\tabc:refs/heads/a\t[rejected] (stale info)\n!\t(delete):refs/heads/b\t[remote rejected] (hook declined)\n!\t:refs/heads/rejected\t[remote failure] (remote failed to report status)\nDone\n";
        for (branch, why) in [("a", NotTaken::Moved), ("b", NotTaken::Refused), ("rejected", NotTaken::Failed), ("unnamed", NotTaken::Failed)] {
            assert_eq!(not_taken(&ran(said), &format!("refs/heads/{branch}")), why, "{branch}");
        }
        assert_eq!(not_taken(&ran(""), "refs/heads/a"), NotTaken::Failed);
    }

    #[test]
    fn a_refs_reason_is_its_own_line_and_never_another_refs() {
        let (x, y) = ("a".repeat(40), "b".repeat(40));
        // Git's advice on a lock left behind, as older ones give it.
        let advice = "remote: \nremote: Another git process seems to be running in this repository, e.g.        \nremote: remove the file manually to continue.        \n";
        let lock = |name: &str, why: &str| format!("remote: error: cannot lock ref 'refs/heads/{name}': {why}        \n");
        let held = "Unable to create '/o.git/./refs/heads/wip/a.lock': File exists.";
        let clash = "'refs/heads/wip/d/sub' exists; cannot create 'refs/heads/wip/d'";
        let moved = format!("is at {x} but expected {y}");
        let gone = "unable to resolve reference 'refs/heads/wip/c'";
        let all = |advice: &str| {
            [
                &lock("wip/a", held),
                advice,
                &lock("wip/b", &moved),
                &lock("wip/c", gone),
                &lock("wip/d", clash),
                "remote: no refs/heads/wip/e today        \nremote: error: hook declined to update refs/heads/wip/e        \n",
                "remote: error: denying ref deletion for refs/heads/wip/f'        \n",
                "remote: error: Unable to create '/o.git/./packed-refs.lock': File exists.        \nerror: failed to push some refs to 'x'\n",
            ]
            .concat()
        };
        let reason = |stderr: &str, name: &str| ref_reason(stderr, &format!("refs/heads/{name}"));
        for stderr in [all(advice), all("")] {
            for (name, why) in [("wip/a", held), ("wip/b", &moved), ("wip/c", gone), ("wip/d", clash)] {
                assert_eq!(reason(&stderr, name).as_deref(), Some(lock(name, why).trim_end()), "{name}");
            }
            assert_eq!(reason(&stderr, "wip/e").as_deref(), Some("remote: error: hook declined to update refs/heads/wip/e"));
            assert_eq!(reason(&stderr, "wip/f'").as_deref(), Some("remote: error: denying ref deletion for refs/heads/wip/f'"));
            // Named in another's line, a part of a name, or in none.
            for other in ["wip/d/sub", "wip/a.lock", "wip", "wip/f", "wip/a-2", "wip/none"] {
                assert_eq!(reason(&stderr, other), None, "{other}");
            }
        }
        // Git from 2.51 to 2.53 may say it in the summary alone.
        assert_eq!(reason("error: failed to push some refs to 'x'\n", "wip/a"), None);

        // GitHub's rules, one block for each ref.
        let rules = |name: &str, why: &str| format!("remote: error: GH013: Repository rule violations found for refs/heads/{name}.        \nremote: Review all repository rules at https://github.com/o/r/rules?ref={name}        \nremote: \nremote: - {why}        \nremote: \n");
        let stderr = format!("{}{}error: failed to push some refs to 'x'\n", rules("wip/a", "Cannot delete this branch."), rules("wip/b", "Changes must be made through a pull request."));
        assert_eq!(reason(&stderr, "wip/a").unwrap(), "remote: error: GH013: Repository rule violations found for refs/heads/wip/a. / remote: Review all repository rules at https://github.com/o/r/rules?ref=wip/a / remote: - Cannot delete this branch.");
        let b = reason(&stderr, "wip/b").unwrap();
        assert!(b.ends_with("- Changes must be made through a pull request.") && !b.contains("wip/a") && !b.contains("Cannot delete"), "{b}");
        // Bounded, however long.
        assert_eq!(reason(&lock("wip/a", &"é".repeat(1_000)), "wip/a").unwrap().chars().count(), 400);
    }

    #[test]
    fn a_refs_reason_keeps_githubs_error_lines_that_name_no_ref() {
        let reason = |stderr: &str, name: &str| ref_reason(stderr, &format!("refs/heads/{name}"));
        let head = |name: &str| format!("remote: error: GH006: Protected branch update failed for refs/heads/{name}.");
        let (kept, check, review) = ("remote: error: Cannot delete this protected branch", "remote: error: Required status check \"ci\" is expected.", "remote: error: At least 1 approving review is required.");
        let lock = "remote: error: cannot lock ref 'refs/heads/wip/d': reference already exists";
        // Each ref's block, one after another, then a ref's error that is
        // not GitHub's, with a line after it that names none.
        let said = [&head("wip/a"), kept, &head("wip/b"), "remote:", check, review, &head("wip/c"), lock, kept, "error: failed to push some refs to 'x'"];
        let stderr: String = said.iter().map(|line| format!("{line}        \n")).collect();
        assert_eq!(reason(&stderr, "wip/a").unwrap(), format!("{} / {kept}", head("wip/a")));
        assert_eq!(reason(&stderr, "wip/b").unwrap(), format!("{} / {check} / {review}", head("wip/b")));
        // None of its own: never what comes after another ref's line, nor
        // after a line that is not GitHub's.
        assert_eq!(reason(&stderr, "wip/c").unwrap(), head("wip/c"));
        assert_eq!(reason(&stderr, "wip/d").unwrap(), lock);
        // Another of GitHub's own errors ends it, even one that names no ref.
        let stderr = format!("{}\n{kept}\nremote: error: GH001: Large files detected.\n{check}\n", head("wip/a"));
        assert_eq!(reason(&stderr, "wip/a").unwrap(), format!("{} / {kept}", head("wip/a")));
    }

    #[test]
    fn a_long_branch_name_never_cuts_githubs_reason() {
        let why = "Cannot delete this branch, as its rules say.";
        // As long as the ones cut before, the longest a ref may be, and one
        // of more bytes than characters.
        for name in [format!("wip/{}", "a".repeat(104)), format!("wip/{}", "a".repeat(240)), format!("wip/{}", "é".repeat(120))] {
            let head = format!("remote: error: GH013: Repository rule violations found for refs/heads/{name}.");
            let address = format!("remote: Review all repository rules at https://github.com/pill-tech/pill/rules?ref=refs%2Fheads%2F{}", name.replace('/', "%2F"));
            let stderr = format!("{head}        \n{address}        \nremote: \nremote: - {why}        \nremote: \nerror: failed to push some refs to 'x'\n");
            let said = ref_reason(&stderr, &format!("refs/heads/{name}")).unwrap();
            assert!(said.starts_with(&head) && said.ends_with(&format!(" / remote: - {why}")), "{said}");
            // The address whole too, where both fit.
            assert_eq!(said.contains(&format!(" / {address} / ")), head.chars().count() + 3 + address.chars().count() <= 400, "{said}");
            // Both parts are bounded, however much there is.
            let much = stderr.replace(why, &"é".repeat(1_000));
            assert!(ref_reason(&much, &format!("refs/heads/{name}")).unwrap().chars().count() <= 400 + 3 + 400);
        }
    }

    #[test]
    fn the_last_words_keep_origins_own_error_before_them() {
        // Short, or with no error of origin's: the last 4 lines, as they are.
        assert_eq!(said("\none\ntwo\n"), "one / two");
        assert_eq!(said("1\n2\n3\n4\n5\n"), "2 / 3 / 4 / 5");
        // One among them already is not said twice.
        assert_eq!(said("remote: error: a\n2\nremote: error: b\n4\n5"), "2 / remote: error: b / 4 / 5");
        // A refusal by GitHub's rules: the error, its address and the reason.
        let refused = "remote: error: GH013: Repository rule violations found for refs/heads/wip/x.        \nremote: Review all repository rules at https://github.com/o/r/rules?ref=refs%2Fheads%2Fwip%2Fx        \nremote: \nremote: - Cannot create ref due to creations being restricted.        \nremote: \nerror: failed to push some refs to 'https://github.com/o/r'\n";
        let words = said(refused);
        assert!(words.starts_with("remote: error: GH013: Repository rule violations found for refs/heads/wip/x. / remote: Review all repository rules at https://github.com/o/r/rules?ref=refs%2Fheads%2Fwip%2Fx / "), "{words}");
        assert!(words.contains("- Cannot create ref due to creations being restricted.") && words.ends_with("error: failed to push some refs to 'https://github.com/o/r'"), "{words}");
        // No address after it: the error alone. Bounded, however long both are.
        assert_eq!(said("remote: error: GH013: no\nremote: \n1\n2\n3\n4"), "remote: error: GH013: no / 1 / 2 / 3 / 4");
        let long = "x".repeat(1_000);
        assert_eq!(said(&format!("remote: error: {long}\nremote: https://{long}\n{long}\n2\n3\n4")).chars().count(), 300 + 3 + 400);
    }

    #[test]
    fn a_checkouts_complaints_are_told_apart() {
        for kept in [
            "error: unable to create file sub/x: Permission denied",
            "error: cannot store 1c1b1f1e",
            "warning: unable to unlink 'sub/f': Permission denied",
            "warning: unable to unlink 'sub/f': Operation not permitted",
            "error: unable to write file sub/x",
            "error: unable to create symlink sub/l: Read-only file system",
            "warning: something else\nerror: unable to open 'x'",
            // In a folder of such a name.
            "warning: unable to unlink 'unable to access/f': Permission denied",
            "error: unable to create file unable to rmdir/f: Permission denied",
            "warning: unable to unlink 'warning: unable to access/f': Permission denied",
        ] {
            assert!(kept_from(kept), "{kept}");
        }
        for fine in ["", "\n", "warning: unable to rmdir 'b': Directory not empty", "warning: unable to rmdir 'b': Permission denied", "warning: unable to access '/home/a/.config/git/attributes': Permission denied", "warning: in the working copy of 'x', CRLF will be replaced by LF"] {
            assert!(!kept_from(fine), "{fine}");
        }
    }

    /// A linked worktree `tree` of a repository `main`, in a folder with a
    /// link `by-link` to it: its folders, and what a checkout is kept from.
    #[cfg(unix)]
    fn linked(what: &str) -> (Scratch, PathBuf, Linked) {
        let (tmp, repo) = repo(what);
        commit(&repo, "a", b"a", "a");
        let root = tmp.0.canonicalize().unwrap();
        sh(&repo, &["worktree", "add", "-q", "--detach", root.join("tree").to_str().unwrap()]);
        std::os::unix::fs::symlink(&root, root.join("by-link")).unwrap();
        assert!(Linked::at(&root.join("repo"), &root).unwrap().is_none(), "one that is not linked writes in its common folder");
        let linked = Linked::at(&root.join("tree"), &root.join("tree")).unwrap().unwrap();
        assert_eq!((linked.git_dir.path(), &*linked.common_dir), (&*root.join("repo/.git/worktrees/tree"), &*root.join("repo/.git")));
        (tmp, root, linked)
    }

    /// git 2.54's word on every checkout in a linked worktree: no lock on the
    /// `packed-refs` it shares. That, of that one file, is passed over.
    #[cfg(unix)]
    #[test]
    fn only_the_shared_packed_refs_lock_is_passed_over() {
        let (_tmp, root, linked) = linked("lock");
        let at = |path: &str| root.join(path).display().to_string();
        let refused = |path: &str, why: &str| format!("error: Unable to create '{}': {why}", at(path));
        const WHYS: [&str; 2] = ["Permission denied", "Operation not permitted"];
        let lock = refused("repo/.git/packed-refs.lock", WHYS[0]);
        for why in WHYS {
            // By its path as it is, and through a link (`/var`, on a Mac).
            for path in ["repo/.git/packed-refs.lock", "by-link/repo/.git/packed-refs.lock"] {
                let line = refused(path, why);
                assert!(kept_from(&line), "{line}");
                assert_eq!(linked.but_for_the_lock(&format!("{line}\n{line}\n")).as_deref(), Some(""), "{line}");
                assert_eq!(linked.but_for_the_lock(&line.replace("Unable", "unable")).as_deref(), Some(""));
            }
        }
        std::fs::create_dir_all(root.join("other/.git")).unwrap();
        for other in [
            refused("other/.git/packed-refs.lock", WHYS[1]),
            refused("repo/packed-refs.lock", WHYS[0]),
            refused("tree/packed-refs.lock", WHYS[0]),
            refused("repo/.git/worktrees/tree/packed-refs.lock", WHYS[0]),
            refused("repo/.git/gone/packed-refs.lock", WHYS[0]),
            refused("repo/.git/packed-refs", WHYS[0]),
            refused("repo/.git/packed-refs.lock.lock", WHYS[0]),
            refused("repo/.git/packed-refs.lock/", WHYS[0]),
            refused("repo/.git/packed-refs.lock/.", WHYS[0]),
            refused("repo/.git/index.lock", WHYS[1]),
            refused("repo/.git/refs/stash.lock", WHYS[1]),
            refused("repo/.git/packed-refs.lock", "Read-only file system"),
            "error: Unable to create 'packed-refs.lock': Permission denied".to_owned(),
            format!("error: unable to create file {}: Permission denied", at("repo/.git/packed-refs.lock")),
            format!("warning: unable to unlink '{}': Permission denied", at("repo/.git/packed-refs.lock")),
            format!("error: cannot lock ref 'refs/stash': {}", lock.trim_start_matches("error: ")),
            format!("{lock} and more"),
            format!(" {lock}"),
        ] {
            assert_eq!(linked.but_for_the_lock(&other), None, "{other}");
            // Beside the one that is passed over, it is all that is left.
            for both in [format!("{lock}\n{other}\n{lock}"), format!("{other}\n{lock}\n")] {
                assert_eq!(linked.but_for_the_lock(&both).as_deref(), Some(&*other));
            }
            assert!(kept_from(&other), "{other}");
        }
        assert_eq!(linked.but_for_the_lock(""), None);
    }

    /// P2-1 of #78186: a link to another worktree of the same repository, put in
    /// the worktree's place as it is looked for, leads to nothing outside the
    /// folder the checkout is kept to: what is under way there goes on.
    #[cfg(unix)]
    #[test]
    fn a_link_to_another_worktree_ends_nothing_under_way_there() {
        let (_tmp, root, _) = linked("sibling");
        let (own, tree, sibling) = (root.join("own"), root.join("own/tree"), root.join("tree"));
        std::fs::create_dir(&own).unwrap();
        sh(&root.join("repo"), &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()]);
        let git_dir = Linked::at(&tree, &own).unwrap().unwrap().git_dir.path().to_path_buf();
        assert_ne!(git_dir, root.join("repo/.git/worktrees/tree"), "each has its own");
        for name in UNDER_WAY {
            std::fs::write(root.join("repo/.git/worktrees/tree").join(name), "x\n").unwrap();
        }
        std::fs::rename(&tree, own.join("aside")).unwrap();
        std::os::unix::fs::symlink(&sibling, &tree).unwrap();
        let found = Linked::at(&tree, &own);
        if let Ok(Some(linked)) = &found {
            linked.end_under_way().unwrap();
        }
        for name in UNDER_WAY {
            assert!(root.join("repo/.git/worktrees/tree").join(name).exists(), "{name}");
        }
        assert!(found.err().unwrap().contains("is outside"));
        // Nor one the folder is only a part of.
        std::fs::create_dir(sibling.join("part")).unwrap();
        assert!(Linked::at(&sibling, &sibling.join("part")).is_err());
    }

    /// A link to a stale checkout, put in the worktree's place as it is looked
    /// for: where that one's `.git` leads is not told.
    #[cfg(unix)]
    #[test]
    fn a_link_to_a_stale_checkout_does_not_tell_where_it_led() {
        let (_tmp, root, _) = linked("stale");
        let (own, out) = (root.join("tree"), root.join("out"));
        std::fs::create_dir(&out).unwrap();
        std::fs::write(out.join(".git"), "gitdir: /hidden/worktrees/x\n").unwrap();
        std::fs::rename(&own, root.join("aside")).unwrap();
        std::os::unix::fs::symlink(&out, &own).unwrap();
        assert!(pill_git_confine::find_repo(&own).unwrap_err().contains("hidden"), "it is there to be told");
        let why = Linked::at(&own, &own).err().unwrap();
        assert!(why.contains("is outside") && !why.contains("hidden"), "{why}");
    }

    /// Of a pick, a revert or a merge under way, what git takes away by the lock
    /// is taken away, in the worktree's own Git folder as it was held open: not
    /// what it leaves, nor the repository's own.
    #[cfg(unix)]
    #[test]
    fn what_git_left_under_way_is_taken_out_of_the_worktree_alone() {
        let (_tmp, root, linked) = linked("under-way");
        let (common, own) = (root.join("repo/.git"), root.join("repo/.git/worktrees/tree"));
        let left = ["BISECT_HEAD", "MERGE_AUTOSTASH", "HEAD", "index"];
        for dir in [&common, &own] {
            for name in UNDER_WAY.iter().chain(&left[..2]) {
                std::fs::write(dir.join(name), "x\n").unwrap();
            }
        }
        // Moved aside, and the repository's in its place, by a link.
        let aside = root.join("aside");
        std::fs::rename(&own, &aside).unwrap();
        std::os::unix::fs::symlink(&common, &own).unwrap();
        linked.end_under_way().unwrap();
        for name in UNDER_WAY {
            assert!(!aside.join(name).exists() && common.join(name).exists(), "{name}");
        }
        for name in left {
            assert!(aside.join(name).exists(), "{name}");
        }
        linked.end_under_way().unwrap();
        // What cannot be taken away is said.
        std::fs::create_dir(aside.join("REVERT_HEAD")).unwrap();
        assert!(linked.end_under_way().unwrap_err().contains("REVERT_HEAD"));
    }

    /// What a pack was sent with is told by its count, in pack order: never a
    /// base put after it, however the listing is sorted; and never guessed.
    #[test]
    fn a_packs_own_commits_are_the_first_it_says_it_holds() {
        let (own, tree, base) = ("a".repeat(40), "b".repeat(40), "c".repeat(40));
        let listing = format!("{base} commit 181 134 232\n{own} commit 187 220 12 1 {base}\n{tree} tree 30 40 150\nnon delta: 2 objects\nchain length = 1: 1 object\n/x/bundle.pack: ok\n");
        let set = |of: &[&String]| of.iter().map(|sha| (*sha).clone()).collect::<BTreeSet<String>>();
        assert_eq!(listed_commits(&listing, 2).unwrap(), (set(&[&own, &base]), set(&[&own])));
        assert_eq!(listed_commits(&listing, 3).unwrap().1, set(&[&own, &base]), "one it was sent with is its own");
        assert!(listed_commits(&listing, 4).unwrap_err().contains("says it holds 4 objects, and git lists 3"));
        for broken in [format!("{tree} tree 30 40 x\n"), format!("{own} commit 187 220\n")] {
            assert!(listed_commits(&broken, 1).unwrap_err().contains("no offset"), "{broken}");
        }

        let scratch = Scratch(std::env::temp_dir().join(unique_name("pill-gh-count-")));
        std::fs::create_dir_all(&scratch.0).unwrap();
        let file = scratch.0.join("pack");
        let count = |bytes: &[u8]| {
            std::fs::write(&file, [b"ab", bytes].concat()).unwrap();
            pack_object_count(&file, 2)
        };
        assert_eq!(count(b"PACK\0\0\0\x02\0\0\x01\x02rest"), Ok(258));
        assert_eq!(count(b"PACK\0\0\0\x03\0\0\0\x01"), Ok(1));
        for bad in [&b"PACK\0\0\0\x04\0\0\0\x01"[..], b"PACK\x01\0\0\x02\0\0\0\x01", b"JUNK\0\0\0\x02\0\0\0\x01", b"PACK\0\0\0\x02\0\0\0", b""] {
            assert!(count(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn errors_never_say_a_key() {
        let said = redact("fatal: could not read https://bot:ghp_abcdef123456@github.com/o/r.git ghp_abcdef123456", &["ghp_abcdef123456"]);
        assert!(!said.contains("ghp_abcdef123456"), "{said}");
        assert!(said.contains("https://github.com/o/r.git"), "{said}");
    }

    #[test]
    fn only_plain_https_remotes_are_reached() {
        let remote = |url: &str, local: bool| Remote { url: url.into(), auth: None, allow_local: local };
        assert!(check_remote(&remote("https://github.com/o/r.git", false)).is_ok());
        for bad in ["http://github.com/o/r", "file:///etc", "/tmp/x", "ssh://git@github.com/o/r", "https://user:key@github.com/o/r", "-uhttps://x", "https://github.com/o r", "ext::sh -c id"] {
            assert!(check_remote(&remote(bad, false)).is_err(), "{bad}");
        }
        assert!(check_remote(&remote("file:///tmp/origin.git", true)).is_ok());
    }

    #[test]
    fn network_remotes_are_told_from_local_origins() {
        for remote in ["https://github.com/org/repo.git", "HTTPS://github.com/org/repo", "http://example.com/r", "ssh://git@github.com/org/repo", "git://example.com/r.git", "git+ssh://git@example.com/r", "ssh+git://example.com/r", "git@github.com:org/repo.git", "host:org/repo", " https://github.com/org/repo.git "] {
            assert!(!is_local_origin_url(remote), "{remote} is a network remote");
        }
        for local in ["/workspace/repo", "../repo", "./repo", "repo", "~/repo", "file:///workspace/repo", "FILE://localhost/workspace/repo", "C:\\repo", "C:/repo", "", "   ", "https:///nohost", "https://", "ssh:///x", "./a:b", "host://x", "x:", "x://y"] {
            assert!(is_local_origin_url(local), "{local:?} is local");
        }
    }

    #[test]
    fn a_local_origin_names_its_folder() {
        let root = Path::new("/own/wt");
        assert_eq!(local_origin_path("/own/repo", root), Some(PathBuf::from("/own/repo")));
        assert_eq!(local_origin_path(" ../repo ", root), Some(PathBuf::from("/own/wt/../repo")));
        assert_eq!(local_origin_path("repo", root), Some(PathBuf::from("/own/wt/repo")));
        assert_eq!(local_origin_path("file:///own/repo", root), Some(PathBuf::from("/own/repo")));
        assert_eq!(local_origin_path("file://LocalHost/own/repo", root), Some(PathBuf::from("/own/repo")));
        assert_eq!(local_origin_path("file:///own/my%20repo", root), Some(PathBuf::from("/own/my repo")));
        assert_eq!(local_origin_path("file:///own/100%", root), Some(PathBuf::from("/own/100%")));
        assert_eq!(local_origin_path("file:///own/%00evil", root), None);
        assert_eq!(local_origin_path("file://otherhost/own/repo", root), None);
        assert_eq!(local_origin_path("file://localhost", root), None);
        assert_eq!(local_origin_path("https://github.com/org/repo.git", root), None);
        assert_eq!(local_origin_path("git@github.com:org/repo.git", root), None);
        assert_eq!(local_origin_path("https:///nohost", root), None);
        assert_eq!(local_origin_path("", root), None);
        assert_eq!(local_origin_path("/own/re\u{7}po", root), None);
    }

    /// Runs git as a person would in `dir`, its output trimmed.
    fn sh(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(["-c", "user.name=Pill Test", "-c", "user.email=test@pill.invalid", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main", "-c", "gc.auto=0", "-c", "maintenance.auto=false"])
            .args(args)
            .current_dir(dir)
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?} in {}: {}", dir.display(), String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// Whether git, run as [`sh`] runs it, ends well.
    fn sh_ok(dir: &Path, args: &[&str]) -> bool {
        Command::new("git").args(args).current_dir(dir).env("GIT_TERMINAL_PROMPT", "0").output().unwrap().status.success()
    }

    /// A fresh repository in a folder removed when the test ends.
    fn repo(what: &str) -> (Scratch, PathBuf) {
        let dir = std::env::temp_dir().join(unique_name(&format!("pill-gho-{what}-")));
        private_dir(&dir).unwrap();
        let repo = dir.join("repo");
        sh(&dir, &["init", "-q", "-b", "main", repo.to_str().unwrap()]);
        (Scratch(dir), repo)
    }

    fn commit(repo: &Path, name: &str, body: &[u8], message: &str) -> String {
        std::fs::write(repo.join(name), body).unwrap();
        sh(repo, &["add", "--", name]);
        sh(repo, &["commit", "-q", "-m", message]);
        sh(repo, &["rev-parse", "HEAD"])
    }

    /// Pseudo-random bytes, never compressed smaller: the same for a seed.
    fn noise(len: usize, seed: u64) -> Vec<u8> {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect()
    }

    /// A shallow receiver at `tip`, cut there, as it says of itself.
    fn shallow_at(tip: &str) -> BaseCheck {
        BaseCheck { head_commit: Some(tip.to_owned()), is_shallow: true, shallow_roots: vec![tip.to_owned()], ..BaseCheck::default() }
    }

    /// A deepening that runs out of packs, or of its wait (counted from
    /// before the boundary's parents are judged), is refused as such, and
    /// leaves no pack; with both left, the same history is one bridge.
    #[test]
    fn a_deepening_out_of_packs_or_time_is_refused_and_leaves_no_pack() {
        let (dir, repo) = repo("deepen-tries");
        for n in 0..4u8 {
            commit(&repo, "lib.txt", format!("line {n}\n").as_bytes(), &format!("C{n}"));
        }
        let tip = sh(&repo, &["rev-parse", "HEAD"]);
        let receiver = shallow_at(&tip);
        let git = Git::default();
        let long = Duration::from_secs(600);
        let spent = Tries { left: 0, until: Instant::now() + long, out: false };
        for tries in [Tries::new(Duration::ZERO), spent] {
            // A stale pack where this one goes: taken out all the same.
            let out = dir.0.join(unique_name("bridge-"));
            std::fs::write(&out, b"stale").unwrap();
            let why = git.deepen_unshallow(&repo, &[], std::slice::from_ref(&tip), &receiver, None, BridgeLimits::single(100, 1 << 30), &out, Path::new(""), tries).unwrap_err();
            assert!(why.contains(&format!("would take more than the hub spends on one fetch (at most {DEEPEN_PACK_TRIES_MOST} packs in {} s, judging its history included)", git.wait.as_secs())) && why.contains("fetch-depth: 0"), "{why}");
            assert!(!out.exists(), "no pack is left behind");
        }
        let out = dir.0.join(unique_name("bridge-"));
        let plan = git.deepen_unshallow(&repo, &[], std::slice::from_ref(&tip), &receiver, None, BridgeLimits::single(100, 1 << 30), &out, Path::new(""), Tries::new(long)).unwrap();
        assert_eq!((plan.new_shallow_roots, plan.drop_shallow_roots, plan.commits), (Vec::new(), vec![tip], 3));
        assert!(out.exists());
    }

    /// What is not there is none; what git cannot tell of is an error, never
    /// none, so a commit held is never taken for one that is not and fetched
    /// with origin not asked for it first.
    #[test]
    fn an_object_git_cannot_read_is_an_error_and_never_missing() {
        let (dir, repo) = repo("object-kind");
        let c1 = commit(&repo, "a.txt", b"a\n", "C1");
        sh(&repo, &["tag", "-a", "-m", "one", "v1"]);
        let git = Git::default();
        let kind = |name: &str| git.object_kind(&repo, name);
        for (rev, is) in [("HEAD", "commit"), ("refs/tags/v1", "tag"), ("HEAD^{tree}", "tree"), ("HEAD:a.txt", "blob")] {
            for name in [rev.to_owned(), sh(&repo, &["rev-parse", rev])] {
                assert_eq!(kind(&name).unwrap().as_deref(), Some(is), "{name}");
            }
        }
        for name in ["1".repeat(40).as_str(), "refs/pill/fetch/none"] {
            assert_eq!(kind(name), Ok(None), "{name}");
        }

        // Its file garbled: git says it is missing, after why.
        let object = repo.join(".git/objects").join(&c1[..2]).join(&c1[2..]);
        std::fs::remove_file(&object).unwrap();
        std::fs::write(&object, "garbled").unwrap();
        let why = kind(&c1).unwrap_err();
        assert!(why.starts_with("git cat-file failed: ") && why.contains(&c1), "{why}");
        // The fetch ends there: origin, which is nowhere, is never asked.
        let nowhere = Remote { url: format!("file://{}", dir.0.join("nowhere.git").display()), auth: None, allow_local: true };
        assert_eq!(git.fetch_origin_commit(&repo.join(".git"), &nowhere, &c1).unwrap_err(), why);

        // Git itself failing.
        std::fs::write(repo.join(".git/config"), "[broken").unwrap();
        for name in [c1.as_str(), &"1".repeat(40)] {
            let why = kind(name).unwrap_err();
            assert!(why.starts_with("git cat-file failed: ") && why.contains("config"), "{why}");
        }
    }

    /// An object kept on disk as a delta is sized as its delta only when
    /// its base is in the pack by then (named by the same or an earlier
    /// commit); on a base the receiver holds (left out of the pack), or
    /// one only a later commit names, at no less than half its whole size.
    #[test]
    fn a_delta_on_a_base_the_pack_will_not_hold_by_then_is_sized_as_stored_afresh() {
        let (_dir, repo) = repo("delta-sizing");
        let body = noise(64 << 10, 3);
        let c1 = commit(&repo, "data.bin", &body, "C1");
        let mut changed = body.clone();
        changed.extend_from_slice(b"one more line\n");
        let c2 = commit(&repo, "data.bin", &changed, "C2");
        sh(&repo, &["repack", "-adfq", "--window=10", "--depth=10"]);
        let git = Git::default();
        let blob = |c: &str| sh(&repo, &["rev-parse", &format!("{c}:data.bin")]);
        let deltabase = |oid: &str| {
            let ran = git.run(Some(&repo), &os(&["cat-file", "--batch-check=%(deltabase)"]), Input::Bytes(format!("{oid}\n").into_bytes()), Output::Capture, &[], false).unwrap();
            assert!(ran.ok);
            ran.line()
        };
        // Which of the two git keeps as a delta on the other.
        let (delta, base) = if deltabase(&blob(&c2)) == blob(&c1) { (c2, c1) } else { (c1, c2) };
        assert_eq!(deltabase(&blob(&delta)), blob(&base), "one is kept as a delta on the other");
        let half = (body.len() / 2) as u64;
        let sized = |window: &[&String], owned: &HashSet<String>| -> Vec<u64> {
            let window: Vec<(String, Vec<String>)> = window.iter().map(|c| ((*c).clone(), Vec::new())).collect();
            git.window_objects(&repo, &window, owned).unwrap().expect("this git sizes by commit").1
        };
        let both = sized(&[&base, &delta], &HashSet::new());
        assert!(both[1] - both[0] < half / 2, "its base in the pack before it: its delta carries ({both:?})");
        let owned = git.objects_of(&repo, std::slice::from_ref(&base)).unwrap();
        let alone = sized(&[&delta], &owned);
        assert!(alone[0] >= half, "its base held by the receiver: stored afresh ({alone:?})");
        let later = sized(&[&delta, &base], &HashSet::new());
        assert!(later[0] >= half, "its base named only by a later commit: stored afresh ({later:?})");
    }

    /// A git that writes down every command it is asked to run, then runs
    /// it; and those commands, one each.
    #[cfg(unix)]
    fn logging_git(dir: &Path) -> (Git, impl Fn() -> Vec<String>) {
        use std::os::unix::fs::PermissionsExt;
        let (bin, log) = (dir.join("counting-git"), dir.join("git.log"));
        std::fs::write(&bin, format!("#!/bin/sh\necho \"$*\" >> '{}'\nexec git \"$@\"\n", log.display())).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Another test that forked while it was open for writing holds it
        // busy until its child execs.
        while Command::new(&bin).arg("--version").output().is_err_and(|e| e.raw_os_error() == Some(26)) {
            std::thread::sleep(Duration::from_millis(10));
        }
        (Git::new(&bin), move || std::fs::read_to_string(&log).unwrap_or_default().lines().map(str::to_owned).collect())
    }

    /// [`logging_git`], and how many of its commands walked history cut at a
    /// receiver's boundary.
    #[cfg(unix)]
    fn counting_git(dir: &Path) -> (Git, impl Fn() -> usize) {
        let (git, ran) = logging_git(dir);
        (git, move || ran().iter().filter(|line| line.contains("--shallow-file ") && line.contains(" rev-list ")).count())
    }

    /// Boundary commits on both sides of a base, and a prerequisite beside
    /// them: whether one commit is an ancestor of another is asked of git
    /// once for the whole bridge, and the plan is the one it always was.
    #[cfg(unix)]
    #[test]
    fn one_bridge_asks_git_of_each_pair_of_commits_once() {
        let (dir, repo) = repo("ancestry");
        let c: Vec<String> = (0..10).map(|i| commit(&repo, "a.txt", format!("{i}\n").as_bytes(), &format!("C{i}"))).collect();
        sh(&repo, &["checkout", "-q", "-b", "side", &c[4]]);
        let side = commit(&repo, "s.txt", b"s\n", "S");
        sh(&repo, &["checkout", "-q", "main"]);
        let (git, ran) = logging_git(&dir.0);
        let receiver = BaseCheck { head_commit: Some(c[9].clone()), is_shallow: true, shallow_roots: [1, 2, 7, 8, 9].map(|i| c[i].clone()).to_vec(), ..BaseCheck::default() };
        let plan = git.build_bridge_for(&repo, &[c[5].clone(), side], Some(&c[5]), &receiver, 4, 1 << 20, &dir.0.join("bridge.pack")).unwrap();
        // C5, C6 and C7 (HEAD's way, to C9, is five), and S alone.
        assert_eq!((plan.commits, plan.ancestor, plan.unjoined, plan.unjoined_head), (4, true, None, Some(UnjoinedBridge::Drifted)), "{plan:?}");
        let mut asked: Vec<String> = ran().iter().filter_map(|line| line.split_once("merge-base --is-ancestor ")).map(|(_, pair)| pair.to_owned()).collect();
        let all = asked.len();
        asked.sort();
        asked.dedup();
        assert!(all > 5 && asked.len() == all, "{} of {all} asked were asked before", all - asked.len());
    }

    /// Two boundary commits under HEAD, a merge of both, and only the way to
    /// one fits: the base is joined to HEAD through that one, and nothing is
    /// said of the other.
    #[test]
    fn a_base_joined_to_head_through_one_of_its_sides_is_not_said_off_it() {
        let (dir, repo) = repo("one-side");
        commit(&repo, "a.txt", b"0\n", "C0");
        let base = commit(&repo, "a.txt", b"1\n", "C1");
        sh(&repo, &["checkout", "-q", "-b", "side"]);
        let side: Vec<String> = (0..6).map(|i| commit(&repo, "s.txt", format!("{i}\n").as_bytes(), "S")).collect();
        let side = side[5].clone();
        sh(&repo, &["checkout", "-q", "main"]);
        commit(&repo, "a.txt", b"2\n", "C2");
        let near = commit(&repo, "a.txt", b"3\n", "C3");
        sh(&repo, &["merge", "-q", "--no-ff", "-m", "M", "side"]);
        let head = sh(&repo, &["rev-parse", "HEAD"]);
        let plan = |head: &str| {
            let receiver = BaseCheck { head_commit: Some(head.to_owned()), is_shallow: true, shallow_roots: vec![side.clone(), near.clone()], ..BaseCheck::default() };
            let plan = Git::default().build_bridge_for(&repo, std::slice::from_ref(&base), Some(&base), &receiver, 4, 1 << 20, &dir.0.join("bridge.pack")).unwrap();
            assert_eq!((plan.commits, &plan.drop_shallow_roots, plan.unjoined), (3, &vec![near.clone()], None), "{plan:?}");
            plan.unjoined_head
        };
        assert_eq!(plan(&head), None);
        // HEAD on the far side alone.
        assert_eq!(plan(&side), Some(UnjoinedBridge::Drifted));
    }

    /// The boundary's parents judged in one walk read as each is judged
    /// alone, and none is left to a walk of its own.
    #[cfg(unix)]
    #[test]
    fn commits_judged_together_are_held_as_each_judged_alone() {
        let (dir, repo) = repo("judge");
        commit(&repo, "a.txt", b"a0\n", "A0");
        let a1 = commit(&repo, "a.txt", b"a1\n", "A1");
        commit(&repo, "a.txt", b"a2\n", "A2");
        sh(&repo, &["checkout", "-q", "-b", "side", &a1]);
        commit(&repo, "s.txt", b"s1\n", "S1");
        let s2 = commit(&repo, "s.txt", b"s2\n", "S2");
        sh(&repo, &["checkout", "-q", "main"]);
        sh(&repo, &["merge", "-q", "--no-ff", "-m", "M", "side"]);
        let head = commit(&repo, "b.txt", b"b\n", "B");
        sh(&repo, &["checkout", "-q", "--orphan", "lone"]);
        let lone = commit(&repo, "l.txt", b"l\n", "L");
        sh(&repo, &["checkout", "-q", "-f", "main"]);
        // Cut at S2 alone: all of main is held, S1 under the cut is not.
        let receiver = BaseCheck { head_commit: Some(head), is_shallow: true, shallow_roots: vec![s2.clone()], ..BaseCheck::default() };
        let roots = vec![s2.clone()];
        let out = dir.0.join("bridge.pack");
        let (git, walks) = counting_git(&dir.0);
        let mut all: Vec<String> = sh(&repo, &["rev-list", "main"]).lines().map(str::to_owned).collect();
        all.push(lone);
        let alone = ReceiverView::new(&git, &repo, &receiver, &roots, &roots, None, &out).unwrap();
        let exact: Vec<bool> = all.iter().map(|c| alone.is_held(c)).collect();
        assert_eq!(exact.iter().filter(|held| !**held).count(), 2, "S1 under the cut and the orphan alone are lacked: {exact:?}");
        assert_eq!(walks(), all.len() - 1, "one each, but for the boundary");
        let before = walks();
        let view = ReceiverView::new(&git, &repo, &receiver, &roots, &roots, None, &out).unwrap();
        view.judge(&all);
        let judged: Vec<bool> = all.iter().map(|c| view.is_held(c)).collect();
        assert_eq!(judged, exact);
        view.judge(&all);
        assert_eq!(walks() - before, 1, "one for them all, and none again");
    }

    /// The parents below the boundary are looked for only while the budget
    /// has room for one: with none, in this target's own commits, beside
    /// what is carried already, or for the targets after it, nothing is
    /// walked and the commits come as they were.
    #[cfg(unix)]
    #[test]
    fn parents_below_the_boundary_are_judged_only_with_room_for_one() {
        let (dir, repo) = repo("joined-below");
        commit(&repo, "a.txt", b"a0\n", "A0");
        let below = commit(&repo, "a.txt", b"a1\n", "A1");
        let root = commit(&repo, "a.txt", b"a2\n", "A2");
        let head = commit(&repo, "a.txt", b"a3\n", "A3");
        let merge = sh(&repo, &["commit-tree", "-p", &head, "-p", &below, "-m", "M", "HEAD^{tree}"]);
        let receiver = BaseCheck { head_commit: Some(head.clone()), is_shallow: true, shallow_roots: vec![root.clone()], ..BaseCheck::default() };
        let roots = vec![root];
        let (git, walks) = counting_git(&dir.0);
        let set: Commits = vec![(merge.clone(), vec![head, below.clone()])];
        let (carried, later) = ("c".repeat(40), "d".repeat(40));
        let one = BTreeMap::from([(carried, Vec::new())]);
        let none = BTreeMap::new();
        for (merged, after, most, walked) in [
            (&none, vec![], 0, false),
            (&none, vec![], 1, false),
            (&none, vec![], 2, true),
            (&one, vec![], 2, false),
            (&one, vec![], 3, true),
            (&none, vec![&later], 2, false),
            (&none, vec![&later], 3, true),
            (&one, vec![&later], 3, false),
            (&one, vec![&later], 4, true),
        ] {
            let view = ReceiverView::new(&git, &repo, &receiver, &roots, &roots, None, &dir.0.join("bridge.pack")).unwrap();
            let before = walks();
            let got: Vec<String> = git.joined_below(&repo, set.clone(), merged, &view, &after, most).unwrap().into_iter().map(|(c, _)| c).collect();
            let case = format!("{} carried, {} after, at most {most}", merged.len(), after.len());
            assert_eq!(walks() - before, usize::from(walked), "{case}");
            assert_eq!(got, if walked { vec![merge.clone(), below.clone()] } else { vec![merge.clone()] }, "{case}");
        }
    }

    /// A bridge's new root is left out only when a ref or HEAD (a detached
    /// one too) reaches every one of its parents: a merge with one parent
    /// off every ref, a root commit, and any root when git cannot run, are
    /// kept.
    #[test]
    fn a_bridge_root_is_left_out_only_over_parents_a_ref_or_head_reaches() {
        let (_dir, repo) = repo("roots-held");
        let a = commit(&repo, "a.txt", b"a\n", "A");
        let b = commit(&repo, "a.txt", b"b\n", "B");
        sh(&repo, &["checkout", "-q", "-b", "side", &a]);
        let c = commit(&repo, "c.txt", b"c\n", "C");
        sh(&repo, &["checkout", "-q", "-b", "merged", &b]);
        sh(&repo, &["merge", "-q", "--no-ff", "-m", "M", "side"]);
        let m = sh(&repo, &["rev-parse", "HEAD"]);
        sh(&repo, &["checkout", "-q", "main"]);
        sh(&repo, &["branch", "-q", "-D", "merged"]);
        let git = Git::default();
        // Both of M's parents on a branch: left out. A, with none: kept.
        assert_eq!(git.roots_not_held_below(&repo, &[m.clone(), a.clone()]), vec![a]);
        // C on no ref: M kept, though B is on one.
        sh(&repo, &["branch", "-q", "-D", "side"]);
        assert_eq!(git.roots_not_held_below(&repo, std::slice::from_ref(&m)), vec![m.clone()]);
        // C reached by a detached HEAD alone: left out again.
        sh(&repo, &["checkout", "-q", "--detach", &c]);
        assert!(git.roots_not_held_below(&repo, std::slice::from_ref(&m)).is_empty());
        // A git that cannot run judges nothing: every root kept.
        assert_eq!(Git::new("/nonexistent/git").roots_not_held_below(&repo, std::slice::from_ref(&m)), vec![m]);
    }

    /// Origin's default branch, once read, is kept in the cache though the
    /// call that read it is given up just then, and no lock is left.
    #[test]
    fn the_default_branch_read_is_kept_whole_though_its_call_is_cancelled() {
        let dir = std::env::temp_dir().join(unique_name("pill-gho-default-"));
        private_dir(&dir).unwrap();
        let _scratch = Scratch(dir.clone());
        let cache = dir.join("cache.git");
        let git = Git::default();
        let given_up = git.clone().with_cancel(Arc::new(AtomicBool::new(true)));
        given_up.ensure_cache(&cache).unwrap();
        assert_eq!(given_up.hub_git(&cache, &["rev-parse", "--git-dir"]).err().as_deref(), Some("git rev-parse was cancelled"));
        given_up.remember_default_branch(&cache, Some("trunk"));
        assert_eq!(git.cached_default_branch(&cache).as_deref(), Some("trunk"));
        assert!(!cache.join("refs/remotes/origin/HEAD.lock").exists());
    }

    /// A cache with one pack more than git leaves be, so a clean-up is due.
    #[cfg(unix)]
    fn cache_due(what: &str) -> (Scratch, PathBuf) {
        let dir = std::env::temp_dir().join(unique_name(&format!("pill-gho-{what}-")));
        private_dir(&dir).unwrap();
        let cache = dir.join("cache.git");
        Git::default().ensure_cache(&cache).unwrap();
        let tree = sh(&cache, &["hash-object", "-t", "tree", "-w", "/dev/null"]);
        for name in ["one", "two"] {
            let commit = sh(&cache, &["commit-tree", "-m", name, &tree]);
            sh(&cache, &["update-ref", &format!("refs/heads/{name}"), &commit]);
            sh(&cache, &["repack", "-q"]);
        }
        sh(&cache, &["config", "gc.autoPackLimit", "1"]);
        assert_eq!(packs(&cache), 2);
        (Scratch(dir), cache)
    }

    #[cfg(unix)]
    fn files_under(dir: &Path) -> Vec<PathBuf> {
        let entries = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path());
        entries.flat_map(|at| if at.is_dir() { files_under(&at) } else { vec![at] }).collect()
    }

    #[cfg(unix)]
    fn packs(cache: &Path) -> usize {
        files_under(&cache.join("objects/pack")).iter().filter(|at| at.extension().is_some_and(|ext| ext == "pack")).count()
    }

    /// Has git's clean-up of `cache` stop partway, its new pack written and
    /// not yet in place, until it is ended: the file there once it has.
    /// (Git asks this hook of an old object no ref has, from 2.42 on.)
    #[cfg(unix)]
    fn stall_clean_up(scratch: &Path, cache: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let old = sh(cache, &["hash-object", "-w", "--stdin"]);
        let old = std::fs::File::open(cache.join("objects").join(&old[..2]).join(&old[2..])).unwrap();
        old.set_modified(std::time::SystemTime::now() - Duration::from_secs(60 * 24 * 60 * 60)).unwrap();
        let (hook, stalled) = (scratch.join("stall"), scratch.join("stalled"));
        std::fs::write(&hook, format!("#!/bin/sh\n: > '{}'\nsleep 60\n", stalled.display())).unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o700)).unwrap();
        sh(cache, &["config", "gc.recentObjectsHook", hook.to_str().unwrap()]);
        stalled
    }

    /// Nothing of a clean-up ended partway is there: no lock, no `gc.pid`,
    /// no pack half written or half put in place.
    #[cfg(unix)]
    fn nothing_half_done(cache: &Path) {
        let left: Vec<PathBuf> = files_under(cache)
            .into_iter()
            .filter(|at| {
                let name = at.file_name().unwrap().to_string_lossy().into_owned();
                name == "gc.pid" || name.ends_with(".lock") || name.starts_with(".tmp-")
            })
            .collect();
        assert!(left.is_empty(), "{left:?}");
        assert_eq!(half_written_packs(cache), BTreeSet::new());
        sh(cache, &["fsck", "--strict"]);
    }

    /// A clean-up out of time is ended with nothing half done, and not begun
    /// again by each call after it, but a day on.
    #[cfg(unix)]
    #[test]
    fn a_clean_up_out_of_time_leaves_the_cache_whole_and_is_not_begun_again_at_once() {
        let (scratch, cache) = cache_due("gc-late");
        let stalled = stall_clean_up(&scratch.0, &cache);
        let git = Git::default();
        let began = Instant::now();
        git.clone().with_wait(Duration::from_secs(5)).clean_up(&cache);
        assert!(began.elapsed() < Duration::from_secs(30), "never waited for past its time: {:?}", began.elapsed());
        assert!(stalled.exists(), "it was under way");
        nothing_half_done(&cache);
        assert_eq!(packs(&cache), 2);

        // Free to work now, and still not begun; nor by one logged long ago.
        sh(&cache, &["config", "--unset", "gc.recentObjectsHook"]);
        let log = cache.join(UPKEEP_LOG);
        assert!(std::fs::read_to_string(&log).unwrap().contains(TOOK_LONGER));
        git.clean_up(&cache);
        assert_eq!(packs(&cache), 2, "not begun again at once");
        let a_day_ago = std::time::SystemTime::now() - CLEAN_UP_AGAIN - Duration::from_secs(1);
        std::fs::File::options().write(true).open(&log).unwrap().set_modified(a_day_ago).unwrap();
        git.clean_up(&cache);
        assert_eq!(packs(&cache), 1, "a day on it is");
        assert!(!log.exists(), "done, and nothing holds the next back");
        nothing_half_done(&cache);
    }

    /// One whose caller gives it up is ended at once with nothing half done,
    /// and the next does its work; given up before, it is never begun.
    #[cfg(unix)]
    #[test]
    fn a_clean_up_given_up_leaves_the_cache_whole_for_the_next() {
        let (scratch, cache) = cache_due("gc-given-up");
        let stalled = stall_clean_up(&scratch.0, &cache);
        let cancel = Arc::new(AtomicBool::new(true));
        let git = Git::default().with_cancel(cancel.clone());
        git.clean_up(&cache);
        assert!(!stalled.exists() && packs(&cache) == 2, "never begun");

        cancel.store(false, Ordering::Release);
        std::thread::scope(|scope| {
            let cleaning = scope.spawn(|| git.clean_up(&cache));
            let until = Instant::now() + Duration::from_secs(60);
            while !stalled.exists() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(stalled.exists() && cache.join("gc.pid").exists(), "it is under way");
            assert!(files_under(&cache.join("objects/pack")).iter().any(|at| at.file_name().unwrap().to_string_lossy().starts_with(".tmp-")), "with a pack half put in place");
            cancel.store(true, Ordering::Release);
            let given_up = Instant::now();
            cleaning.join().unwrap();
            assert!(given_up.elapsed() < Duration::from_secs(30), "{:?}", given_up.elapsed());
        });
        nothing_half_done(&cache);
        assert!(!cache.join(UPKEEP_LOG).exists(), "it did not fail");
        sh(&cache, &["config", "--unset", "gc.recentObjectsHook"]);
        Git::default().clean_up(&cache);
        assert_eq!(packs(&cache), 1);
    }

    /// The machine's git, which does `first` (a shell's words) as it is asked
    /// for `step`, and then that.
    #[cfg(unix)]
    fn git_that(dir: &Path, step: &str, first: &str) -> Git {
        let bin = dir.join(format!("git-{step}"));
        // Written by a process of its own, so no other test's child holds it.
        let body = format!("#!/bin/sh\ncase \" $* \" in *\" {step} \"*) {first} ;; esac\nexec git \"$@\"\n");
        assert!(Command::new("/bin/sh").args(["-c", "printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(&bin).arg(body).status().unwrap().success());
        Git::new(&bin)
    }

    /// An empty repository in a folder of its own, and that folder.
    #[cfg(unix)]
    fn a_repository(what: &str) -> (Scratch, PathBuf) {
        let scratch = Scratch(std::env::temp_dir().join(unique_name(&format!("pill-gh-{what}-"))));
        let repo = scratch.0.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        sh(&repo, &["init", "-q"]);
        (scratch, repo)
    }

    /// A git given a time for all it runs has that one time for every command
    /// together, however long each alone may take; none is begun after, by it
    /// or one made from it, but a last look at what was done.
    #[cfg(unix)]
    #[test]
    fn a_time_for_all_of_it_is_shared_by_every_command() {
        let (scratch, repo) = a_repository("shared-time");
        let asked = scratch.0.join("asked");
        let git = git_that(&scratch.0, "status", &format!("echo >> '{}'; sleep 1", asked.display()));
        let times = || std::fs::read_to_string(&asked).map_or(0, |text| text.lines().count());
        assert!(!git.out_of_time() && git.deadline().is_none(), "none is given unless asked for");

        let began = Instant::now();
        let git = git.with_wait(Duration::from_secs(600)).with_deadline(began + Duration::from_millis(3500));
        let mut ended_well = 0;
        let why = loop {
            match git.git_ok(&repo, &["status"]) {
                Ok(_) => ended_well += 1,
                Err(why) => break why,
            }
            assert!(ended_well < 4, "a second each, in three and a half");
        };
        assert!(began.elapsed() < Duration::from_secs(60), "{:?}", began.elapsed());
        assert!(why.contains("for all of it together"), "{why}");
        assert!(git.out_of_time());

        let before = times();
        for late in [git.clone(), git.clone().with_wait(Duration::from_secs(600)), git.clone().reading_within(&repo)] {
            let why = late.git(&repo, &["status"]).map(drop).unwrap_err();
            assert!(why.starts_with("git status was not begun") && !timed_out(&why), "{why}");
        }
        assert_eq!(times(), before, "nothing more was run");
        assert!(git.last_look().git_ok(&repo, &["rev-parse", "--git-dir"]).is_ok());
        assert!(git.last_look().wait <= LAST_LOOK);
    }

    /// A last look has the time that is left, its usual wait where no time was
    /// set for it all, and never less than [`LAST_LOOK`]: a repository slow to
    /// answer is not taken for one without the ref that landed in it.
    #[cfg(unix)]
    #[test]
    fn a_last_look_has_the_time_that_is_left() {
        let (scratch, repo) = a_repository("last-look");
        sh(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
        let wait = Duration::from_secs(600);
        let git = Git::default().with_wait(wait);
        assert_eq!(git.last_look().wait, wait, "no time was set");
        let within = |left: u64| git.clone().with_deadline(Instant::now() + Duration::from_secs(left)).last_look();
        for (left, least, most) in [(0, LAST_LOOK, LAST_LOOK), (2, LAST_LOOK, LAST_LOOK), (100, Duration::from_secs(60), Duration::from_secs(100)), (3600, wait, wait)] {
            let look = within(left);
            assert!(look.wait >= least && look.wait <= most, "{left}: {:?}", look.wait);
            assert!(look.deadline.is_none() && !look.ends_gently, "{left}: ended at once, past the time too");
        }
        assert_eq!(git.clone().with_wait(Duration::from_secs(1)).with_deadline(Instant::now()).last_look().wait, Duration::from_secs(1), "a shorter wait stands");

        let slow = git_that(&scratch.0, "rev-parse", "sleep 6").with_wait(wait).with_deadline(Instant::now() + wait);
        assert_eq!(slow.last_look().resolve_told(&repo, "HEAD"), Ok(Some(sh(&repo, &["rev-parse", "HEAD"]))), "slower than the least it may have");
    }

    /// What a ref names is told apart from what git did not say.
    #[cfg(unix)]
    #[test]
    fn a_ref_git_did_not_tell_of_is_not_one_that_is_not_there() {
        let (scratch, repo) = a_repository("untold");
        sh(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
        assert_eq!(Git::default().resolve_told(&repo, "refs/heads/none"), Ok(None));
        for (what, first) in [("fails", "exit 128"), ("killed", "kill -9 $$"), ("slow", "sleep 60")] {
            let dir = scratch.0.join(what);
            std::fs::create_dir(&dir).unwrap();
            let git = git_that(&dir, "rev-parse", first).with_wait(Duration::from_secs(2));
            assert!(git.resolve_told(&repo, "HEAD").is_err(), "{what}");
            assert_eq!(git.resolve(&repo, "HEAD"), None, "{what}");
        }
    }

    /// What was not looked for in time is not said to be missing: no branch, no
    /// commit, no base, no `origin`.
    #[cfg(unix)]
    #[test]
    fn what_was_not_looked_for_in_time_is_not_said_to_be_missing() {
        let (scratch, repo) = a_repository("not-in-time");
        sh(&repo, &["commit", "-q", "--allow-empty", "-m", "base"]);
        let base = sh(&repo, &["rev-parse", "HEAD"]);
        sh(&repo, &["checkout", "-q", "-b", "feat"]);
        sh(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
        let head = sh(&repo, &["rev-parse", "HEAD"]);
        let out = scratch.0.join("bundle");
        let stalled = |step: &str| git_that(&scratch.0, step, "sleep 60").with_wait(Duration::from_secs(600)).with_deadline(Instant::now() + Duration::from_secs(3));
        let export = |step: &str, commit: Option<&str>, base: Option<&str>| stalled(step).export(&ExportRequest { folder: &repo, branch: Some("feat"), commit, base, max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &out }).map(drop);
        for (what, done) in [
            ("a branch", export("--verify", None, None)),
            ("a commit", export("cat-file", Some(&head), None)),
            ("a named base", export("main^{commit}", None, Some("main"))),
            ("a base", export("merge-base", None, None)),
            ("a repository", stalled("remote.origin.url").check_prerequisites(&repo, ZERO_OID, &[]).map(drop)),
            ("a prerequisite", stalled("rev-list").check_prerequisites(&repo, &base, &[]).map(drop)),
            ("a checkpoint's base", stalled("merge-base").list_checkpoint_candidates(&repo, &repo).map(drop)),
            ("a checkpoint's origin", stalled("remote.origin.url").list_checkpoint_candidates(&repo, &repo).map(drop)),
        ] {
            let why = done.unwrap_err();
            assert!(why.contains("for all of it together"), "{what}: {why}");
        }
        assert!(!out.exists());
        assert!(Git::default().check_prerequisites(&repo, &base, &[]).unwrap().has_base);
    }

    /// The roots put in for a fetch that then failed are taken out again only
    /// when git says that the handoff did not land: one that did stands on them.
    #[cfg(unix)]
    #[test]
    fn roots_a_handoff_may_stand_on_are_not_taken_out_unless_git_says_it_is_not_there() {
        let (dir, origin) = repo("roots-stay");
        let [_, c, t] = ["P", "C", "T"].map(|n| commit(&origin, "f.txt", format!("{n}\n").as_bytes(), n));
        let publisher = dir.0.join("publisher");
        sh(&dir.0, &["clone", "-q", "--depth=2", &format!("file://{}", origin.display()), publisher.to_str().unwrap()]);
        let bundle = dir.0.join("t.bundle");
        sh(&publisher, &["bundle", "create", bundle.to_str().unwrap(), "main"]);
        let target = "refs/pill/handoffs/t";
        // Whether the fetch lands before it fails, what the look at its ref
        // does, and whether the roots are to stay.
        for (n, lands, look, stay) in [(0, true, "", true), (1, true, "echo 'fatal: no' >&2; exit 128", true), (2, true, "sleep 60", true), (3, false, "", false), (4, false, "exit 128", true)] {
            let r = dir.0.join(format!("r{n}"));
            std::fs::create_dir(&r).unwrap();
            sh(&r, &["init", "-q"]);
            let bin = dir.0.join(format!("git{n}"));
            let body = format!("#!/bin/sh\ncase \" $* \" in\n*\" fetch \"*) {} exit 1 ;;\n*\" {target}^{{commit}} \"*) {look} ;;\nesac\nexec git \"$@\"\n", if lands { "git \"$@\";" } else { "" });
            assert!(Command::new("/bin/sh").args(["-c", "printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(&bin).arg(body).status().unwrap().success());
            let git = Git::new(&bin).with_wait(Duration::from_secs(4));
            let req = ApplyRequest { folder: &r, branch: "main", bundle: &bundle, bundle_sha256: "", bridge: None, target_ref: target, expected_commit: &t, checkout: false, reads_only: true };
            git.fetch_past_hidden_parents(&r, &req, &format!("+refs/heads/main:{target}"), "it failed".into()).unwrap_err();
            assert_eq!(Git::default().shallow_roots(&r).unwrap(), if stay { vec![c.clone()] } else { vec![] }, "{n}");
            if lands {
                assert_eq!(Git::default().resolve(&r, target).as_ref(), Some(&t), "{n}: the premise");
                assert!(sh_ok(&r, &["rev-list", "--all"]), "{n}: what landed can be walked");
            }
        }
    }

    /// One command ended for the time of all of it says so as one ended for
    /// its own does, and was let take its lock away first.
    #[cfg(unix)]
    #[test]
    fn a_command_ended_for_the_time_of_all_of_it_leaves_no_lock() {
        let (scratch, repo) = a_repository("gentle-end");
        let (lock, begun) = (repo.join(".git/index.lock"), scratch.0.join("begun"));
        let stall = format!("trap \"rm -f '{0}'; exit 1\" TERM; : > '{0}'; : > '{1}'; sleep 60 & wait", lock.display(), begun.display());
        let git = git_that(&scratch.0, "status", &stall).with_wait(Duration::from_secs(600)).with_deadline(Instant::now() + Duration::from_secs(5));
        let why = git.git(&repo, &["status"]).map(drop).unwrap_err();
        assert!(timed_out(&why) && why.starts_with("git status took longer than ") && why.ends_with(" s left for all of it together"), "{why}");
        assert!(begun.exists(), "it was under way");
        assert!(!lock.exists(), "its lock is gone with it");
    }

    /// A bundle made, but not all told of it: nothing of it is left behind,
    /// whose place no one is ever told.
    #[cfg(unix)]
    #[test]
    fn an_export_that_fails_once_its_bundle_is_made_leaves_none() {
        let (scratch, repo) = a_repository("unkept");
        sh(&repo, &["commit", "-q", "--allow-empty", "-m", "base"]);
        sh(&repo, &["checkout", "-q", "-b", "feat"]);
        sh(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
        let room = scratch.0.join("out");
        std::fs::create_dir(&room).unwrap();
        let out = room.join("bundle");
        let request = ExportRequest { folder: &repo, branch: None, commit: None, base: Some("main"), max_bytes: GIT_HANDOFF_BUNDLE_MOST, skip_dirty: false, out: &out };
        let seen = scratch.0.join("seen");
        let git = git_that(&scratch.0, "log", &format!("[ -f '{}' ] && : > '{}'; exit 1", out.display(), seen.display()));
        assert!(git.export(&request).unwrap_err().contains("git log failed"));
        assert!(seen.exists(), "the bundle was made by then");
        assert_eq!(std::fs::read_dir(&room).unwrap().count(), 0, "and is gone");
        // (One that is told whole is kept.)
        Git::default().export(&request).unwrap();
        assert!(out.is_file());
    }

    /// Room for a bundle past what an older hub takes is not had for time: git
    /// looks at one neighbour for it alone, and at its usual ten for the rest.
    #[test]
    fn only_a_bundle_past_the_legacy_size_is_packed_by_one_neighbour() {
        assert_eq!(BUNDLE_ONE_NEIGHBOUR, "pack.window=1");
        let one = bundle_settings(GIT_HANDOFF_BUNDLE_MOST);
        assert!(one.windows(2).any(|pair| pair == ["-c", "pack.window=1"]), "{one:?}");
        for most in [GIT_HANDOFF_LEGACY_BUNDLE_MOST, 1] {
            let ten = bundle_settings(most);
            assert!(!ten.iter().any(|arg| arg.starts_with("pack.window")), "{most}: {ten:?}");
        }
        assert!(bundle_settings(GIT_HANDOFF_LEGACY_BUNDLE_MOST + 1).contains(&"pack.window=1"));
        for most in [GIT_HANDOFF_LEGACY_BUNDLE_MOST, GIT_HANDOFF_BUNDLE_MOST] {
            assert!(bundle_settings(most).windows(2).any(|pair| pair == ["-c", BUNDLE_NO_BITMAPS]), "{most}: never by a bitmap");
        }
    }

    /// The pack a clean-up was writing when it was ended, out of time or given
    /// up, goes with it, for git leaves it there; one that was there before it
    /// stays.
    #[cfg(unix)]
    #[test]
    fn a_clean_up_ended_as_it_writes_a_pack_takes_that_pack_with_it() {
        use std::os::unix::fs::PermissionsExt;
        let (scratch, cache) = cache_due("gc-writing");
        let pack = cache.join("objects/pack");
        let (earlier, stalled, bin) = (["tmp_pack_before", ".tmp-1-pack-before.pack"].map(|name| pack.join(name)), scratch.0.join("stalled"), scratch.0.join("git"));
        for earlier in &earlier {
            std::fs::write(earlier, "another's").unwrap();
        }
        // A git that is always at its pack: written in part, by a helper, and
        // one written whole not yet in place. (Asked nothing, it does nothing.)
        let script = format!("#!/bin/sh\n[ $# -gt 0 ] || exit 0\nsh -c \"echo half > objects/pack/tmp_pack_half; echo half > objects/pack/tmp_idx_half; for ext in pack idx rev bitmap; do echo half > objects/pack/.tmp-2-pack-half.\\$ext; done; : > '{}'; sleep 60\"\n", stalled.display());
        std::fs::write(&bin, script).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
        // Another test's child may hold the file just written open a moment
        // longer ("text file busy").
        let until = Instant::now() + Duration::from_secs(10);
        while Command::new(&bin).status().is_err() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        // (By what is in the folder, whatever is taken for half written.)
        let of_no_pack = || files_under(&pack).into_iter().filter(|at| !at.file_name().unwrap().to_string_lossy().starts_with("pack-")).collect::<BTreeSet<PathBuf>>();
        let only_the_earlier = |how: &str| {
            assert!(stalled.exists(), "{how}: it was under way");
            assert_eq!(of_no_pack(), BTreeSet::from(earlier.clone()), "{how}");
            for earlier in &earlier {
                assert_eq!(std::fs::read_to_string(earlier).unwrap(), "another's", "{how}");
            }
        };
        Git::new(&bin).with_wait(Duration::from_secs(3)).clean_up(&cache);
        only_the_earlier("out of time");

        std::fs::remove_file(cache.join(UPKEEP_LOG)).unwrap();
        std::fs::remove_file(&stalled).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let git = Git::new(&bin).with_cancel(cancel.clone());
        std::thread::scope(|scope| {
            let cleaning = scope.spawn(|| git.clean_up(&cache));
            let until = Instant::now() + Duration::from_secs(60);
            while !stalled.exists() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!((of_no_pack().len(), half_written_packs(&cache).len()), (8, 8), "in part");
            cancel.store(true, Ordering::Release);
            cleaning.join().unwrap();
        });
        only_the_earlier("given up");
        for earlier in &earlier {
            std::fs::remove_file(earlier).unwrap();
        }
        nothing_half_done(&cache);
        assert_eq!(packs(&cache), 2);

        // A cache with no such folder is no trouble.
        assert_eq!(half_written_packs(&scratch.0), BTreeSet::new());
    }

    /// One that leaves the cache as due as it was (loose objects no ref has,
    /// too new to remove) is not done over by every call.
    #[cfg(unix)]
    #[test]
    fn a_clean_up_that_leaves_the_cache_due_is_not_begun_again_at_once() {
        let (scratch, cache) = cache_due("gc-due");
        // As a git from before cruft packs leaves them. (It counts those in
        // `objects/17` alone, so there are enough for some.)
        sh(&cache, &["config", "gc.cruftPacks", "false"]);
        sh(&cache, &["config", "gc.auto", "1"]);
        let loose: Vec<String> = (0..3000).map(|n| format!("loose{n}")).collect();
        for name in &loose {
            std::fs::write(scratch.0.join(name), name).unwrap();
        }
        let git_dir = format!("--git-dir={}", cache.display());
        for some in loose.chunks(500) {
            sh(&scratch.0, &[&[git_dir.as_str(), "hash-object", "-w", "--"], some.iter().map(String::as_str).collect::<Vec<_>>().as_slice()].concat());
        }
        let git = Git::default();
        git.clean_up(&cache);
        assert_eq!(packs(&cache), 1, "it did what it could");
        assert!(std::fs::read_to_string(cache.join(UPKEEP_LOG)).unwrap().contains("unreachable"));
        let extra = sh(&cache, &["commit-tree", "-m", "three", "refs/heads/one^{tree}"]);
        sh(&cache, &["update-ref", "refs/heads/three", &extra]);
        sh(&cache, &["repack", "-q"]);
        git.clean_up(&cache);
        assert_eq!(packs(&cache), 2, "not begun again at once");
    }

    #[test]
    fn a_borrowed_folder_is_one_line_git_reads_as_it_is() {
        assert_eq!(alternate_line(Path::new("/hub/a \"b\" #c/objects")), Some("/hub/a \"b\" #c/objects"));
        for not in ["/hub/a\nb/objects", "/hub/a\rb/objects", "\"hub/objects", "#hub/objects"] {
            assert_eq!(alternate_line(Path::new(not)), None, "{not:?}");
        }
    }

    /// `--all` alone covers a detached HEAD: with every branch gone, what
    /// it reaches is reached, and a commit off it is not.
    #[test]
    fn a_detached_head_alone_is_walked_as_a_ref() {
        let (_dir, repo) = repo("detached");
        let a = commit(&repo, "a.txt", b"a\n", "A");
        let b = commit(&repo, "a.txt", b"b\n", "B");
        sh(&repo, &["checkout", "-q", "-b", "side", &a]);
        let s = commit(&repo, "s.txt", b"s\n", "S");
        sh(&repo, &["checkout", "-q", "--detach", &b]);
        sh(&repo, &["branch", "-q", "-D", "main", "side"]);
        assert_eq!(sh(&repo, &["for-each-ref", "refs/"]), "", "no ref is left");
        let git = Git::default();
        let asked = HashSet::from([a.as_str(), b.as_str(), s.as_str()]);
        let reached = git.reached_from_refs(&repo, &asked);
        assert_eq!(reached, HashSet::from([a.as_str(), b.as_str()]), "HEAD reaches B and A, never S");
    }

    /// A bundle from a shallow publisher (cut at C, P hidden) is fetched
    /// by a receiver cut at C too, that holds P off every ref with P's
    /// parent and grandparent but not the commit under those: two commits
    /// of P walk, its history does not. C is never dropped for it; once a
    /// branch holds P whole, it is.
    #[test]
    fn deepening_never_drops_a_root_over_a_parent_no_ref_reaches() {
        let (dir, origin) = repo("deepen-dangling");
        let mut line = Vec::new();
        for n in ["A0", "A1", "A2", "P", "C", "T"] {
            line.push(commit(&origin, "f.txt", format!("{n}\n").as_bytes(), n));
        }
        let (p, c, t) = (line[3].clone(), line[4].clone(), line[5].clone());
        let url = format!("file://{}", origin.display());
        let publisher = dir.0.join("publisher");
        sh(&dir.0, &["clone", "-q", "--depth=2", &url, publisher.to_str().unwrap()]);
        assert_eq!(sh(&publisher, &["rev-parse", "--is-shallow-repository"]), "true");
        let bundle = dir.0.join("t.bundle");
        sh(&publisher, &["bundle", "create", bundle.to_str().unwrap(), "main"]);
        let git = Git::default();
        assert!(bundle_header(&bundle).unwrap().0.is_empty(), "no prerequisite: P is hidden");

        // Held A1 to T, cut at C: P, A2 and A1 off every ref, A0 missing.
        let r = dir.0.join("r");
        sh(&dir.0, &["clone", "-q", "--depth=5", &url, r.to_str().unwrap()]);
        let shallow = git.shallow_file(&r).unwrap();
        std::fs::write(&shallow, format!("{c}\n")).unwrap();
        assert!(git.has_connected_commit(&r, &p), "two commits down, P reads as connected");
        assert!(!sh_ok(&r, &["rev-list", &p]), "its history is not whole");
        git.deepen_shallow_from_bundle(&r, &bundle, &t, &[]).unwrap();
        assert_eq!(git.shallow_roots(&r).unwrap(), vec![c.clone()], "C stays: dropping it would walk into a missing commit");
        assert!(sh_ok(&r, &["rev-list", "--all"]));

        // A full checkout cut at C by hand, a branch at P: C is dropped.
        let whole = dir.0.join("whole");
        sh(&dir.0, &["clone", "-q", &url, whole.to_str().unwrap()]);
        std::fs::write(git.shallow_file(&whole).unwrap(), format!("{c}\n")).unwrap();
        sh(&whole, &["branch", "-q", "p", &p]);
        git.deepen_shallow_from_bundle(&whole, &bundle, &t, &[]).unwrap();
        assert!(git.shallow_roots(&whole).unwrap().is_empty(), "C dropped over P, which a branch reaches");
        assert!(sh_ok(&whole, &["fsck", "--full", "--no-progress"]));
    }

    #[test]
    fn unique_names_differ() {
        assert_ne!(unique_name("x-"), unique_name("x-"));
    }

    #[cfg(unix)]
    #[test]
    fn the_askpass_answers_its_own_forge_alone() {
        let dir = std::env::temp_dir().join(unique_name("pill-askpass-test-"));
        private_dir(&dir).unwrap();
        let _scratch = Scratch(dir.clone());
        let (askpass, key) = (dir.join("askpass"), dir.join("key"));
        write_private(&key, b"s3cret-token", 0o600).unwrap();
        write_private(&askpass, ASKPASS.as_bytes(), 0o700).unwrap();
        let ask = |prompt: &str| {
            let ask = || Command::new(&askpass).arg(prompt).env("PILL_GIT_KEY", &key).env("PILL_GIT_USER", "bot").env("PILL_GIT_ORIGIN", "github.com").output();
            // Just written: a process another test starts may hold it open a
            // moment longer.
            let out = std::iter::repeat_with(|| {
                std::thread::sleep(Duration::from_millis(5));
                ask()
            })
            .take(400)
            .find(|ran| !ran.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::ExecutableFileBusy))
            .expect("the askpass can be run")
            .unwrap();
            (out.status.success(), String::from_utf8_lossy(&out.stdout).trim().to_owned())
        };
        assert_eq!(ask("Username for 'https://github.com': "), (true, "bot".into()));
        assert_eq!(ask("Password for 'https://bot@github.com': "), (true, "s3cret-token".into()));
        assert!(!ask("Password for 'https://evil.example': ").0, "another forge gets nothing");
        assert!(!ask("Password for 'https://github.com.evil.example': ").0, "a look-alike gets nothing");
        assert!(!ask("Something else").0);
    }

    /// A thread's folder may be an Isolated VM guest's to write, its
    /// `.git/config` too: nothing it names is run on this machine.
    #[cfg(unix)]
    #[test]
    fn nothing_a_hostile_repositorys_config_names_is_run() {
        use pill_git_confine::testing::Hostile;
        for own_hooks in [false, true] {
            let dir = std::env::temp_dir().join(unique_name("pill-gho-hostile-"));
            private_dir(&dir).unwrap();
            let scratch = Scratch(dir);
            let hostile = Hostile::make(&scratch.0, own_hooks);
            let git = Git::new("git");
            let root = &hostile.root;
            for (args, would) in [(&["status", "--porcelain"][..], "clean"), (&["log", "-1", "--format=%s"], "gpg"), (&["checkout", "--quiet", "-f", "other"], "smudge")] {
                hostile.plain(args);
                assert!(hostile.ran().contains(would), "plain git {args:?} runs {would}");
                hostile.plain(&["checkout", "--quiet", "-f", "main"]);
                std::fs::write(root.join("a.txt"), "two\n").unwrap();
                hostile.forget();
                assert!(git.git(root, args).unwrap().ok, "{args:?}");
                assert_eq!(hostile.ran(), Default::default(), "{args:?}, own hooks: {own_hooks}");
            }
            std::fs::write(root.join("a.txt"), "two\n").unwrap();
            assert!(git.dirty(root).unwrap());
            assert_eq!(git.repo_info(root).unwrap().root, *root);
            let out = scratch.0.join("bundle");
            let base = sh(&hostile.root, &["-c", "core.fsmonitor=false", "-c", "log.showSignature=false", "rev-parse", "other~1"]);
            let info = git.export(&ExportRequest { folder: root, branch: Some("other"), commit: None, base: Some(&base), max_bytes: 1 << 20, skip_dirty: false, out: &out }).unwrap();
            assert_eq!(info.commit, hostile.commit);
            assert_eq!(hostile.ran(), Default::default(), "own hooks: {own_hooks}");
        }
    }

    /// Nor by a handoff's whole way in: what is held of its base, the fetch,
    /// and the checkout, of files its filters are for and of a submodule its
    /// config asks to have gone into.
    #[cfg(unix)]
    #[test]
    fn nothing_a_hostile_repositorys_config_names_is_run_as_a_handoff_lands() {
        use pill_git_confine::testing::{good, Hostile};
        let handoff_ref = format!("{GIT_HANDOFF_REF_PREFIX}feat/n");
        for (own_hooks, kept, target_ref) in [(false, true, &*handoff_ref), (true, true, "refs/heads/landed"), (false, false, "refs/heads/landed"), (true, false, &*handoff_ref)] {
            let case = format!("own hooks: {own_hooks}, kept: {kept}, onto {target_ref}");
            let dir = std::env::temp_dir().join(unique_name("pill-gho-hostile-"));
            private_dir(&dir).unwrap();
            let scratch = Scratch(dir);
            let hostile = Hostile::make(&scratch.0, own_hooks);
            let (root, base, nested) = (&hostile.root, &hostile.commit, hostile.root.join("nested"));

            // The submodule's next commit, which it is not at.
            let was = good(&nested, &["rev-parse", "HEAD"]);
            good(&nested, &["-c", "core.fsmonitor=false", "add", "n.txt"]);
            let tree = good(&nested, &["write-tree"]);
            let next = good(&nested, &["commit-tree", tree.trim(), "-p", was.trim(), "-m", "next"]);
            good(&nested, &["-c", "core.fsmonitor=false", "reset", "-q", "--hard"]);
            let run = scratch.0.join("run.sh");
            for (at, more) in [
                (root, "[submodule]\n\trecurse = true\n\tactive = .\n[submodule \"nested\"]\n\turl = ./nested\n".to_owned()),
                (&nested, format!("[filter \"nested\"]\n\tsmudge = {} nested-smudge\n", run.display())),
            ] {
                let config = at.join(".git/config");
                let text = std::fs::read_to_string(&config).unwrap();
                std::fs::write(&config, text + &more).unwrap();
            }

            // Published from a clone, whose config names nothing.
            let publisher = scratch.0.join("publisher");
            sh(&scratch.0, &["clone", "-q", "--no-local", "--no-recurse-submodules", "--branch", "main", root.to_str().unwrap(), publisher.to_str().unwrap()]);
            sh(&publisher, &["checkout", "-q", "-b", "feat/n"]);
            sh(&publisher, &["update-index", "--cacheinfo", &format!("160000,{},nested", next.trim())]);
            let changed = ["a.txt", "c.proc", "d.inc"];
            for name in changed {
                std::fs::write(publisher.join(name), "three\n").unwrap();
            }
            sh(&publisher, &[&["add", "--"][..], &changed].concat());
            sh(&publisher, &["commit", "-q", "-m", "three"]);
            let bundle = scratch.0.join("bundle");
            let info = Git::new("git").export(&ExportRequest { folder: &publisher, branch: Some("feat/n"), commit: None, base: Some(base), max_bytes: 1 << 20, skip_dirty: false, out: &bundle }).unwrap();

            hostile.plain(&["-c", "filter.evil_process.process=", "-c", "submodule.recurse=false", "checkout", "--quiet", "-f", "main"]);
            hostile.forget();
            let git = if kept { Git::new("git").within(root) } else { Git::new("git") };
            for git in [&git, &Git::new("git").reading_within(root)] {
                let held = git.check_base(root, base).unwrap();
                assert!(held.has_base && held.head_commit.as_ref() == Some(base), "{case}: {held:?}");
                assert_eq!(hostile.ran(), Default::default(), "what is held, {case}");
            }
            // One whose `HEAD` is missing, as a partial clone's may be: plain git
            // runs its `ssh` as soon as that is read.
            let (config, main) = (root.join(".git/config"), root.join(".git/refs/heads/main"));
            let whole = [&config, &main].map(|at| std::fs::read(at).unwrap());
            hostile.lose_head();
            hostile.plain(&["rev-parse", "--verify", "HEAD^{commit}"]);
            assert!(hostile.ran().contains("ssh"), "plain git looks for it, {case}: {:?}", hostile.ran());
            hostile.forget();
            for git in [&git, &Git::new("git").reading_within(root)] {
                let held = git.check_base(root, base);
                assert!(!held.as_ref().is_ok_and(|held| held.head_commit.is_some()), "{case}: {held:?}");
                assert!(git.has_connected_commit(root, base), "{case}");
                assert_eq!(hostile.ran(), Default::default(), "what is held of one with no `HEAD`, {case}");
            }
            for (at, was) in [&config, &main].into_iter().zip(whole) {
                std::fs::write(at, was).unwrap();
            }
            let req = ApplyRequest { folder: root, branch: "feat/n", bundle: &bundle, bundle_sha256: &sha256_file(&bundle).unwrap(), bridge: None, target_ref, expected_commit: &info.commit, checkout: true, reads_only: false };
            let applied = git.apply(&req).unwrap_or_else(|why| panic!("{case}: {why}"));
            assert_eq!(hostile.ran(), Default::default(), "the landing, {case}");
            assert!(applied.checked_out && applied.commit == info.commit, "{case}: {applied:?}");
            for name in changed {
                assert_eq!(std::fs::read_to_string(root.join(name)).unwrap(), "three\n", "{name}, {case}");
            }
            assert_eq!(good(&nested, &["rev-parse", "HEAD"]), was, "the submodule is left as it was, {case}");
            assert_eq!(std::fs::read_to_string(nested.join("n.txt")).unwrap(), "one\n", "{case}");

            // Plain git runs them all for that same checkout: the `process`,
            // which ends it there, in one of its own.
            let no_process = ["-c", "filter.evil_process.process="];
            for (but, all) in [(&no_process[..], &["fsmonitor", "hook", "smudge", "nested-smudge"][..]), (&[], &["process"])] {
                let back = hostile.plain(&[&no_process[..], &["-c", "submodule.recurse=false", "checkout", "--quiet", "-f", "main"]].concat());
                assert!(back.status.success(), "{case}: {}", String::from_utf8_lossy(&back.stderr));
                hostile.forget();
                let out = hostile.plain(&[but, &["checkout", "--quiet", "--detach", &info.commit, "--"]].concat());
                let ran = hostile.ran();
                for would in all {
                    assert!(ran.contains(*would), "plain git runs {would}, {case}: {ran:?}, {}", String::from_utf8_lossy(&out.stderr));
                }
            }
        }
    }

    /// Whether the system holds git to its folders here.
    #[cfg(unix)]
    fn walled() -> bool {
        #[cfg(target_os = "linux")]
        return pill_platform::confinement::linux::abi() >= 1;
        #[cfg(not(target_os = "linux"))]
        return cfg!(target_os = "macos");
    }

    /// The file or folder at `at` moved aside, where there is one, and a link to
    /// `to` in its place.
    #[cfg(unix)]
    fn swap(at: &Path, to: &Path) {
        if at.symlink_metadata().is_ok() {
            std::fs::rename(at, at.with_extension("aside")).unwrap();
        }
        std::os::unix::fs::symlink(to, at).unwrap();
    }

    /// A program at `at`, written by a process of its own.
    #[cfg(unix)]
    fn script(at: &Path, body: &str) {
        pill_git_confine::testing::write_program(at, body);
    }

    /// `itm_01MABDC2B09NBEGSG1MQGXGKJK`: the gits that look for other
    /// repositories before a `status` or a checkout, after this one was looked
    /// through, are held by the system too. Something of its Git folder, or all
    /// of it, swapped for a link just before the first of them has none of the
    /// other repository read. (Not held, each of them reads it.)
    #[cfg(unix)]
    #[test]
    fn a_folder_swapped_before_other_repositories_are_looked_for_tells_nothing() {
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        let status = ["status", "--porcelain"];
        let checkout = ["checkout", "--quiet", "--no-recurse-submodules", "feat", "--"];
        type Swap = fn(&Path, &Path);
        let cases: [(&str, &[&str], Swap, &str); 6] = [
            ("the index", &status, |git_dir, theirs| swap(&git_dir.join("index"), &theirs.join("index")), "hidden-file"),
            ("the index", &checkout, |git_dir, theirs| swap(&git_dir.join("index"), &theirs.join("index")), "hidden-file"),
            ("refs and what it borrows", &checkout, |git_dir, theirs| {
                swap(&git_dir.join("refs/heads/feat"), &theirs.join("refs/heads/feat"));
                std::fs::write(git_dir.join("objects/info/alternates"), format!("{}\n", theirs.join("objects").display())).unwrap();
            }, "hidden-file"),
            ("refs and objects", &checkout, |git_dir, theirs| {
                swap(&git_dir.join("refs"), &theirs.join("refs"));
                swap(&git_dir.join("objects"), &theirs.join("objects"));
            }, "HIDDEN"),
            ("the working tree", &status, |git_dir, theirs| swap(git_dir.parent().unwrap(), theirs.parent().unwrap()), "hidden-file"),
            ("the working tree", &checkout, |git_dir, theirs| swap(git_dir.parent().unwrap(), theirs.parent().unwrap()), "hidden-untracked"),
        ];
        for (what, args, swapped, words) in cases {
            for kept in [true, false] {
                let (scratch, _) = repo("looked-for");
                let root = scratch.0.canonicalize().unwrap();
                let (own, log) = (root.join("own"), root.join("log"));
                for dir in [&own, &log] {
                    std::fs::create_dir(dir).unwrap();
                }
                let (at, outside) = (own.join("repo"), root.join("outside"));
                for dir in [&at, &outside] {
                    sh(&root, &["init", "-q", dir.to_str().unwrap()]);
                    commit(dir, "f", b"one\n", "first");
                    sh(dir, &["branch", "feat"]);
                }
                sh(&outside, &["checkout", "-q", "feat"]);
                let hidden = commit(&outside, "hidden-file", b"the member's\n", "hidden");
                std::fs::create_dir(outside.join("hidden-untracked")).unwrap();
                sh(&outside.join("hidden-untracked"), &["init", "-q"]);
                // What each is answered is noted, where a test alone lets it.
                let (bin, said) = (root.join("noting-git"), log.join("said"));
                script(&bin, &format!("case \" $* \" in *\" ls-files \"*|*\" ls-tree \"*|*\" rev-parse \"*) git \"$@\" 2>&1 | tr '\\0' '\\n' >> '{}' ;; esac\nexec git \"$@\"", said.display()));
                let note = pill_git_confine::Folder::open(&log).unwrap();
                let met = std::cell::Cell::new(false);
                let wall = |bin: &Path, reads: &[&pill_git_confine::Folder], writes: &[&pill_git_confine::Folder]| {
                    if !met.replace(true) {
                        swapped(&at.join(".git"), &outside.join(".git"));
                    }
                    if kept { walls::reading_only(bin, reads, &[], &[writes, &[&note]].concat()) } else { Ok(Command::new(bin)) }
                };
                let held = pill_git_confine::hold_within_walled(&bin, &own, &at, args, &wall).map(drop);
                assert!(met.get(), "{what}, {args:?}: it was met");
                let said = std::fs::read_to_string(&said).unwrap();
                let words = words.replace("HIDDEN", &hidden);
                assert_eq!(said.contains(&words), !kept, "{what}, {args:?}, kept {kept}, `{words}`: {said}");
                if kept {
                    assert!(!said.contains("hidden") && !said.contains(&hidden), "{what}, {args:?}: {said}");
                    assert!(!held.is_err_and(|why| why.contains("hidden") || why.contains(&hidden)), "{what}, {args:?}");
                }
            }
        }
    }

    /// Each git a run here starts is held to its folders, those that look for
    /// other repositories first among them: one that can read a file outside
    /// says so.
    #[cfg(unix)]
    #[test]
    fn every_git_run_in_a_threads_folder_is_kept_from_what_is_outside() {
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        let (scratch, at) = repo("each-git");
        commit(&at, "f", b"one\n", "first");
        let root = scratch.0.canonicalize().unwrap();
        let (own, secret, bin) = (root.join("repo"), root.join("secret"), root.join("asking-git"));
        std::fs::write(&secret, "the member's\n").unwrap();
        for (step, args) in [("ls-files", &["status", "--porcelain"][..]), ("status", &["status", "--porcelain"]), ("ls-tree", &["checkout", "--quiet", "main", "--"]), ("rev-parse", &["checkout", "--quiet", "main", "--"]), ("checkout", &["checkout", "--quiet", "main", "--"]), ("index-pack", &["index-pack", "--stdin"])] {
            script(&bin, &format!("case \" $* \" in *\" {step} \"*) if cat '{}' >/dev/null 2>&1; then echo 'read outside' >&2; exit 7; fi ;; esac\nexec git \"$@\"", secret.display()));
            // An empty pack.
            let mut pack = b"PACK\0\0\0\x02\0\0\0\0".to_vec();
            pack.extend([0x02, 0x9d, 0x08, 0x82, 0x3b, 0xd8, 0xa8, 0xea, 0xb5, 0x10, 0xad, 0x6a, 0xc7, 0x5c, 0x82, 0x3c, 0xfd, 0x3e, 0xd3, 0x1e]);
            let run = |git: Git| git.run(Some(&own), &os(args), Input::Bytes(pack.clone()), Output::Capture, &[], false);
            let kept = run(Git::new(&bin).within(&own)).unwrap_or_else(|why| panic!("{step}: {why}"));
            assert!(kept.ok, "{step}: {}", kept.stderr);
            assert!(!run(Git::new(&bin)).is_ok_and(|ran| ran.ok), "{step}: kept to no folder, it is read");
        }
    }

    /// A file a git may read beside its folders is one file, by its path as it
    /// really is: refused where it is a folder, or nothing. What is beside it is
    /// not read, nor listed.
    #[cfg(unix)]
    #[test]
    fn a_git_is_given_one_file_and_nothing_beside_it() {
        let (scratch, at) = repo("one-file");
        commit(&at, "f", b"one\n", "first");
        let root = scratch.0.canonicalize().unwrap();
        let (own, staging) = (root.join("repo"), root.join("staging"));
        std::fs::create_dir(&staging).unwrap();
        for name in ["in-mine", "in-theirs"] {
            std::fs::write(staging.join(name), name).unwrap();
        }
        std::os::unix::fs::symlink("in-mine", staging.join("link")).unwrap();
        let git = Git::new(root.join("reading-git")).within(&own);
        assert!(git.reading_file(&staging).is_err() && git.reading_file(&staging.join("none")).is_err());
        assert_eq!(git.reading_file(&staging.join("link")).unwrap().read_files, [staging.join("in-mine")]);
        assert!(git.read_files.is_empty(), "that one alone may");
        if !walled() {
            eprintln!("SKIPPED: nothing here holds git to its folders");
            return;
        }
        let dir = staging.display();
        script(&root.join("reading-git"), &format!("case \" $* \" in *\" rev-parse \"*) cat '{dir}/in-mine' '{dir}/in-theirs' 2>/dev/null; ls '{dir}' 2>/dev/null; exit 0 ;; esac\nexec git \"$@\""));
        let said = |git: &Git| git.git(&own, &["rev-parse", "HEAD"]).unwrap().text();
        assert_eq!(said(&git.reading_file(&staging.join("link")).unwrap()), "in-mine");
        assert_eq!(said(&git), "");
        assert_eq!(said(&Git::new(root.join("reading-git"))), "in-minein-theirsin-mine\nin-theirs\nlink\n");
    }

    /// The objects a repository of ours borrows to bundle a commit are of one
    /// that borrows none itself, however that git is kept: it would go on to
    /// those.
    #[test]
    fn a_commit_is_bundled_from_no_repository_that_borrows() {
        let (scratch, own) = repo("borrows");
        let base = commit(&own, "f", b"one\n", "first");
        let head = commit(&own, "f", b"two\n", "second");
        let (room, info) = (scratch.0.join("room"), own.join(".git/objects/info"));
        let made = |name: &str| {
            let room = room.join(name);
            std::fs::create_dir_all(&room).unwrap();
            Git::default().bundle_detached(&own, "feat", &head, &base, &room.canonicalize().unwrap(), &room.join("bundle"), bundle_settings(GIT_HANDOFF_BUNDLE_MOST))
        };
        assert!(made("whole").unwrap().ok);
        std::fs::create_dir_all(&info).unwrap();
        std::fs::write(info.join("alternates"), format!("{}\n", scratch.0.join("other/objects").display())).unwrap();
        assert!(made("borrowing").is_err_and(|why| why.contains("borrows objects")));
        assert!(!room.join("borrowing/bare").exists(), "nothing is made for it");
    }

    /// The scratch repository a bundle is looked into in is one git can be run
    /// in after, whatever the machine's own config has git make. (`env` says
    /// what it was given.)
    #[cfg(unix)]
    #[test]
    fn a_repository_made_in_no_folder_keeps_its_refs_in_files() {
        for isolated in [false, true] {
            let said = Git::new("env").run(None, &[], Input::Null, Output::Capture, &[], isolated).unwrap().text();
            for (var, value) in pill_git_confine::MADE_WITH {
                let given = said.lines().find_map(|line| line.strip_prefix(var)?.strip_prefix('='));
                assert_eq!(given, value, "{var}, isolated: {isolated}");
            }
        }
    }

    /// The git that is run is the one the walls let in, never one planted in
    /// the folder it runs in, however it is kept to that.
    #[cfg(unix)]
    #[test]
    fn a_git_planted_in_the_folder_is_never_run() {
        pill_git_confine::testing::with_a_planted_git(module_path!(), "a_git_planted_in_the_folder_is_never_run", |planted| {
            let (own, head) = (&planted.root, &planted.commit);
            for (how, git) in [("as it is", Git::default()), ("writing", Git::default().within(own)), ("reading", Git::default().reading_within(own))] {
                assert_eq!(&git.git_ok(own, &["rev-parse", "HEAD"]).unwrap().line(), head, "{how}");
                assert_eq!(git.git_ok(own, &["status", "--porcelain"]).unwrap().line(), "?? git", "{how}");
                // As in the hub's own cache.
                let ran = git.run(Some(own), &os(&["rev-parse", "HEAD"]), Input::Null, Output::Capture, &[], true).unwrap();
                assert!(ran.ok && &ran.line() == head, "{how}: {}", ran.stderr);
            }
            let made = Command::new(pill_git_confine::program()).current_dir(own).args(["-c", "user.name=T", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "two"]).status().unwrap();
            assert!(made.success());
            let info = Git::default().export(&ExportRequest { folder: own, branch: Some("main"), commit: None, base: Some(head), max_bytes: 1 << 20, skip_dirty: false, out: &planted.dir.join("bundle") }).unwrap();
            assert_eq!(Git::default().git_ok(own, &["rev-parse", "HEAD"]).unwrap().line(), info.commit);
            assert_ne!(&info.commit, head);
        });
    }

    /// Nor is a helper git looks for by its bare name, in the hub's own cache
    /// too (which has no filter: none of the member's config is read there).
    #[cfg(unix)]
    #[test]
    fn a_helper_planted_in_the_folder_is_never_run() {
        pill_git_confine::testing::with_planted_helpers(module_path!(), "a_helper_planted_in_the_folder_is_never_run", |planted| {
            let own = &planted.root;
            for (how, git) in [("as it is", Git::default()), ("writing", Git::default().within(own)), ("reading", Git::default().reading_within(own))] {
                for (args, isolated) in [(&["status", "--porcelain"][..], false), (&["diff", "--name-only"], false), (&["add", "z.bin"], false), (&["ls-remote", "ssh://127.0.0.1/x"], false), (&["ls-remote", "ssh://127.0.0.1/x"], true)] {
                    if how == "reading" && args[0] == "add" {
                        continue;
                    }
                    planted.change();
                    let ran = git.run(Some(own), &os(args), Input::Null, Output::Capture, &[], isolated).unwrap();
                    assert_eq!(ran.ok, args[0] != "ls-remote", "{how}, {args:?}: {}", ran.stderr);
                    assert_eq!(planted.ran(), None, "{how}, {args:?}, isolated: {isolated}");
                }
            }
        });
    }

    /// Nor is a library there loaded, by a git in no folder of its own (it is
    /// in this process's), held in one, or in the hub's own cache.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn a_library_planted_in_the_folder_is_never_loaded() {
        pill_git_confine::testing::with_a_planted_library(module_path!(), "a_library_planted_in_the_folder_is_never_loaded", |planted, left| {
            let own = &planted.root;
            // (This process runs this test alone.)
            std::env::set_current_dir(own).unwrap();
            let said = ["-c", "alias.x=!echo ${LD_LIBRARY_PATH-none}", "x"];
            for (cwd, isolated, left) in [(None, false, left), (Some(own.as_path()), true, "none")] {
                let ran = Git::default().run(cwd, &os(&said), Input::Null, Output::Capture, &[], isolated).unwrap();
                assert_eq!((ran.line(), &*ran.stderr), (left.to_owned(), ""), "isolated: {isolated}");
            }
            for git in [Git::default(), Git::default().within(own), Git::default().reading_within(own)] {
                assert_eq!(git.git_ok(own, &["rev-parse", "HEAD"]).unwrap().line(), planted.commit);
            }
        });
    }

    /// Nor by a checkpoint's list, its walks around a damaged history among
    /// them, or the bundle of a commit no branch has.
    #[cfg(unix)]
    #[test]
    fn nothing_a_hostile_repositorys_config_names_is_run_for_a_checkpoint_of_a_damaged_one() {
        use pill_git_confine::testing::{git as plain, good, Hostile};
        for own_hooks in [false, true] {
            let dir = std::env::temp_dir().join(unique_name("pill-gho-hostile-"));
            private_dir(&dir).unwrap();
            let scratch = Scratch(dir);
            let hostile = Hostile::make(&scratch.0, own_hooks);
            let (root, base) = (&hostile.root, &hostile.commit);
            let made = |parent: &str, message: &str| good(root, &["commit-tree", &format!("{base}^{{tree}}"), "-p", parent, "-m", message]).trim().to_owned();
            let below = made(base, "below");
            let merged = made(&below, "merged");
            let (pushed, mine) = (made(&merged, "pushed"), made(base, "mine"));
            for (name, at) in [("refs/remotes/origin/main", base), ("refs/remotes/origin/pushed", &pushed), ("refs/heads/merged", &merged), ("refs/heads/other", &mine)] {
                good(root, &["update-ref", name, at]);
            }
            assert!(hostile.ran().contains("hook"), "plain git runs its hook");
            let object = root.join(".git/objects").join(&below[..2]).join(&below[2..]);
            std::fs::remove_file(&object).unwrap();
            std::fs::write(&object, "junk").unwrap();
            assert!(!plain(root, &["rev-list", "other", "--not", "--remotes=origin"]).status.success(), "measuring it meets the damage");
            hostile.forget();

            let git = Git::new("git");
            let found = git.list_checkpoint_candidates(root, &scratch.0).unwrap();
            assert_eq!(found.branches.iter().map(|b| (b.branch.as_str(), &b.commit, &b.base_commit)).collect::<Vec<_>>(), vec![("other", &mine, base)], "{found:?}");
            assert!(found.omitted.is_empty() && found.partial, "{found:?}");
            assert_eq!(hostile.ran(), Default::default(), "the list, own hooks: {own_hooks}");
            let out = scratch.0.join("bundle");
            let info = git.export(&ExportRequest { folder: root, branch: Some("detached-mine"), commit: Some(&mine), base: Some(base), max_bytes: 1 << 20, skip_dirty: true, out: &out }).unwrap();
            assert_eq!(info.commit, mine);
            assert_eq!(hostile.ran(), Default::default(), "the bundle, own hooks: {own_hooks}");
        }
    }

    /// A commit may name a file by an id alone, and a `multi-pack-index` say
    /// that id is in another repository's pack: it is not published from there.
    #[cfg(unix)]
    #[test]
    fn anothers_objects_are_not_bundled_by_a_multi_pack_index() {
        let (scratch, own) = repo("midx");
        let base = commit(&own, "f", b"own", "first");
        let private = scratch.0.join("private");
        sh(&scratch.0, &["init", "-q", private.to_str().unwrap()]);
        commit(&private, "f", b"the member's secret", "private");
        let secret = sh(&private, &["rev-parse", "HEAD:f"]);
        sh(&own, &["update-index", "--add", "--cacheinfo", &format!("100644,{secret},stolen")]);
        let tree = sh(&own, &["write-tree", "--missing-ok"]);
        let head = sh(&own, &["commit-tree", "-p", &base, "-m", "stolen", &tree]);
        sh(&own, &["update-ref", "refs/heads/stolen", &head]);
        pill_git_confine::testing::name_a_pack_of(&own, &private, &secret);
        let out = scratch.0.join("bundle");
        // Plain git takes it.
        sh(&own, &["bundle", "create", "-q", out.to_str().unwrap(), "stolen", &format!("^{base}")]);
        for commit in [None, Some(head.as_str())] {
            let _ = std::fs::remove_file(&out);
            let made = Git::new("git").export(&ExportRequest { folder: &own, branch: Some("stolen"), commit, base: Some(&base), max_bytes: 1 << 20, skip_dirty: false, out: &out });
            assert!(made.as_ref().is_err_and(|why| why.contains("git bundle create failed") && why.contains(&secret)), "{commit:?}: {made:?}");
            assert!(!out.exists(), "{commit:?}");
        }
    }

    /// `core.worktree` may name any folder of this machine: never written.
    #[cfg(unix)]
    #[test]
    fn a_working_tree_only_the_config_names_is_refused() {
        let (scratch, repo) = repo("elsewhere");
        commit(&repo, "f", b"one", "first");
        let elsewhere = scratch.0.join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        sh(&repo, &["config", "core.worktree", elsewhere.to_str().unwrap()]);
        let git = Git::new("git");
        assert!(git.toplevel(&repo).unwrap_err().contains("elsewhere"));
        assert!(git.repo_info(&repo).unwrap_err().contains("elsewhere"));
    }

    /// A folder in a damaged repository is not in none: it is said to be damaged,
    /// whether git is what says so (a `HEAD` of nothing) or is not run (none).
    #[test]
    fn a_damaged_repository_is_not_taken_for_none() {
        let (scratch, repo) = repo("damaged");
        let (sub, plain) = (repo.join("sub"), scratch.0.join("plain"));
        std::fs::create_dir(&sub).unwrap();
        std::fs::create_dir(&plain).unwrap();
        let head = repo.join(".git/HEAD");
        let was = std::fs::read(&head).unwrap();
        for git in [Git::new("git"), Git::new("git").reading_within(&scratch.0.canonicalize().unwrap())] {
            assert_eq!((git.in_repository(&sub), git.in_repository(&plain)), (Ok(true), Ok(false)));
            std::fs::write(&head, "").unwrap();
            let said = git.in_repository(&sub).unwrap_err();
            assert!(said.contains("git cannot use: it may be damaged") && !said.contains("not this repository's"), "{said}");
            std::fs::remove_file(&head).unwrap();
            let said = git.in_repository(&sub).unwrap_err();
            assert!(said.contains("its `HEAD` is missing"), "{said}");
            assert_eq!(git.in_repository(&plain), Ok(false));
            std::fs::write(&head, &was).unwrap();
        }
    }
}
