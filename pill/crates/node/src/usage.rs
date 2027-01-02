//! Usage read from harnesses' own transcripts: history from before Pill,
//! and sessions run outside it.
//!
//! The importer runs beside the index of past sessions (`sessions`), on the
//! same folders the hub asked the node to read, and only on the harnesses
//! whose transcripts say what each request used: Claude Code, Codex,
//! OpenCode, Antigravity (its ACP server's folder and the CLI 1.5's,
//! `~/.gemini/antigravity-cli/conversations`, alike), Pi and Muse Code; and
//! Hermes, whose store says what each session used of each model, summed. A
//! folder of a harness whose sessions are not read (Muse, Hermes) is read
//! for its usage alone, and lists no session; a file that holds usage and no
//! message (a Codex rollout of `token_count` events alone) has its usage
//! read and is no session either (`crate::past::NOTHING_SAID`). Each file
//! has a cursor in `sessions.sqlite3`:
//!
//! - its size and time unchanged: nothing of it is read (a SQLite file's
//!   header and logs, too: [`sqlite_stamp`]);
//! - grown, with the 4 KiB before the cursor as they were (`tail_hash`):
//!   only what was added is read, and a last line not yet whole waits;
//! - shrunk, another file under the same name, or the bytes before the
//!   cursor changed: read again from the start. Every event has a key the
//!   hub keeps once, so reading twice counts once.
//!
//! A file read again from its start never sends again what it sent before
//! and the hub may no longer hold: each cursor keeps the time of the newest
//! event it sent (`high_ms`), and an event no newer than that and older than
//! [`RESEND_MS`] is left out.
//!
//! A line is looked at only when it holds the harness's marker (`"usage"`,
//! `"token_count"`), and then only the fields needed are parsed. A file is
//! read with the store let go of; what it found goes into the node's queue
//! (`usage_out`) in the same transaction that moves the cursor, and only if
//! nothing else moved the cursor meanwhile. The queue goes to the hub in
//! numbered batches, under the queue's epoch (made with the store); the hub
//! says the last it holds of that epoch and the node lets go of them. The
//! queue holds at most [`QUEUE_MOST`] events: past that, reading waits for
//! the hub to take them.
//!
//! Every file under a folder is looked at (one `stat` each, and for a SQLite
//! file a few bytes of its header, write-ahead log and WAL index too:
//! [`sqlite_stamp`]): a file grown in a folder whose time did not change
//! (`codex resume` appends) is found.
//!
//! Antigravity keeps each session as a SQLite file, a row of `gen_metadata`
//! for each request with what it used (protocol buffers, read with no
//! schema: [`crate::protobuf`]). Its cursor is the next row to read; the
//! file and its write-ahead log together are its size and time. A `.db`
//! beside them with no `gen_metadata` holds no request, and is passed over
//! until it changes.
//!
//! Muse writes each session (and each subagent's) as `session.jsonl`, an
//! event a line; a request is its `model_completed` event, with its usage
//! and how long it took ([`muse_event`]).
//!
//! OpenCode 2 keeps its sessions in a store of its own, which is never
//! opened here: its own commands list them (`opencode api session.list
//! --standalone`, newest change first, walked down to where the last walk
//! began, over more than one look where the list is long) and print each
//! changed one (`opencode session export --standalone`), a request a
//! finished assistant message ([`import_opencode_cli`]). Its store's size
//! and time alone say when to ask again. The node's own OpenCode runs are
//! counted from their run's events instead (`crate::run_usage`).
//!
//! Pi writes each session as `<time>_<id>.jsonl`, an entry a line; a request
//! is an assistant `message` entry with its `usage` ([`pi_event`]).
//!
//! Hermes keeps one SQLite store, `state.db` (and one per profile): what each
//! session used of each model in `session_model_usage`, summed, and each
//! session's own sums in `sessions`, of which what its models' rows do not
//! hold is the session's own. Each growth of a sum is sent keyed by its
//! running count of calls, so a store read again from nothing sends only
//! keys already sent. Its cursor is the newest time a sum was last added to
//! ([`scan_hermes`]).

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::usage::{dedupe_key, from_anthropic, from_codex, from_opencode, ImportProgress, ImportedUsage, Tokens};
use pill_proto::wire::{NodeFrame, UsageFrame};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::host_probes::Stopped;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS usage_cursor (
    path TEXT PRIMARY KEY,
    harness TEXT NOT NULL,
    dev INTEGER,
    inode INTEGER,
    size INTEGER NOT NULL,
    mtime_ns INTEGER NOT NULL,
    offset INTEGER NOT NULL,
    tail_hash BLOB NOT NULL,
    schema INTEGER NOT NULL,
    state TEXT NOT NULL DEFAULT '{}'
);
CREATE TABLE IF NOT EXISTS usage_dir (
    path TEXT PRIMARY KEY,
    mtime_ns INTEGER NOT NULL,
    newest_ns INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS usage_store (
    path TEXT PRIMARY KEY,
    last_rowid INTEGER NOT NULL,
    size INTEGER NOT NULL,
    mtime_ns INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS usage_pending (
    path TEXT NOT NULL,
    row INTEGER NOT NULL,
    since_ms INTEGER NOT NULL,
    PRIMARY KEY (path, row)
);
CREATE TABLE IF NOT EXISTS usage_out (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    body TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS usage_dead (
    seq INTEGER PRIMARY KEY,
    body TEXT NOT NULL,
    at_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS usage_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
";

/// Makes the importer's tables, brings an older store's up to date, and
/// returns the queue's epoch: made once, with the store, so a store made
/// again numbers its queue in a new one.
pub fn migrate(db: &Connection) -> rusqlite::Result<String> {
    db.execute_batch(SCHEMA)?;
    let has_high: bool = db.prepare("SELECT 1 FROM pragma_table_info('usage_cursor') WHERE name = 'high_ms'")?.exists([])?;
    if !has_high {
        db.execute_batch("ALTER TABLE usage_cursor ADD COLUMN high_ms INTEGER NOT NULL DEFAULT 0")?;
    }
    let held: Option<String> = db.query_row("SELECT value FROM usage_meta WHERE key = 'epoch'", [], |row| row.get(0)).optional()?;
    match held {
        Some(epoch) if !epoch.is_empty() => Ok(epoch),
        _ => {
            let epoch = uuid::Uuid::new_v4().to_string();
            db.execute("INSERT OR REPLACE INTO usage_meta (key, value) VALUES ('epoch', ?1)", [&epoch])?;
            Ok(epoch)
        }
    }
}

/// The bytes before a cursor that are checked to be as they were.
const TAIL: u64 = 4096;
/// Read this much of a file at a time.
const CHUNK: usize = 8 << 20;
/// Events in one batch to the hub.
const BATCH: usize = 2_000;
/// The most events the queue holds: past this, files wait to be read (their
/// cursors stay) until the hub has taken some.
pub const QUEUE_MOST: u64 = 250_000;
/// The most batches kept of those the hub would not take.
const DEAD_MOST: i64 = 20_000;
/// A file read again from its start leaves out what it sent before that is
/// older than this: the hub keeps its events 90 days, and may no longer
/// know it has them.
pub const RESEND_MS: i64 = 85 * 24 * 3600 * 1000;
/// Claude answers whose last sum is kept in a file's state.
const SENT_MOST: usize = 64;

/// Reads of transcript bytes, counted: a file whose size and time did not
/// change costs none.
pub static READS: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// The harnesses whose transcripts are read, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extract {
    /// Claude Code: assistant lines with `message.usage`.
    Claude,
    /// Codex: `token_count` events, their per-turn `last_token_usage`.
    Codex,
    /// OpenCode's older store: one JSON file per message.
    OpenCodeFile,
    /// Antigravity: a SQLite file per session, a row for each request.
    Antigravity,
    /// Muse Code: a `session.jsonl` of events per session (and per
    /// subagent), a `model_completed` event for each request.
    Muse,
    /// Hermes: one SQLite store (`state.db`, and one per profile) holding
    /// what each session used of each model, summed: no request of its own.
    Hermes,
    /// Pi: a `.jsonl` of entries per session (`<folder>/<time>_<id>.jsonl`),
    /// an assistant `message` entry with its `usage` for each request.
    Pi,
}

impl Extract {
    pub fn of(harness: &str) -> Option<Extract> {
        match harness {
            "claude-code" | "claude" => Some(Extract::Claude),
            "codex" => Some(Extract::Codex),
            "opencode" => Some(Extract::OpenCodeFile),
            "antigravity" => Some(Extract::Antigravity),
            "muse" => Some(Extract::Muse),
            "hermes" => Some(Extract::Hermes),
            "pi" => Some(Extract::Pi),
            _ => None,
        }
    }

    fn harness(self) -> &'static str {
        match self {
            Extract::Claude => "claude-code",
            Extract::Codex => "codex",
            Extract::OpenCodeFile => "opencode",
            Extract::Antigravity => "antigravity",
            Extract::Muse => "muse",
            Extract::Hermes => "hermes",
            Extract::Pi => "pi",
        }
    }

    /// Kept as a SQLite file, read by its rows: its write-ahead log is part
    /// of it.
    fn sqlite(self) -> bool {
        matches!(self, Extract::Antigravity | Extract::Hermes)
    }

    /// The version of this extractor: a newer one reads its files again.
    fn schema(self) -> i64 {
        match self {
            Extract::Claude => 1,
            Extract::Codex => 1,
            Extract::OpenCodeFile => 1,
            Extract::Antigravity => 1,
            Extract::Muse => 1,
            Extract::Hermes => 1,
            Extract::Pi => 1,
        }
    }

    fn marker(self) -> &'static [u8] {
        match self {
            Extract::Claude => b"\"usage\"",
            Extract::Codex => b"\"token_count\"",
            Extract::OpenCodeFile => b"\"tokens\"",
            Extract::Muse => b"\"model_completed\"",
            Extract::Pi => b"\"usage\"",
            // Read by their rows, not their lines.
            Extract::Antigravity | Extract::Hermes => b"",
        }
    }

    /// Whether a path is one of this harness's transcripts.
    fn takes(self, path: &Path) -> bool {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        match self {
            Extract::Claude => name.ends_with(".jsonl"),
            Extract::Codex => name.starts_with("rollout-") && name.ends_with(".jsonl"),
            Extract::OpenCodeFile => name.ends_with(".json") && path.components().any(|c| c.as_os_str() == "message"),
            Extract::Antigravity => name.ends_with(".db"),
            Extract::Muse => name == "session.jsonl",
            Extract::Hermes => name == "state.db",
            Extract::Pi => name.ends_with(".jsonl"),
        }
    }

    /// A file's size and time as its cursor keeps them: for a SQLite file,
    /// with its write-ahead log's, where what was written last waits.
    fn size_and_time(self, path: &Path, meta: &std::fs::Metadata) -> (i64, i64) {
        let (size, mtime) = (meta.len() as i64, mtime_ns(meta));
        if !self.sqlite() {
            return (size, mtime);
        }
        match std::fs::metadata(crate::past::sidecars(path)("-wal")) {
            Ok(log) => (size + log.len() as i64, mtime.max(mtime_ns(&log))),
            Err(_) => (size, mtime),
        }
    }

    /// The transcript a changed file is part of: a SQLite file's own, for
    /// its write-ahead log.
    pub(crate) fn transcript_of(self, path: &Path) -> PathBuf {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        match name.strip_suffix("-wal").filter(|_| self.sqlite()) {
            Some(file) if !file.is_empty() => path.with_file_name(file),
            _ => path.to_owned(),
        }
    }
}

/// What a file's reading carries from one read to the next.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    /// Muse: the provider its run was set to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provider: Option<String>,
    /// Codex: the running total last seen, so an event that repeats it adds
    /// nothing.
    #[serde(default)]
    total: u64,
    /// Lines read so far.
    #[serde(default)]
    line: u64,
    /// Claude: the answers last sent and their sums. An answer's blocks can
    /// fall either side of a read: a later block of one sent before is sent
    /// again with its larger sums (the hub adds only what grew), the same
    /// sums again are not.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sent: Vec<(String, u64)>,
    /// Hermes: the most each sum was when last sent (input, output,
    /// reasoning, cache read, cache write, calls), by its key, so only what
    /// grew past it is sent. A read where only calls grew (calls with no
    /// tokens) leaves it, so those calls' marks go with the next growth.
    /// Lost, a read from nothing sends the whole sums under marks already
    /// sent; but calls made since the last read take an even share of the
    /// whole sum, not what they used ([`scan_hermes`] says how far off).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    sums: BTreeMap<String, [u64; 6]>,
}

impl FileState {
    /// Leaves out the answers already sent with these sums or more, and
    /// keeps what is sent now.
    fn only_grown(&mut self, events: &mut Vec<ImportedUsage>) {
        events.retain(|event| {
            if !event.key.starts_with("msg:") {
                return true;
            }
            let total = event.tokens.total();
            match self.sent.iter_mut().find(|(key, _)| *key == event.key) {
                Some((_, sent)) if *sent >= total => false,
                Some((_, sent)) => {
                    *sent = total;
                    true
                }
                None => {
                    self.sent.push((event.key.clone(), total));
                    true
                }
            }
        });
        if self.sent.len() > SENT_MOST {
            let cut = self.sent.len() - SENT_MOST;
            self.sent.drain(..cut);
        }
    }
}

fn project_of(cwd: &str) -> Option<String> {
    Path::new(cwd.trim_end_matches('/')).file_name().and_then(|n| n.to_str()).map(str::to_owned).filter(|n| !n.is_empty())
}

/// `2026-11-18T10:00:00.000Z` (or with an offset) as unix milliseconds.
pub fn parse_time(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || (b[10] != b'T' && b[10] != b' ') || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let num = |from: usize, to: usize| -> Option<i64> { text.get(from..to)?.parse::<i64>().ok() };
    let (year, month, day) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (hour, minute, second) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    let mut at = 19;
    let mut millis = 0;
    if b.get(at) == Some(&b'.') {
        let start = at + 1;
        at = start;
        while at < b.len() && b[at].is_ascii_digit() {
            at += 1;
        }
        let digits = &text[start..at];
        let padded = format!("{:0<3}", &digits[..digits.len().min(3)]);
        millis = padded.parse::<i64>().ok()?;
    }
    let offset_min = match b.get(at) {
        None | Some(b'Z') | Some(b'z') => 0,
        Some(sign @ (b'+' | b'-')) => {
            let hours = num(at + 1, at + 3)?;
            let minutes = if b.get(at + 3) == Some(&b':') { num(at + 4, at + 6)? } else { num(at + 3, at + 5).unwrap_or(0) };
            let total = hours * 60 + minutes;
            if *sign == b'+' { total } else { -total }
        }
        _ => return None,
    };
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 86_400 + hour * 3600 + minute * 60 + second) - offset_min * 60) * 1000 + millis)
}

#[derive(Deserialize)]
struct ClaudeLine<'a> {
    #[serde(rename = "type", borrow, default)]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    timestamp: Option<Cow<'a, str>>,
    #[serde(rename = "sessionId", borrow, default)]
    session: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    cwd: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    message: Option<ClaudeMessage<'a>>,
}

#[derive(Deserialize)]
struct ClaudeMessage<'a> {
    #[serde(borrow, default)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    model: Option<Cow<'a, str>>,
    #[serde(default)]
    usage: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct CodexLine<'a> {
    #[serde(borrow, default)]
    timestamp: Option<Cow<'a, str>>,
    #[serde(rename = "type", borrow, default)]
    kind: Option<Cow<'a, str>>,
    #[serde(default)]
    payload: Option<serde_json::Value>,
}

/// A line of a Muse session: an event of the session's stream.
#[derive(Deserialize)]
struct MuseLine<'a> {
    #[serde(borrow, default)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    stream: Option<MuseStream<'a>>,
    /// Unix microseconds.
    #[serde(default)]
    recorded_at: Option<i64>,
    #[serde(borrow, default)]
    payload_type: Option<Cow<'a, str>>,
    #[serde(default)]
    payload: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct MuseStream<'a> {
    #[serde(borrow, default)]
    id: Option<Cow<'a, str>>,
}

/// One Muse request, from its `model_completed` event: `usage` holds the
/// whole prompt in `input_tokens`, the parts read from and written to the
/// cache in `cached_tokens` (`cache_read_tokens` in newer ones) and
/// `cache_write_tokens`, and the reasoning inside `output_tokens`. The same
/// reading as the harness's of its live `session/tokenUsage`.
fn muse_event(line: &[u8], state: &mut FileState) -> Option<ImportedUsage> {
    let parsed = serde_json::from_slice::<MuseLine>(line).ok()?;
    if let Some(session) = parsed.stream.as_ref().and_then(|stream| stream.id.as_deref()).filter(|id| !id.is_empty()) {
        state.session = Some(session.to_owned());
    }
    let event = parsed.payload.as_ref()?.get("event")?;
    if event.get("kind").and_then(|k| k.as_str()) != Some("model_completed") {
        return None;
    }
    let usage = event.get("usage").filter(|usage| usage.is_object())?;
    let n = |key: &str| usage.get(key).and_then(serde_json::Value::as_u64).unwrap_or(0);
    let cached = n("cached_tokens").max(n("cache_read_tokens"));
    let written = n("cache_write_tokens");
    let output = n("output_tokens");
    let tokens = Tokens {
        input: n("input_tokens").saturating_sub(cached).saturating_sub(written),
        output,
        reasoning: n("reasoning_tokens").min(output),
        cache_read: cached,
        cache_write_short: written,
        cache_write_long: 0,
    };
    let at = parsed.recorded_at.filter(|at| *at > 0)? / 1000;
    if tokens.is_empty() {
        return None;
    }
    let model = event
        .get("model")
        .and_then(|m| m.as_str())
        .and_then(crate::run_usage::real_model)
        .or_else(|| state.model.as_deref().and_then(crate::run_usage::real_model))
        .map_or_else(|| "unknown".into(), str::to_owned);
    let session = state.session.clone().unwrap_or_default();
    let key = match parsed.id.as_deref().filter(|id| !id.is_empty()) {
        Some(id) => format!("imp:muse:{session}:{id}"),
        None => imported_key("muse", &session, &state.line.to_string(), &model, at, &tokens),
    };
    Some(ImportedUsage {
        key,
        at,
        harness: "muse".into(),
        provider: state.provider.clone(),
        model: Some(model),
        session: Some(session),
        project: state.project.clone(),
        tokens,
        gen_ms: event.get("duration_ms").and_then(serde_json::Value::as_u64).unwrap_or(0),
        speed: None,
        thread: None,
        account: None,
    })
}

/// What a Muse line that is no request says of the ones after it: the
/// model and provider its run was set to, the folder it works in.
fn muse_context(line: &[u8], state: &mut FileState) {
    let Ok(parsed) = serde_json::from_slice::<MuseLine>(line) else { return };
    let Some(record) = parsed.payload.as_ref().and_then(|payload| payload.get("record")) else { return };
    let text = |key: &str| record.get(key).and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(str::to_owned);
    let model_id = || record.get("model_id").and_then(|v| v.as_str()).and_then(crate::run_usage::real_model).map(str::to_owned);
    match parsed.payload_type.as_deref() {
        Some("run.model.configured") => {
            if let Some(model) = model_id() {
                state.model = Some(model);
            }
            if let Some(provider) = text("provider_id") {
                state.provider = Some(provider);
            }
        }
        Some("runtime.session.metadata") => {
            // One folder, or (in newer ones) a list of them: the first.
            let root = text("workspace_root").or_else(|| record.get("workspace_roots")?.as_array()?.iter().find_map(|v| v.as_str().filter(|v| !v.is_empty())).map(str::to_owned));
            if let Some(project) = root.as_deref().and_then(project_of) {
                state.project = Some(project);
            }
            if state.provider.is_none() {
                state.provider = text("provider_id");
            }
            // The run's own model, where no line set it.
            if state.model.is_none() {
                state.model = model_id();
            }
        }
        _ => {}
    }
}

/// A line of a Pi session: one entry of its tree.
#[derive(Deserialize)]
struct PiLine<'a> {
    #[serde(rename = "type", borrow, default)]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    timestamp: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    cwd: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    provider: Option<Cow<'a, str>>,
    #[serde(rename = "modelId", borrow, default)]
    model_id: Option<Cow<'a, str>>,
    #[serde(default)]
    message: Option<serde_json::Value>,
}

/// One Pi request, from its assistant `message` entry: `usage` holds the
/// prompt's fresh part in `input` (what the cache served and took apart,
/// in `cacheRead` and `cacheWrite`) and the reasoning inside `output`.
/// Its provider and model are the message's own; its time the entry's (when
/// the answer was written), else when the request began and how long it
/// took.
fn pi_event(line: &[u8], state: &mut FileState) -> Option<ImportedUsage> {
    let parsed = serde_json::from_slice::<PiLine>(line).ok()?;
    if parsed.kind.as_deref() != Some("message") {
        return None;
    }
    let message = parsed.message.as_ref()?;
    if message.get("role").and_then(|r| r.as_str()) != Some("assistant") {
        return None;
    }
    let usage = message.get("usage").filter(|usage| usage.is_object())?;
    let n = |key: &str| usage.get(key).and_then(serde_json::Value::as_u64).unwrap_or(0);
    let output = n("output");
    let tokens = Tokens { input: n("input"), output, reasoning: n("reasoning").min(output), cache_read: n("cacheRead"), cache_write_short: n("cacheWrite"), cache_write_long: 0 };
    if tokens.is_empty() {
        return None;
    }
    let gen_ms = message.get("durationMs").and_then(serde_json::Value::as_u64).unwrap_or(0);
    let began = message.get("timestamp").and_then(serde_json::Value::as_i64);
    let at = parsed.timestamp.as_deref().and_then(parse_time).or_else(|| began.map(|began| began + gen_ms as i64))?;
    let text = |key: &str| message.get(key).and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(str::to_owned);
    let model = text("model").or_else(|| state.model.clone()).unwrap_or_else(|| "unknown".into());
    let provider = text("provider").or_else(|| state.provider.clone());
    let session = state.session.clone().unwrap_or_default();
    let entry = parsed.id.as_deref().filter(|id| !id.is_empty()).map(str::to_owned).unwrap_or_else(|| state.line.to_string());
    let key = dedupe_key(provider.as_deref(), Some(&model), message.get("responseId").and_then(|id| id.as_str()), None, || format!("imp:pi:{session}:{entry}"));
    Some(ImportedUsage {
        key,
        at,
        harness: "pi".into(),
        provider,
        model: Some(model),
        session: Some(session),
        project: state.project.clone(),
        tokens,
        gen_ms,
        speed: None,
        thread: None,
        account: None,
    })
}

/// What a Pi entry that is no request says of the ones after it: the
/// session's id and folder (its header), the model it was set to.
fn pi_context(line: &[u8], state: &mut FileState) {
    let Ok(parsed) = serde_json::from_slice::<PiLine>(line) else { return };
    match parsed.kind.as_deref() {
        Some("session") => {
            if let Some(id) = parsed.id.as_deref().filter(|id| !id.is_empty()) {
                state.session = Some(id.to_owned());
            }
            if let Some(project) = parsed.cwd.as_deref().and_then(project_of) {
                state.project = Some(project);
            }
        }
        Some("model_change") => {
            if let Some(model) = parsed.model_id.as_deref().filter(|model| !model.is_empty()) {
                state.model = Some(model.to_owned());
            }
            if let Some(provider) = parsed.provider.as_deref().filter(|provider| !provider.is_empty()) {
                state.provider = Some(provider.to_owned());
            }
        }
        _ => {}
    }
}

fn imported_key(harness: &str, session: &str, ordinal: &str, model: &str, at: i64, tokens: &Tokens) -> String {
    let digest = xxhash_rust::xxh3::xxh3_64(format!("{model}|{at}|{}|{}|{}", tokens.input, tokens.output, tokens.cache_read).as_bytes());
    format!("imp:{harness}:{session}:{ordinal}:{digest:016x}")
}

/// Reads one line that held the marker. Claude Code writes one line per
/// block of an answer, each with the answer's id and its usage so far:
/// those go to `claude`, the largest kept per id.
fn take_line(extract: Extract, line: &[u8], state: &mut FileState, out: &mut Vec<ImportedUsage>, claude: &mut HashMap<String, usize>) {
    match extract {
        Extract::Claude => {
            let Ok(parsed) = serde_json::from_slice::<ClaudeLine>(line) else { return };
            if let Some(cwd) = parsed.cwd.as_deref().and_then(project_of) {
                state.project = Some(cwd);
            }
            if let Some(session) = &parsed.session {
                state.session = Some(session.to_string());
            }
            if parsed.kind.as_deref() != Some("assistant") {
                return;
            }
            let Some(message) = parsed.message else { return };
            let (Some(usage), Some(at)) = (message.usage.as_ref(), parsed.timestamp.as_deref().and_then(parse_time)) else { return };
            let tokens = from_anthropic(usage);
            let model = message.model.as_deref().unwrap_or("unknown").to_owned();
            if tokens.is_empty() || model.starts_with('<') {
                return;
            }
            let session = state.session.clone().unwrap_or_default();
            let key = dedupe_key(Some("anthropic"), Some(&model), message.id.as_deref(), None, || imported_key("claude-code", &session, &state.line.to_string(), &model, at, &tokens));
            let event = ImportedUsage {
                key: key.clone(),
                at,
                harness: "claude-code".into(),
                provider: Some("anthropic".into()),
                model: Some(model),
                session: Some(session),
                project: state.project.clone(),
                tokens,
                gen_ms: 0,
                speed: usage.get("speed").and_then(|s| s.as_str()).filter(|s| *s == "fast").map(str::to_owned),
                thread: None,
                account: None,
            };
            match claude.get(&key) {
                Some(&at) if out[at].tokens.total() >= event.tokens.total() => {}
                Some(&at) => out[at] = event,
                None => {
                    claude.insert(key, out.len());
                    out.push(event);
                }
            }
        }
        Extract::Codex => {
            let Ok(parsed) = serde_json::from_slice::<CodexLine>(line) else { return };
            let Some(payload) = parsed.payload else { return };
            if parsed.kind.as_deref() != Some("event_msg") || payload.get("type").and_then(|t| t.as_str()) != Some("token_count") {
                return;
            }
            let Some(info) = payload.get("info").filter(|info| !info.is_null()) else { return };
            let total = info.get("total_token_usage").and_then(|t| t.get("total_tokens")).and_then(|t| t.as_u64()).unwrap_or(0);
            // The same running total again: a rate-limit note, no new use.
            if total != 0 && total == state.total {
                return;
            }
            state.total = total;
            let Some(last) = info.get("last_token_usage") else { return };
            let tokens = from_codex(last);
            let Some(at) = parsed.timestamp.as_deref().and_then(parse_time) else { return };
            if tokens.is_empty() {
                return;
            }
            let model = state.model.clone().unwrap_or_else(|| "unknown".into());
            let session = state.session.clone().unwrap_or_default();
            let id = payload.get("response_id").and_then(|id| id.as_str());
            let key = dedupe_key(Some("openai"), Some(&model), id, None, || imported_key("codex", &session, &total.to_string(), &model, at, &tokens));
            out.push(ImportedUsage {
                key,
                at,
                harness: "codex".into(),
                provider: Some("openai".into()),
                model: Some(model),
                session: Some(session),
                project: state.project.clone(),
                tokens,
                gen_ms: 0,
                speed: None,
                thread: None,
                account: None,
            });
        }
        Extract::OpenCodeFile => {
            let Ok(message) = serde_json::from_slice::<serde_json::Value>(line) else { return };
            if let Some(event) = opencode_event(&message) {
                out.push(event);
            }
        }
        Extract::Muse => {
            if let Some(event) = muse_event(line, state) {
                out.push(event);
            }
        }
        Extract::Pi => {
            if let Some(event) = pi_event(line, state) {
                out.push(event);
            }
        }
        // Read by their rows ([`scan_antigravity`], [`scan_hermes`]), never
        // by lines.
        Extract::Antigravity | Extract::Hermes => {}
    }
}

/// Lines that do not hold the marker still say which session, folder and
/// model they are of.
fn take_context(extract: Extract, line: &[u8], state: &mut FileState) {
    if extract == Extract::Pi {
        if memchr::memmem::find(line, b"\"session\"").is_some() || memchr::memmem::find(line, b"\"model_change\"").is_some() {
            pi_context(line, state);
        }
        return;
    }
    if extract == Extract::Muse {
        if memchr::memmem::find(line, b"\"run.model.configured\"").is_some() || memchr::memmem::find(line, b"\"runtime.session.metadata\"").is_some() {
            muse_context(line, state);
        }
        return;
    }
    if extract != Extract::Codex {
        return;
    }
    let finder_meta = memchr::memmem::find(line, b"\"session_meta\"").is_some();
    let finder_turn = memchr::memmem::find(line, b"\"turn_context\"").is_some();
    if !finder_meta && !finder_turn {
        return;
    }
    let Ok(parsed) = serde_json::from_slice::<CodexLine>(line) else { return };
    let Some(payload) = parsed.payload else { return };
    match parsed.kind.as_deref() {
        Some("session_meta") => {
            if let Some(id) = payload.get("id").and_then(|v| v.as_str()) {
                state.session = Some(id.to_owned());
            }
            if let Some(cwd) = payload.get("cwd").and_then(|v| v.as_str()).and_then(project_of) {
                state.project = Some(cwd);
            }
        }
        Some("turn_context") => {
            if let Some(model) = payload.get("model").and_then(|v| v.as_str()) {
                state.model = Some(model.to_owned());
            }
            if let Some(cwd) = payload.get("cwd").and_then(|v| v.as_str()).and_then(project_of) {
                state.project = Some(cwd);
            }
        }
        _ => {}
    }
}

/// An OpenCode assistant message (from a file or from its store), once it
/// has finished.
pub fn opencode_event(message: &serde_json::Value) -> Option<ImportedUsage> {
    opencode_event_as(message, None, None)
}

/// The same, its id and session from the store's own columns where it has
/// them: OpenCode's store keeps them there, not always in the message.
pub fn opencode_event_as(message: &serde_json::Value, id: Option<&str>, session: Option<&str>) -> Option<ImportedUsage> {
    if message.get("role").and_then(|r| r.as_str()) != Some("assistant") {
        return None;
    }
    let tokens = from_opencode(message.get("tokens")?);
    if tokens.is_empty() {
        return None;
    }
    let time = message.get("time");
    let at = time.and_then(|t| t.get("completed")).and_then(|t| t.as_i64())?;
    let created = time.and_then(|t| t.get("created")).and_then(|t| t.as_i64()).unwrap_or(at);
    let id = id.filter(|id| !id.is_empty()).or_else(|| message.get("id").and_then(|v| v.as_str())).unwrap_or("");
    if id.is_empty() {
        return None;
    }
    let session = session.filter(|s| !s.is_empty()).or_else(|| message.get("sessionID").and_then(|v| v.as_str())).unwrap_or("").to_owned();
    let model = message.get("modelID").and_then(|v| v.as_str()).map(str::to_owned);
    let provider = message.get("providerID").and_then(|v| v.as_str()).map(str::to_owned);
    let project = message.get("path").and_then(|p| p.get("cwd")).and_then(|v| v.as_str()).and_then(project_of);
    Some(ImportedUsage {
        key: format!("imp:opencode:{session}:{id}"),
        at,
        harness: "opencode".into(),
        provider,
        model,
        session: Some(session),
        project,
        tokens,
        gen_ms: (at - created).max(0) as u64,
        speed: None,
        thread: None,
        account: None,
    })
}

