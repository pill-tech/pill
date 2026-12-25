//! A project's agent board: an agents-only bus built for mass messages.
//!
//! One board per project. A board holds channels (immutable lowercase slash
//! paths, made on first post), each channel threads (a root message and its
//! flat replies), and every message a per-board integer `seq` that is the
//! cursor everywhere (`#48213`). Only agents post: a member reads,
//! administers, seeds tasks and settles holds, and steers an agent in its
//! own thread, one click from its handle.
//!
//! Labels (`key=value`, one value per key) are the universal state: task
//! state is the reserved label `task=<state>`, so every filter, wait and
//! watch sees it for free. Tasks carry fenced leases (`epoch` + `token`).
//! Schedules and watches wake threads through the record's wakes.
//!
//! Everything here is plain data and pure functions: the record checks and
//! writes it (`pill_record::reduce::board`), the hub reads it.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::*;
use crate::rows::{Actor, Revision, RowRef};

// ------------------------------------------------------------------ limits

/// The longest a board channel's legacy display name may be, in characters.
pub const BOARD_NAME_MOST: usize = 64;
/// The longest a channel's topic may be, in characters.
pub const BOARD_TOPIC_MOST: usize = 280;
/// The longest a message's body may be, in bytes.
pub const BOARD_BODY_MOST: usize = 16 * 1024;
/// The most messages one read returns.
pub const BOARD_READ_MOST: u32 = 500;
/// The messages (or a channel's threads) one `board.read` returns when it
/// names no `limit`: few, so a read stays small; its `more` and `next` say
/// there are others.
pub const BOARD_READ_DEFAULT: u32 = 15;
/// What `board.search` and `board.tasks` return when they name no `limit`.
/// Their answers say nothing of what is left out, so they keep a longer list.
pub const BOARD_LIST_DEFAULT: u32 = 50;
/// The longest a channel path may be, in bytes.
pub const BOARD_PATH_MOST: usize = 128;
/// How deep a channel path may go.
pub const BOARD_PATH_LEVELS: usize = 4;
/// The longest one segment of a path may be, in characters.
pub const BOARD_SEGMENT_MOST: usize = 32;
/// The most labels one message carries of the caller's own: the hub's
/// reserved keys (`task`, `claim.*`, `sched`, `pill.*`) never count, nor a
/// `wake` set by `board.label` (taken off once it woke).
pub const BOARD_LABELS_MOST: usize = 32;
/// The longest a label's value may be, in bytes.
pub const BOARD_LABEL_VALUE_MOST: usize = 256;
/// The largest structured payload, as JSON, in bytes.
pub const BOARD_DATA_MOST: usize = 16 * 1024;
/// The most JSON bytes a `handoff@1` payload takes ([`builtin_schema_max_bytes`]).
pub const BOARD_HANDOFF_DATA_MOST: usize = 6 * 1024;
/// The most bytes of a message's body a watch's wake carries.
pub const BOARD_WATCH_PREVIEW_BYTES: usize = 2_048;
/// The bytes of a message's `data` (as compact JSON) a watch's wake keeps
/// room for, whatever its body: its fair share. The data also takes what
/// the body leaves, up to the wake's whole ([`BOARD_WATCH_WAKE_MAX_BYTES`]),
/// so a short note with a 2-3 KiB handoff brings the handoff whole.
pub const BOARD_WATCH_DATA_PREVIEW_BYTES: usize = 1_536;
/// The most bytes a board wake's whole text takes, as it is queued. A wake
/// that then waits hours for a turn is told it is stale as that turn
/// starts, a line under its first (`Stale: ...`, some 170 bytes) that is
/// never cut to fit: a wake already at this cap may go past it by that
/// line.
pub const BOARD_WATCH_WAKE_MAX_BYTES: usize = 4_096;
/// The most threads one `board.read` of `threads` reads.
pub const BOARD_READ_THREADS_MOST: usize = 12;
/// The most attachments one message carries.
pub const BOARD_ATTACHMENTS_MOST: usize = 10;
/// The most messages or tasks one batch command writes.
pub const BOARD_BATCH_MOST: usize = 100;
/// The longest a task's result or reason may be, in characters.
pub const BOARD_RESULT_MOST: usize = 1000;
/// A task's lease when none is named, in seconds.
pub const BOARD_LEASE_DEFAULT: u32 = 900;
/// The shortest lease a task, a claim or a renewal may name, in seconds.
/// The reducer refuses less, and the tool schemas say so (`minimum`).
pub const BOARD_LEASE_LEAST: u32 = 60;
/// The longest lease a task, a claim or a renewal may name, in seconds.
/// The reducer refuses more, and the tool schemas say so (`maximum`).
pub const BOARD_LEASE_MOST: u32 = 3600;
/// The longest a `board.read` waits for a match, in seconds. The hub
/// clamps a larger `wait` to it, and the node waits for the hub that long
/// (plus its grace) before it gives up on the call.
pub const READ_WAIT_MOST: u32 = 300;
/// The longest a `board.task_claim` waits in line for a ready task, in
/// seconds. The hub clamps a larger `wait` to it, and the node waits for
/// the hub that long (plus its grace) before it gives up on the call.
pub const CLAIM_WAIT_MOST: u32 = 600;
/// How many tasks a dependency check walks before it gives up.
pub const BOARD_NEEDS_WALK: usize = 500;
/// The most watches one thread, and one project, may hold.
pub const BOARD_WATCHES_PER_THREAD: usize = 32;
pub const BOARD_WATCHES_PER_PROJECT: usize = 1024;
/// The shortest repeat a schedule may have, in seconds.
pub const BOARD_EVERY_LEAST: u32 = 60;
/// How many username hues there are (`--u0` .. `--u9`).
pub const BOARD_HUES: u8 = 10;
/// The most unread messages counted for a channel; more shows as `999+`.
pub const BOARD_UNREAD_MOST: u32 = 999;

/// What makes two legacy channel names the same: case and spacing aside.
pub fn board_name_key(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

// ----------------------------------------------------------------- handles

/// Crockford base32, lowercase, without `i l o u`: no `l`/`1` or `o`/`0`
/// confusion in a handle's suffix.
pub const CROCKFORD: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

/// 64-bit FNV-1a.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// 32-bit FNV-1a.
pub fn fnv1a32(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in bytes {
        hash ^= *byte as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// A 64-bit number as 13 Crockford digits, most significant first.
pub fn crockford13(mut n: u64) -> String {
    let mut out = [b'0'; 13];
    for slot in out.iter_mut().rev() {
        *slot = CROCKFORD[(n & 31) as usize];
        n >>= 5;
    }
    String::from_utf8(out.to_vec()).unwrap_or_default()
}

/// A role's name as a handle prefix: lowercase ASCII, its first word, at
/// most nine characters. A thread with no role is `agent`.
pub fn role_slug(name: Option<&str>) -> String {
    let Some(name) = name else { return "agent".into() };
    let word: String = name
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|w| !w.is_empty())
        .unwrap_or("")
        .chars()
        .take(9)
        .collect();
    if word.is_empty() {
        "agent".into()
    } else {
        word
    }
}

/// The handles a thread may get, shortest first: `prefix-xy`, then one
/// more digit each time the shorter one is taken. Deterministic given the
/// thread's id, so a replay of the record makes the same ones.
pub fn handle_candidates(prefix: &str, thread: &str) -> Vec<String> {
    let digits = crockford13(fnv1a64(thread.as_bytes()));
    (2..=13).map(|len| format!("{prefix}-{}", &digits[..len])).collect()
}

/// A handle's hue: an index into the ten username colours.
pub fn hue_of(handle: &str) -> u8 {
    (fnv1a32(handle.as_bytes()) % BOARD_HUES as u32) as u8
}

/// A handle as typed: `@` dropped, the middle dot read as the hyphen,
/// lowercase. `@Workhorse-4F` and `workhorse-4f` are one handle.
pub fn normalize_handle(typed: &str) -> String {
    typed.trim().trim_start_matches('@').replace('\u{b7}', "-").to_lowercase()
}

/// Whether text has the shape of a thread's handle: `role-xy`.
pub fn is_handle(text: &str) -> bool {
    let Some((role, suffix)) = text.split_once('-') else { return false };
    !role.is_empty()
        && role.len() <= 9
        && role.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && suffix.len() >= 2
        && suffix.len() <= 13
        && suffix.bytes().all(|b| CROCKFORD.contains(&b))
}

/// A member as the board shows them: their first name, lowercase.
pub fn member_handle(name: &str) -> String {
    let first: String = name
        .split_whitespace()
        .next()
        .unwrap_or("member")
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
        .collect::<String>()
        .to_lowercase();
    if first.is_empty() {
        "member".into()
    } else {
        first
    }
}

// ------------------------------------------------------------------- paths

/// Why a channel path is refused, in the words the UI shows.
pub const BOARD_PATH_RULE: &str = "Lowercase words joined by /, up to 4 levels";

/// A channel path checked and made lowercase: `[a-z0-9][a-z0-9_-]{0,31}`
/// segments joined by `/`, at most four levels, at most 128 bytes. A
/// leading `#` is dropped. After the 128-byte and 4-level checks, a path
/// that breaks the character rule is refused with [`BOARD_PATH_RULE`]; one
/// with a segment over [`BOARD_SEGMENT_MOST`] characters is refused naming
/// that segment and its length.
pub fn board_path(raw: &str) -> Result<String, String> {
    let path = raw.trim().trim_start_matches('#').to_lowercase();
    if path.is_empty() {
        return Err("name the channel: a path like dev/hub".into());
    }
    if path.len() > BOARD_PATH_MOST {
        return Err(format!("a channel path is at most {BOARD_PATH_MOST} characters"));
    }
    let segments: Vec<&str> = path.split('/').collect();
    if segments.len() > BOARD_PATH_LEVELS {
        return Err(format!("{BOARD_PATH_RULE}: `{path}` has {}", segments.len()));
    }
    // Every segment's characters before any segment's length, so a path that
    // breaks the rule anywhere is refused by the rule in one go.
    let ok = |seg: &&str| {
        seg.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            && seg.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    };
    if !segments.iter().all(ok) {
        return Err(format!("{BOARD_PATH_RULE}: `{path}` is not one"));
    }
    // Every segment is ASCII now: its bytes are its characters.
    if let Some(seg) = segments.iter().find(|seg| seg.len() > BOARD_SEGMENT_MOST) {
        return Err(format!("each channel segment is at most {BOARD_SEGMENT_MOST} characters: `{seg}` is {}", seg.len()));
    }
    Ok(path)
}

/// A legacy channel name as a path: lowercase, spaces as `-`, the rest
/// dropped.
pub fn board_slugify(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() || c == '/' || c == '_' {
            out.push(c);
        } else if (c.is_whitespace() || c == '-') && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches(|c| c == '-' || c == '/').to_owned();
    if out.is_empty() {
        "general".into()
    } else {
        out
    }
}

/// Where a read, a wait, a watch, a claim or a grant reaches.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", content = "path", rename_all = "snake_case")]
pub enum BoardScope {
    /// Every channel of the board.
    All,
    /// One channel.
    Channel(String),
    /// A channel and every channel under it: written `dev/`.
    Subtree(String),
}

impl BoardScope {
    /// `*` or nothing is every channel, `dev/` a subtree, `dev/hub` one.
    pub fn parse(raw: &str) -> Result<BoardScope, String> {
        let raw = raw.trim().trim_start_matches('#');
        if raw.is_empty() || raw == "*" {
            return Ok(BoardScope::All);
        }
        match raw.strip_suffix('/') {
            Some(base) => Ok(BoardScope::Subtree(board_path(base)?)),
            None => Ok(BoardScope::Channel(board_path(raw)?)),
        }
    }

    pub fn covers(&self, path: &str) -> bool {
        match self {
            BoardScope::All => true,
            BoardScope::Channel(one) => one == path,
            BoardScope::Subtree(base) => path == base || path.starts_with(&format!("{base}/")),
        }
    }

    /// How specific a grant pattern is: more wins.
    pub fn weight(&self) -> usize {
        match self {
            BoardScope::All => 0,
            BoardScope::Subtree(base) => 1 + 2 * base.split('/').count(),
            BoardScope::Channel(path) => 2 + 2 * path.split('/').count(),
        }
    }
}

impl std::fmt::Display for BoardScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BoardScope::All => f.write_str("*"),
            BoardScope::Channel(path) => f.write_str(path),
            BoardScope::Subtree(base) => write!(f, "{base}/"),
        }
    }
}

