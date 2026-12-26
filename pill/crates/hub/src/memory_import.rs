//! Bringing past work into Memory: what the connected machines hold, and
//! session files uploaded in the open format.
//!
//! `memory.detect` asks each connected node what it has (the same look
//! first run makes: `crate::setup`) and sums up, harness by harness, the
//! folders of past sessions each keeps.
//!
//! `memory.import_sessions` takes files in the open session format
//! (`docs/sessions-format.md`, `pill_proto::session_format`). Each file is
//! checked line by line, strictly: a file with anything wrong is refused
//! whole, with what is wrong on which line, and nothing of it is kept. A
//! file taken goes into the hub's store of past sessions (`sessions.db`),
//! held whole and indexed for search like a session a node sent, under the
//! upload's own source. Taken again, a session with the same id replaces
//! the one before.

use std::collections::BTreeMap;

use chrono::DateTime;
use pill_proto::session_format::{
    ImportFile, ImportedFile, IMPORT_BATCH_BYTES_MOST, IMPORT_FILES_MOST, IMPORT_FILE_BYTES_MOST, IMPORT_LINE_BYTES_MOST, IMPORT_PROBLEMS_MOST,
    OPEN_SESSION_ID_MOST, OPEN_SESSION_SUFFIX, OPEN_SESSION_VERSION,
};
use pill_proto::wire::{PastEntry, PastFrom, SessionBody, SessionRow, SessionsFrame};
use pill_proto::NodeId;
use serde_json::{Map, Value};

use crate::past::Past;
use crate::registry::Machines;

/// The node uploaded sessions are kept under: no machine's.
pub const UPLOADED_NODE: &str = "nod_00000000000000000000000000";
/// The source uploaded sessions are kept under.
pub const UPLOADED_SOURCE: &str = "uploaded";
/// The most of a first message a session's row keeps.
const FIRST_MOST: usize = 4_000;

pub fn uploaded_node() -> NodeId {
    NodeId::parse(UPLOADED_NODE).expect("the upload's node id is well formed")
}

/// One file read whole and right.
#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub row: SessionRow,
    pub entries: Vec<PastEntry>,
}

/// Problems with a file, at most [`IMPORT_PROBLEMS_MOST`] told.
struct Problems(Vec<String>, usize);

impl Problems {
    fn add(&mut self, line: usize, what: impl Into<String>) {
        if self.0.len() < IMPORT_PROBLEMS_MOST {
            self.0.push(if line == 0 { what.into() } else { format!("line {line}: {}", what.into()) });
        } else {
            self.1 += 1;
        }
    }

    fn done(mut self) -> Vec<String> {
        if self.1 > 0 {
            self.0.push(format!("and {} more", self.1));
        }
        self.0
    }
}

fn time_of(value: &Value) -> Result<i64, String> {
    let text = value.as_str().ok_or("a time is a string, RFC 3339 with a zone")?;
    DateTime::parse_from_rfc3339(text).map(|at| at.timestamp_millis()).map_err(|_| format!("`{text}` is not a time in RFC 3339 with a zone"))
}

/// An optional string field: none, or a string.
fn text_of(object: &Map<String, Value>, field: &str) -> Result<Option<String>, String> {
    match object.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("`{field}` is a string")),
    }
}

fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => text[..at].to_owned(),
        None => text.to_owned(),
    }
}