/// The events in `bytes`: complete lines only. Returns how many bytes were
/// whole lines.
fn read_lines(extract: Extract, bytes: &[u8], state: &mut FileState, out: &mut Vec<ImportedUsage>, claude: &mut HashMap<String, usize>, whole_file: bool) -> usize {
    if extract == Extract::OpenCodeFile {
        // One message to a file, read whole.
        if whole_file && memchr::memmem::find(bytes, extract.marker()).is_some() {
            take_line(extract, bytes, state, out, claude);
        }
        return if whole_file { bytes.len() } else { 0 };
    }
    let marker = memchr::memmem::Finder::new(extract.marker());
    let mut start = 0;
    for end in memchr::memchr_iter(b'\n', bytes) {
        let line = &bytes[start..end];
        state.line += 1;
        if marker.find(line).is_some() {
            take_line(extract, line, state, out, claude);
        } else {
            take_context(extract, line, state);
        }
        start = end + 1;
    }
    start
}

fn tail_hash(file: &mut std::fs::File, offset: u64, reads: &mut u64) -> std::io::Result<Vec<u8>> {
    let from = offset.saturating_sub(TAIL);
    let mut buf = vec![0; (offset - from) as usize];
    file.seek(SeekFrom::Start(from))?;
    READS.fetch_add(1, Ordering::Relaxed);
    *reads += 1;
    file.read_exact(&mut buf)?;
    Ok(xxhash_rust::xxh3::xxh3_64(&buf).to_le_bytes().to_vec())
}

/// How far into a SQLite file, its write-ahead log and its shared memory
/// [`sqlite_stamp`] looks.
const DB_HEAD: u64 = 100;
const WAL_HEAD: u64 = 32;
const WAL_TAIL: u64 = 64;
/// Both copies of the WAL index's header (`iChange`, `mxFrame`, `nPage`,
/// checksums, salts) and `nBackfill`: changed by every commit and
/// checkpoint. The read marks and locks past it are left out, as every
/// reader (this one too) writes them.
const SHM_HEAD: u64 = 100;

/// What a SQLite file's commits change even when its size and time do not
/// (an `UPDATE` in place, a write within the same tick of a coarse clock):
/// the file's header (its change counter, schema cookie, version), its
/// write-ahead log's length, header (checkpoint, salts) and last bytes, and
/// its WAL index's header in `-shm`. A few fixed small reads, never opening
/// the file as a database, and counted in no [`READS`]. Each part is tagged
/// and framed, so a file not there differs from an empty one; only regular
/// files are opened, so a FIFO or a device in its place never blocks, and a
/// log or WAL index is never read through a link ([`open_regular`]): one
/// there counts as none. They are looked for beside the file's target, as
/// SQLite keeps them ([`crate::past::sidecars`]): a store reached through a
/// link is stamped as its target is.
///
/// None (a stamp no cursor holds, so the file is read) when it cannot be
/// taken safely or truly:
/// - one of this node's own connections holds the file
///   ([`crate::past::with_unopened_rows_db`]): opening and closing it raw
///   would let go of that connection's locks;
/// - a rollback journal beside it is live (`-journal` not empty, its header
///   not zeroed, or not a regular file): a commit writes page 1, with its
///   new change counter, before its other pages, so a stamp taken in the
///   middle would hold for rows not yet written. The journal is looked at
///   after the header is read: written before page 1 and let go of after
///   the last page, one not live then means the header read was of a commit
///   not begun or one whole.
fn sqlite_stamp(path: &Path) -> Option<Vec<u8>> {
    sqlite_stamp_hash(path).map(|hash| hash.to_le_bytes().to_vec())
}

/// A regular file opened to read; anything else (a FIFO, a socket, a
/// device) is refused. It is looked at before it is opened, and opened
/// with `O_NONBLOCK` (and `O_NOCTTY`) and looked at again by its
/// descriptor, so one swapped for a FIFO in between neither blocks the
/// open nor is read. A `sidecar` (a `-wal`, `-shm` or `-journal` looked up
/// beside the store's resolved path, [`crate::past::sidecars`], so only its
/// own name may be a link; where the store's path cannot be resolved, as
/// when it is gone, they are looked up beside it as given, whose folders
/// may then still be links) that is a symlink is never followed
/// (`O_NOFOLLOW`), and one that is a file of more than one name (a hard
/// link: SQLite never makes one) is refused, before the open and again by
/// its descriptor: either may be another store this node holds open, or
/// that store's `-shm`, and would be opened and closed outside
/// [`crate::past::with_unopened_rows_db`]'s look at the store's own file,
/// letting go of that store's locks. The store itself may be a link: the
/// guard knows it by its inode, and its sidecars are looked up beside its
/// target.
fn open_regular(path: &Path, sidecar: bool) -> std::io::Result<std::fs::File> {
    let refused = |meta: &std::fs::Metadata| !meta.is_file() || (sidecar && many_names(meta));
    let not_regular = || std::io::Error::other("not a regular file");
    let meta = if sidecar { std::fs::symlink_metadata(path)? } else { std::fs::metadata(path)? };
    if refused(&meta) {
        return Err(not_regular());
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // O_NONBLOCK changes nothing for reading a regular file; O_NOCTTY
        // keeps a terminal swapped in from becoming the controlling one.
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY | if sidecar { libc::O_NOFOLLOW } else { 0 });
    }
    let file = options.open(path)?;
    if refused(&file.metadata()?) {
        return Err(not_regular());
    }
    Ok(file)
}

/// Whether a file has more than one name (hard links).
#[cfg(unix)]
fn many_names(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.nlink() > 1
}

#[cfg(not(unix))]
fn many_names(_meta: &std::fs::Metadata) -> bool {
    false
}

/// Whether a rollback journal is there and live: a regular file, not
/// empty, whose first bytes are not all zero (`TRUNCATE` leaves it empty,
/// `PERSIST` zeroes its header once committed). Anything else in its place
/// (a link included, [`open_regular`]) is taken as live.
fn journal_live(journal: &Path) -> bool {
    let meta = match std::fs::symlink_metadata(journal) {
        Ok(meta) => meta,
        Err(err) => return err.kind() != std::io::ErrorKind::NotFound,
    };
    if !meta.is_file() || many_names(&meta) {
        return true;
    }
    if meta.len() == 0 {
        return false;
    }
    let mut head = Vec::with_capacity(8);
    match open_regular(journal, true).and_then(|file| file.take(8).read_to_end(&mut head)) {
        Ok(_) => head.iter().any(|&byte| byte != 0),
        // Gone since: its commit ended (looked at again next time).
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => true,
    }
}

pub(crate) fn sqlite_stamp_hash(path: &Path) -> Option<u64> {
    fn part(out: &mut Vec<u8>, tag: u8, path: &Path, sidecar: bool, head: u64, tail: u64) {
        let read = |out: &mut Vec<u8>| -> std::io::Result<()> {
            let mut file = open_regular(path, sidecar)?;
            let len = file.metadata()?.len();
            out.push(1);
            out.extend_from_slice(&len.to_le_bytes());
            for (from, n) in [(0, head.min(len)), (len - tail.min(len), tail.min(len))] {
                if n == 0 {
                    continue;
                }
                let mut buf = Vec::with_capacity(n as usize);
                file.seek(SeekFrom::Start(from))?;
                (&mut file).take(n).read_to_end(&mut buf)?;
                out.extend_from_slice(&(buf.len() as u32).to_le_bytes());
                out.extend_from_slice(&buf);
            }
            Ok(())
        };
        out.push(tag);
        let at = out.len();
        if read(out).is_err() {
            out.truncate(at);
            out.push(0);
        }
    }
    // The store is opened, and its sidecars named, by the path the guard
    // looked at (on unix its resolved path): beside its target, where
    // SQLite keeps them (a store reached through a link keeps none beside
    // the link), and found by the same lookup as the store the guard let be.
    crate::past::with_unopened_rows_db(path, |target| {
        let beside = |suffix: &str| crate::past::sidecar_at(target, suffix);
        let mut out = Vec::with_capacity(512);
        part(&mut out, b'd', target, false, DB_HEAD, 0);
        part(&mut out, b'w', &beside("-wal"), true, WAL_HEAD, WAL_TAIL);
        part(&mut out, b's', &beside("-shm"), true, SHM_HEAD, 0);
        (!journal_live(&beside("-journal"))).then(|| xxhash_rust::xxh3::xxh3_64(&out))
    })
    .flatten()
}

#[cfg(unix)]
fn ids_of(meta: &std::fs::Metadata) -> (i64, i64) {
    use std::os::unix::fs::MetadataExt;
    (meta.dev() as i64, meta.ino() as i64)
}

#[cfg(not(unix))]
fn ids_of(_meta: &std::fs::Metadata) -> (i64, i64) {
    (0, 0)
}

fn mtime_ns(meta: &std::fs::Metadata) -> i64 {
    meta.modified().ok().and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map(|at| at.as_nanos() as i64).unwrap_or(0)
}

#[derive(Clone, Debug, PartialEq)]
struct Cursor {
    dev: i64,
    inode: i64,
    size: i64,
    mtime: i64,
    offset: i64,
    tail: Vec<u8>,
    schema: i64,
    state: FileState,
    high_ms: i64,
}

fn cursor_of(db: &Connection, path: &str) -> rusqlite::Result<Option<Cursor>> {
    db.query_row("SELECT dev, inode, size, mtime_ns, offset, tail_hash, schema, state, high_ms FROM usage_cursor WHERE path = ?1", [path], |row| {
        Ok(Cursor {
            dev: row.get::<_, Option<i64>>(0)?.unwrap_or(0),
            inode: row.get::<_, Option<i64>>(1)?.unwrap_or(0),
            size: row.get(2)?,
            mtime: row.get(3)?,
            offset: row.get(4)?,
            tail: row.get(5)?,
            schema: row.get(6)?,
            state: serde_json::from_str(&row.get::<_, String>(7)?).unwrap_or_default(),
            high_ms: row.get(8)?,
        })
    })
    .optional()
}

/// What reading a file came to.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Read1 {
    pub events: usize,
    pub bytes: u64,
    /// It was read again from its start.
    pub again: bool,
    /// Reads of the file this took.
    pub reads: u64,
}

/// A file read with the store let go of: what goes into the store, if the
/// cursor it began from is still the one held.
struct Scanned {
    key: String,
    extract: Extract,
    held: Option<Cursor>,
    dev: i64,
    inode: i64,
    size: i64,
    mtime: i64,
    offset: u64,
    tail: Vec<u8>,
    state: FileState,
    high_ms: i64,
    events: Vec<ImportedUsage>,
    read: Read1,
}

/// Reads what changed of one file since `held`, touching no store. None
/// when nothing changed.
fn scan_file(extract: Extract, path: &Path, held: Option<Cursor>, progress: Option<&AtomicU64>, now: i64) -> anyhow::Result<Option<Scanned>> {
    let meta = match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => meta,
        _ => return Ok(None),
    };
    let key = path.to_string_lossy().into_owned();
    let (dev, inode) = ids_of(&meta);
    let (size, mtime) = extract.size_and_time(path, &meta);
    // Taken before the file is read, as its size and time are. In WAL mode
    // a commit writes its frames before the WAL index's header, so one made
    // while the file is read is found at the next look. In rollback mode it
    // writes page 1 (the change counter) first: the stamp is none while its
    // journal is live ([`sqlite_stamp`]). None (that, or one of this node's
    // own connections holds the file) never matches: the file is read, and
    // its cursor keeps no stamp, so a quiet look reads it again from its
    // cursor and stamps it.
    let stamp = if extract.sqlite() { sqlite_stamp(path) } else { None };
    if let Some(held) = &held
        && held.size == size && held.mtime == mtime && held.dev == dev && held.inode == inode && held.schema == extract.schema()
        && (!extract.sqlite() || stamp.as_ref().is_some_and(|stamp| !held.tail.is_empty() && held.tail == *stamp))
    {
        return Ok(None);
    }
    let stamp = stamp.unwrap_or_default();
    if extract == Extract::Antigravity {
        return scan_antigravity(path, key, held, (dev, inode, size, mtime), stamp, progress, now).map(Some);
    }
    if extract == Extract::Hermes {
        return scan_hermes(path, key, held, (dev, inode, size, mtime), stamp, progress, now).map(Some);
    }
    let mut file = std::fs::File::open(path)?;
    let mut reads = 0u64;
    let mut start = 0u64;
    let mut state = FileState::default();
    let mut again = held.is_some();
    if let Some(held) = &held {
        let same = held.dev == dev && held.inode == inode && held.schema == extract.schema() && size >= held.offset && extract != Extract::OpenCodeFile;
        if same && (held.offset == 0 || tail_hash(&mut file, held.offset as u64, &mut reads)? == held.tail) {
            start = held.offset as u64;
            state = held.state.clone();
            again = false;
        }
    }
    if state.session.is_none() {
        state.session = path.file_stem().and_then(|s| s.to_str()).map(|s| s.rsplit('-').take(5).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("-"));
        if extract == Extract::Claude {
            state.session = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned);
        }
        // `<id>/session.jsonl`: its folder is named by its id (its lines
        // say it too).
        if extract == Extract::Muse {
            state.session = path.parent().and_then(|p| p.file_name()).and_then(|s| s.to_str()).map(str::to_owned);
        }
        // `<time>_<id>.jsonl`: its header line says it too.
        if extract == Extract::Pi {
            state.session = path.file_stem().and_then(|s| s.to_str()).map(|stem| stem.rsplit('_').next().unwrap_or(stem).to_owned());
        }
    }
    file.seek(SeekFrom::Start(start))?;
    let mut events = Vec::new();
    let mut claude = HashMap::new();
    let mut offset = start;
    let mut carry: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; CHUNK.min((size as u64).saturating_sub(start) as usize + 1).max(1)];
    loop {
        READS.fetch_add(1, Ordering::Relaxed);
        reads += 1;
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if let Some(progress) = progress {
            progress.fetch_add(n as u64, Ordering::Relaxed);
        }
        carry.extend_from_slice(&buf[..n]);
        if extract == Extract::OpenCodeFile {
            continue;
        }
        let used = read_lines(extract, &carry, &mut state, &mut events, &mut claude, false);
        offset += used as u64;
        carry.drain(..used);
    }
    if extract == Extract::OpenCodeFile {
        read_lines(extract, &carry, &mut state, &mut events, &mut claude, true);
        offset = start + carry.len() as u64;
        // A message not yet finished is read again when it changes.
        if events.is_empty() {
            offset = 0;
        }
    }
    // Read again from the start: what was sent before and is too old for
    // the hub to still know it is left out.
    let held_high = held.as_ref().map_or(0, |held| held.high_ms);
    if again {
        events.retain(|event| !(event.at <= held_high && event.at < now - RESEND_MS));
    }
    state.only_grown(&mut events);
    let high_ms = events.iter().map(|event| event.at).fold(held_high, i64::max);
    let tail = if offset == 0 { Vec::new() } else { tail_hash(&mut file, offset, &mut reads)? };
    let read = Read1 { events: events.len(), bytes: offset - start, again, reads };
    Ok(Some(Scanned { key, extract, held, dev, inode, size, mtime, offset, tail, state, high_ms, events, read }))
}

/// Reads the requests an Antigravity session's file holds from its cursor
/// on: a row of `gen_metadata` each, its usage in the chat model's
/// (`1`): `4` the usage, `19` the model that answered, `9/4` when the
/// request began, and `11`, `12` how long it took to its first token and
/// to stream the rest. The cursor stops at a request whose usage is not
/// written yet, which is read again when the file changes.
fn scan_antigravity(path: &Path, key: String, held: Option<Cursor>, (dev, inode, size, mtime): (i64, i64, i64, i64), stamp: Vec<u8>, progress: Option<&AtomicU64>, now: i64) -> anyhow::Result<Scanned> {
    let same = held.as_ref().is_some_and(|held| held.dev == dev && held.inode == inode && held.schema == Extract::Antigravity.schema());
    let (start, mut state) = match (&held, same) {
        (Some(held), true) => (held.offset, held.state.clone()),
        _ => (0, FileState::default()),
    };
    let again = held.is_some() && !same;
    // Only read, its schema not trusted, and stopped past the deadline, as
    // a session's file is.
    let db = crate::past::open_rows_db(path, std::time::Instant::now() + Duration::from_secs(20)).map_err(anyhow::Error::msg)?;
    READS.fetch_add(1, Ordering::Relaxed);
    if state.session.is_none() {
        state.session = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned);
    }
    if state.project.is_none() {
        // The folders it worked in, the first its own.
        let blob: Option<Vec<u8>> = db.query_row("SELECT data FROM trajectory_metadata_blob LIMIT 1", [], |row| row.get(0)).optional().unwrap_or(None);
        let workspace = blob.and_then(|blob| crate::protobuf::message(&blob)).and_then(|meta| match meta.get("7") {
            Some(serde_json::Value::Array(uris)) => uris.first().and_then(|uri| uri.as_str()).map(str::to_owned),
            Some(serde_json::Value::String(uri)) => Some(uri.clone()),
            _ => None,
        });
        state.project = workspace.as_deref().map(|uri| uri.strip_prefix("file://").unwrap_or(uri)).and_then(project_of);
    }
    let session = state.session.clone().unwrap_or_default();
    let mut events = Vec::new();
    let mut offset = start;
    let mut bytes = 0u64;
    // A `.db` beside the sessions that is none (an index of them): nothing
    // in it, and its cursor kept so it is not opened again until it changes.
    if has_table(&db, "gen_metadata")? {
        let mut rows = db.prepare("SELECT idx, data FROM gen_metadata WHERE idx >= ?1 ORDER BY idx")?;
        let mut found = rows.query([start])?;
        while let Some(row) = found.next()? {
            let idx: i64 = row.get(0)?;
            let data: Vec<u8> = row.get::<_, Option<Vec<u8>>>(1)?.unwrap_or_default();
            bytes += data.len() as u64;
            let Some(event) = crate::protobuf::message(&data).and_then(|generation| antigravity_event(&generation, &session, idx, state.project.as_deref())) else {
                continue;
            };
            offset = idx + 1;
            events.push(event);
        }
    }
    if let Some(progress) = progress {
        progress.fetch_add(bytes, Ordering::Relaxed);
    }
    let held_high = held.as_ref().map_or(0, |held| held.high_ms);
    if again {
        events.retain(|event| !(event.at <= held_high && event.at < now - RESEND_MS));
    }
    let high_ms = events.iter().map(|event| event.at).fold(held_high, i64::max);
    let read = Read1 { events: events.len(), bytes, again, reads: 1 };
    Ok(Scanned { key, extract: Extract::Antigravity, held, dev, inode, size, mtime, offset: offset as u64, tail: stamp, state, high_ms, events, read })
}

fn has_table(db: &Connection, name: &str) -> rusqlite::Result<bool> {
    db.prepare_cached("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")?.exists([name])
}

fn columns_of(db: &Connection, table: &str) -> rusqlite::Result<HashSet<String>> {
    let mut stmt = db.prepare("SELECT name FROM pragma_table_info(?1)")?;
    let names: HashSet<String> = stmt.query_map([table], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(names)
}

/// The most parts one growth of a Hermes sum is split into: past it, each
/// part takes a span of calls (or of prompt) whose width is a power of two
/// times the usual one.
const HERMES_PARTS_MOST: u64 = 10_000;
/// With no count of calls, the most prompt tokens one part of a Hermes sum
/// holds: below every long-context tier, so it is priced at the standard one.
const HERMES_PART_PROMPT: u64 = 100_000;

/// One row of a Hermes store as read: a sum of `session_model_usage`, or
/// a session's own sums (`sessions`).
struct HermesRow {
    per_model: bool,
    session: String,
    model: String,
    provider: Option<String>,
    /// Session, model, provider, task, endpoint and billing mode: what the
    /// sum is of, and so its keys.
    id: String,
    /// What a row of its models is of: `''` the main loop, else an
    /// auxiliary task's (vision, compression).
    task: String,
    /// Input, output, reasoning, cache read, cache write, calls.
    sums: [u64; 6],
    at_us: i64,
    project: Option<String>,
}

/// Reads what a Hermes store (`state.db`) says each session used: a row of
/// `session_model_usage` for each model (and provider, endpoint, billing
/// mode and task) a session used, summed, with how many calls it took and
/// when it was last used (`last_seen`, Unix seconds); and each session's
/// own sums in `sessions`, of which what its main loop's rows (task `''`)
/// do not hold (a session from before that table, or one that spans
/// Hermes's move to it) is the session's own, under its own model's id:
/// Hermes's main loop keeps its rows under that same id, so a session's
/// sums go on growing under one id across the move. An auxiliary task's
/// rows (vision, compression) are never in `sessions`, so they are not
/// taken off it.
///
/// Hermes keeps no request of its own: what each sum grew by since it was
/// last read (`FileState::sums`, the most each was) is sent as requests at
/// the time it was last used ([`hermes_parts`]), each keyed by where it ends
/// on the sum's running count of calls, so a store read again from nothing
/// (no cursor, a new node, another source on the same store) sends the keys
/// already sent and the hub keeps none of them twice. Its input is the
/// uncached part of the prompt, and its output holds the reasoning.
///
/// A read from nothing (the cursor lost) puts an even share of each sum on
/// each call's mark. Marks already sent add nothing, so with the store as
/// it was last read it adds nothing. Grown from `k` to `n` calls since,
/// calls `k+1..=n` take `(n-k)/n` of the whole sum, not what they used:
/// up to `(n-k)/n` of the earlier sum too much (the new calls used little)
/// or `k/n` of the growth too little (they used most). Calls with no
/// tokens at the end of a sum have marks never sent (an empty part is
/// none, and the hub keeps no empty event): read from nothing, they take
/// their even share of the sum, counted again.
///
/// The cursor (`offset`) is the newest time read, in microseconds (as the
/// store's seconds come to, rounded the same way on both sides): only the
/// sessions used after it are read again, all of each, so a session's own
/// sums and its models' agree. The sums last read are kept while the
/// reader is the same, even for a store replaced under the same name.
fn scan_hermes(path: &Path, key: String, held: Option<Cursor>, (dev, inode, size, mtime): (i64, i64, i64, i64), stamp: Vec<u8>, progress: Option<&AtomicU64>, now: i64) -> anyhow::Result<Scanned> {
    let same_reader = held.as_ref().is_some_and(|held| held.schema == Extract::Hermes.schema());
    let same = same_reader && held.as_ref().is_some_and(|held| held.dev == dev && held.inode == inode);
    let since_us = match (&held, same) {
        (Some(held), true) => held.offset,
        _ => 0,
    };
    let again = held.is_some() && !same;
    let mut state = FileState { sums: if same_reader { held.as_ref().map(|held| held.state.sums.clone()).unwrap_or_default() } else { BTreeMap::new() }, ..FileState::default() };
    let db = crate::past::open_rows_db(path, std::time::Instant::now() + Duration::from_secs(20)).map_err(anyhow::Error::msg)?;
    READS.fetch_add(1, Ordering::Relaxed);
    let mut events = Vec::new();
    let mut bytes = 0u64;
    let mut newest_us = since_us;
    if has_table(&db, "sessions")? {
        let rows = hermes_rows(&db, since_us)?;
        bytes += 64 * rows.len() as u64;
        // What the rows of its main loop hold of each session's own sums.
        let mut held_by_models: HashMap<&str, [u64; 6]> = HashMap::new();
        for row in rows.iter().filter(|row| row.per_model && row.task.is_empty()) {
            let done = held_by_models.entry(row.session.as_str()).or_default();
            for (done, n) in done.iter_mut().zip(row.sums) {
                *done = done.saturating_add(n);
            }
        }
        // Each id's sums: a row of its model's, plus what the session's own
        // sums hold past its models' rows.
        let mut ids: BTreeMap<&str, ([u64; 6], &HermesRow)> = BTreeMap::new();
        for row in &rows {
            newest_us = newest_us.max(row.at_us);
            let mut sums = row.sums;
            if let Some(done) = held_by_models.get(row.session.as_str()).filter(|_| !row.per_model) {
                for (n, done) in sums.iter_mut().zip(done) {
                    *n = n.saturating_sub(*done);
                }
            }
            let (total, newest) = ids.entry(row.id.as_str()).or_insert(([0; 6], row));
            for (total, n) in total.iter_mut().zip(sums) {
                *total = total.saturating_add(n);
            }
            if row.at_us > newest.at_us {
                *newest = row;
            }
        }
        for (id, (mut sums, row)) in ids {
            sums[2] = sums[2].min(sums[1]);
            if sums == [0; 6] && !state.sums.contains_key(id) {
                continue;
            }
            let before = state.sums.get(id).copied().unwrap_or_default();
            let parts = hermes_parts(before, sums);
            // No token grew (calls with none, or sums fallen back): kept as
            // it was, so the calls go with the next growth, split as a read
            // from nothing splits them, never past a mark not sent.
            if parts.is_empty() {
                continue;
            }
            state.sums.insert(id.to_owned(), std::array::from_fn(|n| before[n].max(sums[n])));
            for (mark, part) in parts {
                events.push(ImportedUsage {
                    key: format!("imp:hermes:{id}:{mark}"),
                    at: row.at_us / 1000,
                    harness: "hermes".into(),
                    provider: row.provider.clone(),
                    model: Some(row.model.clone()),
                    session: Some(row.session.clone()),
                    project: row.project.clone(),
                    tokens: part,
                    gen_ms: 0,
                    speed: None,
                    thread: None,
                    account: None,
                });
            }
        }
    }
    if let Some(progress) = progress {
        progress.fetch_add(bytes, Ordering::Relaxed);
    }
    let held_high = held.as_ref().map_or(0, |held| held.high_ms);
    if again && !same_reader {
        events.retain(|event| !(event.at <= held_high && event.at < now - RESEND_MS));
    }
    let high_ms = events.iter().map(|event| event.at).fold(held_high, i64::max);
    let offset = newest_us;
    let read = Read1 { events: events.len(), bytes, again, reads: 1 };
    Ok(Scanned { key, extract: Extract::Hermes, held, dev, inode, size, mtime, offset: offset as u64, tail: stamp, state, high_ms, events, read })
}

/// The rows of a Hermes store's sessions used after `since_us`: every row
/// of each such session, its models' and its own, whichever of them
/// changed. Only the columns its schema has are read; one it lacks is
/// none.
fn hermes_rows(db: &Connection, since_us: i64) -> anyhow::Result<Vec<HermesRow>> {
    let session_columns = columns_of(db, "sessions")?;
    let s = |name: &str| if session_columns.contains(name) { format!("s.{name}") } else { "NULL".to_owned() };
    let mut parts = Vec::new();
    if has_table(db, "session_model_usage")? {
        let u_columns = columns_of(db, "session_model_usage")?;
        let u = |name: &str| if u_columns.contains(name) { format!("u.{name}") } else { "NULL".to_owned() };
        parts.push(format!(
            "SELECT 1 AS per_model, u.session_id AS sid, u.model AS model, {} AS provider, {} AS task, {} AS input, {} AS output, {} AS cache_read, {} AS cache_write,
                    {} AS reasoning, COALESCE({}, {}, {}) AS at, {} AS cwd, {} AS base_url, {} AS mode, {} AS calls
             FROM session_model_usage u LEFT JOIN sessions s ON s.id = u.session_id",
            u("billing_provider"),
            u("task"),
            u("input_tokens"),
            u("output_tokens"),
            u("cache_read_tokens"),
            u("cache_write_tokens"),
            u("reasoning_tokens"),
            u("last_seen"),
            s("ended_at"),
            s("started_at"),
            s("cwd"),
            u("billing_base_url"),
            u("billing_mode"),
            u("api_call_count"),
        ));
    }
    parts.push(format!(
        "SELECT 0 AS per_model, s.id AS sid, {} AS model, {} AS provider, NULL AS task, {} AS input, {} AS output, {} AS cache_read, {} AS cache_write,
                {} AS reasoning, COALESCE({}, {}, {}) AS at, {} AS cwd, {} AS base_url, {} AS mode, {} AS calls
         FROM sessions s",
        s("model"),
        s("billing_provider"),
        s("input_tokens"),
        s("output_tokens"),
        s("cache_read_tokens"),
        s("cache_write_tokens"),
        s("reasoning_tokens"),
        s("last_activity_at"),
        s("ended_at"),
        s("started_at"),
        s("cwd"),
        s("billing_base_url"),
        s("billing_mode"),
        s("api_call_count"),
    ));
    let sql = format!(
        "WITH rows AS ({}) SELECT per_model, sid, model, provider, task, input, output, cache_read, cache_write, reasoning, at, cwd, base_url, mode, calls FROM rows
         WHERE sid IN (SELECT sid FROM rows WHERE ROUND(COALESCE(at, 0) * 1000000) > ?1)",
        parts.join(" UNION ALL ")
    );
    let mut stmt = db.prepare(&sql)?;
    let mut rows = stmt.query([since_us])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let text = |n: usize| -> Option<String> { row.get::<_, Option<String>>(n).ok().flatten().filter(|t| !t.trim().is_empty()) };
        let count = |n: usize| -> u64 { row.get::<_, Option<i64>>(n).ok().flatten().unwrap_or(0).max(0) as u64 };
        let Some(session) = text(1) else { continue };
        let Some(at_us) = row.get::<_, Option<f64>>(10).ok().flatten().filter(|at| *at > 0.0).map(|at| (at * 1_000_000.0).round() as i64) else { continue };
        let model = text(2).unwrap_or_else(|| "unknown".into());
        let provider = text(3);
        let task = text(4).unwrap_or_default();
        let id = format!(
            "{session}:{model}:{}:{task}:{}:{}",
            provider.as_deref().unwrap_or(""),
            text(12).unwrap_or_default(),
            text(13).unwrap_or_default()
        );
        out.push(HermesRow {
            per_model: count(0) == 1,
            sums: [count(5), count(6), count(9), count(7), count(8), count(14)],
            project: text(11).as_deref().and_then(project_of),
            session,
            model,
            provider,
            id,
            task,
            at_us,
        });
    }
    Ok(out)
}

/// What a Hermes sum grew by from `before` to `now` (input, output,
/// reasoning, cache read, cache write, calls), as the requests it was,
/// each with its mark: where it ends on a count that only grows, so the
/// same sum read from nothing ends its parts at the marks already sent.
///
/// With a count of calls, one part a call (`c{k}` for each call `k` past
/// `before`'s), each an even share, so each is priced at the tier of an
/// average call; a growth of more than [`HERMES_PARTS_MOST`] calls takes
/// spans of a power of two calls, ending on its multiples. With none, the
/// running prompt is cut at each multiple of [`HERMES_PART_PROMPT`]
/// (`p{tokens}`), the standard tier. A sum that grew while its count did
/// not is one part, marked with both. A part too small to hold a token is
/// none. The parts add up to the whole. What fell below what was read
/// before (a store put back, a session's own sums behind its models') adds
/// nothing until it passes it again: the cursor keeps the most each was.
fn hermes_parts(before: [u64; 6], now: [u64; 6]) -> Vec<(String, Tokens)> {
    let grew: [u64; 6] = std::array::from_fn(|n| now[n].saturating_sub(before[n]));
    let whole = Tokens { input: grew[0], output: grew[1], reasoning: grew[2], cache_read: grew[3], cache_write_short: grew[4], cache_write_long: 0 };
    if whole.is_empty() {
        return Vec::new();
    }
    let prompt = |sums: [u64; 6]| sums[0].saturating_add(sums[3]).saturating_add(sums[4]);
    let (mark, from, to, step) = if now[5] > 0 { ("c", before[5], now[5], 1) } else { ("p", prompt(before), prompt(now), HERMES_PART_PROMPT) };
    if to <= from {
        let tokens = now[..5].iter().fold(0u64, |sum, n| sum.saturating_add(*n));
        return vec![(format!("{mark}{to}:{tokens}"), whole)];
    }
    let span = to - from;
    let width = step * span.div_ceil(step).div_ceil(HERMES_PARTS_MOST).next_power_of_two();
    let mut ends: Vec<u64> = (from / width + 1..=to / width).map(|n| n * width).collect();
    if ends.last() != Some(&to) {
        ends.push(to);
    }
    let share = |total: u64, upto: u64| (u128::from(total) * u128::from(upto - from) / u128::from(span)) as u64;
    let mut out = Vec::with_capacity(ends.len());
    let mut last = from;
    for end in ends {
        let cut = |total: u64| share(total, end) - share(total, last);
        let output = cut(whole.output);
        let part = Tokens { input: cut(whole.input), output, reasoning: cut(whole.reasoning).min(output), cache_read: cut(whole.cache_read), cache_write_short: cut(whole.cache_write_short), cache_write_long: 0 };
        last = end;
        if !part.is_empty() {
            out.push((format!("{mark}{end}"), part));
        }
    }
    out
}

