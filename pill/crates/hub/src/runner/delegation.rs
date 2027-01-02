//! Delegated work, watched by the hub without a token spent (HC-O1).
//!
//! - The orphaned-claim watchdog: an open item claimed by a thread at rest
//!   with nothing that will run it (the record's one rule: no message
//!   queued, no turn, no wait on helpers or a peer, no background work, not
//!   snoozed, and no open ask, pending wake, live job, board watch or board
//!   schedule) whose thread never ran is started: it is sent a kickoff,
//!   once per claim. Idle time counts from its claim, the claim's own last
//!   word (a renewal) and the hub's start, whichever is latest: a hub that
//!   starts again never kicks everything at once. A claim whose thread
//!   already ran is never let go by the watchdog while its lease is live:
//!   a worker resting between turns (or across a session rotation) keeps
//!   it until it closes or releases it, its lease lapses (the record's to
//!   let go) or a check-in reclaims it.
//! - The settlement probe: when the turn of a thread its parent (or the
//!   thread that started it) may wait on ends, what it verifiably left
//!   behind is kept on its row (`hub.delegation` `settled`) before the
//!   turn's end is told, so a report says it, now or when the parent joins
//!   it later: the files its turn edited (from the tool and structured
//!   input of its transcript's file-editing actions, and any `changes`
//!   entry), and, only for a thread that ran on the hub's own machine
//!   outside any Isolated VM or sandbox, its working folder's Git state,
//!   read by one hardened `git status` that runs no hook, filter or file
//!   watcher of the repository's. No Git repository is never an error:
//!   `git` is simply none. The probe runs off the runner's loop, within a
//!   hard deadline ([`PROBE_DEADLINE`]): that thread's marks wait behind
//!   it, in order, and are always let go.
//! - Blocked threads and timed-out waits: an ask that holds up a thread a
//!   parent waits on to be woken on a block (a blocking ask, or its
//!   harness's own), and a wait's `timeout_ms` running out, are told to the
//!   record (`hub.delegation`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::process::Stdio;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use pill_proto::command::{Delegation, DelegationNote, ThreadText};
use pill_proto::targets::{ExecTarget, TargetKind};
use pill_proto::transcript::{ActionState, EntryBody};
use pill_proto::waited_parent_of;
use pill_proto::wire::{EntryFrame, TurnMark};
use pill_proto::{
    Ask, AskFrom, AskState, Command, Event, EventKind, GitSettlementFacts, Item, Millis, NodeId, Output, Place, Project, ProjectRole, Role, RowKind, Scope, SettlementFacts, Thread, ThreadId, ThreadState, Where, Workspace,
    SETTLEMENT_FILES_MOST, WORKSPACE_KEY,
};
use pill_record::{SqliteStore, StoreError};
use serde_json::Value;

use super::lifecycle::{end_accounted, mark_matches_turn};
use super::{Msg, Runner};

/// How often claimed items are looked over for orphans, unless
/// `PILL_ORPHAN_CLAIM_SWEEP_MS` says otherwise.
pub const ORPHAN_CLAIM_SWEEP_EVERY: Duration = Duration::from_secs(15);
/// How long a claim's thread that never ran may sit at rest before it is
/// started (`PILL_ORPHAN_CLAIM_GRACE_MS`): long enough for the thread that
/// made it to start it itself.
pub const ORPHAN_CLAIM_GRACE: Duration = Duration::from_secs(120);
/// The longest a claim's thread that never ran is held back from its
/// kickoff while its starter still runs the turn that made the claim
/// (`PILL_ORPHAN_CLAIM_RELEASE_MS`): a starter whose turn never ends never
/// keeps it from starting. No claim is ever released by the watchdog.
pub const ORPHAN_CLAIM_RELEASE_GRACE: Duration = Duration::from_secs(300);
/// The longest each Git call of the probe may take before it is given up.
pub const GIT_PROBE_TIMEOUT: Duration = Duration::from_millis(1_500);
/// The longest a turn-end probe may take, whatever it waits on (the
/// transcript's read, Git, a task that hangs, panics or is cancelled):
/// past it the turn's end is handled with no facts.
pub const PROBE_DEADLINE: Duration = Duration::from_secs(10);
/// The most pieces of a turn read back for the files it changed.
const TURN_PIECES_MOST: usize = 2_000;

/// A command id prefix of the watchdog's kickoffs: one per claim epoch.
pub const ORPHAN_KICK: &str = "orphan-kick:";

/// What the delegation watch is due to do ([`Msg::Delegation`]).
pub enum Due {
    /// Look over claimed items (and, the first time, waits that time out).
    Sweep { first: bool },
    /// A parent's wait on its threads may have timed out.
    WaitTimeout { thread: ThreadId },
    /// A turn's settlement probe is done: its facts kept, its end mark is
    /// handled, then whatever marks of that thread waited behind it.
    Probed(Box<Probed>),
}

/// A turn's settlement probe, done ([`Due::Probed`]).
pub struct Probed {
    thread: ThreadId,
    seq: u64,
    mark: TurnMark,
    facts: Option<(pill_proto::TurnId, SettlementFacts)>,
}

/// The watch's timings, as the hub's environment sets them.
#[derive(Clone, Copy, Debug)]
pub struct Knobs {
    pub sweep_every: Duration,
    pub grace: Duration,
    /// The cap on holding a kickoff back while its starter runs the turn
    /// that made the claim ([`ORPHAN_CLAIM_RELEASE_GRACE`]).
    pub release_grace: Duration,
}

fn ms_from_env(name: &str, default: Duration) -> Duration {
    std::env::var(name).ok().and_then(|v| v.trim().parse::<u64>().ok()).map_or(default, Duration::from_millis)
}

/// The watch's timings: the defaults, or what `PILL_ORPHAN_CLAIM_*_MS` say.
pub fn knobs() -> Knobs {
    static KNOBS: OnceLock<Knobs> = OnceLock::new();
    *KNOBS.get_or_init(|| Knobs {
        sweep_every: ms_from_env("PILL_ORPHAN_CLAIM_SWEEP_MS", ORPHAN_CLAIM_SWEEP_EVERY).max(Duration::from_millis(50)),
        grace: ms_from_env("PILL_ORPHAN_CLAIM_GRACE_MS", ORPHAN_CLAIM_GRACE),
        release_grace: ms_from_env("PILL_ORPHAN_CLAIM_RELEASE_MS", ORPHAN_CLAIM_RELEASE_GRACE),
    })
}

/// A runner's own state of the watch, kept beside it (the runner's fields
/// are made where the hub starts): when it started, and the threads whose
/// turn-end probe runs now, each with the marks that came behind it.
#[derive(Default)]
struct Watch {
    started_at: Millis,
    held: HashMap<ThreadId, Vec<(u64, TurnMark)>>,
}

fn watches() -> &'static Mutex<HashMap<usize, Watch>> {
    static WATCHES: OnceLock<Mutex<HashMap<usize, Watch>>> = OnceLock::new();
    WATCHES.get_or_init(Default::default)
}

/// What the watchdog does with a claim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Orphan {
    /// Its thread never ran: start it.
    Kick,
}

/// What the watchdog does with `item`'s claim held by `thread` at `now`,
/// before the other rows that may wake the thread are read (an open ask, a
/// wake, a job, a board watch or schedule: `SqliteStore::thread_live_wait`).
/// A thread that already ran (`last_turn`) keeps its live claim
/// (`lease_until` ahead of `now`) however long it rests: between turns,
/// across a session rotation, or after its background work ends. Only its
/// lease lapsing (the record's to let go), its own release or close, or a
/// check-in's reclaim ends it, never the watchdog. A thread that never ran
/// is kicked once idle `grace`, idle time counting from the latest of its
/// claim, the claim's own last word (a renewal) and `started_at`, the
/// hub's start, its fresh window aside, though not while `starter` (the
/// thread that made it, [`waited_parent_of`]) still runs the turn it was
/// claimed in (that turn may yet start it itself), and that for no longer
/// than `release_grace`: a starter whose turn never ends never keeps it
/// from starting. None: leave it be.
pub fn orphan_of(item: &Item, thread: &Thread, starter: Option<&Thread>, now: Millis, started_at: Millis, knobs: &Knobs) -> Option<Orphan> {
    if item.state != pill_proto::ItemState::Open || item.open_waits().next().is_some() {
        return None;
    }
    let claim = item.claim.as_ref().filter(|claim| claim.thread == thread.id && claim.lease_until > now)?;
    if !thread.rests(now) {
        return None;
    }
    // It ran: its live claim is its own until its lease lapses.
    if thread.last_turn.is_some() {
        return None;
    }
    let claimed_at = claim.claimed_at?;
    let quiet_since = [Some(claimed_at), claim.active_at, Some(started_at)].into_iter().flatten().max().unwrap_or(claimed_at);
    let quiet = now - quiet_since;
    if quiet < knobs.release_grace.as_millis() as Millis && starter.is_some_and(|starter| in_creating_turn(starter, claimed_at)) {
        return None;
    }
    (quiet >= knobs.grace.as_millis() as Millis).then_some(Orphan::Kick)
}

/// Whether `starter` still runs the turn a claim made at `claimed_at` came
/// in: a turn runs, and none of its turns ended since the claim. Once that
/// turn ends, a later one of its own never holds the kickoff back.
pub fn in_creating_turn(starter: &Thread, claimed_at: Millis) -> bool {
    starter.state == ThreadState::Running && starter.turn.is_some() && starter.last_turn.as_ref().is_none_or(|last| last.at <= claimed_at)
}

/// Where a thread runs now: its own target, else its role's, else its
/// project's, else the workspace's (the record's `targets::effective_target`
/// as rows read).
pub fn effective_target(thread: &Thread, role: Option<&Role>, project: Option<&Project>, workspace: Option<&Workspace>) -> Option<ExecTarget> {
    pill_proto::targets::effective_for_role(thread.target.as_ref(), role.and_then(|r| r.target.as_ref()), project.and_then(|p| p.target.as_ref()), workspace.and_then(|w| w.default_target.as_ref()))
}

/// Whether the hub may read a thread's working folder itself: the thread
/// runs outside any Isolated VM or sandbox (its effective target), and its
/// turn ran on the hub's own machine (`ran_on` one of `local`, or its place
/// is here). Anything else is never probed: a confined thread's folder is
/// its, and a folder of another machine is not this one's.
pub fn may_probe_folder(effective: Option<&ExecTarget>, ran_on: Option<&NodeId>, place_here: bool, local: &[NodeId]) -> bool {
    if effective.is_some_and(|t| matches!(t.kind(), TargetKind::Vm | TargetKind::Sandbox)) {
        return false;
    }
    if let Some(ExecTarget::Node { node }) = effective {
        if !local.contains(node) {
            return false;
        }
    }
    ran_on.is_some_and(|node| local.contains(node)) || (ran_on.is_none() && place_here)
}

/// The tools that change files, by the canonical id a node gives an
/// action (`tool_id`): the engine's own (`write_file`, `edit_file`,
/// `apply_patch`, whatever harness called them), and the names harnesses
/// call theirs by when the engine passes them on as they are (Claude
/// Code's `MultiEdit` and `NotebookEdit`, Antigravity's
/// `replace_file_content`, an editor tool's `str_replace_editor`). Never
/// an MCP tool (`mcp:<server>:<tool>`): one called `delete_file` or
/// `write_file` may change a file elsewhere (a GitHub repository), not in
/// the thread's folder. Nothing else: a Pill action narrated as an edit
/// (`Updated deliverable`, `Updated dependencies`) is no file's.
const FILE_TOOLS: &[&str] = &[
    "write_file",
    "edit_file",
    "apply_patch",
    "multi_edit",
    "create_file",
    "delete_file",
    "write_to_file",
    "replace_file_content",
    "multi_replace_file_content",
    "str_replace_editor",
    "str_replace_based_edit_tool",
    "search_replace",
    "Write",
    "Edit",
    "MultiEdit",
    "NotebookEdit",
];

/// The engine's kinds of call that change files, as the call an action's
/// detail keeps says them (`kind`), for a node that gave no `tool_id`.
const FILE_KINDS: &[&str] = &["writeFile", "editFile", "applyPatch"];

/// The keys a tool's input names the file it changes by.
const PATH_KEYS: &[&str] = &["path", "file_path", "filePath", "filepath", "target_file", "TargetFile", "targetFile", "notebook_path", "absolute_path", "AbsolutePath"];

/// The keys a tool's input names several files by.
const PATHS_KEYS: &[&str] = &["paths", "files", "file_paths", "filePaths"];

/// The keys a patch tool's input carries its patch in (`zeron_proto`'s
/// `patch_input_files` reads the same).
const PATCH_KEYS: &[&str] = &["patch", "patchText", "patch_text", "input", "diff"];

/// Whether an action's tool changes files: by its `tool_id`, else by the
/// kind of call its detail keeps.
fn edits_files(tool_id: Option<&str>, kind: Option<&str>) -> bool {
    match tool_id {
        Some(id) => !id.starts_with("mcp:") && FILE_TOOLS.contains(&id),
        None => kind.is_some_and(|kind| FILE_KINDS.contains(&kind)),
    }
}

/// The files a file-changing call names, as it was called (an action's
/// detail `input`: the engine's call, its tool's own input under `input`
/// for a tool it passes on): its path, its paths, or the files a patch it
/// carries adds, updates, deletes or moves to. An editor tool's call that
/// only views a file names none.
fn files_of_call(call: &Value) -> Vec<String> {
    if only_views(call) {
        return Vec::new();
    }
    let inner = call.get("input").filter(|input| input.is_object());
    let mut files: Vec<String> = Vec::new();
    for input in [Some(call), inner].into_iter().flatten() {
        for key in PATH_KEYS {
            if let Some(path) = input.get(*key).and_then(Value::as_str) {
                files.push(path.to_owned());
            }
        }
        for key in PATHS_KEYS {
            if let Some(paths) = input.get(*key).and_then(Value::as_array) {
                files.extend(paths.iter().filter_map(|path| path.as_str().or_else(|| path.get("path").and_then(Value::as_str))).map(str::to_owned));
            }
        }
        for key in PATCH_KEYS {
            if let Some(patch) = input.get(*key).and_then(Value::as_str) {
                files.extend(patch_files(patch));
            }
        }
    }
    files
}

/// Whether a call only views a file (an editor tool's `view`), itself or
/// in the input it passes on.
fn only_views(call: &Value) -> bool {
    let inner = call.get("input").filter(|input| input.is_object());
    [Some(call), inner].into_iter().flatten().any(|input| input.get("command").and_then(Value::as_str) == Some("view"))
}

/// The files a patch's text changes, each once in the order it names them:
/// the same reading, rules and fixtures as `crates/proto/src/agent.rs`
/// `patch_files` (the node's) and `pill/client/app/src/thread/actionFile.ts`
/// `patchFiles` (the app's), kept apart so this workspace takes no
/// dependency on `zeron-proto`; change all three together.
///
/// A patch in the `apply_patch` form names them on its `*** Add File:`,
/// `*** Update File:`, `*** Delete File:` and `*** Move to:` lines, and only
/// those (a `+++` line inside it is its text, a header with no file names
/// none); one with none of those is read as a unified diff: each `+++` line's
/// file (its `b/` dropped, cut at a tab), or for a file it deletes
/// (`+++ /dev/null`) the `---` line's before it (its `a/` dropped).
///
/// A hunk's body is counted by its header (`@@ -1,3 +1,4 @@`), so a line it
/// removes or adds that starts `-- ` or `++ ` is never read as a file. A blank
/// line in a body is a context line whose space was trimmed. A body ends
/// early, its header overcounting, at any other line, at a `-` or `+` line it
/// has no room left for, and at a `---`, `+++`, `@@ -` run of lines unless that
/// run is exactly the one removed and one added line it still owes before its
/// next hunk and its two lines name different files (neither `/dev/null`). A
/// `---`, `+++` pair naming one file (or one side `/dev/null`) with `a/` and
/// `b/` prefixes ends a body even with no hunk header after it (a bare `@@`, or
/// a truncated patch); one without those prefixes (`--- x ` / `+++ x`) stays its
/// text.
pub fn patch_files(patch: &str) -> Vec<String> {
    const HEADS: [&str; 4] = ["*** Add File:", "*** Update File:", "*** Delete File:", "*** Move to:"];
    const NULL: &str = "/dev/null";
    let mut files: Vec<String> = Vec::new();
    let mut keep = |file: &str| {
        let file = file.trim();
        if !file.is_empty() && file != NULL && !files.iter().any(|kept| kept == file) {
            files.push(file.to_owned());
        }
    };
    let heads: Vec<&str> = patch.lines().filter_map(|line| HEADS.iter().find_map(|head| line.trim_end().strip_prefix(head))).collect();
    if !heads.is_empty() {
        heads.into_iter().for_each(&mut keep);
        return files;
    }
    // A unified diff's file name ends at a tab (a timestamp may follow).
    let head = |rest: &str| rest.split('\t').next().unwrap_or_default().trim().to_owned();
    let name = |rest: &str, prefix: &str| {
        let rest = head(rest);
        rest.strip_prefix(prefix).map(str::to_owned).unwrap_or(rest)
    };
    let lines: Vec<&str> = patch.lines().collect();
    let mut before: Option<String> = None;
    // The lines of before (`old`) and after (`new`) the open hunk still owes.
    let (mut old, mut new) = (0usize, 0usize);
    for (at, line) in lines.iter().copied().enumerate() {
        if old > 0 || new > 0 {
            let next_file = line.strip_prefix("--- ").zip(lines.get(at + 1).and_then(|l| l.strip_prefix("+++ "))).is_some_and(|(a_rest, b_rest)| {
                let (a_head, b_head) = (head(a_rest), head(b_rest));
                let (a, b) = (name(a_rest, "a/"), name(b_rest, "b/"));
                // Both name one file, or one side is the file added or deleted.
                let same_or_null = !a.is_empty() && !b.is_empty() && (a != NULL || b != NULL) && (a == b || a == NULL || b == NULL);
                let ab_prefixed = (a_head.starts_with("a/") || a == NULL) && (b_head.starts_with("b/") || b == NULL);
                let has_hunk = lines.get(at + 2).is_some_and(|l| hunk_counts(l).is_some());
                (has_hunk && ((old, new) != (1, 1) || same_or_null)) || (same_or_null && ab_prefixed)
            });
            match line.as_bytes().first() {
                _ if next_file => {}
                None | Some(b' ') => {
                    old = old.saturating_sub(1);
                    new = new.saturating_sub(1);
                    continue;
                }
                Some(b'-') if old > 0 => {
                    old -= 1;
                    continue;
                }
                Some(b'+') if new > 0 => {
                    new -= 1;
                    continue;
                }
                Some(b'\\') => continue,
                _ => {}
            }
            // The hunk ends early: read this line as a header.
            (old, new) = (0, 0);
        }
        if let Some(counts) = hunk_counts(line) {
            (old, new) = counts;
        } else if let Some(rest) = line.strip_prefix("--- ") {
            before = Some(name(rest, "a/"));
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            let after = name(rest, "b/");
            match before.take() {
                Some(deleted) if after == NULL => keep(&deleted),
                _ => keep(&after),
            }
        }
    }
    files
}

