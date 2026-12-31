//! Session doc schema over `loro` — Rust port of `packages/session-doc/src/schema.ts`.
//!
//! Container layout (MUST stay shape-compatible with the TS edge/tail materializer):
//! - `meta`:     LoroMap  { chatId: string, schemaVersion: number }         (host-only writer)
//! - `messages`: LoroList of LoroMap {
//!   id, role, parts: LoroList<part map>, createdAt, deviceId, status?,
//!   continuationOf?, durationMs? }
//! - `commands`: LoroList of LoroMap {
//!   id, kind, payload(json), issuedBy, issuedAt, basedOn?, expiresAt?, status, resolution? }
//! - `queue`:    LoroMovableList of LoroMap {
//!   id, text, attachments?, issuedBy, issuedAt, editedAt? }        (any device writes)
//!
//! Part maps: { id, kind: "text"|"reasoning"|"tool"|"input"|"error"|"image", text?: LoroText,
//! reasoning?: LoroText, call?: json, isError?, questions?: json, resolved?, message? }.
//! Text bodies are **LoroText** so streaming appends RLE-merge (1.03x oplog overhead vs
//! 125x for whole-value rewrites).

use loro::{ExportMode, LoroDoc, LoroError, LoroList, LoroMap, LoroText, LoroValue, ToJson};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::commands::{SessionCommandEntry, SessionCommandStatus};
use crate::constants::{SESSION_SCHEMA_VERSION, TAIL_MESSAGE_COUNT};
use crate::parts::{
    ERROR_MESSAGE_MAX_BYTES, MessagePart, MessageStatus, SubagentStatus, cap_utf8_bytes,
};

/// The plugins' sends a chat keeps a record of (`SessionDoc::sent_by`).
pub const SENT_BY_KEPT: usize = 200;

#[derive(Debug, thiserror::Error)]
pub enum DocError {
    #[error("loro: {0}")]
    Loro(#[from] LoroError),
    #[error("schema: {0}")]
    Schema(String),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageRole {
    User,
    Assistant,
    System,
}

/// One entry in the doc's `messages` list (`SessionMessageEntry` in TS).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMessageEntry {
    pub id: String,
    pub role: MessageRole,
    pub parts: Vec<MessagePart>,
    /// Epoch millis.
    pub created_at: i64,
    pub device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<MessageStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuation_of: Option<String>,
    /// Wall-clock length of this assistant turn, stamped when the segment
    /// finishes. Absent on user rows, live streams, and docs written before
    /// the field existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    /// An agent's message, as the host that wrote it knows from the command
    /// or the queue row that brought it ([`crate::SessionCommandEntry::by_agent`],
    /// [`crate::QueuedMessage::by_agent`]). Absent (false) for anyone else's,
    /// and where an older engine wrote the entry.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_agent: bool,
}

/// The doc-resident flat part map (`DocMessagePart` in TS). Distinct from the app-layer
/// [`MessagePart`]: input parts key on their request id, error parts store `message`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DocPartJson {
    id: String,
    kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mime_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    /// Thinking body for `kind: "reasoning"` (additive). Deliberately NOT the
    /// `text` field: old readers' unknown-kind fallback renders `text` as
    /// prose, so reasoning riding `text` would leak raw thinking into old
    /// transcripts; on this field they degrade to an invisible empty part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reasoning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    call: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    is_error: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    questions: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resolved: Option<bool>,
    /// What an input part's questions were answered (additive): presence is
    /// the record — `[]` when they closed unanswered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    answers: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    /// Fork seam (`kind: "fork"`, additive): the chat the history above was
    /// copied from, and its title at the time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_chat_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_title: Option<String>,
    /// Provider switch seam (`kind: "switch"`, additive): display names of
    /// the provider before and after.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    to_provider: Option<String>,
    /// Harness slugs of the same two providers, for their logos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from_harness: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    to_harness: Option<String>,
    /// Tool output summary (additive — absent on old rows and old writers;
    /// pre-strip writers stored up to 4KB of capped output here).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    output: Option<String>,
    /// Capped inline tool diff (additive; pre-strip writers only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    diff: Option<serde_json::Value>,
    /// Sidecar key of the full output (additive, docs/chat2-sync.md A1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    output_ref: Option<String>,
    /// Full-output byte length (additive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    output_bytes: Option<u64>,
    /// Sidecar key of the full diff JSON (additive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    diff_ref: Option<String>,
    /// Per-file diff stats (additive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    diff_stats: Option<serde_json::Value>,
    /// Subagent doc/blob ref carried by a spawn chip (additive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    subagent_ref: Option<String>,
    /// Subagent lifecycle ("running"/"done"/"failed", additive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    subagent_status: Option<String>,
    /// One-line live tail of the subagent's output (additive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    subagent_tail: Option<String>,
    /// Uploads copies of images embedded in a tool result (additive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preview_paths: Option<Vec<String>>,
    /// A command's exit status (additive; command tools only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    exit_code: Option<i32>,
    /// `output` is the END of a longer command output (additive; written
    /// only when true): the UI says earlier output was trimmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    output_truncated: Option<bool>,
    /// Lines in the whole command output (additive; only with
    /// `outputTruncated`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    output_lines: Option<u64>,
    /// The agent's own reviewer's verdict on the call (additive; Auto).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    review: Option<serde_json::Value>,
}

/// App parts → doc part json (mirror of `toDocParts`).
fn to_doc_part(part: &MessagePart) -> Result<DocPartJson, DocError> {
    Ok(match part {
        MessagePart::Image {
            id,
            path,
            name,
            mime_type,
        } => DocPartJson {
            id: id.clone(),
            kind: "image".into(),
            path: Some(path.clone()),
            name: Some(name.clone()),
            mime_type: Some(mime_type.clone()),
            ..Default::default()
        },
        // The script path and title ride `path` and `name`.
        MessagePart::Visual { id, path, title } => DocPartJson {
            id: id.clone(),
            kind: "visual".into(),
            path: Some(path.clone()),
            name: Some(title.clone()),
            ..Default::default()
        },
        MessagePart::Text { id, text } => DocPartJson {
            id: id.clone(),
            kind: "text".into(),
            text: Some(text.clone()),
            ..Default::default()
        },
        MessagePart::Reasoning { id, text } => DocPartJson {
            id: id.clone(),
            kind: "reasoning".into(),
            reasoning: Some(text.clone()),
            ..Default::default()
        },
        MessagePart::Tool {
            id,
            call,
            is_error,
            resolved,
            output,
            diff,
            output_ref,
            output_bytes,
            diff_ref,
            diff_stats,
            subagent_ref,
            subagent_status,
            subagent_tail,
            preview_paths,
            exit_code,
            output_truncated,
            output_lines,
            review,
        } => DocPartJson {
            id: id.clone(),
            kind: "tool".into(),
            call: Some(serde_json::to_value(call)?),
            // TS shape parity: `isError` is written only once the tool result arrived;
            // its presence IS the resolution marker.
            is_error: if *resolved { Some(*is_error) } else { None },
            output: output.clone(),
            diff: diff.as_ref().map(serde_json::to_value).transpose()?,
            output_ref: output_ref.clone(),
            output_bytes: *output_bytes,
            diff_ref: diff_ref.clone(),
            diff_stats: diff_stats.as_ref().map(serde_json::to_value).transpose()?,
            subagent_ref: subagent_ref.clone(),
            subagent_status: subagent_status.map(|s| {
                match s {
                    SubagentStatus::Running => "running",
                    SubagentStatus::Done => "done",
                    SubagentStatus::Failed => "failed",
                }
                .to_owned()
            }),
            subagent_tail: subagent_tail.clone(),
            preview_paths: (!preview_paths.is_empty()).then(|| preview_paths.clone()),
            exit_code: *exit_code,
            output_truncated: output_truncated.then_some(true),
            output_lines: *output_lines,
            review: review.as_ref().map(serde_json::to_value).transpose()?,
            ..Default::default()
        },
        MessagePart::Input {
            id: _,
            request_id,
            questions,
            resolved,
            answers,
        } => DocPartJson {
            id: request_id.clone(),
            kind: "input".into(),
            questions: Some(serde_json::to_value(questions)?),
            resolved: Some(*resolved),
            answers: answers.as_ref().map(serde_json::to_value).transpose()?,
            ..Default::default()
        },
        MessagePart::Error { id, message } => DocPartJson {
            id: id.clone(),
            kind: "error".into(),
            message: Some(message.clone()),
            ..Default::default()
        },
        MessagePart::Fork {
            id,
            source_chat_id,
            source_title,
        } => DocPartJson {
            id: id.clone(),
            kind: "fork".into(),
            source_chat_id: Some(source_chat_id.clone()),
            source_title: Some(source_title.clone()),
            ..Default::default()
        },
        MessagePart::Switch {
            id,
            from,
            to,
            from_harness,
            to_harness,
        } => DocPartJson {
            id: id.clone(),
            kind: "switch".into(),
            from_provider: Some(from.clone()),
            to_provider: Some(to.clone()),
            from_harness: from_harness.clone(),
            to_harness: to_harness.clone(),
            ..Default::default()
        },
    })
}

/// Doc part json → app part (mirror of `fromDocParts`; malformed degrades to empty text).
fn from_doc_part(p: DocPartJson) -> MessagePart {
    match p.kind.as_str() {
        "image" => image_part(p.id, p.path, p.name, p.mime_type),
        "visual" => match p.path.filter(|path| !path.is_empty()) {
            Some(path) => MessagePart::Visual {
                id: p.id,
                path,
                title: p.name.unwrap_or_default(),
            },
            None => MessagePart::Error {
                id: p.id,
                message: "Visual unavailable".into(),
            },
        },
        "tool" => match p.call.and_then(|c| serde_json::from_value(c).ok()) {
            Some(call) => MessagePart::Tool {
                id: p.id,
                call,
                is_error: p.is_error.unwrap_or(false),
                resolved: p.is_error.is_some(),
                output: p.output,
                diff: p.diff.and_then(|d| serde_json::from_value(d).ok()),
                output_ref: p.output_ref,
                output_bytes: p.output_bytes,
                diff_ref: p.diff_ref,
                diff_stats: p.diff_stats.and_then(|s| serde_json::from_value(s).ok()),
                subagent_ref: p.subagent_ref,
                subagent_status: p.subagent_status.as_deref().and_then(|s| match s {
                    "running" => Some(SubagentStatus::Running),
                    "done" => Some(SubagentStatus::Done),
                    "failed" => Some(SubagentStatus::Failed),
                    _ => None,
                }),
                subagent_tail: p.subagent_tail,
                preview_paths: p.preview_paths.unwrap_or_default(),
                exit_code: p.exit_code,
                output_truncated: p.output_truncated.unwrap_or(false),
                output_lines: p.output_lines,
                review: p
                    .review
                    .and_then(|value| serde_json::from_value(value).ok()),
            },
            None => MessagePart::Text {
                id: p.id,
                text: String::new(),
            },
        },
        "input" => MessagePart::Input {
            id: p.id.clone(),
            request_id: p.id,
            questions: p
                .questions
                .and_then(|q| serde_json::from_value(q).ok())
                .unwrap_or_default(),
            resolved: p.resolved.unwrap_or(false),
            answers: p.answers.and_then(|a| serde_json::from_value(a).ok()),
        },
        "error" => MessagePart::Error {
            id: p.id,
            message: p.message.unwrap_or_default(),
        },
        "reasoning" => MessagePart::Reasoning {
            id: p.id,
            text: p.reasoning.unwrap_or_default(),
        },
        "fork" => MessagePart::Fork {
            id: p.id,
            source_chat_id: p.source_chat_id.unwrap_or_default(),
            source_title: p.source_title.unwrap_or_default(),
        },
        "switch" => MessagePart::Switch {
            id: p.id,
            from: p.from_provider.unwrap_or_default(),
            to: p.to_provider.unwrap_or_default(),
            from_harness: p.from_harness,
            to_harness: p.to_harness,
        },
        _ => MessagePart::Text {
            id: p.id,
            text: p.text.unwrap_or_default(),
        },
    }
}

fn image_part(
    id: String,
    path: Option<String>,
    name: Option<String>,
    mime_type: Option<String>,
) -> MessagePart {
    match (path, name, mime_type) {
        (Some(path), Some(name), Some(mime_type))
            if !path.is_empty()
                && !name.is_empty()
                && matches!(
                    mime_type.as_str(),
                    "image/png" | "image/jpeg" | "image/webp" | "image/gif"
                ) =>
        {
            MessagePart::Image {
                id,
                path,
                name,
                mime_type,
            }
        }
        _ => MessagePart::Error {
            id,
            message: "Generated image unavailable".into(),
        },
    }
}

/// One provider's own session in a chat that changed provider (see
/// [`SessionDoc::provider_sessions`]).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSessionMark {
    pub session_id: String,
    /// Where the provider created the session; resume is cwd-gated.
    #[serde(default)]
    pub cwd: String,
    /// The last transcript entry this session has seen. Everything after it
    /// ran elsewhere and is owed to the session when the chat comes back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<String>,
}

/// The chat doc meta key a [`FreshFork`] is kept under.
pub const FRESH_FORK_META_KEY: &str = "freshFork";

/// A chat restarted from an edited message (the engine's `start_fresh`),
/// kept in the chat doc's meta (`freshFork`, one atomic JSON string beside
/// `forkHistorySession` and `providerSessions`; see
/// [`SessionDoc::fresh_fork`]). It outlives an engine restart between the
/// restart and its fresh session's start, and a thin rebuild. A doc without
/// it (older ones) has none.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FreshFork {
    /// The last transcript entry before the restart (`None`: it was empty).
    /// It and everything above it never go to a provider again.
    pub through: Option<String>,
    /// The fresh session has not started yet: the edit's own run (and a
    /// retry of it) sends only the caller's prompt.
    pub pending: bool,
    /// While pending: the cut in force before it, put back if it is given
    /// up with nothing sent after it. `None` where that is not known: made
    /// without the doc, or by an engine that did not record it (which reads
    /// a marker with one as before, and drops it as it settles).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prior: Option<PriorCut>,
}

/// The cut before a [`FreshFork`]'s own ([`FreshFork::prior`]). A type of
/// its own, so a known cut of nothing (`{"through":null}`) never reads as
/// one not known (no `prior` at all), as a nested `Option` would.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PriorCut {
    /// Its last entry, as [`FreshFork::through`] (`None`: nothing was cut).
    pub through: Option<String>,
}

impl FreshFork {
    /// Whether it still changes anything: a fresh session yet to start, or
    /// a cut to keep.
    pub fn holds(&self) -> bool {
        self.pending || self.through.is_some()
    }
}

/// A list's items as last read, by their containers
/// ([`SessionDoc::read_entries_cached`]): `None` for one that didn't parse.
pub struct ListCache<T> {
    /// Each item, and roughly what it holds in bytes.
    items: std::collections::HashMap<loro::ContainerID, (Option<T>, usize)>,
    /// All items' bytes, roughly (the engine's memory budget counts them).
    bytes: usize,
    /// The doc's version (state frontiers) the items were read at.
    read_at: Option<loro::Frontiers>,
    /// Items read from the doc (not the cache), all told.
    pub reads: usize,
}

impl<T> Default for ListCache<T> {
    fn default() -> Self {
        Self { items: Default::default(), bytes: 0, read_at: None, reads: 0 }
    }
}

impl<T> ListCache<T> {
    fn clear(&mut self) {
        self.items.clear();
        self.bytes = 0;
        self.read_at = None;
    }
}

/// Roughly what a value holds once parsed, in bytes.
fn json_bytes(value: &serde_json::Value) -> usize {
    use serde_json::Value;
    match value {
        Value::String(s) => 24 + s.len(),
        Value::Array(items) => 24 + items.iter().map(json_bytes).sum::<usize>(),
        Value::Object(fields) => 48 + fields.iter().map(|(k, v)| 24 + k.len() + json_bytes(v)).sum::<usize>(),
        _ => 16,
    }
}

/// Transcript entries as last read ([`SessionDoc::read_entries_cached`]).
pub type EntryCache = ListCache<std::sync::Arc<SessionMessageEntry>>;

/// What a transcript entry parses as, read from its map's own fields and
/// not its parts' bodies: enough for [`SessionDoc::has_entry`] and the tail
/// scans to tell which entry they want, so only that one is read whole.
/// Each field is `None` where only the whole entry can tell.
#[derive(Clone, Debug, Default)]
struct EntrySummary {
    /// Its id: the map's string `id`. (`None`: no string id, so its parse
    /// gives a salvaged entry's stand-in, a hash of the whole entry.)
    id: Option<String>,
    /// Whether it parses as the user's: its `role` is `"user"`.
    user: Option<bool>,
    /// Which kinds of part it may hold, from each part's `kind`: worked out
    /// the first time a scan asks.
    kinds: Option<PartKinds>,
}

/// The files a chat's own messages name ([`SessionDoc::read_media_paths`]),
/// as they were written: whatever wrote the doc chose them, so a reader
/// checks each before it touches a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChatMediaPaths {
    /// Its images' ([`MessagePart::Image`]).
    pub images: Vec<String>,
    /// Its visuals' scripts ([`MessagePart::Visual`]).
    pub visuals: Vec<String>,
}

impl ChatMediaPaths {
    pub fn is_empty(&self) -> bool {
        self.images.is_empty() && self.visuals.is_empty()
    }
}

/// The part kinds an entry may hold that a lookup looks for: `false` means
/// no part parses as one; `true` where a part's `kind` says so, or only
/// its whole parse can tell. `seam` is `true` for a fork's part that lost
/// its `kind` too ([`PartKinds::of_no_kind`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PartKinds {
    /// A switch or fork seam (`MessagePart::Switch`, `MessagePart::Fork`).
    seam: bool,
    /// An image (`MessagePart::Image`).
    image: bool,
    /// A visual (`MessagePart::Visual`).
    visual: bool,
}

impl PartKinds {
    /// Anything: only the whole parse can tell.
    const ANY: Self = Self {
        seam: true,
        image: true,
        visual: true,
    };

    fn of_kind(kind: &str) -> Self {
        Self {
            seam: seam_kind(kind),
            image: kind == "image",
            visual: kind == "visual",
        }
    }

    /// A part whose `kind` is missing or no text, which parses as none of
    /// these: a damaged fork's still, when it has the chat one was made from
    /// (`source`, its `sourceChatId`, whatever that holds).
    fn of_no_kind(source: bool) -> Self {
        Self {
            seam: source,
            ..Self::default()
        }
    }

    fn of_parts(parts: &[MessagePart]) -> Self {
        Self {
            seam: parts.iter().any(part_is_seam),
            image: parts
                .iter()
                .any(|part| matches!(part, MessagePart::Image { .. })),
            visual: parts
                .iter()
                .any(|part| matches!(part, MessagePart::Visual { .. })),
        }
    }

    fn or(self, other: Self) -> Self {
        Self {
            seam: self.seam || other.seam,
            image: self.image || other.image,
            visual: self.visual || other.visual,
        }
    }
}

/// Each transcript entry's [`EntrySummary`], by its map's container, kept
/// between scans: a scan reads again only the entries the doc's change
/// events name, and those it hasn't seen. `None` for an item no entry
/// parses from (a container that is no map). Small: an id and a few flags
/// an entry, never the entries themselves.
#[derive(Default)]
struct EntryIndex {
    items: std::collections::HashMap<loro::ContainerID, Option<EntrySummary>>,
    /// The doc's version the index was right at.
    read_at: Option<loro::Frontiers>,
}

/// Whether a part `kind` can parse as a seam (`MessagePart::Switch` or
/// `MessagePart::Fork`).
fn seam_kind(kind: &str) -> bool {
    matches!(kind, "switch" | "fork")
}

fn part_is_seam(part: &MessagePart) -> bool {
    matches!(part, MessagePart::Switch { .. } | MessagePart::Fork { .. })
}

/// How many parts of an entry's stored `value` say they are a seam; `None`
/// when that cannot be told of every part (no list of them, or one whose
/// `kind` is no text).
fn stored_seams(value: &serde_json::Value) -> Option<usize> {
    value.get("parts")?.as_array()?.iter().try_fold(0, |seams, part| {
        let kind = part.get("kind")?.as_str()?;
        Some(seams + usize::from(seam_kind(kind)))
    })
}

/// An entry map's [`EntrySummary`] from its own fields (no part read).
fn summarize_entry(map: &LoroMap) -> EntrySummary {
    let LoroValue::Map(fields) = map.get_value() else {
        return EntrySummary::default();
    };
    EntrySummary {
        // A string id is the parsed id, strict or salvaged; anything else
        // (none, another value, a container) only the parse can tell.
        id: match fields.get("id") {
            Some(LoroValue::String(id)) => Some(id.to_string()),
            _ => None,
        },
        // A role the parse can't read is salvaged as the assistant's.
        user: match fields.get("role") {
            Some(LoroValue::String(role)) => Some(role.as_str() == "user"),
            // (A one-key map parses as an enum variant: `{"user": null}`
            // is the user's. Only the parse can tell.)
            Some(LoroValue::Container(_) | LoroValue::Map(_)) => None,
            _ => Some(false),
        },
        kinds: None,
    }
}

/// The kinds a part stored as a plain value may parse as.
fn plain_part_kinds(part: &LoroValue) -> PartKinds {
    match part {
        LoroValue::Map(fields) => match fields.get("kind") {
            Some(LoroValue::String(kind)) => PartKinds::of_kind(kind),
            // (A container in a plain value: the whole parse decides.)
            Some(LoroValue::Container(_)) => PartKinds::ANY,
            _ => PartKinds::of_no_kind(fields.get("sourceChatId").is_some()),
        },
        LoroValue::Container(_) => PartKinds::ANY,
        _ => PartKinds::default(),
    }
}

/// One transcript item a scan visits ([`SessionDoc::scan_entries_back`]):
/// its summary, and its whole entry when asked for.
struct EntrySlot<'a> {
    doc: &'a SessionDoc,
    item: &'a LoroValue,
    summary: &'a mut EntrySummary,
}

impl EntrySlot<'_> {
    /// The whole entry as it is stored, before any parse.
    fn value(&self) -> Option<serde_json::Value> {
        use loro::Container;
        match self.item {
            LoroValue::Container(id) => match self.doc.doc.get_container(id.clone()) {
                Some(Container::Map(map)) => Some(map.get_deep_value().to_json_value()),
                _ => None,
            },
            plain => Some(plain.to_json_value()),
        }
    }

    /// The whole entry, parsed as `read_entries` parses it.
    fn entry(&self) -> Option<SessionMessageEntry> {
        self.doc.parse_entry(self.value()?)
    }

    fn id(&self) -> Option<String> {
        match &self.summary.id {
            Some(id) => Some(id.clone()),
            None => self.entry().map(|entry| entry.id),
        }
    }

    fn user(&self) -> bool {
        match self.summary.user {
            Some(user) => user,
            None => self
                .entry()
                .is_some_and(|entry| entry.role == MessageRole::User),
        }
    }

    /// The kinds of part it may hold.
    fn kinds(&mut self) -> PartKinds {
        if let Some(kinds) = self.summary.kinds {
            return kinds;
        }
        let kinds = match self.item {
            LoroValue::Container(id) => self.doc.part_kinds(id),
            _ => self
                .entry()
                .map(|entry| PartKinds::of_parts(&entry.parts))
                .unwrap_or_default(),
        };
        self.summary.kinds = Some(kinds);
        kinds
    }
}

/// The items of a root list (`messages`, `commands`) changed since a cache
/// was filled, from the doc's change events.
#[derive(Default, Debug)]
pub struct EntryChanges {
    pub ids: std::collections::HashSet<loro::ContainerID>,
    /// Anything may have changed: read every entry again.
    pub all: bool,
    /// The doc's version the latest observed change brought it to: every
    /// change up to it is in `ids`. Exact for changes made through
    /// [`SessionDoc::commit`] and its imports, which hold the doc's change
    /// lock until their events are delivered, so no other change is in
    /// flight when the callback reads the version. (Loro itself delivers a
    /// local commit's events after releasing its own lock.)
    pub at: Option<loro::Frontiers>,
}

impl EntryChanges {
    pub fn all() -> Self {
        Self { ids: Default::default(), all: true, at: None }
    }

    /// Note the entries `event` touched. A change inside an entry has the
    /// entry's map second on its path; one to the list itself (an entry
    /// added, moved or removed) needs nothing: the list is walked on read,
    /// and an entry the cache hasn't seen is read then.
    pub fn observe(&mut self, event: &loro::event::DiffEvent<'_>) {
        self.observe_list(event, "messages");
    }

    /// [`Self::observe`] for the root list `root`.
    pub fn observe_list(&mut self, event: &loro::event::DiffEvent<'_>, root: &str) {
        if self.all {
            return;
        }
        for change in &event.events {
            let path = change.path;
            if !matches!(path.first(), Some((_, loro::Index::Key(key))) if key.as_str() == root)
            {
                continue;
            }
            if let Some((entry, _)) = path.get(1) {
                self.ids.insert(entry.clone());
            }
        }
    }
}

/// One change at a time, through to its events: held by every
/// [`SessionDoc`] commit and import while Loro applies the change and
/// delivers its events (a local commit delivers them after releasing Loro's
/// own lock, so Loro alone doesn't keep two changes apart). Reentrant: a
/// subscriber may write.
///
/// Every write through [`SessionDoc`] (here and in `queue.rs`) also holds
/// it, exclusively, from its first op through its commit, and every read of
/// its lists (entries, commands, the queue) holds it shared for the whole
/// read: Loro shows each op the moment it's made, so a read between a
/// write's ops would see an entry, command or row half-built (pushed, its
/// fields or parts not yet).
///
/// Readers share it, so a long chat's whole read doesn't hold up another
/// read (the drain's commands behind a publish); a writer waits for the
/// reads in progress, and while one waits no new read starts. Reentrant
/// both ways for the thread that holds it: a subscriber may write, and a
/// write may read. A read never asks to write while it holds it (nothing
/// written under a read lock; a debug build panics on one), so no two
/// readers wait on each other.
///
/// Taken after `queue_rows` and before the read caches' own locks, never
/// the other way; never held across an `.await` (its guard isn't `Send`).
#[derive(Default)]
struct ChangeLock {
    state: std::sync::Mutex<LockState>,
    free: std::sync::Condvar,
}

#[derive(Default)]
struct LockState {
    /// The thread writing, and how many of its holds are open.
    writer: Option<(std::thread::ThreadId, usize)>,
    /// Each thread reading, and how many of its holds are open.
    readers: Vec<(std::thread::ThreadId, usize)>,
    /// Writers waiting: while any is, no new read starts.
    writers_waiting: usize,
}

/// A hold of the change lock, released when it drops.
///
/// Not `Send`: the lock knows its holders by thread, so a guard dropped on
/// another thread would leave its hold behind (and every later writer
/// waiting on it for good), and a `Send` future can't hold one across an
/// `.await`.
#[must_use = "the change lock is released the moment its guard drops: bind it (`let _change = ...`) for the whole write or read"]
pub(crate) struct ChangeGuard<'a> {
    doc: &'a SessionDoc,
    write: bool,
    _not_send: std::marker::PhantomData<*const ()>,
}

thread_local! {
    /// The docs this thread is importing into (by address): Loro holds a
    /// doc's transaction lock until its import's events are delivered, so a
    /// read of THAT doc from one of them mustn't ask Loro for its pending
    /// transaction (it would wait on that lock, held by this very thread).
    /// None can be pending then: Loro stops the transaction for the import.
    /// Any other doc is asked as ever.
    static IMPORTING: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Marks this thread as importing into a doc while it lives.
struct Importing(usize);

impl Importing {
    fn start(doc: &SessionDoc) -> Self {
        let at = doc as *const SessionDoc as usize;
        IMPORTING.with_borrow_mut(|docs| docs.push(at));
        Importing(at)
    }

    fn here(doc: &SessionDoc) -> bool {
        let at = doc as *const SessionDoc as usize;
        IMPORTING.with_borrow(|docs| docs.contains(&at))
    }
}

impl Drop for Importing {
    fn drop(&mut self) {
        IMPORTING.with_borrow_mut(|docs| {
            if let Some(i) = docs.iter().rposition(|at| *at == self.0) {
                docs.remove(i);
            }
        });
    }
}

impl ChangeLock {
    /// Held alone: for a write (its ops through its commit), an import or
    /// an export.
    fn lock(&self) {
        let me = std::thread::current().id();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // A read never asks to write (see the type's doc): one that did
        // would wait here on every other reader, and two that did would
        // wait on each other for good. Checked before anything else, and
        // the state lock let go first, so the panic poisons nothing.
        if cfg!(debug_assertions)
            && !state.writer.is_some_and(|(holder, _)| holder == me)
            && state.readers.iter().any(|(reader, _)| *reader == me)
        {
            drop(state);
            panic!("ChangeLock: a write asked for while this thread holds a read (read -> write upgrade)");
        }
        loop {
            if let Some((holder, holds)) = &mut state.writer
                && *holder == me
            {
                *holds += 1;
                return;
            }
            // (No other writer, and no reader but this thread, if any: the
            // others' reads finish first. This thread's own read is only
            // here in a release build, past the check above.)
            if state.writer.is_none() && state.readers.iter().all(|(reader, _)| *reader == me) {
                state.writer = Some((me, 1));
                return;
            }
            state.writers_waiting += 1;
            state = self.free.wait(state).unwrap_or_else(|e| e.into_inner());
            state.writers_waiting -= 1;
        }
    }

    /// Shared with other reads: for a read that writes nothing. `true` when
    /// it's one more hold of this thread's own write.
    fn read(&self) -> bool {
        let me = std::thread::current().id();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            // Inside this thread's own write: one more hold of it.
            if let Some((holder, holds)) = &mut state.writer
                && *holder == me
            {
                *holds += 1;
                return true;
            }
            // Inside this thread's own read: never waits for a writer (that
            // writer would be waiting for this very read).
            if let Some((_, holds)) = state.readers.iter_mut().find(|(reader, _)| *reader == me) {
                *holds += 1;
                return false;
            }
            if state.writer.is_none() && state.writers_waiting == 0 {
                state.readers.push((me, 1));
                return false;
            }
            state = self.free.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Whether this thread's write is down to its last hold.
    fn last_write_hold(&self) -> bool {
        let me = std::thread::current().id();
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.writer == Some((me, 1))
    }

    fn release(&self, write: bool) {
        let me = std::thread::current().id();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if write {
            if let Some((_, holds)) = &mut state.writer {
                *holds -= 1;
                if *holds == 0 {
                    state.writer = None;
                    self.free.notify_all();
                }
            }
        } else if let Some(at) = state.readers.iter().position(|(reader, _)| *reader == me) {
            state.readers[at].1 -= 1;
            if state.readers[at].1 == 0 {
                state.readers.swap_remove(at);
                self.free.notify_all();
            }
        }
    }
}

impl Drop for ChangeGuard<'_> {
    fn drop(&mut self) {
        // A write's ops never outlive its hold: one that ended early (a `?`
        // between its first op and its commit) has what it made committed
        // here, while no other write or read can come between, rather than
        // left for whichever commit or export comes next. What it leaves is
        // whole: a new item that failed part-way is taken out again first
        // (`insert_whole`), and fallible work is done before the first op.
        // (Not while unwinding: a subscriber's panic would abort.)
        //
        // Released on every way out, a panic too: Loro hands a subscriber's
        // panic on once its own locks are free, out of the commit below, and
        // a hold left behind would keep every other thread off this chat.
        struct Release<'a>(&'a ChangeLock, bool);
        impl Drop for Release<'_> {
            fn drop(&mut self) {
                self.0.release(self.1);
            }
        }
        let _release = Release(&self.doc.change, self.write);
        if self.write
            && !std::thread::panicking()
            && self.doc.change.last_write_hold()
            && self.doc.pending_changes() > 0
        {
            LoroDoc::commit(&self.doc.doc);
        }
    }
}