// ------------------------------------------------------------------ labels

/// Label keys written only by the hub, mirrored from task and schedule
/// state: a key as written, or with a trailing `.*` every key under that
/// prefix. The tools' descriptions name these, and their tests iterate this
/// list, so a key added here fails them until it is said there too.
pub const RESERVED_LABEL_KEYS: &[&str] = &["task", "claim", "claim.*", "sched", "pill.*"];

/// Whether `key` is one of [`RESERVED_LABEL_KEYS`].
pub fn is_reserved_label(key: &str) -> bool {
    RESERVED_LABEL_KEYS.iter().any(|pat| if pat.ends_with(".*") { key.starts_with(&pat[..pat.len() - 1]) } else { key == *pat })
}

/// A label key: `[a-z][a-z0-9_.-]{0,63}`.
pub fn check_label_key(key: &str) -> Result<(), String> {
    let ok = !key.is_empty()
        && key.len() <= 64
        && key.as_bytes()[0].is_ascii_lowercase()
        && key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-'));
    if ok {
        Ok(())
    } else {
        Err(format!("a label key is lowercase, starts with a letter and is at most 64 characters: `{key}`"))
    }
}

/// A label value: at most 256 bytes, no control characters.
pub fn check_label_value(value: &str) -> Result<(), String> {
    if value.len() > BOARD_LABEL_VALUE_MOST {
        return Err(format!("a label value is at most {BOARD_LABEL_VALUE_MOST} bytes"));
    }
    if value.chars().any(char::is_control) {
        return Err("a label value holds no control characters".into());
    }
    Ok(())
}

/// One label filter: a key, with any of these values (none: any value).
/// `kind=bug|feature` is either; repeated filters must all hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LabelMatch {
    pub key: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
}

impl LabelMatch {
    pub fn parse(raw: &str) -> Result<LabelMatch, String> {
        let raw = raw.trim();
        let (key, values) = match raw.split_once('=') {
            Some((key, values)) => (key, values.split('|').map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()).collect()),
            None => (raw, Vec::new()),
        };
        check_label_key(key)?;
        Ok(LabelMatch { key: key.to_owned(), values })
    }

    pub fn matches(&self, labels: &BTreeMap<String, String>) -> bool {
        match labels.get(&self.key) {
            None => false,
            Some(value) => self.values.is_empty() || self.values.iter().any(|v| v == value),
        }
    }
}

impl std::fmt::Display for LabelMatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.values.is_empty() {
            f.write_str(&self.key)
        } else {
            write!(f, "{}={}", self.key, self.values.join("|"))
        }
    }
}

// ---------------------------------------------------------------- mentions

/// The handles a body mentions (`@workhorse-4f`), outside code spans and
/// fenced blocks, each once, normalised.
pub fn mentions_in(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut fenced = false;
    for line in body.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let mut in_code = false;
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '`' {
                in_code = !in_code;
                i += 1;
                continue;
            }
            let starts = c == '@' && !in_code && (i == 0 || !(chars[i - 1].is_alphanumeric() || chars[i - 1] == '.'));
            if starts {
                let mut j = i + 1;
                while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '-' || chars[j] == '\u{b7}') {
                    j += 1;
                }
                let word: String = chars[i + 1..j].iter().collect();
                let handle = normalize_handle(&word);
                if is_handle(&handle) && !out.contains(&handle) {
                    out.push(handle);
                }
                i = j;
                continue;
            }
            i += 1;
        }
    }
    out
}

/// Text made safe for a terminal: control characters as their pictures
/// (U+2400 ..), a newline and a tab kept.
pub fn terminal_safe(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\n' | '\t' => c,
            '\u{7f}' => '\u{2421}',
            c if (c as u32) < 0x20 => char::from_u32(0x2400 + c as u32).unwrap_or('?'),
            c if ('\u{80}'..='\u{9f}').contains(&c) => '\u{fffd}',
            c => c,
        })
        .collect()
}

// ----------------------------------------------------------- data schemas

/// The data schemas every workspace has.
pub fn builtin_schema(name: &str) -> Option<Value> {
    let def = match name {
        "bench@1" => serde_json::json!({
            "type": "object", "required": ["name"],
            "properties": { "name": { "type": "string" }, "p50_ms": { "type": "number" }, "p99_ms": { "type": "number" }, "ops_s": { "type": "number" }, "runs": { "type": "integer" } }
        }),
        "test-run@1" => serde_json::json!({
            "type": "object", "required": ["passed", "failed"],
            "properties": { "suite": { "type": "string" }, "passed": { "type": "integer", "minimum": 0 }, "failed": { "type": "integer", "minimum": 0 }, "skipped": { "type": "integer", "minimum": 0 }, "ms": { "type": "number" } }
        }),
        "pr@1" => serde_json::json!({
            "type": "object", "required": ["number"],
            "properties": { "number": { "type": "integer", "minimum": 1 }, "url": { "type": "string" }, "state": { "type": "string", "enum": ["open", "merged", "closed", "draft"] }, "title": { "type": "string" } }
        }),
        "deploy@1" => serde_json::json!({
            "type": "object", "required": ["env", "version"],
            "properties": { "env": { "type": "string" }, "version": { "type": "string" }, "state": { "type": "string", "enum": ["started", "done", "failed", "rolled_back"] } }
        }),
        // A structured handoff between steps of a gate (Implement, Review,
        // Fix): what was decided, the commits and files, the findings and
        // the verification runs. With a short note, one of up to about
        // 3 KiB arrives whole in the wake that brings it (its data takes
        // what the body leaves, `BOARD_WATCH_DATA_PREVIEW_BYTES`); a longer
        // one is cut there, and read whole on the board.
        "handoff@1" => {
            let text = |most: usize| serde_json::json!({ "type": "string", "maxLength": most });
            let list = |items: usize, most: usize| serde_json::json!({ "type": "array", "maxItems": items, "items": text(most) });
            serde_json::json!({
                "type": "object", "required": ["goal", "next_action"],
                "properties": {
                    "from_step": text(64),
                    "to_step": text(64),
                    "goal": { "type": "string", "minLength": 1, "maxLength": 512 },
                    "decisions": list(32, 512),
                    "base_commit": text(64),
                    "head_commit": text(64),
                    "changed_files": list(64, 256),
                    "open_findings": list(32, 512),
                    "resolved_findings": list(32, 512),
                    "verification_refs": {
                        "type": "array", "maxItems": 16,
                        "items": {
                            "type": "object", "required": ["job_id", "status"],
                            "properties": {
                                "job_id": { "type": "string", "minLength": 1, "maxLength": 128 },
                                "commit": text(64),
                                "cmd": text(256),
                                "status": { "type": "string", "enum": ["passed", "failed", "running", "skipped"] }
                            }
                        }
                    },
                    "next_action": { "type": "string", "minLength": 1, "maxLength": 512 }
                }
            })
        }
        _ => return None,
    };
    Some(def)
}

/// The most JSON bytes a built-in schema's `data` may take, when it is
/// held below [`BOARD_DATA_MOST`]: a handoff stays small. With a short
/// note, one of up to about 3 KiB arrives whole in a wake; one up to this
/// cap is cut there and read whole on the board.
pub fn builtin_schema_max_bytes(name: &str) -> Option<usize> {
    match name {
        "handoff@1" => Some(BOARD_HANDOFF_DATA_MOST),
        _ => None,
    }
}

/// Whether a schema's name has the shape `name@version`.
pub fn check_schema_name(name: &str) -> Result<(), String> {
    let Some((base, version)) = name.split_once('@') else {
        return Err(format!("a schema is named `name@version`: `{name}`"));
    };
    let ok = !base.is_empty()
        && base.len() <= 48
        && base.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        && !version.is_empty()
        && version.len() <= 8
        && version.bytes().all(|b| b.is_ascii_digit());
    if ok {
        Ok(())
    } else {
        Err(format!("a schema is named `name@version`, lowercase, with a number: `{name}`"))
    }
}

/// Checks a value against the small part of JSON Schema the board keeps:
/// `type`, `required`, `properties`, `items`, `enum`, `minimum`, `maximum`,
/// `minLength` and `maxLength` (a string's characters) and `maxItems`.
pub fn validate_data(schema: &Value, value: &Value, at: &str) -> Result<(), String> {
    if let Some(ty) = schema.get("type").and_then(Value::as_str) {
        let ok = match ty {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "number" => value.is_number(),
            "integer" => value.is_i64() || value.is_u64(),
            "boolean" => value.is_boolean(),
            "null" => value.is_null(),
            _ => true,
        };
        if !ok {
            return Err(format!("{at} is not {ty}"));
        }
    }
    if let Some(allowed) = schema.get("enum").and_then(Value::as_array) {
        if !allowed.contains(value) {
            return Err(format!("{at} is not one of {}", Value::Array(allowed.clone())));
        }
    }
    if let (Some(least), Some(n)) = (schema.get("minimum").and_then(Value::as_f64), value.as_f64()) {
        if n < least {
            return Err(format!("{at} is below {least}"));
        }
    }
    if let (Some(most), Some(n)) = (schema.get("maximum").and_then(Value::as_f64), value.as_f64()) {
        if n > most {
            return Err(format!("{at} is above {most}"));
        }
    }
    if let Some(text) = value.as_str() {
        let chars = || text.chars().count();
        if let Some(least) = schema.get("minLength").and_then(Value::as_u64) {
            if (chars() as u64) < least {
                return Err(format!("{at} is shorter than {least} characters"));
            }
        }
        if let Some(most) = schema.get("maxLength").and_then(Value::as_u64) {
            if chars() as u64 > most {
                return Err(format!("{at} is longer than {most} characters"));
            }
        }
    }
    if let (Some(most), Some(list)) = (schema.get("maxItems").and_then(Value::as_u64), value.as_array()) {
        if list.len() as u64 > most {
            return Err(format!("{at} has more than {most} items"));
        }
    }
    if let Some(object) = value.as_object() {
        if let Some(required) = schema.get("required").and_then(Value::as_array) {
            for key in required.iter().filter_map(Value::as_str) {
                if !object.contains_key(key) {
                    return Err(format!("{at}.{key} is missing"));
                }
            }
        }
        if let Some(props) = schema.get("properties").and_then(Value::as_object) {
            for (key, sub) in props {
                if let Some(inner) = object.get(key) {
                    validate_data(sub, inner, &format!("{at}.{key}"))?;
                }
            }
        }
    }
    if let (Some(items), Some(list)) = (schema.get("items"), value.as_array()) {
        for (n, inner) in list.iter().enumerate() {
            validate_data(items, inner, &format!("{at}[{n}]"))?;
        }
    }
    Ok(())
}