/// Reads one file of the open format, strictly. `now` stands for times a
/// session does not give.
pub fn parse(name: &str, text: &str, now: i64) -> Result<Parsed, Vec<String>> {
    let mut problems = Problems(Vec::new(), 0);
    if !name.ends_with(OPEN_SESSION_SUFFIX) || name.len() <= OPEN_SESSION_SUFFIX.len() {
        problems.add(0, format!("a session file's name ends in `{OPEN_SESSION_SUFFIX}`"));
    }
    if name.chars().count() > 255 || name.chars().any(char::is_control) {
        problems.add(0, "a file's name is at most 255 characters, with no control characters");
    }
    if text.len() > IMPORT_FILE_BYTES_MOST {
        problems.add(0, format!("a file is at most {} MiB", IMPORT_FILE_BYTES_MOST >> 20));
        return Err(problems.done());
    }
    let body = text.strip_suffix('\n').unwrap_or(text);
    let body = body.strip_suffix('\r').unwrap_or(body);
    if body.trim().is_empty() {
        problems.add(0, "the file is empty: its first line is the session");
        return Err(problems.done());
    }
    let mut head: Option<Map<String, Value>> = None;
    let mut entries: Vec<PastEntry> = Vec::new();
    for (index, line) in body.split('\n').enumerate() {
        let number = index + 1;
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.len() > IMPORT_LINE_BYTES_MOST {
            problems.add(number, format!("a line is at most {} MiB", IMPORT_LINE_BYTES_MOST >> 20));
            continue;
        }
        if line.trim().is_empty() {
            problems.add(number, "a blank line: every line is one JSON object");
            continue;
        }
        let object = match serde_json::from_str::<Value>(line) {
            Ok(Value::Object(object)) => object,
            Ok(_) => {
                problems.add(number, "not a JSON object");
                continue;
            }
            Err(err) => {
                problems.add(number, format!("not JSON: {err}"));
                continue;
            }
        };
        if index == 0 {
            match session_head(&object) {
                Ok(()) => head = Some(object),
                Err(whats) => whats.into_iter().for_each(|what| problems.add(number, what)),
            }
            continue;
        }
        match entry_of(object) {
            Ok(entry) => entries.push(entry),
            Err(whats) => whats.into_iter().for_each(|what| problems.add(number, what)),
        }
    }
    if head.is_some() && entries.is_empty() && problems.0.is_empty() {
        problems.add(0, "the session has no entries: every line after the first is one");
    }
    let Some(head) = head.filter(|_| problems.0.is_empty() && problems.1 == 0) else { return Err(problems.done()) };
    let field = |name: &str| head.get(name).and_then(Value::as_str).map(str::to_owned).filter(|text| !text.trim().is_empty());
    let first = entries.iter().find(|entry| entry.from == Some(PastFrom::Person)).and_then(|entry| entry.text.clone()).unwrap_or_default();
    let title = field("title").unwrap_or_else(|| first.lines().map(str::trim).find(|line| !line.is_empty()).map(|line| cut(line, 120)).unwrap_or_default());
    let times: Vec<i64> = entries.iter().filter_map(|entry| entry.at).collect();
    let began = head.get("started_at").and_then(|at| time_of(at).ok()).or_else(|| times.iter().copied().min());
    let changed = head.get("ended_at").and_then(|at| time_of(at).ok()).or_else(|| times.iter().copied().max()).or(began).unwrap_or(now);
    let row = SessionRow {
        id: field("id").unwrap_or_default(),
        // Each upload is newer than the last: one taken again replaces it.
        version: now.max(1) as u64,
        removed: false,
        path: name.to_owned(),
        title,
        first: cut(&first, FIRST_MOST),
        began,
        changed,
        folder: field("folder"),
        size: text.len() as u64,
        parent: field("parent"),
        group: field("group"),
        tool: field("tool"),
        model: field("model"),
    };
    Ok(Parsed { row, entries })
}

/// The first line: the session.
fn session_head(object: &Map<String, Value>) -> Result<(), Vec<String>> {
    let mut wrong = Vec::new();
    match object.get("pill_session") {
        Some(version) if version.as_u64() == Some(OPEN_SESSION_VERSION) => {}
        Some(version) => wrong.push(format!("`pill_session` is {OPEN_SESSION_VERSION}, the format's version, not {version}")),
        None => wrong.push(format!("the first line is the session: `{{\"pill_session\": {OPEN_SESSION_VERSION}, \"id\": ...}}`")),
    }
    match object.get("id") {
        Some(Value::String(id)) if id.trim().is_empty() => wrong.push("`id` cannot be empty".into()),
        Some(Value::String(id)) if id.chars().count() > OPEN_SESSION_ID_MOST => wrong.push(format!("`id` is at most {OPEN_SESSION_ID_MOST} characters")),
        Some(Value::String(id)) if id.chars().any(char::is_control) => wrong.push("`id` has no control characters".into()),
        Some(Value::String(_)) => {}
        Some(_) => wrong.push("`id` is a string".into()),
        None => wrong.push("the session needs an `id`".into()),
    }
    for field in ["title", "tool", "model", "folder", "group", "parent"] {
        if let Err(what) = text_of(object, field) {
            wrong.push(what);
        }
    }
    for field in ["started_at", "ended_at"] {
        if let Some(at) = object.get(field).filter(|at| !at.is_null()) {
            if let Err(what) = time_of(at) {
                wrong.push(format!("`{field}`: {what}"));
            }
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong)
    }
}