/// A session doc handle: typed access over a LoroDoc with the schema above.
pub struct SessionDoc {
    doc: LoroDoc,
    /// See `queue_row_guard` (queue.rs).
    pub(crate) queue_rows: std::sync::Mutex<()>,
    /// [`Self::read_entries`]' entries as last read, and the ones the doc's
    /// change events say changed since: a read costs what changed, not a
    /// long chat's every entry.
    entry_cache: std::sync::Mutex<EntryCache>,
    entry_changes: std::sync::Arc<std::sync::Mutex<EntryChanges>>,
    /// Each entry's id, role and seam flag, for the lookups a send makes
    /// without reading the transcript ([`Self::has_entry`]), and the
    /// changes since it was right (its own: the read cache takes its).
    entry_index: std::sync::Mutex<EntryIndex>,
    index_changes: std::sync::Arc<std::sync::Mutex<EntryChanges>>,
    /// The same for [`Self::read_commands`] (the drain reads it every pass).
    command_cache: std::sync::Mutex<ListCache<SessionCommandEntry>>,
    command_changes: std::sync::Arc<std::sync::Mutex<EntryChanges>>,
    /// Whether read entries are kept (`set_keep_read_cache`): off, every
    /// read reads them all and keeps nothing.
    keep_entries: std::sync::atomic::AtomicBool,
    /// The kept entries' and commands' bytes, roughly: read without the
    /// caches' locks (the engine's eviction weighs every open chat).
    entry_bytes: std::sync::atomic::AtomicUsize,
    command_bytes: std::sync::atomic::AtomicUsize,
    change: ChangeLock,
    _entry_events: loro::Subscription,
}

impl SessionDoc {
    /// Wrap an existing doc (e.g. imported from a snapshot).
    pub fn from_doc(doc: LoroDoc) -> Self {
        let entry_changes = std::sync::Arc::new(std::sync::Mutex::new(EntryChanges::all()));
        let command_changes = std::sync::Arc::new(std::sync::Mutex::new(EntryChanges::all()));
        let index_changes = std::sync::Arc::new(std::sync::Mutex::new(EntryChanges::all()));
        let (entries, commands, indexed) = (
            entry_changes.clone(),
            command_changes.clone(),
            index_changes.clone(),
        );
        // (A clone of the doc in its own subscriber: the subscription is
        // dropped with this `SessionDoc`, and the clone with it.)
        let events_doc = doc.clone();
        let _entry_events = doc.subscribe_root(std::sync::Arc::new(move |event| {
            let at = events_doc.state_frontiers();
            let mut seen = entries.lock().unwrap_or_else(|e| e.into_inner());
            seen.observe_list(&event, "messages");
            seen.at = Some(at.clone());
            drop(seen);
            let mut seen = indexed.lock().unwrap_or_else(|e| e.into_inner());
            seen.observe_list(&event, "messages");
            seen.at = Some(at.clone());
            drop(seen);
            let mut seen = commands.lock().unwrap_or_else(|e| e.into_inner());
            seen.observe_list(&event, "commands");
            seen.at = Some(at);
        }));
        Self {
            doc,
            queue_rows: std::sync::Mutex::new(()),
            entry_cache: Default::default(),
            entry_changes,
            entry_index: Default::default(),
            index_changes,
            command_cache: Default::default(),
            command_changes,
            keep_entries: std::sync::atomic::AtomicBool::new(true),
            entry_bytes: Default::default(),
            command_bytes: Default::default(),
            change: ChangeLock::default(),
            _entry_events,
        }
    }

    /// Create + initialize a fresh doc for `chat_id` (host-only).
    pub fn init(chat_id: &str) -> Result<Self, DocError> {
        let doc = LoroDoc::new();
        let meta = doc.get_map("meta");
        meta.insert("chatId", chat_id)?;
        meta.insert("schemaVersion", SESSION_SCHEMA_VERSION as i64)?;
        doc.commit();
        Ok(Self::from_doc(doc))
    }

    pub fn doc(&self) -> &LoroDoc {
        &self.doc
    }