/// A unified diff hunk header's (`@@ -1,3 +1,4 @@`) counts of before and
/// after lines its body holds, an unsaid count being one; `None` for any
/// other line. The same as `crates/proto/src/agent.rs` `hunk_counts`.
fn hunk_counts(line: &str) -> Option<(usize, usize)> {
    let count = |range: &str| {
        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        (digits(start) && digits(count)).then(|| count.parse().ok()).flatten()
    };
    let (old, rest) = line.strip_prefix("@@ -")?.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    Some((count(old)?, count(new)?))
}

/// The files one finished action changed, by its tool (`tool_id`) and
/// every input its call was given in its block (`inputs`, oldest first):
/// the newest says what the call is ([`FILE_TOOLS`], else its kind), and
/// the paths of every one count. None for a call that only views a file,
/// nor for any other tool (a shell command's are [`exec_written_paths`]).
/// As given, unsorted and possibly repeated.
pub fn action_changed_files(tool_id: Option<&str>, inputs: &[&Value]) -> Vec<String> {
    let calls: Vec<CallSummary> = inputs.iter().map(|input| CallSummary::of(input)).collect();
    summary_changed_files(tool_id, &calls)
}

/// [`action_changed_files`], of the calls as [`CallSummary::of`] keeps
/// them: what is read of a call to know the files it changed, without the
/// call itself (a file's whole content, an edit's old and new text).
pub fn summary_changed_files(tool_id: Option<&str>, calls: &[CallSummary]) -> Vec<String> {
    let newest = calls.last();
    if !edits_files(tool_id, newest.and_then(|call| call.kind.as_deref())) || newest.is_some_and(|call| call.only_views) {
        return Vec::new();
    }
    calls.iter().flat_map(|call| call.files.iter().cloned()).collect()
}

/// The longest kind of call a [`CallSummary`] keeps; a longer one is no
/// kind the hub knows.
const CALL_KIND_MOST: usize = 64;

/// What is read of one call an action was given ([`action_changed_files`],
/// [`exec_written_paths`]), kept in place of the call: its kind, whether it
/// only views a file, the files it names ([`files_of_call`]) and, for a
/// shell command, the command. A file's content or an edit's text is never
/// kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallSummary {
    pub kind: Option<String>,
    pub only_views: bool,
    pub files: Vec<String>,
    /// Its `command` (or the `command` of the input it passes on), as one
    /// line, or as words each quoted so it reads back as it was split.
    pub command: Option<String>,
}

impl CallSummary {
    pub fn of(call: &Value) -> CallSummary {
        CallSummary {
            kind: call.get("kind").and_then(Value::as_str).filter(|kind| kind.len() <= CALL_KIND_MOST).map(str::to_owned),
            only_views: only_views(call),
            files: files_of_call(call),
            command: command_of(call),
        }
    }

    /// Kept as a node's reader keeps it while its action runs: at most
    /// `files_most` files of at most [`PATH_MOST`] bytes each, and a command
    /// only when `wants_command` and it is no longer than
    /// [`EXEC_COMMAND_MOST`] (a longer one names nothing).
    pub fn of_bounded(call: &Value, files_most: usize, wants_command: bool) -> CallSummary {
        let mut kept = CallSummary {
            kind: call.get("kind").and_then(Value::as_str).filter(|kind| kind.len() <= CALL_KIND_MOST).map(str::to_owned),
            only_views: only_views(call),
            files: Vec::new(),
            command: None,
        };
        for file in files_of_call(call) {
            if kept.files.len() >= files_most {
                break;
            }
            if file.len() <= PATH_MOST {
                kept.files.push(file);
            }
        }
        if wants_command {
            kept.command = command_of(call).filter(|command| command.len() <= EXEC_COMMAND_MOST);
        }
        kept
    }

    /// About how many bytes it holds.
    pub fn bytes(&self) -> usize {
        std::mem::size_of::<CallSummary>() + self.kind.as_ref().map_or(0, String::len) + self.files.iter().map(|file| file.len() + std::mem::size_of::<String>()).sum::<usize>() + self.command.as_ref().map_or(0, String::len)
    }
}

/// The longest path a [`CallSummary`] kept by a node's reader holds.
pub const PATH_MOST: usize = 4_096;

/// The shell command a call was given: its `command` (or the `command` of
/// the input it passes on), as one line or as words (each quoted, so it
/// reads back as it was split).
fn command_of(call: &Value) -> Option<String> {
    let inner = call.get("input").filter(|inner| inner.is_object());
    let command = [Some(call), inner].into_iter().flatten().find_map(|input| input.get("command"))?;
    match command {
        Value::String(line) => Some(line.clone()),
        Value::Array(words) => {
            let words: Vec<String> = words.iter().map(|word| word.as_str().map(|word| format!("'{}'", word.replace('\'', "'\\''")))).collect::<Option<_>>()?;
            (!words.is_empty()).then(|| words.join(" "))
        }
        _ => None,
    }
}

/// A path as a report says it: relative to the thread's working folder
/// when it lies in it, else as it was given.
fn said_path(path: &str, folder: Option<&Path>) -> Option<String> {
    let path = path.trim();
    if path.is_empty() {
        return None;
    }
    let relative = folder.and_then(|folder| Path::new(path).strip_prefix(folder).ok()).map(|rest| rest.to_string_lossy().into_owned()).filter(|rest| !rest.is_empty());
    Some(relative.unwrap_or_else(|| path.to_owned()))
}

/// The files a turn changed, from its transcript's pieces up to its end
/// (`pieces`, lowest first, each action with the detail kept beside it):
/// every finished action after its start mark whose tool changes files
/// ([`FILE_TOOLS`]), by the paths its call named, and every `changes`
/// entry; each path
/// once, in order, relative to `folder` when it lies in it. Never read
/// from the action's label: a label shortens paths and says Pill's own
/// actions with edit verbs. Past [`SETTLEMENT_FILES_MOST`] counted.
pub fn changed_files(pieces: &[EntryFrame], folder: Option<&Path>) -> (Vec<String>, usize) {
    let mut turn: Vec<&EntryFrame> = Vec::new();
    for piece in pieces.iter().rev() {
        if matches!(piece.turn, Some(TurnMark::Started { .. })) {
            break;
        }
        turn.push(piece);
    }
    turn.reverse();
    // What each action was given, by its block, oldest first: a call said
    // again (a harness that types it anew as it learns more, as an ACP
    // agent's placeholder edit becomes an edit of a named file) carries
    // what it is given each time. The newest says what the call is; the
    // paths of every one count.
    let mut calls: HashMap<u64, Vec<&Value>> = HashMap::new();
    for piece in &turn {
        if let Some(input) = piece.detail.as_ref().and_then(|detail| detail.input.as_ref()) {
            calls.entry(piece.block).or_default().push(input);
        }
    }
    let mut files: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut add = |path: &str| {
        if let Some(path) = said_path(path, folder) {
            if seen.insert(path.clone()) {
                files.push(path);
            }
        }
    };
    for piece in turn {
        match &piece.entry {
            Some(EntryBody::Changes { files: changed, .. }) => changed.iter().for_each(|file| add(&file.path)),
            Some(EntryBody::Action { state: ActionState::Done, tool_id, .. }) => {
                let given = calls.get(&piece.block).map(Vec::as_slice).unwrap_or_default();
                action_changed_files(tool_id.as_deref(), given).iter().for_each(|path| add(path));
            }
            _ => {}
        }
    }
    let more = files.len().saturating_sub(SETTLEMENT_FILES_MOST);
    files.truncate(SETTLEMENT_FILES_MOST);
    (files, more)
}

// ------------------------------------------- what a shell command wrote

/// The most paths [`exec_written_paths`] gives for one command.
const EXEC_PATHS_MOST: usize = 64;

/// The longest command [`exec_written_paths`] reads (64 KiB): a longer one
/// names nothing, so reading it stays quick on a node's reader.
pub const EXEC_COMMAND_MOST: usize = 64 * 1024;

/// The longest inline script [`exec_written_paths`] reads (64 KiB).
const SCRIPT_MOST: usize = 64 * 1024;

/// How deep [`exec_written_paths`] reads shells' `-c` scripts inside a
/// command (`bash -lc '…'`).
const EXEC_NESTING_MOST: usize = 4;

/// How many calls of one head (`open(`) a script is read for, how far into
/// each, and how many of its arguments: only short literals are ever used,
/// so a script full of unclosed calls is read in linear time.
const CALLS_MOST: usize = 64;
const CALL_READ_MOST: usize = 4_096;
const CALL_ARGS_MOST: usize = 8;

/// What a call in an inline script that writes is written with: a write
/// call, or a mode that opens a file to write.
const SCRIPT_WRITES: &[&str] = &[
    "write_text",
    "write_bytes",
    "writeFile",
    "writeFileSync",
    "appendFile",
    "appendFileSync",
    "createWriteStream",
    "json.dump(",
    ".write(",
    "File.write",
    "os.replace",
    "os.rename",
    "fs.rename",
    "fs.renameSync",
    "shutil.move",
];

/// The modes that open a file to write, quoted as a script says them.
const WRITE_MODES: &[&str] = &["w", "w+", "wb", "wb+", "a", "a+", "ab", "r+", "rb+", "x", "xb"];

/// The files a shell command (an `exec` action's `command`) writes, as far
/// as the command itself says: an output redirect's target (`>`, `>>`,
/// `>|`, `1>`, `1>>`, `&>`, `&>>`, never a device nor another stream, nor
/// a comparison in `[[ … ]]`), `tee`'s files, the files `sed -i` and
/// `perl -i` edit in place, where `cp` and `mv` copy or move to, the files
/// a patch given to `apply_patch` names, and, for an inline `python`,
/// `node`, `ruby` or `perl` script (`-c`/`-e`, or a here-document), the
/// files it plainly writes, only when it says it writes (a write call or a
/// write mode). A shell's `-c` script is read as a command of its own. A
/// relative path after `cd <absolute folder>` (through `&&`, `;` or a new
/// line, within its subshell) is given under that folder only; with no
/// folder known, as it was written. A variable the command itself set to
/// one plain value first (`f=/docs/a.md; sed -i … "$f"`, `$f` or `${f}`) is
/// that value ([`Vars`]); any other word the shell would expand (`$`, a
/// backquote, `*`, `?`) names nothing. A command that only reads (`cat`,
/// `grep`, `jq . a.json`, `git diff`) gives none, and so does one longer
/// than [`EXEC_COMMAND_MOST`]. Each path once, in order, at most
/// [`EXEC_PATHS_MOST`].
pub fn exec_written_paths(command: &str) -> Vec<String> {
    // No shell can be given a NUL, which marks a variable here ([`VAR`]).
    if command.len() > EXEC_COMMAND_MOST || command.contains(VAR) {
        return Vec::new();
    }
    let mut out = ExecWrites::default();
    written_by(command, None, 0, &mut out);
    out.paths
}

#[derive(Default)]
struct ExecWrites {
    paths: Vec<String>,
    seen: HashSet<String>,
    /// The bytes of variables' values read so far, at most
    /// [`EXEC_COMMAND_MOST`]: past it a variable is unknown, so reading a
    /// command stays linear in its length.
    expanded: usize,
}

impl ExecWrites {
    fn push(&mut self, path: String) {
        if self.paths.len() < EXEC_PATHS_MOST && self.seen.insert(path.clone()) {
            self.paths.push(path);
        }
    }

    /// A target as the command named it: under `cwd` when it is relative
    /// and the folder is known, else as written. None past [`PATH_MOST`]
    /// bytes, nor one under a home folder (`~`) the hub cannot know.
    fn target(&mut self, target: &str, cwd: Option<&str>) {
        let target = target.trim();
        if target.is_empty() || target == "-" || target.len() > PATH_MOST || target.starts_with("/dev/") || target.starts_with(['&', '~']) || target.contains(['$', '`', '*', '?']) {
            return;
        }
        if target.starts_with('/') {
            self.push(target.to_owned());
            return;
        }
        let relative = target.strip_prefix("./").unwrap_or(target);
        if relative.is_empty() {
            return;
        }
        match cwd {
            Some(dir) => {
                let dir = dir.trim_end_matches('/');
                if dir.len() + 1 + relative.len() <= PATH_MOST {
                    self.push(format!("{dir}/{relative}"));
                }
            }
            None => self.push(relative.to_owned()),
        }
    }
}

/// Stands in a lexed word for the `$` of a variable the shell would expand,
/// twice within double quotes, where its value is never split. Its name
/// always follows in braces (`$f` is lexed as `${f}`), so what a quote ended
/// (`"$f"bar`) never joins it. A `$` in single quotes or escaped stays a `$`.
const VAR: char = '\0';

/// The most variables [`Vars`] remembers.
const VARS_MOST: usize = 64;

/// What a command says a variable holds.
#[derive(Clone, PartialEq)]
enum Held {
    Is(Rc<str>),
    /// It cannot tell: read, looped over, set from another command, or set
    /// to different values on different branches.
    Unknown,
}

/// The variables a command set itself, and their values. Shared, so entering
/// a subshell copies nothing until one is set in it.
#[derive(Clone, Default)]
struct Vars {
    held: Rc<HashMap<Rc<str>, Held>>,
    /// Those it cannot tell, whatever they are set to later: the shell
    /// changes what one is given (`declare -l`, `-i`, `-n`…), or a function
    /// sets it when it is called. None of these is in `held`.
    never: Rc<HashSet<Rc<str>>>,
    /// Whether one in neither may already hold something here: in a
    /// function's body, whose caller's variables are not known.
    dim: bool,
    /// Whether nothing set from here on can be told either.
    lost: bool,
}

impl Vars {
    /// Nothing known of any variable.
    fn unknown() -> Vars {
        Vars { dim: true, ..Vars::default() }
    }

    /// The same, but for what stays so whatever is set from here on: a
    /// function's body, too, may call one that sets a variable it set.
    /// Shared, so entering many bodies copies nothing.
    fn unknown_within(&self) -> Vars {
        Vars { never: self.never.clone(), lost: self.lost, ..Vars::unknown() }
    }

    fn has(&self, name: &str) -> bool {
        self.held.contains_key(name) || self.never.contains(name)
    }

    /// Whether no other variable is remembered.
    fn full(&self) -> bool {
        self.held.len() + self.never.len() >= VARS_MOST
    }

    /// Sets `name`. `maybe`: only on some runs (after `&&` or `||`, within
    /// an `if`, a `case` or a loop), so a different value it already had
    /// leaves it unknown.
    fn set(&mut self, name: &str, value: Held, maybe: bool) {
        let had = self.held.get(name);
        if self.lost || self.never.contains(name) || (had.is_none() && self.full()) {
            return;
        }
        let differs = had.map_or(self.dim, |had| *had != value);
        let value = if maybe && differs { Held::Unknown } else { value };
        if had != Some(&value) {
            Rc::make_mut(&mut self.held).insert(Rc::from(name), value);
        }
    }

    /// `name` cannot be told from here on, whatever it is set to; nor can
    /// any other where there is no room to remember that it cannot.
    fn never(&mut self, name: &str) {
        if self.lost || self.never.contains(name) {
            return;
        }
        if self.full() && !self.held.contains_key(name) {
            self.lose();
            return;
        }
        if self.held.contains_key(name) {
            Rc::make_mut(&mut self.held).remove(name);
        }
        Rc::make_mut(&mut self.never).insert(Rc::from(name));
    }

    /// `name` holds something the command does not say.
    fn forget(&mut self, name: &str) {
        self.set(name, Held::Unknown, false);
    }

    /// The same, and as if it had not been set here, so that only what sets
    /// it later counts as setting it. Nothing can be told of any where there
    /// was no room for another: one may have been set and not remembered.
    fn undo(&mut self, name: &str) {
        self.dim = true;
        if self.held.contains_key(name) {
            if self.full() {
                self.lose();
            } else {
                Rc::make_mut(&mut self.held).remove(name);
            }
        }
    }

    fn forget_all(&mut self) {
        self.dim = true;
        if self.held.values().any(|held| matches!(held, Held::Is(_))) {
            Rc::make_mut(&mut self.held).values_mut().filter(|held| matches!(held, Held::Is(_))).for_each(|held| *held = Held::Unknown);
        }
    }

    /// Nothing can be told of any variable from here on.
    fn lose(&mut self) {
        self.forget_all();
        self.lost = true;
    }

    /// Forgets each variable `other`, which came of these, holds otherwise:
    /// whether what set it did so here depends on the shell. One it can never
    /// tell is never told here either.
    fn doubt(&mut self, other: &Vars) {
        if other.lost {
            self.lose();
        }
        if !Rc::ptr_eq(&self.never, &other.never) {
            self.dim |= other.full();
            other.never.iter().for_each(|name| self.never(name));
        }
        if !Rc::ptr_eq(&self.held, &other.held) {
            self.dim |= other.full();
            other.held.iter().filter(|(name, held)| self.held.get(*name) != Some(*held)).map(|(name, _)| name.clone()).collect::<Vec<_>>().iter().for_each(|name| self.forget(name));
        }
    }

    /// `word` with each variable it names given its value; one unknown, or
    /// whose value the shell would split, is left a `$` that names none, so
    /// what holds it names no file.
    fn expand(&self, word: &str, spent: &mut usize) -> String {
        let mut out = String::with_capacity(word.len());
        let mut rest = word;
        while let Some(at) = rest.find(VAR) {
            out.push_str(&rest[..at]);
            rest = &rest[at + VAR.len_utf8()..];
            let quoted = rest.starts_with(VAR);
            rest = rest.strip_prefix(VAR).unwrap_or(rest);
            let from = rest.strip_prefix('{').unwrap_or(rest);
            let name = &from[..name_len(from.chars())];
            let Some(after) = from[name.len()..].strip_prefix('}') else {
                // More than a name (`${f%.md}`).
                out.push('$');
                continue;
            };
            rest = after;
            let value = match self.held.get(name) {
                Some(Held::Is(value)) if *spent + value.len() <= EXEC_COMMAND_MOST => {
                    // Before it is looked through, so one refused counts too.
                    *spent += value.len();
                    Some(value).filter(|value| quoted || !value.contains(char::is_whitespace))
                }
                _ => None,
            };
            out.push_str(value.map_or("${}", |value| value));
        }
        out.push_str(rest);
        out
    }