/// A later line: one entry.
fn entry_of(mut object: Map<String, Value>) -> Result<PastEntry, Vec<String>> {
    let mut wrong = Vec::new();
    let text = |field: &str, wrong: &mut Vec<String>| match text_of(&object, field) {
        Ok(value) => value,
        Err(what) => {
            wrong.push(what);
            None
        }
    };
    let note = text("note", &mut wrong);
    let words = text("text", &mut wrong);
    let thinking = text("thinking", &mut wrong);
    let action = text("action", &mut wrong);
    let name = text("name", &mut wrong);
    let tool = text("tool", &mut wrong);
    let input = text("input", &mut wrong);
    let output = text("output", &mut wrong);
    let from = match object.get("from") {
        None | Some(Value::Null) => None,
        Some(Value::String(from)) => match from.as_str() {
            "person" => Some(PastFrom::Person),
            "agent" => Some(PastFrom::Agent),
            "other" => Some(PastFrom::Other),
            other => {
                wrong.push(format!("`from` is `person`, `agent` or `other`, not `{other}`"));
                None
            }
        },
        Some(_) => {
            wrong.push("`from` is a string: `person`, `agent` or `other`".into());
            None
        }
    };
    if note.is_none() {
        if from.is_none() && !object.contains_key("from") {
            wrong.push("an entry needs `from` (`person`, `agent` or `other`), or is a `note`".into());
        }
        if words.is_none() && thinking.is_none() && action.is_none() {
            wrong.push("an entry says something: `text`, `thinking` or `action`".into());
        }
        if from == Some(PastFrom::Other) && name.as_deref().is_none_or(|name| name.trim().is_empty()) {
            wrong.push("an entry from `other` says who: `name`".into());
        }
    }
    let failed = match object.get("failed") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(failed)) => *failed,
        Some(_) => {
            wrong.push("`failed` is true or false".into());
            false
        }
    };
    let at = match object.get("at").filter(|at| !at.is_null()) {
        None => None,
        Some(at) => match time_of(at) {
            Ok(at) => Some(at),
            Err(what) => {
                wrong.push(format!("`at`: {what}"));
                None
            }
        },
    };
    let files = match object.get("files") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(files)) => {
            let mut out = Vec::new();
            for file in files {
                match file.as_str() {
                    Some(path) if path.starts_with('/') || path.split('/').any(|part| part == "..") => {
                        wrong.push(format!("`files` are paths under the session's file, never `{path}`"));
                    }
                    Some(path) => out.push(path.to_owned()),
                    None => wrong.push("`files` is a list of paths".into()),
                }
            }
            out
        }
        Some(_) => {
            wrong.push("`files` is a list of paths".into());
            Vec::new()
        }
    };
    if !wrong.is_empty() {
        return Err(wrong);
    }
    for known in ["from", "name", "text", "thinking", "action", "tool", "input", "output", "failed", "note", "at", "files"] {
        object.remove(known);
    }
    Ok(PastEntry {
        from,
        name,
        text: words,
        thinking,
        action,
        tool,
        input,
        output,
        failed,
        note,
        at,
        files,
        rest: object.into_iter().collect::<BTreeMap<_, _>>(),
    })
}

/// The source a thread's uploads are kept under: its own, apart from the
/// member's ([`UPLOADED_SOURCE`]) and every other thread's, so no session
/// id the member uploads (any non-control text, `:` and all) can ever be
/// one a thread's upload replaces (TP-2 Review 2 R1).
pub fn thread_uploaded_source(thread: &str) -> String {
    format!("{UPLOADED_SOURCE}:{thread}")
}

