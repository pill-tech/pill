//! The deliverable layer's durable primitives: what humans and agents
//! co-author (a spreadsheet, a document, a deck, a PDF, a model, a
//! recording, a dataset, code), kept apart from where its bytes live.
//!
//! - [`Deliverable`] (`del_…`): a stable identity for one deliverable,
//!   whatever carries its bytes (a file on a node, a kept artifact, a
//!   provider's document), with the head of its lineage.
//! - [`DeliverableRevision`] (`rev_…`): one immutable node of that lineage.
//!   A revision is `committed` (the head moves to it), `proposed` (an
//!   agent's change waiting on a person: it never writes through, the head
//!   stays where it is), `rejected` or `superseded`.
//! - [`DeliverableNote`] (`dnt_…`): one note anchored on an exact revision
//!   by a composable [`DeliverableSelector`] (cells, text, a slide, a page,
//!   a time range, a region, a point on a model, a DOM node, code lines, a
//!   record, or the whole), `open` or `resolved`, a `draft` in its author's
//!   pending tray until it is `sent` to a thread, and how its anchor was
//!   carried onto a later revision.
//! - [`DeliverablePin`]: the deliverables a notice or an ask shows, each
//!   pinned to an exact revision, so a reader can tell when the head moved
//!   past what was asked about ([`is_stale`]), and what a reviewer's answer
//!   carried (the revision they edited, the notes they attached). Kept
//!   beside the notice or ask, never in it: their rows are untouched.
//!
//! Nothing here names a file format, a tool or a person.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::{AskId, AttachmentId, DeliverableId, DeliverableNoteId, DeliverableRevisionId, Millis, NodeId, NoticeId, OutcomeId, PlaceId, ProjectId, ThreadId};
use crate::rows::{Actor, Revision};

/// The longest name, in characters.
pub const DELIVERABLE_NAME_MOST: usize = 256;
/// The longest media type, in characters.
pub const DELIVERABLE_MEDIA_TYPE_MOST: usize = 255;
/// The longest path, in characters.
pub const DELIVERABLE_PATH_MOST: usize = 4096;
/// The longest provider name, external id or URL, in characters.
pub const DELIVERABLE_EXTERNAL_MOST: usize = 2048;
/// The longest external version (a fingerprint), in characters.
pub const DELIVERABLE_VERSION_MOST: usize = 256;
/// The most deliverables one project (or the work outside projects) keeps,
/// archived ones aside.
pub const DELIVERABLES_MOST: i64 = 100_000;
/// How many of them it keeps before each new registration, and each one
/// unarchived, warns that the most is near.
pub const DELIVERABLES_WARN_AT: i64 = 80_000;
const _: () = assert!(0 < DELIVERABLES_WARN_AT && DELIVERABLES_WARN_AT < DELIVERABLES_MOST);
/// The most revisions one deliverable keeps.
pub const REVISIONS_MOST: u64 = 10_000;
/// The most parents one revision names.
pub const REVISION_PARENTS_MOST: usize = 8;
/// The longest revision summary, in characters.
pub const REVISION_SUMMARY_MOST: usize = 500;
/// The longest change set headline, in characters.
pub const CHANGE_SET_HEADLINE_MOST: usize = 500;
/// The most selectors a change set summary names.
pub const CHANGE_SET_SELECTORS_MOST: usize = 64;
/// The most bytes an inline patch holds.
pub const INLINE_PATCH_MOST: usize = 256 * 1024;
/// The longest snapshot id, in characters.
pub const SNAPSHOT_ID_MOST: usize = 256;
/// The most replies one note keeps.
pub const NOTE_REPLIES_MOST: usize = 64;
/// The most notes one deliverable keeps.
pub const NOTES_MOST: i64 = 5_000;
/// The most notes one batch sends.
pub const NOTE_BATCH_MOST: usize = 200;
/// The most deliverables a notice or an ask pins.
pub const DELIVERABLE_REFS_MOST: usize = 12;
/// The longest pinned title, in characters.
pub const DELIVERABLE_REF_TITLE_MOST: usize = 256;
/// The longest pinned summary, in characters.
pub const DELIVERABLE_REF_SUMMARY_MOST: usize = 2000;
/// The most notes a review answer attaches.
pub const REVIEW_NOTES_MOST: usize = 64;
/// The most notes a `deliverables.notes` page gives with whole threads of
/// replies (`include_replies`).
pub const DELIVERABLE_NOTES_WITH_REPLIES_MOST: u32 = 50;
/// The longest quote a selector carries, in characters.
pub const SELECTOR_QUOTE_MOST: usize = 4000;
/// The longest context around a quote, in characters.
pub const SELECTOR_CONTEXT_MOST: usize = 500;
/// The longest name or id inside a selector (a sheet, a block, a shape, a
/// track, a table, a column), in characters.
pub const SELECTOR_NAME_MOST: usize = 256;
/// The longest CSS selector or XPath, in characters.
pub const SELECTOR_DOM_MOST: usize = 2000;
/// The longest record primary key, in characters.
pub const SELECTOR_KEY_MOST: usize = 1024;
/// How many rows a list gives when it is not told.
pub const DELIVERABLE_LIST_DEFAULT: u32 = 50;
/// The most rows a list gives.
pub const DELIVERABLE_LIST_MOST: u32 = 500;
/// How many lines a notice may run to before it opens as a full page.
pub const NOTICE_FOCUS_LINES: usize = 3;
/// The most drafts one author keeps on one deliverable's pending tray.
pub const DRAFTS_PER_AUTHOR_MOST: i64 = 64;
/// The most `limit` a list of revisions or notes takes.
pub const DELIVERABLE_PAGE_MOST: u32 = 100;
/// The most `limit` that brings whole rows (inline patches, change-set
/// selectors, every reply).
pub const DELIVERABLE_WHOLE_MOST: u32 = 10;
/// The most waiting proposals `deliverables.get` names (newest first).
pub const PROPOSED_SHOWN_MOST: usize = 20;
/// The most notices and asks one `deliverables.pins` reads.
pub const PINS_READ_MOST: usize = 50;
/// The largest whole number a client's JavaScript holds exactly (2^53 - 1):
/// sizes, times and frames are held to it.
pub const JS_MAX_SAFE_INT: u64 = 9_007_199_254_740_991;

// ------------------------------------------------------------------ checks

/// Text held to its most characters, trimmed: Err naming `what` when
/// empty (unless `may_be_empty`), too long, or holding a NUL.
fn bounded(text: &str, what: &str, most: usize, may_be_empty: bool) -> Result<(), String> {
    if text.contains('\0') {
        return Err(format!("{what} holds a NUL character"));
    }
    if !may_be_empty && text.trim().is_empty() {
        return Err(format!("{what} cannot be empty"));
    }
    if text.chars().count() > most {
        return Err(format!("{what} is longer than {most} characters"));
    }
    Ok(())
}

fn bounded_opt(text: &Option<String>, what: &str, most: usize) -> Result<(), String> {
    match text {
        Some(text) => bounded(text, what, most, false),
        None => Ok(()),
    }
}

/// Whether a SHA-256 is 64 lowercase hex characters.
pub fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A deliverable's name, trimmed.
pub fn deliverable_name(name: &str) -> Result<String, String> {
    bounded(name, "a deliverable's name", DELIVERABLE_NAME_MOST, false)?;
    Ok(name.trim().to_owned())
}

/// A media type (`type/subtype`, parameters allowed), trimmed and
/// lowercased.
pub fn deliverable_media_type(media_type: &str) -> Result<String, String> {
    bounded(media_type, "a deliverable's media type", DELIVERABLE_MEDIA_TYPE_MOST, false)?;
    let lowered = media_type.trim().to_ascii_lowercase();
    let essence = lowered.split(';').next().unwrap_or_default().trim();
    let mut halves = essence.split('/');
    let (Some(kind), Some(sub), None) = (halves.next(), halves.next(), halves.next()) else {
        return Err(format!("`{media_type}` is not a media type (`type/subtype`)"));
    };
    let token = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || "!#$&^_.+-".contains(c));
    if !token(kind) || !token(sub) {
        return Err(format!("`{media_type}` is not a media type (`type/subtype`)"));
    }
    Ok(lowered)
}

/// An external version (a fingerprint the source gave), trimmed.
pub fn deliverable_external_version(version: &str) -> Result<String, String> {
    bounded(version, "an external version", DELIVERABLE_VERSION_MOST, false)?;
    Ok(version.trim().to_owned())
}

// ------------------------------------------------------------------ scope

/// Whose a deliverable outside projects is, as it was registered: the
/// owner's (the member, the hub, the owner's own threads outside projects)
/// or work's (any other thread outside projects). Work outside projects
/// sees work's alone, never the owner's. A project's deliverable is its
/// project's, whatever this says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeliverableScope {
    // The owner's own: held from work. A row that does not say is held.
    #[default]
    Owner,
    Work,
}

impl DeliverableScope {
    pub fn as_str(self) -> &'static str {
        match self {
            DeliverableScope::Owner => "owner",
            DeliverableScope::Work => "work",
        }
    }
}

// ----------------------------------------------------------------- source

/// Where a deliverable's bytes live.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeliverableSource {
    /// A file on a node, by its path there.
    Node {
        node: NodeId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place: Option<PlaceId>,
        path: String,
    },
    /// A file the hub keeps.
    Artifact { attachment: AttachmentId },
    /// A document a provider keeps, by its id there.
    Provider {
        provider: String,
        external_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
    },
}