    /// The variable `word` sets (`NAME=value`, or `NAME+=…`, whose value it
    /// then cannot tell) and what to. A value that is empty, not plain,
    /// under a home folder or longer than a path is unknown.
    fn read<'a>(&self, word: &'a str, spent: &mut usize) -> Option<(&'a str, Held)> {
        let (name, value) = assigned(word)?;
        let value = value.map(|value| self.expand(value, spent));
        let value = value.filter(|value| !value.is_empty() && value.len() <= PATH_MOST && !value.starts_with('~') && !value.contains(['$', '`']));
        Some((name, value.map_or(Held::Unknown, |value| Held::Is(Rc::from(value)))))
    }

    /// Forgets each variable an arithmetic expression that sets any names
    /// (`n=1`, `n += 2`, `n++`).
    fn count(&mut self, sum: &str) {
        let chars = sum.as_bytes();
        let sets = |(at, _): (usize, &u8)| {
            let before = |back: usize| at.checked_sub(back).map(|at| chars[at]);
            let compares = match before(1) {
                Some(b'=' | b'!') => true,
                // `<=` compares, `<<=` sets.
                Some(c @ (b'<' | b'>')) => before(2) != Some(c),
                _ => false,
            };
            !compares && chars.get(at + 1) != Some(&b'=')
        };
        if sum.contains("++") || sum.contains("--") || chars.iter().enumerate().filter(|(_, c)| **c == b'=').any(sets) {
            sum.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').filter(|name| is_name(name)).for_each(|name| self.forget(name));
        }
    }

    /// The same for each `$((…))` in `word`.
    fn count_in(&mut self, word: &str) {
        let mut rest = word;
        while let Some(at) = rest.find("$((") {
            let sum = &rest[at + 3..];
            let end = sum.find("))").unwrap_or(sum.len());
            self.count(&sum[..end]);
            rest = &sum[end..];
        }
    }
}

/// How many of `chars` a variable's name takes from the first.
fn name_len(chars: impl Iterator<Item = char>) -> usize {
    chars.take_while(|c| c.is_ascii_alphanumeric() || *c == '_').count()
}

/// Whether `word` can name a variable.
fn is_name(word: &str) -> bool {
    !word.is_empty() && name_len(word.chars()) == word.len() && !word.starts_with(|c: char| c.is_ascii_digit())
}

/// The variable a word sets (`NAME=value`) and to what; None for the value
/// where it is added to (`NAME+=value`).
fn assigned(word: &str) -> Option<(&str, Option<&str>)> {
    let (name, value) = word.split_once('=')?;
    let (name, value) = name.strip_suffix('+').map_or((name, Some(value)), |name| (name, None));
    is_name(name).then_some((name, value))
}

/// What stands between two commands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Sep {
    /// `;` or a new line.
    #[default]
    Then,
    /// `;;`, `;&` or `;;&`: an arm of a `case` ends.
    Arm,
    And,
    Or,
    Pipe,
    /// `&`.
    Apart,
}

impl Sep {
    /// Whether a `cd` or a variable set before it holds after it.
    fn carries(self) -> bool {
        matches!(self, Sep::Then | Sep::Arm | Sep::And)
    }

    /// Whether what follows runs only by how the one before it ended.
    fn may(self) -> bool {
        matches!(self, Sep::And | Sep::Or)
    }

    /// Whether what stands before it runs in a shell of its own.
    fn apart(self) -> bool {
        matches!(self, Sep::Pipe | Sep::Apart)
    }
}

/// One shell token.
#[derive(Debug)]
enum Tok {
    Word(String),
    Sep(Sep),
    /// A new line: a [`Sep::Then`], but right after what joins two commands.
    Line,
    /// A subshell's `(` and `)`: a `cd` inside holds only until it closes.
    /// A `case` pattern's `)` is a `Close` too.
    Open,
    Close,
    /// The `()` that makes the word before it a function's name.
    Defines,
    /// What an arithmetic command (`((…))`) counts.
    Sum(String),
    /// An output redirect to a file: the next word is its target.
    Out,
    /// What it is to read instead (`<`, `<<<`): the next word says.
    In,
    /// A file opened to read and write (`<>`), which the next word names,
    /// whether it is what it is to read, and whether what it prints goes there
    /// (`1<>`): neither for one on another stream (`3<>`).
    Both { stdin: bool, stdout: bool },
    /// Another redirect taking a word (`2>`, `3<`, `<&0`): skipped.
    Skip,
    /// The `<<` of a here-document, in the command it feeds, and whether that
    /// reads it: not one on another stream (`3<<`).
    Feeds { stdin: bool },
    /// The body of the first [`Tok::Feeds`] still without one, at the end of
    /// its line: after what else stands on it.
    Here(String),
}

/// Splits a command into words (quotes taken off), separators, subshells
/// and redirects, roughly as a POSIX shell does; `$(…)` and backquotes
/// stay in their word, unread. In one pass.
struct Lexer {
    chars: Vec<char>,
    at: usize,
    toks: Vec<Tok>,
    word: String,
    quoted: bool,
    heredocs: Vec<(Vec<char>, bool)>,
    /// Inside `[[ … ]]`, where `<` and `>` compare.
    in_test: bool,
    /// How many characters [`Lexer::sum`] has looked ahead through and not
    /// gone past, and how many [`Lexer::substitution`] and [`Lexer::braces`]
    /// have: apart, so many of one leave the others all of their own.
    looked_sum: usize,
    looked_sub: usize,
    looked_braces: usize,
    /// How many [`quotes_in_braces`] has, whatever it found.
    looked_index: usize,
}

impl Lexer {
    fn flush(&mut self) {
        if self.word.is_empty() && !self.quoted {
            return;
        }
        let word = std::mem::take(&mut self.word);
        let quoted = std::mem::take(&mut self.quoted);
        if !quoted {
            match word.as_str() {
                "[[" => self.in_test = true,
                "]]" => self.in_test = false,
                _ => {}
            }
        }
        self.toks.push(Tok::Word(word));
    }

    fn sep(&mut self, tok: Tok) {
        self.flush();
        self.in_test = false;
        self.toks.push(tok);
    }

    /// The stream a redirect here is for, right before it: its number (`2>`,
    /// `3<`), or the variable to hold that of a new one (`{fd}<`). No word.
    fn stream(&mut self) -> Option<String> {
        let numbered = !self.word.is_empty() && self.word.chars().all(|c| c.is_ascii_digit());
        let held = self.word.strip_prefix('{').and_then(|word| word.strip_suffix('}')).is_some_and(is_name);
        (!self.quoted && (numbered || held)).then(|| std::mem::take(&mut self.word))
    }

    /// Whether the word that follows here is `0`, the stream a command reads.
    fn stdin_next(&self) -> bool {
        let mut rest = self.chars[self.at..].iter().skip_while(|c| matches!(c, ' ' | '\t'));
        rest.next() == Some(&'0') && rest.next().is_none_or(|c| c.is_whitespace() || ";&|<>()".contains(*c))
    }

    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    /// Whether a variable's name follows a `$` here (`$f`, `${f}`).
    fn names_variable(&self) -> bool {
        self.peek(0) == Some('$') && self.peek(1).is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '{')
    }

    /// Past the variable here, marked in the word ([`VAR`]) with its name in
    /// braces. Within double quotes a `${…}` is left to be read on from its
    /// brace; outside them it is taken whole, as written, and to the end where
    /// it never closes: a `>` or a space in it is no redirect and ends no word.
    /// So a script that is itself one (`bash -c "${y:-echo x > /a.md}"`) names
    /// nothing: whether the shell runs what is in it turns on `y`.
    fn variable(&mut self, quoted: bool) {
        self.word.push(VAR);
        if quoted {
            self.word.push(VAR);
        }
        self.at += 1;
        if self.peek(0) != Some('{') {
            let end = self.at + name_len(self.chars[self.at..].iter().copied());
            self.word.push('{');
            self.word.extend(&self.chars[self.at..end]);
            self.word.push('}');
            self.at = end;
        } else if !quoted {
            let end = closing(&self.chars, self.at - 1, false, &mut self.looked_index).unwrap_or(self.chars.len());
            self.word.extend(&self.chars[self.at..end]);
            self.at = end;
        }
    }

    fn closing(&mut self, open: usize) -> Option<usize> {
        closing(&self.chars, open, true, &mut self.looked_index)
    }

    /// Past the arithmetic command that opens here (`((…))`), if one does and
    /// not a subshell in another. Looks ahead no further in all than twice
    /// the command's length, so many unclosed are still read in linear time.
    fn sum(&mut self) -> Option<usize> {
        if self.peek(1) != Some('(') || self.looked_sum > self.chars.len() {
            return None;
        }
        let inner = self.closing(self.at + 1);
        let end = inner.filter(|inner| self.chars.get(*inner) == Some(&')')).map(|inner| inner + 1);
        if end.is_none() {
            self.looked_sum += inner.unwrap_or(self.chars.len()) - self.at;
        }
        end
    }

    /// Past the `$(…)` that opens here within double quotes, whose own quotes
    /// do not end them; None where it never closes, so it is read on as text.
    /// Looks ahead no further in all than [`Lexer::sum`] does.
    fn substitution(&mut self) -> Option<usize> {
        if self.peek(0) != Some('$') || self.peek(1) != Some('(') || self.looked_sub > self.chars.len() {
            return None;
        }
        let end = self.closing(self.at + 1);
        if end.is_none() {
            self.looked_sub += self.chars.len() - self.at;
        }
        end
    }

    /// Past the `${…}` that opens here within double quotes, whose own quotes
    /// do not end them; None as for [`Lexer::substitution`].
    fn braces(&mut self) -> Option<usize> {
        if self.peek(1) != Some('{') || self.looked_braces > self.chars.len() {
            return None;
        }
        let end = self.closing(self.at);
        if end.is_none() {
            self.looked_braces += self.chars.len() - self.at;
        }
        end
    }

    /// Whether the `(` here is a function's `()`, right after its name: not
    /// an empty array (`a=()`).
    fn defines(&self) -> bool {
        let next = self.chars[self.at + 1..].iter().find(|c| !matches!(c, ' ' | '\t'));
        next == Some(&')') && !matches!(self.toks.last(), Some(Tok::Word(word)) if word.ends_with('='))
    }

    /// Each here-document waiting, from the line after the one that named
    /// it.
    fn bodies(&mut self) {
        for (delimiter, strip) in std::mem::take(&mut self.heredocs) {
            let mut body = String::new();
            while self.at < self.chars.len() {
                let end = self.chars[self.at..].iter().position(|&c| c == '\n').map_or(self.chars.len(), |n| self.at + n);
                let line = &self.chars[self.at..end];
                self.at = end + 1;
                let tabs = if strip { line.iter().take_while(|c| **c == '\t').count() } else { 0 };
                if line[tabs..] == delimiter {
                    break;
                }
                body.extend(line);
                body.push('\n');
            }
            self.toks.push(Tok::Here(body));
        }
    }

    fn lex(command: &str) -> Vec<Tok> {
        let mut lx = Lexer { chars: command.chars().collect(), at: 0, toks: Vec::new(), word: String::new(), quoted: false, heredocs: Vec::new(), in_test: false, looked_sum: 0, looked_sub: 0, looked_braces: 0, looked_index: 0 };
        while lx.at < lx.chars.len() {
            let c = lx.chars[lx.at];
            match c {
                ' ' | '\t' | '\r' => {
                    lx.flush();
                    lx.at += 1;
                }
                '\n' => {
                    lx.flush();
                    lx.at += 1;
                    lx.bodies();
                    lx.sep(Tok::Line);
                }
                ';' => {
                    let (sep, long) = match (lx.peek(1), lx.peek(2)) {
                        (Some(';'), Some('&')) => (Sep::Arm, 3),
                        (Some(';' | '&'), _) => (Sep::Arm, 2),
                        _ => (Sep::Then, 1),
                    };
                    lx.sep(Tok::Sep(sep));
                    lx.at += long;
                }
                '(' => {
                    lx.flush();
                    if let Some(end) = lx.sum() {
                        let sum = lx.chars[lx.at + 2..end - 2].iter().collect();
                        lx.toks.push(Tok::Sum(sum));
                        lx.at = end;
                    } else if lx.defines() {
                        lx.sep(Tok::Defines);
                        lx.at = lx.closing(lx.at).unwrap_or(lx.chars.len());
                    } else {
                        lx.sep(Tok::Open);
                        lx.at += 1;
                    }
                }
                ')' => {
                    lx.sep(Tok::Close);
                    lx.at += 1;
                }
                '&' => match lx.peek(1) {
                    Some('&') => {
                        lx.sep(Tok::Sep(Sep::And));
                        lx.at += 2;
                    }
                    Some('>') => {
                        lx.flush();
                        lx.toks.push(Tok::Out);
                        lx.at += if lx.peek(2) == Some('>') { 3 } else { 2 };
                    }
                    _ => {
                        lx.sep(Tok::Sep(Sep::Apart));
                        lx.at += 1;
                    }
                },
                '|' => {
                    lx.sep(Tok::Sep(if lx.peek(1) == Some('|') { Sep::Or } else { Sep::Pipe }));
                    lx.at += if matches!(lx.peek(1), Some('|' | '&')) { 2 } else { 1 };
                }
                '>' | '<' if lx.in_test => {
                    // A comparison in `[[ … ]]`: no file.
                    lx.flush();
                    lx.toks.push(Tok::Word(c.to_string()));
                    lx.at += 1;
                }
                '>' => {
                    let stream = lx.stream();
                    lx.flush();
                    lx.at += 1;
                    if matches!(lx.peek(0), Some('>' | '|')) {
                        lx.at += 1;
                    }
                    if lx.peek(0) == Some('&') {
                        // A stream copied onto another (`2>&1`, `>&2`): no file.
                        lx.at += 1;
                        let rest = lx.chars[lx.at..].iter().take_while(|c| c.is_ascii_digit() || **c == '-').count();
                        if rest > 0 {
                            lx.at += rest;
                            continue;
                        }
                    }
                    lx.toks.push(match stream.as_deref() {
                        None | Some("1") => Tok::Out,
                        // Its file is written, and what is printed is not there.
                        Some(held) if held.starts_with('{') => Tok::Both { stdin: false, stdout: false },
                        Some(_) => Tok::Skip,
                    });
                }
                '<' if lx.peek(1) == Some('(') => {
                    // A process substitution reads, and its words are its
                    // own. It is a word itself, or the end of one
                    // (`f=<(…)`), for a file the command does not name: with
                    // a `$`, as what the shell alone knows has.
                    lx.word.push_str("$<");
                    lx.at = lx.closing(lx.at + 1).unwrap_or(lx.chars.len());
                }
                '<' => {
                    let stream = lx.stream();
                    let stdin = stream.as_deref().is_none_or(|n| n == "0");
                    lx.flush();
                    if lx.peek(1) == Some('<') {
                        if lx.peek(2) == Some('<') {
                            lx.toks.push(if stdin { Tok::In } else { Tok::Skip });
                            lx.at += 3;
                        } else {
                            lx.at += 2;
                            lx.toks.push(Tok::Feeds { stdin });
                            if here(&lx.chars, &mut lx.at, &mut lx.heredocs).is_none() {
                                // Where it ends is not known, nor then what
                                // follows it.
                                lx.at = lx.chars.len();
                            }
                        }
                    } else if lx.peek(1) == Some('>') {
                        lx.toks.push(Tok::Both { stdin, stdout: stream.as_deref() == Some("1") });
                        lx.at += 2;
                    } else {
                        lx.at += 1;
                        let copies = lx.peek(0) == Some('&');
                        lx.at += usize::from(copies);
                        // `<&0` has it read what it did.
                        lx.toks.push(if stdin && !(copies && lx.stdin_next()) { Tok::In } else { Tok::Skip });
                    }
                }
                '#' if lx.word.is_empty() && !lx.quoted => {
                    while lx.at < lx.chars.len() && lx.chars[lx.at] != '\n' {
                        lx.at += 1;
                    }
                }
                '\'' => {
                    lx.quoted = true;
                    lx.at += 1;
                    while lx.at < lx.chars.len() && lx.chars[lx.at] != '\'' {
                        lx.word.push(lx.chars[lx.at]);
                        lx.at += 1;
                    }
                    lx.at += 1;
                }
                '"' => {
                    lx.quoted = true;
                    lx.at += 1;
                    // Where the `${…}` being read ends: a quote in it ends
                    // only one of its own.
                    let mut braces = lx.at;
                    while lx.at < lx.chars.len() && (lx.at < braces || lx.chars[lx.at] != '"') {
                        if lx.chars[lx.at] == '\\' && matches!(lx.peek(1), Some('"' | '\\' | '$' | '`' | '\n')) {
                            if lx.chars[lx.at + 1] != '\n' {
                                lx.word.push(lx.chars[lx.at + 1]);
                            }
                            lx.at += 2;
                            continue;
                        }
                        if lx.names_variable() {
                            if lx.at >= braces {
                                braces = lx.braces().unwrap_or(braces);
                            }
                            lx.variable(true);
                            continue;
                        }
                        // One in a `${…}` is within its end already, and
                        // may be text there (`${f%'$('}`).
                        if let Some(end) = if lx.at < braces { None } else { lx.substitution() } {
                            lx.word.extend(&lx.chars[lx.at..end]);
                            lx.at = end;
                            continue;
                        }
                        lx.word.push(lx.chars[lx.at]);
                        lx.at += 1;
                    }
                    lx.at += 1;
                }
                '\\' => {
                    if let Some(next) = lx.peek(1).filter(|next| *next != '\n') {
                        lx.word.push(next);
                    }
                    lx.at += 2;
                }
                '$' if lx.peek(1) == Some('(') => {
                    let end = lx.closing(lx.at + 1).unwrap_or(lx.chars.len());
                    let taken: String = lx.chars[lx.at..end].iter().collect();
                    lx.word.push_str(&taken);
                    lx.at = end;
                }
                '$' if lx.peek(1) == Some('\'') => {
                    lx.quoted = true;
                    lx.at += 2;
                    while lx.at < lx.chars.len() && lx.chars[lx.at] != '\'' {
                        if lx.chars[lx.at] == '\\' && lx.at + 1 < lx.chars.len() {
                            lx.word.push(match lx.chars[lx.at + 1] {
                                'n' => '\n',
                                't' => '\t',
                                other => other,
                            });
                            lx.at += 2;
                            continue;
                        }
                        lx.word.push(lx.chars[lx.at]);
                        lx.at += 1;
                    }
                    lx.at += 1;
                }
                '$' if lx.names_variable() => lx.variable(false),
                '`' => {
                    let end = lx.chars[lx.at + 1..].iter().position(|&c| c == '`').map_or(lx.chars.len(), |n| lx.at + 2 + n).min(lx.chars.len());
                    let taken: String = lx.chars[lx.at..end].iter().collect();
                    lx.word.push_str(&taken);
                    lx.at = end;
                }
                other => {
                    lx.word.push(other);
                    lx.at += 1;
                }
            }
        }
        lx.flush();
        lx.toks
    }
}