/// Takes an upload: each file checked on its own, those right kept in the
/// hub's store of past sessions, held whole and searchable. The bounds of
/// the whole upload are checked first, and refuse it all. A thread's
/// upload (TP-2) is kept under its own `namespace` (the thread's id): under
/// its own source ([`thread_uploaded_source`]), each session's id said as
/// `<thread>:<id>`, so taken again it replaces only what that thread
/// uploaded, never the member's sessions (whatever their ids) or another
/// thread's.
pub fn import(past: &Past, files: &[ImportFile], now: i64, namespace: Option<&str>) -> Result<Vec<ImportedFile>, String> {
    if files.is_empty() {
        return Err("name at least one session file: `files`".into());
    }
    if files.len() > IMPORT_FILES_MOST {
        return Err(format!("an upload is at most {IMPORT_FILES_MOST} files; send the rest in another"));
    }
    let bytes: usize = files.iter().map(|file| file.text.len()).sum();
    if bytes > IMPORT_BATCH_BYTES_MOST {
        return Err(format!("an upload is at most {} MiB together; send the rest in another", IMPORT_BATCH_BYTES_MOST >> 20));
    }
    let mut told = Vec::with_capacity(files.len());
    let mut rows = Vec::new();
    let mut bodies = Vec::new();
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    for file in files {
        match parse(&file.name, &file.text, now) {
            Ok(mut parsed) => {
                if let Some(namespace) = namespace {
                    parsed.row.id = format!("{namespace}:{}", parsed.row.id);
                }
                if let Some(before) = ids.get(&parsed.row.id) {
                    told.push(ImportedFile {
                        name: file.name.clone(),
                        accepted: false,
                        id: Some(parsed.row.id.clone()),
                        entries: 0,
                        problems: vec![format!("the session `{}` is in `{before}` too: an id is one session", parsed.row.id)],
                    });
                    continue;
                }
                // Never a secret an agent kept, as from a node's own files.
                parsed.entries.iter_mut().for_each(crate::sealed_args::seal_past);
                ids.insert(parsed.row.id.clone(), file.name.clone());
                told.push(ImportedFile { name: file.name.clone(), accepted: true, id: Some(parsed.row.id.clone()), entries: parsed.entries.len() as u64, problems: Vec::new() });
                bodies.push(SessionBody { id: parsed.row.id.clone(), version: parsed.row.version, from: 0, base: None, entries: parsed.entries, done: true, error: None });
                rows.push(parsed.row);
            }
            Err(problems) => told.push(ImportedFile { name: file.name.clone(), accepted: false, id: None, entries: 0, problems }),
        }
    }
    if !rows.is_empty() {
        let source = match namespace {
            Some(namespace) => thread_uploaded_source(namespace),
            None => UPLOADED_SOURCE.into(),
        };
        let frame = SessionsFrame { source, rows, bodies: Some(bodies) };
        past.take(&uploaded_node(), &frame)?;
    }
    Ok(told)
}

/// The two reads: `memory.detect` and `memory.import_sessions`.
pub(crate) async fn read(way: &crate::way_in::WayIn, actor: &pill_proto::Actor, machines: &Machines, name: &str, args: Value) -> Result<Value, String> {
    let args = if args.is_null() { Value::Object(Map::new()) } else { args };
    let shape = |err: serde_json::Error| format!("the arguments of `{name}`: {err}");
    let past = way.past.get().ok_or("the hub keeps no past sessions yet")?.clone();
    match name {
        "memory.import_sessions" => {
            let asked: pill_proto::MemoryImportArgs = crate::tool_args::from_args(args).map_err(shape)?;
            let now = way.clock.now();
            let namespace = match actor {
                pill_proto::Actor::Thread { thread } => Some(thread.to_string()),
                _ => None,
            };
            let told = tokio::task::spawn_blocking(move || import(&past, &asked.files, now, namespace.as_deref())).await.map_err(|err| err.to_string())??;
            let accepted = told.iter().filter(|file| file.accepted).count();
            Ok(serde_json::json!({ "accepted": accepted, "refused": told.len() - accepted, "files": told }))
        }
        "memory.detect" => {
            let asked: pill_proto::MemoryDetectArgs = crate::tool_args::from_args(args).map_err(shape)?;
            let setup = way.setup.get().ok_or("the hub reads no machines yet")?.clone();
            // A thread is told of the machines a place it may see runs on.
            let seen = crate::files::nodes_seen(&way.record, actor).await?;
            machines.allow_some()?;
            detect(way, &setup, &past, asked.fresh, seen.as_ref(), machines).await
        }
        other => Err(format!("`{other}` is not a read of Memory's")),
    }
}