impl DeliverableSource {
    /// What it lacks or holds wrongly, in words.
    pub fn check(&self) -> Result<(), String> {
        match self {
            DeliverableSource::Node { path, .. } => bounded(path, "a node file's path", DELIVERABLE_PATH_MOST, false),
            DeliverableSource::Artifact { .. } => Ok(()),
            DeliverableSource::Provider { provider, external_id, url } => {
                bounded(provider, "a provider's name", SELECTOR_NAME_MOST, false)?;
                bounded(external_id, "a provider's document id", DELIVERABLE_EXTERNAL_MOST, false)?;
                bounded_opt(url, "a provider's URL", DELIVERABLE_EXTERNAL_MOST)?;
                match url {
                    // Opened as a link by a client: the web alone, never
                    // `javascript:` or `data:`.
                    Some(url) if url.chars().any(char::is_control) => Err("a provider's URL holds a control character".into()),
                    Some(url) => crate::blocks::web("a provider's URL", url),
                    None => Ok(()),
                }
            }
        }
    }

    /// What one deliverable is registered by, within its project: the
    /// same bytes in the same place are the same deliverable. A node file
    /// by its node and path (the place it was reached through is not part
    /// of it), an artifact by its id, a provider's document by provider
    /// (any case) and id.
    pub fn key(&self) -> String {
        match self {
            DeliverableSource::Node { node, path, .. } => format!("node:{node}:{}", path.trim()),
            DeliverableSource::Artifact { attachment } => format!("artifact:{attachment}"),
            DeliverableSource::Provider { provider, external_id, .. } => {
                format!("provider:{}:{}", provider.trim().to_lowercase(), external_id.trim())
            }
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            DeliverableSource::Node { .. } => "node",
            DeliverableSource::Artifact { .. } => "artifact",
            DeliverableSource::Provider { .. } => "provider",
        }
    }
}

// ------------------------------------------------------------ deliverable

/// A Deliverable (`final_deliverable`) or a `working_asset`.
// A working asset (an SFX stem, a B-roll clip, a voice snippet, a 3D frame
// made on the way to a Deliverable) is kept with its render and its parent,
// left out of the default list until promoted (`deliverable.promote`). Kept
// in the row's body alone: no column, no schema change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeliverableRole {
    #[default]
    FinalDeliverable,
    WorkingAsset,
}

impl DeliverableRole {
    pub fn as_str(self) -> &'static str {
        match self {
            DeliverableRole::FinalDeliverable => "final_deliverable",
            DeliverableRole::WorkingAsset => "working_asset",
        }
    }

    pub fn is_final(&self) -> bool {
        *self == DeliverableRole::FinalDeliverable
    }
}

/// The longest render job id a deliverable keeps, in characters.
pub const RENDER_JOB_ID_MOST: usize = 64;

/// A render job's id as a deliverable keeps it: `rnd_` and up to 60 more
/// ASCII letters, digits, `-` or `_`.
pub fn render_job_id(id: &str) -> Result<String, String> {
    let id = id.trim();
    let ok = id.len() <= RENDER_JOB_ID_MOST && id.len() > 4 && id.starts_with("rnd_") && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if ok {
        Ok(id.to_owned())
    } else {
        Err("`render_job_id` is a render's id (`rnd_…`)".to_owned())
    }
}

/// One deliverable, whatever carries its bytes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Deliverable {
    pub id: DeliverableId,
    /// The project whose work it is; none for work outside projects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// Whose one outside projects is, set once when it is registered.
    #[serde(default)]
    pub scope: DeliverableScope,
    /// The thread it was made in or for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// The outcome it serves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<OutcomeId>,
    pub name: String,
    pub media_type: String,
    pub source: DeliverableSource,
    /// The newest committed revision; none before the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_revision: Option<DeliverableRevisionId>,
    /// How many revisions it has, in every state: the last one's `seq`.
    #[serde(default)]
    pub revision_count: u64,
    /// The source's own fingerprint of its bytes as last seen (a hash, an
    /// mtime and size).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_version: Option<String>,
    #[serde(default)]
    pub archived: bool,
    /// The newest revision whose held edits were returned to a thread
    /// (`note_send_batch` or `answer_review` carrying them): the held edits
    /// a person still has to send start after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edits_returned_through: Option<DeliverableRevisionId>,
    /// A final deliverable (left out) or a working asset, left out of the
    /// default list (`deliverables.list`) until promoted.
    #[serde(default, skip_serializing_if = "DeliverableRole::is_final")]
    pub role: DeliverableRole,
    /// The deliverable a working asset was made for, of the same project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_deliverable: Option<DeliverableId>,
    /// The media render that made it (`rnd_…`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_job_id: Option<String>,
    pub created_at: Millis,
    pub updated_at: Millis,
    pub created_by: Actor,
    pub rev: Revision,
    pub created_rev: Revision,
}

// --------------------------------------------------------------- revision

/// Where a revision stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RevisionState {
    // Written: the head moved to it when it was made, or when its
    // proposal was accepted.
    #[default]
    Committed,
    // Proposed and waiting on a person: never written through, the head
    // stays where it is.
    Proposed,
    // A proposal turned down.
    Rejected,
    // A proposal replaced by a later committed revision (a merge of it).
    Superseded,
}

impl RevisionState {
    pub fn as_str(self) -> &'static str {
        match self {
            RevisionState::Committed => "committed",
            RevisionState::Proposed => "proposed",
            RevisionState::Rejected => "rejected",
            RevisionState::Superseded => "superseded",
        }
    }
}

/// Where a revision's bytes are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RevisionContentRef {
    // A file the hub keeps.
    Attachment { attachment: AttachmentId },
    // A snapshot a node keeps of its file.
    NodeSnapshot {
        node: NodeId,
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snapshot_id: Option<String>,
    },
    // A change, as JSON, against its parent (at most 256 KiB).
    InlinePatch { patch_json: String },
}

impl RevisionContentRef {
    pub fn check(&self) -> Result<(), String> {
        match self {
            RevisionContentRef::Attachment { .. } => Ok(()),
            RevisionContentRef::NodeSnapshot { path, snapshot_id, .. } => {
                bounded(path, "a snapshot's path", DELIVERABLE_PATH_MOST, false)?;
                bounded_opt(snapshot_id, "a snapshot's id", SNAPSHOT_ID_MOST)
            }
            RevisionContentRef::InlinePatch { patch_json } => {
                if patch_json.len() > INLINE_PATCH_MOST {
                    return Err(format!("an inline patch is at most {INLINE_PATCH_MOST} bytes: keep it as an attachment"));
                }
                serde_json::from_str::<serde_json::Value>(patch_json).map(|_| ()).map_err(|err| format!("an inline patch is JSON: {err}"))
            }
        }
    }
}

/// A compact, typed account of what a revision changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChangeSetSummary {
    /// One line: `14 cells, 2 formulas`.
    pub headline: String,
    #[serde(default)]
    pub changed_count: u32,
    /// How many of its changes collide with a person's edits.
    #[serde(default)]
    pub conflict_count: u32,
    /// Where it changed, at most 64.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selectors: Vec<DeliverableSelector>,
}

impl ChangeSetSummary {
    pub fn check(&self) -> Result<(), String> {
        bounded(&self.headline, "a change set's headline", CHANGE_SET_HEADLINE_MOST, false)?;
        if self.conflict_count > self.changed_count {
            return Err("a change set has no more conflicts than changes".into());
        }
        if self.selectors.len() > CHANGE_SET_SELECTORS_MOST {
            return Err(format!("a change set names at most {CHANGE_SET_SELECTORS_MOST} selectors"));
        }
        self.selectors.iter().try_for_each(DeliverableSelector::check)
    }
}

/// One immutable node of a deliverable's lineage.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeliverableRevision {
    pub id: DeliverableRevisionId,
    pub deliverable: DeliverableId,
    /// 1, 2, 3, … within its deliverable, in every state.
    pub seq: u64,
    /// The revisions it was made from: none for the first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parents: Vec<DeliverableRevisionId>,
    pub state: RevisionState,
    pub content_ref: RevisionContentRef,
    /// Its bytes' SHA-256, lowercase hex.
    pub sha256: String,
    pub byte_size: u64,
    /// Who made it.
    pub actor: Actor,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_set_summary: Option<ChangeSetSummary>,
    pub created_at: Millis,
    /// When a proposal was accepted, rejected or superseded, and by whom.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_by: Option<Actor>,
    /// The committed revision that superseded it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<DeliverableRevisionId>,
    /// A person's save kept for their next send (`hold_wake`): its thread
    /// was not woken for it, and it waits to be returned with their notes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    pub rev: Revision,
    pub created_rev: Revision,
}

// --------------------------------------------------------------- selector

/// A rectangle in a page's, slide's or frame's own coordinates, each in
/// `[0, 1]`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NormalizedRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// What a float may be off by at an edge.
const EDGE: f64 = 1e-9;

fn unit(value: f64, what: &str) -> Result<(), String> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        return Err(format!("{what} is in [0, 1]"));
    }
    Ok(())
}