/// Past what closes the parenthesis at `open`, or the `${…}` that begins
/// there (`quoted`: in double quotes), if anything does: quotes (and a `$(…)`
/// in them, with quotes of its own), `${…}` (and backquotes in it), comments
/// and here-documents aside. All of `chars` where a here-document's end is not
/// known, or does not come. In one pass, but for what [`quotes_in_braces`] has
/// `looked` ahead through.
fn closing(chars: &[char], open: usize, quoted: bool, looked: &mut usize) -> Option<usize> {
    #[derive(Clone, Copy, PartialEq)]
    enum In {
        /// Commands, and where in `heredocs` those begin that their next
        /// line is the body of: not one waiting outside a `$(…)`. `own`:
        /// a `$(…)` or `<(…)`, past whose end none of its own waits, as one
        /// of a plain subshell's does.
        Parens { from: usize, own: bool },
        /// `((…))`, where `<<` shifts and `#` is a base.
        Sum,
        Quotes,
        /// `${…}`, where a parenthesis, `#` and `<<` are text; and whether
        /// a `'` is too ([`quotes_in_braces`]).
        Braces { plain: bool },
    }
    let mut within: Vec<In> = Vec::new();
    let mut heredocs: Vec<(Vec<char>, bool)> = Vec::new();
    // Whether a word, or a comment, may begin here.
    let mut begins = false;
    let mut at = open;
    while let Some(&c) = chars.get(at) {
        let next = chars.get(at + 1).copied();
        let now = within.last().copied();
        let began = std::mem::replace(&mut begins, matches!(c, ' ' | '\t' | '\n' | ';' | '&' | '|' | '('));
        match c {
            '\\' => {
                at += 1;
                // A line that goes on is as if it had not ended.
                begins = began && next == Some('\n');
            }
            '"' if now == Some(In::Quotes) => {
                within.pop();
            }
            '$' if next == Some('(') => {
                within.push(if chars.get(at + 2) == Some(&'(') { In::Sum } else { In::Parens { from: heredocs.len(), own: true } });
                begins = true;
                at += 1;
            }
            '$' if next == Some('{') => {
                let text = now.map_or(quoted, |now| matches!(now, In::Quotes | In::Braces { plain: true }));
                within.push(In::Braces { plain: text && !quotes_in_braces(chars, at + 2, looked) });
                at += 1;
            }
            _ if now == Some(In::Quotes) => {}
            '"' => within.push(In::Quotes),
            '$' | '\'' if now == Some(In::Braces { plain: true }) => {}
            '$' if next == Some('\'') => {
                at += 2;
                while *chars.get(at)? != '\'' {
                    at += if chars[at] == '\\' { 2 } else { 1 };
                }
            }
            '\'' => at += 1 + chars[at + 1..].iter().position(|&c| c == '\'')?,
            '`' if matches!(now, Some(In::Braces { .. })) => {
                // Commands, to the next one: a `}` among them is theirs.
                at += 1;
                while *chars.get(at)? != '`' {
                    at += if chars[at] == '\\' { 2 } else { 1 };
                }
            }
            '}' if matches!(now, Some(In::Braces { .. })) => {
                within.pop();
                if within.is_empty() {
                    return Some(at + 1);
                }
            }
            _ if matches!(now, Some(In::Braces { .. })) => {}
            '(' => {
                let before = at.checked_sub(1).map(|at| chars[at]);
                within.push(match now {
                    Some(In::Sum) => In::Sum,
                    _ if next == Some('(') || before == Some('(') => In::Sum,
                    Some(In::Parens { from, .. }) if !matches!(before, Some('<' | '>')) => In::Parens { from, own: false },
                    _ => In::Parens { from: heredocs.len(), own: true },
                });
            }
            ')' => {
                if let Some(In::Parens { from, own: true }) = within.pop() {
                    heredocs.truncate(from);
                }
                if within.is_empty() {
                    return Some(at + 1);
                }
            }
            '#' if began && matches!(now, Some(In::Parens { .. })) => {
                // To the end of its line, which is read next.
                at += chars[at..].iter().position(|&c| c == '\n')?;
                continue;
            }
            '<' if matches!(now, Some(In::Parens { .. })) && next == Some('<') => {
                at += 2;
                if chars.get(at) == Some(&'<') {
                    at += 1;
                    continue;
                }
                if here(chars, &mut at, &mut heredocs).is_none() {
                    // Nor is it known what of the rest is in here.
                    return Some(chars.len());
                }
                continue;
            }
            '\n' => {
                at += 1;
                let Some(In::Parens { from, .. }) = now else { continue };
                for (delimiter, strip) in heredocs.drain(from..) {
                    loop {
                        let line = &chars[at..];
                        let end = line.iter().position(|&c| c == '\n');
                        let line = &line[..end.unwrap_or(line.len())];
                        let tabs = if strip { line.iter().take_while(|c| **c == '\t').count() } else { 0 };
                        let after = line[tabs..].strip_prefix(&delimiter[..]);
                        if after.is_some_and(|after| after.first() == Some(&')')) {
                            // bash ends it there too, and reads the `)` on.
                            at += tabs + delimiter.len();
                            break;
                        }
                        // With no line after it, or none that could be it (a
                        // delimiter of two), all the rest is the body.
                        let Some(end) = end.filter(|_| !delimiter.contains(&'\n')) else { return Some(chars.len()) };
                        at += end + 1;
                        if after.is_some_and(<[char]>::is_empty) {
                            break;
                        }
                    }
                }
                continue;
            }
            _ => {}
        }
        at += 1;
    }
    None
}

/// Whether a `'` quotes in the `${…}` whose inside begins at `from`, itself
/// within double quotes: in a pattern (`${f%'"'}`), not in a word given in
/// place of a variable (`${f:-it's}`), of what one names (`${!f:-…}`), of one
/// of the shell's own (`${@:-…}`) or of an array's (`${a[0]:-…}`), unless no
/// end of its index is found. `looked` counts what is looked through for where
/// an index ends: past the length of `chars`, none is, so however many there
/// are they are still read in linear time.
fn quotes_in_braces(chars: &[char], from: usize, looked: &mut usize) -> bool {
    let inner = &chars[from..];
    let mut at = name_len(inner.iter().copied());
    if at == 0 {
        at = match inner.first() {
            Some('!') => 1 + name_len(inner[1..].iter().copied()),
            Some('@' | '*' | '#' | '?' | '-' | '$') => 1,
            _ => 0,
        };
    }
    if inner.get(at) == Some(&'[') {
        if *looked > chars.len() {
            return true;
        }
        // What ends each thing open in the index, itself first: a `]` in
        // another is text. A `<(…)` is one only within a `$(…)`, whose every
        // `(` counts: in the index itself it is text to bash and zsh alike,
        // and the first `]` ends the index. A `[` there opens another, as in
        // zsh, which pairs them; bash ends the index at the first `]` all the
        // same (`${a[k[]…}`). What [`closing`] would not take for text in a
        // `'…'` leaves the end unfound.
        let (from, mut ends) = (at, vec![']']);
        while let Some(&end) = ends.last() {
            at += 1;
            let Some(&c) = inner.get(at) else { break };
            match c {
                _ if c == end => _ = ends.pop(),
                '"' | '`' | '}' if end == '\'' => break,
                '$' if end == '\'' && matches!(inner.get(at + 1), Some('(' | '{')) => break,
                _ if end == '\'' => {}
                '\\' => at += 1,
                '\'' if end == '"' => {}
                '"' | '\'' | '`' => ends.push(c),
                '$' if matches!(inner.get(at + 1), Some('(' | '{')) => {
                    at += 1;
                    ends.push(if inner[at] == '(' { ')' } else { '}' });
                }
                '(' if end == ')' => ends.push(')'),
                '[' if end == ']' => ends.push(']'),
                '}' if end == ']' => break,
                _ => {}
            }
        }
        *looked += at - from;
        if !ends.is_empty() {
            return true;
        }
        at += 1;
    }
    // `${f::-1}` is a part of `f`; `${f::=…}` is zsh's, and sets it.
    !matches!(inner[at..], ['-' | '=' | '+' | '?', ..] | [':', '-' | '=' | '+' | '?', ..] | [':', ':', '=', ..])
}

/// Past the here-document's `-` and delimiter at `at`, right after its `<<`,
/// and that added to those `waiting`, with whether its lines' tabs are
/// stripped; None where [`delimiter`] gives none, or none stands there, which
/// no shell reads on from.
fn here(chars: &[char], at: &mut usize, waiting: &mut Vec<(Vec<char>, bool)>) -> Option<()> {
    let strip = chars.get(*at) == Some(&'-');
    *at += usize::from(strip);
    loop {
        *at += match chars[*at..] {
            [' ' | '\t', ..] => 1,
            ['\\', '\n', ..] => 2,
            _ => break,
        };
    }
    let from = *at;
    let delimiter = delimiter(chars, at).filter(|_| *at > from)?;
    waiting.push((delimiter, strip));
    Some(())
}

/// The here-document's delimiter at `at`, its quotes taken off, and past it;
/// None where one of those never closes, or a `$'…'` holds an escape that
/// [`escaped`] does not read. A line that goes on is as if it had not ended.
fn delimiter(chars: &[char], at: &mut usize) -> Option<Vec<char>> {
    let mut said = Vec::new();
    while let Some(&c) = chars.get(*at).filter(|c| !c.is_whitespace() && !";&|<>()".contains(**c)) {
        *at += 1;
        match c {
            '\'' => {
                let quoted = chars[*at..].iter().position(|&end| end == c)?;
                said.extend(&chars[*at..*at + quoted]);
                *at += quoted + 1;
            }
            '"' => loop {
                let (c, next) = (*chars.get(*at)?, chars.get(*at + 1));
                *at += 1;
                match (c, next) {
                    ('"', _) => break,
                    ('\\', Some(&next @ ('"' | '\\' | '$' | '`' | '\n'))) => {
                        said.extend(Some(next).filter(|next| *next != '\n'));
                        *at += 1;
                    }
                    _ => said.push(c),
                }
            },
            '$' if chars.get(*at) == Some(&'\'') => {
                *at += 1;
                loop {
                    let c = *chars.get(*at)?;
                    *at += 1;
                    match c {
                        '\'' => break,
                        '\\' => said.push(escaped(chars, at)?),
                        _ => said.push(c),
                    }
                }
            }
            '\\' => {
                said.extend(chars.get(*at).filter(|next| **next != '\n'));
                *at += 1;
            }
            _ => said.push(c),
        }
    }
    Some(said)
}

/// The character that the escape of a `$'…'` at `at`, right after its `\`,
/// stands for, and past it; None for one that is not plain text, and for one
/// that bash and zsh do not read alike (`\-`: bash keeps the `\`).
fn escaped(chars: &[char], at: &mut usize) -> Option<char> {
    let c = *chars.get(*at)?;
    *at += 1;
    let (base, most) = match c {
        't' => return Some('\t'),
        'n' => return Some('\n'),
        '\'' | '"' | '\\' | '?' => return Some(c),
        'x' => (16, 2),
        'u' => (16, 4),
        'U' => (16, 8),
        '0'..='7' => {
            *at -= 1;
            (8, 3)
        }
        _ => return None,
    };
    let digits: String = chars[*at..].iter().take(most).take_while(|c| c.is_digit(base)).collect();
    *at += digits.len();
    u32::from_str_radix(&digits, base).ok().and_then(char::from_u32).filter(|c| matches!(c, ' '..='~'))
}

/// One simple command: its words, the files its redirects write, the
/// here-documents it is fed, what it counts, and what stands before and
/// after it.
#[derive(Default)]
struct Simple {
    words: Vec<String>,
    outs: Vec<String>,
    here: Vec<String>,
    sums: Vec<String>,
    /// Whether a redirect stands in it, which makes it a command with no
    /// word too.
    redirected: bool,
    /// Whether it reads something else than a here-document or a pipe: the
    /// last it is told to (`sh <<EOF </dev/null`), but in zsh, which reads all.
    reads: bool,
    /// Whether what it is told to read is what a command prints, which may
    /// read what this one is fed (`< <(cat)`, `<<<"$(cat)"`).
    asks: bool,
    /// Whether what it prints goes to a file.
    filed: bool,
    /// Whether a `(` ends it: what stands before a subshell, or an array's
    /// name.
    opens: bool,
    before: Sep,
    after: Sep,
    /// Whether commands that `&&` and `||` may join begin with it: not with
    /// what stands right after a `(`, a `)` or a function's `()`.
    begins: bool,
}

/// A command's simple commands, where its subshells open and close, and
/// where what follows is a function's body.
enum Part {
    Simple(Simple),
    Open,
    Close,
    Defines,
}

fn parts(toks: Vec<Tok>) -> Vec<Part> {
    let mut all: Vec<Part> = Vec::new();
    let mut now = Simple { begins: true, ..Simple::default() };
    let mut toks = toks.into_iter().peekable();
    // Where in `all` each command stands, or will, whose here-document's body
    // is still to come; None for a body it does not read (`3<<EOF`).
    let mut fed: VecDeque<Option<usize>> = VecDeque::new();
    let end = |all: &mut Vec<Part>, now: &mut Simple, after: Sep| {
        let mut done = std::mem::take(now);
        done.after = after;
        all.push(Part::Simple(done));
    };
    while let Some(tok) = toks.next() {
        match tok {
            Tok::Word(word) => now.words.push(word),
            // Only a word is either's: a `>(…)` is none, and what stands
            // after it is not theirs to take.
            Tok::Out | Tok::Both { .. } => {
                now.redirected = true;
                now.filed |= matches!(tok, Tok::Out | Tok::Both { stdout: true, .. });
                now.reads |= matches!(tok, Tok::Both { stdin: true, .. });
                if let Some(Tok::Word(target)) = toks.next_if(|tok| matches!(tok, Tok::Word(_))) {
                    now.outs.push(target);
                }
            }
            Tok::In | Tok::Skip => {
                now.redirected = true;
                now.reads |= matches!(tok, Tok::In);
                if let Some(Tok::Word(from)) = toks.next_if(|tok| matches!(tok, Tok::Word(_))) {
                    now.asks |= matches!(tok, Tok::In) && asks(&from);
                }
            }
            Tok::Feeds { stdin } => {
                now.redirected = true;
                now.reads &= !stdin;
                fed.push_back(stdin.then_some(all.len()));
            }
            Tok::Here(body) => {
                if let Some(at) = fed.pop_front().flatten() {
                    match all.get_mut(at) {
                        Some(Part::Simple(earlier)) => earlier.here.push(body),
                        _ => now.here.push(body),
                    }
                }
            }
            Tok::Sum(sum) => now.sums.push(sum),
            // A new line right after `&&`, `||` or `|`: what they join goes on.
            Tok::Line if matches!(now.before, Sep::And | Sep::Or | Sep::Pipe) && now.words.is_empty() && now.sums.is_empty() && !now.redirected => {}
            Tok::Line | Tok::Sep(_) => {
                let sep = if let Tok::Sep(sep) = tok { sep } else { Sep::Then };
                end(&mut all, &mut now, sep);
                now.before = sep;
                now.begins = !matches!(sep, Sep::And | Sep::Or | Sep::Pipe);
            }
            Tok::Open => {
                now.opens = true;
                end(&mut all, &mut now, Sep::Then);
                all.push(Part::Open);
            }
            Tok::Close => {
                end(&mut all, &mut now, Sep::Then);
                all.push(Part::Close);
            }
            Tok::Defines => {
                // Its name is no command.
                now.words.pop();
                if now.words.last().is_some_and(|word| word == "function") {
                    now.words.pop();
                }
                end(&mut all, &mut now, Sep::Then);
                all.push(Part::Defines);
            }
        }
    }
    end(&mut all, &mut now, Sep::Then);
    all
}

/// What one of the shell's own words does before a command.
enum Own {
    /// Opens what the commands after it stand in; `heads`: the words that
    /// follow are its own (`for f in …`).
    Opens { kind: Kind, heads: bool },
    /// Closes what was opened last.
    Closes,
    /// Has the next word name a function, whose body follows.
    Names,
    Nothing,
}

/// What the word at `at` does within a `kind`; None where the command begins.
fn own(words: &[String], at: usize, kind: Option<Kind>) -> Option<Own> {
    Some(match words[at].as_str() {
        "{" => Own::Opens { kind: Kind::Group, heads: false },
        "if" | "while" | "until" => Own::Opens { kind: Kind::Block, heads: false },
        "for" | "select" => Own::Opens { kind: Kind::Block, heads: true },
        // Not one with no arm at all (`case a in esac`).
        "case" if words.get(at + 3).is_none_or(|word| word != "esac") => Own::Opens { kind: Kind::Case { pattern: true }, heads: true },
        "}" if kind == Some(Kind::Group) => Own::Closes,
        "fi" | "done" if kind == Some(Kind::Block) => Own::Closes,
        "esac" if matches!(kind, Some(Kind::Case { .. })) => Own::Closes,
        // `function name {`.
        "function" if at + 1 < words.len() => Own::Names,
        "then" | "do" | "else" | "elif" | "!" | "time" | "}" | "fi" | "done" | "esac" => Own::Nothing,
        _ => return None,
    })
}

/// Whether `words` are of a `case`'s pattern, which is no command.
fn in_pattern(words: &[String], kind: Option<Kind>) -> bool {
    kind == Some(Kind::Case { pattern: true }) && words.first().is_none_or(|word| word != "esac")
}