/// One Antigravity request, from its row of `gen_metadata` read with no
/// schema: none where its usage is not written (yet).
pub fn antigravity_event(generation: &serde_json::Value, session: &str, idx: i64, project: Option<&str>) -> Option<ImportedUsage> {
    let chat = generation.get("1")?;
    let usage = chat.get("4")?;
    let n = |key: &str| usage.get(key).and_then(serde_json::Value::as_u64).unwrap_or(0);
    let output = n("3");
    let tokens = Tokens { input: n("2"), output, reasoning: n("9").min(output), cache_read: n("5"), cache_write_short: n("4"), cache_write_long: 0 };
    if tokens.is_empty() {
        return None;
    }
    let millis = |at: Option<&serde_json::Value>| -> Option<i64> {
        let at = at?;
        let seconds = at.get("1").and_then(serde_json::Value::as_i64).unwrap_or(0);
        let nanos = at.get("2").and_then(serde_json::Value::as_i64).unwrap_or(0);
        Some(seconds * 1000 + nanos / 1_000_000)
    };
    let began = millis(chat.pointer("/9/4"))?;
    let gen_ms = millis(chat.get("11")).unwrap_or(0).max(0) + millis(chat.get("12")).unwrap_or(0).max(0);
    let text = |place: &str| chat.pointer(place).and_then(serde_json::Value::as_str).filter(|text| !text.is_empty());
    let model = text("/19").or_else(|| text("/22")).or_else(|| text("/21")).unwrap_or("unknown").to_owned();
    let at = began + gen_ms;
    let id = usage.get("11").or_else(|| usage.get("7")).and_then(serde_json::Value::as_str);
    let key = dedupe_key(None, Some(&model), id, None, || imported_key("antigravity", session, &idx.to_string(), &model, at, &tokens));
    Some(ImportedUsage {
        key,
        at,
        harness: "antigravity".into(),
        provider: None,
        model: Some(model),
        session: Some(session.to_owned()),
        project: project.map(str::to_owned),
        tokens,
        gen_ms: gen_ms as u64,
        speed: None,
        thread: None,
        account: None,
    })
}

/// Queues what a file's read found and moves its cursor, in one
/// transaction, unless something else moved the cursor since the read
/// began: then the other read stands, and this one is dropped.
fn commit_file(db: &Connection, scanned: Scanned) -> anyhow::Result<Read1> {
    let tx = db.unchecked_transaction()?;
    if cursor_of(&tx, &scanned.key)? != scanned.held {
        return Ok(Read1 { reads: scanned.read.reads, ..Read1::default() });
    }
    {
        let mut put = tx.prepare_cached("INSERT INTO usage_out (body) VALUES (?1)")?;
        for event in &scanned.events {
            put.execute([serde_json::to_string(event)?])?;
        }
    }
    let state_text = serde_json::to_string(&scanned.state)?;
    tx.execute(
        "INSERT INTO usage_cursor (path, harness, dev, inode, size, mtime_ns, offset, tail_hash, schema, state, high_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
         ON CONFLICT (path) DO UPDATE SET harness = excluded.harness, dev = excluded.dev, inode = excluded.inode, size = excluded.size, mtime_ns = excluded.mtime_ns, \
           offset = excluded.offset, tail_hash = excluded.tail_hash, schema = excluded.schema, state = excluded.state, high_ms = excluded.high_ms",
        params![
            scanned.key,
            scanned.extract.harness(),
            scanned.dev,
            scanned.inode,
            scanned.size,
            scanned.mtime,
            scanned.offset as i64,
            scanned.tail,
            scanned.extract.schema(),
            state_text,
            scanned.high_ms
        ],
    )?;
    tx.commit()?;
    Ok(scanned.read)
}

/// Brings one file's usage up to date, and queues what it found.
pub fn import_file(db: &Connection, extract: Extract, path: &Path, progress: Option<&AtomicU64>) -> anyhow::Result<Read1> {
    import_file_at(db, extract, path, progress, now_ms())
}

fn import_file_at(db: &Connection, extract: Extract, path: &Path, progress: Option<&AtomicU64>, now: i64) -> anyhow::Result<Read1> {
    let held = cursor_of(db, &path.to_string_lossy())?;
    match scan_file(extract, path, held, progress, now)? {
        Some(scanned) => commit_file(db, scanned),
        None => Ok(Read1::default()),
    }
}

/// The same with the store behind a lock, held only to read the cursor and
/// to write what was found, never while the file is read.
pub fn import_file_locked(db: &Mutex<Connection>, extract: Extract, path: &Path, progress: Option<&AtomicU64>) -> anyhow::Result<Read1> {
    let held = {
        let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        cursor_of(&db, &path.to_string_lossy())?
    };
    let Some(scanned) = scan_file(extract, path, held, progress, now_ms())? else { return Ok(Read1::default()) };
    let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    commit_file(&db, scanned)
}

/// Events waiting for the hub.
pub fn queued(db: &Connection) -> rusqlite::Result<u64> {
    db.query_row("SELECT COUNT(*) FROM usage_out", [], |row| row.get::<_, i64>(0)).map(|n| n.max(0) as u64)
}

/// A file found under a folder: its path and what `stat` said.
struct Found {
    path: PathBuf,
    size: i64,
    mtime: i64,
    dev: i64,
    inode: i64,
}

/// Folders and entries that could not be read, and why.
type Unreadable = Vec<(PathBuf, String)>;

/// The files under `root` this harness writes, each `stat`ed, and the
/// folders and entries under it that could not be read (and why), through
/// [`crate::folders::walk`]: an interrupted read is tried once more. No
/// folder is passed over by its own time: a file appended to in place leaves
/// its folder's time as it was. `root` itself not read is an error.
fn walk(extract: Extract, root: &Path) -> std::io::Result<(Vec<Found>, Unreadable)> {
    let (paths, mut unreadable) = match stores_of(extract, root) {
        Some(stores) => (stores?, Vec::new()),
        None => {
            let walked = crate::folders::walk(root, &crate::folders::system)?;
            let paths = walked.entries.into_iter().filter(|entry| entry.kind == crate::folders::EntryKind::File && extract.takes(&entry.path)).map(|entry| entry.path).collect();
            (paths, walked.unreadable)
        }
    };
    let mut out = Vec::new();
    for path in paths {
        match std::fs::symlink_metadata(&path) {
            Ok(meta) => {
                let (dev, inode) = ids_of(&meta);
                let (size, mtime) = extract.size_and_time(&path, &meta);
                out.push(Found { path, size, mtime, dev, inode });
            }
            // Gone since it was listed: nothing to read. Otherwise, counted.
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => unreadable.push((path, err.to_string())),
        }
    }
    Ok((out, unreadable))
}

/// The stores of a harness that keeps its usage in a few files at known
/// places, not one a session: none for any other. Hermes: `state.db` at its
/// root and in each profile (`profiles/<name>/state.db`); nothing else
/// under its folder (its own code, caches, other databases) is looked at.
/// `root` itself not read is an error; a store that is not there is none.
pub fn stores_of(extract: Extract, root: &Path) -> Option<std::io::Result<Vec<PathBuf>>> {
    if extract != Extract::Hermes {
        return None;
    }
    let found = (|| {
        std::fs::read_dir(root)?;
        let mut out = vec![root.join("state.db")];
        if let Ok(profiles) = std::fs::read_dir(root.join("profiles")) {
            let mut named: Vec<PathBuf> = profiles.filter_map(Result::ok).filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir())).map(|entry| entry.path().join("state.db")).collect();
            named.sort();
            out.extend(named);
        }
        out.retain(|path| path.is_file());
        Ok(out)
    })();
    Some(found)
}

/// Each of a harness's stores and their logs, with what it is now (none
/// where it is not there).
pub type StoresStamp = Vec<(PathBuf, Option<FileStamp>)>;

/// A file's size, time, and device and inode where the system has them: a
/// file put in its place (a rename, a copy keeping its time) differs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    size: u64,
    mtime: Option<std::time::SystemTime>,
    dev: u64,
    inode: u64,
    /// A store's [`sqlite_stamp`]: its commits that change neither its
    /// size nor its time. None for its log (the store's own takes it in),
    /// and for a store this node has open or whose journal is live: looked
    /// at again in a while, it differs, and the store is read.
    content: Option<u64>,
}

impl FileStamp {
    fn of(meta: &std::fs::Metadata) -> Self {
        #[cfg(unix)]
        let (dev, inode) = {
            use std::os::unix::fs::MetadataExt;
            (meta.dev(), meta.ino())
        };
        #[cfg(not(unix))]
        let (dev, inode) = (0, 0);
        FileStamp { size: meta.len(), mtime: meta.modified().ok(), dev, inode, content: None }
    }
}

/// What a harness's stores ([`stores_of`]) and their write-ahead logs are
/// now, each with its size and time (none where it is not there), and each
/// store with its [`sqlite_stamp`] (a few bytes of its header, log and WAL
/// index read), to tell that one changed without watching its folder: none
/// for a harness with no stores at known places.
pub fn stores_stamp(extract: Extract, root: &Path) -> Option<StoresStamp> {
    let stores = stores_of(extract, root)?.unwrap_or_default();
    let stamp = |path: PathBuf, content: bool| {
        let now = std::fs::metadata(&path).ok().map(|meta| FileStamp { content: if content { sqlite_stamp_hash(&path) } else { None }, ..FileStamp::of(&meta) });
        (path, now)
    };
    let mut out = Vec::with_capacity(stores.len() * 2);
    for store in stores {
        // Its log beside its target, where SQLite keeps it.
        let wal = crate::past::sidecars(&store)("-wal");
        out.push(stamp(store, true));
        out.push(stamp(wal, false));
    }
    Some(out)
}

/// How each harness's import stands, for the hub.
#[derive(Default)]
pub struct Progress {
    by: Mutex<HashMap<String, (Arc<AtomicU64>, u64)>>,
    pub changed: tokio::sync::Notify,
    /// Reading stopped at [`QUEUE_MOST`]: the queue is to be read on once
    /// the hub has taken some ([`Progress::resume`]).
    pub paused: AtomicBool,
    /// Said when a paused import may go on.
    pub resume: tokio::sync::Notify,
}

impl Progress {
    fn begin(&self, harness: &str, total: u64) -> Arc<AtomicU64> {
        let done = Arc::new(AtomicU64::new(0));
        self.by.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(harness.to_owned(), (done.clone(), total));
        done
    }

    pub fn now(&self) -> Vec<ImportProgress> {
        let by = self.by.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut out: Vec<ImportProgress> = by.iter().map(|(harness, (done, total))| ImportProgress { harness: harness.clone(), done: done.load(Ordering::Relaxed).min(*total), total: *total }).collect();
        out.sort_by(|a, b| a.harness.cmp(&b.harness));
        out
    }

    /// The queue is full: reading stops here until it drains.
    fn pause(&self) {
        if !self.paused.swap(true, Ordering::AcqRel) {
            tracing::warn!(most = QUEUE_MOST, "the usage queue is full: transcripts wait to be read until the hub takes some");
        }
    }
}

/// Brings every transcript under `root` up to date. Returns how many
/// events were queued. Stops, its cursors where they were, when the queue
/// holds [`QUEUE_MOST`] events.
pub fn import_root(db: &Mutex<Connection>, progress: &Progress, harness: &str, root: &Path) -> anyhow::Result<usize> {
    import_root_most(db, progress, harness, root, QUEUE_MOST)
}

fn import_root_most(db: &Mutex<Connection>, progress: &Progress, harness: &str, root: &Path, most: u64) -> anyhow::Result<usize> {
    let Some(extract) = Extract::of(harness) else { return Ok(0) };
    let (files, unreadable) = walk(extract, root).map_err(|err| anyhow::anyhow!(crate::folders::unreadable_reason(root, &err, cfg!(target_os = "macos"))))?;
    if let Some((first, why)) = unreadable.first() {
        tracing::warn!(harness, root = %root.display(), unreadable = unreadable.len(), first = %first.display(), why = %why, "folders or files under a root could not be read: the usage in them is not read");
    }
    // What will be read: the files whose size, time or identity changed (a
    // SQLite file's header and logs too: [`sqlite_stamp`]).
    struct Held {
        size: i64,
        mtime: i64,
        dev: i64,
        inode: i64,
        offset: i64,
        schema: i64,
        tail: Vec<u8>,
    }
    let (held, mut waiting) = {
        let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut stmt = db.prepare("SELECT path, size, mtime_ns, dev, inode, offset, schema, tail_hash FROM usage_cursor WHERE harness = ?1")?;
        let rows = stmt.query_map([extract.harness()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                Held {
                    size: row.get(1)?,
                    mtime: row.get(2)?,
                    dev: row.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    inode: row.get::<_, Option<i64>>(4)?.unwrap_or(0),
                    offset: row.get(5)?,
                    schema: row.get(6)?,
                    tail: row.get(7)?,
                },
            ))
        })?;
        let held: HashMap<String, Held> = rows.collect::<rusqlite::Result<_>>()?;
        (held, queued(&db)?)
    };
    let mut todo = Vec::new();
    let mut total = 0u64;
    for found in files {
        match held.get(found.path.to_string_lossy().as_ref()) {
            Some(held)
                if held.size == found.size
                    && held.mtime == found.mtime
                    && held.dev == found.dev
                    && held.inode == found.inode
                    && held.schema == extract.schema()
                    && (!extract.sqlite() || (!held.tail.is_empty() && sqlite_stamp(&found.path).is_some_and(|stamp| stamp == held.tail))) => {}
            Some(held) => {
                total += (found.size - held.offset.max(0)).max(0) as u64;
                todo.push(found.path);
            }
            None => {
                total += found.size.max(0) as u64;
                todo.push(found.path);
            }
        }
    }
    let done = progress.begin(extract.harness(), total);
    let mut events = 0;
    let mut full = false;
    for path in todo {
        if waiting >= most {
            full = true;
            break;
        }
        match import_file_locked(db, extract, &path, Some(&done)) {
            Ok(read) => {
                events += read.events;
                waiting += read.events as u64;
            }
            Err(err) => tracing::warn!(path = %path.display(), error = %err, "usage could not be read from a transcript"),
        }
        if events > 0 && events % BATCH == 0 {
            progress.changed.notify_one();
        }
    }
    if full {
        progress.pause();
    } else {
        done.store(total, Ordering::Relaxed);
    }
    progress.changed.notify_one();
    Ok(events)
}

/// The same for the files a folder's watch named.
pub fn import_paths(db: &Mutex<Connection>, progress: &Progress, harness: &str, paths: &[PathBuf]) -> anyhow::Result<usize> {
    let Some(extract) = Extract::of(harness) else { return Ok(0) };
    let mut waiting = {
        let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        queued(&db)?
    };
    let mut events = 0;
    let mut named: Vec<PathBuf> = paths.iter().map(|path| extract.transcript_of(path)).collect();
    named.sort();
    named.dedup();
    for path in named.iter().filter(|path| extract.takes(path)) {
        if waiting >= QUEUE_MOST {
            progress.pause();
            break;
        }
        let read = import_file_locked(db, extract, path, None)?;
        events += read.events;
        waiting += read.events as u64;
    }
    if events > 0 {
        progress.changed.notify_one();
    }
    Ok(events)
}

/// Where the person's OpenCode keeps its store: under the `XDG_DATA_HOME`
/// its command runs with (`env`), else the node's own, else
/// `~/.local/share`. Only its size and time are looked at, to know when to
/// ask OpenCode again. It is never opened: OpenCode's own commands read it
/// ([`import_opencode_cli`]).
pub fn opencode_store_in(env: &[(String, Option<String>)]) -> PathBuf {
    let data = env
        .iter()
        .find(|(name, _)| name == "XDG_DATA_HOME")
        .and_then(|(_, value)| value.clone())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_DATA_HOME").map(PathBuf::from))
        .unwrap_or_else(|| crate::harness_tools::real_home().join(".local/share"));
    data.join("opencode/opencode.db")
}

/// Runs one of OpenCode's commands (its words after the command itself) and
/// gives back what it printed: OpenCode's own CLI, or a stand-in in tests.
pub type OpenCodeRun<'a> = dyn Fn(&[String]) -> anyhow::Result<Vec<u8>> + Sync + 'a;

/// How many sessions one list asks for.
const OPENCODE_PAGE: usize = 100;
/// How many pages of the list one look goes through at most; a walk down a
/// longer list goes on from there at the next look.
const OPENCODE_PAGES: usize = 20;
/// How many sessions one look reads at most; the rest wait for the next.
const OPENCODE_READS: usize = 64;
/// How many sessions are read at once.
const OPENCODE_READERS: usize = 4;
/// How often a session that will not be read is tried before it is passed
/// over (until it changes again).
const OPENCODE_TRIES: u64 = 3;
/// How long one of OpenCode's commands may run.
pub const OPENCODE_WAIT: Duration = Duration::from_secs(60);

/// A session's place in OpenCode's list, newest change first: its last
/// change and its id.
type OpenCodeAt = (i64, String);

/// Where a scope's reading of OpenCode's sessions stands.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct OpenCodeCursor {
    /// Every session at or below this place (its last change, its id) has
    /// been read as it was then.
    #[serde(default)]
    updated: i64,
    #[serde(default)]
    id: String,
    /// A walk down the list not finished yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    walk: Option<OpenCodeWalk>,
    /// A session that failed to be read, with how often.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failing: Option<(String, u64)>,
    /// How many looks in a row the list would not give the walk's page.
    #[serde(default, skip_serializing_if = "is_zero")]
    list_failures: u64,
    /// The first walk of a store the SQLite reader read before: what it
    /// finds older than [`RESEND_MS`] is left out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    resend_guard: bool,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// A walk down OpenCode's list, newest change first, to where the last one
/// ended: it may take more than one look.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct OpenCodeWalk {
    /// The newest session when it began: where every session is read once it
    /// is done. One that changes meanwhile goes above it, for the next walk.
    top: OpenCodeAt,
    /// The list's own cursor for the page it is on; none for the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    page: Option<String>,
    /// The last session it read (or passed over): those above it on its page
    /// are done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    below: Option<OpenCodeAt>,
    /// It went on from the first page once already, its page not listed,
    /// and has not gone further since: its page not listed again, it waits
    /// for the store to change rather than going on from the first page
    /// again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    reset_tried: bool,
}

/// A session as OpenCode's list shows it.
#[derive(Clone, Debug, PartialEq)]
struct OpenCodeListed {
    id: String,
    updated: i64,
    folder: Option<String>,
    /// The session that started it, for a subagent's.
    parent: Option<String>,
}

impl OpenCodeListed {
    fn at(&self) -> OpenCodeAt {
        (self.updated, self.id.clone())
    }
}

/// The JSON a command printed: from the first `open` byte on (OpenCode may
/// say something before it).
fn printed_json(printed: &[u8], open: u8) -> anyhow::Result<serde_json::Value> {
    let start = printed.iter().position(|b| *b == open).ok_or_else(|| anyhow::anyhow!("OpenCode printed no JSON: {}", String::from_utf8_lossy(&printed[..printed.len().min(200)])))?;
    Ok(serde_json::from_slice(&printed[start..])?)
}

/// One OpenCode assistant message of a session's export, once it has
/// finished: OpenCode 2's (`type: assistant`, `model.id`,
/// `model.providerID`) or OpenCode 1's (`{info, parts}`, or the message
/// itself). Its key is the one OpenCode's store gave it before
/// (`imp:opencode:{session}:{message}`), so a message read both ways is
/// kept once.
pub fn opencode_cli_event(message: &serde_json::Value, session: &str, project: Option<&str>) -> Option<ImportedUsage> {
    if let Some(info) = message.get("info").filter(|info| info.is_object()) {
        return opencode_event_as(info, None, Some(session)).map(|mut event| {
            event.project = event.project.or_else(|| project.map(str::to_owned));
            event
        });
    }
    if message.get("role").is_some() {
        return opencode_event_as(message, None, Some(session)).map(|mut event| {
            event.project = event.project.or_else(|| project.map(str::to_owned));
            event
        });
    }
    if message.get("type").and_then(|t| t.as_str()) != Some("assistant") {
        return None;
    }
    let tokens = from_opencode(message.get("tokens")?);
    if tokens.is_empty() {
        return None;
    }
    let time = message.get("time");
    let at = time.and_then(|t| t.get("completed")).and_then(|t| t.as_i64())?;
    let created = time.and_then(|t| t.get("created")).and_then(|t| t.as_i64()).unwrap_or(at);
    let id = message.get("id").and_then(|v| v.as_str()).filter(|id| !id.is_empty())?;
    let text = |pointer: &str| message.pointer(pointer).and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(str::to_owned);
    Some(ImportedUsage {
        key: format!("imp:opencode:{session}:{id}"),
        at,
        harness: "opencode".into(),
        provider: text("/model/providerID").or_else(|| text("/providerID")),
        model: text("/model/id").or_else(|| text("/modelID")),
        session: Some(session.to_owned()),
        project: project.map(str::to_owned),
        tokens,
        gen_ms: (at - created).max(0) as u64,
        speed: None,
        thread: None,
        account: None,
    })
}

/// One page of OpenCode's list, newest change first, from its own cursor
/// (none: the first page), and the cursor of the page after it.
fn opencode_page(run: &OpenCodeRun, page: Option<&str>) -> anyhow::Result<(Vec<OpenCodeListed>, Option<String>)> {
    let mut words: Vec<String> = ["api", "session.list", "--standalone", "--param"].iter().map(|w| (*w).to_owned()).collect();
    words.push(format!("limit={OPENCODE_PAGE}"));
    if let Some(page) = page {
        words.push("--param".into());
        words.push(format!("cursor={page}"));
    }
    let printed = printed_json(&run(&words)?, b'{')?;
    let items = printed.get("data").and_then(|data| data.as_array()).cloned().unwrap_or_default();
    let listed = items
        .iter()
        .filter_map(|item| {
            let id = item.get("id").and_then(|id| id.as_str()).filter(|id| !id.is_empty())?;
            let updated = item.pointer("/time/updated").and_then(|t| t.as_i64()).unwrap_or(0);
            let folder = item.pointer("/location/directory").or_else(|| item.get("directory")).and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(str::to_owned);
            let parent = item.get("parentID").and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(str::to_owned);
            Some(OpenCodeListed { id: id.to_owned(), updated, folder, parent })
        })
        .collect();
    let next = printed.pointer("/cursor/next").and_then(|n| n.as_str()).filter(|n| !n.is_empty()).map(str::to_owned);
    Ok((listed, next))
}

/// Each session's export as OpenCode prints it, a few at once.
fn opencode_exports(run: &OpenCodeRun, sessions: &[&OpenCodeListed]) -> Vec<anyhow::Result<serde_json::Value>> {
    let mut exports: Vec<Option<anyhow::Result<serde_json::Value>>> = (0..sessions.len()).map(|_| None).collect();
    for (part, out) in sessions.chunks(OPENCODE_READERS).zip(exports.chunks_mut(OPENCODE_READERS)) {
        std::thread::scope(|scope| {
            for (session, slot) in part.iter().zip(out.iter_mut()) {
                scope.spawn(move || {
                    let words: Vec<String> = vec!["session".into(), "export".into(), "--standalone".into(), session.id.clone()];
                    *slot = Some(run(&words).and_then(|printed| printed_json(&printed, b'{')));
                });
            }
        });
    }
    exports.into_iter().map(|export| export.unwrap_or_else(|| Err(anyhow::anyhow!("not read")))).collect()
}

/// Which requests of an OpenCode session are queued, and as what, given the
/// session's parent (a subagent's session has one) and each request: as
/// [`Keep`].
pub type OpenCodeKeep<'a> = dyn FnMut(Option<&str>, &mut ImportedUsage) -> bool + 'a;

/// What one look at OpenCode's sessions did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenCodeRead {
    /// How many events were queued.
    pub events: usize,
    /// A walk down the list is still under way: the next look goes on with
    /// it whether its store changed or not.
    pub more: bool,
}

/// Brings the usage of the OpenCode sessions in one scope (`scope` names it,
/// `run` runs OpenCode there) up to date through OpenCode's own commands:
/// its list of sessions (`opencode api session.list --standalone`), newest
/// change first, walked down to where the last walk began, and each changed
/// session's export (`opencode session export --standalone`), a few at
/// once. A walk longer than one look ([`OPENCODE_PAGES`], [`OPENCODE_READS`])
/// goes on from where it stopped at the next look; no session below where
/// it stands is passed over. While it is under way, each look first reads
/// the sessions that changed above where it began (up to half its reads), so
/// a long walk never holds up what is being used now. A session read as it
/// is now (its last change as the list says it, kept when it is read) is
/// not read again, at the next look or by the next walk. A page of the walk
/// the list will not give (its cursor no longer good, OpenCode upgraded) is
/// asked for a few looks, then the walk goes on from the first page,
/// passing over what it has read; not given that way either, the walk
/// waits for the store to change (`more` false). Each session keeps the time of the newest finished
/// message read of it, so only what came after is queued, in whatever order
/// its sessions are read; a message not finished yet is read once it is.
/// What `keep` leaves out is passed over for good.
///
/// The first walk of a scope whose store the SQLite reader this one
/// replaces read before (`usage_store`) leaves out every message older than
/// [`RESEND_MS`], which the hub may no longer hold; it holds the newer ones
/// already by their keys, the same as that reader's.
pub fn import_opencode_cli(db: &Mutex<Connection>, progress: &Progress, scope: &str, store: Option<&Path>, run: &OpenCodeRun, keep: &mut OpenCodeKeep, now: i64) -> anyhow::Result<OpenCodeRead> {
    let meta_key = format!("opencode-cli:{scope}");
    let (mut cursor, waiting) = {
        let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let held: Option<String> = db.query_row("SELECT value FROM usage_meta WHERE key = ?1", [&meta_key], |row| row.get(0)).optional()?;
        let cursor = match held {
            Some(text) => serde_json::from_str(&text).unwrap_or_default(),
            None => {
                let read_before = match store {
                    Some(store) => db.query_row("SELECT 1 FROM usage_store WHERE path = ?1", [store.to_string_lossy()], |_| Ok(())).optional()?.is_some(),
                    None => false,
                };
                OpenCodeCursor { resend_guard: read_before, ..OpenCodeCursor::default() }
            }
        };
        (cursor, queued(&db)?)
    };
    if waiting >= QUEUE_MOST {
        progress.pause();
        return Ok(OpenCodeRead { events: 0, more: cursor.walk.is_some() });
    }
    let save = |cursor: &OpenCodeCursor| -> anyhow::Result<()> {
        let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        db.execute("INSERT OR REPLACE INTO usage_meta (key, value) VALUES (?1, ?2)", params![meta_key, serde_json::to_string(cursor)?])?;
        Ok(())
    };
    let (mut events, mut reads) = (0, 0);
    // The first page as the fresh sessions were looked for on it, for
    // a walk that is on it to go on with.
    let mut head: Option<(Vec<OpenCodeListed>, Option<String>)> = None;
    if let Some(top) = cursor.walk.as_ref().map(|walk| walk.top.clone()) {
        let (listed, next) = opencode_page(run, None)?;
        // One read as it is now (by an earlier look) is not read again.
        let mut fresh: Vec<&OpenCodeListed> = Vec::new();
        for session in listed.iter().filter(|session| session.at() > top) {
            if fresh.len() >= OPENCODE_READS / 2 {
                break;
            }
            if !opencode_unchanged(db, scope, session)? {
                fresh.push(session);
            }
        }
        for (session, export) in fresh.iter().zip(opencode_exports(run, &fresh)) {
            reads += 1;
            match export {
                // The walk stands where it was: it is saved as it is.
                Ok(document) => events += take_opencode_session(db, progress, &meta_key, scope, session, &document, &cursor, keep, now)?,
                // The next walk reads it, and tries it again then.
                Err(err) => tracing::warn!(scope, session = %session.id, error = %err, "an OpenCode session could not be read for its usage"),
            }
        }
        if cursor.walk.as_ref().is_some_and(|walk| walk.page.is_none()) {
            head = Some((listed, next));
        }
    }
    for _ in 0..OPENCODE_PAGES {
        if reads >= OPENCODE_READS {
            break;
        }
        let done: OpenCodeAt = (cursor.updated, cursor.id.clone());
        let page = cursor.walk.as_ref().and_then(|walk| walk.page.clone());
        let (listed, next) = match head.take() {
            Some(listed) => listed,
            None => match opencode_page(run, page.as_deref()) {
                Ok(listed) => listed,
                // Cut by the node's stop: no failure of the list's.
                Err(err) if page.is_some() && !err.is::<Stopped>() => {
                    cursor.list_failures += 1;
                    if cursor.list_failures < OPENCODE_TRIES {
                        save(&cursor)?;
                        return Err(err);
                    }
                    cursor.list_failures = 0;
                    if cursor.walk.as_ref().is_some_and(|walk| walk.reset_tried) {
                        // Not listed from the first page either: the walk
                        // waits for the store to change, not the next look.
                        tracing::warn!(scope, error = %err, "OpenCode's list will not go on from where the walk stood, even from the first page: the walk waits for its store to change");
                        save(&cursor)?;
                        return Ok(OpenCodeRead { events, more: false });
                    }
                    // Its cursor no longer good: the walk goes on from the
                    // first page, what it read passed over by where it
                    // stands (`below`).
                    tracing::warn!(scope, error = %err, "OpenCode's list will not go on from where the walk stood: it goes on from the first page");
                    if let Some(walk) = cursor.walk.as_mut() {
                        walk.page = None;
                        walk.reset_tried = true;
                    }
                    save(&cursor)?;
                    continue;
                }
                Err(err) => return Err(err),
            },
        };
        cursor.list_failures = 0;
        let mut walk = match cursor.walk.clone() {
            Some(walk) => walk,
            None => match listed.first() {
                // Nothing changed since the last walk (or no session at all).
                None => break,
                Some(first) if first.at() <= done => break,
                Some(first) => OpenCodeWalk { top: first.at(), ..OpenCodeWalk::default() },
            },
        };
        let reached = listed.iter().any(|session| session.at() <= done);
        let todo: Vec<&OpenCodeListed> = listed.iter().filter(|session| session.at() > done && session.at() <= walk.top && walk.below.as_ref().is_none_or(|below| session.at() < *below)).collect();
        // One read as it is now already (above an earlier walk's top, by
        // an earlier look) is passed over, not read again.
        let mut unchanged = Vec::with_capacity(todo.len());
        for session in &todo {
            unchanged.push(opencode_unchanged(db, scope, session)?);
        }
        let wanted: Vec<usize> = (0..todo.len()).filter(|n| !unchanged[*n]).collect();
        let room = (OPENCODE_READS.saturating_sub(reads)).min(wanted.len());
        let reading: Vec<&OpenCodeListed> = wanted[..room].iter().map(|n| todo[*n]).collect();
        // This look goes down its page to the first session left for the next.
        let end = wanted.get(room).copied().unwrap_or(todo.len());
        let mut exports = opencode_exports(run, &reading).into_iter();
        let mut stopped = false;
        for (n, session) in todo[..end].iter().enumerate() {
            if unchanged[n] {
                if cursor.failing.as_ref().is_some_and(|(id, _)| *id == session.id) {
                    cursor.failing = None;
                }
                walk.below = Some(session.at());
                walk.reset_tried = false;
                cursor.walk = Some(walk.clone());
                continue;
            }
            reads += 1;
            let export = exports.next().unwrap_or_else(|| Err(anyhow::anyhow!("not read")));
            let document = match export {
                Ok(document) => document,
                // Cut by the node's stop: no try of the session's.
                Err(err) if err.is::<Stopped>() => return Err(err),
                Err(err) => {
                    // Tried again on the next look; passed over after a few.
                    let tries = match &cursor.failing {
                        Some((id, tries)) if *id == session.id => tries + 1,
                        _ => 1,
                    };
                    tracing::warn!(scope, session = %session.id, tries, error = %err, "an OpenCode session could not be read for its usage");
                    if tries < OPENCODE_TRIES {
                        cursor.failing = Some((session.id.clone(), tries));
                        stopped = true;
                        break;
                    }
                    cursor.failing = None;
                    walk.below = Some(session.at());
                    walk.reset_tried = false;
                    cursor.walk = Some(walk.clone());
                    save(&cursor)?;
                    continue;
                }
            };
            cursor.failing = None;
            walk.below = Some(session.at());
            walk.reset_tried = false;
            cursor.walk = Some(walk.clone());
            events += take_opencode_session(db, progress, &meta_key, scope, session, &document, &cursor, keep, now)?;
        }
        if stopped || end < todo.len() {
            // Its page is not done: the next look reads it again from there.
            cursor.walk = Some(walk);
            save(&cursor)?;
            break;
        }
        if reached || next.is_none() || listed.is_empty() {
            // Down to where the last walk began: every session to its top is read.
            (cursor.updated, cursor.id) = walk.top;
            cursor.walk = None;
            cursor.resend_guard = false;
            save(&cursor)?;
            break;
        }
        walk.page = next;
        cursor.walk = Some(walk);
        save(&cursor)?;
    }
    Ok(OpenCodeRead { events, more: cursor.walk.is_some() })
}