/// What each connected machine has to bring into Memory: its harnesses and
/// the past sessions each keeps, and what was uploaded already.
async fn detect(way: &crate::way_in::WayIn, setup: &crate::setup::Setup, past: &std::sync::Arc<Past>, fresh: bool, seen: Option<&std::collections::HashSet<pill_proto::NodeId>>, machines: &Machines) -> Result<Value, String> {
    let mut found_on = Vec::new();
    let (mut sessions, mut bytes) = (0u64, 0u64);
    let mut nodes = way.keys.nodes();
    nodes.retain(|node| !node.revoked && crate::files::node_told(seen, &node.id) && machines.allow(&node.id).is_ok());
    nodes.sort_by(|a, b| a.name.cmp(&b.name));
    // Only the workspace's harnesses: an older node's others never shown.
    let known = crate::setup::Known::read(&way.record).await;
    // Every machine is asked at once, and said in the same order: one slow
    // to answer holds up none of the others' answers past its own.
    let asked = nodes.into_iter().map(|node| async move {
        let connected = way.outbox.connected(&node.id);
        let found = match (connected, fresh, setup.last(&node.id)) {
            (_, false, Some(found)) => Some(Ok(found)),
            (true, _, _) => Some(setup.look(&way.outbox, &node.id, Vec::new()).await),
            (false, _, kept) => kept.map(Ok),
        };
        (node, connected, found)
    });
    for (node, connected, found) in futures_util::future::join_all(asked).await {
        let mut harnesses = Vec::new();
        let mut error = None;
        let mut at = None;
        let mut apps = Vec::new();
        match found {
            Some(Ok(mut found)) => {
                at = Some(found.at);
                apps = std::mem::take(&mut found.apps);
                let (found_rows, (count, size)) = harnesses_found(known.keep(found));
                harnesses = found_rows;
                sessions += count;
                bytes += size;
            }
            Some(Err(why)) => error = Some(why),
            None => {}
        }
        let mut machine = serde_json::json!({
            "node": node.id,
            "name": node.name,
            "connected": connected,
            "at": at,
            "harnesses": harnesses,
            "error": error,
        });
        if !apps.is_empty() {
            machine["apps"] = apps.into();
        }
        found_on.push(machine);
    }
    let past = past.clone();
    let (uploaded, _) = tokio::task::spawn_blocking(move || past.ingested(&uploaded_node(), UPLOADED_SOURCE)).await.unwrap_or((0, 0));
    Ok(serde_json::json!({
        "machines": found_on,
        "sessions": sessions,
        "bytes": bytes,
        "uploaded": uploaded,
        "format": {
            "version": OPEN_SESSION_VERSION,
            "suffix": OPEN_SESSION_SUFFIX,
            "example": pill_proto::OPEN_SESSION_EXAMPLE,
            "schema": serde_json::from_str::<Value>(pill_proto::OPEN_SESSION_SCHEMA).unwrap_or(Value::Null),
            "files_most": IMPORT_FILES_MOST,
            "file_bytes_most": IMPORT_FILE_BYTES_MOST,
            "batch_bytes_most": IMPORT_BATCH_BYTES_MOST,
        },
    }))
}

