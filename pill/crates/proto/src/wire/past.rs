//! Past sessions, files on the node, saving them back, sign-ins, updates and searches.

use super::*;

// ---------------------------------------------------------------------------
// Past sessions
// ---------------------------------------------------------------------------
//
// A folder of past sessions on a node is a source. The node reads it where it
// lies and never writes to it. It keeps its own index of the folder and sends
// the index's rows as they change ([`SessionsFrame`]), each with the
// session's entries ([`SessionBody`]), so the hub keeps every session whole
// and Memory, recall and reading run on the hub even when the node is away.
// A session the hub does not hold whole yet is read from its node when asked
// for ([`ReadSession`]). Text search is the hub's.

/// What a source's sessions are written in.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceFormat {
    /// pill.dev's open session format.
    Open,
    /// The sessions a harness keeps itself, read by the shape in that
    /// harness's settings ([`HarnessSettings::sessions`]).
    Harness { harness: String },
}

/// Read a folder of past sessions from now on, or, with `remove`, no longer.
/// A source is named by its folder: adding one the node already reads
/// changes nothing but its format.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceOrder {
    pub id: String,
    /// The folder, on the node. `~/` at the start is the node's home folder.
    pub folder: String,
    pub format: SourceFormat,
    #[serde(default)]
    pub remove: bool,
    /// Read it again from the start: `Some(false)` walks it again and reads
    /// what changed, `Some(true)` reads every file again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again: Option<bool>,
}

/// How a source stands. Sent when that changes, and whole again after every
/// reconnect.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceStateFrame {
    /// The folder, as the hub named it in [`SourceOrder`].
    pub source: String,
    pub state: SourceState,
    /// Why, for `offline` and `failed`.
    #[serde(default)]
    pub reason: Option<String>,
    /// Files in the folder that are sessions by their name.
    #[serde(default)]
    pub found: u64,
    /// Sessions in the index.
    #[serde(default)]
    pub sessions: u64,
    /// Files that look like sessions and could not be read as one, and why
    /// the first of them could not.
    #[serde(default)]
    pub skipped: u64,
    #[serde(default)]
    pub skipped_why: Option<String>,
    /// Folders (or entries) under it that could not be read (a permission
    /// the node lacks, a read interrupted twice), and why the first could
    /// not.
    #[serde(default)]
    pub unreadable: u64,
    #[serde(default)]
    pub unreadable_why: Option<String>,
    /// The last version of the source's index.
    #[serde(default)]
    pub version: u64,
    pub at: Millis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceState {
    Indexing,
    Ready,
    /// The folder is not there now: a disk that is not in, say. Its rows
    /// stay as they were.
    Offline,
    Failed,
}

/// The last version of a source's index the hub holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceHave {
    pub source: String,
    pub version: u64,
}

/// Rows of a source's index that are new or changed, in the order of their
/// versions. Each change to the index gives the row it changes the next
/// version of that source, so the hub keeps the highest version it has
/// taken, and after a reconnect says it in [`Welcome::sources`].
///
/// With `bodies`, every row that is not removed has its entries sent after
/// it: in this frame, or for a long session in the frames that follow, before
/// any later row of the source. The hub says in [`Welcome::sources`] only the
/// versions it holds whole, so a session cut off by a reconnect is sent again
/// from its start. Without `bodies` (a node from before), rows come alone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionsFrame {
    pub source: String,
    pub rows: Vec<SessionRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bodies: Option<Vec<SessionBody>>,
}

/// Entries of one session, from number `from`, for the hub to keep.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionBody {
    pub id: String,
    /// The version of the row these entries are of.
    pub version: u64,
    #[serde(default)]
    pub from: u64,
    /// With `from` above 0 on the first part of a version: the session's
    /// first `from` entries are those of version `base`, which the hub was
    /// sent before, so only what was added comes. A hub that does not hold
    /// them leaves the part out and asks for the session again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<u64>,
    #[serde(default)]
    pub entries: Vec<PastEntry>,
    /// The session's last entry is in this part.
    #[serde(default)]
    pub done: bool,
    /// Why the session could not be read whole. The hub then reads it from
    /// its node when it is opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One past session, as the index has it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionRow {
    /// The session's own id: unique in its source and never changed.
    pub id: String,
    pub version: u64,
    /// The session is gone from the folder. The rest of the row is empty.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
    /// The file, under the source's folder.
    #[serde(default)]
    pub path: String,
    /// Its title, or else the first line of its first message.
    #[serde(default)]
    pub title: String,
    /// The first message the person wrote, cut to a few thousand characters.
    #[serde(default)]
    pub first: String,
    #[serde(default)]
    pub began: Option<Millis>,
    /// When it last changed.
    #[serde(default)]
    pub changed: Millis,
    /// The folder it worked in.
    #[serde(default)]
    pub folder: Option<String>,
    /// The size of its file, in bytes.
    #[serde(default)]
    pub size: u64,
    /// The id of the session that started this one, for a helper.
    #[serde(default)]
    pub parent: Option<String>,
    /// A name that keeps sessions together, and the harness and model it was
    /// done with, as the session says them. Free text.
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}

/// Read one past session: its entries from number `from` (counted from 0),
/// at most `limit` of them. The node answers with [`SessionPage`] under the
/// same `id`. Reading changes nothing, so it is not noted as done: asked
/// again, it is answered again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReadSession {
    pub id: String,
    pub source: String,
    pub session: String,
    #[serde(default)]
    pub from: u64,
    #[serde(default)]
    pub limit: Option<u32>,
}

// --- files on the node ------------------------------------------------------

/// List a folder on the node, a page at a time, sorted by name. Every path
/// must lie inside one of `within`: the places the person or thread may
/// read, which the hub names. Answered by a [`FolderPage`] under the same
/// `id`; a read changes nothing and is answered each time it is asked.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ListFolder {
    pub id: String,
    pub path: String,
    pub within: Vec<String>,
    /// The name the previous page ended at; the page starts after it.
    #[serde(default)]
    pub after: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
    /// A member's own read (the hub's file explorer, a file in a thread):
    /// anything the node's user may read, `within` and the folders never
    /// read aside. Never set for an agent's read. A node that does not know
    /// it reads inside `within`, as before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unrestricted: bool,
    /// An agent's `unrestricted` read, held to sealed compartments' walls:
    /// the threads whose own folders in the node's state
    /// (`<data>/threads/<thread>`, `<data>/sandbox-packs/<thread>`) it may
    /// list or read, every other's said to be missing, and the node's own
    /// record (`<data>/node.sqlite3`) never read, whatever path or link
    /// leads there. `None`: the member's or the hub's own read, held to
    /// nothing. A node from before reads as `None`; the hub holds what it
    /// answers to the walls again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_threads: Option<Vec<String>>,
    /// How many levels down to list ([`FILES_AGENT_READS_FEATURE`]): 1 (or
    /// none) is the folder alone, as before; more lists what lies under it
    /// too, each entry's `name` its path from the folder (`src/main.rs`),
    /// the whole tree sorted by that path and cut into pages by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<u32>,
    /// Only entries whose path from the folder (or, for a pattern with no
    /// `/`, whose name) matches this glob (`*.rs`, `src/**/*.ts`). Folders
    /// are still gone into below `depth`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glob: Option<String>,
    /// Below the first level: dot files and folders too. Left out: not
    /// below the first level, and the first level as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_hidden: Option<bool>,
    /// Below the first level: noisy folders too (`.git`, `node_modules`,
    /// `target`, `.next`, `dist`, `build`, `__pycache__`). Left out: never
    /// gone into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_ignored: Option<bool>,
    /// Only folders are named, whatever else is there, and never one that
    /// holds keys or logins ([`FILES_FOLDER_POLICY_FEATURE`]): left out
    /// before the page is cut, so a page and its `after` are of folders. A
    /// folder that lies, links followed, inside one of `within` or inside
    /// `thread`'s own is listed whole all the same.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folders_only: bool,
    /// The thread a `folders_only` listing is for: its own folder in the
    /// node's state is one of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FolderPage {
    pub id: String,
    pub path: String,
    #[serde(default)]
    pub entries: Vec<FolderEntry>,
    /// Where the next page starts (pass it as `after`); none when this is
    /// the last.
    #[serde(default)]
    pub after: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    /// The machine that answered, as the hub says it to a client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// Why it failed, for the app to act on, beside `error`.
    #[serde(flatten)]
    pub failure: ReadFailure,
    /// A listing more than one level deep ([`ListFolder::depth`]) that
    /// stopped before it had seen the whole tree (too many entries to
    /// walk): what it gives is all there is of what it saw. Left out
    /// otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
    /// The answer to a `folders_only` listing: whether it names folders
    /// alone, or (inside an allowed folder) everything. None from a node
    /// that does not know the word, which listed everything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folders_only: Option<bool>,
    /// A thread's own listing, held to its places, left out an entry of this
    /// folder for its name or what it is (a key, a login), never which:
    /// what copies a folder whole refuses it rather than hand on part of it.
    /// Never set for what a sealed compartment hides, which is never told
    /// of. For the hub alone, which passes it on to nobody; left out by an
    /// older node.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub withheld: bool,
}