/// What each subshell, group and block is told to read where it ends, in the
/// order they open: the here-documents, taken from what ends it
/// (`{ sh; } <<EOF`), none of them for a file (`( sh ) </dev/null`), or None,
/// for what a pipe or what it stands in gives it. Opens and closes what
/// [`written_by`] does.
fn told(all: &mut [Part]) -> VecDeque<Option<Vec<String>>> {
    let mut told = VecDeque::new();
    let mut open: Vec<(Kind, usize)> = Vec::new();
    let mut subshells = 0;
    // What a `)` right before closed.
    let mut closed = None;
    for part in all {
        let kind = open.last().map(|(kind, _)| *kind);
        let simple = match part {
            Part::Open => {
                if kind != Some(Kind::Case { pattern: true }) {
                    open.push((Kind::Subshell, told.len()));
                    told.push_back(None);
                    subshells += 1;
                }
                continue;
            }
            Part::Close => {
                if let Some((Kind::Case { pattern: pattern @ true }, _)) = open.last_mut() {
                    *pattern = false;
                } else if subshells > 0 {
                    subshells -= 1;
                    while let Some((kind, at)) = open.pop() {
                        if kind == Kind::Subshell {
                            closed = Some(at);
                            break;
                        }
                    }
                }
                continue;
            }
            Part::Defines => continue,
            Part::Simple(simple) => simple,
        };
        // A word right after it is a command's, past an array it is given
        // (`a=(x y) sh <<EOF`): what feeds that is its own.
        let mut closed = closed.take().filter(|_| simple.words.is_empty());
        let mut at = if in_pattern(&simple.words, kind) { simple.words.len() } else { 0 };
        while at < simple.words.len() {
            match own(&simple.words, at, open.last().map(|(kind, _)| *kind)) {
                Some(Own::Opens { kind, heads }) => {
                    open.push((kind, told.len()));
                    told.push_back(None);
                    if heads {
                        break;
                    }
                }
                Some(Own::Closes) => closed = open.pop().map(|(_, at)| at),
                Some(Own::Names) => at += 1,
                Some(Own::Nothing) => {}
                None => break,
            }
            at += 1;
        }
        if let Some(at) = closed.filter(|_| simple.reads || !simple.here.is_empty()) {
            let here = std::mem::take(&mut simple.here);
            told[at] = Some(if simple.reads { Vec::new() } else { here });
        }
        if let (Sep::Arm, Some((Kind::Case { pattern }, _))) = (simple.after, open.last_mut()) {
            *pattern = true;
        }
    }
    told
}

/// Whether a command may read what it is fed: not one known to read nothing,
/// which neither prints it nor takes it from the next in a group.
fn reads_fed(words: &[String]) -> bool {
    words.get(command_at(words).0).is_some_and(|word| !READ_NOTHING.contains(&program(word)))
}

/// The commands that read nothing they are fed.
const READ_NOTHING: [&str; 38] = [
    ":", "true", "false", "echo", "printf", "test", "[", "[[", "case", "for", "select", "cd", "pushd", "popd", "pwd", "export", "declare", "typeset", "local", "readonly", "unset", "set", "shift", "let",
    "trap", "wait", "sleep", "date", "ls", "mkdir", "rm", "cp", "mv", "ln", "touch", "chmod", "type", "which",
];

/// Whether `word` holds what a command prints (`$(…)`, backquotes, `<(…)`)
/// that may read what the one `word` is of is fed (`echo "$(cat)"`): not one
/// plain command known to read nothing (`$(date +%s)`), nor a count.
fn asks(word: &str) -> bool {
    word.match_indices(['$', '`']).any(|(at, _)| {
        let rest = &word[at..];
        let Some(said) = rest.strip_prefix("$(").or_else(|| rest.strip_prefix('`')) else { return rest.starts_with("$<") };
        let plain = said.find(|c| ")`;|&\n$<>\"'\\(".contains(c)).filter(|end| said[*end..].starts_with([')', '`']));
        // What is right after a closing backquote is taken for another's.
        !said.starts_with('(') && plain.is_none_or(|end| said[..end].split_whitespace().next().is_some_and(|name| !READ_NOTHING.contains(&program(name))))
    })
}

/// Where the command a simple command runs starts in its words: past
/// variables it sets, the shell's own words (`then`, `do`, `!`, `{`) and the
/// commands that only run another (`sudo`, `env`, `nohup`, `time`,
/// `timeout`, `nice`); and whether one of those runs it outside this shell,
/// where it sets nothing here.
fn command_at(words: &[String]) -> (usize, bool) {
    let mut at = 0;
    let mut outside = false;
    while at < words.len() {
        let word = words[at].as_str();
        outside |= matches!(word, "nohup" | "exec" | "sudo" | "env" | "nice" | "stdbuf" | "timeout");
        match word {
            "then" | "do" | "else" | "elif" | "if" | "while" | "until" | "!" | "{" | "}" | "time" | "nohup" | "command" | "builtin" | "exec" => at += 1,
            "sudo" | "env" | "nice" | "stdbuf" => {
                at += 1;
                while at < words.len() && (words[at].starts_with('-') || (word == "env" && words[at].contains('='))) {
                    // A flag whose value follows it.
                    let takes = matches!(words[at].as_str(), "-u" | "-g" | "-n" | "-C" | "-o" | "-e" | "-i");
                    at += if takes && word != "env" { 2 } else { 1 };
                }
            }
            "timeout" => {
                at += 1;
                while at < words.len() && words[at].starts_with('-') {
                    at += if matches!(words[at].as_str(), "-s" | "-k") { 2 } else { 1 };
                }
                // Its time.
                at += 1;
            }
            _ if assigned(word).is_some() => at += 1,
            _ => break,
        }
    }
    (at.min(words.len()), outside)
}

/// A program's name without its folder.
fn program(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// The working folder after `cd <words>` from `cwd`: known only while it is
/// absolute and no longer than [`PATH_MOST`] bytes.
fn cd_to(args: &[String], cwd: Option<&str>) -> Option<String> {
    let dir = args.iter().find(|arg| !arg.starts_with('-') || arg.as_str() == "-")?;
    if dir == "-" || dir.starts_with('~') || dir.contains(['$', '`', '*', '?']) {
        return None;
    }
    if dir.starts_with('/') {
        let dir = dir.trim_end_matches('/');
        if dir.len() > PATH_MOST {
            return None;
        }
        return Some(if dir.is_empty() { "/".to_owned() } else { dir.to_owned() });
    }
    let dir = dir.trim_end_matches('/');
    let dir = dir.strip_prefix("./").unwrap_or(dir);
    let cwd = cwd?.trim_end_matches('/');
    (cwd.len() + 1 + dir.len() <= PATH_MOST).then(|| format!("{cwd}/{dir}"))
}

/// How many subshells, groups and blocks deep [`Shell`] keeps the folder and
/// variables each was entered with; past it, both are unknown where they
/// would be needed.
const SUBSHELLS_MOST: usize = 64;

/// What the shell has open around a command.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// `( … )`.
    Subshell,
    /// `{ …; }`.
    Group,
    /// An `if` or a loop.
    Block,
    /// A `case`, and whether one of its patterns is what comes next.
    Case { pattern: bool },
}

struct Frame {
    kind: Kind,
    /// Whether what is in it runs only on some runs.
    maybe: bool,
    /// Whether a pipe feeds it: it may run in a shell of its own.
    piped: bool,
    /// The folder and variables it was entered with, for the outermost
    /// [`SUBSHELLS_MOST`].
    entered: Option<(Option<Rc<str>>, Vars)>,
    /// Of a function's body: what it sets.
    body: Option<Box<Body>>,
    /// Where in [`Shell::open`] the body of the function this is in stands,
    /// if it is in one; and whether a subshell is between.
    function: Option<usize>,
    apart: bool,
    /// How many of that function's own variables it was entered with
    /// ([`Body::made`]), and how many of them the commands that `&&` and `||`
    /// join last in it began with.
    made: usize,
    list: usize,
    /// The here-documents it is fed that no command in it has read yet, and
    /// whether they are what it stands in was fed, which has them back.
    fed: Vec<String>,
    shares: bool,
    /// Whether what a command in it prints may hold them ([`asks`]), for any
    /// after it to print: where none reads them, it is taken to print them.
    asked: bool,
    /// Of an array's words, which read what the array stands in was fed: what
    /// a pipe feeds the command the array is given (`… | a=(x y) sh`).
    array: Option<Vec<String>>,
    /// What is printed in it ([`Shell::printed`]).
    printed: Vec<String>,
}

/// What a function's body sets beside the variables known in it.
#[derive(Default)]
struct Body {
    /// Its own here (`local`), gone when it ends, and in the order made:
    /// one made only on some runs, or maybe in a shell of its own, is its
    /// own until what made it so ends ([`Shell::unsure`]).
    locals: HashSet<String>,
    made: Vec<String>,
    /// Those no longer so, which may still be its own.
    unsure: HashSet<String>,
    /// Its caller's, set before one of its own took the name.
    outer: Vec<String>,
    /// Any (`eval`, `source`).
    all: bool,
}

/// Where a command being read stands: its folder and variables, and what is
/// open around it.
#[derive(Default)]
struct Shell {
    // Shared, so entering a subshell copies no folder.
    cwd: Option<Rc<str>>,
    vars: Vars,
    open: Vec<Frame>,
    subshells: usize,
    /// Whether what opens next is a function's body.
    defines: bool,
    /// The here-documents that what was just read prints, as far as is known:
    /// a command that does not read one as its script is taken to pass it on
    /// (`cat <<EOF | sh`), and so is what it stands in (`{ cat <<EOF; } | sh`).
    printed: Vec<String>,
    /// Those a pipe feeds the command being read, or what opens in it or
    /// right after it; None where no pipe does.
    piped: Option<Vec<String>>,
    /// [`Frame::array`] of what opens next, and of what was just left.
    array: Option<Vec<String>>,
    given: Option<Vec<String>>,
    /// What each thing still to open is told to read ([`told`]).
    told: VecDeque<Option<Vec<String>>>,
}

impl Shell {
    fn kind(&self) -> Option<Kind> {
        self.open.last().map(|frame| frame.kind)
    }

    fn enter(&mut self, kind: Kind, before: Sep) {
        let defined = std::mem::take(&mut self.defines);
        let entered = (self.open.len() < SUBSHELLS_MOST).then(|| (self.cwd.clone(), self.vars.clone()));
        let around = self.open.last();
        let maybe = match kind {
            // What it sets is its own, whether or not it runs.
            Kind::Subshell => false,
            Kind::Group => !defined && (before.may() || around.is_some_and(|frame| frame.maybe)),
            Kind::Block | Kind::Case { .. } => true,
        };
        let function = if defined { Some(self.open.len()) } else { around.and_then(|frame| frame.function) };
        let apart = !defined && (kind == Kind::Subshell || around.is_some_and(|frame| frame.apart));
        let made = if defined { 0 } else { self.function().map_or(0, |body| body.made.len()) };
        if kind == Kind::Subshell {
            self.subshells += 1;
            if entered.is_none() {
                self.cwd = None;
                self.vars = self.vars.unknown_within();
            }
        }
        if defined {
            // Read where it is made; run where it is called.
            self.vars = self.vars.unknown_within();
        }
        // What it is told to read goes before what a pipe feeds it, and that
        // before what it stands in was fed.
        let piped = self.piped.take();
        let given = self.told.pop_front().flatten().or(piped);
        let shares = given.is_none() && !defined;
        let around = self.open.last_mut().filter(|_| shares);
        let fed = given.or_else(|| around.map(|around| std::mem::take(&mut around.fed))).unwrap_or_default();
        self.open.push(Frame { kind, maybe, piped: before == Sep::Pipe, entered, body: defined.then(Box::default), function, apart, made, list: made, fed, shares, asked: false, array: self.array.take(), printed: Vec::new() });
    }

    /// Leaves what was opened last, `after` standing after it, and what it
    /// prints going to a file if `filed`: the folder and variables it was
    /// entered with, which its redirects are read by.
    fn leave(&mut self, after: Sep, filed: bool) -> Option<(Option<Rc<str>>, Vars)> {
        // Its caller's variables are as they were past a subshell, and past
        // what runs apart, whatever was its own in there.
        let apart = self.kind() == Some(Kind::Subshell) || after.apart();
        let made = match self.open.last()? {
            frame if frame.body.is_none() && (apart || frame.maybe || frame.piped) => {
                let from = frame.made;
                self.unsure(from)
            }
            _ => Vec::new(),
        };
        let mut frame = self.open.pop()?;
        if frame.body.is_none() {
            // A function prints where it is called.
            gather(&mut self.printed, std::mem::take(&mut frame.printed));
        }
        if frame.asked && frame.body.is_none() && (!frame.shares || after == Sep::Pipe) {
            gather(&mut self.printed, std::mem::take(&mut frame.fed));
        }
        if let Some(around) = self.open.last_mut().filter(|_| frame.shares || frame.array.is_some()) {
            around.asked |= frame.asked && !filed;
            if frame.shares {
                around.fed = std::mem::take(&mut frame.fed);
            }
        }
        self.given = frame.array.take().filter(|piped| !piped.is_empty());
        let (cwd, mut vars) = frame.entered.unwrap_or_else(|| (None, self.vars.unknown_within()));
        let entered = (cwd.clone(), if frame.body.is_some() { Vars::unknown() } else { vars.clone() });
        let folder = if cwd == self.cwd { cwd.clone() } else { None };
        if frame.kind == Kind::Subshell {
            self.subshells -= 1;
            (self.cwd, self.vars) = (cwd, vars);
        } else if let Some(body) = frame.body {
            if body.all || self.vars.lost || self.vars.full() {
                vars.lose();
            } else {
                // Those it began with are the caller's already. One it can
                // never tell may be the caller's though it has its own: a
                // function made here sets either, by where it is called.
                let never = Some(&self.vars.never).filter(|never| !Rc::ptr_eq(never, &vars.never));
                let never = never.into_iter().flat_map(|never| never.iter()).map(|name| &**name);
                let set = self.vars.held.keys().map(|name| &**name).filter(|name| !body.locals.contains(*name));
                set.chain(never).chain(body.outer.iter().map(String::as_str)).for_each(|name| vars.never(name));
            }
            (self.cwd, self.vars) = (folder, vars);
        } else if after.apart() {
            (self.cwd, self.vars) = (cwd, vars);
        } else if frame.piped {
            // zsh runs the last of a pipeline itself; bash and sh do not.
            vars.doubt(&self.vars);
            (self.cwd, self.vars) = (folder, vars);
        }
        if !apart {
            made.iter().for_each(|name| self.vars.undo(name));
        }
        Some(entered)
    }

    /// A `)`: the end of a `case`'s pattern, else of the last subshell and
    /// what was left open in it, as [`Shell::leave`] does.
    fn close(&mut self, after: Sep, filed: bool) {
        if let Some(Frame { kind: Kind::Case { pattern: pattern @ true }, .. }) = self.open.last_mut() {
            *pattern = false;
        } else if self.subshells > 0 {
            while self.kind() != Some(Kind::Subshell) {
                self.open.pop();
            }
            self.leave(after, filed);
        }
    }

    /// The body of the function being read, in this subshell or around it.
    fn function(&mut self) -> Option<&mut Body> {
        let at = self.open.last()?.function?;
        self.open.get_mut(at)?.body.as_deref_mut()
    }

    /// The same, in this subshell.
    fn body(&mut self) -> Option<&mut Body> {
        if self.open.last()?.apart {
            return None;
        }
        self.function()
    }

    /// The function's own variables made past the first `from`, which are not
    /// surely its own past here: what sets one then may set its caller's.
    fn unsure(&mut self, from: usize) -> Vec<String> {
        let Some(body) = self.function().filter(|body| body.made.len() > from) else { return Vec::new() };
        let made = body.made.split_off(from);
        for name in &made {
            body.locals.remove(name);
            body.unsure.insert(name.clone());
        }
        made
    }

    /// An `else`, `elif` or arm of a `case`: what was made the function's own
    /// in the one before is not in this one.
    fn arm(&mut self) {
        let from = self.open.last().map_or(0, |frame| frame.made);
        self.unsure(from).iter().for_each(|name| self.vars.undo(name));
        // What the `else` itself was read to begin counted those.
        self.list();
    }

    /// The here-documents `simple` was fed and did not read go on to what its
    /// output does, unless that is a file: the next command, by a pipe, else
    /// what it stands in, if that is one of the outermost [`SUBSHELLS_MOST`]:
    /// past those, no one is told of them.
    fn pass_on(&mut self, simple: &mut Simple) {
        gather(&mut self.printed, std::mem::take(&mut simple.here));
        if simple.filed {
            self.printed.clear();
        }
        if simple.after != Sep::Pipe {
            let printed = std::mem::take(&mut self.printed);
            let near = self.open.len() <= SUBSHELLS_MOST;
            if let Some(frame) = self.open.last_mut().filter(|_| near) {
                gather(&mut frame.printed, printed);
            }
        }
    }

    /// Commands that `&&` and `||` may join begin here.
    fn list(&mut self) {
        let made = self.function().map_or(0, |body| body.made.len());
        if let Some(frame) = self.open.last_mut() {
            frame.list = made;
        }
    }

    /// The `&` after them, which runs all of them apart (`local f || g &`):
    /// what they made the function's own is not past it, but in zsh.
    fn listed_apart(&mut self) {
        let from = self.open.last().map_or(0, |frame| frame.list);
        self.unsure(from).iter().for_each(|name| self.vars.undo(name));
    }

    /// `export`, `declare`, `typeset`, `local` or `readonly`, given `args`
    /// unexpanded: a plain value is taken as an assignment's is, all of them
    /// read before any is set; one the shell changes (`-l`, `-i`, `-n`…) is
    /// never known. `holds`: what it sets is told after it. `sure`: it runs,
    /// and in this shell, whenever what it stands in does, as one before a
    /// `||` does too ([`Shell::listed_apart`] aside).
    fn declare(&mut self, name: &str, args: &[String], holds: bool, sure: bool, maybe: bool, spent: &mut usize) {
        let flags = args.iter().take_while(|arg| arg.starts_with(['-', '+'])).count();
        let (flags, args) = args.split_at(flags);
        let has = |flag: char| flags.iter().any(|arg| arg.contains(flag));
        let plain = flags.iter().flat_map(|arg| arg.chars()).all(|c| "-+xrgtpf".contains(c) || (name == "export" && c == 'n'));
        let shows = has('p') || has('f') || has('F');
        let within = self.open.last().is_some_and(|frame| frame.function.is_some());
        let local = name == "local";
        let own = !has('g') && (local || (matches!(name, "declare" | "typeset") && within));
        if !plain && has('n') {
            // Another name for a variable: setting it sets that one.
            self.vars.forget_all();
        }
        let given: Vec<(&str, Option<Held>)> = args
            .iter()
            .filter_map(|arg| match self.vars.read(arg, spent) {
                Some((name, held)) => Some((name, Some(held))),
                None => (is_name(arg) && !shows).then_some((arg.as_str(), None)),
            })
            .collect();
        for (name, held) in given {
            // `-g` past one of its own: bash sets its caller's, zsh its own.
            // `local -g` is bash's alone, and in a function.
            let past = has('g') && (local || self.function().is_some_and(|body| body.locals.contains(name) || body.unsure.contains(name)));
            let mut outer = past;
            let mut made = false;
            if own {
                let had = self.vars.has(name);
                if let Some(body) = self.function().filter(|body| !body.locals.contains(name)) {
                    body.locals.insert(name.to_owned());
                    body.made.push(name.to_owned());
                    (outer, made) = (had, true);
                }
            }
            if let Some(body) = self.body().filter(|_| outer) {
                body.outer.push(name.to_owned());
            }
            match held {
                _ if !plain => self.vars.never(name),
                _ if past => self.vars.forget(name),
                // Outside a function bash refuses `local`; zsh takes it.
                Some(held) if holds && (within || !own) => self.vars.set(name, held, maybe),
                None if !own => {}
                _ => self.vars.forget(name),
            }
            if let Some(body) = self.function().filter(|_| made && !sure) {
                body.made.pop();
                body.locals.remove(name);
                body.unsure.insert(name.to_owned());
                self.vars.undo(name);
            }
        }
    }
}