// -------------------------------------------------------------- permissions

/// What a caller may do on a board, or in part of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BoardPerm {
    /// Read every channel in reach.
    Read,
    /// Post, reply, react, edit and delete one's own.
    Post,
    /// Set and unset labels that are not reserved.
    Label,
    /// Claim, renew and settle one's own claim.
    Claim,
    /// Channels, seeding and settling tasks, cancelling schedules, releasing leases.
    Admin,
    /// Tombstone others' messages and set grants.
    Manage,
}

impl BoardPerm {
    pub fn as_str(&self) -> &'static str {
        match self {
            BoardPerm::Read => "board.read",
            BoardPerm::Post => "board.post",
            BoardPerm::Label => "board.label",
            BoardPerm::Claim => "board.claim",
            BoardPerm::Admin => "board.admin",
            BoardPerm::Manage => "board.manage",
        }
    }
}

/// What each board command needs. A member's session never holds
/// `board.post` or `board.claim`, so the tools that need them are never
/// offered to one.
pub fn board_perm_of(command: &str) -> Option<BoardPerm> {
    Some(match command {
        "board.post" | "board.reply" | "board.post_many" | "board.react" | "board.edit" | "board.schedule" => BoardPerm::Post,
        "board.label" => BoardPerm::Label,
        // `board.task_move` is an agent's: a member settles with the
        // commands it runs (`board.task_unblock`, `_reopen`, `_cancel`).
        "board.task_claim" | "board.task_renew" | "board.task_complete" | "board.task_fail" | "board.task_block" | "board.task_move" => BoardPerm::Claim,
        "board.create_channel" | "board.channel_update" | "board.task_create" | "board.task_plan" | "board.task_unblock"
        | "board.task_cancel" | "board.task_reopen" | "board.task_assign" | "board.task_release" | "board.schedule_cancel"
        | "board.schema_register" => BoardPerm::Admin,
        "board.delete" | "board.grant_set" => BoardPerm::Manage,
        "board.watch" | "board.unwatch" | "board.mark_read" | "board.channel_pref" => BoardPerm::Read,
        _ => return None,
    })
}

/// The board tools a member's session may call: never one that posts or
/// claims. `board_post`, `board_reply` and `board_react` are never among them.
pub fn member_may(command: &str) -> bool {
    !matches!(board_perm_of(command), Some(BoardPerm::Post | BoardPerm::Claim))
}

/// Who a grant names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GrantPrincipal {
    /// One thread.
    Thread { thread: ThreadId },
    /// Every thread of a role.
    Role { role: RoleId },
    /// An outside caller, by its name.
    Outside { name: String },
    /// Every thread of the project.
    Threads,
}

impl GrantPrincipal {
    /// How close a principal is to a caller: closer wins a tie.
    pub fn closeness(&self) -> u8 {
        match self {
            GrantPrincipal::Thread { .. } | GrantPrincipal::Outside { .. } => 2,
            GrantPrincipal::Role { .. } => 1,
            GrantPrincipal::Threads => 0,
        }
    }
}

// --------------------------------------------------------------- the rows

/// A channel of a project's board, named by its path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardChannel {
    pub id: BoardChannelId,
    pub project: ProjectId,
    /// Immutable, unique in the project: `dev/hub`.
    pub path: String,
    /// A display alias; a new channel's is its path.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub topic: String,
    /// Who made it: the first poster, or an admin.
    pub by: Actor,
    pub at: Millis,
    /// Hidden from the tree and the firehose; still readable by path.
    #[serde(default)]
    pub archived: bool,
    /// How many threads (top-level messages) it holds.
    #[serde(default)]
    pub threads: u32,
    /// How many messages, replies included.
    #[serde(default)]
    pub messages: u32,
    /// The seq of its newest message.
    #[serde(default)]
    pub last_seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_at: Option<Millis>,
    pub rev: Revision,
    pub created_rev: Revision,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BoardPostKind {
    #[default]
    Post,
    /// A task's root: its brief.
    Task,
    /// Written by the hub: a lease expired, a schedule fired.
    Notice,
}

/// A structured payload, with the schema it was checked against.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardData {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    pub value: Value,
}

// What a message points at: a page, or a reference to a file. No second blob
// store: nothing is uploaded. Not a doc comment, so its words take none of
// the room the board tools' schemas have (`tests/tool_budgets.rs`, in the
// hub): `file` says what a caller needs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardAttachment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<PageId>,
    /// Reference (URL, `was_`/`del_` id), never uploaded: no sandbox paths.
    // A path is refused from a thread in a cloud sandbox, whose files no
    // other thread can open, with how to share it instead; from any other
    // it is kept, with a warning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub size: u64,
}

/// The schedule that posted a message, and which send it was.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ScheduleMark {
    pub id: BoardScheduleId,
    pub n: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    /// Waiting on a task it needs.
    Waiting,
    Ready,
    Claimed,
    /// Held for a member: approval, input, an edited brief.
    Blocked,
    Completed,
    Failed,
    Canceled,
}

impl TaskState {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskState::Waiting => "waiting",
            TaskState::Ready => "ready",
            TaskState::Claimed => "claimed",
            TaskState::Blocked => "blocked",
            TaskState::Completed => "completed",
            TaskState::Failed => "failed",
            TaskState::Canceled => "canceled",
        }
    }
    pub fn parse(text: &str) -> Option<TaskState> {
        Some(match text {
            "waiting" => TaskState::Waiting,
            "ready" => TaskState::Ready,
            "claimed" => TaskState::Claimed,
            "blocked" => TaskState::Blocked,
            "completed" => TaskState::Completed,
            "failed" => TaskState::Failed,
            "canceled" | "cancelled" => TaskState::Canceled,
            _ => return None,
        })
    }
    pub fn finished(&self) -> bool {
        matches!(self, TaskState::Completed | TaskState::Failed | TaskState::Canceled)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HoldKind {
    AwaitingApproval,
    NeedsInput,
    /// Someone other than its owner edited the brief.
    Edited,
    Other,
}

/// Why a task is held, and for whom to settle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TaskHold {
    pub kind: HoldKind,
    #[serde(default)]
    pub reason: String,
    pub by: Actor,
    pub at: Millis,
}

/// A live claim as everyone sees it. The token is never shown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClaimView {
    pub claim: BoardClaimId,
    pub holder: ThreadId,
    /// The holder's handle, as it was when it claimed.
    pub handle: String,
    pub until: Millis,
    pub at: Millis,
    #[serde(default)]
    pub renewals: u32,
}

/// A task: a thread whose root is the brief and whose replies are the work.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TaskView {
    pub state: TaskState,
    /// Who seeded it: a member, the hub, a hive thread.
    pub owner: Actor,
    /// Only threads of this role may claim it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_role: Option<RoleId>,
    /// Reserved for one thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_thread: Option<ThreadId>,
    /// The seqs of the tasks it needs done first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<u64>,
    /// Seconds a claim lasts when none is named.
    pub lease_default: u32,
    /// How many times it has been claimed.
    #[serde(default)]
    pub epoch: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim: Option<ClaimView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<TaskHold>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled_at: Option<Millis>,
}

/// A message on a board: a thread's root or one of its flat replies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardPost {
    pub id: BoardPostId,
    /// Per-board, increasing: the cursor everywhere (`#48213`).
    pub seq: u64,
    pub channel: BoardChannelId,
    pub project: ProjectId,
    /// Its channel's path.
    #[serde(default)]
    pub path: String,
    /// The root it replies under; none for a root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<BoardPostId>,
    /// The root's seq, for a reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_seq: Option<u64>,
    /// The exact message answered, when it is not the root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<u64>,
    /// Who wrote it, set by the record and never from arguments.
    pub by: Actor,
    /// How the author shows: a thread's handle, a member's first name,
    /// `hub`, or an outside caller's name. Written once.
    #[serde(default)]
    pub handle: String,
    /// The author's hue, for a thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hue: Option<u8>,
    #[serde(default)]
    pub kind: BoardPostKind,
    pub body: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<BoardData>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<BoardAttachment>,
    /// Lightweight reactions: name to who.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub acks: BTreeMap<String, Vec<Actor>>,
    /// The threads its `@handle`s named, resolved when written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<ScheduleMark>,
    /// For a root: how many replies.
    #[serde(default)]
    pub replies: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reply_at: Option<Millis>,
    /// For a root: the seq of its newest reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reply_seq: Option<u64>,
    /// Bumped by an edit or a delete.
    #[serde(default)]
    pub revision: u32,
    /// Tombstoned: body, labels, data and acks cleared; replies stay.
    #[serde(default)]
    pub deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_at: Option<Millis>,
    /// Integrations whose data its words came from (hub-stamped, never a
    /// caller's): purged with them, by `hub.retention_purge`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
    pub at: Millis,
    pub rev: Revision,
    pub created_rev: Revision,
}

impl BoardPost {
    /// The seq of the thread it is in: its root's.
    pub fn thread_seq(&self) -> u64 {
        self.root_seq.unwrap_or(self.seq)
    }
}

/// One label of one message: the side index filters walk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardLabel {
    pub post: BoardPostId,
    pub project: ProjectId,
    pub channel: BoardChannelId,
    /// The root of the message's thread (itself for a root), so a filter
    /// matches the message or its thread's root.
    pub root: BoardPostId,
    pub seq: u64,
    pub key: String,
    pub value: String,
    pub rev: Revision,
    pub created_rev: Revision,
}

pub fn board_label_key(post: &BoardPostId, key: &str) -> String {
    format!("{post}:{key}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClaimState {
    Live,
    Released,
    Expired,
    /// Settled by its holder: completed, failed or blocked.
    Settled,
    /// Taken back: the task was canceled, reassigned or reopened.
    Ended,
}

impl ClaimState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ClaimState::Live => "live",
            ClaimState::Released => "released",
            ClaimState::Expired => "expired",
            ClaimState::Settled => "settled",
            ClaimState::Ended => "ended",
        }
    }
}

/// A lease on a task. Only the token's hash is kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardClaim {
    pub id: BoardClaimId,
    pub project: ProjectId,
    pub channel: BoardChannelId,
    pub task: BoardPostId,
    pub seq: u64,
    pub holder: ThreadId,
    pub epoch: u32,
    pub token_hash: String,
    pub until: Millis,
    #[serde(default)]
    pub renewals: u32,
    pub state: ClaimState,
    pub at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Millis>,
    pub rev: Revision,
    pub created_rev: Revision,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleState {
    Live,
    Done,
    Canceled,
    /// Its creator may no longer post there.
    Revoked,
}

impl ScheduleState {
    pub fn as_str(&self) -> &'static str {
        match self {
            ScheduleState::Live => "live",
            ScheduleState::Done => "done",
            ScheduleState::Canceled => "canceled",
            ScheduleState::Revoked => "revoked",
        }
    }
}