/// Whether a session was read as it is now: its last change, as the list
/// says it, the one it had when it was last read. A session the list gives
/// no last change for (`0`), or one read before its last change was kept
/// (`-1`), never is.
fn opencode_unchanged(db: &Mutex<Connection>, scope: &str, session: &OpenCodeListed) -> anyhow::Result<bool> {
    if session.updated <= 0 {
        return Ok(false);
    }
    let session_key = format!("opencode-cli:{scope}#{}", session.id);
    let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let read: Option<i64> = db.query_row("SELECT mtime_ns FROM usage_store WHERE path = ?1", [&session_key], |row| row.get(0)).optional()?;
    Ok(read == Some(session.updated))
}

/// Queues what is new in one session's export (`document`), as
/// [`import_opencode_cli`] reads it, moves the session's own mark to its
/// newest finished message, and saves where the walk stands (`cursor`), all
/// at once. Returns how many events were queued.
#[allow(clippy::too_many_arguments)]
fn take_opencode_session(db: &Mutex<Connection>, progress: &Progress, meta_key: &str, scope: &str, session: &OpenCodeListed, document: &serde_json::Value, cursor: &OpenCodeCursor, keep: &mut OpenCodeKeep, now: i64) -> anyhow::Result<usize> {
    let session_key = format!("opencode-cli:{scope}#{}", session.id);
    let high: i64 = {
        let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        db.query_row("SELECT last_rowid FROM usage_store WHERE path = ?1", [&session_key], |row| row.get(0)).optional()?.unwrap_or(0)
    };
    let info = document.get("info");
    let folder = session.folder.clone().or_else(|| info.and_then(|info| info.pointer("/location/directory").or_else(|| info.get("directory"))).and_then(|v| v.as_str()).map(str::to_owned));
    // A subagent's session names the session that started it.
    let parent = session.parent.clone().or_else(|| info.and_then(|info| info.get("parentID")).and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(str::to_owned));
    let project = folder.as_deref().and_then(project_of);
    let messages = document.get("messages").and_then(|m| m.as_array()).map(Vec::as_slice).unwrap_or_default();
    let mut found: Vec<ImportedUsage> = messages
        .iter()
        .filter_map(|message| opencode_cli_event(message, &session.id, project.as_deref()))
        // Its answers come one after another: what finished after the
        // newest read is all that is new.
        .filter(|event| event.at > high)
        .filter(|event| !(cursor.resend_guard && event.at < now - RESEND_MS))
        .collect();
    let newest = found.iter().map(|event| event.at).max().unwrap_or(high).max(high);
    found.retain_mut(|event| keep(parent.as_deref(), event));
    let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let tx = db.unchecked_transaction()?;
    {
        let mut put = tx.prepare_cached("INSERT INTO usage_out (body) VALUES (?1)")?;
        for event in &found {
            put.execute([serde_json::to_string(event)?])?;
        }
    }
    // Its last change as read (`mtime_ns`): not read again until it changes.
    tx.execute(
        "INSERT INTO usage_store (path, last_rowid, size, mtime_ns) VALUES (?1, ?2, -1, ?3) ON CONFLICT (path) DO UPDATE SET last_rowid = excluded.last_rowid, mtime_ns = excluded.mtime_ns",
        params![session_key, newest, session.updated],
    )?;
    tx.execute("INSERT OR REPLACE INTO usage_meta (key, value) VALUES (?1, ?2)", params![meta_key, serde_json::to_string(cursor)?])?;
    tx.commit()?;
    if !found.is_empty() {
        progress.changed.notify_one();
    }
    Ok(found.len())
}

/// Runs OpenCode's command at `path` with `words`, in `dir`, with `env` on
/// top of the node's own, for at most [`OPENCODE_WAIT`]: what it printed.
/// It and all it started are gone when this returns, also when it is late or
/// the node stops ([`crate::host_probes::Probes::output`]).
pub fn run_opencode(path: &Path, env: &[(String, Option<String>)], dir: &Path, words: &[String]) -> anyhow::Result<Vec<u8>> {
    run_opencode_within(crate::host_probes::global(), path, env, dir, words, OPENCODE_WAIT)
}

/// [`run_opencode`] under `probes`, waited for at most `wait`.
fn run_opencode_within(probes: &crate::host_probes::Probes, path: &Path, env: &[(String, Option<String>)], dir: &Path, words: &[String], wait: Duration) -> anyhow::Result<Vec<u8>> {
    let named = format!("opencode {}", words.join(" "));
    probes.output(&crate::host_probes::Asked { program: path, args: words, env, dir, named: &named, wait, last_words: 500 })
}

/// Where OpenCode's command is on this machine, as its settings say to
/// look for it; none (said once) when it is not installed.
pub fn opencode_command(node: &crate::node::Node) -> Option<PathBuf> {
    static SAID: AtomicBool = AtomicBool::new(false);
    let settings = node.shared.settings();
    let setup = crate::settings::for_harness(&settings, "opencode").and_then(|table| table.setup.clone());
    let found = match setup {
        Some(setup) => crate::setup::find(&setup),
        None => crate::setup::find(&pill_proto::wire::HarnessSetup { command: "opencode".into(), ..Default::default() }),
    };
    if found.is_none() && !SAID.swap(true, Ordering::Relaxed) {
        tracing::info!("OpenCode is not installed here: the usage of its sessions is not read");
    }
    found
}

/// A store's size and time, with its write-ahead log's: whether it changed
/// since `seen`, which it then becomes. A store that is not there changes
/// nothing; one looked at `every` times unchanged is said changed, so a
/// store that moved is still read now and then.
pub struct StoreLook {
    seen: Option<(u64, i64)>,
    looks: u32,
}

impl StoreLook {
    pub const EVERY: u32 = 20;

    pub fn new() -> StoreLook {
        StoreLook { seen: None, looks: 0 }
    }

    pub fn changed(&mut self, store: &Path) -> bool {
        self.looks += 1;
        let Ok(meta) = std::fs::metadata(store) else {
            return self.looks.is_multiple_of(Self::EVERY);
        };
        let wal = std::fs::metadata(crate::past::sidecars(store)("-wal")).ok();
        let now = (meta.len() + wal.as_ref().map_or(0, |m| m.len()), mtime_ns(&meta).max(wal.as_ref().map_or(0, mtime_ns)));
        let changed = self.seen != Some(now) || self.looks.is_multiple_of(Self::EVERY);
        self.seen = Some(now);
        changed
    }
}

impl Default for StoreLook {
    fn default() -> Self {
        StoreLook::new()
    }
}

/// The next batch to send after `after`, with the number of its last event.
pub fn batch_after(db: &Connection, after: u64) -> anyhow::Result<Option<(u64, Vec<ImportedUsage>)>> {
    let mut stmt = db.prepare_cached("SELECT seq, body FROM usage_out WHERE seq > ?1 ORDER BY seq LIMIT ?2")?;
    let rows: Vec<(i64, String)> = stmt.query_map(params![after as i64, BATCH as i64], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let Some(last) = rows.last().map(|r| r.0 as u64) else { return Ok(None) };
    Ok(Some((last, rows.iter().filter_map(|(_, body)| serde_json::from_str(body).ok()).collect())))
}

/// The hub holds every batch up to `upto`: they are let go.
pub fn acked(db: &Connection, upto: u64) -> anyhow::Result<()> {
    db.execute("DELETE FROM usage_out WHERE seq <= ?1", [upto.min(i64::MAX as u64) as i64])?;
    Ok(())
}

/// A batch the hub would not take, asked of it again and again: set aside
/// (the newest [`DEAD_MOST`] are kept) so the batches behind it can go.
pub fn set_aside(db: &Connection, after: u64, upto: u64) -> anyhow::Result<u64> {
    let tx = db.unchecked_transaction()?;
    let moved = tx.execute("INSERT OR REPLACE INTO usage_dead (seq, body, at_ms) SELECT seq, body, ?3 FROM usage_out WHERE seq > ?1 AND seq <= ?2", params![after.min(i64::MAX as u64) as i64, upto.min(i64::MAX as u64) as i64, now_ms()])?;
    tx.execute("DELETE FROM usage_out WHERE seq > ?1 AND seq <= ?2", params![after.min(i64::MAX as u64) as i64, upto.min(i64::MAX as u64) as i64])?;
    tx.execute("DELETE FROM usage_dead WHERE seq NOT IN (SELECT seq FROM usage_dead ORDER BY seq DESC LIMIT ?1)", [DEAD_MOST])?;
    tx.commit()?;
    Ok(moved as u64)
}

/// What the node's link needs of the importer.
pub struct Sender {
    /// The queue's epoch ([`migrate`]): every batch says it.
    pub epoch: String,
    /// The last number the hub holds of this queue.
    pub acked: AtomicU64,
    pub ack: tokio::sync::Notify,
    /// The last number sent on this link: an acknowledgement past it is not
    /// of this queue.
    sent: AtomicU64,
    /// Numbers set aside, never acknowledged: the next batch goes on after.
    skipped: AtomicU64,
    /// The hub said no epoch in its welcome (it is from before them): its
    /// acknowledgements say none either.
    legacy: AtomicBool,
}

impl Default for Sender {
    fn default() -> Self {
        Sender::new(String::new())
    }
}

impl Sender {
    pub fn new(epoch: String) -> Sender {
        Sender { epoch, acked: AtomicU64::new(0), ack: tokio::sync::Notify::new(), sent: AtomicU64::new(0), skipped: AtomicU64::new(0), legacy: AtomicBool::new(false) }
    }
}

/// How long a batch waits for its acknowledgement before it is sent again.
const ACK_WAIT: Duration = Duration::from_secs(60);
/// A batch sent this many times without an acknowledgement, on a line that
/// stayed up, is set aside.
const UNANSWERED_MOST: u32 = 5;
/// How often the queue is looked at when nothing says it changed.
const LOOK_AGAIN: Duration = Duration::from_secs(30);

/// How the queue is sent: the waits, so a test need not wait a minute.
#[derive(Clone, Copy, Debug)]
pub struct SendPace {
    pub ack_wait: Duration,
    pub unanswered_most: u32,
    pub look_again: Duration,
}

impl Default for SendPace {
    fn default() -> Self {
        SendPace { ack_wait: ACK_WAIT, unanswered_most: UNANSWERED_MOST, look_again: LOOK_AGAIN }
    }
}

/// The hub's welcome: what it holds of this node's queue, and in which
/// epoch. Only the queue's own epoch lets anything go; another (the store
/// was made again since) holds nothing of this queue.
pub fn welcomed(sessions: &crate::sessions::Sessions, held: u64, held_epoch: &str) -> u64 {
    let sender = &sessions.usage_sender;
    sender.legacy.store(held_epoch.is_empty(), Ordering::Release);
    sender.sent.store(0, Ordering::Release);
    let held = if !held_epoch.is_empty() && held_epoch == sender.epoch { held } else { 0 };
    if held > 0 {
        let db = sessions.db();
        if let Err(err) = acked(&db, held) {
            tracing::warn!(error = %err, "acknowledged usage could not be let go");
        }
    }
    sender.acked.store(held, Ordering::Release);
    held
}

/// Sends the queue to the hub, a batch at a time, each after the one before
/// was acknowledged; `held` is what the hub said it holds in its welcome,
/// of the queue of epoch `held_epoch`.
pub async fn send(node: Arc<crate::node::Node>, held: u64, held_epoch: String, out: tokio::sync::mpsc::Sender<NodeFrame>) {
    send_queue(&node.sessions, held, &held_epoch, out, SendPace::default()).await
}

pub async fn send_queue(sessions: &crate::sessions::Sessions, held: u64, held_epoch: &str, out: tokio::sync::mpsc::Sender<NodeFrame>, pace: SendPace) {
    welcomed(sessions, held, held_epoch);
    let sender = &sessions.usage_sender;
    let mut told: Vec<ImportProgress> = Vec::new();
    // The batch last sent and how often it went unanswered.
    let mut unanswered: (u64, u32) = (0, 0);
    loop {
        let after = sender.acked.load(Ordering::Acquire).max(sender.skipped.load(Ordering::Acquire));
        let batch = {
            let db = sessions.db();
            batch_after(&db, after)
        };
        let progress = sessions.usage_progress.now();
        match batch {
            Ok(Some((upto, events))) => {
                told = progress.clone();
                sender.sent.fetch_max(upto, Ordering::AcqRel);
                if out.send(NodeFrame::Usage(UsageFrame { upto, epoch: sender.epoch.clone(), events, progress })).await.is_err() {
                    return;
                }
                // Wait for the hub to hold it, or send it again.
                let wait = async {
                    while sender.acked.load(Ordering::Acquire) < upto {
                        sender.ack.notified().await;
                    }
                };
                if tokio::time::timeout(pace.ack_wait, wait).await.is_ok() {
                    unanswered = (0, 0);
                    resume_if_drained(sessions);
                    continue;
                }
                unanswered = if unanswered.0 == upto { (upto, unanswered.1 + 1) } else { (upto, 1) };
                if unanswered.1 >= pace.unanswered_most {
                    let moved = {
                        let db = sessions.db();
                        set_aside(&db, after, upto)
                    };
                    match moved {
                        Ok(moved) => tracing::warn!(after, upto, events = moved, "the hub would not take a batch of usage: it is set aside"),
                        Err(err) => tracing::warn!(error = %err, "a batch of usage the hub would not take could not be set aside"),
                    }
                    sender.skipped.fetch_max(upto, Ordering::AcqRel);
                    unanswered = (0, 0);
                    resume_if_drained(sessions);
                }
                continue;
            }
            Ok(None) if progress != told => {
                told = progress.clone();
                // The frame says `after` of this queue: the hub's answer,
                // an acknowledgement up to it, is of this link.
                sender.sent.fetch_max(after, Ordering::AcqRel);
                if out.send(NodeFrame::Usage(UsageFrame { upto: after, epoch: sender.epoch.clone(), events: Vec::new(), progress })).await.is_err() {
                    return;
                }
            }
            Ok(None) => resume_if_drained(sessions),
            Err(err) => tracing::warn!(error = %err, "usage could not be read for the hub"),
        }
        tokio::select! {
            _ = sessions.usage_progress.changed.notified() => {}
            _ = tokio::time::sleep(pace.look_again) => {}
        }
    }
}

/// A paused import goes on once the queue is down to half.
fn resume_if_drained(sessions: &crate::sessions::Sessions) {
    let progress = &sessions.usage_progress;
    if !progress.paused.load(Ordering::Acquire) {
        return;
    }
    let waiting = queued(&sessions.db()).unwrap_or(u64::MAX);
    if waiting <= QUEUE_MOST / 2 {
        progress.paused.store(false, Ordering::Release);
        progress.resume.notify_waiters();
    }
}

/// The hub's acknowledgement.
pub fn take_ack(node: &crate::node::Node, upto: u64, epoch: &str) {
    take_ack_in(&node.sessions, upto, epoch);
}

/// Takes an acknowledgement of this queue's: of its epoch (or, from a hub
/// from before epochs, of none) and no further than was sent on this link.
/// Any other is not of this queue, and lets nothing go. Returns whether it
/// was taken.
pub fn take_ack_in(sessions: &crate::sessions::Sessions, upto: u64, epoch: &str) -> bool {
    let sender = &sessions.usage_sender;
    let ours = if epoch.is_empty() { sender.legacy.load(Ordering::Acquire) } else { epoch == sender.epoch };
    if !ours || upto > sender.sent.load(Ordering::Acquire) {
        tracing::warn!(upto, epoch, "an acknowledgement of usage not of this queue: nothing is let go");
        return false;
    }
    {
        let db = sessions.db();
        if let Err(err) = acked(&db, upto) {
            tracing::warn!(error = %err, "acknowledged usage could not be let go");
        }
    }
    sender.acked.fetch_max(upto, Ordering::AcqRel);
    sender.ack.notify_waiters();
    true
}

/// Reads the usage of the person's own OpenCode sessions while an OpenCode
/// source is read, through OpenCode's own commands ([`import_opencode_cli`]):
/// a look at its store's size and time, and the commands run only when it
/// changed, or while a walk down its list is still under way. Those of the
/// node's own OpenCode runs that share this store (when OpenCode's settings
/// name no home of their own for them; the shipped ones do, with their own
/// `XDG_DATA_HOME`) are counted already (`crate::run_usage::opencode_keep`):
/// passed over here.
/// OpenCode not installed here: nothing, said once. Ends where the node takes
/// no such look ([`crate::host_probes::SKIP_VAR`]), and when it stops.
pub async fn poll_opencode(node: Arc<crate::node::Node>) {
    if node.sessions.probes().skipped() {
        tracing::info!("the usage of OpenCode's sessions is not read: {} is set", crate::host_probes::SKIP_VAR);
        return;
    }
    let mut look = StoreLook::new();
    let mut more = false;
    loop {
        let reads = node.sessions.sources().map(|sources| sources.iter().any(|(_, format)| matches!(format, pill_proto::wire::SourceFormat::Harness { harness } if harness == "opencode"))).unwrap_or(false);
        let env = if reads { node.sessions.command_env("opencode", false).ok() } else { None };
        if let Some(env) = env {
            let store = opencode_store_in(&env);
            // Looked at every time, so what it saw stays current.
            let changed = look.changed(&store);
            if more || changed {
                let inner = node.clone();
                let read = tokio::task::spawn_blocking(move || -> anyhow::Result<OpenCodeRead> {
                    let Some(command) = opencode_command(&inner) else { return Ok(OpenCodeRead::default()) };
                    let home = crate::harness_tools::real_home();
                    let run = |words: &[String]| run_opencode_within(inner.sessions.probes(), &command, &env, &home, words, OPENCODE_WAIT);
                    let mut keep = crate::run_usage::opencode_keep(inner.store())?;
                    import_opencode_cli(inner.sessions.db_mutex(), &inner.sessions.usage_progress, "person", Some(&store), &run, &mut keep, now_ms())
                })
                .await;
                more = match read {
                    Ok(Ok(read)) => read.more,
                    Ok(Err(err)) if err.is::<Stopped>() => return,
                    Ok(Err(err)) => {
                        tracing::warn!(error = %err, "OpenCode's sessions could not be read for usage");
                        // A walk under way is tried again at the next look.
                        more
                    }
                    Err(_) => more,
                };
            }
        } else {
            more = false;
        }
        tokio::time::sleep(LOOK_AGAIN).await;
    }
}

/// Which of the events read are queued, and as what: given each event, it
/// says whether to keep it, and may add to it (its thread, its account).
pub type Keep<'a> = dyn FnMut(&mut ImportedUsage) -> bool + 'a;

/// Brings every transcript under `root` up to date, as [`import_root`]
/// does, and queues only what `keep` keeps. What it leaves out is passed
/// over for good: the file's cursor moves past it. Reports no progress: it
/// is for the node's own folders (`crate::run_usage`), whose reading is no
/// import of history. Stops, its cursors where they were, when the queue
/// holds [`QUEUE_MOST`] events.
pub fn import_root_kept(db: &Mutex<Connection>, harness: &str, root: &Path, keep: &mut Keep) -> anyhow::Result<usize> {
    Ok(import_root_report(db, harness, root, keep)?.queued)
}

/// What a reading of a harness's home came to ([`import_root_report`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RootRead {
    /// Requests queued for the hub.
    pub queued: usize,
    /// Every transcript under the home was read through: none could not be
    /// read, none failed to scan, and the reading did not stop with the
    /// queue full. Only then may a transcript be removed without losing a
    /// request not yet counted.
    pub complete: bool,
}

/// [`import_root_kept`], saying whether every transcript was read through.
pub fn import_root_report(db: &Mutex<Connection>, harness: &str, root: &Path, keep: &mut Keep) -> anyhow::Result<RootRead> {
    let Some(extract) = Extract::of(harness) else { return Ok(RootRead { queued: 0, complete: true }) };
    let mut waiting = queued(&db.lock().unwrap_or_else(std::sync::PoisonError::into_inner))?;
    let mut read = RootRead { queued: 0, complete: true };
    // A home a harness has written nothing in yet: nothing to read.
    let (files, unreadable) = match walk(extract, root) {
        Ok(walked) => walked,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(read),
        Err(err) => return Err(anyhow::anyhow!(crate::folders::unreadable_reason(root, &err, cfg!(target_os = "macos")))),
    };
    if let Some((first, why)) = unreadable.first() {
        tracing::warn!(harness, root = %root.display(), unreadable = unreadable.len(), first = %first.display(), why = %why, "folders or files under a harness's home could not be read: the usage in them is not read");
        read.complete = false;
    }
    for found in files {
        if waiting >= QUEUE_MOST {
            read.complete = false;
            break;
        }
        let held = cursor_of(&db.lock().unwrap_or_else(std::sync::PoisonError::into_inner), &found.path.to_string_lossy())?;
        let Some(mut scanned) = (match scan_file(extract, &found.path, held, None, now_ms()) {
            Ok(scanned) => scanned,
            Err(err) => {
                tracing::warn!(path = %found.path.display(), error = %err, "usage could not be read from a transcript");
                read.complete = false;
                continue;
            }
        }) else {
            continue;
        };
        scanned.events.retain_mut(|event| keep(event));
        scanned.read.events = scanned.events.len();
        let committed = commit_file(&db.lock().unwrap_or_else(std::sync::PoisonError::into_inner), scanned)?;
        read.queued += committed.events;
        waiting += committed.events as u64;
    }
    Ok(read)
}

/// Every request in the transcripts under `root`, read whole once, with no
/// cursor kept: for a folder about to be taken away (a system job's home,
/// `crate::run_usage::read_job_home`). A file that cannot be read is
/// passed over.
pub fn read_once(extract: Extract, root: &Path) -> Vec<ImportedUsage> {
    let Ok((files, _)) = walk(extract, root) else { return Vec::new() };
    let mut events = Vec::new();
    for found in files {
        match scan_file(extract, &found.path, None, None, now_ms()) {
            Ok(Some(scanned)) => events.extend(scanned.events),
            Ok(None) => {}
            Err(err) => tracing::debug!(path = %found.path.display(), error = %err, "usage could not be read from a transcript"),
        }
    }
    events
}