/// Adds `more` to `all`, copying nothing into an empty one: a pipe of many
/// commands hands on as many here-documents in linear time.
fn gather(all: &mut Vec<String>, mut more: Vec<String>) {
    if all.is_empty() {
        *all = more;
    } else {
        all.append(&mut more);
    }
}

fn written_by(command: &str, start: Option<&str>, depth: usize, out: &mut ExecWrites) {
    let mut parts = parts(Lexer::lex(command));
    let mut shell = Shell { cwd: start.map(Rc::from), told: told(&mut parts), ..Shell::default() };
    let mut parts = parts.into_iter().peekable();
    while let Some(part) = parts.next() {
        match part {
            // The one before a `case`'s pattern opens nothing.
            Part::Open if shell.kind() == Some(Kind::Case { pattern: true }) => {}
            Part::Open => shell.enter(Kind::Subshell, Sep::Then),
            Part::Close => match parts.peek() {
                Some(Part::Simple(next)) if next.words.is_empty() => shell.close(next.after, next.filed),
                _ => shell.close(Sep::Then, false),
            },
            Part::Defines => shell.defines = true,
            Part::Simple(mut simple) => {
                let given = shell.given.take();
                shell.piped = if simple.before == Sep::Pipe { Some(std::mem::take(&mut shell.printed)) } else { given };
                if simple.reads {
                    simple.here.clear();
                }
                // A function's body goes on with what its name stands in,
                // on a line of its own too.
                if simple.begins && !shell.defines {
                    shell.list();
                }
                written_by_one(&mut simple, &mut shell, depth, out);
                shell.pass_on(&mut simple);
                if simple.opens && simple.words.last().is_some_and(|word| word.ends_with('=')) {
                    // An array's words read nothing.
                    shell.array = Some(shell.piped.replace(Vec::new()).unwrap_or_default());
                }
                if simple.after == Sep::Apart {
                    shell.listed_apart();
                }
                if let (Sep::Arm, Some(Frame { kind: Kind::Case { pattern }, .. })) = (simple.after, shell.open.last_mut()) {
                    *pattern = true;
                    shell.arm();
                }
            }
        }
    }
}

/// [`written_by`] of one simple command, and of the shell's own words before
/// it (`if`, `{`, `done`…), which open and close what is around it. Takes the
/// here-documents it reads as its script.
fn written_by_one(simple: &mut Simple, shell: &mut Shell, depth: usize, out: &mut ExecWrites) {
    let words = &simple.words;
    if in_pattern(words, shell.kind()) {
        return;
    }
    // What stands before the command itself: a `|` before a group feeds the
    // group, not the first command in it.
    let mut before = simple.before;
    let mut left = None;
    let mut at = 0;
    while let Some(word) = words.get(at) {
        let kind = shell.kind();
        if matches!(word.as_str(), "else" | "elif") && kind == Some(Kind::Block) {
            shell.arm();
        }
        match own(words, at, kind) {
            Some(Own::Opens { kind, heads }) => {
                shell.enter(kind, std::mem::take(&mut before));
                if heads {
                    break;
                }
            }
            Some(Own::Closes) => left = shell.leave(simple.after, simple.filed),
            Some(Own::Names) => {
                shell.defines = true;
                at += 1;
            }
            Some(Own::Nothing) => {}
            None => break,
        }
        at += 1;
    }
    let said = &words[at.min(words.len())..];
    // A redirect of a function's body of no word (`f() ((1)) >a`) writes where
    // it is called, if it is.
    let defined = shell.defines && said.is_empty();
    // A count is a whole body too (`f() ((1))`), and so is a lone redirect,
    // but right before a `(`: zsh has the body follow it there
    // (`f() </dev/null (…)`). bash takes neither.
    if !said.is_empty() || !simple.sums.is_empty() || (simple.redirected && !simple.opens) {
        shell.defines = false;
    }
    // Nor does a function's definition or a count read any of it. A redirect
    // alone does, in zsh (`<<EOF | sh`).
    let reads = if said.is_empty() { simple.redirected && !defined && simple.sums.is_empty() } else { reads_fed(said) };
    let asks = !simple.filed && (simple.asks || !matches!(said.first().map(String::as_str), Some("case" | "test" | "[" | "[[")) && said.iter().any(|word| asks(word)));
    let piped_on = simple.after == Sep::Pipe;
    // Only variables set print nothing.
    let sets = !said.is_empty() && said.iter().all(|word| assigned(word).is_some());
    if !reads {
        simple.here.clear();
    }
    if asks && !sets && simple.here.is_empty() && (!reads || said.is_empty()) {
        // What a command in its words reads is taken to be printed by it
        // (`cat <<EOF | echo "$(cat)" | sh`).
        let around = shell.open.last_mut().filter(|_| piped_on);
        simple.here = shell.piped.take().or_else(|| around.map(|around| std::mem::take(&mut around.fed))).unwrap_or_default();
    } else if reads && simple.here.is_empty() && !simple.reads {
        // Fed by a pipe, else from what it stands in, but for a redirect
        // alone: that may only end it (`} 2>&1`).
        let around = shell.open.last_mut().filter(|_| !said.is_empty());
        simple.here = shell.piped.take().or_else(|| around.map(|around| std::mem::take(&mut around.fed))).unwrap_or_default();
    }
    // Else what it stands in may print it yet (`x=$(cat); echo "$x"`), but for
    // a variable set apart.
    if let Some(around) = shell.open.last_mut().filter(|_| asks && before != Sep::Pipe && !(sets && piped_on)) {
        around.asked = true;
    }
    simple.sums.iter().for_each(|sum| shell.vars.count(sum));
    said.iter().chain(&simple.outs).for_each(|word| shell.vars.count_in(word));
    for target in simple.outs.iter().filter(|_| !defined) {
        let (cwd, vars) = left.as_ref().map_or((&shell.cwd, &shell.vars), |(cwd, vars)| (cwd, vars));
        let target = vars.expand(target, &mut out.expanded);
        out.target(&target, cwd.as_deref());
    }
    let maybe = before.may() || shell.open.last().is_some_and(|frame| frame.maybe);
    let holds = simple.after.carries() && before != Sep::Pipe;
    let sure = !simple.after.apart() && before != Sep::Pipe && !before.may();
    if sets || said.is_empty() {
        // Only variables set: they hold after it. Before a command, they
        // are that command's alone.
        for word in said {
            if let Some((name, held)) = shell.vars.read(word, &mut out.expanded) {
                shell.vars.set(name, if holds { held } else { Held::Unknown }, maybe);
            }
        }
        return;
    }
    let words: Vec<String> = said.iter().map(|word| shell.vars.expand(word, &mut out.expanded)).collect();
    let (at, outside) = command_at(&words);
    let Some((first, args)) = words[at..].split_first() else { return };
    let name = program(first);
    let cwd = shell.cwd.clone();
    match name {
        "export" | "declare" | "typeset" | "local" | "readonly" if !outside => shell.declare(name, &said[at + 1..], holds, sure, maybe, &mut out.expanded),
        "for" | "select" => args.iter().take(1).for_each(|name| shell.vars.forget(name)),
        "read" | "mapfile" | "readarray" | "getopts" | "unset" if !outside => args.iter().filter(|arg| is_name(arg)).for_each(|name| shell.vars.forget(name)),
        "printf" if !outside => args.windows(2).filter(|pair| pair[0] == "-v").for_each(|pair| shell.vars.forget(&pair[1])),
        "let" if !outside => said[at + 1..].iter().for_each(|sum| shell.vars.count(sum)),
        "eval" | "source" | "." if !outside => {
            shell.vars.forget_all();
            if let Some(body) = shell.body() {
                body.all = true;
            }
        }
        "cd" | "pushd" if !outside => {
            if holds {
                shell.cwd = cd_to(args, cwd.as_deref()).map(Rc::from);
            }
        }
        "tee" => args.iter().filter(|arg| !arg.starts_with('-')).for_each(|file| out.target(file, cwd.as_deref())),
        "sed" | "gsed" => sed_files(args).into_iter().for_each(|file| out.target(file, cwd.as_deref())),
        "cp" | "mv" => copy_destination(args).into_iter().for_each(|file| out.target(&file, cwd.as_deref())),
        "apply_patch" | "applypatch" => {
            for patch in args.iter().chain(&std::mem::take(&mut simple.here)) {
                patch_files(patch).iter().for_each(|file| out.target(file, cwd.as_deref()));
            }
        }
        "bash" | "sh" | "zsh" | "dash" | "ksh" => {
            if depth < EXEC_NESTING_MOST {
                if let Some(script) = shell_script(args) {
                    written_by(script, cwd.as_deref(), depth + 1, out);
                } else if shell_flags_only(args) {
                    for body in std::mem::take(&mut simple.here) {
                        written_by(&body, cwd.as_deref(), depth + 1, out);
                    }
                }
            }
        }
        "perl" if perl_in_place(args) => perl_files(args).into_iter().for_each(|file| out.target(file, cwd.as_deref())),
        _ => {
            if let Some((scripts, fed)) = inline_scripts(name, args) {
                let here = if fed { std::mem::take(&mut simple.here) } else { Vec::new() };
                for script in scripts.into_iter().chain(here.iter().map(String::as_str)) {
                    script_writes(script).iter().for_each(|file| out.target(file, cwd.as_deref()));
                }
            }
        }
    }
}

/// Whether a shell's words are only its options (`-e`, `-o pipefail`,
/// `+o posix`): it reads its script from what it is fed.
fn shell_flags_only(args: &[String]) -> bool {
    let mut at = 0;
    while at < args.len() {
        let arg = args[at].as_str();
        if arg == "-o" || arg == "+o" {
            at += 2;
        } else if arg.starts_with('-') || arg.starts_with('+') {
            at += 1;
        } else {
            return false;
        }
    }
    true
}

/// The script a shell runs with `-c` (`-c`, `-lc`, `-ec`…): the first word
/// after its options (`-o pipefail` and `+o …` taking the word after them).
fn shell_script(args: &[String]) -> Option<&str> {
    let mut with_c = false;
    let mut at = 0;
    while at < args.len() {
        let arg = args[at].as_str();
        if arg == "-o" || arg == "+o" {
            at += 2;
            continue;
        }
        if arg.starts_with('-') && !arg.starts_with("--") && arg.len() > 1 {
            with_c |= arg[1..].contains('c');
            at += 1;
            continue;
        }
        if arg.starts_with("--") || (arg.starts_with('+') && arg.len() > 1) {
            at += 1;
            continue;
        }
        return with_c.then_some(arg);
    }
    None
}

/// The files `sed` edits in place (`-i`, `-i.bak`, `-Ei`, `--in-place`; a
/// BSD `-i ''`): its operands past its script. None without `-i`.
fn sed_files(args: &[String]) -> Vec<&str> {
    let mut in_place = false;
    let mut script_given = false;
    let mut positional: Vec<&str> = Vec::new();
    let mut at = 0;
    while at < args.len() {
        let arg = args[at].as_str();
        if arg == "--" {
            positional.extend(args[at + 1..].iter().map(String::as_str));
            break;
        }
        if let Some(long) = arg.strip_prefix("--") {
            if long.starts_with("in-place") {
                in_place = true;
            } else if long == "expression" || long == "file" {
                script_given = true;
                at += 1;
            } else if long.starts_with("expression=") || long.starts_with("file=") {
                script_given = true;
            }
        } else if let Some(flags) = arg.strip_prefix('-').filter(|flags| !flags.is_empty()) {
            for (n, flag) in flags.char_indices() {
                match flag {
                    'i' => {
                        in_place = true;
                        // A BSD suffix given apart, empty.
                        if n + 1 == flags.len() && args.get(at + 1).is_some_and(String::is_empty) {
                            at += 1;
                        }
                        break;
                    }
                    'e' | 'f' => {
                        script_given = true;
                        if n + 1 == flags.len() {
                            at += 1;
                        }
                        break;
                    }
                    _ => {}
                }
            }
        } else {
            positional.push(arg);
        }
        at += 1;
    }
    if !in_place {
        return Vec::new();
    }
    if !script_given && !positional.is_empty() {
        positional.remove(0);
    }
    positional
}

/// What one of `perl`'s flag clusters says: whether it edits in place
/// (`i`), and whether code follows (`e`/`E`), in it (`-e's/a/b/'`) or as the
/// next word. A flag whose value is the rest of the cluster (`-Mstrict`,
/// `-I/lib`, `-i.bak`'s suffix) ends it.
fn perl_cluster(flags: &str) -> (bool, Option<bool>) {
    for (n, flag) in flags.char_indices() {
        match flag {
            'i' => return (true, None),
            'e' | 'E' => return (false, Some(n + 1 == flags.len())),
            'M' | 'm' | 'I' | 'x' | 'd' | 'D' | 'C' | 'l' | '0' | 'F' => return (false, None),
            _ => {}
        }
    }
    (false, None)
}

/// Whether `perl` edits in place: a flag cluster with `i` (`-i`, `-pi`,
/// `-i.bak`) before any flag whose value the rest of it is.
fn perl_in_place(args: &[String]) -> bool {
    args.iter().take_while(|arg| arg.as_str() != "--").filter_map(|arg| arg.strip_prefix('-')).any(|flags| !flags.starts_with('-') && perl_cluster(flags).0)
}

/// The files `perl -i` edits: its operands past its code (`-e`, apart or
/// attached) or past its script file.
fn perl_files(args: &[String]) -> Vec<&str> {
    let mut code_given = false;
    let mut positional: Vec<&str> = Vec::new();
    let mut at = 0;
    while at < args.len() {
        let arg = args[at].as_str();
        if arg == "--" {
            positional.extend(args[at + 1..].iter().map(String::as_str));
            break;
        }
        match arg.strip_prefix('-').filter(|flags| !flags.is_empty()) {
            Some(flags) => {
                if let (_, Some(apart)) = perl_cluster(flags) {
                    code_given = true;
                    if apart {
                        at += 1;
                    }
                }
            }
            None => positional.push(arg),
        }
        at += 1;
    }
    if !code_given && !positional.is_empty() {
        positional.remove(0);
    }
    positional
}

/// Where `cp` or `mv` copies or moves to: its last operand of two; into a
/// folder (`-t`, a trailing `/`, or three operands and more), each source's
/// name in it, never the folder itself (every page watching anything in it
/// would be flagged).
fn copy_destination(args: &[String]) -> Vec<String> {
    let mut target_dir: Option<&str> = None;
    let mut positional: Vec<&str> = Vec::new();
    let mut at = 0;
    while at < args.len() {
        let arg = args[at].as_str();
        if arg == "--" {
            positional.extend(args[at + 1..].iter().map(String::as_str));
            break;
        }
        if let Some(dir) = arg.strip_prefix("--target-directory=") {
            target_dir = Some(dir);
        } else if arg == "--target-directory" || arg == "-t" {
            target_dir = args.get(at + 1).map(String::as_str);
            at += 1;
        } else if arg == "-S" || arg == "--suffix" {
            at += 1;
        } else if !arg.starts_with('-') || arg == "-" {
            positional.push(arg);
        }
        at += 1;
    }
    let name = |source: &str| source.trim_end_matches('/').rsplit('/').next().unwrap_or(source).to_owned();
    // At most [`EXEC_PATHS_MOST`] of them, none past [`PATH_MOST`] bytes.
    let into = |dir: &str, sources: &[&str]| -> Vec<String> {
        let dir = dir.trim_end_matches('/');
        sources
            .iter()
            .map(|source| name(source))
            .filter(|name| !name.is_empty() && name != "." && name != ".." && dir.len() + 1 + name.len() <= PATH_MOST)
            .take(EXEC_PATHS_MOST)
            .map(|name| format!("{dir}/{name}"))
            .collect()
    };
    if let Some(dir) = target_dir {
        return into(dir, &positional);
    }
    let Some((dest, sources)) = positional.split_last().filter(|(_, sources)| !sources.is_empty()) else { return Vec::new() };
    if dest.ends_with('/') || sources.len() > 1 {
        return into(dest, sources);
    }
    vec![(*dest).to_owned()]
}

/// The inline scripts an interpreter (`python…`, `node`, `ruby`, `perl`)
/// is given: its `-c`/`-e` code, and whether it reads what it is fed as one
/// instead (no code nor script file, or `-`). None for another program.
fn inline_scripts<'a>(name: &str, args: &'a [String]) -> Option<(Vec<&'a str>, bool)> {
    let flags: &[&str] = if name.starts_with("python") {
        &["-c"]
    } else {
        match name {
            "node" | "nodejs" => &["-e", "--eval", "-p", "--print"],
            "ruby" => &["-e"],
            "perl" => &["-e", "-E"],
            _ => return None,
        }
    };
    let mut scripts: Vec<&str> = Vec::new();
    let mut file_given = false;
    let mut at = 0;
    while at < args.len() {
        let arg = args[at].as_str();
        if flags.contains(&arg) {
            if let Some(code) = args.get(at + 1) {
                scripts.push(code);
            }
            at += 2;
            continue;
        }
        if let Some(code) = arg.strip_prefix("--eval=").or_else(|| arg.strip_prefix("--print=")) {
            scripts.push(code);
        } else if name == "perl" && arg.starts_with('-') && !arg.starts_with("--") && arg.len() > 2 {
            // A cluster with `e` (`-ne`, `-lE`, `-e'…'`): its code follows,
            // or is the rest of it.
            match perl_cluster(&arg[1..]) {
                (_, Some(true)) => {
                    if let Some(code) = args.get(at + 1) {
                        scripts.push(code);
                    }
                    at += 2;
                    continue;
                }
                (_, Some(false)) => {
                    let code = arg[1..].find(['e', 'E']).map_or("", |n| &arg[n + 2..]);
                    scripts.push(code);
                }
                _ => {}
            }
        } else if !arg.starts_with('-') {
            file_given = true;
            break;
        } else if arg == "-" {
            break;
        }
        at += 1;
    }
    let fed = scripts.is_empty() && !file_given;
    Some((scripts, fed))
}