/// Why a listing or a read failed, when the system says so: a volume gone,
/// a permission not given, a folder the system will not read. Each field
/// left out when it is not known; `error` says it in words either way.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadFailure {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<crate::node_files::VolumeStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_kind: Option<crate::node_files::PermissionKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_subject: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl ReadFailure {
    pub fn is_empty(&self) -> bool {
        *self == ReadFailure::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderEntry {
    pub name: String,
    pub kind: FileKind,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub modified: Option<Millis>,
    /// A dot file, or one the system marks hidden.
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    #[default]
    File,
    Folder,
    Link,
    Other,
}

/// Read `length` bytes of a file from `offset` (at most 1 MiB a piece).
/// Answered by a [`FilePiece`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReadFile {
    pub id: String,
    pub path: String,
    pub within: Vec<String>,
    #[serde(default)]
    pub offset: u64,
    #[serde(default)]
    pub length: Option<u64>,
    /// Read for this thread: the folder the node gave it of its own is
    /// within too, and a path that is not absolute is in the folder it
    /// works in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// A member's own read, as [`ListFolder::unrestricted`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unrestricted: bool,
    /// An agent's read held to sealed compartments' walls, as
    /// [`ListFolder::allowed_threads`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_threads: Option<Vec<String>>,
    /// Read by lines from this one, counted from 1, `length` the most bytes
    /// given ([`FILES_AGENT_READS_FEATURE`]). Never with `tail_lines` or an
    /// `offset`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_line: Option<u32>,
    /// Read by lines up to this one, counted from 1, and with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    /// Read the last lines of the file, this many.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tail_lines: Option<u32>,
    /// A read by lines with each line's number before it (`   12\t`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_numbers: Option<bool>,
}