/// Queues events for the hub as they are, beside what was read from
/// transcripts.
pub fn queue_events(db: &Mutex<Connection>, progress: &Progress, events: &[ImportedUsage]) -> anyhow::Result<()> {
    if events.is_empty() {
        return Ok(());
    }
    {
        let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let tx = db.unchecked_transaction()?;
        {
            let mut put = tx.prepare_cached("INSERT INTO usage_out (body) VALUES (?1)")?;
            for event in events {
                put.execute([serde_json::to_string(event)?])?;
            }
        }
        tx.commit()?;
    }
    progress.changed.notify_one();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn times_are_read_with_their_offsets() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_time("2026-11-17T00:00:00.000Z"), Some(1_794_873_600_000));
        assert_eq!(parse_time("2026-11-17T04:00:00.5+04:00"), Some(1_794_873_600_500));
        assert_eq!(parse_time("2026-11-16T20:00:00-04:00"), Some(1_794_873_600_000));
        assert_eq!(parse_time("not a time"), None);
    }

    /// 2026-11-20T00:00:00Z: the time the tests' transcripts are read at.
    const NOW: i64 = 1_795_132_800_000;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-usage-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        migrate(&db).unwrap();
        db
    }

    /// Unix milliseconds as `2026-11-17T10:00:00.000Z`.
    fn iso(ms: i64) -> String {
        let (days, rest) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
        // Civil date from days (Howard Hinnant's algorithm).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z", rest / 3_600_000, rest / 60_000 % 60, rest / 1000 % 60, rest % 1000)
    }

    fn queued_events(db: &Connection) -> Vec<ImportedUsage> {
        batch_after(db, 0).unwrap().map(|(_, events)| events).unwrap_or_default()
    }

    fn append(path: &Path, text: &str) {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    fn claude_line(id: &str, output: u64, at: &str) -> String {
        format!(
            "{{\"type\":\"assistant\",\"timestamp\":\"{at}\",\"sessionId\":\"s1\",\"cwd\":\"/w/pill\",\"message\":{{\"id\":\"{id}\",\"model\":\"claude-opus-5-5\",\"usage\":{{\"input_tokens\":10,\"output_tokens\":{output},\"cache_read_input_tokens\":100,\"cache_creation_input_tokens\":20,\"cache_creation\":{{\"ephemeral_5m_input_tokens\":5,\"ephemeral_1h_input_tokens\":15}}}}}}}}\n"
        )
    }

    const AGY_SESSION: &str = "3f2b9c1e-5d7a-4e8b-9c0d-1a2b3c4d5e6f";

    /// The sample Antigravity session the harness's settings ship with, in
    /// a folder of its own.
    fn agy_session(name: &str) -> (PathBuf, PathBuf) {
        let root = dir(name);
        let path = root.join(format!("{AGY_SESSION}.db"));
        std::fs::write(&path, include_bytes!("../../../harnesses/samples/antigravity/3f2b9c1e-5d7a-4e8b-9c0d-1a2b3c4d5e6f.db")).unwrap();
        (root, path)
    }

    /// A request's row of `gen_metadata` as Antigravity writes it, begun
    /// `began` seconds after the sample's start; its usage, once written.
    fn agy_generation(began: u64, usage: Option<(u64, u64)>) -> Vec<u8> {
        use crate::protobuf::write::{Field, message};
        let start = parse_time("2026-12-05T05:41:59Z").unwrap() as u64 / 1000 + began;
        let mut chat = vec![(9, Field::Message(vec![(4, Field::Message(vec![(1, Field::Number(start))]))])), (19, Field::Text("gemini-4-neon"))];
        if let Some((input, output)) = usage {
            chat.push((4, Field::Message(vec![(2, Field::Number(input)), (3, Field::Number(output))])));
        }
        message(&[(1, Field::Message(chat))])
    }

    #[test]
    fn an_antigravity_sessions_requests_are_read_from_its_file() {
        let (root, path) = agy_session("agy");
        let db = db();
        let read = import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap();
        assert_eq!(read.events, 3);
        let events = queued_events(&db);
        let first = &events[0];
        assert_eq!(first.harness, "antigravity");
        assert_eq!(first.model.as_deref(), Some("gemini-4-neon"), "the model that answered");
        assert_eq!(first.session.as_deref(), Some(AGY_SESSION));
        assert_eq!(first.project.as_deref(), Some("work"), "its workspace's name");
        assert_eq!(first.tokens, Tokens { input: 5200, output: 180, reasoning: 120, ..Tokens::default() });
        // Begun at 05:42:00.130, its first token 2.5 s later, the rest 1.25 s after.
        assert_eq!(first.gen_ms, 3_750);
        assert_eq!(first.at, parse_time("2026-12-05T05:42:03.880Z").unwrap());
        assert!(first.key.starts_with(&format!("imp:antigravity:{AGY_SESSION}:0:")), "{}", first.key);
        assert_eq!(events[1].tokens, Tokens { input: 820, output: 95, reasoning: 30, cache_read: 5200, ..Tokens::default() });
        assert_eq!(events[2].tokens.cache_read, 6020);
        // Nothing changed: nothing is read.
        assert_eq!(import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap(), Read1::default());
        let _ = std::fs::remove_dir_all(root);
    }

    /// A request whose usage is not written yet is waited for: the cursor
    /// stays on it, and a later request already finished is still read.
    #[test]
    fn an_antigravity_request_still_running_is_read_once_it_finishes() {
        let (root, path) = agy_session("agy-running");
        let db = db();
        import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap();
        let session = Connection::open(&path).unwrap();
        session.execute("INSERT INTO gen_metadata (idx, data) VALUES (3, ?1)", [agy_generation(20, None)]).unwrap();
        let read = import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap();
        assert_eq!(read.events, 0, "its usage is not written yet");
        session.execute("UPDATE gen_metadata SET data = ?1 WHERE idx = 3", [agy_generation(20, Some((300, 40)))]).unwrap();
        session.execute("INSERT INTO gen_metadata (idx, data) VALUES (4, ?1)", [agy_generation(30, None)]).unwrap();
        let read = import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap();
        assert_eq!(read.events, 1);
        let events = queued_events(&db);
        assert_eq!(events.len(), 4);
        assert_eq!(events[3].tokens, Tokens { input: 300, output: 40, ..Tokens::default() });
        // The one after it finishes too: only it is new.
        session.execute("UPDATE gen_metadata SET data = ?1 WHERE idx = 4", [agy_generation(30, Some((10, 5)))]).unwrap();
        assert_eq!(import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap().events, 1);
        assert_eq!(queued_events(&db).len(), 5);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A folder of Antigravity's sessions: its files, but not their
    /// write-ahead logs, are read; a log that changed names its file.
    #[test]
    fn an_antigravity_folder_reads_its_session_files() {
        let (root, path) = agy_session("agy-root");
        std::fs::write(root.join(format!("{AGY_SESSION}.meta")), "{\"cwd\":\"/home/someone/work\"}").unwrap();
        let store = Mutex::new(db());
        let progress = Progress::default();
        assert_eq!(import_root_most(&store, &progress, "antigravity", &root, QUEUE_MOST).unwrap(), 3);
        assert_eq!(import_root_most(&store, &progress, "antigravity", &root, QUEUE_MOST).unwrap(), 0, "nothing changed");
        let log = root.join(format!("{AGY_SESSION}.db-wal"));
        assert_eq!(Extract::Antigravity.transcript_of(&log), path);
        assert!(!Extract::Antigravity.takes(&log));
        let _ = std::fs::remove_dir_all(root);
    }

    /// A SQLite file's (and its log's) time, to put back after a write: a
    /// commit within one tick of a coarse clock (ext4, tmpfs, overlayfs)
    /// leaves it as it was.
    fn times_of(path: &Path) -> Vec<(PathBuf, std::time::SystemTime)> {
        let mut log = path.as_os_str().to_owned();
        log.push("-wal");
        [path.to_owned(), PathBuf::from(log)].into_iter().filter_map(|path| std::fs::metadata(&path).ok().map(|meta| (path, meta.modified().unwrap()))).collect()
    }

    fn put_back(times: &[(PathBuf, std::time::SystemTime)]) {
        for (path, time) in times {
            std::fs::File::options().write(true).open(path).unwrap().set_modified(*time).unwrap();
        }
    }

    /// Writes `write` to a SQLite file and puts its times back, asserting its
    /// size and time are as they were: only its bytes tell it changed.
    fn write_in_place(extract: Extract, path: &Path, write: impl FnOnce()) {
        let before = extract.size_and_time(path, &std::fs::metadata(path).unwrap());
        let times = times_of(path);
        write();
        put_back(&times);
        assert_eq!(extract.size_and_time(path, &std::fs::metadata(path).unwrap()), before, "its size and time as they were");
    }

    /// One way of reading a folder's file: the events it queued, and whether
    /// the file was opened at all (none where that cannot be told).
    type ReadAt<'a> = dyn FnMut(&Path, &Path) -> (usize, Option<bool>) + 'a;

    fn by_file(db: &Connection, extract: Extract) -> impl FnMut(&Path, &Path) -> (usize, Option<bool>) + '_ {
        move |_root, path| {
            let read = import_file_at(db, extract, path, None, NOW).unwrap();
            (read.events, Some(read != Read1::default()))
        }
    }

    /// Through its folder: opened when its bytes to read were counted. A
    /// Hermes cursor is a time, not a place in its file, so its count tells
    /// nothing.
    fn by_root<'a>(store: &'a Mutex<Connection>, harness: &'static str) -> impl FnMut(&Path, &Path) -> (usize, Option<bool>) + 'a {
        move |root, _path| {
            let progress = Progress::default();
            let events = import_root_most(store, &progress, harness, root, QUEUE_MOST).unwrap();
            (events, (harness != "hermes").then(|| progress.now().iter().any(|p| p.total > 0)))
        }
    }

    /// What `read` came to: `events` queued, and the file opened or not
    /// where that can be told.
    #[track_caller]
    fn read_to(read: &mut ReadAt<'_>, root: &Path, path: &Path, events: usize, opened: bool, why: &str) {
        let (got, was) = read(root, path);
        assert_eq!(got, events, "{why}");
        if let Some(was) = was {
            assert_eq!(was, opened, "opened? {why}");
        }
    }

    /// An Antigravity session in its rollback journal: a request's usage
    /// written in place, its size and time as they were, is still read.
    fn agy_finished_in_place_is_read(name: &str, read: &mut ReadAt<'_>) {
        let (root, path) = agy_session(name);
        let session = Connection::open(&path).unwrap();
        session.execute("INSERT INTO gen_metadata (idx, data) VALUES (3, ?1)", [agy_generation(20, None)]).unwrap();
        read_to(read, &root, &path, 3, true, "read whole");
        read_to(read, &root, &path, 0, false, "nothing changed: not opened");
        write_in_place(Extract::Antigravity, &path, || {
            session.execute("UPDATE gen_metadata SET data = ?1 WHERE idx = 3", [agy_generation(20, Some((300, 40)))]).unwrap();
        });
        read_to(read, &root, &path, 1, true, "its header's change counter moved");
        read_to(read, &root, &path, 0, false, "unchanged again");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_antigravity_write_in_place_is_read_with_its_size_and_time_unchanged() {
        let db = db();
        agy_finished_in_place_is_read("agy-in-place", &mut by_file(&db, Extract::Antigravity));
        let store = Mutex::new(super::tests::db());
        agy_finished_in_place_is_read("agy-in-place-root", &mut by_root(&store, "antigravity"));
    }

    /// The same in WAL mode, its log begun again after a checkpoint: a
    /// commit over its first frame (the log's header changed), then one over
    /// its second, inside it (only the WAL index's header in `-shm`
    /// changed), each with the store's and the log's size and time as they
    /// were.
    fn agy_finished_in_wal_is_read(name: &str, read: &mut ReadAt<'_>) {
        let (root, path) = agy_session(name);
        let session = Connection::open(&path).unwrap();
        session.pragma_update(None, "journal_mode", "wal").unwrap();
        session.execute("INSERT INTO gen_metadata (idx, data) VALUES (3, ?1)", [agy_generation(20, None)]).unwrap();
        session.execute("INSERT INTO gen_metadata (idx, data) VALUES (4, ?1)", [agy_generation(30, None)]).unwrap();
        // More frames in the log than the two commits after its restart
        // write, so the second is inside it.
        for began in 31..35 {
            session.execute("UPDATE gen_metadata SET data = ?1 WHERE idx = 4", [agy_generation(began, None)]).unwrap();
        }
        session.query_row("PRAGMA wal_checkpoint(RESTART)", [], |_| Ok(())).unwrap();
        read_to(read, &root, &path, 3, true, "read whole");
        read_to(read, &root, &path, 0, false, "nothing changed: not opened");
        write_in_place(Extract::Antigravity, &path, || {
            session.execute("UPDATE gen_metadata SET data = ?1 WHERE idx = 3", [agy_generation(20, Some((300, 40)))]).unwrap();
        });
        read_to(read, &root, &path, 1, true, "the log begun again");
        read_to(read, &root, &path, 0, false, "its own read leaves the stamp as it was");
        write_in_place(Extract::Antigravity, &path, || {
            session.execute("UPDATE gen_metadata SET data = ?1 WHERE idx = 4", [agy_generation(30, Some((10, 5)))]).unwrap();
        });
        read_to(read, &root, &path, 1, true, "a frame inside the log");
        read_to(read, &root, &path, 0, false, "unchanged again");
        drop(session);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_antigravity_commit_in_wal_mode_is_read_with_its_size_and_time_unchanged() {
        let db = db();
        agy_finished_in_wal_is_read("agy-wal", &mut by_file(&db, Extract::Antigravity));
        let store = Mutex::new(super::tests::db());
        agy_finished_in_wal_is_read("agy-wal-root", &mut by_root(&store, "antigravity"));
    }

    /// A cursor from before the stamp (`tail_hash` empty): read once more,
    /// from where it was, with nothing sent twice; then not again.
    #[test]
    fn a_sqlite_cursor_with_no_stamp_is_read_once_more_and_sends_nothing_twice() {
        let (root, path) = agy_session("agy-legacy");
        let db = db();
        assert_eq!(import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap().events, 3);
        let key = path.to_string_lossy().into_owned();
        let stamp = |db: &Connection| db.query_row("SELECT tail_hash FROM usage_cursor WHERE path = ?1", [&key], |row| row.get::<_, Vec<u8>>(0)).unwrap();
        assert_eq!(Some(stamp(&db)), sqlite_stamp(&path));
        assert_eq!(stamp(&db).len(), 8);
        db.execute("UPDATE usage_cursor SET tail_hash = X''", []).unwrap();
        let read = import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap();
        assert_eq!((read.events, read.again, read.reads), (0, false, 1), "read from its cursor, not from the start");
        assert_eq!(Some(stamp(&db)), sqlite_stamp(&path));
        assert_eq!(import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap(), Read1::default());
        assert_eq!(queued_events(&db).len(), 3);
        // Through its folder the same.
        let store = Mutex::new(db);
        store.lock().unwrap().execute("UPDATE usage_cursor SET tail_hash = X''", []).unwrap();
        let read: &mut ReadAt<'_> = &mut by_root(&store, "antigravity");
        read_to(read, &root, &path, 0, true, "its stamp taken");
        read_to(read, &root, &path, 0, false, "then not opened");
        assert_eq!(queued_events(&store.lock().unwrap()).len(), 3);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Each part of the stamp tells: the store's header, its log there or
    /// not (or empty), its log's bytes, and its WAL index.
    #[test]
    fn a_sqlite_stamp_tells_each_part() {
        let root = dir("sqlite-stamp");
        let path = root.join("s.db");
        let side = |suffix: &str| root.join(format!("s.db{suffix}"));
        std::fs::write(&path, [0u8; 200]).unwrap();
        let mut seen = vec![sqlite_stamp(&path).unwrap()];
        let mut differs = |why: &str| {
            let now = sqlite_stamp(&path).unwrap();
            assert!(!seen.contains(&now), "{why}");
            seen.push(now);
        };
        std::fs::write(&path, [[0u8; 24].as_slice(), &[1], &[0u8; 175]].concat()).unwrap();
        differs("its change counter");
        std::fs::write(side("-wal"), b"").unwrap();
        differs("an empty log, not none");
        std::fs::write(side("-wal"), [0u8; 4096]).unwrap();
        differs("its log's length");
        std::fs::write(side("-wal"), [[0u8; 4095].as_slice(), &[1]].concat()).unwrap();
        differs("its log's last bytes");
        std::fs::write(side("-shm"), [0u8; 32768]).unwrap();
        differs("a WAL index");
        std::fs::write(side("-shm"), [[0u8; 16].as_slice(), &[1], &[0u8; 32751]].concat()).unwrap();
        differs("its header's mxFrame");
        let before = sqlite_stamp(&path).unwrap();
        std::fs::write(side("-shm"), [[0u8; 16].as_slice(), &[1], &[0u8; 83], &[7; 20], &[0u8; 32648]].concat()).unwrap();
        assert_eq!(sqlite_stamp(&path).unwrap(), before, "a reader's read marks are not a change");
        let _ = std::fs::remove_dir_all(root);
    }

    /// While one of this node's own connections holds a SQLite file, it is
    /// never opened raw to stamp it: it is read, and its cursor keeps no
    /// stamp; once let go of, it is read once more from its cursor, sending
    /// nothing twice, stamped, and then skipped. Held under another name (a
    /// hard link), it is known by its inode.
    #[test]
    fn a_sqlite_file_this_node_holds_open_is_never_stamped() {
        let (root, path) = agy_session("agy-held");
        let session = Connection::open(&path).unwrap();
        session.pragma_update(None, "journal_mode", "wal").unwrap();
        session.execute("INSERT INTO gen_metadata (idx, data) VALUES (3, ?1)", [agy_generation(20, Some((300, 40)))]).unwrap();
        let db = db();
        let key = path.to_string_lossy().into_owned();
        let stamp = |db: &Connection| db.query_row("SELECT tail_hash FROM usage_cursor WHERE path = ?1", [&key], |row| row.get::<_, Vec<u8>>(0)).unwrap();
        let held = crate::past::open_rows_db(&path, std::time::Instant::now() + Duration::from_secs(5)).unwrap();
        assert_eq!(sqlite_stamp(&path), None);
        assert_eq!(sqlite_stamp_hash(&path), None);
        assert_eq!(import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap().events, 4);
        assert!(stamp(&db).is_empty(), "no stamp kept while it is held");
        let read = import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap();
        assert_eq!((read.events, read.reads), (0, 1), "never skipped while held");
        drop(held);
        assert!(sqlite_stamp(&path).is_some());
        let read = import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap();
        assert_eq!((read.events, read.again, read.reads), (0, false, 1), "read once more from its cursor");
        assert_eq!(Some(stamp(&db)), sqlite_stamp(&path));
        assert_eq!(import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap(), Read1::default());
        assert_eq!(queued_events(&db).len(), 4);
        let link = root.join("link.db");
        std::fs::hard_link(&path, &link).unwrap();
        let held = crate::past::open_rows_db(&link, std::time::Instant::now() + Duration::from_secs(5)).unwrap();
        assert_eq!(sqlite_stamp(&path), None, "the same file under another name");
        drop(held);
        assert!(sqlite_stamp(&path).is_some());
        drop(session);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Run as its own process by [`checkpoint_elsewhere`]: a checkpoint that
    /// would truncate the log of the store named by `PILL_TEST_CHECKPOINT`,
    /// and what it said. Nothing otherwise.
    /// Ignored in a plain run; [`checkpoint_elsewhere`] runs it by name.
    #[test]
    #[ignore = "run by checkpoint_elsewhere in its own process"]
    fn checkpoint_from_another_process() {
        let Ok(path) = std::env::var("PILL_TEST_CHECKPOINT") else { return };
        let db = Connection::open(path).unwrap();
        // Busy at once, not after the default wait: a reader's lock is what
        // is asked about, and it never lets go while this waits.
        db.busy_timeout(Duration::ZERO).unwrap();
        let (busy, log, done): (i64, i64, i64) = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap();
        println!("\n<checkpoint>{busy} {log} {done}</checkpoint>");
    }

    /// A `wal_checkpoint(TRUNCATE)` of `path` from another process: whether
    /// a reader's lock kept it from truncating the log (busy), and how many
    /// frames the log held and were checkpointed.
    #[cfg(unix)]
    fn checkpoint_elsewhere(path: &Path) -> (i64, i64, i64) {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["usage::tests::checkpoint_from_another_process", "--exact", "--ignored", "--nocapture", "--test-threads", "1"])
            .env("PILL_TEST_CHECKPOINT", path)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        let said = text
            .split("<checkpoint>")
            .nth(1)
            .and_then(|rest| rest.split("</checkpoint>").next())
            .unwrap_or_else(|| panic!("no checkpoint said: {text}\n{}", String::from_utf8_lossy(&out.stderr)));
        let n: Vec<i64> = said.split(' ').map(|n| n.parse().unwrap()).collect();
        (n[0], n[1], n[2])
    }

    /// A reader of this node inside its read of a WAL-mode session keeps its
    /// lock through a stamp and a read of the same file: another process's
    /// checkpoint still cannot truncate the log under it. (A raw open and
    /// close of the store or its `-shm` in this process would let go of the
    /// reader's `fcntl` locks, and the checkpoint would go through.)
    #[cfg(unix)]
    #[test]
    fn a_stamp_never_lets_go_of_a_readers_locks() {
        let (root, path) = agy_session("agy-locks");
        let writer = Connection::open(&path).unwrap();
        writer.pragma_update(None, "journal_mode", "wal").unwrap();
        writer.execute("INSERT INTO gen_metadata (idx, data) VALUES (3, ?1)", [agy_generation(20, Some((300, 40)))]).unwrap();
        let held = crate::past::open_rows_db(&path, std::time::Instant::now() + Duration::from_secs(20)).unwrap();
        held.execute_batch("BEGIN").unwrap();
        let rows: i64 = held.query_row("SELECT count(*) FROM gen_metadata", [], |row| row.get(0)).unwrap();
        assert_eq!(rows, 4);
        let (busy, log, _) = checkpoint_elsewhere(&path);
        assert_eq!(busy, 1, "a reader in the log holds it ({log} frames)");
        assert!(log > 0);
        assert_eq!(sqlite_stamp(&path), None);
        let db = db();
        assert_eq!(import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap().events, 4);
        assert_eq!(checkpoint_elsewhere(&path).0, 1, "the reader's lock held through a stamp and a read");
        held.execute_batch("COMMIT").unwrap();
        drop(held);
        assert_eq!(checkpoint_elsewhere(&path).0, 0, "let go of: the checkpoint goes through");
        drop(writer);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A rollback journal beside a session that is live (its header's magic
    /// written: pages of a commit being written) leaves no stamp, and so is
    /// never skipped; one committed (`TRUNCATE`: empty; `PERSIST`: its header
    /// zeroed) does not; anything else in its place is taken as live.
    #[test]
    fn a_live_rollback_journal_leaves_no_stamp() {
        let (root, path) = agy_session("agy-journal");
        let journal = root.join(format!("{AGY_SESSION}.db-journal"));
        let db = db();
        assert!(sqlite_stamp(&path).is_some());
        std::fs::write(&journal, [[0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7].as_slice(), &[0; 20], &[5; 512]].concat()).unwrap();
        assert_eq!(sqlite_stamp(&path), None, "a commit under way");
        assert_eq!(import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap().events, 3);
        assert_eq!(import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap().reads, 1, "not skipped");
        std::fs::write(&journal, b"").unwrap();
        assert!(sqlite_stamp(&path).is_some(), "TRUNCATE, committed");
        std::fs::write(&journal, [[0u8; 28].as_slice(), &[5; 512]].concat()).unwrap();
        let persisted = sqlite_stamp(&path);
        assert!(persisted.is_some(), "PERSIST, committed");
        let read = import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap();
        assert_eq!((read.events, read.reads), (0, 1));
        assert_eq!(import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap(), Read1::default());
        std::fs::remove_file(&journal).unwrap();
        assert_eq!(sqlite_stamp(&path), persisted, "the journal's own bytes are not in the stamp");
        std::fs::create_dir(&journal).unwrap();
        assert_eq!(sqlite_stamp(&path), None, "not a regular file");
        assert_eq!(queued_events(&db).len(), 3);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A FIFO beside a session (where its log, WAL index or journal would
    /// be) is never opened: its stamp never blocks.
    #[cfg(unix)]
    #[test]
    fn a_fifo_beside_a_sqlite_file_never_blocks_its_stamp() {
        use std::os::unix::ffi::OsStrExt;
        let (root, path) = agy_session("agy-fifo");
        for suffix in ["-wal", "-shm", "-journal"] {
            let fifo = root.join(format!("{AGY_SESSION}.db{suffix}"));
            let name = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
            // SAFETY: `name` is a valid NUL-terminated path that outlives the call.
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0, "{suffix}");
            let (tx, rx) = std::sync::mpsc::channel();
            let at = path.clone();
            std::thread::spawn(move || {
                let _ = tx.send(sqlite_stamp(&at));
            });
            let stamp = rx.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|_| panic!("blocked on a FIFO at {suffix}"));
            assert_eq!(stamp.is_some(), suffix != "-journal", "{suffix}: a log or WAL index not a file is none; a journal not a file is live");
            std::fs::remove_file(&fifo).unwrap();
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// A log or WAL index beside a session that is a link (a symlink, or a
    /// second name of a file: SQLite never makes one) is never opened (it is
    /// stamped as none there), even to a WAL-mode store this node holds open
    /// or to that store's WAL index: opening and closing either raw would
    /// let go of the reader's locks, and another process's checkpoint would
    /// truncate the log under it. A journal that is a link is live. The
    /// session itself may be a symlink.
    #[cfg(unix)]
    #[test]
    fn a_linked_sidecar_is_never_followed() {
        let (root, path) = agy_session("agy-linked-sidecar");
        let side = |suffix: &str| root.join(format!("{AGY_SESSION}.db{suffix}"));
        let bare = sqlite_stamp(&path).unwrap();
        let other = root.join("other.db");
        let other_shm = root.join("other.db-shm");
        let writer = Connection::open(&other).unwrap();
        writer.pragma_update(None, "journal_mode", "wal").unwrap();
        writer.execute_batch("CREATE TABLE t (x); INSERT INTO t VALUES (1);").unwrap();
        assert!(other_shm.is_file());
        for hard in [false, true] {
            let how = if hard { "hard link" } else { "symlink" };
            let link = |to: &Path, at: &Path| if hard { std::fs::hard_link(to, at) } else { std::os::unix::fs::symlink(to, at) };
            for (suffix, to) in [("-wal", &other), ("-shm", &other), ("-wal", &other_shm), ("-shm", &other_shm)] {
                let leg = format!("a {how} at {suffix} to {}", to.file_name().unwrap().to_string_lossy());
                link(to, &side(suffix)).unwrap();
                let err = open_regular(&side(suffix), true).unwrap_err();
                assert_eq!(err.to_string(), "not a regular file", "{leg}: refused before it is opened");
                assert_eq!(sqlite_stamp(&path).as_ref(), Some(&bare), "{leg}: a link counts as none there");
                writer.execute("INSERT INTO t VALUES (2)", []).unwrap();
                assert_eq!(sqlite_stamp(&path).as_ref(), Some(&bare), "{leg}: what it points at is never read");
                let held = crate::past::open_rows_db(&other, std::time::Instant::now() + Duration::from_secs(20)).unwrap();
                held.execute_batch("BEGIN").unwrap();
                let rows: i64 = held.query_row("SELECT count(*) FROM t", [], |row| row.get(0)).unwrap();
                assert!(rows >= 2);
                assert_eq!(checkpoint_elsewhere(&other).0, 1, "{leg}: a reader in the log holds it");
                assert_eq!(sqlite_stamp(&path).as_ref(), Some(&bare), "{leg}: pointing at a store held open");
                assert_eq!(checkpoint_elsewhere(&other).0, 1, "{leg}: the reader's lock held through a stamp");
                held.execute_batch("COMMIT").unwrap();
                drop(held);
                assert_eq!(checkpoint_elsewhere(&other).0, 0, "{leg}: let go of: the checkpoint goes through");
                std::fs::remove_file(side(suffix)).unwrap();
            }
            link(&other, &side("-journal")).unwrap();
            assert_eq!(sqlite_stamp(&path), None, "a journal that is a {how} is live");
            std::fs::remove_file(side("-journal")).unwrap();
        }
        drop(writer);
        // The store through a link of its own is read as itself.
        let link = root.join("link.db");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(open_regular(&link, false).is_ok());
        assert_eq!(sqlite_stamp_hash(&link), sqlite_stamp_hash(&path));
        let _ = std::fs::remove_dir_all(root);
    }

    /// A store reached through a symlink (to it, or to a folder holding it)
    /// keeps its log, WAL index and journal beside its target, where SQLite
    /// puts them, and is stamped, sized and opened by them there: a commit
    /// in its log alone changes its stamp, a reader opened through the link
    /// reads the log, and a live journal beside the target leaves no stamp.
    /// Files beside the link are none of SQLite's, and a sidecar beside the
    /// target that is a link is still never followed.
    #[cfg(unix)]
    #[test]
    fn a_linked_store_is_looked_at_by_its_targets_sidecars() {
        use std::os::unix::fs::symlink;
        let root = dir("linked-store");
        let (real, links) = (root.join("real"), root.join("links"));
        std::fs::create_dir_all(&real).unwrap();
        std::fs::create_dir_all(&links).unwrap();
        let (target, link) = (real.join("store.db"), links.join("store.db"));
        symlink(&target, &link).unwrap();
        let folder = root.join("folder");
        symlink(&real, &folder).unwrap();
        let through_folder = folder.join("store.db");
        // A link of another name: the sidecars are named for the target.
        let alias = links.join("alias.db");
        symlink(&target, &alias).unwrap();
        let throughs = [&link, &through_folder, &alias];

        // SQLite itself, opened through the link, keeps its log beside the target.
        let writer = Connection::open(&link).unwrap();
        writer.pragma_update(None, "journal_mode", "wal").unwrap();
        writer.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        writer.execute_batch("CREATE TABLE t (x); INSERT INTO t VALUES (1);").unwrap();
        assert!(real.join("store.db-wal").is_file(), "SQLite's log is beside the target");
        assert!(std::fs::symlink_metadata(links.join("store.db-wal")).is_err(), "and none beside the link");
        let wal = std::fs::canonicalize(real.join("store.db-wal")).unwrap();
        for at in throughs {
            assert_eq!(crate::past::sidecars(at)("-wal"), wal, "{}", at.display());
        }
        assert_eq!(crate::past::sidecars(&alias)("-wal").file_name().unwrap(), "store.db-wal", "named for the target, not the link");

        let stamp = |at: &Path| sqlite_stamp_hash(at);
        let sized = |at: &Path| Extract::Antigravity.size_and_time(at, &std::fs::metadata(at).unwrap());
        let before = stamp(&target).unwrap();
        for at in throughs {
            assert_eq!(stamp(at), Some(before), "{}: stamped as its target", at.display());
            assert_eq!(sized(at), sized(&target), "{}: sized as its target", at.display());
        }
        assert!(sized(&link).0 > std::fs::metadata(&target).unwrap().len() as i64, "with its log");

        // A commit in the log alone, the store's own bytes as they were.
        let store_bytes = std::fs::read(&target).unwrap();
        writer.execute("INSERT INTO t VALUES (2)", []).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), store_bytes, "the commit is in the log alone");
        let after = stamp(&target).unwrap();
        assert_ne!(after, before);
        for at in throughs {
            assert_eq!(stamp(at), Some(after), "{}: a commit in its target's log is seen", at.display());
            assert_eq!(sized(at), sized(&target), "{}", at.display());
            // Opened through the link: the log is there, so not immutable,
            // and the commit in it is read.
            let read = crate::past::open_rows_db(at, std::time::Instant::now() + Duration::from_secs(20)).unwrap();
            let rows: i64 = read.query_row("SELECT count(*) FROM t", [], |row| row.get(0)).unwrap();
            assert_eq!(rows, 2, "{}: read with its log", at.display());
            assert_eq!(stamp(at), None, "{}: held, never opened raw", at.display());
            drop(read);
        }
        assert!(std::fs::symlink_metadata(links.join("alias.db-wal")).is_err() && std::fs::symlink_metadata(links.join("alias.db-shm")).is_err(), "nothing beside the link of another name");
        drop(writer);

        // A store in rollback-journal mode, through a link.
        let (roll, roll_link) = (real.join("roll.db"), links.join("roll.db"));
        symlink(&roll, &roll_link).unwrap();
        Connection::open(&roll).unwrap().execute_batch("CREATE TABLE t (x);").unwrap();
        let bare = stamp(&roll).unwrap();
        assert_eq!(stamp(&roll_link), Some(bare));
        // A journal live beside the target (a commit under way): no stamp.
        let journal = real.join("roll.db-journal");
        std::fs::write(&journal, [7u8; 512]).unwrap();
        assert_eq!(stamp(&roll), None);
        assert_eq!(stamp(&roll_link), None, "a live journal beside the target leaves no stamp through the link");
        std::fs::remove_file(&journal).unwrap();
        // Beside the link, a log or journal is none of SQLite's.
        for suffix in ["-wal", "-shm", "-journal"] {
            let stray = links.join(format!("roll.db{suffix}"));
            std::fs::write(&stray, [7u8; 4096]).unwrap();
            assert_eq!(stamp(&roll_link), Some(bare), "{suffix} beside the link changes nothing");
            std::fs::remove_file(&stray).unwrap();
        }
        // A sidecar beside the target that is a link is still never followed.
        let other = real.join("other");
        std::fs::write(&other, [7u8; 4096]).unwrap();
        for hard in [false, true] {
            let how = if hard { "hard link" } else { "symlink" };
            let make = |at: &Path| if hard { std::fs::hard_link(&other, at) } else { symlink(&other, at) };
            for suffix in ["-wal", "-shm"] {
                let side = real.join(format!("roll.db{suffix}"));
                make(&side).unwrap();
                let err = open_regular(&crate::past::sidecars(&roll_link)(suffix), true).unwrap_err();
                assert_eq!(err.to_string(), "not a regular file", "a {how} at {suffix} beside the target");
                assert_eq!(stamp(&roll_link), Some(bare), "a {how} at {suffix} beside the target counts as none");
                std::fs::remove_file(&side).unwrap();
            }
            make(&journal).unwrap();
            assert_eq!(stamp(&roll_link), None, "a journal beside the target that is a {how} is live");
            std::fs::remove_file(&journal).unwrap();
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// A store reached through a link of another name is looked at with
    /// the log beside its target: that log growing is a change, and one
    /// beside the link is none of SQLite's.
    #[cfg(unix)]
    #[test]
    fn a_linked_store_look_sees_its_targets_log() {
        use std::os::unix::fs::symlink;
        let root = dir("store-look-linked");
        let (real, links) = (root.join("real"), root.join("links"));
        std::fs::create_dir_all(&real).unwrap();
        std::fs::create_dir_all(&links).unwrap();
        let (target, link) = (real.join("opencode.db"), links.join("alias.db"));
        std::fs::write(&target, [0u8; 4096]).unwrap();
        symlink(&target, &link).unwrap();
        let mut look = StoreLook::new();
        assert!(look.changed(&link), "first looked at");
        assert!(!look.changed(&link), "unchanged");
        std::fs::write(links.join("alias.db-wal"), [1u8; 4096]).unwrap();
        assert!(!look.changed(&link), "a log beside the link is none of SQLite's");
        let log = real.join("opencode.db-wal");
        std::fs::write(&log, [1u8; 4096]).unwrap();
        assert!(look.changed(&link), "a log beside the target");
        assert!(!look.changed(&link));
        std::fs::OpenOptions::new().append(true).open(&log).unwrap().write_all(&[2u8; 4096]).unwrap();
        assert!(look.changed(&link), "the target's log grown");
        assert!(!look.changed(&link));
        let _ = std::fs::remove_dir_all(root);
    }

    /// Hermes's folder reached through a link (as macOS's temporary folder
    /// is, `/var` being a link to `/private/var`), with a profile's store
    /// itself a link to a store elsewhere: each store is stamped by the
    /// path it was found at, and its log by where SQLite keeps it, beside
    /// the store's target, so a log beside a link changes nothing.
    #[cfg(unix)]
    #[test]
    fn a_linked_hermes_folder_and_store_are_stamped_with_their_targets_logs() {
        use std::os::unix::fs::symlink;
        let base = dir("hermes-linked");
        let (real, root, elsewhere) = (base.join("real"), base.join("root"), base.join("elsewhere"));
        std::fs::create_dir_all(&real).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        symlink(&real, &root).unwrap();
        let schema = "CREATE TABLE sessions (id TEXT PRIMARY KEY);";
        Connection::open(real.join("state.db")).unwrap().execute_batch(schema).unwrap();
        let kept = elsewhere.join("kept.db");
        Connection::open(&kept).unwrap().execute_batch(schema).unwrap();
        let profile = root.join("profiles/work");
        std::fs::create_dir_all(&profile).unwrap();
        symlink(&kept, profile.join("state.db")).unwrap();

        let stamp = stores_stamp(Extract::Hermes, &root).unwrap();
        let paths: Vec<PathBuf> = stamp.iter().map(|(path, _)| path.clone()).collect();
        let resolved = |dir: &Path| std::fs::canonicalize(dir).unwrap();
        assert_eq!(paths, [root.join("state.db"), resolved(&real).join("state.db-wal"), profile.join("state.db"), resolved(&elsewhere).join("kept.db-wal")]);
        assert!(stamp[0].1.is_some() && stamp[2].1.is_some(), "both stores there");
        assert!(stamp[1].1.is_none() && stamp[3].1.is_none(), "no log yet");

        // Beside the profile's link, a log is none of SQLite's.
        std::fs::write(profile.join("state.db-wal"), b"x").unwrap();
        assert_eq!(stores_stamp(Extract::Hermes, &root).unwrap(), stamp, "a log beside the link changes nothing");
        // Beside its target, it is the store's.
        std::fs::write(elsewhere.join("kept.db-wal"), b"x").unwrap();
        let now = stores_stamp(Extract::Hermes, &root).unwrap();
        assert!(now[3].1.is_some(), "the target's log");
        assert_ne!(now[2], stamp[2], "and the store's own stamp, which takes in its log");
        assert_eq!(now[..2], stamp[..2], "only that store");
        // Through the folder's link, the log is its target's own file.
        std::fs::write(root.join("state.db-wal"), b"x").unwrap();
        let later = stores_stamp(Extract::Hermes, &root).unwrap();
        assert!(later[1].1.is_some(), "a log written through the folder's link is seen");
        assert_eq!(later[2..], now[2..]);
        let _ = std::fs::remove_dir_all(base);
    }

    /// 2026-11-17T10:00:00Z in microseconds, as Muse records its events.
    const MUSE_AT_US: i64 = 1_794_909_600_000_000;

    fn muse_line(sequence: u64, payload_type: &str, payload: serde_json::Value) -> String {
        let line = serde_json::json!({
            "schema_version": 1,
            "id": format!("evt-{sequence}"),
            "stream": { "kind": "session", "id": "01aa0000-0000-7000-8000-00000000000a" },
            "sequence": sequence,
            "recorded_at": MUSE_AT_US + sequence as i64 * 1_000_000,
            "record_type": "event",
            "payload_type": payload_type,
            "payload": payload,
        });
        format!("{line}\n")
    }

    fn muse_completed(sequence: u64, usage: serde_json::Value) -> String {
        muse_line(
            sequence,
            "runtime.session",
            serde_json::json!({ "kind": "run", "run_id": "run-1", "event": { "kind": "model_completed", "usage": usage, "duration_ms": 1200, "model": "muse-demo-1" } }),
        )
    }

    /// A Muse session: each `model_completed` event once, its prompt's
    /// cached part apart and its reasoning inside its output; the model and
    /// provider its run was set to and the folder it works in from the lines
    /// before; a bad line, an event with no usage, a usage tally of a goal
    /// (no request) and a last line not yet whole read as nothing.
    #[test]
    fn muse_sessions_are_read_request_by_request() {
        let root = dir("muse");
        let folder = root.join("2026/11/17/01aa0000-0000-7000-8000-00000000000a");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("session.jsonl");
        append(&path, &muse_line(1, "runtime.session.metadata", serde_json::json!({ "kind": "metadata", "record": { "workspace_root": "/w/demo", "provider_id": "meta" } })));
        append(&path, &muse_line(2, "run.model.configured", serde_json::json!({ "kind": "run_model", "record": { "provider_id": "meta", "model_id": "muse-demo-1" } })));
        append(&path, "{not json \"model_completed\"\n");
        append(&path, &muse_completed(3, serde_json::json!({ "input_tokens": 1000, "output_tokens": 50, "cached_tokens": 400, "cache_read_tokens": 400, "cache_write_tokens": 0, "reasoning_tokens": 10 })));
        append(&path, &muse_completed(4, serde_json::json!({})));
        append(
            &path,
            &muse_line(5, "runtime.session", serde_json::json!({ "kind": "run", "event": { "kind": "goal_usage_attribution", "record": { "quantity": { "input_tokens": 1000, "output_tokens": 50 } } } })),
        );
        let db = db();
        let read = import_file_at(&db, Extract::Muse, &path, None, NOW).unwrap();
        assert_eq!(read.events, 1);
        let events = queued_events(&db);
        let first = &events[0];
        assert_eq!(first.key, "imp:muse:01aa0000-0000-7000-8000-00000000000a:evt-3");
        assert_eq!(first.at, MUSE_AT_US / 1000 + 3_000);
        assert_eq!((first.harness.as_str(), first.provider.as_deref(), first.model.as_deref()), ("muse", Some("meta"), Some("muse-demo-1")));
        assert_eq!((first.session.as_deref(), first.project.as_deref(), first.gen_ms), (Some("01aa0000-0000-7000-8000-00000000000a"), Some("demo"), 1200));
        assert_eq!(first.tokens, Tokens { input: 600, output: 50, reasoning: 10, cache_read: 400, cache_write_short: 0, cache_write_long: 0 });
        // An older event names no model and says only `cached_tokens`; a
        // last line not yet whole waits.
        let older = muse_line(6, "runtime.session", serde_json::json!({ "kind": "run", "event": { "kind": "model_completed", "usage": { "input_tokens": 300, "output_tokens": 20, "cached_tokens": 100, "reasoning_tokens": 40 } } }));
        let (whole, rest) = older.split_at(older.len() / 2);
        append(&path, whole);
        assert_eq!(import_file_at(&db, Extract::Muse, &path, None, NOW).unwrap().events, 0, "half a line waits");
        append(&path, rest);
        assert_eq!(import_file_at(&db, Extract::Muse, &path, None, NOW).unwrap().events, 1);
        let events = queued_events(&db);
        let second = &events[1];
        assert_eq!(second.model.as_deref(), Some("muse-demo-1"), "the model its run was set to");
        assert_eq!(second.tokens, Tokens { input: 200, output: 20, reasoning: 20, cache_read: 100, cache_write_short: 0, cache_write_long: 0 }, "reasoning never more than the output");
        assert_eq!(import_file_at(&db, Extract::Muse, &path, None, NOW).unwrap(), Read1::default(), "nothing changed");
        let _ = std::fs::remove_dir_all(root);
    }

    /// A Muse request that wrote to the cache: its prompt holds the writes
    /// as it holds the reads, as the harness reads its live usage.
    #[test]
    fn a_muse_prompts_cache_writes_are_taken_out_of_its_fresh_input() {
        let line = muse_completed(1, serde_json::json!({ "input_tokens": 1000, "output_tokens": 50, "cache_read_tokens": 600, "cache_write_tokens": 300, "reasoning_tokens": 10 }));
        let mut state = FileState::default();
        let event = muse_event(line.trim_end().as_bytes(), &mut state).unwrap();
        assert_eq!(event.tokens, Tokens { input: 100, output: 50, reasoning: 10, cache_read: 600, cache_write_short: 300, cache_write_long: 0 });
        assert_eq!(event.tokens.total(), 1050, "the prompt and the output, once each");
    }

    /// Muse's own `default` names no model: a line setting it leaves the
    /// model set before, and a request naming it takes that model.
    #[test]
    fn a_muse_default_model_never_takes_the_place_of_a_real_one() {
        let mut state = FileState::default();
        let configured = |model: &str| muse_line(1, "run.model.configured", serde_json::json!({ "kind": "run_model", "record": { "provider_id": "meta", "model_id": model } }));
        let metadata = |model: &str| muse_line(1, "runtime.session.metadata", serde_json::json!({ "kind": "metadata", "record": { "model_id": model } }));
        muse_context(metadata("default").trim_end().as_bytes(), &mut state);
        assert_eq!(state.model, None, "no model from metadata naming the default");
        muse_context(configured("muse-wonder-1.0-contributor").trim_end().as_bytes(), &mut state);
        for model in ["default", "DEFAULT", " Default ", ""] {
            muse_context(configured(model).trim_end().as_bytes(), &mut state);
            assert_eq!(state.model.as_deref(), Some("muse-wonder-1.0-contributor"), "{model:?}");
            muse_context(metadata(model).trim_end().as_bytes(), &mut state);
            assert_eq!(state.model.as_deref(), Some("muse-wonder-1.0-contributor"), "{model:?}");
        }
        let completed = |model: &str| {
            muse_line(2, "runtime.session", serde_json::json!({ "kind": "run", "event": { "kind": "model_completed", "usage": { "input_tokens": 30, "output_tokens": 3 }, "model": model } }))
        };
        for model in ["default", "Default", ""] {
            let event = muse_event(completed(model).trim_end().as_bytes(), &mut state).unwrap();
            assert_eq!(event.model.as_deref(), Some("muse-wonder-1.0-contributor"), "{model:?}");
        }
        assert_eq!(muse_event(completed("muse-spark-1.3").trim_end().as_bytes(), &mut state).unwrap().model.as_deref(), Some("muse-spark-1.3"));
        // A `default` kept by an older reader is passed over too.
        let mut kept = FileState { model: Some("default".into()), ..FileState::default() };
        assert_eq!(muse_event(completed("default").trim_end().as_bytes(), &mut kept).unwrap().model.as_deref(), Some("unknown"));
    }

    /// A newer Muse run names its folders as a list, and its model only in
    /// its metadata: the first folder, and that model where no line set one.
    #[test]
    fn a_muse_run_with_a_list_of_folders_and_its_model_in_its_metadata() {
        let root = dir("muse-roots");
        let path = root.join("session.jsonl");
        append(&path, &muse_line(1, "runtime.session.metadata", serde_json::json!({ "kind": "metadata", "record": { "workspace_roots": ["", "/w/second-demo", "/w/third"], "model_id": "muse-demo-2" } })));
        let unnamed = muse_line(2, "runtime.session", serde_json::json!({ "kind": "run", "event": { "kind": "model_completed", "usage": { "input_tokens": 30, "output_tokens": 3 } } }));
        append(&path, &unnamed);
        let db = db();
        assert_eq!(import_file_at(&db, Extract::Muse, &path, None, NOW).unwrap().events, 1);
        let event = queued_events(&db).pop().unwrap();
        assert_eq!((event.project.as_deref(), event.model.as_deref()), (Some("second-demo"), Some("muse-demo-2")));
        let _ = std::fs::remove_dir_all(root);
    }

    /// A folder of Muse sessions: each session's `session.jsonl` and its
    /// subagents', and nothing else.
    #[test]
    fn a_muse_folder_reads_its_sessions_and_their_subagents() {
        let root = dir("muse-root");
        let main = root.join("2026/11/17/01aa0000-0000-7000-8000-00000000000a");
        let helper = main.join("subagent/01aa0000-0000-7000-8000-00000000000b");
        std::fs::create_dir_all(&helper).unwrap();
        append(&main.join("session.jsonl"), &muse_completed(1, serde_json::json!({ "input_tokens": 10, "output_tokens": 5 })));
        append(&helper.join("session.jsonl"), &muse_completed(2, serde_json::json!({ "input_tokens": 20, "output_tokens": 5 })));
        append(&main.join("tool-outputs.jsonl"), &muse_completed(3, serde_json::json!({ "input_tokens": 30, "output_tokens": 5 })));
        let store = Mutex::new(db());
        let progress = Progress::default();
        assert_eq!(import_root_most(&store, &progress, "muse", &root, QUEUE_MOST).unwrap(), 2);
        assert_eq!(import_root_most(&store, &progress, "muse", &root, QUEUE_MOST).unwrap(), 0, "nothing changed");
        let _ = std::fs::remove_dir_all(root);
    }

    fn pi_answer(id: &str, at: &str, usage: serde_json::Value, response: Option<&str>) -> String {
        let mut message = serde_json::json!({ "role": "assistant", "content": [{ "type": "text", "text": "the usage is fine" }], "api": "openai-responses",
            "provider": "my-gateway", "model": "kimi-k3", "usage": usage, "stopReason": "stop", "timestamp": 1_794_873_600_000_i64, "durationMs": 1500 });
        if let Some(response) = response {
            message["responseId"] = serde_json::json!(response);
        }
        format!("{}\n", serde_json::json!({ "type": "message", "id": id, "parentId": "p", "timestamp": at, "message": message }))
    }

    /// A Pi session: each assistant entry's usage once, the cache apart from
    /// the fresh input and the reasoning inside the output; its id and
    /// folder from its header, its model and provider from the answer; read
    /// again only where it grew. A user's words that say "usage" are no
    /// request.
    #[test]
    fn pi_sessions_are_read_answer_by_answer() {
        let root = dir("pi");
        let path = root.join("--w-pill--/2026-11-17T10-00-00-000Z_01a251b0-c1e2-7696-823a-cf24f8dd81cc.jsonl");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        append(&path, "{\"type\":\"session\",\"version\":3,\"id\":\"01a251b0-c1e2-7696-823a-cf24f8dd81cc\",\"timestamp\":\"2026-11-17T10:00:00.000Z\",\"cwd\":\"/w/pill\"}\n");
        append(&path, "{\"type\":\"model_change\",\"id\":\"m1\",\"parentId\":null,\"timestamp\":\"2026-11-17T10:00:00.100Z\",\"provider\":\"my-gateway\",\"modelId\":\"kimi-k3\"}\n");
        append(&path, "{\"type\":\"message\",\"id\":\"u1\",\"parentId\":\"m1\",\"timestamp\":\"2026-11-17T10:00:01.000Z\",\"message\":{\"role\":\"user\",\"content\":[{\"type\":\"text\",\"text\":\"is the \\\"usage\\\" right?\"}]}}\n");
        append(&path, &pi_answer("a1", "2026-11-17T10:00:03.000Z", serde_json::json!({ "input": 1370, "output": 104, "cacheRead": 608, "cacheWrite": 5, "reasoning": 75, "totalTokens": 2087 }), Some("resp_1")));
        append(&path, &pi_answer("a2", "2026-11-17T10:00:05.000Z", serde_json::json!({ "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0 }), None));
        let db = db();
        assert_eq!(import_file_at(&db, Extract::Pi, &path, None, NOW).unwrap().events, 1);
        let first = queued_events(&db).remove(0);
        assert_eq!(first.key, "msg:my-gateway:resp_1");
        assert_eq!(first.tokens, Tokens { input: 1370, output: 104, reasoning: 75, cache_read: 608, cache_write_short: 5, cache_write_long: 0 });
        assert_eq!((first.harness.as_str(), first.provider.as_deref(), first.model.as_deref()), ("pi", Some("my-gateway"), Some("kimi-k3")));
        assert_eq!((first.session.as_deref(), first.project.as_deref(), first.gen_ms), (Some("01a251b0-c1e2-7696-823a-cf24f8dd81cc"), Some("pill"), 1500));
        assert_eq!(first.at, parse_time("2026-11-17T10:00:03.000Z").unwrap());
        // Unchanged: nothing; grown: only what came.
        assert_eq!(import_file_at(&db, Extract::Pi, &path, None, NOW).unwrap(), Read1::default());
        append(&path, &pi_answer("a3", "2026-11-17T10:00:09.000Z", serde_json::json!({ "input": 7, "output": 3 }), None));
        assert_eq!(import_file_at(&db, Extract::Pi, &path, None, NOW).unwrap().events, 1);
        let second = queued_events(&db).remove(1);
        assert_eq!(second.key, "imp:pi:01a251b0-c1e2-7696-823a-cf24f8dd81cc:a3", "no provider's id: the entry's own");
        assert_eq!((second.tokens.input, second.tokens.output, second.project.as_deref()), (7, 3, Some("pill")), "the folder carried in the cursor");
        // A folder of sessions: each read through its root.
        let store = Mutex::new(crate::usage::tests::db());
        assert_eq!(import_root_most(&store, &Progress::default(), "pi", &root, QUEUE_MOST).unwrap(), 2);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A Hermes store as its schema 26 makes it (`sessions`, and what each
    /// session used of each model in `session_model_usage`), in WAL mode as
    /// Hermes keeps it, with what is read written in.
    fn hermes_store(root: &Path, per_model: bool) -> (PathBuf, Connection) {
        let path = root.join("state.db");
        let db = Connection::open(&path).unwrap();
        db.pragma_update(None, "journal_mode", "wal").unwrap();
        db.execute_batch(
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, source TEXT NOT NULL, model TEXT, billing_provider TEXT, started_at REAL NOT NULL, ended_at REAL,
                input_tokens INTEGER DEFAULT 0, output_tokens INTEGER DEFAULT 0, cache_read_tokens INTEGER DEFAULT 0, cache_write_tokens INTEGER DEFAULT 0,
                reasoning_tokens INTEGER DEFAULT 0, cwd TEXT, last_activity_at REAL);",
        )
        .unwrap();
        if per_model {
            db.execute_batch(
                "CREATE TABLE session_model_usage (session_id TEXT NOT NULL, model TEXT NOT NULL, billing_provider TEXT NOT NULL DEFAULT '', billing_base_url TEXT NOT NULL DEFAULT '',
                    billing_mode TEXT NOT NULL DEFAULT '', task TEXT NOT NULL DEFAULT '', api_call_count INTEGER NOT NULL DEFAULT 0, input_tokens INTEGER NOT NULL DEFAULT 0,
                    output_tokens INTEGER NOT NULL DEFAULT 0, cache_read_tokens INTEGER NOT NULL DEFAULT 0, cache_write_tokens INTEGER NOT NULL DEFAULT 0,
                    reasoning_tokens INTEGER NOT NULL DEFAULT 0, first_seen REAL, last_seen REAL,
                    PRIMARY KEY (session_id, model, billing_provider, billing_base_url, billing_mode, task));",
            )
            .unwrap();
        }
        (path, db)
    }

    /// A Hermes store in WAL mode whose sums grow with its store's and log's
    /// size and time as they were (its log begun again after a checkpoint,
    /// then a frame inside it): each growth read, through its file and its
    /// folder, and its store's look ([`stores_stamp`]) tells it changed.
    fn hermes_grown_in_place_is_read(name: &str, read: &mut ReadAt<'_>) {
        let root = dir(name);
        let (path, writer) = hermes_store(&root, true);
        let at = 1_794_909_600.0_f64;
        writer.execute("INSERT INTO sessions (id, source, model, billing_provider, started_at, cwd) VALUES ('20261117_100000_aaaaaa', 'cli', 'demo-model-a', 'demo', ?1, '/w/demo')", [at]).unwrap();
        writer
            .execute(
                "INSERT INTO session_model_usage (session_id, model, billing_provider, task, api_call_count, input_tokens, output_tokens, first_seen, last_seen) VALUES ('20261117_100000_aaaaaa', 'demo-model-a', 'demo', '', 1, 100, 10, ?1, ?1)",
                [at],
            )
            .unwrap();
        writer.query_row("PRAGMA wal_checkpoint(RESTART)", [], |_| Ok(())).unwrap();
        read_to(read, &root, &path, 1, true, "read whole");
        read_to(read, &root, &path, 0, false, "nothing changed: not opened");
        for (calls, used) in [(2, 1.0), (3, 2.0)] {
            let looked = stores_stamp(Extract::Hermes, &root).unwrap();
            write_in_place(Extract::Hermes, &path, || {
                writer.execute("UPDATE session_model_usage SET api_call_count = ?1, input_tokens = input_tokens + 50, output_tokens = output_tokens + 5, last_seen = ?2", params![calls, at + 3600.0 * used]).unwrap();
            });
            assert_ne!(stores_stamp(Extract::Hermes, &root).unwrap(), looked, "its look tells it changed");
            read_to(read, &root, &path, 1, true, &format!("call {calls}"));
            read_to(read, &root, &path, 0, false, "unchanged again");
        }
        drop(writer);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn hermes_sums_grown_in_place_are_read_with_its_size_and_time_unchanged() {
        let db = db();
        hermes_grown_in_place_is_read("hermes-in-place", &mut by_file(&db, Extract::Hermes));
        let store = Mutex::new(super::tests::db());
        hermes_grown_in_place_is_read("hermes-in-place-root", &mut by_root(&store, "hermes"));
    }

    /// Hermes: each session's sums for each model, keyed by session, model,
    /// provider, endpoint, billing mode and task, sent as one request per
    /// call keyed by its call's number; a session with no row of its models
    /// read from its own sums, and what a session's own sums hold past its
    /// models' rows as its own; once used again, only what grew, as new
    /// requests at the time it was used; read again from nothing, only keys
    /// sent before.
    #[test]
    fn hermes_sums_are_read_by_session_and_model_and_again_once_grown() {
        let root = dir("hermes");
        let (path, writer) = hermes_store(&root, true);
        let at = 1_794_909_600.0_f64;
        writer
            .execute(
                "INSERT INTO sessions (id, source, model, billing_provider, started_at, ended_at, input_tokens, output_tokens, cwd) VALUES
                 ('20261117_100000_aaaaaa', 'cli', 'demo-model-a', 'demo', ?1, ?2, 999, 999, '/w/demo'),
                 ('20261117_110000_bbbbbb', 'cli', 'demo-model-b', 'demo', ?1, ?3, 70, 7, NULL),
                 ('20261117_120000_cccccc', 'cli', 'demo-model-b', 'demo', ?1, ?3, 0, 0, NULL)",
                params![at, at + 60.0, at + 3600.0],
            )
            .unwrap();
        writer
            .execute(
                "INSERT INTO session_model_usage (session_id, model, billing_provider, billing_base_url, billing_mode, task, api_call_count, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, reasoning_tokens, first_seen, last_seen) VALUES
                 ('20261117_100000_aaaaaa', 'demo-model-a', 'demo', 'https://a.example', 'api', '', 1, 100, 30, 500, 20, 5, ?1, ?2),
                 ('20261117_100000_aaaaaa', 'demo-model-a', 'demo', 'https://b.example', 'api', '', 1, 7, 1, 0, 0, 0, ?1, ?2),
                 ('20261117_100000_aaaaaa', 'demo-model-c', 'demo', 'https://a.example', 'api', 'compression', 1, 40, 8, 0, 0, 0, ?1, ?2)",
                params![at, at + 60.0],
            )
            .unwrap();
        let db = db();
        let read = import_file_at(&db, Extract::Hermes, &path, None, NOW).unwrap();
        assert_eq!(read.events, 5, "one model on two endpoints, another model, what the session's own sums hold past them, and a session with no row of its models; one that used nothing is no event");
        let events = queued_events(&db);
        let a = events.iter().find(|e| e.model.as_deref() == Some("demo-model-a") && e.key.contains("a.example")).unwrap();
        assert_eq!(a.key, "imp:hermes:20261117_100000_aaaaaa:demo-model-a:demo::https://a.example:api:c1");
        let rest = events.iter().find(|e| e.key.starts_with("imp:hermes:20261117_100000_aaaaaa:demo-model-a:demo:::")).unwrap();
        assert_eq!(rest.key, "imp:hermes:20261117_100000_aaaaaa:demo-model-a:demo::::p892", "no count of calls: marked by its running prompt");
        assert_eq!(
            (rest.tokens.input, rest.tokens.output, rest.tokens.cache_read, rest.tokens.reasoning),
            (892, 968, 0, 0),
            "999 less the 107 and 31 its main loop's rows hold (the compression task's are never in `sessions`); never below none"
        );
        assert!(events.iter().any(|e| e.key.contains("b.example") && e.tokens.input == 7), "the other endpoint is its own sum");
        assert_eq!((a.at, a.harness.as_str(), a.provider.as_deref(), a.project.as_deref()), (1_794_909_660_000, "hermes", Some("demo"), Some("demo")));
        assert_eq!(a.tokens, Tokens { input: 100, output: 30, reasoning: 5, cache_read: 500, cache_write_short: 20, cache_write_long: 0 }, "the per-model sums, not the session's");
        let b = events.iter().find(|e| e.session.as_deref() == Some("20261117_110000_bbbbbb")).unwrap();
        assert_eq!((b.at, b.tokens.input, b.tokens.output), (1_794_913_200_000, 70, 7));
        assert_eq!(import_file_at(&db, Extract::Hermes, &path, None, NOW).unwrap(), Read1::default(), "nothing changed");
        // Used again, in two more calls (the session's own sums grow with
        // them, in the same write, as Hermes keeps them): only what grew, as
        // two requests at the time it was used, under the next calls' keys.
        writer
            .execute(
                "UPDATE session_model_usage SET api_call_count = 3, input_tokens = 151, output_tokens = 45, last_seen = ?1 WHERE model = 'demo-model-a' AND billing_base_url = 'https://a.example'",
                params![at + 7200.0],
            )
            .unwrap();
        writer.execute("UPDATE sessions SET input_tokens = 1050, output_tokens = 1014, last_activity_at = ?1 WHERE id = '20261117_100000_aaaaaa'", params![at + 7200.0]).unwrap();
        let read = import_file_at(&db, Extract::Hermes, &path, None, NOW).unwrap();
        assert_eq!(read.events, 2, "the session's own part did not grow");
        let grown: Vec<ImportedUsage> = queued_events(&db).into_iter().filter(|e| e.at == 1_794_916_800_000).collect();
        assert_eq!(grown.iter().map(|e| (e.key.rsplit(':').next().unwrap(), e.tokens.input, e.tokens.output)).collect::<Vec<_>>(), [("c2", 25, 7), ("c3", 26, 8)], "51 and 15 more, in two even shares");
        // Read again from the start (a store put back under the same name):
        // nothing it sent before is sent again.
        db.execute("UPDATE usage_cursor SET inode = inode + 1", []).unwrap();
        assert_eq!(import_file_at(&db, Extract::Hermes, &path, None, NOW).unwrap().events, 0);
        // Read from nothing (no cursor: the source added again by another
        // name, a new node): every key goes again, and every one was sent
        // before, so the hub keeps none twice.
        let sent: HashSet<String> = queued_events(&db).into_iter().map(|e| e.key).collect();
        let fresh = super::tests::db();
        let read = import_file_at(&fresh, Extract::Hermes, &path, None, NOW).unwrap();
        let again: Vec<ImportedUsage> = queued_events(&fresh);
        assert_eq!(read.events, 7);
        assert!(again.iter().all(|e| sent.contains(&e.key)), "a key not sent before: {:?}", again.iter().map(|e| &e.key).filter(|k| !sent.contains(*k)).collect::<Vec<_>>());
        let input: u64 = again.iter().map(|e| e.tokens.input).sum();
        assert_eq!(input, queued_events(&db).iter().map(|e| e.tokens.input).sum::<u64>(), "the same usage, whole");
        drop(writer);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A Hermes store from before `session_model_usage`, and with fewer
    /// columns: each session's own sums.
    #[test]
    fn an_older_hermes_store_is_read_by_its_sessions() {
        let root = dir("hermes-old");
        let path = root.join("state.db");
        let writer = Connection::open(&path).unwrap();
        writer.execute_batch("CREATE TABLE sessions (id TEXT PRIMARY KEY, model TEXT, started_at REAL NOT NULL, input_tokens INTEGER, output_tokens INTEGER);").unwrap();
        writer.execute("INSERT INTO sessions VALUES ('s-old', 'demo-model-a', 1794909600.5, 12, 3)", []).unwrap();
        drop(writer);
        let db = db();
        assert_eq!(import_file_at(&db, Extract::Hermes, &path, None, NOW).unwrap().events, 1);
        let event = queued_events(&db).pop().unwrap();
        assert_eq!((event.at, event.provider.as_deref(), event.tokens.input, event.tokens.output, event.tokens.cache_read), (1_794_909_600_500, None, 12, 3, 0));
        // A folder of Hermes's: its stores, the profiles' too, and no
        // other SQLite file.
        let profile = root.join("profiles/work");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::copy(&path, profile.join("state.db")).unwrap();
        std::fs::copy(&path, root.join("kanban.db")).unwrap();
        // Its own code and caches are not looked through: a store deep
        // under them is not one of its.
        let deep = root.join("hermes-agent/tests/fixtures");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::copy(&path, deep.join("state.db")).unwrap();
        assert_eq!(stores_of(Extract::Hermes, &root).unwrap().unwrap(), [root.join("state.db"), profile.join("state.db")]);
        assert!(stores_of(Extract::Muse, &root).is_none());
        assert!(stores_of(Extract::Hermes, &root.join("gone")).unwrap().is_err());
        let store = Mutex::new(super::tests::db());
        assert_eq!(import_root_most(&store, &Progress::default(), "hermes", &root, QUEUE_MOST).unwrap(), 2);
        assert_eq!(Extract::Hermes.transcript_of(&root.join("state.db-wal")), root.join("state.db"));
        // Looked at, not watched: each store and its log, and nothing else
        // under the folder.
        let stamp = stores_stamp(Extract::Hermes, &root).unwrap();
        let paths: Vec<PathBuf> = stamp.iter().map(|(path, _)| path.clone()).collect();
        // Each log as SQLite names it, beside its store's target (where the
        // temporary folder is reached through a link, as macOS's `/var` is,
        // that is the resolved path).
        let log = |store: &Path| crate::past::sidecars(store)("-wal");
        assert_eq!(paths, [root.join("state.db"), log(&root.join("state.db")), profile.join("state.db"), log(&profile.join("state.db"))]);
        assert!(stamp[0].1.is_some() && stamp[3].1.is_none(), "a store there, a log not yet");
        std::fs::write(deep.join("state.db-wal"), b"x").unwrap();
        std::fs::write(root.join("kanban.db-wal"), b"x").unwrap();
        assert_eq!(stores_stamp(Extract::Hermes, &root).unwrap(), stamp, "nothing of its own code or other stores");
        std::fs::write(profile.join("state.db-wal"), b"x").unwrap();
        assert_ne!(stores_stamp(Extract::Hermes, &root).unwrap(), stamp, "a profile's log written");
        // A store put in its place by a rename, its size and time kept.
        #[cfg(unix)]
        {
            let stamp = stores_stamp(Extract::Hermes, &root).unwrap();
            let store = root.join("state.db");
            let copy = root.join("state.db.restored");
            std::fs::copy(&store, &copy).unwrap();
            let time = std::fs::metadata(&store).unwrap().modified().unwrap();
            std::fs::File::options().write(true).open(&copy).unwrap().set_modified(time).unwrap();
            std::fs::rename(&copy, &store).unwrap();
            let now = stores_stamp(Extract::Hermes, &root).unwrap();
            assert_ne!(now, stamp, "a store renamed into place");
            assert_eq!(now[1..], stamp[1..], "only that store");
        }
        assert!(stores_stamp(Extract::Muse, &root).is_none());
        let _ = std::fs::remove_dir_all(root);
    }

    /// A session that spans Hermes's move to `session_model_usage`: read
    /// first by its own sums, then its main loop's row under the same id
    /// adds to them, so only what it grew by goes, and read again from
    /// nothing, nothing new. A store put back with smaller sums sends
    /// nothing until they pass what was read.
    #[test]
    fn a_hermes_session_across_the_move_to_per_model_rows_is_counted_once() {
        let root = dir("hermes-move");
        let (path, writer) = hermes_store(&root, true);
        let at = 1_794_909_600.0_f64;
        writer
            .execute(
                "INSERT INTO sessions (id, source, model, billing_provider, started_at, input_tokens, output_tokens, cache_read_tokens, last_activity_at) VALUES
                 ('s-move', 'cli', 'demo-model-a', 'demo', ?1, 300, 30, 1000, ?1)",
                params![at],
            )
            .unwrap();
        let db = db();
        assert_eq!(import_file_at(&db, Extract::Hermes, &path, None, NOW).unwrap().events, 1);
        let first = queued_events(&db).pop().unwrap();
        assert_eq!(first.key, "imp:hermes:s-move:demo-model-a:demo::::p1300");
        // Hermes moves on to its rows: the main loop's, under the session's
        // own model, provider, endpoint and billing mode, and an auxiliary
        // task's; the session's own sums take both.
        writer
            .execute(
                "INSERT INTO session_model_usage (session_id, model, billing_provider, task, api_call_count, input_tokens, output_tokens, cache_read_tokens, last_seen) VALUES
                 ('s-move', 'demo-model-a', 'demo', '', 2, 50, 10, 0, ?1),
                 ('s-move', 'demo-model-c', 'demo', 'vision', 1, 9, 1, 0, ?1)",
                params![at + 60.0],
            )
            .unwrap();
        // As Hermes keeps them: the main loop's calls in the session's own
        // sums too, an auxiliary task's never.
        writer.execute("UPDATE sessions SET input_tokens = 350, output_tokens = 40, last_activity_at = ?1", params![at + 60.0]).unwrap();
        assert_eq!(import_file_at(&db, Extract::Hermes, &path, None, NOW).unwrap().events, 3);
        let events = queued_events(&db);
        let main: Vec<&ImportedUsage> = events.iter().filter(|e| e.key.starts_with("imp:hermes:s-move:demo-model-a:demo::::c")).collect();
        assert_eq!(main.iter().map(|e| (e.tokens.input, e.tokens.output)).collect::<Vec<_>>(), [(25, 5), (25, 5)], "only the main loop's 50 and 10, in its two calls");
        assert!(events.iter().any(|e| e.key == "imp:hermes:s-move:demo-model-c:demo:vision:::c1" && e.tokens.input == 9));
        let total = |events: &[ImportedUsage]| events.iter().fold((0, 0, 0), |(i, o, c), e| (i + e.tokens.input, o + e.tokens.output, c + e.tokens.cache_read));
        assert_eq!(total(&events), (359, 41, 1000), "the session's own sums, each token once");
        // From nothing: the whole sums again, under keys already sent.
        let sent: HashSet<String> = events.iter().map(|e| e.key.clone()).collect();
        let fresh = super::tests::db();
        import_file_at(&fresh, Extract::Hermes, &path, None, NOW).unwrap();
        assert!(queued_events(&fresh).iter().all(|e| sent.contains(&e.key)));
        // A store put back from before the last calls: nothing, until it
        // grows past what was read.
        writer.execute("UPDATE session_model_usage SET api_call_count = 1, input_tokens = 20, output_tokens = 4, last_seen = ?1 WHERE task = ''", params![at + 120.0]).unwrap();
        writer.execute("UPDATE sessions SET input_tokens = 320, output_tokens = 34, last_activity_at = ?1", params![at + 120.0]).unwrap();
        assert_eq!(import_file_at(&db, Extract::Hermes, &path, None, NOW).unwrap().events, 0);
        writer.execute("UPDATE session_model_usage SET api_call_count = 3, input_tokens = 80, output_tokens = 16, last_seen = ?1 WHERE task = ''", params![at + 180.0]).unwrap();
        writer.execute("UPDATE sessions SET input_tokens = 380, output_tokens = 46, last_activity_at = ?1", params![at + 180.0]).unwrap();
        assert_eq!(import_file_at(&db, Extract::Hermes, &path, None, NOW).unwrap().events, 1);
        let last = queued_events(&db).pop().unwrap();
        assert_eq!((last.key.rsplit(':').next(), last.tokens.input, last.tokens.output), (Some("c3"), 30, 6), "past the 350 and 40 read before");
        drop(writer);
        let _ = std::fs::remove_dir_all(root);
    }

    /// A Hermes call with no tokens (Codex turns that report no usage are
    /// still counted as calls) read alone sends nothing and moves nothing:
    /// the next growth takes it in, split as a read from nothing splits it,
    /// so that read adds no key and the same total.
    #[test]
    fn a_hermes_call_with_no_tokens_goes_with_the_next_growth() {
        let root = dir("hermes-empty-call");
        let (path, writer) = hermes_store(&root, true);
        let at = 1_794_909_600.0_f64;
        writer.execute("INSERT INTO sessions (id, source, model, billing_provider, started_at, last_activity_at) VALUES ('s-codex', 'cli', 'demo-model-a', 'demo', ?1, ?1)", params![at]).unwrap();
        writer
            .execute(
                "INSERT INTO session_model_usage (session_id, model, billing_provider, billing_mode, api_call_count, last_seen) VALUES ('s-codex', 'demo-model-a', 'demo', 'subscription_included', 1, ?1)",
                params![at + 60.0],
            )
            .unwrap();
        let db = db();
        assert_eq!(import_file_at(&db, Extract::Hermes, &path, None, NOW).unwrap().events, 0, "a call with no tokens");
        writer
            .execute("UPDATE session_model_usage SET api_call_count = 2, input_tokens = 1000, output_tokens = 100, last_seen = ?1", params![at + 120.0])
            .unwrap();
        writer.execute("UPDATE sessions SET input_tokens = 1000, output_tokens = 100, last_activity_at = ?1", params![at + 120.0]).unwrap();
        assert_eq!(import_file_at(&db, Extract::Hermes, &path, None, NOW).unwrap().events, 2);
        let sent = queued_events(&db);
        assert_eq!(
            sent.iter().map(|e| (e.key.rsplit(':').next().unwrap(), e.tokens.input, e.tokens.output)).collect::<Vec<_>>(),
            [("c1", 500, 50), ("c2", 500, 50)],
            "both calls, the one with no tokens of its own too"
        );
        let fresh = super::tests::db();
        import_file_at(&fresh, Extract::Hermes, &path, None, NOW).unwrap();
        let again = queued_events(&fresh);
        let keys = |events: &[ImportedUsage]| events.iter().map(|e| e.key.clone()).collect::<HashSet<_>>();
        assert!(keys(&again).is_subset(&keys(&sent)), "no key not sent before");
        let total = |events: &[ImportedUsage]| events.iter().fold((0, 0), |(i, o), e| (i + e.tokens.input, o + e.tokens.output));
        assert_eq!(total(&again), total(&sent));
        drop(writer);
        let _ = std::fs::remove_dir_all(root);
    }

    fn marks(parts: &[(String, Tokens)]) -> Vec<&str> {
        parts.iter().map(|(mark, _)| mark.as_str()).collect()
    }

    fn sums(tokens: &Tokens, calls: u64) -> [u64; 6] {
        [tokens.input, tokens.output, tokens.reasoning, tokens.cache_read, tokens.cache_write_short, calls]
    }

    /// A Hermes sum is split by the calls it took, so each is priced at the
    /// tier of an average call, each marked by its call's number; with no
    /// count of calls, cut at each standard tier's prompt. The parts add up
    /// to the whole, and a sum split from nothing ends its parts at marks
    /// its growths, split as they came, ended theirs at.
    #[test]
    fn a_hermes_sum_is_split_into_its_calls() {
        let big = Tokens { input: 900_001, output: 3_000, reasoning: 1_000, cache_read: 0, cache_write_short: 0, cache_write_long: 0 };
        let total = |parts: &[(String, Tokens)]| {
            parts.iter().fold(Tokens::default(), |mut t, (_, p)| {
                t.input += p.input;
                t.output += p.output;
                t.reasoning += p.reasoning;
                t
            })
        };
        let by_calls = hermes_parts([0; 6], sums(&big, 10));
        assert_eq!(marks(&by_calls), ["c1", "c2", "c3", "c4", "c5", "c6", "c7", "c8", "c9", "c10"]);
        assert!(by_calls.iter().all(|(_, p)| p.prompt() <= 90_001 && p.reasoning <= p.output));
        assert_eq!((total(&by_calls).input, total(&by_calls).output, total(&by_calls).reasoning), (900_001, 3_000, 1_000));
        // Grown in three reads, the same marks as in one.
        let (a, b) = (Tokens { input: 1_000, output: 10, ..Tokens::default() }, Tokens { input: 500_000, output: 900, ..Tokens::default() });
        let mut grown = marks(&hermes_parts([0; 6], sums(&a, 2))).into_iter().map(str::to_owned).collect::<Vec<_>>();
        grown.extend(marks(&hermes_parts(sums(&a, 2), sums(&b, 7))).into_iter().map(str::to_owned));
        grown.extend(marks(&hermes_parts(sums(&b, 7), sums(&big, 10))).into_iter().map(str::to_owned));
        assert_eq!(grown, marks(&by_calls));

        let no_calls = hermes_parts([0; 6], sums(&big, 0));
        assert_eq!(marks(&no_calls)[..2], ["p100000", "p200000"]);
        assert_eq!(*marks(&no_calls).last().unwrap(), "p900001");
        assert_eq!(no_calls.len(), 10, "900,001 prompt tokens cut at each 100,000");
        assert!(no_calls.iter().all(|(_, p)| p.prompt() <= HERMES_PART_PROMPT));
        assert_eq!(total(&no_calls).output, 3_000);
        let mut grown: HashSet<String> = hermes_parts([0; 6], sums(&b, 0)).into_iter().map(|(mark, _)| mark).collect();
        grown.extend(hermes_parts(sums(&b, 0), sums(&big, 0)).into_iter().map(|(mark, _)| mark));
        assert!(marks(&no_calls).iter().all(|mark| grown.contains(*mark)), "from nothing, only marks sent as it grew");

        assert_eq!(hermes_parts([0; 6], sums(&Tokens { input: 3, ..Tokens::default() }, 0)).len(), 1);
        assert_eq!(hermes_parts([0; 6], sums(&Tokens { input: 3, ..Tokens::default() }, 50)).len(), 3, "a call too small to hold a token is none");
        // More calls than parts: spans of a power of two calls, on their
        // multiples, and what a growth split as it came ended on.
        let many = hermes_parts([0; 6], sums(&big, 1_000_000));
        assert!(many.len() as u64 <= HERMES_PARTS_MOST + 1);
        assert_eq!((marks(&many)[0], *marks(&many).last().unwrap()), ("c128", "c1000000"));
        let mut grown: HashSet<String> = hermes_parts([0; 6], sums(&b, 600_000)).into_iter().map(|(mark, _)| mark).collect();
        grown.extend(hermes_parts(sums(&b, 600_000), sums(&big, 1_000_000)).into_iter().map(|(mark, _)| mark));
        assert!(marks(&many).iter().all(|mark| grown.contains(*mark)));
        // Grown with no more calls: one part, marked by both.
        let more = Tokens { input: 1_001, output: 10, ..Tokens::default() };
        assert_eq!(marks(&hermes_parts(sums(&a, 2), sums(&more, 2))), ["c2:1011"]);
        // Fallen back: nothing.
        assert!(hermes_parts(sums(&b, 7), sums(&a, 2)).is_empty());
    }

    /// A `.db` in a folder of Antigravity's sessions that is none (an index
    /// of them, as the CLI 1.5 keeps beside them): nothing read from it,
    /// no error, and not opened again until it changes.
    #[test]
    fn an_antigravity_db_that_is_no_session_is_passed_over() {
        let root = dir("agy-other");
        let path = root.join("conversation_summaries.db");
        Connection::open(&path).unwrap().execute_batch("CREATE TABLE summaries (id TEXT PRIMARY KEY, body BLOB);").unwrap();
        let db = db();
        assert_eq!(import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap().events, 0);
        assert_eq!(import_file_at(&db, Extract::Antigravity, &path, None, NOW).unwrap(), Read1::default(), "its cursor was kept");
        let _ = std::fs::remove_dir_all(root);
    }

    /// A Codex rollout of `token_count` events alone, which the index of
    /// past sessions leaves out, still has its usage read.
    #[test]
    fn a_rollout_of_usage_alone_still_has_its_usage_read() {
        let root = dir("codex-alone");
        let path = root.join("rollout-2026-11-17T10-00-00-0199aaaa-0000-7000-8000-000000000001.jsonl");
        append(&path, "{\"timestamp\":\"2026-11-17T10:00:00Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"0199aaaa-0000-7000-8000-000000000001\",\"cwd\":\"/w/demo\"}}\n");
        append(&path, "{\"timestamp\":\"2026-11-17T10:00:01Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\",\"info\":{\"total_token_usage\":{\"total_tokens\":60},\"last_token_usage\":{\"input_tokens\":50,\"output_tokens\":10}}}}\n");
        let db = db();
        assert_eq!(import_file_at(&db, Extract::Codex, &path, None, NOW).unwrap().events, 1);
        let event = queued_events(&db).pop().unwrap();
        assert_eq!((event.session.as_deref(), event.project.as_deref()), (Some("0199aaaa-0000-7000-8000-000000000001"), Some("demo")));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn claude_lines_are_one_event_per_answer() {
        let root = dir("claude");
        let path = root.join("s1.jsonl");
        append(&path, "{\"type\":\"user\",\"sessionId\":\"s1\",\"cwd\":\"/w/pill\",\"message\":{\"content\":\"hi\"}}\n");
        append(&path, &claude_line("msg_1", 2, "2026-11-17T10:00:00.000Z"));
        append(&path, &claude_line("msg_1", 5, "2026-11-17T10:00:00.400Z"));
        append(&path, &claude_line("msg_2", 7, "2026-11-17T10:01:00.000Z"));
        let db = db();
        let read = import_file(&db, Extract::Claude, &path, None).unwrap();
        assert_eq!(read.events, 2);
        let events = queued_events(&db);
        assert_eq!(events[0].key, "msg:anthropic:msg_1");
        assert_eq!(events[0].tokens, Tokens { input: 10, output: 5, reasoning: 0, cache_read: 100, cache_write_short: 5, cache_write_long: 15 });
        assert_eq!(events[0].project.as_deref(), Some("pill"));
        assert_eq!(events[0].session.as_deref(), Some("s1"));
        assert_eq!(events[0].harness, "claude-code");
        assert_eq!(events[1].tokens.output, 7);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn codex_counts_each_turn_once() {
        let root = dir("codex");
        let path = root.join("rollout-2026-11-17T10-00-00-0199a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b.jsonl");
        let token_count = |total: u64, input: u64, cached: u64, output: u64, reasoning: u64| {
            format!(
                "{{\"timestamp\":\"2026-11-17T10:00:0{}Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"token_count\",\"info\":{{\"total_token_usage\":{{\"total_tokens\":{total}}},\"last_token_usage\":{{\"input_tokens\":{input},\"cached_input_tokens\":{cached},\"output_tokens\":{output},\"reasoning_output_tokens\":{reasoning}}}}}}}}}\n",
                total % 10
            )
        };
        append(&path, "{\"timestamp\":\"2026-11-17T10:00:00Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"cx1\",\"cwd\":\"/w/pill\"}}\n");
        append(&path, "{\"timestamp\":\"2026-11-17T10:00:00Z\",\"type\":\"turn_context\",\"payload\":{\"model\":\"gpt-6.1-sol\",\"cwd\":\"/w/pill\"}}\n");
        append(&path, &token_count(151, 120, 100, 30, 10));
        // A rate-limit note: the same running total again.
        append(&path, &token_count(151, 120, 100, 30, 10));
        append(&path, "{\"timestamp\":\"2026-11-17T10:00:05Z\",\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\",\"info\":null}}\n");
        append(&path, &token_count(302, 100, 50, 50, 0));
        let db = db();
        assert_eq!(import_file(&db, Extract::Codex, &path, None).unwrap().events, 2);
        let events = queued_events(&db);
        assert_eq!(events[0].tokens, Tokens { input: 20, output: 30, reasoning: 10, cache_read: 100, cache_write_short: 0, cache_write_long: 0 });
        assert_eq!(events[0].model.as_deref(), Some("gpt-6.1-sol"));
        assert_eq!(events[0].session.as_deref(), Some("cx1"));
        assert_eq!(events[0].project.as_deref(), Some("pill"));
        assert!(events[0].key.starts_with("imp:codex:cx1:151:"));
        assert_eq!(events[1].tokens.input, 50);
        assert_ne!(events[0].key, events[1].key);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn a_cursor_reads_only_what_changed() {
        let root = dir("cursor");
        let path = root.join("s1.jsonl");
        append(&path, &claude_line("msg_1", 5, "2026-11-17T10:00:00Z"));
        let db = db();
        let first = import_file_at(&db, Extract::Claude, &path, None, NOW).unwrap();
        assert_eq!((first.events, first.again), (1, false));

        // Unchanged: not one read.
        let same = import_file_at(&db, Extract::Claude, &path, None, NOW).unwrap();
        assert_eq!(same, Read1::default());

        // Appended: only the new bytes.
        let line = claude_line("msg_2", 6, "2026-11-17T10:01:00Z");
        append(&path, &line);
        let grown = import_file_at(&db, Extract::Claude, &path, None, NOW).unwrap();
        assert_eq!((grown.events, grown.bytes, grown.again), (1, line.len() as u64, false));

        // A last line not yet whole waits, and is read once it is.
        let line = claude_line("msg_3", 7, "2026-11-17T10:02:00Z");
        let (head, rest) = line.split_at(40);
        append(&path, head);
        let partial = import_file_at(&db, Extract::Claude, &path, None, NOW).unwrap();
        assert_eq!((partial.events, partial.bytes), (0, 0));
        append(&path, rest);
        let whole = import_file_at(&db, Extract::Claude, &path, None, NOW).unwrap();
        assert_eq!((whole.events, whole.bytes, whole.again), (1, line.len() as u64, false));
        assert_eq!(queued_events(&db).len(), 3);

        // Rewritten shorter: read again from the start.
        std::fs::write(&path, claude_line("msg_9", 1, "2026-11-17T11:00:00Z")).unwrap();
        let shorter = import_file_at(&db, Extract::Claude, &path, None, NOW).unwrap();
        assert_eq!((shorter.events, shorter.again), (1, true));

        // The bytes before the cursor changed, the size grew: read again.
        let before = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, before.replace("msg_9", "msg_8") + &claude_line("msg_10", 2, "2026-11-17T11:01:00Z")).unwrap();
        let changed = import_file_at(&db, Extract::Claude, &path, None, NOW).unwrap();
        assert_eq!((changed.events, changed.again), (2, true));

        // Another file under the same name, the same size: read again.
        let other = root.join("other.jsonl");
        std::fs::write(&other, std::fs::read(&path).unwrap()).unwrap();
        let file = std::fs::File::options().write(true).open(&other).unwrap();
        file.set_modified(std::fs::metadata(&path).unwrap().modified().unwrap()).unwrap();
        drop(file);
        std::fs::rename(&other, &path).unwrap();
        let moved = import_file_at(&db, Extract::Claude, &path, None, NOW).unwrap();
        assert!(moved.again);
        assert_eq!(moved.events, 2);
        std::fs::remove_dir_all(root).ok();
    }

    /// A folder under the root that does not open is passed over and
    /// named; the root not opening is an error, not an empty folder.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_does_not_open_is_named_and_the_root_not_opening_fails() {
        use std::os::unix::fs::PermissionsExt;
        let root = dir("unopened");
        let day = root.join("2026/10/01");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(day.join("rollout-2026-10-01T10-00-00-0199a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b.jsonl"), "").unwrap();
        let shut = root.join("2026/10/02");
        std::fs::create_dir_all(&shut).unwrap();
        let mode = |path: &Path, mode: u32| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        mode(&shut, 0o000);
        if std::fs::read_dir(&shut).is_err() {
            let (found, unreadable) = walk(Extract::Codex, &root).unwrap();
            assert_eq!(found.len(), 1);
            assert_eq!(unreadable.iter().map(|(path, _)| path.clone()).collect::<Vec<_>>(), std::slice::from_ref(&shut));
            mode(&root, 0o000);
            assert!(walk(Extract::Codex, &root).is_err());
            let db = Mutex::new(db());
            assert!(import_root(&db, &Progress::default(), "codex", &root).unwrap_err().to_string().contains("could not be read"));
            mode(&root, 0o755);
        }
        mode(&shut, 0o755);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn a_file_grown_in_a_folder_whose_time_did_not_change_is_read() {
        let root = dir("walk");
        let day = root.join("2026/10/01");
        std::fs::create_dir_all(&day).unwrap();
        let path = day.join("rollout-2026-10-01T10-00-00-0199a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b.jsonl");
        let token_count = |total: u64, at: &str| {
            format!("{{\"timestamp\":\"{at}\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"token_count\",\"info\":{{\"total_token_usage\":{{\"total_tokens\":{total}}},\"last_token_usage\":{{\"input_tokens\":10,\"output_tokens\":{total}}}}}}}}}\n")
        };
        append(&path, &token_count(5, "2026-10-01T10:00:00Z"));
        let month_ago = std::time::SystemTime::now() - Duration::from_secs(30 * 24 * 3600);
        let age = |path: &Path| crate::test_files::set_dir_modified(path, month_ago);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(month_ago).unwrap();
        age(&day);
        let db = Mutex::new(db());
        let progress = Progress::default();
        assert_eq!(import_root(&db, &progress, "codex", &root).unwrap(), 1);
        // Unchanged: looked at, not read.
        assert_eq!(import_root(&db, &progress, "codex", &root).unwrap(), 0);
        assert_eq!(walk(Extract::Codex, &root).unwrap().0.len(), 1);
        // Appended in place (a resumed session), the folder's time put back
        // as it was: still found and read on.
        append(&path, &token_count(9, "2026-10-02T10:00:00Z"));
        age(&day);
        assert_eq!(import_root(&db, &progress, "codex", &root).unwrap(), 1);
        assert_eq!(queued(&db.lock().unwrap()).unwrap(), 2);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn a_file_read_again_from_its_start_never_sends_what_the_hub_may_have_let_go() {
        let root = dir("reread");
        let path = root.join("s1.jsonl");
        let now = now_ms();
        let old = now - 200 * 24 * 3600 * 1000;
        let recent = now - 2 * 24 * 3600 * 1000;
        append(&path, &claude_line("msg_old", 5, &iso(old)));
        append(&path, &claude_line("msg_new", 6, &iso(recent)));
        let db = db();
        assert_eq!(import_file_at(&db, Extract::Claude, &path, None, now).unwrap().events, 2);
        acked(&db, u64::MAX).unwrap();
        // The bytes before the cursor changed: read again from the start.
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text.replace("/w/pill", "/w/pilL") + &claude_line("msg_more", 7, &iso(now))).unwrap();
        let again = import_file_at(&db, Extract::Claude, &path, None, now).unwrap();
        assert!(again.again);
        let keys: Vec<String> = queued_events(&db).into_iter().map(|e| e.key).collect();
        // The old answer the hub's 90 days no longer hold is not sent again;
        // the recent one may be (the hub holds it once), and the new one is.
        assert!(!keys.contains(&"msg:anthropic:msg_old".to_owned()), "{keys:?}");
        assert!(keys.contains(&"msg:anthropic:msg_more".to_owned()), "{keys:?}");
        // A newer extractor (schema) reads it again: the same holds.
        acked(&db, u64::MAX).unwrap();
        db.execute("UPDATE usage_cursor SET schema = 0", []).unwrap();
        import_file_at(&db, Extract::Claude, &path, None, now).unwrap();
        assert!(queued_events(&db).iter().all(|e| e.key != "msg:anthropic:msg_old"));
        // Never sent before, it is sent however old.
        let other = root.join("s2.jsonl");
        append(&other, &claude_line("msg_older", 5, &iso(old)));
        assert_eq!(import_file_at(&db, Extract::Claude, &other, None, now).unwrap().events, 1);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn a_claude_answer_split_across_reads_comes_to_its_whole_sums() {
        let root = dir("split");
        let path = root.join("s1.jsonl");
        append(&path, &claude_line("msg_1", 2, "2026-11-17T10:00:00.000Z"));
        let db = db();
        assert_eq!(import_file(&db, Extract::Claude, &path, None).unwrap().events, 1);
        // Its later blocks come after the first read.
        append(&path, &claude_line("msg_1", 5, "2026-11-17T10:00:00.400Z"));
        append(&path, &claude_line("msg_1", 9, "2026-11-17T10:00:00.900Z"));
        assert_eq!(import_file(&db, Extract::Claude, &path, None).unwrap().events, 1);
        // The same block again (a note the harness wrote twice): nothing new.
        append(&path, &claude_line("msg_1", 9, "2026-11-17T10:00:01.000Z"));
        assert_eq!(import_file(&db, Extract::Claude, &path, None).unwrap().events, 0);
        let events = queued_events(&db);
        assert_eq!(events.len(), 2);
        assert!(events.iter().all(|e| e.key == "msg:anthropic:msg_1"));
        assert_eq!(events[0].tokens.output, 2);
        assert_eq!(events[1].tokens, Tokens { input: 10, output: 9, reasoning: 0, cache_read: 100, cache_write_short: 5, cache_write_long: 15 });
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn a_read_whose_cursor_moved_meanwhile_is_dropped() {
        let root = dir("race");
        let path = root.join("s1.jsonl");
        append(&path, &claude_line("msg_1", 5, "2026-11-17T10:00:00Z"));
        let db = db();
        // Read with no store held; meanwhile another read moved the cursor.
        let scanned = scan_file(Extract::Claude, &path, None, None, now_ms()).unwrap().unwrap();
        assert_eq!(import_file(&db, Extract::Claude, &path, None).unwrap().events, 1);
        assert_eq!(commit_file(&db, scanned).unwrap().events, 0);
        assert_eq!(queued(&db).unwrap(), 1);
        std::fs::remove_dir_all(root).ok();
    }

    /// A session of the fake OpenCode: id, last change, folder, messages.
    type FakeSession = (String, i64, String, Vec<serde_json::Value>);

    /// OpenCode as its CLI shows its sessions: a list, newest change
    /// first, in pages, and each session's export.
    #[derive(Default)]
    struct FakeOpenCode {
        sessions: Mutex<Vec<FakeSession>>,
        failing: Mutex<HashSet<String>>,
        calls: Mutex<Vec<Vec<String>>>,
        page: usize,
        /// The session that started each subagent's, as its export says.
        parents: Mutex<HashMap<String, String>>,
        /// The same, as the list says it (and the export does not).
        listed_parents: Mutex<HashMap<String, String>>,
        /// No page after the first is listed, whatever its cursor.
        pages_fail: AtomicBool,
        /// The list's cursors name the OpenCode that gave them: one given
        /// before an upgrade is no longer good after it.
        epoch: AtomicU64,
    }

    impl FakeOpenCode {
        fn new(page: usize) -> FakeOpenCode {
            FakeOpenCode { page, ..FakeOpenCode::default() }
        }

        fn put(&self, id: &str, updated: i64, messages: Vec<serde_json::Value>) {
            let mut sessions = self.sessions.lock().unwrap();
            sessions.retain(|s| s.0 != id);
            sessions.push((id.to_owned(), updated, "/w/pill".into(), messages));
        }

        fn run(&self, words: &[String]) -> anyhow::Result<Vec<u8>> {
            self.calls.lock().unwrap().push(words.to_vec());
            let mut sessions = self.sessions.lock().unwrap().clone();
            sessions.sort_by(|a, b| (b.1, &b.0).cmp(&(a.1, &a.0)));
            match words.first().map(String::as_str) {
                Some("api") => {
                    let epoch = self.epoch.load(Ordering::Relaxed);
                    // A cursor is the last session of the page before it,
                    // so a session that changes meanwhile moves nothing.
                    let from: usize = match words.iter().find_map(|w| w.strip_prefix("cursor=")) {
                        None => 0,
                        Some(_) if self.pages_fail.load(Ordering::Relaxed) => anyhow::bail!("opencode api session.list failed (exit 1): database is locked"),
                        Some(cursor) => match cursor.splitn(3, ':').collect::<Vec<_>>()[..] {
                            [given, updated, id] if given == epoch.to_string() => {
                                let after = (updated.parse::<i64>().unwrap(), id);
                                sessions.iter().position(|s| (s.1, s.0.as_str()) < after).unwrap_or(sessions.len())
                            }
                            _ => anyhow::bail!("opencode api session.list failed (exit 1): Invalid cursor"),
                        },
                    };
                    let to = (from + self.page).min(sessions.len());
                    let listed_parents = self.listed_parents.lock().unwrap();
                    let data: Vec<serde_json::Value> = sessions[from..to]
                        .iter()
                        .map(|(id, updated, dir, _)| {
                            let mut item = serde_json::json!({ "id": id, "time": { "created": 1, "updated": updated }, "location": { "directory": dir } });
                            if let Some(parent) = listed_parents.get(id) {
                                item["parentID"] = serde_json::json!(parent);
                            }
                            item
                        })
                        .collect();
                    let next = (to < sessions.len()).then(|| format!("{epoch}:{}:{}", sessions[to - 1].1, sessions[to - 1].0));
                    // OpenCode may say something before what it prints.
                    Ok(format!("note\n{}", serde_json::json!({ "data": data, "cursor": { "next": next } })).into_bytes())
                }
                Some("session") => {
                    let id = words.last().unwrap();
                    if self.failing.lock().unwrap().contains(id) {
                        anyhow::bail!("opencode session export failed (exit 1): no such session");
                    }
                    let (_, _, dir, messages) = sessions.iter().find(|s| s.0 == *id).ok_or_else(|| anyhow::anyhow!("gone"))?;
                    let mut info = serde_json::json!({ "id": id, "location": { "directory": dir } });
                    if let Some(parent) = self.parents.lock().unwrap().get(id) {
                        info["parentID"] = serde_json::json!(parent);
                    }
                    Ok(serde_json::to_vec(&serde_json::json!({ "info": info, "messages": messages }))?)
                }
                _ => anyhow::bail!("unknown command {words:?}"),
            }
        }

        fn exports(&self) -> usize {
            self.calls.lock().unwrap().iter().filter(|c| c[0] == "session").count()
        }

        fn exports_of(&self, id: &str) -> usize {
            self.calls.lock().unwrap().iter().filter(|c| c[0] == "session" && c.last().map(String::as_str) == Some(id)).count()
        }
    }

    /// An OpenCode 2 assistant message, finished or not.
    fn oc_answer(id: &str, created: i64, completed: Option<i64>) -> serde_json::Value {
        let mut time = serde_json::json!({ "created": created });
        if let Some(completed) = completed {
            time["completed"] = serde_json::json!(completed);
        }
        serde_json::json!({ "id": id, "type": "assistant", "time": time, "model": { "id": "kimi-k3", "providerID": "my-gateway" },
            "tokens": { "input": 10, "output": 4, "reasoning": 3, "cache": { "read": 50, "write": 2 } } })
    }

    fn oc_import(db: &Mutex<Connection>, fake: &FakeOpenCode, keep: &mut Keep, now: i64) -> usize {
        oc_look(db, fake, &mut |_, event| keep(event), now).events
    }

    fn oc_look(db: &Mutex<Connection>, fake: &FakeOpenCode, keep: &mut OpenCodeKeep, now: i64) -> OpenCodeRead {
        import_opencode_cli(db, &Progress::default(), "person", None, &|words: &[String]| fake.run(words), keep, now).unwrap()
    }

    /// OpenCode's sessions are read through its CLI alone: each finished
    /// answer once, under the key its store gave it before, a session read
    /// again only once it changed, and an answer not yet finished once it
    /// is. A subagent's session is listed and read as any other.
    #[test]
    fn opencode_sessions_are_read_through_its_cli_each_answer_once() {
        let db = Mutex::new(db());
        let fake = FakeOpenCode::new(100);
        let t = 1_794_873_600_000;
        fake.put("ses_a", t + 10, vec![serde_json::json!({ "id": "u1", "type": "user", "time": { "created": t } }), oc_answer("msg_1", t, Some(t + 1000)), oc_answer("msg_2", t + 2000, None)]);
        fake.put("ses_child", t + 20, vec![oc_answer("msg_c", t + 5, Some(t + 900))]);
        assert_eq!(oc_import(&db, &fake, &mut |_| true, t + 60_000), 2);
        let mut events = queued_events(&db.lock().unwrap());
        // Newest change first: the subagent's session, then its parent's.
        events.sort_by(|a, b| a.key.cmp(&b.key));
        let keys: Vec<&str> = events.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, ["imp:opencode:ses_a:msg_1", "imp:opencode:ses_child:msg_c"]);
        let first = &events[0];
        assert_eq!(first.tokens, Tokens { input: 10, output: 7, reasoning: 3, cache_read: 50, cache_write_short: 2, cache_write_long: 0 });
        assert_eq!((first.model.as_deref(), first.provider.as_deref(), first.project.as_deref()), (Some("kimi-k3"), Some("my-gateway"), Some("pill")));
        assert_eq!((first.gen_ms, first.at, first.session.as_deref()), (1000, t + 1000, Some("ses_a")));
        // Nothing changed: the list alone, no session read again.
        let exported = fake.exports();
        assert_eq!(oc_import(&db, &fake, &mut |_| true, t + 61_000), 0);
        assert_eq!(fake.exports(), exported);
        // msg_2 finishes and a third answer comes: only they are read.
        fake.put("ses_a", t + 30, vec![oc_answer("msg_1", t, Some(t + 1000)), oc_answer("msg_2", t + 2000, Some(t + 3000)), oc_answer("msg_3", t + 4000, Some(t + 4500))]);
        assert_eq!(oc_import(&db, &fake, &mut |_| true, t + 62_000), 2);
        let keys: Vec<String> = queued_events(&db.lock().unwrap()).into_iter().map(|e| e.key).collect();
        assert_eq!(&keys[2..], ["imp:opencode:ses_a:msg_2", "imp:opencode:ses_a:msg_3"]);
    }

    /// The list is read page by page, newest first, only down to where the
    /// last look stopped; what `keep` leaves out is passed over for good.
    #[test]
    fn opencode_lists_are_paged_down_to_the_last_look_and_keep_decides() {
        let db = Mutex::new(db());
        let fake = FakeOpenCode::new(2);
        let t = 1_794_873_600_000;
        for n in 0..5 {
            fake.put(&format!("ses_{n}"), t + n, vec![oc_answer(&format!("msg_{n}"), t, Some(t + 100 + n))]);
        }
        let mut keep = |event: &mut ImportedUsage| {
            event.thread = Some("thr_x".into());
            event.key != "imp:opencode:ses_3:msg_3"
        };
        assert_eq!(oc_import(&db, &fake, &mut keep, t + 60_000), 4);
        assert!(queued_events(&db.lock().unwrap()).iter().all(|e| e.thread.as_deref() == Some("thr_x")));
        let lists = |fake: &FakeOpenCode| fake.calls.lock().unwrap().iter().filter(|c| c[0] == "api").count();
        assert_eq!(lists(&fake), 3, "every page, to the end");
        // One more session: the first page reaches the last look.
        fake.put("ses_5", t + 5, vec![oc_answer("msg_5", t, Some(t + 105))]);
        assert_eq!(oc_import(&db, &fake, &mut keep, t + 61_000), 1);
        assert_eq!(lists(&fake), 4);
    }

    /// A store longer than one look's pages: the walk goes on from where it
    /// stopped, every session read once, none older passed over; a session
    /// that changes meanwhile is read by the next walk, and a store that did
    /// not change costs one page.
    #[test]
    fn a_long_opencode_list_is_walked_over_several_looks_and_nothing_is_skipped() {
        let db = Mutex::new(db());
        let fake = FakeOpenCode::new(2);
        let t = 1_794_873_600_000;
        let total = 2 * OPENCODE_PAGES as i64 + 9;
        for n in 0..total {
            fake.put(&format!("ses_{n:03}"), t + n, vec![oc_answer(&format!("msg_{n:03}"), t, Some(t + 100 + n))]);
        }
        let lists = |fake: &FakeOpenCode| fake.calls.lock().unwrap().iter().filter(|c| c[0] == "api").count();
        assert_eq!(oc_import(&db, &fake, &mut |_| true, t + 60_000), 2 * OPENCODE_PAGES, "one look's pages");
        assert_eq!(lists(&fake), OPENCODE_PAGES);
        // A session not read yet changes mid-walk: it goes above the walk's
        // top, is read first, and the rest of the walk goes on without it.
        fake.put("ses_000", t + 1_000, vec![oc_answer("msg_000", t, Some(t + 100)), oc_answer("msg_new", t + 900, Some(t + 950))]);
        assert_eq!(oc_import(&db, &fake, &mut |_| true, t + 61_000), 2 + 8, "the session that changed, then the rest of the walk");
        assert_eq!(oc_import(&db, &fake, &mut |_| true, t + 62_000), 0, "the next walk: the session that changed, already read as it is");
        let keys: HashSet<String> = queued_events(&db.lock().unwrap()).into_iter().map(|e| e.key).collect();
        assert_eq!(keys.len() as i64, total + 1);
        for n in 0..total {
            assert!(keys.contains(&format!("imp:opencode:ses_{n:03}:msg_{n:03}")), "ses_{n:03}");
        }
        let before = lists(&fake);
        assert_eq!(oc_import(&db, &fake, &mut |_| true, t + 63_000), 0);
        assert_eq!(lists(&fake), before + 1, "nothing changed: the first page alone");
    }

    /// A walk down a long list says it is under way, so the next look goes
    /// on with it whether the store changed or not; and while it is, what
    /// changed above where it began is read first, at every look, not when
    /// the walk is done. No session of the walk is lost, and none is
    /// counted twice.
    #[test]
    fn a_walk_under_way_goes_on_and_reads_what_changed_above_it_first() {
        let db = Mutex::new(db());
        let fake = FakeOpenCode::new(2);
        let t = 1_794_873_600_000;
        let total = 5 * OPENCODE_PAGES as i64;
        for n in 0..total {
            fake.put(&format!("ses_{n:03}"), t + n, vec![oc_answer(&format!("msg_{n:03}"), t, Some(t + 100 + n))]);
        }
        let first = oc_look(&db, &fake, &mut |_, _| true, t + 60_000);
        assert_eq!(first, OpenCodeRead { events: 2 * OPENCODE_PAGES, more: true });
        // Used now, while the walk is far from done.
        fake.put("ses_hot", t + 10_000, vec![oc_answer("msg_hot", t + 9_000, Some(t + 9_500))]);
        let second = oc_look(&db, &fake, &mut |_, _| true, t + 61_000);
        assert_eq!(second, OpenCodeRead { events: 1 + 2 * OPENCODE_PAGES, more: true });
        let keys = |db: &Mutex<Connection>| queued_events(&db.lock().unwrap()).into_iter().map(|e| e.key).collect::<Vec<_>>();
        assert!(keys(&db).contains(&"imp:opencode:ses_hot:msg_hot".to_owned()), "read before the walk is done");
        // It answers again: read at the next look too.
        fake.put("ses_hot", t + 11_000, vec![oc_answer("msg_hot", t + 9_000, Some(t + 9_500)), oc_answer("msg_hot2", t + 10_500, Some(t + 10_900))]);
        let mut looks = 0;
        while oc_look(&db, &fake, &mut |_, _| true, t + 62_000).more {
            looks += 1;
            assert!(looks < 10);
        }
        // The next walk finds nothing it has not read.
        assert_eq!(oc_look(&db, &fake, &mut |_, _| true, t + 63_000), OpenCodeRead { events: 0, more: false });
        let keys = keys(&db);
        assert_eq!(keys.len() as i64, total + 2, "every session once, nothing twice");
        assert_eq!(keys.iter().collect::<HashSet<_>>().len(), keys.len());
        for n in 0..total {
            assert!(keys.contains(&format!("imp:opencode:ses_{n:03}:msg_{n:03}")), "ses_{n:03}");
        }
        assert!(keys.contains(&"imp:opencode:ses_hot:msg_hot2".to_owned()));
    }

    /// A session read above a walk under way is not read again while it
    /// does not change: not at the next look, nor by the next walk, which
    /// goes down past it. One that changes again is read once more.
    #[test]
    fn a_session_read_above_a_walk_is_not_read_again_until_it_changes() {
        let db = Mutex::new(db());
        let fake = FakeOpenCode::new(2);
        let t = 1_794_873_600_000;
        let total = 8 * OPENCODE_PAGES as i64;
        for n in 0..total {
            fake.put(&format!("ses_{n:03}"), t + n, vec![oc_answer(&format!("msg_{n:03}"), t, Some(t + 100 + n))]);
        }
        let per_look = 2 * OPENCODE_PAGES;
        assert_eq!(oc_look(&db, &fake, &mut |_, _| true, t + 60_000), OpenCodeRead { events: per_look, more: true });
        assert_eq!(fake.exports(), per_look);
        fake.put("ses_hot", t + 10_000, vec![oc_answer("msg_hot", t + 9_000, Some(t + 9_500))]);
        assert_eq!(oc_look(&db, &fake, &mut |_, _| true, t + 61_000), OpenCodeRead { events: 1 + per_look, more: true });
        assert_eq!(fake.exports(), 2 * per_look + 1);
        // Nothing changed above the walk: the walk alone is read.
        assert_eq!(oc_look(&db, &fake, &mut |_, _| true, t + 62_000), OpenCodeRead { events: per_look, more: true });
        assert_eq!(fake.exports(), 3 * per_look + 1);
        assert_eq!(fake.exports_of("ses_hot"), 1);
        // It changes: read once more, as the walk ends.
        fake.put("ses_hot", t + 11_000, vec![oc_answer("msg_hot", t + 9_000, Some(t + 9_500)), oc_answer("msg_hot2", t + 10_500, Some(t + 10_900))]);
        assert_eq!(oc_look(&db, &fake, &mut |_, _| true, t + 63_000), OpenCodeRead { events: 1 + per_look, more: false });
        assert_eq!(fake.exports_of("ses_hot"), 2);
        // The next walk goes down past it, read as it is: not read again.
        assert_eq!(oc_look(&db, &fake, &mut |_, _| true, t + 64_000), OpenCodeRead { events: 0, more: false });
        assert_eq!(fake.exports_of("ses_hot"), 2);
        assert_eq!(fake.exports(), total as usize + 2);
        let keys: Vec<String> = queued_events(&db.lock().unwrap()).into_iter().map(|e| e.key).collect();
        assert_eq!(keys.len() as i64, total + 2, "every answer once");
        // Changed again: read again, though nothing in it is new.
        fake.put("ses_hot", t + 12_000, vec![oc_answer("msg_hot", t + 9_000, Some(t + 9_500)), oc_answer("msg_hot2", t + 10_500, Some(t + 10_900))]);
        assert_eq!(oc_look(&db, &fake, &mut |_, _| true, t + 65_000), OpenCodeRead { events: 0, more: false });
        assert_eq!(fake.exports_of("ses_hot"), 3);
    }

    /// A walk whose page the list will no longer give (OpenCode upgraded,
    /// its old cursor not good) is tried for a few looks, then goes on from
    /// the first page, passing over what it read: nothing lost, nothing
    /// twice.
    #[test]
    fn a_walk_whose_page_will_not_be_listed_goes_on_from_the_first_page() {
        let db = Mutex::new(db());
        let fake = FakeOpenCode::new(2);
        let t = 1_794_873_600_000;
        let total = 2 * OPENCODE_PAGES as i64 + 9;
        for n in 0..total {
            fake.put(&format!("ses_{n:03}"), t + n, vec![oc_answer(&format!("msg_{n:03}"), t, Some(t + 100 + n))]);
        }
        assert!(oc_look(&db, &fake, &mut |_, _| true, t + 60_000).more);
        fake.epoch.store(1, Ordering::Relaxed);
        for _ in 1..OPENCODE_TRIES {
            let look = import_opencode_cli(&db, &Progress::default(), "person", None, &|w: &[String]| fake.run(w), &mut |_, _| true, t + 61_000);
            assert!(look.unwrap_err().to_string().contains("Invalid cursor"));
        }
        let mut looks = 0;
        while oc_look(&db, &fake, &mut |_, _| true, t + 62_000).more {
            looks += 1;
            assert!(looks < 10);
        }
        let keys: Vec<String> = queued_events(&db.lock().unwrap()).into_iter().map(|e| e.key).collect();
        assert_eq!(keys.len() as i64, total, "every session once, nothing twice");
        for n in 0..total {
            assert!(keys.contains(&format!("imp:opencode:ses_{n:03}:msg_{n:03}")), "ses_{n:03}");
        }
        assert_eq!(fake.exports() as i64, total, "what it read before is not read again");
    }

    /// A walk whose page is not listed even when it goes on from the first
    /// page goes on from it once, then waits for the store to change: it
    /// does not say it is under way at every look.
    #[test]
    fn a_walk_whose_page_is_never_listed_waits_for_its_store_to_change() {
        let db = Mutex::new(db());
        let fake = FakeOpenCode::new(2);
        let t = 1_794_873_600_000;
        for n in 0..2 * OPENCODE_PAGES as i64 + 9 {
            fake.put(&format!("ses_{n:03}"), t + n, vec![oc_answer(&format!("msg_{n:03}"), t, Some(t + 100 + n))]);
        }
        assert!(oc_look(&db, &fake, &mut |_, _| true, t + 60_000).more);
        fake.pages_fail.store(true, Ordering::Relaxed);
        let look = || import_opencode_cli(&db, &Progress::default(), "person", None, &|w: &[String]| fake.run(w), &mut |_, _| true, t + 61_000);
        let firsts = |fake: &FakeOpenCode| fake.calls.lock().unwrap().iter().filter(|c| c[0] == "api" && !c.iter().any(|w| w.starts_with("cursor="))).count();
        // Its page, a few looks; then from the first page (in the same look
        // as the last), its page a few looks again.
        for _ in 0..2 * OPENCODE_TRIES - 2 {
            assert!(look().unwrap_err().to_string().contains("database is locked"));
        }
        let before = firsts(&fake);
        assert_eq!(look().unwrap(), OpenCodeRead { events: 0, more: false });
        assert_eq!(firsts(&fake), before + 1, "the fresh sessions' first page alone: not from the first page again");
        // At each change of its store: its page a few looks, no more.
        for _ in 1..OPENCODE_TRIES {
            assert!(look().is_err());
        }
        assert_eq!(look().unwrap(), OpenCodeRead { events: 0, more: false });
        // Listed again: it goes on, and is done.
        fake.pages_fail.store(false, Ordering::Relaxed);
        let mut looks = 0;
        while look().unwrap().more {
            looks += 1;
            assert!(looks < 10);
        }
        assert_eq!(queued_events(&db.lock().unwrap()).len(), 2 * OPENCODE_PAGES + 9);
        assert_eq!(fake.exports(), 2 * OPENCODE_PAGES + 9);
    }

    /// The node's own OpenCode runs keep their sessions in the person's
    /// store too, and theirs are counted already (from the run's events, or
    /// by the gateway): an OpenCode source passes them over. A subagent's
    /// session goes with its run: passed over under one through the
    /// gateway, counted, with the thread and account, under one straight
    /// to its provider. The person's own sessions are read as ever.
    #[test]
    fn the_nodes_own_opencode_sessions_are_passed_over_by_an_opencode_source() {
        let folder = dir("opencode-own");
        let store = crate::store::Store::open(&folder.join("node.sqlite3")).unwrap();
        let t = 1_794_873_600_000;
        store.note_run_mode("opencode", Some("thr_own"), t, false, Some("Kimi")).unwrap();
        store.note_run_session("opencode", "ses_own", "thr_own", t).unwrap();
        store.note_run_mode("opencode", Some("thr_gw"), t, true, None).unwrap();
        store.note_run_session("opencode", "ses_gw", "thr_gw", t).unwrap();
        let db = Mutex::new(db());
        let fake = FakeOpenCode::new(100);
        for (n, id) in ["ses_own", "ses_gw", "ses_own_child", "ses_gw_child", "ses_person", "ses_person_child"].into_iter().enumerate() {
            fake.put(id, t + 10 + n as i64, vec![oc_answer(&format!("msg_{id}"), t + 1, Some(t + 100))]);
        }
        // The list may name a subagent's parent where its export does not.
        fake.listed_parents.lock().unwrap().insert("ses_own_child".into(), "ses_own".into());
        let mut parents = fake.parents.lock().unwrap();
        parents.insert("ses_gw_child".into(), "ses_gw".into());
        parents.insert("ses_person_child".into(), "ses_person".into());
        drop(parents);
        let mut keep = crate::run_usage::opencode_keep(&store).unwrap();
        assert_eq!(oc_look(&db, &fake, &mut keep, t + 60_000).events, 3);
        let mut got: Vec<(String, Option<String>, Option<String>)> = queued_events(&db.lock().unwrap()).into_iter().map(|e| (e.session.unwrap(), e.thread, e.account)).collect();
        got.sort();
        assert_eq!(
            got,
            [
                ("ses_own_child".to_owned(), Some("thr_own".to_owned()), Some("Kimi".to_owned())),
                ("ses_person".to_owned(), None, None),
                ("ses_person_child".to_owned(), None, None),
            ]
        );
        std::fs::remove_dir_all(folder).ok();
    }

    /// A session that will not be read is tried again for a few looks, the
    /// walk waiting on it, then passed over until it changes again.
    #[test]
    fn an_opencode_session_that_will_not_be_read_is_passed_over_after_a_few_tries() {
        let db = Mutex::new(db());
        let fake = FakeOpenCode::new(100);
        let t = 1_794_873_600_000;
        fake.put("ses_bad", t + 1, vec![oc_answer("msg_b", t, Some(t + 100))]);
        fake.put("ses_ok", t + 2, vec![oc_answer("msg_o", t, Some(t + 100))]);
        fake.failing.lock().unwrap().insert("ses_bad".into());
        // Newest first: the one that reads is read at once.
        assert_eq!(oc_import(&db, &fake, &mut |_| true, t + 60_000), 1);
        assert_eq!(queued_events(&db.lock().unwrap())[0].key, "imp:opencode:ses_ok:msg_o");
        let exports = |fake: &FakeOpenCode, id: &str| fake.calls.lock().unwrap().iter().filter(|c| c[0] == "session" && c.last().map(String::as_str) == Some(id)).count();
        for _ in 1..OPENCODE_TRIES {
            assert_eq!(oc_import(&db, &fake, &mut |_| true, t + 60_000), 0);
        }
        assert_eq!(exports(&fake, "ses_ok"), 1, "not read again");
        assert_eq!(exports(&fake, "ses_bad"), OPENCODE_TRIES as usize);
        // Passed over: the walk is done, and it is not tried again.
        assert_eq!(oc_import(&db, &fake, &mut |_| true, t + 60_000), 0);
        assert_eq!(exports(&fake, "ses_bad"), OPENCODE_TRIES as usize);
        // It changes and can be read now: its answer comes.
        fake.failing.lock().unwrap().clear();
        fake.put("ses_bad", t + 3, vec![oc_answer("msg_b", t, Some(t + 100))]);
        assert_eq!(oc_import(&db, &fake, &mut |_| true, t + 61_000), 1);
    }

    /// A store the SQLite reader read before: the first look through the
    /// CLI leaves out what the hub may no longer hold. OpenCode 1's export
    /// (`{info, parts}`) is read too.
    #[test]
    fn the_first_cli_look_at_a_store_read_before_sends_nothing_the_hub_let_go() {
        let db = Mutex::new(db());
        let store = PathBuf::from("/nowhere/opencode/opencode.db");
        db.lock().unwrap().execute("INSERT INTO usage_store (path, last_rowid, size, mtime_ns) VALUES (?1, 9, 1, 1)", [store.to_string_lossy()]).unwrap();
        let fake = FakeOpenCode::new(100);
        let now = 1_800_000_000_000;
        let old = now - RESEND_MS - 1;
        let one = |id: &str, at: i64| serde_json::json!({ "info": { "id": id, "role": "assistant", "modelID": "m", "providerID": "p", "time": { "created": at, "completed": at }, "tokens": { "input": 1, "output": 1 } }, "parts": [] });
        fake.put("ses_1", now - 10, vec![one("msg_old", old), one("msg_new", now - 1000)]);
        assert_eq!(import_opencode_cli(&db, &Progress::default(), "person", Some(&store), &|w: &[String]| fake.run(w), &mut |_, _| true, now).unwrap().events, 1);
        let event = queued_events(&db.lock().unwrap()).pop().unwrap();
        assert_eq!((event.key.as_str(), event.project.as_deref()), ("imp:opencode:ses_1:msg_new", Some("pill")));
    }

    /// OpenCode's command not answering in time, or failing, is an error
    /// with what it said; its output is read whole.
    #[cfg(unix)]
    #[test]
    fn opencode_commands_are_run_with_their_words_and_their_failures_said() {
        let dir = dir("opencode-run");
        let script = dir.join("opencode");
        crate::test_files::write_executable(&script, "#!/bin/sh\nif [ \"$1\" = fail ]; then echo 'no such session' >&2; exit 3; fi\necho \"$XDG_DATA_HOME $*\"\n");
        let env = vec![("XDG_DATA_HOME".to_owned(), Some("/data/home".to_owned()))];
        let out = run_opencode(&script, &env, &dir, &["session".into(), "export".into(), "ses_1".into()]).unwrap();
        assert_eq!(String::from_utf8(out).unwrap().trim(), "/data/home session export ses_1");
        let err = run_opencode(&script, &env, &dir, &["fail".into()]).unwrap_err().to_string();
        assert!(err.contains("no such session"), "{err}");
        assert_eq!(opencode_store_in(&env), PathBuf::from("/data/home/opencode/opencode.db"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn an_opencode_command_that_is_late_ends_with_all_it_started() {
        use crate::host_probes::{Probes, test_hang};
        let dir = test_hang::dir("usage-late");
        let tool = test_hang::hangs(&dir, "");
        let err = run_opencode_within(&Probes::new(false), &tool, &[], &dir, &["api".into()], test_hang::STARTS_WITHIN).unwrap_err();
        assert_eq!(err.to_string(), "opencode api did not finish in 3 s");
        test_hang::all_ended(&dir);
        std::fs::remove_dir_all(dir).ok();
    }

    /// A stop ends OpenCode's command under way with all it started, long
    /// before its wait is over.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stop_ends_an_opencode_command_under_way_with_all_it_started() {
        use crate::host_probes::{Probes, test_hang};
        let dir = test_hang::dir("usage-stop");
        let tool = test_hang::hangs(&dir, "");
        let probes = Arc::new(Probes::new(false));
        let run = tokio::task::spawn_blocking({
            let (probes, dir) = (probes.clone(), dir.clone());
            move || run_opencode_within(&probes, &tool, &[], &dir, &["api".into()], OPENCODE_WAIT)
        });
        test_hang::started(&dir);
        tokio::time::timeout(test_hang::STOPS_WITHIN, probes.stop_all()).await.expect("the stop ends");
        test_hang::all_ended(&dir);
        assert!(run.await.unwrap().unwrap_err().is::<Stopped>());
        std::fs::remove_dir_all(dir).ok();
    }

    /// Stops of the node, however many, count against no session and no
    /// page of a walk: each is read once the node runs on.
    #[test]
    fn a_stop_is_no_failed_try_of_an_opencode_session() {
        let db = Mutex::new(db());
        let fake = FakeOpenCode::new(100);
        let now = 1_800_000_000_000;
        fake.put("ses_1", now - 10, vec![serde_json::json!({ "info": { "id": "msg_1", "role": "assistant", "modelID": "m", "providerID": "p", "time": { "created": now - 1000, "completed": now - 1000 }, "tokens": { "input": 1, "output": 1 } }, "parts": [] })]);
        for _ in 0..OPENCODE_TRIES + 1 {
            let cut = |words: &[String]| if words.iter().any(|word| word == "export") { Err(Stopped.into()) } else { fake.run(words) };
            let err = import_opencode_cli(&db, &Progress::default(), "person", None, &cut, &mut |_, _| true, now).unwrap_err();
            assert!(err.is::<Stopped>(), "{err}");
        }
        let read = import_opencode_cli(&db, &Progress::default(), "person", None, &|words: &[String]| fake.run(words), &mut |_, _| true, now).unwrap();
        assert_eq!(read, OpenCodeRead { events: 1, more: false });
    }

    /// Where looks are skipped the person's OpenCode is never polled; else
    /// it is, for as long as the node runs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn opencode_is_polled_unless_looks_are_skipped() {
        for skipped in [true, false] {
            let place = crate::node::test_node::Place::new("opencode-skipped");
            let mut node = place.node().await;
            Arc::get_mut(&mut node).expect("held here alone").sessions.set_probes(Arc::new(crate::host_probes::Probes::new(skipped)));
            let ended = tokio::time::timeout(Duration::from_secs(1), poll_opencode(node.clone())).await.is_ok();
            assert_eq!(ended, skipped);
            node.engine.shutdown().await;
        }
    }

    #[test]
    fn the_queue_lets_go_of_what_the_hub_holds() {
        let root = dir("queue");
        let path = root.join("s1.jsonl");
        append(&path, &claude_line("msg_1", 5, "2026-11-17T10:00:00Z"));
        append(&path, &claude_line("msg_2", 5, "2026-11-17T10:01:00Z"));
        let db = db();
        import_file(&db, Extract::Claude, &path, None).unwrap();
        let (upto, events) = batch_after(&db, 0).unwrap().unwrap();
        assert_eq!(events.len(), 2);
        assert!(batch_after(&db, upto).unwrap().is_none());
        acked(&db, upto).unwrap();
        assert!(batch_after(&db, 0).unwrap().is_none());
        std::fs::remove_dir_all(root).ok();
    }

    fn sessions(name: &str) -> (PathBuf, Arc<crate::sessions::Sessions>) {
        let root = dir(name);
        let sessions = Arc::new(crate::sessions::Sessions::open(&root).unwrap());
        (root, sessions)
    }

    fn queue_some(sessions: &crate::sessions::Sessions, root: &Path, name: &str, answers: usize) {
        let path = root.join(format!("{name}.jsonl"));
        for n in 0..answers {
            append(&path, &claude_line(&format!("{name}_{n}"), 5, "2026-11-17T10:00:00Z"));
        }
        import_file_at(&sessions.db(), Extract::Claude, &path, None, NOW).unwrap();
    }

    #[test]
    fn a_queue_made_again_is_never_let_go_of_on_the_word_of_the_one_before() {
        let (root, first) = sessions("epoch");
        let old_epoch = first.usage_sender.epoch.clone();
        assert!(!old_epoch.is_empty());
        queue_some(&first, &root, "a", 3);
        drop(first);
        // The node's store is wiped: a new queue, numbered from one again.
        for name in ["sessions.sqlite3", "sessions.sqlite3-wal", "sessions.sqlite3-shm"] {
            let _ = std::fs::remove_file(root.join(name));
        }
        let again = crate::sessions::Sessions::open(&root).unwrap();
        assert_ne!(again.usage_sender.epoch, old_epoch);
        queue_some(&again, &root, "b", 2);
        // The hub still holds 500 of the old queue: nothing new goes.
        assert_eq!(welcomed(&again, 500, &old_epoch), 0);
        assert_eq!(queued(&again.db()).unwrap(), 2);
        assert!(!take_ack_in(&again, 500, &old_epoch));
        // Of this queue's epoch, but past what was sent: not this queue's.
        assert!(!take_ack_in(&again, 500, &again.usage_sender.epoch));
        assert_eq!(queued(&again.db()).unwrap(), 2);
        // What was sent, acknowledged in this epoch, is let go.
        again.usage_sender.sent.store(2, Ordering::Release);
        assert!(take_ack_in(&again, 2, &again.usage_sender.epoch.clone()));
        assert_eq!(queued(&again.db()).unwrap(), 0);
        // A welcome in this epoch lets go of what it holds.
        queue_some(&again, &root, "c", 1);
        assert_eq!(welcomed(&again, 3, &again.usage_sender.epoch.clone()), 3);
        assert_eq!(queued(&again.db()).unwrap(), 0);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn a_full_queue_stops_reading_and_loses_nothing() {
        let root = dir("full");
        for name in ["s1", "s2", "s3"] {
            append(&root.join(format!("{name}.jsonl")), &claude_line(&format!("{name}_msg"), 5, "2026-11-17T10:00:00Z"));
        }
        let db = Mutex::new(db());
        let progress = Progress::default();
        // Room for one: one file is read, the others keep their cursors.
        assert_eq!(import_root_most(&db, &progress, "claude-code", &root, 1).unwrap(), 1);
        assert!(progress.paused.load(Ordering::Acquire));
        let cursors: i64 = db.lock().unwrap().query_row("SELECT COUNT(*) FROM usage_cursor", [], |r| r.get(0)).unwrap();
        assert_eq!(cursors, 1);
        assert_eq!(import_root_most(&db, &progress, "claude-code", &root, 1).unwrap(), 0);
        // The hub took it: reading goes on where it stopped.
        acked(&db.lock().unwrap(), u64::MAX).unwrap();
        assert_eq!(import_root_most(&db, &progress, "claude-code", &root, 1).unwrap(), 1);
        acked(&db.lock().unwrap(), u64::MAX).unwrap();
        assert_eq!(import_root_most(&db, &progress, "claude-code", &root, 10).unwrap(), 1);
        assert_eq!(import_root_most(&db, &progress, "claude-code", &root, 10).unwrap(), 0);
        std::fs::remove_dir_all(root).ok();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_batch_the_hub_never_takes_is_set_aside_and_the_rest_go_on() {
        let (root, sessions) = sessions("dead");
        queue_some(&sessions, &root, "a", 3);
        let epoch = sessions.usage_sender.epoch.clone();
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        let pace = SendPace { ack_wait: Duration::from_millis(30), unanswered_most: 2, look_again: Duration::from_millis(20) };
        let sending = {
            let (sessions, epoch) = (sessions.clone(), epoch.clone());
            tokio::spawn(async move { send_queue(&sessions, 0, &epoch, tx, pace).await })
        };
        // Sent, never answered, sent again, then set aside.
        for _ in 0..2 {
            let NodeFrame::Usage(frame) = recv(&mut rx).await else { panic!("not usage") };
            assert_eq!((frame.upto, frame.events.len(), frame.epoch.as_str()), (3, 3, epoch.as_str()));
        }
        let start = std::time::Instant::now();
        while queued(&sessions.db()).unwrap() != 0 {
            assert!(start.elapsed() < Duration::from_secs(10), "the batch was not set aside");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let dead: i64 = sessions.db().query_row("SELECT COUNT(*) FROM usage_dead", [], |r| r.get(0)).unwrap();
        assert_eq!(dead, 3);
        // What comes after it goes, and is taken.
        queue_some(&sessions, &root, "b", 1);
        sessions.usage_progress.changed.notify_one();
        let frame = loop {
            if let NodeFrame::Usage(frame) = recv(&mut rx).await
                && !frame.events.is_empty()
            {
                break frame;
            }
        };
        assert_eq!((frame.upto, frame.events.len()), (4, 1));
        assert!(take_ack_in(&sessions, 4, &epoch));
        assert_eq!(queued(&sessions.db()).unwrap(), 0);
        sending.abort();
        std::fs::remove_dir_all(root).ok();
    }

    /// A link made again with the queue empty and an import under way says
    /// only how the import stands, at what the hub holds: the hub's answer
    /// to it is this queue's, and taken. One past it, or of another epoch,
    /// still is not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_hubs_answer_to_progress_alone_on_a_new_link_is_taken() {
        let (root, sessions) = sessions("progress-ack");
        queue_some(&sessions, &root, "a", 3);
        let epoch = sessions.usage_sender.epoch.clone();
        // The link before was acknowledged up to 3: nothing is left to send.
        acked(&sessions.db(), 3).unwrap();
        assert!(batch_after(&sessions.db(), 3).unwrap().is_none());
        sessions.usage_progress.begin("claude-code", 10);
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        let pace = SendPace { ack_wait: Duration::from_millis(30), unanswered_most: 2, look_again: Duration::from_millis(20) };
        let sending = {
            let (sessions, epoch) = (sessions.clone(), epoch.clone());
            tokio::spawn(async move { send_queue(&sessions, 3, &epoch, tx, pace).await })
        };
        let NodeFrame::Usage(frame) = recv(&mut rx).await else { panic!("not usage") };
        assert_eq!((frame.upto, frame.events.len(), frame.epoch.as_str(), frame.progress.len()), (3, 0, epoch.as_str(), 1));
        // Another epoch, or past what this link said: not this queue's.
        assert!(!take_ack_in(&sessions, 3, "another-epoch"));
        assert!(!take_ack_in(&sessions, 4, &epoch));
        // The hub holds 3 of this epoch, and says so.
        assert!(take_ack_in(&sessions, 3, &epoch));
        assert_eq!(sessions.usage_sender.acked.load(Ordering::Acquire), 3);
        sending.abort();
        std::fs::remove_dir_all(root).ok();
    }

    /// A batch set aside on one link, then a new link the hub welcomes
    /// holding none of it, with an import under way: progress alone goes,
    /// past what was set aside, and the hub's answer to it is taken, so
    /// what the hub holds goes up from nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_hubs_answer_to_progress_past_a_batch_set_aside_is_taken() {
        let (root, sessions) = sessions("progress-skipped");
        queue_some(&sessions, &root, "a", 3);
        let epoch = sessions.usage_sender.epoch.clone();
        let pace = SendPace { ack_wait: Duration::from_millis(30), unanswered_most: 2, look_again: Duration::from_millis(20) };
        // The first link: the batch is never answered, and is set aside.
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        let first = {
            let (sessions, epoch) = (sessions.clone(), epoch.clone());
            tokio::spawn(async move { send_queue(&sessions, 0, &epoch, tx, pace).await })
        };
        for _ in 0..2 {
            let NodeFrame::Usage(frame) = recv(&mut rx).await else { panic!("not usage") };
            assert_eq!((frame.upto, frame.events.len()), (3, 3));
        }
        let start = std::time::Instant::now();
        while queued(&sessions.db()).unwrap() != 0 || sessions.usage_sender.skipped.load(Ordering::Acquire) != 3 {
            assert!(start.elapsed() < Duration::from_secs(10), "the batch was not set aside");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        first.abort();
        let _ = first.await;
        // A new link: the hub holds nothing of this queue; an import is under way.
        sessions.usage_progress.begin("claude-code", 10);
        let (tx, mut rx) = tokio::sync::mpsc::channel(16);
        let second = {
            let (sessions, epoch) = (sessions.clone(), epoch.clone());
            tokio::spawn(async move { send_queue(&sessions, 0, &epoch, tx, pace).await })
        };
        let NodeFrame::Usage(frame) = recv(&mut rx).await else { panic!("not usage") };
        assert_eq!((frame.upto, frame.events.len(), frame.epoch.as_str(), frame.progress.len()), (3, 0, epoch.as_str(), 1));
        assert_eq!(sessions.usage_sender.acked.load(Ordering::Acquire), 0);
        assert!(!take_ack_in(&sessions, 4, &epoch));
        // The hub now holds 3 of this epoch, and says so.
        assert!(take_ack_in(&sessions, 3, &epoch));
        assert_eq!(sessions.usage_sender.acked.load(Ordering::Acquire), 3);
        second.abort();
        std::fs::remove_dir_all(root).ok();
    }

    async fn recv(rx: &mut tokio::sync::mpsc::Receiver<NodeFrame>) -> NodeFrame {
        tokio::time::timeout(Duration::from_secs(10), rx.recv()).await.expect("a frame in time").expect("the sender is there")
    }
}