/// The files an inline script plainly writes, only when it says it writes
/// ([`SCRIPT_WRITES`], [`WRITE_MODES`]): the path an `open` with a write
/// mode, a `Path(…).write_text`, a `writeFile`, `createWriteStream` or
/// `File.write` names, and where a rename or move goes. When it writes yet
/// names none of these plainly, the one path it names, if it names exactly
/// one and only reads it nowhere. None for a script longer than
/// [`SCRIPT_MOST`]. Linear in the script's length.
fn script_writes(script: &str) -> Vec<String> {
    if script.len() > SCRIPT_MOST {
        return Vec::new();
    }
    let mode_writes = |text: &str| {
        let text = text.trim();
        let text = text.strip_prefix("mode=").or_else(|| text.strip_prefix("flags:")).map_or(text, str::trim);
        literal(text).is_some_and(|mode| WRITE_MODES.contains(&mode.as_str()))
    };
    let opens = calls(script, "open(");
    let opens_to_write = opens.iter().any(|args| args.iter().skip(1).any(|arg| mode_writes(arg)));
    // Writing to its own output or errors is no file's.
    let unstreamed = script.replace("stdout.write(", "").replace("stderr.write(", "");
    if !opens_to_write && !SCRIPT_WRITES.iter().any(|marker| unstreamed.contains(marker)) {
        return Vec::new();
    }
    let mut files: Vec<String> = Vec::new();
    let mut read: Vec<String> = Vec::new();
    for args in &opens {
        let path = args.first().and_then(|arg| literal(arg));
        if args.iter().skip(1).any(|arg| mode_writes(arg)) {
            files.extend(path);
        } else {
            read.extend(path);
        }
    }
    for head in ["writeFile(", "writeFileSync(", "appendFile(", "appendFileSync(", "createWriteStream(", "File.write("] {
        for args in calls(script, head) {
            files.extend(args.first().and_then(|arg| literal(arg)));
        }
    }
    for head in ["os.replace(", "os.rename(", "shutil.move(", "fs.rename(", "fs.renameSync(", "File.rename("] {
        for args in calls(script, head) {
            files.extend(args.get(1).and_then(|arg| literal(arg)));
        }
    }
    for head in ["readFile(", "readFileSync(", "File.read(", "createReadStream("] {
        for args in calls(script, head) {
            read.extend(args.first().and_then(|arg| literal(arg)));
        }
    }
    // `Path('/a').write_text(…)`: the literal just before the call.
    files.extend(literals_before(script, &[").write_text(", ").write_bytes("]));
    read.extend(literals_before(script, &[").read_text(", ").read_bytes("]));
    files.retain(|file| looks_like_path(file));
    if files.is_empty() {
        let mut named: Vec<String> = literals(script).into_iter().filter(|text| looks_like_path(text)).collect();
        named.sort();
        named.dedup();
        if let [only] = named.as_slice() {
            if !read.contains(only) {
                files.push(only.clone());
            }
        }
    }
    files
}

/// The quoted string right before each call of `methods` (`Path('/a').write_text(`),
/// at most [`CALLS_MOST`] of each, each read back at most [`CALL_READ_MOST`]
/// bytes.
fn literals_before(script: &str, methods: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for method in methods {
        for (end, _) in script.match_indices(method).take(CALLS_MOST) {
            let mut from = end.saturating_sub(CALL_READ_MOST);
            while !script.is_char_boundary(from) {
                from += 1;
            }
            found.extend(literal_ending_at(&script[from..end]));
        }
    }
    found
}

/// The top-level arguments of each call of `head` (`open(`) in a script,
/// as written: at most [`CALLS_MOST`] calls, each read at most
/// [`CALL_READ_MOST`] characters on and to at most [`CALL_ARGS_MOST`]
/// arguments. A head that is the tail of a longer name (`reopen(`) is no
/// call of it; one after a `.` (`io.open(`, `File.open(`) is.
fn calls(script: &str, head: &str) -> Vec<Vec<String>> {
    let starts_name = head.chars().next().is_some_and(|c| c.is_alphanumeric());
    let mut found = Vec::new();
    for (start, _) in script.match_indices(head) {
        if found.len() >= CALLS_MOST {
            break;
        }
        let before = script[..start].chars().next_back();
        if starts_name && before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let mut args: Vec<String> = Vec::new();
        let mut arg = String::new();
        let mut depth = 0usize;
        let mut quote: Option<char> = None;
        let mut escaped = false;
        for c in script[start + head.len()..].chars().take(CALL_READ_MOST) {
            if let Some(q) = quote {
                arg.push(c);
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
                continue;
            }
            match c {
                '\'' | '"' | '`' => {
                    quote = Some(c);
                    arg.push(c);
                }
                '(' | '[' | '{' => {
                    depth += 1;
                    arg.push(c);
                }
                ')' | ']' | '}' if depth > 0 => {
                    depth -= 1;
                    arg.push(c);
                }
                ')' => break,
                ',' if depth == 0 => {
                    args.push(std::mem::take(&mut arg));
                    if args.len() >= CALL_ARGS_MOST {
                        break;
                    }
                }
                _ => arg.push(c),
            }
        }
        if args.len() < CALL_ARGS_MOST {
            args.push(arg);
        }
        found.push(args.into_iter().map(|arg| arg.trim().to_owned()).collect());
    }
    found
}

/// A whole argument that is one quoted string, without its quotes (a
/// Python prefix such as `r'…'` or `f"…"` too).
fn literal(arg: &str) -> Option<String> {
    let arg = arg.trim();
    let arg = arg.strip_prefix(['r', 'b', 'f', 'u', 'R', 'B', 'F', 'U']).filter(|rest| rest.starts_with(['\'', '"'])).unwrap_or(arg);
    let quote = arg.chars().next().filter(|c| matches!(c, '\'' | '"' | '`'))?;
    let inner = arg.strip_prefix(quote)?.strip_suffix(quote)?;
    (!inner.contains(quote)).then(|| inner.to_owned())
}

/// The quoted string `text` ends with, if it ends with one (`Path('/a'`).
fn literal_ending_at(text: &str) -> Option<String> {
    let text = text.trim_end();
    let quote = text.chars().next_back().filter(|c| matches!(c, '\'' | '"'))?;
    let inner = &text[..text.len() - 1];
    let open = inner.rfind(quote)?;
    Some(inner[open + 1..].to_owned())
}

/// Every quoted string in a script.
fn literals(script: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut chars = script.chars();
    while let Some(c) = chars.next() {
        if matches!(c, '\'' | '"' | '`') {
            let mut text = String::new();
            let mut escaped = false;
            for d in chars.by_ref() {
                if escaped {
                    text.push(d);
                    escaped = false;
                } else if d == '\\' {
                    escaped = true;
                } else if d == c {
                    break;
                } else {
                    text.push(d);
                }
            }
            found.push(text);
        }
    }
    found
}

/// Whether a string a script names looks like a file's path: no spaces, no
/// address, no template, and a folder or an extension.
fn looks_like_path(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || text.len() > PATH_MOST || text.chars().any(char::is_whitespace) || text.contains("://") || text.contains(['{', '}', '%', '$']) || text.starts_with('-') {
        return false;
    }
    if text.contains('/') {
        return text.chars().any(|c| c.is_alphanumeric());
    }
    text.rsplit_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && (1..=8).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) && ext.chars().any(|c| c.is_ascii_alphabetic()))
}

/// A working folder's Git state, read by one `git status` bounded by
/// [`GIT_PROBE_TIMEOUT`]: None when it is not a folder here, not in a Git
/// work tree, or Git cannot say in time. Strictly additive: a folder
/// outside Git is never an error.
///
/// Hardened, as the node's and the hub's other Git calls are: no
/// environment of the hub's but `PATH` and, where a loader's variable had an
/// empty or relative entry beside ones that are kept, those kept: absolute
/// ones and, in `LD_PRELOAD` and `LD_AUDIT`, a library's bare name, looked for
/// where libraries are ([`pill_git_confine::loader_vars`]); no system or global config, nor a
/// global attributes file (`core.attributesfile`); no prompt, no optional
/// locks; it never looks above the home folder for a repository; only the
/// folder itself is looked at (`-- .`); and it is killed if it outlives its
/// time.
/// The repository's own config is not read ([`pill_git_confine`]), so no
/// file watcher, hook, filter or fetch it names is run; nor is a
/// submodule's, as none is looked into.
pub async fn git_facts(dir: &Path) -> Option<GitSettlementFacts> {
    if !tokio::fs::metadata(dir).await.is_ok_and(|meta| meta.is_dir()) {
        return None;
    }
    let at = dir.to_path_buf();
    let git = pill_git_confine::program();
    let mut command = tokio::process::Command::new(&git);
    let holding = tokio::task::spawn_blocking(move || {
        let repo = pill_git_confine::find_repo(&at).ok()??;
        // One found at the home folder or above it is not this folder's own.
        let home = std::env::var_os("HOME").filter(|home| !home.is_empty()).and_then(|home| Path::new(&home).canonicalize().ok());
        let at_home = at.canonicalize().ok() == home;
        if !at_home && home.is_some_and(|home| home.starts_with(repo.work_tree.as_deref().unwrap_or(&repo.git_dir))) {
            return None;
        }
        let args = ["-c", "core.attributesfile=/dev/null", "-c", "core.untrackedCache=false", "status", "--porcelain=v2", "--branch", "--untracked-files=normal", "--ignore-submodules=all", "--", "."];
        pill_git_confine::hold(&git, &at, &args).ok()
    });
    let held = tokio::time::timeout(GIT_PROBE_TIMEOUT, holding).await.ok()?.ok()??;
    // (`held` gives it a `PATH`, with no entry that leads to the folder itself.)
    command.env_clear();
    command.env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_OPTIONAL_LOCKS", "0");
    held.apply(command.as_std_mut());
    command.current_dir(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(GIT_PROBE_TIMEOUT, command.output()).await.ok()?.ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse_status(&String::from_utf8_lossy(&out.stdout)))
}

/// `git status --porcelain=v2 --branch`, read: its branch (none when
/// detached), its head (none before a first commit), and whether anything
/// is changed or untracked.
pub fn parse_status(out: &str) -> GitSettlementFacts {
    let mut facts = GitSettlementFacts::default();
    for line in out.lines() {
        if let Some(oid) = line.strip_prefix("# branch.oid ") {
            let oid = oid.trim();
            if oid != "(initial)" {
                facts.head_sha = Some(oid.chars().take(12).collect());
            }
        } else if let Some(head) = line.strip_prefix("# branch.head ") {
            let head = head.trim();
            if head != "(detached)" {
                facts.branch = Some(head.to_owned());
            }
        } else if line.starts_with("? ") {
            facts.untracked_count += 1;
            facts.dirty = true;
        } else if line.starts_with("1 ") || line.starts_with("2 ") || line.starts_with("u ") {
            facts.dirty = true;
        }
    }
    facts
}

impl Runner {
    fn watch_key(&self) -> usize {
        Arc::as_ptr(&self.config) as usize
    }

    /// Arms the watch: its first sweep, soon after the hub starts, and when
    /// it started (idle time never counts from before that).
    pub(super) fn arm_delegation(&self) {
        let now = self.clock.now();
        self.with_watch(|watch| watch.started_at = now);
        self.later(knobs().sweep_every, Msg::Delegation(Due::Sweep { first: true }));
    }

    fn started_at(&self) -> Millis {
        self.with_watch(|watch| watch.started_at)
    }