impl ReadFile {
    /// Whether it reads by lines: any of `start_line`, `end_line` or
    /// `tail_lines` named.
    pub fn by_lines(&self) -> bool {
        self.start_line.is_some() || self.end_line.is_some() || self.tail_lines.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FilePiece {
    pub id: String,
    pub path: String,
    #[serde(default)]
    pub offset: u64,
    /// The whole file's size.
    #[serde(default)]
    pub size: u64,
    /// The piece, when it is text (UTF-8, cut at a character's edge).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The piece, in base64, when it is not text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base64: Option<String>,
    /// How many bytes the piece holds.
    #[serde(default)]
    pub length: u64,
    #[serde(default)]
    pub error: Option<String>,
    /// The machine that answered, as [`FolderPage::node`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// Why it failed, as [`FolderPage::failure`].
    #[serde(flatten)]
    pub failure: ReadFailure,
    /// A read by lines ([`ReadFile::by_lines`]): how many lines the whole
    /// file has, when it was counted (a very large file's are not).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_lines: Option<u32>,
    /// A read by lines: the first line the piece holds, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_line: Option<u32>,
    /// A read by lines: the last line the piece holds, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    /// A read by lines cut short by `length` before the lines asked for
    /// were all given: read on from `end_line + 1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
}

/// Search a folder: file names, or file contents line by line. Files and
/// folders that `.gitignore`, `.ignore` and the like leave out, and hidden
/// ones, are left out. Matches stream back in [`SearchFound`] frames under
/// the same `id` until the search ends, `limit` is reached or a
/// [`StopSearch`] arrives.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SearchFiles {
    pub id: String,
    pub folder: String,
    pub within: Vec<String>,
    pub query: String,
    #[serde(default)]
    pub what: SearchWhat,
    /// `query` is a regular expression; otherwise it is plain text.
    #[serde(default)]
    pub regex: bool,
    /// Whether case counts. Not said: it counts only when the query holds a
    /// capital letter.
    #[serde(default)]
    pub case: Option<bool>,
    #[serde(default)]
    pub limit: Option<u32>,
    /// For a name search: the system's own index may answer, where there is
    /// one that covers the folder.
    #[serde(default)]
    pub index: bool,
    /// An agent's or a member's own search, as [`ListFolder::unrestricted`]:
    /// any folder the node's user may read (`~` the home folder), `within`
    /// aside ([`FILES_AGENT_READS_FEATURE`]). A node from before searches
    /// inside `within` alone, so one sent none finds nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unrestricted: bool,
    /// An agent's search held to sealed compartments' walls, as
    /// [`ListFolder::allowed_threads`]: nothing under a walled folder is
    /// looked at or named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_threads: Option<Vec<String>>,
    /// The thread a search held to `within` is for: its own folder in the
    /// node's state is one of them ([`FILES_FOLDER_POLICY_FEATURE`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// Only files whose path from the folder (or, for a pattern with no
    /// `/`, whose name) matches this glob.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glob: Option<String>,
    /// For a contents search: this many lines before and after each match
    /// too, at most [`SEARCH_CONTEXT_MOST`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_lines: Option<u32>,
}

/// The most lines of context a search gives on each side of a match.
pub const SEARCH_CONTEXT_MOST: u32 = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchWhat {
    #[default]
    Names,
    Contents,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StopSearch {
    pub id: String,
}

// --- machine telemetry --------------------------------------------------------

/// Say this machine's telemetry now. Each read keeps the node's sampler
/// going a while longer ([`crate::telemetry::TELEMETRY_IDLE_MS`]); with no
/// read it stops.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReadMachineTelemetry {
    pub id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MachineTelemetryFrame {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telemetry: Option<crate::telemetry::MachineTelemetry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

// --- volumes, Quick Go-To and recent files ----------------------------------

/// Say the node's volumes. `fresh` looks again now; otherwise what the
/// node holds is said, looked at again only when the mounts change.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ListVolumes {
    pub id: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fresh: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VolumesPage {
    pub id: String,
    /// `macos`, `linux` or `windows`.
    #[serde(default)]
    pub os: String,
    #[serde(default)]
    pub home: String,
    #[serde(default)]
    pub volumes: Vec<crate::node_files::Volume>,
    /// Goes up whenever the mounts or any volume's status change.
    #[serde(default)]
    pub volumes_rev: u64,
    #[serde(default)]
    pub refreshed_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Quick Go-To on the node: answered at once from what is indexed, never
/// waiting for a walk. `roots` are folders the hub knows the node's
/// projects work in, indexed beside Home and the ready volumes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FindFiles {
    pub id: String,
    #[serde(default)]
    pub query: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    #[serde(default)]
    pub kind: crate::node_files::FindKind,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_hidden: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fresh: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roots: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FilesFound {
    pub id: String,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub hits: Vec<crate::node_files::FindHit>,
    #[serde(default)]
    pub total_matched: u64,
    #[serde(default)]
    pub indexed_files: u64,
    #[serde(default)]
    pub indexing: bool,
    /// The index holds less than everything: a root was cut at its share
    /// of entries. Not whether more hits matched than were given.
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub volumes_indexed: Vec<String>,
    /// How many of `total_matched` lie in each thread's own folder, by
    /// thread id: the hub takes off those of threads the caller may not see.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub thread_matches: BTreeMap<String, u64>,
    /// When the oldest part of what was searched was indexed.
    #[serde(default)]
    pub indexed_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_jump: Option<crate::node_files::PathJump>,
    #[serde(default)]
    pub ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What changed lately: threads' own folders (only `threads`, when the hub
/// names them) and files across Home and volumes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RecentFiles {
    pub id: String,
    #[serde(default)]
    pub scope: crate::node_files::RecentScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_thread_limit: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_hidden: bool,
    /// Only these threads' folders, in this order (the most lately active
    /// first); left out, the node's newest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads: Option<Vec<String>>,
    /// Folders the hub knows the node's projects work in, as
    /// [`FindFiles::roots`]: indexed beside Home and the ready volumes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roots: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RecentFilesPage {
    pub id: String,
    #[serde(default)]
    pub threads: Vec<crate::node_files::RecentThread>,
    #[serde(default)]
    pub files: Vec<crate::node_files::RecentFile>,
    #[serde(default)]
    pub ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Show a file or folder in the desktop's file manager on the node's
/// machine (Finder, Explorer, the Linux desktop's), selected in its folder.
/// `path` is absolute, or under the home folder (`~/...`), or, with
/// `thread`, in the folder that thread works in (else its own one under the
/// node's data), as a member's own read of a thread's file is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RevealFile {
    pub id: String,
    #[serde(default)]
    pub path: String,
    /// The thread whose folder a path not absolute is in. Left out by a hub
    /// from before, and when no thread was named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// Shown for an agent held to the folders it was allowed (fine-grained
    /// folder access): only what truly lies in one of them, links followed.
    /// Sent only to a node that holds it to them
    /// ([`FILES_FOLDER_POLICY_FEATURE`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<RevealHeld>,
}

/// What a [`RevealFile`] is held to: the folders its caller may use there,
/// and the caller, whose own folder in the node's state is one too.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RevealHeld {
    #[serde(default)]
    pub within: Vec<String>,
    pub thread: ThreadId,
}

/// How a [`RevealFile`] went: `path`, the path shown (resolved, links
/// followed), or `error`, why not.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileRevealed {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

// --- saving files back: stat, stage, commit, history, restore -------------------
//
// The hub decides who saves and where they may: the caller it names
// (`actor`, never one the arguments say), what that caller may write
// ([`WriteAuthority`], apart from what it may read), and the editing lease
// a commit is fenced by (`lease_epoch`, minted by the hub, never a number a
// caller chose). The node holds a write to all three.

/// What a save may write, as the hub decides it for its caller: apart from
/// what the caller may read, which is more. Whatever it says, a path
/// [`write_path_refused`] names is never written, nor one the node never
/// reads (keys, logins, Pill's own state).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WriteAuthority {
    /// The member's own save: any file the machine's user may write.
    Member,
    /// An agent's: only inside `roots` (each a folder its task names), and
    /// the folder this node gave `thread` of its own.
    Scoped {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        roots: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<ThreadId>,
    },
    /// An agent's on a machine of the owner's (`files_*_on_node`): any file
    /// or folder the machine's user may write, but never one that holds
    /// keys, logins or Pill's own state; inside the node's own state, only
    /// the own folders of `allowed_threads` (those the caller sees). With
    /// `roots` ([`FILES_FOLDER_POLICY_FEATURE`]), only what lies inside one
    /// of them, links followed (never one of them itself moved or deleted),
    /// or inside the folder this node gave `thread` of its own: none at all
    /// allows that folder alone.
    Agent {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        allowed_threads: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        roots: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<ThreadId>,
    },
    /// Nothing: an order that names none (or one from a newer hub this
    /// node does not know) writes nowhere.
    #[default]
    #[serde(other)]
    None,
}

impl WriteAuthority {
    /// An agent's under [`crate::FolderAccessMode::AllFolders`]: held to no
    /// `roots`.
    pub fn agent(allowed_threads: Vec<String>) -> WriteAuthority {
        WriteAuthority::Agent { allowed_threads, roots: None, thread: None }
    }
}

/// Files whose name alone makes them run what they hold: a shell's startup
/// files and their kin. Never saved, by anyone, matched without regard to case.
pub const WRITE_NEVER_NAMES: &[&str] = &[
    ".bashrc", ".bash_profile", ".bash_login", ".bash_logout", ".profile", ".zshrc", ".zshenv", ".zprofile", ".zlogin", ".zlogout", ".kshrc", ".cshrc", ".tcshrc", ".login", ".logout",
    ".inputrc", ".xprofile", ".xinitrc", ".xsession", ".pam_environment", ".envrc", ".gitconfig", "authorized_keys", "crontab", ".bash_aliases", ".vimrc", ".gvimrc", ".exrc",
    ".tmux.conf", ".emacs", ".emacs.el", "init.el", "microsoft.powershell_profile.ps1", "profile.ps1",
];

/// Folders whose files a system or a tool runs by themselves (at login, on
/// a Git command), by the names they go by inside any folder. Never saved
/// into, by anyone, matched without regard to case.
pub const WRITE_NEVER_FOLDERS: &[&[&str]] = &[
    &[".git"],
    &["library", "launchagents"],
    &["library", "launchdaemons"],
    &["library", "startupitems"],
    &[".config", "autostart"],
    &[".config", "systemd"],
    &[".config", "fish"],
    &[".config", "environment.d"],
    &["start menu", "programs", "startup"],
    // Git's own settings and the hook folders `core.hooksPath` points at.
    &[".config", "git"],
    &[".githooks"],
    &[".husky"],
    &[".hg"],
    // An editor's tasks and settings, run when a folder is opened.
    &[".vscode"],
    &[".idea"],
    &[".config", "nvim"],
    &[".emacs.d"],
    // Programs on the user's `PATH`, and startup scripts.
    &[".local", "bin"],
    &[".config", "powershell"],
    &[".config", "plasma-workspace", "env"],
];

/// Folders at the top of a machine whose programs are on the user's `PATH`.
/// And the system's cron tables (`/var/spool/cron`, macOS's
/// `/private/var/at`), which a node running as root could otherwise fill.
pub const WRITE_NEVER_PREFIXES: &[&[&str]] = &[&["opt", "homebrew", "bin"], &["opt", "homebrew", "sbin"], &["var", "spool", "cron"], &["private", "var", "at"], &["private", "var", "spool", "cron"]];

/// Folders in a home whose programs are on the user's `PATH`: its own
/// `bin` and the language toolchains' (`~/go/bin`, `~/.cargo/bin`, ...).
/// Never saved into, by anyone; a project's own `bin` or `go/bin` is fine.
pub const WRITE_NEVER_HOME_PATH_FOLDERS: &[&[&str]] = &[&["bin"], &["go", "bin"], &[".cargo", "bin"], &[".bun", "bin"], &[".deno", "bin"], &[".volta", "bin"], &[".pyenv", "shims"]];

/// Whether `parts` (lowercased) end with a coding harness's own settings,
/// whose hooks and MCP servers it runs by itself: Claude Code's
/// `.claude/settings*.json` and `.claude.json`, Codex's
/// `.codex/config.toml`, Gemini's `.gemini/settings.json`, in a home or a
/// project, and the three files OpenCode merges from `.config/opencode`.
/// A harness's other files (a `CLAUDE.md`, its skills) are fine.
fn harness_settings(parts: &[&str]) -> bool {
    match parts {
        [.., ".claude", name] => name.starts_with("settings") && name.ends_with(".json"),
        [.., ".claude.json"] | [.., ".codex", "config.toml"] | [.., ".gemini", "settings.json"] => true,
        [.., ".config", "opencode", "opencode.json" | "opencode.jsonc" | "config.json"] => true,
        _ => false,
    }
}

/// `path` with the letters a drive takes for others folded in, its case
/// kept: APFS opens `.baſhrc` (long s) as `.bashrc`, so a name is matched
/// as the drive reads it. Invisible format characters are dropped, those
/// HFS+ passes over in a name too (Apple TN1150; what Git's `next_hfs_char`
/// leaves out): the zero-width ones, the marks and overrides of a text's
/// direction, and the deprecated ones after them. What it leaves may hold an
/// empty part or a `.`: [`crate::node_files::normal_path`] takes them out.
pub fn folded(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        match c {
            '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{00AD}' => {}
            '\u{017F}' => out.push('s'),
            '\u{FB05}' | '\u{FB06}' => out.push_str("st"),
            '\u{212A}' => out.push('K'),
            '\u{212B}' => out.push('\u{00C5}'),
            '\u{00DF}' | '\u{1E9E}' => out.push_str("ss"),
            '\u{FB00}' => out.push_str("ff"),
            '\u{FB01}' => out.push_str("fi"),
            '\u{FB02}' => out.push_str("fl"),
            '\u{FB03}' => out.push_str("ffi"),
            '\u{FB04}' => out.push_str("ffl"),
            other => out.push(other),
        }
    }
    out
}

/// The system's own folders, at the top of a machine: never saved into.
/// (`/private/etc` is `/etc` on macOS; the rest of `/private` holds the
/// temporary folders, which a save may use.)
pub const WRITE_NEVER_ROOTS: &[&str] = &["etc", "system", "usr", "bin", "sbin", "boot", "lib", "lib64", "library", "applications", "windows"];

/// Why `path` (as named, or resolved) is never saved, if it is not: it
/// reaches into a folder that holds secrets ([`crate::node_files::path_is_secret`]),
/// is a shell's startup file ([`WRITE_NEVER_NAMES`]), lies in a folder a
/// system or tool runs from ([`WRITE_NEVER_FOLDERS`]), or in the system's
/// own ([`WRITE_NEVER_ROOTS`]). For every caller, the member too: a save
/// of a deliverable is never one of those.
pub fn write_path_refused(path: &str) -> Option<&'static str> {
    write_path_refused_as(path, false)
}