fn region(x: f64, y: f64, w: f64, h: f64) -> Result<(), String> {
    unit(x, "`x`")?;
    unit(y, "`y`")?;
    unit(w, "`w`")?;
    unit(h, "`h`")?;
    if x + w > 1.0 + EDGE || y + h > 1.0 + EDGE {
        return Err("a region stays inside [0, 1]: `x + w` and `y + h` are at most 1".into());
    }
    Ok(())
}

impl NormalizedRect {
    pub fn check(&self) -> Result<(), String> {
        region(self.x, self.y, self.w, self.h)
    }
}

/// Where in a deliverable a note (or a change) is, composable across
/// every kind of deliverable. Its kind is `kind`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeliverableSelector {
    /// A range of a sheet: `C14:F18`, `B:D`, `3:5`, `A1`.
    Cells {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sheet_id: Option<String>,
        sheet_name: String,
        range: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value_quote: Option<String>,
    },
    /// Words in a document, found by quote and context, and by offsets
    /// where they are known.
    Text {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        block_id: Option<String>,
        exact: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prefix: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        suffix: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        utf16_start: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        utf16_end: Option<u32>,
    },
    /// A slide, or a shape or region on it.
    Slide {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slide_id: Option<String>,
        /// 0-based.
        slide_index: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shape_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rect: Option<NormalizedRect>,
    },
    /// A page, or a region or quote on it.
    Page {
        /// 0-based.
        page_index: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rect: Option<NormalizedRect>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text_quote: Option<String>,
    },
    /// A moment or a range of a recording, in microseconds.
    Time {
        start_us: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_us: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame_index: Option<u64>,
    },
    /// A region of an image or a canvas, each in `[0, 1]`.
    Geometry {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// A point on a 3D model, in world space, with the camera it was seen
    /// from (`[eye x, y, z, target x, y, z]`).
    Model {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mesh_path: Option<String>,
        world_pos: [f64; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        normal: Option<[f64; 3]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        camera: Option<[f64; 6]>,
    },
    /// A node of a web page.
    Dom {
        css_selector: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        xpath: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text_quote: Option<String>,
    },
    /// Lines of code, 1-based and inclusive.
    Code {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        start_line: u32,
        end_line: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snippet_hash: Option<String>,
    },
    /// A record of a dataset or a database, or one of its fields.
    Record {
        table: String,
        primary_key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        column: Option<String>,
    },
    /// The deliverable as a whole.
    Whole,
}

/// Every selector kind, by its name, in order.
pub const SELECTOR_KINDS: [&str; 11] = ["cells", "text", "slide", "page", "time", "geometry", "model", "dom", "code", "record", "whole"];

/// Each kind's fields, as a tool's schema says them (`?` optional; `rect`
/// is `{x,y,w,h}` in [0,1]).
pub const SELECTOR_FIELDS: &str = "cells{sheet_name,range(A1),sheet_id?,value_quote?} text{exact,prefix?,suffix?,block_id?,utf16_start?,utf16_end?} slide{slide_index,slide_id?,shape_id?,rect?} page{page_index,rect?,text_quote?} time{start_us,end_us?,track_id?,frame_index?} geometry{x,y,w,h in [0,1],label?} model{world_pos[3],normal[3]?,camera[6]?,mesh_path?} dom{css_selector,xpath?,text_quote?} code{start_line,end_line,path?,snippet_hash?} record{table,primary_key,column?} whole{}";

// The tool's schema names the kinds and their fields in a line: every
// tool that takes a selector carries it, and the record checks each one
// whole (`DeliverableSelector::check`).
impl JsonSchema for DeliverableSelector {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("DeliverableSelector")
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "object",
            "description": "An anchor: `kind` and its fields, checked whole. Each kind's fields: `selector_fields` in `deliverables_get`'s answer.",
            "required": ["kind"],
            "properties": { "kind": { "enum": SELECTOR_KINDS } },
        })
    }
}

/// Whether `range` is a sheet range in A1 notation: a cell (`C14`), a
/// rectangle (`C14:F18`), whole columns (`B:D`) or whole rows (`3:5`),
/// each corner optionally fixed with `$`.
pub fn is_a1_range(range: &str) -> bool {
    /// A column of at most three letters (`XFD` is the last), a row of
    /// at most seven digits (1..=1048576).
    fn column(part: &str) -> Option<&str> {
        let part = part.strip_prefix('$').unwrap_or(part);
        let letters = part.chars().take_while(|c| c.is_ascii_alphabetic()).count();
        if letters == 0 || letters > 3 {
            return None;
        }
        let value = part[..letters].chars().fold(0u32, |n, c| n * 26 + (c.to_ascii_uppercase() as u32 - 'A' as u32 + 1));
        (value <= 16_384).then_some(&part[letters..])
    }
    fn row(part: &str) -> bool {
        let part = part.strip_prefix('$').unwrap_or(part);
        !part.is_empty() && part.len() <= 7 && part.bytes().all(|b| b.is_ascii_digit()) && part.parse::<u32>().is_ok_and(|n| (1..=1_048_576).contains(&n))
    }
    fn cell(part: &str) -> bool {
        column(part).is_some_and(row)
    }
    fn whole_column(part: &str) -> bool {
        column(part).is_some_and(str::is_empty)
    }
    let range = range.trim();
    match range.split_once(':') {
        None => cell(range),
        Some((from, to)) => (cell(from) && cell(to)) || (whole_column(from) && whole_column(to)) || (row(from) && row(to)),
    }
}

fn finite(values: &[f64], what: &str) -> Result<(), String> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(format!("{what} holds only finite numbers"))
    }
}

impl DeliverableSelector {
    pub fn kind(&self) -> &'static str {
        match self {
            DeliverableSelector::Cells { .. } => "cells",
            DeliverableSelector::Text { .. } => "text",
            DeliverableSelector::Slide { .. } => "slide",
            DeliverableSelector::Page { .. } => "page",
            DeliverableSelector::Time { .. } => "time",
            DeliverableSelector::Geometry { .. } => "geometry",
            DeliverableSelector::Model { .. } => "model",
            DeliverableSelector::Dom { .. } => "dom",
            DeliverableSelector::Code { .. } => "code",
            DeliverableSelector::Record { .. } => "record",
            DeliverableSelector::Whole => "whole",
        }
    }

    /// What it lacks or holds wrongly, in words; none when it is right.
    pub fn check(&self) -> Result<(), String> {
        match self {
            DeliverableSelector::Cells { sheet_id, sheet_name, range, value_quote } => {
                bounded_opt(sheet_id, "a sheet's id", SELECTOR_NAME_MOST)?;
                bounded(sheet_name, "a sheet's name", SELECTOR_NAME_MOST, false)?;
                if !is_a1_range(range) {
                    return Err(format!("`{range}` is not a range in A1 notation (`C14`, `C14:F18`, `B:D`, `3:5`)"));
                }
                bounded_opt(value_quote, "a quoted value", SELECTOR_QUOTE_MOST)
            }
            DeliverableSelector::Text { block_id, exact, prefix, suffix, utf16_start, utf16_end } => {
                bounded_opt(block_id, "a block's id", SELECTOR_NAME_MOST)?;
                bounded(exact, "the exact text", SELECTOR_QUOTE_MOST, false)?;
                if let Some(prefix) = prefix {
                    bounded(prefix, "the text before", SELECTOR_CONTEXT_MOST, true)?;
                }
                if let Some(suffix) = suffix {
                    bounded(suffix, "the text after", SELECTOR_CONTEXT_MOST, true)?;
                }
                match (utf16_start, utf16_end) {
                    (Some(start), Some(end)) if end < start => Err("a text range ends at or after it starts (`utf16_end` >= `utf16_start`)".into()),
                    (Some(start), Some(end)) if (end - start) as usize != exact.encode_utf16().count() => {
                        Err("a text range spans the exact text: `utf16_end - utf16_start` is its length in UTF-16 units".into())
                    }
                    (Some(_), None) | (None, Some(_)) => Err("a text range gives both `utf16_start` and `utf16_end`, or neither".into()),
                    _ => Ok(()),
                }
            }
            DeliverableSelector::Slide { slide_id, shape_id, rect, .. } => {
                bounded_opt(slide_id, "a slide's id", SELECTOR_NAME_MOST)?;
                bounded_opt(shape_id, "a shape's id", SELECTOR_NAME_MOST)?;
                rect.as_ref().map_or(Ok(()), NormalizedRect::check)
            }
            DeliverableSelector::Page { rect, text_quote, .. } => {
                rect.as_ref().map_or(Ok(()), NormalizedRect::check)?;
                bounded_opt(text_quote, "a quoted text", SELECTOR_QUOTE_MOST)
            }
            DeliverableSelector::Time { start_us, end_us, track_id, frame_index } => {
                if [Some(*start_us), *end_us, *frame_index].into_iter().flatten().any(|n| n > JS_MAX_SAFE_INT) {
                    return Err(format!("times and frames are at most {JS_MAX_SAFE_INT}"));
                }
                if end_us.is_some_and(|end| end < *start_us) {
                    return Err("a time range ends at or after it starts (`end_us` >= `start_us`)".into());
                }
                bounded_opt(track_id, "a track's id", SELECTOR_NAME_MOST)
            }
            DeliverableSelector::Geometry { x, y, w, h, label } => {
                region(*x, *y, *w, *h)?;
                bounded_opt(label, "a region's label", SELECTOR_NAME_MOST)
            }
            DeliverableSelector::Model { mesh_path, world_pos, normal, camera } => {
                bounded_opt(mesh_path, "a mesh's path", DELIVERABLE_PATH_MOST)?;
                finite(world_pos, "`world_pos`")?;
                if let Some(normal) = normal {
                    finite(normal, "`normal`")?;
                    if normal.iter().all(|v| *v == 0.0) {
                        return Err("`normal` is not the zero vector".into());
                    }
                }
                if let Some(camera) = camera {
                    finite(camera, "`camera`")?;
                }
                Ok(())
            }
            DeliverableSelector::Dom { css_selector, xpath, text_quote } => {
                bounded(css_selector, "a CSS selector", SELECTOR_DOM_MOST, false)?;
                bounded_opt(xpath, "an XPath", SELECTOR_DOM_MOST)?;
                bounded_opt(text_quote, "a quoted text", SELECTOR_QUOTE_MOST)
            }
            DeliverableSelector::Code { path, start_line, end_line, snippet_hash } => {
                bounded_opt(path, "a code file's path", DELIVERABLE_PATH_MOST)?;
                if *start_line == 0 {
                    return Err("code lines count from 1".into());
                }
                if end_line < start_line {
                    return Err("code lines end at or after they start (`end_line` >= `start_line`)".into());
                }
                bounded_opt(snippet_hash, "a snippet's hash", SELECTOR_NAME_MOST)
            }
            DeliverableSelector::Record { table, primary_key, column } => {
                bounded(table, "a table's name", SELECTOR_NAME_MOST, false)?;
                bounded(primary_key, "a record's primary key", SELECTOR_KEY_MOST, false)?;
                bounded_opt(column, "a column's name", SELECTOR_NAME_MOST)
            }
            DeliverableSelector::Whole => Ok(()),
        }
    }
}