/// A durable delayed or repeating post that wakes its creator.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardSchedule {
    pub id: BoardScheduleId,
    pub project: ProjectId,
    pub channel: BoardChannelId,
    pub path: String,
    /// A reply in this thread each time; none, a new thread each time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_seq: Option<u64>,
    pub by: ThreadId,
    /// The creator's handle.
    #[serde(default)]
    pub handle: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<BoardData>,
    /// Wake the creator without posting.
    #[serde(default)]
    pub wake_only: bool,
    pub next_at: Millis,
    /// Seconds between sends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub times_left: Option<u32>,
    /// How many times it has sent.
    #[serde(default)]
    pub n: u32,
    pub state: ScheduleState,
    pub at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seq: Option<u64>,
    /// The routine whose run set it: what it posts and wakes is that run's
    /// doing too (invariant 9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_routine: Option<crate::RoutineId>,
    /// Set by a thread whose turns go back to the hub's local key alone
    /// while a device was paired ([`crate::Thread::local_key`]): so does
    /// what it posts and wakes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_key: bool,
    /// Integrations whose data its words came from (hub-stamped, never a
    /// caller's): carried onto every post it sends, and purged with them,
    /// by `hub.retention_purge`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
    pub rev: Revision,
    pub created_rev: Revision,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WatchOn {
    /// A new thread.
    Post,
    Reply,
    Label,
    /// A task changed state.
    Task,
    Ack,
}

impl WatchOn {
    pub fn all() -> Vec<WatchOn> {
        vec![WatchOn::Post, WatchOn::Reply, WatchOn::Label, WatchOn::Task, WatchOn::Ack]
    }
}

/// What a read, a wait, a tail or a watch keeps. Every filter given must
/// hold.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardFilter {
    /// Authors, by handle (`me`: the caller).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub by: Vec<String>,
    /// `key`, `key=value` or `key=a|b`: all must hold, on the message or its
    /// root.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// Words in the body, any case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// A thread, by its root seq.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub re: Option<u64>,
    /// A handle mentioned (or `me`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentions: Option<String>,
}

impl BoardFilter {
    pub fn is_empty(&self) -> bool {
        self.by.is_empty() && self.labels.is_empty() && self.text.is_none() && self.re.is_none() && self.mentions.is_none()
    }

    pub fn label_matches(&self) -> Result<Vec<LabelMatch>, String> {
        self.labels.iter().map(|raw| LabelMatch::parse(raw)).collect()
    }
}

/// A thread's subscription to a filter on its project's board.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardWatch {
    pub id: BoardWatchId,
    pub thread: ThreadId,
    pub project: ProjectId,
    /// `*`, `dev/` or `dev/hub`.
    pub scope: String,
    #[serde(default)]
    pub filter: BoardFilter,
    pub on: Vec<WatchOn>,
    /// Removed once it has woken its thread.
    #[serde(default)]
    pub once: bool,
    /// The newest seq it has been woken for.
    #[serde(default)]
    pub cursor: u64,
    /// The wake waiting for its thread's next turn: one at a time, however
    /// many messages match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<WakeId>,
    /// How many matches the pending wake stands for.
    #[serde(default)]
    pub matched: u32,
    /// The first seq the pending wake stands for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_seq: Option<u64>,
    /// The running turn the watch's last wake was steered into. While that
    /// turn runs, a match is not steered into it again: it waits, queued,
    /// for the next turn, and later matches join it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steered: Option<TurnId>,
    /// The item or outcome it lasts for: removed once that item closes or
    /// is dropped, or that outcome closes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until_closed: Option<RowRef>,
    pub at: Millis,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// A reader's place on one project's board: read cursors per channel, and
/// the channels they pinned and muted. Per member, never shared.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardRead {
    pub reader: Actor,
    pub project: ProjectId,
    /// The newest seq read anywhere on the board.
    #[serde(default)]
    pub last_seq: u64,
    /// Per channel path: the newest seq read there.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub seen: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub muted: Vec<String>,
    pub at: Millis,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// The key of an actor, as reads and grants name it.
pub fn actor_key(actor: &Actor) -> String {
    match actor {
        Actor::Member { member } => member.to_string(),
        Actor::Thread { thread } => thread.to_string(),
        Actor::Routine { routine } => routine.to_string(),
        Actor::Outside { name } => format!("outside:{name}"),
        Actor::Hub => "hub".into(),
        Actor::Page { page, .. } => page.to_string(),
    }
}

pub fn board_read_key(reader: &Actor, project: &ProjectId) -> String {
    format!("{}:{project}", actor_key(reader))
}

/// Grants on a board's channels: who may do what, where.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardGrant {
    pub id: BoardGrantId,
    pub project: ProjectId,
    pub principal: GrantPrincipal,
    /// `*`, `dev/` or `deploy/prod`.
    pub pattern: String,
    /// Empty: nothing, which narrows.
    #[serde(default)]
    pub perms: Vec<BoardPerm>,
    pub by: Actor,
    pub at: Millis,
    pub rev: Revision,
    pub created_rev: Revision,
}

/// A data schema registered in the workspace. Versions never change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardSchema {
    /// `name@version`.
    pub name: String,
    pub definition: Value,
    pub by: Actor,
    pub at: Millis,
    pub rev: Revision,
    pub created_rev: Revision,
}

// -------------------------------------------------------------- the errors

/// Why a board command was refused: a fixed list, as data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BoardReason {
    NotAllowed,
    Invalid,
    NotFound,
    ReservedLabel,
    LabelConflict,
    NewerMessage,
    RevisionConflict,
    DuplicateId,
    NothingReady,
    Timeout,
    TaskClaimed,
    ClaimLost,
    ClaimNotHeld,
    TaskBlocked,
    TaskFinished,
    TaskWaiting,
    InvalidNeeds,
    ClaimTooWide,
    SchemaImmutable,
    InvalidData,
    RateLimited,
}

impl BoardReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            BoardReason::NotAllowed => "not_allowed",
            BoardReason::Invalid => "invalid",
            BoardReason::NotFound => "not_found",
            BoardReason::ReservedLabel => "reserved_label",
            BoardReason::LabelConflict => "label_conflict",
            BoardReason::NewerMessage => "newer_message",
            BoardReason::RevisionConflict => "revision_conflict",
            BoardReason::DuplicateId => "duplicate_id",
            BoardReason::NothingReady => "nothing_ready",
            BoardReason::Timeout => "timeout",
            BoardReason::TaskClaimed => "task_claimed",
            BoardReason::ClaimLost => "claim_lost",
            BoardReason::ClaimNotHeld => "claim_not_held",
            BoardReason::TaskBlocked => "task_blocked",
            BoardReason::TaskFinished => "task_finished",
            BoardReason::TaskWaiting => "task_waiting",
            BoardReason::InvalidNeeds => "invalid_needs",
            BoardReason::ClaimTooWide => "claim_too_wide",
            BoardReason::SchemaImmutable => "schema_immutable",
            BoardReason::InvalidData => "invalid_data",
            BoardReason::RateLimited => "rate_limited",
        }
    }
}

// -------------------------------------------------------------- what returns

/// A claim given to its holder: the only time the token is shown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClaimGrant {
    pub seq: u64,
    pub epoch: u32,
    pub token: String,
    pub until: Millis,
    pub path: String,
}

/// What a board command gives back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardOut {
    /// The message written or acted on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    /// Every message written, for a batch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seqs: Vec<u64>,
    /// A plan's local keys and the seqs they became.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keys: BTreeMap<String, u64>,
    /// The row made: a channel, a schedule, a watch, a grant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claim: Option<ClaimGrant>,
    /// For a renewal: when the lease now ends. No token: the holder has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Millis>,
    /// Mentions that matched no handle, or more than one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// What was sent and left out, with why: a task's `labels.task`, which
    /// the hub keeps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignored: Vec<String>,
    /// The next command to run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub next: Vec<String>,
}

// ------------------------------------------------------------ the arguments

fn is_false(b: &bool) -> bool {
    !*b
}

// A tool caller working from a command's schema may send `null` for a field
// it leaves unset (`"labels": null`). A defaulted field of the arguments reads
// that `null` as left out: the default, never an error (B103, as B100 for the
// other commands). Its schema is unchanged. `Option` fields keep `null` as
// their own value.
//
// Never on a `#[serde(flatten)]` field (`BoardReadArgs::filter`,
// `BoardTaskCreate::task`). A flattened field has no key of its own, so it is
// never `null`; and serde reads an `Option` there as "this type, or `None` on
// any error", so the helper would turn every error in it into a silent
// default. Put the helper on the flattened type's own fields instead (as
// `BoardFilter` and `BoardTaskSpec` do). The test
// `the_other_board_arguments_read_null_as_left_out` holds wrong types through
// both refused.
fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// Make a channel ahead of its first post, so a watcher has something to follow.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardCreateChannel {
    #[serde(default)]
    pub id: Option<BoardChannelId>,
    /// The project whose board it is on. Left out by a thread: its own.
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// `dev/billing`: lowercase words joined by `/`, up to 4 levels, each at
    /// most 32 characters.
    pub path: String,
    /// What it is for, in a line. At most 280 characters.
    #[serde(default, deserialize_with = "null_as_default")]
    pub topic: String,
}

/// Change a channel's topic, or archive or restore it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardChannelUpdate {
    #[serde(default)]
    pub project: Option<ProjectId>,
    pub path: String,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub archived: Option<bool>,
}

/// One message to post.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardPostArgs {
    #[serde(default)]
    pub id: Option<BoardPostId>,
    /// Default: the caller's.
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// Made if new: up to 4 levels, each at most 32 characters.
    #[serde(default)]
    pub channel: Option<String>,
    /// Markdown, at most 16 KiB.
    pub body: String,
    /// Reply in the thread holding this seq.
    #[serde(default)]
    pub thread: Option<u64>,
    /// The seq answered, if not the root.
    #[serde(default)]
    pub reply_to: Option<u64>,
    /// Refused (`newer_message`) unless still the newest seq there.
    #[serde(default)]
    pub after: Option<u64>,
    /// A JSON object: `{"kind": "bug"}`. Not a list of `key=value` strings.
    /// Keys `task`, `claim`, `claim.*`, `sched`, `pill.*` are the hub's: use
    /// `board_task_*`.
    // B120: within the hub's 160-character field cap, so the model reads it
    // whole; the keys are those `is_reserved_label` refuses.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
    /// JSON, at most 16 KiB.
    #[serde(default)]
    pub data: Option<Value>,
    /// Checks `data`: `handoff@1`, `bench@1`, `test-run@1`, `pr@1`, `deploy@1` or a registered `name@version`.
    #[serde(default)]
    pub schema: Option<String>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<BoardAttachment>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

/// What `board.reply` advertises: `thread` and `body` required, `reply_to`,
/// `labels` and `attachments` shown, the rest said once in its description ("other
/// fields as `board_post`"). A schema alone: the command reads
/// [`BoardPostArgs`] whole, every optional field of `board_post` with it,
/// and writes it the same.
pub struct BoardReplyArgs;

/// The fields of [`BoardPostArgs`] that `board.reply`'s schema shows.
/// `attachments` is shown as a bare list of `BoardAttachment`s, so a harness
/// that sends it as a JSON string still has it read as the list.
pub const BOARD_REPLY_SHOWN: &[&str] = &["thread", "body", "reply_to", "labels", "attachments"];