/// As [`write_path_refused`], for a folder that what is changed lies or
/// lands in, never changed itself: a sandbox pull's destination, and on a
/// node the folder an agent makes, moves or deletes something in. A
/// thread's own folder in Pill's state (`~/.pill/node/threads/<thread>`)
/// may be that folder. Nothing else is let through: `~/.pill`, `threads`,
/// a name no thread goes by, and all [`write_path_refused`] refuses are
/// refused as it refuses them. Whose thread's folder it is, is for the
/// caller to hold. What is itself saved, made, moved or deleted is held to
/// [`write_path_refused`] alone.
pub fn write_folder_refused(path: &str) -> Option<&'static str> {
    write_path_refused_as(path, true)
}

/// [`write_path_refused`], and [`write_folder_refused`] where
/// `thread_root`: a thread's own folder itself counts as inside it.
fn write_path_refused_as(path: &str, thread_root: bool) -> Option<&'static str> {
    let named = path.trim().strip_prefix("file://").unwrap_or(path.trim()).replace('\\', "/");
    let normal = crate::node_files::normal_path(&named).unwrap_or(named);
    let lower = normal.to_lowercase();
    // A file inside a thread's own folder in Pill's state
    // (`~/.pill/node/threads/<thread>/…`, nothing in it that holds
    // secrets) is that thread's deliverable, not Pill's state: never the
    // folder itself (but as the folder files land in), nor `threads`, nor
    // anything else of `~/.pill`.
    // Only where the path as named is a thread's: one only a folded
    // lookalike makes one (`~/.p\u{200B}ill/...`) is never let through as
    // the thread's folder, nor is anything inside it.
    let named_one = crate::node_files::thread_workspace_root(&normal).is_some();
    let in_thread = |p: &str| named_one && crate::node_files::thread_workspace_root(p).is_some_and(|root| thread_root || p.trim_end_matches('/').len() > root.len());
    // As named, and as a drive that folds letters reads it: a thread's
    // folder is looked for in the folded path too (`<thread>/.ſsh/x` is
    // its `.ssh`, never a deliverable of its).
    if let Some(fold) = crate::node_files::as_read(&normal).filter(|fold| *fold != normal) {
        if let Some(why) = refused_lower(&fold.to_lowercase(), in_thread(&fold)) {
            return Some(why);
        }
    }
    refused_lower(&lower, in_thread(&normal))
}

/// Why a folder is never moved from or to `path` by an agent, if it is
/// not: [`write_path_refused`] says so of it or of anything inside it, or
/// its name ends a folder that, with what lies inside it, makes one never
/// written or one that holds secrets ([`WRITE_NEVER_FOLDERS`],
/// [`crate::node_files::SECRET_FOLDERS`]): `~/.config` moved away takes
/// `.config/gh` out of its name, and a folder moved to `~/.config` could
/// bring an `autostart` in. A `library` pattern counts only for a home's or
/// the machine's own `Library` (`~/Library/Application Support` holds
/// Pill's own state); a project's `library` folder is its own. Refused
/// too: right under a home, the parent of a folder of programs on the
/// user's `PATH` ([`WRITE_NEVER_HOME_PATH_FOLDERS`]: `~/.cargo`, `~/go`),
/// and anywhere the folder OpenCode's settings lie in. A home is known by
/// its path alone here ([`crate::node_files::under_home`]): one kept
/// elsewhere is for the node to name as `~`.
pub fn folder_move_refused(path: &str) -> Option<&'static str> {
    let named = path.trim().strip_prefix("file://").unwrap_or(path.trim()).replace('\\', "/");
    // `\\?\C:\...`, as Windows gives a resolved path, is `C:\...`.
    let named = match named.strip_prefix("//?/") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest,
        _ => named.as_str(),
    };
    if let Some(why) = write_path_refused(named) {
        return Some(why);
    }
    let named = named.trim_end_matches('/');
    if let Some(why) = write_path_refused(&format!("{named}/x")) {
        return Some(why);
    }
    let normal = crate::node_files::normal_path(named).unwrap_or_else(|| named.to_owned());
    let lower = folded(&normal).to_lowercase();
    let parts: Vec<&str> = lower.split('/').filter(|part| !part.is_empty() && *part != ".").collect();
    let absolute = lower.starts_with('/');
    // A `Library` counts only where it is a home's or the machine's own
    // (`~/Library`, `/Library`): a project's `library` folder is its own.
    let at_top = |prefix: &[&str]| (absolute && prefix.is_empty()) || crate::node_files::under_home(prefix, absolute).is_some_and(|rest| rest.is_empty());
    let split = WRITE_NEVER_FOLDERS.iter().copied().chain(crate::node_files::SECRET_FOLDERS.iter().copied()).filter(|folder| folder.len() > 1).any(|folder| {
        (1..folder.len()).any(|k| parts.ends_with(&folder[..k]) && (folder[0] != "library" || at_top(&parts[..parts.len() - k])))
    });
    if split {
        return Some("it holds, or would hold, a folder that is never written or that holds keys");
    }
    // Under a drive's letter too (`C:/Users/ana/.cargo`), as
    // [`refused_lower`] reads one.
    let drive = lower.as_bytes().get(1) == Some(&b':');
    let from_top: &[&str] = if drive { parts.get(1..).unwrap_or(&[]) } else { &parts };
    let home_rest = crate::node_files::under_home(from_top, absolute || drive);
    if home_rest.is_some_and(|rest| WRITE_NEVER_HOME_PATH_FOLDERS.iter().any(|folder| (1..folder.len()).any(|k| rest == &folder[..k]))) {
        return Some("it holds, or would hold, a folder of programs on the user's PATH");
    }
    if parts.ends_with(&[".config", "opencode"]) {
        return Some("it holds, or would hold, a coding harness's settings, whose hooks and servers it runs");
    }
    None
}

/// [`write_path_refused`] on a path lowercased already; `in_thread`: it
/// lies inside a thread's own folder in Pill's state.
fn refused_lower(lower: &str, in_thread: bool) -> Option<&'static str> {
    let parts: Vec<&str> = lower.split('/').filter(|part| !part.is_empty() && *part != ".").collect();
    // First, so a folder that both runs on its own and is kept as a secret
    // one (`.git/hooks`, `LaunchAgents`) says why it is refused: it is
    // refused here inside a thread's folder too.
    if WRITE_NEVER_FOLDERS.iter().any(|folder| parts.windows(folder.len()).any(|window| window == *folder)) {
        return Some("it lies in a folder a system or tool runs files from");
    }
    if crate::node_files::path_is_secret(lower) && !in_thread {
        return Some("it holds keys or logins");
    }
    if parts.last().is_some_and(|name| WRITE_NEVER_NAMES.contains(name)) {
        return Some("it is a shell's startup file");
    }
    let absolute = lower.starts_with('/') || lower.as_bytes().get(1) == Some(&b':');
    let top = if lower.as_bytes().get(1) == Some(&b':') { parts.get(1) } else { parts.first() };
    let private_etc = top == Some(&"private") && parts.get(1) == Some(&"etc");
    if absolute && parts.len() > 1 && (private_etc || top.is_some_and(|top| WRITE_NEVER_ROOTS.contains(top))) {
        return Some("it lies in the system's own folders");
    }
    let from_top: &[&str] = if lower.as_bytes().get(1) == Some(&b':') { parts.get(1..).unwrap_or(&[]) } else { &parts };
    if absolute && WRITE_NEVER_PREFIXES.iter().any(|prefix| from_top.len() > prefix.len() && from_top.starts_with(prefix)) {
        return Some("it lies in a folder of programs on the user's PATH");
    }
    // The home folder's own `bin` (`~/bin`, `/Users/<u>/bin`,
    // `/home/<u>/bin`) and its toolchains' (`~/.cargo/bin`, ...), never a
    // project's `bin`.
    let home_bin = crate::node_files::under_home(from_top, absolute).is_some_and(|rest| WRITE_NEVER_HOME_PATH_FOLDERS.iter().any(|folder| rest.len() > folder.len() && rest.starts_with(folder)));
    if home_bin {
        return Some("it lies in a folder of programs on the user's PATH");
    }
    if harness_settings(&parts) {
        return Some("it is a coding harness's settings, whose hooks and servers it runs");
    }
    None
}