// ------------------------------------------------------------------- note

/// Whether a note still wants something done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoteStatus {
    #[default]
    Open,
    Resolved,
}

impl NoteStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            NoteStatus::Open => "open",
            NoteStatus::Resolved => "resolved",
        }
    }
}

/// Whether a note is still in its author's pending tray, or was sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoteBatchState {
    // Its author's alone until sent.
    #[default]
    Draft,
    Sent,
}

impl NoteBatchState {
    pub fn as_str(self) -> &'static str {
        match self {
            NoteBatchState::Draft => "draft",
            NoteBatchState::Sent => "sent",
        }
    }
}

/// How a note's anchor stands on a later revision.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AnchorRemapState {
    // Where it was made: on its own revision, or found unchanged.
    #[default]
    Exact,
    // Carried onto a later revision, where it moved.
    Mapped,
    // Found in more than one place on a later revision.
    Ambiguous,
    // No longer found.
    Orphaned,
}

impl AnchorRemapState {
    pub fn as_str(self) -> &'static str {
        match self {
            AnchorRemapState::Exact => "exact",
            AnchorRemapState::Mapped => "mapped",
            AnchorRemapState::Ambiguous => "ambiguous",
            AnchorRemapState::Orphaned => "orphaned",
        }
    }
}

/// A reply under a note.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeliverableNoteReply {
    pub author: Actor,
    pub body: String,
    pub at: Millis,
    /// Said aloud and written down by dictation (never a signature in its
    /// body): marked so in `deliverables_notes` reads, "Dictated" in the
    /// Notes rail, and "(dictated)" in the wake a person's reply sends.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub voice: bool,
    /// Files attached to the reply, by their ids, in the order given.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<AttachmentId>,
    /// What shows each of `files` (never where the hub keeps it), in their
    /// order: filled by the hub alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stored: Vec<crate::ask::StoredFile>,
    /// Things in Pill attached to the reply, as the deliverable's thread
    /// (else the work of its project) may see them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<crate::attach::Resolved>,
}

impl DeliverableNoteReply {
    /// Whether anything is attached: files or references.
    pub fn attached(&self) -> bool {
        !self.files.is_empty() || !self.refs.is_empty()
    }
}

/// One note, anchored on an exact revision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeliverableNote {
    pub id: DeliverableNoteId,
    pub deliverable: DeliverableId,
    /// The revision it was anchored on.
    pub revision: DeliverableRevisionId,
    pub selector: DeliverableSelector,
    pub body: String,
    pub author: Actor,
    /// Its body was said aloud and written down by dictation: its wake says
    /// "(dictated)" and the Notes rail marks it, so no signature is ever
    /// written into the body itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub voice: bool,
    #[serde(default)]
    pub status: NoteStatus,
    #[serde(default)]
    pub batch_state: NoteBatchState,
    #[serde(default)]
    pub remap_state: AnchorRemapState,
    /// The later revision its anchor was carried onto.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remapped_revision: Option<DeliverableRevisionId>,
    /// Where its anchor is on that revision, when it moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remapped_selector: Option<DeliverableSelector>,
    /// The thread told of it when it was sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<DeliverableNoteReply>,
    /// Files attached to the note, by their ids, in the order given.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<AttachmentId>,
    /// What shows each of `files` (never where the hub keeps it), in their
    /// order: filled by the hub alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stored: Vec<crate::ask::StoredFile>,
    /// Things in Pill attached to the note, as the thread told of it (else
    /// the work of the deliverable's project) may see them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refs: Vec<crate::attach::Resolved>,
    pub created_at: Millis,
    pub updated_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_by: Option<Actor>,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl DeliverableNote {
    /// Whether anything is attached: files or references.
    pub fn attached(&self) -> bool {
        !self.files.is_empty() || !self.refs.is_empty()
    }
}

/// A note's body, trimmed: of any length, never empty and with no NUL.
pub fn note_body(body: &str) -> Result<String, String> {
    bounded(body, "a note's body", usize::MAX, false)?;
    Ok(body.trim().to_owned())
}

/// A note's or a reply's words, trimmed and of any length: blank only
/// when something is attached to it (`attached`), then kept as `""`.
pub fn note_words(body: &str, attached: bool) -> Result<String, String> {
    bounded(body, "a note's body", usize::MAX, attached)?;
    Ok(body.trim().to_owned())
}

/// A revision's summary, trimmed.
pub fn revision_summary(summary: &str) -> Result<String, String> {
    bounded(summary, "a revision's summary", REVISION_SUMMARY_MOST, false)?;
    Ok(summary.trim().to_owned())
}

/// A pinned deliverable's title and summary, trimmed; blank ones dropped.
pub fn trimmed_ref(block: &DeliverableRefBlock) -> DeliverableRefBlock {
    let keep = |text: &Option<String>| text.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
    DeliverableRefBlock { title: keep(&block.title), summary: keep(&block.summary), ..block.clone() }
}

// -------------------------------------------------------------------- pin

/// A deliverable a notice or an ask shows, pinned to an exact revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeliverableRefBlock {
    pub deliverable: DeliverableId,
    /// The revision shown. Left out when pinned: the head as it is then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<DeliverableRevisionId>,
    /// To compare against: the revision shown is what changed since this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compare_from: Option<DeliverableRevisionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

impl DeliverableRefBlock {
    pub fn check(&self) -> Result<(), String> {
        bounded_opt(&self.title, "a pinned deliverable's title", DELIVERABLE_REF_TITLE_MOST)?;
        bounded_opt(&self.summary, "a pinned deliverable's summary", DELIVERABLE_REF_SUMMARY_MOST)?;
        if self.compare_from.is_some() && self.compare_from == self.revision {
            return Err("a comparison is between two revisions: `compare_from` is not `revision`".into());
        }
        Ok(())
    }
}

/// Whether what was pinned is behind the head: a committed revision was
/// pinned and the deliverable's head is now another one. One pinned with
/// no revision (no head yet) follows the head, and is never stale.
pub fn is_stale(pinned: Option<&DeliverableRevisionId>, head: Option<&DeliverableRevisionId>) -> bool {
    pinned.is_some() && pinned != head
}

/// Whether a pinned proposal is behind the head: the head moved past what
/// it was proposed against (accepting it would be refused). One proposed
/// before any head is never stale.
pub fn proposal_is_stale(parents: &[DeliverableRevisionId], head: Option<&DeliverableRevisionId>) -> bool {
    head.is_some_and(|head| !parents.contains(head))
}

/// Whether a notice opens as a full page (Notice Focus) rather than an
/// expandable row: it shows a deliverable, or runs past three lines.
pub fn notice_opens_focus(text: &str, deliverables: usize) -> bool {
    deliverables > 0 || text.lines().count() > NOTICE_FOCUS_LINES
}

/// What a pin is on.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PinSubject {
    Notice { notice: NoticeId },
    Ask { ask: AskId },
}

impl PinSubject {
    /// The key its pin is kept under: the notice's or ask's own id.
    pub fn key(&self) -> String {
        match self {
            PinSubject::Notice { notice } => notice.to_string(),
            PinSubject::Ask { ask } => ask.to_string(),
        }
    }
}

/// What a reviewer's answer to an ask carried besides its value: the
/// revision they edited the deliverable to (`Approve with my edits`) and
/// the notes they attached (`Request changes with N notes`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeliverableReviewAnswer {
    /// The part of the ask it goes with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_revision: Option<DeliverableRevisionId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached_note_ids: Vec<DeliverableNoteId>,
    pub by: Actor,
    pub at: Millis,
}