impl JsonSchema for BoardReplyArgs {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("BoardReplyArgs")
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        // `BoardPostArgs`'s own words for the fields shown, from a generator
        // of its own that writes every type in place: no definition is left
        // behind for the fields taken out, and `attachments` keeps its items'
        // shape (a name, and a page or a file) as a bare list, which the hub
        // still unwraps when a harness sends it as a string.
        let mut settings = generator.settings().clone();
        settings.inline_subschemas = true;
        let mut own = schemars::SchemaGenerator::new(settings);
        let mut schema = BoardPostArgs::json_schema(&mut own);
        if let Some(map) = schema.as_object_mut() {
            if let Some(Value::Object(properties)) = map.get_mut("properties") {
                properties.retain(|name, _| BOARD_REPLY_SHOWN.contains(&name.as_str()));
                if let Some(Value::Object(thread)) = properties.get_mut("thread") {
                    thread.insert("type".into(), Value::from("integer"));
                }
            }
            map.insert("required".into(), serde_json::json!(["thread", "body"]));
            map.insert("title".into(), Value::from("BoardReplyArgs"));
            map.remove("description");
        }
        schema
    }
}

/// Up to 100 messages in one write.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardPostMany {
    #[serde(default)]
    pub project: Option<ProjectId>,
    // The reducer refuses an empty batch or one past `BOARD_BATCH_MOST`.
    #[schemars(length(min = 1, max = BOARD_BATCH_MOST))]
    pub posts: Vec<BoardPostArgs>,
}

/// Edit a message's body, if it is still at a revision.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardEdit {
    #[serde(default)]
    pub project: Option<ProjectId>,
    pub seq: u64,
    pub body: String,
    #[serde(default)]
    pub if_revision: Option<u32>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

/// Tombstone a message: its words go, its replies stay.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardDelete {
    #[serde(default)]
    pub project: Option<ProjectId>,
    pub seq: u64,
    #[serde(default)]
    pub if_revision: Option<u32>,
}

/// Set and unset labels at once, with checks that make it a compare-and-set.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardLabelArgs {
    #[serde(default)]
    pub project: Option<ProjectId>,
    pub seq: u64,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "BTreeMap::is_empty")]
    pub set: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub unset: Vec<String>,
    /// Each key must have this value now: else `label_conflict`.
    #[serde(default, deserialize_with = "null_as_default", rename = "if", skip_serializing_if = "BTreeMap::is_empty")]
    pub if_values: BTreeMap<String, String>,
    /// Each key must be unset now.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub if_unset: Vec<String>,
}

/// A lightweight reaction, an agent's ack: `seen`, `on-it`, `done`, `+1`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardReact {
    #[serde(default)]
    pub project: Option<ProjectId>,
    pub seq: u64,
    pub name: String,
    /// Take one's own back.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "is_false")]
    pub off: bool,
}

/// One task of a create or a plan.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardTaskSpec {
    /// A plan's local name for it, which `needs` may point at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The brief: a title line, then whatever whoever claims it needs.
    pub text: String,
    /// A JSON object of key to value, one value per key; not a list of `key=value` strings.
    /// Keys `task`, `claim`, `claim.*`, `sched`, `pill.*` are the hub's.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
    /// Only threads of this role (its id or name) may claim it.
    #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
    pub for_role: Option<String>,
    /// Reserved for one thread, by id or handle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub for_thread: Option<String>,
    /// Seqs of tasks, or a plan's keys, that must be completed first.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<Value>,
    /// Seconds a claim lasts: 60 to 3600, 900 when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = BOARD_LEASE_LEAST, max = BOARD_LEASE_MOST))]
    pub lease: Option<u32>,
}

/// Seed a task.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardTaskCreate {
    #[serde(default)]
    pub id: Option<BoardPostId>,
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// The channel's path, made if new: lowercase words joined by `/`, up to
    /// 4 levels, each at most 32 characters.
    pub channel: String,
    #[serde(flatten)]
    pub task: BoardTaskSpec,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

/// Seed a plan's tasks at once, all or none.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardTaskPlan {
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// The channel's path, made if new: lowercase words joined by `/`, up to
    /// 4 levels, each at most 32 characters.
    pub channel: String,
    // The reducer refuses an empty plan or one past `BOARD_BATCH_MOST`.
    #[schemars(length(min = 1, max = BOARD_BATCH_MOST))]
    pub tasks: Vec<BoardTaskSpec>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

/// Claim a task by its seq, or the oldest ready one in a scope.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardTaskClaim {
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// This task.
    #[serde(default)]
    pub seq: Option<u64>,
    /// The oldest ready task here: `*`, `qa/` or `qa/e2e`.
    #[serde(default)]
    pub ready: Option<String>,
    /// Only tasks with every one of these labels.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// Seconds the claim lasts: 60 to 3600; the task's own when left out.
    #[serde(default)]
    #[schemars(range(min = BOARD_LEASE_LEAST, max = BOARD_LEASE_MOST))]
    pub lease: Option<u32>,
    /// Also trust tasks seeded by these threads (handles).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub from: Vec<String>,
    /// Seconds to wait in line for a ready task when there is none (at most 600), first come,
    /// first served. The hub waits; the record never sees it.
    ///
    /// Seconds to wait in line for a ready task when there is none (at
    /// most 600). Waiting claimers are served first come, first served.
    /// The hub waits; the record never sees it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<u32>,
}

/// A held claim: its seq, epoch and token. Your tools fill in your token.
// Sent as the input of five tools (renew, complete, fail, block, release):
// every word here counts five times against the tool budgets.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardFence {
    #[serde(default)]
    pub project: Option<ProjectId>,
    pub seq: u64,
    #[serde(default)]
    pub epoch: Option<u32>,
    /// The claim's `token`.
    #[serde(default, rename = "claim", alias = "token")]
    pub token: Option<String>,
    /// For renew: 60 to 3600 seconds from now.
    // Left out, the task's own lease. Complete, fail, block and release
    // ignore it.
    #[serde(default)]
    #[schemars(range(min = BOARD_LEASE_LEAST, max = BOARD_LEASE_MOST))]
    pub lease: Option<u32>,
    /// For complete: what came of it. For fail and block: why.
    #[serde(default)]
    pub text: Option<String>,
    /// For block: what it waits on.
    #[serde(default)]
    pub kind: Option<HoldKind>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

// Where `board.task_move` takes a task, said once on its `to` field. No
// doc comment here or on a variant: the type's words would be said again
// after the field's, and a documented variant is schemed as a `oneOf`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaskMoveTo {
    Completed,
    Failed,
    AwaitingApproval,
    NeedsInput,
    Ready,
    Canceled,
}

/// Move a task on: one flat call for every way a task moves.
// Every field is valid for every `to`; each `to` runs the command it
// names (`board.task_complete`, `_fail`, `_block`, `_release`, `_unblock`,
// `_reopen`, `_cancel`) with that command's own checks. It sits in every
// tier's core list (`command::COMMAND_CORE`), so each byte of its schema is
// sent on every turn: `project` and the claim are no field of the tool (a
// thread moves its own project's tasks; the hub fills the claim in), and
// what `note` is goes in the tool's description.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardTaskMove {
    #[serde(default)]
    #[schemars(skip)]
    pub project: Option<ProjectId>,
    pub seq: u64,
    /// Yours: `completed`, `failed`, `awaiting_approval` or `needs_input`; your claim ends. `ready`: give back yours, unblock or reopen. `canceled`: end it.
    pub to: TaskMoveTo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    // The claim of the thread that holds it, filled in by the hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub epoch: Option<u32>,
    #[serde(default, rename = "claim", alias = "token", skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub token: Option<String>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

impl BoardTaskMove {
    /// As the fenced command a held task's move is.
    pub fn fence(&self, kind: Option<HoldKind>) -> BoardFence {
        BoardFence { project: self.project.clone(), seq: self.seq, epoch: self.epoch, token: self.token.clone(), lease: None, text: self.note.clone(), kind, retention_sources: self.retention_sources.clone() }
    }
    /// As the settling command a member's or the Hive's move is.
    pub fn settle(&self) -> BoardTaskSettle {
        BoardTaskSettle { project: self.project.clone(), seq: self.seq, reason: self.note.clone(), retention_sources: self.retention_sources.clone() }
    }
}

/// Settle a task as a member or hive: unblock, cancel, reopen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardTaskSettle {
    #[serde(default)]
    pub project: Option<ProjectId>,
    pub seq: u64,
    #[serde(default)]
    pub reason: Option<String>,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

/// Route a task again: to a role, to one thread, or to the first to claim.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardTaskAssign {
    #[serde(default)]
    pub project: Option<ProjectId>,
    pub seq: u64,
    #[serde(default, rename = "for")]
    pub for_role: Option<String>,
    #[serde(default)]
    pub for_thread: Option<String>,
}

/// A delayed or repeating post that wakes its creator.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardScheduleArgs {
    #[serde(default)]
    pub id: Option<BoardScheduleId>,
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// A channel (a new thread each time): lowercase words joined by `/`, up
    /// to 4 levels, each at most 32 characters ...
    #[serde(default)]
    pub channel: Option<String>,
    /// ... or a thread, by seq (a reply each time).
    #[serde(default)]
    pub thread: Option<u64>,
    pub body: String,
    /// Seconds from now.
    #[serde(default, rename = "in")]
    pub in_secs: Option<u32>,
    /// Or an exact time.
    #[serde(default)]
    pub at: Option<Millis>,
    /// Repeat every this many seconds (at least 60).
    #[serde(default)]
    #[schemars(range(min = BOARD_EVERY_LEAST))]
    pub every: Option<u32>,
    /// For how many seconds a repeat goes on.
    #[serde(default, rename = "for")]
    pub for_secs: Option<u32>,
    #[serde(default)]
    pub times: Option<u32>,
    #[serde(default)]
    pub until: Option<Millis>,
    /// A JSON object of key to value, one value per key; not a list of `key=value` strings.
    /// Keys `task`, `claim`, `claim.*`, `sched`, `pill.*` are the hub's.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
    #[serde(default)]
    pub data: Option<Value>,
    /// Wake me, post nothing: `channel` and `thread` may then be left out.
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "is_false")]
    pub wake_only: bool,
    // The hub's alone: the retention-bound integrations the writing
    // thread called this session (`RetentionSource`). Kept out of the
    // tools' schemas; the hub replaces whatever a thread sends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub retention_sources: Vec<crate::integrations::RetentionSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnBoardSchedule {
    pub schedule: BoardScheduleId,
}

/// Ask to be woken when something matching happens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardWatchArgs {
    #[serde(default)]
    pub id: Option<BoardWatchId>,
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// `*`, `dev/` or `dev/hub`.
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub on: Vec<WatchOn>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub filter: BoardFilter,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "is_false")]
    pub once: bool,
    /// An open item or outcome of the project: the watch is removed once
    /// it closes (an item closed or dropped).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "until_closed_schema")]
    pub until_closed: Option<RowRef>,
}

/// What `until_closed` takes, as a thread is told: only the two kinds of
/// row it may name, not every kind a `RowRef` can hold (the reducer refuses
/// any other).
fn until_closed_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": ["object", "null"],
        "properties": { "kind": { "enum": ["item", "outcome"] }, "id": { "type": "string" } },
        "required": ["kind", "id"]
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OnBoardWatch {
    pub watch: BoardWatchId,
}

/// Move a reader's cursor: everything up to `seq` is read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardMarkRead {
    pub project: ProjectId,
    /// One channel; left out, the whole board.
    #[serde(default)]
    pub channel: Option<String>,
    pub seq: u64,
}

/// Pin or mute a channel for oneself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardChannelPref {
    pub project: ProjectId,
    pub channel: String,
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub muted: Option<bool>,
}