/// `file.stat` on the node, with what the caller may write (to say
/// whether it may write this one).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileStatOrder {
    pub id: String,
    #[serde(default)]
    pub authority: WriteAuthority,
    #[serde(default)]
    pub args: crate::node_files::FileStatArgs,
}

/// `file.stage` on the node: one chunk, for `actor`, the caller the hub
/// names (never one the arguments say), held to `authority`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileStageOrder {
    pub id: String,
    #[serde(default)]
    pub actor: String,
    #[serde(default)]
    pub authority: WriteAuthority,
    #[serde(default)]
    pub args: crate::node_files::FileStageArgs,
}

/// `file.commit` on the node: `actor`'s staged save, fenced by
/// `lease_epoch`, the lease the hub minted (whatever `args.lease_epoch` says).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileCommitOrder {
    pub id: String,
    #[serde(default)]
    pub actor: String,
    #[serde(default)]
    pub authority: WriteAuthority,
    #[serde(default)]
    pub lease_epoch: u64,
    #[serde(default)]
    pub args: crate::node_files::FileCommitArgs,
}

/// `file.history` on the node.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileHistoryOrder {
    pub id: String,
    /// What the caller may write, for what it may read past that: a
    /// thread's own folder in the node's state to that thread (or the
    /// member) alone. None (an order from before) reads none of them.
    #[serde(default)]
    pub authority: WriteAuthority,
    #[serde(default)]
    pub args: crate::node_files::FileHistoryArgs,
}

/// `file.restore` on the node: as a commit, for `actor`, fenced by the
/// hub's `lease_epoch`, held to `authority`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileRestoreOrder {
    pub id: String,
    #[serde(default)]
    pub actor: String,
    #[serde(default)]
    pub authority: WriteAuthority,
    #[serde(default)]
    pub lease_epoch: u64,
    #[serde(default)]
    pub args: crate::node_files::FileRestoreArgs,
}

/// Every save `actor` is staging on the node dropped, and their files; or,
/// with `token`, that one save of `actor`'s alone (one upload given up,
/// never its siblings).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileAbortStages {
    pub id: String,
    #[serde(default)]
    pub actor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

/// Why a save's step did not happen, as a caller acts on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileWriteErrorKind {
    /// Refused: not the caller's to write, a secret, a link, not a file.
    Refused,
    /// No save staged under that token for that caller.
    NoStage,
    /// A chunk that does not start where the save staged so far ends.
    BadOffset,
    /// More than a staged save may hold.
    TooLarge,
    /// As many saves staged as may be.
    TooManyStages,
    /// The file is larger than a version kept, and no `without_snapshot`.
    SnapshotTooLarge,
    /// The staged file was changed by something else.
    StageChanged,
    /// The staged bytes are not the hash named.
    HashMismatch,
    /// No such version kept.
    NoSnapshot,
    /// What the system said.
    #[default]
    Io,
    /// A kind a newer node says.
    #[serde(other)]
    Unknown,
}

/// A save's step that did not happen: what kind, in words, and where the
/// next chunk starts or the bound passed, when that is what it was.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileWriteFailure {
    #[serde(default)]
    pub kind: FileWriteErrorKind,
    #[serde(default)]
    pub message: String,
    /// [`FileWriteErrorKind::BadOffset`]: where the next chunk starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_offset: Option<u64>,
    /// A bound passed: bytes, or saves staged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub most: Option<u64>,
}

/// How a [`FileStatOrder`] went: its reply, or why not.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileStatResult {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<crate::node_files::FileStatReply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<FileWriteFailure>,
}

/// How a [`FileStageOrder`] went.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileStageResult {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<crate::node_files::FileStageReply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<FileWriteFailure>,
}

/// How a [`FileCommitOrder`] went: committed, a conflict or a stale lease
/// (`outcome`), or why it could not be tried (`error`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileCommitResult {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<crate::node_files::FileCommitOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<FileWriteFailure>,
}

/// How a [`FileHistoryOrder`] went.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileHistoryResult {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<crate::node_files::FileHistoryReply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<FileWriteFailure>,
}

/// How a [`FileRestoreOrder`] went, as a commit's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileRestoreResult {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<crate::node_files::FileCommitOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<FileWriteFailure>,
}

/// `file.edit` on the node: an exact text replaced, for `actor`, held to
/// `authority`, fenced by the hub's `lease_epoch`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileEditOrder {
    pub id: String,
    #[serde(default)]
    pub actor: String,
    #[serde(default)]
    pub authority: WriteAuthority,
    #[serde(default)]
    pub lease_epoch: u64,
    #[serde(default)]
    pub args: crate::node_files::FileEditArgs,
}

/// `file.mkdir` on the node, for `actor`, held to `authority`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileMkdirOrder {
    pub id: String,
    #[serde(default)]
    pub actor: String,
    #[serde(default)]
    pub authority: WriteAuthority,
    #[serde(default)]
    pub args: crate::node_files::FileMkdirArgs,
}

/// `file.move` on the node, for `actor`, both paths held to `authority`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileMoveOrder {
    pub id: String,
    #[serde(default)]
    pub actor: String,
    #[serde(default)]
    pub authority: WriteAuthority,
    #[serde(default)]
    pub args: crate::node_files::FileMoveArgs,
}

/// `file.delete` on the node, for `actor`, held to `authority`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileDeleteOrder {
    pub id: String,
    #[serde(default)]
    pub actor: String,
    #[serde(default)]
    pub authority: WriteAuthority,
    #[serde(default)]
    pub args: crate::node_files::FileDeleteArgs,
}

/// How a [`FileEditOrder`] went.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileEditResult {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<crate::node_files::FileEditReply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<FileWriteFailure>,
}

/// How a [`FileMkdirOrder`] went.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileMkdirResult {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<crate::node_files::FileMkdirReply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<FileWriteFailure>,
}

/// How a [`FileMoveOrder`] went.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileMoveResult {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<crate::node_files::FileMoveReply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<FileWriteFailure>,
}

/// How a [`FileDeleteOrder`] went.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileDeleteResult {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<crate::node_files::FileDeleteReply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<FileWriteFailure>,
}

/// How a [`FileAbortStages`] went: how many saves were dropped.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileStagesAborted {
    pub id: String,
    #[serde(default)]
    pub aborted: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<FileWriteFailure>,
}

/// Sign a harness in on the node's machine, the way the harness itself
/// does it, for an account it holds there. The harness keeps what the
/// sign-in gives it, where it keeps it: the node never reads that, and
/// passes on only the address to open ([`SignInLinkFrame`]) and how it
/// ended ([`SignInEndedFrame`]). The same order again while it goes
/// starts nothing new.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SignInOrder {
    pub id: String,
    /// The account, as the record names it.
    pub account: String,
    /// The harness that holds the account's sign-in.
    pub harness: String,
}

/// The address a harness's sign-in asks to be opened, and the code to
/// check on that page when it shows one. It can carry a secret: the hub
/// passes it to the member's devices alone and keeps it nowhere.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SignInLinkFrame {
    /// The [`SignInOrder`]'s.
    pub id: String,
    pub account: String,
    pub link: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// How a harness's sign-in ended: signed in, or why not.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SignInEndedFrame {
    /// The [`SignInOrder`]'s.
    pub id: String,
    pub account: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
}

/// What is asked of a harness's own account on a node ([`HarnessSignInOrder`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HarnessSignInAction {
    /// How it stands, starting nothing.
    #[default]
    Status,
    /// Start the harness's own device-code sign-in; the same again while
    /// it waits says the same address and code.
    Start,
    /// Call off a sign-in that waits.
    Cancel,
    /// Sign the harness out.
    Logout,
}