/// The deliverables one notice or ask shows, kept beside it under its id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeliverablePin {
    pub subject: PinSubject,
    /// The project of the notice or ask, and of every deliverable pinned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub deliverables: Vec<DeliverableRefBlock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<DeliverableReviewAnswer>,
    pub pinned_by: Actor,
    pub created_at: Millis,
    pub updated_at: Millis,
    pub rev: Revision,
    pub created_rev: Revision,
}

// --------------------------------------------------------------- commands

/// `deliverable.register`: register a deliverable, or fetch the one
/// already registered for the same source in the same project, or one by
/// its id, linking either to `outcome` when it is named.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliverableRegister {
    /// One registered already, to fetch or link to `outcome` (other fields ignored).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deliverable: Option<DeliverableId>,
    /// Left out by a project's thread: its own project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// Left out by a thread: itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// Link to this outcome (or move an existing one with `deliverable`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<OutcomeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `type/subtype`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<DeliverableSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_version: Option<String>,
    // A working asset's role, parent and render (NI-W7): taken from the
    // app, the demo and the hub's own render registration, but left out of
    // the tool's schema to hold it to its budget; an agent registers a
    // working asset with `deliverable_commit` (`role`, `parent_deliverable`)
    // or a render's `media_render_update`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub role: Option<DeliverableRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub parent_deliverable: Option<DeliverableId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub render_job_id: Option<String>,
}

/// `deliverable.promote`: a working asset made a final deliverable
/// (listed, on the rail and the More menu), optionally renamed. Promoting
/// a final deliverable changes nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliverablePromote {
    pub deliverable: DeliverableId,
    /// A new name; left out, it keeps its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// `deliverable.commit_revision`: a new revision, committed (the head moves
/// to it) or proposed (the head stays).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliverableCommitRevision {
    pub deliverable: DeliverableId,
    /// `committed` (left out) or `proposed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<RevisionState>,
    /// Left out: the head.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parents: Option<Vec<DeliverableRevisionId>>,
    pub content_ref: RevisionContentRef,
    /// Lowercase hex.
    pub sha256: String,
    pub byte_size: u64,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "change_set_schema")]
    pub change_set_summary: Option<ChangeSetSummary>,
    /// The head read: needed once there is one (or `parents`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_head: Option<DeliverableRevisionId>,
    // The source's fingerprint of these bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_version: Option<String>,
    // A person's save kept for their next send (`note_send_batch` with
    // `edits_from`): the deliverable's thread is not woken for it alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hold_wake: bool,
}

// `deliverable.commit_revision`'s change set, said flat and small: each
// field is the row's own (`ChangeSetSummary`), checked whole by the record.
fn change_set_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "object",
        "description": "`headline`, counts, and up to 64 `selectors`.",
        "required": ["headline"],
        "properties": {
            "headline": { "type": "string" },
            "changed_count": { "type": "integer", "minimum": 0 },
            "conflict_count": { "type": "integer", "minimum": 0 },
            "selectors": { "type": "array", "items": { "type": "object" } },
        },
    })
}

/// What becomes of a proposed revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProposalDecision {
    // Committed: the head moves to it. Refused when the head moved past
    // what it was proposed against: commit a merge and supersede it.
    Accept,
    Reject,
    // Replaced by a later committed revision (`superseded_by`).
    Supersede,
}

/// `deliverable.resolve_proposal`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliverableResolveProposal {
    pub revision: DeliverableRevisionId,
    pub decision: ProposalDecision,
    /// For `supersede`: the committed revision that replaces it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<DeliverableRevisionId>,
}

/// `deliverable.note_add`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliverableNoteAdd {
    pub deliverable: DeliverableId,
    /// Left out: the head.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<DeliverableRevisionId>,
    pub selector: DeliverableSelector,
    pub body: String,
    /// Sent at once rather than kept as a draft in the pending tray.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub send: bool,
    /// With `send`: the thread told of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// The body was dictated (the app's mic): a person's flag, so no tool
    /// offers it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub voice: bool,
    // At most 24; with any, `body` may be blank.
    /// Ids from `attachment.upload`.
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<AttachmentId>,
    /// What the hub kept of each of `files`, in their order: filled by the
    /// hub, never by its caller (whatever a caller sends is dropped).
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub stored: Vec<crate::ask::StoredFile>,
    // At most 12; with any, `body` may be blank.
    /// Pill things it points at.
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<crate::attach::RefSent>")]
    pub refs: Vec<crate::attach::Reference>,
}

/// A note's anchor, carried onto a later revision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoteRemap {
    pub state: AnchorRemapState,
    /// The revision it was carried onto (not for `exact`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<DeliverableRevisionId>,
    /// Where it is there, for `mapped`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<DeliverableSelector>,
}

/// `deliverable.note_update`: its body (its author's), its status, its
/// anchor carried onto a later revision, or a reply.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliverableNoteUpdate {
    pub note: DeliverableNoteId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<NoteStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remap: Option<NoteRemap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// The `body` or `reply` given was dictated (the app's mic). A new
    /// `body` sets the note's mark either way: words rewritten by hand go
    /// unmarked. A person's flag, so no tool offers it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub voice: bool,
    // With `reply`: the reply's (which may then be blank). Else: a
    // draft's, the whole list replacing what it had (`[]` takes all off).
    /// Ids from `attachment.upload`: the reply's, else the draft's whole list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<AttachmentId>>,
    /// What the hub kept of each of `files`, in their order: filled by the
    /// hub, never by its caller (whatever a caller sends is dropped).
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub stored: Vec<crate::ask::StoredFile>,
    // As `files`: the reply's, else the draft's whole list.
    /// Pill things it points at, as `files`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Vec<crate::attach::RefSent>>")]
    pub refs: Option<Vec<crate::attach::Reference>>,
}

/// `deliverable.note_send_batch`: the caller's draft notes on a
/// deliverable, sent together to a thread in one structured turn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliverableNoteSendBatch {
    pub deliverable: DeliverableId,
    /// Left out: every draft of the caller's on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<Vec<DeliverableNoteId>>,
    /// The thread told; left out, the deliverable's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// Send held edits since this revision with the notes in one wake (allows an empty note batch).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edits_from: Option<DeliverableRevisionId>,
    /// The sender's own words with the batch, told in the same one wake
    /// (of any length; blank reads as none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Replies on sent notes, in the same wake. The app's own (an agent
    /// answers with `deliverable_note_update`), so no tool offers it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub replies: Vec<NoteBatchReply>,
}

/// A reply to a sent note, sent with the batch (the app's own).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoteBatchReply {
    pub note: DeliverableNoteId,
    pub body: String,
    /// The reply was dictated (the app's mic). A person's flag, so no tool
    /// offers it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(skip)]
    pub voice: bool,
    /// Reopen it if resolved.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reopen: bool,
    /// Kept files the reply carries, by id, as a reply's own
    /// (`deliverable.note_update` `files`): words may then be blank.
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<AttachmentId>,
    /// What the hub kept of each of `files`, in their order: filled by the
    /// hub as the send comes in, never by the caller.
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub stored: Vec<crate::ask::StoredFile>,
    /// Pill records the reply names, as a reply's own `refs`.
    #[serde(default, deserialize_with = "crate::command::null_as_default", skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<crate::attach::RefSent>")]
    pub refs: Vec<crate::attach::Reference>,
}

/// `deliverable.note_discard`: one of the caller's own drafts, taken out of
/// its pending tray for good.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliverableNoteDiscard {
    pub note: DeliverableNoteId,
}

/// `deliverable.archive`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliverableArchive {
    pub deliverable: DeliverableId,
    /// False to bring it back.
    #[serde(default = "yes")]
    pub archived: bool,
}

fn yes() -> bool {
    true
}

/// `deliverable.pin`: the deliverables a notice or an ask shows, each at an
/// exact revision; the whole list, replacing what was pinned.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliverablePinRefs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<NoticeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<AskId>,
    /// At most 12; empty takes every pin off.
    pub deliverables: Vec<DeliverableRefBlock>,
}

/// `deliverable.answer_review`: what an answer to an ask showing
/// deliverables carried besides its value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeliverableAnswerReview {
    pub ask: AskId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// The revision the reviewer edited a pinned deliverable to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_revision: Option<DeliverableRevisionId>,
    /// Notes on the pinned deliverables; the caller's own drafts among them
    /// are sent to the ask's thread.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attached_note_ids: Vec<DeliverableNoteId>,
    /// Send the caller's held edits on each pinned deliverable with the answer (one wake per deliverable).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub return_edits: bool,
    /// Replies on pinned notes (the app's own, so no tool offers it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub replies: Vec<NoteBatchReply>,
}

// ------------------------------------------------------------------ reads

/// `deliverables.list`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeliverablesListArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<OutcomeId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_archived: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<DeliverableRole>,
    /// Working assets too (left out by default).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_working_assets: bool,
    /// A Deliverable's working assets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_deliverable: Option<DeliverableId>,
    /// 50 when left out, at most 500.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Only a machine's files: those on this node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// Only a machine's file at this path (with `node`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Words in the name, any order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<DeliveredKind>,
    /// Pages too, as `pages`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_pages: bool,
    /// The last answer's `next_cursor`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

