//! Agents co-editing deliverables, and the wakes a person's edits send
//! (Deliverable Layer DL-3A).
//!
//! Six tools the hub does itself, beside the record's `deliverable.*`
//! commands and `deliverables.*` reads (the cloud providers' four,
//! `deliverable_provider_*`, are `crate::deliverable_providers`'):
//!
//! - `deliverable_inspect` (reads): what a deliverable holds now, through
//!   `pill_office`'s audit and inspectors for OOXML, a bounded preview for
//!   text, the picture itself for a PNG, JPEG, GIF or WebP (told by its
//!   bytes alone).
//! - `deliverable_patch` (writes): typed [`OfficePatch`]es against an
//!   explicit `base_revision`, run through the preservation gate (audit,
//!   patch, verify, diff) before anything is committed or proposed. While a
//!   person holds an edit lease on the deliverable ([`ActiveEditLeaseLookup`]),
//!   when the caller asks only to propose, or when its source cannot be
//!   written back from here, the result is a `proposed` revision whose
//!   parent is the base and whose bytes are an inline patch: the live file
//!   is never touched.
//! - `deliverable_propose` (writes): the same pipeline, always proposing.
//! - `deliverable_diff` (reads): a semantic change set between two revisions.
//! - `deliverable_commit` (writes): a revision made from bytes the thread
//!   sends (`text`, `bytes_base64`) or names where it runs (`file_path`,
//!   read as the thread: on its machine, or in the cloud sandbox it runs
//!   in, its own or the one a helper helps in, over that sandbox's link,
//!   inside its `workspace`, the folder its row names as [`works_in_line`]
//!   checks it, and its own folder in Pill's state there, never on the
//!   owner's machines),
//!   any type, at most [`COMMIT_SENT_MOST`] inline as sent and
//!   [`COMMIT_BYTES_MOST`] from a file: a new
//!   deliverable registered as a kept file of its project with them as its
//!   first revision, or the next revision of one it sees, built on its head
//!   (`parents`). A kept file's bytes are kept as the revision's own; a
//!   machine's file is written through the thread's own editing lease,
//!   compared and set, or proposed with the bytes kept on the hub. So a
//!   thread in a cloud sandbox, with no machine's path, delivers too.
//! - `deliverable_save` (writes): a deliverable's file, live or at a
//!   revision, saved into the thread's own folder (`crate::file_save`),
//!   never into its context.
//!
//! Every tool reads the deliverable as the calling thread through the
//! record's own `deliverables.get`, so one it may not see (another
//! project's, across a sealed wall) reads as not found. Its bytes are read
//! as that thread too ([`DeliverableByteSource::read_source`],
//! [`DeliverableByteSource::read_content`]): a machine's file only inside
//! the folders it may read, never one that holds secrets, and of a
//! revision only the deliverable's own file; a kept file only one carried
//! into its project. Bytes the member or the hub named are theirs to hand
//! on ([`reader_for`]). A read refused is `read_refused`, saying nothing of
//! the file: no hash, no size, no bytes.
//!
//! Two narrow seams keep this free of the file-write and lock work landing
//! beside it: [`DeliverableByteSource`] reads (and, where wired, writes back)
//! a deliverable's bytes, and [`ActiveEditLeaseLookup`] says whether a person
//! holds an edit lease. The hub's own byte source ([`HubByteSource`]) reads
//! node files and kept artifacts, and writes them back as the calling
//! thread (a kept artifact's new bytes kept as a file of their own, a
//! node's file through the thread's own editing lease); tests use
//! [`MemoryByteSource`] and [`MemoryLeases`].
//!
//! Wakes ([`wake_on_events`]): a revision a member commits, and a batch of
//! notes sent from the Pending Tray, wake the deliverable's thread (or the
//! thread the batch was sent to) with one message: the change set's
//! headline and where it changed, a revision-pinned reference, and the
//! open proposals the new head leaves stale; or every note of the batch,
//! each with its anchor and its state. One message per revision or batch,
//! under a record id of its own, so a replay never wakes twice.
//!
//! Indexes said by these tools (`block_index`, `slide_index`,
//! `shape_index`, a sheet's `index`) are 0-based; spreadsheet cells are A1
//! references, whose rows and columns are 1-based.

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock, Weak};

use pill_office::{OfficeKind, OfficePatch, PackageAudit, PackageLimits, PatchError, RecommendedTier, SheetSelector};
use pill_proto::wire::ToolSpec;
use pill_proto::{
    Actor, ChangeSetSummary, Deliverable, DeliverableId, DeliverableNote, DeliverableNoteId, DeliverableRefBlock, DeliverableRevision, DeliverableRevisionId, DeliverableSelector, DeliverableSource, Event,
    EventKind, Millis, NoteBatchState, Output, Rejected, RevisionContentRef, RevisionState, Thread, ThreadId, ThreadState,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::file_save::WholeTo;
use crate::files::works_in_line;
use crate::record::Record;
use crate::tool_args::{clipped_escaped, clipped_plain};
use crate::way_in::WayIn;

// ------------------------------------------------------------------ names

pub const INSPECT: &str = "deliverable_inspect";
pub const PATCH: &str = "deliverable_patch";
pub const PROPOSE: &str = "deliverable_propose";
pub const DIFF: &str = "deliverable_diff";
pub const COMMIT: &str = "deliverable_commit";
/// A deliverable's file saved into the thread's own folder
/// (`crate::file_save`), never into its context.
pub const SAVE: &str = "deliverable_save";

/// The six tools, by name.
pub const TOOLS: [&str; 6] = [INSPECT, PATCH, PROPOSE, DIFF, COMMIT, SAVE];

/// The name each tool goes by where a hub's configuration names what it
/// offers (`Config::tools`), as a command would (`deliverable.inspect`).
pub fn configured_name(tool: &str) -> String {
    tool.replacen('_', ".", 1)
}

/// Whether `name` is one of the six, or one of the cloud providers' four
/// (`crate::deliverable_providers`), which the hub does here too.
pub fn is_tool(name: &str) -> bool {
    TOOLS.contains(&name) || crate::deliverable_providers::is_tool(name)
}

/// Whether `name` is one of the three that only read (`deliverable_inspect`,
/// `deliverable_diff`, `deliverable_provider_status`): stopped when its node
/// gives the call up, and counted as a read by a check-in's scorecard.
pub fn reads(name: &str) -> bool {
    name == INSPECT || name == DIFF || name == crate::deliverable_providers::STATUS
}

// ----------------------------------------------------------------- bounds

/// The most bytes read for one deliverable or revision.
pub const BYTES_MOST: u64 = 64 * 1024 * 1024;
/// The most patches in one call.
pub const PATCHES_MOST: usize = 200;
/// Items listed by default in an answer's lists, and the most asked for.
pub const ITEMS_DEFAULT: usize = 50;
pub const ITEMS_MOST: usize = 500;
/// The most characters of any one text in an answer.
pub const TEXT_MOST: usize = 2_000;
/// The most cells one inspect reads of a range.
pub const RANGE_CELLS_MOST: usize = 2_000;
/// How deep a chain of inline patches is followed back to bytes.
pub const PATCH_CHAIN_MOST: usize = 16;
/// The most lines compared by a text diff, each side.
pub const DIFF_LINES_MOST: usize = 20_000;
/// The most characters of a wake message's edits and notes. The sender's
/// own words with a send are told whole beside them ([`steer_wake_text`]).
pub const WAKE_MOST: usize = 16_000;
/// The most characters of one note's body a wake previews: a longer note is
/// cut there with a mark saying so and how to read it whole
/// ([`wake_note_body`]); `deliverables_notes` always reads it whole.
pub const WAKE_NOTE_BODY_MOST: usize = 1_000;
/// The format of an inline patch a proposal carries.
pub const PATCH_FORMAT: &str = "pill-office-patch/1";
/// The most characters of a text selector's `exact`: a verbatim excerpt of
/// the paragraph from its start (its `block_id` says which, where known).
pub const EXACT_MOST: usize = 500;
/// The most bytes of one answer, as JSON: past it, lists are cut shorter
/// and the answer says `truncated`.
pub const ANSWER_BYTES_MOST: usize = 32 * 1024;
/// The most bytes of a picture `deliverable_inspect` shows whole: its
/// base64 (4 for every 3) leaves 256 KiB of a result's frame
/// ([`crate::tools::MAX_TOOL_RESULT_FRAME_BYTES`]) for the rest of the
/// answer. A larger one is told of without its bytes (`image_omitted`).
pub const INLINE_IMAGE_BYTES_MOST: usize = (crate::tools::MAX_TOOL_RESULT_FRAME_BYTES - 256 * 1024) / 4 * 3;
/// The most bytes of files commits hold in the hub's memory at once
/// ([`CommitBudget`]): what each reads from its `file_path`, a second copy
/// where one is made, and the file it lands on where that is read whole
/// beside it ([`existing_read_most`]), from before it is read until the
/// commit is done. Apart from saves' own permits
/// ([`crate::file_save::WHOLE_SAVES_MOST`]) and from OOXML work's
/// ([`HEAVY_MOST`]): none ever waits on another's.
pub const COMMIT_HELD_MOST: u64 = 256 << 20;
/// How much of [`COMMIT_HELD_MOST`] is kept for commits that hold at most
/// one piece ([`COMMIT_UNIT`]), and for any commit's first piece, so a small
/// file never waits for large ones to be read.
pub const COMMIT_HELD_SMALL: u64 = 16 << 20;
/// What a commit's share of [`COMMIT_HELD_MOST`] is counted in: the most
/// one piece of a file holds.
const COMMIT_UNIT: u64 = pill_proto::wire::ATTACHMENT_PIECE_MOST;
/// How long a commit a tool call makes waits for its share of
/// [`COMMIT_HELD_MOST`] in all, then is told to try again: well inside the
/// 600 s a node waits for a call that reads a file (its
/// `tools::UPLOAD_FROM_FOLDER_WAIT`), the rest of it left for the read.
pub(crate) const COMMIT_HELD_WAIT: std::time::Duration = std::time::Duration::from_secs(120);
/// As [`COMMIT_HELD_WAIT`], for a commit the hub makes itself (the output of
/// a render it ran): no node waits for it and nothing retries it by itself,
/// so it waits its turn as long as a first revision's read may go on
/// ([`INITIAL_READ_MOST`]), and no longer.
pub(crate) const COMMIT_HUB_WAIT: std::time::Duration = std::time::Duration::from_secs(600);
/// By when, counted from when the node made a call that writes a machine's
/// file ([`staged_within`]; `deliverable_commit`, its content inline too, and
/// `deliverable_patch`), what it writes must be staged there, whatever the
/// call did before: read its `file_path`, wait for its share of memory, read
/// the file as it is. Each of those ends by then too.
/// Past it the write is given up ([`ByteSourceError::Late`]) and the file is
/// never changed, so none changes long after its caller was told the call is
/// late: a node waits [`NODE_WAITS`] for one that reads a file, and the rest
/// of that is left to commit.
/// A save its machine was already told to commit is always waited for
/// (`file_write`'s `COMMIT_WAIT`), since the file may hold it by then.
pub const STAGED_WITHIN: std::time::Duration = std::time::Duration::from_secs(540);
const _: () = assert!(COMMIT_HELD_WAIT.as_secs() < STAGED_WITHIN.as_secs(), "a commit let in at the last moment must have time left to write");
const _: () = assert!(3 * BYTES_MOST <= COMMIT_HELD_MOST - COMMIT_HELD_SMALL, "the most one commit holds (its file, a copy, and the file it lands on) must fit, or it would wait for ever");
/// How long a node waits for a call that reads a file where its thread runs:
/// its `tools::UPLOAD_FROM_FOLDER_WAIT` and `tools::LONG_POLL_GRACE`, which
/// say so there. Changed with them.
const NODE_WAITS: std::time::Duration = std::time::Duration::from_secs(630);
const _: () = assert!(STAGED_WITHIN.as_secs() < NODE_WAITS.as_secs(), "a write must be given up before its node gives up the call");

/// What is left at `now` of [`STAGED_WITHIN`] for a call its node made at
/// `call_at` ([`pill_proto::wire::ToolCallFrame::at`]): one sent again after
/// a dropped link or a hub's restart has only the rest of its time. The two
/// times are of two clocks: a call with no time of its own, one from ahead,
/// and one older than a node waits ([`NODE_WAITS`]: no longer sent, so its
/// node's clock is behind) have all of it.
fn staged_within(now: pill_proto::Millis, call_at: pill_proto::Millis) -> std::time::Duration {
    let elapsed = sent_ago(now, call_at);
    if elapsed > NODE_WAITS { STAGED_WITHIN } else { STAGED_WITHIN.saturating_sub(elapsed) }
}

/// How long before `now` a call was made, at `call_at` by its node's clock:
/// none for one with no time of its own, or from ahead.
fn sent_ago(now: pill_proto::Millis, call_at: pill_proto::Millis) -> std::time::Duration {
    if call_at > 0 { std::time::Duration::from_millis(now.saturating_sub(call_at).max(0) as u64) } else { std::time::Duration::ZERO }
}

/// How long before the hub had it a call was made for it to be taken as
/// perhaps sent again ([`Due::late`]): longer than a link takes.
const SENT_AGAIN_PAST: std::time::Duration = std::time::Duration::from_secs(1);

/// By when what a call writes to a machine's own file must be staged there,
/// and how late the hub had the call.
#[derive(Clone, Copy, Debug)]
struct Due {
    by: tokio::time::Instant,
    /// How long before the hub had it its node made it, by their two clocks.
    sent_ago: std::time::Duration,
    /// None of [`STAGED_WITHIN`] was left as the hub had it.
    spent: bool,
    /// It may write the file: a proposal reads it alone.
    writes: bool,
}

/// How what a call that came with no time left is told begins
/// ([`Due::late`]), by which the hub's log knows it.
const CAME_SPENT: &str = "the call reached the hub";

impl Due {
    /// Of a call the hub has at `now`, made by its node at `call_at`
    /// ([`staged_within`]).
    fn of_call(now: pill_proto::Millis, call_at: pill_proto::Millis) -> Due {
        let left = staged_within(now, call_at);
        Due { by: tokio::time::Instant::now() + left, sent_ago: sent_ago(now, call_at), spent: left.is_zero(), writes: true }
    }

    /// What a call is told whose write was given up as `took` (what was
    /// waited for) had not ended by then; `or` says what to do but try
    /// again. This try wrote nothing, which is all that is known of a write
    /// sent again (a hub that stopped between the file's commit and its
    /// revision's left it written). One that had no time left as it came is
    /// either such a call or of a node whose clock is behind, where every
    /// try ends so: it is told both.
    fn late(&self, took: &str, or: &str) -> ToolError {
        let again = if self.writes && (self.spent || self.sent_ago >= SENT_AGAIN_PAST) {
            "If the call was sent again after a dropped link or a restart, an earlier try may have written the file: check what it holds now first. Then try again"
        } else {
            "Try again"
        };
        let message = if self.spent {
            format!(
                "{CAME_SPENT} {} minutes after it was made, by the clock of the machine that sent it, too late for the deliverable's file to be read or written: this try wrote nothing. {again}{or}. If a new call is told the same, that machine's clock is behind, and every try ends so until it is set right",
                self.sent_ago.as_secs() / 60
            )
        } else {
            format!("{took} took too long: this try wrote nothing. {again}{or}")
        };
        ToolError::new("unavailable", message).with("retryable", true)
    }
}

/// The field of an answer a picture's bytes go in, as every picture tool's
/// (`crate::tools::IMAGE_RESULT_TOOLS`): held to no text's or answer's size.
const PICTURE_FIELD: &str = "bytes_b64";
/// The most bytes one `deliverable_commit` reads from its `file_path`,
/// read in pieces where the thread runs (its machine, or its cloud
/// sandbox over its link): as much as any deliverable's bytes read or
/// written here ([`BYTES_MOST`]). Its bytes never cross a link in one
/// frame, so no frame's size bounds it, as one does [`COMMIT_SENT_MOST`].
pub const COMMIT_BYTES_MOST: usize = 64 << 20;
const _: () = assert!(COMMIT_BYTES_MOST as u64 <= BYTES_MOST, "a file committed must be one a deliverable's bytes may be read back from");
/// The most bytes of a commit's inline `text` or `bytes_base64` as sent
/// (as JSON writes the string, [`sent_len`]), checked before anything is
/// decoded: a call reaches the hub as one frame over its node's link, which
/// carries at most 16 MiB, and a larger one would drop the link, not be
/// refused. Half of it, as a result sent back is held to
/// (`tools::MAX_TOOL_RESULT_FRAME_BYTES`).
pub const COMMIT_SENT_MOST: usize = 8 << 20;
/// The most bytes base64 within [`COMMIT_SENT_MOST`] holds: 6 MiB.
pub const COMMIT_BASE64_BYTES_MOST: usize = COMMIT_SENT_MOST / 4 * 3;
/// How many OOXML passes (audit, inspect, patch, diff, an inline patch
/// replayed, a wake's diff) run at once, each on a blocking thread.
pub const HEAVY_MOST: usize = 4;

// ---------------------------------------------------------------- the seams

/// A boxed future, so the seams are object safe.
pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Why bytes could not be read or written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ByteSourceError {
    /// Not there (a path gone, an attachment no longer kept).
    NotFound(String),
    /// Not reachable now (a machine away), or not read from here at all.
    Unavailable(String),
    /// Writing back is not wired for this source yet.
    WriteBackendUnavailable,
    /// Not the caller's to write: a path outside the folders it may save
    /// in, a thread that only reads or runs isolated, a file never saved
    /// (a key, a hook). Nothing was written.
    Refused(String),
    /// The bytes changed since they were read: the write was not made.
    Conflict { current_sha256: Option<String>, message: String },
    /// A person holds an edit lease on it now (a lock the write found): the
    /// write was not made, and the edit is proposed instead.
    HumanLease(ActiveHumanLease),
    /// Over [`BYTES_MOST`].
    TooLarge(u64),
    /// The machine keeps no earlier version of a file this large, so it is
    /// not overwritten: what the machine said. Nothing was written.
    SnapshotTooLarge(String),
    /// The machine did not read out its file, or take the new bytes, by the
    /// time it was given ([`STAGED_WITHIN`]). Nothing was written.
    Late,
}

impl std::fmt::Display for ByteSourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ByteSourceError::NotFound(why) => write!(f, "not found: {why}"),
            ByteSourceError::Unavailable(why) => write!(f, "unavailable: {why}"),
            ByteSourceError::WriteBackendUnavailable => write!(f, "writing back to this source is not wired yet"),
            ByteSourceError::Refused(why) => write!(f, "refused: {why}"),
            ByteSourceError::Conflict { message, .. } => write!(f, "{message}"),
            ByteSourceError::HumanLease(lease) => write!(f, "{} is editing it", lease.holder),
            ByteSourceError::TooLarge(most) => write!(f, "over {most} bytes"),
            ByteSourceError::SnapshotTooLarge(why) => write!(f, "too large to keep its earlier version: {why}"),
            ByteSourceError::Late => write!(f, "its machine took too long, and nothing was written"),
        }
    }
}

/// What a write-back made: the bytes' fingerprint and where the revision's
/// bytes are kept from now on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrittenBack {
    pub sha256: String,
    pub byte_size: u64,
    pub external_version: Option<String>,
    pub content_ref: RevisionContentRef,
    /// The version of a machine's file this write replaced, kept there
    /// (its snapshot id), when there was one: put back if the revision is
    /// refused, and said in the revision's summary.
    pub replaced_snapshot: Option<String>,
    /// A machine's file's version once written: a put back is made only
    /// while the file is still this.
    pub written_version: Option<pill_proto::node_files::FileVersion>,
}

/// A kept file found where a deliverable's bytes are read
/// ([`DeliverableByteSource::kept_file`]): the hub's uploads folder, and
/// its path among them as kept, to be opened there
/// (`crate::visual_render::kept_file`) and read a chunk at a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptFile {
    pub uploads: std::path::PathBuf,
    pub path: String,
    pub size: u64,
}

/// Where a deliverable's bytes are read from, and written back to.
pub trait DeliverableByteSource: Send + Sync {
    /// The live bytes of the deliverable's source, read as `actor`: a
    /// thread's read is held to what it may read
    /// ([`ByteSourceError::Refused`] past it, nothing of the bytes said).
    fn read_source<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>>;
    /// A revision's bytes, by its content reference (never an inline
    /// patch: those are applied to their parent here), read as `actor`. A
    /// machine's snapshot is read only of the deliverable's own file: one
    /// naming any other is [`ByteSourceError::Refused`].
    fn read_content<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, content: &'a RevisionContentRef) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>>;
    /// Where the kept file `attachment` (a deliverable's own, or a
    /// revision's) lies among the hub's uploads, held to the same walls as
    /// [`DeliverableByteSource::read_source`] and
    /// [`DeliverableByteSource::read_content`] hold its bytes to as `actor`
    /// reads them (refused in the same words), so a save reads it a chunk
    /// at a time and never whole (`crate::file_save`). None, by default,
    /// where this source keeps no files of its own: its bytes are then read
    /// whole, as ever.
    fn kept_file<'a>(&'a self, _: &'a Actor, _: &'a Deliverable, _: &'a pill_proto::AttachmentId) -> BoxFut<'a, Result<Option<KeptFile>, ByteSourceError>> {
        Box::pin(async { Ok(None) })
    }
    /// Whether [`DeliverableByteSource::write_back`] may write this
    /// deliverable's source at all.
    fn can_write(&self, deliverable: &Deliverable) -> bool;
    /// Writes `bytes` over the source atomically as `actor` (what it may
    /// write is its own), only while it still holds what `expected_sha256`
    /// names: the bytes the source is known to hold, which for a machine's
    /// file under an accepted proposal (never written there) are its own
    /// snapshot's beneath it, not the base's (and, when given, the source's
    /// own `expected_external_version`);
    /// else [`ByteSourceError::Conflict`] with what it holds now. A person's
    /// lock found at write time is [`ByteSourceError::HumanLease`], a write
    /// not `actor`'s to make [`ByteSourceError::Refused`], and one not ready
    /// to be put in place by `until` [`ByteSourceError::Late`]: nothing is
    /// written in any of them. Once it is being put in place it is waited
    /// for past `until`, never given up unknown.
    fn write_back<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, bytes: &'a [u8], expected_sha256: &'a str, expected_external_version: Option<&'a str>, until: tokio::time::Instant) -> BoxFut<'a, Result<WrittenBack, ByteSourceError>>;
    /// Puts back what `written` replaced once the revision it was made for
    /// was refused, only where nothing changed it since: the source's
    /// fingerprint afterwards. By default `before` written back over it.
    fn undo_write<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, written: &'a WrittenBack, before: &'a [u8]) -> BoxFut<'a, Result<String, ByteSourceError>> {
        Box::pin(async move { self.write_back(actor, deliverable, before, &written.sha256, written.external_version.as_deref(), tokio::time::Instant::now() + STAGED_WITHIN).await.map(|back| back.sha256) })
    }
    /// Whether [`DeliverableByteSource::undo_write`] puts back a machine's
    /// file from the bytes it is given (as the default does). One that
    /// puts it back from the machine's own kept version says no, and a
    /// patch never holds the bytes beneath its base's chain for it.
    fn needs_undo_bytes(&self) -> bool {
        true
    }
    /// A previously observed snapshot of a machine's deliverable file for
    /// `(deliverable, sha256)`, consulted only AFTER `read_content` has
    /// verified the caller may read the deliverable's own file and the live
    /// file has since moved on to a newer revision.
    fn read_snapshot(&self, _deliverable: &Deliverable, _sha256: &str) -> Option<Vec<u8>> {
        None
    }
    /// Best-effort hook to remember observed bytes for a `Node` deliverable
    /// revision so subsequent `deliverable_diff` calls can compare across
    /// revisions after the live file changes on disk.
    fn remember_snapshot(&self, _deliverable: &Deliverable, _bytes: &[u8]) {}
    /// Best-effort: a machine's deliverable file read now, as `actor`, and
    /// remembered as [`DeliverableByteSource::remember_snapshot`] would. One
    /// too large to be kept is never read whole. Nothing, by default.
    fn observe_snapshot<'a>(&'a self, _actor: &'a Actor, _deliverable: &'a Deliverable) -> BoxFut<'a, ()> {
        Box::pin(async {})
    }
    /// Lets go of a member's upload a squashed autosave kept, only when
    /// nothing in the record keeps it (asked again here, with no command
    /// naming it under way: [`hold_kept`]) and it was never sent, carried or
    /// made anything of. By default nothing is let go.
    fn forget_unsent_attachment<'a>(&'a self, _attachment: &'a pill_proto::AttachmentId) -> BoxFut<'a, ()> {
        Box::pin(async {})
    }
}

/// A person editing a deliverable now (an open editor's lease).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveHumanLease {
    /// Who holds it, in words or an id.
    pub holder: String,
    pub since: Millis,
    pub until: Option<Millis>,
}

/// Whether a person holds an edit lease on a deliverable.
pub trait ActiveEditLeaseLookup: Send + Sync {
    fn active_human_lease<'a>(&'a self, deliverable: &'a DeliverableId) -> BoxFut<'a, Option<ActiveHumanLease>>;
}

/// No leases: what the hub knows until a lock table plugs in.
pub struct NoLeases;

impl ActiveEditLeaseLookup for NoLeases {
    fn active_human_lease<'a>(&'a self, _: &'a DeliverableId) -> BoxFut<'a, Option<ActiveHumanLease>> {
        Box::pin(async { None })
    }
}

/// Leases set by hand: for tests, and anything that learns of them itself.
#[derive(Default)]
pub struct MemoryLeases {
    held: Mutex<HashMap<DeliverableId, ActiveHumanLease>>,
}

impl MemoryLeases {
    pub fn new() -> Arc<MemoryLeases> {
        Arc::default()
    }

    pub fn hold(&self, deliverable: &DeliverableId, lease: ActiveHumanLease) {
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(deliverable.clone(), lease);
    }

    pub fn release(&self, deliverable: &DeliverableId) {
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(deliverable);
    }
}

impl ActiveEditLeaseLookup for MemoryLeases {
    fn active_human_lease<'a>(&'a self, deliverable: &'a DeliverableId) -> BoxFut<'a, Option<ActiveHumanLease>> {
        let found = self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(deliverable).cloned();
        Box::pin(async move { found })
    }
}

// ------------------------------------------------------ the hub's own bytes

/// What a read on a machine no longer paired says, whoever reads: never
/// the names of the machines that are.
pub(crate) const MACHINE_GONE: &str = "that machine isn't paired any more";

/// What a read on a machine paired but not connected now says: never its
/// name.
pub(crate) const MACHINE_AWAY: &str = "that machine is away";

/// How big a piece of a kept file is written at a time.
const KEEP_PIECE: usize = 16 << 20;

/// Who a deliverable's bytes are read for, given who named them: bytes the
/// member or the hub named (the deliverable they registered, a revision
/// they committed) are theirs to hand to any thread that sees the
/// deliverable, so read with their reach; bytes a thread named are read
/// with the caller's own, never more ([`HubByteSource`]).
pub fn reader_for(caller: &Actor, named_by: &Actor) -> Actor {
    match (caller, named_by) {
        (Actor::Thread { .. }, Actor::Member { .. } | Actor::Hub) => Actor::Hub,
        _ => caller.clone(),
    }
}

/// A machine's path as the checks here compare it: trimmed, a `file://`
/// taken off, and a Windows `\` read as `/`.
fn folded(path: &str) -> String {
    let bare = path.trim();
    bare.strip_prefix("file://").unwrap_or(bare).replace('\\', "/")
}

/// Whether a machine's path reaches into a folder or file that holds
/// secrets ([`pill_proto::secret_as_read`]: as written, or as a drive that
/// folds letters reads it): never read from here, for anyone. A thread's own folder in Pill's state
/// (`~/.pill/node/threads/<thread>`, [`pill_proto::thread_workspace_of`],
/// which never names one with a key or a login inside it) is not one, as
/// the machine reads it (`pill_files::Places::in_state`): whose it is to
/// read is [`thread_read_refused`]'s to say, and the machine's.
fn secret_path(path: &str) -> bool {
    pill_proto::normal_path(&folded(path)).is_some_and(|normal| pill_proto::secret_as_read(&normal) && pill_proto::thread_workspace_of(&normal).is_none())
}

/// The `own` folder in Pill's state of the thread reading
/// (`~/.pill/node/threads/<own>`, as the path writes it) when `path` lies
/// in it, with nothing inside it that holds secrets
/// ([`pill_proto::own_thread_workspace_root_under`]); or its folder where
/// the machine it runs on said it keeps them (`threads_dir`,
/// [`threads_dir_on`]). Only the reader's own: a folder of a thread it
/// comes from is read only inside the folders it may read
/// ([`thread_reach`]).
fn own_workspace(path: &str, own: &str, threads_dir: Option<&str>) -> Option<String> {
    pill_proto::own_thread_workspace_root_under(&folded(path), own, threads_dir)
}

/// Where `node` keeps its threads' own folders, as it said
/// ([`pill_proto::Node::threads_dir`]), when `thread` runs on it: none for
/// any other machine, a thread that is not there, or a machine gone.
fn threads_dir_on(store: &pill_record::SqliteStore, row: &Thread, node: &pill_proto::NodeId) -> Result<Option<String>, pill_record::StoreError> {
    let runs_on = match (&row.node, &row.place) {
        (Some(node), _) => Some(node.clone()),
        (None, Some(place)) => store.find::<pill_proto::Place>(place.as_str())?.and_then(|place| place.node),
        (None, None) => None,
    };
    if runs_on.as_ref() != Some(node) {
        return Ok(None);
    }
    Ok(store.find::<pill_proto::Node>(node.as_str())?.filter(|node| !node.revoked).and_then(|node| node.threads_dir))
}

/// What a thread reads on a machine: the folders it may read there
/// ([`thread_reach`]), and where that machine keeps its threads' own
/// ([`threads_dir_on`]).
struct ThreadReach {
    within: Vec<String>,
    threads_dir: Option<String>,
}

impl ThreadReach {
    /// The folders `path` is read inside for the thread `own`, or why it is
    /// refused ([`thread_read_refused`]). A file in its own folder names
    /// that folder too, for the machine to read it in; a folder of a thread
    /// it comes from is named only as `within` already holds it.
    fn within_for(self, path: &str, own: &str) -> Result<Vec<String>, String> {
        let ThreadReach { mut within, threads_dir } = self;
        if let Some(why) = thread_read_refused(path, &within, own, threads_dir.as_deref()) {
            return Err(why);
        }
        if let Some(root) = own_workspace(path, own, threads_dir.as_deref()).filter(|root| !within.contains(root)) {
            within.push(root);
        }
        Ok(within)
    }
}

/// Why the thread `own` may not read `path` on a machine where it may read
/// `within` (its granted folders), if it may not: a path that climbs out
/// with `..`, one not named in full, one that holds secrets, or one
/// outside every folder it may read. A path in its own folder in Pill's
/// state, or in the folder its machine keeps for it (`threads_dir`), is its
/// to read, as the machine reads it for it; another thread's,
/// even one it comes from, only inside `within` (the folder it works in,
/// or one it was passed). Said without anything of the file.
pub fn thread_read_refused(path: &str, within: &[String], own: &str, threads_dir: Option<&str>) -> Option<String> {
    let bare = path.trim();
    let bare = bare.strip_prefix("file://").unwrap_or(bare);
    if bare.split(['/', '\\']).any(|part| part == "..") {
        return Some("a path may not climb out with `..`".into());
    }
    if !absolute_on_machine(bare) {
        return Some(format!("{bare} is not a full path on its machine"));
    }
    if own_workspace(bare, own, threads_dir).is_some() {
        return None;
    }
    if secret_path(bare) {
        return Some(format!("{bare} holds secrets, which are never read"));
    }
    let within: Vec<String> = within.iter().map(|folder| folder.replace('\\', "/")).collect();
    if !pill_proto::path_within(&folded(bare), &within) {
        return Some(format!("{bare} is outside the folders this thread may read"));
    }
    None
}

/// The folders `thread` may read on `node`: what its task, its claimed
/// items, its project and the member let it read there
/// ([`crate::files::thread_folders`]), the folder it works in when that is
/// a folder of `node` (the machine it runs on, else its place's: a folder
/// of the same name on another machine is not its), which may be one in
/// Pill's state of a thread of its line ([`crate::files::workspace_lineage`]:
/// a helper working in its starter's `<W>/tree`), and that folder alone.
/// Any other folder of its line's threads it reads only through the paths
/// it was passed, as [`crate::files::thread_folders`] keeps them; its own
/// folder in Pill's state, [`thread_read_refused`] lets through. Refused
/// for a thread that is not there, or a contact's conversation (which
/// reads nothing of the owner's machines).
async fn thread_reach(way: &WayIn, thread: &pill_proto::ThreadId, node: &pill_proto::NodeId) -> Result<ThreadReach, ByteSourceError> {
    let actor = Actor::Thread { thread: thread.clone() };
    if let crate::attachments::Sender::Contact(_) = way.sender_of(&actor).await {
        return Err(ByteSourceError::Refused("this conversation reads no files on the owner's machines".into()));
    }
    let (id, on) = (thread.clone(), node.clone());
    let reach = way
        .record
        .read(move |store| {
            let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(None) };
            // In an Isolated VM: no folder of any machine, its project's too.
            if crate::file_write::runs_in_vm(store, &row)? {
                return Ok(Some(Err(ByteSourceError::Refused(crate::files::VM_READS_NO_MACHINE.into()))));
            }
            let mut within = crate::files::thread_folders(store, &id, Some(&on))?;
            let runs_on = match (&row.node, &row.place) {
                (Some(node), _) => Some(node.clone()),
                (None, Some(place)) => store.find::<pill_proto::Place>(place.as_str())?.and_then(|place| place.node),
                (None, None) => None,
            };
            if runs_on.as_ref() == Some(&on) {
                let line = crate::files::seen_workspace_lineage(store, &row)?;
                if let Some(folder) = works_in_line(row.folder.as_deref(), &line).filter(|f| !within.contains(f)) {
                    within.push(folder);
                }
            }
            Ok(Some(Ok(ThreadReach { within, threads_dir: threads_dir_on(store, &row, &on)? })))
        })
        .await
        .map_err(|err| ByteSourceError::Unavailable(err.to_string()))?;
    reach.unwrap_or_else(|| Err(ByteSourceError::Refused(format!("thread {thread} is not there"))))
}

/// The folder a file lies in, as its path writes it, for a read held to
/// that folder: `/` for a file at the top of a Unix machine, `C:\` at a
/// drive's, `~` for one right under the home folder, and a path with no
/// folder (`~` itself) for itself.
fn parent_folder(path: &str) -> String {
    let bare = path.trim();
    let bare = bare.strip_prefix("file://").unwrap_or(bare);
    let trimmed = bare.trim_end_matches(['/', '\\']);
    let trimmed = if trimmed.is_empty() { bare } else { trimmed };
    match trimmed.rfind(['/', '\\']) {
        // At the top of a Unix machine.
        Some(0) => trimmed[..1].to_owned(),
        Some(at) => {
            let head = &trimmed[..at];
            // At the top of a drive (`C:`): its root, `C:\`.
            if head.len() == 2 && head.as_bytes()[0].is_ascii_alphabetic() && head.ends_with(':') {
                trimmed[..=at].to_owned()
            } else {
                head.to_owned()
            }
        }
        None => trimmed.to_owned(),
    }
}

/// One piece of a file as a node gave it: its bytes, and the file's size.
fn piece_bytes(piece: pill_proto::wire::FilePiece) -> Result<(Vec<u8>, u64, u64), ByteSourceError> {
    if let Some(why) = piece.error {
        return Err(ByteSourceError::NotFound(why));
    }
    if piece.size > BYTES_MOST {
        return Err(ByteSourceError::TooLarge(BYTES_MOST));
    }
    let bytes = match (piece.text, piece.base64) {
        (Some(text), _) => text.into_bytes(),
        (None, Some(b64)) => crate::pictures::base64_decode(&b64).map_err(ByteSourceError::Unavailable)?,
        (None, None) => Vec::new(),
    };
    Ok((bytes, piece.length, piece.size))
}

/// A node's file read piece by piece, as `actor`, never `unrestricted`:
/// the machine follows its links and reads it only inside the folders the
/// read is held to, never one it never reads (keys, logins, Pill's own
/// state but a thread's own folder there). The member's and the hub's read
/// is held to the folder the file lies in ([`parent_folder`]): anything
/// the machine's user may read there, never a file that holds secrets, and
/// never one a link leads to elsewhere. A thread reads only inside the
/// folders it may read there ([`thread_reach`], [`thread_read_refused`]),
/// checked here first and held to them on the machine too: anything else
/// is [`ByteSourceError::Refused`], and nothing is asked of the machine.
async fn node_file_on(way: &WayIn, actor: &Actor, node: &pill_proto::NodeId, path: &str) -> Result<Vec<u8>, ByteSourceError> {
    node_file_most(way, actor, node, path, BYTES_MOST).await
}

/// [`node_file_on`], held to `most` bytes: a file larger is
/// [`ByteSourceError::TooLarge`] once its first piece says its size,
/// never read whole.
async fn node_file_most(way: &WayIn, actor: &Actor, node: &pill_proto::NodeId, path: &str, most: u64) -> Result<Vec<u8>, ByteSourceError> {
    read_pieces(&node_file_reach(way, actor, node, path).await?, most.min(BYTES_MOST)).await
}

/// A file a reader was let read, where it is, and what the read is held to
/// there: whoever made it has checked the path and the reader already.
struct FileReach {
    files: Arc<crate::files::Files>,
    /// A machine, or a thread's sandbox over its link.
    on: pill_proto::NodeId,
    path: String,
    within: Vec<String>,
    thread: Option<pill_proto::ThreadId>,
    /// The threads whose own folders it may reach, for a read under
    /// fine-grained folder access ([`crate::files::Files::held_to`]).
    walls: Option<Vec<String>>,
}

/// Where `actor` reads the file at `path` on `node`, or why it may not
/// ([`node_file_on`]): nothing is asked of the machine.
async fn node_file_reach(way: &WayIn, actor: &Actor, node: &pill_proto::NodeId, path: &str) -> Result<FileReach, ByteSourceError> {
    let files = way.files.get().cloned().ok_or_else(|| ByteSourceError::Unavailable("this hub reads no files yet".into()))?;
    let thread = match actor {
        Actor::Member { .. } | Actor::Hub => None,
        Actor::Thread { thread } => Some(thread.clone()),
        _ => return Err(ByteSourceError::Refused("only the member, the hub or a thread reads a deliverable's file".into())),
    };
    // A machine's own files are the owner's: another member opens what the hub
    // keeps of a deliverable, never the file on its machine.
    if crate::registry::is_other_member(&way.record, actor).await.map_err(ByteSourceError::Unavailable)? {
        return Err(ByteSourceError::Refused(crate::registry::MACHINES_OWNER_ONLY.into()));
    }
    if secret_path(path) {
        return Err(ByteSourceError::Refused(format!("{} holds secrets, which are never read", path.trim())));
    }
    let within = match &thread {
        // A thread's: checked against its folders before anything is asked.
        Some(thread) => thread_reach(way, thread, node).await?.within_for(path, thread.as_str()).map_err(ByteSourceError::Refused)?,
        None => vec![parent_folder(path)],
    };
    // Said in fixed words, never `node_named`'s own (which names every
    // machine connected, or this one): a thread reading across a sealed
    // wall learns no machine's or place's name from it. Another project's
    // Agent-Managed server is one no longer paired, connected or away.
    files.reachable_for(&way.record, actor, node).await.map_err(|why| ByteSourceError::Unavailable(why.into()))?;
    // Under fine-grained folder access a thread's folders there are fewer:
    // never one it named for itself. The machine holds it to them alone, and
    // to the walls its other reads are held to.
    let (within, walls) = match Box::pin(files.held_to(&way.record, actor, node, &[path])).await.map_err(ByteSourceError::Refused)? {
        Some(held) => {
            let walls = Box::pin(files.walls_for(&way.record, actor, held.thread.as_ref(), path, false)).await.map_err(ByteSourceError::NotFound)?;
            (held.roots, Some(walls))
        }
        None => (within, None),
    };
    Ok(FileReach { files, on: node.clone(), path: path.trim().to_owned(), within, thread, walls })
}

/// The file `from` reaches, read piece by piece
/// ([`pill_proto::wire::ATTACHMENT_PIECE_MOST`] at a time) as its `thread`,
/// never `unrestricted`, only inside its `within`, and held to `most` bytes:
/// a file larger is [`ByteSourceError::TooLarge`] once its first piece says
/// its size, never read whole.
///
/// What answers is not trusted: each piece must be the one asked for (its
/// `offset`), hold the bytes it says (`length`), never more than asked
/// ([`pill_proto::wire::ATTACHMENT_PIECE_MOST`]), and say the same size as
/// the first. A piece short of its size must be a whole piece but for the
/// at most 3 bytes a node leaves for the next when a piece would cut a
/// character of text in two ([`PIECE_TRIM_MOST`]), and a read takes no more
/// pieces than its size needs ([`pieces_most`]): a sandbox that lies (a
/// byte a piece) never holds the read through millions of round trips. An
/// empty piece before that size is reached, or bytes past it, is a file
/// that changed while it was read. Any of these fails the read at once
/// ([`ByteSourceError::Unavailable`]), never loops, and keeps nothing.
async fn read_pieces(from: &FileReach, most: u64) -> Result<Vec<u8>, ByteSourceError> {
    let mut read = PartRead::default();
    read_piece(from, most, &mut read).await?;
    read_rest(from, most, read).await
}

/// A file read as far as its pieces so far ([`read_pieces`]).
#[derive(Default)]
struct PartRead {
    /// Its bytes from the start: the next piece begins where they end.
    bytes: Vec<u8>,
    /// Its size, as its first piece said it.
    size: Option<u64>,
    pieces: u64,
    done: bool,
}

/// The pieces of `read` still to come, and the whole file.
async fn read_rest(from: &FileReach, most: u64, mut read: PartRead) -> Result<Vec<u8>, ByteSourceError> {
    // Room for all of it at once, never twice as much while it grows: its
    // size was held to `most` as it was said.
    if !read.done {
        read.bytes.reserve_exact((read.size.unwrap_or_default() as usize).saturating_sub(read.bytes.len()));
    }
    while !read.done {
        read_piece(from, most, &mut read).await?;
    }
    Ok(read.bytes)
}

/// The next piece of `read`, held to what [`read_pieces`] says.
async fn read_piece(from: &FileReach, most: u64, read: &mut PartRead) -> Result<(), ByteSourceError> {
    const ASKED: u64 = pill_proto::wire::ATTACHMENT_PIECE_MOST;
    let offset = read.bytes.len() as u64;
    let id = from.files.order_id("files");
    let order = pill_proto::wire::HubFrame::ReadFile(pill_proto::wire::ReadFile {
        id: id.clone(),
        path: from.path.clone(),
        within: from.within.clone(),
        offset,
        length: Some(ASKED),
        thread: from.thread.clone(),
        unrestricted: false,
        allowed_threads: from.walls.clone(),
        ..pill_proto::wire::ReadFile::default()
    });
    let piece = match from.files.ask(&from.on, id, order).await {
        Ok(pill_proto::wire::NodeFrame::FilePiece(piece)) => piece,
        Ok(_) => return Err(ByteSourceError::Unavailable(ANSWERED_ELSE.into())),
        Err(why) => return Err(ByteSourceError::Unavailable(why)),
    };
    read.pieces += 1;
    let at = piece.offset;
    let (bytes, length, size) = piece_bytes(piece)?;
    // Not the piece asked for, not the bytes it says it holds, or more
    // than was asked.
    if at != offset || bytes.len() as u64 != length || length > ASKED {
        return Err(ByteSourceError::Unavailable(ANSWERED_ELSE.into()));
    }
    if size > most {
        return Err(ByteSourceError::TooLarge(most));
    }
    if *read.size.get_or_insert(size) != size {
        return Err(changed_while_read());
    }
    if bytes.is_empty() {
        // Short of its size: never kept cut short. At it (an empty
        // file's first piece): read whole.
        if offset < size {
            return Err(changed_while_read());
        }
        read.done = true;
        return Ok(());
    }
    // Bytes past its size: never kept.
    let left = size.saturating_sub(offset);
    if length > left {
        return Err(changed_while_read());
    }
    // Short of its size, and less than a whole piece: a file that
    // shrank while it was read (or a node that lies, a byte a piece),
    // never asked again and again.
    if length < left && length < ASKED.min(left).saturating_sub(PIECE_TRIM_MOST) {
        return Err(changed_while_read());
    }
    read.bytes.extend(bytes);
    read.done = read.bytes.len() as u64 >= size;
    if !read.done && read.pieces >= pieces_most(size) {
        return Err(ByteSourceError::Unavailable(ANSWERED_ELSE.into()));
    }
    Ok(())
}

/// The most bytes a node leaves off a piece for the next, so as never to
/// cut a character of text in two (`pill_files::read_opened`: at most the
/// first 3 bytes of a 4-byte UTF-8 character).
const PIECE_TRIM_MOST: u64 = 3;

/// The most pieces a read of a file of `size` bytes takes
/// ([`read_pieces`]): one per 64 KiB, and two more, so a whole piece
/// asked for at a time ([`pill_proto::wire::ATTACHMENT_PIECE_MOST`], 1
/// MiB, each at most [`PIECE_TRIM_MOST`] bytes short) is never stopped,
/// while a node that sends less (a byte a piece) is stopped long before
/// a 64 MiB file's millions of round trips.
fn pieces_most(size: u64) -> u64 {
    (size / (64 << 10)).saturating_add(2)
}

/// What a read is told when what answered (a machine, or a thread's cloud
/// sandbox over its link) sent a piece other than the one asked for, or
/// more or less of it than a piece holds ([`read_pieces`]).
const ANSWERED_ELSE: &str = "the machine or cloud sandbox that holds the file answered something else";

/// A file whose pieces disagree on its size, or end short of it
/// ([`read_pieces`]).
fn changed_while_read() -> ByteSourceError {
    ByteSourceError::Unavailable("the file changed while it was read".into())
}

/// Where the hub keeps files.
pub(crate) fn stores_of(way: &WayIn) -> crate::attachments::Stores {
    way.stores.get().cloned().unwrap_or_else(|| crate::attachments::Stores::sharing(&way.data, way.ids.clone()))
}

/// Where a kept artifact lies among the hub's uploads, read no further:
/// one no longer kept is not found, one over [`BYTES_MOST`] too large.
fn kept_where(way: &WayIn, attachment: &pill_proto::AttachmentId) -> Result<KeptFile, ByteSourceError> {
    let stores = stores_of(way);
    let meta = crate::attachments::recall(&stores.uploads, attachment).ok_or_else(|| ByteSourceError::NotFound(format!("{attachment} is no longer kept")))?;
    if meta.size > BYTES_MOST {
        return Err(ByteSourceError::TooLarge(BYTES_MOST));
    }
    Ok(KeptFile { uploads: stores.uploads, path: meta.path, size: meta.size })
}

/// Whether a thread that sends as `sender` may read the kept file `id`
/// for a deliverable of `project`, as a thread of work may make one its
/// wiki's picture: the owner's assistant any; a thread of work only one
/// of the owner's (never a contact's, never one run elsewhere), and, for a
/// project's deliverable, only one carried into that project
/// ([`crate::attachments::carried_into`]), so a guessed or leaked id never
/// reaches across a project's or a sealed compartment's wall; a contact's
/// conversation none. Outside projects, and for the owner's assistant in
/// any, [`kept_for`] holds it to the projects it sees too
/// and, for a file carried nowhere, to the thread it was made in
/// ([`walls_to_check`]). Blocking work.
pub fn thread_may_read_kept(uploads: &std::path::Path, id: &pill_proto::AttachmentId, sender: &crate::attachments::Sender, project: Option<&pill_proto::ProjectId>) -> bool {
    use crate::attachments::Sender;
    match sender {
        Sender::Owner => true,
        Sender::Contact(_) => false,
        Sender::Work(_) => {
            crate::attachments::recall(uploads, id).is_some_and(|meta| meta.runs_at.is_none())
                && crate::attachments::may_send(uploads, id, sender)
                && project.is_none_or(|project| crate::attachments::carried_into(uploads, id, project))
        }
    }
}

/// What a thread sending as `sender` must see to use the kept file `id`
/// for something of `project` ([`kept_seen`]), read once so the two never
/// disagree: the projects it was carried into
/// ([`crate::attachments::carried_projects`]) and, for a file carried
/// nowhere, the thread it was made in ([`crate::attachments::made_in`]).
/// Nothing when its use is settled by `project`: a thread of work in a
/// project reads only what was carried into it ([`thread_may_read_kept`]),
/// and the owner's assistant or an owner-tier conversation using it in a
/// project it was carried into. Otherwise (outside projects, and for the
/// owner's assistant or an owner-tier conversation, which may make a
/// deliverable in any project it sees, naming any kept file), every
/// project it was carried into, so a file carried only into a sealed
/// project is never read through an open one's deliverable.
///
/// A file carried somewhere is held by its carries alone (D1). A carry is
/// a deliberate send, never a guess: the owner's message or answer, a
/// thread of work's keep in its own project, or a relay by a thread that
/// was itself let use the file and sees where it sends it
/// ([`crate::way_in::WayIn`]'s `note_carried`). So one carried out of a
/// sealed compartment is used by whoever sees every project it was
/// carried into, and one carried into a sealed conversation's project by
/// that conversation. A list of carries that cannot be read is the empty
/// name, no project's ([`crate::attachments::carried_projects`]), refused
/// by [`kept_seen`] all the same. Blocking work.
fn walls_to_check(uploads: &std::path::Path, id: &pill_proto::AttachmentId, sender: &crate::attachments::Sender, project: Option<&pill_proto::ProjectId>) -> (Vec<String>, Option<String>) {
    use crate::attachments::Sender;
    let unsettled = match (sender, project) {
        (_, None) => true,
        (Sender::Owner, Some(project)) => !crate::attachments::carried_into(uploads, id, project),
        _ => false,
    };
    if !unsettled {
        return (Vec::new(), None);
    }
    let carried = crate::attachments::carried_projects(uploads, id);
    let made = if carried.is_empty() { crate::attachments::made_in(uploads, id) } else { None };
    (carried, made)
}

/// Which of `made` (the threads kept files were made in, by their notes,
/// [`crate::attachments::made_in`]) `thread` sees the work of, as one
/// thread sees another's ([`pill_proto::sees_thread`]): itself always,
/// one removed since as it was, never one across a sealed compartment's
/// wall. None for a note that is no thread's id, a thread the record never
/// held, nor when the record cannot be read (fail closed).
///
/// The origin is held to the wall its thread stands behind now (D2), as
/// `reaching_any` reads it, not where it stood when the file was made: a
/// thread the member moves out of a sealed compartment opens what it made
/// there to those who now see it, and one moved in closes what it made
/// before to those outside. A removed thread's work stays where it was.
pub(crate) async fn threads_seen(way: &WayIn, thread: &pill_proto::ThreadId, made: Vec<String>) -> std::collections::HashSet<String> {
    threads_seen_read(way, thread, made).await.unwrap_or_else(|err| {
        eprintln!("pill-hub: which threads' work thread {thread} sees could not be read: {err}");
        Default::default()
    })
}

/// [`threads_seen`], a record that could not be read said as that.
async fn threads_seen_read(way: &WayIn, thread: &pill_proto::ThreadId, made: Vec<String>) -> Result<std::collections::HashSet<String>, crate::record::RecordError> {
    let id = thread.clone();
    way.record
        .read(move |store| {
            let mut seen = std::collections::HashSet::new();
            let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(seen) };
            let mine = crate::reach::reaching(store, &row)?;
            for name in made {
                if name == id.as_str() {
                    seen.insert(name);
                    continue;
                }
                let Ok(other) = pill_proto::ThreadId::parse(&name) else { continue };
                let Some(other) = store.find_any_thread(other.as_str())? else { continue };
                if pill_proto::sees_thread(&mine, &crate::reach::reaching_any(store, &other)?) {
                    seen.insert(name);
                }
            }
            Ok(seen)
        })
        .await
}

/// Which of `projects` (by the names a kept file's carries are noted
/// under, [`crate::attachments::carried_projects`]) `thread` sees the work
/// of, as one thread sees another's ([`pill_proto::sees_thread`]): never
/// across a sealed compartment's wall. None for a thread not there, nor a
/// name that is no project's id. A record that cannot be read is the
/// caller's to fail closed on ([`kept_seen_read`]).
async fn projects_seen(way: &WayIn, thread: &pill_proto::ThreadId, projects: Vec<String>) -> Result<std::collections::HashSet<String>, crate::record::RecordError> {
    let id = thread.clone();
    way.record
        .read(move |store| {
            let mut seen = std::collections::HashSet::new();
            let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(seen) };
            let mine = crate::reach::reaching(store, &row)?;
            for name in projects {
                let Ok(project) = pill_proto::ProjectId::parse(&name) else { continue };
                if pill_proto::sees_thread(&mine, &crate::reach::of_work(store, Some(&project))?) {
                    seen.insert(name);
                }
            }
            Ok(seen)
        })
        .await
}

/// A future kept on the heap, so the way in's futures that await the
/// checks below stay small (`way_in::future_sizes`).
pub(crate) type OnHeap<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Which of the kept files `ids` the thread `thread`, sending as `sender`,
/// may use for something of `project` (a deliverable's, a wiki's, a
/// message's or an answer's: [`kept_project`]): the one check every
/// surface that hands a thread a kept file holds it to (a deliverable's
/// bytes, a wiki's picture, `attachment.picture` and `attachment.file`,
/// `thread.send_attached`, `ask.answer`, `channel.send`, the hub's own
/// kept files read by path). A file the hub keeps that it may read
/// ([`thread_may_read_kept`]: the owner's assistant any, a thread of work
/// only the owner's carried into `project`, a contact's conversation
/// none) and, when that is not settled by `project`
/// ([`walls_to_check`]):
///
/// - carried into no project whose work it does not see
///   ([`projects_seen`]);
/// - carried nowhere, made in no thread whose work it does not see
///   ([`walls_to_check`], [`threads_seen`]): one a thread no carry
///   follows made behind a wall (an owner-tier conversation, a helper
///   outside projects, a conversation a channel's file landed in) stays
///   behind it, and one noted as made in no thread (a channel's file the
///   record put nowhere, an unreadable note) is used by none.
///
/// A leaked or guessed id never reaches across a sealed compartment's
/// wall; a thread that straddles a wall uses none. A file kept before
/// origin notes were (and one the member or the hub kept) has none: its
/// carries alone hold it. Fails closed: none, when the files or the
/// record cannot be read.
pub(crate) fn kept_seen<'a>(way: &'a WayIn, thread: &'a pill_proto::ThreadId, sender: crate::attachments::Sender, ids: Vec<pill_proto::AttachmentId>, project: Option<pill_proto::ProjectId>) -> OnHeap<'a, std::collections::HashSet<pill_proto::AttachmentId>> {
    Box::pin(async move { kept_seen_read(way, thread, sender, ids, project).await.seen })
}

/// What [`kept_seen_read`] found.
#[derive(Default)]
pub(crate) struct KeptSeen {
    /// Those the thread may use.
    pub(crate) seen: std::collections::HashSet<pill_proto::AttachmentId>,
    /// The record could not be read for some of it: one not in `seen` may
    /// be one the thread may use all the same.
    pub(crate) unread: bool,
}

/// [`kept_seen`], and whether the record could not be read for it (logged
/// here), for a caller that says so rather than that the thread may not.
pub(crate) fn kept_seen_read<'a>(way: &'a WayIn, thread: &'a pill_proto::ThreadId, sender: crate::attachments::Sender, ids: Vec<pill_proto::AttachmentId>, project: Option<pill_proto::ProjectId>) -> OnHeap<'a, KeptSeen> {
    Box::pin(async move {
        if ids.is_empty() {
            return KeptSeen::default();
        }
        let mut unread = false;
        let mut failed = |err: crate::record::RecordError| {
            eprintln!("pill-hub: whether thread {thread} may use a kept file could not be read: {err}");
            unread = true;
        };
        // A thread that straddles a sealed wall sees no project's work, its
        // own included: it uses no kept file at all, one carried nowhere
        // too. Not read: none (fail closed).
        let me = thread.clone();
        let straddles = way
            .record
            .read(move |store| match store.find::<Thread>(me.as_str())? {
                Some(row) => store.straddles(&row),
                None => Ok(true),
            })
            .await
            .unwrap_or_else(|err| {
                failed(err);
                true
            });
        if straddles {
            return KeptSeen { seen: Default::default(), unread };
        }
        let uploads = stores_of(way).uploads;
        let checked = tokio::task::spawn_blocking(move || {
            ids.into_iter()
                .filter_map(|id| {
                    // Not kept: refused as one it may not read, the owner's
                    // assistant's too (who may read any that is).
                    let may = crate::attachments::recall(&uploads, &id).is_some() && thread_may_read_kept(&uploads, &id, &sender, project.as_ref());
                    may.then(|| {
                        let (carried, made) = walls_to_check(&uploads, &id, &sender, project.as_ref());
                        (id, carried, made)
                    })
                })
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        let mut carried: Vec<String> = checked.iter().flat_map(|(_, carried, _)| carried.iter().cloned()).collect();
        carried.sort();
        carried.dedup();
        let seen = match carried.is_empty() {
            true => Default::default(),
            false => projects_seen(way, thread, carried).await.unwrap_or_else(|err| {
                failed(err);
                Default::default()
            }),
        };
        let mut made: Vec<String> = checked.iter().filter_map(|(_, _, made)| made.clone()).collect();
        made.sort();
        made.dedup();
        let made_seen = match made.is_empty() {
            true => Default::default(),
            false => threads_seen_read(way, thread, made).await.unwrap_or_else(|err| {
                failed(err);
                Default::default()
            }),
        };
        let seen = checked
            .into_iter()
            .filter(|(_, carried, made)| carried.iter().all(|project| seen.contains(project)) && made.as_ref().is_none_or(|made| made_seen.contains(made)))
            .map(|(id, _, _)| id)
            .collect();
        KeptSeen { seen, unread }
    })
}

/// Which of the kept files `ids` a View of `project` (none: Home's) may
/// read, by the rule a thread of work there is held to ([`kept_seen`]):
/// the owner's files alone, in a project only those carried into it;
/// outside projects, only those carried into projects its work sees, or
/// carried nowhere and made in a thread whose work it sees that is not the
/// assistant's. Never across a sealed compartment's wall. Fails closed.
pub(crate) fn kept_seen_by_view<'a>(way: &'a WayIn, project: Option<pill_proto::ProjectId>, ids: Vec<pill_proto::AttachmentId>) -> OnHeap<'a, std::collections::HashSet<pill_proto::AttachmentId>> {
    Box::pin(async move {
        if ids.is_empty() {
            return std::collections::HashSet::new();
        }
        let uploads = stores_of(way).uploads;
        let of = project.clone();
        let checked = tokio::task::spawn_blocking(move || {
            let sender = crate::attachments::Sender::Work(of.clone());
            ids.into_iter()
                .filter(|id| crate::attachments::recall(&uploads, id).is_some() && thread_may_read_kept(&uploads, id, &sender, of.as_ref()))
                .map(|id| {
                    let (carried, made) = walls_to_check(&uploads, &id, &sender, of.as_ref());
                    (id, carried, made)
                })
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        way.record
            .read(move |store| {
                let mine = crate::reach::of_work(store, project.as_ref())?;
                let held = store.assistant_held_from_work()?;
                let mut seen = std::collections::HashSet::new();
                'files: for (id, carried, made) in checked {
                    for name in carried {
                        let Ok(into) = pill_proto::ProjectId::parse(&name) else { continue 'files };
                        if !pill_proto::sees_thread(&mine, &crate::reach::of_work(store, Some(&into))?) {
                            continue 'files;
                        }
                    }
                    if let Some(name) = made {
                        let Ok(maker) = pill_proto::ThreadId::parse(&name) else { continue };
                        let Some(maker) = store.find_any_thread(maker.as_str())?.filter(|maker| !held.contains(&maker.id)) else { continue };
                        if !pill_proto::sees_thread(&mine, &crate::reach::reaching_any(store, &maker)?) {
                            continue;
                        }
                    }
                    seen.insert(id);
                }
                Ok(seen)
            })
            .await
            .unwrap_or_default()
    })
}

/// The first of `ids` (in the order named) the thread may not use
/// ([`kept_seen`]), if any.
pub(crate) fn kept_unseen<'a>(way: &'a WayIn, thread: &'a pill_proto::ThreadId, sender: crate::attachments::Sender, ids: Vec<pill_proto::AttachmentId>, project: Option<pill_proto::ProjectId>) -> OnHeap<'a, Option<pill_proto::AttachmentId>> {
    Box::pin(async move {
        let seen = kept_seen(way, thread, sender, ids.clone(), project).await;
        ids.into_iter().find(|id| !seen.contains(id))
    })
}

/// What a kept file is handed to, for [`kept_project`].
pub(crate) enum KeptTarget {
    /// Nothing of a project's: a channel's send, a read by path.
    None,
    /// A project: one a deliverable is registered in.
    Project(pill_proto::ProjectId),
    /// A thread: one a message is sent to.
    Thread(pill_proto::ThreadId),
    /// An ask: its thread's, which an answer goes to.
    Ask(pill_proto::AskId),
    /// A deliverable: its own project's, which a note on it is told to.
    Deliverable(pill_proto::DeliverableId),
    /// A note on a deliverable: that deliverable's project's, which a
    /// reply to it (or a draft's change) goes to.
    DeliverableNote(pill_proto::DeliverableNoteId),
}

/// The project a thread's use of a kept file is held to ([`kept_seen`]):
/// for a thread of work, its own project, whatever it hands the file to
/// (none for one that straddles a sealed wall, which sees no project's
/// work, so every project a file was carried into is held to its sight);
/// for the owner's assistant, the project of the thread `target` names,
/// but only when it sees that project's work: one across a sealed wall is
/// none, so what a file was carried into is never told by whether a send
/// there would be taken (every project it was carried into is then held
/// to its sight). None for a contact's conversation, which uses its own
/// contact's files alone.
pub(crate) fn kept_project<'a>(way: &'a WayIn, thread: &'a pill_proto::ThreadId, sender: &'a crate::attachments::Sender, target: KeptTarget) -> OnHeap<'a, Option<pill_proto::ProjectId>> {
    use crate::attachments::Sender;
    Box::pin(async move {
        let (me, owner) = match sender {
            Sender::Work(_) => (thread.clone(), false),
            Sender::Owner => (thread.clone(), true),
            Sender::Contact(_) => return None,
        };
        way.record
            .read(move |store| {
                let Some(row) = store.find::<Thread>(me.as_str())? else { return Ok(None) };
                if !owner {
                    // One that straddles a sealed wall sees no project's
                    // work, its own included: it relays nothing carried
                    // into its project to the far side of the wall.
                    if store.straddles(&row)? {
                        return Ok(None);
                    }
                    return Ok(row.project);
                }
                let project = match target {
                    KeptTarget::None => None,
                    KeptTarget::Project(project) => Some(project),
                    KeptTarget::Thread(to) => store.find::<Thread>(to.as_str())?.and_then(|to| to.project),
                    KeptTarget::Ask(ask) => match store.find::<pill_proto::Ask>(ask.as_str())?.and_then(|ask| ask.thread) {
                        Some(to) => store.find::<Thread>(to.as_str())?.and_then(|to| to.project),
                        None => None,
                    },
                    // The deliverable's own project, never the thread it was
                    // made in: that is where its notes are read.
                    KeptTarget::Deliverable(deliverable) => store.find::<Deliverable>(deliverable.as_str())?.and_then(|d| d.project),
                    KeptTarget::DeliverableNote(note) => match store.find::<DeliverableNote>(note.as_str())? {
                        Some(note) => store.find::<Deliverable>(note.deliverable.as_str())?.and_then(|d| d.project),
                        None => None,
                    },
                };
                let Some(project) = project else { return Ok(None) };
                let mine = crate::reach::reaching(store, &row)?;
                Ok(pill_proto::sees_thread(&mine, &crate::reach::of_work(store, Some(&project))?).then_some(project))
            })
            .await
            .unwrap_or(None)
    })
}

/// A kept file read as `actor` for `deliverable`: a thread's only where it
/// may read it ([`thread_may_read_kept`]), and never one carried into a
/// project whose work it does not see, nor one carried nowhere made in a
/// thread whose work it does not see ([`kept_seen`]), when that is not
/// already settled by the deliverable's project ([`walls_to_check`]), so a
/// leaked id never reaches across a sealed compartment's wall; one it may
/// not, or one not kept (whoever's assistant it is, and one let go of
/// while it is read), is refused alike, in the same words, so a guess
/// learns nothing. The member and the
/// hub are told a file is no longer kept.
async fn kept_for(way: &WayIn, actor: &Actor, deliverable: &Deliverable, attachment: &pill_proto::AttachmentId) -> Result<Vec<u8>, ByteSourceError> {
    let kept = kept_where_for(way, actor, deliverable, attachment).await?;
    tokio::fs::read(&kept.path).await.map_err(|err| match actor {
        // Let go of since: the same words.
        Actor::Thread { .. } => kept_refused(attachment),
        _ => ByteSourceError::NotFound(format!("{attachment}: {err}")),
    })
}

/// What a thread is told of a kept file it may not read, or one no longer
/// kept: the same words for both.
fn kept_refused(attachment: &pill_proto::AttachmentId) -> ByteSourceError {
    ByteSourceError::Refused(format!("{attachment} is not a kept file this thread may read"))
}

/// Where a kept file read as `actor` for `deliverable` lies, held to
/// [`kept_for`]'s walls and refused in its words, without reading it: for
/// a save to read it a chunk at a time ([`DeliverableByteSource::kept_file`]).
async fn kept_where_for(way: &WayIn, actor: &Actor, deliverable: &Deliverable, attachment: &pill_proto::AttachmentId) -> Result<KeptFile, ByteSourceError> {
    match actor {
        Actor::Member { .. } | Actor::Hub => kept_where(way, attachment),
        Actor::Thread { thread } => {
            let sender = way.sender_of(actor).await;
            if kept_unseen(way, thread, sender, vec![attachment.clone()], deliverable.project.clone()).await.is_some() {
                return Err(kept_refused(attachment));
            }
            // Let go of since: the same words.
            kept_where(way, attachment).map_err(|err| match err {
                ByteSourceError::NotFound(_) => kept_refused(attachment),
                other => other,
            })
        }
        _ => Err(ByteSourceError::Refused("only the member, the hub or a thread reads a deliverable's file".into())),
    }
}

/// Why a deliverable is never committed, patched or proposed by hand: an
/// AppDrop link's builds are its revisions, each added by publishing the
/// next build (`integration_appdrop_publish`); a pull request's snapshot
/// (GitHub, GitLab or Forgejo, as `application/vnd.pill.pull-request+json`)
/// is what its forge says, each added by fetching it again
/// (`integration_pr_snapshot`); and a web deploy's are its deploys
/// (`integration_exec`, NI-W1). None for any other.
fn published_only(source: &DeliverableSource, media_type: &str) -> Option<ToolError> {
    match source {
        DeliverableSource::Provider { provider, .. } if provider == crate::integrations::appdrop::INTEGRATION => Some(ToolError::new(
            "provider_document",
            format!("an AppDrop build changes by publishing the next build to its link: `{}` adds it here as the next revision", crate::integrations::appdrop::PUBLISH_TOOL),
        )),
        DeliverableSource::Provider { provider, .. } if crate::integrations::git_forge::is_pr_snapshot(provider, media_type) => Some(ToolError::new(
            "provider_document",
            format!("a pull request's card is what its forge says: `{}` fetches it again and adds it here as the next revision", crate::integrations::git_forge::SNAPSHOT_TOOL),
        )),
        // A web deploy's revisions are its deploys, promotions and rollbacks (NI-W1).
        DeliverableSource::Provider { provider, .. } if crate::integrations::web_deploy::is_provider(provider) => Some(ToolError::new(
            "provider_document",
            format!("a {} deploy changes by deploying again: `integration_exec` adds each deploy, promotion and rollback here as the next revision", crate::integrations::web_deploy::provider_name(provider).unwrap_or("web")),
        )),
        _ => None,
    }
}

/// A thread's call of the record's own deliverable tools refused as
/// [`published_only`] refuses the hub's: `deliverable_commit_revision` on a
/// published provider card (an AppDrop build, a pull request's card),
/// `deliverable_resolve_proposal` accepting a revision of one, or
/// `deliverable_register` taking a pull request's place
/// ([`card_place_taken`]). So is a commit of an inline patch that holds an
/// operation no thread is offered ([`unoffered_patch`]). Its refusal as the
/// tool says it, none for any other call. The hub's own keeps of a card (`git_forge::keep_snapshot`,
/// `appdrop`) send to the record directly, never through a thread's tool
/// call, and a member's commits never come this way.
pub(crate) async fn raw_revision_refused(record: &Record, tool: &str, args: &Value) -> Option<String> {
    let text = |key: &str| args.get(key).and_then(Value::as_str).map(str::trim);
    // An id that is none is the record's to refuse.
    let refused = match tool {
        "deliverable_register" => card_place_taken(args),
        "deliverable_commit_revision" => {
            let id: DeliverableId = text("deliverable")?.parse().ok()?;
            revision_refused(record.read_fast(move |store| store.find::<Deliverable>(id.as_str())).await).or_else(|| unoffered_patch(args))
        }
        "deliverable_resolve_proposal" if text("decision") == Some("accept") => {
            let id: DeliverableRevisionId = text("revision")?.parse().ok()?;
            let read = record.read_fast(move |store| match store.find::<DeliverableRevision>(id.as_str())? {
                Some(revision) => store.find::<Deliverable>(revision.deliverable.as_str()),
                None => Ok(None),
            });
            revision_refused(read.await)
        }
        _ => None,
    };
    refused.map(|refused| refused.to_json().to_string())
}

/// Whether a revision written by hand is refused, from the deliverable as
/// it was read: a published card's is, one there is none of is the
/// record's to refuse, and one that could not be read is refused too, never
/// let through unchecked.
fn revision_refused<E: std::fmt::Display>(read: Result<Option<Deliverable>, E>) -> Option<ToolError> {
    match read {
        Ok(row) => row.and_then(|row| published_only(&row.source, &row.media_type)),
        Err(why) => {
            eprintln!("pill-hub: a thread's revision was refused, its deliverable not read: {why}");
            Some(ToolError::new("unavailable", "the deliverable could not be read, so nothing was written: retry in a moment"))
        }
    }
}

/// Why an inline patch a thread commits by hand is refused: it holds an
/// operation [`PATCH_OPS`] does not list, as `deliverable_patch` refuses it
/// ([`offered`]). One that does not read is the record's to refuse, or said
/// by whoever reads its revision.
fn unoffered_patch(args: &Value) -> Option<ToolError> {
    let asked: pill_proto::DeliverableCommitRevision = crate::tool_args::from_args(args.clone()).ok()?;
    let RevisionContentRef::InlinePatch { patch_json } = &asked.content_ref else { return None };
    let spec: Value = serde_json::from_str(patch_json).ok()?;
    let mut patches = spec.get("patches")?.as_array()?.iter().enumerate();
    patches.find_map(|(index, patch)| offered(index, patch.get("op")?.as_str()?).err()).map(|why| ToolError::new("invalid_arguments", format!("the inline patch: {why}")))
}

/// Whether a thread's `deliverable_register` takes a pull request's place:
/// a forge's document that names one (`<host>/<repo>#<number>`), whatever
/// media type it says, or that says it is a pull request's card. A source
/// is registered once in its project, so one kept by hand would leave the
/// forge's own card nowhere to go: `integration_pr_snapshot` alone keeps
/// one. The source is read as the record keys it (its provider in any case,
/// both ends trimmed). One named by its `deliverable` is only looked up or
/// linked: its source is not read.
fn card_place_taken(args: &Value) -> Option<ToolError> {
    use crate::integrations::git_forge;
    if args.get("deliverable").is_some_and(|named| !named.is_null()) {
        return None;
    }
    // A source that is none is the record's to refuse.
    let source: DeliverableSource = serde_json::from_value(args.get("source")?.clone()).ok()?;
    let DeliverableSource::Provider { provider, external_id, url } = source else { return None };
    let provider = provider.trim().to_lowercase();
    let says_card = args.get("media_type").and_then(Value::as_str).is_some_and(|media_type| git_forge::is_pr_snapshot(&provider, media_type));
    let names_one = git_forge::pr_of_source(&DeliverableSource::Provider { provider, external_id: external_id.trim().to_owned(), url }).is_some();
    (says_card || names_one).then(|| {
        ToolError::new(
            "provider_document",
            format!("a pull request's card is kept from its forge alone: `{}` registers it, or answers with the one there is", git_forge::SNAPSHOT_TOOL),
        )
    })
}

/// [`keep_new_owned`] of a copy of `bytes`, for a caller that still needs
/// its own.
pub(crate) async fn keep_new(way: &WayIn, bytes: &[u8], name: &str, media_type: &str, project: Option<&pill_proto::ProjectId>) -> Result<pill_proto::AttachmentId, ByteSourceError> {
    keep_new_owned(way, bytes.to_vec(), name, media_type, project).await
}

/// New bytes kept by their content, in pieces, and let go of once kept
/// (a commit's may be [`COMMIT_BYTES_MOST`], never held twice): the new attachment's id, its own even when the same
/// bytes are kept under another (so letting it go lets go of it alone).
/// Kept as the owner's, carried into the deliverable's `project`, so the
/// project's threads read it again ([`thread_may_read_kept`]).
async fn keep_new_owned(way: &WayIn, bytes: Vec<u8>, name: &str, media_type: &str, project: Option<&pill_proto::ProjectId>) -> Result<pill_proto::AttachmentId, ByteSourceError> {
    let stores = stores_of(way);
    let (name, media_type, project) = (name.to_owned(), media_type.to_owned(), project.cloned());
    let upload = format!("deliverable-{}", crate::keys::random_hex(8).map_err(ByteSourceError::Unavailable)?);
    let now = crate::now_ms();
    tokio::task::spawn_blocking(move || -> Result<pill_proto::AttachmentId, String> {
        let pieces: Vec<&[u8]> = if bytes.is_empty() { vec![&[][..]] } else { bytes.chunks(KEEP_PIECE).collect() };
        let mut offset = 0u64;
        for (n, piece) in pieces.iter().enumerate() {
            let done = n + 1 == pieces.len();
            match crate::attachments::keep_piece(&stores, &upload, offset, piece, done, Some(&name), Some(&media_type), now)? {
                crate::attachments::Piece::Held { received } => offset = received,
                crate::attachments::Piece::Kept(meta) => {
                    crate::attachments::own(&stores.uploads, &meta.id, crate::attachments::OWNER);
                    if let Some(project) = &project {
                        crate::attachments::carry(&stores.uploads, &meta.id, project);
                    }
                    return Ok(meta.id);
                }
            }
        }
        Err("the bytes were not kept".into())
    })
    .await
    .map_err(|err| ByteSourceError::Unavailable(err.to_string()))?
    .map_err(ByteSourceError::Unavailable)
}

/// A kept file let go of: what a refused revision kept.
pub(crate) async fn forget_kept(way: &WayIn, attachment: &pill_proto::AttachmentId) {
    let (stores, attachment) = (stores_of(way), attachment.clone());
    let _ = tokio::task::spawn_blocking(move || crate::attachments::forget(&stores.uploads, &attachment)).await;
}

/// A save on a machine that did not happen, as a write-back says it: not
/// the caller's to make, too large (or too large to keep the version it
/// replaces), a change under it, or the machine. A machine that saves no
/// files is found before ([`HubByteSource::write_node`]): proposed, never
/// refused.
fn write_error(err: pill_proto::wire::FileWriteFailure) -> ByteSourceError {
    use pill_proto::wire::FileWriteErrorKind as K;
    match err.kind {
        K::Refused => ByteSourceError::Refused(err.message),
        K::SnapshotTooLarge => ByteSourceError::SnapshotTooLarge(err.message),
        K::TooLarge => ByteSourceError::TooLarge(BYTES_MOST),
        K::StageChanged => ByteSourceError::Conflict { current_sha256: None, message: err.message },
        _ => ByteSourceError::Unavailable(err.message),
    }
}

/// Whether a machine's path is absolute, as a Unix or a Windows machine
/// names one, or under its home folder (`~`, `~/…`, `~\…`, as the
/// machine's own reads and writes resolve it): a path that is not would
/// be read against no folder and saved against the writer's.
fn absolute_on_machine(path: &str) -> bool {
    let path = path.trim();
    let path = path.strip_prefix("file://").unwrap_or(path);
    let b = path.as_bytes();
    path.starts_with('/')
        || path.starts_with("\\\\")
        || path == "~"
        || path.starts_with("~/")
        || path.starts_with("~\\")
        || (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'))
}

/// A short-lived editing session of an agent's write-back on a machine:
/// its staged save is its own, dropped alone when it is not committed.
fn write_session() -> Result<String, ByteSourceError> {
    crate::keys::random_hex(8).map(|hex| format!("deliverable-patch-{hex}")).map_err(ByteSourceError::Unavailable)
}

/// Bounded in-memory cache of observed `Node` deliverable revisions so
/// `deliverable_diff` can compare across revisions even after the live file
/// on disk has moved on to a newer committed revision.
const SNAPSHOT_CACHE_ENTRIES_MOST: usize = 64;
const SNAPSHOT_CACHE_ENTRY_BYTES_MOST: usize = 2 * 1024 * 1024;
const SNAPSHOT_CACHE_BYTES_MOST: usize = 16 * 1024 * 1024;

#[derive(Default)]
struct NodeSnapshotCache {
    entries: VecDeque<((DeliverableId, String), Vec<u8>)>,
    total_bytes: usize,
}

impl NodeSnapshotCache {
    fn remember(&mut self, deliverable: &DeliverableId, bytes: &[u8]) {
        if bytes.len() > SNAPSHOT_CACHE_ENTRY_BYTES_MOST {
            return;
        }
        let sha256 = pill_proto::sha256_hex(bytes);
        if let Some(pos) = self.entries.iter().position(|((id, sha), _)| id == deliverable && sha == &sha256) {
            if let Some(entry) = self.entries.remove(pos) {
                self.entries.push_back(entry);
            }
            return;
        }
        while self.entries.len() >= SNAPSHOT_CACHE_ENTRIES_MOST || self.total_bytes + bytes.len() > SNAPSHOT_CACHE_BYTES_MOST {
            let Some((_, old)) = self.entries.pop_front() else { break };
            self.total_bytes = self.total_bytes.saturating_sub(old.len());
        }
        self.total_bytes += bytes.len();
        self.entries.push_back(((deliverable.clone(), sha256), bytes.to_vec()));
    }

    fn contains(&self, deliverable: &DeliverableId, sha256: &str) -> bool {
        self.entries.iter().any(|((id, sha), _)| id == deliverable && sha.eq_ignore_ascii_case(sha256))
    }

    fn get(&self, deliverable: &DeliverableId, sha256: &str) -> Option<Vec<u8>> {
        self.entries.iter().find(|((id, sha), _)| id == deliverable && sha.eq_ignore_ascii_case(sha256)).map(|(_, bytes)| bytes.clone())
    }
}

/// The hub's byte source: a node's file read piece by piece through the
/// hub's file reads, a kept artifact from the hub's uploads. A provider's
/// document is not read here, nor written.
///
/// Written back as the calling thread, where no person holds the
/// deliverable: a kept artifact's new bytes kept as a new file (the
/// revision's attachment), a node's file through a short-lived editing
/// lease of the thread's own ([`crate::file_write`]): staged, then
/// committed only while the file is still the bytes the patch was made
/// against. What the thread may write is the file write's to say (the
/// folders it was given, never a key or a hook, never from a thread that
/// only reads or runs isolated): a refusal is [`ByteSourceError::Refused`].
/// A person who began editing it (a lease the lookup set reports) by the
/// time the thread's lease is taken holds it: [`ByteSourceError::HumanLease`], and
/// nothing is staged.
pub struct HubByteSource {
    way: Weak<WayIn>,
    /// Who edits a deliverable now: no one unless set.
    leases: Option<Arc<dyn ActiveEditLeaseLookup>>,
    /// Recently observed `Node` deliverable revisions for cross-revision diffs.
    snapshots: Mutex<NodeSnapshotCache>,
}

impl HubByteSource {
    pub fn new(way: Weak<WayIn>) -> HubByteSource {
        HubByteSource { way, leases: None, snapshots: Mutex::new(NodeSnapshotCache::default()) }
    }

    /// Asks `leases` who edits a deliverable now.
    pub fn with_leases(mut self, leases: Arc<dyn ActiveEditLeaseLookup>) -> HubByteSource {
        self.leases = Some(leases);
        self
    }

    fn cache_snapshot(&self, deliverable: &DeliverableId, bytes: &[u8]) {
        self.snapshots.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remember(deliverable, bytes);
    }

    fn has_cached_snapshot(&self, deliverable: &DeliverableId, sha256: &str) -> bool {
        self.snapshots.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(deliverable, sha256)
    }

    /// A person editing `deliverable` now, as the lookup set has it.
    async fn human_lease(&self, deliverable: &DeliverableId) -> Option<ActiveHumanLease> {
        match &self.leases {
            Some(leases) => leases.active_human_lease(deliverable).await,
            None => None,
        }
    }

    fn way(&self) -> Result<Arc<WayIn>, ByteSourceError> {
        self.way.upgrade().ok_or_else(|| ByteSourceError::Unavailable("the hub is stopping".into()))
    }

    /// `bytes` over a machine's file as `actor`: a lease of its own, the
    /// file compared with `expected_sha256`, staged, committed against the
    /// version the lease read. A save not committed is dropped there. A
    /// machine that saves no files is [`ByteSourceError::WriteBackendUnavailable`]
    /// (proposed); a path not absolute is refused; a person editing it by
    /// the time the lease is taken is [`ByteSourceError::HumanLease`]. Not
    /// staged by `until` is [`ByteSourceError::Late`]: the machine is never
    /// told to commit it. Once told, its answer is waited for.
    #[allow(clippy::too_many_arguments)]
    async fn write_node(&self, actor: &Actor, deliverable: &DeliverableId, node: &pill_proto::NodeId, place: Option<&pill_proto::PlaceId>, path: &str, bytes: &[u8], expected_sha256: &str, until: tokio::time::Instant) -> Result<WrittenBack, ByteSourceError> {
        if bytes.len() as u64 > BYTES_MOST {
            return Err(ByteSourceError::TooLarge(BYTES_MOST));
        }
        if !absolute_on_machine(path) {
            return Err(ByteSourceError::Refused(format!("{path} is not an absolute path on its machine, so it is never saved from here")));
        }
        let way = self.way()?;
        let files = way.files.get().cloned().ok_or(ByteSourceError::WriteBackendUnavailable)?;
        let writes = files.writes();
        if !writes.state.saves_files(node) {
            return Err(ByteSourceError::WriteBackendUnavailable);
        }
        let session = write_session()?;
        let args = pill_proto::node_files::FileStatArgs { node: Some(node.to_string()), place: place.cloned(), thread: None, path: path.to_owned() };
        // What it staged is dropped without the caller waiting for it: a
        // machine this slow, or gone, may take as long to say so. (A stage
        // that failed has asked once itself, waited for by `until` at most.)
        let drop_staged = || {
            let (files, node, actor, session) = (files.clone(), node.clone(), actor.clone(), session.clone());
            tokio::spawn(async move { files.writes().drop_late_stages(&node, &actor, &session).await });
        };
        let staging = async {
            let lease = writes.acquire_session_lease(&way.record, Some(way.as_ref()), actor, Some(&session), args).await.map_err(write_error)?;
            // A person who opened it to edit since it was last looked at holds
            // it: nothing staged, so the machine's file never moves past their
            // session's lease (their next save is never stale), and it is
            // proposed instead.
            if let Some(held) = self.human_lease(deliverable).await {
                return Err(ByteSourceError::HumanLease(held));
            }
            let seen = lease.version().clone();
            if !seen.exists || !seen.sha256.eq_ignore_ascii_case(expected_sha256) {
                let current = seen.exists.then(|| seen.sha256.to_ascii_lowercase());
                return Err(ByteSourceError::Conflict { current_sha256: current, message: "the file changed since it was read".into() });
            }
            // Best-effort snapshot of the replaced bytes before overwriting, so
            // `deliverable_diff` against `expected_sha256` still works after commit.
            if seen.size <= SNAPSHOT_CACHE_ENTRY_BYTES_MOST as u64 && !self.has_cached_snapshot(deliverable, expected_sha256) {
                if let Ok(before) = node_file_on(&way, actor, node, path).await {
                    if pill_proto::sha256_hex(&before).eq_ignore_ascii_case(expected_sha256) {
                        self.cache_snapshot(deliverable, &before);
                    }
                }
            }
            let staged = writes.stage_bytes(&lease, bytes).await.map_err(|err| {
                drop_staged();
                write_error(err)
            })?;
            Ok::<_, ByteSourceError>((lease, seen, staged))
        };
        let (lease, seen, staged) = match tokio::time::timeout_at(until, staging).await {
            Ok(staged) => staged?,
            Err(_) => {
                drop_staged();
                return Err(ByteSourceError::Late);
            }
        };
        let committed = writes.commit(&way.record, Some(way.as_ref()), &lease, &staged.token, Some(seen), Some("Saved by an agent's deliverable revision".into()), false).await;
        let refused = match committed {
            Ok(pill_proto::node_files::FileCommitOutcome::Committed { new_version, snapshot_id, .. }) => {
                self.cache_snapshot(deliverable, bytes);
                let sha256 = pill_proto::sha256_hex(bytes);
                return Ok(WrittenBack {
                    external_version: Some(sha256.clone()),
                    sha256,
                    byte_size: bytes.len() as u64,
                    // The deliverable's own file, as its source names it
                    // (never the replaced version's snapshot id: that would
                    // name the replaced bytes as this revision's).
                    content_ref: RevisionContentRef::NodeSnapshot { node: node.clone(), path: path.to_owned(), snapshot_id: None },
                    replaced_snapshot: snapshot_id,
                    written_version: Some(new_version),
                });
            }
            Ok(pill_proto::node_files::FileCommitOutcome::Conflict { current }) => ByteSourceError::Conflict { current_sha256: current.exists.then(|| current.sha256.to_ascii_lowercase()), message: "the file changed since it was read".into() },
            Ok(pill_proto::node_files::FileCommitOutcome::StaleLease { .. }) => ByteSourceError::Conflict { current_sha256: None, message: "a newer editor saved the file since it was read".into() },
            Err(err) => write_error(err),
        };
        // Not committed: the staged save dropped now, never left behind.
        writes.release_session_stages(actor, Some(&session)).await;
        Err(refused)
    }

    /// A machine's file put back to the version a refused write replaced,
    /// while it is still what that write left.
    async fn restore_node(&self, actor: &Actor, node: &pill_proto::NodeId, place: Option<&pill_proto::PlaceId>, path: &str, written: &WrittenBack) -> Result<String, ByteSourceError> {
        let Some(snapshot) = &written.replaced_snapshot else {
            eprintln!("pill-hub: an agent's refused write to {path} could not be put back: there was no file before it, so no earlier version was kept to restore");
            return Err(ByteSourceError::Unavailable("no earlier version of the file was kept to put back".into()));
        };
        let way = self.way()?;
        let files = way.files.get().cloned().ok_or(ByteSourceError::WriteBackendUnavailable)?;
        let writes = files.writes();
        let session = write_session()?;
        let args = pill_proto::node_files::FileStatArgs { node: Some(node.to_string()), place: place.cloned(), thread: None, path: path.to_owned() };
        let lease = writes.acquire_session_lease(&way.record, Some(way.as_ref()), actor, Some(&session), args).await.map_err(write_error)?;
        match writes.restore(&way.record, Some(way.as_ref()), &lease, snapshot, written.written_version.clone(), Some("Put back: its revision was refused".into())).await.map_err(write_error)? {
            pill_proto::node_files::FileCommitOutcome::Committed { new_version, .. } => Ok(new_version.sha256.to_ascii_lowercase()),
            pill_proto::node_files::FileCommitOutcome::Conflict { current } => Err(ByteSourceError::Conflict { current_sha256: current.exists.then(|| current.sha256.to_ascii_lowercase()), message: "the file changed again since it was written".into() }),
            pill_proto::node_files::FileCommitOutcome::StaleLease { .. } => Err(ByteSourceError::Conflict { current_sha256: None, message: "a newer editor saved the file since it was written".into() }),
        }
    }
}

/// The deliverable's own file on its machine, when `node` and `path` name
/// it (a revision is anyone's to commit, and is never followed to another
/// machine or file): its path as registered.
fn own_file<'d>(deliverable: &'d Deliverable, node: &pill_proto::NodeId, path: &str) -> Result<&'d str, ByteSourceError> {
    match &deliverable.source {
        DeliverableSource::Node { node: at, path: own, .. } if at == node && own.trim() == path.trim() => Ok(own.as_str()),
        _ => Err(ByteSourceError::Refused("that revision names a file other than the deliverable's own".into())),
    }
}

impl DeliverableByteSource for HubByteSource {
    fn read_source<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
        Box::pin(async move {
            let way = self.way()?;
            match &deliverable.source {
                DeliverableSource::Node { node, path, .. } => {
                    let bytes = node_file_on(&way, actor, node, path).await?;
                    self.cache_snapshot(&deliverable.id, &bytes);
                    Ok(bytes)
                }
                DeliverableSource::Artifact { attachment } => kept_for(&way, actor, deliverable, attachment).await,
                DeliverableSource::Provider { provider, .. } => Err(ByteSourceError::Unavailable(format!("a {provider} document is read through its provider, not here"))),
            }
        })
    }

    fn read_content<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, content: &'a RevisionContentRef) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
        Box::pin(async move {
            let way = self.way()?;
            match content {
                RevisionContentRef::Attachment { attachment } => kept_for(&way, actor, deliverable, attachment).await,
                // The live file is always read first (enforcing read-permission
                // and sealed-compartment checks); if it has since moved on to a
                // newer revision, `replay_from` may fall back to `read_snapshot`.
                RevisionContentRef::NodeSnapshot { node, path, .. } => {
                    let own = own_file(deliverable, node, path)?;
                    let bytes = node_file_on(&way, actor, node, own).await?;
                    self.cache_snapshot(&deliverable.id, &bytes);
                    Ok(bytes)
                }
                RevisionContentRef::InlinePatch { .. } => Err(ByteSourceError::Unavailable("an inline patch is applied to its parent".into())),
            }
        })
    }

    fn kept_file<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, attachment: &'a pill_proto::AttachmentId) -> BoxFut<'a, Result<Option<KeptFile>, ByteSourceError>> {
        Box::pin(async move {
            let way = self.way()?;
            kept_where_for(&way, actor, deliverable, attachment).await.map(Some)
        })
    }

    fn read_snapshot(&self, deliverable: &Deliverable, sha256: &str) -> Option<Vec<u8>> {
        self.snapshots.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&deliverable.id, sha256)
    }

    fn remember_snapshot(&self, deliverable: &Deliverable, bytes: &[u8]) {
        if matches!(deliverable.source, DeliverableSource::Node { .. }) {
            self.cache_snapshot(&deliverable.id, bytes);
        }
    }

    fn observe_snapshot<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable) -> BoxFut<'a, ()> {
        Box::pin(async move {
            let DeliverableSource::Node { node, path, .. } = &deliverable.source else { return };
            let Ok(way) = self.way() else { return };
            if let Ok(bytes) = node_file_most(&way, actor, node, path, SNAPSHOT_CACHE_ENTRY_BYTES_MOST as u64).await {
                self.cache_snapshot(&deliverable.id, &bytes);
            }
        })
    }

    /// A machine's file is put back from the version the machine kept
    /// ([`HubByteSource::restore_node`]), a kept file let go of: neither
    /// from the bytes beneath the base.
    fn needs_undo_bytes(&self) -> bool {
        false
    }

    /// Through [`crate::attachments::forget_unsent`]: a file sent, carried,
    /// made a wiki's picture or not the owner's is kept, and bytes another
    /// id keeps (the same content) stay ([`forget_unreferenced`]).
    fn forget_unsent_attachment<'a>(&'a self, attachment: &'a pill_proto::AttachmentId) -> BoxFut<'a, ()> {
        Box::pin(async move {
            let Ok(way) = self.way() else { return };
            forget_unreferenced(&way.record, stores_of(&way).uploads, attachment).await;
        })
    }

    fn can_write(&self, deliverable: &Deliverable) -> bool {
        let Some(way) = self.way.upgrade() else { return false };
        match &deliverable.source {
            DeliverableSource::Artifact { .. } => true,
            // A machine that saves no files (an older pill.dev): proposed.
            DeliverableSource::Node { node, .. } => way.files.get().is_some_and(|files| files.writes().state.saves_files(node)),
            DeliverableSource::Provider { .. } => false,
        }
    }

    fn write_back<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, bytes: &'a [u8], expected_sha256: &'a str, _: Option<&'a str>, until: tokio::time::Instant) -> BoxFut<'a, Result<WrittenBack, ByteSourceError>> {
        Box::pin(async move {
            match &deliverable.source {
                DeliverableSource::Node { node, place, path } => self.write_node(actor, &deliverable.id, node, place.as_ref(), path, bytes, expected_sha256, until).await,
                // A kept file is never changed: the new bytes are kept as
                // a file of their own, the revision's. What the base held
                // is the record's to compare (the commit names its head).
                DeliverableSource::Artifact { .. } => {
                    if bytes.len() as u64 > BYTES_MOST {
                        return Err(ByteSourceError::TooLarge(BYTES_MOST));
                    }
                    let way = self.way()?;
                    let attachment = keep_new(&way, bytes, &deliverable.name, &deliverable.media_type, deliverable.project.as_ref()).await?;
                    let sha256 = pill_proto::sha256_hex(bytes);
                    Ok(WrittenBack { external_version: Some(sha256.clone()), sha256, byte_size: bytes.len() as u64, content_ref: RevisionContentRef::Attachment { attachment }, replaced_snapshot: None, written_version: None })
                }
                DeliverableSource::Provider { .. } => Err(ByteSourceError::WriteBackendUnavailable),
            }
        })
    }

    fn undo_write<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, written: &'a WrittenBack, before: &'a [u8]) -> BoxFut<'a, Result<String, ByteSourceError>> {
        Box::pin(async move {
            match (&deliverable.source, &written.content_ref) {
                // The new file let go of: the source never changed.
                (DeliverableSource::Artifact { .. }, RevisionContentRef::Attachment { attachment }) => {
                    let way = self.way()?;
                    forget_kept(&way, attachment).await;
                    Ok(pill_proto::sha256_hex(before))
                }
                (DeliverableSource::Node { node, place, path }, _) => self.restore_node(actor, node, place.as_ref(), path, written).await,
                _ => Err(ByteSourceError::WriteBackendUnavailable),
            }
        })
    }
}

/// The hub's bytes as a stream's reader reads them: kept artifacts, and of
/// files on machines the deliverable's own file alone (a revision is
/// anyone's to commit, and may name another). Writes nothing.
struct StreamBytes<'w> {
    way: &'w WayIn,
}

impl DeliverableByteSource for StreamBytes<'_> {
    fn read_source<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
        Box::pin(async move {
            match &deliverable.source {
                DeliverableSource::Node { node, path, .. } => node_file_on(self.way, actor, node, path).await,
                DeliverableSource::Artifact { attachment } => kept_for(self.way, actor, deliverable, attachment).await,
                DeliverableSource::Provider { .. } => Err(ByteSourceError::Unavailable("a provider's document is read at its provider".into())),
            }
        })
    }

    fn read_content<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, content: &'a RevisionContentRef) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
        Box::pin(async move {
            match content {
                RevisionContentRef::Attachment { attachment } => kept_for(self.way, actor, deliverable, attachment).await,
                RevisionContentRef::NodeSnapshot { node, path, .. } => {
                    let own = own_file(deliverable, node, path)?;
                    node_file_on(self.way, actor, node, own).await
                }
                RevisionContentRef::InlinePatch { .. } => Err(ByteSourceError::Unavailable("an inline patch is applied to its parent".into())),
            }
        })
    }

    fn can_write(&self, _: &Deliverable) -> bool {
        false
    }

    fn write_back<'a>(&'a self, _: &'a Actor, _: &'a Deliverable, _: &'a [u8], _: &'a str, _: Option<&'a str>, _: tokio::time::Instant) -> BoxFut<'a, Result<WrittenBack, ByteSourceError>> {
        Box::pin(async { Err(ByteSourceError::WriteBackendUnavailable) })
    }
}

/// The permits a stream's inline patch replays run under: as many as the
/// tools' own ([`HEAVY_MOST`]), apart from them.
fn stream_heavy() -> &'static Arc<tokio::sync::Semaphore> {
    static HEAVY: std::sync::OnceLock<Arc<tokio::sync::Semaphore>> = std::sync::OnceLock::new();
    HEAVY.get_or_init(|| Arc::new(tokio::sync::Semaphore::new(HEAVY_MOST)))
}

/// A revision's bytes for a stream or an editor: an inline patch
/// (an accepted proposal, or one under review) replayed on the bytes it
/// was made against, as the tools replay it ([`PATCH_CHAIN_MOST`] deep at
/// most, each step's bytes checked against its hash, at most
/// [`BYTES_MOST`]), the deliverable's ACL checked by the caller.
pub(crate) async fn materialized(way: &WayIn, record: &Record, deliverable: &Deliverable, revision: DeliverableRevision) -> Result<Vec<u8>, String> {
    materialized_or_why(way, record, deliverable, revision).await.map_err(|err| err.message)
}

/// The code of a [`ToolError`] for a record that could not be read: nothing
/// is known of what was asked, so it is to be tried again.
pub(crate) const RECORD_UNREAD: &str = "record_unread";

/// [`materialized`], its failure with its code ([`RECORD_UNREAD`]).
pub(crate) async fn materialized_or_why(way: &WayIn, record: &Record, deliverable: &Deliverable, revision: DeliverableRevision) -> Result<Vec<u8>, ToolError> {
    let source = StreamBytes { way };
    // The deliverable's ACL was the caller's to check: read as the hub.
    revision_bytes_from(&source, stream_heavy(), &Actor::Hub, record, deliverable, revision, 0).await
}

// ----------------------------------------------------------- bytes in memory

/// Bytes held in memory, by source and by content reference: deterministic
/// tests of the whole pipeline. A node file is written back as a new
/// snapshot (`mem-1`, `mem-2`, …) when writes are on.
#[derive(Default)]
pub struct MemoryByteSource {
    inner: Mutex<MemoryInner>,
}

#[derive(Default)]
struct MemoryInner {
    sources: HashMap<String, Vec<u8>>,
    contents: HashMap<String, Vec<u8>>,
    writable: bool,
    writes: usize,
    snapshots: u64,
    /// Callers whose reads of a source are refused, as a machine refuses a
    /// thread a path it may not read.
    refused: Vec<Actor>,
    /// How long a source's read takes, by its key: a large file on a slow link.
    slow: HashMap<String, std::time::Duration>,
    /// How many source reads were begun.
    reads: usize,
}

fn content_key(content: &RevisionContentRef) -> Option<String> {
    match content {
        RevisionContentRef::Attachment { attachment } => Some(format!("attachment:{attachment}")),
        RevisionContentRef::NodeSnapshot { node, path, snapshot_id } => Some(format!("node:{node}:{path}:{}", snapshot_id.as_deref().unwrap_or(""))),
        RevisionContentRef::InlinePatch { .. } => None,
    }
}

impl MemoryByteSource {
    pub fn new() -> Arc<MemoryByteSource> {
        Arc::default()
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, MemoryInner> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn set_writable(&self, writable: bool) {
        self.inner().writable = writable;
    }

    pub fn put_source(&self, source: &DeliverableSource, bytes: Vec<u8>) {
        self.inner().sources.insert(source.key(), bytes);
    }

    pub fn source_bytes(&self, source: &DeliverableSource) -> Option<Vec<u8>> {
        self.inner().sources.get(&source.key()).cloned()
    }

    pub fn put_content(&self, content: &RevisionContentRef, bytes: Vec<u8>) {
        if let Some(key) = content_key(content) {
            self.inner().contents.insert(key, bytes);
        }
    }

    /// How many write-backs were made.
    pub fn writes(&self) -> usize {
        self.inner().writes
    }

    /// `actor`'s reads of a source are refused from now on.
    pub fn refuse_reads_by(&self, actor: &Actor) {
        self.inner().refused.push(actor.clone());
    }

    /// Each read of `source` takes `took` before it answers.
    pub fn slow_source(&self, source: &DeliverableSource, took: std::time::Duration) {
        self.inner().slow.insert(source.key(), took);
    }

    /// How many source reads were begun.
    pub fn reads(&self) -> usize {
        self.inner().reads
    }
}

impl DeliverableByteSource for MemoryByteSource {
    fn read_source<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
        let key = deliverable.source.key();
        let (refused, took) = {
            let mut inner = self.inner();
            inner.reads += 1;
            (inner.refused.contains(actor), inner.slow.get(&key).copied())
        };
        Box::pin(async move {
            if refused {
                return Err(ByteSourceError::Refused("not a path it may read".into()));
            }
            if let Some(took) = took {
                tokio::time::sleep(took).await;
            }
            // Read once the time is up: what is there then.
            self.inner().sources.get(&key).cloned().ok_or(ByteSourceError::NotFound(key))
        })
    }

    fn read_content<'a>(&'a self, _: &'a Actor, _: &'a Deliverable, content: &'a RevisionContentRef) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
        let found = content_key(content).and_then(|key| self.inner().contents.get(&key).cloned());
        Box::pin(async move { found.ok_or_else(|| ByteSourceError::NotFound("no such content".into())) })
    }

    fn can_write(&self, deliverable: &Deliverable) -> bool {
        self.inner().writable && matches!(deliverable.source, DeliverableSource::Node { .. })
    }

    fn write_back<'a>(&'a self, _: &'a Actor, deliverable: &'a Deliverable, bytes: &'a [u8], expected_sha256: &'a str, _: Option<&'a str>, _: tokio::time::Instant) -> BoxFut<'a, Result<WrittenBack, ByteSourceError>> {
        let done = (|| {
            let DeliverableSource::Node { node, path, .. } = &deliverable.source else { return Err(ByteSourceError::WriteBackendUnavailable) };
            let mut inner = self.inner();
            if !inner.writable {
                return Err(ByteSourceError::WriteBackendUnavailable);
            }
            let key = deliverable.source.key();
            let current = inner.sources.get(&key).map(|bytes| pill_proto::sha256_hex(bytes));
            if current.as_deref() != Some(expected_sha256) {
                return Err(ByteSourceError::Conflict { current_sha256: current, message: "the file changed since it was read".into() });
            }
            inner.snapshots += 1;
            inner.writes += 1;
            let content_ref = RevisionContentRef::NodeSnapshot { node: node.clone(), path: path.clone(), snapshot_id: Some(format!("mem-{}", inner.snapshots)) };
            inner.sources.insert(key, bytes.to_vec());
            if let Some(content) = content_key(&content_ref) {
                inner.contents.insert(content, bytes.to_vec());
            }
            let sha256 = pill_proto::sha256_hex(bytes);
            Ok(WrittenBack { external_version: Some(format!("sha256:{sha256}")), sha256, byte_size: bytes.len() as u64, content_ref, replaced_snapshot: None, written_version: None })
        })();
        Box::pin(async move { done })
    }
}

// ------------------------------------------------------------------ errors

/// A tool's refusal, said as JSON: `code`, `message`, and what else helps
/// (`head_revision` for a stale base, `patch_index` for a patch).
#[derive(Clone, Debug, PartialEq)]
pub struct ToolError {
    pub code: &'static str,
    pub message: String,
    pub extra: Map<String, Value>,
}

impl ToolError {
    pub fn new(code: &'static str, message: impl Into<String>) -> ToolError {
        ToolError { code, message: message.into(), extra: Map::new() }
    }

    pub fn with(mut self, key: &str, value: impl serde::Serialize) -> ToolError {
        self.extra.insert(key.to_owned(), serde_json::to_value(value).unwrap_or(Value::Null));
        self
    }

    /// Whether it is about the call's arguments (the schema is shown).
    pub fn arguments_wrong(&self) -> bool {
        self.code == "invalid_arguments"
    }

    pub fn to_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("code".into(), json!(self.code));
        out.insert("message".into(), json!(self.message));
        out.extend(self.extra.clone());
        Value::Object(out)
    }

    fn stale(head: Option<&DeliverableRevisionId>, base: &DeliverableRevisionId) -> ToolError {
        ToolError::new("stale_revision", format!("the head is {}, not {base}: inspect it again and patch against the head", head.map_or("not set".to_owned(), ToString::to_string)))
            .with("head_revision", head)
            .with("base_revision", base)
    }
}

fn bytes_error(err: ByteSourceError) -> ToolError {
    match err {
        ByteSourceError::NotFound(why) => ToolError::new("bytes_not_found", why),
        ByteSourceError::Unavailable(why) => ToolError::new("bytes_unavailable", why),
        ByteSourceError::TooLarge(most) => ToolError::new("too_large", format!("the deliverable is over {most} bytes")),
        ByteSourceError::Refused(why) => ToolError::new("write_refused", format!("this thread may not write the deliverable's file: {why}. Nothing was written: propose the edit instead (`deliverable_patch` with `propose_only: true`, or `deliverable_propose`)")).with("hint", PROPOSE),
        ByteSourceError::SnapshotTooLarge(why) => ToolError::new(
            "snapshot_too_large",
            format!("the file is too large for its machine to keep the version it would replace, so it was not overwritten ({why}). Nothing was written: propose the edit instead (`deliverable_propose`)"),
        )
        .with("hint", PROPOSE),
        other => ToolError::new("bytes_unavailable", other.to_string()),
    }
}

/// A read that did not happen, as a tool says it: one the caller may not
/// make is `read_refused`, saying why and nothing of the file (no hash,
/// no size, no bytes); any other as [`bytes_error`] says it.
fn read_error(err: ByteSourceError) -> ToolError {
    match err {
        ByteSourceError::Refused(why) => ToolError::new("read_refused", format!("this thread may not read the deliverable's file: {why}")),
        other => bytes_error(other),
    }
}

pub(crate) fn store_error(err: pill_record::StoreError) -> ToolError {
    match err {
        pill_record::StoreError::Refused(rejected) => match *rejected {
            Rejected::NotFound { row } => ToolError::new("not_found", format!("{} {} is not there", row.kind.as_str(), row.id)),
            Rejected::Invalid { reason } => ToolError::new("invalid_arguments", reason),
            other => {
                let said = other.to_string();
                ToolError::new("refused", said).with("rejected", other)
            }
        },
        other => ToolError::new("record_unread", other.to_string()),
    }
}

pub(crate) fn rejected(err: Rejected) -> ToolError {
    let (code, said) = match &err {
        Rejected::NotFound { row } => ("not_found", format!("{} {} is not there", row.kind.as_str(), row.id)),
        Rejected::Invalid { reason } => ("invalid", reason.clone()),
        other => ("refused", other.to_string()),
    };
    ToolError::new(code, said).with("rejected", err)
}

// ----------------------------------------------------------------- the specs

fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

/// An id's field, with no `description` when it is empty.
fn id_field(prefix: &str, description: &str) -> Value {
    let mut field = json!({ "type": "string", "pattern": format!("^{prefix}[0-9A-HJKMNP-TV-Z]{{26}}$") });
    if !description.is_empty() {
        field["description"] = json!(description);
    }
    field
}

/// The patches a thread may send. Two tools carry it, each held to 2 KB as
/// sent, so a field of a few operations is named in `op`'s words alone, and
/// one an operation does not take is answered with those it does
/// ([`normalized_patches`]).
fn patches_field() -> Value {
    json!({
        "type": "array",
        "minItems": 1,
        "maxItems": PATCHES_MOST,
        "description": "All or none. `expect`/`expect_text` must match now. A refusal lists its `op`'s fields.",
        "items": {
            "type": "object",
            "required": ["op"],
            "properties": {
                "op": {
                    "enum": PATCH_OPS,
                    "description": "Word: edits `track_changes`, `author`; accept/reject `revision_ids`, `author` or `all`; comments `text`, `author`, `comment_id`; cells `row`, `col`.",
                },
                "sheet": { "description": "Name or 0-based index." },
                "cell": { "type": "string" },
                "value": {},
                "formula": text("Without `=`."),
                "expect": { "type": "object", "description": "`xlsx_*`: `{value?, formula?}` now." },
                "new_name": { "type": "string" },
                "block_index": { "type": "integer" },
                "para_id": { "type": "string" },
                "start": { "type": "integer" },
                "end": { "type": "integer" },
                "slide_index": { "type": "integer" },
                "shape_index": { "type": "integer" },
                "expect_text": { "type": "string" },
                "new_text": { "type": "string" },
                "track_changes": { "type": "boolean" },
            },
        },
    })
}

/// The operations a thread is offered, each with its fields in
/// [`patch_fields`].
const PATCH_OPS: [&str; 18] = [
    "xlsx_set_cell",
    "xlsx_clear_cell",
    "xlsx_rename_sheet",
    "docx_replace_paragraph",
    "docx_replace_text_range",
    "docx_insert_paragraph_after",
    "docx_delete_paragraph",
    "docx_set_table_cell_text",
    "docx_replace_table_cell_text_range",
    "docx_accept_revisions",
    "docx_reject_revisions",
    "docx_set_track_revisions",
    "docx_add_comment",
    "docx_reply_comment",
    "docx_resolve_comment",
    "docx_delete_comment",
    "pptx_replace_text",
    "pptx_set_speaker_notes",
];

fn deliverable_field() -> Value {
    id_field("del_", "")
}

/// The ten deliverable tools as a thread is offered them, compact: the six
/// ([`TOOLS`]), then the cloud providers' four
/// (`crate::deliverable_providers::ProviderService::specs`).
pub fn specs() -> Vec<ToolSpec> {
    let compact = crate::tools::compact_schema;
    vec![
        ToolSpec {
            name: INSPECT.to_owned(),
            description: "Read a deliverable's live file (sheets, blocks, slides, text preview, `head_revision`); needs file read access. Metadata, head, proposals alone: `deliverables_get`. Shows PNG, JPEG, GIF, WebP. Full file: `deliverable_save`.".to_owned(),
            input: compact(json!({
                "type": "object",
                "properties": {
                    "deliverable": deliverable_field(),
                    "sheet": { "description": "Name or 0-based index; default first." },
                    "range": text("Cells to read, A1 (`B2:D10`)."),
                    "max_items": { "type": "integer", "minimum": 1, "maximum": ITEMS_MOST, "description": "Per list; default 50." },
                    "max_px": { "type": "integer", "minimum": crate::visual_render::THUMB_PX_LEAST, "maximum": crate::visual_render::THUMB_PX_MOST, "description": "A smaller PNG: most px per side." },
                },
                "required": ["deliverable"],
            })),
            label: Some("Inspect a deliverable".to_owned()),
            reads: true,
        },
        ToolSpec {
            name: PATCH.to_owned(),
            description: "Edit an Office deliverable with typed patches, verified first. `writable: false` in `deliverable_inspect`: MUST pass `propose_only: true` (else `write_refused`). Active human edits also propose. Moved head: `stale_revision`.".to_owned(),
            input: compact(json!({
                "type": "object",
                "properties": {
                    "deliverable": deliverable_field(),
                    "base_revision": id_field("rev_", "Head you read."),
                    "patches": patches_field(),
                    "summary": text("One line."),
                    "propose_only": { "type": "boolean" },
                },
                "required": ["deliverable", "base_revision", "patches", "summary"],
            })),
            label: Some("Edit a deliverable".to_owned()),
            reads: false,
        },
        ToolSpec {
            name: PROPOSE.to_owned(),
            description: "Propose typed patches to an Office deliverable, verified, for a person to accept or reject; never writes the file.".to_owned(),
            input: compact(json!({
                "type": "object",
                "properties": {
                    "deliverable": deliverable_field(),
                    "base_revision": id_field("rev_", "Head you read."),
                    "patches": patches_field(),
                    "summary": text("One line."),
                },
                "required": ["deliverable", "base_revision", "patches", "summary"],
            })),
            label: Some("Propose a deliverable edit".to_owned()),
            reads: false,
        },
        ToolSpec {
            name: DIFF.to_owned(),
            description: "Compare two deliverable revisions, `from_revision` and `to_revision` (`rev_...` ids: `deliverables_revisions`): cells, paragraphs, slides (0-based) or lines, and a summary.".to_owned(),
            input: compact(json!({
                "type": "object",
                "properties": {
                    "deliverable": deliverable_field(),
                    "from_revision": id_field("rev_", ""),
                    "to_revision": id_field("rev_", "Default: head."),
                    "max_items": { "type": "integer", "minimum": 1, "maximum": ITEMS_MOST, "description": "Default 50." },
                },
                "required": ["deliverable", "from_revision"],
            })),
            label: Some("Compare deliverable revisions".to_owned()),
            reads: true,
        },
        ToolSpec {
            name: COMMIT.to_owned(),
            description: format!(
                "Commit a deliverable's next revision from its bytes, any type: exactly one of `text`, `bytes_base64` (<={} MiB) or a `file_path` where you run (<={} MiB). Without `deliverable`, registers a new one. To keep a file live on a machine's disk: `deliverable_register`, then `deliverable_commit_revision`. Then a `notice_post` (yours or your Hive's) or ask brings it in `deliverables`.",
                COMMIT_BASE64_BYTES_MOST >> 20,
                COMMIT_BYTES_MOST >> 20
            ),
            input: compact(json!({
                "type": "object",
                "properties": {
                    "deliverable": id_field("del_", "Commit to this one; left out, a new one."),
                    "name": text("A new one's file name, with its extension."),
                    "media_type": text("A new one's type (`text/markdown`, `application/pdf`); an existing one's must match."),
                    "project": id_field("prj_", "A new one's project; default your own."),
                    "outcome": id_field("out_", "A new one's outcome."),
                    "text": text("UTF-8 content."),
                    "bytes_base64": text("Standard base64 content."),
                    "file_path": text("Full path where you run, inside your folders (in a cloud sandbox, read there)."),
                    "state": { "enum": ["committed", "proposed"], "description": "`proposed`: for a person to accept. Default `committed`." },
                    "parents": { "type": "array", "maxItems": pill_proto::REVISION_PARENTS_MOST, "items": { "type": "string", "pattern": "^rev_[0-9A-HJKMNP-TV-Z]{26}$" }, "description": "The head you built on: needed to commit over one." },
                    "summary": text("What this revision is, in a line."),
                    // NI-W7's three, worded short to hold the tool to 2 KB
                    // as sent beside main's `outcome`.
                    "role": { "enum": ["final_deliverable", "working_asset"], "description": "`working_asset`: unlisted until promoted." },
                    "parent_deliverable": text("A working asset's parent (`del_…`)."),
                    "render_job_id": text("Its render (`rnd_…`)."),
                },
                "required": ["summary"],
            })),
            label: Some("Commit a deliverable revision".to_owned()),
            reads: false,
        },
        ToolSpec {
            name: SAVE.to_owned(),
            description: format!(
                "Save a deliverable's file into your folder, never into your context: answers its path, size and SHA-256. Live for a machine's file, else its head; `revision` for an earlier one. At most {} MiB.",
                crate::file_save::SAVE_FILE_MOST >> 20
            ),
            input: compact(json!({
                "type": "object",
                "properties": {
                    "deliverable": deliverable_field(),
                    "to": text("A path in your folder, relative or full. Its folder must be there."),
                    "revision": id_field("rev_", "One of its revisions; default its live file or head."),
                },
                "required": ["deliverable", "to"],
            })),
            label: Some("Save a deliverable to the folder".to_owned()),
            reads: false,
        },
    ]
    .into_iter()
    .chain(crate::deliverable_providers::ProviderService::specs())
    .collect()
}

// --------------------------------------------------------------- arguments

#[derive(Deserialize)]
#[serde(untagged)]
enum SheetArg {
    Index(usize),
    Name(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InspectArgs {
    deliverable: DeliverableId,
    #[serde(default)]
    sheet: Option<SheetArg>,
    #[serde(default)]
    range: Option<String>,
    #[serde(default)]
    max_items: Option<usize>,
    #[serde(default)]
    max_px: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchArgs {
    deliverable: DeliverableId,
    base_revision: DeliverableRevisionId,
    patches: Vec<OfficePatch>,
    summary: String,
    #[serde(default)]
    propose_only: bool,
}

/// `deliverable_propose`: always proposes, so no `propose_only`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposeArgs {
    deliverable: DeliverableId,
    base_revision: DeliverableRevisionId,
    patches: Vec<OfficePatch>,
    summary: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DiffArgs {
    deliverable: DeliverableId,
    from_revision: DeliverableRevisionId,
    #[serde(default)]
    to_revision: Option<DeliverableRevisionId>,
    #[serde(default)]
    max_items: Option<usize>,
}

/// `deliverable_commit`: a new deliverable's first revision (`name`,
/// `media_type`, `project`, `outcome`), or an existing one's next (`deliverable`,
/// `parents`); its bytes from exactly one of `text`, `bytes_base64` and
/// `file_path`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommitArgs {
    #[serde(default)]
    deliverable: Option<DeliverableId>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    media_type: Option<String>,
    #[serde(default)]
    project: Option<pill_proto::ProjectId>,
    #[serde(default)]
    outcome: Option<pill_proto::OutcomeId>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    bytes_base64: Option<String>,
    #[serde(default)]
    file_path: Option<String>,
    #[serde(default)]
    state: Option<RevisionState>,
    #[serde(default)]
    parents: Option<Vec<DeliverableRevisionId>>,
    summary: String,
    /// A new one's role (NI-W7): `working_asset` is kept beside its parent
    /// and left out of the Deliverables rail until promoted.
    #[serde(default)]
    role: Option<pill_proto::DeliverableRole>,
    #[serde(default)]
    parent_deliverable: Option<DeliverableId>,
    #[serde(default)]
    render_job_id: Option<String>,
}

/// A new deliverable's role, parent and render (`deliverable.register`'s).
#[derive(Default)]
struct NewRole {
    role: Option<pill_proto::DeliverableRole>,
    parent_deliverable: Option<DeliverableId>,
    render_job_id: Option<String>,
}

/// A cell value as an agent may write it (a bare number, text or boolean),
/// as `pill_office` reads it (`{type, value}`).
fn cell_value(value: &mut Value) {
    let typed = match value {
        Value::Number(n) => json!({ "type": "number", "value": n }),
        Value::String(s) => json!({ "type": "text", "value": s }),
        Value::Bool(b) => json!({ "type": "bool", "value": b }),
        _ => return,
    };
    *value = typed;
}

/// The fields each patch takes, beside `op`: `pill_office` drops any other
/// silently, so a misspelled precondition (`expected`) would let a write go
/// ahead blind. Refused here instead.
fn patch_fields(op: &str) -> Option<&'static [&'static str]> {
    Some(match op {
        "xlsx_set_cell" => &["sheet", "cell", "value", "formula", "expect"],
        "xlsx_clear_cell" => &["sheet", "cell", "expect"],
        "xlsx_rename_sheet" => &["sheet", "new_name"],
        "docx_replace_paragraph" => &["block_index", "para_id", "expect_text", "new_text", "track_changes", "author", "date"],
        "docx_replace_text_range" => &["block_index", "para_id", "start", "end", "expect_text", "new_text", "expected_hash", "track_changes", "author", "date"],
        "docx_insert_paragraph_after" => &["block_index", "text", "style_id", "bidi", "expected_hash", "track_changes", "author", "date"],
        "docx_delete_paragraph" => &["block_index", "para_id", "expect_text", "expected_hash", "track_changes", "author", "date"],
        "docx_set_table_cell_text" => &["block_index", "row", "col", "expect_text", "new_text", "expected_hash", "track_changes", "author", "date"],
        "docx_replace_table_cell_text_range" => &["block_index", "row", "col", "para_index", "start", "end", "expect_text", "new_text", "expected_hash", "track_changes", "author", "date"],
        "docx_accept_revisions" | "docx_reject_revisions" => &["revision_ids", "author", "all"],
        "docx_set_track_revisions" => &["enabled"],
        "docx_add_comment" => &["block_index", "para_id", "row", "col", "para_index", "start", "end", "expect_text", "author", "initials", "date", "text"],
        "docx_reply_comment" => &["parent_comment_id", "author", "initials", "date", "text"],
        "docx_resolve_comment" => &["comment_id", "resolved"],
        "docx_delete_comment" => &["comment_id", "cascade"],
        "pptx_replace_text" => &["slide_index", "shape_index", "expect_text", "new_text"],
        "pptx_set_speaker_notes" => &["slide_index", "expect_text", "new_text"],
        _ => return None,
    })
}

/// The fields of patch `index`'s `op`, or why it is refused: [`PATCH_OPS`]
/// does not list it. The engine knows more operations than those, for the
/// editors. What they write may change from one engine to the next, and a
/// proposal is kept as its patches and the hash of the bytes they gave: one
/// that named such an operation would no longer replay. One kept before is
/// still read and replayed: this is asked only as a patch comes in.
fn offered(index: usize, op: &str) -> Result<&'static [&'static str], String> {
    let fields = PATCH_OPS.contains(&op).then(|| patch_fields(op)).flatten();
    fields.ok_or_else(|| format!("patch {index}'s `op` `{}` is not offered: it is one of {}", clipped_escaped(op), PATCH_OPS.join(", ")))
}

/// Patches as an agent may write them: a sheet by its name or 0-based
/// index alone, a value bare. An `op` that is not [`offered`], or a field it
/// does not take (or an `expect` field other than `value` and `formula`), is
/// refused, naming it; a patch with no `op` is left for serde to say.
///
/// A comment or tracked change with no `date` is given `now` (the engine
/// reads no clock): before the patches are kept, so a revision replayed from
/// them has the same bytes.
pub fn normalized_patches(patches: &mut Value, now: pill_proto::Millis) -> Result<(), String> {
    let Some(list) = patches.as_array_mut() else { return Ok(()) };
    for (index, patch) in list.iter_mut().enumerate() {
        let Some(patch) = patch.as_object_mut() else { continue };
        if let Some(expect) = patch.get_mut("expect") {
            let typed_cell = expect.as_object().is_some_and(|obj| {
                obj.len() == 2
                    && obj.get("type").and_then(Value::as_str).is_some_and(|t| matches!(t, "text" | "number" | "bool"))
                    && obj.contains_key("value")
            });
            if typed_cell {
                *expect = json!({ "value": expect.clone() });
            }
        }
        if let Some(op) = patch.get("op").and_then(Value::as_str) {
            let fields = offered(index, op)?;
            if let Some(unknown) = patch.keys().find(|key| *key != "op" && !fields.contains(&key.as_str())) {
                return Err(format!("patch {index} has no field `{}`: it takes {}", clipped_escaped(unknown), fields.join(", ")));
            }
            if let Some(expect) = patch.get("expect").and_then(Value::as_object) {
                if let Some(unknown) = expect.keys().find(|key| !matches!(key.as_str(), "value" | "formula")) {
                    return Err(format!("patch {index}'s `expect` has no field `{}`: it takes value, formula", clipped_escaped(unknown)));
                }
            }
        }
        let dated = match patch.get("op").and_then(Value::as_str) {
            Some("docx_add_comment" | "docx_reply_comment") => true,
            _ => patch.get("track_changes") == Some(&json!(true)),
        };
        if dated && patch.get("date").is_none_or(Value::is_null) {
            patch.insert("date".to_owned(), json!(utc_seconds(now)));
        }
        if let Some(sheet) = patch.get_mut("sheet") {
            let typed = match sheet {
                Value::String(name) => Some(json!({ "name": name })),
                Value::Number(n) if n.is_u64() => Some(json!({ "index": n })),
                _ => None,
            };
            if let Some(typed) = typed {
                *sheet = typed;
            }
        }
        if let Some(value) = patch.get_mut("value") {
            cell_value(value);
        }
        if let Some(expect) = patch.get_mut("expect").and_then(Value::as_object_mut) {
            if let Some(value) = expect.get_mut("value") {
                cell_value(value);
            }
        }
    }
    Ok(())
}

/// A time as Word dates a revision or comment (`2026-01-31T09:30:00Z`).
fn utc_seconds(at: pill_proto::Millis) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(at).map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)).unwrap_or_default()
}

/// `deliverable_save`'s arguments.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveArgs {
    deliverable: DeliverableId,
    to: String,
    #[serde(default)]
    revision: Option<DeliverableRevisionId>,
}

fn parse<T: serde::de::DeserializeOwned>(tool: &str, mut args: Value) -> Result<T, ToolError> {
    if args.is_null() {
        args = json!({});
    }
    if let Some(patches) = args.get_mut("patches") {
        normalized_patches(patches, crate::now_ms()).map_err(|why| ToolError::new("invalid_arguments", format!("the arguments of `{tool}` at `patches`: {why}")))?;
    }
    crate::tool_args::from_args(args).map_err(|err| ToolError::new("invalid_arguments", format!("the arguments of `{tool}`: {err}")))
}

// --------------------------------------------------------- bounding answers

/// Every list in `value` held to `most` items (saying where it cut), every
/// string to [`TEXT_MOST`] characters.
pub fn bounded(value: &mut Value, most: usize) {
    match value {
        Value::Array(items) => {
            for item in items.iter_mut() {
                bounded(item, most);
            }
        }
        Value::Object(map) => {
            let mut cut: Vec<(String, usize)> = Vec::new();
            for (key, item) in map.iter_mut() {
                if let Value::Array(items) = item {
                    if items.len() > most {
                        cut.push((key.clone(), items.len()));
                        items.truncate(most);
                    }
                }
                bounded(item, most);
            }
            // The first cut says the whole count: a later, shorter one
            // ([`fit`]) keeps it.
            for (key, total) in cut {
                map.entry(format!("{key}_total")).or_insert(json!(total));
                map.insert(format!("{key}_truncated"), json!(true));
            }
        }
        Value::String(text) if text.chars().count() > TEXT_MOST => {
            let kept: String = text.chars().take(TEXT_MOST).collect();
            *text = format!("{kept}…");
        }
        _ => {}
    }
}

/// At most `most` characters of `text` from its start, cut at a character
/// boundary and otherwise verbatim (tabs and line breaks kept, nothing
/// added): what a text selector's `exact` quotes, so a client finds it in
/// the paragraph as written.
pub fn excerpt(text: &str, most: usize) -> &str {
    match text.char_indices().nth(most) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

/// An answer held to [`ANSWER_BYTES_MOST`] as JSON: its lists cut shorter
/// (halved, down to one item each), then its largest parts left out by
/// name, until it fits; `truncated` says it was. A picture's bytes
/// ([`PICTURE_FIELD`]) are neither counted nor cut: they are held to
/// [`INLINE_IMAGE_BYTES_MOST`] where they are put in.
pub fn fit(answer: &mut Value) {
    let picture = answer.as_object_mut().and_then(|map| map.remove(PICTURE_FIELD));
    fit_words(answer);
    if let Some(picture) = picture {
        answer[PICTURE_FIELD] = picture;
    }
}

fn fit_words(answer: &mut Value) {
    let size = |value: &Value| serde_json::to_vec(value).map_or(0, |bytes| bytes.len());
    if size(answer) <= ANSWER_BYTES_MOST {
        return;
    }
    let mut most = ITEMS_DEFAULT;
    while most > 1 && size(answer) > ANSWER_BYTES_MOST {
        most /= 2;
        bounded(answer, most.max(1));
    }
    for part in ["range", "summary", "change_set", "lines", "audit"] {
        if size(answer) <= ANSWER_BYTES_MOST {
            break;
        }
        if let Some(map) = answer.as_object_mut() {
            if map.get(part).is_some_and(|value| !value.is_null()) {
                map.insert(part.to_owned(), json!("left out: over the answer's size; narrow the call (`max_items`, `range`)"));
            }
        }
    }
    answer["truncated"] = json!(true);
}

/// Text for a person or a model to read: on one line, cut with `…`. Never
/// for a selector's `exact` ([`excerpt`]).
fn capped(text: &str, most: usize) -> String {
    let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= most {
        return one;
    }
    let kept: String = one.chars().take(most.saturating_sub(1)).collect();
    format!("{kept}…")
}

/// What an answer warns of a package's parts that declare a DTD: kept byte
/// for byte by the patcher, never parsed here, and never to be handed to
/// an XML reader that loads external DTDs or expands entities (no preview
/// or thumbnail path either). None when there are none.
///
/// Read from `PackageAudit::dtd_parts()` (DL-1A3): parts naming an
/// external DTD, then Illustrator-style internal subsets of literal
/// entities. Like `external_relationships`, it covers the outer package
/// alone: an opaque nested `w:altChunk` payload is neither unpacked nor
/// audited (DL-1A3 Review 1).
pub fn dtd_warning(audit: &PackageAudit) -> Option<String> {
    let parts: Vec<&str> = audit.dtd_parts().collect();
    if parts.is_empty() {
        return None;
    }
    let shown: Vec<&str> = parts.iter().take(10).copied().collect();
    let more = if parts.len() > shown.len() { format!(" and {} more", parts.len() - shown.len()) } else { String::new() };
    let (s, verb) = if parts.len() == 1 { ("", "declares") } else { ("s", "declare") };
    Some(format!("{} embedded image{s} or chunk{s} {verb} a DTD; they are kept as-is and never parsed: {}{more}", parts.len(), shown.join(", ")))
}

/// The complex feature an alternative-format chunk is said as, once
/// DL-1A3's `ComplexFeature::AltChunk` lands: read by its serialized name,
/// so this builds on either base.
const ALT_CHUNK: &str = "alt_chunk";

/// Whether the audit names an alternative-format chunk (`w:altChunk`).
fn has_alt_chunk(audit: &PackageAudit) -> bool {
    audit.complex_features.iter().any(|feature| serde_json::to_value(feature).is_ok_and(|name| name == ALT_CHUNK))
}

/// What an answer warns of the package: parts that declare a DTD
/// ([`dtd_warning`]) and, where it holds an alternative-format chunk, that
/// what the audit says of external links and DTDs is of the outer package
/// alone: a nested chunk is neither unpacked nor audited (#10923).
pub fn package_warning(audit: &PackageAudit) -> Option<String> {
    warning_with(audit, has_alt_chunk(audit))
}

/// [`package_warning`], told whether the package holds an
/// alternative-format chunk.
fn warning_with(audit: &PackageAudit, alt_chunk: bool) -> Option<String> {
    let alt = alt_chunk.then(|| "it embeds alternative-format chunks (`w:altChunk`) that are not unpacked: its external links and DTDs are checked in the outer package alone, not inside them".to_owned());
    let said: Vec<String> = dtd_warning(audit).into_iter().chain(alt).collect();
    (!said.is_empty()).then(|| said.join("; "))
}

/// An audit as an answer says it: the entries' hashes left out.
fn audit_view(audit: &PackageAudit) -> Value {
    let mut view = serde_json::to_value(audit).unwrap_or(Value::Null);
    if let Some(map) = view.as_object_mut() {
        map.remove("entry_hashes");
    }
    view
}

// ------------------------------------------------------------- change sets

/// A semantic change set as a revision keeps it: its headline, how many
/// changes, and up to 64 selectors that each pass the record's check.
///
/// A document's paragraph is a `text` selector whose `exact` is the
/// paragraph's text verbatim, from its start, at most [`EXACT_MOST`]
/// characters cut at a character boundary (tabs and line breaks as written,
/// nothing collapsed or added), as it reads after the change (before it,
/// for one removed or emptied), with `block_id` only where the OOXML gives the
/// paragraph a real `w14:paraId`: never a synthetic one. It carries no
/// `utf16_start`/`utf16_end`: where a client counts them they are within
/// the paragraph, and a selector without them resolves by `exact` (and
/// `prefix`/`suffix`), as the client's Tier 1 surface does (DL-2B1).
pub fn change_set_summary(changes: &pill_office::OfficeChangeSet) -> ChangeSetSummary {
    use pill_office::OfficeChange as C;
    let mut selectors: Vec<DeliverableSelector> = Vec::new();
    let text_of = |block_id: &Option<String>, text: &str| -> Option<DeliverableSelector> {
        let exact = excerpt(text, EXACT_MOST.min(pill_proto::SELECTOR_QUOTE_MOST));
        (!exact.trim().is_empty()).then(|| DeliverableSelector::Text { block_id: block_id.clone(), exact: exact.to_owned(), prefix: None, suffix: None, utf16_start: None, utf16_end: None })
    };
    let slide = |slide_id: u32, slide_index: usize| DeliverableSelector::Slide { slide_id: Some(slide_id.to_string()), slide_index: slide_index as u32, shape_id: None, rect: None };
    for change in &changes.changes {
        let selector = match change {
            C::CellChanged { sheet_id, sheet_name, cell, .. } => Some(DeliverableSelector::Cells { sheet_id: Some(sheet_id.to_string()), sheet_name: sheet_name.clone(), range: cell.clone(), value_quote: None }),
            C::ParagraphChanged { para_id, after, before, .. } => text_of(para_id, if after.trim().is_empty() { before } else { after }),
            C::ParagraphAdded { para_id, text, .. } => text_of(para_id, text),
            C::ParagraphRemoved { para_id, text, .. } => text_of(para_id, text),
            C::SlideTextChanged { slide_id, slide_index, .. } | C::SlideAdded { slide_id, slide_index, .. } | C::SlideRemoved { slide_id, slide_index, .. } | C::SpeakerNotesChanged { slide_id, slide_index, .. } => Some(slide(*slide_id, *slide_index)),
            C::SlideMoved { slide_id, after_index, .. } => Some(slide(*slide_id, *after_index)),
            _ => None,
        };
        if let Some(selector) = selector.filter(|s| s.check().is_ok()) {
            if !selectors.contains(&selector) {
                selectors.push(selector);
            }
        }
        if selectors.len() >= pill_proto::CHANGE_SET_SELECTORS_MOST {
            break;
        }
    }
    let headline = match capped(&changes.summary, pill_proto::CHANGE_SET_HEADLINE_MOST) {
        empty if empty.is_empty() => "No semantic changes".to_owned(),
        said => said,
    };
    ChangeSetSummary { headline, changed_count: changes.total_changes.min(u32::MAX as usize) as u32, conflict_count: 0, selectors }
}

/// A change set as an answer says it: its first `most` changes, texts held.
fn change_set_view(changes: &pill_office::OfficeChangeSet, most: usize) -> Value {
    let mut view = serde_json::to_value(changes).unwrap_or(Value::Null);
    bounded(&mut view, most);
    view
}

/// A selector in a few words, its indexes 0-based as stored.
pub fn selector_words(selector: &DeliverableSelector) -> String {
    match selector {
        DeliverableSelector::Cells { sheet_name, range, .. } => format!("cells {sheet_name}!{range}"),
        DeliverableSelector::Text { exact, block_id, .. } => match block_id {
            Some(block) => format!("text \"{}\" (paragraph {block})", capped(exact, 80)),
            None => format!("text \"{}\"", capped(exact, 80)),
        },
        DeliverableSelector::Slide { slide_index, shape_id, .. } => match shape_id {
            Some(shape) => format!("slide_index {slide_index}, shape {shape}"),
            None => format!("slide_index {slide_index}"),
        },
        DeliverableSelector::Page { page_index, text_quote, .. } => match text_quote {
            Some(quote) => format!("page_index {page_index}, \"{}\"", capped(quote, 80)),
            None => format!("page_index {page_index}"),
        },
        DeliverableSelector::Time { start_us, end_us, .. } => match end_us {
            Some(end) => format!("time {start_us}–{end} µs"),
            None => format!("time {start_us} µs"),
        },
        DeliverableSelector::Geometry { x, y, w, h, label } => geometry_words(*x, *y, *w, *h, label.as_deref()),
        DeliverableSelector::Model { world_pos, .. } => format!("model point {:.2}, {:.2}, {:.2}", world_pos[0], world_pos[1], world_pos[2]),
        DeliverableSelector::Dom { css_selector, .. } => format!("element {}", capped(css_selector, 80)),
        DeliverableSelector::Code { path, start_line, end_line, .. } => match path {
            Some(path) => format!("{path} lines {start_line}–{end_line}"),
            None => format!("lines {start_line}–{end_line}"),
        },
        DeliverableSelector::Record { table, primary_key, column } => match column {
            Some(column) => format!("record {table}/{primary_key}.{column}"),
            None => format!("record {table}/{primary_key}"),
        },
        DeliverableSelector::Whole => "the whole deliverable".to_owned(),
    }
}

/// A region of a picture as the agent reads it: what it is on (an embedded picture's `label`, when one is given) and
/// whether the note is on all of it, a pin, or a box, in percentages across and down and in the normalized
/// coordinates, so a note on a picture inside a document is never read as a note on the whole document.
fn geometry_words(x: f64, y: f64, w: f64, h: f64, label: Option<&str>) -> String {
    let pct = |v: f64| (v.clamp(0.0, 1.0) * 100.0).round() as i64;
    let place = if x <= 0.0 && y <= 0.0 && w >= 1.0 && h >= 1.0 {
        "whole image".to_owned()
    } else if w == 0.0 && h == 0.0 {
        format!("pin at {}% across, {}% down (x {x:.2} y {y:.2})", pct(x), pct(y))
    } else {
        format!("box at {}% across, {}% down, {}% wide, {}% high (x {x:.2} y {y:.2} w {w:.2} h {h:.2})", pct(x), pct(y), pct(w), pct(h))
    };
    match label.map(|l| capped(l, 80)).filter(|l| !l.is_empty()) {
        Some(label) => format!("{label} — {place}"),
        None => place,
    }
}

// ---------------------------------------------------------------- the kinds

const CFB_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

fn looks_like_package(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(&CFB_MAGIC)
}

fn is_office(kind: OfficeKind) -> bool {
    matches!(kind, OfficeKind::Xlsx | OfficeKind::Docx | OfficeKind::Pptx)
}

fn kind_word(kind: OfficeKind) -> &'static str {
    match kind {
        OfficeKind::Xlsx => "xlsx",
        OfficeKind::Xlsb => "xlsb",
        OfficeKind::Docx => "docx",
        OfficeKind::Pptx => "pptx",
        OfficeKind::Unknown => "package",
    }
}

/// A bounded line diff: the common start and end kept, the lines between
/// said as removed and added.
pub fn line_diff(before: &str, after: &str, most: usize) -> Value {
    let a: Vec<&str> = before.lines().take(DIFF_LINES_MOST).collect();
    let b: Vec<&str> = after.lines().take(DIFF_LINES_MOST).collect();
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x == y).count();
    let removed: Vec<Value> = a[start..a.len() - tail].iter().enumerate().map(|(i, line)| json!({ "line": start + i + 1, "text": line })).collect();
    let added: Vec<Value> = b[start..b.len() - tail].iter().enumerate().map(|(i, line)| json!({ "line": start + i + 1, "text": line })).collect();
    let truncated_input = before.lines().count() > DIFF_LINES_MOST || after.lines().count() > DIFF_LINES_MOST;
    let summary = match (removed.len(), added.len()) {
        (0, 0) if truncated_input && before != after => format!("No line changes in the first {DIFF_LINES_MOST} lines; the lines after them were not compared and differ"),
        (0, 0) if truncated_input => format!("No line changes in the first {DIFF_LINES_MOST} lines; the lines after them were not compared"),
        (0, 0) => "No line changes".to_owned(),
        (r, a) => format!("Lines changed from line {}: +{a} −{r}", start + 1),
    };
    let mut view = json!({ "summary": summary, "first_changed_line": start + 1, "removed": removed, "added": added, "truncated_input": truncated_input });
    bounded(&mut view, most);
    view
}

// --------------------------------------------------------------- the engine

/// The tools' engine: the byte source and lease lookup in use, swappable
/// (the hub's own until a lock table or a test plugs in), and the permits
/// for OOXML work: every audit, inspection, patch, diff and inline patch
/// replayed, by the tools and by the wakes alike, runs on a blocking thread
/// ([`tokio::task::spawn_blocking`]), at most [`HEAVY_MOST`] at once, so a
/// large package never holds up the runtime the record and nodes answer on;
/// and the permits for saves that hold a file whole
/// ([`crate::file_save::WholeSaves`]), with a budget of their own for
/// commits that do ([`CommitBudget`]).
pub struct Deliverables {
    bytes: RwLock<Arc<dyn DeliverableByteSource>>,
    leases: RwLock<Arc<dyn ActiveEditLeaseLookup>>,
    heavy: Arc<tokio::sync::Semaphore>,
    /// `deliverable_save`s holding a file whole (an inline patch replayed,
    /// a machine's file standing in for its snapshot, a byte source that
    /// gives it whole alone): at most
    /// [`crate::file_save::WHOLE_SAVES_MOST`] at once, each up to
    /// [`BYTES_MOST`].
    whole_saves: crate::file_save::WholeSaves,
    /// What `deliverable_commit`s (and renders' outputs) hold of the files
    /// they read whole: at most [`COMMIT_HELD_MOST`] at once.
    commit_held: CommitBudget,
    /// Deliverables given a committed revision, checked against the wiki's
    /// watched paths ([`crate::stale_work::WatchPathTrigger`]); shared with
    /// the hub's file saves (`Files::share_watch_paths`).
    watch_paths: Arc<crate::stale_work::WatchPathTrigger>,
}

struct Loaded {
    deliverable: Deliverable,
}

/// What a package showed when inspected: its audit, its structure, the
/// cells asked for, a workbook's recalculation metadata and how the
/// inspection was made ([`crate::office_accel`]).
struct Inspected {
    audit: PackageAudit,
    summary: Value,
    range: Option<Value>,
    recalc: Option<Value>,
    acceleration: Value,
    /// Why the structure was left out though the package was read.
    summary_unavailable: Option<String>,
}

/// What a save or a send of a deliverable reads ([`Deliverables::picked`]):
/// the deliverable, and the revision of it, or none for its own file as it
/// is now.
pub(crate) struct Picked {
    pub(crate) deliverable: Deliverable,
    pub(crate) revision: Option<DeliverableRevision>,
}

/// Where a [`Picked`] file is read from, not opened yet
/// ([`Deliverables::found`], [`Deliverables::opened`]).
pub(crate) enum Found<'a> {
    /// A file the hub keeps, and the hash its revision names.
    Kept { kept: KeptFile, sha256: Option<String> },
    /// Read whole, once it is opened.
    Whole,
    /// A machine's file, live, its first piece read.
    Live(Box<crate::file_save::NodeSource<'a>>),
}

impl Found<'_> {
    /// Whether it is, by its name, the live file at `path` on `node`
    /// ([`crate::file_save::same_file_on`]).
    pub(crate) async fn is_at(&self, record: &Record, node: &pill_proto::NodeId, path: &str) -> bool {
        let Found::Live(live) = self else { return false };
        match &live.answered {
            Some((at, named)) if at == node.as_str() => crate::file_save::same_file_on(record, node, named, path).await,
            _ => false,
        }
    }
}

/// A patch through the preservation gate: the patched bytes, what changed,
/// and what the patcher verified.
struct Gated {
    after: Vec<u8>,
    recalc_on_load: bool,
    preservation: pill_office::PreservationReport,
    changes: pill_office::OfficeChangeSet,
    warning: Option<String>,
}

/// Where a patch that passed the gate went.
enum Landed {
    Proposed { reason: &'static str, lease: Option<ActiveHumanLease> },
    Committed,
}

impl Deliverables {
    pub fn new(bytes: Arc<dyn DeliverableByteSource>, leases: Arc<dyn ActiveEditLeaseLookup>) -> Arc<Deliverables> {
        Arc::new(Deliverables {
            bytes: RwLock::new(bytes),
            leases: RwLock::new(leases),
            heavy: Arc::new(tokio::sync::Semaphore::new(HEAVY_MOST)),
            whole_saves: crate::file_save::WholeSaves::new(crate::file_save::WHOLE_SAVES_MOST),
            commit_held: CommitBudget::new(),
            watch_paths: crate::stale_work::WatchPathTrigger::new(),
        })
    }

    /// The trigger that checks deliverables' paths against the wiki's
    /// watched paths.
    pub fn watch_paths(&self) -> &Arc<crate::stale_work::WatchPathTrigger> {
        &self.watch_paths
    }

    pub fn set_byte_source(&self, bytes: Arc<dyn DeliverableByteSource>) {
        *self.bytes.write().unwrap_or_else(std::sync::PoisonError::into_inner) = bytes;
    }

    pub fn set_lease_lookup(&self, leases: Arc<dyn ActiveEditLeaseLookup>) {
        *self.leases.write().unwrap_or_else(std::sync::PoisonError::into_inner) = leases;
    }

    fn bytes(&self) -> Arc<dyn DeliverableByteSource> {
        self.bytes.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    fn leases(&self) -> Arc<dyn ActiveEditLeaseLookup> {
        self.leases.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Runs OOXML work on a blocking thread once one of the
    /// [`HEAVY_MOST`] permits is free. The permit goes with the work, so a
    /// call given up on still holds it until the work ends.
    async fn heavy<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> Result<T, ToolError> {
        heavy_on(&self.heavy, work).await
    }

    /// A file's text and its encoding, as [`text_of`] tells them. Only one
    /// with a UTF-16 mark waits for a permit, decoded on a blocking thread as
    /// it may be up to [`BYTES_MOST`]: any other is known at once.
    async fn read_text(&self, bytes: Vec<u8>) -> Result<Option<(String, &'static str)>, ToolError> {
        match String::from_utf8(bytes) {
            Ok(text) => Ok(Some((text, UTF_8))),
            Err(not_utf8) if pill_files::sniff::has_utf16_mark(not_utf8.as_bytes()) => self.heavy(move || pill_files::sniff::utf16_text(not_utf8.as_bytes())).await,
            Err(_) => Ok(None),
        }
    }

    /// One call of a tool by a thread, made at `call_at` by its node's
    /// clock: its answer as JSON text, or its refusal (as JSON text) and
    /// whether that is about its arguments.
    pub async fn call(&self, way: &WayIn, thread: &ThreadId, call: &str, call_at: pill_proto::Millis, tool: &str, args: Value) -> (String, Option<String>, bool) {
        let due = Due::of_call(way.clock.now(), call_at);
        // A cloud provider's document linked, synced, read or let go of.
        if crate::deliverable_providers::is_tool(tool) {
            return Box::pin(crate::deliverable_providers::call_as_thread(way, thread, tool, args)).await;
        }
        let done = match tool {
            INSPECT => Box::pin(self.inspect(way, thread, args)).await,
            DIFF => Box::pin(self.diff(&way.record, thread, args)).await,
            PATCH => match parse::<PatchArgs>(tool, args) {
                Ok(asked) => Box::pin(self.patch(way, thread, call, due, asked)).await,
                Err(err) => Err(err),
            },
            PROPOSE => match parse::<ProposeArgs>(tool, args) {
                Ok(ProposeArgs { deliverable, base_revision, patches, summary }) => Box::pin(self.patch(way, thread, call, due, PatchArgs { deliverable, base_revision, patches, summary, propose_only: true })).await,
                Err(err) => Err(err),
            },
            COMMIT => match parse::<CommitArgs>(tool, args) {
                Ok(asked) => Box::pin(self.commit(way, thread, call, false, COMMIT_HELD_WAIT, due, asked)).await,
                Err(err) => Err(err),
            },
            SAVE => match parse::<SaveArgs>(tool, args) {
                Ok(asked) => Box::pin(self.save(way, thread, asked)).await,
                Err(err) => Err(err),
            },
            other => Err(ToolError::new("unknown_tool", format!("`{other}` is not a deliverable tool"))),
        };
        if matches!(&done, Err(err) if err.message.starts_with(CAME_SPENT)) {
            eprintln!("pill-hub: `{tool}` of {thread} came {} s after its node made it, by that node's clock, too late to read or write a machine's file: if its other calls come so too, that clock is behind", due.sent_ago.as_secs());
        }
        match done {
            Ok(mut answer) => {
                fit(&mut answer);
                (answer.to_string(), None, false)
            }
            Err(err) => (String::new(), Some(err.to_json().to_string()), err.arguments_wrong()),
        }
    }

    /// A media render's output committed as a new deliverable of `thread`
    /// (NI-W7), as `deliverable_commit` with `args` would: held to what the
    /// thread may register, read and write. The answer, or why not.
    ///
    /// `call` names the render, told again with each try: a try is the same
    /// one only with the same bytes. Another file, told after a first one
    /// was registered and its revision refused, is a deliverable of its own,
    /// never the first's file under the second's hash.
    ///
    /// It waits at most `wait` for its share of what commits hold:
    /// [`COMMIT_HELD_WAIT`] where a tool call waits for it,
    /// [`COMMIT_HUB_WAIT`] where none does.
    pub async fn commit_render_output(&self, way: &WayIn, thread: &ThreadId, call: &str, wait: std::time::Duration, args: Value) -> Result<Value, String> {
        let asked = parse::<CommitArgs>(COMMIT, args).map_err(|err| err.to_json().to_string())?;
        // Never used: a render's output is always a new deliverable, no
        // machine's own file, however long it may wait its turn.
        let due = Due { by: tokio::time::Instant::now() + STAGED_WITHIN, sent_ago: std::time::Duration::ZERO, spent: false, writes: true };
        Box::pin(self.commit(way, thread, call, true, wait, due, asked)).await.map_err(|err| err.to_json().to_string())
    }

    /// The deliverable, read as the thread: one it may not see is not
    /// there. Its row whole once the record's own read let it in.
    async fn load(record: &Record, thread: &ThreadId, deliverable: &DeliverableId) -> Result<Loaded, ToolError> {
        let (actor, id) = (Actor::Thread { thread: thread.clone() }, deliverable.clone());
        record
            .read(move |store| {
                if let Err(err) = store.deliverables_read(&actor, "deliverables.get", json!({ "deliverable": id })) {
                    return Ok(Err(store_error(err)));
                }
                Ok(match store.find::<Deliverable>(id.as_str())? {
                    Some(deliverable) => Ok(Loaded { deliverable }),
                    None => Err(ToolError::new("not_found", format!("deliverable {id} is not there"))),
                })
            })
            .await
            .map_err(|err| ToolError::new("record_unread", err.to_string()))?
    }

    /// The deliverable's head as the record has it now, read as the thread.
    async fn head_now(record: &Record, thread: &ThreadId, deliverable: &DeliverableId) -> Option<DeliverableRevisionId> {
        Self::load(record, thread, deliverable).await.ok().and_then(|loaded| loaded.deliverable.head_revision)
    }

    /// A revision of `deliverable`, once the caller was let see it.
    async fn revision(record: &Record, deliverable: &DeliverableId, id: &DeliverableRevisionId) -> Result<DeliverableRevision, ToolError> {
        let key = id.clone();
        let found = record.read(move |store| store.find::<DeliverableRevision>(key.as_str())).await.map_err(|err| ToolError::new(RECORD_UNREAD, err.to_string()))?;
        match found {
            Some(revision) if &revision.deliverable == deliverable => Ok(revision),
            _ => Err(ToolError::new("not_found", format!("revision {id} is not one of {deliverable}'s"))),
        }
    }

    /// A revision's bytes ([`revision_bytes_from`]), through the byte
    /// source in use, read as `actor`.
    async fn revision_bytes(&self, actor: &Actor, record: &Record, deliverable: &Deliverable, revision: DeliverableRevision, depth: usize) -> Result<Vec<u8>, ToolError> {
        let source = self.bytes();
        revision_bytes_from(source.as_ref(), &self.heavy, actor, record, deliverable, revision, depth).await
    }

    // --------------------------------------------------------------- save

    /// One of the few saves and sends that hold a file whole at once, for a
    /// wiki's picture (`crate::file_save::wiki_picture_source`), not a
    /// deliverable: the same permits, so together they hold no more.
    pub(crate) async fn whole_save(&self, to: WholeTo) -> Result<crate::file_save::WholePermit, String> {
        self.whole_saves.permit(to).await
    }

    /// The deliverable `thread` names for a save or a send, and the revision
    /// of it that is read: one named (one of this deliverable's alone); else
    /// none for a machine's file, read live; else its head; else none for a
    /// kept file, read as it is. One the thread may not see is not there,
    /// and a provider's document with no copy here is refused.
    pub(crate) async fn picked(record: &Record, thread: &ThreadId, deliverable: &DeliverableId, revision: Option<&DeliverableRevisionId>) -> Result<Picked, ToolError> {
        let Loaded { deliverable } = Self::load(record, thread, deliverable).await?;
        let revision = match (revision, &deliverable.source, &deliverable.head_revision) {
            (Some(id), _, _) => Some(Self::revision(record, &deliverable.id, id).await?),
            (None, DeliverableSource::Node { .. }, _) => None,
            (None, _, Some(head)) => Some(Self::revision(record, &deliverable.id, head).await?),
            (None, DeliverableSource::Provider { provider, .. }, None) => return Err(snapshot_required(provider)),
            (None, DeliverableSource::Artifact { .. }, None) => None,
        };
        Ok(Picked { deliverable, revision })
    }

    /// Where the file `picked` names is read from, looked up as the thread
    /// reads it: nothing of it opened, and none of the few saves held whole
    /// at once taken, so it may be kept while the member is asked. A
    /// machine's live file is asked for its first piece, as
    /// `files.read_from_node` reads it (`grant`: the member's yes to it,
    /// where an earlier look in the same call has it).
    pub(crate) async fn found<'a>(&self, way: &'a WayIn, files: &'a crate::files::Files, thread: &ThreadId, picked: &Picked, grant: Option<crate::files::HostGrant>) -> Result<Found<'a>, ToolError> {
        let actor = Actor::Thread { thread: thread.clone() };
        let bytes = self.bytes();
        let Picked { deliverable, revision } = picked;
        let kept = match (revision, &deliverable.source) {
            // A kept file: read a chunk at a time, never held whole, as
            // whoever named it hands it on (`reader_for`, held to the same
            // walls as the bytes read whole), its hash the revision's.
            (Some(revision), _) => match &revision.content_ref {
                RevisionContentRef::Attachment { attachment } => {
                    let kept = bytes.kept_file(&reader_for(&actor, named_by(deliverable, revision)), deliverable, attachment).await.map_err(read_error)?;
                    kept.map(|kept| (kept, Some(revision.sha256.clone())))
                }
                _ => None,
            },
            (None, DeliverableSource::Node { node, place, path }) => {
                let mut live = crate::file_save::NodeSource::new(way, files, thread, Some(node.to_string()), place.clone(), path.clone()).granted(grant);
                live.first().await.map_err(save_refused)?;
                return Ok(Found::Live(Box::new(live)));
            }
            // A kept file with no revision yet: a chunk at a time too, as
            // whoever registered it hands it on.
            (None, DeliverableSource::Artifact { attachment }) => bytes.kept_file(&reader_for(&actor, &deliverable.created_by), deliverable, attachment).await.map_err(read_error)?.map(|kept| (kept, None)),
            (None, DeliverableSource::Provider { provider, .. }) => return Err(snapshot_required(provider)),
        };
        Ok(match kept {
            Some((kept, sha256)) => Found::Kept { kept, sha256 },
            None => Found::Whole,
        })
    }

    /// `found` (of `picked`) opened, to be read a chunk at a time, and the
    /// hash the record names for it where that is still to be held to it
    /// just before it is committed. `to` is what it is opened for, as said
    /// where none of the few held whole at once comes free in time.
    pub(crate) async fn opened<'a>(&self, record: &Record, thread: &ThreadId, picked: &Picked, found: Found<'a>, to: WholeTo) -> Result<(crate::file_save::Source<'a>, Option<String>), ToolError> {
        match found {
            Found::Kept { kept, sha256 } => Ok((kept_source(kept).await?, sha256)),
            Found::Live(live) => Ok((crate::file_save::Source::Node(live), None)),
            // Not kept as a file (inline patches replayed, a machine's file
            // standing in for its snapshot), or a source that gives it whole
            // alone: read whole (at most `BYTES_MOST`, a revision's hash
            // checked) as it is read for the thread, once one of the few
            // held whole at once may (`whole_saves`), held until it is saved
            // or sent, or fails.
            Found::Whole => {
                let actor = Actor::Thread { thread: thread.clone() };
                let held = self.whole_saves.permit(to).await.map_err(|why| ToolError::new("unavailable", why).with("retryable", true))?;
                let whole = match &picked.revision {
                    Some(revision) => self.revision_bytes(&actor, record, &picked.deliverable, revision.clone(), 0).await?,
                    None => self.bytes().read_source(&reader_for(&actor, &picked.deliverable.created_by), &picked.deliverable).await.map_err(read_error)?,
                };
                if whole.len() as u64 > crate::file_save::SAVE_FILE_MOST {
                    return Err(over_a_save());
                }
                Ok((crate::file_save::Source::whole(whole, held), None))
            }
        }
    }

    /// `deliverable_save`: the deliverable's file, read as the thread
    /// reads it ([`Deliverables::picked`], [`Deliverables::found`]), saved
    /// into its own folder (`crate::file_save`).
    async fn save(&self, way: &WayIn, thread: &ThreadId, asked: SaveArgs) -> Result<Value, ToolError> {
        let record = &way.record;
        let picked = Self::picked(record, thread, &asked.deliverable, asked.revision.as_ref()).await?;
        let files = way.files.get().ok_or_else(|| save_refused("this hub saves no files yet".into()))?;
        // Where it lands, checked before anything of it is read.
        let (dest, lease) = crate::file_save::prepare(way, files, thread, &asked.to).await.map_err(save_refused)?;
        let found = self.found(way, files, thread, &picked, None).await?;
        // Never the file saved over itself: before anything is staged.
        if found.is_at(record, &dest.node, lease.path()).await {
            return Err(save_refused(format!("{} is the deliverable's own file: nothing was saved", lease.path())));
        }
        let (mut source, expected) = self.opened(record, thread, &picked, found, WholeTo::Save).await?;
        let Picked { deliverable, revision } = picked;
        let saved = crate::file_save::save(way, files, thread, &dest, &lease, &mut source, expected.as_deref()).await.map_err(|err| {
            let said = err.to_string();
            match err {
                // The record's own hash alone: never what the file read
                // holds. Its stage dropped, nothing committed.
                crate::file_save::SaveError::Mismatch { expected } => {
                    let error = ToolError::new("integrity_mismatch", said).with("expected_sha256", expected);
                    match &revision {
                        Some(revision) => error.with("revision", revision.id.clone()),
                        None => error,
                    }
                }
                crate::file_save::SaveError::Failed(why) => save_refused(why),
            }
        })?;
        Ok(json!({
            "deliverable": deliverable.id,
            "revision": revision.map(|revision| revision.id),
            "name": deliverable.name,
            "media_type": deliverable.media_type,
            "path": saved.path,
            "bytes": saved.bytes,
            "sha256": saved.sha256,
        }))
    }

    /// Best-effort cache warm for a `Node` deliverable immediately after
    /// `deliverable_register` or `deliverable_commit_revision` succeeds so
    /// `deliverable_diff` still works if the agent overwrites the file on disk.
    /// The caller waits for it, so a file over what the cache keeps is let go
    /// at its first piece.
    pub async fn warm_node_snapshot(&self, way: &WayIn, thread: &ThreadId, deliverable_id: &DeliverableId) {
        let Ok(Loaded { deliverable }) = Self::load(&way.record, thread, deliverable_id).await else { return };
        if !matches!(deliverable.source, DeliverableSource::Node { .. }) {
            return;
        }
        let actor = Actor::Thread { thread: thread.clone() };
        self.bytes().observe_snapshot(&reader_for(&actor, &deliverable.created_by), &deliverable).await;
    }

    /// Whether `thread` may write `deliverable` directly (vs proposing via
    /// `deliverable_propose` or `propose_only: true`).
    async fn can_thread_write(&self, way: &WayIn, thread: &ThreadId, deliverable: &Deliverable) -> bool {
        if !self.bytes().can_write(deliverable) {
            return false;
        }
        // The hub gone, whether it runs in a sandbox is not known: it
        // proposes, and writes nothing.
        let Ok(links) = way.places.sandbox_links() else { return false };
        let in_sandbox = links.is_some_and(|links| links.helps_in_sandbox(thread));
        let tid = thread.clone();
        let source = deliverable.source.clone();
        way.record
            .read(move |store| {
                let Some(row) = store.find::<pill_proto::Thread>(tid.as_str())? else { return Ok(false) };
                if row.state == pill_proto::ThreadState::Archived || crate::runner::reads_only_of(store, &row)? {
                    return Ok(false);
                }
                let owners = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.and_then(|w| w.assistant_thread).is_some_and(|own| own == row.id);
                if matches!(crate::way_in::sender_as(owners, row.assistant.as_ref(), row.project.as_ref()), crate::attachments::Sender::Contact(_)) {
                    return Ok(false);
                }
                match &source {
                    DeliverableSource::Artifact { .. } => Ok(true),
                    DeliverableSource::Provider { .. } => Ok(false),
                    DeliverableSource::Node { node, path, .. } => {
                        if !absolute_on_machine(path) || pill_proto::wire::write_path_refused(path).is_some() {
                            return Ok(false);
                        }
                        if in_sandbox || crate::file_write::runs_isolated(store, &row)? {
                            return Ok(false);
                        }
                        let place_node = match &row.place {
                            Some(id) => store.find::<pill_proto::Place>(id.as_str())?.and_then(|p| p.node),
                            None => None,
                        };
                        let bound = row.node.as_ref().or(place_node.as_ref());
                        if bound != Some(node) {
                            return Ok(false);
                        }
                        let roots = crate::file_write::writable_roots(store, &row)?;
                        let threads_dir = threads_dir_on(store, &row, node)?;
                        Ok(pill_proto::own_thread_workspace_path_under(path, tid.as_str(), threads_dir.as_deref()) || pill_proto::path_within(path, &roots))
                    }
                }
            })
            .await
            .unwrap_or(false)
    }

    // ------------------------------------------------------------ inspect

    async fn inspect(&self, way: &WayIn, thread: &ThreadId, args: Value) -> Result<Value, ToolError> {
        let record = &way.record;
        let asked: InspectArgs = parse(INSPECT, args)?;
        let most = asked.max_items.unwrap_or(ITEMS_DEFAULT).clamp(1, ITEMS_MOST);
        let Loaded { deliverable } = Self::load(record, thread, &asked.deliverable).await?;
        let actor = Actor::Thread { thread: thread.clone() };
        let head = match &deliverable.head_revision {
            Some(id) => Some(Self::revision(record, &deliverable.id, id).await?),
            None => None,
        };
        let mut warnings: Vec<String> = Vec::new();
        let bytes = match (&deliverable.source, head.clone()) {
            // A kept file is never changed: its new bytes are each
            // revision's own, so the head is what it holds now. A
            // provider's document is read here as its synced copy, the
            // head; with none pulled yet, there is nothing here to read.
            (DeliverableSource::Artifact { .. } | DeliverableSource::Provider { .. }, Some(head)) => self.revision_bytes(&actor, record, &deliverable, head, 0).await?,
            (DeliverableSource::Provider { provider, .. }, None) => return Err(snapshot_required(provider)),
            // The live bytes; the head's where the source cannot be read
            // now. One the thread may not read is refused, never shown
            // through its revisions instead.
            _ => match self.bytes().read_source(&reader_for(&actor, &deliverable.created_by), &deliverable).await {
                Ok(bytes) => bytes,
                Err(err @ ByteSourceError::Refused(_)) => return Err(read_error(err)),
                Err(err) => match head.clone() {
                    Some(head) => {
                        warnings.push(format!("the live file could not be read ({err}): showing the head revision's bytes"));
                        self.revision_bytes(&actor, record, &deliverable, head, 0).await?
                    }
                    None => return Err(read_error(err)),
                },
            },
        };
        let mut bytes = bytes;
        let mut sha256 = pill_proto::sha256_hex(&bytes);
        let mut matches_head = head.as_ref().map(|head| head.sha256 == sha256);
        // An accepted proposal on a machine's file is not written there
        // until the next write: a file that still holds the head's own
        // snapshot beneath it was changed by no one. The head's bytes are
        // shown, as patches are made against them.
        let mut unsaved: Option<(String, DeliverableRevisionId)> = None;
        if let (Some(false), Some(head_row), DeliverableSource::Node { .. }) = (matches_head, head.as_ref(), &deliverable.source) {
            if matches!(head_row.content_ref, RevisionContentRef::InlinePatch { .. }) {
                if let Ok(root) = chain_root(record, &deliverable, head_row.clone()).await {
                    if own_snapshot_sha(&deliverable, &root) == Some(sha256.as_str()) {
                        bytes = self.revision_bytes(&actor, record, &deliverable, head_row.clone(), 0).await?;
                        unsaved = Some((std::mem::replace(&mut sha256, pill_proto::sha256_hex(&bytes)), root.id));
                        matches_head = Some(true);
                    }
                }
            }
        }
        if matches_head == Some(false) {
            warnings.push("the file differs from the head revision: someone changed it since; patches are made against the head".to_owned());
        }
        let mut writable = self.can_thread_write(way, thread, &deliverable).await;
        let mut answer = json!({
            "deliverable": deliverable.id,
            "name": deliverable.name,
            "media_type": deliverable.media_type,
            "head_revision": deliverable.head_revision,
            "head_seq": head.as_ref().map(|head| head.seq),
            "byte_size": bytes.len(),
            "sha256": sha256,
            "matches_head": matches_head,
            "writable": writable,
            "must_propose": !writable,
        });
        if let Some((file_sha256, root)) = unsaved {
            answer["file_sha256"] = json!(file_sha256);
            answer["note"] = json!(format!("the head is an accepted proposal not yet written to the file, which still holds revision {root} beneath it: shown as the head, and the next patch writes it with the new edit"));
        }
        // A picture by its first bytes alone, never by the type it was
        // registered with, and never an SVG.
        let raster = crate::pictures::Pictures::kind_of(&bytes);
        let mut picture: Option<String> = None;
        if asked.max_px.is_some() && raster != Some("image/png") {
            warnings.push("`max_px` scales PNG images only".to_owned());
        }
        if looks_like_package(&bytes) {
            let sheet = asked.sheet.map(|sheet| match sheet {
                SheetArg::Index(index) => SheetSelector::Index(index),
                SheetArg::Name(name) => SheetSelector::Name(name),
            });
            let range = asked.range.clone();
            // Kept by the revision these bytes are (its assets go with it);
            // bytes no revision names, by their hash, never a provider's.
            let cache = way.derived_assets().cloned();
            let committed = (matches_head == Some(true)).then(|| deliverable.head_revision.as_ref().map(|id| id.as_str().to_owned())).flatten();
            let allow_live_cache = !matches!(deliverable.source, DeliverableSource::Provider { .. });
            let Inspected { audit, summary, range: cells, recalc, acceleration, summary_unavailable } = self.heavy(move || inspect_package(cache, committed, allow_live_cache, &bytes, sheet, range.as_deref())).await??;
            answer["kind"] = json!(kind_word(audit.kind));
            answer["recommended_tier"] = json!(audit.recommended_tier);
            answer["audit"] = audit_view(&audit);
            if let Some(warning) = package_warning(&audit) {
                warnings.push(warning);
            }
            if audit.is_protected() {
                writable = false;
                warnings.push("the package is encrypted or signed: inspect only".to_owned());
            }
            answer["summary"] = summary;
            if let Some(why) = summary_unavailable {
                warnings.push(format!("its structure is too large to read here ({why}): its audit alone is shown"));
            }
            if acceleration["large_file_mode"] == json!(true) && !audit.is_protected() {
                writable = false;
                warnings.push("the package is past the limits edits are made within: read here in large-file mode, inspect only (patches to it are refused; open it in the full editor)".to_owned());
            }
            answer["writable"] = json!(writable);
            answer["must_propose"] = json!(!writable);
            if let Some(cells) = cells {
                answer["range"] = cells;
            }
            if let Some(recalc) = recalc {
                answer["recalc"] = recalc;
            }
            answer["acceleration"] = acceleration;
            if asked.range.is_some() && audit.kind != OfficeKind::Xlsx {
                warnings.push("`range` reads a workbook's cells: this is not one".to_owned());
            }
        } else if let Some(raster) = raster {
            picture = self.inspected_picture(way, thread, bytes, raster, asked.max_px, &mut answer, &mut warnings).await?;
        } else {
            match self.read_text(bytes).await? {
                Some((text, encoding)) => {
                    let lines: Vec<&str> = text.lines().collect();
                    answer["kind"] = json!("text");
                    // Said, as the file is not saved in what is shown here.
                    if encoding != UTF_8 {
                        answer["encoding"] = json!(encoding);
                        warnings.push(format!("this file is saved in {encoding}, and `deliverable_commit` saves `text` as {UTF_8}: to keep its encoding, commit it by `file_path` or `bytes_base64`"));
                    }
                    answer["summary"] = json!({ "line_count": lines.len(), "lines": lines.iter().take(most).enumerate().map(|(i, line)| json!({ "line": i + 1, "text": line })).collect::<Vec<_>>(), "truncated": lines.len() > most });
                }
                None => answer["kind"] = json!("binary"),
            }
        }
        // Of a picture, nothing: `deliverable_patch` edits no picture.
        if !writable && raster.is_none() {
            let note = "this thread cannot write this deliverable directly; pass `propose_only: true` on `deliverable_patch` or use `deliverable_propose`";
            answer["write_note"] = json!(note);
            warnings.push(note.to_owned());
        }
        bounded(&mut answer, most);
        if !warnings.is_empty() {
            answer["warning"] = json!(warnings.join("; "));
        }
        // After `bounded`, which holds every text to [`TEXT_MOST`].
        if let Some(picture) = picture {
            answer[PICTURE_FIELD] = Value::String(picture);
        }
        Ok(answer)
    }

    /// What `inspect` answers of a picture (`raster`, told by its bytes):
    /// its size, and its bytes as base64 to be shown, made smaller to
    /// `max_px` where that is asked. None, said in `answer` and `warnings`,
    /// where its size cannot be read or it is too large to send.
    #[allow(clippy::too_many_arguments)]
    async fn inspected_picture(&self, way: &WayIn, thread: &ThreadId, bytes: Vec<u8>, raster: &'static str, max_px: Option<u32>, answer: &mut Value, warnings: &mut Vec<String>) -> Result<Option<String>, ToolError> {
        answer["kind"] = json!("image");
        answer["media_type"] = json!(raster);
        // A picture's first bytes and no size after them: a file cut short
        // or half written, never sent on as a picture.
        let Some((width, height)) = pill_files::sniff::image_dims(&bytes, raster) else {
            answer["image_omitted"] = json!(true);
            warnings.push("this picture's size cannot be read from its bytes, so it is not shown: the file may be cut short or still being written. Inspect it again once it is whole".to_owned());
            return Ok(None);
        };
        answer["width"] = json!(width);
        answer["height"] = json!(height);
        let is_png = raster == "image/png";
        let max_px = max_px.filter(|_| is_png).map(|px| px.clamp(crate::visual_render::THUMB_PX_LEAST, crate::visual_render::THUMB_PX_MOST));
        let (shown, scaled) = match max_px {
            Some(px) => {
                self.heavy(move || match crate::visual_render::thumbnail(&bytes, px, pill_proto::visual::PictureFit::Contain) {
                    Some((png, width, height)) => (png, Some((width, height))),
                    None => (bytes, None),
                })
                .await?
            }
            None => (bytes, None),
        };
        // Larger than asked and still not made smaller: no other `max_px`
        // is promised to do better.
        let unscalable = scaled.is_none() && max_px.is_some_and(|px| width > px || height > px);
        if unscalable {
            warnings.push("this PNG could not be scaled to `max_px`".to_owned());
        }
        let may_save = may_save(&way.record, thread).await;
        if shown.len() > INLINE_IMAGE_BYTES_MOST {
            // Nothing is shown, so nothing is said to be made smaller: its
            // size stays the file's own.
            answer["image_omitted"] = json!(true);
            let even = if scaled.is_some() { "even made smaller to `max_px`, " } else { "" };
            let smaller = is_png && !unscalable && crate::visual_render::thumbnail_decodes(width, height);
            let ways = crate::tools::picture_ways(smaller, may_save.then_some(SAVE)).map(|ways| format!(": {ways}")).unwrap_or_default();
            warnings.push(format!("{even}the image is {} bytes, over the {INLINE_IMAGE_BYTES_MOST} shown here{ways}", shown.len()));
            return Ok(None);
        }
        if let Some((to_width, to_height)) = scaled {
            answer["width"] = json!(to_width);
            answer["height"] = json!(to_height);
            answer["scaled"] = json!(true);
            answer["shown_byte_size"] = json!(shown.len());
            answer["original_width"] = json!(width);
            answer["original_height"] = json!(height);
        }
        if may_save {
            answer["hint"] = json!("Use `deliverable_save` to save the full file to your folder.");
        }
        Ok(Some(crate::pictures::base64_encode(&shown)))
    }

    // --------------------------------------------------------------- diff

    async fn diff(&self, record: &Record, thread: &ThreadId, args: Value) -> Result<Value, ToolError> {
        let asked: DiffArgs = parse(DIFF, args)?;
        let most = asked.max_items.unwrap_or(ITEMS_DEFAULT).clamp(1, ITEMS_MOST);
        let Loaded { deliverable } = Self::load(record, thread, &asked.deliverable).await?;
        let to = match asked.to_revision.or_else(|| deliverable.head_revision.clone()) {
            Some(to) => to,
            None => return Err(ToolError::new("no_head_revision", "the deliverable has no committed revision yet: name `to_revision`")),
        };
        let from_row = Self::revision(record, &deliverable.id, &asked.from_revision).await?;
        let to_row = Self::revision(record, &deliverable.id, &to).await?;
        let actor = Actor::Thread { thread: thread.clone() };
        let before = self.revision_bytes(&actor, record, &deliverable, from_row.clone(), 0).await?;
        let after = self.revision_bytes(&actor, record, &deliverable, to_row.clone(), 0).await?;
        let mut answer = json!({
            "deliverable": deliverable.id,
            "from_revision": from_row.id,
            "from_seq": from_row.seq,
            "to_revision": to_row.id,
            "to_seq": to_row.seq,
            "to_state": to_row.state,
            "head_revision": deliverable.head_revision,
        });
        let compared = self.heavy(move || compare(&before, &after, most)).await??;
        if let (Some(answer), Value::Object(compared)) = (answer.as_object_mut(), compared) {
            answer.extend(compared);
        }
        Ok(answer)
    }

    // -------------------------------------------------------------- patch

    /// `due`: by when a machine's own file is read and the edit staged
    /// there ([`STAGED_WITHIN`]).
    async fn patch(&self, way: &WayIn, thread: &ThreadId, call: &str, due: Due, asked: PatchArgs) -> Result<Value, ToolError> {
        let record = &way.record;
        // A thread that only reads never edits, nor does a contact's.
        if thread_only_reads(record, thread).await? {
            return Err(ToolError::new("read_only", "this thread only reads: it may inspect and compare deliverables, never edit or propose"));
        }
        if asked.patches.is_empty() {
            return Err(ToolError::new("invalid_arguments", "`patches` names at least one edit"));
        }
        if asked.patches.len() > PATCHES_MOST {
            return Err(ToolError::new("invalid_arguments", format!("at most {PATCHES_MOST} patches in one call")));
        }
        let due = Due { writes: !asked.propose_only, ..due };
        let summary = pill_proto::revision_summary(&asked.summary).map_err(|why| ToolError::new("invalid_arguments", format!("`summary`: {why}")))?;
        let Loaded { deliverable } = Self::load(record, thread, &asked.deliverable).await?;
        if deliverable.archived {
            return Err(ToolError::new("archived", "the deliverable is archived"));
        }
        // An AppDrop build is never edited or proposed: only published.
        if let Some(refused) = published_only(&deliverable.source, &deliverable.media_type) {
            return Err(refused);
        }
        // A provider's copy: what only its sync writes is never an edit's.
        if matches!(deliverable.source, DeliverableSource::Provider { .. }) && crate::deliverable_providers::reserved_summary(&summary) {
            return Err(ToolError::new("invalid_arguments", "`summary`: \"Pulled from \" and \"Pushed to \" are what a sync says: describe the edit instead"));
        }
        let Some(head) = deliverable.head_revision.clone() else {
            if let DeliverableSource::Provider { provider, .. } = &deliverable.source {
                return Err(snapshot_required(provider));
            }
            return Err(ToolError::new("no_head_revision", "the deliverable has no committed revision yet: a first one is committed with its bytes before it is patched"));
        };
        if head != asked.base_revision {
            return Err(ToolError::stale(Some(&head), &asked.base_revision));
        }
        let base_row = Self::revision(record, &deliverable.id, &head).await?;
        let source = self.bytes();
        let actor = Actor::Thread { thread: thread.clone() };
        // The bytes a machine's file held beneath the base's chain are kept
        // only for a source that puts them back itself, and only for a
        // machine's file: a kept file's are the base's own.
        let keep_root = source.needs_undo_bytes() && matches!(deliverable.source, DeliverableSource::Node { .. });
        let base = replay_from(source.as_ref(), &self.heavy, &actor, record, &deliverable, base_row, 0, keep_root);
        let Replayed { bytes: before, root, root_bytes } = read_by(machine_due(&deliverable, due), "the deliverable's file", base).await?;
        let before = Arc::new(before);

        // The preservation gate, on a blocking thread, before anything is
        // committed or proposed.
        let (gate_before, patches) = (before.clone(), asked.patches.clone());
        let Gated { after, recalc_on_load, preservation, changes, warning } = self.heavy(move || gate(&gate_before, &patches)).await??;
        let change_set = change_set_summary(&changes);
        let base_sha = pill_proto::sha256_hex(&before);
        let after_sha = pill_proto::sha256_hex(&after);
        // What the source is known to hold now, the write compared with it:
        // a machine's file holds its own snapshot at the bottom of the
        // base's chain (an accepted proposal is never written there until
        // the next write, which writes the whole chain); with none beneath
        // it, nothing says what the file holds, and it is proposed (never
        // said to have drifted). A kept file's is the record's to compare.
        let expected_source = match &deliverable.source {
            DeliverableSource::Node { .. } => own_snapshot_sha(&deliverable, &root).map(str::to_owned),
            _ => Some(base_sha.clone()),
        };
        // What a refused write puts back: what the source held before it.
        let held_before: &[u8] = match (&deliverable.source, &root_bytes) {
            (DeliverableSource::Node { .. }, Some(root_bytes)) => root_bytes,
            _ => before.as_slice(),
        };

        // Where it goes: proposed while a person edits, when asked, or when
        // the source cannot be written from here; else written and committed.
        let lease = self.leases().active_human_lease(&deliverable.id).await;
        let bytes = source;
        let reason = if lease.is_some() {
            Some("active_human_lease")
        } else if asked.propose_only {
            Some("propose_only")
        } else if matches!(deliverable.source, DeliverableSource::Provider { .. }) {
            // A synced copy: a person accepts, then pushes it to its
            // provider (`deliverable_provider_sync`).
            Some("provider_synced_copy")
        } else if !bytes.can_write(&deliverable) || expected_source.is_none() {
            Some("source_not_writable")
        } else {
            None
        };
        // The answer, with the change set once (the revision keeps its
        // summary; `deliverables_get` reads it).
        let answered = |landed: &Landed, output: &Output| -> Value {
            let (revision, seq, head_revision) = match output {
                Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, seq, head_revision, .. } } => (Some(revision.clone()), Some(*seq), head_revision.clone()),
                _ => (None, None, None),
            };
            let mut answer = json!({
                "outcome": match landed { Landed::Proposed { .. } => "proposed", Landed::Committed => "committed" },
                "deliverable": deliverable.id,
                "revision_id": revision,
                "seq": seq,
                "base_revision": asked.base_revision,
                "head_revision": head_revision,
                "sha256": after_sha,
                "byte_size": after.len(),
                "headline": change_set.headline,
                "change_set": change_set_view(&changes, ITEMS_DEFAULT),
                "preservation": preservation,
                "recalc_on_load": recalc_on_load,
            });
            if let Landed::Proposed { reason, lease } = landed {
                answer["reason"] = json!(reason);
                if let Some(lease) = lease {
                    answer["lease"] = json!({ "holder": lease.holder, "since": lease.since, "until": lease.until });
                }
            }
            if let Some(warning) = &warning {
                answer["warning"] = json!(warning);
            }
            answer
        };
        let propose = |reason: &'static str, lease: Option<ActiveHumanLease>| {
            let patch_json = json!({ "format": PATCH_FORMAT, "base_revision": asked.base_revision, "base_sha256": base_sha, "patches": asked.patches }).to_string();
            let args = json!({
                "deliverable": deliverable.id,
                "state": RevisionState::Proposed,
                "parents": [asked.base_revision],
                "content_ref": { "kind": "inline_patch", "patch_json": patch_json },
                "sha256": after_sha,
                "byte_size": after.len(),
                "summary": summary,
                "change_set_summary": change_set,
            });
            let actor = actor.clone();
            let too_large = patch_json.len() > pill_proto::INLINE_PATCH_MOST;
            async move {
                if too_large {
                    return Err(ToolError::new("patch_too_large", format!("the patches are over {} bytes as an inline proposal: send fewer at once", pill_proto::INLINE_PATCH_MOST)));
                }
                let applied = Box::pin(way.send(actor, Some(command_id(thread, call, "propose")), "deliverable.commit_revision", args, Vec::new())).await.map_err(rejected)?;
                Ok((Landed::Proposed { reason, lease }, applied.output))
            }
        };
        if let Some(reason) = reason {
            let (landed, output) = Box::pin(propose(reason, lease.clone())).await?;
            return Ok(answered(&landed, &output));
        }

        // Written back: only over the bytes the base holds, and committed
        // naming the base as the head it built on.
        let now = Self::head_now(record, thread, &deliverable.id).await;
        if now.as_ref() != Some(&asked.base_revision) {
            return Err(ToolError::stale(now.as_ref(), &asked.base_revision));
        }
        let expected_source = expected_source.unwrap_or_else(|| base_sha.clone());
        let written = match bytes.write_back(&actor, &deliverable, &after, &expected_source, deliverable.external_version.as_deref(), due.by).await {
            Ok(written) => written,
            Err(ByteSourceError::WriteBackendUnavailable) => {
                let (landed, output) = Box::pin(propose("source_not_writable", None)).await?;
                return Ok(answered(&landed, &output));
            }
            // A person's lock found at write time: proposed, as any lease is.
            Err(ByteSourceError::HumanLease(lease)) => {
                let (landed, output) = Box::pin(propose("active_human_lease", Some(lease))).await?;
                return Ok(answered(&landed, &output));
            }
            Err(ByteSourceError::Conflict { current_sha256, message }) => {
                let head = Self::head_now(record, thread, &deliverable.id).await;
                if head.as_ref() != Some(&asked.base_revision) {
                    return Err(ToolError::stale(head.as_ref(), &asked.base_revision).with("current_sha256", current_sha256));
                }
                // The head did not move: the file was changed outside the
                // record. Nothing was written; retrying cannot help until
                // that change is a revision.
                return Err(ToolError::new(
                    "source_drift",
                    format!("{message}: the file was changed outside the record since revision {}, and nothing was written. Nothing is built on it until that change is committed (by the person or editor that saved it); inspect it again then", asked.base_revision),
                )
                .with("head_revision", head)
                .with("current_sha256", current_sha256));
            }
            Err(ByteSourceError::Late) => return Err(due.late("the machine that holds the deliverable's file", &format!(", or propose the edit instead (`{PROPOSE}`)"))),
            Err(other) => return Err(bytes_error(other)),
        };
        let commit_id = command_id(thread, call, "commit");
        // The version it replaced stays on the machine: said in the
        // revision, so it is found again.
        let saved_summary = saved_summary(&summary, written.replaced_snapshot.as_deref());
        let args = json!({
            "deliverable": deliverable.id,
            "state": RevisionState::Committed,
            "expect_head": asked.base_revision,
            "parents": [asked.base_revision],
            "content_ref": written.content_ref,
            "sha256": written.sha256,
            "byte_size": written.byte_size,
            "summary": saved_summary,
            "change_set_summary": change_set,
            "external_version": written.external_version,
        });
        let output = self.commit_written(way, thread, &actor, bytes.as_ref(), &deliverable, commit_id, args, &written, held_before, Some(&asked.base_revision)).await?;
        Ok(answered(&Landed::Committed, &output))
    }

    /// The revision `args` commits for bytes already written back
    /// (`written`), under `commit_id`: its output. A store that failed, or a
    /// writer that stopped, says nothing of whether the commit landed: the
    /// record says, and a commit that landed is never rolled back. One
    /// refused puts back what the source held before (`held_before`) where
    /// nothing changed it since, saying whether it did (`rollback`) and what
    /// the source holds now (`live_sha256`); a moved head is `stale_revision`
    /// against `base`.
    #[allow(clippy::too_many_arguments)]
    async fn commit_written(
        &self,
        way: &WayIn,
        thread: &ThreadId,
        actor: &Actor,
        source: &dyn DeliverableByteSource,
        deliverable: &Deliverable,
        commit_id: String,
        args: Value,
        written: &WrittenBack,
        held_before: &[u8],
        base: Option<&DeliverableRevisionId>,
    ) -> Result<Output, ToolError> {
        let record = &way.record;
        let refused = match Box::pin(way.send(actor.clone(), Some(commit_id.clone()), "deliverable.commit_revision", args, Vec::new())).await {
            Ok(applied) => return Ok(applied.output),
            Err(refused) => refused,
        };
        // The call sent again: its first commit stands; what this try kept
        // anew is let go of (a machine's file never got this far: the head
        // moved past what it was compared with).
        if let Some(output) = replayed(record, &refused, &commit_id).await {
            if let RevisionContentRef::Attachment { attachment } = &written.content_ref {
                forget_kept(way, attachment).await;
            }
            return Ok(output);
        }
        if matches!(refused, Rejected::Failed { .. }) {
            let id = commit_id.clone();
            match record.read(move |store| store.recorded_output(&id)).await {
                Ok(Some(output)) => return Ok(output),
                Ok(None) => {}
                Err(err) => {
                    eprintln!("pill-hub: whether {commit_id} landed could not be read ({err}): the written bytes are left as they are");
                    return Err(rejected(refused).with("rollback", "skipped").with("live_sha256", written.sha256.clone()).with("commit", "unknown"));
                }
            }
        }
        // Refused: the base's bytes go back where nothing changed them since.
        let (rollback, live_sha256) = match source.undo_write(actor, deliverable, written, held_before).await {
            Ok(live) => ("rolled_back", live),
            Err(err) => {
                eprintln!("pill-hub: {}'s write for {commit_id} could not be rolled back after the commit was refused: {err}", deliverable.id);
                let live = match &err {
                    ByteSourceError::Conflict { current_sha256: Some(live), .. } => live.clone(),
                    _ => written.sha256.clone(),
                };
                ("failed", live)
            }
        };
        let error = match refused {
            Rejected::Conflict { reason } => {
                let head = Self::head_now(record, thread, &deliverable.id).await;
                match base {
                    Some(base) => ToolError::stale(head.as_ref(), base).with("reason", reason),
                    None => ToolError::new("stale_revision", reason).with("head_revision", head),
                }
            }
            other => rejected(other),
        };
        Err(error.with("rollback", rollback).with("live_sha256", live_sha256))
    }
}

// ------------------------------------------------------------------ commit

/// What a commit lands on: a new deliverable it registers, or one there
/// already (read as the thread) with the parents its revision names.
enum CommitTarget {
    New { name: String, media_type: String, project: Option<pill_proto::ProjectId>, outcome: Option<pill_proto::OutcomeId>, role: NewRole },
    Existing { deliverable: Box<Deliverable>, parents: Vec<DeliverableRevisionId> },
}

/// Where a commit's bytes come from: exactly one of the three.
enum CommitContent {
    Text(String),
    Base64(String),
    File(String),
}

/// The content a commit names, taken out of its arguments: exactly one of
/// `text`, `bytes_base64` and `file_path`, else `invalid_arguments`.
fn commit_content(asked: &mut CommitArgs) -> Result<CommitContent, ToolError> {
    let given = [asked.text.is_some(), asked.bytes_base64.is_some(), asked.file_path.is_some()].into_iter().filter(|given| *given).count();
    if given != 1 {
        return Err(ToolError::new("invalid_arguments", "give the content as exactly one of `text`, `bytes_base64` or `file_path`"));
    }
    Ok(match (asked.text.take(), asked.bytes_base64.take(), asked.file_path.take()) {
        (Some(text), _, _) => CommitContent::Text(text),
        (_, Some(base64), _) => CommitContent::Base64(base64),
        (_, _, path) => CommitContent::File(path.unwrap_or_default()),
    })
}

/// A file over [`COMMIT_BYTES_MOST`], as a commit says it: nothing was kept.
fn too_large_to_commit() -> ToolError {
    ToolError::new("too_large", format!("a commit from a `file_path` takes at most {COMMIT_BYTES_MOST} bytes ({} MiB): nothing was kept", COMMIT_BYTES_MOST >> 20)).with("most_bytes", COMMIT_BYTES_MOST)
}

/// Inline content over [`COMMIT_SENT_MOST`] as sent: nothing was kept, and
/// a larger file goes by its path.
fn too_large_inline() -> ToolError {
    ToolError::new(
        "too_large",
        format!(
            "inline `text` or `bytes_base64` takes at most {COMMIT_SENT_MOST} bytes as sent ({} MiB; {} MiB of bytes as base64): nothing was kept. Commit a larger file by its `file_path`, up to {} MiB",
            COMMIT_SENT_MOST >> 20,
            COMMIT_BASE64_BYTES_MOST >> 20,
            COMMIT_BYTES_MOST >> 20
        ),
    )
    .with("most_sent_bytes", COMMIT_SENT_MOST)
}

/// How many bytes `text` takes inside a JSON string, as a call sends it:
/// a quote, a backslash and the control characters JSON writes short
/// (newline, carriage return, tab, backspace, form feed) two each, any
/// other control character six (`\u00XX`), every other byte one.
pub fn sent_len(text: &str) -> usize {
    text.bytes()
        .map(|b| match b {
            b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 0x08 | 0x0c => 2,
            0..=0x1f => 6,
            _ => 1,
        })
        .sum()
}

/// `text`'s bytes, held to [`COMMIT_SENT_MOST`] as sent.
pub fn commit_text(text: String) -> Result<Vec<u8>, ToolError> {
    if text.len() > COMMIT_SENT_MOST || sent_len(&text) > COMMIT_SENT_MOST {
        return Err(too_large_inline());
    }
    Ok(text.into_bytes())
}

/// Standard base64 (`A`–`Z`, `a`–`z`, `0`–`9`, `+`, `/`), its padding
/// optional and whitespace (a wrapped line) passed over, decoded: refused
/// as `too_large` when it is over [`COMMIT_SENT_MOST`] as sent, before
/// anything is decoded, and as `invalid_base64` when it is not base64.
pub fn commit_base64(text: &str) -> Result<Vec<u8>, ToolError> {
    use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
    use base64::Engine as _;
    if text.len() > COMMIT_SENT_MOST || sent_len(text) > COMMIT_SENT_MOST {
        return Err(too_large_inline());
    }
    let said = text.bytes().filter(|b| !b.is_ascii_whitespace()).count();
    let compact: Cow<'_, str> = if said == text.len() { text.into() } else { text.chars().filter(|c| !c.is_ascii_whitespace()).collect::<String>().into() };
    let lenient = GeneralPurpose::new(&base64::alphabet::STANDARD, GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent));
    let bytes = lenient.decode(compact.as_bytes()).map_err(|_| ToolError::new("invalid_base64", "`bytes_base64` is not standard base64 (A-Z, a-z, 0-9, `+`, `/`, `=` padding): nothing was kept"))?;
    if bytes.len() > COMMIT_BASE64_BYTES_MOST {
        return Err(too_large_inline());
    }
    Ok(bytes)
}

/// A media type's essence (`type/subtype`), lowercased, without its
/// parameters.
fn media_essence(media_type: &str) -> String {
    media_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase()
}

/// A new deliverable's media type as a commit keeps it: one well-formed
/// `type/subtype` ([`pill_proto::deliverable_media_type`]), its parameters
/// dropped, and for text sent as `text` said to be UTF-8. What the stream
/// shows inline is the stream's to judge ([`crate::file_stream::is_active`]):
/// a type that can run script is kept as it is said and only ever saved.
pub fn commit_media_type(given: &str, utf8: bool) -> Result<String, ToolError> {
    let normal = pill_proto::deliverable_media_type(given).map_err(|why| ToolError::new("invalid_arguments", format!("`media_type`: {why}")))?;
    let essence = media_essence(&normal);
    Ok(if utf8 && essence.starts_with("text/") { format!("{essence}; charset=utf-8") } else { essence })
}

/// Whether a deliverable of this type and name is shown in a screen, not
/// only saved: never one whose type, or whose name's extension, can run
/// script ([`crate::file_stream::is_active`]).
fn shown_inline(media_type: &str, name: &str) -> bool {
    !crate::file_stream::is_active(media_type) && !crate::file_stream::is_active(crate::file_stream::media_type_of(name))
}

/// What a thread that runs in an isolated VM, or on no machine at all, is
/// told of a `file_path`.
const NO_MACHINE_FILE: &str = "this thread runs on none of the owner's machines (an isolated VM, or none at all), so no `file_path` is read for it: send the content as `text` or `bytes_base64`";

/// What a thread that runs in a cloud sandbox is told of a `file_path`
/// while its sandbox is not reached now (asleep, not made yet) or its
/// workspace there is not ready.
const NO_SANDBOX_FILE: &str = "this thread's cloud sandbox is not connected, or its workspace isn't ready, so no `file_path` is read in it (and never on the owner's machines): try again once it runs, or send the content as `text` or `bytes_base64`";

/// Where a commit's `file_path` is read, by where the thread runs.
#[derive(Debug, PartialEq, Eq)]
enum FileAt {
    /// The owner's machine it runs on (its own, else its place's).
    Machine(pill_proto::NodeId),
    /// Its cloud sandbox (its own, or the one it helps in), over its link.
    Sandbox,
    /// Nowhere: an isolated VM, or no machine.
    Nowhere,
}

/// Where `row`'s `file_path` is read: nowhere in an isolated VM; in its
/// cloud sandbox when it runs in one (its own target, else what it
/// inherits, a cloud sandbox, or its running turn is in one, whatever it is
/// set to since: [`crate::file_write::isolated_kind`]), or
/// when it helps in another thread's (`helps_in_sandbox`, as
/// [`crate::sandbox_links::SandboxLinks::helps_in_sandbox`] reads what
/// runs it: over that sandbox's link, never once a machine ran it since);
/// else on the machine it runs on. A thread that runs isolated, or helps
/// in a sandbox, never has its file read on the machine or place its row
/// still names, its own target too while its run goes on over the link.
fn file_at(store: &pill_record::SqliteStore, row: &Thread, helps_in_sandbox: bool) -> Result<FileAt, pill_record::StoreError> {
    match crate::file_write::isolated_kind(store, row)? {
        Some(pill_proto::targets::TargetKind::Sandbox) => return Ok(FileAt::Sandbox),
        // An isolated VM reads none, whatever link it is known by.
        Some(_) => return Ok(FileAt::Nowhere),
        None => {}
    }
    if helps_in_sandbox {
        return Ok(FileAt::Sandbox);
    }
    Ok(match (&row.node, &row.place) {
        (Some(node), _) => FileAt::Machine(node.clone()),
        (None, Some(place)) => store.find::<pill_proto::Place>(place.as_str())?.and_then(|place| place.node).map_or(FileAt::Nowhere, FileAt::Machine),
        (None, None) => FileAt::Nowhere,
    })
}

/// The folders `own` reads `path` inside in its cloud sandbox, or why it
/// may not: its `workspace` there, the folder it works in (`works_in`,
/// [`works_in_line`]: its row's, a helper's in its starter's `<W>/tree`),
/// and its own folder in Pill's state there
/// (`~/.pill/node/threads/<own>`, named only when `path` lies in it, as
/// [`node_file_reach`] names it for a machine). Refused as
/// [`thread_read_refused`] refuses: `..`, a path not named in full, one
/// that holds secrets, another thread's folder in Pill's state, and
/// anything else of the sandbox (`/etc`, `/proc`, its home). Said without
/// anything of the file.
fn sandbox_reach_of(path: &str, workspace: &str, works_in: Option<String>, own: &str) -> Result<Vec<String>, String> {
    let mut within = vec![workspace.to_owned()];
    if let Some(folder) = works_in.filter(|folder| !within.contains(folder)) {
        within.push(folder);
    }
    // The machine its row names is not where this file is: only its folder
    // in Pill's state, by its name, is its own in a sandbox.
    ThreadReach { within, threads_dir: None }.within_for(path, own)
}

/// The memory commits hold files in ([`COMMIT_HELD_MOST`]), shared out by
/// size: `small` for what fits one [`COMMIT_UNIT`], `large` for the rest,
/// each its own, so together they never hold more.
///
/// Never a wait in a circle: a commit takes all it will ever hold of one of
/// them at once, holds nothing of either while it waits, waits for no longer
/// than it was told ([`COMMIT_HELD_WAIT`], or [`COMMIT_HUB_WAIT`]), and
/// whoever holds some never waits for more.
/// Each is first come, first served, so a large commit's turn comes too.
struct CommitBudget {
    small: Arc<tokio::sync::Semaphore>,
    large: Arc<tokio::sync::Semaphore>,
}

/// A commit's share of [`CommitBudget`], given back when dropped.
struct CommitShare {
    _held: tokio::sync::OwnedSemaphorePermit,
}

impl CommitBudget {
    fn new() -> CommitBudget {
        let units = |bytes: u64| Arc::new(tokio::sync::Semaphore::new((bytes / COMMIT_UNIT) as usize));
        CommitBudget { small: units(COMMIT_HELD_SMALL), large: units(COMMIT_HELD_MOST - COMMIT_HELD_SMALL) }
    }

    /// Room for one piece, if it is free now and nobody waits for it.
    fn piece_now(&self) -> Option<CommitShare> {
        self.small.clone().try_acquire_owned().ok().map(|held| CommitShare { _held: held })
    }

    /// Room for one piece, by `until`.
    async fn piece(&self, until: tokio::time::Instant) -> Result<CommitShare, ToolError> {
        Self::share(&self.small, 1, until).await
    }

    /// Room for `bytes`, if it is free now and nobody waits for it.
    fn large_now(&self, bytes: u64) -> Option<CommitShare> {
        self.large.clone().try_acquire_many_owned(Self::units(bytes)).ok().map(|held| CommitShare { _held: held })
    }

    /// Room for `bytes`, by `until`: asked for with nothing held.
    async fn large(&self, bytes: u64, until: tokio::time::Instant) -> Result<CommitShare, ToolError> {
        Self::share(&self.large, Self::units(bytes), until).await
    }

    fn units(bytes: u64) -> u32 {
        u32::try_from(bytes.div_ceil(COMMIT_UNIT).max(1)).unwrap_or(u32::MAX)
    }

    async fn share(of: &Arc<tokio::sync::Semaphore>, units: u32, until: tokio::time::Instant) -> Result<CommitShare, ToolError> {
        match tokio::time::timeout_at(until, of.clone().acquire_many_owned(units)).await {
            Ok(Ok(held)) => Ok(CommitShare { _held: held }),
            Ok(Err(_)) => Err(ToolError::new("unavailable", "the hub is stopping")),
            Err(_) => Err(ToolError::new("unavailable", "the hub is busy with other commits' files: nothing was kept. Try again in a minute").with("retryable", true)),
        }
    }
}

/// The most bytes a commit over `deliverable` reads of what is there
/// already, held beside its own ([`Deliverables::commit_to`]): a machine's
/// file with no head yet, read as it is now, and what a source that is put
/// back from its earlier bytes ([`DeliverableByteSource::needs_undo_bytes`])
/// is put back from. Not known before it is read, so counted as the most
/// one may be ([`BYTES_MOST`]).
fn existing_read_most(source: &dyn DeliverableByteSource, deliverable: &Deliverable, state: RevisionState) -> u64 {
    let reads = match (&deliverable.source, &deliverable.head_revision) {
        // Proposed: kept on the hub, the file never read.
        (DeliverableSource::Node { .. }, _) if state != RevisionState::Committed => false,
        (DeliverableSource::Node { .. }, None) => true,
        (_, head) => head.is_some() && source.needs_undo_bytes(),
    };
    if reads { BYTES_MOST } else { 0 }
}

/// Where the file at `path` is read where `thread` runs ([`file_at`]), read
/// as the thread, or why it may not be: nothing is asked of the machine or
/// sandbox, so one refused is told at once. On the machine it runs
/// on: only inside the folders it may read there, never a file that holds
/// secrets ([`node_file_reach`]). In a cloud sandbox (its own, or the one
/// it helps in, [`crate::sandbox_links::SandboxLinks::helps_in_sandbox`]):
/// in that sandbox alone, over its link, inside the sandbox's `workspace`,
/// the folder its row names (as [`works_in_line`] checks it) and its own
/// folder in Pill's state there ([`sandbox_file_reach`]), never on the
/// machine or place its row still names. One in an isolated VM, or on no
/// machine, reads none.
async fn commit_file_reach(way: &WayIn, thread: &ThreadId, path: &str) -> Result<FileReach, ToolError> {
    let links = way.places.sandbox_links().map_err(|gone| ToolError::new("read_refused", String::from(gone)))?;
    let helps_in_sandbox = links.as_ref().is_some_and(|links| links.helps_in_sandbox(thread));
    let id = thread.clone();
    let at = way
        .record
        .read(move |store| {
            let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(None) };
            file_at(store, &row, helps_in_sandbox).map(Some)
        })
        .await
        .map_err(|err| ToolError::new("record_unread", err.to_string()))?;
    match at {
        None => Err(ToolError::new("not_found", format!("thread {thread} is not there"))),
        Some(FileAt::Nowhere) => Err(ToolError::new("read_refused", NO_MACHINE_FILE)),
        Some(FileAt::Sandbox) => {
            let Some((link, workspace)) = links.and_then(|links| links.reading_link(thread)) else {
                return Err(ToolError::new("read_refused", NO_SANDBOX_FILE));
            };
            sandbox_file_reach(way, thread, &link, &workspace, path).await.map_err(commit_read_error)
        }
        Some(FileAt::Machine(node)) => node_file_reach(way, &Actor::Thread { thread: thread.clone() }, &node, path).await.map_err(commit_read_error),
    }
}

/// Why a commit's `file_path` was not read, as a commit says it.
fn commit_read_error(err: ByteSourceError) -> ToolError {
    match err {
        ByteSourceError::TooLarge(_) => too_large_to_commit(),
        ByteSourceError::Refused(why) => ToolError::new("read_refused", format!("this thread may not read that file: {why}")),
        other => read_error(other),
    }
}

/// What the answer to a `deliverable_register` of a file in the thread's
/// sandbox says, once its bytes are kept by the hub ([`FromSandbox::Kept`]).
pub(crate) const SANDBOX_REGISTERED: &str = "registered a copy of the file as it is now, kept by the hub (the sandbox goes, the copy stays): send later versions to this deliverable with `deliverable_commit`; registering the changed file again makes another deliverable";

/// What [`Deliverables::register_from_sandbox`] made of a `deliverable_register`.
#[derive(Debug)]
pub(crate) enum FromSandbox {
    /// Not a file in the thread's own sandbox: sent as it was.
    Unchanged,
    /// The call was sent before and the record did it: what it answered.
    Recorded(Box<Output>),
    /// Its file kept by the hub, the source now that kept file: settled
    /// once the record answered ([`registered_from_sandbox`]).
    Kept(pill_proto::AttachmentId),
}

impl Deliverables {
    /// `deliverable_register` by a thread whose files are in its cloud sandbox
    /// ([`file_at`]: its own, or the one it helps in), naming a file there as
    /// a machine's: `source: {kind: "node", path}` with `node` its sandbox's
    /// link (as a read's answer names it), or none. No deliverable names a
    /// sandbox's link as its machine, come and gone with its job as it is, so:
    /// - the call sent before (its command `id` done): what the record
    ///   answered then ([`FromSandbox::Recorded`]), the sandbox never read
    ///   again;
    /// - else the file is read there now, as a commit's `file_path` is
    ///   ([`Self::commit_file`]: inside the sandbox's workspace and the thread's
    ///   own folders, at most [`COMMIT_BYTES_MOST`]);
    /// - the same file registered by this thread before (a kept file of the
    ///   same name and bytes, in the same project): that kept file is the
    ///   source sent on, nothing kept again, so the record finds the
    ///   deliverable by its source, as a machine's file registered twice, and
    ///   links it to an `outcome` named by the same rule;
    /// - else its bytes are kept by the hub and the source sent on is that
    ///   kept file (`artifact`, [`FromSandbox::Kept`]); unnamed, it goes by its
    ///   file name and, its type unsaid, the one its name says.
    ///
    /// Any other `node` (a paired machine, by id or name, or one no machine
    /// goes by) is sent as it was, for the record to resolve or refuse
    /// ([`FromSandbox::Unchanged`]), as is any other source or a thread that
    /// runs on the owner's machines. A file not read is said, and nothing is
    /// kept.
    pub(crate) async fn register_from_sandbox(&self, way: &WayIn, thread: &ThreadId, id: &str, args: &mut Value) -> Result<FromSandbox, ToolError> {
        if args.get("deliverable").is_some_and(|d| !d.is_null()) {
            return Ok(FromSandbox::Unchanged);
        }
        let Some(source) = args.get("source").and_then(Value::as_object) else { return Ok(FromSandbox::Unchanged) };
        if source.get("kind").and_then(Value::as_str) != Some("node") {
            return Ok(FromSandbox::Unchanged);
        }
        let Some(path) = source.get("path").and_then(Value::as_str).map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned) else { return Ok(FromSandbox::Unchanged) };
        let node = source.get("node").and_then(Value::as_str).map(str::trim).unwrap_or_default().to_owned();
        let links = way.places.sandbox_links().map_err(|gone| ToolError::new("read_refused", String::from(gone)))?;
        // Its own sandbox's link, or none named: any other is the record's.
        if !node.is_empty() && links.as_ref().and_then(|links| links.thread_link(thread)).is_none_or(|sb| sb.link.as_str() != node) {
            return Ok(FromSandbox::Unchanged);
        }
        let helps_in_sandbox = links.as_ref().is_some_and(|links| links.helps_in_sandbox(thread));
        let of = thread.clone();
        let at = way
            .record
            .read(move |store| match store.find::<Thread>(of.as_str())? {
                Some(row) => Ok(Some((file_at(store, &row, helps_in_sandbox)? == FileAt::Sandbox, row.project.clone()))),
                None => Ok(None),
            })
            .await
            .map_err(|err| ToolError::new("record_unread", err.to_string()))?;
        let Some((true, own_project)) = at else { return Ok(FromSandbox::Unchanged) };
        // Sent before and done: never read or kept again.
        if let Some(output) = recorded(&way.record, id).await {
            return Ok(FromSandbox::Recorded(Box::new(output)));
        }
        let named = args.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned);
        let name = named.unwrap_or_else(|| path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().filter(|base| !base.is_empty()).unwrap_or("file").to_owned());
        let said = args.get("media_type").and_then(Value::as_str).map(str::trim).filter(|m| !m.is_empty()).map(str::to_owned);
        let media_type = said.unwrap_or_else(|| crate::file_stream::media_type_of(&name).to_owned());
        // Its share of the memory commits hold files in, kept until its bytes are.
        let (bytes, _held) = Box::pin(self.commit_file(way, thread, &path, false, 0, COMMIT_HELD_WAIT)).await?;
        if bytes.is_empty() {
            return Err(ToolError::new("invalid_arguments", "the file is empty: a deliverable holds at least one byte"));
        }
        let project = match args.get("project").and_then(Value::as_str).map(str::trim).filter(|p| !p.is_empty()) {
            Some(named) => Some(named.to_owned()),
            None => own_project.map(|p| p.to_string()),
        };
        if let Some(kept) = registered_before(way, thread, project.as_deref(), &name, &pill_proto::sha256_hex(&bytes)).await {
            // By its source, never its id, which would move one linked to
            // another outcome; the rest of the call left for the record.
            args["source"] = json!({ "kind": "artifact", "attachment": kept });
            return Ok(FromSandbox::Unchanged);
        }
        // A thread of work's is carried into its own project, the only one
        // the record places it in, so it may name it
        // (`WayIn::named_unusable`), as [`Self::commit_new`]'s is. Any
        // other's is kept in no project yet: carried into the one the record
        // places it in, never one the thread only named.
        let own = match way.sender_of(&Actor::Thread { thread: thread.clone() }).await {
            crate::attachments::Sender::Work(project) => project,
            _ => None,
        };
        // Kept outside the record, so the call is begun first: one given up
        // on before now keeps nothing.
        crate::record::begin_call().await;
        let kept = keep_new_owned(way, bytes, &name, &media_type, own.as_ref()).await.map_err(bytes_error)?;
        args["name"] = json!(name);
        args["media_type"] = json!(media_type);
        args["source"] = json!({ "kind": "artifact", "attachment": kept });
        Ok(FromSandbox::Kept(kept))
    }
}

/// The kept file of a deliverable `thread` registered before in `project`
/// (none: of no project) from a file in its sandbox: one named `name` whose
/// bytes are those of `sha256` now, read as the thread, archived ones
/// passed over. The newest, if any.
async fn registered_before(way: &WayIn, thread: &ThreadId, project: Option<&str>, name: &str, sha256: &str) -> Option<pill_proto::AttachmentId> {
    let (actor, of, wanted) = (Actor::Thread { thread: thread.clone() }, thread.clone(), project.map(str::to_owned));
    let listed = way
        .record
        .read(move |store| {
            let args = pill_proto::DeliverablesListArgs { thread: Some(of), limit: Some(500), ..pill_proto::DeliverablesListArgs::default() };
            Ok(store.deliverables_list(&actor, &args).ok())
        })
        .await
        .ok()
        .flatten()?;
    let rows: Vec<Deliverable> = serde_json::from_value(listed.get("deliverables")?.clone()).ok()?;
    let uploads = stores_of(way).uploads;
    rows.into_iter()
        .filter(|d| d.name == name && d.project.as_ref().map(ToString::to_string) == wanted)
        .find_map(|d| match &d.source {
            DeliverableSource::Artifact { attachment } if crate::attachments::recall(&uploads, attachment).is_some_and(|meta| meta.sha256 == sha256) => Some(attachment.clone()),
            _ => None,
        })
}

/// Settles a file [`Deliverables::register_from_sandbox`] kept once the
/// record answered the registration sent under command `id` (`sent`):
/// - registered as that kept file: carried into the deliverable's project;
/// - a deliverable the record could not be read back for: kept as it is,
///   never let go of under a deliverable that may name it;
/// - the record answered with another file's deliverable: this try's copy
///   let go of;
/// - the call sent again meanwhile (its id used already): this try's copy
///   let go of, and what the first try registered given back to answer;
/// - refused: let go of.
pub(crate) async fn registered_from_sandbox(way: &WayIn, thread: &ThreadId, id: &str, kept: &pill_proto::AttachmentId, sent: &Result<pill_proto::Applied, Rejected>) -> Option<Output> {
    let applied = match sent {
        Ok(applied) => applied,
        Err(refused) => {
            forget_kept(way, kept).await;
            return replayed(&way.record, refused, id).await;
        }
    };
    let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } = &applied.output else { return None };
    let Ok(Loaded { deliverable }) = Deliverables::load(&way.record, thread, deliverable).await else { return None };
    match &deliverable.source {
        DeliverableSource::Artifact { attachment } if attachment == kept => {
            if let Some(project) = deliverable.project.clone() {
                let (stores, attachment) = (stores_of(way), kept.clone());
                let _ = tokio::task::spawn_blocking(move || crate::attachments::carry(&stores.uploads, &attachment, &project)).await;
            }
        }
        _ => forget_kept(way, kept).await,
    }
    None
}

/// Where `thread` reads `path`, and the folders it reads it inside there,
/// for an order that reads the file on that machine itself (AppDrop's
/// `integration_appdrop_publish`, whose build is read and uploaded where it
/// is): in its cloud sandbox (its own, or the one it helps in), over its
/// link, inside the folders [`sandbox_reach_of`] names; else on the machine
/// it runs on, inside the folders [`thread_reach`] names, with its own
/// folder in Pill's state when `path` lies in it. Checked here first
/// ([`thread_read_refused`]: `..`, not a full path, a secret, outside its
/// folders), so a path refused is never sent; the machine holds the read to
/// the same folders again. Refused for a contact's conversation, a thread
/// in an isolated VM or on no machine, and a sandbox not connected.
pub(crate) async fn thread_reach_for(way: &WayIn, thread: &ThreadId, path: &str) -> Result<(pill_proto::NodeId, Vec<String>), String> {
    if let crate::attachments::Sender::Contact(_) = way.sender_of(&Actor::Thread { thread: thread.clone() }).await {
        return Err("this conversation reads no files".into());
    }
    let links = way.places.sandbox_links()?;
    let helps_in_sandbox = links.as_ref().is_some_and(|links| links.helps_in_sandbox(thread));
    let id = thread.clone();
    let at = way
        .record
        .read(move |store| {
            let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(None) };
            let line = crate::files::seen_workspace_lineage(store, &row)?;
            let works_in = works_in_line(row.folder.as_deref(), &line);
            Ok(Some((file_at(store, &row, helps_in_sandbox)?, works_in)))
        })
        .await
        .map_err(|err| err.to_string())?;
    let Some((at, works_in)) = at else { return Err(format!("thread {thread} is not there")) };
    // A path that holds secrets is never read, wherever the thread runs.
    if secret_path(path) {
        return Err(format!("{} holds secrets, which are never read", path.trim()));
    }
    match at {
        FileAt::Nowhere => Err("this thread runs in an isolated VM or on no machine, so no file of it is read".into()),
        FileAt::Sandbox => {
            let Some((link, workspace)) = links.and_then(|links| links.reading_link(thread)) else {
                return Err("this thread's cloud sandbox is not connected, or its workspace isn't ready: try again once it runs".into());
            };
            let within = sandbox_reach_of(path, &workspace, works_in, thread.as_str())?;
            Ok((link, within))
        }
        FileAt::Machine(node) => {
            // Before anything of it is said (its name, whether it is away)
            // or done on it: another project's Agent-Managed server is one
            // no longer paired.
            let files = way.files.get().ok_or("this hub reads no files yet")?;
            files.reachable_for(&way.record, &Actor::Thread { thread: thread.clone() }, &node).await.map_err(str::to_owned)?;
            let within = thread_reach(way, thread, &node).await.map_err(|err| err.to_string())?.within_for(path, thread.as_str())?;
            Ok((node, within))
        }
    }
}

/// Where the file at `path` in `thread`'s cloud sandbox is read, over its
/// `link`, as the thread inside the folders it reads there alone
/// ([`sandbox_reach_of`]: its `workspace`, the folder it works in, its own
/// folder in Pill's state): checked here first, so a path refused is never
/// asked of the sandbox, and held to those folders on the sandbox too. A
/// contact's conversation reads none.
async fn sandbox_file_reach(way: &WayIn, thread: &ThreadId, link: &pill_proto::NodeId, workspace: &str, path: &str) -> Result<FileReach, ByteSourceError> {
    let files = way.files.get().cloned().ok_or_else(|| ByteSourceError::Unavailable("this hub reads no files yet".into()))?;
    if let crate::attachments::Sender::Contact(_) = way.sender_of(&Actor::Thread { thread: thread.clone() }).await {
        return Err(ByteSourceError::Refused("this conversation reads no files".into()));
    }
    let id = thread.clone();
    let works_in = way
        .record
        .read(move |store| {
            let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(None) };
            let line = crate::files::seen_workspace_lineage(store, &row)?;
            Ok(Some(works_in_line(row.folder.as_deref(), &line)))
        })
        .await
        .map_err(|err| ByteSourceError::Unavailable(err.to_string()))?
        .ok_or_else(|| ByteSourceError::Refused(format!("thread {thread} is not there")))?;
    let within = sandbox_reach_of(path, workspace, works_in, thread.as_str()).map_err(ByteSourceError::Refused)?;
    Ok(FileReach { files, on: link.clone(), path: path.trim().to_owned(), within, thread: Some(thread.clone()), walls: None })
}

/// Why a write-back a commit made was refused, as a commit says it: the
/// thread may propose instead (`state: proposed`).
fn commit_write_error(err: ByteSourceError, due: Due) -> ToolError {
    match err {
        ByteSourceError::Refused(why) => ToolError::new("write_refused", format!("this thread may not write the deliverable's file: {why}. Nothing was written: commit it with `state: proposed` for a person to accept")).with("hint", "proposed"),
        ByteSourceError::TooLarge(_) => too_large_to_commit(),
        ByteSourceError::Late => due.late("the machine that holds the deliverable's file", ", or commit it with `state: proposed`, which writes nothing there"),
        other => bytes_error(other),
    }
}

/// By when a call onto `deliverable` reads what it needs, given `due`
/// ([`STAGED_WITHIN`]): a machine's own file alone has such an end, as what
/// is read late could be written there no more.
fn machine_due(deliverable: &Deliverable, due: Due) -> Option<Due> {
    matches!(deliverable.source, DeliverableSource::Node { .. }).then_some(due)
}

/// `read` (of `what`), given up once `due` with nothing written: a machine
/// that answers each piece in time may still take many times as long over
/// all of them, and the call holds its place and its room meanwhile.
async fn read_by<T>(due: Option<Due>, what: &str, read: impl Future<Output = Result<T, ToolError>>) -> Result<T, ToolError> {
    let Some(due) = due else { return read.await };
    match tokio::time::timeout_at(due.by, read).await {
        Ok(done) => done,
        Err(_) => Err(due.late(&format!("reading {what}"), "")),
    }
}

/// What a commit says when its revision lands: the revision, where it
/// stands and what it holds, and what to do with it next.
const COMMIT_NEXT: &str = "Pass it in `deliverables` of your ask for review (`ask_raise`; from the second round on, `compare_from` the revision the last round pinned), or of a notice to deliver it. On one already sent, re-pin with `deliverable_pin`.";

/// What a proposed revision's commit answer says to do next: a pin that
/// leaves `revision` out shows the head, which a proposal is not.
pub fn proposed_next(revision: &DeliverableRevisionId) -> String {
    format!(
        "Proposed, not the head: pass it in `deliverables` with `revision: \"{revision}\"` (left out, the head shows, or the newest proposal while there is no head) of your ask for review (from the second round on, `compare_from` the revision the last round pinned) or a notice; on one already sent, re-pin with `deliverable_pin`."
    )
}

impl Deliverables {
    /// The bytes of the file at `path` where `thread` runs
    /// ([`commit_file_reach`]), at most [`COMMIT_BYTES_MOST`], and the
    /// commit's share of [`CommitBudget`]: room for them, for a second copy
    /// where `copied`, and for `existing` bytes more.
    ///
    /// Where it may be read is checked before anything is waited for. Its
    /// first piece says its size: a file that fits it is read in the room
    /// kept for small ones, whatever large ones hold. A larger one takes room
    /// for all of it at once; where there is none now, it lets go of that
    /// piece and its room before it waits, and once let in is looked at
    /// again and read from the start. However often it waits, it waits
    /// `wait` in all.
    async fn commit_file(&self, way: &WayIn, thread: &ThreadId, path: &str, copied: bool, existing: u64, wait: std::time::Duration) -> Result<(Vec<u8>, CommitShare), ToolError> {
        const MOST: u64 = COMMIT_BYTES_MOST as u64;
        let until = tokio::time::Instant::now() + wait;
        let mut from = commit_file_reach(way, thread, path).await?;
        let piece = match self.commit_held.piece_now() {
            Some(piece) => piece,
            None => {
                let piece = self.commit_held.piece(until).await?;
                // What it may read may have changed while it waited.
                from = commit_file_reach(way, thread, path).await?;
                piece
            }
        };
        let mut read = PartRead::default();
        read_piece(&from, MOST, &mut read).await.map_err(commit_read_error)?;
        let size = read.size.unwrap_or_default();
        let holds = size * if copied { 2 } else { 1 } + existing;
        if holds <= COMMIT_UNIT {
            return Ok((read_rest(&from, MOST, read).await.map_err(commit_read_error)?, piece));
        }
        if let Some(held) = self.commit_held.large_now(holds) {
            drop(piece);
            return Ok((read_rest(&from, MOST, read).await.map_err(commit_read_error)?, held));
        }
        // Its size kept: a file of another by then changed while it waited.
        read = PartRead { size: read.size, ..PartRead::default() };
        drop(piece);
        let held = self.commit_held.large(holds, until).await?;
        from = commit_file_reach(way, thread, path).await?;
        Ok((read_rest(&from, MOST, read).await.map_err(commit_read_error)?, held))
    }

    /// `deliverable_commit`: a revision committed (or proposed) from the
    /// bytes the thread sends or names, to a deliverable it may see and
    /// write, or to a new one it registers as a kept file of its project.
    /// `by_content`: a new one's `call` is told again with other bytes
    /// ([`Self::commit_render_output`]), so its commands' ids say which.
    /// `wait`: how long it waits for its share of [`CommitBudget`] in all.
    /// `due`: by when, onto a machine's own file, its bytes are read, that
    /// share had and the file staged ([`STAGED_WITHIN`]); any other target
    /// has no such end.
    #[allow(clippy::too_many_arguments)]
    async fn commit(&self, way: &WayIn, thread: &ThreadId, call: &str, by_content: bool, wait: std::time::Duration, due: Due, mut asked: CommitArgs) -> Result<Value, ToolError> {
        let record = &way.record;
        // A thread that only reads commits nothing, nor does a contact's.
        if thread_only_reads(record, thread).await? {
            return Err(ToolError::new("read_only", "this thread only reads: it may inspect and compare deliverables, never commit to them"));
        }
        // A working asset is off the list and drawn only where renders are:
        // on any other hub nobody would ever see it.
        if asked.role == Some(pill_proto::DeliverableRole::WorkingAsset) && !way.offers_feature(crate::integrations::media_render::FEATURE) {
            return Err(ToolError::new("feature_disabled", crate::integrations::media_render::WORKING_ASSET_NOT_OFFERED));
        }
        let summary = pill_proto::revision_summary(&asked.summary).map_err(|why| ToolError::new("invalid_arguments", format!("`summary`: {why}")))?;
        let state = asked.state.unwrap_or_default();
        if !matches!(state, RevisionState::Committed | RevisionState::Proposed) {
            return Err(ToolError::new("invalid_arguments", "`state` is `committed` or `proposed`"));
        }
        let due = Due { writes: state == RevisionState::Committed, ..due };
        let content = commit_content(&mut asked)?;
        let utf8 = matches!(content, CommitContent::Text(_));
        // Everything that needs no bytes is checked before any are read.
        let target = match asked.deliverable.take() {
            None => {
                if asked.parents.as_ref().is_some_and(|parents| !parents.is_empty()) {
                    return Err(ToolError::new("invalid_arguments", "a new deliverable's first revision has no `parents`: name `deliverable` to commit to one there already"));
                }
                let (Some(name), Some(media_type)) = (asked.name.take(), asked.media_type.take()) else {
                    return Err(ToolError::new("invalid_arguments", "a new deliverable says its `name` and `media_type` (or name `deliverable` to commit to one there already)"));
                };
                let name = pill_proto::deliverable_name(&name).map_err(|why| ToolError::new("invalid_arguments", format!("`name`: {why}")))?;
                let role = NewRole { role: asked.role.take(), parent_deliverable: asked.parent_deliverable.take(), render_job_id: asked.render_job_id.take() };
                CommitTarget::New { name, media_type: commit_media_type(&media_type, utf8)?, project: asked.project.take(), outcome: asked.outcome.take(), role }
            }
            Some(id) => {
                if asked.name.is_some() || asked.project.is_some() || asked.outcome.is_some() {
                    return Err(ToolError::new("invalid_arguments", "`name`, `project` and `outcome` are a new deliverable's: leave them out to commit to one there already (link an existing deliverable's outcome with `deliverable_register`)"));
                }
                if asked.role.is_some() || asked.parent_deliverable.is_some() || asked.render_job_id.is_some() {
                    return Err(ToolError::new("invalid_arguments", "`role`, `parent_deliverable` and `render_job_id` are a new deliverable's: promote one there already with `deliverable_promote`"));
                }
                let Loaded { deliverable } = Self::load(record, thread, &id).await?;
                // The call sent again (its node resending it after a
                // reconnect), its revision landed the first time: that
                // revision, before anything is checked against the head it
                // moved, or read, or kept again.
                for what in ["commit", "propose"] {
                    if let Some(output) = recorded(record, &command_id(thread, call, what)).await {
                        return Self::commit_answer(record, &deliverable, false, &output, None).await;
                    }
                }
                if deliverable.archived {
                    return Err(ToolError::new("archived", "the deliverable is archived"));
                }
                if let DeliverableSource::Provider { provider, .. } = &deliverable.source {
                    if let Some(refused) = published_only(&deliverable.source, &deliverable.media_type) {
                        return Err(refused);
                    }
                    return Err(ToolError::new("provider_document", format!("a {provider} document changes at its provider: sync it (`{}`), or edit its synced copy (`{PATCH}`, `{PROPOSE}`)", crate::deliverable_providers::SYNC)));
                }
                if let Some(given) = &asked.media_type {
                    if media_essence(given) != media_essence(&deliverable.media_type) {
                        return Err(ToolError::new("media_type_mismatch", format!("the deliverable is {}: its revisions are too (register another for {})", deliverable.media_type, given.trim())).with("media_type", &deliverable.media_type));
                    }
                }
                let parents = match (asked.parents.take(), &deliverable.head_revision) {
                    (Some(given), _) => {
                        let mut parents: Vec<DeliverableRevisionId> = Vec::new();
                        for parent in given {
                            if !parents.contains(&parent) {
                                parents.push(parent);
                            }
                        }
                        parents
                    }
                    // A commit over a head names it: one that names none
                    // would land over a change it never saw.
                    (None, Some(head)) if state == RevisionState::Committed => {
                        return Err(ToolError::new("parents_required", format!("the head is {head}: name the head you built on in `parents` to commit over it, or commit with `state: proposed`")).with("head_revision", head));
                    }
                    (None, head) => head.iter().cloned().collect(),
                };
                if state == RevisionState::Committed {
                    if let Some(head) = deliverable.head_revision.as_ref().filter(|_| parents.is_empty()) {
                        return Err(ToolError::new("parents_required", format!("the head is {head}: name the head you built on in `parents` to commit over it, or commit with `state: proposed`")).with("head_revision", head));
                    }
                    if let Some(head) = deliverable.head_revision.as_ref().filter(|head| !parents.contains(head)) {
                        return Err(ToolError::new("stale_revision", format!("the head is {head}, not one of `parents`: inspect it again and build on the head, or commit with `state: proposed`")).with("head_revision", head).with("parents", &parents));
                    }
                }
                CommitTarget::Existing { deliverable: Box::new(deliverable), parents }
            }
        };
        // What it holds in memory besides one copy of its own bytes: what it
        // reads of the file it lands on, and a kept file's next revision's
        // second copy as it is written (`write_back`).
        let (existing, copied) = match &target {
            CommitTarget::New { .. } => (0, false),
            CommitTarget::Existing { deliverable, .. } => (existing_read_most(self.bytes().as_ref(), deliverable, state), matches!(deliverable.source, DeliverableSource::Artifact { .. })),
        };
        let ends = match &target {
            CommitTarget::New { .. } => None,
            CommitTarget::Existing { deliverable, .. } => machine_due(deliverable, due),
        };
        // Its share is held until the commit is done, however it ends.
        let (bytes, _held) = match content {
            CommitContent::File(path) => {
                let (bytes, held) = read_by(ends, "`file_path`", self.commit_file(way, thread, &path, copied, existing, wait)).await?;
                (bytes, Some(held))
            }
            // Sent with the call, so here already: only what it reads beside
            // them waits.
            inline => {
                let bytes = match inline {
                    CommitContent::Text(text) => commit_text(text)?,
                    CommitContent::Base64(base64) => commit_base64(&base64)?,
                    CommitContent::File(_) => unreachable!("read above"),
                };
                let waits = tokio::time::Instant::now() + wait;
                let held = match existing {
                    0 => None,
                    existing => {
                        let room = self.commit_held.large(bytes.len() as u64 + existing, ends.map_or(waits, |due| waits.min(due.by))).await;
                        // One that came too late never waited for it.
                        Some(room.map_err(|busy| ends.filter(|due| due.spent).map_or(busy, |due| due.late("the wait for room", "")))?)
                    }
                };
                (bytes, held)
            }
        };
        // A revision holds at least one byte, whatever it lands on.
        if bytes.is_empty() {
            return Err(ToolError::new("invalid_arguments", "the content is empty: a revision holds at least one byte"));
        }
        match target {
            CommitTarget::New { name, media_type, project, outcome, role } => Box::pin(self.commit_new(way, thread, call, by_content, name, media_type, project, outcome, role, state, summary, bytes)).await,
            CommitTarget::Existing { deliverable, parents } => Box::pin(self.commit_to(way, thread, call, *deliverable, state, parents, summary, bytes, due)).await,
        }
    }

    /// A new deliverable: its bytes kept (the owner's, carried into a thread
    /// of work's own project, or else into the deliverable's once the record
    /// placed it), registered as that kept file
    /// (`deliverable.register`, as the thread: the record holds it to the
    /// projects the thread may register in), and its first revision
    /// committed (or proposed) as that file. A registration refused lets
    /// the kept bytes go; a first revision refused leaves the deliverable
    /// registered, with none yet, and says so.
    #[allow(clippy::too_many_arguments)]
    async fn commit_new(&self, way: &WayIn, thread: &ThreadId, call: &str, by_content: bool, name: String, media_type: String, project: Option<pill_proto::ProjectId>, outcome: Option<pill_proto::OutcomeId>, role: NewRole, state: RevisionState, summary: String, bytes: Vec<u8>) -> Result<Value, ToolError> {
        let actor = Actor::Thread { thread: thread.clone() };
        // A thread of work's is carried into its own project, the only one
        // the record places it in, so it may name it
        // (`WayIn::named_unusable`). Any other's is kept in no project yet:
        // carried into the one the record places it in, never one the
        // thread only named.
        let own = match way.sender_of(&actor).await {
            crate::attachments::Sender::Work(project) => project,
            _ => None,
        };
        let (sha256, byte_size) = (pill_proto::sha256_hex(&bytes), bytes.len());
        let call: Cow<'_, str> = if by_content { format!("{call}-{sha256}").into() } else { call.into() };
        let kept = keep_new_owned(way, bytes, &name, &media_type, own.as_ref()).await.map_err(bytes_error)?;
        let mut args = json!({ "name": name, "media_type": media_type, "source": { "kind": "artifact", "attachment": kept } });
        if let Some(project) = &project {
            args["project"] = json!(project);
        }
        if let Some(outcome) = &outcome {
            args["outcome"] = json!(outcome);
        }
        if let Some(role) = role.role {
            args["role"] = json!(role);
        }
        if let Some(parent) = &role.parent_deliverable {
            args["parent_deliverable"] = json!(parent);
        }
        if let Some(render) = &role.render_job_id {
            args["render_job_id"] = json!(render);
        }
        let register_id = command_id(thread, &call, "register");
        let registered = match Box::pin(way.send(actor.clone(), Some(register_id.clone()), "deliverable.register", args, Vec::new())).await {
            Ok(applied) => applied.output,
            // The call sent again: the deliverable it registered the first
            // time (this try's bytes are let go of below).
            Err(refused) => match replayed(&way.record, &refused, &register_id).await {
                Some(output) => output,
                None => {
                    forget_kept(way, &kept).await;
                    return Err(rejected(refused));
                }
            },
        };
        let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable: id, warning, .. } } = registered else {
            forget_kept(way, &kept).await;
            return Err(ToolError::new("internal", "the record answered the registration with something else"));
        };
        let Loaded { deliverable } = Self::load(&way.record, thread, &id).await?;
        // The call sent again: the deliverable it registered the first
        // time, with its own file; this one's bytes are let go of.
        let own = match &deliverable.source {
            DeliverableSource::Artifact { attachment } => attachment.clone(),
            _ => {
                forget_kept(way, &kept).await;
                return Err(ToolError::new("internal", "the registered deliverable is not a kept file"));
            }
        };
        // Made by this call, not one sent again.
        let created = own == kept;
        if !created {
            forget_kept(way, &kept).await;
        }
        if let Some(project) = deliverable.project.clone() {
            let (stores, attachment) = (stores_of(way), own.clone());
            let _ = tokio::task::spawn_blocking(move || crate::attachments::carry(&stores.uploads, &attachment, &project)).await;
        }
        let args = json!({
            "deliverable": deliverable.id,
            "state": state,
            "content_ref": { "kind": "attachment", "attachment": own },
            "sha256": sha256,
            "byte_size": byte_size,
            "summary": summary,
            "external_version": sha256,
        });
        let commit_id = command_id(thread, &call, "commit");
        let output = match Box::pin(way.send(actor, Some(commit_id.clone()), "deliverable.commit_revision", args, Vec::new())).await {
            Ok(applied) => applied.output,
            Err(refused) => match replayed(&way.record, &refused, &commit_id).await {
                Some(output) => output,
                None => {
                    return Err(rejected(refused)
                        .with("deliverable", &deliverable.id)
                        .with("hint", "the deliverable is registered with no revision yet: call `deliverable_commit` again naming it as `deliverable`"));
                }
            },
        };
        let mut answer = Self::commit_answer(&way.record, &deliverable, created, &output, None).await?;
        // What the registration warned of (its project near the most
        // deliverables it keeps), told here: the caller sees no other answer.
        if let Some(warning) = warning {
            answer["warnings"] = json!([warning]);
        }
        Ok(answer)
    }

    /// The next revision of a deliverable the thread sees, built on
    /// `parents`. A kept file's bytes are kept as a file of their own (the
    /// byte source's write-back). A machine's file is written only when
    /// committed, through the thread's own editing lease, compared and set
    /// against what the head says the file holds (or, with no head yet,
    /// what it holds now), then committed naming the head; a write refused
    /// is `write_refused`, nothing written. With no head yet and the bytes
    /// the file holds now, its first revision is the file as it is
    /// ([`Self::commit_unchanged`]): nothing written, wherever it lies.
    /// Proposed, or where it cannot be written from here (a person editing
    /// it, a machine that saves no files, nothing that says what the file
    /// holds), its bytes are kept on the hub as the revision's own snapshot
    /// and the file is never touched. Reading the file as it is now and
    /// staging the new bytes on its machine end by `due`, else it is
    /// `unavailable`, nothing written by this try ([`Due::late`]).
    #[allow(clippy::too_many_arguments)]
    async fn commit_to(&self, way: &WayIn, thread: &ThreadId, call: &str, deliverable: Deliverable, state: RevisionState, parents: Vec<DeliverableRevisionId>, summary: String, bytes: Vec<u8>, due: Due) -> Result<Value, ToolError> {
        let record = &way.record;
        let actor = Actor::Thread { thread: thread.clone() };
        let source = self.bytes();
        let sha256 = pill_proto::sha256_hex(&bytes);
        let head = deliverable.head_revision.clone();
        let expect_head = if state == RevisionState::Committed { head.clone() } else { None };
        // A machine's file, committed: written there first where it may be.
        if let (DeliverableSource::Node { node, path, .. }, RevisionState::Committed) = (&deliverable.source, state) {
            let lease = self.leases().active_human_lease(&deliverable.id).await;
            if let Some(lease) = lease {
                return Box::pin(self.propose_kept(way, thread, call, &deliverable, parents, summary, bytes, "active_human_lease", Some(lease))).await;
            }
            let writable = source.can_write(&deliverable);
            // What the file is known to hold: its own snapshot beneath the
            // head's chain; with no head yet, what it holds now.
            let (expected, held_before) = match &head {
                // No head yet: the file as it is now. The very bytes it
                // holds are its first revision as it is, nothing written;
                // other bytes are written where it may be, else proposed.
                None => {
                    let reader = reader_for(&actor, &deliverable.created_by);
                    let now = match tokio::time::timeout_at(due.by, source.read_source(&reader, &deliverable)).await.unwrap_or(Err(ByteSourceError::Late)) {
                        Ok(now) => now,
                        Err(_) if !writable => return Box::pin(self.propose_kept(way, thread, call, &deliverable, parents, summary, bytes, "source_not_writable", None)).await,
                        Err(err @ ByteSourceError::Late) => return Err(commit_write_error(err, due)),
                        Err(err) => return Err(read_error(err)),
                    };
                    if now == bytes {
                        let content_ref = RevisionContentRef::NodeSnapshot { node: node.clone(), path: path.clone(), snapshot_id: None };
                        return Box::pin(self.commit_unchanged(way, thread, call, &deliverable, None, content_ref, parents, summary, &sha256, bytes.len())).await;
                    }
                    if !writable {
                        return Box::pin(self.propose_kept(way, thread, call, &deliverable, parents, summary, bytes, "source_not_writable", None)).await;
                    }
                    (pill_proto::sha256_hex(&now), now)
                }
                Some(_) if !writable => return Box::pin(self.propose_kept(way, thread, call, &deliverable, parents, summary, bytes, "source_not_writable", None)).await,
                Some(head) => {
                    let root = chain_root(record, &deliverable, Self::revision(record, &deliverable.id, head).await?).await?;
                    let Some(expected) = own_snapshot_sha(&deliverable, &root).map(str::to_owned) else {
                        return Box::pin(self.propose_kept(way, thread, call, &deliverable, parents, summary, bytes, "source_not_writable", None)).await;
                    };
                    let held_before = if source.needs_undo_bytes() { self.revision_bytes(&actor, record, &deliverable, root, 0).await? } else { Vec::new() };
                    (expected, held_before)
                }
            };
            if Self::head_now(record, thread, &deliverable.id).await != head {
                let now = Self::head_now(record, thread, &deliverable.id).await;
                return Err(ToolError::new("stale_revision", "the head moved while the commit was made: inspect it again").with("head_revision", now));
            }
            let written = match source.write_back(&actor, &deliverable, &bytes, &expected, deliverable.external_version.as_deref(), due.by).await {
                Ok(written) => written,
                Err(ByteSourceError::WriteBackendUnavailable) => return Box::pin(self.propose_kept(way, thread, call, &deliverable, parents, summary, bytes, "source_not_writable", None)).await,
                Err(ByteSourceError::HumanLease(lease)) => return Box::pin(self.propose_kept(way, thread, call, &deliverable, parents, summary, bytes, "active_human_lease", Some(lease))).await,
                Err(ByteSourceError::Conflict { current_sha256, message }) => {
                    let now = Self::head_now(record, thread, &deliverable.id).await;
                    // Changed outside the record to the very bytes sent:
                    // they are the next revision as the file is, built on
                    // the head they were sent over.
                    if now == head && current_sha256.as_deref().is_some_and(|cur| cur.eq_ignore_ascii_case(&sha256)) {
                        source.remember_snapshot(&deliverable, &bytes);
                        let content_ref = RevisionContentRef::NodeSnapshot { node: node.clone(), path: path.clone(), snapshot_id: None };
                        return Box::pin(self.commit_unchanged(way, thread, call, &deliverable, head, content_ref, parents, summary, &sha256, bytes.len())).await;
                    }
                    let code = if now != head { "stale_revision" } else { "source_drift" };
                    return Err(ToolError::new(code, format!("{message}: nothing was written. Inspect it again; a change made outside the record is built on once it is committed")).with("head_revision", now).with("current_sha256", current_sha256));
                }
                Err(other) => return Err(commit_write_error(other, due)),
            };
            let args = json!({
                "deliverable": deliverable.id,
                "state": RevisionState::Committed,
                "expect_head": expect_head,
                "parents": parents,
                "content_ref": written.content_ref,
                "sha256": written.sha256,
                "byte_size": written.byte_size,
                "summary": saved_summary(&summary, written.replaced_snapshot.as_deref()),
                "external_version": written.external_version,
            });
            let output = self.commit_written(way, thread, &actor, source.as_ref(), &deliverable, command_id(thread, call, "commit"), args, &written, &held_before, head.as_ref()).await?;
            return Self::commit_answer(record, &deliverable, false, &output, None).await;
        }
        // A machine's file, proposed: kept on the hub, the file untouched.
        if matches!(deliverable.source, DeliverableSource::Node { .. }) {
            return Box::pin(self.propose_kept(way, thread, call, &deliverable, parents, summary, bytes, "proposed", None)).await;
        }
        // A kept file: its new bytes kept as a file of their own, the
        // revision's, whether committed or proposed. What puts the source
        // back if the revision is refused is read first, so nothing is
        // kept for a read that fails.
        let held_before = if source.needs_undo_bytes() {
            match &head {
                Some(head) => self.revision_bytes(&actor, record, &deliverable, Self::revision(record, &deliverable.id, head).await?, 0).await?,
                None => Vec::new(),
            }
        } else {
            Vec::new()
        };
        let written = source.write_back(&actor, &deliverable, &bytes, &sha256, None, due.by).await.map_err(|err| commit_write_error(err, due))?;
        let args = json!({
            "deliverable": deliverable.id,
            "state": state,
            "expect_head": expect_head,
            "parents": parents,
            "content_ref": written.content_ref,
            "sha256": written.sha256,
            "byte_size": written.byte_size,
            "summary": summary,
            "external_version": written.external_version,
        });
        let output = self.commit_written(way, thread, &actor, source.as_ref(), &deliverable, command_id(thread, call, "commit"), args, &written, &held_before, head.as_ref()).await?;
        Self::commit_answer(record, &deliverable, false, &output, None).await
    }

    /// A machine's file's revision, committed as the file is now (the
    /// bytes sent are the very ones it holds): nothing staged or written on
    /// the machine, so it lands wherever the file lies in the thread's
    /// reach, its write scope or not, under the caller's own summary. Built
    /// on `head`, none for its first: another that landed meanwhile is
    /// `stale_revision`, and the record holds it to that head again as it
    /// commits. Nothing to roll back either way.
    #[allow(clippy::too_many_arguments)]
    async fn commit_unchanged(&self, way: &WayIn, thread: &ThreadId, call: &str, deliverable: &Deliverable, head: Option<DeliverableRevisionId>, content_ref: RevisionContentRef, parents: Vec<DeliverableRevisionId>, summary: String, sha256: &str, byte_size: usize) -> Result<Value, ToolError> {
        let record = &way.record;
        let head_now = Self::head_now(record, thread, &deliverable.id).await;
        if head_now != head {
            return Err(ToolError::new("stale_revision", "the head moved while the commit was made: inspect it again").with("head_revision", head_now));
        }
        let args = json!({
            "deliverable": deliverable.id,
            "state": RevisionState::Committed,
            "expect_head": head,
            "parents": parents,
            "content_ref": content_ref,
            "sha256": sha256,
            "byte_size": byte_size,
            "summary": summary,
            "external_version": sha256,
        });
        let commit_id = command_id(thread, call, "commit");
        let output = match Box::pin(way.send(Actor::Thread { thread: thread.clone() }, Some(commit_id.clone()), "deliverable.commit_revision", args, Vec::new())).await {
            Ok(applied) => applied.output,
            Err(refused) => {
                if let Some(output) = replayed(record, &refused, &commit_id).await {
                    return Self::commit_answer(record, deliverable, false, &output, None).await;
                }
                if matches!(refused, Rejected::Failed { .. }) {
                    let id = commit_id.clone();
                    if let Ok(Some(output)) = record.read(move |store| store.recorded_output(&id)).await {
                        return Self::commit_answer(record, deliverable, false, &output, None).await;
                    }
                }
                return Err(match refused {
                    Rejected::Conflict { reason } => ToolError::new("stale_revision", reason).with("head_revision", Self::head_now(record, thread, &deliverable.id).await),
                    other => rejected(other),
                });
            }
        };
        Self::commit_answer(record, deliverable, false, &output, None).await
    }

    /// A machine's file's revision proposed from the bytes the thread sent,
    /// kept on the hub as the revision's own (carried into the
    /// deliverable's project): the file is never touched. Refused, the kept
    /// bytes are let go of. `reason` says why it was proposed.
    #[allow(clippy::too_many_arguments)]
    async fn propose_kept(&self, way: &WayIn, thread: &ThreadId, call: &str, deliverable: &Deliverable, parents: Vec<DeliverableRevisionId>, summary: String, bytes: Vec<u8>, reason: &'static str, lease: Option<ActiveHumanLease>) -> Result<Value, ToolError> {
        let (sha256, byte_size) = (pill_proto::sha256_hex(&bytes), bytes.len());
        let kept = keep_new_owned(way, bytes, &deliverable.name, &deliverable.media_type, deliverable.project.as_ref()).await.map_err(bytes_error)?;
        let args = json!({
            "deliverable": deliverable.id,
            "state": RevisionState::Proposed,
            "parents": parents,
            "content_ref": { "kind": "attachment", "attachment": kept },
            "sha256": sha256,
            "byte_size": byte_size,
            "summary": summary,
        });
        let propose_id = command_id(thread, call, "propose");
        let output = match Box::pin(way.send(Actor::Thread { thread: thread.clone() }, Some(propose_id.clone()), "deliverable.commit_revision", args, Vec::new())).await {
            Ok(applied) => applied.output,
            Err(refused) => {
                forget_kept(way, &kept).await;
                match replayed(&way.record, &refused, &propose_id).await {
                    Some(output) => output,
                    None => return Err(rejected(refused)),
                }
            }
        };
        Self::commit_answer(&way.record, deliverable, false, &output, Some((reason, lease))).await
    }

    /// A commit's answer from the record's output: the revision as the
    /// record keeps it.
    async fn commit_answer(record: &Record, deliverable: &Deliverable, created: bool, output: &Output, proposed: Option<(&'static str, Option<ActiveHumanLease>)>) -> Result<Value, ToolError> {
        let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, seq, state, head_revision, .. } } = output else {
            return Err(ToolError::new("internal", "the record answered the commit with something else"));
        };
        let row = Self::revision(record, &deliverable.id, revision).await?;
        let mut answer = json!({
            "outcome": state,
            "deliverable": deliverable.id,
            "created": created,
            "name": deliverable.name,
            "media_type": deliverable.media_type,
            "revision": revision,
            "seq": seq,
            "parents": row.parents,
            "head_revision": head_revision,
            "sha256": row.sha256,
            "byte_size": row.byte_size,
            "shown_inline": shown_inline(&deliverable.media_type, &deliverable.name),
            "next": COMMIT_NEXT,
        });
        // `outcome` is the revision's state (kept for callers): the
        // outcome it is linked to, if any, is `outcome_id`.
        if let Some(outcome) = &deliverable.outcome {
            answer["outcome_id"] = json!(outcome);
        }
        if *state == RevisionState::Proposed {
            // Left out, a pin shows the head: never this proposal.
            answer["next"] = json!(proposed_next(revision));
        }
        if let Some((reason, lease)) = proposed {
            answer["reason"] = json!(reason);
            if let Some(lease) = lease {
                answer["lease"] = json!({ "holder": lease.holder, "since": lease.since, "until": lease.until });
            }
        }
        Ok(answer)
    }
}

// --------------------------------------------------------- first revision

/// The summary of the first revision the hub commits for a deliverable
/// registered with none ([`ensure_initial_revisions`]).
pub const INITIAL_SUMMARY: &str = "Initial version";

/// How the command id of that first revision starts.
pub const INITIAL_COMMAND: &str = "deliverable-initial:";

/// Whether `event` is that first revision, the hub's own: the bytes as
/// registered, no change anyone made. Stale work and watched paths pass it
/// by, as they pass a registration.
pub fn is_initial_revision_event(event: &Event) -> bool {
    event.kind == EventKind::DeliverableRevisionCommitted && matches!(event.actor, Actor::Hub) && matches!(&event.cause, pill_proto::Cause::Command { id } if id.starts_with(INITIAL_COMMAND))
}

/// How long one command waits for the bytes of every first revision it
/// needs, all together: a note or a pin is on its device's ordered lane,
/// and a machine slow to answer never holds that lane longer. A read that
/// is not done by then is not given up: it goes on off the lane
/// ([`INITIAL_READ_MOST`]), and its revision lands when its bytes do.
pub const INITIAL_BUDGET: std::time::Duration = std::time::Duration::from_secs(4);

/// How long a first revision's read may go on once no command waits for
/// it any more: a large file from a machine on a slow link, read in pieces
/// (`files.read`), still gets its revision; a machine that never answers is
/// let go of in the end.
pub const INITIAL_READ_MOST: std::time::Duration = std::time::Duration::from_secs(600);

/// What a first revision's read came to: the head it gave, or why none.
type InitialOutcome = Result<Option<DeliverableRevisionId>, String>;

/// A first revision's read under way: when it began, and what it came to
/// once it is done (`None` until then).
struct InitialRead {
    began: tokio::time::Instant,
    done: tokio::sync::watch::Receiver<Option<InitialOutcome>>,
}

/// The first revisions being read now, by deliverable: one read for each,
/// however many commands ask for it. Taken out when the read is done,
/// whatever it came to: nothing is remembered of a read that failed, so the
/// next command tries again (a machine away fails at once, `node_file_on`).
fn initial_reads() -> &'static Mutex<HashMap<DeliverableId, InitialRead>> {
    static READS: std::sync::OnceLock<Mutex<HashMap<DeliverableId, InitialRead>>> = std::sync::OnceLock::new();
    READS.get_or_init(Default::default)
}

/// How many first revisions' reads run at once in one lane
/// ([`InitialReadLane`]): each holds up to a whole file (`BYTES_MOST`) in
/// memory, and a read cut short by a command's budget goes on unwatched. One
/// past these waits its turn, within its own [`INITIAL_READ_MOST`].
///
/// A turn is held for the read alone: once its bytes are in, the turn is
/// given back and the commit runs after it. So what a lane holds in memory
/// at most is this many reading, plus those committing (each a whole file,
/// briefly, as the record takes it).
const INITIAL_READS_PER_LANE: usize = 4;

/// Whose reads take turns together: one machine's files, or the hub's own
/// kept files. A machine that never answers fills its own lane alone, so
/// reads from another machine, or of the hub's own files, never wait behind
/// it past their budget.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum InitialReadLane {
    Machine(pill_proto::NodeId),
    Hub,
}

impl InitialReadLane {
    /// The lane a source's first read takes (a provider's document is
    /// never read for one: `ensure_initial_revision`).
    fn of(source: &DeliverableSource) -> InitialReadLane {
        match source {
            DeliverableSource::Node { node, .. } => InitialReadLane::Machine(node.clone()),
            DeliverableSource::Artifact { .. } | DeliverableSource::Provider { .. } => InitialReadLane::Hub,
        }
    }
}

/// Each lane's turns, made when a read first needs them. A lane nobody holds
/// or waits on (only this map has it) is let go of the next time one is
/// asked for, so a machine long gone keeps nothing here.
fn initial_read_turns(lane: &InitialReadLane) -> Arc<tokio::sync::Semaphore> {
    static LANES: std::sync::OnceLock<Mutex<HashMap<InitialReadLane, Arc<tokio::sync::Semaphore>>>> = std::sync::OnceLock::new();
    let mut lanes = LANES.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    lanes.retain(|_, turns| Arc::strong_count(turns) > 1);
    lanes.entry(lane.clone()).or_insert_with(|| Arc::new(tokio::sync::Semaphore::new(INITIAL_READS_PER_LANE))).clone()
}

/// A first revision's bytes, read as `actor` once its lane gives it a turn;
/// the turn is given back as soon as the read is done (or cut short).
async fn read_initial_bytes(source: &dyn DeliverableByteSource, actor: &Actor, deliverable: &Deliverable) -> Result<Vec<u8>, ByteSourceError> {
    let turns = initial_read_turns(&InitialReadLane::of(&deliverable.source));
    // The semaphore is never closed: a turn always comes.
    let _turn = turns.acquire_owned().await;
    source.read_source(actor, deliverable).await
}

/// Takes a read out of the reads under way however its task ends: done, or
/// stopped by a panic or a runtime going away, so a deliverable is never left
/// read forever. Only its own entry: one begun since is left.
struct InitialReadGuard {
    id: DeliverableId,
    began: tokio::time::Instant,
    armed: bool,
}

impl InitialReadGuard {
    fn release(&mut self) {
        if !std::mem::take(&mut self.armed) {
            return;
        }
        let mut reads = initial_reads().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if reads.get(&self.id).is_some_and(|read| read.began == self.began) {
            reads.remove(&self.id);
        }
    }
}

impl Drop for InitialReadGuard {
    fn drop(&mut self) {
        self.release();
    }
}

/// Whether a command finding a read under way since `began` waits for it,
/// at `now`: only while that read is younger than the budget. One that has
/// had a whole budget already is slow (a large file, a slow link): a
/// command waiting for it would only hold its lane, so it goes on without,
/// and the revision lands when the bytes do. Measured on the read itself,
/// never on what an earlier command had left of its own budget, so a file
/// that only got that command's leftover time is waited for as any other.
fn waits_for_read(began: tokio::time::Instant, now: tokio::time::Instant) -> bool {
    now.saturating_duration_since(began) < INITIAL_BUDGET
}

/// Until when a command whose own budget ends at `until` waits for a read
/// under way since `began`: its own budget's end, and never past the moment
/// that read has had a whole budget of its own ([`waits_for_read`]). The
/// command that began a read stamped it a little after its own budget
/// started (it first looked the deliverable up), so its wait ends a little
/// before the read is a budget old; one told again at once must not then
/// find the read young and wait a second whole budget for it. Capped by
/// the read's own budget, such a command waits no longer than that little
/// while, however the two were scheduled.
fn read_waited_until(began: tokio::time::Instant, until: tokio::time::Instant) -> tokio::time::Instant {
    until.min(began + INITIAL_BUDGET)
}

/// The first revision of each of `ids` (each as `ensure_initial_revision`
/// gives it), all read at once and waited for until `until` at most; what
/// each came to, in the order of `ids`. Whether a thread only reads is asked
/// once for the whole command (a pin names up to a dozen files), never once per file: a
/// thread that only reads (or that is not there) commits nothing, not even
/// through the hub, and every file is left as it is (`Ok(None)`).
pub async fn ensure_initial_revisions(way: &WayIn, actor: &Actor, ids: &[DeliverableId], until: tokio::time::Instant) -> Vec<Result<Option<DeliverableRevisionId>, String>> {
    if ids.is_empty() {
        return Vec::new();
    }
    if let Actor::Thread { thread } = actor {
        if thread_only_reads(&way.record, thread).await.unwrap_or(true) {
            return ids.iter().map(|_| Ok(None)).collect();
        }
    }
    futures_util::future::join_all(ids.iter().map(|id| ensure_initial_revision(way, actor, id, until))).await
}

/// A deliverable's head, its first revision committed now when it has none
/// yet: registered without one (as an agent registers what it delivers), a
/// note left on it or a pin of it would otherwise have no revision to name.
/// Never at registration itself: a caller that registers and then commits
/// its first revision (with its own summary) keeps revision 1 as its own.
///
/// Read as `actor`: a deliverable it may not see, and bytes it may not read,
/// are left as they are (`Ok(None)`), so this never tells more than the
/// command it runs for. The bytes are its source's as they are now (a
/// machine's file, a kept file; never a provider's document), hashed and
/// committed as the hub's own revision, so it wakes no thread as a person's
/// edit would. A thread that only reads gives none ([`ensure_initial_revisions`]
/// asks that once for all of a command's files). Another first revision
/// landing meanwhile is taken as the head. Best effort: a machine away, a file too large or gone leaves the
/// deliverable as it was, and the command goes on as before.
///
/// Waited for until `until` at most. A read not done by then goes on off
/// the command's lane and commits when its bytes come in; a command that
/// finds a read under way waits for that one (never a second read), and not
/// at all once it has had a whole budget ([`waits_for_read`]), nor past
/// the moment it has had one ([`read_waited_until`]). A command
/// that joins another's read takes the revision it gives: the hub's, of the
/// file as registered, which that other command made anyway.
async fn ensure_initial_revision(way: &WayIn, actor: &Actor, id: &DeliverableId, until: tokio::time::Instant) -> Result<Option<DeliverableRevisionId>, String> {
    let Some(deliverable) = deliverable_seen_by(way, actor, id).await? else { return Ok(None) };
    if deliverable.head_revision.is_some() || deliverable.archived {
        return Ok(deliverable.head_revision);
    }
    let content_ref = match &deliverable.source {
        DeliverableSource::Node { node, path, .. } => RevisionContentRef::NodeSnapshot { node: node.clone(), path: path.clone(), snapshot_id: None },
        DeliverableSource::Artifact { attachment } => RevisionContentRef::Attachment { attachment: attachment.clone() },
        DeliverableSource::Provider { .. } => return Ok(None),
    };
    let source: Arc<dyn DeliverableByteSource> = match way.deliverables.get() {
        Some(deliverables) => deliverables.bytes(),
        None => Arc::new(HubByteSource::new(way.me.get().cloned().unwrap_or_default())),
    };
    let now = tokio::time::Instant::now();
    let (began, mut done) = {
        let mut reads = initial_reads().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // A read whose task is gone without a word (its sender closed) is
        // no read under way: another begins.
        match reads.get(&deliverable.id).filter(|read| read.done.has_changed().is_ok()) {
            Some(read) => (read.began, read.done.clone()),
            None => {
                let (tell, done) = tokio::sync::watch::channel(None);
                reads.insert(deliverable.id.clone(), InitialRead { began: now, done: done.clone() });
                tokio::spawn(read_and_commit_initial(way.record.clone(), source, actor.clone(), deliverable, content_ref, tell, now));
                (now, done)
            }
        }
    };
    wait_for_initial_read(began, &mut done, until, now).await
}

/// What a command whose own budget ends at `until` hears, at `now`, of a
/// first read under way since `began` (`done` tells its outcome): nothing
/// at all once that read has had a whole budget ([`waits_for_read`]), and
/// never waited for past its own budget nor past the moment the read has
/// had one ([`read_waited_until`]).
async fn wait_for_initial_read(began: tokio::time::Instant, done: &mut tokio::sync::watch::Receiver<Option<InitialOutcome>>, until: tokio::time::Instant, now: tokio::time::Instant) -> InitialOutcome {
    if !waits_for_read(began, now) {
        return Err("its bytes are still being read: its first revision lands when they come in".into());
    }
    if until <= now {
        return Err("no time was left to wait for its bytes: its first revision lands when they come in".into());
    }
    // An exact deadline, never a span from `now`: a `now` taken a while
    // before this runs (or told earlier than it is) must not stretch the
    // wait past the read's own budget.
    let outcome = match tokio::time::timeout_at(read_waited_until(began, until), done.wait_for(Option::is_some)).await {
        Ok(Ok(outcome)) => outcome.clone().unwrap_or_else(|| Err("its read ended with no answer".into())),
        Ok(Err(_)) => Err("its read ended with no answer".into()),
        Err(_) => Err("its bytes were not read in time: its first revision lands when they come in".into()),
    };
    outcome
}

/// One first revision's read, off any command's lane: the bytes read as
/// `actor` (for at most [`INITIAL_READ_MOST`]), then committed as the
/// hub's own revision. What it came to is told to every command waiting,
/// once it is taken out of the reads under way.
async fn read_and_commit_initial(record: Record, source: Arc<dyn DeliverableByteSource>, actor: Actor, deliverable: Deliverable, content_ref: RevisionContentRef, tell: tokio::sync::watch::Sender<Option<InitialOutcome>>, began: tokio::time::Instant) {
    let mut guard = InitialReadGuard { id: deliverable.id.clone(), began, armed: true };
    let read = read_initial_bytes(source.as_ref(), &actor, &deliverable);
    let outcome = match tokio::time::timeout(INITIAL_READ_MOST, read).await {
        Ok(Ok(bytes)) => commit_initial(&record, &deliverable, content_ref, &bytes).await,
        Ok(Err(why)) => Err(format!("its bytes could not be read: {why}")),
        Err(_) => Err(format!("its bytes did not come in {} s", INITIAL_READ_MOST.as_secs())),
    };
    if let Err(why) = &outcome {
        eprintln!("pill-hub: {} got no first revision: {why}", deliverable.id);
    }
    // Out of the reads under way before anyone waiting hears: one told and
    // asking again finds the head, or begins afresh.
    guard.release();
    let _ = tell.send(Some(outcome));
}

/// `bytes`, committed as `deliverable`'s first revision, the hub's own.
async fn commit_initial(record: &Record, deliverable: &Deliverable, content_ref: RevisionContentRef, bytes: &[u8]) -> InitialOutcome {
    let sha256 = pill_proto::sha256_hex(bytes);
    let command = pill_proto::DeliverableCommitRevision {
        deliverable: deliverable.id.clone(),
        state: Some(RevisionState::Committed),
        parents: None,
        content_ref,
        sha256: sha256.clone(),
        byte_size: bytes.len() as u64,
        summary: INITIAL_SUMMARY.to_owned(),
        change_set_summary: None,
        expect_head: None,
        external_version: None,
        hold_wake: false,
    };
    // One id for the same bytes: two callers racing commit it once, the
    // second answered by the first's revision.
    let envelope = pill_proto::Envelope::new(format!("{INITIAL_COMMAND}{}:{sha256}", deliverable.id), Actor::Hub, pill_proto::Command::DeliverableCommitRevision(command));
    match record.apply(envelope).await {
        Ok(applied) => match applied.output {
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { head_revision: Some(head), .. } } => Ok(Some(head)),
            _ => Ok(head_of(record, &deliverable.id).await),
        },
        // Another first revision landed meanwhile (or the bytes changed
        // under one told again): the head as it is now.
        Err(refused) => match head_of(record, &deliverable.id).await {
            Some(head) => Ok(Some(head)),
            None => Err(format!("its first revision was refused: {refused}")),
        },
    }
}

/// The deliverable `id`, when `actor` may see it (the record's own
/// `deliverables.get`, as it); else none. One file's rows, by their keys:
/// on the fast readers, so a note left or a pin made never waits behind
/// the shared queue's long reads.
async fn deliverable_seen_by(way: &WayIn, actor: &Actor, id: &DeliverableId) -> Result<Option<Deliverable>, String> {
    let (actor, id) = (actor.clone(), id.clone());
    way.record
        .read_fast(move |store| {
            if store.deliverables_read(&actor, "deliverables.get", json!({ "deliverable": id })).is_err() {
                return Ok(None);
            }
            store.find::<Deliverable>(id.as_str())
        })
        .await
        .map_err(|err| err.to_string())
}

/// The kept file the deliverable `id` is, where whoever registered it hands
/// it to `actor` ([`reader_for`], [`named_by`]): the member's or the hub's
/// deliverable, which `actor` sees. A thread commits it as a revision though
/// it was never carried to it, as it reads it. None for any other
/// deliverable, one it does not see among them.
pub(crate) fn file_handed<'a>(way: &'a WayIn, actor: &'a Actor, id: &'a DeliverableId) -> OnHeap<'a, Result<Option<pill_proto::AttachmentId>, String>> {
    Box::pin(async move {
        let seen = deliverable_seen_by(way, actor, id).await?;
        Ok(seen.filter(|seen| reader_for(actor, &seen.created_by) == Actor::Hub).and_then(|seen| match seen.source {
            DeliverableSource::Artifact { attachment } => Some(attachment),
            _ => None,
        }))
    })
}

/// The deliverable's head as the record has it now: its row by its key,
/// on the fast readers.
async fn head_of(record: &Record, id: &DeliverableId) -> Option<DeliverableRevisionId> {
    let id = id.clone();
    record.read_fast(move |store| store.find::<Deliverable>(id.as_str())).await.ok().flatten().and_then(|row| row.head_revision)
}

/// A commit that names no head it built on (`expect_head`, `parents`),
/// sent by a caller that read the deliverable before the hub gave it its
/// first revision ([`ensure_initial_revisions`]): taken as building on that
/// first revision, which only holds the bytes it was registered with, and
/// never on anything a person or agent committed since. The same commit
/// told again after it landed (its `command_id`, as the record logged it)
/// names the same first revision whatever landed since, so the record
/// answers it as before rather than refusing a changed command under a used
/// id. Anything else is left as sent.
pub async fn build_on_initial_revision(way: &WayIn, command_id: &str, actor: &Actor, command: &mut pill_proto::Command) {
    let pill_proto::Command::DeliverableCommitRevision(commit) = command else { return };
    if commit.expect_head.is_some() || commit.parents.is_some() || commit.state.is_some_and(|state| state != RevisionState::Committed) {
        return;
    }
    let (id, by, sha256, command_id) = (commit.deliverable.clone(), actor.clone(), commit.sha256.trim().to_ascii_lowercase(), command_id.to_owned());
    let initial = way
        .record
        .read(move |store| {
            let is_initial = |row: &DeliverableRevision| row.seq == 1 && row.actor == Actor::Hub && row.summary == INITIAL_SUMMARY;
            let Some(deliverable) = store.find::<Deliverable>(id.as_str())? else { return Ok(None) };
            let Some(head) = deliverable.head_revision.as_ref() else { return Ok(None) };
            let Some(head) = store.find::<DeliverableRevision>(head.as_str())? else { return Ok(None) };
            if is_initial(&head) {
                return Ok(Some(head.id));
            }
            // This very commit, landed on the first already: told again
            // (a retry, a shim's resend), however many revisions came since.
            let Some(Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } }) = store.recorded_output(&command_id)? else { return Ok(None) };
            let Some(made) = store.find::<DeliverableRevision>(revision.as_str())?.filter(|row| row.deliverable == id && row.actor == by && row.sha256 == sha256) else { return Ok(None) };
            let Some(parent) = made.parents.first() else { return Ok(None) };
            Ok(store.find::<DeliverableRevision>(parent.as_str())?.filter(is_initial).map(|first| first.id))
        })
        .await
        .ok()
        .flatten();
    if let Some(initial) = initial {
        commit.expect_head = Some(initial);
    }
}

/// The deliverables a command pins on a notice or an ask: a pin's, or
/// those an ask is raised or a notice posted with. None for any other.
fn pinned_by(command: &pill_proto::Command) -> &[DeliverableRefBlock] {
    match command {
        pill_proto::Command::DeliverablePinRefs(pin) if pin.notice.is_some() != pin.ask.is_some() => &pin.deliverables,
        pill_proto::Command::AskRaise(raise) => &raise.deliverables,
        pill_proto::Command::NoticePost(post) => &post.deliverables,
        _ => &[],
    }
}

/// The deliverables a command names with no revision of their own, each of
/// which may need its first ([`ensure_initial_revisions`]) before the record
/// takes it: a note left on the head, a pin of the head (`deliverable.pin`,
/// or an ask raised or a notice posted with it). None for a command
/// the record refuses on its face (a note whose words it would not keep (none,
/// too long, a NUL) or with no anchor, a draft
/// naming a thread; a pin of more than it holds, or of one twice). Neither
/// is a setting, so none waits on the member's yes first.
pub fn needing_initial_revision(command: &pill_proto::Command) -> Vec<DeliverableId> {
    match command {
        pill_proto::Command::DeliverableNoteAdd(add) if add.revision.is_none() => {
            if pill_proto::note_words(&add.body, !add.files.is_empty() || !add.refs.is_empty()).is_err() || add.selector.check().is_err() || (!add.send && add.thread.is_some()) {
                return Vec::new();
            }
            vec![add.deliverable.clone()]
        }
        command => {
            let pinned = pinned_by(command);
            if pinned.len() > pill_proto::DELIVERABLE_REFS_MOST {
                return Vec::new();
            }
            let mut seen: Vec<&DeliverableId> = Vec::new();
            for block in pinned {
                if seen.contains(&&block.deliverable) || block.check().is_err() {
                    return Vec::new();
                }
                seen.push(&block.deliverable);
            }
            pinned.iter().filter(|block| block.revision.is_none()).map(|block| block.deliverable.clone()).collect()
        }
    }
}

/// [`needing_initial_revision`], less what the record would refuse the
/// command for before it reads a revision, as far as it is cheap to tell
/// from the rows alone:
/// - a note sent to a thread named that is not there, or of another
///   project than the file's (`thread_told`);
/// - a pin's notice or ask that is not there, not the caller's to pin on
///   (whoever posted or raised it, or a member), an ask no longer open, a
///   file of another project than its subject's or one the caller may not
///   see (each file pinned, not only those needing a revision), or a
///   `compare_from` that is no revision of its file; the same for the files
///   an ask is raised or a notice posted with, of the project the record
///   will hold them to: a notice's named one, its poster's, or its thread's.
///
/// What is left to the record alone (a thread across a sealed wall, the
/// notes and drafts caps, which a file with no revision yet holds no notes
/// against) may still read its bytes and commit its first revision for a
/// command then refused: that revision is the file as registered, and the
/// hub's own, so it tells no thread anything.
///
/// A file that has its first revision already, or is archived, or is not
/// there, wants none ([`ensure_initial_revisions`] would make none): left
/// out before anything else is weighed, so a note on a file with a head
/// (nearly every one) is one look-up by its key. Every row here is read by
/// its key, on the fast readers: a note or pin never waits behind the
/// shared queue's long reads.
pub async fn initial_revisions_wanted(way: &WayIn, actor: &Actor, command: &pill_proto::Command) -> Vec<DeliverableId> {
    initial_revisions_wanted_in(&way.record, actor, command).await
}

/// [`initial_revisions_wanted`], from the record alone.
async fn initial_revisions_wanted_in(record: &Record, actor: &Actor, command: &pill_proto::Command) -> Vec<DeliverableId> {
    let ids = needing_initial_revision(command);
    if ids.is_empty() {
        return ids;
    }
    let (command, actor) = (command.clone(), actor.clone());
    record
        .read_fast(move |store| {
            let ids = headless(store, ids)?;
            if ids.is_empty() {
                return Ok(ids);
            }
            let member = matches!(actor, Actor::Member { .. } | Actor::Hub);
            let thread_project = |thread: Option<&ThreadId>| -> Result<Option<pill_proto::ProjectId>, pill_record::StoreError> {
                Ok(match thread {
                    Some(thread) => store.find::<Thread>(thread.as_str())?.and_then(|t| t.project),
                    None => None,
                })
            };
            let project = match &command {
                pill_proto::Command::DeliverableNoteAdd(add) => {
                    let Some(thread) = add.thread.as_ref().filter(|_| add.send) else { return Ok(ids) };
                    let Some(file) = store.find::<Deliverable>(add.deliverable.as_str())? else { return Ok(Vec::new()) };
                    return Ok(match store.find::<Thread>(thread.as_str())? {
                        Some(found) if found.project == file.project => ids,
                        _ => Vec::new(),
                    });
                }
                pill_proto::Command::DeliverablePinRefs(pin) => match (&pin.notice, &pin.ask) {
                    (Some(notice), None) => {
                        let Some(found) = store.find::<pill_proto::Notice>(notice.as_str())? else { return Ok(Vec::new()) };
                        if !member && found.from != actor {
                            return Ok(Vec::new());
                        }
                        match &found.project {
                            // A helper's own files on its own plain notice
                            // take it out of the project over it.
                            Some(_) if store.notice_pin_leaves_project(&actor, &found, &pin.deliverables)? => None,
                            Some(project) => Some(project.clone()),
                            None => thread_project(found.thread.as_ref())?,
                        }
                    }
                    (None, Some(ask)) => {
                        let Some(found) = store.find::<pill_proto::Ask>(ask.as_str())? else { return Ok(Vec::new()) };
                        let asker = found.raised.by == actor || (found.thread.is_some() && found.thread.as_ref() == actor.thread());
                        if (!member && !asker) || found.state != pill_proto::AskState::Open {
                            return Ok(Vec::new());
                        }
                        found.project
                    }
                    _ => return Ok(Vec::new()),
                },
                // The project its deliverables will be of, as the record
                // reads it (`notice_post`): the one named, else its
                // poster's own (never one over a helper outside projects),
                // else the project of the thread it is about.
                pill_proto::Command::NoticePost(post) => match (&post.project, &thread_project(actor.thread())?) {
                    (Some(project), _) | (None, Some(project)) => Some(project.clone()),
                    (None, None) => thread_project(post.thread.as_ref())?,
                },
                // Its item's, else its thread's (the caller, left out), else
                // the one the hub names.
                pill_proto::Command::AskRaise(raise) => {
                    let items = match &raise.item {
                        Some(item) => store.find::<pill_proto::Item>(item.as_str())?.and_then(|item| item.project),
                        None => None,
                    };
                    match (items, raise.thread.as_ref().or(actor.thread())) {
                        (Some(project), _) => Some(project),
                        (None, Some(thread)) => thread_project(Some(thread))?,
                        (None, None) => raise.project.clone(),
                    }
                }
                _ => return Ok(ids),
            };
            for block in pinned_by(&command) {
                match store.find::<Deliverable>(block.deliverable.as_str())? {
                    Some(found) if found.project == project => {}
                    _ => return Ok(Vec::new()),
                }
                if store.deliverables_read(&actor, "deliverables.get", json!({ "deliverable": block.deliverable })).is_err() {
                    return Ok(Vec::new());
                }
                if let Some(from) = &block.compare_from {
                    match store.find::<DeliverableRevision>(from.as_str())? {
                        Some(found) if found.deliverable == block.deliverable => {}
                        _ => return Ok(Vec::new()),
                    }
                }
            }
            Ok(ids)
        })
        .await
        .unwrap_or_default()
}

/// Of `ids`, the deliverables with no revision yet that are not archived:
/// those [`ensure_initial_revision`] would give a first. One not there, one
/// with a head or one archived wants none. Each by its key.
fn headless(store: &pill_record::SqliteStore, ids: Vec<DeliverableId>) -> Result<Vec<DeliverableId>, pill_record::StoreError> {
    let mut wanted = Vec::with_capacity(ids.len());
    for id in ids {
        if store.find::<Deliverable>(id.as_str())?.is_some_and(|file| file.head_revision.is_none() && !file.archived) {
            wanted.push(id);
        }
    }
    Ok(wanted)
}

/// Whether `thread` only reads (its role's reading, or a contact's
/// conversation): it edits, proposes, links and syncs nothing. A thread
/// not there is `not_found`. Its row, its role's and its helper parents'
/// (`runner::context::reads_only_of`), each by its key: on the fast
/// readers, so a note or pin told again at once never waits behind the
/// shared queue's long reads past its budget ([`INITIAL_BUDGET`]).
pub(crate) async fn thread_only_reads(record: &Record, thread: &ThreadId) -> Result<bool, ToolError> {
    let id = thread.clone();
    let reads_only = record
        .read_fast(move |store| match store.find::<Thread>(id.as_str())? {
            Some(row) => Ok(Some(crate::runner::reads_only_of(store, &row)? || row.assistant.as_ref().is_some_and(|tag| tag.contact_tier != pill_proto::Tier::Owner))),
            None => Ok(None),
        })
        .await
        .map_err(|err| ToolError::new("record_unread", err.to_string()))?;
    reads_only.ok_or_else(|| ToolError::new("not_found", format!("thread {thread} is not there")))
}

/// A provider's document with no copy in Pill yet: what to do instead.
fn snapshot_required(provider: &str) -> ToolError {
    let error = ToolError::new("snapshot_required", crate::deliverable_providers::no_copy_hint(provider));
    if provider == crate::deliverable_providers::google_workspace::ID {
        error.with("hint_tool", crate::deliverable_providers::SYNC)
    } else {
        error
    }
}

/// A committed write's summary: the agent's, shortened where it must be so
/// the note of the version it replaced (kept on the machine, found again
/// by its id) always fits within a revision's summary.
fn saved_summary(summary: &str, replaced: Option<&str>) -> String {
    let Some(snapshot) = replaced else { return summary.to_owned() };
    let note = format!(" (the version it replaced is kept on the machine as {snapshot})");
    let room = pill_proto::REVISION_SUMMARY_MOST.saturating_sub(note.chars().count());
    let kept = if summary.chars().count() <= room {
        summary.to_owned()
    } else {
        let mut cut: String = summary.chars().take(room.saturating_sub(1)).collect();
        cut.truncate(cut.trim_end().len());
        cut.push('…');
        cut
    };
    pill_proto::revision_summary(&format!("{kept}{note}")).unwrap_or_else(|_| summary.to_owned())
}

/// Runs OOXML work on a blocking thread once one of `heavy`'s permits is
/// free. The permit goes with the work, so a call given up on still holds
/// it until the work ends.
async fn heavy_on<T: Send + 'static>(heavy: &Arc<tokio::sync::Semaphore>, work: impl FnOnce() -> T + Send + 'static) -> Result<T, ToolError> {
    let permit = heavy.clone().acquire_owned().await.map_err(|_| ToolError::new("unavailable", "the hub is stopping"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
    .map_err(|err| ToolError::new("internal", format!("the package's work stopped: {err}")))
}

/// A revision's bytes: read by its content reference from `source`, or
/// its parent's with its inline patch applied (on a blocking thread, under
/// one of `heavy`'s permits); checked against its SHA-256.
///
/// An inline patch says its format ([`PATCH_FORMAT`]) and its base,
/// which must be among the revision's parents: anything else is
/// refused rather than replayed on the wrong bytes.
///
/// Read as `actor`, each stored revision's bytes as [`reader_for`] says:
/// the deliverable's file as whoever registered it hands it on, a kept
/// file as whoever committed its revision does. One the reader may not
/// read is `read_refused`, saying nothing of the bytes.
#[allow(clippy::too_many_arguments)]
fn revision_bytes_from<'a>(source: &'a dyn DeliverableByteSource, heavy: &'a Arc<tokio::sync::Semaphore>, actor: &'a Actor, record: &'a Record, deliverable: &'a Deliverable, revision: DeliverableRevision, depth: usize) -> BoxFut<'a, Result<Vec<u8>, ToolError>> {
    Box::pin(async move { replay_from(source, heavy, actor, record, deliverable, revision, depth, false).await.map(|replayed| replayed.bytes) })
}

/// A revision's bytes, and the stored revision its chain of inline patches
/// rests on (itself, when it is stored).
struct Replayed {
    bytes: Vec<u8>,
    root: DeliverableRevision,
    /// The root's own bytes (checked against its hash as they were read),
    /// when asked for and the revision is not itself the root.
    root_bytes: Option<Vec<u8>>,
}

/// The revision an inline patch was made against (its base, among its
/// parents) and the patch as it says it.
fn inline_base(revision: &DeliverableRevision, patch_json: &str) -> Result<(DeliverableRevisionId, Value), ToolError> {
    let unreadable = |why: String| ToolError::new("bytes_unavailable", format!("revision {}'s inline patch {why}", revision.id));
    let spec: Value = serde_json::from_str(patch_json).map_err(|err| unreadable(format!("is not JSON: {err}")))?;
    if spec["format"] != PATCH_FORMAT {
        return Err(unreadable(format!("is not `{PATCH_FORMAT}`")));
    }
    let parent = match spec.get("base_revision").filter(|base| !base.is_null()) {
        Some(base) => base.as_str().and_then(|id| DeliverableRevisionId::parse(id).ok()).ok_or_else(|| unreadable("names no revision as its base".into()))?,
        None => revision.parents.first().cloned().ok_or_else(|| unreadable("names no base".into()))?,
    };
    if !revision.parents.contains(&parent) {
        return Err(unreadable(format!("is against {parent}, which is not among its parents")));
    }
    Ok((parent, spec))
}

/// The stored revision a chain of inline patches rests on, followed back
/// at most [`PATCH_CHAIN_MOST`] deep without replaying it.
async fn chain_root(record: &Record, deliverable: &Deliverable, mut revision: DeliverableRevision) -> Result<DeliverableRevision, ToolError> {
    for _ in 0..=PATCH_CHAIN_MOST {
        let RevisionContentRef::InlinePatch { patch_json } = &revision.content_ref else { return Ok(revision) };
        let (parent, _) = inline_base(&revision, patch_json)?;
        revision = Deliverables::revision(record, &deliverable.id, &parent).await?;
    }
    Err(ToolError::new("bytes_unavailable", format!("revision {} is more than {PATCH_CHAIN_MOST} inline patches from stored bytes", revision.id)))
}

/// The hash a machine's file is known to hold beneath `root`: the root's,
/// when it is a snapshot of the deliverable's own file (its bytes read
/// from there and checked against it). None for any other root, or a
/// deliverable that is not a machine's file.
fn own_snapshot_sha<'r>(deliverable: &Deliverable, root: &'r DeliverableRevision) -> Option<&'r str> {
    match (&deliverable.source, &root.content_ref) {
        (DeliverableSource::Node { node, path, .. }, RevisionContentRef::NodeSnapshot { node: at, path: named, .. }) if node == at && path.trim() == named.trim() => Some(root.sha256.as_str()),
        _ => None,
    }
}

/// Why a save of a deliverable's file was not made.
fn save_refused(why: String) -> ToolError {
    ToolError::new("save_refused", why)
}

/// Whether `thread` may be told to save a file into its folder: one that
/// only reads is refused every save ([`crate::tools::reads_only_refused`]),
/// and so is one in an Isolated VM, whose folder no save reaches
/// ([`crate::file_write::runs_in_vm`], as `crate::file_save` holds it), so
/// neither is ever pointed to one. Nor is one the record cannot be asked
/// about, or no longer has. A cloud sandbox's thread saves into its folder
/// there.
pub(crate) async fn may_save(record: &Record, thread: &ThreadId) -> bool {
    let id = thread.clone();
    let refused = record
        .read_fast(move |store| match store.find::<pill_proto::Thread>(id.as_str())? {
            Some(row) => Ok(crate::runner::reads_only_of(store, &row)? || crate::file_write::runs_in_vm(store, &row)?),
            None => Ok(true),
        })
        .await;
    matches!(refused, Ok(false))
}

/// A deliverable's file is larger than a save takes.
fn over_a_save() -> ToolError {
    ToolError::new("too_large", format!("its file is over {} MiB", crate::file_save::SAVE_FILE_MOST >> 20))
}

/// A kept file opened for a save to read a chunk at a time
/// (`crate::file_save::Source::kept`): never one over what a save takes.
async fn kept_source(kept: KeptFile) -> Result<crate::file_save::Source<'static>, ToolError> {
    if kept.size > crate::file_save::SAVE_FILE_MOST {
        return Err(over_a_save());
    }
    crate::file_save::Source::kept(kept.uploads, kept.path).await.map_err(|why| ToolError::new("bytes_unavailable", why))
}

/// Who named a stored revision's bytes, for [`reader_for`]: a kept file
/// is read as whoever named it, the revision's committer, but the
/// deliverable's own source as whoever registered it (a thread committing
/// a member's artifact as its first revision reads it back as the member
/// named it); a machine's file as whoever registered the deliverable.
fn named_by<'d>(deliverable: &'d Deliverable, revision: &'d DeliverableRevision) -> &'d Actor {
    match (&revision.content_ref, &deliverable.source) {
        (RevisionContentRef::Attachment { attachment }, DeliverableSource::Artifact { attachment: own }) if attachment == own => &deliverable.created_by,
        (RevisionContentRef::Attachment { .. }, _) => &revision.actor,
        _ => &deliverable.created_by,
    }
}

/// [`revision_bytes_from`], with the stored revision the chain rests on
/// and, when `keep_root`, that revision's bytes too.
#[allow(clippy::too_many_arguments)]
fn replay_from<'a>(source: &'a dyn DeliverableByteSource, heavy: &'a Arc<tokio::sync::Semaphore>, actor: &'a Actor, record: &'a Record, deliverable: &'a Deliverable, revision: DeliverableRevision, depth: usize, keep_root: bool) -> BoxFut<'a, Result<Replayed, ToolError>> {
    Box::pin(async move {
        if depth > PATCH_CHAIN_MOST {
            return Err(ToolError::new("bytes_unavailable", format!("revision {} is more than {PATCH_CHAIN_MOST} inline patches from stored bytes", revision.id)));
        }
        let (bytes, root, root_bytes) = match &revision.content_ref {
            RevisionContentRef::InlinePatch { patch_json } => {
                let (parent, spec) = inline_base(&revision, patch_json)?;
                let patches: Vec<OfficePatch> = crate::tool_args::from_args(spec["patches"].clone())
                    .map_err(|err| ToolError::new("bytes_unavailable", format!("revision {}'s inline patch holds no `{PATCH_FORMAT}` patches: {err}", revision.id)))?;
                let parent = Deliverables::revision(record, &deliverable.id, &parent).await?;
                let Replayed { bytes: base, root, root_bytes } = replay_from(source, heavy, actor, record, deliverable, parent, depth + 1, keep_root).await?;
                let root_bytes = if keep_root { Some(root_bytes.unwrap_or_else(|| base.clone())) } else { None };
                let id = revision.id.clone();
                let made = heavy_on(heavy, move || pill_office::apply_patches_with_limits(&base, &patches, &PackageLimits::default()))
                    .await?
                    .map_err(|err| ToolError::new("bytes_unavailable", format!("revision {id}'s inline patch no longer applies: {}", clipped_plain(&err.to_string()))))?
                    .bytes;
                if made.len() as u64 > BYTES_MOST {
                    return Err(ToolError::new("too_large", format!("revision {}'s bytes are over {BYTES_MOST} bytes", revision.id)));
                }
                (made, Some(root), root_bytes)
            }
            other => {
                (source.read_content(&reader_for(actor, named_by(deliverable, &revision)), deliverable, other).await.map_err(read_error)?, None, None)
            }
        };
        let mut bytes = bytes;
        let sha = pill_proto::sha256_hex(&bytes);
        if sha != revision.sha256 {
            let is_head = deliverable.head_revision.as_ref() == Some(&revision.id);
            if !is_head && matches!(revision.content_ref, RevisionContentRef::NodeSnapshot { .. }) {
                if let Some(cached) = source.read_snapshot(deliverable, &revision.sha256) {
                    if pill_proto::sha256_hex(&cached) == revision.sha256 {
                        bytes = cached;
                    }
                }
            }
        }
        let sha = pill_proto::sha256_hex(&bytes);
        if sha != revision.sha256 {
            // A past revision's snapshot the hub cannot read is
            // unavailable; the head's file changed is drift, snapshot or
            // not (there is no later revision to compare against).
            let is_head = deliverable.head_revision.as_ref() == Some(&revision.id);
            let error = match &revision.content_ref {
                RevisionContentRef::NodeSnapshot { snapshot_id: Some(_), .. } if !is_head => {
                    ToolError::new("snapshot_unavailable", format!("revision {}'s snapshot cannot be read from the hub, and its file has changed since: compare against a later revision", revision.id))
                }
                _ => ToolError::new(
                    "source_drift",
                    format!("the file no longer holds revision {}: it was changed since and that change is not a revision yet. Nothing is built on it until it is committed (by the person or editor that saved it); inspect it again then", revision.id),
                ),
            };
            // The record's own hash alone: never what the file holds now.
            return Err(error.with("revision", revision.id).with("expected_sha256", revision.sha256));
        }
        let root = root.unwrap_or_else(|| revision.clone());
        Ok(Replayed { bytes, root, root_bytes })
    })
}

/// A package that could not be read, under `code`: the reason as
/// [`clipped_plain`] cuts it, as it may quote an entry's name of any length.
fn package_error(code: &'static str, err: &pill_office::OfficeError) -> ToolError {
    ToolError::new(code, clipped_plain(&err.to_string()))
}

/// What a package holds: its audit and, unless it is protected, its
/// structure, and the cells asked for in a workbook; a workbook's
/// recalculation metadata. Read once under the large-file limits and kept
/// in `cache` by its content as `revision`'s (or, where
/// `allow_live_cache`, as the bytes' own), read back from there when the
/// same bytes were inspected before ([`crate::office_accel::inspect_cached`]).
/// Blocking work.
fn inspect_package(cache: Option<Arc<crate::derived_assets::DerivedAssetCache>>, revision: Option<String>, allow_live_cache: bool, bytes: &[u8], sheet: Option<SheetSelector>, range: Option<&str>) -> Result<Inspected, ToolError> {
    let unreadable = |err| package_error("unreadable_package", &err);
    let crate::office_accel::CachedInspection { inspection, cache_hit } = crate::office_accel::inspect_cached(cache.as_deref(), revision.as_deref(), allow_live_cache, bytes).map_err(unreadable)?;
    // Previews a ticket streams (`derived_asset`): only of a committed
    // revision, and only where one may be drawn.
    let thumbnails: Vec<Value> = match (&cache, revision.as_deref()) {
        (Some(_), Some(revision)) => crate::office_accel::listed_previews(&inspection).into_iter().map(|asset_key| json!({ "revision": revision, "asset_key": asset_key })).collect(),
        _ => Vec::new(),
    };
    let acceleration = json!({ "cached": cache_hit, "large_file_mode": inspection.large_file_mode, "derived_thumbnails": thumbnails });
    let audit = inspection.audit;
    if audit.is_protected() {
        return Ok(Inspected { audit, summary: Value::Null, range: None, recalc: None, acceleration, summary_unavailable: None });
    }
    let recalc = inspection.recalc.as_ref().map(|recalc| serde_json::to_value(recalc).unwrap_or(Value::Null));
    let summary = match audit.kind {
        OfficeKind::Xlsx => serde_json::to_value(&inspection.workbook),
        OfficeKind::Docx => serde_json::to_value(&inspection.document),
        OfficeKind::Pptx => serde_json::to_value(&inspection.deck),
        _ => Ok(Value::Null),
    }
    .unwrap_or(Value::Null);
    let cells = match range {
        Some(range) if audit.kind == OfficeKind::Xlsx => {
            let read = pill_office::read_range_with_limits(bytes, &sheet.unwrap_or(SheetSelector::Index(0)), range, RANGE_CELLS_MOST, &PackageLimits::large_file()).map_err(|err| match err {
                // The sheet itself is past what is read: not the call's fault.
                pill_office::OfficeError::XmlTooLarge { .. } => package_error("unreadable_package", &err),
                err => ToolError::new("invalid_arguments", format!("`range`: {}", clipped_plain(&err.to_string()))),
            })?;
            Some(serde_json::to_value(read).unwrap_or(Value::Null))
        }
        _ => None,
    };
    Ok(Inspected { audit, summary, range: cells, recalc, acceleration, summary_unavailable: inspection.summary_unavailable.map(|why| clipped_plain(&why)) })
}

const UTF_8: &str = "utf-8";

/// A file's text and its encoding: UTF-8, or UTF-16 by its byte order mark.
/// `None` for anything else.
fn text_of(bytes: &[u8]) -> Option<(Cow<'_, str>, &'static str)> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Some((Cow::Borrowed(text), UTF_8)),
        Err(_) => pill_files::sniff::utf16_text(bytes).map(|(text, encoding)| (Cow::Owned(text), encoding)),
    }
}

/// Two revisions' bytes compared: a semantic change set for two Office
/// packages, changed lines for text, sizes for anything else. Blocking work.
fn compare(before: &[u8], after: &[u8], most: usize) -> Result<Value, ToolError> {
    let office = looks_like_package(before) && looks_like_package(after) && pill_office::audit_package(after).is_ok_and(|audit| is_office(audit.kind));
    if office {
        let changes = pill_office::diff_packages(before, after).map_err(|err| package_error("unreadable_package", &err))?;
        return Ok(json!({ "kind": kind_word(changes.kind), "summary": changes.summary, "change_set": change_set_view(&changes, most) }));
    }
    Ok(match (text_of(before), text_of(after)) {
        (Some((a, from)), Some((b, to))) if from == to => {
            let lines = line_diff(&a, &b, most);
            let same_lines = ["removed", "added"].iter().all(|side| lines[side].as_array().is_some_and(Vec::is_empty));
            // Bytes that read as the same lines (only the ends of lines or the
            // last newline differ, or a stray last UTF-16 byte, U+FFFD whatever
            // it is): said, never "nothing changed".
            if same_lines && before != after {
                let summary = format!("{}; the bytes differ", lines["summary"].as_str().unwrap_or_default());
                json!({ "kind": "text", "summary": summary, "from_size": before.len(), "to_size": after.len(), "lines": lines })
            } else {
                json!({ "kind": "text", "summary": lines["summary"].clone(), "lines": lines })
            }
        }
        // Saved in another encoding: said, as the lines alone may all be the
        // same. A UTF-8 mark is no line's change here.
        (Some((a, from)), Some((b, to))) => {
            let [a, b] = [&a, &b].map(|text| text.strip_prefix('\u{FEFF}').unwrap_or(text));
            let lines = line_diff(a, b, most);
            let summary = format!("{}; encoding changed from {from} to {to}", lines["summary"].as_str().unwrap_or_default());
            json!({ "kind": "text", "summary": summary, "from_encoding": from, "to_encoding": to, "lines": lines })
        }
        _ => json!({ "kind": "binary", "summary": if before == after { "No changes" } else { "The bytes differ" }, "from_size": before.len(), "to_size": after.len() }),
    })
}

/// The preservation gate: the package audited (refused when protected, no
/// Office package, or for inspection only), patched and verified by
/// `pill_office` (its own check of every part, cell, block, shape and note
/// the patches were allowed to touch), its external links compared (refused
/// when it would gain one, or when either list was cut short and cannot
/// say), and diffed. Blocking work.
fn gate(before: &[u8], patches: &[OfficePatch]) -> Result<Gated, ToolError> {
    if !looks_like_package(before) {
        return Err(ToolError::new("unsupported_kind", "only spreadsheets, documents and decks are patched here: this deliverable is no Office package"));
    }
    let audit = pill_office::audit_package(before).map_err(|err| package_error("unreadable_package", &err))?;
    if audit.is_protected() {
        return Err(ToolError::new("protected_package", "the package is encrypted or digitally signed: rewriting it would break it"));
    }
    if !is_office(audit.kind) || audit.recommended_tier == RecommendedTier::ReadOnlyInspect {
        return Err(ToolError::new("unsupported_kind", format!("a {} is not patched here: only spreadsheets, documents and decks", kind_word(audit.kind))));
    }
    let result = pill_office::apply_patches_with_limits(before, patches, &PackageLimits::default()).map_err(patch_error)?;
    if !result.preservation.ok {
        return Err(preservation_failed(&result.preservation.issues));
    }
    let after_audit = pill_office::audit_package(&result.bytes).map_err(|err| package_error("preservation_failed", &err))?;
    if audit.external_relationships_truncated || after_audit.external_relationships_truncated {
        return Err(ToolError::new("external_relationships_unverified", "the package holds too many external links to check that the patch adds none: it is not patched here"));
    }
    let new_links: Vec<&pill_office::ExternalRelationship> = after_audit.external_relationships.iter().filter(|link| !audit.external_relationships.contains(link)).collect();
    if !new_links.is_empty() {
        return Err(ToolError::new("external_relationship_added", "the patched package would fetch from outside when opened").with("external_relationships", new_links));
    }
    let changes = pill_office::diff_packages(before, &result.bytes).map_err(|err| package_error("preservation_failed", &err))?;
    Ok(Gated { warning: package_warning(&audit), after: result.bytes, recalc_on_load: result.recalc_on_load, preservation: result.preservation, changes })
}

/// The most issues a failed preservation check says. Past the 51 `pill_office`
/// makes of changes no patch named (50, and how many more there were), so
/// those are all said; what it finds of the parts themselves has no such
/// bound.
const ISSUES_SAID: usize = 64;

/// A package the patches changed more of than they said: its issues, each as
/// [`clipped_plain`] cuts it, no more than [`ISSUES_SAID`] of them and then
/// how many were left out.
fn preservation_failed(issues: &[String]) -> ToolError {
    let mut said: Vec<String> = issues.iter().take(ISSUES_SAID).map(|issue| clipped_plain(issue)).collect();
    if issues.len() > ISSUES_SAID {
        said.push(format!("... (+{} more)", issues.len() - ISSUES_SAID));
    }
    ToolError::new("preservation_failed", "the patched package changed more than its patches").with("issues", said)
}

/// A refused patch, said on one short line however long the text it quotes
/// (the document's own, the caller's `expect_text`): each reason as
/// [`clipped_plain`] cuts it. `pill_office` cuts each quote in a reason first,
/// so what is there and what was expected are both said.
fn patch_error(err: PatchError) -> ToolError {
    let refused = |code, patch_index: usize, reason: String| ToolError::new(code, clipped_plain(&format!("patch {patch_index}: {reason}"))).with("patch_index", patch_index);
    match err {
        PatchError::PreconditionFailed { patch_index, reason } => refused("precondition_failed", patch_index, reason),
        PatchError::TargetNotFound { patch_index, reason } => refused("target_not_found", patch_index, reason),
        PatchError::Unsupported { patch_index, reason } => refused("unsupported_patch", patch_index, reason),
        PatchError::InvalidPatch { patch_index, reason } => refused("invalid_arguments", patch_index, reason),
        PatchError::KindMismatch { patch_index, expected, found } => ToolError::new("invalid_arguments", format!("patch {patch_index} is for a {} but the deliverable is a {}", kind_word(expected), kind_word(found))).with("patch_index", patch_index),
        PatchError::ProtectedPackage(why) => ToolError::new("protected_package", format!("the package is {}: rewriting it would break it", clipped_plain(&why))),
        PatchError::PreservationFailed(issues) => preservation_failed(&issues),
        PatchError::Office(err) => package_error("unreadable_package", &err),
        other => ToolError::new("patch_failed", clipped_plain(&other.to_string())),
    }
}

/// The record's id of a command one call makes, so a call sent again does
/// it once.
fn command_id(thread: &ThreadId, call: &str, what: &str) -> String {
    format!("deliverable-{what}:{thread}:{call}")
}

/// What the record made of `id` the first time, when a call sent again
/// (its node resending it after a reconnect) told it again with what this
/// try made anew (a kept file's own id): refused as `IdReused`, it is the
/// same call, and its first answer stands. None for any other refusal.
async fn replayed(record: &Record, refused: &Rejected, id: &str) -> Option<Output> {
    if !matches!(refused, Rejected::IdReused { .. }) {
        return None;
    }
    recorded(record, id).await
}

/// What the record made of the command `id`, if it took one under it.
async fn recorded(record: &Record, id: &str) -> Option<Output> {
    let id = id.to_owned();
    record.read(move |store| store.recorded_output(&id)).await.ok().flatten()
}

// -------------------------------------------------------------------- wakes

/// What a batch of events asks of deliverables' threads: one wake for each
/// revision a member committed, one for each batch of notes sent. Done on a
/// task of its own: the runner never waits on it.
pub fn wake_on_events(record: &Record, deliverables: &Arc<Deliverables>, events: &[Event]) {
    // A deliverable given a committed revision flags the wiki pages
    // watching its path, debounced and off this task; a registration
    // writes nothing and flags nothing (`crate::stale_work`).
    deliverables.watch_paths.note_events(record, events);
    // A held autosave that replaced the one before it (`squashed`): that
    // one's upload goes once nothing keeps it, held or not.
    let squashed: Vec<pill_proto::AttachmentId> = events
        .iter()
        .filter(|event| matches!(event.kind, EventKind::DeliverableRevisionCommitted))
        .filter_map(|event| id_in(&event.detail, "squashed_attachment"))
        .collect();
    if !squashed.is_empty() {
        let (record, deliverables) = (record.clone(), deliverables.clone());
        tokio::spawn(async move { forget_squashed(&record, &deliverables, squashed).await });
    }
    let wanted: Vec<Event> = events
        .iter()
        .filter(|event| match event.kind {
            // A save the person keeps for their next send (`held`) wakes
            // nobody now: it goes with that send, in its one wake.
            EventKind::DeliverableRevisionCommitted => matches!(event.actor, Actor::Member { .. }) && event.detail["held"].as_bool() != Some(true),
            EventKind::DeliverableNotesSent => true,
            // A person's own reply on a note, outside a send: its thread is
            // told. A send's replies wake with the send (`batch`); resolving
            // or opening a note again says nothing; a thread's reply never
            // wakes anyone.
            EventKind::DeliverableNoteUpdated => matches!(event.actor, Actor::Member { .. }) && event.detail["replied"].as_bool() == Some(true) && event.detail["batch"].as_bool() != Some(true),
            _ => false,
        })
        .cloned()
        .collect();
    if wanted.is_empty() {
        return;
    }
    let (record, deliverables) = (record.clone(), deliverables.clone());
    tokio::spawn(async move {
        for event in wanted {
            let done = match event.kind {
                EventKind::DeliverableRevisionCommitted => wake_for_revision(&record, &deliverables, &event).await,
                EventKind::DeliverableNoteUpdated => wake_for_reply(&record, &event).await,
                _ => wake_for_notes(&record, &deliverables, &event).await,
            };
            if let Err(why) = done {
                eprintln!("pill-hub: a deliverable's wake (event {}) was not sent: {why}", event.seq);
            }
        }
    });
}

/// Lets go of each squashed autosave's upload nothing in the record keeps
/// ([`referenced`]). Asked first with no lock, so a file still in use holds
/// up no command; the byte source asks again under its lock.
async fn forget_squashed(record: &Record, deliverables: &Deliverables, attachments: Vec<pill_proto::AttachmentId>) {
    for attachment in attachments {
        if !referenced(record, &attachment).await {
            deliverables.bytes().forget_unsent_attachment(&attachment).await;
        }
    }
}

/// Whether anything live in the record keeps the hub's file `attachment`
/// (`attachment_referenced_by_deliverables`); one the record cannot answer
/// for is kept.
async fn referenced(record: &Record, attachment: &pill_proto::AttachmentId) -> bool {
    let asked = attachment.clone();
    record.read(move |store| store.attachment_referenced_by_deliverables(&asked)).await.unwrap_or(true)
}

/// Lets go of a member's upload never sent ([`crate::attachments::forget_unsent`])
/// that nothing live in the record keeps ([`referenced`]): a squashed
/// autosave's, or one made a wiki's picture. The record is asked under the
/// file's lock, held alone until it is gone ([`KEPT_LOCKS`]): a command that
/// names it landed before (and is seen here), or finds it gone
/// (`WayIn::named_still_kept`). Never called holding a file's lock
/// ([`hold_kept`]).
pub(crate) async fn forget_unreferenced(record: &Record, uploads: std::path::PathBuf, attachment: &pill_proto::AttachmentId) {
    let alone = hold_alone(attachment).await;
    if referenced(record, attachment).await {
        return;
    }
    let attachment = attachment.clone();
    let _ = tokio::task::spawn_blocking(move || {
        crate::attachments::forget_unsent(&uploads, &attachment);
        drop(alone);
    })
    .await;
}

/// The locks between a command naming a file the hub keeps and that file
/// being let go of, each for the ids that fall to it ([`kept_lock_of`]). A
/// command holds its files' shared from before the record takes it until
/// they are marked ([`hold_kept`]); letting one go holds its lock alone from
/// asking the record to the bytes being gone. Many, so an autosave (always
/// a new id) hardly ever waits on another file's. Always taken before the
/// locks of the files' contents (`attachments::CONTENT_LOCKS`), never while
/// one of those is held.
static KEPT_LOCKS: [tokio::sync::RwLock<()>; 64] = [const { tokio::sync::RwLock::const_new(()) }; 64];

/// Held by each test that holds a file's lock for a while, or that counts on
/// none being held ([`try_hold_alone`]): run in one process, one would
/// otherwise pass over a file whose lock another's shares.
#[cfg(test)]
pub(crate) static FILES_HELD_IN_TESTS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn kept_lock_of(attachment: &pill_proto::AttachmentId) -> usize {
    attachment.as_str().bytes().fold(0usize, |hash, byte| hash.wrapping_mul(31).wrapping_add(usize::from(byte))) % KEPT_LOCKS.len()
}

/// Holds the file `attachment` alone ([`KEPT_LOCKS`]), to let go of it: once
/// every command on its way that names it has landed, and none more until
/// what is given back is dropped. Never waited for holding a file's lock
/// ([`hold_kept`], or this for another file), a content's, or the record's
/// writer.
pub(crate) async fn hold_alone(attachment: &pill_proto::AttachmentId) -> tokio::sync::RwLockWriteGuard<'static, ()> {
    KEPT_LOCKS[kept_lock_of(attachment)].write().await
}

/// [`hold_alone`] where nothing may wait (the record's writer, work off the
/// runtime): none while a command on its way names the file, or one its
/// lock is shared with, and the file is then kept for now.
pub(crate) fn try_hold_alone(attachment: &pill_proto::AttachmentId) -> Option<tokio::sync::RwLockWriteGuard<'static, ()>> {
    KEPT_LOCKS[kept_lock_of(attachment)].try_write().ok()
}

/// Holds `attachments` from being let go of ([`KEPT_LOCKS`]) until what is
/// given back is dropped. Taken in one order, and whoever lets a file go
/// holds only one, so no two wait on each other.
pub(crate) async fn hold_kept(attachments: &[pill_proto::AttachmentId]) -> Vec<tokio::sync::RwLockReadGuard<'static, ()>> {
    let locks: std::collections::BTreeSet<usize> = attachments.iter().map(kept_lock_of).collect();
    let mut held = Vec::with_capacity(locks.len());
    for lock in locks {
        held.push(KEPT_LOCKS[lock].read().await);
    }
    held
}

fn id_in<T: std::str::FromStr>(detail: &Value, key: &str) -> Option<T> {
    detail[key].as_str().and_then(|text| text.parse().ok())
}

/// Whether `thread` may be woken about `deliverable`: it is there, not
/// archived, not the one that acted, and it sees the deliverable itself
/// (the record's own read, as it: never across a sealed wall).
fn may_wake(store: &pill_record::SqliteStore, thread: &ThreadId, deliverable: &DeliverableId, by: &Actor) -> Result<bool, pill_record::StoreError> {
    if by.thread() == Some(thread) {
        return Ok(false);
    }
    let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(false) };
    if row.state == ThreadState::Archived {
        return Ok(false);
    }
    Ok(store.deliverables_read(&Actor::Thread { thread: thread.clone() }, "deliverables.get", json!({ "deliverable": deliverable })).is_ok())
}

/// Whether the thread a wake tells only reads (`runner::reads_only_of`);
/// one no longer there reads as reading only.
fn thread_reads_only(store: &pill_record::SqliteStore, thread: &ThreadId) -> Result<bool, pill_record::StoreError> {
    match store.find::<Thread>(thread.as_str())? {
        Some(row) => crate::runner::reads_only_of(store, &row),
        None => Ok(true),
    }
}

/// Sends `text` to `thread` once under `id`: steered into its running
/// turn, else queued, which wakes it. Never twice, whichever was done.
pub(crate) async fn deliver_once(record: &Record, thread: &ThreadId, id: &str, text: String) -> Result<(), String> {
    let (steer, send) = (format!("{id}:steer"), format!("{id}:send"));
    let (s, q) = (steer.clone(), send.clone());
    if record.read(move |store| Ok(store.recorded(&s)? || store.recorded(&q)?)).await.map_err(|err| err.to_string())? {
        return Ok(());
    }
    let say = pill_proto::command::ThreadText { thread: thread.clone(), text, mentions: Vec::new(), execution_target: None, draft: None };
    if record.hub(steer, pill_proto::Command::ThreadSteer(say.clone())).await.is_ok() {
        return Ok(());
    }
    record.hub(send, pill_proto::Command::ThreadSend(say)).await.map(|_| ()).map_err(|err| err.to_string())
}

fn held(text: String) -> String {
    if text.chars().count() <= WAKE_MOST {
        return text;
    }
    let kept: String = text.chars().take(WAKE_MOST - 1).collect();
    format!("{kept}…")
}

fn ref_line(block: &DeliverableRefBlock) -> String {
    format!("Pinned: {}", serde_json::to_string(block).unwrap_or_default())
}

/// The wake for a revision a member committed. `deliverable` is as the
/// record has it when the wake is sent: its head says what to build on now,
/// which a later commit may have moved past `revision` already. `stale` is
/// the open proposals the head leaves stale, from the first page of them
/// (`stale_more`: there may be more). A thread that only reads
/// (`reads_only`) is never told to patch: it is told how to look and where
/// to say what it found ([`READER_LINE`]).
pub fn revision_wake_text(deliverable: &Deliverable, revision: &DeliverableRevision, from: Option<&DeliverableRevision>, change_set: Option<&ChangeSetSummary>, stale: &[DeliverableRevisionId], stale_more: bool, reads_only: bool) -> String {
    let mut out = String::new();
    let accepted = !matches!(revision.actor, Actor::Member { .. });
    let what = if accepted { "A person accepted a proposed edit to" } else { "A person edited" };
    match from {
        Some(from) => out.push_str(&format!("{what} deliverable \"{}\" ({}): revision {} (seq {}) → {} (seq {}).\n", deliverable.name, deliverable.id, from.id, from.seq, revision.id, revision.seq)),
        None => out.push_str(&format!("{what} deliverable \"{}\" ({}): revision {} (seq {}).\n", deliverable.name, deliverable.id, revision.id, revision.seq)),
    }
    if !revision.summary.trim().is_empty() {
        out.push_str(&format!("Their summary: {}\n", capped(&revision.summary, 300)));
    }
    match change_set {
        Some(change_set) => {
            out.push_str(&format!("Changes ({}): {}\n", change_set.changed_count, change_set.headline));
            for selector in change_set.selectors.iter().take(12) {
                out.push_str(&format!("- {}\n", selector_words(selector)));
            }
            if change_set.selectors.len() > 12 {
                out.push_str(&format!("- and {} more places\n", change_set.selectors.len() - 12));
            }
        }
        None => out.push_str("No change summary was recorded: `deliverable_diff` shows what changed.\n"),
    }
    let block = DeliverableRefBlock { deliverable: deliverable.id.clone(), revision: Some(revision.id.clone()), compare_from: from.map(|from| from.id.clone()), title: Some(capped(&deliverable.name, pill_proto::DELIVERABLE_REF_TITLE_MOST)), summary: change_set.map(|c| capped(&c.headline, pill_proto::DELIVERABLE_REF_SUMMARY_MOST)) };
    out.push_str(&ref_line(&block));
    out.push('\n');
    let head = deliverable.head_revision.as_ref();
    let base = match head {
        Some(head) if head != &revision.id => {
            out.push_str(&format!("The head has moved on since, to {head}.\n"));
            head.to_string()
        }
        _ => revision.id.to_string(),
    };
    let ids: Vec<String> = stale.iter().take(20).map(ToString::to_string).collect();
    let count = if stale_more { format!("{}+", stale.len()) } else { stale.len().to_string() };
    match (stale.is_empty(), reads_only) {
        (false, false) => out.push_str(&format!("Open proposals now stale against the head ({count}): {}. Rebase: `deliverable_inspect`, then patch against base_revision {base}.\n", ids.join(", "))),
        (true, false) => out.push_str(&format!("Patch against base_revision {base}.\n")),
        (false, true) => out.push_str(&format!("Open proposals now stale against the head ({count}): {}. The head is {base}.\n{READER_LINE}\n", ids.join(", "))),
        (true, true) => out.push_str(&format!("The head is {base}.\n{READER_LINE}\n")),
    }
    fit_keeping_tail(&out, WAKE_MOST)
}

async fn wake_for_revision(record: &Record, deliverables: &Arc<Deliverables>, event: &Event) -> Result<(), String> {
    let (Some(deliverable_id), Some(revision_id)) = (id_in::<DeliverableId>(&event.detail, "deliverable"), id_in::<DeliverableRevisionId>(&event.detail, "revision")) else {
        return Err("the event names no deliverable or revision".into());
    };
    let by = event.actor.clone();
    let (d, r) = (deliverable_id.clone(), revision_id.clone());
    let read = record
        .read(move |store| {
            let Some(deliverable) = store.find::<Deliverable>(d.as_str())? else { return Ok(None) };
            let Some(revision) = store.find::<DeliverableRevision>(r.as_str())? else { return Ok(None) };
            // A published card (a pull request's, an AppDrop build) is what
            // its provider says: the member's Refresh, Approve or Merge adds
            // its next revision, never an edit of theirs to tell the thread.
            if published_only(&deliverable.source, &deliverable.media_type).is_some() {
                return Ok(None);
            }
            let Some(thread) = deliverable.thread.clone() else { return Ok(None) };
            if deliverable.archived || !may_wake(store, &thread, &deliverable.id, &by)? {
                return Ok(None);
            }
            let reads_only = thread_reads_only(store, &thread)?;
            let from = match revision.parents.first() {
                Some(parent) => store.find::<DeliverableRevision>(parent.as_str())?,
                None => None,
            };
            let (stale, stale_more) = stale_proposals(store, &deliverable)?;
            Ok(Some((deliverable, revision, from, thread, stale, stale_more, reads_only)))
        })
        .await
        .map_err(|err| err.to_string())?;
    let Some((deliverable, revision, from, thread, stale, stale_more, reads_only)) = read else { return Ok(()) };
    if revision.state != RevisionState::Committed {
        return Ok(());
    }
    let computed = if revision.change_set_summary.is_none() { worked_out_change_set(record, deliverables, &thread, &deliverable, from.as_ref(), &revision).await } else { None };
    let change_set = revision.change_set_summary.as_ref().or(computed.as_ref());
    let text = revision_wake_text(&deliverable, &revision, from.as_ref(), change_set, &stale, stale_more, reads_only);
    deliver_once(record, &thread, &format!("deliverable-wake:{}:{}:{thread}", deliverable.id, revision.id), text).await
}

/// The open proposals the head leaves stale, from the first page of them,
/// as the list read shows them (ids and parents alone: never decoded as
/// whole revisions); true when there may be more.
fn stale_proposals(store: &pill_record::SqliteStore, deliverable: &Deliverable) -> Result<(Vec<DeliverableRevisionId>, bool), pill_record::StoreError> {
    let listed = store.deliverables_read(&Actor::Hub, "deliverables.revisions", json!({ "deliverable": deliverable.id, "state": "proposed", "limit": pill_proto::DELIVERABLE_PAGE_MOST }))?;
    let head = deliverable.head_revision.clone();
    let more = listed["revisions"].as_array().is_some_and(|page| page.len() >= pill_proto::DELIVERABLE_PAGE_MOST as usize);
    let stale = listed["revisions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let id: DeliverableRevisionId = row["id"].as_str()?.parse().ok()?;
            let parents: Vec<DeliverableRevisionId> = row["parents"].as_array().map(|p| p.iter().filter_map(|x| x.as_str()?.parse().ok()).collect()).unwrap_or_default();
            pill_proto::proposal_is_stale(&parents, head.as_ref()).then_some(id)
        })
        .collect();
    Ok((stale, more))
}

/// What changed from `from` to `to`, worked out here where both
/// revisions' bytes can be read (an Office package's semantic diff), for an
/// edit that recorded no change set. Read as the thread woken: it is told
/// nothing it may not read.
async fn worked_out_change_set(record: &Record, deliverables: &Arc<Deliverables>, thread: &ThreadId, deliverable: &Deliverable, from: Option<&DeliverableRevision>, to: &DeliverableRevision) -> Option<ChangeSetSummary> {
    let from = from?;
    let engine = deliverables.clone();
    let reader = Actor::Thread { thread: thread.clone() };
    match (engine.revision_bytes(&reader, record, deliverable, from.clone(), 0).await, engine.revision_bytes(&reader, record, deliverable, to.clone(), 0).await) {
        (Ok(before), Ok(after)) if looks_like_package(&after) => engine.heavy(move || pill_office::diff_packages(&before, &after).ok().map(|changes| change_set_summary(&changes))).await.ok().flatten(),
        _ => None,
    }
}

/// What a wake tells a thread that only reads, where another is told to
/// patch or answer: never a tool it is not offered.
pub const READER_LINE: &str = "This thread only reads: look with `deliverable_inspect`, `deliverable_diff` and `deliverables_notes`, and say what should change in an ask or a board post; it edits and answers nothing itself.";

/// What a notes wake adds when any note in it was spoken: a note's own
/// body never carries a dictation signature (its `voice` flag says it).
pub const DICTATED_NOTES_LINE: &str = "Notes marked (dictated) were spoken and transcribed: infer obvious speech-to-text typos or homophones from context and clarify anything ambiguous.";

/// A reply a wake tells of: its note as it is now, where the reply sits
/// in the note's thread, and whether it opened the note again.
#[derive(Clone, Debug)]
pub struct RepliedNote {
    pub note: DeliverableNote,
    pub reply_index: usize,
    pub reopened: bool,
    /// The person resolved it with the reply (`reply` + `status: resolved`).
    pub resolved: bool,
}

/// How much of a note a reply's wake quotes, in characters.
pub const WAKE_REPLY_EXCERPT_MOST: usize = 200;

/// What a wake tells a thread that answers to do with notes and replies:
/// resolve what is done, reply to talk it over, and ship the next revision.
pub fn notes_answer_lines(deliverable: &DeliverableId, head: Option<&DeliverableRevisionId>) -> String {
    let parent = head.map_or_else(|| "<head>".to_owned(), ToString::to_string);
    format!(
        "Answer each by its id with `deliverable_note_update`: addressed → `reply` with `status: \"resolved\"`; to clarify, discuss or push back → `reply` alone (it stays open). `deliverables_notes` (`note`, `include_replies`) reads a thread whole.\n\
         Ship the next revision with `deliverable_commit` (`deliverable: \"{deliverable}\"`, `parents: [\"{parent}\"]`), or `deliverable_patch` against the head for an Office document.\n"
    )
}

/// The longest file name or type a wake tells, in characters: a note's 24
/// files with long names never push the other notes out of the wake.
pub const WAKE_FILE_NAME_MOST: usize = 120;

/// How a thread told of notes with files reads them (after the reference,
/// so a wake cut to fit always keeps it).
pub const ATTACHED_FILES_LINE: &str = "Read files attached to notes by their `att_` ids with `attachment_file` (pictures with `attachment_picture`).";

/// A title, a name or a type someone else wrote, as a wake tells it: on
/// one line, never a line of the message of its own.
fn outside_words(text: &str) -> String {
    pill_proto::attach::one_line(text).replace(['\u{201c}', '\u{201d}'], "\"")
}

/// What a note or a reply carries besides its words, each on a line of its
/// own: the files (by name, type, size and id) on one, then each
/// reference with what reads it (as an answer's note tells them, `ask`
/// `noted_items`). None when nothing is attached.
pub fn attached_lines(files: &[pill_proto::AttachmentId], stored: &[pill_proto::StoredFile], refs: &[pill_proto::attach::Resolved]) -> Vec<String> {
    let mut lines = Vec::new();
    if !files.is_empty() {
        let each: Vec<String> = files
            .iter()
            .map(|id| match stored.iter().find(|file| file.id == *id) {
                Some(file) => format!("{} ({}, {}, {id})", capped(&outside_words(&file.name), WAKE_FILE_NAME_MOST), capped(&outside_words(&file.mime), WAKE_FILE_NAME_MOST), pill_proto::assistant::size_said(file.size)),
                None => format!("`{id}`"),
            })
            .collect();
        lines.push(format!("Attached {} file{}: {}", files.len(), if files.len() == 1 { "" } else { "s" }, each.join(", ")));
    }
    for r in refs {
        let within = match (&r.project, &r.project_name) {
            (Some(id), Some(name)) if r.kind != "project" => format!(", in the project \u{201c}{}\u{201d} ({id})", outside_words(name)),
            (Some(id), None) if r.kind != "project" => format!(", in the project {id}"),
            _ => String::new(),
        };
        let tools = r.read_with.iter().map(|t| format!("`{}`", outside_words(t))).collect::<Vec<_>>().join(" or ");
        let reads = if tools.is_empty() { String::new() } else { format!(": read it with {tools}") };
        lines.push(format!("Attached the {} \u{201c}{}\u{201d} ({}){within}{reads}", outside_words(&r.kind.replace('_', " ")), capped(&outside_words(&r.title), pill_proto::DELIVERABLE_REF_TITLE_MOST), outside_words(&r.id)));
    }
    lines
}

/// The wake for a batch of notes sent: every note in one message.
/// `from_person`: a member sent the batch (a thread may send one too).
/// `reads_only`: the thread told only reads ([`READER_LINE`]).
pub fn notes_wake_text(deliverable: &Deliverable, notes: &[DeliverableNote], head: Option<&DeliverableRevisionId>, from_person: bool, reads_only: bool) -> String {
    send_wake_text(deliverable, notes, &[], head, from_person, reads_only)
}

/// The wake for a send's notes and the replies on sent notes that went with
/// it (or a person's one reply alone), in one message: each note, each
/// reply under the note it answers (`[reopened]` when it opened it again),
/// one reference, and what to do next.
pub fn send_wake_text(deliverable: &Deliverable, notes: &[DeliverableNote], replied: &[RepliedNote], head: Option<&DeliverableRevisionId>, from_person: bool, reads_only: bool) -> String {
    let came = if from_person { "came from a person's review" } else { "were sent to this thread" };
    let mut out = String::new();
    if !notes.is_empty() || replied.is_empty() {
        out.push_str(&format!("{} note{} on deliverable \"{}\" ({}) {came}:\n", notes.len(), if notes.len() == 1 { "" } else { "s" }, deliverable.name, deliverable.id));
    }
    for (i, note) in notes.iter().enumerate() {
        let selector = note.remapped_selector.as_ref().unwrap_or(&note.selector);
        let pinned = note.remapped_revision.as_ref().unwrap_or(&note.revision);
        let how = if note.voice { " (dictated)" } else { "" };
        // A note of attachments alone: no words after a colon, only what it carries under it.
        let words = if note.body.trim().is_empty() { String::new() } else { format!(": {}", wake_note_body(note)) };
        out.push_str(&format!("{}. {} at {} [{}] (on {pinned}){how}{words}\n", i + 1, note.id, selector_words(selector), note.remap_state.as_str()));
        for line in attached_lines(&note.files, &note.stored, &note.refs) {
            out.push_str("   ");
            out.push_str(&line);
            out.push('\n');
        }
    }
    let mut spoken_reply = false;
    if !replied.is_empty() {
        let who = if from_person { "came from a person" } else { "were sent to this thread" };
        out.push_str(&format!("{} repl{} on notes of deliverable \"{}\" ({}) {who}:\n", replied.len(), if replied.len() == 1 { "y" } else { "ies" }, deliverable.name, deliverable.id));
        for (i, told) in replied.iter().enumerate() {
            let note = &told.note;
            let selector = note.remapped_selector.as_ref().unwrap_or(&note.selector);
            let pinned = note.remapped_revision.as_ref().unwrap_or(&note.revision);
            let reopened = if told.reopened {
                " [reopened]"
            } else if told.resolved {
                " [resolved]"
            } else {
                ""
            };
            let reply = note.replies.get(told.reply_index);
            let (body, voice) = match reply {
                Some(reply) if !reply.body.trim().is_empty() => (format!(" {}", wake_reply_body(note, &reply.body)), reply.voice),
                Some(reply) => (String::new(), reply.voice),
                None => (String::new(), false),
            };
            spoken_reply |= voice;
            let how = if voice { " (dictated)" } else { "" };
            // A note of attachments alone has no words to quote: said so, never an empty quote.
            let parent = if note.body.trim().is_empty() { "(attachments only)".to_owned() } else { format!("\"{}\"", capped(&note.body, WAKE_REPLY_EXCERPT_MOST)) };
            out.push_str(&format!("{}. On {} at {} (on {pinned}){reopened}, note: {parent}\n   Reply{how}:{body}\n", i + 1, note.id, selector_words(selector)));
            // What the reply carries, under it, as a note's (a reply of attachments alone has no words).
            if let Some(reply) = reply {
                for line in attached_lines(&reply.files, &reply.stored, &reply.refs) {
                    out.push_str("     ");
                    out.push_str(&line);
                    out.push('\n');
                }
            }
        }
    }
    let notes_said = format!("{} review note{}", notes.len(), if notes.len() == 1 { "" } else { "s" });
    let replies_said = format!("{} repl{}", replied.len(), if replied.len() == 1 { "y" } else { "ies" });
    let summary = match (notes.is_empty(), replied.is_empty()) {
        (false, false) => format!("{notes_said} · {replies_said}"),
        (true, false) => replies_said,
        _ => notes_said,
    };
    let block = DeliverableRefBlock { deliverable: deliverable.id.clone(), revision: head.cloned(), compare_from: None, title: Some(capped(&deliverable.name, pill_proto::DELIVERABLE_REF_TITLE_MOST)), summary: Some(summary) };
    out.push_str(&ref_line(&block));
    out.push('\n');
    if notes.iter().any(|n| n.voice) || spoken_reply {
        out.push_str(DICTATED_NOTES_LINE);
        out.push('\n');
    }
    // After the reference, so a cut to fit never takes it.
    let reply_files = replied.iter().any(|told| told.note.replies.get(told.reply_index).is_some_and(|reply| !reply.files.is_empty()));
    if notes.iter().any(|n| !n.files.is_empty()) || reply_files {
        out.push_str(ATTACHED_FILES_LINE);
        out.push('\n');
    }
    if reads_only {
        out.push_str(READER_LINE);
        out.push('\n');
    } else {
        out.push_str(&notes_answer_lines(&deliverable.id, head));
    }
    fit_keeping_tail(&out, WAKE_MOST)
}

/// A note's body as a wake previews it: on one line, whole up to
/// [`WAKE_NOTE_BODY_MOST`] characters. A longer one is cut there and says
/// so, naming how to read it whole: never passed off as the whole note.
fn wake_note_body(note: &DeliverableNote) -> String {
    wake_preview(&note.body, || format!("call deliverables_notes to read full note {}", note.id))
}

/// A reply on a note as a wake previews it: as [`wake_note_body`] does, a
/// reply past [`WAKE_NOTE_BODY_MOST`] characters is cut with a mark naming
/// how to read it whole (the note's whole thread, by `note`).
fn wake_reply_body(note: &DeliverableNote, body: &str) -> String {
    wake_preview(body, || format!("call deliverables_notes with note {} to read the full reply", note.id))
}

/// Words on one line, whole up to [`WAKE_NOTE_BODY_MOST`] characters; a
/// longer text is cut there and marked, saying `how` to read it whole.
fn wake_preview(text: &str, how: impl FnOnce() -> String) -> String {
    let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= WAKE_NOTE_BODY_MOST {
        return one;
    }
    let kept: String = one.chars().take(WAKE_NOTE_BODY_MOST).collect();
    format!("{}\u{2026} [truncated in wake \u{2014} {}]", kept.trim_end(), how())
}

/// A person's own reply on a note (`deliverable_note_update` with `reply`,
/// outside a send): the thread the note was sent to (else the
/// deliverable's own) is told, once per reply.
async fn wake_for_reply(record: &Record, event: &Event) -> Result<(), String> {
    let (Some(deliverable_id), Some(note_id)) = (id_in::<DeliverableId>(&event.detail, "deliverable"), id_in::<DeliverableNoteId>(&event.detail, "note")) else {
        return Err("the event names no deliverable or note".into());
    };
    let index = event.detail["reply_index"].as_u64().and_then(|i| usize::try_from(i).ok());
    let reopened = event.detail["reopened"].as_bool() == Some(true);
    // A reply sent with `status: resolved`: the agent is told it was resolved too, never to answer it as open.
    let resolved = event.detail["resolved"].as_bool() == Some(true);
    let by = event.actor.clone();
    let (d, n) = (deliverable_id.clone(), note_id.clone());
    let read = record
        .read(move |store| {
            let Some(deliverable) = store.find::<Deliverable>(d.as_str())? else { return Ok(None) };
            let Some(note) = store.find::<DeliverableNote>(n.as_str())? else { return Ok(None) };
            if deliverable.archived || note.deliverable != deliverable.id || note.batch_state != NoteBatchState::Sent {
                return Ok(None);
            }
            let Some(thread) = note.thread.clone().or_else(|| deliverable.thread.clone()) else { return Ok(None) };
            if !may_wake(store, &thread, &deliverable.id, &by)? {
                return Ok(None);
            }
            let reads_only = thread_reads_only(store, &thread)?;
            Ok(Some((deliverable, note, thread, reads_only)))
        })
        .await
        .map_err(|err| err.to_string())?;
    let Some((deliverable, note, thread, reads_only)) = read else { return Ok(()) };
    let Some(reply_index) = index.or_else(|| note.replies.len().checked_sub(1)) else { return Ok(()) };
    if note.replies.get(reply_index).is_none() {
        return Ok(());
    }
    let id = format!("deliverable-reply:{}:{reply_index}:{thread}", note.id);
    let told = RepliedNote { note, reply_index, reopened, resolved };
    let text = send_wake_text(&deliverable, &[], std::slice::from_ref(&told), deliverable.head_revision.as_ref(), true, reads_only);
    deliver_once(record, &thread, &id, text).await
}

/// The person's edits a send carries (`edits_from` to the head it was sent
/// at), as a wake tells them.
struct SentEdits {
    from: DeliverableRevision,
    to: DeliverableRevision,
    /// The person's held revisions told of, oldest first (`to` the newest).
    saves: Vec<DeliverableRevision>,
    stale: Vec<DeliverableRevisionId>,
    stale_more: bool,
}

/// What a person's saves said of themselves, each once in order and how
/// many times: `Edited in Pill (×3) · Uploaded revised file`.
pub fn saves_summary<'a>(summaries: impl IntoIterator<Item = &'a str>) -> String {
    let mut said: Vec<(&str, usize)> = Vec::new();
    for summary in summaries.into_iter().map(str::trim).filter(|s| !s.is_empty()) {
        match said.iter_mut().find(|(s, _)| *s == summary) {
            Some((_, n)) => *n += 1,
            None => said.push((summary, 1)),
        }
    }
    said.iter().map(|(s, n)| if *n > 1 { format!("{s} (×{n})") } else { (*s).to_owned() }).collect::<Vec<_>>().join(" · ")
}

/// Holds `text` to `most` characters keeping its tail whole: from its last
/// `Pinned:` line on (the reference and what to do next) nothing is cut;
/// what comes before is cut short with `…`.
pub fn fit_keeping_tail(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    // The last `Pinned:` line: a note body that says one cannot move it.
    let split = text.rfind("\nPinned: ").map(|i| i + 1).unwrap_or(text.len());
    let (head, tail) = text.split_at(split);
    let room = most.saturating_sub(tail.chars().count() + 2);
    let kept: String = head.chars().take(room).collect();
    let out = format!("{}…\n{tail}", kept.trim_end());
    if out.chars().count() <= most {
        out
    } else {
        held(out)
    }
}

/// The sender's own words a send carried, as its wake opens with them:
/// whole, of any length.
pub fn steer_wake_text(text: &str, from_person: bool) -> String {
    let who = if from_person { "The person" } else { "The sender" };
    format!("{who} wrote with this send:\n{}\n", text.trim())
}

/// A send's parts in one message: the sender's own words first and whole
/// (kept nowhere else a thread reads them again, so never cut), then the
/// edits and notes as [`fit_parts`] fits them in what is left of
/// `WAKE_MOST`, and never in less than a quarter of it.
fn fit_send(steer: Option<String>, edits: Option<String>, notes: Option<String>) -> String {
    let Some(steer) = steer.filter(|s| !s.trim().is_empty()) else { return fit_parts(edits, notes, WAKE_MOST) };
    if edits.is_none() && notes.is_none() {
        return steer;
    }
    let body = fit_parts(edits, notes, WAKE_MOST.saturating_sub(steer.chars().count() + 1).max(WAKE_MOST / 4));
    format!("{steer}\n{body}")
}

/// A send's two parts in one message within `most` characters: the edits
/// are cut short first, the notes keep their reference and instructions.
fn fit_parts(edits: Option<String>, notes: Option<String>, most: usize) -> String {
    match (edits, notes) {
        (Some(e), Some(n)) => {
            let total = e.chars().count() + n.chars().count() + 1;
            if total <= most {
                return format!("{e}\n{n}");
            }
            let edits_room = most.saturating_sub(n.chars().count() + 1).max(most / 3);
            let e = fit_keeping_tail(&e, edits_room);
            let n = fit_keeping_tail(&n, most.saturating_sub(e.chars().count() + 1));
            format!("{e}\n{n}")
        }
        (Some(one), None) | (None, Some(one)) => fit_keeping_tail(&one, most),
        (None, None) => String::new(),
    }
}

/// One send's wake (the Pending Tray's, "Send updates to thread", or an
/// ask's answer): its notes, and the person's held edits when they went
/// with them (exactly the range the record worked out: `edits_from` to
/// `edits_to`), all in one message, so the thread is told once.
async fn wake_for_notes(record: &Record, deliverables: &Arc<Deliverables>, event: &Event) -> Result<(), String> {
    let Some(deliverable_id) = id_in::<DeliverableId>(&event.detail, "deliverable") else { return Err("the event names no deliverable".into()) };
    let mut ids: Vec<DeliverableNoteId> = event.detail["notes"].as_array().into_iter().flatten().filter_map(|id| id.as_str()?.parse().ok()).collect();
    let edits_from: Option<DeliverableRevisionId> = id_in(&event.detail, "edits_from");
    let edits_to: Option<DeliverableRevisionId> = id_in(&event.detail, "edits_to");
    let saves: Vec<DeliverableRevisionId> = event.detail["edits"].as_array().into_iter().flatten().filter_map(|id| id.as_str()?.parse().ok()).collect();
    let sent_head: Option<DeliverableRevisionId> = id_in(&event.detail, "head_revision");
    // The sender's own words with the batch (`note_send_batch`'s `text`).
    let steer: Option<String> = event.detail["text"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    // Replies on sent notes that went with the send, each by where it sits.
    let replies: Vec<(DeliverableNoteId, usize, bool)> = event.detail["replies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| Some((r["note"].as_str()?.parse::<DeliverableNoteId>().ok()?, usize::try_from(r["reply_index"].as_u64()?).ok()?, r["reopened"].as_bool() == Some(true))))
        .collect();
    if ids.is_empty() && edits_from.is_none() && replies.is_empty() {
        return Ok(());
    }
    ids.sort();
    ids.dedup();
    let told: Option<ThreadId> = id_in(&event.detail, "thread");
    let by = event.actor.clone();
    let d = deliverable_id.clone();
    let batch = ids.clone();
    let replies_told = replies.clone();
    // Edits are a person's alone: a send by anyone else tells of none.
    let person = matches!(event.actor, Actor::Member { .. });
    let (from_id, to_id) = (edits_from.clone(), edits_to.clone().or_else(|| sent_head.clone()));
    let read = record
        .read(move |store| {
            let Some(deliverable) = store.find::<Deliverable>(d.as_str())? else { return Ok(None) };
            let Some(thread) = told.or_else(|| deliverable.thread.clone()) else { return Ok(None) };
            if !may_wake(store, &thread, &deliverable.id, &by)? {
                return Ok(None);
            }
            let reads_only = thread_reads_only(store, &thread)?;
            let mut notes = Vec::new();
            for id in &batch {
                if let Some(note) = store.find::<DeliverableNote>(id.as_str())? {
                    if note.deliverable == deliverable.id && note.batch_state == NoteBatchState::Sent {
                        notes.push(note);
                    }
                }
            }
            let mut replied = Vec::new();
            for (id, reply_index, reopened) in &replies_told {
                if let Some(note) = store.find::<DeliverableNote>(id.as_str())? {
                    if note.deliverable == deliverable.id && note.batch_state == NoteBatchState::Sent && note.replies.get(*reply_index).is_some() {
                        replied.push(RepliedNote { note, reply_index: *reply_index, reopened: *reopened, resolved: false });
                    }
                }
            }
            let edits = match (person, from_id, to_id) {
                (true, Some(from), Some(to)) if from != to => {
                    let from = store.find::<DeliverableRevision>(from.as_str())?.filter(|r| r.deliverable == deliverable.id);
                    let to = store.find::<DeliverableRevision>(to.as_str())?.filter(|r| r.deliverable == deliverable.id && r.state == RevisionState::Committed);
                    match (from, to) {
                        (Some(from), Some(to)) => {
                            let mut listed = Vec::new();
                            for id in &saves {
                                if let Some(r) = store.find::<DeliverableRevision>(id.as_str())?.filter(|r| r.deliverable == deliverable.id) {
                                    listed.push(r);
                                }
                            }
                            if listed.is_empty() {
                                listed.push(to.clone());
                            }
                            let (stale, stale_more) = stale_proposals(store, &deliverable)?;
                            Some(SentEdits { from, to, saves: listed, stale, stale_more })
                        }
                        _ => None,
                    }
                }
                _ => None,
            };
            Ok(Some((deliverable, thread, notes, replied, edits, reads_only)))
        })
        .await
        .map_err(|err| err.to_string())?;
    let Some((deliverable, thread, notes, replied, edits, reads_only)) = read else { return Ok(()) };
    if notes.is_empty() && edits.is_none() && replied.is_empty() {
        return Ok(());
    }
    let head: Option<DeliverableRevisionId> = sent_head.clone().or_else(|| deliverable.head_revision.clone());
    let mut edits_text = None;
    if let Some(edits) = &edits {
        // One save: its own change set; more: what changed across them all.
        let own = (edits.saves.len() == 1 && edits.to.parents.first() == Some(&edits.from.id)).then(|| edits.to.change_set_summary.clone()).flatten();
        let computed = if own.is_none() { worked_out_change_set(record, deliverables, &thread, &deliverable, Some(&edits.from), &edits.to).await } else { None };
        // Every save's own words, not the newest one's alone.
        let mut shown = edits.to.clone();
        shown.summary = saves_summary(edits.saves.iter().map(|r| r.summary.as_str()));
        if edits.saves.len() > 1 {
            shown.summary = format!("{} saves: {}", edits.saves.len(), shown.summary);
        }
        edits_text = Some(revision_wake_text(&deliverable, &shown, Some(&edits.from), own.as_ref().or(computed.as_ref()), &edits.stale, edits.stale_more, reads_only));
    }
    let notes_text = (!notes.is_empty() || !replied.is_empty()).then(|| send_wake_text(&deliverable, &notes, &replied, head.as_ref(), person, reads_only));
    let steer_text = steer.as_deref().map(|t| steer_wake_text(t, person));
    let text = fit_send(steer_text, edits_text, notes_text);
    let mut said: Vec<String> = ids.iter().map(ToString::to_string).collect();
    said.extend(replies.iter().map(|(note, index, _)| format!("reply:{note}:{index}")));
    // Distinct words are a distinct send: never folded into another's wake.
    if let Some(steer) = &steer {
        said.push(format!("text:{}", pill_proto::sha256_hex(steer.as_bytes())));
    }
    let id = match &edits {
        // A send with edits: its own id, the edits' range with its notes.
        Some(edits) => {
            said.push(format!("{}..{}", edits.from.id, edits.to.id));
            let key: String = pill_proto::sha256_hex(said.join(",").as_bytes()).chars().take(24).collect();
            format!("deliverable-updates:{}:{key}:{thread}", deliverable.id)
        }
        None => {
            let key: String = pill_proto::sha256_hex(said.join(",").as_bytes()).chars().take(24).collect();
            format!("deliverable-notes:{}:{key}:{thread}", deliverable.id)
        }
    };
    deliver_once(record, &thread, &id, text).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_preservation_check_says_a_bounded_list_of_short_issues() {
        let issues = |count: usize| (0..count).map(|at| format!("word/part{at}.xml changed unexpectedly")).collect::<Vec<_>>();
        let said = |issues: Vec<String>| {
            let refused = patch_error(PatchError::PreservationFailed(issues));
            assert_eq!(refused.code, "preservation_failed");
            serde_json::from_value::<Vec<String>>(refused.to_json()["issues"].clone()).unwrap()
        };
        // All of them, up to the most said; then how many more.
        for count in [0, 1, ISSUES_SAID] {
            assert_eq!(said(issues(count)), issues(count));
        }
        for more in [1, 10_000] {
            let all = said(issues(ISSUES_SAID + more));
            assert_eq!(all[..ISSUES_SAID], issues(ISSUES_SAID));
            assert_eq!(all[ISSUES_SAID..], [format!("... (+{more} more)")]);
        }
        // Each on one line and cut, whatever a part is named.
        let long = said(vec![format!("a\nb\u{1b}{}", "x".repeat(100_000)); ISSUES_SAID + 1]);
        assert_eq!(long.len(), ISSUES_SAID + 1);
        for issue in &long[..ISSUES_SAID] {
            assert!(issue.starts_with("a\\nb\\u{1b}x") && issue.ends_with('…'), "{issue}");
            assert_eq!(issue.chars().count(), 257, "256 characters and the `…`");
        }
    }

    /// An entry's name may be 64 KiB long, and a package refused for it says
    /// its name: cut, wherever the package is read.
    #[test]
    fn a_package_refused_for_a_long_entry_name_says_a_short_reason() {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file(format!("../a\nb{}", "x".repeat(60_000)), zip::write::SimpleFileOptions::default()).unwrap();
        let named = zip.finish().unwrap().into_inner();
        let book = pill_office::blank_xlsx();
        let long = format!("A1:{}", "B".repeat(60_000));

        for (what, refused, code, begins) in [
            ("inspected", inspect_package(None, None, false, &named, None, None).err(), "unreadable_package", r#"unsafe entry path "../a\nbx"#),
            ("compared", compare(&named, &book, 10).err(), "unreadable_package", r#"unsafe entry path "../a\nbx"#),
            ("patched", gate(&named, &[]).err(), "unreadable_package", r#"unsafe entry path "../a\nbx"#),
            ("its range read", inspect_package(None, None, false, &book, None, Some(&long)).err(), "invalid_arguments", "`range`: invalid cell reference or range \"BB"),
        ] {
            let refused = refused.unwrap_or_else(|| panic!("{what}: refused"));
            assert_eq!(refused.code, code, "{what}");
            let said = refused.to_json()["message"].as_str().unwrap().to_owned();
            assert!(said.starts_with(begins) && said.ends_with('…'), "{what}: {}", said.chars().take(400).collect::<String>());
            assert!(said.chars().count() <= "`range`: ".len() + 257, "{what}: {} characters", said.chars().count());
        }

        // A short reason is said whole, and every code is cut alike.
        let missing = |name: &str| pill_office::OfficeError::MissingPart(name.to_owned());
        assert_eq!(package_error("unreadable_package", &missing("word/a.xml")).to_json()["message"], "required part word/a.xml is missing");
        let refused = package_error("preservation_failed", &missing(&"x".repeat(60_000)));
        assert_eq!(refused.code, "preservation_failed");
        assert_eq!(refused.to_json()["message"].as_str().unwrap().chars().count(), 257, "256 characters and the `…`");
    }

    /// A summary left out for a part too large says that part's name, cut.
    /// The inspection is one kept already, as such a part is millions of
    /// nodes to make.
    #[test]
    fn a_summary_left_out_for_a_long_part_name_says_a_short_reason() {
        let dir = std::env::temp_dir().join(format!("pill-hub-summary-unavailable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = crate::derived_assets::DerivedAssetCache::open(&dir, 1 << 20, 16).unwrap();
        let book = pill_office::blank_xlsx();
        let said = |revision: &str, part: String| {
            let mut kept = pill_office::inspect_accelerated(&book, &PackageLimits::large_file()).unwrap();
            kept.summary_unavailable = Some(pill_office::OfficeError::XmlTooLarge { part, limit: 5 }.to_string());
            let json = serde_json::to_vec(&kept).unwrap();
            cache.put_for_source(revision, crate::office_accel::INSPECT_KEY, &pill_proto::sha256_hex(&book), "application/json", "office-inspect.json", &json).unwrap();
            let Ok(inspected) = inspect_package(Some(cache.clone()), Some(revision.to_owned()), false, &book, None, None) else { panic!("{revision}: inspected") };
            assert_eq!(inspected.acceleration["cached"], true, "{revision}: the one kept");
            inspected.summary_unavailable.unwrap()
        };
        let long = said("rev_long", format!("xl/a\nb{}", "x".repeat(60_000)));
        assert!(long.starts_with(r"XML part xl/a\nbx") && long.ends_with("x…"), "{}", long.chars().take(400).collect::<String>());
        assert_eq!(long.chars().count(), 257, "256 characters and the `…`");
        assert_eq!(said("rev_short", "xl/a.xml".into()), "XML part xl/a.xml holds more than 5 nodes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_long_send_keeps_each_part_s_reference_and_instructions() {
        // `#19158` m9: a batch past WAKE_MOST is cut in its body, never its tail.
        let body: String = (0..4000).map(|i| format!("{i}. a long note line\n")).collect();
        let notes = format!("{body}Pinned: {{\"deliverable\":\"del_1\"}}\nAnswer each by its id.\n");
        let edits = format!("A person edited deliverable \"Plan\".\n{body}Pinned: {{\"revision\":\"rev_9\"}}\nPatch against base_revision rev_9.\n");
        let text = fit_parts(Some(edits), Some(notes), WAKE_MOST);
        assert!(text.chars().count() <= WAKE_MOST, "{}", text.chars().count());
        assert!(text.starts_with("A person edited deliverable"));
        for kept in ["Pinned: {\"revision\":\"rev_9\"}", "Patch against base_revision rev_9.", "Pinned: {\"deliverable\":\"del_1\"}", "Answer each by its id."] {
            assert!(text.contains(kept), "{kept} kept");
        }
        // Short: as it is.
        assert_eq!(fit_keeping_tail("short\nPinned: x\n", 100), "short\nPinned: x\n");
    }

    #[test]
    fn a_send_s_own_words_come_first_and_never_crowd_out_the_tails() {
        // DL-2C follow-up R2: steer words, edits and notes in ONE wake.
        let body: String = (0..4000).map(|i| format!("{i}. a long note line\n")).collect();
        let notes = format!("{body}Pinned: {{\"deliverable\":\"del_1\"}}\nAnswer each by its id.\n");
        let edits = format!("A person edited deliverable \"Plan\".\n{body}Pinned: {{\"revision\":\"rev_9\"}}\nPatch against base_revision rev_9.\n");
        let steer = steer_wake_text(&"word ".repeat(1600), true);
        let text = fit_send(Some(steer), Some(edits.clone()), Some(notes.clone()));
        assert!(text.chars().count() <= WAKE_MOST, "{}", text.chars().count());
        assert!(text.starts_with("The person wrote with this send:\nword word"));
        for kept in ["Patch against base_revision rev_9.", "Pinned: {\"deliverable\":\"del_1\"}", "Answer each by its id."] {
            assert!(text.contains(kept), "{kept} kept");
        }
        // Short: the words, a blank line, then the rest as it was.
        let short = fit_send(Some(steer_wake_text(" Tighten it \n", false)), None, Some("1 note\nPinned: x\n".into()));
        assert_eq!(short, "The sender wrote with this send:\nTighten it\n\n1 note\nPinned: x\n");
        // Half a wake of words: whole, the heading never cutting them, all within a wake.
        let most = "w".repeat(8_000);
        let whole = fit_send(Some(steer_wake_text(&most, true)), Some(edits.clone()), Some(notes.clone()));
        assert!(whole.chars().count() <= WAKE_MOST, "{}", whole.chars().count());
        assert!(whole.contains(&most), "the words kept whole");
        assert!(whole.contains("Answer each by its id.") && whole.contains("Patch against base_revision rev_9."));
        // Words of any length, many paragraphs past 25,000 characters: told whole, never cut, and the
        // edits and notes still keep their references and instructions in a quarter of a wake.
        let long = (0..800).map(|n| format!("Paragraph {n}: what to change and why.")).collect::<Vec<_>>().join("\n\n");
        assert!(long.chars().count() > 25_000);
        let told = fit_send(Some(steer_wake_text(&long, true)), Some(edits.clone()), Some(notes.clone()));
        assert!(told.starts_with(&format!("The person wrote with this send:\n{long}\n")), "the words kept whole");
        assert!(told.chars().count() <= long.chars().count() + 64 + WAKE_MOST / 4, "{}", told.chars().count());
        for kept in ["Patch against base_revision rev_9.", "Pinned: {\"deliverable\":\"del_1\"}", "Answer each by its id."] {
            assert!(told.contains(kept), "{kept} kept");
        }
        // Words alone: whole.
        assert_eq!(fit_send(Some(steer_wake_text(&long, false)), None, None), format!("The sender wrote with this send:\n{long}\n"));
        // No words: exactly as before.
        assert_eq!(fit_send(None, Some(edits.clone()), Some(notes.clone())), fit_parts(Some(edits), Some(notes), WAKE_MOST));
    }

    #[test]
    fn a_note_saying_pinned_does_not_move_the_split() {
        // `#22245` n8: the tail is from the last `Pinned:` line, the reference.
        let long: String = (0..200).map(|i| format!("{i}. filler line\n")).collect();
        let text = format!("1 note on deliverable \"Plan\":\n1. note_1 at line 3: see this\nPinned: {{\"fake\":1}}\n{long}Pinned: {{\"deliverable\":\"del_1\"}}\nAnswer each by its id.\n");
        let fit = fit_keeping_tail(&text, 400);
        assert!(fit.chars().count() <= 400, "{}", fit.chars().count());
        assert!(fit.ends_with("…\nPinned: {\"deliverable\":\"del_1\"}\nAnswer each by its id.\n"), "{fit}");
        assert!(fit.starts_with("1 note on deliverable"));
    }

    #[test]
    fn every_save_says_what_it_was_once_with_how_many() {
        assert_eq!(saves_summary(["Edited in Pill", "Edited in Pill", "Uploaded revised file", "Edited in Pill"]), "Edited in Pill (×3) · Uploaded revised file");
        assert_eq!(saves_summary(["  ", "Edited in Pill"]), "Edited in Pill");
    }

    #[test]
    fn every_tool_is_within_two_kilobytes_and_says_what_it_reads() {
        let specs = specs();
        // The six, then the cloud providers' four (DL-4), each held to the same bounds.
        let names: Vec<&str> = specs.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names[..6], TOOLS);
        assert_eq!(names[6..], crate::deliverable_providers::TOOLS);
        for spec in &specs {
            let sent = serde_json::to_vec(&json!({ "name": spec.name, "description": spec.description, "input": spec.input })).unwrap().len();
            assert!(sent <= 2_048, "{} is {sent} B", spec.name);
            assert!(spec.description.chars().count() <= crate::tools::TOOL_DESCRIPTION_CHARS, "{}", spec.name);
            assert_eq!(crate::tools::compact_schema(spec.input.clone()), spec.input, "{}", spec.name);
        }
        let reads: Vec<bool> = specs.iter().map(|s| s.reads).collect();
        assert_eq!(reads, [true, false, false, true, false, false, false, false, true, false]);
        assert!(specs.iter().all(|s| is_tool(&s.name) && crate::deliverables::reads(&s.name) == s.reads), "every spec is dispatched here and read as it says");
        assert!(specs[1].input["required"].as_array().unwrap().contains(&json!("base_revision")));
        assert!(specs[2].input["properties"].get("propose_only").is_none());
        // `deliverable_commit`: flat, its content three plain fields.
        let commit = &specs[4];
        assert_eq!((commit.name.as_str(), &commit.input["required"]), (COMMIT, &json!(["summary"])));
        let said = commit.input.to_string();
        for never in ["\"oneOf\"", "\"anyOf\"", "\"$ref\"", "\"$defs\""] {
            assert!(!said.contains(never), "{said}");
        }
        for field in ["deliverable", "name", "media_type", "project", "text", "bytes_base64", "file_path", "state", "parents", "summary"] {
            assert!(commit.input["properties"].get(field).is_some(), "{field}");
        }
        // Its caps are the ones it is held to.
        assert!(commit.description.contains("`bytes_base64` (<=6 MiB)") && commit.description.contains("`file_path` where you run (<=64 MiB)"), "{}", commit.description);
    }

    #[test]
    fn commit_bytes_are_held_to_their_cap_before_they_are_decoded() {
        assert_eq!(commit_base64("aGVs bG8=\n").unwrap(), b"hello");
        assert_eq!(commit_base64("aGVsbG8").unwrap(), b"hello", "padding optional");
        assert_eq!(commit_base64("").unwrap(), b"");
        for bad in ["aGVsbG8-", "a", "aGVs!G8="] {
            assert_eq!(commit_base64(bad).unwrap_err().code, "invalid_base64", "{bad}");
        }
        // Held to 8 MiB as sent, before anything is decoded: about 6 MiB of
        // bytes, never the 16 MiB frame a node's link drops past.
        const { assert!(COMMIT_SENT_MOST * 2 <= 16 << 20 && COMMIT_BASE64_BYTES_MOST == 6 << 20) };
        let over = "A".repeat(COMMIT_SENT_MOST + 4);
        let refused = commit_base64(&over).unwrap_err();
        assert_eq!(refused.code, "too_large");
        assert!(refused.message.contains("as sent") && refused.message.contains("`file_path`"), "{}", refused.message);
        // Line breaks count as JSON sends them (two bytes each).
        let wrapped = "AAAA\n".repeat(COMMIT_SENT_MOST / 6 + 1);
        assert_eq!(commit_base64(&wrapped).unwrap_err().code, "too_large");
        let under = "A".repeat(COMMIT_SENT_MOST);
        assert_eq!(commit_base64(&under).unwrap().len(), COMMIT_BASE64_BYTES_MOST);
        assert_eq!(commit_text("x".repeat(COMMIT_SENT_MOST + 1)).unwrap_err().code, "too_large");
        assert_eq!(commit_text("x".repeat(COMMIT_SENT_MOST)).unwrap().len(), COMMIT_SENT_MOST);
        // Quotes and control characters count as escaped.
        assert_eq!(commit_text("\"".repeat(COMMIT_SENT_MOST / 2 + 1)).unwrap_err().code, "too_large");
        assert_eq!(sent_len("a\"\\\n\t\u{1}é"), 1 + 2 + 2 + 2 + 2 + 6 + 2);
        assert_eq!(sent_len("x\u{1}\n\"y"), serde_json::to_string("x\u{1}\n\"y").unwrap().len() - 2, "as serde_json writes it");
    }

    #[test]
    fn a_commits_media_type_is_one_type_its_text_said_as_utf8() {
        assert_eq!(commit_media_type(" Text/Markdown; charset=latin1", true).unwrap(), "text/markdown; charset=utf-8");
        assert_eq!(commit_media_type("text/csv", false).unwrap(), "text/csv");
        assert_eq!(commit_media_type("image/png; x=y", true).unwrap(), "image/png");
        for bad in ["markdown", "text/", "text/html, image/png", ""] {
            assert_eq!(commit_media_type(bad, true).unwrap_err().code, "invalid_arguments", "{bad}");
        }
        assert!(shown_inline("text/markdown; charset=utf-8", "plan.md") && shown_inline("image/png", "chart.png"));
        for (media_type, name) in [("image/svg+xml", "d.svg"), ("text/html", "x.html"), ("text/plain", "x.html"), ("application/javascript", "a.js")] {
            assert!(!shown_inline(media_type, name), "{media_type} {name}");
        }
    }

    #[test]
    fn patches_may_name_a_sheet_and_a_value_bare() {
        let mut patches = json!([
            { "op": "xlsx_set_cell", "sheet": "Sales", "cell": "B2", "value": 5, "expect": { "value": 100 } },
            { "op": "xlsx_set_cell", "sheet": 0, "cell": "A1", "value": "Hi" },
            { "op": "xlsx_set_cell", "sheet": { "id": 4 }, "cell": "A2", "value": true },
        ]);
        normalized_patches(&mut patches, 0).unwrap();
        let read: Vec<OfficePatch> = serde_json::from_value(patches).unwrap();
        match &read[0] {
            OfficePatch::XlsxSetCell { sheet, value, expect, .. } => {
                assert_eq!(sheet, &SheetSelector::Name("Sales".into()));
                assert_eq!(value, &Some(pill_office::CellValue::Number(5.0)));
                assert_eq!(expect.as_ref().unwrap().value, Some(pill_office::CellValue::Number(100.0)));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(&read[1], OfficePatch::XlsxSetCell { sheet: SheetSelector::Index(0), value: Some(pill_office::CellValue::Text(t)), .. } if t == "Hi"));
        assert!(matches!(&read[2], OfficePatch::XlsxSetCell { sheet: SheetSelector::Id(4), value: Some(pill_office::CellValue::Bool(true)), .. }));
    }

    #[test]
    fn unknown_fields_and_wrong_shapes_are_said_as_argument_errors() {
        let err = parse::<PatchArgs>(PATCH, json!({ "deliverable": "del_00000000000000000000000000", "base_rev": "x", "patches": [], "summary": "s" })).err().unwrap();
        assert!(err.arguments_wrong(), "{err:?}");
        // `deliverable_propose` always proposes: it takes no `propose_only`.
        let err = parse::<ProposeArgs>(PROPOSE, json!({ "deliverable": "del_00000000000000000000000000", "base_revision": "rev_00000000000000000000000000", "patches": [], "summary": "s", "propose_only": false })).err().unwrap();
        assert!(err.arguments_wrong() && err.message.contains("propose_only"), "{err:?}");
    }

    #[test]
    fn lists_and_texts_are_held_and_say_where() {
        let mut value = json!({ "items": (0..10).collect::<Vec<_>>(), "nested": { "words": "x".repeat(TEXT_MOST + 10) } });
        bounded(&mut value, 3);
        assert_eq!(value["items"].as_array().unwrap().len(), 3);
        assert_eq!((&value["items_total"], &value["items_truncated"]), (&json!(10), &json!(true)));
        assert_eq!(value["nested"]["words"].as_str().unwrap().chars().count(), TEXT_MOST + 1);
    }

    #[test]
    fn parts_that_declare_a_dtd_are_warned_of_by_name() {
        let mut audit = PackageAudit {
            kind: OfficeKind::Docx,
            container: pill_office::Container::Zip,
            content_type: None,
            main_part: None,
            is_encrypted: false,
            has_macros: false,
            has_digital_signatures: false,
            complex_features: Vec::new(),
            recommended_tier: RecommendedTier::InstantSafe,
            external_relationships: Vec::new(),
            external_relationships_truncated: false,
            external_dtd_parts: Vec::new(),
            internal_dtd_parts: Vec::new(),
            oversized_xml_parts: Vec::new(),
            entry_count: 0,
            total_uncompressed: 0,
            entry_hashes: Default::default(),
        };
        assert_eq!(dtd_warning(&audit), None);
        audit.external_dtd_parts = vec!["word/media/image1.svg".into()];
        assert_eq!(dtd_warning(&audit).unwrap(), "1 embedded image or chunk declares a DTD; they are kept as-is and never parsed: word/media/image1.svg");
        audit.external_dtd_parts = (0..12).map(|i| format!("p{i}.svg")).collect();
        let said = dtd_warning(&audit).unwrap();
        assert!(said.starts_with("12 embedded images or chunks declare a DTD") && said.ends_with("p9.svg and 2 more"), "{said}");
        // Illustrator-style internal subsets too, after the external ones.
        audit.external_dtd_parts = vec!["word/media/a.svg".into()];
        audit.internal_dtd_parts = vec!["word/media/ai.svg".into()];
        assert_eq!(dtd_warning(&audit).unwrap(), "2 embedded images or chunks declare a DTD; they are kept as-is and never parsed: word/media/a.svg, word/media/ai.svg");
        audit.external_dtd_parts.clear();
        assert!(dtd_warning(&audit).unwrap().starts_with("1 embedded image or chunk declares a DTD; they are kept as-is and never parsed: word/media/ai.svg"));
    }

    fn bare_audit() -> PackageAudit {
        PackageAudit {
            kind: OfficeKind::Docx,
            container: pill_office::Container::Zip,
            content_type: None,
            main_part: None,
            is_encrypted: false,
            has_macros: false,
            has_digital_signatures: false,
            complex_features: Vec::new(),
            recommended_tier: RecommendedTier::InstantSafe,
            external_relationships: Vec::new(),
            external_relationships_truncated: false,
            external_dtd_parts: Vec::new(),
            internal_dtd_parts: Vec::new(),
            oversized_xml_parts: Vec::new(),
            entry_count: 0,
            total_uncompressed: 0,
            entry_hashes: Default::default(),
        }
    }

    #[test]
    fn an_alt_chunk_says_its_links_and_dtds_are_checked_outside_alone() {
        let mut audit = bare_audit();
        assert_eq!(warning_with(&audit, false), None);
        let alone = warning_with(&audit, true).unwrap();
        assert!(alone.contains("`w:altChunk`") && alone.contains("outer package alone"), "{alone}");
        audit.external_dtd_parts = vec!["word/media/a.svg".into()];
        let both = warning_with(&audit, true).unwrap();
        assert!(both.starts_with("1 embedded image or chunk declares a DTD") && both.contains("; it embeds alternative-format chunks"), "{both}");
        // DL-1A3's feature is the one named.
        assert!(!has_alt_chunk(&audit));
        audit.complex_features = vec![pill_office::ComplexFeature::AltChunk];
        assert!(has_alt_chunk(&audit));
    }

    #[test]
    fn a_paragraphs_exact_is_verbatim_and_cut_at_a_character() {
        use pill_office::OfficeChange as C;
        let text = "Total:\t$5\nnext line";
        let changes = pill_office::OfficeChangeSet {
            kind: OfficeKind::Docx,
            changes: vec![
                C::ParagraphChanged { block_index: 3, para_id: Some("1A2B3C4D".into()), before: "old".into(), after: text.into() },
                C::ParagraphAdded { block_index: 4, para_id: None, text: "é".repeat(EXACT_MOST + 20) },
                C::ParagraphAdded { block_index: 5, para_id: None, text: " \t ".into() },
            ],
            total_changes: 3,
            truncated: false,
            stats: Default::default(),
            parts: Default::default(),
            summary: "3 paragraphs changed".into(),
        };
        let summary = change_set_summary(&changes);
        summary.check().unwrap();
        assert_eq!(summary.selectors.len(), 2, "a blank paragraph is no anchor: {:?}", summary.selectors);
        match &summary.selectors[0] {
            DeliverableSelector::Text { exact, block_id, utf16_start, utf16_end, .. } => {
                assert_eq!(exact, text, "tabs and line breaks kept as written");
                assert_eq!(block_id.as_deref(), Some("1A2B3C4D"));
                assert_eq!((utf16_start, utf16_end), (&None, &None));
            }
            other => panic!("{other:?}"),
        }
        match &summary.selectors[1] {
            DeliverableSelector::Text { exact, .. } => assert_eq!(exact.chars().count(), EXACT_MOST, "cut at a character, nothing added"),
            other => panic!("{other:?}"),
        }
        assert_eq!(excerpt("ab\tc", 3), "ab\t");
        assert_eq!(excerpt("ab", 3), "ab");
    }

    #[test]
    fn a_misspelled_patch_field_is_refused_by_name() {
        let mut patches = json!([{ "op": "xlsx_set_cell", "sheet": "Sales", "cell": "B2", "value": 5, "expected": { "value": 100 } }]);
        let why = normalized_patches(&mut patches, 0).unwrap_err();
        assert!(why.contains("patch 0 has no field `expected`"), "{why}");
        let mut patches = json!([{ "op": "xlsx_set_cell", "sheet": "Sales", "cell": "B2", "value": 5, "expect": { "valu": 100 } }]);
        assert!(normalized_patches(&mut patches, 0).unwrap_err().contains("`expect` has no field `valu`"));
        let mut patches = json!([{ "op": "docx_replace_paragraph", "block_index": 0, "para_id": "1", "expect_text": "a", "new_text": "b" }]);
        normalized_patches(&mut patches, 0).unwrap();
        let err = parse::<PatchArgs>(PATCH, json!({ "deliverable": "del_00000000000000000000000000", "base_revision": "rev_00000000000000000000000000", "patches": [{ "op": "pptx_replace_text", "slide": 0 }], "summary": "s" })).err().unwrap();
        assert!(err.arguments_wrong() && err.message.contains("no field `slide`"), "{err:?}");
    }

    /// What the engine knows and a thread is not offered is refused as it
    /// comes in, by the patch tools and by a revision committed by hand.
    #[test]
    fn an_operation_that_is_not_offered_is_refused_by_name() {
        let shape = json!({ "id": 2 });
        for patch in [
            json!({ "op": "pptx_replace_shape_text", "slide_index": 0, "shape": shape, "new_text": "x" }),
            json!({ "op": "pptx_replace_text_range", "slide_index": 0, "shape": shape, "paragraph_index": 0, "start": 0, "end": 0, "expect_text": "", "new_text": "x" }),
            json!({ "op": "xlsx_set_cell_value", "sheet": { "name": "Sales" }, "cell": "B2", "value": { "type": "number", "value": 5 } }),
        ] {
            serde_json::from_value::<OfficePatch>(patch.clone()).expect("the engine knows it");
            let op = patch["op"].as_str().unwrap();
            let fine = json!({ "op": "docx_set_track_revisions", "enabled": true });
            let says = format!("patch 1's `op` `{op}` is not offered: it is one of xlsx_set_cell, ");
            let patches = json!([fine, patch]);
            let args = json!({ "deliverable": "del_00000000000000000000000000", "base_revision": "rev_00000000000000000000000000", "patches": patches, "summary": "s" });
            for err in [parse::<PatchArgs>(PATCH, args.clone()).err().unwrap(), parse::<ProposeArgs>(PROPOSE, args).err().unwrap()] {
                assert!(err.arguments_wrong() && err.message.contains(&says), "{}", err.message);
            }
            let by_hand = |patches: &Value| {
                let patch_json = json!({ "format": PATCH_FORMAT, "patches": patches }).to_string();
                unoffered_patch(&json!({
                    "deliverable": "del_00000000000000000000000000", "state": "proposed", "summary": "s", "sha256": "0".repeat(64), "byte_size": 1,
                    "content_ref": { "kind": "inline_patch", "patch_json": patch_json },
                }))
            };
            assert!(by_hand(&patches).unwrap().message.contains(&says));
            assert!(by_hand(&json!([fine])).is_none() && by_hand(&json!("x")).is_none());
        }
        let mut none = json!([{ "slide_index": 0 }, 7]);
        normalized_patches(&mut none, 0).expect("serde's to refuse");
    }

    /// Each operation offered reads with every field it is said to take, and
    /// none is offered without its fields.
    #[test]
    fn every_offered_patch_takes_exactly_its_fields() {
        let sample = |field: &str| match field {
            "sheet" => json!("Sales"),
            "value" => json!(5),
            "expect" => json!({ "value": 1 }),
            "track_changes" | "bidi" | "all" | "enabled" | "resolved" | "cascade" => json!(true),
            "revision_ids" => json!(["1"]),
            "block_index" | "row" | "col" | "para_index" | "start" | "end" | "slide_index" | "shape_index" => json!(0),
            _ => json!("x"),
        };
        for op in PATCH_OPS {
            let fields = patch_fields(op).unwrap_or_else(|| panic!("`{op}` has no fields"));
            let mut patch: serde_json::Map<String, Value> = fields.iter().map(|field| (field.to_string(), sample(field))).collect();
            patch.insert("op".into(), json!(op));
            let mut patches = json!([patch]);
            normalized_patches(&mut patches, 0).unwrap();
            serde_json::from_value::<Vec<OfficePatch>>(patches.clone()).unwrap_or_else(|err| panic!("`{op}`: {err}"));
            patches[0]["expected_text"] = json!("x");
            let why = normalized_patches(&mut patches, 0).unwrap_err();
            assert!(why.contains("no field `expected_text`: it takes ") && why.ends_with(&fields.join(", ")), "{why}");
        }
    }

    #[test]
    fn a_comment_or_tracked_change_with_no_date_is_dated_now() {
        let now = 1_798_200_000_999;
        let mut patches = json!([
            { "op": "docx_add_comment", "block_index": 0, "author": "A", "text": "x" },
            { "op": "docx_reply_comment", "parent_comment_id": "1", "author": "A", "text": "x", "date": null },
            { "op": "docx_delete_paragraph", "block_index": 0, "expect_text": "x", "track_changes": true },
            { "op": "docx_delete_paragraph", "block_index": 0, "expect_text": "x", "track_changes": true, "date": "2026-01-01T00:00:00Z" },
            { "op": "docx_delete_paragraph", "block_index": 0, "expect_text": "x", "track_changes": false },
            { "op": "docx_resolve_comment", "comment_id": "1", "resolved": true },
        ]);
        normalized_patches(&mut patches, now).unwrap();
        let dates: Vec<Option<&str>> = patches.as_array().unwrap().iter().map(|p| p.get("date").and_then(Value::as_str)).collect();
        let today = Some("2026-12-25T12:00:00Z");
        assert_eq!(dates, [today, today, today, Some("2026-01-01T00:00:00Z"), None, None]);
    }

    #[test]
    fn a_typed_cell_expect_is_normalized() {
        let mut patches = json!([{ "op": "xlsx_set_cell", "sheet": "Sales", "cell": "B2", "value": "new", "expect": { "type": "text", "value": "old" } }]);
        normalized_patches(&mut patches, 0).unwrap();
        assert_eq!(patches[0]["expect"], json!({ "value": { "type": "text", "value": "old" } }));
    }

    #[test]
    fn a_list_cut_twice_says_its_whole_count() {
        let mut value = json!({ "blocks": (0..400).collect::<Vec<_>>() });
        bounded(&mut value, 50);
        bounded(&mut value, 25);
        assert_eq!((value["blocks"].as_array().unwrap().len(), &value["blocks_total"]), (25, &json!(400)));
    }

    #[test]
    fn an_answer_over_its_size_is_cut_and_says_so() {
        let mut small = json!({ "a": 1 });
        fit(&mut small);
        assert!(small.get("truncated").is_none());
        let rows: Vec<Value> = (0..400).map(|i| json!({ "i": i, "text": "x".repeat(400) })).collect();
        let mut big = json!({ "summary": { "rows": rows }, "deliverable": "del_x" });
        fit(&mut big);
        assert!(serde_json::to_vec(&big).unwrap().len() <= ANSWER_BYTES_MOST, "fits");
        assert_eq!((&big["truncated"], &big["deliverable"]), (&json!(true), &json!("del_x")));
    }

    #[test]
    fn a_pictures_bytes_are_neither_counted_nor_cut() {
        let picture = "QUJD".repeat(ANSWER_BYTES_MOST);
        let mut answer = json!({ "kind": "image", PICTURE_FIELD: picture });
        fit(&mut answer);
        assert_eq!(answer, json!({ "kind": "image", PICTURE_FIELD: picture }), "whole, and nothing said cut");
        // Words over the size beside one: cut as ever, the picture whole.
        let rows: Vec<Value> = (0..400).map(|i| json!({ "i": i, "text": "x".repeat(400) })).collect();
        let mut answer = json!({ "summary": { "rows": rows }, PICTURE_FIELD: picture });
        fit(&mut answer);
        assert_eq!((&answer["truncated"], &answer[PICTURE_FIELD]), (&json!(true), &json!(picture)));
        // The largest one shown leaves the frame 256 KiB for the rest.
        assert_eq!(INLINE_IMAGE_BYTES_MOST.div_ceil(3) * 4, crate::tools::MAX_TOOL_RESULT_FRAME_BYTES - 256 * 1024);
    }

    fn deliverable_row(head: &str) -> Deliverable {
        serde_json::from_value(json!({
            "id": "del_00000000000000000000000000", "name": "Plan.xlsx", "media_type": "x", "scope": "work",
            "source": { "kind": "artifact", "attachment": "att_00000000000000000000000000" },
            "head_revision": head, "revision_count": 3, "created_at": 1, "updated_at": 1, "created_by": { "kind": "hub" }, "rev": 1, "created_rev": 1,
        }))
        .unwrap()
    }

    fn revision_row(id: &str, seq: u64) -> DeliverableRevision {
        serde_json::from_value(json!({
            "id": id, "deliverable": "del_00000000000000000000000000", "seq": seq, "state": "committed",
            "content_ref": { "kind": "inline_patch", "patch_json": "{}" }, "sha256": "0".repeat(64), "byte_size": 1,
            "actor": { "kind": "member", "member": "mem_00000000000000000000000000" }, "summary": "", "created_at": 1, "rev": 1, "created_rev": 1,
        }))
        .unwrap()
    }

    #[test]
    fn a_wake_builds_on_the_head_as_it_is_and_says_a_page_of_proposals_is_one() {
        let r2 = "rev_00000000000000000000000002";
        let r3 = "rev_00000000000000000000000003";
        let stale: Vec<DeliverableRevisionId> = vec![r2.parse().unwrap()];
        // The head moved on past the revision woken about.
        let text = revision_wake_text(&deliverable_row(r3), &revision_row(r2, 2), None, None, &stale, true, false);
        assert!(text.contains(&format!("The head has moved on since, to {r3}.")), "{text}");
        assert!(text.contains("stale against the head (1+)") && text.contains(&format!("patch against base_revision {r3}")), "{text}");
        // The head is the revision woken about.
        let text = revision_wake_text(&deliverable_row(r3), &revision_row(r3, 3), None, None, &[], false, false);
        assert!(!text.contains("moved on") && text.ends_with(&format!("Patch against base_revision {r3}.\n")), "{text}");
    }

    #[test]
    fn a_wake_tells_a_reader_how_to_look_and_never_to_write() {
        let r3 = "rev_00000000000000000000000003";
        let stale: Vec<DeliverableRevisionId> = vec!["rev_00000000000000000000000002".parse().unwrap()];
        for (stale, more) in [(stale.clone(), false), (Vec::new(), false)] {
            let text = revision_wake_text(&deliverable_row(r3), &revision_row(r3, 3), None, None, &stale, more, true);
            assert!(text.contains(READER_LINE) && !text.contains("deliverable_patch") && !text.contains("atch against"), "{text}");
        }
        let text = notes_wake_text(&deliverable_row(r3), &[], Some(&r3.parse().unwrap()), true, true);
        assert!(text.contains(READER_LINE) && !text.contains("deliverable_note_update") && !text.contains("deliverable_patch"), "{text}");
        let text = notes_wake_text(&deliverable_row(r3), &[], Some(&r3.parse().unwrap()), true, false);
        assert!(text.contains("deliverable_note_update") && !text.contains(READER_LINE), "{text}");
    }

    fn note_row(id: &str, body: &str, voice: bool) -> DeliverableNote {
        serde_json::from_value(json!({
            "id": id, "deliverable": "del_00000000000000000000000000", "revision": "rev_00000000000000000000000003",
            "selector": { "kind": "whole" }, "body": body, "author": { "kind": "member", "member": "mem_00000000000000000000000000" },
            "voice": voice, "batch_state": "sent", "created_at": 1, "updated_at": 1, "rev": 1, "created_rev": 1,
        }))
        .unwrap()
    }

    /// A spoken note is told as one ("(dictated)", and once how to read it); its body stays the person's words alone.
    #[test]
    fn a_dictated_note_is_told_as_dictated_without_a_signature_in_its_body() {
        let r3 = "rev_00000000000000000000000003";
        let (spoken, typed) = (note_row("dnt_00000000000000000000000001", "make the header bolder", true), note_row("dnt_00000000000000000000000002", "Round to thousands", false));
        let text = notes_wake_text(&deliverable_row(r3), &[spoken.clone(), typed.clone()], Some(&r3.parse().unwrap()), true, false);
        assert!(text.contains(&format!("1. {} at the whole deliverable [exact] (on {r3}) (dictated): make the header bolder\n", spoken.id)), "{text}");
        assert!(text.contains(&format!("2. {} at the whole deliverable [exact] (on {r3}): Round to thousands\n", typed.id)), "{text}");
        assert_eq!(text.matches(DICTATED_NOTES_LINE).count(), 1, "{text}");
        assert!(!text.contains(pill_proto::attach::DICTATION_SIGNATURE), "{text}");
        // None spoken: no word on dictation at all.
        let text = notes_wake_text(&deliverable_row(r3), &[typed], Some(&r3.parse().unwrap()), true, false);
        assert!(!text.contains("dictated"), "{text}");
        // Even cut to fit, the line on how to read them stays (it follows the reference).
        let long = note_row("dnt_00000000000000000000000003", &"x".repeat(WAKE_NOTE_BODY_MOST), true);
        let many: Vec<DeliverableNote> = std::iter::repeat_n(long, WAKE_MOST / WAKE_NOTE_BODY_MOST + 4).collect();
        let text = notes_wake_text(&deliverable_row(r3), &many, Some(&r3.parse().unwrap()), true, false);
        assert!(text.chars().count() <= WAKE_MOST && text.contains(DICTATED_NOTES_LINE), "{}", text.len());
        // A note past what a wake previews is never passed off as whole: cut with a mark naming how to read it.
        let body = (0..1_000).map(|n| format!("Paragraph {n}: bolder header.")).collect::<Vec<_>>().join("\n\n");
        assert!(body.chars().count() > 25_000);
        let longest = note_row("dnt_00000000000000000000000004", &body, false);
        let text = notes_wake_text(&deliverable_row(r3), std::slice::from_ref(&longest), Some(&r3.parse().unwrap()), true, false);
        assert!(text.contains(&format!("\u{2026} [truncated in wake \u{2014} call deliverables_notes to read full note {}]", longest.id)), "{text}");
        assert!(text.contains("Paragraph 0: bolder header.") && !text.contains("Paragraph 999"), "{text}");
        assert!(text.contains("`deliverables_notes` (`note`, `include_replies`) reads a thread whole"), "{text}");
        assert_eq!(longest.body, body, "the note itself is whole");
    }

    /// A note written before the flag reads as typed, and a typed one is stored without it.
    #[test]
    fn a_notes_voice_flag_is_left_out_unless_spoken() {
        let typed = note_row("dnt_00000000000000000000000002", "Round", false);
        assert!(serde_json::to_value(&typed).unwrap().get("voice").is_none());
        let mut old = serde_json::to_value(&typed).unwrap();
        old.as_object_mut().unwrap().remove("voice");
        assert!(!serde_json::from_value::<DeliverableNote>(old).unwrap().voice);
        assert_eq!(serde_json::to_value(note_row("dnt_00000000000000000000000001", "x", true)).unwrap()["voice"], true);
    }

    #[test]
    fn a_line_diff_past_its_bound_never_says_nothing_changed() {
        let many: String = (0..DIFF_LINES_MOST).map(|i| format!("{i}\n")).collect();
        let (a, b) = (format!("{many}tail-a"), format!("{many}tail-b"));
        let diff = line_diff(&a, &b, 5);
        assert_eq!(diff["truncated_input"], true);
        assert!(diff["summary"].as_str().unwrap().contains("not compared and differ"), "{diff}");
    }

    #[test]
    fn a_line_diff_keeps_the_common_ends() {
        let diff = line_diff("a\nb\nc\nd", "a\nB\nc\nd", 50);
        assert_eq!(diff["removed"], json!([{ "line": 2, "text": "b" }]));
        assert_eq!(diff["added"], json!([{ "line": 2, "text": "B" }]));
        assert_eq!(line_diff("same", "same", 50)["summary"], "No line changes");
    }

    #[test]
    fn utf16_texts_are_compared_line_by_line() {
        let marked = |text: &str, unit: fn(u16) -> [u8; 2]| -> Vec<u8> { std::iter::once(0xFEFF).chain(text.encode_utf16()).flat_map(unit).collect() };
        let (a, b) = ("one\r\ndeux é\r\n三 🎬\r\n", "one\r\ntwo\r\n三 🎬\r\n");
        for (unit, encoding) in [(u16::to_le_bytes as fn(u16) -> [u8; 2], "utf-16le"), (u16::to_be_bytes, "utf-16be")] {
            // Both in it: as the same texts in UTF-8.
            let diff = compare(&marked(a, unit), &marked(b, unit), 50).unwrap();
            assert_eq!(diff, compare(a.as_bytes(), b.as_bytes(), 50).unwrap());
            assert_eq!((&diff["kind"], &diff["lines"]["removed"], &diff["lines"]["added"]), (&json!("text"), &json!([{ "line": 2, "text": "deux é" }]), &json!([{ "line": 2, "text": "two" }])));
            // Only saved in another encoding, marked or not: never "nothing changed".
            for utf8 in [a.to_owned(), format!("\u{FEFF}{a}")] {
                let diff = compare(utf8.as_bytes(), &marked(a, unit), 50).unwrap();
                assert_eq!(diff["summary"], format!("No line changes; encoding changed from utf-8 to {encoding}"));
                assert_eq!((&diff["from_encoding"], &diff["to_encoding"], &diff["lines"]["removed"], &diff["lines"]["added"]), (&json!("utf-8"), &json!(encoding), &json!([]), &json!([])));
            }
            // A mark alone makes no text of what follows it.
            assert_eq!(compare(&marked("a\0b", unit), &marked(a, unit), 50).unwrap()["kind"], "binary");
        }
    }

    #[test]
    fn a_change_of_encoding_is_said_whichever_way_it_goes() {
        let marked = |text: &str, unit: fn(u16) -> [u8; 2]| -> Vec<u8> { std::iter::once(0xFEFF).chain(text.encode_utf16()).flat_map(unit).collect() };
        let saved = |text: &str| [(text.as_bytes().to_vec(), "utf-8"), (marked(text, u16::to_le_bytes), "utf-16le"), (marked(text, u16::to_be_bytes), "utf-16be")];
        let (a, b) = ("one\r\ndeux é\r\n三 🎬\r\n", "one\r\ntwo\r\n三 🎬\r\n");
        for (before, from) in saved(a) {
            for ((same, to), (edited, _)) in saved(a).into_iter().zip(saved(b)) {
                if from == to {
                    continue;
                }
                let diff = compare(&before, &same, 50).unwrap();
                assert_eq!(diff["summary"], format!("No line changes; encoding changed from {from} to {to}"));
                assert_eq!((&diff["kind"], &diff["from_encoding"], &diff["to_encoding"], &diff["lines"]["removed"], &diff["lines"]["added"]), (&json!("text"), &json!(from), &json!(to), &json!([]), &json!([])));
                // With a line edited too: that line alone, and the encoding.
                let diff = compare(&before, &edited, 50).unwrap();
                assert_eq!(diff["summary"], format!("Lines changed from line 2: +1 −1; encoding changed from {from} to {to}"));
                assert_eq!((&diff["from_encoding"], &diff["to_encoding"]), (&json!(from), &json!(to)));
                assert_eq!((&diff["lines"]["removed"], &diff["lines"]["added"]), (&json!([{ "line": 2, "text": "deux é" }]), &json!([{ "line": 2, "text": "two" }])));
            }
        }
    }

    #[test]
    fn bytes_that_differ_are_never_said_unchanged() {
        for unit in [u16::to_le_bytes as fn(u16) -> [u8; 2], u16::to_be_bytes] {
            let marked = |text: &str, stray: &[u8]| -> Vec<u8> { std::iter::once(0xFEFF).chain(text.encode_utf16()).flat_map(unit).chain(stray.iter().copied()).collect() };
            // A stray last byte reads as U+FFFD, whichever it is; the ends of
            // lines are no line's text.
            for (before, after) in [(marked("one\ntwo", b"a"), marked("one\ntwo", b"b")), (marked("one\ntwo", b"a"), marked("one\ntwo\u{FFFD}", b"")), (marked("one\r\ntwo\r\n", b""), marked("one\ntwo\n", b""))] {
                let diff = compare(&before, &after, 50).unwrap();
                assert_eq!((&diff["kind"], &diff["summary"]), (&json!("text"), &json!("No line changes; the bytes differ")), "{diff}");
                assert_eq!((&diff["from_size"], &diff["to_size"], &diff["lines"]["removed"], &diff["lines"]["added"]), (&json!(before.len()), &json!(after.len()), &json!([]), &json!([])));
            }
            // The same bytes, and a line that changed, are said as ever.
            let same = marked("one\ntwo", b"a");
            let diff = compare(&same, &same, 50).unwrap();
            assert!(diff["summary"] == "No line changes" && diff.get("from_size").is_none(), "{diff}");
            let diff = compare(&same, &marked("one\nthree", b"b"), 50).unwrap();
            assert!(diff["summary"] == "Lines changed from line 2: +1 −1" && diff.get("from_size").is_none(), "{diff}");
        }
        // UTF-8 alike: the ends of lines, or the last newline alone.
        for (before, after) in [("one\r\ntwo\r\n", "one\ntwo\n"), ("one\ntwo\n", "one\ntwo")] {
            let diff = compare(before.as_bytes(), after.as_bytes(), 50).unwrap();
            assert_eq!((&diff["kind"], &diff["summary"]), (&json!("text"), &json!("No line changes; the bytes differ")), "{diff}");
            assert_eq!((&diff["from_size"], &diff["to_size"], &diff["lines"]["removed"], &diff["lines"]["added"]), (&json!(before.len()), &json!(after.len()), &json!([]), &json!([])));
        }
        let diff = compare(b"one\r\n", b"one\r\n", 50).unwrap();
        assert!(diff["summary"] == "No line changes" && diff.get("from_size").is_none(), "{diff}");
        let diff = compare(b"one\r\ntwo\r\n", b"one\nthree\n", 50).unwrap();
        assert!(diff["summary"] == "Lines changed from line 2: +1 −1" && diff.get("from_size").is_none(), "{diff}");
    }

    /// With every permit held, only a file with a UTF-16 mark waits for one.
    #[tokio::test(start_paused = true)]
    async fn only_a_utf16_mark_waits_for_a_heavy_permit() {
        let engine = Deliverables::new(MemoryByteSource::new(), MemoryLeases::new());
        let held = engine.heavy.clone().acquire_many_owned(HEAVY_MOST as u32).await.unwrap();
        let soon = std::time::Duration::from_secs(5);
        for binary in [&b"%PDF-1.7\n\xE2\xE3\xCF\xD3"[..], b"\xFF\xFB\x90\x00", b"\xFF", b"\xDE\xAD\xBE\xEF"] {
            assert_eq!(tokio::time::timeout(soon, engine.read_text(binary.to_vec())).await.expect("no permit is waited for").unwrap(), None, "{binary:02x?}");
        }
        assert_eq!(tokio::time::timeout(soon, engine.read_text(b"text".to_vec())).await.expect("no permit is waited for").unwrap(), Some(("text".to_owned(), UTF_8)));
        let marked = [&b"\xFF\xFEh\0i\0"[..], b"\xFE\xFF\0h\0i"];
        for bytes in marked {
            assert!(tokio::time::timeout(soon, engine.read_text(bytes.to_vec())).await.is_err(), "decoded without a permit: {bytes:02x?}");
        }
        drop(held);
        for (bytes, encoding) in marked.into_iter().zip(["utf-16le", "utf-16be"]) {
            assert_eq!(engine.read_text(bytes.to_vec()).await.unwrap(), Some(("hi".to_owned(), encoding)));
        }
    }

    /// What commits hold is shared out by size: large ones never more than
    /// their part, one that does not fit waiting its turn; a small one let in
    /// beside them; and neither they nor saves ever wait on the other's.
    #[tokio::test]
    async fn commits_share_a_budget_of_their_own_by_size() {
        use futures_util::FutureExt;
        const MIB: u64 = 1 << 20;
        let engine = Deliverables::new(MemoryByteSource::new(), MemoryLeases::new());
        let (budget, until) = (&engine.commit_held, tokio::time::Instant::now() + COMMIT_HELD_WAIT);
        assert_eq!((budget.small.available_permits() + budget.large.available_permits()) as u64 * COMMIT_UNIT, COMMIT_HELD_MOST);

        let mut large: Vec<_> = [64, 64, 64, 40].map(|mib| budget.large_now(mib * MIB).unwrap_or_else(|| panic!("{mib} MiB waits"))).into();
        let mut next = Box::pin(budget.large(8 * MIB + 1, until));
        assert!((&mut next).now_or_never().is_none(), "a byte too many is let in");
        assert!(budget.large_now(MIB).is_none(), "nor does one that would fit pass one that waits");
        let small: Vec<_> = (0..COMMIT_HELD_SMALL / COMMIT_UNIT).map(|n| budget.piece(until).now_or_never().unwrap_or_else(|| panic!("small commit {n} waits on large ones")).ok().unwrap()).collect();
        assert!(budget.piece(until).now_or_never().is_none(), "small ones have a most too");
        let mut saves = Vec::new();
        for n in 0..crate::file_save::WHOLE_SAVES_MOST {
            saves.push(engine.whole_save(WholeTo::Save).now_or_never().unwrap_or_else(|| panic!("save {n} waits on commits")).unwrap());
        }
        large.pop();
        let next = next.now_or_never().expect("let in once there is room, every save's held").ok().unwrap();
        assert_eq!(budget.large.available_permits(), 240 - 3 * 64 - 9, "what it holds, in whole MiB");
        drop((large, small, next));
        assert_eq!((budget.small.available_permits(), budget.large.available_permits()), (16, 240), "all given back");
    }

    /// A commit waits for its share so long and no longer, is told to try
    /// again, and leaves nothing held or waiting.
    #[tokio::test(start_paused = true)]
    async fn a_commit_waits_for_its_share_only_so_long() {
        let budget = CommitBudget::new();
        let began = tokio::time::Instant::now();
        let all = budget.large_now(COMMIT_HELD_MOST - COMMIT_HELD_SMALL).unwrap();
        let late = budget.large(2 << 20, began + COMMIT_HELD_WAIT).await.err().expect("let in past the most");
        assert_eq!((late.code, &late.extra["retryable"], began.elapsed()), ("unavailable", &json!(true), COMMIT_HELD_WAIT), "{late:?}");
        assert!(late.message.contains("Try again") && late.message.chars().count() <= 160, "whole on a render's card: {}", late.message);
        drop(all);
        assert_eq!(budget.large.available_permits(), 240);
        budget.large_now(COMMIT_HELD_MOST - COMMIT_HELD_SMALL).expect("nothing of the one given up on is left");
    }

    /// A commit's share covers the file it lands on where that is read whole
    /// beside its own bytes, and only there.
    #[test]
    fn a_commits_share_covers_the_file_it_lands_on() {
        struct PutsBackItself;
        impl DeliverableByteSource for PutsBackItself {
            fn read_source<'a>(&'a self, _: &'a Actor, _: &'a Deliverable) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
                unreachable!()
            }
            fn read_content<'a>(&'a self, _: &'a Actor, _: &'a Deliverable, _: &'a RevisionContentRef) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
                unreachable!()
            }
            fn can_write(&self, _: &Deliverable) -> bool {
                true
            }
            fn write_back<'a>(&'a self, _: &'a Actor, _: &'a Deliverable, _: &'a [u8], _: &'a str, _: Option<&'a str>, _: tokio::time::Instant) -> BoxFut<'a, Result<WrittenBack, ByteSourceError>> {
                unreachable!()
            }
            fn needs_undo_bytes(&self) -> bool {
                false
            }
        }
        let node = DeliverableSource::Node { node: "nod_00000000000000000000000001".parse().unwrap(), place: None, path: "/w/book.xlsx".into() };
        let kept = DeliverableSource::Artifact { attachment: "att_00000000000000000000000001".parse().unwrap() };
        let head: DeliverableRevisionId = "rev_00000000000000000000000001".parse().unwrap();
        let memory = MemoryByteSource::new();
        for (source, head, state, hubs, undone) in [
            (&node, None, RevisionState::Committed, BYTES_MOST, BYTES_MOST),
            (&node, Some(&head), RevisionState::Committed, 0, BYTES_MOST),
            (&node, None, RevisionState::Proposed, 0, 0),
            (&node, Some(&head), RevisionState::Proposed, 0, 0),
            (&kept, None, RevisionState::Committed, 0, 0),
            (&kept, Some(&head), RevisionState::Committed, 0, BYTES_MOST),
        ] {
            let deliverable = Deliverable { source: source.clone(), head_revision: head.cloned(), ..deliverable_row("rev_00000000000000000000000001") };
            let most = (existing_read_most(&PutsBackItself, &deliverable, state), existing_read_most(memory.as_ref(), &deliverable, state));
            assert_eq!(most, (hubs, undone), "{source:?} {head:?} {state:?}");
        }
    }

    #[test]
    fn a_change_set_keeps_only_selectors_the_record_takes() {
        use pill_office::OfficeChange as C;
        let changes = pill_office::OfficeChangeSet {
            kind: OfficeKind::Xlsx,
            changes: vec![
                C::CellChanged { sheet_id: 1, sheet_name: "Sales".into(), cell: "B4".into(), before_value: pill_office::CellValue::Number(1.0), after_value: pill_office::CellValue::Number(2.0), before_formula: None, after_formula: None },
                C::CellChanged { sheet_id: 1, sheet_name: "Sales".into(), cell: "B4".into(), before_value: pill_office::CellValue::Number(1.0), after_value: pill_office::CellValue::Number(2.0), before_formula: None, after_formula: None },
                C::ParagraphChanged { block_index: 0, para_id: None, before: "x".into(), after: "  ".into() },
                C::SlideTextChanged { slide_id: 256, slide_index: 1, shape_index: 0, shape_name: None, before: "a".into(), after: "b".into() },
                C::CommentAdded { id: "1".into(), author: None, text: "c".into() },
            ],
            total_changes: 5,
            truncated: false,
            stats: Default::default(),
            parts: Default::default(),
            summary: "1 cell changed".into(),
        };
        let summary = change_set_summary(&changes);
        assert_eq!(summary.changed_count, 5);
        assert_eq!(summary.selectors.len(), 3, "{:?}", summary.selectors);
        summary.check().unwrap();
        assert_eq!(selector_words(&summary.selectors[0]), "cells Sales!B4");
        assert_eq!(selector_words(&summary.selectors[2]), "slide_index 1");
    }

    #[test]
    fn geometry_selector_words_name_the_picture_and_the_pin_box_or_whole_image() {
        let geo = |x: f64, y: f64, w: f64, h: f64, label: Option<&str>| DeliverableSelector::Geometry { x, y, w, h, label: label.map(str::to_owned) };
        assert_eq!(selector_words(&geo(0.0, 0.0, 1.0, 1.0, None)), "whole image");
        assert_eq!(selector_words(&geo(0.0, 0.0, 1.0, 1.0, Some("Desktop — Dark"))), "Desktop — Dark — whole image");
        assert_eq!(selector_words(&geo(0.42, 0.68, 0.0, 0.0, None)), "pin at 42% across, 68% down (x 0.42 y 0.68)");
        assert_eq!(selector_words(&geo(0.42, 0.68, 0.0, 0.0, Some("Chart"))), "Chart — pin at 42% across, 68% down (x 0.42 y 0.68)");
        assert_eq!(
            selector_words(&geo(0.35, 0.61, 0.29, 0.06, Some("Expanded Interrupted run"))),
            "Expanded Interrupted run — box at 35% across, 61% down, 29% wide, 6% high (x 0.35 y 0.61 w 0.29 h 0.06)"
        );
        assert_eq!(selector_words(&geo(0.35, 0.61, 0.29, 0.06, None)), "box at 35% across, 61% down, 29% wide, 6% high (x 0.35 y 0.61 w 0.29 h 0.06)");
        // A blank label is no label; a long one is cut, never the coordinates.
        assert_eq!(selector_words(&geo(0.1, 0.2, 0.0, 0.0, Some("   "))), "pin at 10% across, 20% down (x 0.10 y 0.20)");
        let long = "x".repeat(200);
        let words = selector_words(&geo(0.1, 0.2, 0.3, 0.4, Some(&long)));
        assert!(words.ends_with("— box at 10% across, 20% down, 30% wide, 40% high (x 0.10 y 0.20 w 0.30 h 0.40)"), "{words}");
        assert!(words.chars().count() < 200, "{words}");
    }

    #[test]
    fn a_saved_summary_always_keeps_the_replaced_versions_note() {
        let note = " (the version it replaced is kept on the machine as 1900000000000-000000000001)";
        assert_eq!(saved_summary("North to five", None), "North to five");
        assert_eq!(saved_summary("North to five", Some("1900000000000-000000000001")), format!("North to five{note}"));
        let long = "x".repeat(pill_proto::REVISION_SUMMARY_MOST);
        let saved = saved_summary(&long, Some("1900000000000-000000000001"));
        assert!(saved.ends_with(note), "{saved}");
        assert!(saved.starts_with("xxx") && saved.contains('…'), "{saved}");
        assert_eq!(saved.chars().count(), pill_proto::REVISION_SUMMARY_MOST);
        pill_proto::revision_summary(&saved).unwrap();
    }

    #[test]
    fn only_an_absolute_path_on_its_machine_is_written() {
        for absolute in ["/srv/finance/q3.xlsx", "file:///srv/q3.xlsx", "C:\\Users\\a\\q3.xlsx", "d:/q3.xlsx", "\\\\share\\q3.xlsx"] {
            assert!(absolute_on_machine(absolute), "{absolute}");
        }
        // Under the home folder, as the machine's own reads and writes
        // name one (`~`, `~/…`, `~\\…`): full, never a write refused.
        for home in ["~", "~/q3.xlsx", " ~/Documents/q3.xlsx ", "~\\Documents\\q3.xlsx", "file://~/q3.xlsx"] {
            assert!(absolute_on_machine(home), "{home}");
        }
        for relative in ["q3.xlsx", "finance/q3.xlsx", "./q3.xlsx", "~q3.xlsx", "~user/q3.xlsx", "C:q3.xlsx", ""] {
            assert!(!absolute_on_machine(relative), "{relative}");
        }
    }

    #[test]
    fn a_thread_reads_inside_its_folders_alone_and_never_a_secret() {
        let within = vec!["/srv/finance".to_owned(), "~/work".to_owned()];
        for ok in ["/srv/finance/q3.xlsx", "file:///srv/finance/q3.xlsx", "/srv/finance/./deep/q3.xlsx", "~/work/plan.docx"] {
            assert_eq!(thread_read_refused(ok, &within, "", None), None, "{ok}");
        }
        let refused = |path: &str| thread_read_refused(path, &within, "", None).unwrap_or_else(|| panic!("{path} was let through"));
        for outside in ["/srv/payroll/salaries.xlsx", "/srv/financeX/q3.xlsx", "/srv", "~/other/plan.docx"] {
            assert!(refused(outside).contains("outside the folders"), "{outside}");
        }
        assert!(refused("/srv/finance/../payroll/salaries.xlsx").contains("`..`"));
        assert!(refused("finance/q3.xlsx").contains("not a full path"));
        // Inside its folders or not, a secret is never read.
        let home = vec!["~".to_owned(), "/srv/finance".to_owned()];
        for secret in ["~/.ssh/id_ed25519", "/srv/finance/.ssh/id_rsa", "/etc/shadow"] {
            assert!(thread_read_refused(secret, &home, "", None).is_some_and(|why| why.contains("secrets")), "{secret}");
        }
        assert!(secret_path("/home/a/.ssh/config") && !secret_path("/srv/finance/q3.xlsx"));
        // Nor as a drive that folds letters reads it.
        for secret in ["~/.\u{17F}sh/id_rsa", "~/.p\u{200B}ill/hub/record.db", "/srv/finance/.g\u{200B}it/hooks/pre-commit", "/etc/\u{200B}/shadow", "~/.\u{200B}/.pill/node/keys.db"] {
            assert!(secret_path(secret), "{secret:?}");
            assert!(thread_read_refused(secret, &home, "", None).is_some_and(|why| why.contains("secrets")), "{secret:?}");
        }
        assert!(!secret_path("/srv/finance/stra\u{DF}e.xlsx"));
        // A Windows path is compared with its `\` read as `/`.
        let drive = vec!["C:/work".to_owned()];
        assert_eq!(thread_read_refused("C:\\work\\q3.xlsx", &drive, "", None), None);
        assert_eq!(thread_read_refused("C:\\work\\deep\\q3.xlsx", &["C:\\work".to_owned()], "", None), None);
        assert!(thread_read_refused("C:\\workX\\q3.xlsx", &drive, "", None).is_some_and(|why| why.contains("outside the folders")));
        assert!(thread_read_refused("C:\\work\\..\\payroll.xlsx", &drive, "", None).is_some_and(|why| why.contains("`..`")));
    }

    /// A thread reads in its own folder in Pill's state, worktree or not;
    /// in one of a thread it comes from only inside the folders it may
    /// read (the one it works in, or was passed), never the rest of it;
    /// never another thread's, never a secret inside its own, never the
    /// rest of Pill's state.
    #[test]
    fn a_thread_reads_its_own_folder_in_pills_state_and_no_other_threads() {
        let own: ThreadId = pill_proto::IdGen::new().id(1_900_000_000_000);
        let parent: ThreadId = pill_proto::IdGen::new().id(1_900_000_000_001);
        let other: ThreadId = pill_proto::IdGen::new().id(1_900_000_000_002);
        let me = own.as_str();
        let nothing: Vec<String> = Vec::new();
        for ok in [format!("~/.pill/node/threads/{own}/tree/q3.xlsx"), format!("/Users/ana/.pill/node/threads/{own}/tree/q3.xlsx"), format!("/home/ana/.pill/node/threads/{own}/q3.xlsx")] {
            assert_eq!(thread_read_refused(&ok, &nothing, me, None), None, "{ok}");
            assert!(!secret_path(&ok), "a thread's own folder is not a secret: {ok}");
        }
        // A lookalike of it is Pill's state, and no thread's folder.
        let like = format!("~/.p\u{200B}ill/node/threads/{own}/tree/q3.xlsx");
        assert!(secret_path(&like) && thread_read_refused(&like, &nothing, me, None).is_some_and(|why| why.contains("secrets")));
        assert_eq!(own_workspace(&format!("/Users/ana/.pill/node/threads/{own}/tree/q3.xlsx"), me, None), Some(format!("/Users/ana/.pill/node/threads/{own}")));
        assert_eq!(own_workspace(&format!("~/.pill/node/threads/{parent}/tree/q3.xlsx"), me, None), None);
        assert_eq!(own_workspace(&format!("~/.pill/node/threads/{other}/tree/q3.xlsx"), me, None), None);
        // The folder of a thread it comes from: not its own, so only inside
        // the folders it may read.
        let starters = format!("~/.pill/node/threads/{parent}/tree/plan.docx");
        assert!(thread_read_refused(&starters, &nothing, me, None).is_some_and(|why| why.contains("outside the folders")), "{starters}");
        let works_in = vec![format!("~/.pill/node/threads/{parent}/tree")];
        assert_eq!(thread_read_refused(&starters, &works_in, me, None), None);
        for beside in [format!("~/.pill/node/threads/{parent}/notes.md"), format!("~/.pill/node/threads/{parent}/other/plan.docx")] {
            assert!(thread_read_refused(&beside, &works_in, me, None).is_some_and(|why| why.contains("outside the folders")), "{beside}");
        }
        // Another thread's: not a secret, but none of its folders.
        let theirs = format!("~/.pill/node/threads/{other}/tree/q3.xlsx");
        assert!(thread_read_refused(&theirs, &nothing, me, None).is_some_and(|why| why.contains("outside the folders")), "{theirs}");
        // A key inside its own, and the rest of Pill's state: secrets.
        for secret in [format!("~/.pill/node/threads/{own}/tree/.ssh/id"), format!("/Users/ana/.pill/node/threads/{own}/.aws/credentials"), "~/.pill/node/keys.db".to_owned(), "~/.pill/node/threads".to_owned()] {
            assert!(thread_read_refused(&secret, &["~".to_owned()], me, None).is_some_and(|why| why.contains("secrets")), "{secret}");
            assert!(secret_path(&secret), "{secret}");
        }
        assert!(thread_read_refused(&format!("~/.pill/node/threads/{own}/../{other}/x"), &nothing, me, None).is_some_and(|why| why.contains("`..`")));
    }

    /// In its cloud sandbox a thread's `file_path` is read inside its
    /// workspace there, the folder it works in, and its own folder in
    /// Pill's state (named in `within` only when the path lies in it):
    /// never `..`, a path not named in full, one that holds secrets,
    /// another thread's folder in Pill's state, nor the rest of the sandbox
    /// (`/etc`, `/proc`, its home).
    #[test]
    fn a_sandbox_threads_file_is_read_inside_its_workspace_its_folder_and_its_own_state_alone() {
        let mut ids = pill_proto::IdGen::new();
        let own: ThreadId = ids.id(1_900_000_000_000);
        let other: ThreadId = ids.id(1_900_000_000_001);
        let me = own.as_str();
        let workspace = "/home/pill/work/thread";
        let just = vec![workspace.to_owned()];
        // (i) Its workspace.
        for ok in ["/home/pill/work/thread/report.pdf", "/home/pill/work/thread/out/deep/chart.png", "file:///home/pill/work/thread/a.md", " /home/pill/work/thread/a.md "] {
            assert_eq!(sandbox_reach_of(ok, workspace, None, me), Ok(just.clone()), "{ok}");
        }
        // (ii) Its own folder in Pill's state, by either name: that root
        // named for the sandbox to read it in.
        for (path, root) in [
            (format!("~/.pill/node/threads/{own}/tree/q3.xlsx"), format!("~/.pill/node/threads/{own}")),
            (format!("/home/pill/.pill/node/threads/{own}/notes.md"), format!("/home/pill/.pill/node/threads/{own}")),
        ] {
            assert_eq!(sandbox_reach_of(&path, workspace, None, me), Ok(vec![workspace.to_owned(), root]), "{path}");
        }
        // (iii) The folder it works in, its row's: named beside its
        // workspace, once.
        let folder = "/srv/finance".to_owned();
        assert_eq!(sandbox_reach_of("/srv/finance/notes.md", workspace, Some(folder.clone()), me), Ok(vec![workspace.to_owned(), folder.clone()]));
        assert_eq!(sandbox_reach_of("/home/pill/work/thread/a.md", workspace, Some(workspace.to_owned()), me), Ok(just.clone()), "named once");
        assert!(sandbox_reach_of("/srv/finance/notes.md", workspace, None, me).is_err(), "only as the folder it works in");
        for (path, said) in [
            ("/home/pill/work/thread/../other/x.md", "`..`"),
            ("/home/pill/work/thread/out/../../x.md", "`..`"),
            ("report.pdf", "not a full path"),
            ("./report.pdf", "not a full path"),
            ("/etc/passwd", "outside"),
            ("/proc/self/environ", "outside"),
            ("/home/pill/work/threadX/x.md", "outside"),
            ("/home/pill/work", "outside"),
            ("/srv/other/x.md", "outside"),
            ("~/.ssh/id_ed25519", "secrets"),
            ("/home/pill/work/thread/.ssh/id_ed25519", "secrets"),
        ] {
            let why = sandbox_reach_of(path, workspace, Some(folder.clone()), me).err().unwrap_or_else(|| panic!("{path} was let through"));
            assert!(why.contains(said), "{path}: {why}");
        }
        // Another thread's folder in Pill's state, outside its line.
        for path in [format!("~/.pill/node/threads/{other}/tree/q3.xlsx"), format!("/home/pill/.pill/node/threads/{other}/notes.md"), format!("~/.pill/node/threads/{own}/../{other}/x")] {
            assert!(sandbox_reach_of(&path, workspace, Some(folder.clone()), me).is_err(), "{path}");
        }
    }

    /// A `file_path` is read where the thread runs: in its cloud sandbox
    /// (one provider, any, a list, or the one it helps in over a sandbox's
    /// link), whatever machine its row still names; nowhere in an isolated
    /// VM or on no machine; else on its machine.
    #[test]
    fn a_commits_file_is_read_in_a_sandbox_never_on_the_machine_its_row_names() {
        use pill_proto::command::{Command, ThreadCreate};
        use pill_proto::targets::ExecTarget;
        use pill_record::{RecordStore, SqliteStore};

        let mut store = SqliteStore::in_memory().unwrap();
        let now = 1_800_000_000_000;
        let member: pill_proto::MemberId = store.init("A workspace", "The owner", now).unwrap();
        let create = Command::ThreadCreate(serde_json::from_value::<ThreadCreate>(json!({ "title": "Commit it" })).unwrap());
        let made = store.apply(&pill_proto::Envelope::new("c1", Actor::Member { member }, create), now).unwrap().output;
        let Output::Created { row } = made else { panic!("{made:?}") };
        let row = store.find::<Thread>(&row.id).unwrap().unwrap();
        let machine: pill_proto::NodeId = pill_proto::IdGen::new().id(9);
        let provider: pill_proto::SandboxProviderId = pill_proto::IdGen::new().id(10);
        let on = |target: Option<ExecTarget>| Thread { target, node: Some(machine.clone()), ..row.clone() };
        for target in [ExecTarget::Sandbox { provider: provider.clone() }, ExecTarget::SandboxAuto, ExecTarget::SandboxChain { providers: vec![provider.clone(), pill_proto::IdGen::new().id(11)] }] {
            assert_eq!(file_at(&store, &on(Some(target.clone())), false).unwrap(), FileAt::Sandbox, "{target:?}");
        }
        assert_eq!(file_at(&store, &on(Some(ExecTarget::Vm { node: machine.clone() })), false).unwrap(), FileAt::Nowhere, "an isolated VM reads none");
        assert_eq!(file_at(&store, &on(Some(ExecTarget::Vm { node: machine.clone() })), true).unwrap(), FileAt::Nowhere, "nor whatever link it is known by");
        assert_eq!(file_at(&store, &on(Some(ExecTarget::Node { node: machine.clone() })), false).unwrap(), FileAt::Machine(machine.clone()));
        assert_eq!(file_at(&store, &on(None), false).unwrap(), FileAt::Machine(machine.clone()));
        assert_eq!(file_at(&store, &on(None), true).unwrap(), FileAt::Sandbox, "never the machine its row names");
        assert_eq!(file_at(&store, &on(Some(ExecTarget::Node { node: machine.clone() })), true).unwrap(), FileAt::Sandbox, "its own target a machine, still run over the sandbox's link: the sandbox's");
        assert_eq!(file_at(&store, &Thread { node: None, place: None, ..row.clone() }, false).unwrap(), FileAt::Nowhere);
        // Its running turn in a sandbox, its thread set to the machine since;
        // set to a VM there, still none.
        let turn: pill_proto::TurnId = pill_proto::IdGen::new().id(12);
        let begun = |target: ExecTarget| Thread { state: pill_proto::ThreadState::Running, turn: Some(turn.clone()), turn_off_machines: Some(turn.clone()), ..on(Some(target)) };
        assert_eq!(file_at(&store, &begun(ExecTarget::Node { node: machine.clone() }), false).unwrap(), FileAt::Sandbox);
        assert_eq!(file_at(&store, &begun(ExecTarget::Vm { node: machine.clone() }), false).unwrap(), FileAt::Nowhere);
    }

    /// A read takes no more pieces than its size needs: every whole piece
    /// (1 MiB, each at most 3 bytes short) of a file up to 64 MiB, never a
    /// byte a piece.
    #[test]
    fn a_read_takes_no_more_pieces_than_its_size_needs() {
        let asked = pill_proto::wire::ATTACHMENT_PIECE_MOST;
        for size in [0, 1, 3, 64 << 10, (64 << 10) + 1, asked - 1, asked, asked + 1, 7 * asked + 123, 16 * asked, COMMIT_BYTES_MOST as u64] {
            let honest = size.div_ceil(asked - PIECE_TRIM_MOST).max(1);
            assert!(honest <= pieces_most(size), "{size}: {honest} > {}", pieces_most(size));
        }
        assert_eq!(pieces_most(COMMIT_BYTES_MOST as u64), 1_026, "a 64 MiB file: at most 1,026 pieces, never millions");
        assert_eq!(pieces_most(u64::MAX), u64::MAX / (64 << 10) + 2);
    }

    /// The folder a thread works in is its to read when it is a folder in
    /// Pill's state of its line (a helper in its starter's `<W>/tree`), as
    /// it was let be named; never one of a thread outside its line, never
    /// a whole home, never one that holds secrets.
    #[test]
    fn a_thread_works_in_a_folder_of_its_line_and_no_other_threads() {
        let own: ThreadId = pill_proto::IdGen::new().id(1_900_000_000_000);
        let parent: ThreadId = pill_proto::IdGen::new().id(1_900_000_000_001);
        let other: ThreadId = pill_proto::IdGen::new().id(1_900_000_000_002);
        let line = vec![own.to_string(), parent.to_string()];
        for ok in [format!("~/.pill/node/threads/{parent}/tree"), format!("~/.pill/node/threads/{own}/tree"), format!("/Users/ana/.pill/node/threads/{own}"), "/srv/finance".to_owned()] {
            assert_eq!(works_in_line(Some(&ok), &line).as_deref(), Some(ok.as_str()), "{ok}");
        }
        assert_eq!(works_in_line(Some(&format!("~/.pill/node/threads/{parent}/tree")), &line[..1]), None, "not of its line");
        for refused in [format!("~/.pill/node/threads/{other}/tree"), format!("~/.pill/node/threads/{parent}/tree/.ssh"), "~".to_owned(), "~/.ssh".to_owned(), "/".to_owned(), "  ".to_owned()] {
            assert_eq!(works_in_line(Some(&refused), &line), None, "{refused}");
        }
        assert_eq!(works_in_line(None, &line), None);
    }

    #[test]
    fn a_files_folder_is_what_its_path_writes_before_its_name() {
        for (path, folder) in [
            ("/srv/finance/q3.xlsx", "/srv/finance"),
            (" file:///srv/finance/q3.xlsx ", "/srv/finance"),
            ("/q3.xlsx", "/"),
            ("~/q3.xlsx", "~"),
            ("~", "~"),
            ("~/.pill/node/threads/x/tree/q3.xlsx", "~/.pill/node/threads/x/tree"),
            ("C:\\work\\q3.xlsx", "C:\\work"),
            ("C:\\q3.xlsx", "C:\\"),
            ("C:/q3.xlsx", "C:/"),
            ("\\\\server\\share\\q3.xlsx", "\\\\server\\share"),
            ("/srv/finance/", "/srv"),
        ] {
            assert_eq!(parent_folder(path), folder, "{path}");
        }
    }

    #[test]
    fn bytes_the_member_named_are_read_with_their_reach_and_a_threads_with_its_own() {
        let thread: ThreadId = pill_proto::IdGen::new().id(1_900_000_000_000);
        let other: ThreadId = pill_proto::IdGen::new().id(1_900_000_000_001);
        let caller = Actor::Thread { thread: thread.clone() };
        assert_eq!(reader_for(&caller, &Actor::Hub), Actor::Hub);
        let member = Actor::Member { member: pill_proto::IdGen::new().id(1_900_000_000_002) };
        assert_eq!(reader_for(&caller, &member), Actor::Hub);
        // Named by a thread, its own or another's: the caller's own reach.
        assert_eq!(reader_for(&caller, &caller), caller);
        assert_eq!(reader_for(&caller, &Actor::Thread { thread: other }), caller);
        // The member reads as itself whoever named it.
        assert_eq!(reader_for(&member, &caller), member);
    }

    #[test]
    fn an_appdrop_build_is_only_published_never_committed_patched_or_proposed() {
        let appdrop = DeliverableSource::Provider { provider: "appdrop".into(), external_id: "abcde12345".into(), url: Some("https://appdrop.app/d/abcde12345".into()) };
        let refused = published_only(&appdrop, "application/vnd.pill.release+json").expect("an AppDrop build is refused").to_json();
        assert_eq!(refused["code"], "provider_document", "{refused}");
        assert!(refused.to_string().contains("integration_appdrop_publish"), "{refused}");
        let google = DeliverableSource::Provider { provider: "google_workspace".into(), external_id: "doc".into(), url: None };
        for provider in ["vercel", "cloudflare", "netlify", "railway", "flyctl"] {
            let deploy = DeliverableSource::Provider { provider: provider.into(), external_id: "pill-site".into(), url: Some("https://pill-site.example.dev".into()) };
            let refused = published_only(&deploy, "application/vnd.pill.release+json").expect("a web deploy is refused").to_json();
            assert!(refused.to_string().contains("integration_exec"), "{refused}");
        }
        assert!(published_only(&google, "application/vnd.google-apps.document").is_none());
        assert!(published_only(&DeliverableSource::Artifact { attachment: "att_01ARZ3NDEKTSV4RRFFQ69G5FA1".parse().unwrap() }, "text/plain").is_none());
    }

    /// A pull request's card (`NI-W2`) is only ever fetched again from its
    /// forge: never committed, patched or proposed by hand. Another
    /// document of the same provider, of another media type, is left alone.
    #[test]
    fn a_pull_request_card_is_only_fetched_again_never_committed_patched_or_proposed() {
        for provider in ["github", "gitlab", "forgejo"] {
            let source = DeliverableSource::Provider { provider: provider.into(), external_id: "forge.example/team/app#7".into(), url: Some("https://forge.example/team/app/pull/7".into()) };
            let refused = published_only(&source, "application/vnd.pill.pull-request+json; charset=utf-8").expect("a pull request card is refused").to_json();
            assert_eq!(refused["code"], "provider_document", "{refused}");
            assert!(refused.to_string().contains("integration_pr_snapshot"), "{refused}");
            assert!(published_only(&source, "text/markdown").is_none(), "{provider}: another media type is not a card");
        }
        let other = DeliverableSource::Provider { provider: "notion".into(), external_id: "x#1".into(), url: None };
        assert!(published_only(&other, "application/vnd.pill.pull-request+json").is_none());
    }

    /// A thread's revision whose deliverable could not be read is refused,
    /// never let through unchecked; one there is none of is the record's to
    /// refuse.
    #[test]
    fn a_revision_whose_deliverable_cannot_be_read_is_refused() {
        let refused = revision_refused(Err(pill_record::StoreError::Other("database is locked".into()))).expect("refused").to_json();
        assert_eq!(refused["code"], "unavailable", "{refused}");
        assert!(!refused.to_string().contains("locked"), "{refused}");
        assert!(revision_refused::<pill_record::StoreError>(Ok(None)).is_none());
    }

    #[test]
    fn a_read_refused_says_why_and_nothing_of_the_file() {
        let refused = read_error(ByteSourceError::Refused("/srv/payroll/salaries.xlsx is outside the folders this thread may read".into())).to_json();
        assert_eq!(refused["code"], "read_refused", "{refused}");
        let said = refused.to_string();
        for key in ["sha256", "size", "bytes", "hint"] {
            assert!(!said.contains(key), "{key} in {said}");
        }
    }

    #[test]
    fn a_machine_too_large_to_keep_its_version_is_never_said_as_a_refusal() {
        use pill_proto::wire::{FileWriteErrorKind, FileWriteFailure};
        let too_large = write_error(FileWriteFailure { kind: FileWriteErrorKind::SnapshotTooLarge, message: "over 256 MiB".into(), ..FileWriteFailure::default() });
        assert!(matches!(&too_large, ByteSourceError::SnapshotTooLarge(why) if why == "over 256 MiB"), "{too_large:?}");
        let said = bytes_error(too_large);
        assert_eq!((said.code, said.extra.get("hint")), ("snapshot_too_large", Some(&json!(PROPOSE))));
        assert!(matches!(write_error(FileWriteFailure { kind: FileWriteErrorKind::Refused, message: "no".into(), ..FileWriteFailure::default() }), ByteSourceError::Refused(_)));
    }

    /// #36396: a notes wake says how to ship the next revision for any
    /// file (`deliverable_commit` on the head) and for an Office one.
    #[test]
    fn a_notes_wake_names_deliverable_commit_on_the_head_and_patch_for_office() {
        let r3 = "rev_00000000000000000000000003";
        let typed = note_row("dnt_00000000000000000000000002", "Round to thousands", false);
        let text = notes_wake_text(&deliverable_row(r3), &[typed], Some(&r3.parse().unwrap()), true, false);
        assert!(text.contains("`deliverable_commit` (`deliverable: \"del_00000000000000000000000000\"`"), "{text}");
        assert!(text.contains(&format!("`parents: [\"{r3}\"]`")) && text.contains("`deliverable_patch`"), "{text}");
        assert!(text.contains("`status: \"resolved\"`") && text.contains("`reply` alone (it stays open)") && text.contains("`include_replies`"), "{text}");
        assert!(text.contains("Answer each by its id"), "{text}");
    }

    /// #36396: replies a send carried are told under the notes they answer:
    /// the note quoted, the reply whole, `[reopened]` when it opened the note
    /// again, and the same answer lines.
    #[test]
    fn a_send_wake_tells_each_reply_under_its_note() {
        let r3 = "rev_00000000000000000000000003";
        let mut replied = note_row("dnt_00000000000000000000000001", "Round to thousands", false);
        let member: Actor = serde_json::from_value(json!({ "kind": "member", "member": "mem_00000000000000000000000000" })).unwrap();
        replied.replies.push(pill_proto::DeliverableNoteReply { author: member.clone(), body: "Which column?".into(), at: 1, voice: false, files: Vec::new(), stored: Vec::new(), refs: Vec::new() });
        replied.replies.push(pill_proto::DeliverableNoteReply { author: member, body: "Column D, said aloud".into(), at: 2, voice: true, files: Vec::new(), stored: Vec::new(), refs: Vec::new() });
        let told = [RepliedNote { note: replied.clone(), reply_index: 1, reopened: true, resolved: false }];
        let fresh = note_row("dnt_00000000000000000000000002", "New note", false);
        let text = send_wake_text(&deliverable_row(r3), std::slice::from_ref(&fresh), &told, Some(&r3.parse().unwrap()), true, false);
        assert!(text.contains("1 note on deliverable") && text.contains("New note"), "{text}");
        assert!(text.contains("1 reply on notes of deliverable \"Plan.xlsx\""), "{text}");
        assert!(text.contains(&format!("On {} at the whole deliverable (on {r3}) [reopened], note: \"Round to thousands\"", replied.id)), "{text}");
        assert!(text.contains("Reply (dictated): Column D, said aloud") && !text.contains("Which column?"), "{text}");
        assert_eq!(text.matches(DICTATED_NOTES_LINE).count(), 1, "{text}");
        assert!(text.contains("review note · 1 reply") || text.contains("1 review note · 1 reply"), "{text}");
        assert!(text.contains("deliverable_commit"), "{text}");
        // A reply alone: no `0 notes` heading.
        let alone = send_wake_text(&deliverable_row(r3), &[], &[RepliedNote { note: replied.clone(), reply_index: 0, reopened: false, resolved: false }], Some(&r3.parse().unwrap()), true, false);
        assert!(!alone.contains("0 notes") && !alone.contains("[reopened]") && alone.contains("Reply: Which column?"), "{alone}");
        // A reader is told to look, never to write.
        let reader = send_wake_text(&deliverable_row(r3), &[], &told, Some(&r3.parse().unwrap()), true, true);
        assert!(reader.contains(READER_LINE) && !reader.contains("deliverable_commit") && !reader.contains("deliverable_note_update"), "{reader}");
    }

    /// #36396: a proposed revision's answer says to pin it by its id.
    #[test]
    fn a_proposed_commit_says_to_pin_it_by_its_revision() {
        let r2: DeliverableRevisionId = "rev_00000000000000000000000002".parse().unwrap();
        let next = proposed_next(&r2);
        assert!(next.contains("`deliverable_pin`") && next.contains(&format!("`revision: \"{r2}\"`")), "{next}");
        // Review 1 m7: the second round's `compare_from` and the no-head case are kept.
        assert!(next.contains("`compare_from`") && next.contains("no head"), "{next}");
    }

    /// Review 1 m8: a reply sent with `status: resolved` is told `[resolved]`.
    #[test]
    fn a_reply_that_resolves_is_told_resolved() {
        let r3 = "rev_00000000000000000000000003";
        let mut replied = note_row("dnt_00000000000000000000000001", "Round to thousands", false);
        let member: Actor = serde_json::from_value(json!({ "kind": "member", "member": "mem_00000000000000000000000000" })).unwrap();
        replied.replies.push(pill_proto::DeliverableNoteReply { author: member, body: "Done, thanks".into(), at: 1, voice: false, files: Vec::new(), stored: Vec::new(), refs: Vec::new() });
        let text = send_wake_text(&deliverable_row(r3), &[], &[RepliedNote { note: replied, reply_index: 0, reopened: false, resolved: true }], Some(&r3.parse().unwrap()), true, false);
        assert!(text.contains("[resolved]") && !text.contains("[reopened]"), "{text}");
    }

    /// #38963 with #36396: a reply's files and references are told under it,
    /// as a note's are; a reply of attachments alone has no words after its
    /// colon, and the wake says how to read the files.
    #[test]
    fn a_replys_attachments_are_told_under_it() {
        let r3 = "rev_00000000000000000000000003";
        let mut replied = note_row("dnt_00000000000000000000000001", "Round to thousands", false);
        let member: Actor = serde_json::from_value(json!({ "kind": "member", "member": "mem_00000000000000000000000000" })).unwrap();
        let id: pill_proto::AttachmentId = "att_00000000000000000000000009".parse().unwrap();
        let shot = pill_proto::StoredFile { id: id.clone(), name: "row-9.png".into(), mime: "image/png".into(), size: 2048 };
        replied.replies.push(pill_proto::DeliverableNoteReply { author: member, body: "  ".into(), at: 1, voice: false, files: vec![id.clone()], stored: vec![shot], refs: Vec::new() });
        let text = send_wake_text(&deliverable_row(r3), &[], &[RepliedNote { note: replied, reply_index: 0, reopened: true, resolved: false }], Some(&r3.parse().unwrap()), true, false);
        assert!(text.contains("[reopened]") && text.contains("   Reply:\n"), "no words after the colon: {text}");
        assert!(text.contains("Attached 1 file: row-9.png (image/png, ") && text.contains(&format!("{id})")), "{text}");
        assert!(text.contains(ATTACHED_FILES_LINE), "{text}");
        assert!(text.contains(", note: \"Round to thousands\"\n"), "{text}");
        // A note of attachments alone, replied to: said so, never an empty quote.
        let mut bare = note_row("dnt_00000000000000000000000002", "", false);
        let asker: Actor = serde_json::from_value(json!({ "kind": "member", "member": "mem_00000000000000000000000000" })).unwrap();
        bare.replies.push(pill_proto::DeliverableNoteReply { author: asker, body: "Which one?".into(), at: 1, voice: false, files: Vec::new(), stored: Vec::new(), refs: Vec::new() });
        let text = send_wake_text(&deliverable_row(r3), &[], &[RepliedNote { note: bare, reply_index: 0, reopened: false, resolved: false }], Some(&r3.parse().unwrap()), true, false);
        assert!(text.contains(", note: (attachments only)\n   Reply: Which one?"), "{text}");
        assert!(!text.contains("note: \"\""), "{text}");
    }

    /// #41056 with #36396: a reply past what a wake previews (replies are of
    /// any length) is never passed off as whole: cut with a mark naming how
    /// to read it, as a note is.
    #[test]
    fn a_long_reply_is_marked_cut_in_its_wake() {
        let r3 = "rev_00000000000000000000000003";
        let mut replied = note_row("dnt_00000000000000000000000001", "Round to thousands", false);
        let member: Actor = serde_json::from_value(json!({ "kind": "member", "member": "mem_00000000000000000000000000" })).unwrap();
        let body = (0..1_000).map(|n| format!("Paragraph {n}: which column.")).collect::<Vec<_>>().join("\n\n");
        assert!(body.chars().count() > 25_000);
        replied.replies.push(pill_proto::DeliverableNoteReply { author: member, body: body.clone(), at: 1, voice: false, files: Vec::new(), stored: Vec::new(), refs: Vec::new() });
        let text = send_wake_text(&deliverable_row(r3), &[], &[RepliedNote { note: replied.clone(), reply_index: 0, reopened: false, resolved: false }], Some(&r3.parse().unwrap()), true, false);
        assert!(text.contains(&format!("\u{2026} [truncated in wake \u{2014} call deliverables_notes with note {} to read the full reply]", replied.id)), "{text}");
        assert!(text.contains("Reply: Paragraph 0: which column.") && !text.contains("Paragraph 999"), "{text}");
        assert_eq!(replied.replies[0].body, body, "the reply itself is whole");
        // A short reply is told whole, with no mark.
        assert!(!wake_reply_body(&replied, "Column D").contains("truncated"));
    }
}

#[cfg(test)]
mod first_revisions_wanted {
    //! A note or pin on a file that has its first revision already (nearly
    //! every one), or one archived or not there, wants none: told from its
    //! row by its key on the fast readers, before anything else is weighed.
    //! A file with no revision yet still wants its first, as before.
    use super::*;
    use pill_proto::Envelope;
    use std::time::Duration;

    fn command(name: &str, args: Value) -> pill_proto::Command {
        serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_a_file_with_no_head_wants_a_first_revision() {
        let dir = std::env::temp_dir().join(format!("pill-hub-first-revisions-wanted-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let me = Actor::Member { member: owner.clone() };
        let made = std::sync::atomic::AtomicU32::new(0);
        let apply = |command: pill_proto::Command| {
            let id = format!("wanted-{}", made.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            let (record, me) = (&record, me.clone());
            async move { record.apply(Envelope::new(id, me, command)).await.unwrap_or_else(|err| panic!("{err}")) }
        };
        let project = match apply(command("project.create", json!({ "name": "Spring launch" }))).await.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let thread = match apply(command("thread.create", json!({ "project": project, "title": "Builds" }))).await.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        for (name, attachment) in [("a-headless.xlsx", "att_01ARZ3NDEKTSV4RRFFQ69G5FA1"), ("b-headed.xlsx", "att_01ARZ3NDEKTSV4RRFFQ69G5FA2"), ("c-archived.xlsx", "att_01ARZ3NDEKTSV4RRFFQ69G5FA3")] {
            apply(command("deliverable.register", json!({ "project": project, "name": name, "media_type": "text/csv", "source": { "kind": "artifact", "attachment": attachment } }))).await;
        }
        let mut files = record.read(|store| store.all::<Deliverable>()).await.unwrap();
        files.sort_by(|a, b| a.name.cmp(&b.name));
        let [headless_file, headed, archived] = [files[0].id.clone(), files[1].id.clone(), files[2].id.clone()];
        apply(command(
            "deliverable.commit_revision",
            json!({ "deliverable": headed, "state": "committed", "content_ref": { "kind": "attachment", "attachment": "att_01ARZ3NDEKTSV4RRFFQ69G5FA4" }, "sha256": "a".repeat(64), "byte_size": 12, "summary": "first" }),
        ))
        .await;
        apply(command("deliverable.archive", json!({ "deliverable": archived }))).await;
        let gone: DeliverableId = "del_01ARZ3NDEKTSV4RRFFQ69G5FA9".parse().unwrap();
        let rows = record.read(|store| store.all::<Deliverable>()).await.unwrap();
        assert!(rows.iter().any(|row| row.id == headed && row.head_revision.is_some()), "{rows:?}");
        assert!(rows.iter().any(|row| row.id == archived && row.archived), "{rows:?}");

        // Of every file, only the one with no head and not archived.
        let asked = vec![headless_file.clone(), headed.clone(), archived.clone(), gone.clone()];
        let wanted = record.read_fast(move |store| headless(store, asked)).await.unwrap();
        assert_eq!(wanted, vec![headless_file.clone()]);

        // A note on each: only the headless file's wants its first.
        let note = |deliverable: &DeliverableId, extra: Value| {
            let mut args = json!({ "deliverable": deliverable, "selector": { "kind": "whole" }, "body": "Check the totals" });
            for (k, v) in extra.as_object().unwrap() {
                args[k] = v.clone();
            }
            command("deliverable.note_add", args)
        };
        for extra in [json!({}), json!({ "send": true }), json!({ "send": true, "thread": thread })] {
            assert_eq!(initial_revisions_wanted_in(&record, &me, &note(&headless_file, extra.clone())).await, vec![headless_file.clone()], "{extra}");
            for file in [&headed, &archived] {
                assert!(initial_revisions_wanted_in(&record, &me, &note(file, extra.clone())).await.is_empty(), "{file} {extra}");
            }
        }
        // A thread of another project, or none there: none, as before.
        let elsewhere = match apply(command("thread.create", json!({ "title": "Errands" }))).await.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        assert!(initial_revisions_wanted_in(&record, &me, &note(&headless_file, json!({ "send": true, "thread": elsewhere }))).await.is_empty());

        // A pin of both on the member's notice in that project: the
        // headless one alone.
        let notice = match apply(command("notice.post", json!({ "text": "Built", "project": project }))).await.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let pin = command("deliverable.pin", json!({ "notice": notice, "deliverables": [{ "deliverable": headless_file }, { "deliverable": headed }] }));
        assert_eq!(initial_revisions_wanted_in(&record, &me, &pin).await, vec![headless_file.clone()]);
        let pin = command("deliverable.pin", json!({ "notice": notice, "deliverables": [{ "deliverable": headed }, { "deliverable": archived }] }));
        assert!(initial_revisions_wanted_in(&record, &me, &pin).await.is_empty());

        // A helper outside projects, its own new file on its own plain
        // notice (in the project over it): wanted, as the record takes it.
        // On one whose project it named, which the record refuses: none.
        let helper = match apply(command("thread.create", json!({ "title": "Check the numbers", "parent": { "thread": thread, "as": "helper" } }))).await.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let helper: Actor = serde_json::from_value(json!({ "kind": "thread", "thread": helper })).unwrap();
        let as_helper = |id: &'static str, command: pill_proto::Command| {
            let (record, helper) = (&record, helper.clone());
            async move { record.apply(Envelope::new(id, helper, command)).await.unwrap_or_else(|err| panic!("{err}")) }
        };
        as_helper("helper-file", command("deliverable.register", json!({ "name": "own.csv", "media_type": "text/csv", "source": { "kind": "artifact", "attachment": "att_01ARZ3NDEKTSV4RRFFQ69G5FA5" } }))).await;
        let own = record.read(|store| store.all::<Deliverable>()).await.unwrap().into_iter().find(|file| file.name == "own.csv").expect("its file");
        assert!(own.project.is_none() && own.head_revision.is_none(), "{own:?}");
        for (id, named, wanted) in [("helper-plain", None, vec![own.id.clone()]), ("helper-named", Some(&project), Vec::new())] {
            let notice = match as_helper(id, command("notice.post", json!({ "text": "The numbers add up", "project": named }))).await.output {
                Output::Created { row } => row.id,
                other => panic!("{other:?}"),
            };
            let pin = command("deliverable.pin", json!({ "notice": notice, "deliverables": [{ "deliverable": own.id }] }));
            assert_eq!(initial_revisions_wanted_in(&record, &helper, &pin).await, wanted, "{id}");
        }
        // On one about a thread since removed, which the record refuses: none.
        let old = match apply(command("thread.create", json!({ "project": project, "title": "Old notes" }))).await.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let notice = match as_helper("helper-about-gone", command("notice.post", json!({ "text": "The numbers add up", "thread": old }))).await.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        apply(command("thread.remove", json!({ "thread": old }))).await;
        let pin = command("deliverable.pin", json!({ "notice": notice, "deliverables": [{ "deliverable": own.id }] }));
        assert!(initial_revisions_wanted_in(&record, &helper, &pin).await.is_empty());
        drop((record, transcripts));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A pin on a notice whose row names no project goes by the thread it is
    /// about, never by its poster's project: that project's file wants its
    /// first revision, and one of another project, or of none, wants none.
    /// The record takes or refuses each pin the same way (`notice_project`,
    /// reduce/deliverable.rs), so the two rules are held to each other here.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_pin_on_a_notice_in_no_project_goes_by_the_thread_it_is_about() {
        let dir = std::env::temp_dir().join(format!("pill-hub-first-revisions-projectless-notice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let me = Actor::Member { member: owner };
        let sent = std::sync::atomic::AtomicU32::new(0);
        let apply = |actor: &Actor, command: pill_proto::Command| {
            let id = format!("projectless-{}", sent.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            let (record, actor) = (&record, actor.clone());
            async move { record.apply(Envelope::new(id, actor, command)).await }
        };
        let made = |actor: &Actor, name: &str, args: Value| {
            let applied = apply(actor, command(name, args));
            async move {
                match applied.await.unwrap_or_else(|err| panic!("{err}")).output {
                    Output::Created { row } => row.id,
                    other => panic!("{other:?}"),
                }
            }
        };
        let launch = made(&me, "project.create", json!({ "name": "Spring launch" })).await;
        let tour = made(&me, "project.create", json!({ "name": "Autumn tour" })).await;
        let errands = made(&me, "thread.create", json!({ "title": "Errands" })).await;
        let planning = made(&me, "thread.create", json!({ "project": launch, "title": "Planning" })).await;
        let touring = made(&me, "thread.create", json!({ "project": tour, "title": "Dates" })).await;
        for (project, name, attachment) in [
            (Some(&launch), "launch.csv", "att_01ARZ3NDEKTSV4RRFFQ69G5FA1"),
            (Some(&tour), "tour.csv", "att_01ARZ3NDEKTSV4RRFFQ69G5FA2"),
            (None, "loose.csv", "att_01ARZ3NDEKTSV4RRFFQ69G5FA3"),
        ] {
            apply(&me, command("deliverable.register", json!({ "project": project, "name": name, "media_type": "text/csv", "source": { "kind": "artifact", "attachment": attachment } })))
                .await
                .unwrap_or_else(|err| panic!("{name}: {err}"));
        }
        let files = record.read(|store| store.all::<Deliverable>()).await.unwrap();
        assert!(files.len() == 3 && files.iter().all(|file| file.head_revision.is_none()), "{files:?}");

        // Each about the tour's thread: from a thread outside projects, and
        // from the launch's, as one from before a notice took its poster's
        // project.
        let thread = |id: &str| -> Actor { serde_json::from_value(json!({ "kind": "thread", "thread": id })).unwrap() };
        let outside = made(&thread(&errands), "notice.post", json!({ "text": "The dates are in", "thread": touring })).await;
        let older = made(&thread(&planning), "notice.post", json!({ "text": "The dates clash", "thread": touring })).await;
        {
            let raw = rusqlite::Connection::open(&path).unwrap();
            raw.busy_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(raw.execute("UPDATE r_notice SET body = json_remove(body, '$.project') WHERE id = ?1", [&older]).unwrap(), 1);
        }
        for (posted, notice) in [("from outside projects", &outside), ("older, from the launch", &older)] {
            let id = notice.clone();
            let row = record.read(move |store| store.find::<pill_proto::Notice>(&id)).await.unwrap().expect("the notice");
            assert!(row.project.is_none() && row.thread.is_some(), "the premise: in no project, about a thread: {row:?}");
            for file in &files {
                let pin = command("deliverable.pin", json!({ "notice": notice, "deliverables": [{ "deliverable": file.id }] }));
                let wanted = if file.name == "tour.csv" { vec![file.id.clone()] } else { Vec::new() };
                assert_eq!(initial_revisions_wanted_in(&record, &me, &pin).await, wanted, "{posted}: {}", file.name);
                let taken = apply(&me, pin).await;
                assert_eq!(taken.is_ok(), !wanted.is_empty(), "the record, {posted}: {}: {taken:?}", file.name);
            }
        }
        drop((record, transcripts));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod initial_read_lanes {
    //! First revisions' reads take turns by lane: one machine's files, or
    //! the hub's own. A machine that hangs fills its own lane alone, and a
    //! read that falls over mid-way (a panic) lets go of its deliverable and
    //! its turn, so the next read of it begins afresh and commits.
    use super::*;
    use pill_proto::Envelope;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    /// A source whose reads of `hung` files wait until `open` says so,
    /// counting how many are reading at once; every other read answers at
    /// once.
    struct Gated {
        hung: HashSet<String>,
        open: tokio::sync::watch::Receiver<bool>,
        reading: AtomicUsize,
        most: AtomicUsize,
        begun: AtomicUsize,
    }

    impl DeliverableByteSource for Gated {
        fn read_source<'a>(&'a self, _: &'a Actor, deliverable: &'a Deliverable) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
            let key = deliverable.source.key();
            Box::pin(async move {
                self.begun.fetch_add(1, Ordering::SeqCst);
                if !self.hung.contains(&key) {
                    return Ok(b"quick".to_vec());
                }
                let now = self.reading.fetch_add(1, Ordering::SeqCst) + 1;
                self.most.fetch_max(now, Ordering::SeqCst);
                let mut open = self.open.clone();
                let _ = open.wait_for(|open| *open).await;
                self.reading.fetch_sub(1, Ordering::SeqCst);
                Ok(b"slow".to_vec())
            })
        }

        fn read_content<'a>(&'a self, _: &'a Actor, _: &'a Deliverable, _: &'a RevisionContentRef) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
            Box::pin(async { Err(ByteSourceError::NotFound("no content".into())) })
        }

        fn can_write(&self, _: &Deliverable) -> bool {
            false
        }

        fn write_back<'a>(&'a self, _: &'a Actor, _: &'a Deliverable, _: &'a [u8], _: &'a str, _: Option<&'a str>, _: tokio::time::Instant) -> BoxFut<'a, Result<WrittenBack, ByteSourceError>> {
            Box::pin(async { Err(ByteSourceError::WriteBackendUnavailable) })
        }
    }

    /// A source whose every read falls over, as a reader with a bug would.
    struct FallsOver;

    impl DeliverableByteSource for FallsOver {
        fn read_source<'a>(&'a self, _: &'a Actor, _: &'a Deliverable) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
            Box::pin(async { panic!("the reader fell over mid-read") })
        }

        fn read_content<'a>(&'a self, _: &'a Actor, _: &'a Deliverable, _: &'a RevisionContentRef) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
            Box::pin(async { Err(ByteSourceError::NotFound("no content".into())) })
        }

        fn can_write(&self, _: &Deliverable) -> bool {
            false
        }

        fn write_back<'a>(&'a self, _: &'a Actor, _: &'a Deliverable, _: &'a [u8], _: &'a str, _: Option<&'a str>, _: tokio::time::Instant) -> BoxFut<'a, Result<WrittenBack, ByteSourceError>> {
            Box::pin(async { Err(ByteSourceError::WriteBackendUnavailable) })
        }
    }

    /// A deliverable row with no head, its bytes at `source`.
    fn bare(id: &str, source: Value) -> Deliverable {
        serde_json::from_value(json!({
            "id": id, "name": "Plan.xlsx", "media_type": "x", "scope": "work", "source": source,
            "revision_count": 0, "created_at": 1, "updated_at": 1, "created_by": { "kind": "hub" }, "rev": 1, "created_rev": 1,
        }))
        .unwrap()
    }

    fn on_machine(id: &str, node: &str, path: &str) -> Deliverable {
        bare(id, json!({ "kind": "node", "node": node, "path": path }))
    }

    /// Waits until `ready` holds, within `within`.
    async fn until(within: Duration, ready: impl Fn() -> bool) -> bool {
        let deadline = tokio::time::Instant::now() + within;
        while !ready() {
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        true
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn five_hung_reads_on_one_machine_take_its_four_turns_and_hold_up_no_other_machine_or_the_hubs_own_files() {
        // A machine of this test's own, so no other test shares its lane.
        let (hung_node, other_node) = ("nod_01ARZ3NDEKTSV4RRFFQ69M0001", "nod_01ARZ3NDEKTSV4RRFFQ69M0002");
        let slow: Vec<Deliverable> = (1..=5).map(|i| on_machine(&format!("del_01ARZ3NDEKTSV4RRFFQ69M010{i}"), hung_node, &format!("/work/slow-{i}.xlsx"))).collect();
        let (opened, open) = tokio::sync::watch::channel(false);
        let source = Arc::new(Gated { hung: slow.iter().map(|d| d.source.key()).collect(), open, reading: AtomicUsize::new(0), most: AtomicUsize::new(0), begun: AtomicUsize::new(0) });
        let actor = Actor::Hub;

        let reads: Vec<_> = slow
            .iter()
            .cloned()
            .map(|deliverable| {
                let (source, actor) = (source.clone(), actor.clone());
                tokio::spawn(async move { read_initial_bytes(source.as_ref(), &actor, &deliverable).await })
            })
            .collect();
        // Four read at once; the fifth waits its turn.
        assert!(until(Duration::from_secs(5), || source.reading.load(Ordering::SeqCst) == 4).await, "four reading");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(source.begun.load(Ordering::SeqCst), 4, "the fifth waits for a turn");
        assert_eq!(initial_read_turns(&InitialReadLane::Machine(hung_node.parse().unwrap())).available_permits(), 0);

        // Another machine's file, and a file the hub keeps, are read at once all the same.
        let elsewhere = on_machine("del_01ARZ3NDEKTSV4RRFFQ69M0201", other_node, "/work/quick.xlsx");
        let kept = bare("del_01ARZ3NDEKTSV4RRFFQ69M0202", json!({ "kind": "artifact", "attachment": "att_01ARZ3NDEKTSV4RRFFQ69M0203" }));
        for deliverable in [&elsewhere, &kept] {
            let read = tokio::time::timeout(Duration::from_secs(1), read_initial_bytes(source.as_ref(), &actor, deliverable)).await;
            assert_eq!(read.expect("never waits behind a hung machine").unwrap(), b"quick".to_vec(), "{:?}", deliverable.source);
        }

        // The machine answers: every read gets its bytes, never more than four at once.
        opened.send(true).unwrap();
        for read in reads {
            assert_eq!(tokio::time::timeout(Duration::from_secs(5), read).await.unwrap().unwrap().unwrap(), b"slow".to_vec());
        }
        assert_eq!(source.most.load(Ordering::SeqCst), 4);
        assert_eq!(source.begun.load(Ordering::SeqCst), 7);
        assert_eq!(initial_read_turns(&InitialReadLane::Machine(hung_node.parse().unwrap())).available_permits(), INITIAL_READS_PER_LANE, "every turn given back");
    }

    #[test]
    fn a_files_lane_is_its_machine_or_the_hub() {
        let node: pill_proto::NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69M0301".parse().unwrap();
        let on = DeliverableSource::Node { node: node.clone(), place: None, path: "/a".into() };
        let other_path = DeliverableSource::Node { node: node.clone(), place: None, path: "/b".into() };
        assert_eq!(InitialReadLane::of(&on), InitialReadLane::Machine(node));
        assert_eq!(InitialReadLane::of(&on), InitialReadLane::of(&other_path), "one lane for all of a machine's files");
        let kept = DeliverableSource::Artifact { attachment: "att_01ARZ3NDEKTSV4RRFFQ69M0302".parse().unwrap() };
        assert_eq!(InitialReadLane::of(&kept), InitialReadLane::Hub);
    }

    #[test]
    fn a_command_waits_for_a_read_under_way_no_longer_than_that_reads_own_budget() {
        let start = tokio::time::Instant::now();
        let ms = Duration::from_millis;
        // The command that begins the read stamps it a little after its own budget started (it looked the
        // deliverable up first): its own budget's end comes first, and it waits until then.
        let first_until = start + INITIAL_BUDGET;
        let began = start + ms(150);
        assert_eq!(read_waited_until(began, first_until), first_until);

        // Told again just after that budget ran out, a little before the read is a budget old: the read still
        // counts as young, but the command waits only for what is left of the read's own budget, never a second
        // whole budget of its own, however the two were scheduled.
        let retry_at = first_until + ms(10);
        assert!(waits_for_read(began, retry_at));
        let retry_until = retry_at + INITIAL_BUDGET;
        let waited = read_waited_until(began, retry_until).saturating_duration_since(retry_at);
        assert_eq!(waited, ms(140), "the read's own budget's end, not the retry's");

        // A read past its budget is not waited for at all; a young one by a command with less left than the read
        // has is waited for only as long as that command's own budget.
        assert!(!waits_for_read(began, began + INITIAL_BUDGET));
        let short_until = began + ms(500);
        assert_eq!(read_waited_until(began, short_until), short_until);
    }

    #[tokio::test(start_paused = true)]
    async fn a_joiner_of_a_read_that_never_ends_hears_back_once_that_read_is_a_budget_old() {
        let ms = Duration::from_millis;
        let began = tokio::time::Instant::now();
        // A read under way that never says anything: its sender kept, never sent on.
        let (_tell, mut done) = tokio::sync::watch::channel::<Option<InitialOutcome>>(None);

        // Told again a little before the read is a budget old, with a whole budget of its own: it hears back the
        // moment the read has had its budget, never at the end of its own.
        tokio::time::advance(INITIAL_BUDGET - ms(10)).await;
        let now = tokio::time::Instant::now();
        let outcome = wait_for_initial_read(began, &mut done, now + INITIAL_BUDGET, now).await;
        let at = tokio::time::Instant::now();
        assert!(at >= began + INITIAL_BUDGET && at < began + INITIAL_BUDGET + ms(1), "heard back {:?} after the read began", at - began);
        assert!(outcome.unwrap_err().contains("not read in time"));

        // Once the read is a budget old, one told again hears back at once, waiting not at all.
        let now = tokio::time::Instant::now();
        let outcome = wait_for_initial_read(began, &mut done, now + INITIAL_BUDGET, now).await;
        assert_eq!(tokio::time::Instant::now(), now, "no wait");
        assert!(outcome.unwrap_err().contains("still being read"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_joiner_told_an_earlier_now_never_waits_past_the_reads_own_budget() {
        let ms = Duration::from_millis;
        let began = tokio::time::Instant::now();
        let (_tell, mut done) = tokio::sync::watch::channel::<Option<InitialOutcome>>(None);
        // Its `now` (and so its budget) taken when the read began, but it only comes to wait well after: the wait
        // ends at the read's own budget's end, never a whole span counted afresh from when it got here.
        let stale = tokio::time::Instant::now();
        tokio::time::advance(INITIAL_BUDGET - ms(100)).await;
        let outcome = wait_for_initial_read(began, &mut done, stale + INITIAL_BUDGET, stale).await;
        let at = tokio::time::Instant::now();
        assert!(at >= began + INITIAL_BUDGET && at < began + INITIAL_BUDGET + ms(1), "heard back {:?} after the read began", at - began);
        assert!(outcome.unwrap_err().contains("not read in time"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_joiner_with_less_left_than_the_read_waits_only_its_own_budget() {
        let ms = Duration::from_millis;
        let began = tokio::time::Instant::now();
        let (_tell, mut done) = tokio::sync::watch::channel::<Option<InitialOutcome>>(None);
        tokio::time::advance(ms(500)).await;
        let now = tokio::time::Instant::now();
        let outcome = wait_for_initial_read(began, &mut done, now + ms(700), now).await;
        let at = tokio::time::Instant::now();
        assert!(at >= now + ms(700) && at < now + ms(701), "heard back {:?} after it was told", at - now);
        assert!(outcome.unwrap_err().contains("not read in time"));

        // With nothing left of its own budget, it hears back at once.
        let now = tokio::time::Instant::now();
        let outcome = wait_for_initial_read(began, &mut done, now, now).await;
        assert_eq!(tokio::time::Instant::now(), now, "no wait");
        assert!(outcome.unwrap_err().contains("no time was left"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_joiner_takes_what_the_read_came_to_as_soon_as_it_is_told() {
        let ms = Duration::from_millis;
        let began = tokio::time::Instant::now();
        let (tell, mut done) = tokio::sync::watch::channel::<Option<InitialOutcome>>(None);
        let now = tokio::time::Instant::now();
        let telling = tokio::spawn(async move {
            tokio::time::sleep(ms(250)).await;
            tell.send(Some(Ok(None))).unwrap();
            tell
        });
        assert_eq!(wait_for_initial_read(began, &mut done, now + INITIAL_BUDGET, now).await, Ok(None));
        assert_eq!(tokio::time::Instant::now(), now + ms(250));
        drop(telling.await.unwrap());

        // A read whose task went away without a word: no answer, at once.
        let (tell, mut done) = tokio::sync::watch::channel::<Option<InitialOutcome>>(None);
        drop(tell);
        let now = tokio::time::Instant::now();
        assert!(wait_for_initial_read(now, &mut done, now + INITIAL_BUDGET, now).await.unwrap_err().contains("no answer"));
        assert_eq!(tokio::time::Instant::now(), now);
    }

    fn command(name: &str, args: Value) -> pill_proto::Command {
        serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
    }

    /// Begins a first read of `deliverable` as `ensure_initial_revision`
    /// does (under way in the reads, its task spawned), and waits for its
    /// task: what it came to as told, and whether the task fell over.
    async fn read_once(record: &Record, source: Arc<dyn DeliverableByteSource>, actor: &Actor, deliverable: &Deliverable) -> (Option<InitialOutcome>, bool) {
        let content_ref = match &deliverable.source {
            DeliverableSource::Node { node, path, .. } => RevisionContentRef::NodeSnapshot { node: node.clone(), path: path.clone(), snapshot_id: None },
            other => panic!("{other:?}"),
        };
        let began = tokio::time::Instant::now();
        let (tell, mut done) = tokio::sync::watch::channel(None);
        initial_reads().lock().unwrap().insert(deliverable.id.clone(), InitialRead { began, done: done.clone() });
        let task = tokio::spawn(read_and_commit_initial(record.clone(), source, actor.clone(), deliverable.clone(), content_ref, tell, began));
        let fell_over = task.await.is_err_and(|err| err.is_panic());
        let told = match done.wait_for(Option::is_some).await {
            Ok(told) => told.clone(),
            Err(_) => None,
        };
        (told, fell_over)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_read_that_falls_over_lets_go_of_its_deliverable_and_its_turn_and_the_next_read_commits() {
        let dir = std::env::temp_dir().join(format!("pill-hub-initial-read-lanes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let me = Actor::Member { member: owner };
        let made = AtomicUsize::new(0);
        let apply = |command: pill_proto::Command| {
            let id = format!("lanes-{}", made.fetch_add(1, Ordering::Relaxed));
            let (record, me) = (&record, me.clone());
            async move { record.apply(Envelope::new(id, me, command)).await.unwrap_or_else(|err| panic!("{err}")) }
        };
        // A machine of this test's own, so its lane is this test's alone.
        let node = "nod_01ARZ3NDEKTSV4RRFFQ69M0401";
        apply(command("node.pair", json!({ "id": node, "name": "the studio", "public_key": crate::keys::digest("a-node-key") }))).await;
        let project = match apply(command("project.create", json!({ "name": "Spring launch" }))).await.output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let source = DeliverableSource::Node { node: node.parse().unwrap(), place: None, path: "/work/plan.xlsx".into() };
        let id = match apply(command("deliverable.register", json!({ "project": project, "name": "Plan.xlsx", "media_type": "text/csv", "source": source }))).await.output {
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, head_revision: None, .. } } => deliverable,
            other => panic!("{other:?}"),
        };
        let deliverable = record.read(move |store| store.find::<Deliverable>(id.as_str())).await.unwrap().expect("registered");
        let lane = InitialReadLane::of(&deliverable.source);

        // The read falls over mid-way: its task ends in a panic, no one is
        // told an outcome (a waiter hears "ended with no answer"), and the
        // deliverable is no longer read, nor its machine's turn held.
        let (told, fell_over) = read_once(&record, Arc::new(FallsOver), &me, &deliverable).await;
        assert!(fell_over, "the task panicked");
        assert_eq!(told, None, "nothing told");
        assert!(!initial_reads().lock().unwrap().contains_key(&deliverable.id), "let go of on the way out");
        assert_eq!(initial_read_turns(&lane).available_permits(), INITIAL_READS_PER_LANE, "its turn given back");
        assert_eq!(record.read({
            let id = deliverable.id.clone();
            move |store| store.find::<Deliverable>(id.as_str())
        }).await.unwrap().unwrap().head_revision, None);

        // The next read begins afresh and commits its first revision.
        let bytes = MemoryByteSource::new();
        bytes.put_source(&deliverable.source, b"a,b\n1,2\n".to_vec());
        let (told, fell_over) = read_once(&record, bytes, &me, &deliverable).await;
        assert!(!fell_over);
        let head = match told {
            Some(Ok(Some(head))) => head,
            other => panic!("{other:?}"),
        };
        let row = record.read({
            let id = deliverable.id.clone();
            move |store| store.find::<Deliverable>(id.as_str())
        }).await.unwrap().unwrap();
        assert_eq!(row.head_revision.as_ref(), Some(&head));
        assert!(!initial_reads().lock().unwrap().contains_key(&deliverable.id));
        drop((record, transcripts));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn node_snapshot_cache_remembers_and_bounds_entries() {
        let id = DeliverableId::parse("del_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let mut cache = NodeSnapshotCache::default();
        let v1 = b"# v1\nhello\n";
        let v2 = b"# v2\nhello world\n";
        let sha1 = pill_proto::sha256_hex(v1);
        let sha2 = pill_proto::sha256_hex(v2);

        cache.remember(&id, v1);
        cache.remember(&id, v2);
        assert_eq!(cache.get(&id, &sha1).as_deref(), Some(v1.as_slice()));
        assert_eq!(cache.get(&id, &sha2).as_deref(), Some(v2.as_slice()));

        // Oversized entries are skipped without disturbing existing entries.
        let huge = vec![b'x'; SNAPSHOT_CACHE_ENTRY_BYTES_MOST + 1];
        let sha_huge = pill_proto::sha256_hex(&huge);
        cache.remember(&id, &huge);
        assert!(!cache.contains(&id, &sha_huge));
        assert_eq!(cache.get(&id, &sha1).as_deref(), Some(v1.as_slice()));

        // Exceeding entry cap evicts oldest entries.
        for i in 0..=SNAPSHOT_CACHE_ENTRIES_MOST {
            let payload = format!("rev-{i}");
            cache.remember(&id, payload.as_bytes());
        }
        assert!(cache.entries.len() <= SNAPSHOT_CACHE_ENTRIES_MOST);
        assert!(!cache.contains(&id, &sha1));
    }
}

#[cfg(test)]
mod named_files {
    //! A command naming a file the hub keeps against that file being let go
    //! of ([`KEPT_LOCKS`], `WayIn::named_still_kept`).
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    /// A file let go of after a command naming it was looked at and before
    /// it holds the file (its lock held here meanwhile): refused in the
    /// words of a file not kept, by every command that leaves the record
    /// naming one. The same command naming a kept file is taken; but an
    /// outward draft is never written by an update, which the record refuses
    /// for itself.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_command_naming_a_file_let_go_of_on_its_way_is_refused() {
        let _one = FILES_HELD_IN_TESTS.lock().await;
        let dir = std::env::temp_dir().join(format!("pill-hub-named-gone-{}-{}", std::process::id(), crate::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let me = Actor::Member { member: owner };
        let sent = AtomicUsize::new(0);
        let send = |name: &'static str, args: Value| {
            let id = format!("named-gone-{}", sent.fetch_add(1, Ordering::Relaxed));
            let (way, me) = (hub.way.clone(), me.clone());
            async move { Box::pin(way.send(me, Some(id), name, args, Vec::new())).await }
        };
        let row = |applied: pill_proto::Applied| match applied.output {
            Output::Created { row } => row.id,
            Output::Raised { ask } => ask.id.to_string(),
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable.to_string(),
            other => panic!("{other:?}"),
        };
        let stores = stores_of(&hub.way);
        let keep = |bytes: &[u8]| crate::attachments::keep_upload(&stores, bytes, Some("plan.md"), Some("text/markdown"), 1_900_000_000_000).unwrap().id;

        send("harness.add", json!({ "name": "a-harness", "version": "1" })).await.unwrap();
        let docs = row(send("project.create", json!({ "name": "Docs" })).await.unwrap());
        let writer = row(send("thread.create", json!({ "project": docs, "title": "Write the plan" })).await.unwrap());
        let base = keep(b"# Plan\n");
        let source = |file: &pill_proto::AttachmentId| json!({ "kind": "artifact", "attachment": file });
        let plan = row(send("deliverable.register", json!({ "project": docs, "name": "Plan.md", "media_type": "text/markdown", "source": source(&base) })).await.unwrap());
        let draft = |file: &pill_proto::AttachmentId| json!({ "kind": "outward_draft", "channel": "email", "to": ["alex@supplier.example"], "subject": "The plan", "body": "Hi Alex, the plan is attached.", "attachments": [{ "name": "plan.md", "attachment": file }] });
        let ask = |part: Value| json!({ "thread": writer, "title": "Approve before it goes out", "blocking": false, "parts": [part], "context": "The plan is ready to go to the supplier; approving sends exactly the version shown here, declining sends nothing at all." });
        let open = row(send("ask.raise", ask(draft(&base))).await.unwrap());
        let mut upload_asks = Vec::new();
        for _ in 0..2 {
            upload_asks.push(row(send("ask.raise", ask(json!({ "id": "file", "kind": "file", "question": "Upload the plan" }))).await.unwrap()));
        }

        for (n, what) in ["registered", "committed", "drafted", "redrafted", "shown", "shown instead", "messaged", "noted", "answered"].into_iter().enumerate() {
            for gone in [true, false] {
                let bytes = format!("# Version {n} {gone}\n").into_bytes();
                let file = keep(&bytes);
                let (name, args) = match what {
                    "registered" => ("deliverable.register", json!({ "project": docs, "name": "Copy.md", "media_type": "text/markdown", "source": source(&file) })),
                    "committed" => ("deliverable.commit_revision", json!({ "deliverable": plan, "content_ref": { "kind": "attachment", "attachment": file }, "sha256": pill_proto::sha256_hex(&bytes), "byte_size": bytes.len(), "summary": "Uploaded revised file" })),
                    "drafted" => ("ask.raise", ask(draft(&file))),
                    "redrafted" => ("ask.update", json!({ "ask": open, "reason": "The plan changed", "add_parts": [draft(&file)] })),
                    "shown" => {
                        let mut args = ask(json!({ "id": "go", "kind": "choice", "question": "Is this the plan?", "options": [{ "id": "yes", "label": "Yes", "consequence": "It goes ahead." }, { "id": "no", "label": "No", "consequence": "It waits." }] }));
                        args["blocks"] = json!([{ "kind": "media", "src": format!("pill-att://{file}") }]);
                        ("ask.raise", args)
                    }
                    "shown instead" => ("ask.update", json!({ "ask": open, "reason": "The plan changed", "blocks": [{ "kind": "media", "src": format!("pill-att://{file}") }] })),
                    "messaged" => ("thread.send_attached", json!({ "thread": writer, "text": "The plan", "attachments": [file] })),
                    "noted" => ("deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "See this", "files": [file] })),
                    _ => ("ask.answer", json!({ "ask": upload_asks[usize::from(gone)], "part": "file", "value": { "kind": "files", "files": [file] }, "through": "web" })),
                };
                let alone = KEPT_LOCKS[kept_lock_of(&file)].write().await;
                let on_its_way = tokio::spawn(send(name, args));
                tokio::time::sleep(Duration::from_millis(300)).await;
                assert!(!on_its_way.is_finished(), "{what}: it waits for the file");
                if gone {
                    crate::attachments::forget(&stores.uploads, &file);
                }
                drop(alone);
                let applied = on_its_way.await.unwrap();
                if gone {
                    let refused = applied.expect_err(what).to_string();
                    assert!(refused.contains(&format!("no file `{file}` is kept on the hub")), "{what}: {refused}");
                } else {
                    if what == "redrafted" {
                        let refused = applied.expect_err(what).to_string();
                        assert!(refused.contains("raised in an ask of its own"), "{what}: {refused}");
                    } else {
                        applied.unwrap_or_else(|why| panic!("{what}: {why:?}"));
                    }
                    assert!(crate::attachments::recall(&stores.uploads, &file).is_some(), "{what}: kept");
                }
            }
        }
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread registering a deliverable, committing a revision or raising
    /// an outward draft names only a file it may use, as in a message: one
    /// never kept, one gone, one of the owner's never carried to it, one
    /// carried into another project and a contact's are refused in the same
    /// words. One carried into its project is taken, and a command told again
    /// is answered as it was once its file is gone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_thread_names_only_a_file_it_may_use_and_learns_nothing_of_any_other() {
        let dir = std::env::temp_dir().join(format!("pill-hub-named-own-{}-{}", std::process::id(), crate::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let me = Actor::Member { member: owner };
        let send = |by: &Actor, id: String, name: &'static str, args: Value| {
            let (way, by) = (hub.way.clone(), by.clone());
            async move { Box::pin(way.send(by, Some(id), name, args, Vec::new())).await }
        };
        let row = |applied: pill_proto::Applied| match applied.output {
            Output::Created { row } => row.id,
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable.to_string(),
            other => panic!("{other:?}"),
        };
        let stores = stores_of(&hub.way);
        let uploads = &stores.uploads;
        let keep = |what: &str| crate::attachments::keep_upload(&stores, what.as_bytes(), Some("plan.md"), Some("text/markdown"), 1_900_000_000_000).unwrap().id;

        send(&me, "own-harness".into(), "harness.add", json!({ "name": "a-harness", "version": "1" })).await.unwrap();
        let docs = row(send(&me, "own-docs".into(), "project.create", json!({ "name": "Docs" })).await.unwrap());
        let shop = row(send(&me, "own-shop".into(), "project.create", json!({ "name": "Shop" })).await.unwrap());
        let writer = row(send(&me, "own-writer".into(), "thread.create", json!({ "project": docs, "title": "Write the plan" })).await.unwrap());
        let source = |file: &pill_proto::AttachmentId| json!({ "kind": "artifact", "attachment": file });
        let planned = keep("the plan");
        let plan = row(send(&me, "own-plan".into(), "deliverable.register", json!({ "project": docs, "name": "Plan.md", "media_type": "text/markdown", "source": source(&planned) })).await.unwrap());
        let by = Actor::Thread { thread: writer.parse().unwrap() };
        let (docs_id, shop_id): (pill_proto::ProjectId, pill_proto::ProjectId) = (docs.parse().unwrap(), shop.parse().unwrap());

        for what in ["registered", "committed", "drafted"] {
            let command = |file: &pill_proto::AttachmentId| match what {
                "registered" => ("deliverable.register", json!({ "name": "Copy.md", "media_type": "text/markdown", "source": source(file) })),
                "committed" => ("deliverable.commit_revision", json!({ "deliverable": plan, "state": "proposed", "content_ref": { "kind": "attachment", "attachment": file }, "sha256": "a".repeat(64), "byte_size": 8, "summary": "Another version" })),
                _ => (
                    "ask.raise",
                    json!({ "title": "Approve before it goes out", "blocking": false, "context": "The plan is ready to go to the supplier; approving sends exactly the version shown here, declining sends nothing at all.",
                        "parts": [{ "kind": "outward_draft", "channel": "email", "to": ["alex@supplier.example"], "subject": "The plan", "body": "Hi Alex, the plan is attached.", "attachments": [{ "name": "plan.md", "attachment": file }] }] }),
                ),
            };
            let never: pill_proto::AttachmentId = pill_proto::IdGen::new().id(1_900_000_000_000);
            let gone = keep(&format!("{what} gone"));
            crate::attachments::forget(uploads, &gone);
            let owners = keep(&format!("{what} the owner's"));
            let elsewhere = keep(&format!("{what} carried elsewhere"));
            crate::attachments::carry(uploads, &elsewhere, &shop_id);
            let contacts = keep(&format!("{what} a contact's"));
            crate::attachments::own(uploads, &contacts, "con_01ARZ3NDEKTSV4RRFFQ69G5FAV");
            crate::attachments::carry(uploads, &contacts, &docs_id);
            for (n, file) in [&never, &gone, &owners, &elsewhere, &contacts].into_iter().enumerate() {
                let (name, args) = command(file);
                let refused = send(&by, format!("own-{what}-{n}"), name, args).await.expect_err(what);
                assert_eq!(refused, Rejected::invalid(format!("no file `{file}` is kept on the hub: upload it with `attachment.upload` and name the id it gives")), "{what} {n}");
            }
            let mine = keep(&format!("{what} carried here"));
            crate::attachments::carry(uploads, &mine, &docs_id);
            let (name, args) = command(&mine);
            let first = send(&by, format!("own-{what}"), name, args.clone()).await.unwrap_or_else(|why| panic!("{what}: {why:?}"));
            crate::attachments::forget(uploads, &mine);
            let again = send(&by, format!("own-{what}"), name, args).await.unwrap_or_else(|why| panic!("{what} told again: {why:?}"));
            assert!(!first.replayed && again.replayed, "{what}");
        }

        // The file the member registered the plan as, never carried to the
        // thread: a revision of the plan, never a deliverable of the
        // thread's own, nor a revision of another. A deliverable the thread
        // does not see tells it nothing of its file.
        let revision = |of: &str, file: &pill_proto::AttachmentId| json!({ "deliverable": of, "state": "proposed", "content_ref": { "kind": "attachment", "attachment": file }, "sha256": "b".repeat(64), "byte_size": 8, "summary": "As it was" });
        let not_kept = |file: &pill_proto::AttachmentId| Rejected::invalid(format!("no file `{file}` is kept on the hub: upload it with `attachment.upload` and name the id it gives"));
        let vault = row(send(&me, "own-vault".into(), "project.create", json!({ "name": "Vault" })).await.unwrap());
        let wall = row(send(&me, "own-wall".into(), "compartment.create", json!({ "name": "Client", "sealed": true })).await.unwrap());
        send(&me, "own-sealed".into(), "project.set_compartment", json!({ "project": vault, "compartment": wall })).await.unwrap();
        let sealed_file = keep("the sealed plan");
        let sealed = row(send(&me, "own-sealed-plan".into(), "deliverable.register", json!({ "project": vault, "name": "Sealed.md", "media_type": "text/markdown", "source": source(&sealed_file) })).await.unwrap());
        let other = row(send(&me, "own-other".into(), "deliverable.register", json!({ "project": docs, "name": "Other.md", "media_type": "text/markdown", "source": source(&keep("another plan")) })).await.unwrap());
        send(&by, "own-handed".into(), "deliverable.commit_revision", revision(&plan, &planned)).await.expect("the plan's own file");
        for (n, (of, file)) in [(&other, &planned), (&sealed, &sealed_file), (&sealed, &planned)].into_iter().enumerate() {
            let refused = send(&by, format!("own-not-handed-{n}"), "deliverable.commit_revision", revision(of, file)).await.expect_err("not handed to it");
            assert_eq!(refused, not_kept(file), "{n}");
        }
        let refused = send(&by, "own-copied".into(), "deliverable.register", json!({ "name": "Copy.md", "media_type": "text/markdown", "source": source(&planned) })).await.expect_err("not its own to register");
        assert_eq!(refused, not_kept(&planned));
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Arguments refused say where in them, and what was sent cut and made
    /// plain, a patch's own fields too.
    #[test]
    fn arguments_refused_are_said_short_and_plain() {
        let whole = json!({ "deliverable": "del_00000000000000000000000000", "base_revision": "rev_00000000000000000000000000", "patches": [], "summary": "s" });
        for sent in ["x".repeat(100_000), "`\n\u{1b}\u{2028}".repeat(1_000)] {
            for (field, value, says) in [
                ("deliverable", json!(sent), "deliverable: expected an id starting with `del_`, got `"),
                (sent.as_str(), json!(1), "unknown field `"),
                ("patches", json!([{ "op": sent }]), " at `patches`: patch 0's `op` `"),
                ("patches", json!([{ "op": "xlsx_clear_cell", (sent.as_str()): 1 }]), " at `patches`: patch 0 has no field `"),
                ("patches", json!([{ "op": "xlsx_clear_cell", "expect": { (sent.as_str()): 1 } }]), "patch 0's `expect` has no field `"),
            ] {
                let mut args = whole.clone();
                args[field] = value;
                let err = parse::<PatchArgs>(PATCH, args).err().unwrap();
                assert!(err.arguments_wrong() && err.message.starts_with(&format!("the arguments of `{PATCH}`")) && err.message.contains(says), "{}", err.message);
                assert!(err.message.chars().count() < 600 && !err.message.contains(['\n', '\u{1b}', '\u{2028}']), "{}", err.message);
            }
        }
        let none = parse::<PatchArgs>(PATCH, Value::Null).err().unwrap();
        assert!(none.message.starts_with(&format!("the arguments of `{PATCH}`: missing field `")), "{}", none.message);
    }
}

#[cfg(test)]
mod commit_waits {
    //! A commit of a file where its thread runs, while the room for it
    //! ([`CommitBudget`]) is all taken: what it looks at again once let in,
    //! and how long it waits. And a commit onto a machine's own file, while
    //! the machine is slow to take it. On a clock that moves only when told to.
    use super::*;
    use base64::Engine as _;
    use pill_proto::node_files::{FileCommitOutcome, FileStageReply, FileStatReply, FileVersion};
    use pill_proto::wire::{FileCommitResult, FilePiece, FileStageResult, FileStagesAborted, FileStatResult, HubFrame, NodeFrame};
    use std::time::Duration;

    const MOMENT: Duration = Duration::from_millis(1);
    const SMALL: &str = "/shared/small.mp4";
    const LARGE: &str = "/shared/large.mp4";
    /// What [`LARGE`] holds: more than one piece.
    const LARGE_BYTES: u64 = 2 * COMMIT_UNIT;
    /// A machine's file in the folder the thread works in, its to write.
    const PLAN: &str = "/w/plan.md";
    /// The pieces [`World::commit_plan`]'s text is staged in.
    const PLAN_PIECES: usize = 7;

    /// The machine as one slow to answer: each answer kept until the test
    /// lets it go, and every order it was sent, by name.
    #[derive(Default)]
    struct Slow {
        on: bool,
        kept: VecDeque<(&'static str, NodeFrame)>,
        orders: Vec<&'static str>,
    }

    /// A hub, and a thread that works in `/w` on a machine which reads out
    /// any file asked of it, and reads `/shared` too as its project's folder.
    struct World {
        hub: crate::Hub,
        dir: std::path::PathBuf,
        me: Actor,
        project: String,
        thread: ThreadId,
        /// Each piece the machine was asked for: its path, and where it begins.
        asked: Arc<Mutex<Vec<(String, u64)>>>,
        slow: Arc<Mutex<Slow>>,
        node: pill_proto::NodeId,
        /// The clock stands still until this is let go of: tokio never moves
        /// a paused one on by itself while a blocking task runs.
        _still: std::sync::mpsc::Sender<()>,
    }

    impl Drop for World {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// A few real milliseconds, in which tasks and the record's threads run.
    async fn real_moment() {
        tokio::task::spawn_blocking(|| std::thread::sleep(Duration::from_millis(5))).await.unwrap();
    }

    /// Waits, in real time, until `so`.
    async fn until(what: &str, so: impl Fn() -> bool) {
        for _ in 0..6_000 {
            if so() {
                return;
            }
            real_moment().await;
        }
        panic!("never: {what}");
    }

    async fn ended<T>(what: &str, task: tokio::task::JoinHandle<T>) -> T {
        until(what, || task.is_finished()).await;
        task.await.unwrap()
    }

    impl World {
        async fn new(name: &str) -> World {
            let dir = std::env::temp_dir().join(format!("pill-hub-commit-waits-{name}-{}-{}", std::process::id(), crate::now_ms()));
            std::fs::create_dir_all(&dir).unwrap();
            let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
            let config = crate::Config::at(&dir);
            let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
            let hub = crate::Hub::start(config, clock).await.unwrap();
            let (still, held) = std::sync::mpsc::channel::<()>();
            let mut w = World { hub, dir, me: Actor::Member { member: owner }, project: String::new(), thread: pill_proto::IdGen::new().id(1), asked: Arc::default(), slow: Arc::default(), node: pill_proto::IdGen::new().id(2), _still: still };

            w.send("harness.add", json!({ "name": "a-harness", "version": "1" })).await;
            w.project = w.created("project.create", json!({ "name": "Studio" })).await;
            w.shares(&["/shared"]).await;
            let node = w.node.clone();
            w.send("node.pair", json!({ "id": node, "name": "the suite", "public_key": crate::keys::digest("the-key-of-the-suite") })).await;
            w.machine(&node);
            let places = w.hub.record.read(|store| store.all::<pill_proto::Place>()).await.unwrap();
            let place = places.into_iter().find(|place| place.node.as_ref() == Some(&node)).expect("the suite's place").id;
            let thread = w.created("thread.create", json!({ "project": w.project, "title": "Cut the clips", "folder": "/w", "place": place })).await;
            w.thread = ThreadId::parse(&thread).unwrap();

            // From here on the clock is this test's own.
            drop(tokio::task::spawn_blocking(move || held.recv()));
            tokio::time::pause();
            w
        }

        async fn send(&self, name: &str, args: Value) -> Output {
            Box::pin(self.hub.way.send(self.me.clone(), None, name, args.clone(), Vec::new())).await.unwrap_or_else(|why| panic!("`{name}` {args} was refused: {why:?}")).output
        }

        async fn created(&self, name: &str, args: Value) -> String {
            match self.send(name, args).await {
                Output::Created { row } => row.id,
                other => panic!("{other:?}"),
            }
        }

        /// The folders the project's threads read besides their own.
        async fn shares(&self, folders: &[&str]) {
            self.send("project.set_sent", json!({ "project": self.project, "sent": { "folders": folders } })).await;
        }

        /// A connected machine that answers every piece asked of it, and
        /// takes every save.
        fn machine(&self, node: &pill_proto::NodeId) {
            let (line, mut sent) = self.hub.way.outbox.line();
            // As its welcome notes it: a machine, before its line is up.
            self.hub.way.files.get().unwrap().note_agent_managed(node, None);
            self.hub.way.files.get().unwrap().writes().state.note_features(node, &[pill_proto::wire::FILE_WRITE_FEATURE.to_owned()]);
            self.hub.way.outbox.put(node, self.hub.way.outbox.next_conn(node), line);
            let (files, node, asked, slow) = (self.hub.way.files.get().unwrap().clone(), node.clone(), self.asked.clone(), self.slow.clone());
            tokio::spawn(async move {
                while let Some(out) = sent.recv().await {
                    let crate::outbox::Out::Frame(text) = out else { continue };
                    let Ok(order) = serde_json::from_str::<HubFrame>(&text) else { continue };
                    let base64 = &base64::engine::general_purpose::STANDARD;
                    let holds = |bytes: &[u8]| FileVersion { sha256: pill_proto::sha256_hex(bytes), size: bytes.len() as u64, mtime_ns: 0, exists: true };
                    let (what, answer) = match order {
                        HubFrame::ReadFile(order) => {
                            asked.lock().unwrap().push((order.path.clone(), order.offset));
                            let size = if order.path == LARGE { LARGE_BYTES } else { 1_000 };
                            let bytes = vec![7; (size - order.offset).min(COMMIT_UNIT) as usize];
                            ("read", NodeFrame::FilePiece(FilePiece { id: order.id, path: order.path, offset: order.offset, size, length: bytes.len() as u64, base64: Some(base64.encode(bytes)), ..FilePiece::default() }))
                        }
                        HubFrame::FileStat(order) => {
                            let reply = FileStatReply { path: order.args.path, version: holds(&[7; 1_000]), writable: true, media_type: None, lease_epoch: None };
                            ("stat", NodeFrame::FileStatResult(FileStatResult { id: order.id, reply: Some(reply), error: None }))
                        }
                        HubFrame::FileStage(order) => {
                            let received = order.args.offset + base64.decode(&order.args.base64).unwrap().len() as u64;
                            ("stage", NodeFrame::FileStageResult(FileStageResult { id: order.id, reply: Some(FileStageReply { token: "a".repeat(32), received, sha256: None }), error: None }))
                        }
                        HubFrame::FileCommit(order) => {
                            let outcome = FileCommitOutcome::Committed { new_version: holds(b"what was staged"), snapshot_id: None, lease_epoch: order.lease_epoch };
                            ("commit", NodeFrame::FileCommitResult(FileCommitResult { id: order.id, outcome: Some(outcome), error: None }))
                        }
                        HubFrame::FileAbortStages(order) => ("abort", NodeFrame::FileStagesAborted(FileStagesAborted { id: order.id, aborted: 1, error: None })),
                        _ => continue,
                    };
                    {
                        let mut slow = slow.lock().unwrap();
                        slow.orders.push(what);
                        if slow.on {
                            slow.kept.push_back((what, answer));
                            continue;
                        }
                    }
                    files.answered(&node, answer);
                }
            });
        }

        /// [`PLAN`] registered as a deliverable, with no revision yet; the
        /// machine is slow from here on.
        async fn plan(&self) -> DeliverableId {
            let source = json!({ "kind": "node", "node": self.node, "path": PLAN });
            let made = self.send("deliverable.register", json!({ "project": self.project, "name": "plan.md", "media_type": "text/markdown", "source": source })).await;
            let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } = made else { panic!("{made:?}") };
            *self.slow.lock().unwrap() = Slow { on: true, ..Slow::default() };
            deliverable
        }

        /// The thread's commit of new text over [`PLAN`], sent with the call.
        fn commit_plan(&self, plan: &DeliverableId, parents: &[DeliverableRevisionId]) -> tokio::task::JoinHandle<Result<Value, Value>> {
            let text = "a".repeat((PLAN_PIECES - 1) * COMMIT_UNIT as usize + 1);
            self.call("commit-plan", COMMIT, json!({ "deliverable": plan, "parents": parents, "text": text, "summary": "The next plan" }))
        }

        /// The slow machine is sent `what`, and answers it `after` so long.
        async fn answers(&self, what: &'static str, after: Duration) {
            self.is_sent(what).await;
            tokio::time::advance(after).await;
            let (_, answer) = self.slow.lock().unwrap().kept.pop_front().unwrap();
            self.hub.way.files.get().unwrap().answered(&self.node, answer);
        }

        /// The slow machine is sent `what`, and has not answered it.
        async fn is_sent(&self, what: &'static str) {
            until(what, || self.slow.lock().unwrap().kept.front().is_some_and(|(sent, _)| *sent == what)).await;
        }

        fn orders(&self, what: &str) -> usize {
            self.slow.lock().unwrap().orders.iter().filter(|sent| **sent == what).count()
        }

        fn engine(&self) -> Arc<Deliverables> {
            self.hub.way.deliverables.get().unwrap().clone()
        }

        /// All there is of the room for small files, or for large ones.
        fn all_of(&self, small: bool) -> CommitShare {
            let (engine, most) = (self.engine(), if small { COMMIT_HELD_SMALL } else { COMMIT_HELD_MOST - COMMIT_HELD_SMALL });
            let room = if small { &engine.commit_held.small } else { &engine.commit_held.large };
            CommitShare { _held: room.clone().try_acquire_many_owned((most / COMMIT_UNIT) as u32).expect("all of it free") }
        }

        /// How many hold some of that room or wait for it: each has the
        /// semaphore for as long, and so has the budget itself.
        fn at(&self, small: bool) -> usize {
            let engine = self.engine();
            Arc::strong_count(if small { &engine.commit_held.small } else { &engine.commit_held.large }) - 1
        }

        /// A commit waits for that room, which one share has all of.
        async fn waits(&self, small: bool) {
            until("it waits for room", || self.at(small) == 2).await;
        }

        /// A commit still waits there, given a while to do otherwise.
        async fn still_waits(&self, small: bool) {
            for _ in 0..10 {
                real_moment().await;
            }
            assert_eq!(self.at(small), 2, "it waits for room yet");
        }

        fn nothing_held(&self) {
            let engine = self.engine();
            let free = (engine.commit_held.small.available_permits(), engine.commit_held.large.available_permits());
            assert_eq!((free, self.at(true), self.at(false)), ((16, 240), 0, 0), "all given back, and nobody waits");
        }

        fn asked(&self) -> Vec<(String, u64)> {
            self.asked.lock().unwrap().clone()
        }

        async fn deliverables(&self) -> Vec<Deliverable> {
            self.hub.record.read(|store| store.all::<Deliverable>()).await.unwrap()
        }

        /// The file at `path` read for a commit that may wait for `wait`:
        /// how many bytes it holds, or why not.
        fn commit_file(&self, path: &'static str, wait: Duration) -> tokio::task::JoinHandle<Result<usize, ToolError>> {
            let (engine, way, thread) = (self.engine(), self.hub.way.clone(), self.thread.clone());
            tokio::spawn(async move { engine.commit_file(&way, &thread, path, false, 0, wait).await.map(|(bytes, _held)| bytes.len()) })
        }

        /// A tool call of the thread's: its answer, or its refusal.
        fn call(&self, call: &'static str, tool: &'static str, args: Value) -> tokio::task::JoinHandle<Result<Value, Value>> {
            let (tools, thread) = (self.hub.tools.clone(), self.thread.clone());
            tokio::spawn(async move {
                let said = |text: String| serde_json::from_str(&text).unwrap_or(Value::String(text));
                match Box::pin(tools.call_as_thread(&thread, call, tool, args)).await {
                    (answer, None) => Ok(said(answer)),
                    (_, Some(refused)) => Err(said(refused)),
                }
            })
        }

        /// As [`World::call`], of a call its node made `ago` and sent again
        /// now: the time its frame says, through all a node's call goes.
        fn call_made(&self, ago: Duration, call: &'static str, tool: &'static str, args: Value) -> tokio::task::JoinHandle<Result<Value, Value>> {
            let (tools, thread) = (self.hub.tools.clone(), self.thread.clone());
            let at = self.hub.way.clock.now() - ago.as_millis() as i64;
            tokio::spawn(async move {
                let said = |text: String| serde_json::from_str(&text).unwrap_or(Value::String(text));
                match Box::pin(tools.call_as_thread_at(&thread, call, at, tool, args)).await {
                    (answer, None) => Ok(said(answer)),
                    (_, Some(refused)) => Err(said(refused)),
                }
            })
        }

        /// [`PLAN`] as [`World::plan`] has it, with the file as it is its
        /// first revision.
        async fn plan_with_head(&self) -> (DeliverableId, DeliverableRevisionId) {
            let plan = self.plan().await;
            self.slow.lock().unwrap().on = false;
            let content = json!({ "kind": "node_snapshot", "node": self.node, "path": PLAN });
            self.send("deliverable.commit_revision", json!({ "deliverable": plan, "content_ref": content, "sha256": pill_proto::sha256_hex(&[7; 1_000]), "byte_size": 1_000, "summary": "As it is" })).await;
            let head = self.deliverables().await[0].head_revision.clone().expect("a head");
            *self.slow.lock().unwrap() = Slow { on: true, ..Slow::default() };
            (plan, head)
        }

        /// The clock moved on a second at a time until the machine has been
        /// told `times` times to drop what was staged: how long that took.
        async fn until_dropped(&self, times: usize) -> Duration {
            let mut took = Duration::ZERO;
            while self.orders("abort") < times {
                assert!(took < Duration::from_secs(600), "never told to drop it {times} times");
                tokio::time::advance(Duration::from_secs(1)).await;
                took += Duration::from_secs(1);
                real_moment().await;
            }
            took
        }

        /// The render `id` as its card has it.
        fn render(&self, id: &str) -> Value {
            json!(self.hub.way.media_renders.get(id).unwrap().expect("the render").0)
        }
    }

    /// The thread may no longer read the file by the time there is room for
    /// it: refused as any file it may not read, neither read nor committed,
    /// and its room given back. Whichever room it waited for: a small
    /// file's, before anything of it is read, or a large one's, after the
    /// piece that says its size.
    #[tokio::test]
    async fn a_file_no_longer_the_threads_to_read_once_there_is_room_is_refused_unread() {
        let w = World::new("reach").await;
        for (small, path, read) in [(true, SMALL, vec![]), (false, LARGE, vec![(LARGE.to_owned(), 0)])] {
            w.asked.lock().unwrap().clear();
            let all = w.all_of(small);
            let args = json!({ "name": "Clip.mp4", "media_type": "video/mp4", "file_path": path, "summary": "A clip" });
            let commit = w.call(if small { "small" } else { "large" }, COMMIT, args);
            // It waits, so what it may read was looked at once and allowed.
            w.waits(small).await;
            assert_eq!(w.asked(), read, "{path}: no more of it is read before there is room");
            assert_eq!(w.at(!small), 0, "{path}: nothing of the other room is held as it waits");

            w.shares(&[]).await;
            w.still_waits(small).await;
            drop(all);
            let refused = ended("the commit ends", commit).await.expect_err("committed a file it may not read");
            assert_eq!(refused["code"], "read_refused", "{path}: {refused}");
            assert!(refused["message"].as_str().is_some_and(|why| why.contains("outside the folders")), "{path}: {refused}");
            assert_eq!(w.asked(), read, "{path}: nothing of it is read once it may not be");
            assert_eq!(w.deliverables().await, vec![], "{path}: nothing committed");
            w.nothing_held();
            w.shares(&["/shared"]).await;
        }
    }

    /// Through `commit_file` itself, whichever room it waits for: it waits
    /// as long as it was told and no longer, is told to try again, and
    /// leaves nothing held or waiting.
    #[tokio::test]
    async fn a_commits_file_waits_as_long_as_it_was_told_and_no_longer() {
        let w = World::new("late").await;
        assert_eq!((COMMIT_HELD_WAIT.as_secs(), COMMIT_HUB_WAIT.as_secs()), (120, 600));
        for wait in [COMMIT_HELD_WAIT, COMMIT_HUB_WAIT] {
            for (small, path) in [(true, SMALL), (false, LARGE)] {
                let all = w.all_of(small);
                let file = w.commit_file(path, wait);
                w.waits(small).await;
                tokio::time::advance(wait - MOMENT).await;
                w.still_waits(small).await;
                tokio::time::advance(MOMENT * 2).await;
                let late = ended("it gives up", file).await.expect_err("let in with no room");
                assert_eq!((late.code, &late.extra["retryable"]), ("unavailable", &json!(true)), "{path} {wait:?}: {late:?}");
                assert_eq!(w.at(small), 1, "{path} {wait:?}: it waits no more");
                drop(all);
                w.nothing_held();
            }

            // Kept waiting twice, for its first piece and then for the
            // whole: one wait in all.
            let (pieces, whole) = (w.all_of(true), w.all_of(false));
            let file = w.commit_file(LARGE, wait);
            w.waits(true).await;
            tokio::time::advance(wait / 2).await;
            w.still_waits(true).await;
            drop(pieces);
            w.waits(false).await;
            assert_eq!(w.at(true), 0, "nothing held as it waits again");
            tokio::time::advance(wait / 2 - MOMENT).await;
            w.still_waits(false).await;
            tokio::time::advance(MOMENT * 2).await;
            let late = ended("it gives up", file).await.expect_err("a second wait of its own");
            assert_eq!((late.code, &late.extra["retryable"]), ("unavailable", &json!(true)), "{wait:?}: {late:?}");
            drop(whole);
            w.nothing_held();
        }

        // Told to wait for longer, it is let in where another gave up.
        for (small, path, size) in [(true, SMALL, 1_000), (false, LARGE, LARGE_BYTES as usize)] {
            let all = w.all_of(small);
            let file = w.commit_file(path, COMMIT_HUB_WAIT);
            w.waits(small).await;
            tokio::time::advance(Duration::from_secs(150)).await;
            w.still_waits(small).await;
            drop(all);
            assert_eq!(ended("it is read", file).await.unwrap(), size, "{path}: whole");
            w.nothing_held();
        }
    }

    /// The tool a thread commits with waits as long as a call may, never as
    /// long as the hub's own commits do, then is told to try again: nothing
    /// committed, and nothing left held or waiting.
    #[tokio::test]
    async fn a_threads_commit_waits_as_long_as_a_call_may_and_no_longer() {
        let w = World::new("call").await;
        for (small, path) in [(true, SMALL), (false, LARGE)] {
            let all = w.all_of(small);
            let args = json!({ "name": "Clip.mp4", "media_type": "video/mp4", "file_path": path, "summary": "A clip" });
            let commit = w.call(if small { "small" } else { "large" }, COMMIT, args);
            w.waits(small).await;
            tokio::time::advance(COMMIT_HELD_WAIT - MOMENT).await;
            w.still_waits(small).await;
            tokio::time::advance(MOMENT * 2).await;
            let late = ended("the call gives up", commit).await.expect_err("committed with no room");
            assert_eq!((&late["code"], &late["retryable"]), (&json!("unavailable"), &json!(true)), "{path}: {late}");
            assert_eq!(w.at(small), 1, "{path}: it waits no more");
            assert_eq!(w.deliverables().await, vec![], "{path}: nothing committed");
            drop(all);
            w.nothing_held();
        }
    }

    /// A machine slow to take a commit onto its own file, though it answers
    /// each order in time: given up on once [`STAGED_WITHIN`] has gone by
    /// since the call began, its wait for room and its read of the file as
    /// it was counted too. The machine is never told to commit it, what it
    /// staged is dropped, and the thread is told to try again.
    #[tokio::test]
    async fn a_commit_its_machine_is_slow_to_take_is_given_up_on_with_nothing_written() {
        let secs = Duration::from_secs;
        let w = World::new("slow-stage").await;
        let plan = w.plan().await;
        let all = w.all_of(false);
        let commit = w.commit_plan(&plan, &[]);
        w.waits(false).await;
        tokio::time::advance(secs(119)).await;
        w.still_waits(false).await;
        drop(all);
        w.answers("read", secs(19)).await;
        w.answers("stat", secs(119)).await;
        for _ in 0..4 {
            w.answers("stage", secs(59)).await;
        }
        w.is_sent("stage").await;
        tokio::time::advance(STAGED_WITHIN - secs(119 + 19 + 119 + 4 * 59) - MOMENT).await;
        for _ in 0..10 {
            real_moment().await;
        }
        assert!(!commit.is_finished(), "it has a moment left");
        tokio::time::advance(MOMENT * 2).await;
        let late = ended("the call gives up", commit).await.expect_err("committed past its time");
        assert_eq!((&late["code"], &late["retryable"]), (&json!("unavailable"), &json!(true)), "{late}");
        assert!(late["message"].as_str().is_some_and(|why| why.contains("took too long: this try wrote nothing. Try again, or commit it with `state: proposed`")), "{late}");
        until("what it staged is dropped", || w.orders("abort") == 1).await;
        assert_eq!((w.orders("stage"), w.orders("commit")), (5, 0), "never told to commit it");
        assert_eq!(w.deliverables().await[0].head_revision, None, "no revision");
        w.nothing_held();

        // The last chunk was still being written as it was told to drop the
        // save, so that one was left: told once more when it must be in.
        w.answers("stage", Duration::ZERO).await;
        w.answers("abort", Duration::ZERO).await;
        let again = w.until_dropped(2).await;
        assert!(again >= crate::file_write::STAGE_WAIT, "told again after {again:?}");
        w.answers("abort", Duration::ZERO).await;
        for _ in 0..10 {
            real_moment().await;
            tokio::time::advance(crate::file_write::STAGE_WAIT).await;
        }
        assert_eq!((w.orders("abort"), w.orders("commit")), (2, 0), "and then no more");
    }

    /// Its machine away as the write is given up on: told to drop what it
    /// staged once it is back.
    #[tokio::test]
    async fn a_machine_away_when_a_commit_is_given_up_on_drops_what_it_staged_once_back() {
        let w = World::new("away").await;
        let (plan, head) = w.plan_with_head().await;
        let args = json!({ "deliverable": plan, "parents": [head], "text": "new", "summary": "The next plan" });
        let commit = w.call_made(STAGED_WITHIN - Duration::from_secs(10), "away", COMMIT, args);
        w.answers("stat", Duration::ZERO).await;
        w.answers("read", Duration::ZERO).await;
        w.is_sent("stage").await;
        w.hub.way.outbox.drop_node(&w.node, "its link dropped");
        tokio::time::advance(Duration::from_secs(10) + MOMENT).await;
        let late = ended("the call gives up", commit).await.expect_err("committed past its time");
        assert_eq!((&late["code"], &late["retryable"]), (&json!("unavailable"), &json!(true)), "{late}");
        for _ in 0..3 {
            for _ in 0..5 {
                real_moment().await;
            }
            tokio::time::advance(crate::file_write::STAGE_WAIT).await;
        }
        assert_eq!(w.orders("abort"), 0, "it is away");

        *w.slow.lock().unwrap() = Slow::default();
        w.machine(&w.node);
        w.until_dropped(1).await;
        for _ in 0..10 {
            real_moment().await;
            tokio::time::advance(crate::file_write::STAGE_WAIT).await;
        }
        assert_eq!((w.orders("abort"), w.orders("commit")), (1, 0), "told once it is back, and then no more");
    }

    /// Its machine gone part way through the staging, long before the write
    /// is out of time: the caller is told once that chunk is given up on, and
    /// the machine is told to drop what it staged once it is back.
    #[tokio::test]
    async fn a_machine_gone_part_way_through_staging_drops_what_it_staged_once_back() {
        let w = World::new("gone").await;
        let (plan, head) = w.plan_with_head().await;
        let commit = w.commit_plan(&plan, std::slice::from_ref(&head));
        w.answers("stat", Duration::ZERO).await;
        w.answers("read", Duration::ZERO).await;
        w.answers("stage", Duration::ZERO).await;
        w.is_sent("stage").await;
        w.hub.way.outbox.drop_node(&w.node, "its link dropped");
        tokio::time::advance(crate::file_write::STAGE_WAIT + MOMENT).await;
        let failed = ended("the stage fails", commit).await.expect_err("committed half a file");
        assert_eq!(failed["code"], "bytes_unavailable", "failed, not late: {failed}");
        for _ in 0..3 {
            for _ in 0..5 {
                real_moment().await;
            }
            tokio::time::advance(crate::file_write::STAGE_WAIT).await;
        }
        assert_eq!((w.orders("stage"), w.orders("abort")), (2, 0), "it is away");

        *w.slow.lock().unwrap() = Slow::default();
        w.machine(&w.node);
        w.until_dropped(1).await;
        for _ in 0..10 {
            real_moment().await;
            tokio::time::advance(crate::file_write::STAGE_WAIT).await;
        }
        assert_eq!((w.orders("abort"), w.orders("commit")), (1, 0), "told once it is back, and then no more");
        w.nothing_held();
    }

    /// A machine that is there but never says it dropped the save is told
    /// again each [`crate::file_write::STAGE_WAIT`], the wait for its answer
    /// within it, and no more once it has dropped the save itself.
    #[tokio::test]
    async fn a_silent_machine_is_told_to_drop_a_save_once_a_minute_and_no_longer() {
        let (secs, wait) = (Duration::from_secs, crate::file_write::STAGE_WAIT);
        let w = World::new("silent").await;
        let (plan, head) = w.plan_with_head().await;
        let args = json!({ "deliverable": plan, "parents": [head], "text": "new", "summary": "The next plan" });
        let commit = w.call_made(STAGED_WITHIN - secs(10), "silent", COMMIT, args);
        w.answers("stat", Duration::ZERO).await;
        w.answers("read", Duration::ZERO).await;
        w.is_sent("stage").await;
        tokio::time::advance(secs(10) + MOMENT).await;
        ended("the call gives up", commit).await.expect_err("committed past its time");
        until("it is told at once", || w.orders("abort") == 1).await;
        for times in 2..=crate::file_write::LATE_DROPS_MOST + 1 {
            tokio::time::advance(wait + MOMENT).await;
            until("it is told again a minute later", || w.orders("abort") == times).await;
        }
        for _ in 0..5 {
            tokio::time::advance(wait).await;
            for _ in 0..5 {
                real_moment().await;
            }
        }
        assert_eq!(w.orders("abort"), crate::file_write::LATE_DROPS_MOST + 1, "and then no more");
    }

    /// A call that came with none of its time left is told how late it came
    /// and by which clock, that trying again cannot help while that clock is
    /// behind, and never that the file is as it was: an earlier try of it may
    /// have written it.
    #[tokio::test]
    async fn a_commit_that_came_with_no_time_left_is_told_of_the_clock_and_an_earlier_try() {
        let w = World::new("spent").await;
        let (plan, head) = w.plan_with_head().await;
        for (call, ago, minutes) in [("nine", 540, 9), ("ten", 629, 10)] {
            *w.slow.lock().unwrap() = Slow { on: true, ..Slow::default() };
            let args = json!({ "deliverable": plan, "parents": [head], "text": "new", "summary": "The next plan" });
            let commit = w.call_made(Duration::from_secs(ago), call, COMMIT, args);
            w.is_sent("stat").await;
            tokio::time::advance(MOMENT * 2).await;
            let late = ended("the call gives up", commit).await.expect_err("committed past its time");
            assert_eq!((&late["code"], &late["retryable"]), (&json!("unavailable"), &json!(true)), "{late}");
            let why = late["message"].as_str().unwrap();
            for says in [&format!("reached the hub {minutes} minutes after it was made"), "this try wrote nothing", "an earlier try may have written the file", "that machine's clock is behind", "`state: proposed`"] {
                assert!(why.contains(says), "{call}: {says}: {why}");
            }
            assert_eq!((w.orders("stage"), w.orders("commit")), (0, 0), "nothing written");
        }
    }

    /// `late` tells a call made nine minutes ago of the clock, and that an
    /// earlier try may have written the file only if it `writes` one.
    fn told_of_the_clock(late: &Value, writes: bool) {
        let why = late["message"].as_str().unwrap();
        assert_eq!((&late["code"], &late["retryable"]), (&json!("unavailable"), &json!(true)), "{late}");
        assert!(why.contains("reached the hub 9 minutes after it was made") && why.contains("that machine's clock is behind"), "{why}");
        assert_eq!(why.contains("an earlier try may have written the file"), writes, "{why}");
    }

    /// A proposal that came so is told of the clock alone: no try of it
    /// writes the file.
    #[tokio::test]
    async fn a_proposal_that_came_with_no_time_left_is_told_of_the_clock_alone() {
        let w = World::new("spent-proposal").await;
        let (plan, head) = w.plan_with_head().await;
        *w.slow.lock().unwrap() = Slow { on: true, ..Slow::default() };
        let patches = json!([{ "op": "xlsx_set_cell", "sheet": { "name": "Sales" }, "cell": "B2", "value": { "type": "number", "value": 5.0 } }]);
        let proposal = w.call_made(Duration::from_secs(540), "propose", PROPOSE, json!({ "deliverable": plan, "base_revision": head, "patches": patches, "summary": "Five" }));
        w.is_sent("read").await;
        tokio::time::advance(MOMENT * 2).await;
        told_of_the_clock(&ended("the call gives up", proposal).await.expect_err("proposed past its time"), false);
    }

    /// A commit that came so and finds no room is told of the clock too, not
    /// that the hub is busy.
    #[tokio::test]
    async fn a_commit_that_came_with_no_time_left_and_finds_no_room_is_told_of_the_clock() {
        let w = World::new("spent-room").await;
        let plan = w.plan().await;
        let all = w.all_of(false);
        let commit = w.call_made(Duration::from_secs(540), "room", COMMIT, json!({ "deliverable": plan, "text": "new", "summary": "The next plan" }));
        until("it asks for room", || w.at(false) == 2 || commit.is_finished()).await;
        tokio::time::advance(MOMENT * 2).await;
        told_of_the_clock(&ended("the call gives up", commit).await.expect_err("let in past the most"), true);
        drop(all);
        w.nothing_held();
    }

    /// A call sent again after a dropped link or a hub's restart has what is
    /// left of its time since its node made it, never all of it again; one
    /// whose node's clock is plainly wrong has all of it.
    #[test]
    fn a_call_has_what_is_left_of_its_time_since_its_node_made_it() {
        let now = 1_900_000_000_000;
        let secs = Duration::from_secs;
        for (ago, left) in [(0, 540), (1, 539), (300, 240), (540, 0), (600, 0), (630, 0), (631, 540), (86_400, 540), (-60, 540)] {
            assert_eq!(staged_within(now, now - ago * 1_000), secs(left), "made {ago} s ago");
        }
        for none in [0, -1, i64::MIN] {
            assert_eq!(staged_within(now, none), STAGED_WITHIN, "no time of its own");
        }
        assert_eq!(staged_within(now, i64::MAX), STAGED_WITHIN);
    }

    /// The time a commit has is its node's call's, not the hub's first sight
    /// of it.
    #[tokio::test]
    async fn a_commit_sent_again_is_given_up_on_by_when_its_node_made_it() {
        let secs = Duration::from_secs;
        let w = World::new("again").await;
        let (plan, head) = w.plan_with_head().await;
        let args = json!({ "deliverable": plan, "parents": [head], "text": "new", "summary": "The next plan" });
        let commit = w.call_made(secs(500), "again", COMMIT, args);
        w.is_sent("stat").await;
        tokio::time::advance(secs(40) - MOMENT).await;
        for _ in 0..10 {
            real_moment().await;
        }
        assert!(!commit.is_finished(), "it has a moment left");
        tokio::time::advance(MOMENT * 2).await;
        let late = ended("the call gives up", commit).await.expect_err("committed past its time");
        assert_eq!((&late["code"], &late["retryable"]), (&json!("unavailable"), &json!(true)), "{late}");
        assert_eq!((w.orders("stage"), w.orders("commit")), (0, 0), "nothing written");
    }

    /// What a call onto a machine's own file reads first, a commit's
    /// `file_path` or the file a patch is made against, ends by the same
    /// time, its room given back and nothing more asked of the machine. A
    /// new deliverable's `file_path`, which is written to no machine, is
    /// read for as long as it takes.
    #[tokio::test]
    async fn what_is_read_before_a_machines_file_is_written_ends_by_the_same_time() {
        let left = Duration::from_secs(10);
        let ago = STAGED_WITHIN - left;
        let w = World::new("slow-before").await;
        let (plan, head) = w.plan_with_head().await;
        let patches = json!([{ "op": "xlsx_set_cell", "sheet": { "name": "Sales" }, "cell": "B2", "value": { "type": "number", "value": 5.0 } }]);
        for (call, tool, args) in [
            ("file", COMMIT, json!({ "deliverable": plan, "parents": [head], "file_path": LARGE, "summary": "The next plan" })),
            ("file-proposed", COMMIT, json!({ "deliverable": plan, "state": "proposed", "file_path": LARGE, "summary": "The next plan" })),
            ("patch", PATCH, json!({ "deliverable": plan, "base_revision": head, "patches": patches, "summary": "Five" })),
            ("propose", PROPOSE, json!({ "deliverable": plan, "base_revision": head, "patches": patches, "summary": "Five" })),
        ] {
            *w.slow.lock().unwrap() = Slow { on: true, ..Slow::default() };
            let asked = w.call_made(ago, call, tool, args);
            w.is_sent("read").await;
            tokio::time::advance(left + MOMENT).await;
            let late = ended("the call gives up", asked).await.expect_err("read past its time");
            assert_eq!((&late["code"], &late["retryable"]), (&json!("unavailable"), &json!(true)), "{call}: {late}");
            // Only a write may have been made by an earlier try.
            let then = if matches!(call, "file" | "patch") { "If the call was sent again" } else { "Try again" };
            assert!(late["message"].as_str().is_some_and(|why| why.contains(&format!("took too long: this try wrote nothing. {then}"))), "{call}: {late}");
            assert_eq!(w.slow.lock().unwrap().orders, ["read"], "{call}");
            w.nothing_held();
        }
        assert_eq!(w.deliverables().await[0].revision_count, 1, "nothing committed or proposed");

        *w.slow.lock().unwrap() = Slow { on: true, ..Slow::default() };
        let args = json!({ "name": "Clip.mp4", "media_type": "video/mp4", "file_path": LARGE, "summary": "A clip" });
        let new = w.call_made(ago, "new", COMMIT, args);
        w.answers("read", Duration::from_secs(19)).await;
        w.answers("read", Duration::from_secs(19)).await;
        ended("it is committed", new).await.expect("a new deliverable's file is read past that");
    }

    /// The file as it is now not read out in time, where it could not be
    /// written anyway: proposed, as one read in time would be.
    #[tokio::test]
    async fn a_file_read_too_late_that_cannot_be_written_is_proposed() {
        let w = World::new("slow-unwritable").await;
        let plan = w.plan().await;
        w.hub.way.files.get().unwrap().writes().state.note_features(&w.node, &[]);
        let args = json!({ "deliverable": plan, "text": "new", "summary": "The next plan" });
        let commit = w.call_made(STAGED_WITHIN - Duration::from_secs(10), "unwritable", COMMIT, args);
        w.is_sent("read").await;
        tokio::time::advance(Duration::from_secs(10) + MOMENT).await;
        let proposed = ended("it is proposed", commit).await.expect("proposed");
        assert_eq!((&proposed["outcome"], &proposed["reason"]), (&json!("proposed"), &json!("source_not_writable")), "{proposed}");
        assert_eq!(w.slow.lock().unwrap().orders, ["read"], "nothing asked of the machine but that");
        let row = w.deliverables().await.remove(0);
        assert_eq!((row.head_revision, row.revision_count), (None, 1), "a proposal, no head");
        w.nothing_held();
    }

    /// The file as it is now, not read out in time: nothing is asked of the
    /// machine but that.
    #[tokio::test]
    async fn a_commit_whose_file_is_not_read_in_time_is_given_up_on_unwritten() {
        let w = World::new("slow-read").await;
        let plan = w.plan().await;
        let actor = Actor::Thread { thread: w.thread.clone() };
        let deliverable = w.deliverables().await.remove(0);
        assert_eq!(deliverable.id, plan);
        let (engine, way, thread) = (w.engine(), w.hub.way.clone(), w.thread.clone());
        let due = Due { by: tokio::time::Instant::now() + Duration::from_secs(10), sent_ago: Duration::ZERO, spent: false, writes: true };
        let row = deliverable.clone();
        let commit = tokio::spawn(async move { engine.commit_to(&way, &thread, "late-read", row, RevisionState::Committed, Vec::new(), "The next plan".into(), b"new".to_vec(), due).await });
        w.is_sent("read").await;
        tokio::time::advance(Duration::from_secs(10) + MOMENT).await;
        let late = ended("it gives up", commit).await.expect_err("committed past its time");
        assert_eq!((late.code, &late.extra["retryable"]), ("unavailable", &json!(true)), "{late:?}");
        assert_eq!(w.slow.lock().unwrap().orders, ["read"]);

        // Nor written by a write already out of time, through the source.
        w.slow.lock().unwrap().kept.clear();
        let source = HubByteSource::new(Arc::downgrade(&w.hub.way));
        let write = tokio::spawn(async move { source.write_back(&actor, &deliverable, b"new", &pill_proto::sha256_hex(&[7; 1_000]), None, tokio::time::Instant::now()).await });
        w.is_sent("stat").await;
        tokio::time::advance(MOMENT).await;
        assert_eq!(ended("the write gives up", write).await, Err(ByteSourceError::Late));
        assert_eq!((w.orders("stage"), w.orders("commit")), (0, 0));
    }

    /// Staged in time, the save is the machine's to commit: its answer is
    /// waited for past [`STAGED_WITHIN`], as the file may hold it already,
    /// and the revision lands on the head it was built on.
    #[tokio::test]
    async fn a_commit_its_machine_was_told_to_make_is_waited_for_past_the_deadline() {
        let secs = Duration::from_secs;
        let w = World::new("slow-commit").await;
        let (plan, head) = w.plan_with_head().await;

        let commit = w.commit_plan(&plan, std::slice::from_ref(&head));
        w.answers("stat", secs(119)).await;
        // What it replaces, kept for a diff.
        w.answers("read", secs(19)).await;
        for _ in 0..PLAN_PIECES {
            w.answers("stage", secs(57)).await;
        }
        assert_eq!(STAGED_WITHIN - secs(119 + 19 + PLAN_PIECES as u64 * 57), secs(3), "staged just in time");
        w.answers("commit", secs(299)).await;
        let landed = ended("it lands", commit).await.expect("committed");
        let now = w.deliverables().await[0].head_revision.clone().expect("a head");
        assert_ne!(now, head, "{landed}");
        assert_eq!((w.orders("commit"), w.orders("abort")), (1, 0));
        w.nothing_held();
    }

    /// A deliverable read whole, saved or sent while every place among the
    /// few held whole is taken: each waits so long, then is told to try
    /// again, in words of what it was, having put nothing on the machine and
    /// holding no place after.
    #[tokio::test]
    async fn a_save_and_a_send_held_whole_are_told_to_try_again() {
        use crate::file_save::{WHOLE_SAVES_MOST, WHOLE_SAVE_WAIT};
        let w = World::new("whole-busy").await;
        let engine = w.engine();
        // Its source gives a kept file whole alone.
        engine.set_byte_source(MemoryByteSource::new());
        w.hub.way.files.get().unwrap().note_features(&w.node, &[pill_proto::wire::FILE_WRITE_FEATURE.to_owned(), pill_proto::wire::FILES_AGENT_WRITES_FEATURE.to_owned()], false);
        let kept = crate::attachments::keep_upload(&stores_of(&w.hub.way), b"# Notes", Some("notes.md"), Some("text/markdown"), 1).unwrap().id;
        let made = w.send("deliverable.register", json!({ "project": w.project, "name": "notes.md", "media_type": "text/markdown", "source": { "kind": "artifact", "attachment": kept } })).await;
        let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } = made else { panic!("{made:?}") };

        let mut held = Vec::new();
        for _ in 0..WHOLE_SAVES_MOST {
            held.push(engine.whole_save(WholeTo::Save).await.unwrap());
        }
        let save = w.call("save", SAVE, json!({ "deliverable": deliverable, "to": "notes.md" }));
        let send = w.call("send", crate::file_write::SEND_TOOL, json!({ "deliverable": deliverable, "node": w.node, "path": "/w/sent.md" }));
        until("both wait for a place, or one was refused before it", || engine.whole_saves.at() == WHOLE_SAVES_MOST + 2 || save.is_finished() || send.is_finished()).await;
        if save.is_finished() {
            panic!("the save never waited: {:?}", save.await);
        }
        if send.is_finished() {
            panic!("the send never waited: {:?}", send.await);
        }
        tokio::time::advance(WHOLE_SAVE_WAIT - MOMENT).await;
        real_moment().await;
        assert!(!save.is_finished() && !send.is_finished(), "given up on too soon");
        tokio::time::advance(MOMENT * 2).await;

        let save = ended("the save gives up", save).await.expect_err("saved while every place was held");
        assert_eq!((&save["code"], &save["retryable"]), (&json!("unavailable"), &json!(true)), "{save}");
        let said = save["message"].as_str().unwrap();
        assert!(said.contains("this save ") && said.contains("nothing was saved") && said.contains("Try again"), "{save}");
        let send = ended("the send gives up", send).await.expect_err("sent while every place was held").to_string();
        assert!(send.contains("this send ") && send.contains("nothing was sent") && send.contains("Try again") && !send.contains("was saved"), "{send}");
        assert_eq!((w.orders("stage"), w.orders("commit")), (0, 0), "nothing was put on the machine");
        assert_eq!(engine.whole_saves.at(), WHOLE_SAVES_MOST, "neither waits on");
        drop(held);
        assert_eq!(engine.whole_saves.at(), 0, "every place given back");
    }

    /// The output of a render the hub ran waits its turn past where a tool
    /// call gives up, and is registered once there is room; the same file
    /// told by the thread's own call is given up on, for it to try again.
    #[tokio::test]
    async fn a_render_the_hub_ran_waits_for_room_longer_than_a_call_does() {
        let w = World::new("render").await;
        crate::integrations::media_render::set_exec_for_tests(&w.hub.way, Arc::new(|_thread, _args, plan_only| Box::pin(async move { Ok(if plan_only { json!({ "proxied": false }) } else { json!({ "exit_code": 0, "stdout": "", "stderr": "", "duration_ms": 5 }) }) })));
        let start = |command: Option<Value>| {
            let mut args = json!({ "provider": "replicate", "operation": "predict", "model": "black-forest-labs/flux-schnell", "label": "Poster", "media_type": "image/png" });
            if let Some(command) = command {
                (args["command"], args["output_file_path"]) = (command, json!(LARGE));
            }
            args
        };
        let id_of = |started: Value| started["render"]["id"].as_str().unwrap_or_else(|| panic!("started: {started}")).to_owned();
        let own = id_of(ended("it starts", w.call("start-own", "media_render_start", start(None))).await.unwrap());

        let all = w.all_of(false);
        let ran = id_of(ended("it starts", w.call("start-ran", "media_render_start", start(Some(json!(["run", "black-forest-labs/flux-schnell"]))))).await.unwrap());
        w.waits(false).await;
        assert_eq!(w.render(&ran)["state"], "succeeded", "the run itself is over");
        let told = w.call("told", "media_render_update", json!({ "render": own, "state": "succeeded", "output_file_path": LARGE }));
        until("both wait for room", || w.at(false) == 3).await;

        tokio::time::advance(COMMIT_HELD_WAIT + MOMENT).await;
        let told = ended("the call gives up", told).await.unwrap();
        assert!(told["render"]["error"].as_str().is_some_and(|why| why.starts_with("Output not registered · the hub is busy")), "{told}");
        tokio::time::advance(Duration::from_secs(150) - COMMIT_HELD_WAIT).await;
        w.still_waits(false).await;
        let waiting = w.render(&ran);
        assert!(waiting.get("error").is_none() && waiting.get("deliverable_id").is_none(), "{waiting}");

        drop(all);
        until("its output is registered", || w.render(&ran)["deliverable_id"].is_string()).await;
        assert!(w.render(&ran).get("error").is_none(), "{}", w.render(&ran));
        until("its room is given back", || w.at(false) == 0).await;
        w.nothing_held();

        // Room that never comes: given up on in the end, and said so.
        let all = w.all_of(false);
        let ran = id_of(ended("it starts", w.call("start-late", "media_render_start", start(Some(json!(["run", "black-forest-labs/flux-schnell"]))))).await.unwrap());
        w.waits(false).await;
        tokio::time::advance(COMMIT_HUB_WAIT + MOMENT).await;
        until("it is given up on", || w.render(&ran)["error"].is_string()).await;
        assert!(w.render(&ran)["error"].as_str().is_some_and(|why| why.starts_with("Output not registered · the hub is busy")), "{}", w.render(&ran));
        drop(all);
        w.nothing_held();
    }
}