/// A harness's own account on the node's machine, kept in its home inside
/// the node's folder. The node never reads, copies or sends what the
/// harness keeps: only who it is signed in as, its usage, and the address
/// and code of a sign-in that waits.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessSignInOrder {
    pub id: String,
    /// The harness, by its id (`muse`).
    pub harness: String,
    #[serde(default)]
    pub action: HarnessSignInAction,
}

/// One window of a subscription's usage, as the harness last saw it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HarnessSignInUsageWindow {
    /// `Session`, `Week`...
    pub label: String,
    /// Above 100 when over quota.
    pub used_percent: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at_ms: Option<i64>,
}

/// A subscription's usage, as the harness last saw it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HarnessSignInUsage {
    pub tier: String,
    #[serde(default)]
    pub windows: Vec<HarnessSignInUsageWindow>,
}

/// Signed in ([`HarnessSignInStateFrame::state`]).
pub const HARNESS_SIGNED_IN: &str = "signed_in";
/// Not signed in.
pub const HARNESS_SIGNED_OUT: &str = "signed_out";
/// A device-code sign-in waits for its approval.
pub const HARNESS_SIGN_IN_WAITING: &str = "waiting";
/// The harness is not installed on the machine.
pub const HARNESS_NOT_INSTALLED: &str = "not_installed";
/// It could not be told: `error` says why.
pub const HARNESS_SIGN_IN_ERROR: &str = "error";

/// How a harness's own account on the node stands, for a
/// [`HarnessSignInOrder`] under its id. It can carry a secret (the code of
/// a sign-in that waits): the hub passes it to the member alone and keeps
/// it nowhere. A thread's `harness_sign_in` `status` is never given it;
/// only a start the member asked for in his own turn answers with it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HarnessSignInStateFrame {
    /// The [`HarnessSignInOrder`]'s.
    pub id: String,
    pub harness: String,
    /// [`HARNESS_SIGNED_IN`], [`HARNESS_SIGNED_OUT`],
    /// [`HARNESS_SIGN_IN_WAITING`], [`HARNESS_NOT_INSTALLED`] or
    /// [`HARNESS_SIGN_IN_ERROR`]; open, for a newer node's.
    pub state: String,
    /// Who it is signed in as (display only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
    /// While a sign-in waits: the page to open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_url: Option<String>,
    /// While a sign-in waits: the code to enter there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<HarnessSignInUsage>,
    /// Why it is `error`, or why the last sign-in failed, in one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The longest query of a sign-in's return a catcher or the hub takes.
pub const OAUTH_CAPTURE_QUERY_MOST: usize = 8 * 1024;
/// The longest a catcher listens for one return, whatever its order says.
pub const OAUTH_CAPTURE_TTL_MOST_MS: u64 = 15 * 60 * 1000;
/// The lowest port a sign-in's own loopback redirect may name
/// (`redirect_port`): a port below it is the system's.
pub const OAUTH_REDIRECT_PORT_LEAST: u16 = 1024;

/// A catcher listens ([`OauthCaptureStateFrame::state`]).
pub const OAUTH_CAPTURE_LISTENING: &str = "listening";
/// Another program on the machine has the port: nothing listens.
pub const OAUTH_CAPTURE_PORT_IN_USE: &str = "port_in_use";
/// It could not listen for another reason: `detail` says which.
pub const OAUTH_CAPTURE_ERROR: &str = "error";
/// It stopped listening with nothing caught: called off, or out of time.
pub const OAUTH_CAPTURE_CLOSED: &str = "closed";

/// One sign-in's return to catch ([`HubFrame::OauthCapture`]). It carries
/// nothing that finishes a sign-in: no PKCE verifier, client secret or
/// token, only the `state` the return must name. Its `Debug` leaves that
/// out.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OauthCaptureOrder {
    pub id: String,
    /// The redirect's host, as the browser is sent to it: `127.0.0.1`,
    /// `localhost` or `[::1]`. Any other is refused.
    pub host: String,
    /// The redirect's port. 0: any free one, said in
    /// [`OauthCaptureStateFrame::bound_port`].
    #[serde(default)]
    pub port: u16,
    /// The redirect's path, from its `/`.
    pub path: String,
    /// What the return's `state` must be.
    pub state: String,
    /// How long to listen, held to [`OAUTH_CAPTURE_TTL_MOST_MS`].
    pub ttl_ms: u64,
}

impl std::fmt::Debug for OauthCaptureOrder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OauthCaptureOrder").field("id", &self.id).field("host", &self.host).field("port", &self.port).field("path", &self.path).field("ttl_ms", &self.ttl_ms).finish_non_exhaustive()
    }
}

/// A return no longer waited for ([`HubFrame::OauthCaptureCancel`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OauthCaptureCancel {
    /// The [`OauthCaptureOrder`]'s.
    pub id: String,
}

/// How a catcher stands ([`NodeFrame::OauthCaptureState`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OauthCaptureStateFrame {
    /// The [`OauthCaptureOrder`]'s.
    pub id: String,
    /// [`OAUTH_CAPTURE_LISTENING`], [`OAUTH_CAPTURE_PORT_IN_USE`],
    /// [`OAUTH_CAPTURE_ERROR`] or [`OAUTH_CAPTURE_CLOSED`]; open, for a
    /// newer node's.
    pub state: String,
    /// The port it listens on, while it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound_port: Option<u16>,
    /// Why, in one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// The return a catcher waited for ([`NodeFrame::OauthCaptureCaught`]): the
/// query the browser came back with, as it was sent, and nothing else. It
/// carries the provider's one-time code, so its `Debug` leaves it out.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OauthCaptureCaughtFrame {
    /// The [`OauthCaptureOrder`]'s.
    pub id: String,
    /// At most [`OAUTH_CAPTURE_QUERY_MOST`] bytes, without its `?`.
    pub query: String,
}

impl std::fmt::Debug for OauthCaptureCaughtFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OauthCaptureCaughtFrame").field("id", &self.id).finish_non_exhaustive()
    }
}

/// One sign-in's return handed to the node that runs it
/// ([`HubFrame::OauthCaptureDeliver`]). It carries the provider's one-time
/// code, so its `Debug` leaves the query out.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OauthCaptureDeliver {
    /// The live sign-in's session id (`integration.owner_step_start`'s).
    pub id: String,
    /// The address its program printed: the node refuses any other.
    pub host: String,
    pub port: u16,
    pub path: String,
    /// At most [`OAUTH_CAPTURE_QUERY_MOST`] bytes, without its `?`.
    pub query: String,
}

impl std::fmt::Debug for OauthCaptureDeliver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OauthCaptureDeliver").field("id", &self.id).field("host", &self.host).field("port", &self.port).field("path", &self.path).finish_non_exhaustive()
    }
}

/// Nothing listened at the program's address any more
/// ([`OauthCaptureDeliveredFrame::reason`]).
pub const OAUTH_DELIVERY_NOT_LISTENING: &str = "not_listening";
/// The program did not take the request, or answered it with an error.
pub const OAUTH_DELIVERY_REFUSED: &str = "refused";
/// No sign-in there waits for that return: it ended, had one already, or
/// its program listens elsewhere now.
pub const OAUTH_DELIVERY_NOT_WAITING: &str = "not_waiting";

/// What came of one return handed to a program
/// ([`NodeFrame::OauthCaptureDelivered`]). Why not is one of a few words,
/// never a sentence: nothing of the return, nor of what the program
/// answered, can be in it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OauthCaptureDeliveredFrame {
    /// The [`OauthCaptureDeliver`]'s: the live sign-in's session id.
    pub id: String,
    /// Its program took it.
    pub ok: bool,
    /// Why not: [`OAUTH_DELIVERY_NOT_LISTENING`], [`OAUTH_DELIVERY_REFUSED`]
    /// or [`OAUTH_DELIVERY_NOT_WAITING`]; open, for a newer node's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A plain-HTTP loopback address's host, port and path; none for any other
/// address, or one with a user, a query or a fragment.
pub fn oauth_loopback_of(redirect_uri: &str) -> Option<(String, u16, String)> {
    let rest = redirect_uri.strip_prefix("http://")?;
    if rest.contains(['?', '#', '@', '\\']) || rest.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let (authority, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    };
    let authority = authority.to_ascii_lowercase();
    let host = ["127.0.0.1", "localhost", "[::1]"].into_iter().find(|host| authority.strip_prefix(host).is_some_and(|after| after.is_empty() || after.starts_with(':')))?;
    let port = match authority[host.len()..].strip_prefix(':') {
        Some(port) => port.parse::<u16>().ok().filter(|port| *port > 0)?,
        None => 80,
    };
    Some((host.to_owned(), port, path.to_owned()))
}