/// The longest `query` of [`DeliverablesListArgs`], in characters, once
/// trimmed: a longer one is refused.
pub const DELIVERABLES_QUERY_MAX: usize = crate::client::THREADS_PAGE_QUERY_MAX;

// What a deliverable is to a person looking for it, by its name's ending
// first (an agent's `.diff` is often sent as text), then its type. The
// Deliverables screen says the same of each row it draws
// (`client/app/src/deliverables/library.ts` `kindOf`): both are held to
// `client/app/test/fixtures/delivered-kinds.json`. Never a doc comment: it
// would go out in every list of tools that offers `deliverables_list`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeliveredKind {
    Document,
    Page,
    Data,
    Media,
    Code,
    File,
}

impl DeliveredKind {
    /// The kind of a file of this name and media type.
    pub fn of(name: &str, media_type: &str) -> DeliveredKind {
        let ending = name.rsplit_once('.').map(|(_, ending)| ending.to_ascii_lowercase()).unwrap_or_default();
        match ending.as_str() {
            "md" | "txt" | "pdf" | "docx" | "doc" | "pptx" | "ppt" | "rtf" => return DeliveredKind::Document,
            "html" | "htm" => return DeliveredKind::Page,
            "csv" | "tsv" | "xlsx" | "xls" | "json" | "parquet" => return DeliveredKind::Data,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "heic" | "mp4" | "mov" | "webm" | "mp3" | "wav" | "m4a" => return DeliveredKind::Media,
            "diff" | "patch" | "js" | "ts" | "tsx" | "py" | "rs" | "go" | "swift" | "kt" | "sh" | "sql" | "yaml" | "yml" => return DeliveredKind::Code,
            // Drawings and models no browser draws, however they are typed.
            "step" | "stp" | "iges" | "igs" | "dxf" | "dwg" => return DeliveredKind::File,
            _ => {}
        }
        let holds = |parts: &[&str]| parts.iter().any(|part| media_type.contains(part));
        if media_type.starts_with("text/html") {
            DeliveredKind::Page
        } else if cad_image(media_type) {
            DeliveredKind::File
        } else if ["image/", "video/", "audio/"].iter().any(|kind| media_type.starts_with(kind)) {
            DeliveredKind::Media
        } else if holds(&["csv", "json", "spreadsheet"]) {
            DeliveredKind::Data
        } else if media_type.starts_with("text/") || holds(&["pdf", "word", "presentation"]) {
            DeliveredKind::Document
        } else {
            DeliveredKind::File
        }
    }

    /// The kind of a page (`page_create`) of this `kind`: a web page, else a
    /// document.
    pub fn of_page(kind: &str) -> DeliveredKind {
        match kind.trim().to_ascii_lowercase().as_str() {
            "html" | "htm" | "text/html" => DeliveredKind::Page,
            _ => DeliveredKind::Document,
        }
    }
}

/// Whether a type is a DXF's or a DWG's said as a picture's
/// (`image/vnd.dxf`), which the app shows as a file (`isCadImage`).
fn cad_image(media_type: &str) -> bool {
    let essence = media_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    let Some(sub) = essence.strip_prefix("image/") else { return false };
    let sub = sub.strip_prefix("vnd.").or_else(|| sub.strip_prefix("x-")).unwrap_or(sub);
    matches!(sub, "dxf" | "dwg")
}

/// The cursor that reads a list on after a row: `<when it changed>:<id>`.
pub fn deliverables_cursor(at: Millis, id: &str) -> String {
    format!("{at}:{id}")
}

/// A cursor read back: its `(at, id)`, or none when it is not one.
pub fn parse_deliverables_cursor(cursor: &str) -> Option<(Millis, String)> {
    let (at, id) = cursor.trim().split_once(':')?;
    let ok = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    ok.then(|| at.parse().ok().map(|at| (at, id.to_owned()))).flatten()
}

impl DeliverablesListArgs {
    /// Whether the list leaves working assets out: nothing asked of roles.
    pub fn finals_only(&self) -> bool {
        !self.include_working_assets && self.role.is_none() && self.parent_deliverable.is_none()
    }
}

/// `deliverables.get`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeliverableGetArgs {
    pub deliverable: DeliverableId,
}

/// `deliverables.revisions`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeliverableRevisionsArgs {
    pub deliverable: DeliverableId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<RevisionState>,
    /// The newest this many, oldest first; 50 when left out, at most 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Whole rows: inline patches and change-set selectors (`limit` <= 10).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_inline_patch: bool,
}

/// `deliverables.notes`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeliverableNotesArgs {
    pub deliverable: DeliverableId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<DeliverableRevisionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<NoteStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch_state: Option<NoteBatchState>,
    /// 50 when left out, at most 100; each note's replies with 10 or fewer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// The page after this note (a previous page's `next_after`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<DeliverableNoteId>,
    /// One note, whole thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<DeliverableNoteId>,
    /// Whole threads (50 a page).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_replies: bool,
}

/// `deliverables.pins`: what a notice or an ask shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DeliverablePinsArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<NoticeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<AskId>,
    /// Many at once (with `asks`, at most 50): answered as `pins`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<NoticeId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<AskId>,
}

/// A pinned deliverable as it is read: what was pinned, where the head is
/// now, and whether it moved past it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PinnedDeliverable {
    #[serde(flatten)]
    pub pinned: DeliverableRefBlock,
    pub name: String,
    pub media_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_revision: Option<DeliverableRevisionId>,
    /// Who made the head revision: a reviewer's own edit tells apart from
    /// another's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_by: Option<Actor>,
    /// The pinned revision's state (a proposal is stale only once the head
    /// moved past what it was proposed against).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_state: Option<RevisionState>,
    pub is_stale: bool,
}

// ----------------------------------------------------------------- output

/// Draft notes sent together: what the thread is told in one turn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoteBatch {
    pub deliverable: DeliverableId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// The head when they were sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_revision: Option<DeliverableRevisionId>,
    pub notes: Vec<DeliverableNoteId>,
    /// How many of each selector kind.
    pub by_kind: BTreeMap<String, u32>,
    /// `3 notes`.
    pub summary: String,
    /// The revision the person's edits sent with the notes start from;
    /// none when only notes were sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edits_from: Option<DeliverableRevisionId>,
    /// Their newest held revision the edits reach (never another's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edits_to: Option<DeliverableRevisionId>,
    /// The sent notes replied to with the send, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replied_notes: Vec<DeliverableNoteId>,
}

/// A person's held edits still to be returned (`deliverables.get`'s
/// `held_edits`): their own held, committed revisions, newest at or under
/// the head, back to the first revision that is not one (someone else's,
/// a save that woke its thread already, or the last returned).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HeldEdits {
    /// Where the edits start: the revision before the oldest of them.
    pub from: DeliverableRevisionId,
    pub from_seq: u64,
    /// The newest of them.
    pub to: DeliverableRevisionId,
    pub to_seq: u64,
    /// Each of them, oldest first.
    pub revisions: Vec<DeliverableRevisionId>,
}

/// What a deliverable command gives back. Its kind is `op`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum DeliverableOut {
    /// Registered (`created`), or the one there already.
    Registered {
        deliverable: DeliverableId,
        created: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        head_revision: Option<DeliverableRevisionId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: Option<OutcomeId>,
        /// Said when this new one leaves its project (or the work outside
        /// projects) near the most it keeps ([`DELIVERABLES_WARN_AT`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        warning: Option<String>,
    },
    /// A revision made or resolved, with the head after it.
    Revision {
        deliverable: DeliverableId,
        revision: DeliverableRevisionId,
        seq: u64,
        state: RevisionState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        head_revision: Option<DeliverableRevisionId>,
    },
    Note {
        note: DeliverableNoteId,
        deliverable: DeliverableId,
        status: NoteStatus,
        batch_state: NoteBatchState,
        remap_state: AnchorRemapState,
    },
    Batch(NoteBatch),
    Archived {
        deliverable: DeliverableId,
        archived: bool,
        /// Said when unarchiving this one leaves its project (or the work
        /// outside projects) near the most it keeps
        /// ([`DELIVERABLES_WARN_AT`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        warning: Option<String>,
    },
    /// A working asset made a final deliverable (or one already).
    Promoted {
        deliverable: DeliverableId,
        role: DeliverableRole,
        name: String,
        /// False when it was final already and its name unchanged.
        changed: bool,
    },
    Discarded {
        note: DeliverableNoteId,
        deliverable: DeliverableId,
    },
    Pinned {
        subject: PinSubject,
        deliverables: usize,
    },
    Reviewed {
        ask: AskId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        edited_revision: Option<DeliverableRevisionId>,
        attached_note_ids: Vec<DeliverableNoteId>,
        /// The caller's drafts among them, sent to the ask's thread.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        sent: Vec<DeliverableNoteId>,
    },
}