    /// The change lock for a write, held from its first op through its
    /// commit (see [`ChangeLock`]); what the write made is committed when
    /// its last hold drops, if it hadn't been. Take it after `queue_rows`,
    /// never before.
    pub(crate) fn write_guard(&self) -> ChangeGuard<'_> {
        self.change.lock();
        ChangeGuard { doc: self, write: true, _not_send: std::marker::PhantomData }
    }

    /// The change lock for a read (see [`ChangeLock`]).
    pub(crate) fn read_guard(&self) -> ChangeGuard<'_> {
        let write = self.change.read();
        ChangeGuard { doc: self, write, _not_send: std::marker::PhantomData }
    }

    /// Commit, holding the change lock until the commit's events are
    /// delivered (see [`ChangeLock`]). Every write to the doc commits so.
    pub fn commit(&self) {
        let _change = self.write_guard();
        LoroDoc::commit(&self.doc);
    }

    /// [`LoroDoc::import`], under the change lock.
    pub fn import(&self, bytes: &[u8]) -> Result<loro::ImportStatus, LoroError> {
        let _change = self.write_guard();
        let _importing = Importing::start(self);
        self.doc.import(bytes)
    }

    /// [`LoroDoc::import_with`], under the change lock.
    pub fn import_with(&self, bytes: &[u8], origin: &str) -> Result<loro::ImportStatus, LoroError> {
        let _change = self.write_guard();
        let _importing = Importing::start(self);
        self.doc.import_with(bytes, origin)
    }

    /// Changes made but not yet committed (none while this thread imports,
    /// where asking would wait on a lock this thread holds).
    fn pending_changes(&self) -> usize {
        if Importing::here(self) { 0 } else { self.doc.get_pending_txn_len() }
    }

    /// A single atomic value prevents tokens and capacity from tearing on sync.
    pub fn context_usage(&self) -> Option<zeron_proto::ContextUsage> {
        let loro::ValueOrContainer::Value(LoroValue::String(value)) =
            self.doc.get_map("meta").get("contextUsage")?
        else {
            return None;
        };
        serde_json::from_str(&value).ok()
    }

    pub fn update_context_usage(
        &self,
        tokens: Option<u64>,
        window: Option<u64>,
    ) -> Result<(), DocError> {
        let _change = self.write_guard();
        let previous = self.context_usage().unwrap_or_default();
        let next = zeron_proto::ContextUsage {
            tokens: tokens.or(previous.tokens),
            window: window.filter(|n| *n > 0).or(previous.window),
        };
        if next != previous {
            self.doc
                .get_map("meta")
                .insert("contextUsage", serde_json::to_string(&next)?)?;
            self.commit();
        }
        Ok(())
    }

    pub fn clear_context_usage(&self) -> Result<(), DocError> {
        let _change = self.write_guard();
        self.doc.get_map("meta").delete("contextUsage")?;
        self.commit();
        Ok(())
    }

    /// The provider session that received a fork's copied history — a side
    /// chat's bootstrap is owed to any other session it continues in.
    pub fn fork_history_session(&self) -> Option<String> {
        match self.doc.get_map("meta").get("forkHistorySession") {
            Some(loro::ValueOrContainer::Value(LoroValue::String(s))) => Some(s.to_string()),
            _ => None,
        }
    }

    pub fn set_fork_history_session(&self, session_id: &str) -> Result<(), DocError> {
        let _change = self.write_guard();
        if self.fork_history_session().as_deref() != Some(session_id) {
            self.doc
                .get_map("meta")
                .insert("forkHistorySession", session_id)?;
            self.commit();
        }
        Ok(())
    }

    /// Whether this chat has ever changed provider. Its transcript then holds
    /// turns the current provider session never saw, so a fresh session is
    /// owed the history. A cheap meta read: the warm-send path checks it on
    /// every message, and must not decode the transcript to do so.
    pub fn provider_switched(&self) -> bool {
        matches!(
            self.doc.get_map("meta").get("providerSwitched"),
            Some(loro::ValueOrContainer::Value(LoroValue::Bool(true)))
        )
    }

    /// Who sent each message a plugin sent, by the message's (or queued
    /// row's) id: `{ plugin, name, kind, at }`. Kept beside the transcript,
    /// never in it (nothing shows it), the newest [`SENT_BY_KEPT`]. One
    /// atomic value so a synced reader never sees half a record.
    pub fn sent_by(&self) -> BTreeMap<String, serde_json::Value> {
        let Some(loro::ValueOrContainer::Value(LoroValue::String(value))) = self.doc.get_map("meta").get("sentBy")
        else {
            return BTreeMap::new();
        };
        serde_json::from_str(&value).unwrap_or_default()
    }

    pub fn mark_sent_by(&self, id: &str, by: serde_json::Value) -> Result<(), DocError> {
        let _change = self.write_guard();
        let mut all = self.sent_by();
        all.insert(id.to_owned(), by);
        while all.len() > SENT_BY_KEPT {
            // The oldest (by its `at`) goes first.
            let oldest = all
                .iter()
                .min_by_key(|(_, v)| v.get("at").and_then(serde_json::Value::as_i64).unwrap_or(0))
                .map(|(k, _)| k.clone());
            match oldest {
                Some(k) => all.remove(&k),
                None => break,
            };
        }
        self.doc
            .get_map("meta")
            .insert("sentBy", serde_json::to_string(&all)?.as_str())?;
        self.commit();
        Ok(())
    }

    pub fn mark_provider_switched(&self) -> Result<(), DocError> {
        let _change = self.write_guard();
        if !self.provider_switched() {
            self.doc.get_map("meta").insert("providerSwitched", true)?;
            self.commit();
        }
        Ok(())
    }

    /// Each provider's own session in a chat that changed provider, keyed by
    /// harness slug. Switching back resumes that session and hands it only
    /// the turns after its `seen` entry, so its native history (and the
    /// provider's prompt cache over it) stays intact. One atomic value so a
    /// synced reader never sees half a record.
    pub fn provider_sessions(&self) -> BTreeMap<String, ProviderSessionMark> {
        let Some(loro::ValueOrContainer::Value(LoroValue::String(value))) =
            self.doc.get_map("meta").get("providerSessions")
        else {
            return BTreeMap::new();
        };
        serde_json::from_str(&value).unwrap_or_default()
    }

    pub fn provider_session(&self, harness: &str) -> Option<ProviderSessionMark> {
        self.provider_sessions().remove(harness)
    }

    pub fn set_provider_session(
        &self,
        harness: &str,
        mark: &ProviderSessionMark,
    ) -> Result<(), DocError> {
        let _change = self.write_guard();
        let mut marks = self.provider_sessions();
        if marks.get(harness) == Some(mark) {
            return Ok(());
        }
        marks.insert(harness.to_owned(), mark.clone());
        self.doc
            .get_map("meta")
            .insert("providerSessions", serde_json::to_string(&marks)?)?;
        self.commit();
        Ok(())
    }

    /// The edit-restart marker this chat keeps ([`FreshFork`]), if any. A
    /// value that is not a string, or does not parse, counts as none;
    /// missing fields read as their defaults and unknown ones are ignored.
    pub fn fresh_fork(&self) -> Option<FreshFork> {
        let Some(loro::ValueOrContainer::Value(LoroValue::String(value))) =
            self.doc.get_map("meta").get(FRESH_FORK_META_KEY)
        else {
            return None;
        };
        serde_json::from_str(&value).ok()
    }

    /// Keep `fork` as the chat's edit-restart marker, or drop the marker
    /// when `fork` no longer changes anything ([`FreshFork::holds`]). Writes
    /// (and commits) only on a change, under the change lock.
    pub fn set_fresh_fork(&self, fork: &FreshFork) -> Result<(), DocError> {
        if !fork.holds() {
            return self.clear_fresh_fork();
        }
        // Serialized before the first op: a failure leaves nothing half made.
        let value = serde_json::to_string(fork)?;
        let _change = self.write_guard();
        if self.fresh_fork().as_ref() != Some(fork) {
            self.doc
                .get_map("meta")
                .insert(FRESH_FORK_META_KEY, value)?;
            self.commit();
        }
        Ok(())
    }

    /// Drop the chat's edit-restart marker, readable or not. A no-op (no
    /// op, no commit) when there is none.
    pub fn clear_fresh_fork(&self) -> Result<(), DocError> {
        let _change = self.write_guard();
        let meta = self.doc.get_map("meta");
        if meta.get(FRESH_FORK_META_KEY).is_some() {
            meta.delete(FRESH_FORK_META_KEY)?;
            self.commit();
        }
        Ok(())
    }

    /// Send the user's message `entry` again under the id it already has,
    /// while the restart `fork` is pending: one that sits at or above its
    /// cut goes to the transcript's end, as `entry` has it (its prompt now
    /// carries what was cut), so a replay from the cut holds it. In one
    /// commit with the marker, which is returned as kept: a cut that named
    /// the message names the entry before it instead. `None`, with nothing
    /// written, where the message is not above the cut.
    pub fn resend_below_cut(
        &self,
        fork: &FreshFork,
        entry: &SessionMessageEntry,
    ) -> Result<Option<FreshFork>, DocError> {
        let Some(through) = fork.through.as_deref().filter(|_| fork.pending) else {
            return Ok(None);
        };
        let _change = self.write_guard();
        let messages = self.doc.get_list("messages");
        // (Each entry's own id field, no entry read whole.)
        let ids: Vec<Option<String>> = (0..messages.len())
            .map(|ix| match messages.map_at(ix)?.get("id") {
                Some(loro::ValueOrContainer::Value(LoroValue::String(id))) => Some(id.to_string()),
                _ => None,
            })
            .collect();
        let (Some(at), Some(cut)) = (
            ids.iter().rposition(|id| id.as_ref() == Some(&entry.id)),
            ids.iter().position(|id| id.as_deref() == Some(through)),
        ) else {
            return Ok(None);
        };
        if at > cut {
            return Ok(None);
        }
        let before = ids[..at].iter().rev().flatten().next();
        let kept_cut = |cut: &Option<String>| {
            if cut.as_deref() == Some(entry.id.as_str()) {
                before.cloned()
            } else {
                cut.clone()
            }
        };
        let moved = FreshFork {
            through: kept_cut(&fork.through),
            pending: true,
            prior: fork.prior.as_ref().map(|prior| PriorCut {
                through: kept_cut(&prior.through),
            }),
        };
        // Serialized before the first op, as in `set_fresh_fork`.
        let marker = serde_json::to_string(&moved)?;
        insert_whole(&messages, messages.len(), |map| write_entry(map, entry))?;
        messages.delete_at(at)?;
        self.doc
            .get_map("meta")
            .insert(FRESH_FORK_META_KEY, marker)?;
        self.commit();
        Ok(Some(moved))
    }

    pub fn chat_id(&self) -> Option<String> {
        match self.doc.get_map("meta").get("chatId") {
            Some(loro::ValueOrContainer::Value(LoroValue::String(s))) => Some(s.to_string()),
            _ => None,
        }
    }

    /// Insert a complete message entry (user/system messages, command-side inserts).
    /// Streaming assistant entries go through [`SegmentWriter`].
    pub fn push_message(&self, entry: &SessionMessageEntry) -> Result<(), DocError> {
        let _change = self.write_guard();
        let messages = self.doc.get_list("messages");
        insert_whole(&messages, messages.len(), |map| write_entry(map, entry))?;
        self.commit();
        Ok(())
    }

    /// [`push_message`](Self::push_message), but inserted before the last
    /// `from_end` entries of the messages list (clamped to its start).
    pub fn insert_message_before_last(&self, from_end: usize, entry: &SessionMessageEntry) -> Result<(), DocError> {
        let _change = self.write_guard();
        let messages = self.doc.get_list("messages");
        let at = messages.len().saturating_sub(from_end);
        insert_whole(&messages, at, |map| write_entry(map, entry))?;
        self.commit();
        Ok(())
    }

    /// Read all entries (continuations NOT joined — see `join_continuation_entries`).
    ///
    /// Malformed entries are SKIPPED, not fatal: a torn intermediate state
    /// (an entry map imported before the update that fills its fields) or a
    /// peer on a newer schema must degrade to a missing row, never blank the
    /// whole transcript — one bad entry took down every publish for the chat
    /// (2026-07-31, "missing field `id`" during a multi-update import).
    ///
    /// Only the entries changed since the last read are read from the doc
    /// ([`Self::read_entries_cached`]); [`Self::read_entries_whole`] reads
    /// them all.
    pub fn read_entries(&self) -> Result<Vec<SessionMessageEntry>, DocError> {
        Ok(self.read_entries_shared()?.iter().map(|e| (**e).clone()).collect())
    }

    /// [`Self::read_entries`], each entry shared with the cache rather than
    /// copied: what a long chat's every commit reads.
    pub fn read_entries_shared(
        &self,
    ) -> Result<Vec<std::sync::Arc<SessionMessageEntry>>, DocError> {
        // (The change lock before the cache's: the one order both are taken
        // in, as a subscriber reading under a commit takes them too.)
        let _change = self.read_guard();
        let mut cache = self.entry_cache.lock().unwrap_or_else(|e| e.into_inner());
        let keep = self.keep_entries.load(std::sync::atomic::Ordering::Acquire);
        let read = self.read_list_cached("messages", &mut cache, &self.entry_changes, keep, |value| {
            self.parse_entry(value).map(std::sync::Arc::new)
        });
        self.entry_bytes.store(cache.bytes, std::sync::atomic::Ordering::Relaxed);
        Ok(read)
    }

    /// Whether read entries are kept between reads. The engine keeps them
    /// for a chat someone is showing (its every commit reads them), and not
    /// for one nobody is, so its transcript isn't held for nothing.
    pub fn set_keep_read_cache(&self, keep: bool) {
        self.keep_entries.store(keep, std::sync::atomic::Ordering::Release);
        if !keep {
            self.forget_cached_entries();
        }
    }

    /// Lets go of the kept entries: the next read reads them all.
    pub fn forget_cached_entries(&self) {
        let mut cache = self.entry_cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.clear();
        self.entry_bytes.store(0, std::sync::atomic::Ordering::Relaxed);
        self.entry_changes.lock().unwrap_or_else(|e| e.into_inner()).all = true;
    }

    /// What the kept entries and commands hold, roughly, in bytes.
    pub fn cached_bytes(&self) -> usize {
        self.entry_bytes.load(std::sync::atomic::Ordering::Relaxed)
            + self.command_bytes.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Entries this doc's [`Self::read_entries`] has read from the doc (not
    /// its cache), all told.
    pub fn entries_read(&self) -> usize {
        self.entry_cache.lock().unwrap_or_else(|e| e.into_inner()).reads
    }

    /// Lets go of the entries [`Self::read_entries`] keeps: the next read
    /// reads them all again. For a chat nobody is showing, whose reads are
    /// rare, so its transcript isn't held twice for nothing.
    pub fn drop_read_cache(&self) {
        self.forget_cached_entries();
    }

    /// Entries [`Self::read_entries`] keeps now.
    pub fn entries_cached(&self) -> usize {
        self.entry_cache.lock().unwrap_or_else(|e| e.into_inner()).items.len()
    }

    /// Every entry, read from the doc whole (no cache).
    pub fn read_entries_whole(&self) -> Result<Vec<SessionMessageEntry>, DocError> {
        let _change = self.read_guard();
        // Materialize only the messages container — a whole-doc deep value
        // here also serialized the commands ledger on every 120ms commit tick.
        let messages = self
            .doc
            .get_list("messages")
            .get_deep_value()
            .to_json_value();
        let raw: Vec<serde_json::Value> = serde_json::from_value(messages)?;
        Ok(raw
            .into_iter()
            .filter_map(|v| match entry_from_json(v) {
                Ok(entry) => Some(entry),
                Err(err) => {
                    tracing::warn!(
                        chat = %self.chat_id().unwrap_or_default(),
                        error = %err,
                        "skipping unsalvageable transcript entry"
                    );
                    None
                }
            })
            .collect())
    }

    /// [`Self::read_entries`], paying only for the entries `changed` names
    /// (and any `cache` hasn't seen): the rest come from `cache`, which this
    /// leaves holding every entry read. A commit in a long chat then costs
    /// the entries it touched, not the transcript.
    ///
    /// `changed` must name every entry changed since `cache` was filled (see
    /// [`EntryChanges::observe`]); `changed.all` refills it whole.
    pub fn read_entries_cached(
        &self,
        cache: &mut EntryCache,
        changed: EntryChanges,
    ) -> Vec<std::sync::Arc<SessionMessageEntry>> {
        let changed = std::sync::Mutex::new(changed);
        self.read_list_cached("messages", cache, &changed, true, |value| {
            self.parse_entry(value).map(std::sync::Arc::new)
        })
    }

    /// Root list `root`'s items, each parsed by `parse` from its deep value:
    /// those `changes` names, and those `cache` hasn't seen, read from the
    /// doc; the rest from `cache`, which is left holding them all (`keep`).
    ///
    /// The cache is trusted only for a doc whose every change up to now has
    /// been observed: no transaction pending, and either nothing changed
    /// since the cache was read or the latest observed change reached the
    /// doc's present version. Every write through this doc holds the change
    /// lock alone, so none lands during the read; only a write that skips it
    /// (straight to the `LoroDoc`) can, and then the read reads again, and
    /// one that keeps landing gets a whole read (Loro's, in one go).
    fn read_list_cached<T: Clone>(
        &self,
        root: &str,
        cache: &mut ListCache<T>,
        changes: &std::sync::Mutex<EntryChanges>,
        keep: bool,
        parse: impl Fn(serde_json::Value) -> Option<T>,
    ) -> Vec<T> {
        // The whole read under the change lock: no change is between
        // applying and delivering its events, so `changes` holds every change
        // up to `now`; and no write through this doc is part-way through its
        // ops, so no item is read half-built (an entry pushed but its parts
        // not yet, a command without its payload). Only a write that skips
        // the lock (straight to the `LoroDoc`) can still move the doc here.
        let _change = self.read_guard();
        for _ in 0..3 {
            let (now, changed) = (
                self.doc.state_frontiers(),
                std::mem::take(&mut *changes.lock().unwrap_or_else(|e| e.into_inner())),
            );
            let trusted = keep
                && !changed.all
                && self.pending_changes() == 0
                && (cache.read_at.as_ref() == Some(&now) || changed.at.as_ref() == Some(&now));
            if trusted {
                for id in &changed.ids {
                    if let Some((_, bytes)) = cache.items.remove(id) {
                        cache.bytes -= bytes;
                    }
                }
            } else {
                cache.clear();
            }
            let out = self.read_items(root, cache, &parse, keep);
            if self.pending_changes() == 0 && self.doc.state_frontiers() == now {
                cache.read_at = keep.then_some(now);
                return out;
            }
            // (It changed while being read: again, all of it.)
            cache.clear();
            changes.lock().unwrap_or_else(|e| e.into_inner()).all = true;
        }
        cache.clear();
        changes.lock().unwrap_or_else(|e| e.into_inner()).all = true;
        let LoroValue::List(items) = self.doc.get_list(root).get_deep_value() else {
            return Vec::new();
        };
        items.iter().filter_map(|item| parse(item.to_json_value())).collect()
    }

    fn read_items<T: Clone>(
        &self,
        root: &str,
        cache: &mut ListCache<T>,
        parse: &impl Fn(serde_json::Value) -> Option<T>,
        keep: bool,
    ) -> Vec<T> {
        let LoroValue::List(items) = self.doc.get_list(root).get_value() else {
            return Vec::new();
        };
        let mut kept = std::collections::HashMap::with_capacity(if keep { items.len() } else { 0 });
        let mut bytes = 0;
        let mut out = Vec::with_capacity(items.len());
        for item in items.iter() {
            let parsed = match item {
                LoroValue::Container(id) => {
                    let (parsed, size) = match cache.items.remove(id) {
                        Some(held) => held,
                        None => {
                            cache.reads += 1;
                            match self.doc.get_container(id.clone()) {
                                Some(loro::Container::Map(map)) => {
                                    let value = map.get_deep_value().to_json_value();
                                    let size = json_bytes(&value);
                                    (parse(value), size)
                                }
                                _ => (None, 0),
                            }
                        }
                    };
                    let copy = parsed.clone();
                    if keep {
                        bytes += size;
                        kept.insert(id.clone(), (parsed, size));
                    }
                    copy
                }
                // (A plain value, not a container: never written so; read
                // as the whole read does.)
                other => parse(other.to_json_value()),
            };
            out.extend(parsed);
        }
        cache.items = kept;
        cache.bytes = bytes;
        out
    }

    fn parse_entry(&self, value: serde_json::Value) -> Option<SessionMessageEntry> {
        match entry_from_json(value) {
            Ok(entry) => Some(entry),
            Err(err) => {
                tracing::warn!(
                    chat = %self.chat_id().unwrap_or_default(),
                    error = %err,
                    "skipping unsalvageable transcript entry"
                );
                None
            }
        }
    }

    /// Read a bounded suffix directly from the containers, without expanding
    /// the full messages tree. For first paint only: the full watch must follow.
    /// Limits count parts rather than joined messages (one turn can have tens
    /// of thousands of parts). Never truncate a part's text or persisted data.
    pub fn read_opening_tail(
        &self,
        max_parts: usize,
    ) -> Result<Vec<SessionMessageEntry>, DocError> {
        let _change = self.read_guard();
        use loro::{Container, ValueOrContainer};
        let messages = self.doc.get_list("messages");
        let mut remaining = max_parts;
        let mut entries = Vec::new();
        for index in (0..messages.len()).rev() {
            if remaining == 0 {
                break;
            }
            let Some(ValueOrContainer::Container(Container::Map(map))) = messages.get(index) else {
                continue;
            };
            let mut value = map.get_value().to_json_value();
            let mut tail = Vec::new();
            if let Some(ValueOrContainer::Container(Container::List(parts))) = map.get("parts") {
                let count = remaining.min(parts.len());
                for part_index in parts.len().saturating_sub(count)..parts.len() {
                    if let Some(part) = parts.get(part_index) {
                        tail.push(part.get_deep_value().to_json_value());
                    }
                }
                remaining -= count.max(1).min(remaining);
            } else {
                remaining -= 1;
            }
            value["parts"] = serde_json::Value::Array(tail);
            if let Ok(entry) = entry_from_json(value) {
                entries.push(entry);
            }
        }
        entries.reverse();
        // Preserve the joined id even when the first included segment's root
        // is outside the window, so its text rows survive the full reset.
        if let Some(first) = entries.first_mut()
            && let Some(root) = first.continuation_of.take()
        {
            first.id = root;
        }
        Ok(join_continuation_entries(entries))
    }

    /// The transcript's last entry: what `read_entries()?.last()` gives
    /// (continuations not joined, an unsalvageable entry skipped for the one
    /// before it), read from that entry alone. A send stamps its `based_on`
    /// with it; a whole read there held a long chat's writers for the whole
    /// transcript (B81), most of all a chat nobody shows, whose reads keep
    /// nothing. Leaves the read cache as it is.
    pub fn read_last_entry(&self) -> Result<Option<SessionMessageEntry>, DocError> {
        let _change = self.read_guard();
        use loro::{Container, ValueOrContainer};
        let messages = self.doc.get_list("messages");
        for index in (0..messages.len()).rev() {
            // (Parsed as `read_items` parses an item: a map's deep value, a
            // plain value as itself, any other container skipped.)
            let value = match messages.get(index) {
                Some(ValueOrContainer::Container(Container::Map(map))) => {
                    map.get_deep_value().to_json_value()
                }
                Some(ValueOrContainer::Value(value)) => value.to_json_value(),
                _ => continue,
            };
            if let Some(entry) = self.parse_entry(value) {
                return Ok(Some(entry));
            }
        }
        Ok(None)
    }

    /// Whether the transcript holds an entry with id `id`: what
    /// `read_entries()?.iter().any(|e| e.id == id)` says, from the entry
    /// index (each entry's own `id` field, kept between lookups), so a
    /// send's dedupe reads no entry whole however long the chat (B81). An
    /// entry whose id only its whole parse gives (a salvaged entry's
    /// stand-in) is read whole, as the whole read reads it. Newest first:
    /// a re-sent message is most often a recent one.
    pub fn has_entry(&self, id: &str) -> Result<bool, DocError> {
        let found = self.scan_entries_back(|slot| {
            let matches = match slot.summary.id.as_deref() {
                Some(known) => known == id,
                None => slot.id().as_deref() == Some(id),
            };
            matches.then_some(())
        });
        Ok(found.is_some())
    }

    /// The newest entry with id `id`, found as [`Self::has_entry`] finds it:
    /// that entry is read whole, and no other.
    pub fn read_entry(&self, id: &str) -> Result<Option<SessionMessageEntry>, DocError> {
        Ok(self.scan_entries_back(|slot| {
            let matches = match slot.summary.id.as_deref() {
                Some(known) => known == id,
                None => slot.id().as_deref() == Some(id),
            };
            if matches { slot.entry() } else { None }
        }))
    }

    /// The newest entry holding a switch or fork seam
    /// ([`MessagePart::Switch`], [`MessagePart::Fork`]): the entry a scan of
    /// `read_entries()` from its end stops at to find the chat's latest
    /// provider switch. Only the entries whose parts' `kind` may be a seam
    /// are read whole.
    pub fn read_latest_seam_entry(&self) -> Result<Option<SessionMessageEntry>, DocError> {
        Ok(self.scan_entries_back(|slot| {
            if !slot.kinds().seam {
                return None;
            }
            slot.entry()
                .filter(|entry| entry.parts.iter().any(part_is_seam))
        }))
    }

    /// The entries holding an image part ([`MessagePart::Image`]), in
    /// transcript order: what `read_entries()` gives, kept to those. Only
    /// the entries whose parts' `kind` may be an image are read whole, so
    /// a run starting in a long chat pays for its images, not the
    /// transcript (B81).
    pub fn read_entries_with_images(&self) -> Result<Vec<SessionMessageEntry>, DocError> {
        let mut found = Vec::new();
        self.scan_entries_back(|slot| {
            if slot.kinds().image
                && let Some(entry) = slot.entry()
                && entry
                    .parts
                    .iter()
                    .any(|part| matches!(part, MessagePart::Image { .. }))
            {
                found.push(entry);
            }
            None::<()>
        });
        found.reverse();
        Ok(found)
    }

    /// The files this chat's own images and visuals name, in transcript
    /// order: those after its latest fork seam ([`MessagePart::Fork`]).
    /// What is above that seam was copied from the chat it was forked from,
    /// whose files they are. A switch seam ends nothing: the chat is the
    /// same. Only the entries whose parts' `kind` may be one of these are
    /// read whole. One that may hold a seam and does not read, or not every
    /// seam of it does (a damaged one is salvaged as something else, or
    /// dropped), is taken for a fork's, and nothing of it is named: so no
    /// other chat's files ever are.
    pub fn read_media_paths(&self) -> Result<ChatMediaPaths, DocError> {
        let mut media = ChatMediaPaths::default();
        self.scan_entries_back(|slot| {
            let kinds = slot.kinds();
            if !(kinds.image || kinds.visual || kinds.seam) {
                return None;
            }
            let value = slot.value();
            let stored = value.as_ref().and_then(stored_seams);
            let Some(entry) = value.and_then(|value| slot.doc.parse_entry(value)) else {
                return kinds.seam.then_some(());
            };
            if kinds.seam {
                let read = entry.parts.iter().filter(|part| part_is_seam(part)).count();
                if stored.is_none_or(|stored| read < stored) {
                    return Some(());
                }
            }
            for part in entry.parts.into_iter().rev() {
                match part {
                    MessagePart::Image { path, .. } => media.images.push(path),
                    MessagePart::Visual { path, .. } => media.visuals.push(path),
                    MessagePart::Fork { .. } => return Some(()),
                    _ => {}
                }
            }
            None
        });
        media.images.reverse();
        media.visuals.reverse();
        Ok(media)
    }

    /// The id of the newest entry that isn't the user's: what
    /// `read_entries()?.iter().rposition(|e| e.role != MessageRole::User)`
    /// finds, read from the entry index.
    pub fn last_non_user_entry_id(&self) -> Result<Option<String>, DocError> {
        Ok(self.scan_entries_back(|slot| if slot.user() { None } else { slot.id() }))
    }

    /// How many entries at the transcript's end are the user's, unanswered
    /// (what `read_entries()?.iter().rev().take_while(|e| e.role ==
    /// MessageRole::User).count()` gives), or `None` for a transcript with
    /// no entry: from the entry index, no entry read whole.
    pub fn unanswered_user_entries(&self) -> Result<Option<usize>, DocError> {
        let mut unanswered = 0;
        let replied = self.scan_entries_back(|slot| {
            if slot.user() {
                unanswered += 1;
                None
            } else {
                Some(())
            }
        });
        Ok((replied.is_some() || unanswered > 0).then_some(unanswered))
    }

    /// Visit the transcript's entries newest first until `visit` returns
    /// `Some`, as `read_entries()` has them (an item no entry parses from
    /// skipped), each by its [`EntrySummary`] from the entry index, read
    /// whole only when `visit` asks. Under the change lock, shared, as
    /// every read; the index is kept as the read cache is (see
    /// `read_list_cached`): trusted while every change to the doc since it
    /// was right was observed, the entries those changes name read again.
    fn scan_entries_back<T>(
        &self,
        mut visit: impl FnMut(&mut EntrySlot<'_>) -> Option<T>,
    ) -> Option<T> {
        use loro::Container;
        let _change = self.read_guard();
        let mut index = self.entry_index.lock().unwrap_or_else(|e| e.into_inner());
        let now = self.doc.state_frontiers();
        let changed =
            std::mem::take(&mut *self.index_changes.lock().unwrap_or_else(|e| e.into_inner()));
        let trusted = !changed.all
            && self.pending_changes() == 0
            && (index.read_at.as_ref() == Some(&now) || changed.at.as_ref() == Some(&now));
        if trusted {
            for id in &changed.ids {
                index.items.remove(id);
            }
        } else {
            index.items.clear();
        }
        let LoroValue::List(items) = self.doc.get_list("messages").get_value() else {
            return None;
        };
        // (Entries taken out of the list stay indexed until the index
        // outgrows the list: then it starts again.)
        if index.items.len() > 2 * items.len() + 64 {
            index.items.clear();
        }
        let mut out = None;
        for item in items.iter().rev() {
            let mut plain;
            let summary = match item {
                LoroValue::Container(id) => {
                    let summary = index.items.entry(id.clone()).or_insert_with(|| {
                        match self.doc.get_container(id.clone()) {
                            Some(Container::Map(map)) => Some(summarize_entry(&map)),
                            _ => None,
                        }
                    });
                    match summary {
                        Some(summary) => summary,
                        None => continue,
                    }
                }
                // (A plain value, never written so: parsed each time.)
                value => {
                    let Some(entry) = self.parse_entry(value.to_json_value()) else {
                        continue;
                    };
                    plain = EntrySummary {
                        user: Some(entry.role == MessageRole::User),
                        kinds: Some(PartKinds::of_parts(&entry.parts)),
                        id: Some(entry.id),
                    };
                    &mut plain
                }
            };
            let mut slot = EntrySlot {
                doc: self,
                item,
                summary,
            };
            if let Some(found) = visit(&mut slot) {
                out = Some(found);
                break;
            }
        }
        // Right as of `now` unless the doc moved during the scan (a write
        // that skips the change lock): then it starts again next time.
        if self.pending_changes() == 0 && self.doc.state_frontiers() == now {
            index.read_at = Some(now);
        } else {
            index.items.clear();
            index.read_at = None;
            self.index_changes
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .all = true;
        }
        out
    }

    /// The kinds of part entry map `entry` may hold, from each part's
    /// `kind` alone ([`PartKinds::ANY`] wherever only the whole parse can
    /// tell).
    fn part_kinds(&self, entry: &loro::ContainerID) -> PartKinds {
        use loro::{Container, ValueOrContainer};
        let Some(Container::Map(map)) = self.doc.get_container(entry.clone()) else {
            return PartKinds::default();
        };
        match map.get("parts") {
            Some(ValueOrContainer::Container(Container::List(parts))) => {
                let LoroValue::List(parts) = parts.get_value() else {
                    return PartKinds::ANY;
                };
                parts.iter().fold(PartKinds::default(), |kinds, part| {
                    kinds.or(match part {
                        LoroValue::Container(id) => match self.doc.get_container(id.clone()) {
                            Some(Container::Map(part)) => match part.get("kind") {
                                Some(ValueOrContainer::Value(LoroValue::String(kind))) => {
                                    PartKinds::of_kind(&kind)
                                }
                                Some(ValueOrContainer::Value(_)) | None => {
                                    PartKinds::of_no_kind(part.get("sourceChatId").is_some())
                                }
                                Some(ValueOrContainer::Container(_)) => PartKinds::ANY,
                            },
                            Some(_) => PartKinds::ANY,
                            None => PartKinds::default(),
                        },
                        plain => plain_part_kinds(plain),
                    })
                })
            }
            Some(ValueOrContainer::Value(LoroValue::List(parts))) => {
                parts.iter().fold(PartKinds::default(), |kinds, part| {
                    kinds.or(plain_part_kinds(part))
                })
            }
            Some(ValueOrContainer::Value(_)) | None => PartKinds::default(),
            Some(ValueOrContainer::Container(_)) => PartKinds::ANY,
        }
    }

    /// Read the commands ledger.
    ///
    /// Same skip-not-fail policy as `read_entries`: any device can append
    /// here, and one malformed entry must not wedge command draining for the
    /// chat forever (an unparseable command can't be executed anyway).
    pub fn read_commands(&self) -> Result<Vec<SessionCommandEntry>, DocError> {
        // Each command read from the doc once, then again only when it
        // changes (`read_entries`' cache, for the ledger).
        let _change = self.read_guard();
        let mut cache = self.command_cache.lock().unwrap_or_else(|e| e.into_inner());
        let read = self.read_list_cached("commands", &mut cache, &self.command_changes, true, |value| {
            match serde_json::from_value(value) {
                Ok(entry) => Some(entry),
                Err(err) => {
                    tracing::warn!(error = %err, "skipping malformed command entry");
                    None
                }
            }
        });
        self.command_bytes.store(cache.bytes, std::sync::atomic::Ordering::Relaxed);
        Ok(read)
    }

    /// Every command, read from the doc whole (no cache).
    pub fn read_commands_whole(&self) -> Result<Vec<SessionCommandEntry>, DocError> {
        let _change = self.read_guard();
        // Container-scoped for the same reason as `read_entries`: a read of
        // the ledger must not pay for the transcript. (The drain reads the
        // cached `read_commands`.)
        let commands = self
            .doc
            .get_list("commands")
            .get_deep_value()
            .to_json_value();
        let raw: Vec<serde_json::Value> = serde_json::from_value(commands)?;
        Ok(raw
            .into_iter()
            .filter_map(|v| match serde_json::from_value(v) {
                Ok(entry) => Some(entry),
                Err(err) => {
                    tracing::warn!(error = %err, "skipping malformed command entry");
                    None
                }
            })
            .collect())
    }

    /// Append a command entry (rule 1: own entries only, append-only).
    pub fn queue_command(&self, entry: &SessionCommandEntry) -> Result<(), DocError> {
        // (Everything that can fail but the ops themselves, before the first
        // op: see `insert_whole`.)
        let kind = serde_json::to_value(entry.kind())?;
        let kind = kind
            .as_str()
            .ok_or_else(|| DocError::Schema("kind not a string".into()))?;
        let payload = loro_value_from_json(&serde_json::to_value(&entry.payload)?);
        let based_on = match &entry.based_on {
            Some(based_on) => Some(loro_value_from_json(&serde_json::to_value(based_on)?)),
            None => None,
        };
        let status = serde_json::to_value(entry.status)?;
        let status = status
            .as_str()
            .ok_or_else(|| DocError::Schema("status not a string".into()))?;
        let _change = self.write_guard();
        let commands = self.doc.get_list("commands");
        insert_whole(&commands, commands.len(), |map| {
            map.insert("id", entry.id.as_str())?;
            map.insert("kind", kind)?;
            map.insert("payload", payload)?;
            map.insert("issuedBy", entry.issued_by.as_str())?;
            map.insert("issuedAt", entry.issued_at)?;
            if let Some(based_on) = based_on {
                map.insert("basedOn", based_on)?;
            }
            if let Some(expires_at) = entry.expires_at {
                map.insert("expiresAt", expires_at)?;
            }
            map.insert("status", status)?;
            if entry.by_agent {
                map.insert("byAgent", true)?;
            }
            Ok(())
        })?;
        self.commit();
        Ok(())
    }

    /// Rule 2: host (or the issuing composer, for `cancelled`) writes an outcome.
    pub fn set_command_status(
        &self,
        command_id: &str,
        status: SessionCommandStatus,
        resolution: Option<&str>,
    ) -> Result<(), DocError> {
        let status = serde_json::to_value(status)?;
        let status = status
            .as_str()
            .ok_or_else(|| DocError::Schema("status not a string".into()))?;
        let _change = self.write_guard();
        let commands = self.doc.get_list("commands");
        for i in 0..commands.len() {
            if let Some(loro::ValueOrContainer::Container(loro::Container::Map(map))) =
                commands.get(i)
            {
                let id_matches = matches!(
                    map.get("id"),
                    Some(loro::ValueOrContainer::Value(LoroValue::String(s))) if s.as_str() == command_id
                );
                if id_matches {
                    // (The outcome before the status it explains: a write
                    // that stops between them leaves the command as it was,
                    // not settled without its resolution.)
                    if let Some(r) = resolution {
                        map.insert("resolution", r)?;
                    }
                    map.insert("status", status)?;
                    self.commit();
                    return Ok(());
                }
            }
        }
        Err(DocError::Schema(format!("command {command_id} not found")))
    }

    /// Stamp a terminal status on an existing message entry by id (recovery:
    /// abandoned `streaming` entries from a dead run are stamped `aborted`).
    /// Returns `false` when no entry with that id exists.
    pub fn set_message_status(
        &self,
        message_id: &str,
        status: MessageStatus,
    ) -> Result<bool, DocError> {
        let _change = self.write_guard();
        let messages = self.doc.get_list("messages");
        for i in 0..messages.len() {
            if let Some(loro::ValueOrContainer::Container(loro::Container::Map(map))) =
                messages.get(i)
            {
                let id_matches = matches!(
                    map.get("id"),
                    Some(loro::ValueOrContainer::Value(LoroValue::String(s))) if s.as_str() == message_id
                );
                if id_matches {
                    map.insert("status", status_str(status))?;
                    self.commit();
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Append an error part to an existing entry (crash recovery: the aborted
    /// entry must SAY why it ended — "Run interrupted by engine restart…" —
    /// not just truncate silently). The message is capped at
    /// [`ERROR_MESSAGE_MAX_BYTES`], as a folded error is. Returns `false` when
    /// no entry matches.
    pub fn append_error_part(
        &self,
        message_id: &str,
        part_id: &str,
        message: &str,
    ) -> Result<bool, DocError> {
        let _change = self.write_guard();
        let messages = self.doc.get_list("messages");
        for i in 0..messages.len() {
            let Some(loro::ValueOrContainer::Container(loro::Container::Map(entry))) =
                messages.get(i)
            else {
                continue;
            };
            let id_matches = matches!(
                entry.get("id"),
                Some(loro::ValueOrContainer::Value(LoroValue::String(s))) if s.as_str() == message_id
            );
            if !id_matches {
                continue;
            }
            let Some(loro::ValueOrContainer::Container(loro::Container::List(parts))) =
                entry.get("parts")
            else {
                continue;
            };
            // Idempotent per part id (recovery may re-run on a crash loop).
            for j in 0..parts.len() {
                if let Some(loro::ValueOrContainer::Container(loro::Container::Map(part))) =
                    parts.get(j)
                    && matches!(
                        part.get("id"),
                        Some(loro::ValueOrContainer::Value(LoroValue::String(s))) if s.as_str() == part_id
                    )
                {
                    return Ok(true);
                }
            }
            push_part(
                &parts,
                &MessagePart::Error {
                    id: part_id.to_string(),
                    message: cap_utf8_bytes(message, ERROR_MESSAGE_MAX_BYTES),
                },
            )?;
            self.commit();
            return Ok(true);
        }
        Ok(false)
    }

    /// Mark the input part carrying `request_id` resolved with `answers`,
    /// wherever it lives (input parts store the request id as their part
    /// id). The live-run path resolves through the entry fold; this direct
    /// write is for answers to a question whose run already died — no fold
    /// owns the entry anymore. Empty `answers` record the questions closed
    /// unanswered. Returns `false` when no such part exists.
    pub fn resolve_input(
        &self,
        request_id: &str,
        answers: &[zeron_proto::UserInputAnswer],
    ) -> Result<bool, DocError> {
        let answers = loro_value_from_json(&serde_json::to_value(answers)?);
        let _change = self.write_guard();
        let messages = self.doc.get_list("messages");
        for i in 0..messages.len() {
            let Some(loro::ValueOrContainer::Container(loro::Container::Map(entry))) =
                messages.get(i)
            else {
                continue;
            };
            let Some(loro::ValueOrContainer::Container(loro::Container::List(parts))) =
                entry.get("parts")
            else {
                continue;
            };
            for j in 0..parts.len() {
                let Some(loro::ValueOrContainer::Container(loro::Container::Map(part))) =
                    parts.get(j)
                else {
                    continue;
                };
                let is_input = matches!(
                    part.get("kind"),
                    Some(loro::ValueOrContainer::Value(LoroValue::String(s))) if s.as_str() == "input"
                );
                let id_matches = matches!(
                    part.get("id"),
                    Some(loro::ValueOrContainer::Value(LoroValue::String(s))) if s.as_str() == request_id
                );
                if is_input && id_matches {
                    // (The answers before the flag: a write that stops
                    // between them leaves the question open, not resolved
                    // with no answers.)
                    part.insert("answers", answers)?;
                    part.insert("resolved", true)?;
                    self.commit();
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Update a subagent SPAWN CHIP (a tool part) in place, wherever it
    /// lives: `resolved`-style stamping for the eager-done world, where the
    /// chip's entry is usually already finished by the time the background
    /// subagent produces its lifecycle. Searched from the NEWEST entry back
    /// (the chip belongs to a recent turn). `None` fields are left as-is.
    pub fn update_subagent_chip(
        &self,
        part_id: &str,
        subagent_ref: Option<&str>,
        status: Option<&str>,
        tail: Option<&str>,
    ) -> Result<bool, DocError> {
        let _change = self.write_guard();
        // Genus gate: subagent lifecycle only ever lands on a SPAWN call.
        // Mis-keyed tagged traffic (a driver bug — claude's background shells
        // settled through the subagent subtype, 2026-08-20) must not decorate
        // an ordinary chip with a ref to a doc it never had.
        let Some(part) = self.newest_tool_part(part_id).filter(is_spawn_part) else {
            return Ok(false);
        };
        if let Some(r) = subagent_ref {
            part.insert("subagentRef", r)?;
        }
        if let Some(s) = status {
            part.insert("subagentStatus", s)?;
        }
        if let Some(t) = tail {
            part.insert("subagentTail", t)?;
        }
        self.commit();
        Ok(true)
    }

    /// Whether `part_id` is one of this doc's subagent SPAWN chips, the only
    /// part a subagent doc may hang off (same lookup and gate as
    /// [`Self::update_subagent_chip`]).
    pub fn has_subagent_spawn(&self, part_id: &str) -> bool {
        let _change = self.read_guard();
        self.newest_tool_part(part_id)
            .is_some_and(|part| is_spawn_part(&part))
    }

    /// The tool part with this id, searched from the NEWEST entry back.
    fn newest_tool_part(&self, part_id: &str) -> Option<LoroMap> {
        let messages = self.doc.get_list("messages");
        for i in (0..messages.len()).rev() {
            let Some(loro::ValueOrContainer::Container(loro::Container::Map(entry))) =
                messages.get(i)
            else {
                continue;
            };
            let Some(loro::ValueOrContainer::Container(loro::Container::List(parts))) =
                entry.get("parts")
            else {
                continue;
            };
            for j in 0..parts.len() {
                let Some(loro::ValueOrContainer::Container(loro::Container::Map(part))) =
                    parts.get(j)
                else {
                    continue;
                };
                let is_tool = matches!(
                    part.get("kind"),
                    Some(loro::ValueOrContainer::Value(LoroValue::String(s))) if s.as_str() == "tool"
                );
                let id_matches = matches!(
                    part.get("id"),
                    Some(loro::ValueOrContainer::Value(LoroValue::String(s))) if s.as_str() == part_id
                );
                if is_tool && id_matches {
                    return Some(part);
                }
            }
        }
        None
    }

    /// Export a snapshot (persistence) — `ExportMode::Snapshot`.
    pub fn export_snapshot(&self) -> Result<Vec<u8>, DocError> {
        self.export(ExportMode::Snapshot)
            .map_err(|e| DocError::Schema(e.to_string()))
    }

    /// [`LoroDoc::export`], under the change lock: an export commits what's
    /// pending first, and that commit's events are delivered under it too.
    pub fn export(&self, mode: ExportMode<'_>) -> Result<Vec<u8>, loro::LoroEncodeError> {
        let _change = self.write_guard();
        self.doc.export(mode)
    }
}

/// A tool part whose call is a subagent spawn ([`zeron_proto::ToolCall::is_subagent_spawn`]).
fn is_spawn_part(part: &LoroMap) -> bool {
    part.get("call")
        .and_then(|v| match v {
            loro::ValueOrContainer::Value(v) => serde_json::to_value(v).ok(),
            _ => None,
        })
        .and_then(|j| serde_json::from_value::<zeron_proto::ToolCall>(j).ok())
        .is_some_and(|c| c.is_subagent_spawn())
}

/// An entry's fields and parts, into its new map.
fn write_entry(map: &LoroMap, entry: &SessionMessageEntry) -> Result<(), DocError> {
    write_entry_scalar_fields(map, entry)?;
    let parts = map.insert_container("parts", LoroList::new())?;
    for part in &entry.parts {
        push_part(&parts, part)?;
    }
    Ok(())
}

/// A list a write puts a new map into: the entries, the commands, an
/// entry's parts, the queue.
pub(crate) trait MapList {
    fn insert_map(&self, at: usize) -> Result<LoroMap, LoroError>;
    fn map_at(&self, at: usize) -> Option<LoroMap>;
    fn delete_at(&self, at: usize) -> Result<(), LoroError>;
}

impl MapList for LoroList {
    fn insert_map(&self, at: usize) -> Result<LoroMap, LoroError> {
        self.insert_container(at, LoroMap::new())
    }
    fn map_at(&self, at: usize) -> Option<LoroMap> {
        match self.get(at) {
            Some(loro::ValueOrContainer::Container(loro::Container::Map(map))) => Some(map),
            _ => None,
        }
    }
    fn delete_at(&self, at: usize) -> Result<(), LoroError> {
        self.delete(at, 1)
    }
}

impl MapList for loro::LoroMovableList {
    fn insert_map(&self, at: usize) -> Result<LoroMap, LoroError> {
        self.insert_container(at, LoroMap::new())
    }
    fn map_at(&self, at: usize) -> Option<LoroMap> {
        match self.get(at) {
            Some(loro::ValueOrContainer::Container(loro::Container::Map(map))) => Some(map),
            _ => None,
        }
    }
    fn delete_at(&self, at: usize) -> Result<(), LoroError> {
        self.delete(at, 1)
    }
}

/// Insert a new map at `at` and `fill` it, whole or not at all. Loro has no
/// way to drop ops not yet committed, so when `fill` fails part-way the map
/// is deleted again: the push and the delete go out in one commit, and no
/// commit (this write's, the next one's, an export's) carries the map
/// half-built. The caller holds the change lock (no other write moves `at`
/// meanwhile) and does what can fail but the ops before the first one.
pub(crate) fn insert_whole<L: MapList>(
    list: &L,
    at: usize,
    fill: impl FnOnce(&LoroMap) -> Result<(), DocError>,
) -> Result<LoroMap, DocError> {
    let map = list.insert_map(at)?;
    let filled = fill(&map);
    #[cfg(test)]
    let filled = filled.and_then(|()| fail_point::check());
    if let Err(err) = filled {
        let ours = list.map_at(at).is_some_and(|there| {
            loro::ContainerTrait::id(&there) == loro::ContainerTrait::id(&map)
        });
        let undone = if ours { list.delete_at(at).map_err(DocError::from) } else {
            Err(DocError::Schema("the new map moved".into()))
        };
        if let Err(undo) = undone {
            tracing::warn!(error = %err, undo = %undo, "a half-built map couldn't be taken out again");
        }
        return Err(err);
    }
    Ok(map)
}

/// Tests only: make the `n`th `insert_whole` (from now, on this thread) to
/// finish filling its map fail anyway, after its ops: an error between a
/// write's first op and its commit, which no real input reaches on demand.
#[cfg(test)]
pub(crate) mod fail_point {
    use std::cell::Cell;

    thread_local! {
        static AFTER: Cell<Option<usize>> = const { Cell::new(None) };
    }

    pub(crate) fn fail_nth_fill(n: usize) {
        AFTER.set(Some(n));
    }

    pub(crate) fn clear() {
        AFTER.set(None);
    }

    pub(super) fn check() -> Result<(), super::DocError> {
        match AFTER.get() {
            Some(1) => {
                AFTER.set(None);
                Err(super::DocError::Schema("fail point".into()))
            }
            Some(n) => {
                AFTER.set(Some(n - 1));
                Ok(())
            }
            None => Ok(()),
        }
    }
}

fn write_entry_scalar_fields(map: &LoroMap, entry: &SessionMessageEntry) -> Result<(), DocError> {
    map.insert("id", entry.id.as_str())?;
    map.insert(
        "role",
        match entry.role {
            MessageRole::User => "user",
            MessageRole::Assistant => "assistant",
            MessageRole::System => "system",
        },
    )?;
    map.insert("createdAt", entry.created_at)?;
    map.insert("deviceId", entry.device_id.as_str())?;
    if let Some(status) = entry.status {
        map.insert("status", status_str(status))?;
    }
    if let Some(continuation_of) = &entry.continuation_of {
        map.insert("continuationOf", continuation_of.as_str())?;
    }
    if let Some(duration_ms) = entry.duration_ms {
        map.insert("durationMs", duration_ms)?;
    }
    if entry.by_agent {
        map.insert("byAgent", true)?;
    }
    Ok(())
}

fn status_str(status: MessageStatus) -> &'static str {
    match status {
        MessageStatus::Streaming => "streaming",
        MessageStatus::Complete => "complete",
        MessageStatus::Aborted => "aborted",
    }
}

/// Append one part map to a parts list, whole or not at all (see
/// [`insert_whole`]); text bodies become LoroText containers.
fn push_part(parts: &LoroList, part: &MessagePart) -> Result<(), DocError> {
    let doc_part = to_doc_part(part)?;
    insert_whole(parts, parts.len(), |map| write_doc_part(map, &doc_part))?;
    Ok(())
}

fn write_doc_part(map: &LoroMap, doc_part: &DocPartJson) -> Result<(), DocError> {
    map.insert("id", doc_part.id.as_str())?;
    map.insert("kind", doc_part.kind.as_str())?;
    if let Some(text) = &doc_part.text {
        let t = map.insert_container("text", LoroText::new())?;
        t.insert(0, text)?;
    }
    if let Some(reasoning) = &doc_part.reasoning {
        // LoroText like `text`: reasoning streams token by token, and
        // whole-value rewrites cost ~125x the oplog of a text append.
        let t = map.insert_container("reasoning", LoroText::new())?;
        t.insert(0, reasoning)?;
    }
    for (key, value) in [
        ("path", &doc_part.path),
        ("name", &doc_part.name),
        ("mimeType", &doc_part.mime_type),
    ] {
        if let Some(value) = value {
            map.insert(key, value.as_str())?;
        }
    }
    if let Some(call) = &doc_part.call {
        map.insert("call", loro_value_from_json(call))?;
    }
    if let Some(is_error) = doc_part.is_error {
        map.insert("isError", is_error)?;
    }
    if let Some(questions) = &doc_part.questions {
        map.insert("questions", loro_value_from_json(questions))?;
    }
    if let Some(resolved) = doc_part.resolved {
        map.insert("resolved", resolved)?;
    }
    if let Some(answers) = &doc_part.answers {
        map.insert("answers", loro_value_from_json(answers))?;
    }
    if let Some(message) = &doc_part.message {
        map.insert("message", message.as_str())?;
    }
    for (key, value) in [
        ("sourceChatId", &doc_part.source_chat_id),
        ("sourceTitle", &doc_part.source_title),
        ("fromProvider", &doc_part.from_provider),
        ("toProvider", &doc_part.to_provider),
        ("fromHarness", &doc_part.from_harness),
        ("toHarness", &doc_part.to_harness),
    ] {
        if let Some(value) = value {
            map.insert(key, value.as_str())?;
        }
    }
    if let Some(output) = &doc_part.output {
        map.insert("output", output.as_str())?;
    }
    if let Some(diff) = &doc_part.diff {
        map.insert("diff", loro_value_from_json(diff))?;
    }
    if let Some(output_ref) = &doc_part.output_ref {
        map.insert("outputRef", output_ref.as_str())?;
    }
    if let Some(output_bytes) = doc_part.output_bytes {
        map.insert("outputBytes", output_bytes as i64)?;
    }
    if let Some(diff_ref) = &doc_part.diff_ref {
        map.insert("diffRef", diff_ref.as_str())?;
    }
    if let Some(diff_stats) = &doc_part.diff_stats {
        map.insert("diffStats", loro_value_from_json(diff_stats))?;
    }
    if let Some(subagent_ref) = &doc_part.subagent_ref {
        map.insert("subagentRef", subagent_ref.as_str())?;
    }
    if let Some(subagent_status) = &doc_part.subagent_status {
        map.insert("subagentStatus", subagent_status.as_str())?;
    }
    if let Some(subagent_tail) = &doc_part.subagent_tail {
        map.insert("subagentTail", subagent_tail.as_str())?;
    }
    if let Some(preview_paths) = &doc_part.preview_paths {
        map.insert(
            "previewPaths",
            loro_value_from_json(&serde_json::Value::Array(
                preview_paths
                    .iter()
                    .cloned()
                    .map(serde_json::Value::String)
                    .collect(),
            )),
        )?;
    }
    if let Some(exit_code) = doc_part.exit_code {
        map.insert("exitCode", exit_code as i64)?;
    }
    if let Some(truncated) = doc_part.output_truncated {
        map.insert("outputTruncated", truncated)?;
    }
    if let Some(lines) = doc_part.output_lines {
        map.insert("outputLines", lines as i64)?;
    }
    if let Some(review) = &doc_part.review {
        map.insert("review", loro_value_from_json(review))?;
    }
    Ok(())
}

/// Decode ONE `messages` entry map's deep JSON value (same strict-then-salvage
/// policy as [`SessionDoc::read_entries`]). The per-entry seam for viewers
/// that keep an incremental transcript mirror: they re-decode only the entry
/// maps a commit touched instead of materializing the whole list.
pub fn decode_entry_json(v: serde_json::Value) -> Result<SessionMessageEntry, DocError> {
    entry_from_json(v)
}

fn entry_from_json(v: serde_json::Value) -> Result<SessionMessageEntry, DocError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct RawEntry {
        id: String,
        role: MessageRole,
        #[serde(default)]
        parts: Vec<DocPartJson>,
        created_at: i64,
        device_id: String,
        #[serde(default)]
        status: Option<MessageStatus>,
        #[serde(default)]
        continuation_of: Option<String>,
        #[serde(default)]
        duration_ms: Option<i64>,
        #[serde(default)]
        by_agent: bool,
    }
    // Deserialize by reference: the valid-entry path (all but a sliver of
    // reads) must not deep-clone the whole `Value` tree just to keep the
    // owned original around for `salvage_entry`.
    match <RawEntry as Deserialize>::deserialize(&v) {
        Ok(raw) => Ok(SessionMessageEntry {
            id: raw.id,
            role: raw.role,
            parts: raw.parts.into_iter().map(from_doc_part).collect(),
            created_at: raw.created_at,
            device_id: raw.device_id,
            status: raw.status,
            continuation_of: raw.continuation_of,
            duration_ms: raw.duration_ms,
            by_agent: raw.by_agent,
        }),
        // 2026-08-10 incident rule: a missing field must cost AT MOST what
        // the field carried — never the entry, never the transcript. Rooms
        // merge writes from every device and app version; one bad writer
        // (or one mangled export) blanking whole sessions for every reader
        // is exactly what tonight looked like.
        Err(strict_err) => salvage_entry(v, strict_err),
    }
}

/// Field-level salvage for entries the strict shape rejects. Missing
/// identity/attribution fields get deterministic stand-ins (content-hashed
/// id, so repeated reads and continuation joins stay stable); parts are
/// salvaged individually — a part missing `kind` is inferred from its
/// content shape, and only truly contentless parts are dropped.
fn salvage_entry(
    v: serde_json::Value,
    strict_err: serde_json::Error,
) -> Result<SessionMessageEntry, DocError> {
    let Some(obj) = v.as_object() else {
        return Err(DocError::Json(strict_err));
    };
    let stable_hash = {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        v.to_string().hash(&mut hasher);
        hasher.finish()
    };
    let str_field = |key: &str| obj.get(key).and_then(|x| x.as_str()).map(str::to_owned);
    let id = str_field("id").unwrap_or_else(|| format!("recovered-{stable_hash:016x}"));
    let role = obj
        .get("role")
        .and_then(|r| <MessageRole as Deserialize>::deserialize(r).ok())
        .unwrap_or(MessageRole::Assistant);
    let mut parts = Vec::new();
    let mut dropped_parts = 0usize;
    if let Some(raw_parts) = obj.get("parts").and_then(|p| p.as_array()) {
        for (ix, part) in raw_parts.iter().enumerate() {
            match <DocPartJson as Deserialize>::deserialize(part) {
                Ok(p) => parts.push(from_doc_part(p)),
                Err(_) => match salvage_part(part, &id, ix) {
                    Some(p) => parts.push(p),
                    None => dropped_parts += 1,
                },
            }
        }
    }
    tracing::warn!(
        entry = %id,
        error = %strict_err,
        salvaged_parts = parts.len(),
        dropped_parts,
        "transcript entry failed strict parse; salvaged"
    );
    Ok(SessionMessageEntry {
        id,
        role,
        parts,
        created_at: obj.get("createdAt").and_then(|x| x.as_i64()).unwrap_or(0),
        device_id: str_field("deviceId").unwrap_or_default(),
        status: obj
            .get("status")
            .and_then(|s| <MessageStatus as Deserialize>::deserialize(s).ok()),
        continuation_of: str_field("continuationOf"),
        duration_ms: obj.get("durationMs").and_then(|x| x.as_i64()),
        by_agent: obj.get("byAgent").and_then(|x| x.as_bool()).unwrap_or(false),
    })
}

/// Salvage one part whose strict `DocPartJson` parse failed: infer the kind
/// from the content shape (`text` → text part, parseable `call` → tool
/// part). `None` only when nothing renderable survives.
fn salvage_part(part: &serde_json::Value, entry_id: &str, ix: usize) -> Option<MessagePart> {
    let obj = part.as_object()?;
    let id = obj
        .get("id")
        .and_then(|x| x.as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{entry_id}#recovered-{ix}"));
    if obj.get("kind").and_then(|v| v.as_str()) == Some("image") {
        let field = |key| obj.get(key).and_then(|v| v.as_str()).map(str::to_owned);
        return Some(image_part(
            id,
            field("path"),
            field("name"),
            field("mimeType"),
        ));
    }
    if let Some(reasoning) = obj.get("reasoning").and_then(|x| x.as_str()) {
        return Some(MessagePart::Reasoning {
            id,
            text: reasoning.to_owned(),
        });
    }
    if let Some(text) = obj.get("text").and_then(|x| x.as_str()) {
        return Some(MessagePart::Text {
            id,
            text: text.to_owned(),
        });
    }
    if let Some(call) = obj
        .get("call")
        .and_then(|c| serde_json::from_value(c.clone()).ok())
    {
        return Some(MessagePart::Tool {
            id,
            call,
            is_error: obj
                .get("isError")
                .and_then(|x| x.as_bool())
                .unwrap_or(false),
            resolved: obj
                .get("resolved")
                .and_then(|x| x.as_bool())
                .unwrap_or(true),
            output: obj
                .get("output")
                .and_then(|x| x.as_str())
                .map(str::to_owned),
            diff: None,
            output_ref: None,
            output_bytes: None,
            diff_ref: None,
            diff_stats: None,
            subagent_ref: None,
            subagent_status: None,
            subagent_tail: None,
            preview_paths: obj
                .get("previewPaths")
                .and_then(|value| serde_json::from_value(value.clone()).ok())
                .unwrap_or_default(),
            exit_code: obj
                .get("exitCode")
                .and_then(|x| x.as_i64())
                .and_then(|x| i32::try_from(x).ok()),
            output_truncated: obj
                .get("outputTruncated")
                .and_then(|x| x.as_bool())
                .unwrap_or(false),
            output_lines: obj.get("outputLines").and_then(|x| x.as_u64()),
            review: obj
                .get("review")
                .and_then(|value| serde_json::from_value(value.clone()).ok()),
        });
    }
    if let Some(message) = obj.get("message").and_then(|x| x.as_str()) {
        return Some(MessagePart::Error {
            id,
            message: message.to_owned(),
        });
    }
    None
}

/// [`join_continuation_entries`] over shared entries: an entry without
/// continuations stays the same shared entry (nothing copied); a root that
/// has some is joined into a new one.
pub fn join_continuation_shared(
    entries: Vec<std::sync::Arc<SessionMessageEntry>>,
) -> Vec<std::sync::Arc<SessionMessageEntry>> {
    use std::sync::Arc;
    if !entries.iter().any(|e| e.continuation_of.is_some()) {
        return entries;
    }
    let mut out: Vec<Arc<SessionMessageEntry>> = Vec::with_capacity(entries.len());
    let mut root_index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for entry in entries {
        match &entry.continuation_of {
            Some(root_id) => {
                if let Some(&at) = root_index.get(root_id) {
                    let root = Arc::make_mut(&mut out[at]);
                    root.parts.extend(entry.parts.iter().cloned());
                    if entry.duration_ms.is_some() {
                        root.duration_ms = entry.duration_ms;
                    }
                } else {
                    // Orphan continuation — surface as its own entry rather than dropping.
                    out.push(entry);
                }
            }
            None => {
                root_index.insert(entry.id.clone(), out.len());
                out.push(entry);
            }
        }
    }
    out
}

/// Render-time continuation join at the entry level (`joinContinuations` in TS):
/// concatenate continuation entries' parts onto their root, in list order.
pub fn join_continuation_entries(entries: Vec<SessionMessageEntry>) -> Vec<SessionMessageEntry> {
    if !entries.iter().any(|e| e.continuation_of.is_some()) {
        return entries;
    }
    let mut out: Vec<SessionMessageEntry> = Vec::with_capacity(entries.len());
    let mut root_index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for entry in entries {
        match &entry.continuation_of {
            Some(root_id) => {
                if let Some(&at) = root_index.get(root_id) {
                    out[at].parts.extend(entry.parts);
                    if entry.duration_ms.is_some() {
                        out[at].duration_ms = entry.duration_ms;
                    }
                } else {
                    // Orphan continuation — surface as its own entry rather than dropping.
                    out.push(entry);
                }
            }
            None => {
                root_index.insert(entry.id.clone(), out.len());
                out.push(entry);
            }
        }
    }
    out
}

/// Incremental streaming writer for one assistant entry.
///
/// Port of zeron's `DocSegmentWriter` diff discipline: called with the *folded* parts of the
/// live segment (from `fold_event_into_parts`) at each commit tick, it diffs against what's in
/// the doc and writes only the delta:
/// - trailing text growth → `LoroText` append (RLE-merged),
/// - new parts → pushed,
/// - tool call refresh / resolution / input resolution → in-place map updates.
///
/// Invariant relied upon: the fold only ever APPENDS parts or grows the trailing text; earlier
/// text never mutates. Tool/input parts may update fields in place.
///
/// The entry is held by its map's container id, never its place in `messages`: an entry
/// inserted ahead of it while it streams (a provider-switch seam, a peer's concurrent insert
/// merged in front) moves it down the list, and a held index would then write this stream's
/// parts into whatever entry took its place.
pub struct SegmentWriter<'a> {
    doc: &'a SessionDoc,
    /// This entry's map in the `messages` list.
    entry: loro::ContainerID,
    /// Mirror of what we've written so far (part id → app part).
    written: Vec<MessagePart>,
    created_at: i64,
    /// What `durationMs` counts from: `created_at`, or an earlier moment the
    /// turn really began ([`Self::count_duration_from`]).
    duration_from: i64,
}

impl<'a> SegmentWriter<'a> {
    /// Begin a streaming assistant entry: pushes the entry with `status: streaming`, no parts.
    pub fn begin(
        doc: &'a SessionDoc,
        entry_id: &str,
        device_id: &str,
        created_at: i64,
    ) -> Result<Self, DocError> {
        let _change = doc.write_guard();
        let messages = doc.doc.get_list("messages");
        let entry = SessionMessageEntry {
            id: entry_id.into(),
            role: MessageRole::Assistant,
            parts: vec![],
            created_at,
            device_id: device_id.into(),
            status: Some(MessageStatus::Streaming),
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        };
        let map = insert_whole(&messages, messages.len(), |map| write_entry(map, &entry))?;
        doc.commit();
        Ok(Self {
            doc,
            entry: loro::ContainerTrait::id(&map),
            written: Vec::new(),
            created_at,
            duration_from: created_at,
        })
    }

    /// Count this entry's `durationMs` from `started_at` (ms) rather than its
    /// `createdAt` — never from a later moment. A Cloud machine's setup entry
    /// opens the turn of the message that brought the machine up, and that
    /// turn began at the send: starting the machine is part of the work.
    pub fn count_duration_from(&mut self, started_at: i64) {
        if started_at > 0 && started_at < self.duration_from {
            self.duration_from = started_at;
        }
    }

    /// Reattach to a streaming entry a prior [`Self::begin`] pushed on the
    /// same doc, with the caller-held mirror of what was already written —
    /// the seam that lets a sink hold `(entry, written)` between coalesced
    /// flushes instead of a doc-borrowing writer.
    pub fn resume(doc: &'a SessionDoc, entry: loro::ContainerID, written: Vec<MessagePart>) -> Self {
        let created_at = match live_map(doc, &entry).and_then(|map| map.get("createdAt")) {
            Some(loro::ValueOrContainer::Value(LoroValue::I64(ms))) => ms,
            _ => 0,
        };
        Self {
            doc,
            entry,
            written,
            created_at,
            duration_from: created_at,
        }
    }

    /// The state a later [`Self::resume`] needs.
    pub fn into_state(self) -> (loro::ContainerID, Vec<MessagePart>) {
        (self.entry, self.written)
    }

    fn entry_map(&self) -> Result<LoroMap, DocError> {
        live_map(self.doc, &self.entry)
            .ok_or_else(|| DocError::Schema("streaming entry map missing".into()))
    }

    fn parts_list(&self) -> Result<LoroList, DocError> {
        match self.entry_map()?.get("parts") {
            Some(loro::ValueOrContainer::Container(loro::Container::List(list))) => Ok(list),
            _ => Err(DocError::Schema(
                "streaming entry parts list missing".into(),
            )),
        }
    }

    /// Diff `folded` (the full folded segment so far) into the doc.
    pub fn sync(&mut self, folded: &[MessagePart]) -> Result<(), DocError> {
        // (The whole diff and its commit under the change lock: a reader
        // never sees a part pushed but not yet filled.)
        let doc = self.doc;
        let _change = doc.write_guard();
        let parts = self.parts_list()?;
        let mut dirty = false;

        // A harness retry rewinds the fold (`AgentEvent::AttemptReset`): the
        // parts it took back leave the doc too, or the abandoned attempt's
        // text would stay glued to the retried answer. From the first slot
        // that no longer holds the part written there (another part, or
        // text that is no longer a prefix of what it held), the doc's parts
        // are deleted and written afresh below.
        let keep = self
            .written
            .iter()
            .zip(folded)
            .take_while(|(written, part)| same_slot(written, part))
            .count();
        if keep < self.written.len() {
            let len = parts.len();
            if keep < len {
                parts.delete(keep, len - keep)?;
            }
            self.written.truncate(keep);
            dirty = true;
        }

        for (i, part) in folded.iter().enumerate() {
            match self.written.get(i) {
                None => {
                    push_part(&parts, part)?;
                    self.written.push(part.clone());
                    dirty = true;
                }
                Some(prev) if prev == part => {}
                Some(prev) => {
                    // Trailing growth of a text-bodied part appends into its
                    // LoroText container instead of rewriting the map value.
                    let grown = match (prev, part) {
                        (
                            MessagePart::Text { text: old, .. },
                            MessagePart::Text { text: new, .. },
                        ) if new.starts_with(old.as_str()) => Some(("text", old, new)),
                        (
                            MessagePart::Reasoning { text: old, .. },
                            MessagePart::Reasoning { text: new, .. },
                        ) if new.starts_with(old.as_str()) => Some(("reasoning", old, new)),
                        _ => None,
                    };
                    match grown {
                        Some((field, old, new)) => {
                            let delta = &new[old.len()..];
                            if !delta.is_empty() {
                                let part_map = part_map_at(&parts, i)?;
                                match part_map.get(field) {
                                    Some(loro::ValueOrContainer::Container(
                                        loro::Container::Text(t),
                                    )) => {
                                        let len = t.len_unicode();
                                        t.insert(len, delta)?;
                                    }
                                    _ => {
                                        return Err(DocError::Schema(format!(
                                            "{field} part missing LoroText"
                                        )));
                                    }
                                }
                                dirty = true;
                            }
                        }
                        None => {
                            // Field-level update (tool refresh/resolve, input resolve, or a
                            // non-append text rewrite, which the fold shouldn't produce —
                            // rewrite the part map fields defensively).
                            let part_map = part_map_at(&parts, i)?;
                            update_part_fields(&part_map, part)?;
                            dirty = true;
                        }
                    }
                    self.written[i] = part.clone();
                }
            }
        }

        if dirty {
            self.doc.commit();
        }
        Ok(())
    }

    /// Finish the stream: sync final parts, stamp a terminal status, and
    /// record how long the turn ran (`now - createdAt`).
    pub fn finish(mut self, folded: &[MessagePart], status: MessageStatus) -> Result<(), DocError> {
        let doc = self.doc;
        let _change = doc.write_guard();
        self.sync(folded)?;
        let map = self.entry_map()?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(self.created_at);
        // (The duration before the terminal status: a write that stops
        // between them leaves the entry streaming, not ended without it.)
        if self.duration_from > 0 {
            map.insert("durationMs", (now - self.duration_from).max(0))?;
        }
        map.insert("status", status_str(status))?;
        self.doc.commit();
        Ok(())
    }
}

/// The map `id` names in `doc`, unless it is gone (its entry deleted).
fn live_map(doc: &SessionDoc, id: &loro::ContainerID) -> Option<LoroMap> {
    match doc.doc.get_container(id.clone()) {
        Some(loro::Container::Map(map)) if !loro::ContainerTrait::is_deleted(&map) => Some(map),
        _ => None,
    }
}

/// Whether `next` is still the part `written` at its place, so the doc's
/// copy can be brought up to it in place: the same kind and id, and for
/// text-bodied parts, what was written is where its text begins.
fn same_slot(written: &MessagePart, next: &MessagePart) -> bool {
    if written.id() != next.id() || std::mem::discriminant(written) != std::mem::discriminant(next)
    {
        return false;
    }
    match (written, next) {
        (MessagePart::Text { text: old, .. }, MessagePart::Text { text: new, .. })
        | (MessagePart::Reasoning { text: old, .. }, MessagePart::Reasoning { text: new, .. }) => {
            new.starts_with(old.as_str())
        }
        _ => true,
    }
}

fn part_map_at(parts: &LoroList, index: usize) -> Result<LoroMap, DocError> {
    match parts.get(index) {
        Some(loro::ValueOrContainer::Container(loro::Container::Map(map))) => Ok(map),
        _ => Err(DocError::Schema(format!("part map missing at {index}"))),
    }
}

/// In-place field refresh for tool/input parts (and defensive text rewrite).
fn update_part_fields(map: &LoroMap, part: &MessagePart) -> Result<(), DocError> {
    let doc_part = to_doc_part(part)?;
    for (key, value) in [
        ("path", &doc_part.path),
        ("name", &doc_part.name),
        ("mimeType", &doc_part.mime_type),
    ] {
        if let Some(value) = value {
            map.insert(key, value.as_str())?;
        }
    }
    if let Some(call) = &doc_part.call {
        map.insert("call", loro_value_from_json(call))?;
    }
    if let Some(questions) = &doc_part.questions {
        map.insert("questions", loro_value_from_json(questions))?;
    }
    if let Some(answers) = &doc_part.answers {
        map.insert("answers", loro_value_from_json(answers))?;
    }
    if let Some(message) = &doc_part.message {
        map.insert("message", message.as_str())?;
    }
    if let Some(output) = &doc_part.output {
        map.insert("output", output.as_str())?;
    }
    if let Some(diff) = &doc_part.diff {
        map.insert("diff", loro_value_from_json(diff))?;
    }
    if let Some(output_ref) = &doc_part.output_ref {
        map.insert("outputRef", output_ref.as_str())?;
    }
    if let Some(output_bytes) = doc_part.output_bytes {
        map.insert("outputBytes", output_bytes as i64)?;
    }
    if let Some(diff_ref) = &doc_part.diff_ref {
        map.insert("diffRef", diff_ref.as_str())?;
    }
    if let Some(diff_stats) = &doc_part.diff_stats {
        map.insert("diffStats", loro_value_from_json(diff_stats))?;
    }
    if let Some(subagent_ref) = &doc_part.subagent_ref {
        map.insert("subagentRef", subagent_ref.as_str())?;
    }
    if let Some(subagent_status) = &doc_part.subagent_status {
        map.insert("subagentStatus", subagent_status.as_str())?;
    }
    if let Some(subagent_tail) = &doc_part.subagent_tail {
        map.insert("subagentTail", subagent_tail.as_str())?;
    }
    if let Some(preview_paths) = &doc_part.preview_paths {
        map.insert(
            "previewPaths",
            loro_value_from_json(&serde_json::Value::Array(
                preview_paths
                    .iter()
                    .cloned()
                    .map(serde_json::Value::String)
                    .collect(),
            )),
        )?;
    }
    if let Some(exit_code) = doc_part.exit_code {
        map.insert("exitCode", exit_code as i64)?;
    }
    if let Some(truncated) = doc_part.output_truncated {
        map.insert("outputTruncated", truncated)?;
    }
    if let Some(lines) = doc_part.output_lines {
        map.insert("outputLines", lines as i64)?;
    }
    if let Some(review) = &doc_part.review {
        map.insert("review", loro_value_from_json(review))?;
    }
    if let Some(text) = &doc_part.text {
        // Defensive path only — the fold never rewrites earlier text.
        if let Some(loro::ValueOrContainer::Container(loro::Container::Text(t))) = map.get("text") {
            t.update(text, Default::default())
                .map_err(|e| DocError::Schema(e.to_string()))?;
        }
    }
    if let Some(reasoning) = &doc_part.reasoning {
        // Same defensive rewrite for the reasoning body.
        if let Some(loro::ValueOrContainer::Container(loro::Container::Text(t))) =
            map.get("reasoning")
        {
            t.update(reasoning, Default::default())
                .map_err(|e| DocError::Schema(e.to_string()))?;
        }
    }
    // The flags last (a tool's result has come, an input is answered): a
    // write that stops before them leaves the part as it was, not settled
    // without its output or answers.
    if let Some(is_error) = doc_part.is_error {
        map.insert("isError", is_error)?;
    }
    if let Some(resolved) = doc_part.resolved {
        map.insert("resolved", resolved)?;
    }
    Ok(())
}

pub(crate) fn loro_value_from_json(v: &serde_json::Value) -> LoroValue {
    LoroValue::from(v.clone())
}

/// Tail sidecar shape (`SessionTail` in TS).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTail {
    pub chat_id: String,
    pub schema_version: u32,
    pub messages: Vec<SessionMessageEntry>,
    pub total_messages: usize,
    pub updated_at: i64,
}

/// Materialize the last-N joined messages (`materializeTail` in TS).
pub fn materialize_tail(
    doc: &SessionDoc,
    now: i64,
    tail_count: usize,
) -> Result<SessionTail, DocError> {
    let all = join_continuation_entries(doc.read_entries()?);
    let total = all.len();
    let start = total.saturating_sub(if tail_count == 0 {
        TAIL_MESSAGE_COUNT
    } else {
        tail_count
    });
    Ok(SessionTail {
        chat_id: doc.chat_id().unwrap_or_default(),
        schema_version: SESSION_SCHEMA_VERSION,
        messages: all[start..].to_vec(),
        total_messages: total,
        updated_at: now,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A read on one thread while another commits never mixes the new list
    /// with old cached contents: whenever the doc stood still around a
    /// cached read and a whole read, they're the same.
    ///
    /// The writer works in rounds and waits for the reader between them, so
    /// every round gives the reader a still moment to compare (no clock
    /// decides how many), while its reads during the next round's commits
    /// still land in the window the slow subscriber opens.
    #[test]
    fn cached_reads_stay_whole_while_another_thread_commits() {
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::{Arc, Barrier};
        const ROUNDS: u64 = 300;
        // A slow subscriber ahead of the doc's own: each change's events
        // reach the cache's observer only after the change already shows,
        // the window a reader on another thread can fall into.
        let loro = LoroDoc::new();
        let _slow = loro.subscribe_root(Arc::new(|_| std::thread::sleep(std::time::Duration::from_millis(3))));
        let doc = Arc::new(SessionDoc::from_doc(loro));
        let entry = |id: &str| SessionMessageEntry {
            id: id.into(),
            role: MessageRole::User,
            parts: vec![MessagePart::Text { id: format!("{id}-text"), text: "words".into() }],
            created_at: 1,
            device_id: "dev".into(),
            status: None,
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        };
        for i in 0..200 {
            doc.push_message(&entry(&format!("row-{i}"))).unwrap();
        }
        // The last round the writer finished; it then waits at `next`.
        let finished = Arc::new(AtomicU64::new(0));
        let next = Arc::new(Barrier::new(2));
        let writer = {
            let (doc, finished, next) = (doc.clone(), finished.clone(), next.clone());
            std::thread::spawn(move || {
                for n in 1..=ROUNDS {
                    // Earlier rows changed in place, and rows added.
                    let at = format!("row-{}", n % 200);
                    doc.append_error_part(&at, &format!("{at}-note-{n}"), "again").unwrap();
                    let status = if n % 2 == 0 { MessageStatus::Aborted } else { MessageStatus::Complete };
                    doc.set_message_status(&format!("row-{}", (n * 7) % 200), status).unwrap();
                    if n % 5 == 0 {
                        doc.push_message(&entry(&format!("new-{n}"))).unwrap();
                    }
                    finished.store(n, Ordering::Release);
                    next.wait();
                }
            })
        };
        // Comparisons while the writer was still committing: the ones in
        // the race (the rest check the doc at rest).
        let mut mid_round = 0;
        for n in 1..=ROUNDS {
            loop {
                // (Seen before the reads: the writer is waiting all through them.)
                let paused = finished.load(Ordering::Acquire) == n;
                // A writer that failed never finishes the round: its error,
                // not a reader spinning forever.
                if !paused && writer.is_finished() {
                    writer.join().expect("the writer failed");
                    panic!("the writer stopped before round {n}");
                }
                let before = doc.doc().state_frontiers();
                let cached = doc.read_entries().unwrap();
                let whole = doc.read_entries_whole().unwrap();
                if doc.doc().state_frontiers() == before {
                    assert_eq!(cached, whole, "a cached read mixed versions (round {n})");
                    if paused {
                        break;
                    }
                    mid_round += 1;
                } else {
                    assert!(!paused, "the doc changed while the writer waited (round {n})");
                }
            }
            next.wait();
        }
        writer.join().unwrap();
        eprintln!("{ROUNDS} rounds compared at rest, {mid_round} comparisons mid-round");
        assert_eq!(doc.read_entries().unwrap(), doc.read_entries_whole().unwrap());
    }

    /// While importing into one doc, a read of ANOTHER doc still sees its
    /// uncommitted changes (only the importing doc's pending check is
    /// skipped; this thread doesn't hold the other's lock).
    #[test]
    fn a_read_of_another_doc_during_an_import_still_checks_its_pending_changes() {
        use std::sync::{Arc, Mutex, OnceLock};
        let entry = |id: &str| SessionMessageEntry {
            id: id.into(),
            role: MessageRole::User,
            parts: vec![MessagePart::Text { id: format!("{id}-text"), text: "words".into() }],
            created_at: 1,
            device_id: "dev".into(),
            status: None,
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        };
        let b = Arc::new(SessionDoc::init("b").unwrap());
        for i in 0..5 {
            b.push_message(&entry(&format!("b-{i}"))).unwrap();
        }
        assert_eq!(b.read_entries().unwrap().len(), 5);
        // B changed, not yet committed: shows in a whole read.
        let row = b.doc().get_list("messages").get(2).unwrap().into_container().unwrap().into_map().unwrap();
        row.insert("status", "aborted").unwrap();
        assert!(b.doc().get_pending_txn_len() > 0);
        // A read of B from inside an import's events into A.
        let seen: Arc<Mutex<Option<bool>>> = Arc::default();
        let target: Arc<OnceLock<Arc<SessionDoc>>> = Arc::default();
        let a_raw = LoroDoc::new();
        let _probe = {
            let (seen, target) = (seen.clone(), target.clone());
            a_raw.subscribe_root(Arc::new(move |event| {
                if event.triggered_by == loro::EventTriggerKind::Import
                    && let Some(b) = target.get()
                {
                    let cached = b.read_entries().unwrap();
                    *seen.lock().unwrap() = Some(cached == b.read_entries_whole().unwrap());
                }
            }))
        };
        let a = SessionDoc::from_doc(a_raw);
        let _ = target.set(b.clone());
        let other = SessionDoc::init("a").unwrap();
        other.push_message(&entry("a-0")).unwrap();
        a.import(&other.export_snapshot().unwrap()).unwrap();
        assert_eq!(*seen.lock().unwrap(), Some(true), "B's uncommitted change was read");
        b.commit();
        assert_eq!(b.read_entries().unwrap(), b.read_entries_whole().unwrap());
    }

    /// A local commit on one thread overlapping an import on another (the
    /// harness writing while the room delivers). Loro delivers a local
    /// commit's events after releasing its own lock, so an import can land
    /// while they're on their way: its rows already show, its events come
    /// later. A read in that gap must not trust the cache. Made to happen:
    /// a subscriber ahead of the cache's own starts the import while the
    /// commit's events are delivered, and reads when the import's events
    /// start (before the cache has heard of it).
    #[test]
    fn a_read_between_an_overlapping_import_and_its_events_is_whole() {
        use std::sync::{Arc, Mutex, OnceLock};
        let entry = |id: &str| SessionMessageEntry {
            id: id.into(),
            role: MessageRole::User,
            parts: vec![MessagePart::Text { id: format!("{id}-text"), text: "words".into() }],
            created_at: 1,
            device_id: "dev".into(),
            status: None,
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        };
        let shared: Arc<OnceLock<Arc<SessionDoc>>> = Arc::default();
        let update: Arc<Mutex<Option<Vec<u8>>>> = Arc::default();
        let importer: Arc<Mutex<Option<std::thread::JoinHandle<()>>>> = Arc::default();
        let seen: Arc<Mutex<Vec<bool>>> = Arc::default();
        let reader: Arc<Mutex<Option<std::thread::JoinHandle<()>>>> = Arc::default();
        let loro = LoroDoc::new();
        let _probe = {
            let (shared, update, importer, seen, reader) =
                (shared.clone(), update.clone(), importer.clone(), seen.clone(), reader.clone());
            loro.subscribe_root(Arc::new(move |event| {
                let Some(doc) = shared.get() else { return };
                match event.triggered_by {
                    loro::EventTriggerKind::Local => {
                        if let Some(bytes) = update.lock().unwrap().take() {
                            let doc = doc.clone();
                            *importer.lock().unwrap() =
                                Some(std::thread::spawn(move || drop(doc.import(&bytes).unwrap())));
                            // (Time for the import to land, if it can.)
                            std::thread::sleep(std::time::Duration::from_millis(20));
                        }
                    }
                    loro::EventTriggerKind::Import => {
                        // A reader on another thread, in the gap: the
                        // import shows, its events aren't through yet.
                        let (doc, seen) = (doc.clone(), seen.clone());
                        *reader.lock().unwrap() = Some(std::thread::spawn(move || {
                            let cached = doc.read_entries().unwrap();
                            seen.lock().unwrap().push(cached == doc.read_entries_whole().unwrap());
                        }));
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    _ => {}
                }
            }))
        };
        let doc = Arc::new(SessionDoc::from_doc(loro));
        for i in 0..20 {
            doc.push_message(&entry(&format!("row-{i}"))).unwrap();
        }
        // Another device's edit to an earlier row, as the room brings it.
        let remote = SessionDoc::from_doc(LoroDoc::new());
        remote.doc().set_peer_id(7).unwrap();
        remote.import(&doc.export_snapshot().unwrap()).unwrap();
        let before = remote.doc().oplog_vv();
        remote.append_error_part("row-3", "row-3-remote", "from afar").unwrap();
        *update.lock().unwrap() = Some(remote.doc().export(ExportMode::updates(&before)).unwrap());
        assert_eq!(doc.read_entries().unwrap().len(), 20);
        let _ = shared.set(doc.clone());
        // The local commit, during whose events the import comes.
        doc.set_message_status("row-11", MessageStatus::Aborted).unwrap();
        importer.lock().unwrap().take().unwrap().join().unwrap();
        reader.lock().unwrap().take().unwrap().join().unwrap();
        assert_eq!(*seen.lock().unwrap(), vec![true], "the read in the gap was whole");
        assert_eq!(doc.read_entries().unwrap(), doc.read_entries_whole().unwrap());
    }

    /// The doc's own cached reads never go stale, however the doc moves:
    /// undo, revert, checkout and back, a fork, queue changes, and two
    /// devices editing the same earlier entry at once, each importing the
    /// other's. Checked against a whole read after every step.
    #[test]
    fn cached_reads_follow_undo_revert_checkout_fork_and_concurrent_edits() {
        use crate::queue::QueuedMessage;
        let same = |doc: &SessionDoc, what: &str| {
            assert_eq!(doc.read_entries().unwrap(), doc.read_entries_whole().unwrap(), "entries, after {what}");
            assert_eq!(doc.read_commands().unwrap(), doc.read_commands_whole().unwrap(), "commands, after {what}");
            // The entry index keeps its own trust state: it follows too.
            eprintln!("entry index, after {what}");
            super::entry_index_tests::agrees(doc, &["undone", "reverted", "from-b", "row-4"]);
        };
        let entry = |id: &str, words: &str| SessionMessageEntry {
            id: id.into(),
            role: MessageRole::User,
            parts: vec![MessagePart::Text { id: format!("{id}-text"), text: words.into() }],
            created_at: 1,
            device_id: "dev".into(),
            status: None,
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        };
        let a = SessionDoc::init("moves").unwrap();
        for i in 0..20 {
            a.push_message(&entry(&format!("row-{i}"), "words")).unwrap();
        }
        same(&a, "first rows");

        // Queue rows come and go; the transcript stays as it was.
        let row = |id: &str| QueuedMessage {
            id: id.into(),
            text: "later".into(),
            attachments: Vec::new(),
            hold_for_turn_end: false,
            issued_by: "dev".into(),
            issued_at: 1,
            edited_at: None,
            delivery_gate: None,
            by_agent: false,
        };
        a.push_queued(&row("q1")).unwrap();
        a.set_queued_text("q1", "later, edited", 2).unwrap();
        same(&a, "queue changes");
        a.remove_queued("q1").unwrap();
        same(&a, "queue row removed");

        // Undo: an earlier entry's change, then a new entry, undone.
        let mut undo = loro::UndoManager::new(a.doc());
        a.append_error_part("row-4", "row-4-note", "stopped").unwrap();
        same(&a, "earlier entry changed");
        a.push_message(&entry("undone", "soon gone")).unwrap();
        same(&a, "pushed");
        undo.undo().unwrap();
        same(&a, "undo of the push");
        undo.undo().unwrap();
        same(&a, "undo of the earlier change");
        undo.redo().unwrap();
        same(&a, "redo");
        // A change to what the entry index holds (an entry's role), undone.
        let row = |doc: &SessionDoc, at: usize| match doc.doc().get_list("messages").get(at) {
            Some(loro::ValueOrContainer::Container(loro::Container::Map(map))) => map,
            _ => panic!("entry {at} is a map"),
        };
        row(&a, 19).insert("role", "assistant").unwrap();
        a.commit();
        same(&a, "a role changed");
        undo.undo().unwrap();
        same(&a, "undo of the role change");

        // Revert to an earlier version, as a new change.
        let before = a.doc().state_frontiers();
        a.set_message_status("row-2", MessageStatus::Aborted).unwrap();
        row(&a, 18).insert("role", "system").unwrap();
        a.commit();
        a.push_message(&entry("reverted", "soon gone")).unwrap();
        same(&a, "before revert");
        a.doc().revert_to(&before).unwrap();
        same(&a, "revert");

        // Checkout to the past and back.
        let now = a.doc().state_frontiers();
        a.doc().checkout(&before).unwrap();
        same(&a, "checkout");
        a.doc().try_checkout_to_latest().unwrap();
        assert_eq!(a.doc().state_frontiers(), now);
        same(&a, "back to latest");

        // A fork reads as its source.
        let fork = SessionDoc::from_doc(a.doc().fork());
        assert_eq!(fork.read_entries().unwrap(), a.read_entries().unwrap());
        same(&fork, "fork");

        // Two devices edit the same earlier entry at once, each importing
        // the other's; both read as whole, and the same.
        let b = SessionDoc::from_doc(LoroDoc::new());
        b.doc().import(&a.export_snapshot().unwrap()).unwrap();
        same(&b, "b joined");
        let (va, vb) = (a.doc().oplog_vv(), b.doc().oplog_vv());
        a.append_error_part("row-9", "row-9-a", "from a").unwrap();
        a.set_message_status("row-9", MessageStatus::Complete).unwrap();
        b.append_error_part("row-9", "row-9-b", "from b").unwrap();
        b.set_message_status("row-9", MessageStatus::Aborted).unwrap();
        b.push_message(&entry("from-b", "b's")).unwrap();
        same(&a, "a's edit");
        same(&b, "b's edit");
        let to_b = a.doc().export(ExportMode::updates(&vb)).unwrap();
        let to_a = b.doc().export(ExportMode::updates(&va)).unwrap();
        b.doc().import(&to_b).unwrap();
        a.doc().import(&to_a).unwrap();
        same(&a, "a imported b");
        same(&b, "b imported a");
        assert_eq!(a.read_entries().unwrap(), b.read_entries().unwrap());
    }

    /// Every kind of transcript change, local or imported, reads the same
    /// through the entry cache as whole, and re-reads only what it touched.
    #[test]
    fn cached_entries_match_a_whole_read_and_read_only_what_changed() {
        use std::sync::{Arc, Mutex};
        let doc = SessionDoc::init("cached").unwrap();
        let changes = Arc::new(Mutex::new(EntryChanges::all()));
        let observed = changes.clone();
        let events_doc = doc.doc().clone();
        let _sub = doc.doc().subscribe_root(Arc::new(move |event| {
            let mut seen = observed.lock().unwrap();
            seen.observe(&event);
            seen.at = Some(events_doc.state_frontiers());
        }));
        let mut cache = EntryCache::default();
        let mut check = |doc: &SessionDoc, what: &str| -> usize {
            let before = cache.reads;
            let changed = std::mem::take(&mut *changes.lock().unwrap());
            let cached: Vec<_> =
                doc.read_entries_cached(&mut cache, changed).into_iter().map(|e| (*e).clone()).collect();
            let whole = doc.read_entries_whole().unwrap();
            assert_eq!(cached, whole, "after {what}");
            assert_eq!(doc.read_commands().unwrap(), doc.read_commands_whole().unwrap(), "commands, after {what}");
            assert_eq!(doc.read_entries().unwrap(), whole, "the doc's own cache, after {what}");
            let joined: Vec<_> = join_continuation_shared(doc.read_entries_shared().unwrap())
                .into_iter()
                .map(|e| (*e).clone())
                .collect();
            assert_eq!(joined, join_continuation_entries(whole.clone()), "joined, after {what}");
            cache.reads - before
        };
        let entry = |id: &str, continuation_of: Option<&str>| SessionMessageEntry {
            id: id.into(),
            role: MessageRole::User,
            parts: vec![MessagePart::Text { id: format!("{id}-text"), text: format!("{id} words") }],
            created_at: 1,
            device_id: "dev".into(),
            status: None,
            continuation_of: continuation_of.map(Into::into),
            duration_ms: None,
            by_agent: false,
        };
        for i in 0..50 {
            doc.push_message(&entry(&format!("row-{i}"), None)).unwrap();
        }
        assert_eq!(check(&doc, "first read"), 50);
        assert_eq!(check(&doc, "nothing"), 0);

        // A reply streaming: text growing, a tool call, then finished.
        let mut writer = SegmentWriter::begin(&doc, "reply", "dev", 2).unwrap();
        assert_eq!(check(&doc, "reply begun"), 1);
        let mut folded = vec![MessagePart::Text { id: "t".into(), text: "Hel".into() }];
        writer.sync(&folded).unwrap();
        assert_eq!(check(&doc, "first words"), 1);
        folded[0] = MessagePart::Text { id: "t".into(), text: "Hello there".into() };
        writer.sync(&folded).unwrap();
        assert_eq!(check(&doc, "more words"), 1);
        writer.finish(&folded, MessageStatus::Complete).unwrap();
        assert_eq!(check(&doc, "reply finished"), 1);

        // A continuation, a row put before the last, and an old row changed.
        doc.push_message(&entry("reply-2", Some("reply"))).unwrap();
        assert_eq!(check(&doc, "continuation"), 1);
        doc.push_message(&entry("reply-3", Some("reply"))).unwrap();
        assert_eq!(check(&doc, "second continuation"), 1);
        doc.insert_message_before_last(1, &entry("steer", None)).unwrap();
        assert_eq!(check(&doc, "insert before last"), 1);
        doc.append_error_part("row-3", "row-3-note", "stopped").unwrap();
        assert_eq!(check(&doc, "old row changed"), 1);
        doc.set_message_status("row-7", MessageStatus::Aborted).unwrap();
        assert_eq!(check(&doc, "old row status"), 1);

        // Another device's edits, imported: one old row, one new.
        let other = SessionDoc::from_doc(LoroDoc::new());
        other.doc().import(&doc.export_snapshot().unwrap()).unwrap();
        let version = doc.doc().oplog_vv();
        other.append_error_part("row-10", "row-10-note", "elsewhere").unwrap();
        other.push_message(&entry("remote", None)).unwrap();
        doc.doc()
            .import(&other.doc().export(ExportMode::updates(&version)).unwrap())
            .unwrap();
        assert_eq!(check(&doc, "import"), 2);

        // Commands queued and settled: the ledger's cache follows them.
        use crate::commands::{SessionCommandPayload, SessionCommandStatus};
        for n in 0..3 {
            doc.queue_command(&SessionCommandEntry {
                id: format!("c{n}"),
                payload: SessionCommandPayload::Steer { prompt: "focus".into(), prompt_prefix: None, message_id: None, only_if_running: false, keep_if_orphaned: false, non_preemptive: false, attachments: Vec::new() },
                issued_by: "dev".into(),
                issued_at: n,
                based_on: None,
                expires_at: None,
                status: SessionCommandStatus::Pending,
                resolution: None,
                by_agent: false,
            })
            .unwrap();
            assert_eq!(check(&doc, "a command"), 0);
        }
        doc.set_command_status("c1", SessionCommandStatus::Applied, Some("done")).unwrap();
        assert_eq!(check(&doc, "a command settled"), 0);

        // A row removed.
        doc.doc().get_list("messages").delete(5, 1).unwrap();
        doc.doc().commit();
        assert_eq!(check(&doc, "removal"), 0);
        assert_eq!(check(&doc, "nothing again"), 0);
    }
    use crate::parts::fold_event_into_parts;

    #[test]
    fn fork_seam_round_trips_through_the_doc() {
        let doc = SessionDoc::init("fork").unwrap();
        let seam = MessagePart::Fork {
            id: "fork:side".into(),
            source_chat_id: "main".into(),
            source_title: "Main conversation".into(),
        };
        doc.push_message(&SessionMessageEntry {
            duration_ms: None,
            id: "fork:side".into(),
            role: MessageRole::System,
            parts: vec![seam.clone()],
            created_at: 1,
            device_id: "dev".into(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
            by_agent: false,
        })
        .unwrap();
        let entries = doc.read_entries().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].role, MessageRole::System);
        assert_eq!(entries[0].parts, vec![seam]);
    }

    #[test]
    fn who_sent_a_message_is_kept_beside_the_transcript_never_in_it() {
        let doc = SessionDoc::init("sent").unwrap();
        assert!(doc.sent_by().is_empty());
        let by = serde_json::json!({ "plugin": "relay", "name": "Relay", "kind": "run", "at": 1 });
        doc.mark_sent_by("m1", by.clone()).unwrap();
        assert_eq!(doc.sent_by().get("m1"), Some(&by));
        assert!(doc.read_entries().unwrap().is_empty(), "no entry of its own");
        // Kept to the newest SENT_BY_KEPT.
        for i in 0..(SENT_BY_KEPT + 5) {
            doc.mark_sent_by(&format!("n{i}"), serde_json::json!({ "plugin": "relay", "at": 10 + i })).unwrap();
        }
        let all = doc.sent_by();
        assert_eq!(all.len(), SENT_BY_KEPT);
        assert!(!all.contains_key("m1") && all.contains_key(&format!("n{}", SENT_BY_KEPT + 4)));
    }

    #[test]
    fn provider_switch_seam_round_trips_and_flags_the_doc() {
        let doc = SessionDoc::init("switch").unwrap();
        assert!(!doc.provider_switched());
        let seam = MessagePart::Switch {
            id: "switch:1".into(),
            from: "Claude Code".into(),
            to: "Codex".into(),
            from_harness: Some("claude-code".into()),
            to_harness: Some("codex".into()),
        };
        doc.push_message(&SessionMessageEntry {
            duration_ms: None,
            id: "switch:1".into(),
            role: MessageRole::System,
            parts: vec![seam.clone()],
            created_at: 1,
            device_id: "dev".into(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
            by_agent: false,
        })
        .unwrap();
        doc.mark_provider_switched().unwrap();
        assert_eq!(doc.read_entries().unwrap()[0].parts, vec![seam]);
        assert!(doc.provider_switched());
    }
    use zeron_proto::{AgentEvent, ToolCall};

    #[test]
    fn opening_tail_bounds_parts_and_preserves_continuation_ids() {
        let doc = SessionDoc::init("whale").unwrap();
        for segment in 0..4 {
            doc.push_message(&SessionMessageEntry {
                id: format!("segment-{segment}"),
                role: MessageRole::Assistant,
                parts: (0..100)
                    .map(|part| MessagePart::Text {
                        id: format!("part-{}", segment * 100 + part),
                        text: "body".into(),
                    })
                    .collect(),
                created_at: segment,
                device_id: "device".into(),
                status: Some(MessageStatus::Complete),
                continuation_of: (segment > 0).then(|| "segment-0".into()),
                duration_ms: None,
                by_agent: false,
            })
            .unwrap();
        }
        let before = doc.export_snapshot().unwrap();
        let tail = doc.read_opening_tail(128).unwrap();
        assert_eq!(tail.len(), 1);
        assert_eq!(tail[0].id, "segment-0");
        assert_eq!(tail[0].parts.len(), 128);
        assert_eq!(tail[0].parts[0].id(), "part-272");
        assert_eq!(tail[0].parts.last().unwrap().id(), "part-399");
        assert_eq!(
            doc.read_opening_tail(1000).unwrap(),
            join_continuation_entries(doc.read_entries().unwrap())
        );
        assert!(doc.read_opening_tail(0).unwrap().is_empty());
        assert_eq!(
            before,
            doc.export_snapshot().unwrap(),
            "preview never mutates storage"
        );
    }

    #[test]
    fn generated_image_persists_updates_and_salvages() {
        let doc = SessionDoc::init("images").unwrap();
        let mut writer = SegmentWriter::begin(&doc, "a", "owner", 1).unwrap();
        let mut parts = vec![];
        let event = AgentEvent::GeneratedImage {
            id: "i:image".into(),
            path: "/uploads/a.png".into(),
            name: "generated.png".into(),
            mime_type: "image/png".into(),
        };
        fold_event_into_parts(&mut parts, &event);
        writer.sync(&parts).unwrap();
        if let MessagePart::Image { path, .. } = &mut parts[0] {
            *path = "/uploads/b.png".into();
        }
        writer.sync(&parts).unwrap();
        assert_eq!(doc.read_entries().unwrap()[0].parts, parts);
        let imported = LoroDoc::new();
        imported.import(&doc.export_snapshot().unwrap()).unwrap();
        let loaded = SessionDoc::from_doc(imported);
        assert_eq!(loaded.read_entries().unwrap()[0].parts, parts);
        let valid = serde_json::json!({"kind":"image", "id":"i", "path":"/uploads/i.png", "name":"i.png", "mimeType":"image/png", "isError":42});
        assert!(matches!(
            salvage_part(&valid, "a", 0),
            Some(MessagePart::Image { .. })
        ));
        for bad in [
            serde_json::json!({"kind":"image", "id":"i"}),
            serde_json::json!({"kind":"image", "id":"i", "path":"/x", "name":"x", "mimeType":"image/svg+xml"}),
        ] {
            assert!(matches!(
                from_doc_part(serde_json::from_value(bad.clone()).unwrap()),
                MessagePart::Error { .. }
            ));
            assert!(matches!(
                salvage_part(&bad, "a", 0),
                Some(MessagePart::Error { .. })
            ));
        }
    }

    #[test]
    fn visual_round_trips_and_degrades_without_a_path() {
        let doc = SessionDoc::init("visuals").unwrap();
        let mut writer = SegmentWriter::begin(&doc, "a", "owner", 1).unwrap();
        let mut parts = vec![];
        fold_event_into_parts(
            &mut parts,
            &AgentEvent::Visual {
                id: "v:1".into(),
                path: "/uploads/v-1-visual.luau".into(),
                title: "Latency by region".into(),
            },
        );
        writer.sync(&parts).unwrap();
        let imported = LoroDoc::new();
        imported.import(&doc.export_snapshot().unwrap()).unwrap();
        let loaded = SessionDoc::from_doc(imported);
        assert_eq!(loaded.read_entries().unwrap()[0].parts, parts);
        assert!(matches!(
            from_doc_part(
                serde_json::from_value(serde_json::json!({"kind":"visual", "id":"v", "name":"t"}))
                    .unwrap()
            ),
            MessagePart::Error { .. }
        ));
        assert!(matches!(
            from_doc_part(
                serde_json::from_value(serde_json::json!({"kind":"visual", "id":"v", "path":"/p"}))
                    .unwrap()
            ),
            MessagePart::Visual { .. }
        ));
    }

    fn reply_text(id: &str, text: &str) -> MessagePart {
        MessagePart::Text { id: id.into(), text: text.into() }
    }

    fn parts_of(doc: &SessionDoc, id: &str) -> Vec<MessagePart> {
        doc.read_entries_whole()
            .unwrap()
            .into_iter()
            .find(|e| e.id == id)
            .unwrap_or_else(|| panic!("no entry {id}"))
            .parts
    }

    /// An entry inserted ahead of a streaming one (a provider-switch seam
    /// before the unanswered message) moves it down the list. The writer,
    /// live and resumed from its held state, still writes into its own
    /// entry, and the inserted entries keep strictly their own parts.
    #[test]
    fn an_entry_inserted_ahead_of_a_streaming_one_keeps_its_own_parts() {
        let doc = SessionDoc::init("seam-race").unwrap();
        doc.push_message(&user_entry("u1", "question")).unwrap();
        // Begun 5 s ago, so the resumed writer's `durationMs` shows whose
        // `createdAt` it read (every other entry's is 1).
        let began = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
            - 5_000;
        let mut writer = SegmentWriter::begin(&doc, "a1", "dev", began).unwrap();
        let mut folded = vec![reply_text("p1", "hello")];
        writer.sync(&folded).unwrap();

        doc.insert_message_before_last(1, &user_entry("seam1", "switched")).unwrap();
        folded = vec![reply_text("p1", "hello world")];
        writer.sync(&folded).unwrap();

        // Across a coalesced flush, as `SubagentSink` holds it.
        let (entry, written) = writer.into_state();
        doc.insert_message_before_last(1, &user_entry("seam2", "again")).unwrap();
        let mut writer = SegmentWriter::resume(&doc, entry, written);
        folded.push(reply_text("p2", "more"));
        writer.sync(&folded).unwrap();
        writer.finish(&folded, MessageStatus::Complete).unwrap();

        let entries = doc.read_entries_whole().unwrap();
        let ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["u1", "seam1", "seam2", "a1"]);
        assert_eq!(parts_of(&doc, "u1"), user_entry("u1", "question").parts);
        assert_eq!(parts_of(&doc, "seam1"), user_entry("seam1", "switched").parts);
        assert_eq!(parts_of(&doc, "seam2"), user_entry("seam2", "again").parts);
        assert_eq!(parts_of(&doc, "a1"), folded);
        for e in &entries {
            assert_eq!(e.status, Some(MessageStatus::Complete), "{}", e.id);
        }
        assert_eq!(entries[3].created_at, began);
        let ran = entries[3].duration_ms.expect("finish stamps durationMs");
        assert!((5_000..60_000).contains(&ran), "resume read its own createdAt: ran {ran} ms");
    }

    /// A peer's insert, concurrent with the stream, merged in ahead of the
    /// local streaming entry: the stream's later writes stay in its entry
    /// and both devices converge on the same transcript.
    #[test]
    fn a_peer_insert_merged_ahead_of_a_streaming_entry_keeps_its_own_parts() {
        let doc = SessionDoc::init("peer-race").unwrap();
        doc.push_message(&user_entry("u1", "question")).unwrap();
        let mut writer = SegmentWriter::begin(&doc, "a1", "dev", 1).unwrap();
        let mut folded = vec![reply_text("p1", "hello")];
        writer.sync(&folded).unwrap();

        let remote = SessionDoc::from_doc(LoroDoc::new());
        remote.doc().set_peer_id(7).unwrap();
        remote.import(&doc.export_snapshot().unwrap()).unwrap();
        let before = remote.doc().oplog_vv();
        remote.insert_message_before_last(1, &user_entry("peer", "from afar")).unwrap();

        // The stream moves on locally before the peer's insert arrives.
        folded = vec![reply_text("p1", "hello world")];
        writer.sync(&folded).unwrap();
        doc.import(&remote.doc().export(ExportMode::updates(&before)).unwrap()).unwrap();
        folded.push(reply_text("p2", "more"));
        writer.sync(&folded).unwrap();
        writer.finish(&folded, MessageStatus::Complete).unwrap();

        let ids: Vec<String> = doc.read_entries_whole().unwrap().into_iter().map(|e| e.id).collect();
        assert_eq!(ids, ["u1", "peer", "a1"]);
        assert_eq!(parts_of(&doc, "peer"), user_entry("peer", "from afar").parts);
        assert_eq!(parts_of(&doc, "a1"), folded);
        remote.import(&doc.export_snapshot().unwrap()).unwrap();
        assert_eq!(remote.read_entries_whole().unwrap(), doc.read_entries_whole().unwrap());
    }

    /// A streaming entry deleted under the writer fails its next write
    /// rather than writing into the entry that took its place.
    #[test]
    fn a_deleted_streaming_entry_fails_soft() {
        let doc = SessionDoc::init("gone").unwrap();
        let mut writer = SegmentWriter::begin(&doc, "a1", "dev", 1).unwrap();
        writer.sync(&[reply_text("p1", "hello")]).unwrap();
        doc.doc().get_list("messages").delete(0, 1).unwrap();
        doc.commit();
        doc.push_message(&user_entry("u2", "next")).unwrap();
        assert!(writer.sync(&[reply_text("p1", "hello world")]).is_err());

        // Resumed on the dead id: no `createdAt` to read, and `finish` fails
        // before it stamps anything.
        let (entry, written) = writer.into_state();
        let writer = SegmentWriter::resume(&doc, entry, written);
        assert_eq!(writer.created_at, 0);
        assert!(writer.finish(&[reply_text("p1", "hello world")], MessageStatus::Aborted).is_err());

        let u2 = doc.read_entries_whole().unwrap().into_iter().find(|e| e.id == "u2").unwrap();
        assert_eq!(u2, user_entry("u2", "next"), "u2 untouched: parts, status, no durationMs");
    }

    fn user_entry(id: &str, text: &str) -> SessionMessageEntry {
        SessionMessageEntry {
            id: id.into(),
            role: MessageRole::User,
            parts: vec![MessagePart::Text {
                id: "t0".into(),
                text: text.into(),
            }],
            created_at: 1,
            device_id: "dev-a".into(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        }
    }

    #[test]
    fn round_trips_message_entries() {
        let doc = SessionDoc::init("chat-1").unwrap();
        doc.push_message(&user_entry("m1", "hello")).unwrap();
        let entries = doc.read_entries().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, "m1");
        assert_eq!(
            entries[0].parts,
            vec![MessagePart::Text {
                id: "t0".into(),
                text: "hello".into()
            }]
        );
        assert_eq!(doc.chat_id().as_deref(), Some("chat-1"));
    }

    #[test]
    fn a_turn_counts_its_duration_from_when_it_really_began() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let doc = SessionDoc::init("c1").unwrap();
        // The entry opens 5s ago; its turn began a minute ago (the send that
        // had to wait for a Cloud machine). A later moment never shortens it.
        let mut w = SegmentWriter::begin(&doc, "e1", "dev", now - 5_000).unwrap();
        w.count_duration_from(now - 60_000);
        w.count_duration_from(now - 1_000);
        w.finish(&[], MessageStatus::Complete).unwrap();
        let entry = &doc.read_entries().unwrap()[0];
        assert_eq!(entry.created_at, now - 5_000, "the entry's own time is kept");
        let duration = entry.duration_ms.unwrap();
        assert!((60_000..65_000).contains(&duration), "{duration}");
    }

    #[test]
    fn todo_status_survives_the_doc_and_refreshes_in_place() {
        use zeron_proto::{TodoItem, TodoStatus};
        let todo = |items: Vec<TodoItem>| MessagePart::Tool {
            // The ACP/Codex plan reuses one id for every update.
            id: zeron_proto::LIVE_PLAN_TOOL_ID.into(),
            call: ToolCall::Todo { items },
            is_error: false,
            resolved: true,
            output: None,
            diff: None,
            output_ref: None,
            output_bytes: None,
            diff_ref: None,
            diff_stats: None,
            subagent_ref: None,
            subagent_status: None,
            subagent_tail: None,
            preview_paths: Vec::new(),
            exit_code: None,
            output_truncated: false,
            output_lines: None,
            review: None,
        };
        let doc = SessionDoc::init("c1").unwrap();
        let mut w = SegmentWriter::begin(&doc, "e1", "dev", 1).unwrap();
        let first = todo(vec![
            TodoItem::new("read", TodoStatus::InProgress),
            TodoItem::new("fix", TodoStatus::Pending),
        ]);
        w.sync(std::slice::from_ref(&first)).unwrap();
        assert_eq!(doc.read_entries().unwrap()[0].parts, vec![first]);
        // The next plan update rewrites the same part, in-progress moved on.
        let second = todo(vec![
            TodoItem::new("read", TodoStatus::Completed),
            TodoItem::new("fix", TodoStatus::InProgress),
        ]);
        w.sync(std::slice::from_ref(&second)).unwrap();
        let entries = doc.read_entries().unwrap();
        assert_eq!(entries[0].parts, vec![second]);
    }

    #[test]
    fn legacy_todo_part_without_status_still_reads() {
        // Written by a build that only knew `done`.
        let part: DocPartJson = serde_json::from_value(serde_json::json!({
            "id": "t", "kind": "tool", "isError": false,
            "call": { "kind": "todo", "items": [
                { "text": "a", "done": true }, { "text": "b", "done": false }
            ]}
        }))
        .unwrap();
        let MessagePart::Tool {
            call: ToolCall::Todo { items },
            ..
        } = from_doc_part(part)
        else {
            panic!("a legacy todo part must still decode");
        };
        assert_eq!(items[0].status(), zeron_proto::TodoStatus::Completed);
        assert_eq!(items[1].status(), zeron_proto::TodoStatus::Pending);
    }

    #[test]
    fn segment_sync_persists_subagent_chip_fields_on_live_parts() {
        // The eager-done world's OTHER path: the chip mutates while its
        // segment still streams (codex fan-outs) — update_part_fields must
        // carry the chip fields or SegmentWriter::sync drops them silently.
        let doc = SessionDoc::init("c1").unwrap();
        let mut w = SegmentWriter::begin(&doc, "e1", "dev", 1).unwrap();
        let mut part = MessagePart::Tool {
            id: "call_alpha".into(),
            call: zeron_proto::ToolCall::Unknown {
                name: "Agent: alpha".into(),
                input: None,
            },
            is_error: false,
            resolved: false,
            output: None,
            diff: None,
            output_ref: None,
            output_bytes: None,
            diff_ref: None,
            diff_stats: None,
            subagent_ref: None,
            subagent_status: None,
            subagent_tail: None,
            preview_paths: Vec::new(),
            exit_code: None,
            output_truncated: false,
            output_lines: None,
            review: None,
        };
        w.sync(std::slice::from_ref(&part)).unwrap();
        if let MessagePart::Tool {
            subagent_ref,
            subagent_status,
            subagent_tail,
            ..
        } = &mut part
        {
            *subagent_ref = Some("c1--sub--call_alpha".into());
            *subagent_status = Some(SubagentStatus::Running);
            *subagent_tail = Some("scanning".into());
        }
        w.sync(std::slice::from_ref(&part)).unwrap();
        let entries = doc.read_entries().unwrap();
        match &entries[0].parts[0] {
            MessagePart::Tool {
                subagent_ref,
                subagent_status,
                subagent_tail,
                ..
            } => {
                assert_eq!(subagent_ref.as_deref(), Some("c1--sub--call_alpha"));
                assert_eq!(subagent_status, &Some(SubagentStatus::Running));
                assert_eq!(subagent_tail.as_deref(), Some("scanning"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn update_subagent_chip_refuses_non_spawn_parts() {
        // The genus gate at the doc boundary: whatever id a driver keys its
        // tagged traffic to, subagent lifecycle only ever lands on a SPAWN
        // call (claude's background shells settled through the subagent
        // subtype and turned Run chips into dead spawn links, 2026-08-20).
        let doc = SessionDoc::init("c1").unwrap();
        let mut w = SegmentWriter::begin(&doc, "e1", "dev", 1).unwrap();
        let tool = |id: &str, call: zeron_proto::ToolCall| MessagePart::Tool {
            id: id.into(),
            call,
            is_error: false,
            resolved: true,
            output: None,
            diff: None,
            output_ref: None,
            output_bytes: None,
            diff_ref: None,
            diff_stats: None,
            subagent_ref: None,
            subagent_status: None,
            subagent_tail: None,
            preview_paths: Vec::new(),
            exit_code: None,
            output_truncated: false,
            output_lines: None,
            review: None,
        };
        let parts = vec![
            tool(
                "toolu_bash",
                zeron_proto::ToolCall::Exec {
                    command: "git clone …".into(),
                    description: None,
                },
            ),
            tool(
                "toolu_spawn",
                zeron_proto::ToolCall::Unknown {
                    name: "Agent: scan".into(),
                    input: None,
                },
            ),
        ];
        w.sync(&parts).unwrap();
        // The engine asks the same question before it opens a subagent doc.
        assert!(doc.has_subagent_spawn("toolu_spawn"));
        assert!(!doc.has_subagent_spawn("toolu_bash"));
        assert!(!doc.has_subagent_spawn("toolu_elsewhere"));
        assert!(
            doc.update_subagent_chip(
                "toolu_spawn",
                Some("c1--sub--toolu_spawn"),
                Some("running"),
                None
            )
            .unwrap()
        );
        assert!(
            !doc.update_subagent_chip(
                "toolu_bash",
                Some("c1--sub--toolu_bash"),
                Some("done"),
                None
            )
            .unwrap()
        );
        let entries = doc.read_entries().unwrap();
        match &entries[0].parts[0] {
            MessagePart::Tool {
                subagent_ref,
                subagent_status,
                ..
            } => {
                assert!(subagent_ref.is_none());
                assert!(subagent_status.is_none());
            }
            other => panic!("{other:?}"),
        }
        match &entries[0].parts[1] {
            MessagePart::Tool { subagent_ref, .. } => {
                assert_eq!(subagent_ref.as_deref(), Some("c1--sub--toolu_spawn"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn resolve_input_stamps_the_part_in_place() {
        let input = |id: &str| MessagePart::Input {
            id: id.into(),
            request_id: id.into(),
            questions: vec![],
            resolved: false,
            answers: None,
        };
        let doc = SessionDoc::init("chat-1").unwrap();
        doc.push_message(&SessionMessageEntry {
            id: "m1".into(),
            role: MessageRole::Assistant,
            parts: vec![input("r1"), input("r2")],
            created_at: 1,
            device_id: "dev-a".into(),
            // The orphan case: the run died and recovery stamped the entry.
            status: Some(MessageStatus::Aborted),
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        })
        .unwrap();
        let picked = vec![zeron_proto::UserInputAnswer {
            question_id: "q".into(),
            labels: vec!["B".into()],
        }];
        assert!(!doc.resolve_input("nope", &picked).unwrap());
        assert!(doc.resolve_input("r1", &picked).unwrap());
        // Closed without an answer records an empty list, not nothing.
        assert!(doc.resolve_input("r2", &[]).unwrap());
        let entries = doc.read_entries().unwrap();
        assert!(matches!(
            &entries[0].parts[0],
            MessagePart::Input { resolved: true, answers: Some(a), .. } if *a == picked
        ));
        assert!(matches!(
            &entries[0].parts[1],
            MessagePart::Input { resolved: true, answers: Some(a), .. } if a.is_empty()
        ));
    }

    #[test]
    fn input_answers_round_trip_and_old_parts_read_as_unrecorded() {
        let answered = MessagePart::Input {
            id: "r1".into(),
            request_id: "r1".into(),
            questions: vec![],
            resolved: true,
            answers: Some(vec![zeron_proto::UserInputAnswer {
                question_id: "q".into(),
                labels: vec!["Deep dive".into()],
            }]),
        };
        let doc = SessionDoc::init("chat-1").unwrap();
        doc.push_message(&SessionMessageEntry {
            id: "m1".into(),
            role: MessageRole::Assistant,
            parts: vec![answered.clone()],
            created_at: 1,
            device_id: "dev-a".into(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        })
        .unwrap();
        assert_eq!(doc.read_entries().unwrap()[0].parts[0], answered);
        // A part map written before answers were recorded has no `answers`
        // key at all.
        let legacy = from_doc_part(DocPartJson {
            id: "r0".into(),
            kind: "input".into(),
            questions: Some(serde_json::json!([])),
            resolved: Some(true),
            ..Default::default()
        });
        assert!(matches!(legacy, MessagePart::Input { answers: None, .. }));
    }

    #[test]
    fn snapshot_round_trips_between_docs() {
        let doc = SessionDoc::init("chat-1").unwrap();
        doc.push_message(&user_entry("m1", "hello")).unwrap();
        let bytes = doc.export_snapshot().unwrap();

        let other = LoroDoc::new();
        other.import(&bytes).unwrap();
        let restored = SessionDoc::from_doc(other);
        assert_eq!(
            restored.read_entries().unwrap(),
            doc.read_entries().unwrap()
        );
    }

    #[test]
    fn two_peers_converge_on_concurrent_inserts() {
        let a = SessionDoc::init("chat-1").unwrap();
        let b = SessionDoc::from_doc({
            let d = LoroDoc::new();
            d.import(&a.export_snapshot().unwrap()).unwrap();
            d
        });
        a.push_message(&user_entry("m-a", "from a")).unwrap();
        b.push_message(&user_entry("m-b", "from b")).unwrap();

        // Cross-import updates.
        let a_update = a
            .doc()
            .export(ExportMode::updates(&b.doc().oplog_vv()))
            .unwrap();
        let b_update = b
            .doc()
            .export(ExportMode::updates(&a.doc().oplog_vv()))
            .unwrap();
        b.doc().import(&a_update).unwrap();
        a.doc().import(&b_update).unwrap();

        let ea = a.read_entries().unwrap();
        let eb = b.read_entries().unwrap();
        assert_eq!(ea, eb);
        assert_eq!(ea.len(), 2); // one insert from each peer, converged in the same order
    }

    #[test]
    fn tool_preview_paths_round_trip_through_the_doc() {
        let doc = SessionDoc::init("previews").unwrap();
        let mut writer = SegmentWriter::begin(&doc, "a1", "dev", 1).unwrap();
        let mut folded = Vec::new();
        fold_event_into_parts(
            &mut folded,
            &AgentEvent::ToolCall {
                id: "t".into(),
                call: ToolCall::ReadFile {
                    path: "/tmp/shots/1.png".into(),
                },
            },
        );
        writer.sync(&folded).unwrap();
        fold_event_into_parts(
            &mut folded,
            &AgentEvent::ToolResult {
                exit_code: None,
                id: "t".into(),
                is_error: false,
                output: None,
                diff: None,
                preview_paths: vec!["/uploads/abc-image.png".into()],
                image_payloads: Vec::new(),
            },
        );
        writer.finish(&folded, MessageStatus::Complete).unwrap();
        let entries = doc.read_entries().unwrap();
        match &entries[0].parts[0] {
            MessagePart::Tool { preview_paths, .. } => {
                assert_eq!(preview_paths, &vec!["/uploads/abc-image.png".to_string()]);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn segment_writer_streams_text_incrementally() {
        let doc = SessionDoc::init("chat-1").unwrap();
        let mut writer = SegmentWriter::begin(&doc, "a1", "dev-a", 5).unwrap();

        let mut folded = Vec::new();
        fold_event_into_parts(&mut folded, &AgentEvent::TextDelta { text: "Hel".into() });
        writer.sync(&folded).unwrap();
        fold_event_into_parts(&mut folded, &AgentEvent::TextDelta { text: "lo".into() });
        writer.sync(&folded).unwrap();
        fold_event_into_parts(
            &mut folded,
            &AgentEvent::ToolCall {
                id: "tool-1".into(),
                call: ToolCall::Exec {
                    command: "ls".into(),
                    description: None,
                },
            },
        );
        writer.sync(&folded).unwrap();
        fold_event_into_parts(
            &mut folded,
            &AgentEvent::ToolResult {
                id: "tool-1".into(),
                is_error: false,
                output: None,
                diff: None,
                preview_paths: Vec::new(),
                image_payloads: Vec::new(),
                exit_code: None,
            },
        );
        writer.sync(&folded).unwrap();
        writer.finish(&folded, MessageStatus::Complete).unwrap();

        let entries = doc.read_entries().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].status, Some(MessageStatus::Complete));
        assert!(
            entries[0].duration_ms.is_some(),
            "finish stamps how long the turn ran"
        );
        assert_eq!(entries[0].parts.len(), 2);
        match &entries[0].parts[0] {
            MessagePart::Text { text, .. } => assert_eq!(text, "Hello"),
            other => panic!("unexpected {other:?}"),
        }
        match &entries[0].parts[1] {
            MessagePart::Tool {
                resolved, is_error, ..
            } => {
                assert!(*resolved);
                assert!(!*is_error);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// A harness retry (`AttemptReset`) takes the abandoned attempt's text
    /// and reasoning out of the doc, not only out of the fold: every sync
    /// leaves the doc holding exactly what the fold holds, and a reader
    /// watching the transcript is sent the rewind (a whole-entry upsert,
    /// never a text append onto the partial words).
    #[test]
    fn segment_writer_drops_what_a_retry_took_back() {
        use crate::transcript_delta::{TranscriptFrame, apply_transcript_frame, diff_transcript};
        let doc = SessionDoc::init("chat-retry").unwrap();
        let mut writer = SegmentWriter::begin(&doc, "a1", "dev-a", 5).unwrap();
        let mut folded = Vec::new();
        let mut step = |folded: &mut Vec<MessagePart>, event: AgentEvent| {
            fold_event_into_parts(folded, &event);
            writer.sync(folded).unwrap();
            assert_eq!(doc.read_entries().unwrap()[0].parts, *folded);
        };
        step(
            &mut folded,
            AgentEvent::TextDelta {
                text: "Checking files...".into(),
            },
        );
        step(
            &mut folded,
            AgentEvent::ToolCall {
                id: "read-1".into(),
                call: ToolCall::ReadFile {
                    path: "src/lib.rs".into(),
                },
            },
        );
        step(
            &mut folded,
            AgentEvent::ToolResult {
                id: "read-1".into(),
                is_error: false,
                output: None,
                diff: None,
                preview_paths: Vec::new(),
                image_payloads: Vec::new(),
                exit_code: None,
            },
        );
        step(
            &mut folded,
            AgentEvent::ReasoningDelta { text: "hmm".into() },
        );
        step(
            &mut folded,
            AgentEvent::TextDelta {
                text: "PARTIAL-TRUNC".into(),
            },
        );
        let before = doc.read_entries().unwrap();
        // The rewind alone: back to the finished step.
        step(&mut folded, AgentEvent::AttemptReset);
        assert_eq!(folded.len(), 2);
        // The retried answer lands where the partial text was, same part id.
        step(&mut folded, AgentEvent::TextDelta { text: "12".into() });
        step(&mut folded, AgentEvent::TextDelta { text: "41".into() });
        // Still streaming: the rewind alone is what a watcher's diff carries.
        let after = doc.read_entries().unwrap();
        let text: Vec<&str> = after[0]
            .parts
            .iter()
            .filter_map(|p| match p {
                MessagePart::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, vec!["Checking files...", "1241"]);
        assert!(
            !after[0]
                .parts
                .iter()
                .any(|p| matches!(p, MessagePart::Reasoning { .. }))
        );

        let frame = diff_transcript(&before, &after);
        match &frame {
            TranscriptFrame::Delta { upsert, append, .. } => {
                assert!(append.is_empty(), "a rewind is never an append");
                assert_eq!(upsert.len(), 1);
            }
            TranscriptFrame::Reset { .. } => {}
        }
        let mut held = before.clone();
        apply_transcript_frame(&mut held, frame).unwrap();
        assert_eq!(held, after);
        writer.finish(&folded, MessageStatus::Complete).unwrap();
        assert_eq!(doc.read_entries().unwrap()[0].parts, folded);
    }

    /// A rewind that empties the fold (the retry has said nothing yet) still
    /// clears the doc's copy, through a resumed writer too (a subagent sink
    /// holds `(entry, written)` between flushes).
    #[test]
    fn a_resumed_writer_drops_every_part_a_retry_took_back() {
        let doc = SessionDoc::init("chat-retry-2").unwrap();
        let mut writer = SegmentWriter::begin(&doc, "a1", "dev-a", 5).unwrap();
        let mut folded = Vec::new();
        fold_event_into_parts(
            &mut folded,
            &AgentEvent::ReasoningDelta { text: "hmm".into() },
        );
        fold_event_into_parts(
            &mut folded,
            &AgentEvent::TextDelta {
                text: "PARTIAL".into(),
            },
        );
        writer.sync(&folded).unwrap();
        let (entry, written) = writer.into_state();
        fold_event_into_parts(&mut folded, &AgentEvent::AttemptReset);
        assert!(folded.is_empty());
        let mut writer = SegmentWriter::resume(&doc, entry, written);
        writer.sync(&folded).unwrap();
        assert!(doc.read_entries().unwrap()[0].parts.is_empty());
        fold_event_into_parts(
            &mut folded,
            &AgentEvent::TextDelta {
                text: "clean".into(),
            },
        );
        writer.sync(&folded).unwrap();
        assert_eq!(doc.read_entries().unwrap()[0].parts, folded);
    }

    /// Reasoning streams like text: LoroText appends into the `reasoning`
    /// field (not `text` — old readers' unknown-kind fallback renders `text`
    /// as prose), interleaving with text/tool parts, and round-trips through
    /// the doc read path.
    #[test]
    fn segment_writer_streams_reasoning_incrementally() {
        let doc = SessionDoc::init("chat-r").unwrap();
        let mut writer = SegmentWriter::begin(&doc, "a1", "dev-a", 5).unwrap();

        let mut folded = Vec::new();
        fold_event_into_parts(
            &mut folded,
            &AgentEvent::ReasoningDelta {
                text: "let me ".into(),
            },
        );
        writer.sync(&folded).unwrap();
        fold_event_into_parts(
            &mut folded,
            &AgentEvent::ReasoningDelta {
                text: "think".into(),
            },
        );
        writer.sync(&folded).unwrap();
        fold_event_into_parts(
            &mut folded,
            &AgentEvent::TextDelta {
                text: "Done".into(),
            },
        );
        writer.sync(&folded).unwrap();
        writer.finish(&folded, MessageStatus::Complete).unwrap();

        let entries = doc.read_entries().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].parts.len(), 2);
        match &entries[0].parts[0] {
            MessagePart::Reasoning { id, text } => {
                assert_eq!(id, "r0");
                assert_eq!(text, "let me think");
            }
            other => panic!("unexpected {other:?}"),
        }
        match &entries[0].parts[1] {
            MessagePart::Text { text, .. } => assert_eq!(text, "Done"),
            other => panic!("unexpected {other:?}"),
        }

        // Old-reader degradation contract: the raw doc part carries NO
        // `text` field, so a pre-reasoning client's fallback renders an
        // empty (invisible) text part, never the thinking body.
        let value = doc.doc.get_deep_value().to_json_value();
        let part = &value["messages"][0]["parts"][0];
        assert_eq!(part["kind"], "reasoning");
        assert_eq!(part["reasoning"], "let me think");
        assert!(part.get("text").is_none(), "{part:?}");
    }

    /// The ToolResult resolution path goes through `update_part_fields` —
    /// the stripped output summary, sidecar refs, and diff stats must survive
    /// the doc round trip (regression: output/diff were silently dropped
    /// there while `to_doc_part` carried them).
    #[test]
    fn segment_writer_round_trips_stripped_tool_fields() {
        let doc = SessionDoc::init("chat-2").unwrap();
        let mut writer = SegmentWriter::begin(&doc, "a1", "dev-a", 5).unwrap();

        let mut folded = Vec::new();
        fold_event_into_parts(
            &mut folded,
            &AgentEvent::ToolCall {
                id: "t1".into(),
                call: ToolCall::EditFile {
                    path: "/w/a.rs".into(),
                    old_string: None,
                    new_string: None,
                },
            },
        );
        writer.sync(&folded).unwrap();
        fold_event_into_parts(
            &mut folded,
            &AgentEvent::ToolResult {
                id: "t1".into(),
                is_error: false,
                output: Some("total 0\nmore lines".into()),
                diff: Some(zeron_proto::ToolDiff {
                    path: "/w/a.rs".into(),
                    old_text: Some("old\n".into()),
                    new_text: "new\n".into(),
                }),
                preview_paths: Vec::new(),
                image_payloads: Vec::new(),
                exit_code: None,
            },
        );
        crate::parts::apply_sidecar_refs("chat-2", &mut folded);
        writer.sync(&folded).unwrap();
        writer.finish(&folded, MessageStatus::Complete).unwrap();

        let entries = doc.read_entries().unwrap();
        match &entries[0].parts[0] {
            MessagePart::Tool {
                output,
                output_ref,
                output_bytes,
                diff,
                diff_ref,
                diff_stats,
                ..
            } => {
                // One-liner chips: the fold drops outputs entirely (journal
                // only), so even a direct apply_sidecar_refs call has no
                // output to key — diff stats still get their ref (this test
                // calls apply_sidecar_refs directly; the live fold no longer
                // does).
                assert_eq!(output.as_deref(), None);
                assert_eq!(output_ref.as_deref(), None);
                assert_eq!(*output_bytes, None);
                assert!(diff.is_none(), "no inline diff text in the doc");
                assert_eq!(diff_ref.as_deref(), Some("chat-2/t1.diff"));
                let stats = diff_stats.as_ref().expect("stats survive");
                assert_eq!(stats[0].path, "/w/a.rs");
                assert_eq!((stats[0].additions, stats[0].deletions), (1, 1));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    /// A command's tail, exit code and trimmed flag land in the doc on its
    /// result (an in-place update of the part pushed with its call) and read
    /// back as written.
    #[test]
    fn a_command_tail_round_trips_through_the_doc() {
        let doc = SessionDoc::init("chat-4").unwrap();
        let mut writer = SegmentWriter::begin(&doc, "a1", "dev-a", 5).unwrap();
        let mut folded = Vec::new();
        fold_event_into_parts(
            &mut folded,
            &AgentEvent::ToolCall {
                id: "c1".into(),
                call: ToolCall::Exec {
                    command: "cargo test".into(),
                    description: None,
                },
            },
        );
        writer.sync(&folded).unwrap();
        let full: String = (1..=80).map(|i| format!("line {i}\n")).collect();
        fold_event_into_parts(
            &mut folded,
            &AgentEvent::ToolResult {
                image_payloads: Vec::new(),
                preview_paths: Vec::new(),
                id: "c1".into(),
                is_error: true,
                output: Some(full.clone()),
                diff: None,
                exit_code: Some(101),
            },
        );
        writer.sync(&folded).unwrap();
        writer.finish(&folded, MessageStatus::Complete).unwrap();
        let entries = doc.read_entries().unwrap();
        match &entries[0].parts[0] {
            MessagePart::Tool {
                output: Some(tail),
                output_bytes,
                exit_code,
                output_truncated,
                output_lines,
                is_error,
                ..
            } => {
                assert!(*is_error);
                assert_eq!(*exit_code, Some(101));
                assert!(*output_truncated);
                assert_eq!(*output_bytes, Some(full.len() as u64));
                assert_eq!(tail.lines().count(), crate::parts::COMMAND_TAIL_MAX_LINES);
                assert_eq!(*output_lines, Some(80));
                assert!(tail.ends_with("line 80"));
            }
            other => panic!("unexpected {other:?}"),
        }
        // And from a fresh replica of the doc's bytes (what a client reads).
        let snapshot = doc.export_snapshot().unwrap();
        let replica = loro::LoroDoc::new();
        replica.import(&snapshot).unwrap();
        let entries = SessionDoc::from_doc(replica).read_entries().unwrap();
        assert!(matches!(
            &entries[0].parts[0],
            MessagePart::Tool {
                exit_code: Some(101),
                output_truncated: true,
                output_lines: Some(80),
                ..
            }
        ));
    }

    /// A reviewer's verdict lands after its call was written: the call's
    /// entry takes it in place, and a later verdict replaces the first.
    #[test]
    fn a_review_round_trips_through_the_doc() {
        use zeron_proto::{ToolReview, ToolReviewStatus};
        let doc = SessionDoc::init("chat-5").unwrap();
        let mut writer = SegmentWriter::begin(&doc, "a1", "dev-a", 5).unwrap();
        let mut folded = Vec::new();
        fold_event_into_parts(
            &mut folded,
            &AgentEvent::ToolCall {
                id: "c1".into(),
                call: ToolCall::Exec {
                    command: "rm -rf ~/x".into(),
                    description: None,
                },
            },
        );
        writer.sync(&folded).unwrap();
        for status in [ToolReviewStatus::Reviewing, ToolReviewStatus::Denied] {
            fold_event_into_parts(
                &mut folded,
                &AgentEvent::ToolReviewed {
                    id: "c1".into(),
                    review: ToolReview {
                        status,
                        risk: Some("high".into()),
                        reason: Some("outside the workspace".into()),
                    },
                },
            );
            writer.sync(&folded).unwrap();
        }
        writer.finish(&folded, MessageStatus::Complete).unwrap();
        let snapshot = doc.export_snapshot().unwrap();
        let replica = loro::LoroDoc::new();
        replica.import(&snapshot).unwrap();
        for entries in [
            doc.read_entries().unwrap(),
            SessionDoc::from_doc(replica).read_entries().unwrap(),
        ] {
            match &entries[0].parts[0] {
                MessagePart::Tool {
                    review: Some(review),
                    ..
                } => {
                    assert_eq!(review.status, ToolReviewStatus::Denied);
                    assert_eq!(review.risk.as_deref(), Some("high"));
                    assert_eq!(review.reason.as_deref(), Some("outside the workspace"));
                }
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    /// Old pre-strip docs carry inline `output`/`diff` — they must still read
    /// back (schema changes are serde-additive ONLY; old readers, old docs).
    #[test]
    fn pre_strip_doc_parts_still_round_trip() {
        let doc = SessionDoc::init("chat-3").unwrap();
        doc.push_message(&SessionMessageEntry {
            id: "m1".into(),
            role: MessageRole::Assistant,
            parts: vec![MessagePart::Tool {
                id: "t1".into(),
                call: ToolCall::Exec {
                    command: "ls".into(),
                    description: None,
                },
                is_error: false,
                resolved: true,
                output: Some("full inline output\nline 2".into()),
                diff: Some(zeron_proto::ToolDiff {
                    path: "/w/a.rs".into(),
                    old_text: Some("old".into()),
                    new_text: "new".into(),
                }),
                output_ref: None,
                output_bytes: None,
                diff_ref: None,
                diff_stats: None,
                subagent_ref: None,
                subagent_status: None,
                subagent_tail: None,
                preview_paths: Vec::new(),
                exit_code: None,
                output_truncated: false,
                output_lines: None,
                review: None,
            }],
            created_at: 1,
            device_id: "dev-a".into(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        })
        .unwrap();
        let entries = doc.read_entries().unwrap();
        match &entries[0].parts[0] {
            MessagePart::Tool { output, diff, .. } => {
                assert_eq!(output.as_deref(), Some("full inline output\nline 2"));
                assert_eq!(diff.as_ref().unwrap().new_text, "new");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn set_message_status_stamps_existing_entry() {
        let doc = SessionDoc::init("chat-1").unwrap();
        let mut entry = user_entry("m1", "hello");
        entry.role = MessageRole::Assistant;
        entry.status = Some(MessageStatus::Streaming);
        doc.push_message(&entry).unwrap();

        assert!(
            doc.set_message_status("m1", MessageStatus::Aborted)
                .unwrap()
        );
        assert!(
            !doc.set_message_status("nope", MessageStatus::Aborted)
                .unwrap()
        );
        let entries = doc.read_entries().unwrap();
        assert_eq!(entries[0].status, Some(MessageStatus::Aborted));
    }

    #[test]
    fn command_queue_and_outcome_round_trip() {
        use crate::commands::{SessionCommandPayload, SessionCommandStatus};
        let doc = SessionDoc::init("chat-1").unwrap();
        let entry = SessionCommandEntry {
            id: "c1".into(),
            payload: SessionCommandPayload::Steer {
                prompt: "focus".into(),
                prompt_prefix: None,
                message_id: None,
                only_if_running: false,
                keep_if_orphaned: false,
                non_preemptive: false,
                attachments: Vec::new(),
            },
            issued_by: "dev-b".into(),
            issued_at: 10,
            based_on: None,
            expires_at: None,
            status: SessionCommandStatus::Pending,
            resolution: None,
            by_agent: false,
        };
        doc.queue_command(&entry).unwrap();
        doc.set_command_status("c1", SessionCommandStatus::Applied, None)
            .unwrap();
        let commands = doc.read_commands().unwrap();
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].status, SessionCommandStatus::Applied);
        assert_eq!(commands[0].payload, entry.payload);
    }

    #[test]
    fn tail_materializes_last_n_joined() {
        let doc = SessionDoc::init("chat-1").unwrap();
        for i in 0..5 {
            doc.push_message(&user_entry(&format!("m{i}"), &format!("msg {i}")))
                .unwrap();
        }
        let tail = materialize_tail(&doc, 99, 2).unwrap();
        assert_eq!(tail.total_messages, 5);
        assert_eq!(tail.messages.len(), 2);
        assert_eq!(tail.messages[1].id, "m4");
        assert_eq!(tail.chat_id, "chat-1");
    }

    /// 2026-08-10 incident: entries/parts missing strict fields must salvage
    /// field-by-field — a fresh reader importing a room's merged doc must
    /// never render a BLANK transcript because some writer (old app version,
    /// other-platform client, mangled export) omitted metadata.
    #[test]
    fn malformed_entries_salvage_instead_of_vanishing() {
        // Entry missing `id` + `deviceId`; one part missing `kind` but
        // carrying text; one part contentless (dropped).
        let v = serde_json::json!({
            "role": "assistant",
            "createdAt": 123,
            "parts": [
                { "id": "p1", "text": "still readable" },
                { "opaque": true },
                { "id": "p3", "kind": "text", "text": "well-formed" }
            ]
        });
        let entry = entry_from_json(v.clone()).expect("salvaged");
        assert!(
            entry.id.starts_with("recovered-"),
            "deterministic stand-in id"
        );
        let again = entry_from_json(v).expect("salvaged again");
        assert_eq!(entry.id, again.id, "recovered id is stable across reads");
        assert_eq!(entry.role, MessageRole::Assistant);
        assert_eq!(entry.created_at, 123);
        assert_eq!(
            entry.parts.len(),
            2,
            "text parts survive, contentless part dropped"
        );
        match &entry.parts[0] {
            MessagePart::Text { text, .. } => assert_eq!(text, "still readable"),
            other => panic!("unexpected {other:?}"),
        }

        // Tool part missing `kind` but with a parseable call salvages as Tool.
        let v = serde_json::json!({
            "role": "assistant",
            "createdAt": 1,
            "parts": [ { "id": "t1", "call": { "kind": "exec", "command": "ls" }, "output": "x" } ]
        });
        let entry = entry_from_json(v).expect("salvaged");
        assert!(matches!(
            &entry.parts[0],
            MessagePart::Tool { resolved: true, .. }
        ));

        // Only non-objects are truly unsalvageable.
        assert!(entry_from_json(serde_json::json!("garbage")).is_err());
        assert!(entry_from_json(serde_json::json!(42)).is_err());

        // Well-formed entries take the strict path unchanged.
        let v = serde_json::json!({
            "id": "m1", "role": "user", "createdAt": 5, "deviceId": "d",
            "parts": [ { "id": "p", "kind": "text", "text": "hi" } ]
        });
        let entry = entry_from_json(v).expect("strict");
        assert_eq!(entry.id, "m1");
    }

    /// An entry says an agent sent it where one did, read strictly or
    /// salvaged; one that doesn't say (an older engine's) is not an agent's,
    /// and nor is anything written for one that isn't.
    #[test]
    fn an_entry_keeps_that_an_agent_sent_it() {
        let doc = SessionDoc::init("c").unwrap();
        let theirs = user_entry("m1", "theirs");
        let agents = SessionMessageEntry { by_agent: true, ..user_entry("m2", "agents") };
        doc.push_message(&theirs).unwrap();
        doc.push_message(&agents).unwrap();
        assert_eq!(doc.read_entries().unwrap(), [theirs.clone(), agents.clone()]);
        assert_eq!(doc.read_entry("m2").unwrap().unwrap(), agents);
        assert_eq!(serde_json::to_value(&theirs).unwrap().get("byAgent"), None);
        let salvaged = entry_from_json(serde_json::json!({ "id": "m3", "role": "user", "byAgent": true, "parts": [] }));
        assert!(salvaged.unwrap().by_agent);
    }

    /// Wave L2b: `entry_from_json` deserializes by reference instead of
    /// cloning the `Value`. The by-reference strict path must decode exactly
    /// what the old owned `from_value` path decoded, and a strict failure
    /// must still reach salvage with the original value intact.
    #[test]
    fn entry_from_json_by_reference_matches_owned_decode() {
        let strict = serde_json::json!({
            "id": "m9", "role": "assistant", "createdAt": 77, "deviceId": "dev-a",
            "status": "complete", "continuationOf": "m8", "durationMs": 1200,
            "parts": [
                { "id": "p1", "kind": "text", "text": "hello" },
                { "id": "p2", "kind": "text", "text": "world" }
            ]
        });
        let by_ref = entry_from_json(strict.clone()).expect("strict by ref");
        let owned: SessionMessageEntry = {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Owned {
                id: String,
                role: MessageRole,
                #[serde(default)]
                parts: Vec<DocPartJson>,
                created_at: i64,
                device_id: String,
                #[serde(default)]
                status: Option<MessageStatus>,
                #[serde(default)]
                continuation_of: Option<String>,
                #[serde(default)]
                duration_ms: Option<i64>,
            }
            let raw: Owned = serde_json::from_value(strict).expect("owned decode");
            SessionMessageEntry {
                id: raw.id,
                role: raw.role,
                parts: raw.parts.into_iter().map(from_doc_part).collect(),
                created_at: raw.created_at,
                device_id: raw.device_id,
                status: raw.status,
                continuation_of: raw.continuation_of,
                duration_ms: raw.duration_ms,
                by_agent: false,
            }
        };
        assert_eq!(
            serde_json::to_value(&by_ref).unwrap(),
            serde_json::to_value(&owned).unwrap(),
            "by-reference strict decode is identical to the owned decode"
        );

        // Strict failure (createdAt has the wrong type) still salvages from
        // the untouched original: id/device/status/parts all survive.
        let bad = serde_json::json!({
            "id": "m10", "role": "user", "createdAt": "not-a-number",
            "deviceId": "dev-b", "status": "complete",
            "parts": [ { "id": "p", "kind": "text", "text": "kept" } ]
        });
        let salvaged = entry_from_json(bad).expect("salvaged");
        assert_eq!(salvaged.id, "m10");
        assert_eq!(salvaged.role, MessageRole::User);
        assert_eq!(salvaged.device_id, "dev-b");
        assert_eq!(salvaged.created_at, 0);
        assert_eq!(salvaged.status, Some(MessageStatus::Complete));
        assert_eq!(salvaged.parts.len(), 1);
    }

    /// A note appended outside the fold is capped as a folded error is: a
    /// harness that reports a whole payload as its error can't bloat the doc
    /// through crash recovery or a stop note (upstream zeron f83adc17).
    #[test]
    fn append_error_part_caps_the_message() {
        let doc = SessionDoc::from_doc(LoroDoc::new());
        doc.push_message(&SessionMessageEntry {
            id: "row".into(),
            role: MessageRole::Assistant,
            parts: Vec::new(),
            created_at: 1,
            device_id: "dev".into(),
            status: None,
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        })
        .unwrap();
        let huge = "é".repeat(ERROR_MESSAGE_MAX_BYTES);
        assert!(doc.append_error_part("row", "row-note", &huge).unwrap());
        assert!(doc.append_error_part("row", "row-short", "stopped").unwrap());
        let entries = doc.read_entries().unwrap();
        let messages: Vec<&str> = entries[0]
            .parts
            .iter()
            .filter_map(|part| match part {
                MessagePart::Error { message, .. } => Some(message.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(messages.len(), 2);
        assert!(messages[0].len() <= ERROR_MESSAGE_MAX_BYTES);
        assert!(messages[0].ends_with('…'));
        assert_eq!(messages[0], cap_utf8_bytes(&huge, ERROR_MESSAGE_MAX_BYTES));
        assert_eq!(messages[1], "stopped", "a message that fits is kept whole");
    }
}

#[cfg(test)]
mod context_usage_tests {
    use super::*;
    #[test]
    fn context_snapshot_survives_remote_import_restart_and_rebuild() {
        let host = SessionDoc::init("context-chat").unwrap();
        assert_eq!(host.context_usage(), None);
        host.update_context_usage(Some(150_000), Some(200_000))
            .unwrap();
        let replica = SessionDoc::from_doc(LoroDoc::new());
        replica
            .doc()
            .import(&host.export_snapshot().unwrap())
            .unwrap();
        assert_eq!(replica.context_usage(), host.context_usage());
        let version = host.doc().oplog_vv();
        // Compaction is a replacement, not an accumulating counter. Zero capacity is invalid.
        host.update_context_usage(Some(0), Some(0)).unwrap();
        replica
            .doc()
            .import(&host.doc().export(ExportMode::updates(&version)).unwrap())
            .unwrap();
        assert_eq!(
            replica.context_usage(),
            Some(zeron_proto::ContextUsage {
                tokens: Some(0),
                window: Some(200_000)
            })
        );
        host.update_context_usage(None, Some(1_000_000)).unwrap();
        assert_eq!(host.context_usage().unwrap().tokens, Some(0));
        let rebuilt = crate::rebuild_thin_doc(&host).unwrap().doc;
        assert_eq!(rebuilt.context_usage(), host.context_usage());
        rebuilt.clear_context_usage().unwrap();
        assert_eq!(rebuilt.context_usage(), None);
    }
}

/// The change guard's own rules (`!Send`, no read -> write upgrade) and a
/// write that fails between its first op and its commit (B81's R2 and R4).
#[cfg(test)]
mod change_guard_tests {
    use super::*;

    fn text(id: &str, words: &str) -> MessagePart {
        MessagePart::Text { id: id.into(), text: words.into() }
    }

    fn entry(id: &str, parts: Vec<MessagePart>) -> SessionMessageEntry {
        SessionMessageEntry {
            id: id.into(),
            role: MessageRole::User,
            parts,
            created_at: 1,
            device_id: "dev".into(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        }
    }

    /// What a peer gets: everything the doc has committed, imported into a
    /// fresh replica and read there.
    fn replica_entries(doc: &SessionDoc) -> Vec<SessionMessageEntry> {
        let replica = SessionDoc::from_doc(LoroDoc::new());
        replica
            .import(&doc.export(ExportMode::updates(&Default::default())).unwrap())
            .unwrap();
        replica.read_entries_whole().unwrap()
    }

    /// Fails to compile when `ChangeGuard` is `Send` (the two impls below
    /// both apply, so `_` is ambiguous): the guard can't cross threads, or
    /// be held across an `.await` in a `Send` future.
    #[test]
    fn the_change_guard_is_not_send() {
        trait AmbiguousIfSend<A> {
            fn check() {}
        }
        impl<T: ?Sized> AmbiguousIfSend<()> for T {}
        struct IsSend;
        impl<T: ?Sized + Send> AmbiguousIfSend<IsSend> for T {}
        <ChangeGuard<'static> as AmbiguousIfSend<_>>::check();
    }

    /// A write asked for under this thread's own read panics (in a debug
    /// build) rather than upgrading, and leaves the lock as it was.
    #[test]
    #[cfg(debug_assertions)]
    fn a_write_asked_for_under_a_read_panics_and_leaves_the_lock_whole() {
        let doc = std::sync::Arc::new(SessionDoc::init("upgrade").unwrap());
        let read = doc.read_guard();
        let upgrade = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _write = doc.write_guard();
        }));
        let message = upgrade
            .expect_err("a read asking to write must panic, not upgrade")
            .downcast::<&str>()
            .map(|m| *m)
            .unwrap_or_default();
        assert!(message.contains("read -> write upgrade"), "{message}");
        // The read is still this thread's, and only it: a nested read is
        // fine, and once it goes another thread can write.
        drop(doc.read_guard());
        drop(read);
        another_thread_writes(&doc, "m1");
        assert_eq!(doc.read_entries_whole().unwrap().len(), 1);
    }

    /// Another thread's write finishes, or the test fails (rather than hang)
    /// on a hold left behind.
    fn another_thread_writes(doc: &std::sync::Arc<SessionDoc>, id: &str) {
        let (done, wrote) = std::sync::mpsc::channel();
        let other = std::sync::Arc::clone(doc);
        let id = id.to_owned();
        std::thread::spawn(move || {
            let _ = done.send(other.push_message(&entry(&id, vec![text("p1", "a")])).is_ok());
        });
        let wrote = wrote
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("another thread's write still waits on the change lock after 10 s");
        assert!(wrote, "another thread's write failed");
    }

    /// A subscriber that panics in the commit a write's last hold makes as
    /// it drops: the panic still reaches the writer, and the lock is let go
    /// all the same, so other threads write on.
    #[test]
    fn a_panic_in_the_commit_at_release_still_releases_the_lock() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        let doc = Arc::new(SessionDoc::init("panic-at-release").unwrap());
        let armed = Arc::new(AtomicBool::new(false));
        let trip = Arc::clone(&armed);
        let _panics = doc.doc().subscribe_root(Arc::new(move |_| {
            if trip.swap(false, Ordering::SeqCst) {
                panic!("subscriber panics");
            }
        }));
        let mut writer = SegmentWriter::begin(&doc, "a1", "dev", 1).unwrap();
        // The second part fails after its ops: the sync returns its error
        // with the first part pending, and its guard's drop commits it.
        let folded = vec![text("p1", "a"), text("p2", "b")];
        armed.store(true, Ordering::SeqCst);
        fail_point::fail_nth_fill(2);
        let sync = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| writer.sync(&folded)));
        fail_point::clear();
        assert!(sync.is_err(), "the subscriber's panic reaches the writer");
        assert!(!armed.load(Ordering::SeqCst), "the commit at release ran the subscriber");

        another_thread_writes(&doc, "m1");
        let ids: Vec<_> = doc.read_entries_whole().unwrap().into_iter().map(|e| e.id).collect();
        assert_eq!(ids, ["a1", "m1"]);
    }

    /// The legal nestings still work: a read inside this thread's write (one
    /// more write hold), a write inside its write, a read inside its read.
    #[test]
    fn reads_and_writes_nest_inside_a_write() {
        let doc = SessionDoc::init("nest").unwrap();
        {
            let _write = doc.write_guard();
            let _read = doc.read_guard();
            doc.push_message(&entry("m1", vec![text("p1", "a")])).unwrap();
            assert_eq!(doc.read_entries_whole().unwrap().len(), 1);
        }
        {
            let _read = doc.read_guard();
            assert_eq!(doc.read_entries_whole().unwrap().len(), 1);
        }
        doc.push_message(&entry("m2", vec![text("p2", "b")])).unwrap();
        assert_eq!(doc.read_entries_whole().unwrap().len(), 2);
    }

    /// A write that stops before its commit has its ops committed when its
    /// last hold drops (not an inner one's), so none is left for whichever
    /// commit or export comes next.
    #[test]
    fn a_write_s_ops_are_committed_when_its_last_hold_drops() {
        let doc = SessionDoc::init("release").unwrap();
        {
            let _write = doc.write_guard();
            doc.doc().get_map("meta").insert("a", 1).unwrap();
            {
                let _inner = doc.write_guard();
                doc.doc().get_map("meta").insert("b", 2).unwrap();
            }
            assert!(doc.doc().get_pending_txn_len() > 0, "an inner hold's release commits nothing");
        }
        assert_eq!(doc.doc().get_pending_txn_len(), 0);
        // A read's release commits nothing (it made nothing to commit).
        drop(doc.read_guard());
        assert_eq!(doc.doc().get_pending_txn_len(), 0);
    }

    /// An entry whose second part fails after its ops: neither the part nor
    /// the entry is left, here or in what a peer gets, and nothing is
    /// pending for the next commit.
    #[test]
    fn a_message_that_fails_part_way_is_not_written_at_all() {
        let doc = SessionDoc::init("torn-entry").unwrap();
        doc.push_message(&entry("m1", vec![text("p1", "a")])).unwrap();
        let before = doc.read_entries_whole().unwrap();

        fail_point::fail_nth_fill(2);
        let torn = entry("m2", vec![text("p1", "a"), text("p2", "b"), text("p3", "c")]);
        assert!(doc.push_message(&torn).is_err());
        fail_point::clear();
        assert_eq!(doc.doc().get_pending_txn_len(), 0);
        assert_eq!(doc.read_entries_whole().unwrap(), before);
        assert_eq!(replica_entries(&doc), before);

        // Then the same write, whole, and after it the next one.
        doc.push_message(&torn).unwrap();
        doc.insert_message_before_last(1, &entry("m0", vec![text("p0", "z")])).unwrap();
        let ids: Vec<_> = doc.read_entries_whole().unwrap().into_iter().map(|e| e.id).collect();
        assert_eq!(ids, ["m1", "m0", "m2"]);
        assert_eq!(replica_entries(&doc), doc.read_entries_whole().unwrap());
    }

    /// The same for an entry inserted before the last, a streaming entry's
    /// start, a command and a queue row, each failing after its own ops.
    #[test]
    fn every_new_item_is_whole_or_not_written() {
        let doc = SessionDoc::init("torn-items").unwrap();
        doc.push_message(&entry("m1", vec![text("p1", "a")])).unwrap();
        let before = doc.read_entries_whole().unwrap();

        fail_point::fail_nth_fill(1);
        assert!(doc.insert_message_before_last(1, &entry("m0", vec![])).is_err());
        fail_point::fail_nth_fill(1);
        assert!(SegmentWriter::begin(&doc, "a1", "dev", 2).is_err());
        assert_eq!(doc.read_entries_whole().unwrap(), before);
        assert_eq!(replica_entries(&doc), before);

        let command = SessionCommandEntry {
            id: "c1".into(),
            payload: crate::commands::SessionCommandPayload::Steer {
                prompt: "go on".into(),
                prompt_prefix: None,
                message_id: None,
                only_if_running: false,
                keep_if_orphaned: false,
                non_preemptive: false,
                attachments: Vec::new(),
            },
            issued_by: "dev".into(),
            issued_at: 1,
            based_on: None,
            expires_at: Some(10),
            status: SessionCommandStatus::Pending,
            resolution: None,
            by_agent: false,
        };
        fail_point::fail_nth_fill(1);
        assert!(doc.queue_command(&command).is_err());
        assert!(doc.read_commands_whole().unwrap().is_empty());

        let row = crate::queue::QueuedMessage {
            id: "q1".into(),
            text: "later".into(),
            attachments: vec!["a.png".into()],
            hold_for_turn_end: true,
            issued_by: "dev".into(),
            issued_at: 1,
            edited_at: None,
            delivery_gate: None,
            by_agent: false,
        };
        fail_point::fail_nth_fill(1);
        assert!(doc.push_queued(&row).is_err());
        fail_point::fail_nth_fill(1);
        assert!(doc.insert_queued(0, &row).is_err());
        fail_point::clear();
        assert!(doc.read_queue().unwrap().is_empty());
        assert_eq!(doc.doc().get_pending_txn_len(), 0);

        // Whole, they all go in.
        doc.queue_command(&command).unwrap();
        doc.push_queued(&row).unwrap();
        assert_eq!(doc.read_commands_whole().unwrap().len(), 1);
        assert_eq!(doc.read_queue().unwrap(), vec![row.clone()]);

        // A row failing in front of one already queued takes out only
        // itself.
        let front = crate::queue::QueuedMessage { id: "q0".into(), ..row.clone() };
        fail_point::fail_nth_fill(1);
        assert!(doc.insert_queued(0, &front).is_err());
        fail_point::clear();
        assert_eq!(doc.read_queue().unwrap(), vec![row.clone()]);
        assert_eq!(doc.doc().get_pending_txn_len(), 0);
        doc.insert_queued(0, &front).unwrap();
        assert_eq!(doc.read_queue().unwrap(), vec![front, row]);
    }

    /// A streaming sync whose second new part fails after its ops keeps the
    /// parts before it (whole, committed) and none of the failed one, and
    /// the next sync picks up from there with nothing doubled.
    #[test]
    fn a_sync_that_fails_part_way_keeps_its_whole_parts_only() {
        let doc = SessionDoc::init("torn-sync").unwrap();
        let mut writer = SegmentWriter::begin(&doc, "a1", "dev", 1).unwrap();
        let folded = vec![text("p1", "a"), text("p2", "b"), text("p3", "c")];

        fail_point::fail_nth_fill(2);
        assert!(writer.sync(&folded).is_err());
        fail_point::clear();
        assert_eq!(doc.doc().get_pending_txn_len(), 0);
        let parts = |doc: &SessionDoc| doc.read_entries_whole().unwrap()[0].parts.clone();
        assert_eq!(parts(&doc), folded[..1]);
        assert_eq!(replica_entries(&doc)[0].parts, folded[..1]);

        writer.sync(&folded).unwrap();
        writer.finish(&folded, MessageStatus::Complete).unwrap();
        assert_eq!(parts(&doc), folded);
        assert_eq!(replica_entries(&doc), doc.read_entries_whole().unwrap());
    }
}

/// `read_last_entry` (B81 follow-up): the one entry a send stamps its
/// `based_on` with, read without the whole transcript, and always what
/// `read_entries().last()` gives.
#[cfg(test)]
mod last_entry_tests {
    use super::*;

    fn entry(id: &str, role: MessageRole, continuation_of: Option<&str>) -> SessionMessageEntry {
        SessionMessageEntry {
            id: id.into(),
            role,
            parts: vec![MessagePart::Text {
                id: format!("{id}-t"),
                text: format!("text of {id}"),
            }],
            created_at: 1,
            device_id: "dev".into(),
            status: Some(MessageStatus::Complete),
            continuation_of: continuation_of.map(Into::into),
            duration_ms: None,
            by_agent: false,
        }
    }

    /// `read_last_entry` and the whole read's last entry, which must agree.
    fn both(doc: &SessionDoc) -> (Option<SessionMessageEntry>, Option<SessionMessageEntry>) {
        let last = doc.read_last_entry().unwrap();
        let whole = doc.read_entries_whole().unwrap().last().cloned();
        let cached = doc.read_entries().unwrap().last().cloned();
        assert_eq!(whole, cached, "the whole read and the cached read agree");
        (last, whole)
    }

    #[test]
    fn empty_transcript_has_no_last_entry() {
        let doc = SessionDoc::init("empty").unwrap();
        let (last, whole) = both(&doc);
        assert_eq!(last, None);
        assert_eq!(whole, None);
    }

    #[test]
    fn one_entry_is_the_last() {
        let doc = SessionDoc::init("one").unwrap();
        let only = entry("u1", MessageRole::User, None);
        doc.push_message(&only).unwrap();
        let (last, whole) = both(&doc);
        assert_eq!(last.as_ref(), Some(&only));
        assert_eq!(last, whole);
    }

    #[test]
    fn many_entries_give_the_newest_unjoined_and_match_the_whole_read() {
        for keep in [true, false] {
            let doc = SessionDoc::init("many").unwrap();
            doc.set_keep_read_cache(keep);
            for i in 0..50 {
                let role = if i % 2 == 0 {
                    MessageRole::User
                } else {
                    MessageRole::Assistant
                };
                doc.push_message(&entry(&format!("m{i}"), role, None))
                    .unwrap();
                let (last, whole) = both(&doc);
                assert_eq!(
                    last.as_ref().map(|e| e.id.as_str()),
                    Some(format!("m{i}").as_str())
                );
                assert_eq!(last, whole, "keep {keep}, after m{i}");
            }
            // A continuation segment is the last entry as it is, not joined
            // into its root (what `read_entries` gives too).
            doc.push_message(&entry("m49-c1", MessageRole::Assistant, Some("m49")))
                .unwrap();
            let (last, whole) = both(&doc);
            assert_eq!(last.as_ref().map(|e| e.id.as_str()), Some("m49-c1"));
            assert_eq!(
                last.as_ref().and_then(|e| e.continuation_of.as_deref()),
                Some("m49")
            );
            assert_eq!(last, whole);
            // An entry put before the last leaves the last as it was.
            doc.insert_message_before_last(1, &entry("seam", MessageRole::System, None))
                .unwrap();
            let (last, whole) = both(&doc);
            assert_eq!(last.as_ref().map(|e| e.id.as_str()), Some("m49-c1"));
            assert_eq!(last, whole);
        }
    }

    #[test]
    fn a_streaming_reply_is_read_as_it_stands() {
        let doc = SessionDoc::init("streaming").unwrap();
        doc.set_keep_read_cache(false);
        doc.push_message(&entry("u1", MessageRole::User, None))
            .unwrap();
        let mut writer = SegmentWriter::begin(&doc, "reply", "dev", 2).unwrap();
        let mut text = String::new();
        for _ in 0..20 {
            text.push_str("word ");
            writer
                .sync(&[MessagePart::Text {
                    id: "reply-t".into(),
                    text: text.clone(),
                }])
                .unwrap();
            let (last, whole) = both(&doc);
            assert_eq!(last.as_ref().map(|e| e.id.as_str()), Some("reply"));
            assert_eq!(last, whole);
        }
        writer
            .finish(
                &[MessagePart::Text {
                    id: "reply-t".into(),
                    text: text.clone(),
                }],
                MessageStatus::Complete,
            )
            .unwrap();
        let (last, whole) = both(&doc);
        assert_eq!(
            last.as_ref().and_then(|e| e.status),
            Some(MessageStatus::Complete)
        );
        assert_eq!(last, whole);
    }

    #[test]
    fn an_unsalvageable_tail_is_skipped_for_the_entry_before_it() {
        let doc = SessionDoc::init("torn").unwrap();
        doc.push_message(&entry("u1", MessageRole::User, None))
            .unwrap();
        doc.push_message(&entry("a1", MessageRole::Assistant, None))
            .unwrap();
        // A plain value no entry parses from, then a container that is no
        // map: both skipped, by the whole read and by this one.
        let messages = doc.doc().get_list("messages");
        messages.push("garbage").unwrap();
        messages
            .insert_container(messages.len(), loro::LoroList::new())
            .unwrap();
        doc.commit();
        let (last, whole) = both(&doc);
        assert_eq!(last.as_ref().map(|e| e.id.as_str()), Some("a1"));
        assert_eq!(last, whole);
        // Nothing but unsalvageable items: no last entry at all.
        let bare = SessionDoc::init("bare").unwrap();
        bare.doc().get_list("messages").push(42).unwrap();
        bare.commit();
        let (last, whole) = both(&bare);
        assert_eq!(last, None);
        assert_eq!(whole, None);
    }

    #[test]
    fn a_partial_tail_salvages_as_the_whole_read_salvages_it() {
        let doc = SessionDoc::init("partial").unwrap();
        doc.push_message(&entry("u1", MessageRole::User, None))
            .unwrap();
        // An entry map imported before the update that fills its fields:
        // no id, no device. Salvaged, with the same stand-in id both ways.
        let messages = doc.doc().get_list("messages");
        let map = messages
            .insert_container(messages.len(), loro::LoroMap::new())
            .unwrap();
        map.insert("role", "assistant").unwrap();
        map.insert("createdAt", 7).unwrap();
        doc.commit();
        let (last, whole) = both(&doc);
        let last = last.expect("salvaged");
        assert!(last.id.starts_with("recovered-"), "{}", last.id);
        assert_eq!(Some(last), whole);
    }

    /// A whole entry pushed as a plain map value, not a container (nothing
    /// writes one so, but the whole read parses it): the last entry too.
    #[test]
    fn a_plain_map_tail_is_read_as_the_whole_read_reads_it() {
        use std::collections::HashMap;
        let doc = SessionDoc::init("plain").unwrap();
        doc.push_message(&entry("u1", MessageRole::User, None))
            .unwrap();
        let map = |fields: Vec<(&str, LoroValue)>| -> LoroValue {
            fields
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect::<HashMap<_, _>>()
                .into()
        };
        let part = map(vec![
            ("id", "p".into()),
            ("kind", "text".into()),
            ("text", "plain words".into()),
        ]);
        let plain = map(vec![
            ("id", "plain".into()),
            ("role", "assistant".into()),
            ("createdAt", 9i64.into()),
            ("deviceId", "dev".into()),
            ("parts", vec![part].into()),
        ]);
        doc.doc().get_list("messages").push(plain).unwrap();
        doc.commit();
        let (last, whole) = both(&doc);
        let last = last.expect("the plain entry");
        assert_eq!(last.id, "plain");
        assert_eq!(
            last.parts,
            vec![MessagePart::Text {
                id: "p".into(),
                text: "plain words".into()
            }]
        );
        assert_eq!(Some(last), whole);
    }

    #[test]
    fn reading_the_last_entry_leaves_the_read_cache_alone() {
        let doc = SessionDoc::init("cache").unwrap();
        for i in 0..10 {
            doc.push_message(&entry(&format!("m{i}"), MessageRole::User, None))
                .unwrap();
        }
        doc.set_keep_read_cache(false);
        let (reads, cached) = (doc.entries_read(), doc.entries_cached());
        for _ in 0..5 {
            assert_eq!(
                doc.read_last_entry().unwrap().map(|e| e.id),
                Some("m9".into())
            );
        }
        assert_eq!(
            doc.entries_read(),
            reads,
            "no entry read through the cached path"
        );
        assert_eq!(doc.entries_cached(), cached, "nothing kept");
        // And a cache in use stays trusted: the next read pays for nothing.
        doc.set_keep_read_cache(true);
        doc.read_entries().unwrap();
        let reads = doc.entries_read();
        doc.read_last_entry().unwrap();
        doc.read_entries().unwrap();
        assert_eq!(doc.entries_read(), reads);
    }

    /// The read takes the change lock shared, as every read does: under a
    /// read already holding it (a subscriber's, an export's) it doesn't
    /// deadlock.
    #[test]
    fn reads_under_a_held_read_guard() {
        let doc = SessionDoc::init("nested").unwrap();
        doc.push_message(&entry("u1", MessageRole::User, None))
            .unwrap();
        let _held = doc.read_guard();
        assert_eq!(
            doc.read_last_entry().unwrap().map(|e| e.id),
            Some("u1".into())
        );
    }
}

/// The entry index (B81 follow-up 2): `has_entry` and the tail scans a
/// send makes, read without the whole transcript, always agreeing with
/// what the whole read says.
#[cfg(test)]
mod entry_index_tests {
    use super::*;

    fn text(id: &str, role: MessageRole) -> SessionMessageEntry {
        SessionMessageEntry {
            id: id.into(),
            role,
            parts: vec![MessagePart::Text {
                id: format!("{id}-t"),
                text: format!("text of {id}"),
            }],
            created_at: 1,
            device_id: "dev".into(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        }
    }

    fn switch(id: &str, to: &str) -> SessionMessageEntry {
        SessionMessageEntry {
            parts: vec![MessagePart::Switch {
                id: id.into(),
                from: "Old".into(),
                to: to.into(),
                from_harness: Some("old".into()),
                to_harness: Some(to.into()),
            }],
            ..text(id, MessageRole::System)
        }
    }

    fn fork(id: &str) -> SessionMessageEntry {
        SessionMessageEntry {
            parts: vec![MessagePart::Fork {
                id: id.into(),
                source_chat_id: "source".into(),
                source_title: "Source".into(),
            }],
            ..text(id, MessageRole::System)
        }
    }

    /// Every lookup gives what the whole read gives, for every id in the
    /// transcript and each of `probes`.
    pub(super) fn agrees(doc: &SessionDoc, probes: &[&str]) {
        let whole = doc.read_entries_whole().unwrap();
        assert_eq!(
            whole,
            doc.read_entries().unwrap(),
            "the whole and cached reads agree"
        );
        let ids: Vec<String> = whole
            .iter()
            .map(|e| e.id.clone())
            .chain(probes.iter().map(|p| p.to_string()))
            .collect();
        for id in &ids {
            assert_eq!(
                doc.has_entry(id).unwrap(),
                whole.iter().any(|e| &e.id == id),
                "has_entry({id})"
            );
            assert_eq!(
                doc.read_entry(id).unwrap().as_ref(),
                whole.iter().rev().find(|e| &e.id == id),
                "read_entry({id})"
            );
        }
        let seam = whole
            .iter()
            .rev()
            .find(|e| e.parts.iter().any(part_is_seam))
            .cloned();
        assert_eq!(doc.read_latest_seam_entry().unwrap(), seam, "latest seam");
        let reply = whole
            .iter()
            .rposition(|e| e.role != MessageRole::User)
            .map(|ix| whole[ix].id.clone());
        assert_eq!(doc.last_non_user_entry_id().unwrap(), reply, "last reply");
        let unanswered = whole
            .iter()
            .rev()
            .take_while(|e| e.role == MessageRole::User)
            .count();
        assert_eq!(
            doc.unanswered_user_entries().unwrap(),
            (!whole.is_empty()).then_some(unanswered),
            "unanswered"
        );
        let images: Vec<SessionMessageEntry> = whole
            .iter()
            .filter(|e| {
                e.parts
                    .iter()
                    .any(|p| matches!(p, MessagePart::Image { .. }))
            })
            .cloned()
            .collect();
        assert_eq!(doc.read_entries_with_images().unwrap(), images, "images");
    }

    fn image(id: &str) -> SessionMessageEntry {
        SessionMessageEntry {
            parts: vec![
                MessagePart::Text {
                    id: format!("{id}-t"),
                    text: "look".into(),
                },
                MessagePart::Image {
                    id: format!("{id}-tool:image"),
                    path: format!("/uploads/{id}.png"),
                    name: format!("{id}.png"),
                    mime_type: "image/png".into(),
                },
            ],
            ..text(id, MessageRole::Assistant)
        }
    }

    fn with_parts(id: &str, parts: Vec<MessagePart>) -> SessionMessageEntry {
        SessionMessageEntry {
            parts,
            ..text(id, MessageRole::Assistant)
        }
    }

    fn image_at(path: &str) -> MessagePart {
        MessagePart::Image {
            id: format!("{path}:image"),
            path: path.into(),
            name: "i.png".into(),
            mime_type: "image/png".into(),
        }
    }

    fn visual_at(path: &str) -> MessagePart {
        MessagePart::Visual {
            id: format!("{path}:visual"),
            path: path.into(),
            title: "V".into(),
        }
    }

    fn media(images: &[&str], visuals: &[&str]) -> ChatMediaPaths {
        let owned = |paths: &[&str]| paths.iter().map(|path| path.to_string()).collect();
        ChatMediaPaths {
            images: owned(images),
            visuals: owned(visuals),
        }
    }

    /// A chat's media is every image and visual its messages name, through
    /// its provider switches, in transcript order.
    #[test]
    fn media_paths_are_the_whole_chats_across_its_switches() {
        let doc = SessionDoc::init("media").unwrap();
        assert_eq!(doc.read_media_paths().unwrap(), ChatMediaPaths::default());
        doc.push_message(&text("u1", MessageRole::User)).unwrap();
        doc.push_message(&with_parts("a1", vec![image_at("/u/1"), visual_at("/u/2"), image_at("/u/3")])).unwrap();
        doc.push_message(&switch("s1", "codex")).unwrap();
        doc.push_message(&with_parts("a2", vec![visual_at("/u/4")])).unwrap();
        assert_eq!(doc.read_media_paths().unwrap(), media(&["/u/1", "/u/3"], &["/u/2", "/u/4"]));
        // As read from a saved doc, with nothing indexed yet.
        let loaded = LoroDoc::new();
        loaded.import(&doc.export_snapshot().unwrap()).unwrap();
        assert_eq!(SessionDoc::from_doc(loaded).read_media_paths().unwrap(), doc.read_media_paths().unwrap());
    }

    /// What a fork copied from its source is the source's: only what comes
    /// after the latest fork seam is named, in the seam's own entry too.
    #[test]
    fn media_paths_stop_at_the_latest_fork() {
        let doc = SessionDoc::init("forked").unwrap();
        doc.push_message(&with_parts("a1", vec![image_at("/u/source"), visual_at("/u/source-v")])).unwrap();
        doc.push_message(&fork("f1")).unwrap();
        assert_eq!(doc.read_media_paths().unwrap(), ChatMediaPaths::default());
        doc.push_message(&with_parts("a2", vec![image_at("/u/own")])).unwrap();
        doc.push_message(&switch("s1", "codex")).unwrap();
        doc.push_message(&with_parts("a3", vec![visual_at("/u/own-v")])).unwrap();
        assert_eq!(doc.read_media_paths().unwrap(), media(&["/u/own"], &["/u/own-v"]));
        // A fork of the fork: what was its own is its source's now.
        let seam = fork("f2").parts.remove(0);
        doc.push_message(&with_parts("f2", vec![image_at("/u/before"), seam, image_at("/u/after")])).unwrap();
        assert_eq!(doc.read_media_paths().unwrap(), media(&["/u/after"], &[]));
    }

    /// A seam that does not read as one ends the chat's own media all the
    /// same, for its entry too, though the entry itself is salvaged: what is
    /// above it may be another chat's. A healthy entry after it is named.
    #[test]
    fn media_paths_stop_at_a_damaged_seam() {
        let image = |path: &str| serde_json::json!({ "id": path, "kind": "image", "path": path, "name": "i.png", "mimeType": "image/png" });
        let switch = serde_json::json!({ "id": "s", "kind": "switch", "fromProvider": "Old", "toProvider": "New" });
        let good = serde_json::json!({ "id": "f", "kind": "fork", "sourceChatId": "source", "sourceTitle": "Source" });
        let idless = serde_json::json!({ "kind": "fork", "sourceChatId": "source", "sourceTitle": "Source" });
        let mistyped = serde_json::json!({ "id": "f", "kind": "fork", "sourceChatId": "source", "sourceTitle": 7 });
        let worded = serde_json::json!({ "id": "f", "kind": "fork", "sourceChatId": "source", "sourceTitle": 7, "text": "words" });
        let unkind = serde_json::json!({ "id": "p", "kind": 7 });
        let stops_as = |name: &str, parts: Vec<serde_json::Value>, plain: bool| {
            let doc = SessionDoc::init("damaged").unwrap();
            doc.push_message(&with_parts("a1", vec![image_at("/u/source"), visual_at("/u/source-v")])).unwrap();
            let messages = doc.doc().get_list("messages");
            let entry = messages.insert_container(messages.len(), LoroMap::new()).unwrap();
            for (key, value) in [("id", "seam"), ("role", "system"), ("deviceId", "dev")] {
                entry.insert(key, value).unwrap();
            }
            entry.insert("createdAt", 2).unwrap();
            if plain {
                entry.insert("parts", loro_value_from_json(&parts.into())).unwrap();
            } else {
                let list = entry.insert_container("parts", LoroList::new()).unwrap();
                for part in parts {
                    let map = list.insert_container(list.len(), LoroMap::new()).unwrap();
                    for (key, value) in part.as_object().unwrap() {
                        map.insert(key, loro_value_from_json(value)).unwrap();
                    }
                }
            }
            doc.commit();
            agrees(&doc, &[]);
            let whole = doc.read_entries_whole().unwrap();
            assert_eq!(whole.last().map(|entry| entry.id.as_str()), Some("seam"), "{name}: the entry itself reads");
            let found = doc.read_media_paths().unwrap();
            doc.push_message(&with_parts("a2", vec![image_at("/u/own")])).unwrap();
            assert!(doc.read_media_paths().unwrap().images.ends_with(&["/u/own".to_owned()]), "{name}: what came since is named");
            found
        };
        // The same whether its parts are maps of their own or plain values.
        let stops = |name: &str, parts: Vec<serde_json::Value>| {
            let found = stops_as(name, parts.clone(), false);
            assert_eq!(stops_as(name, parts, true), found, "{name}: as plain values");
            found
        };
        let nothing = ChatMediaPaths::default();
        assert_eq!(stops("no id", vec![idless.clone()]), nothing);
        assert_eq!(stops("a title of another type", vec![mistyped.clone(), image("/u/beside")]), nothing);
        assert_eq!(stops("kept as its words", vec![worded, image("/u/beside")]), nothing);
        assert_eq!(stops("beside a good switch", vec![switch.clone(), idless]), nothing);
        assert_eq!(stops("before a good fork", vec![mistyped, good.clone(), image("/u/beside")]), nothing);
        assert_eq!(stops("a part of no known kind", vec![switch.clone(), unkind.clone()]), nothing);
        // A fork's part that lost its `kind`, told by the chat it names.
        for (name, kind) in [("no kind", None), ("a null kind", Some(serde_json::Value::Null)), ("a kind that is a number", Some(7.into()))] {
            let with_kind = |mut part: serde_json::Value| {
                let fields = part.as_object_mut().unwrap();
                fields.remove("kind");
                fields.extend(kind.clone().map(|kind| ("kind".to_owned(), kind)));
                part
            };
            assert_eq!(stops(name, vec![with_kind(good.clone())]), nothing);
            assert_eq!(stops(name, vec![image("/u/before"), with_kind(good.clone()), image("/u/beside")]), nothing);
            // Any other part without one ends nothing.
            let other = with_kind(serde_json::json!({ "id": "p", "text": "words" }));
            assert_eq!(stops(name, vec![other, image("/u/after")]), media(&["/u/source", "/u/after"], &["/u/source-v"]));
        }
        // Whole ones are read as before, and one of no seam ends nothing.
        assert_eq!(stops("a good fork", vec![image("/u/before"), good, image("/u/after")]), media(&["/u/after"], &[]));
        assert_eq!(stops("a good switch", vec![switch, image("/u/after")]), media(&["/u/source", "/u/after"], &["/u/source-v"]));
        assert_eq!(stops("no seam", vec![unkind, image("/u/after")]), media(&["/u/source", "/u/after"], &["/u/source-v"]));
    }

    #[test]
    fn an_empty_transcript_has_nothing() {
        let doc = SessionDoc::init("empty").unwrap();
        agrees(&doc, &["m0"]);
        assert!(!doc.has_entry("m0").unwrap());
        assert_eq!(doc.unanswered_user_entries().unwrap(), None);
        assert_eq!(doc.read_latest_seam_entry().unwrap(), None);
    }

    #[test]
    fn a_growing_chat_agrees_with_the_whole_read_at_every_step() {
        for keep in [true, false] {
            let doc = SessionDoc::init("growing").unwrap();
            doc.set_keep_read_cache(keep);
            for i in 0..30 {
                let entry = match i % 7 {
                    3 => switch(
                        &format!("s{i}"),
                        if i % 2 == 0 { "codex" } else { "claude" },
                    ),
                    4 => image(&format!("i{i}")),
                    5 => fork(&format!("f{i}")),
                    6 => text(&format!("a{i}"), MessageRole::Assistant),
                    _ => text(&format!("u{i}"), MessageRole::User),
                };
                doc.push_message(&entry).unwrap();
                agrees(&doc, &["missing", "u999"]);
            }
            // A seam put above the unanswered messages, as a switch puts it.
            doc.push_message(&text("u-last", MessageRole::User))
                .unwrap();
            let unanswered = doc.unanswered_user_entries().unwrap().unwrap();
            doc.insert_message_before_last(unanswered, &switch("s-late", "gemini"))
                .unwrap();
            agrees(&doc, &[]);
            assert_eq!(
                doc.read_latest_seam_entry().unwrap().map(|e| e.id),
                Some("s-late".into())
            );
            // A reply streaming in: its parts change under the index.
            let mut writer = SegmentWriter::begin(&doc, "reply", "dev", 2).unwrap();
            let mut body = String::new();
            for _ in 0..5 {
                body.push_str("word ");
                writer
                    .sync(&[MessagePart::Text {
                        id: "reply-t".into(),
                        text: body.clone(),
                    }])
                    .unwrap();
                agrees(&doc, &["reply"]);
            }
            writer
                .finish(
                    &[MessagePart::Text {
                        id: "reply-t".into(),
                        text: body,
                    }],
                    MessageStatus::Complete,
                )
                .unwrap();
            agrees(&doc, &[]);
            assert_eq!(
                doc.last_non_user_entry_id().unwrap().as_deref(),
                Some("reply")
            );
            assert_eq!(doc.unanswered_user_entries().unwrap(), Some(0));
        }
    }

    #[test]
    fn odd_items_parse_as_the_whole_read_parses_them() {
        let doc = SessionDoc::init("odd").unwrap();
        doc.push_message(&switch("s0", "codex")).unwrap();
        doc.push_message(&text("u1", MessageRole::User)).unwrap();
        let messages = doc.doc().get_list("messages");
        // No id: salvaged under a stand-in id only its whole parse gives.
        let idless = messages
            .insert_container(messages.len(), LoroMap::new())
            .unwrap();
        idless.insert("role", "user").unwrap();
        idless.insert("createdAt", 3).unwrap();
        // An id that isn't a string, a role no parse reads (the assistant's).
        let numbered = messages
            .insert_container(messages.len(), LoroMap::new())
            .unwrap();
        numbered.insert("id", 42).unwrap();
        numbered.insert("role", "nobody").unwrap();
        // A role kept as text: only the whole parse reads it.
        let texty = messages
            .insert_container(messages.len(), LoroMap::new())
            .unwrap();
        texty.insert("id", "texty").unwrap();
        texty
            .insert_container("role", LoroText::new())
            .unwrap()
            .insert(0, "user")
            .unwrap();
        texty.insert("createdAt", 4).unwrap();
        texty.insert("deviceId", "dev").unwrap();
        // A part that says it's a switch but isn't one (no id): salvaged
        // as something else, so no seam.
        let fake = messages
            .insert_container(messages.len(), LoroMap::new())
            .unwrap();
        fake.insert("id", "fake-seam").unwrap();
        fake.insert("role", "system").unwrap();
        let parts = fake.insert_container("parts", LoroList::new()).unwrap();
        let part = parts.insert_container(0, LoroMap::new()).unwrap();
        part.insert("kind", "switch").unwrap();
        // A part that says it's an image but isn't one (no path): read
        // whole, and no image.
        let bad_image = messages
            .insert_container(messages.len(), LoroMap::new())
            .unwrap();
        bad_image.insert("id", "bad-image").unwrap();
        bad_image.insert("role", "assistant").unwrap();
        let parts = bad_image
            .insert_container("parts", LoroList::new())
            .unwrap();
        let part = parts.insert_container(0, LoroMap::new()).unwrap();
        part.insert("id", "bad-image-p").unwrap();
        part.insert("kind", "image").unwrap();
        // Plain values (never written so): one parses, one doesn't.
        let plain: LoroValue = serde_json::from_value::<LoroValue>(serde_json::json!({
            "id": "plain", "role": "user", "createdAt": 5, "deviceId": "dev",
            "parts": [{ "id": "p", "kind": "fork", "sourceChatId": "x", "sourceTitle": "X" }],
        }))
        .unwrap();
        messages.push(plain).unwrap();
        messages.push("garbage").unwrap();
        // A container no entry parses from.
        messages
            .insert_container(messages.len(), LoroList::new())
            .unwrap();
        doc.commit();
        let whole = doc.read_entries_whole().unwrap();
        let recovered = whole
            .iter()
            .find(|e| e.id.starts_with("recovered-"))
            .unwrap()
            .id
            .clone();
        agrees(&doc, &["recovered-0000000000000000", "42", "garbage"]);
        assert!(
            doc.has_entry(&recovered).unwrap(),
            "the stand-in id is found, as the whole read finds it"
        );
        assert_eq!(
            doc.read_latest_seam_entry().unwrap().map(|e| e.id),
            Some("plain".into())
        );
        // Under the plain seam: the real switch, not the fake one.
        messages.delete(messages.len() - 3, 3).unwrap();
        doc.commit();
        agrees(&doc, &["plain"]);
        assert_eq!(
            doc.read_latest_seam_entry().unwrap().map(|e| e.id),
            Some("s0".into())
        );
        // A role stored as a one-key map parses as that variant:
        // `{"user": null}` is the user's, as the whole read says.
        let mapped = SessionDoc::init("mapped-role").unwrap();
        mapped
            .push_message(&text("reply", MessageRole::Assistant))
            .unwrap();
        mapped.push_message(&text("u1", MessageRole::User)).unwrap();
        let messages = mapped.doc().get_list("messages");
        let entry = messages
            .insert_container(messages.len(), LoroMap::new())
            .unwrap();
        entry.insert("id", "mapped").unwrap();
        let role = serde_json::json!({ "user": null });
        entry
            .insert("role", serde_json::from_value::<LoroValue>(role).unwrap())
            .unwrap();
        entry.insert("createdAt", 6).unwrap();
        entry.insert("deviceId", "dev").unwrap();
        mapped.commit();
        let last = mapped.read_entries_whole().unwrap().pop().map(|e| e.role);
        assert_eq!(last, Some(MessageRole::User));
        agrees(&mapped, &[]);
        assert_eq!(mapped.unanswered_user_entries().unwrap(), Some(2));
        assert_eq!(
            mapped.last_non_user_entry_id().unwrap().as_deref(),
            Some("reply")
        );
    }

    #[test]
    fn changes_made_anywhere_reach_the_index() {
        let doc = SessionDoc::init("changes").unwrap();
        for i in 0..10 {
            doc.push_message(&text(&format!("m{i}"), MessageRole::User))
                .unwrap();
        }
        agrees(&doc, &[]);
        // An id changed in place, straight on the doc.
        let messages = doc.doc().get_list("messages");
        let Some(loro::ValueOrContainer::Container(loro::Container::Map(m3))) = messages.get(3)
        else {
            panic!("m3 is a map");
        };
        m3.insert("id", "renamed").unwrap();
        m3.insert("role", "assistant").unwrap();
        doc.commit();
        agrees(&doc, &["m3", "renamed"]);
        assert!(!doc.has_entry("m3").unwrap());
        assert!(doc.has_entry("renamed").unwrap());
        // Entries taken out.
        messages.delete(0, 2).unwrap();
        doc.commit();
        agrees(&doc, &["m0", "m1"]);
        assert!(!doc.has_entry("m0").unwrap());
        // A peer's entries, imported.
        let peer = SessionDoc::from_doc(LoroDoc::new());
        peer.import(&doc.export_snapshot().unwrap()).unwrap();
        let before = peer.doc().oplog_vv();
        peer.push_message(&text("from-peer", MessageRole::User))
            .unwrap();
        peer.push_message(&switch("peer-seam", "claude")).unwrap();
        doc.import(&peer.export(ExportMode::updates(&before)).unwrap())
            .unwrap();
        agrees(&doc, &["from-peer"]);
        assert!(doc.has_entry("from-peer").unwrap());
        assert_eq!(
            doc.read_latest_seam_entry().unwrap().map(|e| e.id),
            Some("peer-seam".into())
        );
        // Uncommitted ops straight on the doc are seen too.
        m3.insert("id", "renamed-again").unwrap();
        assert!(doc.has_entry("renamed-again").unwrap());
        doc.commit();
        agrees(&doc, &["renamed"]);
    }

    /// The index lives with the doc, built from it: a chat loaded again
    /// (a restart, a reload, an evicted chat reopened) dedupes exactly as
    /// before.
    #[test]
    fn a_reloaded_chat_finds_every_entry_it_had() {
        let doc = SessionDoc::init("reload").unwrap();
        for i in 0..20 {
            let role = if i % 3 == 0 {
                MessageRole::Assistant
            } else {
                MessageRole::User
            };
            doc.push_message(&text(&format!("m{i}"), role)).unwrap();
        }
        doc.push_message(&switch("seam", "codex")).unwrap();
        doc.push_message(&text("waiting", MessageRole::User))
            .unwrap();
        assert!(doc.has_entry("m5").unwrap());
        let snapshot = doc.export_snapshot().unwrap();
        let reloaded = SessionDoc::from_doc(LoroDoc::from_snapshot(&snapshot).unwrap());
        agrees(&reloaded, &["m5", "missing"]);
        let imported = SessionDoc::from_doc(LoroDoc::new());
        imported.import(&snapshot).unwrap();
        agrees(&imported, &["m5", "missing"]);
        for i in 0..20 {
            assert!(reloaded.has_entry(&format!("m{i}")).unwrap());
            assert!(imported.has_entry(&format!("m{i}")).unwrap());
        }
        assert_eq!(reloaded.unanswered_user_entries().unwrap(), Some(1));
        assert_eq!(
            reloaded.last_non_user_entry_id().unwrap().as_deref(),
            Some("seam")
        );
    }

    /// No lookup reads the transcript through the whole read, nor keeps
    /// any of it: on a chat nobody shows, where every whole read is whole.
    #[test]
    fn lookups_read_no_entry_whole_and_keep_nothing() {
        let doc = SessionDoc::init("unwatched").unwrap();
        for i in 0..200 {
            let role = if i % 2 == 0 {
                MessageRole::User
            } else {
                MessageRole::Assistant
            };
            doc.push_message(&text(&format!("m{i}"), role)).unwrap();
        }
        doc.set_keep_read_cache(false);
        let (reads, cached) = (doc.entries_read(), doc.entries_cached());
        for _ in 0..3 {
            assert!(doc.has_entry("m0").unwrap());
            assert!(!doc.has_entry("not-here").unwrap());
            assert_eq!(doc.read_entry("m0").unwrap().map(|e| e.id), Some("m0".into()));
            assert_eq!(doc.read_entry("not-here").unwrap(), None);
            assert_eq!(doc.read_latest_seam_entry().unwrap(), None);
            assert_eq!(
                doc.last_non_user_entry_id().unwrap().as_deref(),
                Some("m199")
            );
            assert_eq!(doc.unanswered_user_entries().unwrap(), Some(0));
            doc.push_message(&text("not-yet", MessageRole::User))
                .unwrap();
            assert!(doc.has_entry("not-yet").unwrap());
            doc.doc().get_list("messages").delete(200, 1).unwrap();
            doc.commit();
        }
        assert_eq!(
            doc.entries_read(),
            reads,
            "no entry read through the cached path"
        );
        assert_eq!(doc.entries_cached(), cached, "nothing kept");
        // And it leaves a read cache in use trusted.
        doc.set_keep_read_cache(true);
        doc.read_entries().unwrap();
        let reads = doc.entries_read();
        doc.has_entry("m7").unwrap();
        doc.read_entry("m7").unwrap();
        doc.read_latest_seam_entry().unwrap();
        doc.read_entries().unwrap();
        assert_eq!(doc.entries_read(), reads);
    }

    /// Every part kind is flagged as it parses: the index's `kind` rules
    /// (`PartKinds::of_kind`) cover what each `MessagePart` variant, written
    /// to the doc, reads back as. The match names every variant, so a new
    /// one (an upstream merge) fails to compile here until it is listed,
    /// and a new kind that parses as a seam or an image fails the check.
    #[test]
    fn every_part_kind_is_flagged_as_it_parses() {
        const VARIANTS: usize = 9;
        let variant = |part: &MessagePart| -> usize {
            match part {
                MessagePart::Text { .. } => 0,
                MessagePart::Image { .. } => 1,
                MessagePart::Visual { .. } => 2,
                MessagePart::Reasoning { .. } => 3,
                MessagePart::Tool { .. } => 4,
                MessagePart::Input { .. } => 5,
                MessagePart::Error { .. } => 6,
                MessagePart::Fork { .. } => 7,
                MessagePart::Switch { .. } => 8,
            }
        };
        let json = |value: serde_json::Value| serde_json::from_value::<MessagePart>(value).unwrap();
        let parts = vec![
            MessagePart::Text {
                id: "t".into(),
                text: "words".into(),
            },
            MessagePart::Image {
                id: "i".into(),
                path: "/uploads/i.png".into(),
                name: "i.png".into(),
                mime_type: "image/png".into(),
            },
            MessagePart::Visual {
                id: "v".into(),
                path: "/v.html".into(),
                title: "V".into(),
            },
            MessagePart::Reasoning {
                id: "r".into(),
                text: "hm".into(),
            },
            json(
                serde_json::json!({"kind": "tool", "id": "c", "call": {"kind": "exec", "command": "ls"}}),
            ),
            json(
                serde_json::json!({"kind": "input", "id": "q", "requestId": "rq", "questions": []}),
            ),
            MessagePart::Error {
                id: "e".into(),
                message: "no".into(),
            },
            MessagePart::Fork {
                id: "f".into(),
                source_chat_id: "s".into(),
                source_title: "S".into(),
            },
            MessagePart::Switch {
                id: "s".into(),
                from: "A".into(),
                to: "B".into(),
                from_harness: Some("codex".into()),
                to_harness: Some("claude-code".into()),
            },
        ];
        let mut seen: Vec<usize> = parts.iter().map(variant).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(
            seen,
            (0..VARIANTS).collect::<Vec<_>>(),
            "a sample of every variant"
        );
        let covers =
            |by: PartKinds, of: PartKinds| {
                (by.seam || !of.seam) && (by.image || !of.image) && (by.visual || !of.visual)
            };
        let doc = SessionDoc::init("kinds").unwrap();
        for (ix, part) in parts.iter().enumerate() {
            let kind = to_doc_part(part).unwrap().kind;
            let parsed = PartKinds::of_parts(std::slice::from_ref(part));
            assert!(
                covers(PartKinds::of_kind(&kind), parsed),
                "kind {kind:?} under-reports {part:?}"
            );
            // And as written to the doc and read back: what the index
            // flags from the stored `kind` covers what the entry parses as.
            let id = format!("e{ix}");
            doc.push_message(&SessionMessageEntry {
                parts: vec![part.clone()],
                ..text(&id, MessageRole::Assistant)
            })
            .unwrap();
            let read = doc.read_entries_whole().unwrap().pop().unwrap();
            assert_eq!(read.id, id);
            assert!(
                covers(PartKinds::of_kind(&kind), PartKinds::of_parts(&read.parts)),
                "kind {kind:?} under-reports {:?} as read back",
                read.parts
            );
            agrees(&doc, &[]);
        }
    }

    /// Lookups take the change lock shared, as every read: under a read
    /// already holding it they don't deadlock.
    #[test]
    fn lookups_run_under_a_held_read_guard() {
        let doc = SessionDoc::init("nested").unwrap();
        doc.push_message(&text("u1", MessageRole::User)).unwrap();
        let _held = doc.read_guard();
        assert!(doc.has_entry("u1").unwrap());
        assert_eq!(doc.unanswered_user_entries().unwrap(), Some(1));
        assert_eq!(doc.last_non_user_entry_id().unwrap(), None);
        assert_eq!(doc.read_latest_seam_entry().unwrap(), None);
    }
}

#[cfg(test)]
mod fresh_fork_tests {
    use super::*;

    fn raw(doc: &SessionDoc) -> Option<String> {
        match doc.doc().get_map("meta").get(FRESH_FORK_META_KEY)? {
            loro::ValueOrContainer::Value(LoroValue::String(s)) => Some(s.to_string()),
            _ => None,
        }
    }

    fn put_raw(doc: &SessionDoc, value: impl Into<LoroValue>) {
        doc.doc()
            .get_map("meta")
            .insert(FRESH_FORK_META_KEY, value)
            .unwrap();
        doc.commit();
    }

    fn pending(through: &str) -> FreshFork {
        FreshFork {
            through: Some(through.into()),
            pending: true,
            ..Default::default()
        }
    }

    #[test]
    fn a_doc_without_the_marker_has_none() {
        let doc = SessionDoc::init("chat").unwrap();
        assert_eq!(doc.fresh_fork(), None);
    }

    #[test]
    fn set_read_and_clear_round_trip_and_commit() {
        let doc = SessionDoc::init("chat").unwrap();
        let fork = pending("entry-9");
        doc.set_fresh_fork(&fork).unwrap();
        assert_eq!(doc.fresh_fork(), Some(fork.clone()));
        assert_eq!(doc.pending_changes(), 0, "committed under its own hold");
        // The wire shape older binaries wrote, and read: one JSON string.
        assert_eq!(
            raw(&doc).as_deref(),
            Some(r#"{"through":"entry-9","pending":true}"#)
        );

        // The same marker again makes no op at all.
        let before = doc.doc().oplog_vv();
        doc.set_fresh_fork(&fork).unwrap();
        assert_eq!(doc.doc().oplog_vv(), before);

        doc.clear_fresh_fork().unwrap();
        assert_eq!(doc.fresh_fork(), None);
        assert_eq!(raw(&doc), None);
        assert_eq!(doc.pending_changes(), 0);
        // Clearing twice is a no-op.
        let before = doc.doc().oplog_vv();
        doc.clear_fresh_fork().unwrap();
        assert_eq!(doc.doc().oplog_vv(), before);
    }

    #[test]
    fn a_settled_marker_keeps_its_cut_and_one_holding_nothing_is_dropped() {
        let doc = SessionDoc::init("chat").unwrap();
        let settled = FreshFork {
            through: Some("entry-9".into()),
            pending: false,
            ..Default::default()
        };
        doc.set_fresh_fork(&settled).unwrap();
        assert_eq!(doc.fresh_fork(), Some(settled));
        // A restart of an empty chat: nothing to cut, a start still owed.
        let empty_chat = FreshFork {
            through: None,
            pending: true,
            ..Default::default()
        };
        doc.set_fresh_fork(&empty_chat).unwrap();
        assert_eq!(doc.fresh_fork(), Some(empty_chat));
        // Settled with nothing cut: the key goes.
        doc.set_fresh_fork(&FreshFork::default()).unwrap();
        assert_eq!(raw(&doc), None);
        assert_eq!(doc.fresh_fork(), None);
    }

    #[test]
    fn markers_already_kept_read_as_before() {
        let doc = SessionDoc::init("chat").unwrap();
        // What `start_fresh` wrote before the marker moved here.
        put_raw(&doc, r#"{"through":"entry-9","pending":true}"#);
        assert_eq!(doc.fresh_fork(), Some(pending("entry-9")));
        // A missing field reads as its default; an unknown one is ignored.
        put_raw(&doc, r#"{"through":"entry-9","later":1}"#);
        assert_eq!(
            doc.fresh_fork(),
            Some(FreshFork {
                through: Some("entry-9".into()),
                pending: false,
                ..Default::default()
            })
        );
        // Unreadable, or not a string: none.
        put_raw(&doc, "not json");
        assert_eq!(doc.fresh_fork(), None);
        put_raw(&doc, true);
        assert_eq!(doc.fresh_fork(), None);
        // A write replaces an unreadable one, and a clear drops it.
        doc.set_fresh_fork(&pending("entry-1")).unwrap();
        assert_eq!(doc.fresh_fork(), Some(pending("entry-1")));
        put_raw(&doc, "not json");
        doc.clear_fresh_fork().unwrap();
        assert_eq!(raw(&doc), None);
    }

    fn with_prior(fork: FreshFork, through: Option<&str>) -> FreshFork {
        FreshFork {
            prior: Some(PriorCut {
                through: through.map(Into::into),
            }),
            ..fork
        }
    }

    /// The cut before a pending one: known to be some entry, known to be
    /// nothing, and not known are three things, on the wire and read back.
    #[test]
    fn the_cut_before_reads_back_as_it_was_known() {
        let doc = SessionDoc::init("chat").unwrap();
        for (fork, wire) in [
            (
                with_prior(pending("entry-9"), Some("entry-2")),
                r#"{"through":"entry-9","pending":true,"prior":{"through":"entry-2"}}"#,
            ),
            (
                with_prior(pending("entry-9"), None),
                r#"{"through":"entry-9","pending":true,"prior":{"through":null}}"#,
            ),
            // Not known: exactly what older engines wrote.
            (
                pending("entry-9"),
                r#"{"through":"entry-9","pending":true}"#,
            ),
        ] {
            doc.set_fresh_fork(&fork).unwrap();
            assert_eq!(raw(&doc).as_deref(), Some(wire));
            assert_eq!(doc.fresh_fork(), Some(fork.clone()));
            let reloaded = SessionDoc::from_doc(LoroDoc::new());
            reloaded.import(&doc.export_snapshot().unwrap()).unwrap();
            assert_eq!(reloaded.fresh_fork(), Some(fork));
        }
        // What another engine may write reads as plainly.
        put_raw(&doc, r#"{"through":"entry-9","pending":true,"prior":{}}"#);
        assert_eq!(
            doc.fresh_fork(),
            Some(with_prior(pending("entry-9"), None))
        );
        put_raw(&doc, r#"{"through":"entry-9","pending":true,"prior":null}"#);
        assert_eq!(doc.fresh_fork(), Some(pending("entry-9")));
        // It alone keeps no marker.
        let settled = with_prior(FreshFork::default(), Some("entry-2"));
        assert!(!settled.holds());
        doc.set_fresh_fork(&settled).unwrap();
        assert_eq!(raw(&doc), None);
    }

    /// An engine from before the cut before was kept, as it reads a marker.
    #[test]
    fn an_older_engine_reads_a_marker_with_the_cut_before() {
        #[derive(Debug, PartialEq, Default, Deserialize)]
        #[serde(default)]
        struct Older {
            through: Option<String>,
            pending: bool,
        }
        let doc = SessionDoc::init("chat").unwrap();
        doc.set_fresh_fork(&with_prior(pending("entry-9"), Some("entry-2")))
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Older>(&raw(&doc).unwrap()).unwrap(),
            Older {
                through: Some("entry-9".into()),
                pending: true
            }
        );
    }

    fn message(id: &str, role: MessageRole, text: &str) -> SessionMessageEntry {
        SessionMessageEntry {
            id: id.into(),
            role,
            parts: vec![MessagePart::Text {
                id: "t0".into(),
                text: text.into(),
            }],
            created_at: 1,
            device_id: "dev".into(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        }
    }

    fn chat(entries: &[&str]) -> SessionDoc {
        let doc = SessionDoc::init("chat").unwrap();
        for id in entries {
            let role = if id.starts_with('m') {
                MessageRole::User
            } else {
                MessageRole::Assistant
            };
            doc.push_message(&message(id, role, "as first sent")).unwrap();
        }
        doc
    }

    fn ids(doc: &SessionDoc) -> Vec<String> {
        let entries = doc.read_entries().unwrap();
        entries.into_iter().map(|entry| entry.id).collect()
    }

    /// A message sent again under its id goes below the pending cut, once,
    /// with the words it is sent with now; every other entry, the marker
    /// and what a reload reads stay right.
    #[test]
    fn a_message_sent_again_goes_below_the_cut_it_sat_above() {
        let doc = chat(&["m1", "a1", "m2", "a2"]);
        let fork = with_prior(pending("a2"), None);
        doc.set_fresh_fork(&fork).unwrap();
        // (The entry index and the read cache are warm.)
        assert!(doc.has_entry("m2").unwrap());
        assert_eq!(ids(&doc), ["m1", "a1", "m2", "a2"]);

        let again = message("m2", MessageRole::User, "with all that came before");
        assert_eq!(
            doc.resend_below_cut(&fork, &again).unwrap(),
            Some(fork.clone())
        );
        assert_eq!(doc.pending_changes(), 0, "committed under its own hold");
        assert_eq!(ids(&doc), ["m1", "a1", "a2", "m2"]);
        assert_eq!(doc.read_last_entry().unwrap(), Some(again.clone()));
        assert_eq!(doc.fresh_fork(), Some(fork.clone()));
        assert!(doc.has_entry("m2").unwrap());
        let reloaded = SessionDoc::from_doc(LoroDoc::new());
        reloaded.import(&doc.export_snapshot().unwrap()).unwrap();
        assert_eq!(ids(&reloaded), ["m1", "a1", "a2", "m2"]);

        // Below it now: nothing moves again, and no op is made.
        let before = doc.doc().oplog_vv();
        assert_eq!(doc.resend_below_cut(&fork, &again).unwrap(), None);
        assert_eq!(doc.doc().oplog_vv(), before);
    }

    /// Cut off with no reply, the message is the cut's own entry (and may be
    /// the one before's too): each names the entry before it instead, so
    /// neither moves down with it.
    #[test]
    fn a_cut_named_by_the_message_sent_again_stays_where_it_was() {
        let doc = chat(&["m1", "a1", "m2"]);
        let fork = with_prior(pending("m2"), Some("m2"));
        doc.set_fresh_fork(&fork).unwrap();
        let moved = doc
            .resend_below_cut(&fork, &message("m2", MessageRole::User, "whole"))
            .unwrap();
        let expected = with_prior(pending("a1"), Some("a1"));
        assert_eq!(moved, Some(expected.clone()));
        assert_eq!(doc.fresh_fork(), Some(expected));
        assert_eq!(ids(&doc), ["m1", "a1", "m2"]);

        // The chat's only entry: nothing is left above the cut.
        let doc = chat(&["m1"]);
        let fork = with_prior(pending("m1"), None);
        doc.set_fresh_fork(&fork).unwrap();
        let moved = doc
            .resend_below_cut(&fork, &message("m1", MessageRole::User, "whole"))
            .unwrap();
        let expected = with_prior(
            FreshFork {
                pending: true,
                ..Default::default()
            },
            None,
        );
        assert_eq!(moved, Some(expected.clone()));
        assert_eq!(doc.fresh_fork(), Some(expected));
        assert_eq!(ids(&doc), ["m1"]);
    }

    /// Nothing moves for a message the transcript lacks, a settled restart,
    /// a cut of nothing, or one whose entry is gone.
    #[test]
    fn a_message_moves_only_from_above_a_pending_cut() {
        let doc = chat(&["m1", "a1", "m2", "a2"]);
        let before = doc.doc().oplog_vv();
        let settled = FreshFork {
            through: Some("a2".into()),
            ..Default::default()
        };
        let nothing_cut = FreshFork {
            pending: true,
            ..Default::default()
        };
        for (fork, id) in [
            (pending("a2"), "m3"),
            (settled, "m2"),
            (nothing_cut, "m2"),
            (pending("gone"), "m2"),
            (pending("a1"), "m2"),
        ] {
            let again = message(id, MessageRole::User, "whole");
            assert_eq!(doc.resend_below_cut(&fork, &again).unwrap(), None, "{fork:?}");
        }
        assert_eq!(doc.doc().oplog_vv(), before);
    }

    #[test]
    fn the_marker_outlives_a_reload() {
        let doc = SessionDoc::init("chat").unwrap();
        doc.set_fresh_fork(&pending("entry-9")).unwrap();
        let reloaded = SessionDoc::from_doc(LoroDoc::new());
        reloaded.import(&doc.export_snapshot().unwrap()).unwrap();
        assert_eq!(reloaded.fresh_fork(), Some(pending("entry-9")));
        // A settle there, then another reload: the cut stays.
        let settled = FreshFork {
            through: Some("entry-9".into()),
            pending: false,
            ..Default::default()
        };
        reloaded.set_fresh_fork(&settled).unwrap();
        let again = SessionDoc::from_doc(LoroDoc::new());
        again.import(&reloaded.export_snapshot().unwrap()).unwrap();
        assert_eq!(again.fresh_fork(), Some(settled));
    }

    /// The marker's writes take the change lock before their first op: while
    /// another thread reads, neither a set nor a clear has made any op yet,
    /// and both finish once the read lets go.
    #[test]
    fn writes_wait_for_the_change_lock_before_their_first_op() {
        use std::sync::Arc;
        use std::time::Duration;
        let doc = Arc::new(SessionDoc::init("chat").unwrap());
        for set in [true, false] {
            let before = doc.doc().oplog_vv();
            let read = doc.read_guard();
            let (done, wrote) = std::sync::mpsc::channel();
            let other = Arc::clone(&doc);
            std::thread::spawn(move || {
                let result = if set {
                    other.set_fresh_fork(&pending("entry-9"))
                } else {
                    other.clear_fresh_fork()
                };
                let _ = done.send(result.is_ok());
            });
            assert!(
                wrote.recv_timeout(Duration::from_millis(150)).is_err(),
                "the write must wait for the read"
            );
            assert_eq!(doc.doc().oplog_vv(), before, "no op before the lock");
            assert_eq!(doc.pending_changes(), 0);
            drop(read);
            assert!(
                wrote
                    .recv_timeout(Duration::from_secs(10))
                    .expect("the write still waits after the read let go"),
                "the write failed"
            );
            assert_eq!(doc.pending_changes(), 0);
            assert_eq!(doc.fresh_fork().is_some(), set);
        }
    }
}