    /// This runner's watch, under its lock. A lock poisoned by a panic
    /// elsewhere is said (once) and taken back as it stands: the watch holds
    /// only marks and a time, so no mark is ever dropped for it, and every
    /// one still reaches [`Runner::on_mark`].
    fn with_watch<T>(&self, f: impl FnOnce(&mut Watch) -> T) -> T {
        let mut all = watches().lock().unwrap_or_else(|poisoned| {
            static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
                eprintln!("pill-hub: the delegation watch's lock was poisoned by a panic; it is taken back as it stands and its marks go on");
            }
            watches().clear_poison();
            poisoned.into_inner()
        });
        f(all.entry(self.watch_key()).or_default())
    }

    /// Whether a thread's turn-end probe runs now: an answer to `Settle`
    /// waits until none does, so what was told before it is all handled.
    /// Every probe ends within [`PROBE_DEADLINE`], so it never waits long.
    pub(super) fn delegation_busy(&self) -> bool {
        self.with_watch(|watch| !watch.held.is_empty())
    }

    /// Whether `thread`'s turn-end probe runs now: its end (and any mark
    /// behind it) is on its way to [`Runner::on_mark`] within
    /// [`PROBE_DEADLINE`], so nothing else settles, watches or ends its turn
    /// meanwhile (#26999).
    pub(super) fn delegation_probing(&self, thread: &ThreadId) -> bool {
        self.with_watch(|watch| watch.held.contains_key(thread))
    }

    /// A turn's start or end is written. An end of a thread its parent may
    /// wait on is probed off the loop first ([`Due::Probed`]); a mark of a
    /// thread whose probe runs waits behind it; anything else is handled now.
    pub(super) async fn delegation_mark(&mut self, thread: ThreadId, seq: u64, mark: TurnMark) {
        let held = self.with_watch(|watch| match watch.held.get_mut(&thread) {
            Some(held) => {
                held.push((seq, mark.clone()));
                true
            }
            None => false,
        });
        if held {
            return;
        }
        // A compaction turn of the hub's own is no turn of the record's:
        // nothing it left behind is probed or told. One a restart or a lost
        // connection forgot is held again first.
        if Box::pin(self.lost_compaction_mark(&thread, seq, &mark)).await {
            return;
        }
        Box::pin(self.adopt_compaction_for_mark(&thread, seq, &mark)).await;
        if self.compacting.contains_key(&thread) && Box::pin(self.compaction_mark(&thread, seq, &mark)).await {
            return;
        }
        if !matches!(mark, TurnMark::Ended { .. }) {
            return Box::pin(self.on_mark(thread, seq, mark)).await;
        }
        // Nor is one its node began by itself before the record's was handed,
        // nor an end accounted for already, which ends nothing: probed as the
        // running turn's, what it left behind would be told as that one's,
        // whose own is then never told.
        let accounted = end_accounted(self.transcripts.view(&thread).as_ref(), self.cut_from.get(&thread).copied(), seq);
        if accounted || self.ends_ahead(&thread, &mark).await {
            return Box::pin(self.on_mark(thread, seq, mark)).await;
        }
        // An end of another turn than the one that runs left nothing of this
        // one's behind: never probed as its.
        let Some((turn, folder, git_folder)) = Box::pin(self.probe_of(&thread)).await.filter(|(turn, ..)| mark_matches_turn(self.marked_turn(&thread, &mark).as_ref(), Some(turn))) else {
            return Box::pin(self.on_mark(thread, seq, mark)).await;
        };
        self.with_watch(|watch| watch.held.insert(thread.clone(), Vec::new()));
        let transcripts = self.transcripts.clone();
        let tx = self.tx.clone();
        // The probe, and over it a guard that tells its end exactly once:
        // with its facts, or with none once it hangs past its deadline,
        // panics or is cancelled. Its thread's marks never wait for ever.
        let id = thread.clone();
        let probe = tokio::spawn(async move {
            // Tests only: the probe held while a file is there (#26999), so
            // a test can look at the thread while its end is being probed.
            #[cfg(debug_assertions)]
            super::lifecycle::paused_for_test("PILL_HUB_TEST_PAUSE_PROBE").await;
            let pieces = tokio::task::spawn_blocking(move || turn_pieces(&transcripts, &id, seq)).await.unwrap_or_default();
            let (changed_files, more_files) = changed_files(&pieces, folder.as_deref().map(Path::new));
            let git = match git_folder {
                Some(folder) => git_facts(Path::new(&folder)).await,
                None => None,
            };
            SettlementFacts { turn: None, changed_files, more_files, closed_items: Vec::new(), deliverables: Vec::new(), git }
        });
        tokio::spawn(async move {
            let abort = probe.abort_handle();
            let facts = match tokio::time::timeout(PROBE_DEADLINE, probe).await {
                Ok(Ok(facts)) => Some((turn, facts)),
                Ok(Err(why)) => {
                    eprintln!("pill-hub: the settlement probe of {thread}'s turn ended early ({why}); its end is told with no facts");
                    None
                }
                Err(_) => {
                    abort.abort();
                    eprintln!("pill-hub: the settlement probe of {thread}'s turn ran past {PROBE_DEADLINE:?}; its end is told with no facts");
                    None
                }
            };
            let _ = tx.send(Msg::Delegation(Due::Probed(Box::new(Probed { thread, seq, mark, facts }))));
        });
    }

    /// Whether `thread`'s ending turn is probed: its turn, its working
    /// folder (the files it changed are said relative to it), and the
    /// folder its Git state may be read in. Probed when its parent (or
    /// starter) is there, whether or not it waits on it yet (a parent that
    /// joins it later is told the same); Git only as [`may_probe_folder`]
    /// allows. Nothing here touches the disk: whether the folder is there
    /// is the probe's to see, off the loop.
    async fn probe_of(&self, thread: &ThreadId) -> Option<(pill_proto::TurnId, Option<String>, Option<String>)> {
        let row = self.thread(thread).await?;
        let turn = row.turn.clone().filter(|_| row.state == ThreadState::Running)?;
        let (parent, _) = waited_parent_of(&row)?;
        let parent = self.thread(parent).await?;
        if parent.state == ThreadState::Archived {
            return None;
        }
        let folder = match row.folder.clone() {
            Some(folder) if !folder.trim().is_empty() => {
                let (role, project) = (row.role.clone(), row.project.clone());
                let read = self
                    .record
                    .read(move |store| {
                        let role = match &role {
                            Some(role) => store.find::<Role>(role.as_str())?,
                            None => None,
                        };
                        let project = match &project {
                            Some(project) => store.find::<Project>(project.as_str())?,
                            None => None,
                        };
                        Ok((role, project, store.find::<Workspace>(WORKSPACE_KEY)?, store.all::<Place>()?))
                    })
                    .await
                    .ok();
                read.and_then(|(role, project, workspace, places)| {
                    let effective = effective_target(&row, role.as_ref(), project.as_ref(), workspace.as_ref());
                    let mut local: Vec<NodeId> = places.iter().filter(|p| p.location == Where::Here).filter_map(|p| p.node.clone()).collect();
                    local.extend(workspace.as_ref().and_then(|w| w.local_node.clone()));
                    let place_here = row.place.as_ref().is_some_and(|id| places.iter().any(|p| &p.id == id && p.location == Where::Here));
                    let ran_on = self.transcripts.view(thread).and_then(|view| view.runner());
                    may_probe_folder(effective.as_ref(), ran_on.as_ref(), place_here, &local).then_some(folder)
                })
            }
            _ => None,
        };
        Some((turn, row.folder.clone(), folder))
    }

    /// A turn's probe is done: its facts are kept, its end handled, then the
    /// marks of the thread that waited behind it, in order.
    async fn on_probed(&mut self, thread: ThreadId, seq: u64, mark: TurnMark, facts: Option<(pill_proto::TurnId, SettlementFacts)>) {
        if let Some((turn, facts)) = facts.filter(|(_, facts)| !facts.is_empty()) {
            let note = DelegationNote::Settled { thread: thread.clone(), turn: turn.clone(), facts };
            let _ = self.record.hub(format!("settled:{thread}:{turn}"), Command::HubDelegation(Delegation { note })).await;
        }
        Box::pin(self.on_mark(thread.clone(), seq, mark)).await;
        let behind = self.with_watch(|watch| watch.held.remove(&thread)).unwrap_or_default();
        for (seq, mark) in behind {
            Box::pin(self.delegation_mark(thread.clone(), seq, mark)).await;
        }
    }

    /// What the watch is due to do now.
    pub(super) async fn on_delegation(&mut self, due: Due) {
        match due {
            Due::Sweep { first } => {
                if first {
                    Box::pin(self.arm_wait_timeouts()).await;
                }
                Box::pin(self.sweep_orphan_claims()).await;
                self.later(knobs().sweep_every, Msg::Delegation(Due::Sweep { first: false }));
            }
            Due::WaitTimeout { thread } => Box::pin(self.on_wait_timeout(thread)).await,
            Due::Probed(probed) => {
                let Probed { thread, seq, mark, facts } = *probed;
                Box::pin(self.on_probed(thread, seq, mark, facts)).await
            }
        }
    }

    /// A wait may have timed out: the record says, and a wait still there
    /// (its time not come by the record's clock, or the command refused)
    /// is armed again, never lost until a restart.
    async fn on_wait_timeout(&mut self, thread: ThreadId) {
        let now = self.clock.now();
        let id = format!("wait-timeout:{thread}:{now}");
        let sent = self.record.hub(id, Command::HubDelegation(Delegation { note: DelegationNote::WaitTimedOut { thread: thread.clone() } })).await;
        let failed = !matches!(&sent, Ok(applied) if matches!(applied.output, Output::Done | Output::Skipped { .. }));
        let Some(row) = self.thread(&thread).await else { return };
        if let Some(until) = row.helper_wait_until.filter(|_| row.state != ThreadState::Archived) {
            let floor = if failed { 1_000 } else { 50 };
            let after = Duration::from_millis(until.saturating_sub(self.clock.now()).max(floor) as u64);
            self.later(after, Msg::Delegation(Due::WaitTimeout { thread }));
        }
    }

    /// Waits set before the hub started that time out: each is armed again.
    async fn arm_wait_timeouts(&mut self) {
        let Ok(rows) = self.record.read(|store| store.all::<Thread>()).await else { return };
        let now = self.clock.now();
        for row in rows.into_iter().filter(|row| row.state != ThreadState::Archived) {
            if let Some(until) = row.helper_wait_until {
                let after = Duration::from_millis(until.saturating_sub(now).max(0) as u64);
                self.later(after, Msg::Delegation(Due::WaitTimeout { thread: row.id }));
            }
        }
    }

    /// The events bear on delegated work: a wait set with a time out is
    /// armed; an ask that holds up a thread a parent waits on to be woken on
    /// a block is told to the record: a blocking one, or its harness's own
    /// ([`AskFrom::Harness`]), never marked blocking though the turn that
    /// asked stands still until it is answered. Any other is not told: the
    /// thread works on, and its end is told as any is.
    pub(super) async fn delegation_events(&mut self, events: &[Event]) {
        for event in events {
            match event.kind {
                EventKind::ThreadHelperWaitSet if event.row.kind == RowKind::Thread => {
                    let (Ok(thread), Some(until)) = (ThreadId::parse(&event.row.id), event.detail["until"].as_i64()) else { continue };
                    let after = Duration::from_millis(until.saturating_sub(self.clock.now()).max(0) as u64);
                    self.later(after, Msg::Delegation(Due::WaitTimeout { thread }));
                }
                EventKind::AskRaised if event.row.kind == RowKind::Ask => {
                    let id = event.row.id.clone();
                    // By its key alone, on the point look-up readers: a
                    // raised ask never waits behind the shared queue's long
                    // reads before the runner takes its next batch.
                    let Ok(Some(ask)) = self.record.read_fast(move |store| store.find::<Ask>(&id)).await else { continue };
                    if ask.state != AskState::Open || !(ask.blocking || ask.from == AskFrom::Harness) {
                        continue;
                    }
                    let Some(child) = ask.thread.clone() else { continue };
                    let Some(row) = self.thread(&child).await else { continue };
                    let Some((parent, _)) = waited_parent_of(&row) else { continue };
                    let Some(parent) = self.thread(parent).await else { continue };
                    if !parent.helper_wake_on_blocked || !parent.waits_on_helpers.contains(&child) {
                        continue;
                    }
                    // Unread, it is told: the record skips what its Hive was
                    // told of already itself.
                    let of = (ask.clone(), parent);
                    if self.record.read_fast(move |store| hive_was_told(store, &of.0, &of.1)).await.unwrap_or(false) {
                        continue;
                    }
                    let why = format!("it raised an ask (\u{201c}{}\u{201d}, {})", ask.title.trim(), ask.id);
                    let note = DelegationNote::Blocked { thread: child, why };
                    let _ = self.record.hub(format!("blocked:{}", ask.id), Command::HubDelegation(Delegation { note })).await;
                }
                _ => {}
            }
        }
    }

    /// The zero-token orphaned-claim watchdog ([`orphan_of`], then the
    /// record's `thread_live_wait`). Each read goes through an index.
    pub(super) async fn sweep_orphan_claims(&mut self) {
        let knobs = knobs();
        let now = self.clock.now();
        let started_at = self.started_at();
        let claimed = match self.record.read_fast(|store| store.claimed_open_items()).await {
            Ok(claimed) => claimed,
            Err(why) => {
                eprintln!("pill-hub: the orphaned-claim sweep could not read the claimed items: {why}");
                return;
            }
        };
        self.keep_held_claims_alive(&claimed, now, &knobs).await;
        for item in claimed.into_iter().filter(|item| item.open_waits().next().is_none()) {
            let Some(holder) = item.claim.as_ref().map(|claim| claim.thread.clone()) else { continue };
            let Some(thread) = self.thread(&holder).await else { continue };
            let starter = match waited_parent_of(&thread) {
                Some((starter, _)) if thread.last_turn.is_none() => self.thread(starter).await,
                _ => None,
            };
            let Some(orphan) = orphan_of(&item, &thread, starter.as_ref(), now, started_at, &knobs) else { continue };
            // A project's Hive coordinates with its claims between turns.
            if self.is_hive(&thread).await {
                continue;
            }
            let (id, of) = (thread.id.clone(), item.id.clone());
            let waits = self.record.read(move |store| store.thread_live_wait(&id, Some(&of))).await;
            if !matches!(waits, Ok(None)) {
                continue;
            }
            let epoch = item.claim.as_ref().map_or(0, |claim| claim.epoch);
            match orphan {
                Orphan::Kick => {
                    // As a claim's own kickoff says it: its title and brief.
                    let text = SqliteStore::orphan_kickoff(&item);
                    let send = Command::ThreadSend(ThreadText { thread: thread.id.clone(), text, mentions: Vec::new(), execution_target: None, draft: None });
                    let _ = self.record.hub(format!("{ORPHAN_KICK}{}:{epoch}", item.id), send).await;
                }
            }
        }
    }

    /// The keepalive of claims held by threads the hub will run again, by
    /// the sweep's own read of the claimed items (`claimed`):
    ///
    /// - A thread whose turn waits to run again: a turn held after a passing
    ///   overload (529, 503, other 5xx: in `retrying`, held, its claims as
    ///   they were) or waiting on a lease or a sign-in, that its usage-limit
    ///   watch does not hold (that watch's periodic look keeps those).
    /// - A turn run again after a passing fault that waits to be handed over
    ///   ([`Runner::resume_epochs`]), minutes in a provider's outage: its
    ///   claims as it faulted, or one lapsing meanwhile would fence it. Also
    ///   where a usage-limit watch still names it, held at a limit before it
    ///   ran again: that watch's look lets it go, and renews nothing for it.
    /// - A thread waiting on a job queued or running now whose end wakes it
    ///   (`notify_on_end`), until the job ends. An archived thread, which no
    ///   job's end wakes, is left be.
    /// - A thread waiting in the queue for its role to have room (its
    ///   `at_once`), until it is let in: it takes no turn to renew in. Not
    ///   one held back by its project or the hub, paused or stopped, nor one
    ///   that could not start were there room everywhere
    ///   ([`SqliteStore::role_room_waiters`]).
    ///
    /// The live jobs and the queue are read only where a claim of a thread
    /// not named before them is due: a sweep with none due reads nothing
    /// more. One of the two not read keeps nothing alive by it, and never
    /// stops the other.
    ///
    /// Each live claim whose lease ends within the margin (at least twice
    /// the sweep's period) is renewed by the hub
    /// ([`Runner::queue_parked_claim_renewals`]) for
    /// [`super::limits::parked_renewal_lease`].
    async fn keep_held_claims_alive(&self, claimed: &[Item], now: Millis, knobs: &Knobs) {
        let sweep_every_ms = Millis::try_from(knobs.sweep_every.as_millis()).unwrap_or(super::limits::LIMIT_LEASE_RENEW_MARGIN_MS);
        let margin = super::limits::LIMIT_LEASE_RENEW_MARGIN_MS.max(sweep_every_ms.saturating_mul(2));
        let lease = super::limits::parked_renewal_lease(margin, sweep_every_ms);
        let watched = |thread: &ThreadId| self.limit_watch.harnesses.values().any(|watch| watch.held.contains(thread));
        for (thread, held) in &self.retrying {
            if held.held && !watched(thread) {
                self.queue_parked_claim_renewals(claimed, thread, Some(held.claims.as_slice()), now, margin, lease);
            }
        }
        for (thread, epoch) in &self.resume_epochs {
            self.queue_parked_claim_renewals(claimed, thread, Some(epoch.claims.as_slice()), now, margin, lease);
        }
        let retried = |thread: &ThreadId| self.retrying.get(thread).is_some_and(|held| held.held);
        let waiting: HashSet<&ThreadId> = self.lease_held.keys().chain(self.signin_held.keys()).collect();
        for thread in &waiting {
            if !retried(thread) && !watched(thread) {
                self.queue_parked_claim_renewals(claimed, thread, None, now, margin, lease);
            }
        }
        // The other threads with a live claim due, by the renewal's own rule.
        let due_other: HashSet<&ThreadId> = claimed
            .iter()
            .filter_map(|item| item.claim.as_ref())
            .filter(|claim| claim.lease_until > now && claim.lease_until.saturating_sub(now) <= margin)
            .map(|claim| &claim.thread)
            .filter(|thread| !waiting.contains(thread) && !retried(thread) && !watched(thread) && !self.resume_epochs.contains_key(*thread))
            .collect();
        if due_other.is_empty() {
            return;
        }
        let on_jobs = self.record.read_fast(|store| store.threads_with_active_notify_jobs()).await.unwrap_or_else(|why| {
            eprintln!("pill-hub: the claim keepalive could not read the threads waiting on a job: {why}");
            HashSet::new()
        });
        let (on_jobs, others): (Vec<&ThreadId>, Vec<&ThreadId>) = due_other.into_iter().partition(|thread| on_jobs.contains(*thread));
        for thread in on_jobs {
            if self.thread(thread).await.is_some_and(|row| row.state != ThreadState::Archived) {
                self.queue_parked_claim_renewals(claimed, thread, None, now, margin, lease);
            }
        }
        if others.is_empty() {
            return;
        }
        let asked: Vec<ThreadId> = others.into_iter().cloned().collect();
        match self.record.read_fast(move |store| store.role_room_waiters(&asked, now)).await {
            Ok(waiting) => {
                for thread in &waiting {
                    self.queue_parked_claim_renewals(claimed, thread, None, now, margin, lease);
                }
            }
            Err(why) => eprintln!("pill-hub: the claim keepalive could not read the threads waiting for their role's room: {why}"),
        }
    }

    /// Whether `thread` is its project's Hive.
    async fn is_hive(&self, thread: &Thread) -> bool {
        let thread = thread.clone();
        self.record.read_fast(move |store| is_hive_in(store, &thread)).await.unwrap_or(false)
    }
}

/// Whether `thread` is its project's Hive: in that very project's `hive` role
/// (`derive::is_hive`).
fn is_hive_in(store: &SqliteStore, thread: &Thread) -> Result<bool, StoreError> {
    let Some(role) = &thread.role else { return Ok(false) };
    Ok(store.find::<Role>(role.as_str())?.is_some_and(|role| {
        role.project_role == Some(ProjectRole::Hive) && matches!(&role.scope, Scope::Project { project: of } if thread.project.as_ref() == Some(of))
    }))
}

/// Whether `ask` is one the Hive of `parent`'s project answers, and `parent`
/// is that Hive. The ask told a thread of that Hive as it was raised
/// (`parent`, or another beside it), so `parent` is not woken on it a second
/// time. Outside a project nobody was told of it yet, so a parent there is.
fn hive_was_told(store: &SqliteStore, ask: &Ask, parent: &Thread) -> Result<bool, StoreError> {
    Ok(ask.for_hive.is_some() && ask.project.is_some() && ask.project == parent.project && is_hive_in(store, parent)?)
}

/// The pieces of the turn whose end is piece `seq`, lowest first, each
/// action with what it was given: the newest pieces up to its end are read
/// for its start mark, then the turn's own pieces with their detail. This
/// reads the disk: call it off the async threads.
fn turn_pieces(transcripts: &crate::transcripts::Transcripts, thread: &ThreadId, seq: u64) -> Vec<EntryFrame> {
    let tail = transcripts.read_before(thread, seq.saturating_add(1), TURN_PIECES_MOST).unwrap_or_default();
    let Some(start) = tail.iter().rev().find(|piece| matches!(piece.turn, Some(TurnMark::Started { .. }))).map(|piece| piece.seq) else {
        // Its start is past what is read: what is read stands, read again
        // with its detail.
        let Some(first) = tail.first().map(|piece| piece.seq) else { return tail };
        return match transcripts.read(thread, first.saturating_sub(1), tail.len(), true) {
            Ok(pieces) => pieces.into_iter().filter(|piece| piece.seq <= seq).collect(),
            Err(_) => tail,
        };
    };
    let count = usize::try_from(seq.saturating_sub(start).saturating_add(1)).unwrap_or(TURN_PIECES_MOST).min(TURN_PIECES_MOST);
    match transcripts.read(thread, start.saturating_sub(1), count, true) {
        Ok(pieces) => pieces.into_iter().filter(|piece| piece.seq <= seq).collect(),
        Err(_) => tail,
    }
}

#[cfg(test)]
mod tests {
    use pill_proto::{Actor, Envelope};
    use pill_record::RecordStore;
    use serde_json::json;

    use super::*;

    /// A raised ask's parent is passed over only where it is the Hive the ask
    /// is for. A parent that is no Hive is told, and so is a Hive parent of an
    /// ask only the member answers, of another project's, and of one raised
    /// outside projects.
    #[test]
    fn a_raised_ask_skips_only_a_parent_that_is_the_hive_it_is_for() {
        let mut store = SqliteStore::in_memory().unwrap();
        let now: Millis = 1_800_000_000_000;
        let me = Actor::Member { member: store.init("A workspace", "The owner", now).unwrap() };
        let mut n = 0;
        let mut send = |store: &mut SqliteStore, actor: &Actor, name: &str, args: Value| {
            n += 1;
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            store.apply(&Envelope::new(format!("c{n}"), actor.clone(), command), now).unwrap_or_else(|refused| panic!("{name}: {refused}")).output
        };
        let made = |output: Output| match output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let agent = |id: &str| Actor::Thread { thread: id.parse().unwrap() };
        let thread = |store: &SqliteStore, id: &str| store.find::<Thread>(id).unwrap().unwrap();
        let choice = json!({ "id": "p", "kind": "choice", "question": "Which?", "options": [{ "id": "a", "label": "A", "consequence": "Builds A." }, { "id": "b", "label": "B", "consequence": "Builds B." }] });
        let mut spend = pill_proto::PartKind::Spend.example();
        spend["id"] = json!("p");

        // Each project's Hive, a worker it started, and one the worker did.
        let mut rows = Vec::new();
        for name in ["Web", "Docs"] {
            let project = made(send(&mut store, &me, "project.create", json!({ "name": name })));
            let hive = made(send(&mut store, &me, "thread.create", json!({ "project": project, "title": "Hive" })));
            let worker = made(send(&mut store, &agent(&hive), "thread.create", json!({ "title": "The lead" })));
            let helper = made(send(&mut store, &agent(&worker), "thread.create", json!({ "title": "The builder" })));
            rows.push((hive, worker, helper));
        }
        let mut asks = |store: &mut SqliteStore, by: &str, part: &Value| match send(store, &agent(by), "ask.raise", json!({ "title": "Which branch to build", "context": "The choice decides which fix ships first.", "blocking": true, "parts": [part] })) {
            Output::Raised { ask } => store.find::<Ask>(ask.id.as_str()).unwrap().unwrap(),
            other => panic!("{other:?}"),
        };
        let (hive, worker, helper) = &rows[0];
        assert!(is_hive_in(&store, &thread(&store, hive)).unwrap() && !is_hive_in(&store, &thread(&store, worker)).unwrap(), "the premise");
        // The role of another project's Hive makes no Hive of this one, nor
        // does its own outside projects.
        let borrowed = Thread { role: thread(&store, &rows[1].0).role, ..thread(&store, hive) };
        assert!(borrowed.role.is_some() && !is_hive_in(&store, &borrowed).unwrap(), "another project's Hive role");
        assert!(!is_hive_in(&store, &Thread { project: None, ..thread(&store, hive) }).unwrap(), "outside projects");

        let of_worker = asks(&mut store, worker, &choice);
        assert!(of_worker.for_hive.is_some() && of_worker.project.is_some(), "the premise: {of_worker:?}");
        assert!(hive_was_told(&store, &of_worker, &thread(&store, hive)).unwrap(), "its Hive was told as it was raised");
        assert!(!hive_was_told(&store, &of_worker, &thread(&store, &rows[1].0)).unwrap(), "another project's Hive was not");

        let of_helper = asks(&mut store, helper, &choice);
        assert!(of_helper.for_hive.is_some(), "the premise: {of_helper:?}");
        assert!(!hive_was_told(&store, &of_helper, &thread(&store, worker)).unwrap(), "a parent that is no Hive is told");

        let members = asks(&mut store, worker, &spend);
        assert_eq!(members.for_hive, None, "the premise");
        assert!(!hive_was_told(&store, &members, &thread(&store, hive)).unwrap(), "the member's ask: its Hive parent is told");

        let outside = Ask { project: None, ..of_worker };
        assert!(!hive_was_told(&store, &outside, &Thread { project: None, ..thread(&store, hive) }).unwrap(), "outside projects nobody was told yet");
    }
}