/// `N note(s)`.
pub fn notes_summary(count: usize) -> String {
    if count == 1 {
        "1 note".to_owned()
    } else {
        format!("{count} notes")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `voice` is a person's flag (the app's mic): never offered in an
    /// agent's tool schema, yet taken from the wire.
    #[test]
    fn a_notes_voice_is_taken_but_never_in_a_tools_schema() {
        for schema in [serde_json::to_value(schemars::schema_for!(DeliverableNoteAdd)).unwrap(), serde_json::to_value(schemars::schema_for!(DeliverableNoteUpdate)).unwrap()] {
            let props = schema.pointer("/properties").or_else(|| schema.pointer("/schema/properties")).expect("its properties");
            assert!(props.get("voice").is_none(), "{schema}");
            assert!(props.get("body").is_some(), "{schema}");
        }
        let add: DeliverableNoteAdd = serde_json::from_value(serde_json::json!({ "deliverable": "del_00000000000000000000000000", "selector": { "kind": "whole" }, "body": "x", "voice": true })).unwrap();
        assert!(add.voice);
        let update: DeliverableNoteUpdate = serde_json::from_value(serde_json::json!({ "note": "dnt_00000000000000000000000000", "reply": "x", "voice": true })).unwrap();
        assert!(update.voice);
        let typed: DeliverableNoteUpdate = serde_json::from_value(serde_json::json!({ "note": "dnt_00000000000000000000000000", "reply": "x" })).unwrap();
        assert!(!typed.voice && serde_json::to_value(&typed).unwrap().get("voice").is_none());
    }

    fn every_selector() -> Vec<DeliverableSelector> {
        let rect = Some(NormalizedRect { x: 0.1, y: 0.2, w: 0.5, h: 0.5 });
        vec![
            DeliverableSelector::Cells { sheet_id: Some("1".into()), sheet_name: "Q3".into(), range: "C14:F18".into(), value_quote: Some("42".into()) },
            DeliverableSelector::Text { block_id: None, exact: "net revenue".into(), prefix: Some("the ".into()), suffix: Some(" rose".into()), utf16_start: Some(10), utf16_end: Some(21) },
            DeliverableSelector::Slide { slide_id: Some("256".into()), slide_index: 3, shape_id: None, rect },
            DeliverableSelector::Page { page_index: 0, rect, text_quote: None },
            DeliverableSelector::Time { start_us: 1_000, end_us: Some(2_000), track_id: None, frame_index: Some(24) },
            DeliverableSelector::Geometry { x: 0.0, y: 0.0, w: 1.0, h: 1.0, label: None },
            DeliverableSelector::Model { mesh_path: Some("body/door".into()), world_pos: [0.0, 1.0, -2.5], normal: Some([0.0, 1.0, 0.0]), camera: Some([1.0, 2.0, 3.0, 0.0, 0.0, 0.0]) },
            DeliverableSelector::Dom { css_selector: "main > h1".into(), xpath: None, text_quote: Some("Welcome".into()) },
            DeliverableSelector::Code { path: Some("src/lib.rs".into()), start_line: 4, end_line: 4, snippet_hash: None },
            DeliverableSelector::Record { table: "orders".into(), primary_key: "42".into(), column: Some("total".into()) },
            DeliverableSelector::Whole,
        ]
    }

    #[test]
    fn every_selector_kind_checks_and_round_trips() {
        let all = every_selector();
        assert_eq!(all.iter().map(DeliverableSelector::kind).collect::<Vec<_>>(), SELECTOR_KINDS);
        for selector in all {
            selector.check().unwrap_or_else(|err| panic!("{}: {err}", selector.kind()));
            let json = serde_json::to_value(&selector).unwrap();
            assert_eq!(json["kind"], selector.kind());
            assert_eq!(serde_json::from_value::<DeliverableSelector>(json).unwrap(), selector);
        }
    }

    #[test]
    fn a_selector_out_of_bounds_is_refused() {
        let bad = [
            DeliverableSelector::Geometry { x: 0.5, y: 0.0, w: 0.6, h: 0.1, label: None },
            DeliverableSelector::Geometry { x: -0.1, y: 0.0, w: 0.1, h: 0.1, label: None },
            DeliverableSelector::Geometry { x: f64::NAN, y: 0.0, w: 0.1, h: 0.1, label: None },
            DeliverableSelector::Time { start_us: 5, end_us: Some(4), track_id: None, frame_index: None },
            DeliverableSelector::Code { path: None, start_line: 9, end_line: 3, snippet_hash: None },
            DeliverableSelector::Code { path: None, start_line: 0, end_line: 3, snippet_hash: None },
            DeliverableSelector::Cells { sheet_id: None, sheet_name: "S".into(), range: "C14:".into(), value_quote: None },
            DeliverableSelector::Cells { sheet_id: None, sheet_name: " ".into(), range: "A1".into(), value_quote: None },
            DeliverableSelector::Text { block_id: None, exact: "x".into(), prefix: None, suffix: None, utf16_start: Some(9), utf16_end: Some(2) },
            DeliverableSelector::Text { block_id: None, exact: "x".into(), prefix: None, suffix: None, utf16_start: Some(9), utf16_end: None },
            DeliverableSelector::Text { block_id: None, exact: "".into(), prefix: None, suffix: None, utf16_start: None, utf16_end: None },
            DeliverableSelector::Slide { slide_id: None, slide_index: 0, shape_id: None, rect: Some(NormalizedRect { x: 0.9, y: 0.9, w: 0.2, h: 0.0 }) },
            DeliverableSelector::Model { mesh_path: None, world_pos: [f64::INFINITY, 0.0, 0.0], normal: None, camera: None },
            DeliverableSelector::Model { mesh_path: None, world_pos: [0.0, 0.0, 0.0], normal: Some([0.0, 0.0, 0.0]), camera: None },
            DeliverableSelector::Dom { css_selector: "".into(), xpath: None, text_quote: None },
            DeliverableSelector::Record { table: "t".into(), primary_key: "".into(), column: None },
        ];
        for selector in bad {
            assert!(selector.check().is_err(), "{selector:?}");
        }
    }

    #[test]
    fn a1_ranges_are_read_as_a_sheet_says_them() {
        for good in ["A1", "c14", "C14:F18", "$A$1:$B$2", "B:D", "3:5", "XFD1048576", "AA10"] {
            assert!(is_a1_range(good), "{good}");
        }
        for bad in ["", "A", "1", "A0", "XFE1", "A1048577", "A1:B", "C14:", ":C14", "A1:B2:C3", "AAAA1", "A-1"] {
            assert!(!is_a1_range(bad), "{bad}");
        }
    }

    #[test]
    fn a_source_is_known_by_its_place_not_how_it_was_reached() {
        let node = NodeId::parse("nod_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let place = PlaceId::parse("plc_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let a = DeliverableSource::Node { node: node.clone(), place: Some(place), path: "/w/q3.xlsx".into() };
        let b = DeliverableSource::Node { node, place: None, path: " /w/q3.xlsx ".into() };
        assert_eq!(a.key(), b.key());
        let p1 = DeliverableSource::Provider { provider: "Drive".into(), external_id: "abc".into(), url: None };
        let p2 = DeliverableSource::Provider { provider: "drive".into(), external_id: "abc".into(), url: Some("https://x".into()) };
        assert_eq!(p1.key(), p2.key());
        assert!(DeliverableSource::Provider { provider: "".into(), external_id: "abc".into(), url: None }.check().is_err());
        assert!(DeliverableSource::Node { node: NodeId::parse("nod_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap(), place: None, path: " ".into() }.check().is_err());
    }

    #[test]
    fn media_types_names_and_patches_are_checked() {
        assert_eq!(deliverable_media_type(" Application/VND.openxmlformats-officedocument.spreadsheetml.sheet ").unwrap(), "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");
        assert_eq!(deliverable_media_type("text/csv; charset=utf-8").unwrap(), "text/csv; charset=utf-8");
        for bad in ["", "text", "text/", "/csv", "a/b/c", "te xt/csv"] {
            assert!(deliverable_media_type(bad).is_err(), "{bad}");
        }
        assert!(deliverable_name(&"x".repeat(DELIVERABLE_NAME_MOST)).is_ok());
        assert!(deliverable_name(&"x".repeat(DELIVERABLE_NAME_MOST + 1)).is_err());
        assert!(RevisionContentRef::InlinePatch { patch_json: "{\"a\":1}".into() }.check().is_ok());
        assert!(RevisionContentRef::InlinePatch { patch_json: "{nope".into() }.check().is_err());
        assert!(RevisionContentRef::InlinePatch { patch_json: format!("\"{}\"", "a".repeat(INLINE_PATCH_MOST)) }.check().is_err());
        assert!(is_sha256(&"a".repeat(64)) && !is_sha256(&"A".repeat(64)) && !is_sha256("abc"));
        let long = (0..800).map(|n| format!("Paragraph {n}: what to change here.")).collect::<Vec<_>>().join("\n\n");
        assert!(long.chars().count() > 25_000);
        assert_eq!(note_body(&format!("  {long}\n")).unwrap(), long, "a note of any length, whole");
        assert!(note_body("  ").is_err());
        assert!(note_body("a\0b").is_err());
    }

    /// A note or reply kept before attachments reads with none, and one
    /// with none is kept exactly as before; one with them keeps them.
    /// Blank words stand only beside an attachment.
    #[test]
    fn notes_and_replies_keep_their_attachments_and_read_as_before_without() {
        let old = serde_json::json!({
            "id": "dnt_00000000000000000000000001", "deliverable": "del_00000000000000000000000000", "revision": "rev_00000000000000000000000003",
            "selector": { "kind": "whole" }, "body": "Round", "author": { "kind": "member", "member": "mem_00000000000000000000000000" },
            "replies": [{ "author": { "kind": "member", "member": "mem_00000000000000000000000000" }, "body": "Seen", "at": 2 }],
            "created_at": 1, "updated_at": 1, "rev": 1, "created_rev": 1,
        });
        let note: DeliverableNote = serde_json::from_value(old.clone()).unwrap();
        assert!(!note.attached() && !note.replies[0].attached());
        let again = serde_json::to_value(&note).unwrap();
        for field in ["files", "stored", "refs"] {
            assert!(again.get(field).is_none() && again["replies"][0].get(field).is_none(), "{again}");
        }
        let mut with = old;
        with["files"] = serde_json::json!(["att_00000000000000000000000001"]);
        with["stored"] = serde_json::json!([{ "id": "att_00000000000000000000000001", "name": "shot.png", "mime": "image/png", "size": 10 }]);
        with["replies"][0]["refs"] = serde_json::json!([{ "kind": "project", "id": "prj_01JD0000000000000000000000", "title": "Pill", "read_with": ["record_rows"] }]);
        let note: DeliverableNote = serde_json::from_value(with).unwrap();
        assert!(note.attached() && note.replies[0].attached());
        assert_eq!(note.stored[0].name, "shot.png");
        assert_eq!(note_words("  ", true), Ok(String::new()));
        assert!(note_words("  ", false).is_err());
        assert_eq!(note_words(" Round ", true), Ok("Round".into()));
        let long = "n".repeat(25_001);
        assert_eq!(note_words(&long, true).as_deref(), Ok(long.as_str()), "of any length, as a note's body");
    }

    #[test]
    fn stale_is_a_pinned_revision_the_head_moved_past() {
        let r1 = DeliverableRevisionId::parse("rev_01ARZ3NDEKTSV4RRFFQ69G5FA1").unwrap();
        let r2 = DeliverableRevisionId::parse("rev_01ARZ3NDEKTSV4RRFFQ69G5FA2").unwrap();
        assert!(!is_stale(Some(&r1), Some(&r1)));
        assert!(is_stale(Some(&r1), Some(&r2)));
        assert!(!is_stale(None, Some(&r2)));
        assert!(!is_stale(None, None));
        assert!(notice_opens_focus("one line", 1));
        assert!(!notice_opens_focus("one\ntwo\nthree", 0));
        assert!(notice_opens_focus("one\ntwo\nthree\nfour", 0));
    }

    #[test]
    fn a_text_range_spans_its_quote_and_numbers_stay_safe_for_a_client() {
        let text = |exact: &str, start: u32, end: u32| DeliverableSelector::Text { block_id: None, exact: exact.into(), prefix: None, suffix: None, utf16_start: Some(start), utf16_end: Some(end) };
        assert!(text("net revenue", 10, 21).check().is_ok());
        assert!(text("net revenue", 10, 20).check().is_err(), "one unit short");
        // An emoji is two UTF-16 units.
        assert!(text("ok \u{1F600}", 0, 5).check().is_ok());
        assert!(text("ok \u{1F600}", 0, 4).check().is_err());
        let time = |start_us: u64, end_us: Option<u64>, frame_index: Option<u64>| DeliverableSelector::Time { start_us, end_us, track_id: None, frame_index };
        assert!(time(JS_MAX_SAFE_INT, None, None).check().is_ok());
        for bad in [time(JS_MAX_SAFE_INT + 1, None, None), time(0, Some(JS_MAX_SAFE_INT + 1), None), time(0, None, Some(u64::MAX))] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_providers_url_is_the_web_alone() {
        let provider = |url: &str| DeliverableSource::Provider { provider: "Drive".into(), external_id: "abc".into(), url: Some(url.into()) };
        assert!(provider("https://docs.example/d/abc").check().is_ok());
        assert!(provider("HTTP://docs.example/d/abc").check().is_ok());
        for bad in ["javascript:alert(1)", "data:text/html,x", "file:///etc/passwd", "https://a b", "https://a.example/\u{0}x", "//docs.example"] {
            assert!(provider(bad).check().is_err(), "{bad}");
        }
    }

    #[test]
    fn a_pinned_proposal_is_stale_once_the_head_moved_past_its_parents() {
        let r1 = DeliverableRevisionId::parse("rev_01ARZ3NDEKTSV4RRFFQ69G5FA1").unwrap();
        let r2 = DeliverableRevisionId::parse("rev_01ARZ3NDEKTSV4RRFFQ69G5FA2").unwrap();
        assert!(!proposal_is_stale(std::slice::from_ref(&r1), Some(&r1)));
        assert!(proposal_is_stale(std::slice::from_ref(&r1), Some(&r2)));
        assert!(!proposal_is_stale(&[], None));
    }

    #[test]
    fn a_write_with_a_misspelled_field_is_refused() {
        let args = serde_json::json!({ "deliverable": "del_01ARZ3NDEKTSV4RRFFQ69G5FA1", "archived": true, "archive": true });
        assert!(serde_json::from_value::<DeliverableArchive>(args).is_err());
    }

    #[test]
    fn a_change_set_is_bounded() {
        let ok = ChangeSetSummary { headline: "14 cells".into(), changed_count: 14, conflict_count: 2, selectors: vec![DeliverableSelector::Whole] };
        assert!(ok.check().is_ok());
        assert!(ChangeSetSummary { conflict_count: 15, ..ok.clone() }.check().is_err());
        assert!(ChangeSetSummary { selectors: vec![DeliverableSelector::Whole; CHANGE_SET_SELECTORS_MOST + 1], ..ok.clone() }.check().is_err());
        assert!(ChangeSetSummary { headline: " ".into(), ..ok }.check().is_err());
    }

    #[test]
    fn a_project_keeps_a_hundred_thousand_and_warns_at_eighty() {
        assert_eq!((DELIVERABLES_MOST, DELIVERABLES_WARN_AT), (100_000, 80_000));
    }

    #[test]
    fn outputs_and_pins_read_back() {
        // An archiving as an older record kept it, with no warning, reads
        // back and is written the same; one with a warning keeps it.
        let archived = |warning: Option<&str>| DeliverableOut::Archived {
            deliverable: DeliverableId::parse("del_01ARZ3NDEKTSV4RRFFQ69G5FA1").unwrap(),
            archived: warning.is_none(),
            warning: warning.map(str::to_owned),
        };
        let older = serde_json::json!({ "op": "archived", "deliverable": "del_01ARZ3NDEKTSV4RRFFQ69G5FA1", "archived": true });
        assert_eq!(serde_json::from_value::<DeliverableOut>(older.clone()).unwrap(), archived(None));
        assert_eq!(serde_json::to_value(archived(None)).unwrap(), older);
        let near = archived(Some("project is at 80000/100000 active deliverables"));
        let json = serde_json::to_value(&near).unwrap();
        assert_eq!(json, serde_json::json!({ "op": "archived", "deliverable": "del_01ARZ3NDEKTSV4RRFFQ69G5FA1", "archived": false, "warning": "project is at 80000/100000 active deliverables" }));
        assert_eq!(serde_json::from_value::<DeliverableOut>(json).unwrap(), near);
        // A registration as an older record kept it, with no warning, reads
        // back and is written the same.
        let older = serde_json::json!({ "op": "registered", "deliverable": "del_01ARZ3NDEKTSV4RRFFQ69G5FA1", "created": true });
        let read: DeliverableOut = serde_json::from_value(older.clone()).unwrap();
        assert!(matches!(&read, DeliverableOut::Registered { warning: None, .. }), "{read:?}");
        assert_eq!(serde_json::to_value(&read).unwrap(), older);
        let block: DeliverableRefBlock = serde_json::from_value(serde_json::json!({ "deliverable": "del_01ARZ3NDEKTSV4RRFFQ69G5FA1" })).unwrap();
        assert!(block.revision.is_none() && block.check().is_ok());
        let archive: DeliverableArchive = serde_json::from_value(serde_json::json!({ "deliverable": "del_01ARZ3NDEKTSV4RRFFQ69G5FA1" })).unwrap();
        assert!(archive.archived, "archiving is what it does when not told");
    }

    /// The one table the app's own `kindOf` is held to too
    /// (`client/app/test/deliverables-library.test.mjs`), so a kind chosen
    /// there and read here lists the same files.
    #[test]
    fn a_files_kind_is_what_the_app_says_it_is() {
        #[derive(Deserialize)]
        struct Row {
            name: String,
            media_type: String,
            kind: DeliveredKind,
        }
        let table: Vec<Row> = serde_json::from_str(include_str!("../../../client/app/test/fixtures/delivered-kinds.json")).unwrap();
        assert!(table.len() > 15);
        for row in table {
            assert_eq!(DeliveredKind::of(&row.name, &row.media_type), row.kind, "{} ({})", row.name, row.media_type);
        }
        assert_eq!((DeliveredKind::of_page(" HTML "), DeliveredKind::of_page("markdown"), DeliveredKind::of_page("")), (DeliveredKind::Page, DeliveredKind::Document, DeliveredKind::Document));
    }

    #[test]
    fn a_cursor_reads_back_and_anything_else_is_none() {
        assert_eq!(parse_deliverables_cursor(&deliverables_cursor(1_797_000_000_000, "pag_01")), Some((1_797_000_000_000, "pag_01".to_owned())));
        for bad in ["", "17", "17:", ":pag_01", "x:pag_01", "17:pag 01", "17:a:b", "17:' OR 1"] {
            assert_eq!(parse_deliverables_cursor(bad), None, "{bad}");
        }
    }
}