/// The `state` a sign-in's return (a query) names, percent-decoded; none
/// where it names none, or names it twice. The hub and its catchers read it
/// alike.
pub fn oauth_state_of(query: &str) -> Option<String> {
    oauth_param_of(query, "state")
}

/// The parameter `name` of a query, percent-decoded; none where it is
/// missing, empty or named twice.
pub fn oauth_param_of(query: &str, name: &str) -> Option<String> {
    let mut found = None;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if oauth_percent_decode(key) == name {
            if found.is_some() {
                return None;
            }
            found = Some(oauth_percent_decode(value));
        }
    }
    found.filter(|value| !value.is_empty())
}

/// One part of a query, decoded: `+` a space, `%XX` its byte, any other
/// `%` as it is.
pub fn oauth_percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() && bytes[i + 1].is_ascii_hexdigit() && bytes[i + 2].is_ascii_hexdigit() => {
                let hex = |b: u8| (b as char).to_digit(16).unwrap_or(0) as u8;
                out.push(hex(bytes[i + 1]) * 16 + hex(bytes[i + 2]));
                i += 2;
            }
            byte => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One model a harness signed in on the node's machine serves, as it lists
/// it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DiscoveredHarnessModel {
    /// Its id, as the harness takes it.
    pub id: String,
    /// The efforts it takes, in [`crate::catalog::EFFORT_ORDER`]'s order and
    /// spelling ([`crate::api::known_efforts`]); none: not listed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
    /// The speeds (service tiers) it takes, canonical and in
    /// [`crate::catalog::SPEED_ORDER`] ([`crate::api::known_speeds`]):
    /// Codex's `serviceTier` choices, Claude Code's `fastMode` toggle as
    /// `standard` and `fast`. None: not listed (an older node).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speeds: Vec<String>,
    /// The harness's own default model.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_default: bool,
    /// The effort it runs at when none is asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<String>,
    /// Its context window, in tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// The most it writes in one answer, in tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u64>,
}

/// [`NodeFrame::HarnessModels`]: what a harness signed in on the node's own
/// machine lists, the default first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessModelsFrame {
    /// The harness, by its id ([`crate::api::harness_id`]).
    pub harness: String,
    pub models: Vec<DiscoveredHarnessModel>,
    /// When the node listed them.
    #[serde(default)]
    pub at: Millis,
}

/// What is asked of an installed harness's CLI on a node
/// ([`HarnessUpdatesOrder`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HarnessUpdatesAction {
    /// How it stands as last checked, asking no one upstream.
    #[default]
    Status,
    /// Look for its newest release now.
    Check,
    /// Update it to its newest release.
    Apply,
    /// Call off an update under way.
    Cancel,
}

/// An installed harness's CLI on a node: how it stands, checked, updated
/// or its update called off. The node's engine never looks for or applies
/// an update on its own: only when asked so.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessUpdatesOrder {
    pub id: String,
    /// The harness, by its id (`claude-code`).
    pub harness: String,
    #[serde(default)]
    pub action: HarnessUpdatesAction,
}

/// Its installed release is the newest ([`HarnessUpdatesState::state`]).
pub const HARNESS_UPDATE_CURRENT: &str = "current";
/// A newer release is out, and the node can apply it.
pub const HARNESS_UPDATE_AVAILABLE: &str = "available";
/// A newer release is out (or may be), and only its own installer applies
/// it: `manual_command` says how.
pub const HARNESS_UPDATE_MANUAL: &str = "manual";
/// An update is under way.
pub const HARNESS_UPDATE_UPDATING: &str = "updating";
/// A check is under way.
pub const HARNESS_UPDATE_CHECKING: &str = "checking";
/// Not checked yet, or the check could not tell.
pub const HARNESS_UPDATE_UNKNOWN: &str = "unknown";
/// It could not be told or done: `error` says why.
pub const HARNESS_UPDATE_ERROR: &str = "error";

/// How an installed harness's CLI on a node stands, for a
/// [`HarnessUpdatesOrder`] under its id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessUpdatesState {
    /// The [`HarnessUpdatesOrder`]'s.
    pub id: String,
    pub harness: String,
    /// [`HARNESS_UPDATE_CURRENT`], [`HARNESS_UPDATE_AVAILABLE`],
    /// [`HARNESS_UPDATE_MANUAL`], [`HARNESS_UPDATE_UPDATING`],
    /// [`HARNESS_UPDATE_CHECKING`], [`HARNESS_UPDATE_UNKNOWN`],
    /// [`HARNESS_NOT_INSTALLED`] or [`HARNESS_UPDATE_ERROR`]; open, for a
    /// newer node's.
    pub state: String,
    /// As the harness says it, when it says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_version: Option<String>,
    /// Its newest release, when it was looked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    /// Whether the node can apply the update itself.
    #[serde(default)]
    pub can_apply: bool,
    /// The command that updates it by hand, where only that does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_command: Option<String>,
    /// When it was last checked, in ms since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<i64>,
    /// Why it is `error`, or why the last check or update failed, in one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// While it is `updating` and waits (for the harness's running chats to
    /// end, say): why, in words for the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_reason: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SearchFound {
    pub id: String,
    #[serde(default)]
    pub matches: Vec<FileMatch>,
    /// On the last frame of a search.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<SearchEnd>,
}

/// One match: a file, and for a contents search the line.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileMatch {
    /// From the searched folder, with `/`.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    /// The byte in the line where the match starts, from 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<u64>,
    /// The line, cut to 500 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The lines before it ([`SearchFiles::context_lines`]), each cut as
    /// `text` is, the nearest last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_before: Option<Vec<String>>,
    /// The lines after it, the nearest first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_after: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SearchEnd {
    /// What answered: `walk` (the node's own search), or the system index
    /// it used (`spotlight`, `windows_search`, `plocate`).
    pub via: String,
    /// Why the system index was asked for and not used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fell_back: Option<String>,
    #[serde(default)]
    pub files: u64,
    #[serde(default)]
    pub matches: u64,
    /// A [`StopSearch`] ended it.
    #[serde(default)]
    pub stopped: bool,
    /// `limit` was reached.
    #[serde(default)]
    pub limited: bool,
    #[serde(default)]
    pub ms: u64,
    #[serde(default)]
    pub error: Option<String>,
    /// The folder searched, as it resolved on the node: what each match's
    /// `path` is from ([`SearchFiles::unrestricted`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// One page of a past session, in order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionPage {
    /// The [`ReadSession`] this answers.
    pub id: String,
    pub source: String,
    pub session: String,
    /// The number of the first entry on the page.
    #[serde(default)]
    pub from: u64,
    #[serde(default)]
    pub entries: Vec<PastEntry>,
    /// Where the next page starts; none when this is the last.
    #[serde(default)]
    pub next: Option<u64>,
    /// Why the session could not be read. The page then has no entries.
    #[serde(default)]
    pub error: Option<String>,
}

/// One entry of a past session, in the shape of the open session format:
/// something said, thought or done, or a note on the session itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PastEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<PastFrom>,
    /// Who it was, for `other`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    /// A plain label for one thing the agent did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    /// Possibly cut short.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    /// Something that happened to the session itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Millis>,
    /// Pictures and documents that were part of the entry, by path under the
    /// session file's folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// Anything else the line held, kept as it was.
    #[serde(flatten)]
    pub rest: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PastFrom {
    /// Whoever the session belonged to.
    Person,
    Agent,
    /// Another agent or another person, with a name.
    Other,
}