/// A machine's harnesses as Memory shows them, with the past sessions
/// they keep and their bytes. Tools read for their usage alone (Hermes)
/// too: offered here, never in setup, marked `usage_only`, and their stores
/// are no sessions, so they are kept out of the totals. A harness's other
/// folders are said, and counted, only where a node was asked for them
/// ([`crate::setup::MORE_SESSIONS_FEATURE`]).
fn harnesses_found(found: pill_proto::wire::FoundFrame) -> (Vec<Value>, (u64, u64)) {
    let (mut sessions, mut bytes) = (0u64, 0u64);
    let mut harnesses = Vec::new();
    let usage_only = found.usage_only.into_iter().map(|harness| (harness, true));
    for (harness, usage) in found.harnesses.into_iter().map(|harness| (harness, false)).chain(usage_only) {
        for folder in harness.sessions.iter().chain(&harness.sessions_extra).filter(|folder| folder.exists && !usage) {
            sessions += folder.count;
            bytes += folder.bytes;
        }
        let mut row = serde_json::json!({
            "harness": harness.harness,
            "installed": harness.installed,
            "version": harness.version,
            "signed_in": harness.signed_in,
            "sessions": harness.sessions,
            "usage_only": usage,
            "error": harness.error,
        });
        if !harness.sessions_extra.is_empty() {
            row["sessions_extra"] = serde_json::json!(harness.sessions_extra);
        }
        harnesses.push(row);
    }
    (harnesses, (sessions, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A machine's harnesses with a tool read for its usage alone: it is
    /// shown after them, marked so, and its stores are kept out of the
    /// sessions counted; a harness's folder not there counts nothing.
    #[test]
    fn a_tool_read_for_its_usage_alone_is_shown_and_not_counted() {
        use pill_proto::wire::{FolderFound, FoundFrame, HarnessFound};
        let folder = |name: &str, exists: bool, count: u64, bytes: u64| Some(FolderFound { folder: name.into(), exists, count, bytes, ..FolderFound::default() });
        let found = FoundFrame {
            harnesses: vec![
                HarnessFound { harness: "codex".into(), installed: true, sessions: folder("~/.codex/sessions", true, 12, 3_000), ..HarnessFound::default() },
                HarnessFound { harness: "claude-code".into(), installed: true, sessions: folder("~/.claude/projects", false, 99, 99), ..HarnessFound::default() },
            ],
            usage_only: vec![HarnessFound { harness: "hermes".into(), sessions: folder("~/.hermes", true, 2, 50_000), ..HarnessFound::default() }],
            ..FoundFrame::default()
        };
        let (rows, totals) = harnesses_found(found);
        assert_eq!(totals, (12, 3_000), "only the codex sessions: a folder not there and the usage-only stores count nothing");
        let named: Vec<(&str, bool)> = rows.iter().map(|row| (row["harness"].as_str().unwrap(), row["usage_only"].as_bool().unwrap())).collect();
        assert_eq!(named, [("codex", false), ("claude-code", false), ("hermes", true)]);
        assert_eq!(rows[2]["sessions"]["count"], 2, "its stores are still shown");
        assert_eq!(rows[2]["installed"], false);
    }

    /// A harness's other folders are said beside its own and counted with it,
    /// but for one not there and a tool read for its usage alone; with none
    /// the answer has no word of them.
    #[test]
    fn a_harnesss_other_folders_are_shown_and_counted() {
        use pill_proto::wire::{FolderFound, FoundFrame, HarnessFound};
        let folder = |name: &str, exists: bool, count: u64| FolderFound { folder: name.into(), exists, count, bytes: count * 10, ..FolderFound::default() };
        let orca = FolderFound { via: Some("Orca".into()), ..folder("~/.config/orca/x/sessions", true, 5) };
        let found = FoundFrame {
            harnesses: vec![
                HarnessFound {
                    harness: "codex".into(),
                    sessions: Some(folder("~/.codex/sessions", true, 12)),
                    sessions_extra: vec![orca, folder("~/gone", false, 99)],
                    ..HarnessFound::default()
                },
                HarnessFound { harness: "claude-code".into(), sessions: Some(folder("~/.claude/projects", true, 1)), ..HarnessFound::default() },
            ],
            usage_only: vec![HarnessFound { harness: "hermes".into(), sessions_extra: vec![folder("~/.hermes-2", true, 7)], ..HarnessFound::default() }],
            ..FoundFrame::default()
        };
        let (rows, totals) = harnesses_found(found);
        assert_eq!(totals, (18, 180));
        assert_eq!(rows[0]["sessions"]["count"], 12, "its own folder is said as ever");
        assert_eq!((rows[0]["sessions_extra"][0]["via"].as_str(), rows[0]["sessions_extra"][0]["count"].as_u64()), (Some("Orca"), Some(5)));
        assert!(rows[1].get("sessions_extra").is_none());
    }

    /// An older node sends every harness its engine knows, Hermes among
    /// them as a harness too: Memory shows only the workspace's harnesses,
    /// and Hermes once, as read for its usage alone.
    #[test]
    fn an_older_nodes_unshipped_harnesses_are_not_shown_and_hermes_is_usage_only() {
        use pill_proto::wire::{FolderFound, FoundFrame, HarnessFound};
        let found_as = |name: &str| HarnessFound { harness: name.into(), installed: true, ..HarnessFound::default() };
        let found = FoundFrame {
            harnesses: ["claude-code", "devin", "hermes", "cursor", "grok", "fx", "mock", "codex"].into_iter().map(found_as).collect(),
            usage_only: vec![HarnessFound {
                harness: "hermes".into(),
                sessions: Some(FolderFound { folder: "~/.hermes".into(), exists: true, count: 1, bytes: 10, ..FolderFound::default() }),
                ..HarnessFound::default()
            }],
            ..FoundFrame::default()
        };
        let row = |name: &str| -> pill_proto::Harness {
            serde_json::from_value(serde_json::json!({ "name": name, "version": "1", "state": "available", "rev": 1, "created_rev": 1 })).unwrap()
        };
        let (rows, _) = harnesses_found(crate::setup::Known::of(Ok(vec![row("claude-code"), row("codex")])).keep(found));
        let named: Vec<(&str, bool)> = rows.iter().map(|row| (row["harness"].as_str().unwrap(), row["usage_only"].as_bool().unwrap())).collect();
        assert_eq!(named, [("claude-code", false), ("codex", false), ("hermes", true)]);
    }

    const GOOD: &str = "{\"pill_session\": 1, \"id\": \"fix-1\", \"started_at\": \"2026-03-04T09:12:00Z\", \"tool\": \"an editor\"}\n{\"from\": \"person\", \"text\": \"Why is the proxy's address logged?\\nIt should not be.\", \"at\": \"2026-03-04T09:12:00Z\"}\n{\"from\": \"agent\", \"action\": \"Ran the tests\", \"tool\": \"shell\", \"failed\": true, \"kept\": 3}\n{\"note\": \"Compacted\"}\n";

    #[test]
    fn a_file_in_the_open_format_is_read_whole() {
        let parsed = parse("fix-1.session.jsonl", GOOD, 5).expect("it is right");
        assert_eq!(parsed.row.id, "fix-1");
        assert_eq!(parsed.row.title, "Why is the proxy's address logged?");
        assert_eq!(parsed.row.tool.as_deref(), Some("an editor"));
        assert_eq!(parsed.row.began, Some(1_772_615_520_000));
        assert_eq!(parsed.entries.len(), 3);
        assert!(parsed.entries[1].failed);
        assert_eq!(parsed.entries[1].rest["kept"], 3, "anything else on a line is kept");
        assert_eq!(parsed.entries[2].note.as_deref(), Some("Compacted"));
    }

    #[test]
    fn anything_wrong_refuses_the_file_and_says_which_line() {
        let cases: &[(&str, &str, &str)] = &[
            ("x.jsonl", GOOD, "ends in `.session.jsonl`"),
            ("x.session.jsonl", "", "empty"),
            ("x.session.jsonl", "{\"id\": \"a\"}\n{\"from\": \"person\", \"text\": \"hi\"}", "line 1: the first line is the session"),
            ("x.session.jsonl", "{\"pill_session\": 2, \"id\": \"a\"}\n{\"from\": \"person\", \"text\": \"hi\"}", "line 1: `pill_session` is 1"),
            ("x.session.jsonl", "{\"pill_session\": 1}\n{\"from\": \"person\", \"text\": \"hi\"}", "line 1: the session needs an `id`"),
            ("x.session.jsonl", "{\"pill_session\": 1, \"id\": \"a\"}", "no entries"),
            ("x.session.jsonl", "{\"pill_session\": 1, \"id\": \"a\"}\n\n{\"from\": \"person\", \"text\": \"hi\"}", "line 2: a blank line"),
            ("x.session.jsonl", "{\"pill_session\": 1, \"id\": \"a\"}\n{\"from\": \"robot\", \"text\": \"hi\"}", "line 2: `from` is `person`"),
            ("x.session.jsonl", "{\"pill_session\": 1, \"id\": \"a\"}\n{\"from\": \"agent\"}", "line 2: an entry says something"),
            ("x.session.jsonl", "{\"pill_session\": 1, \"id\": \"a\"}\n{\"from\": \"other\", \"text\": \"hi\"}", "line 2: an entry from `other` says who"),
            ("x.session.jsonl", "{\"pill_session\": 1, \"id\": \"a\"}\n{\"from\": \"agent\", \"text\": \"hi\", \"at\": \"yesterday\"}", "line 2: `at`"),
            ("x.session.jsonl", "{\"pill_session\": 1, \"id\": \"a\"}\n[1, 2]", "line 2: not a JSON object"),
            ("x.session.jsonl", "{\"pill_session\": 1, \"id\": \"a\"}\n{\"from\": \"agent\", \"text\": \"hi\", \"files\": [\"../secret\"]}", "line 2: `files`"),
            ("x.session.jsonl", "{\"pill_session\": 1, \"id\": \"a\"}\n{\"from\": \"agent\", \"text\": 3}", "line 2: `text` is a string"),
        ];
        for (name, text, said) in cases {
            let problems = parse(name, text, 5).expect_err(said);
            assert!(problems.iter().any(|problem| problem.contains(said)), "{said}: {problems:?}");
        }
        let many: String = std::iter::once("{\"pill_session\": 1, \"id\": \"a\"}".to_owned()).chain((0..50).map(|_| "{}".to_owned())).collect::<Vec<_>>().join("\n");
        let problems = parse("x.session.jsonl", &many, 5).unwrap_err();
        assert!(problems.len() <= IMPORT_PROBLEMS_MOST + 1 && problems.last().unwrap().starts_with("and "), "{problems:?}");
    }

    #[test]
    fn an_upload_keeps_what_is_right_searchable_and_refuses_the_rest() {
        let dir = std::env::temp_dir().join(format!("pill-import-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let past = Past::open(&dir.join("sessions.db")).unwrap();
        let files = vec![
            ImportFile { name: "fix-1.session.jsonl".into(), text: GOOD.into() },
            ImportFile { name: "again.session.jsonl".into(), text: GOOD.into() },
            ImportFile { name: "bad.session.jsonl".into(), text: "{\"pill_session\": 1, \"id\": \"b\"}\nnot json".into() },
        ];
        let told = import(&past, &files, 1_000, None).unwrap();
        assert_eq!(told.iter().map(|file| file.accepted).collect::<Vec<_>>(), vec![true, false, false]);
        assert!(told[1].problems[0].contains("fix-1.session.jsonl"), "{:?}", told[1]);
        assert!(told[2].problems[0].starts_with("line 2: not JSON"), "{:?}", told[2]);
        let found = past.find("proxy", None, None, 10).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].row.id.as_str(), found[0].source.as_str(), found[0].ingested), ("fix-1", UPLOADED_SOURCE, true));
        // What it says, not only its title, is found.
        assert_eq!(past.find("Compacted", None, None, 10).unwrap().len(), 1, "a note is found");
        assert_eq!(past.find("Ran the tests", None, None, 10).unwrap().len(), 1, "an action is found");
        // Taken again, it replaces the one before.
        let changed = GOOD.replace("an editor", "another editor");
        import(&past, &[ImportFile { name: "fix-1.session.jsonl".into(), text: changed }], 2_000, None).unwrap();
        let found = past.find("proxy", None, None, 10).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].row.tool.as_deref(), Some("another editor"));
        // The bounds of an upload refuse it whole.
        // A thread's upload of the same id is kept under its own name: the
        // member's session stays as it was (TP-2).
        let theirs = GOOD.replace("an editor", "a thread's planted editor");
        let told = import(&past, &[ImportFile { name: "fix-1.session.jsonl".into(), text: theirs.clone() }], 2_500, Some("thr_01JD0000000000000000000001")).unwrap();
        assert_eq!(told[0].id.as_deref(), Some("thr_01JD0000000000000000000001:fix-1"));
        let found = past.find("proxy", None, None, 10).unwrap();
        assert_eq!(found.len(), 2, "{found:?}");
        let members = found.iter().find(|f| f.row.id == "fix-1").expect("the member's");
        assert_eq!(members.row.tool.as_deref(), Some("another editor"), "never replaced by a thread");
        // Taken again by the same thread, only its own is replaced; another
        // thread's is another session.
        import(&past, &[ImportFile { name: "fix-1.session.jsonl".into(), text: theirs }], 2_600, Some("thr_01JD0000000000000000000001")).unwrap();
        import(&past, &[ImportFile { name: "fix-1.session.jsonl".into(), text: GOOD.into() }], 2_700, Some("thr_01JD0000000000000000000002")).unwrap();
        let found = past.find("proxy", None, None, 10).unwrap();
        assert_eq!(found.len(), 3, "{found:?}");
        assert_eq!(found.iter().find(|f| f.row.id == "fix-1").unwrap().row.tool.as_deref(), Some("another editor"));
        // A member's session whose id reads as a thread's own (`<thread>:<id>`)
        // is never replaced by that thread's upload: they are kept under
        // sources apart (TP-2 Review 2 R1).
        let planted = GOOD.replace("an editor", "the member's colon editor").replace("\"id\": \"fix-1\"", "\"id\": \"thr_01JD0000000000000000000001:fix-1\"");
        assert!(planted.contains("thr_01JD0000000000000000000001:fix-1"), "the fixture's id was not rewritten");
        let told = import(&past, &[ImportFile { name: "colon.session.jsonl".into(), text: planted }], 2_800, None).unwrap();
        assert!(told[0].accepted, "{:?}", told[0]);
        import(&past, &[ImportFile { name: "fix-1.session.jsonl".into(), text: GOOD.replace("an editor", "the thread's editor again") }], 2_900, Some("thr_01JD0000000000000000000001")).unwrap();
        let found = past.find("proxy", None, None, 10).unwrap();
        let same_id: Vec<_> = found.iter().filter(|f| f.row.id == "thr_01JD0000000000000000000001:fix-1").collect();
        assert_eq!(same_id.len(), 2, "{found:?}");
        let members = same_id.iter().find(|f| f.source == UPLOADED_SOURCE).expect("the member's own");
        assert_eq!(members.row.tool.as_deref(), Some("the member's colon editor"), "replaced by a thread's upload");
        let threads = same_id.iter().find(|f| f.source == thread_uploaded_source("thr_01JD0000000000000000000001")).expect("the thread's own");
        assert_eq!(threads.row.tool.as_deref(), Some("the thread's editor again"));
        assert!(import(&past, &[], 3_000, None).is_err());
        let big = vec![ImportFile { name: "a.session.jsonl".into(), text: "x".repeat(IMPORT_BATCH_BYTES_MOST + 1) }];
        assert!(import(&past, &big, 3_000, None).unwrap_err().contains("MiB"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