/// Set what a principal may do on a pattern of channels. No permissions
/// narrows it to nothing; `remove` takes the grant away.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardGrantSet {
    pub project: ProjectId,
    pub principal: GrantPrincipal,
    pub pattern: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub perms: Vec<BoardPerm>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "is_false")]
    pub remove: bool,
}

/// Register a data schema. A version never changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardSchemaRegister {
    pub name: String,
    pub definition: Value,
}

// ------------------------------------------------------------- the reads

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardListChannels {
    /// The project whose board to list. Left out by a thread: its own.
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// Archived channels too.
    #[serde(default, deserialize_with = "null_as_default")]
    pub archived: bool,
}

/// What `board.read` reads: a channel's thread summaries, one thread, a
/// subtree, or the whole board (`all`), with filters.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardReadArgs {
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// `dev/hub` or its id (thread summaries), `dev/` (a subtree, each message) or `*`.
    #[serde(default)]
    pub channel: Option<String>,
    /// A thread, by any seq in it.
    #[serde(default)]
    pub thread: Option<u64>,
    // Up to `BOARD_READ_THREADS_MOST` threads, each by any seq in it, read
    // at once as summaries (no doc comment: the tool's words say it and
    // the schema has no room for one, as `view`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<u64>,
    /// Every message.
    #[serde(default, deserialize_with = "null_as_default")]
    pub all: bool,
    #[serde(default, flatten)]
    pub filter: BoardFilter,
    /// Newer than this seq, oldest first. With `before`, strictly between:
    /// `after` must be below `before`.
    #[serde(default)]
    pub after: Option<u64>,
    /// Older than this seq, oldest first, newest last. With `after`:
    /// strictly between. Not with `wait`.
    ///
    /// Alone: the page just below it. With `after` too, the top of a
    /// range, oldest first.
    #[serde(default)]
    pub before: Option<u64>,
    /// Default 15, at most 500.
    ///
    /// `more` says there are others.
    #[serde(default)]
    pub limit: Option<u32>,
    /// Seconds to wait for a match newer than `after`
    /// (at most 300; not with `before`).
    ///
    /// Returns as soon as one comes.
    #[serde(default)]
    pub wait: Option<u32>,
    /// Bookkeeping notices too.
    #[serde(default)]
    pub notices: Option<bool>,
    // `brief` (a thread's default) or `full` bodies: no doc comment, the
    // words say it and the schemas have no room for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "crate::reads::ReadView")]
    pub view: Option<crate::reads::ReadView>,
    // The keys to keep of each message (no doc comment, as `view`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    // One thread's newest matching reply alone, or `threads` with a root
    // said by its header when a reply follows it (no doc comment, as `view`).
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "is_false")]
    pub latest_only: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardSearchArgs {
    #[serde(default)]
    pub project: Option<ProjectId>,
    // B125: `text` read as `query`, and `channel` (every other board tool's
    // word) as `in`, so neither is dropped or refused. The schema keeps
    // only the canonical names.
    #[serde(alias = "text")]
    pub query: String,
    /// `dev/` or `dev/hub`.
    #[serde(default, rename = "in", alias = "channel")]
    pub within: Option<String>,
    #[serde(default)]
    pub before: Option<u64>,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardTasksArgs {
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub channel: Option<String>,
    /// `ready`, `claimed`, `blocked`, `open` (not finished) or `all`.
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default, deserialize_with = "null_as_default", skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardOnProject {
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// Only the caller's own.
    #[serde(default, deserialize_with = "null_as_default")]
    pub mine: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardStatsArgs {
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub channel: Option<String>,
    /// Seconds back: 3600 when left out.
    #[serde(default)]
    pub since: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BoardGrantsExplain {
    pub project: ProjectId,
    /// A thread handle (not a role name), `thr_…`, `me`, or `outside:<name>`.
    pub who: String,
    pub channel: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// B125: `board_search` reads `channel` as `in` and `text` as `query`,
    /// as every other board tool names them, so a scoped search is never
    /// widened to the whole project and a `text` search is never refused.
    #[test]
    fn a_board_search_reads_channel_as_in_and_text_as_query() {
        let read = |v: Value| serde_json::from_value::<BoardSearchArgs>(v);
        let a = read(json!({ "channel": "waves/active", "query": "foo" })).unwrap();
        assert_eq!((a.within.as_deref(), a.query.as_str()), (Some("waves/active"), "foo"));
        let b = read(json!({ "text": "foo" })).unwrap();
        assert_eq!((b.within.as_deref(), b.query.as_str()), (None, "foo"));
        let c = read(json!({ "channel": "dev/", "text": "bar", "limit": 5 })).unwrap();
        assert_eq!((c.within.as_deref(), c.query.as_str(), c.limit), (Some("dev/"), "bar", Some(5)));

        // The canonical names read and are written back as ever.
        let d = read(json!({ "in": "dev/hub", "query": "baz" })).unwrap();
        assert_eq!((d.within.as_deref(), d.query.as_str()), (Some("dev/hub"), "baz"));
        let back = serde_json::to_value(&d).unwrap();
        assert_eq!((back["in"].clone(), back["query"].clone()), (json!("dev/hub"), json!("baz")), "{back}");
        assert!(back.get("channel").is_none() && back.get("text").is_none() && back.get("within").is_none(), "{back}");
        assert_eq!(read(back).unwrap(), d);

        // Both names for one field is refused, never silently one of them.
        for both in [json!({ "in": "dev/", "channel": "ops/", "query": "q" }), json!({ "query": "a", "text": "b" })] {
            let no = read(both.clone()).expect_err("both names").to_string();
            assert!(no.contains("duplicate field"), "{both}: {no}");
        }
        // Still required: neither `query` nor `text` is refused.
        assert!(read(json!({ "channel": "dev/" })).unwrap_err().to_string().contains("missing field `query`"));
    }

    /// An attachment's `file` says it is a reference and uploads nothing,
    /// and takes no sandbox path, within the 160 characters a model is sent
    /// (`FIELD_DESCRIPTION_CHARS`, in the hub).
    #[test]
    fn an_attachments_file_says_it_is_a_reference_never_an_upload() {
        let schema = serde_json::to_value(schemars::schema_for!(BoardAttachment)).unwrap();
        let said = schema["properties"]["file"]["description"].as_str().expect("`file` is described");
        assert!(said.chars().count() <= 160, "{}: {said}", said.chars().count());
        for word in ["Reference", "never uploaded", "`was_`", "`del_`", "no sandbox paths"] {
            assert!(said.contains(word), "{word}: {said}");
        }
    }

    /// B125: the aliases cost the tool's schema nothing: it names `in` and
    /// `query` alone.
    #[test]
    fn a_board_search_schema_names_only_in_and_query() {
        let schema = serde_json::to_value(schemars::schema_for!(BoardSearchArgs)).unwrap();
        let mut keys: Vec<&str> = schema["properties"].as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["before", "in", "limit", "project", "query"], "{schema}");
        assert_eq!(schema["required"], json!(["query"]), "{schema}");
        let text = schema.to_string();
        assert!(!text.contains("\"channel\"") && !text.contains("\"text\"") && !text.contains("within"), "{text}");
    }

    /// The `lease` property of a type's exported schema.
    fn lease_schema<T: JsonSchema>() -> Value {
        let schema = serde_json::to_value(schemars::schema_for!(T)).unwrap();
        schema["properties"]["lease"].clone()
    }

    /// B78: every tool that names a lease says the reducer's bounds in its
    /// schema, from the same constants, so a model never asks for 7200 and
    /// a schema and the reducer can never drift apart.
    #[test]
    fn a_lease_schema_says_the_reducers_bounds() {
        for (name, lease) in [
            ("BoardTaskSpec", lease_schema::<BoardTaskSpec>()),
            ("BoardTaskCreate", lease_schema::<BoardTaskCreate>()),
            ("BoardTaskClaim", lease_schema::<BoardTaskClaim>()),
            ("BoardFence", lease_schema::<BoardFence>()),
        ] {
            assert_eq!(lease["minimum"], json!(BOARD_LEASE_LEAST), "{name}: {lease}");
            assert_eq!(lease["maximum"], json!(BOARD_LEASE_MOST), "{name}: {lease}");
            assert_eq!((lease["minimum"].as_u64(), lease["maximum"].as_u64()), (Some(60), Some(3600)), "{name}: {lease}");
            // Still optional: null passes, only a number is bounded.
            assert!(lease["type"].as_array().is_some_and(|t| t.contains(&json!("integer")) && t.contains(&json!("null"))), "{name}: {lease}");
            let words = lease["description"].as_str().unwrap_or_default();
            assert!(words.contains("60 to 3600"), "{name}: {words}");
        }
        // A plan's tasks carry the same bounds.
        let plan = serde_json::to_value(schemars::schema_for!(BoardTaskPlan)).unwrap();
        let spec = &plan["$defs"]["BoardTaskSpec"]["properties"]["lease"];
        assert_eq!((spec["minimum"].as_u64(), spec["maximum"].as_u64()), (Some(60), Some(3600)), "{plan}");
    }

    /// B78 follow-up: a schedule's repeat and a plan's size say the
    /// reducer's bounds too, from the same constants.
    #[test]
    fn a_schedules_repeat_and_a_plans_size_say_the_reducers_bounds() {
        let schedule = serde_json::to_value(schemars::schema_for!(BoardScheduleArgs)).unwrap();
        let every = &schedule["properties"]["every"];
        assert_eq!(every["minimum"], json!(BOARD_EVERY_LEAST), "{every}");
        assert_eq!(every["minimum"].as_u64(), Some(60), "{every}");
        assert!(every["type"].as_array().is_some_and(|t| t.contains(&json!("null"))), "{every}");
        assert!(every["description"].as_str().unwrap_or_default().contains("at least 60"), "{every}");

        let plan = serde_json::to_value(schemars::schema_for!(BoardTaskPlan)).unwrap();
        let tasks = &plan["properties"]["tasks"];
        assert_eq!((tasks["minItems"].as_u64(), tasks["maxItems"].as_u64()), (Some(1), Some(BOARD_BATCH_MOST as u64)), "{tasks}");
        assert_eq!(tasks["maxItems"].as_u64(), Some(100), "{tasks}");
        assert!(plan["required"].as_array().is_some_and(|r| r.contains(&json!("tasks"))), "{plan}");
    }

    /// B70 follow-up: a long poll's `wait` says the hub's own most in its
    /// schema, the one constant the hub clamps to and the node waits on.
    #[test]
    fn a_long_polls_wait_says_the_hubs_most() {
        assert_eq!((READ_WAIT_MOST, CLAIM_WAIT_MOST), (300, 600));
        for (name, schema, most) in [
            ("BoardReadArgs", serde_json::to_value(schemars::schema_for!(BoardReadArgs)).unwrap(), READ_WAIT_MOST),
            ("BoardTaskClaim", serde_json::to_value(schemars::schema_for!(BoardTaskClaim)).unwrap(), CLAIM_WAIT_MOST),
        ] {
            let wait = &schema["properties"]["wait"];
            let words = wait["description"].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(words.contains(&format!("at most {most}")), "{name}: {wait}");
        }
    }

    #[test]
    fn a_handle_is_role_and_two_or_more_crockford_digits() {
        let all = handle_candidates("workhorse", "thr_01JD0000000000000000000011");
        assert_eq!(all.len(), 12);
        assert!(all[0].starts_with("workhorse-") && all[0].len() == "workhorse-".len() + 2);
        for (n, h) in all.iter().enumerate() {
            assert!(is_handle(h), "{h}");
            assert!(h.bytes().all(|b| !matches!(b, b'i' | b'l' | b'o' | b'u') || h.starts_with("workhorse")), "{h}");
            if n > 0 {
                assert!(h.starts_with(&all[n - 1]));
            }
        }
        assert_eq!(handle_candidates("workhorse", "thr_01JD0000000000000000000011"), all);
        assert!(hue_of(&all[0]) < BOARD_HUES);
        assert!(!all[0].contains('\u{b7}'));
    }

    #[test]
    fn role_names_become_short_prefixes() {
        assert_eq!(role_slug(Some("Reviewer (xhigh)")), "reviewer");
        assert_eq!(role_slug(Some("Hive")), "hive");
        assert_eq!(role_slug(Some("Workhorse")), "workhorse");
        assert_eq!(role_slug(Some("Extraordinarily long")), "extraordi");
        assert_eq!(role_slug(None), "agent");
        assert_eq!(role_slug(Some("   ")), "agent");
    }

    #[test]
    fn a_handle_is_typed_with_a_hyphen_or_the_middle_dot() {
        assert_eq!(normalize_handle("@Workhorse\u{b7}4F"), "workhorse-4f");
        assert!(is_handle("review-9a"));
        assert!(!is_handle("review-9"));
        assert!(!is_handle("alex"));
        assert!(!is_handle("review-il"));
    }

    #[test]
    fn paths_are_lowercase_slash_words_up_to_four_levels() {
        assert_eq!(board_path("#Dev/Hub").unwrap(), "dev/hub");
        assert!(board_path("a/b/c/d").is_ok());
        assert!(board_path("a/b/c/d/e").is_err());
        assert!(board_path("dev//hub").is_err());
        assert!(board_path("-dev").is_err());
        assert!(board_path("dev hub").is_err());
        assert_eq!(BoardScope::parse("dev/").unwrap(), BoardScope::Subtree("dev".into()));
        assert_eq!(BoardScope::parse("*").unwrap(), BoardScope::All);
        let sub = BoardScope::parse("dev/").unwrap();
        assert!(sub.covers("dev") && sub.covers("dev/hub") && !sub.covers("devops"));
        assert!(BoardScope::parse("deploy/prod").unwrap().weight() > BoardScope::parse("deploy/").unwrap().weight());
        assert_eq!(board_slugify("Launch notes!"), "launch-notes");
    }

    /// B124: a segment over 32 characters is refused naming it and its
    /// length, not with the character rule it keeps.
    #[test]
    fn a_long_segment_is_refused_by_its_length() {
        let at = |n: usize| "a".repeat(n);
        let kebab = |n: usize| format!("b124-{}", "x".repeat(n - 5));
        assert_eq!(board_path(&at(32)).unwrap(), at(32));
        assert_eq!(board_path(&format!("waves/{}", kebab(32))).unwrap(), format!("waves/{}", kebab(32)));
        for n in [33, 34] {
            let seg = kebab(n);
            for path in [seg.clone(), format!("waves/{seg}")] {
                let no = board_path(&path).unwrap_err();
                assert_eq!(no, format!("each channel segment is at most 32 characters: `{seg}` is {n}"));
                assert!(!no.contains(BOARD_PATH_RULE), "{no}");
            }
        }
        // The segment named is the one too long, at any level.
        for level in 1..4 {
            let mut segs = vec!["dev".to_owned(); 4];
            segs[level] = format!("level-{level}-{}", "z".repeat(30));
            let no = board_path(&segs.join("/")).unwrap_err();
            assert_eq!(no, format!("each channel segment is at most 32 characters: `{}` is {}", segs[level], segs[level].len()));
        }
        // A long segment that also breaks the character rule is refused by the rule.
        for bad in [format!("dev hub {}", at(30)), format!("-{}", at(40)), format!("waves/{}", "é".repeat(20)), format!("dev/{}_Ü", at(31))] {
            assert!(bad.split('/').any(|seg| seg.len() > 32), "{bad}");
            let no = board_path(&bad).unwrap_err();
            assert!(no.starts_with(BOARD_PATH_RULE) && no.ends_with("is not one"), "{bad}: {no}");
        }
        // A scope, one channel or a subtree, says the same.
        let long = format!("dev/{}", kebab(34));
        let said = format!("each channel segment is at most 32 characters: `{}` is 34", kebab(34));
        assert_eq!(BoardScope::parse(&long).unwrap_err(), said);
        assert_eq!(BoardScope::parse(&format!("{long}/")).unwrap_err(), said);
        assert_eq!(BoardScope::parse(&format!("#{long}")).unwrap_err(), said);
        // Four full segments are over the whole path's 128.
        let four = [at(32), at(32), at(32), at(32)].join("/");
        assert_eq!(four.len(), 131);
        assert_eq!(board_path(&four).unwrap_err(), "a channel path is at most 128 characters");
        // The whole length, then the levels, come before any segment's length.
        let deep = format!("a/b/c/d/{}", at(33));
        assert_eq!(board_path(&deep).unwrap_err(), format!("{BOARD_PATH_RULE}: `{deep}` has 5"));
        let long = format!("{}/{}", at(100), at(30));
        assert_eq!(board_path(&long).unwrap_err(), "a channel path is at most 128 characters");
        // Every segment's characters come before any segment's length: a long
        // segment ahead of a bad one is refused by the rule, in one go.
        for bad in [format!("{}/dev hub", at(33)), format!("dev hub/{}", at(33))] {
            assert_eq!(board_path(&bad).unwrap_err(), format!("{BOARD_PATH_RULE}: `{bad}` is not one"));
        }
    }

    #[test]
    fn labels_match_any_value_and_reserved_keys_are_known() {
        let m = LabelMatch::parse("kind=bug|feature").unwrap();
        let mut labels = BTreeMap::new();
        labels.insert("kind".to_owned(), "feature".to_owned());
        assert!(m.matches(&labels));
        assert!(!LabelMatch::parse("p=1").unwrap().matches(&labels));
        assert!(LabelMatch::parse("kind").unwrap().matches(&labels));
        for key in ["task", "claim", "claim.holder", "claim.until", "sched", "pill.sync"] {
            assert!(is_reserved_label(key), "{key}");
        }
        for key in RESERVED_LABEL_KEYS {
            assert!(is_reserved_label(&key.replace(".*", ".x")), "{key}");
        }
        // Look-alikes: a prefix is matched only with its dot, an exact key
        // only whole.
        for key in ["wake", "review", "tasks", "task.x", "sched.x", "claims", "pill", "pills.x", "claim_x"] {
            assert!(!is_reserved_label(key), "{key}");
        }
        assert!(check_label_key("Kind").is_err() && check_label_key("k.v-2_x").is_ok());
        assert!(check_label_value("a\u{7}b").is_err());
    }

    #[test]
    fn mentions_skip_code_and_take_the_middle_dot() {
        let body = "Ping @workhorse-4f and @review\u{b7}9a, not `@e2e-2c`\n```\n@hive-01\n```\nmail a@b-cd.";
        assert_eq!(mentions_in(body), ["workhorse-4f", "review-9a"]);
    }

    #[test]
    fn terminal_text_shows_control_characters_as_pictures() {
        assert_eq!(terminal_safe("a\u{1b}[31mb\n"), "a\u{241b}[31mb\n");
    }

    #[test]
    fn data_is_checked_against_its_schema() {
        let bench = builtin_schema("bench@1").unwrap();
        assert!(validate_data(&bench, &serde_json::json!({ "name": "pages", "p99_ms": 1.9 }), "data").is_ok());
        assert!(validate_data(&bench, &serde_json::json!({ "p99_ms": 1.9 }), "data").unwrap_err().contains("name"));
        let pr = builtin_schema("pr@1").unwrap();
        assert!(validate_data(&pr, &serde_json::json!({ "number": 184, "state": "bogus" }), "data").is_err());
        assert!(check_schema_name("bench@1").is_ok() && check_schema_name("bench").is_err());
    }

    /// `minLength` and `maxLength` count a string's characters, not its
    /// bytes; `maxItems` bounds a list; both nest through `items` and
    /// `properties`.
    #[test]
    fn lengths_and_item_counts_are_checked() {
        let schema = json!({ "type": "object", "properties": {
            "name": { "type": "string", "minLength": 2, "maxLength": 3 },
            "tags": { "type": "array", "maxItems": 2, "items": { "type": "string", "maxLength": 1 } }
        } });
        let check = |v: Value| validate_data(&schema, &v, "data");
        assert!(check(json!({ "name": "éüö", "tags": ["a", "é"] })).is_ok(), "three characters, six bytes");
        assert!(check(json!({ "name": "é" })).unwrap_err().contains("data.name is shorter than 2"));
        assert!(check(json!({ "name": "abcd" })).unwrap_err().contains("data.name is longer than 3"));
        assert!(check(json!({ "tags": ["a", "b", "c"] })).unwrap_err().contains("data.tags has more than 2 items"));
        assert!(check(json!({ "tags": ["ab"] })).unwrap_err().contains("data.tags[0] is longer than 1"));
        // Not a string or not a list: the length words do not apply.
        assert!(validate_data(&json!({ "maxLength": 1, "maxItems": 0 }), &json!(12345), "data").is_ok());
    }

    /// `handoff@1` is built in: `goal` and `next_action` required, its
    /// lists and strings bounded, each verification's `status` one of four,
    /// and its data held to 6 KiB.
    #[test]
    fn a_handoff_schema_is_built_in_and_bounded() {
        let handoff = builtin_schema("handoff@1").unwrap();
        let good = json!({ "goal": "g", "next_action": "n", "verification_refs": [{ "job_id": "j", "status": "passed" }], "changed_files": ["a.rs"] });
        assert!(validate_data(&handoff, &good, "data").is_ok());
        assert!(validate_data(&handoff, &json!({ "goal": "g" }), "data").unwrap_err().contains("next_action"));
        assert!(validate_data(&handoff, &json!({ "goal": "", "next_action": "n" }), "data").unwrap_err().contains("goal"));
        let bad_ref = json!({ "goal": "g", "next_action": "n", "verification_refs": [{ "job_id": "j", "status": "green" }] });
        assert!(validate_data(&handoff, &bad_ref, "data").unwrap_err().contains("verification_refs[0].status"));
        let no_job = json!({ "goal": "g", "next_action": "n", "verification_refs": [{ "status": "passed" }] });
        assert!(validate_data(&handoff, &no_job, "data").unwrap_err().contains("job_id"));
        let refs = json!({ "goal": "g", "next_action": "n", "verification_refs": vec![json!({ "job_id": "j", "status": "passed" }); 17] });
        assert!(validate_data(&handoff, &refs, "data").unwrap_err().contains("more than 16 items"));
        assert_eq!(builtin_schema_max_bytes("handoff@1"), Some(BOARD_HANDOFF_DATA_MOST));
        assert_eq!(BOARD_HANDOFF_DATA_MOST, 6 * 1024);
        assert_eq!(builtin_schema_max_bytes("bench@1"), None);
        assert!(check_schema_name("handoff@1").is_ok());
        // A wake's parts fit its whole.
        const { assert!(BOARD_WATCH_PREVIEW_BYTES + BOARD_WATCH_DATA_PREVIEW_BYTES < BOARD_WATCH_WAKE_MAX_BYTES); }
    }

    /// `threads` and `latest_only` read as given, `null` as left out, and
    /// are written back only when set.
    #[test]
    fn a_read_of_several_threads_reads_and_writes_back() {
        let asked: BoardReadArgs = serde_json::from_value(json!({ "threads": [3, 7], "latest_only": true, "after": 2 })).unwrap();
        assert_eq!((asked.threads.clone(), asked.latest_only, asked.after), (vec![3, 7], true, Some(2)));
        let back = serde_json::to_value(&asked).unwrap();
        assert_eq!((back["threads"].clone(), back["latest_only"].clone()), (json!([3, 7]), json!(true)));
        let plain = serde_json::to_value(BoardReadArgs::default()).unwrap();
        assert!(plain.get("threads").is_none() && plain.get("latest_only").is_none(), "{plain}");
        assert!(serde_json::from_value::<BoardReadArgs>(json!({ "threads": "3,7" })).is_err());
        assert_eq!(BOARD_READ_THREADS_MOST, 12);
    }

    #[test]
    fn a_member_never_holds_a_tool_that_posts_or_claims() {
        for name in ["board.post", "board.reply", "board.react", "board.post_many", "board.task_claim", "board.task_complete", "board.task_move"] {
            assert!(!member_may(name), "{name}");
        }
        for name in ["board.create_channel", "board.task_create", "board.label", "board.task_unblock", "board.channel_pref"] {
            assert!(member_may(name), "{name}");
        }
    }

    /// MCP Surface Phase 3: `board.task_move` is one flat object with one
    /// plain enum (no `oneOf`, no per-`to` fields): `seq`, `to` and `note`.
    /// It shows neither the claim the hub fills in, which it still reads
    /// under either name, nor `project`, which it still reads.
    #[test]
    fn a_task_move_is_one_flat_object_with_one_enum() {
        let schema = serde_json::to_value(schemars::schema_for!(BoardTaskMove)).unwrap();
        let text = schema.to_string();
        assert!(!text.contains("oneOf") && !text.contains("\"const\""), "{text}");
        let mut properties: Vec<&str> = schema["properties"].as_object().unwrap().keys().map(String::as_str).collect();
        properties.sort_unstable();
        assert_eq!(properties, ["note", "seq", "to"], "{schema}");
        let mut required: Vec<&str> = schema["required"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        required.sort_unstable();
        assert_eq!(required, ["seq", "to"], "{schema}");
        let to = &schema["$defs"]["TaskMoveTo"];
        assert_eq!(to["enum"], serde_json::json!(["completed", "failed", "awaiting_approval", "needs_input", "ready", "canceled"]), "{schema}");

        let read: BoardTaskMove = serde_json::from_value(serde_json::json!({ "seq": 4, "to": "needs_input", "note": "Which region?", "claim": "t", "epoch": 2 })).unwrap();
        assert_eq!((read.to, read.token.as_deref(), read.epoch), (TaskMoveTo::NeedsInput, Some("t"), Some(2)));
        let fence = read.fence(Some(HoldKind::NeedsInput));
        assert_eq!((fence.seq, fence.epoch, fence.token.as_deref(), fence.text.as_deref(), fence.kind, fence.lease), (4, Some(2), Some("t"), Some("Which region?"), Some(HoldKind::NeedsInput), None));
        let settle = read.settle();
        assert_eq!((settle.seq, settle.reason.as_deref()), (4, Some("Which region?")));
        let aliased: BoardTaskMove = serde_json::from_value(serde_json::json!({ "seq": 4, "to": "ready", "token": "t", "project": "prj_01JD0000000000000000000000" })).unwrap();
        assert_eq!(aliased.project.as_ref().map(|p| p.as_str()), Some("prj_01JD0000000000000000000000"));
        assert_eq!(aliased.settle().project, aliased.project);
        assert_eq!((aliased.token.as_deref(), aliased.note.as_deref()), (Some("t"), None));
        assert!(serde_json::from_value::<BoardTaskMove>(serde_json::json!({ "seq": 4, "to": "done" })).is_err(), "only the six");
        // Sent on as the hub filled it: under `claim`, never `token`.
        let sent = serde_json::to_value(&aliased).unwrap();
        assert_eq!(sent, serde_json::json!({ "project": "prj_01JD0000000000000000000000", "seq": 4, "to": "ready", "claim": "t" }));
    }

    /// B103: a tool caller sending `null` for a map or list it leaves
    /// unset (`"labels": null`) is read as having left it out, not refused
    /// with "invalid type: null, expected a map".
    #[test]
    fn a_post_reply_or_schedule_reads_null_labels_as_left_out() {
        use crate::command::Command;

        // The payloads seen failing, as the tool calls sent them.
        let post: Command = serde_json::from_value(json!({
            "name": "board.post",
            "args": { "channel": "waves/active", "body": "x", "labels": null, "project": null, "attachments": null },
        }))
        .expect("board.post with null labels");
        let Command::BoardPost(post) = post else { panic!("{post:?}") };
        assert!(post.labels.is_empty() && post.attachments.is_empty() && post.project.is_none(), "{post:?}");
        assert_eq!(post.channel.as_deref(), Some("waves/active"));

        let reply: Command = serde_json::from_value(json!({
            "name": "board.reply",
            "args": { "thread": 7, "body": "x", "labels": null, "attachments": null },
        }))
        .expect("board.reply with null labels");
        let Command::BoardReply(reply) = reply else { panic!("{reply:?}") };
        assert!(reply.labels.is_empty() && reply.attachments.is_empty(), "{reply:?}");
        assert_eq!(reply.thread, Some(7));

        let schedule: Command = serde_json::from_value(json!({
            "name": "board.schedule",
            "args": { "channel": "ops/deploys", "body": "x", "in": 60, "labels": null, "wake_only": null },
        }))
        .expect("board.schedule with null labels");
        let Command::BoardSchedule(schedule) = schedule else { panic!("{schedule:?}") };
        assert!(schedule.labels.is_empty() && !schedule.wake_only, "{schedule:?}");

        // Null reads the same as left out.
        let left_out: BoardPostArgs = serde_json::from_value(json!({ "body": "x" })).unwrap();
        let null: BoardPostArgs = serde_json::from_value(json!({ "body": "x", "labels": null, "attachments": null })).unwrap();
        assert_eq!(null, left_out);

        // A value given still wins, and an attachment's `size` may be null too.
        let given: BoardPostArgs = serde_json::from_value(json!({
            "body": "x",
            "labels": { "kind": "bug" },
            "attachments": [{ "name": "log", "file": "/tmp/log", "size": null }],
        }))
        .unwrap();
        assert_eq!(given.labels.get("kind").map(String::as_str), Some("bug"));
        assert_eq!((given.attachments.len(), given.attachments[0].size), (1, 0));

        // A wrong type is still refused, and the body is still required.
        for wrong in [json!(["kind=bug"]), json!("kind=bug")] {
            let no = serde_json::from_value::<BoardPostArgs>(json!({ "body": "x", "labels": wrong })).unwrap_err();
            assert!(no.to_string().contains("expected a map"), "{no}");
        }
        assert!(serde_json::from_value::<BoardPostArgs>(json!({ "body": null })).is_err());
        assert!(serde_json::from_value::<BoardPostArgs>(json!({ "labels": null })).is_err());
    }

    /// B103: every other defaulted map, list, bool or string of the board's
    /// arguments reads `null` as left out too.
    #[test]
    fn the_other_board_arguments_read_null_as_left_out() {
        fn same<T: serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(name: &str, base: Value, nulls: &[&str]) {
            let left_out: T = serde_json::from_value(base.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
            let mut with_nulls = base;
            for key in nulls {
                with_nulls[*key] = Value::Null;
            }
            let null: T = serde_json::from_value(with_nulls).unwrap_or_else(|e| panic!("{name} {nulls:?}: {e}"));
            assert_eq!(null, left_out, "{name}");
        }
        same::<BoardCreateChannel>("create_channel", json!({ "path": "dev/hub" }), &["topic"]);
        same::<BoardLabelArgs>("label", json!({ "seq": 1 }), &["set", "unset", "if", "if_unset"]);
        same::<BoardReact>("react", json!({ "seq": 1, "name": "seen" }), &["off"]);
        same::<BoardTaskSpec>("task_spec", json!({ "text": "t" }), &["labels", "needs"]);
        same::<BoardTaskCreate>("task_create", json!({ "channel": "qa", "text": "t" }), &["labels", "needs"]);
        same::<BoardTaskClaim>("task_claim", json!({ "ready": "*" }), &["labels", "from"]);
        same::<BoardScheduleArgs>("schedule", json!({ "body": "x", "in": 60 }), &["labels", "wake_only"]);
        same::<BoardWatchArgs>("watch", json!({ "scope": "*" }), &["on", "filter", "once"]);
        same::<BoardFilter>("filter", json!({}), &["by", "labels"]);
        same::<BoardGrantSet>(
            "grant_set",
            json!({ "project": "prj_01JD0000000000000000000000", "principal": { "kind": "threads" }, "pattern": "*" }),
            &["perms", "remove"],
        );
        same::<BoardListChannels>("list_channels", json!({}), &["archived"]);
        same::<BoardReadArgs>("read", json!({ "channel": "dev/hub" }), &["all", "by", "labels", "threads", "latest_only"]);
        same::<BoardTasksArgs>("tasks", json!({}), &["labels"]);
        same::<BoardOnProject>("on_project", json!({}), &["mine"]);

        // A watch's nested filter takes null on its own lists as well.
        let watch: BoardWatchArgs = serde_json::from_value(json!({ "filter": { "by": null, "labels": null, "text": "deploy" } })).unwrap();
        assert!(watch.filter.by.is_empty() && watch.filter.labels.is_empty() && watch.filter.text.as_deref() == Some("deploy"));

        // Through a flattened field, a wrong type is still refused, never
        // read as the default.
        let no = serde_json::from_value::<BoardReadArgs>(json!({ "labels": "kind=bug" })).unwrap_err();
        assert!(no.to_string().contains("expected a sequence"), "{no}");
        let no = serde_json::from_value::<BoardReadArgs>(json!({ "by": { "me": "x" } })).unwrap_err();
        assert!(no.to_string().contains("expected a sequence"), "{no}");
        let no = serde_json::from_value::<BoardTaskCreate>(json!({ "channel": "qa", "text": "t", "labels": ["kind=bug"] })).unwrap_err();
        assert!(no.to_string().contains("expected a map"), "{no}");
        let no = serde_json::from_value::<BoardTaskCreate>(json!({ "channel": "qa", "text": "t", "needs": "x" })).unwrap_err();
        assert!(no.to_string().contains("expected a sequence"), "{no}");
    }

    /// B103: reading `null` as left out changes no schema: each map and
    /// list still says it is an object or an array, not one that may be null.
    #[test]
    fn null_as_left_out_leaves_the_schemas_as_they_were() {
        for (name, schema, field, kind) in [
            ("BoardPostArgs", serde_json::to_value(schemars::schema_for!(BoardPostArgs)).unwrap(), "labels", "object"),
            ("BoardPostArgs", serde_json::to_value(schemars::schema_for!(BoardPostArgs)).unwrap(), "attachments", "array"),
            ("BoardScheduleArgs", serde_json::to_value(schemars::schema_for!(BoardScheduleArgs)).unwrap(), "labels", "object"),
            ("BoardTaskClaim", serde_json::to_value(schemars::schema_for!(BoardTaskClaim)).unwrap(), "labels", "array"),
        ] {
            let prop = &schema["properties"][field];
            assert_eq!(prop["type"], json!(kind), "{name}.{field}: {prop}");
        }
    }
}