/// Where a harness keeps the sessions it ran, and how a session is
/// read: data the hub sends with the harness's settings, so the node names no
/// harness. Places in a line are JSON pointers (`/message/content`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionShape {
    /// The harness's folder of sessions on a node. `~/` at the start is the
    /// home folder. Only read.
    pub folder: String,
    /// Other folders it may keep them in (an older or newer build of it),
    /// tried in order where `folder` is not on the node.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folder_else: Vec<String>,
    /// Where a copy of a session is placed for the harness to resume, when
    /// that is not `folder`: a folder under `{home}`, the harness's own
    /// folder inside the node's. The node writes nowhere else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_in: Option<String>,
    /// Where the harness writes its transcripts in its own folder inside the
    /// node's, for the usage of the node's own runs to be read there, when
    /// that is not `place_in`: a folder under `{home}`. It lets no copy of a
    /// session be placed there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_in: Option<String>,
    /// Which files under it are sessions: a path whose parts may hold `*`
    /// (any run of characters within one name, as few as fit), `?` (one
    /// character) and, once, `{id}` (the session's id, which is also
    /// written in the file).
    #[serde(default)]
    pub files: String,
    /// Where a line holds its time.
    #[serde(default)]
    pub at: Option<String>,
    /// Other places a line may hold its time, tried in order where `at`
    /// holds none (a harness whose lines are not all alike).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at_else: Vec<String>,
    /// Where a line holds the folder the session worked in: the first line
    /// that holds it counts.
    #[serde(default)]
    pub folder_at: Vec<Pick>,
    /// Where a line holds the session's title: the last line that holds it
    /// counts.
    #[serde(default)]
    pub title_at: Vec<Pick>,
    /// Where a line holds the id of the session that started this one.
    #[serde(default)]
    pub parent_at: Vec<Pick>,
    /// How each line reads as entries. For each line the first rule whose
    /// `when` fits is used; a line no rule fits is left out.
    #[serde(default)]
    pub lines: Vec<LineRule>,
    /// For a harness whose session is a tree of lines (each naming the line
    /// it follows), where going back to an earlier line and on from it
    /// leaves the lines after it in the file: only the branch the session
    /// is on is read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<SessionTree>,
    /// For a harness that keeps its sessions where no file of them can be
    /// read: its own commands, which the node runs. `files` is then unused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commands: Option<SessionCommands>,
    /// For a harness that keeps each session in a SQLite file of its own
    /// (the file `files` names): the queries whose rows are its lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<SessionRows>,
}

/// A session kept as a SQLite file, read as lines: each row of `query`, in
/// the order it gives them, is a line whose places are its columns' names.
/// The file is only opened to read, and each query must be one `SELECT` (or
/// `WITH`) that changes nothing.
///
/// A column named in `protobuf` holds a protocol buffer, read with no
/// schema: an object whose keys are its fields' numbers. A field given more
/// than once is a list of its values in order. A number is a number. Bytes
/// are text where they are UTF-8 with no control characters but tabs and
/// line ends, unless they begin with one of those and read whole as a
/// message; else a message, where they read whole as one; else text, where
/// they are UTF-8; else left out.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionRows {
    pub query: String,
    /// A query whose rows are read, all of them, for what the index keeps
    /// of a session (its start, folder, title, parent and first message),
    /// where reading every line would cost too much. With none, the lines
    /// of `query` are read until those are found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protobuf: Vec<String>,
}

/// Where a line of a session kept as a tree holds its own id and the id of
/// the line it follows. The session is on the branch of its last line that
/// holds an id: that line, the line it follows, and so back to a line that
/// follows none. Lines on other branches are left out; a line that holds no
/// id is in no branch, and kept. Lines are read in the order of the file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionTree {
    pub id: String,
    pub parent: String,
}

/// A harness's own commands for its sessions. Each is a list of words, the
/// first the command; `{id}`, `{file}`, `{folder}` and `{count}` in a word
/// are filled in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionCommands {
    /// Prints every session as a JSON list (`{count}`: the newest so many).
    pub list: Vec<String>,
    /// Where in what `list` printed the list is, when it printed a document
    /// that holds it; else what it printed is the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_at: Option<String>,
    /// Where in each listed session its id, title, start, last change and
    /// folder are.
    pub id_at: String,
    #[serde(default)]
    pub title_at: Option<String>,
    #[serde(default)]
    pub began_at: Option<String>,
    #[serde(default)]
    pub changed_at: Option<String>,
    #[serde(default)]
    pub folder_at: Option<String>,
    /// Prints one session (`{id}`) as one JSON document.
    pub read: Vec<String>,
    /// The list in that document whose items are read as the lines of the
    /// session, by the shape's `lines`. The rest of the document is read
    /// first, as one line.
    pub lines_at: String,
    /// How often the list is run to notice changes, in seconds (10 if not
    /// said).
    #[serde(default)]
    pub every_s: Option<u64>,
    /// Prints one session (`{id}`) from the harness's store in its own
    /// folder inside the node's, when that is asked another way than `read`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_home: Option<Vec<String>>,
    /// Takes in a copy of a session from a file (`{file}`), for a thread to
    /// go on from in `{folder}`. With none, a session of this harness is not
    /// continued.
    #[serde(default)]
    pub import: Option<Vec<String>>,
    /// The ids in a copy that are made new, so the copy shares none with
    /// the session it was made from.
    #[serde(default)]
    pub fresh_ids: Option<FreshIds>,
    /// Takes out a copy (`{id}`) when the thread that went on from it is
    /// removed.
    #[serde(default)]
    pub delete: Option<Vec<String>>,
    /// Sessions an earlier version of the harness kept in files, which its
    /// commands no longer list: read beside what they list, never continued.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stored: Option<StoredSessions>,
}

/// Sessions kept as files: a file for each session, a folder of message
/// files for each session, and a folder of part files for each message. A
/// session reads as the document `{"info": <session>, "messages": [{"info":
/// <message>, "parts": [<part>, ...]}, ...]}`, messages and parts in the
/// order of their files' names, its lines then as the commands' `lines_at`
/// says. The files are only read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StoredSessions {
    /// Where the files are. `~/` at the start is the home folder.
    pub folder: String,
    /// Which files under it are sessions: as [`SessionShape::files`].
    pub sessions: String,
    /// The folder of a session's messages (`{id}`: the session's id), under
    /// `folder`.
    pub messages: String,
    /// The folder of a message's parts (`{id}`: the message's id), under
    /// `folder`.
    pub parts: String,
    /// Where a message holds its id.
    pub message_id_at: String,
    /// Where a session's file holds its title, start, last change and
    /// folder.
    #[serde(default)]
    pub title_at: Option<String>,
    #[serde(default)]
    pub began_at: Option<String>,
    #[serde(default)]
    pub changed_at: Option<String>,
    #[serde(default)]
    pub folder_at: Option<String>,
    /// Where a session's file names the session it was started from. A
    /// session that names one is a part of that one, which the commands do
    /// not list on its own either: it is left out.
    #[serde(default)]
    pub parent_at: Option<String>,
}

/// Ids made new in a copy: every word that starts with one of `prefixes`
/// and goes on in letters and digits. The first `keep` characters after the
/// prefix stay (where a harness orders by them), and the rest is new.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FreshIds {
    pub prefixes: Vec<String>,
    #[serde(default)]
    pub keep: usize,
}

/// A place in a line, in lines that fit `when`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pick {
    /// Each place named must hold the value given.
    #[serde(default)]
    pub when: BTreeMap<String, serde_json::Value>,
    pub at: String,
}

/// How a line, or a part of one, reads as entries.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LineRule {
    /// Each place named must hold the value given.
    #[serde(default)]
    pub when: BTreeMap<String, serde_json::Value>,
    /// The entry this line or part is. With none, and no `each`, the line is
    /// left out.
    #[serde(default)]
    pub entry: Option<EntryRule>,
    /// A list in the line whose parts are read one by one with `parts`,
    /// after the line's own `entry`. A text where the list should be reads
    /// as one part `{"type": "text", "text": ...}`, and an object as the
    /// one part it is.
    #[serde(default)]
    pub each: Option<String>,
    #[serde(default)]
    pub parts: Vec<LineRule>,
}

/// Where an entry's pieces are, in the line or part it is read from. A place
/// that holds a list of parts with a `text` reads as those texts joined; any
/// other value that is not text reads as its JSON.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EntryRule {
    #[serde(default)]
    pub from: Option<PastFrom>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub thinking: Option<String>,
    /// Where the action's plain label is. An action with no label reads as
    /// its tool.
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub input: Option<String>,
    #[serde(default)]
    pub output: Option<String>,
    /// Where it says the action failed: `true`, or an error's words.
    #[serde(default)]
    pub failed: Option<String>,
    /// Where an action's id is, when its output comes in a later line.
    #[serde(default)]
    pub call: Option<String>,
    /// This is no entry of its own but the output of the earlier action
    /// whose `call` id is at this place.
    #[serde(default)]
    pub output_of: Option<String>,
    /// The words of a note on the session itself, as written here (not a
    /// place). Its text is at `text`.
    #[serde(default)]
    pub note: Option<String>,
}
