//! What a list read gives an agent (Hill-Climb Wave 3): each entry
//! `brief` or `full` ([`ReadView`]), only the keys asked for (`fields`),
//! and the whole answer held near [`AGENT_READ_BYTE_CAP`] bytes, with how
//! to read on (`next_cursor`, `remaining`, `note`) when entries were left
//! for the next page.
//!
//! A harness spills a tool's answer to a file past a few KB (Antigravity's
//! ACP, Codex): the model then reads the file, a call later. An answer kept
//! under the cap is read inline. A member's reads (the app, the CLI, a
//! client's `get`) are left whole: they choose `brief`, `fields`, a cursor
//! or a state themselves.
//!
//! [`ToolPayloadStats`] counts what agents' tool calls answered, by tool,
//! and how many went over the cap: kept in memory, never sent anywhere,
//! read in `hub.status` and the socket's `tool_stats`.

use std::collections::HashMap;
use std::sync::Mutex;

use pill_proto::reads::{ReadView, RowCollection};
use pill_proto::wiki::{atx_headings, find_section, no_section, section_end, AtxHeading};
use serde_json::{json, Map, Value};

use crate::job_output::AGENT_READ_ESCAPED;

/// The bytes (compact JSON) an agent's list read is held to: under what
/// Antigravity's ACP and Codex keep inline before they spill to disk.
pub const AGENT_READ_BYTE_CAP: usize = 4_096;

/// Room kept under the cap for what a cut answer says beside its list
/// (`truncated`, `remaining`, `next_cursor`, `note`).
pub const NOTE_RESERVE: usize = 350;

/// The view a read gives. A member's: what it asked, else `full`. An
/// agent's: what it asked; else `full` when it names `fields` (picked from
/// whole entries, never already cut ones) or when the read is `full` for an
/// agent by default (one row by its id); else `brief`. A wiki page's is its
/// own ([`outlined_for_a_thread`]).
pub fn effective_view(explicit: Option<ReadView>, is_agent: bool, has_fields: bool, default_full_for_agent: bool) -> ReadView {
    if !is_agent {
        return explicit.unwrap_or(ReadView::Full);
    }
    match explicit {
        Some(view) => view,
        None if has_fields || default_full_for_agent => ReadView::Full,
        None => ReadView::Brief,
    }
}

/// The keys of `fields` that name something (blank ones dropped).
fn wanted(fields: &[String]) -> Vec<&str> {
    fields.iter().map(|field| field.trim()).filter(|field| !field.is_empty()).collect()
}

/// Whether `fields` names any key at all.
pub fn has_fields(fields: &[String]) -> bool {
    !wanted(fields).is_empty()
}

/// An object kept to the keys `fields` names; anything else, or no key
/// named, as it was.
pub fn select_fields(val: Value, fields: &[String]) -> Value {
    let keep = wanted(fields);
    match val {
        Value::Object(map) if !keep.is_empty() => Value::Object(map.into_iter().filter(|(key, _)| keep.contains(&key.as_str())).collect()),
        other => other,
    }
}

// ---------------------------------------------------- `fields` checked

/// The keys `fields` may name on one list read's entries, in each view:
/// what [`check_fields`] holds a read's `fields` to, so no name is
/// dropped unsaid (an entry answered `{}`).
#[derive(Clone, Debug, Default)]
pub struct EntryKeys {
    /// What one entry is, as a read says it: `a thread's entry`.
    pub entry: String,
    /// A full entry's keys.
    pub full: Vec<String>,
    /// A brief entry's keys.
    pub brief: Vec<String>,
    /// An entry may hold keys beyond these (a flattened map): a name that
    /// is none of them is said, never refused.
    pub open: bool,
    /// Said after the keys when a name is none of them: where what was
    /// asked for is instead.
    pub unknown_hint: Option<String>,
    /// Said after `ask view: "brief"` for a name only a brief entry has:
    /// where a full entry says it.
    pub brief_only_hint: Option<String>,
}

impl EntryKeys {
    /// `entry`'s keys, full and brief.
    pub fn new(entry: &str, full: &[&str], brief: &[&str]) -> EntryKeys {
        EntryKeys {
            entry: entry.to_owned(),
            full: full.iter().map(|key| (*key).to_owned()).collect(),
            brief: brief.iter().map(|key| (*key).to_owned()).collect(),
            ..EntryKeys::default()
        }
    }

    /// The keys the entries on a page hold, added to a view's (`brief` or
    /// full): for an entry whose keys are open, what this page has.
    pub fn observe(&mut self, entries: &[Value], brief: bool) {
        let keys = if brief { &mut self.brief } else { &mut self.full };
        for entry in entries {
            if let Value::Object(map) = entry {
                for key in map.keys() {
                    if !keys.contains(key) {
                        keys.push(key.clone());
                    }
                }
            }
        }
    }
}

/// What [`check_fields`] found: the names that are no key
/// (`unknown_fields`) and what the read says of them (its `note`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldsCheck {
    pub unknown: Vec<String>,
    pub note: Option<String>,
}

impl FieldsCheck {
    /// Puts `unknown_fields` on an answer: before it is measured, so the
    /// page's cap counts it.
    pub fn mark(&self, out: &mut Value) {
        if !self.unknown.is_empty() {
            out["unknown_fields"] = json!(self.unknown);
        }
    }

    /// The bytes its note may add to an answer (beside a paging note, and
    /// its key where there is none): counted in a page's overhead before
    /// [`cap_json_array`], so the page stays under the cap.
    pub fn note_bytes(&self) -> usize {
        self.note.as_ref().map_or(0, |said| json_bytes(&json!(format!("{said}. "))) + ",\"note\":".len())
    }

    /// Says its note in the answer's `note`, before whatever paging note
    /// it holds.
    pub fn say(&self, out: &mut Value) {
        let Some(said) = &self.note else { return };
        out["note"] = json!(match out.get("note").and_then(Value::as_str) {
            Some(paging) => format!("{said}. {paging}"),
            None => format!("{said}."),
        });
    }
}

/// Names, each in backticks, joined by commas.
pub fn ticked<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    names.into_iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")
}

/// A list read's `fields` held to its entries' keys ([`EntryKeys`]) in the
/// view it gives, by the keys an entry has, never by what the page holds:
/// an empty page is checked alike.
///
/// A name that is no key of either view is unknown: where no name is a key
/// of this view and some are unknown, the read is refused, naming the keys
/// there are; else the unknown ones are said (`unknown_fields` and a
/// note). A name that is a key of the other view only (a brief entry's
/// `parent`, a full entry's `history`) is said to want that view. An
/// entry whose keys are open (`EntryKeys::open`) is never refused.
pub fn check_fields(fields: &[String], keys: &EntryKeys, view: ReadView) -> Result<FieldsCheck, String> {
    let named = wanted(fields);
    if named.is_empty() {
        return Ok(FieldsCheck::default());
    }
    let brief = view == ReadView::Brief;
    let (here, there) = if brief { (&keys.brief, &keys.full) } else { (&keys.full, &keys.brief) };
    let has = |set: &[String], name: &str| set.iter().any(|key| key == name);
    let mut unknown: Vec<&str> = Vec::new();
    let mut elsewhere: Vec<&str> = Vec::new();
    let mut usable = 0usize;
    for name in named {
        if has(here, name) {
            usable += 1;
        } else if has(there, name) {
            if !elsewhere.contains(&name) {
                elsewhere.push(name);
            }
        } else if !unknown.contains(&name) {
            unknown.push(name);
        }
    }
    let verb = |names: &[&str]| if names.len() == 1 { "is" } else { "are" };
    let other = if brief { "full" } else { "brief" };
    let mut said = Vec::new();
    if !unknown.is_empty() {
        let only_there: Vec<&str> = there.iter().map(String::as_str).filter(|key| !has(here, key)).collect();
        let also = if only_there.is_empty() { String::new() } else { format!(" (and, in a {other} entry only, {})", ticked(only_there)) };
        said.push(format!("{} {} no key of {}: its keys are {}{also}", ticked(unknown.iter().copied()), verb(&unknown), keys.entry, ticked(here.iter().map(String::as_str))));
        if let Some(hint) = &keys.unknown_hint {
            said.push(hint.clone());
        }
    }
    if !elsewhere.is_empty() {
        let mut line = format!("{} {} in a {other} entry only: ask `view: \"{other}\"`", ticked(elsewhere.iter().copied()), verb(&elsewhere));
        if let Some(hint) = keys.brief_only_hint.as_ref().filter(|_| !brief) {
            line.push_str(", or ");
            line.push_str(hint);
        }
        said.push(line);
    }
    if usable == 0 && !unknown.is_empty() && !keys.open {
        return Err(format!("`fields`: {}.", said.join(". ")));
    }
    Ok(FieldsCheck { unknown: unknown.into_iter().map(str::to_owned).collect(), note: (!said.is_empty()).then(|| said.join(". ")) })
}

/// At most `max_chars` characters of `s`, cut on a character's boundary
/// with `...` after; and whether it was cut.
pub fn truncate_utf8_chars(s: &str, max_chars: usize) -> (String, bool) {
    match s.char_indices().nth(max_chars) {
        None => (s.to_owned(), false),
        Some((at, _)) => (format!("{}...", &s[..at]), true),
    }
}

/// A value's size as a tool answers it: compact JSON.
pub fn json_bytes(value: &Value) -> usize {
    serde_json::to_vec(value).map(|bytes| bytes.len()).unwrap_or(0)
}

/// The first items whose list fits `budget_bytes` less `overhead_bytes`
/// (what the answer holds besides the list), and how many were left. The
/// first is always kept, so a page always moves on.
pub fn cap_json_array(items: Vec<Value>, budget_bytes: usize, overhead_bytes: usize) -> (Vec<Value>, usize) {
    let budget = budget_bytes.saturating_sub(overhead_bytes);
    let total = items.len();
    let mut used = 2; // `[` and `]`
    let mut kept = Vec::with_capacity(total);
    for item in items {
        let size = json_bytes(&item) + usize::from(!kept.is_empty());
        if !kept.is_empty() && used + size > budget {
            break;
        }
        used += size;
        kept.push(item);
    }
    let dropped = total - kept.len();
    (kept, dropped)
}

/// [`cap_json_array`] keeping the last items instead: for a page read
/// backwards (`before`), whose newest entries are at its end.
pub fn cap_json_array_tail(mut items: Vec<Value>, budget_bytes: usize, overhead_bytes: usize) -> (Vec<Value>, usize) {
    items.reverse();
    let (mut kept, dropped) = cap_json_array(items, budget_bytes, overhead_bytes);
    kept.reverse();
    (kept, dropped)
}

/// The most bytes, as sent, one text or list of an entry keeps in a list
/// cut for a thread: so the one entry a page always keeps fits it too.
pub const ENTRY_TEXT_BYTES: usize = 512;

/// `s` in at most `most` bytes of JSON (escaped, without its quotes), cut
/// on a character's boundary with `…` after; and whether it was cut.
pub fn truncate_json_bytes(s: &str, most: usize) -> (String, bool) {
    let room = most.saturating_sub('…'.len_utf8());
    let (mut used, mut keep) = (0, 0);
    for (at, letter) in s.char_indices() {
        used += json_bytes(&json!(letter)) - 2;
        if used > most {
            return (format!("{}…", &s[..keep]), true);
        }
        if used <= room {
            keep = at + letter.len_utf8();
        }
    }
    (s.to_owned(), false)
}

/// An entry's text at `key` held to [`ENTRY_TEXT_BYTES`]; whether it was cut.
pub fn bound_text(entry: &mut Value, key: &str) -> bool {
    let Some(Value::String(text)) = entry.get_mut(key) else { return false };
    let (cut, truncated) = truncate_json_bytes(text, ENTRY_TEXT_BYTES);
    if truncated {
        *text = cut;
    }
    truncated
}

/// An entry's list at `key` held to [`ENTRY_TEXT_BYTES`]: its first ones,
/// each whole (an id or a path cut short names nothing), and
/// `<key>_omitted`, how many were left out, only when some were.
pub fn bound_names(entry: &mut Value, key: &str) {
    let Some(Value::Array(names)) = entry.get_mut(key) else { return };
    let mut used = 0;
    let fit = names
        .iter()
        .take_while(|name| {
            used += json_bytes(name) + 1;
            used <= ENTRY_TEXT_BYTES
        })
        .count();
    let omitted = names.len() - fit;
    if omitted > 0 {
        names.truncate(fit);
        entry[format!("{key}_omitted")] = json!(omitted);
    }
}

/// An entry's list at `key`, newest last, held to its last `keep` entries,
/// in their order, and `<key>_omitted`, how many older ones were left out,
/// only when some were. One already held says the count of them all.
pub fn bound_tail(entry: &mut Value, key: &str, keep: usize) {
    let Some(Value::Array(items)) = entry.get_mut(key) else { return };
    let over = items.len().saturating_sub(keep);
    if over > 0 {
        items.drain(..over);
        let said = format!("{key}_omitted");
        let before = entry.get(&said).and_then(Value::as_u64).unwrap_or(0) as usize;
        entry[said] = json!(before + over);
    }
}

/// Which entries of a list cut for a thread are kept, in their own order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Keep {
    First,
    Last,
}

/// `answer`'s list at `key` held under [`AGENT_READ_BYTE_CAP`] bytes, with
/// `reserve` more for what the caller adds to a cut one. One that fits is
/// left as it is, with nothing said; else as many entries as fit, at least
/// one, with `truncated`, `remaining` (how many of these were left off) and
/// `note`. Gives back how many were left off.
pub fn hold_list(answer: &mut Value, key: &str, keep: Keep, reserve: usize, note: &str) -> usize {
    if json_bytes(answer) <= AGENT_READ_BYTE_CAP {
        return 0;
    }
    let Some(Value::Array(items)) = answer.get_mut(key).map(Value::take) else { return 0 };
    answer[key] = json!([]);
    say_cut(answer, items.len(), note);
    let overhead = json_bytes(answer) + reserve;
    let (kept, dropped) = match keep {
        Keep::First => cap_json_array(items, AGENT_READ_BYTE_CAP, overhead),
        Keep::Last => cap_json_array_tail(items, AGENT_READ_BYTE_CAP, overhead),
    };
    answer[key] = Value::Array(kept);
    answer["remaining"] = json!(dropped);
    dropped
}

/// Says an answer was cut: `remaining` entries left off, and how to read on.
pub fn say_cut(answer: &mut Value, remaining: usize, note: &str) {
    answer["truncated"] = json!(true);
    answer["remaining"] = json!(remaining);
    answer["note"] = json!(note);
}

/// The offset a `cursor` names: `offset:<N>` or `<N>`; none, 0.
pub fn parse_offset_cursor(cursor: Option<&str>) -> Result<usize, String> {
    let Some(text) = cursor.map(str::trim).filter(|text| !text.is_empty()) else { return Ok(0) };
    let number = text.strip_prefix("offset:").unwrap_or(text).trim();
    number.parse::<usize>().map_err(|_| format!("`cursor` {text:?} is not one a read gave: pass `offset:<N>` (its `next_cursor`)"))
}

/// The cursor that reads on from `offset`.
pub fn offset_cursor(offset: usize) -> String {
    format!("offset:{offset}")
}

/// Where a list read sorted newest first by `(rev, id)` reads on from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowsCursor {
    /// Skip this many (`offset:<N>` or `<N>`).
    Offset(usize),
    /// After this row (`rev:<rev>:<id>`): every row older than its `rev`,
    /// or of its `rev` with a greater `id`. A row that changes or leaves the
    /// list between pages moves no other row.
    After { rev: u64, id: String },
}

/// A `record_rows` cursor: `rev:<rev>:<id>` (what a thread's page gives)
/// or an offset ([`parse_offset_cursor`]).
pub fn parse_rows_cursor(cursor: Option<&str>) -> Result<RowsCursor, String> {
    let Some(text) = cursor.map(str::trim).filter(|text| !text.is_empty()) else { return Ok(RowsCursor::Offset(0)) };
    if let Some(rest) = text.strip_prefix("rev:") {
        return match rest.split_once(':') {
            Some((rev, id)) if !id.trim().is_empty() => match rev.trim().parse::<u64>() {
                Ok(rev) => Ok(RowsCursor::After { rev, id: id.trim().to_owned() }),
                Err(_) => Err(format!("`cursor` {text:?} is not one a read gave: pass its `next_cursor` (`rev:<rev>:<id>` or `offset:<N>`)")),
            },
            _ => Err(format!("`cursor` {text:?} is not one a read gave: pass its `next_cursor` (`rev:<rev>:<id>` or `offset:<N>`)")),
        };
    }
    parse_offset_cursor(Some(text)).map(RowsCursor::Offset)
}

/// The cursor that reads on after a row of `rev` and `id`.
pub fn rows_cursor(rev: u64, id: &str) -> String {
    format!("rev:{rev}:{id}")
}

// ------------------------------------------------------------ brief rows

/// Copies `key` from `row` when it holds something (not null, not an empty
/// string, list or object).
fn take(row: &Map<String, Value>, out: &mut Map<String, Value>, key: &str) {
    if let Some(value) = row.get(key).filter(|value| !empty(value)) {
        out.insert(key.to_owned(), value.clone());
    }
}

fn empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

/// `text` under `key`, cut to `max` characters, and `<key>_truncated` when
/// it was. Nothing for an empty text.
fn short(out: &mut Map<String, Value>, key: &str, text: Option<&str>, max: usize) {
    let Some(text) = text.filter(|text| !text.trim().is_empty()) else { return };
    let (cut, truncated) = truncate_utf8_chars(text.trim(), max);
    out.insert(key.to_owned(), json!(cut));
    if truncated {
        out.insert(format!("{key}_truncated"), json!(true));
    }
}

/// A scope said short: the project's id, or `workspace`.
fn scope_of(scope: Option<&Value>) -> Option<Value> {
    let scope = scope?;
    match scope.get("project").filter(|p| !p.is_null()) {
        Some(project) => Some(project.clone()),
        None => scope.get("kind").cloned(),
    }
}

/// A value kept whole if it is small, else said by its `kind` and size.
fn small_or_kind(value: &Value, most: usize) -> Value {
    let bytes = json_bytes(value);
    if bytes <= most {
        return value.clone();
    }
    match value.get("kind") {
        Some(kind) => json!({ "kind": kind, "bytes": bytes }),
        None => json!({ "bytes": bytes }),
    }
}

/// Whether an ask's row is the member's to answer, never Hive's: the gate of
/// `ask.answer` in the record (`reduce::ask::answer_part`), which refuses a
/// Hive thread any ask not raised to Hive (`for_hive`). The owner's own
/// assistant thread still answers it for the owner
/// (`owners_assistant_member`). Held to that gate by
/// `hub/tests/hive/ask_audience.rs`.
fn members_ask(row: &Map<String, Value>) -> bool {
    row.get("for_hive").is_none_or(Value::is_null)
}

/// Says on an ask's whole row, as a thread is told it, that it is the
/// member's to answer (or the owner's assistant's for the owner), not
/// Hive's: `audience: member`, never kept in the record. One raised to Hive
/// is left as it is.
pub fn tell_ask_audience(row: &mut Value) {
    if let Value::Object(row) = row {
        if members_ask(row) {
            row.insert("audience".into(), json!("member"));
        }
    }
}

/// One row of the record as an agent's brief list gives it: the keys that
/// tell rows apart, long text cut short. Collections without their own
/// shape lose their empty values and strings over 200 characters.
pub fn brief_row(collection: RowCollection, row: Value) -> Value {
    let Value::Object(row) = row else { return row };
    let mut out = Map::new();
    let text = |key: &str| row.get(key).and_then(Value::as_str);
    match collection {
        RowCollection::Items => {
            for key in ["id", "project", "outcome", "thread", "title", "state", "holder", "rank"] {
                take(&row, &mut out, key);
            }
            if let Some(claim) = row.get("claim").and_then(Value::as_object) {
                // With no thread where the caller does not see the one that
                // has it (`reads::scrub_item_threads`).
                let mut told = Map::new();
                take(claim, &mut told, "thread");
                told.insert("lease_until".into(), claim.get("lease_until").cloned().unwrap_or(Value::Null));
                out.insert("claim".into(), Value::Object(told));
            }
            // Said stuck: the only sign of it (no item state says so).
            if let Some(stuck) = row.get("stuck").filter(|s| s.is_object()) {
                out.insert("stuck".into(), json!(true));
                short(&mut out, "stuck_reason", stuck.get("reason").and_then(Value::as_str), 120);
            }
            if let Some(waits) = row.get("waits_on").and_then(Value::as_array).filter(|w| !w.is_empty()) {
                out.insert("waits".into(), json!(waits.len()));
            }
            short(&mut out, "body_preview", text("body"), 160);
            // Whether the hub starts it by itself, said either way (a row
            // from before leaves it out when off), and the note it was held
            // back with.
            out.insert("auto_dispatch".into(), json!(row.get("auto_dispatch").and_then(Value::as_bool).unwrap_or(false)));
            short(&mut out, "held_note", text("held_note"), 160);
        }
        RowCollection::Asks => {
            for key in ["id", "state"] {
                take(&row, &mut out, key);
            }
            let parts = row.get("parts").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut kinds: Vec<Value> = Vec::new();
            for part in &parts {
                if let Some(kind) = part.get("spec").and_then(|spec| spec.get("kind")).or_else(|| part.get("kind")).filter(|k| k.is_string()) {
                    if !kinds.contains(kind) {
                        kinds.push(kind.clone());
                    }
                }
            }
            match kinds.len() {
                0 => {}
                1 => {
                    out.insert("kind".into(), kinds.remove(0));
                }
                _ => {
                    out.insert("kind".into(), Value::Array(kinds));
                }
            }
            short(&mut out, "title", text("title"), 160);
            // Where it waits, said whenever set: `for_hive` (with that Hive
            // thread, not in the member's Inbox), `held` (its project paused),
            // `to` (one member's) and `via` (the Hive thread it came through).
            // Without them an agent reads every open ask as the member's.
            for key in ["project", "thread", "item", "for_hive", "held", "to", "via"] {
                take(&row, &mut out, key);
            }
            // And said outright where Hive is refused it (`ask_answer`), not
            // only by leaving `for_hive` out.
            if members_ask(&row) {
                out.insert("audience".into(), json!("member"));
            }
            if row.get("blocking") == Some(&json!(true)) {
                out.insert("blocking".into(), json!(true));
            }
            if let Some(at) = row.get("raised").and_then(|raised| raised.get("at")).filter(|at| at.is_number()) {
                out.insert("created_at".into(), at.clone());
            }
            let answered = parts.iter().filter_map(|part| part.get("answer").and_then(|answer| answer.get("at")).and_then(Value::as_i64)).max();
            if let Some(at) = answered {
                out.insert("answered_at".into(), json!(at));
            }
            if !parts.is_empty() {
                out.insert("parts".into(), json!(parts.len()));
            }
        }
        RowCollection::Threads => {
            for key in ["id", "handle", "title", "state", "role", "project"] {
                take(&row, &mut out, key);
            }
            // A parent the caller may not see is already gone (`Seer::see`
            // in `reads.rs`): name only a real one here.
            if let Some(parent) = row.get("parent").and_then(|parent| parent.get("thread")).filter(|p| p.as_str().is_some_and(|s| !s.is_empty())) {
                out.insert("parent".into(), parent.clone());
            }
            if let Some(at) = row.get("last_at").filter(|at| at.is_number()) {
                out.insert("updated_at".into(), at.clone());
            }
        }
        RowCollection::Roles => {
            for key in ["id", "name", "project_role", "model", "harness", "effort"] {
                take(&row, &mut out, key);
            }
            if row.get("reads_only") == Some(&json!(true)) {
                out.insert("reads_only".into(), json!(true));
            }
            short(&mut out, "text", text("text"), 160);
        }
        RowCollection::Outcomes => {
            for key in ["id", "title", "state", "rank", "project", "parent"] {
                take(&row, &mut out, key);
            }
            let statement = row.get("statement").and_then(|s| s.get("text").or(Some(s))).and_then(Value::as_str);
            short(&mut out, "statement", statement, 160);
        }
        RowCollection::Playbooks => {
            for key in ["id", "name", "version"] {
                take(&row, &mut out, key);
            }
            if let Some(scope) = scope_of(row.get("scope")) {
                out.insert("scope".into(), scope);
            }
            short(&mut out, "guidance", text("guidance"), 160);
            if let Some(steps) = row.get("steps").and_then(Value::as_array).filter(|steps| !steps.is_empty()) {
                out.insert("steps".into(), json!(steps.len()));
            }
        }
        RowCollection::Rules => {
            for key in ["id", "state", "role"] {
                take(&row, &mut out, key);
            }
            // `way`, or `standing`: the tag alone, not what it carries.
            if let Some(kind) = row.get("kind").and_then(|kind| kind.get("kind").or(Some(kind))).filter(|kind| kind.is_string()) {
                out.insert("kind".into(), kind.clone());
            }
            if let Some(scope) = scope_of(row.get("scope")) {
                out.insert("scope".into(), scope);
            }
            short(&mut out, "text", text("text"), 180);
        }
        RowCollection::Routines => {
            for key in ["id", "name", "state"] {
                take(&row, &mut out, key);
            }
            if let Some(state) = row.get("state").and_then(Value::as_str) {
                out.insert("enabled".into(), json!(state == "on"));
            }
            if let Some(when) = row.get("when").filter(|w| !empty(w)) {
                out.insert("when".into(), small_or_kind(when, 160));
            }
            if let Some(scope) = scope_of(row.get("scope")) {
                out.insert("scope".into(), scope);
            }
            if let Some(at) = row.get("last_started").filter(|at| at.is_number()) {
                out.insert("last_run_at".into(), at.clone());
            }
            take(&row, &mut out, "next_at");
        }
        RowCollection::Projects => {
            for key in ["id", "name", "state", "rank"] {
                take(&row, &mut out, key);
            }
            if let Some(icon) = row.get("icon").filter(|icon| !empty(icon) && json_bytes(icon) <= 120) {
                out.insert("icon".into(), icon.clone());
            }
            // What it is for, as an opening says it at most; whole in the
            // full row.
            short(&mut out, "description", text("description"), 160);
        }
        RowCollection::Pages => {
            for key in ["id", "title", "project", "kind"] {
                take(&row, &mut out, key);
            }
            if let Some(last) = row.get("versions").and_then(Value::as_array).and_then(|versions| versions.last()) {
                if let Some(number) = last.get("number") {
                    out.insert("version".into(), number.clone());
                }
                if let Some(at) = last.get("at") {
                    out.insert("updated_at".into(), at.clone());
                }
            }
        }
        _ => return generic_brief(Value::Object(row)),
    }
    Value::Object(out)
}

/// The keys [`brief_row`] may give a row of `collection` that has a brief
/// shape of its own (held to it by a test); none for a collection made
/// brief by [`generic_brief`], whose rows keep their own keys.
pub fn brief_row_keys(collection: RowCollection) -> Option<&'static [&'static str]> {
    Some(match collection {
        RowCollection::Items => &["id", "project", "outcome", "thread", "title", "state", "holder", "rank", "claim", "stuck", "stuck_reason", "stuck_reason_truncated", "waits", "body_preview", "body_preview_truncated", "auto_dispatch", "held_note", "held_note_truncated"],
        RowCollection::Asks => &["id", "state", "kind", "title", "title_truncated", "project", "thread", "item", "for_hive", "held", "to", "via", "audience", "blocking", "created_at", "answered_at", "parts"],
        RowCollection::Threads => &["id", "handle", "title", "state", "role", "project", "parent", "updated_at"],
        RowCollection::Roles => &["id", "name", "project_role", "model", "harness", "effort", "reads_only", "text", "text_truncated"],
        RowCollection::Outcomes => &["id", "title", "state", "rank", "project", "parent", "statement", "statement_truncated"],
        RowCollection::Playbooks => &["id", "name", "version", "scope", "guidance", "guidance_truncated", "steps"],
        RowCollection::Rules => &["id", "state", "role", "kind", "scope", "text", "text_truncated"],
        RowCollection::Routines => &["id", "name", "state", "enabled", "when", "scope", "last_run_at", "next_at"],
        RowCollection::Projects => &["id", "name", "state", "rank", "icon", "description", "description_truncated"],
        RowCollection::Pages => &["id", "title", "project", "kind", "version", "updated_at"],
        _ => return None,
    })
}

/// The keys `fields` may name on a row of `collection` ([`check_fields`]):
/// its type's own ([`RowCollection::row_keys`]) when full; brief, those of
/// its brief shape ([`brief_row_keys`]), else its own. A node's row may be
/// told with its `update` under way beside its type's own
/// (`crate::nodes::update_told`): a key of it whether one is or not. So is
/// an ask's `audience` ([`tell_ask_audience`]).
pub fn row_entry_keys(collection: RowCollection) -> EntryKeys {
    let (mut full, open) = collection.row_keys();
    if collection == RowCollection::Nodes {
        full.push("update".to_owned());
    }
    if collection == RowCollection::Asks {
        full.push("audience".to_owned());
    }
    let brief = match brief_row_keys(collection) {
        Some(keys) => keys.iter().map(|key| (*key).to_owned()).collect(),
        None => full.clone(),
    };
    let name = serde_json::to_value(collection).ok().and_then(|name| name.as_str().map(str::to_owned)).unwrap_or_default();
    EntryKeys { entry: format!("a row of `{name}`"), full, brief, open, ..EntryKeys::default() }
}

/// Any entry made brief: its empty values dropped, a string over 200
/// characters cut (`<key>_truncated` for one at the top), and strings
/// deeper down cut the same way.
pub fn generic_brief(row: Value) -> Value {
    let Value::Object(row) = row else { return row };
    let mut out = Map::new();
    for (key, value) in row {
        if empty(&value) {
            continue;
        }
        match value {
            Value::String(text) => {
                let (cut, truncated) = truncate_utf8_chars(&text, 200);
                out.insert(key.clone(), json!(cut));
                if truncated {
                    out.insert(format!("{key}_truncated"), json!(true));
                }
            }
            mut other => {
                cut_strings(&mut other, 200);
                out.insert(key, other);
            }
        }
    }
    Value::Object(out)
}

/// Every string anywhere in `value` cut to `max` characters.
fn cut_strings(value: &mut Value, max: usize) {
    match value {
        Value::String(text) => {
            let (cut, truncated) = truncate_utf8_chars(text, max);
            if truncated {
                *text = cut;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| cut_strings(item, max)),
        Value::Object(map) => map.values_mut().for_each(|item| cut_strings(item, max)),
        _ => {}
    }
}

// ------------------------------------------------------------ the board

/// The most characters of a message's body a brief read gives.
pub const BOARD_BODY_CHARS: usize = 280;
/// A message's `data` larger than this is said by its size alone.
pub const BOARD_DATA_BYTES: usize = 256;

/// A board message (as `board.rs` already made it lean for a thread) made
/// brief: its body cut to [`BOARD_BODY_CHARS`] (`body_truncated`, with the
/// whole body's `body_bytes`), attachments by name, large `data` by size,
/// acknowledgements counted; its post id and parent id dropped (its `seq`
/// and `root_seq` say them).
/// Says whether its body was cut.
pub fn brief_board_post(post: &mut Value) -> bool {
    let Value::Object(map) = post else { return false };
    let mut cut = false;
    for key in ["id", "parent", "by"] {
        map.remove(key);
    }
    if let Some(body) = map.get("body").and_then(Value::as_str).map(str::to_owned) {
        let (short, truncated) = truncate_utf8_chars(&body, BOARD_BODY_CHARS);
        if truncated {
            map.insert("body".into(), json!(short));
            map.insert("body_truncated".into(), json!(true));
            map.insert("body_bytes".into(), json!(body.len()));
            cut = true;
        }
    }
    if let Some(Value::Array(attachments)) = map.get("attachments") {
        let names: Vec<Value> = attachments.iter().map(|a| a.get("name").cloned().unwrap_or_else(|| a.clone())).collect();
        map.insert("attachments".into(), Value::Array(names));
    }
    if let Some(data) = map.get("data") {
        let bytes = json_bytes(data);
        if bytes > BOARD_DATA_BYTES {
            map.remove("data");
            map.insert("data_bytes".into(), json!(bytes));
        }
    }
    if let Some(Value::Object(acks)) = map.get("acks") {
        let count: usize = acks.values().map(|who| who.as_array().map_or(1, Vec::len)).sum();
        map.insert("acks".into(), json!(count));
    }
    cut
}

// --------------------------------------------------- the threads index

/// One thread of the index made brief: no history, no attribution
/// (`source`), its lineage said by its parent alone, its description cut
/// to 160 characters and its focus paths to the first six.
pub fn brief_index_entry(entry: &mut Value) {
    let Value::Object(map) = entry else { return };
    map.remove("history");
    map.remove("source");
    if let Some(lineage) = map.remove("lineage") {
        if let Some(parent) = lineage.get("parent").filter(|p| !p.is_null()) {
            map.insert("parent".into(), parent.clone());
        }
    }
    if let Some(Value::Object(current)) = map.get_mut("current") {
        if let Some(desc) = current.get("short_desc").and_then(Value::as_str).map(str::to_owned) {
            let (cut, truncated) = truncate_utf8_chars(&desc, 160);
            if truncated {
                current.insert("short_desc".into(), json!(cut));
                current.insert("short_desc_truncated".into(), json!(true));
            }
        }
        if let Some(Value::Array(paths)) = current.get_mut("focus_paths") {
            if paths.len() > 6 {
                let more = paths.len() - 6;
                paths.truncate(6);
                current.insert("focus_paths_more".into(), json!(more));
            }
        }
    }
    map.retain(|_, value| !value.is_null());
}

// ------------------------------------------------------------- Memory

/// The most characters of a transcript piece's text a brief read gives.
pub const PIECE_TEXT_CHARS: usize = 300;

/// A transcript piece made brief: its thread and source dropped (the read
/// says them once), its nulls dropped, and every string in it longer than
/// [`PIECE_TEXT_CHARS`] cut (`text_truncated`, with `text_bytes` the
/// bytes of what was cut).
pub fn brief_piece(piece: &mut Value) {
    let Value::Object(map) = piece else { return };
    map.remove("thread");
    map.remove("source");
    crate::reads::strip_nulls(piece);
    let mut cut_bytes = 0usize;
    cut_long(piece, PIECE_TEXT_CHARS, &mut cut_bytes);
    if cut_bytes > 0 {
        if let Value::Object(map) = piece {
            map.insert("text_truncated".into(), json!(true));
            map.insert("text_bytes".into(), json!(cut_bytes));
        }
    }
}

/// Cuts each string over `max` characters, adding up the bytes of the
/// strings it cut.
fn cut_long(value: &mut Value, max: usize, cut_bytes: &mut usize) {
    match value {
        Value::String(text) => {
            let (cut, truncated) = truncate_utf8_chars(text, max);
            if truncated {
                *cut_bytes += text.len();
                *text = cut;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| cut_long(item, max, cut_bytes)),
        Value::Object(map) => map.values_mut().for_each(|item| cut_long(item, max, cut_bytes)),
        _ => {}
    }
}

// --------------------------------------------------------------- wiki

/// A page of the wiki's index made brief: slug, title, summary, version,
/// freshness, `body_bytes`, and `pinned`, `archived`, `stale_reason`,
/// `over_soft_limit` or `watch_paths` (the files it is about) only when
/// set. Its `review_paths` (those that changed since it was checked, up to
/// 32) are a full entry's, or `fields`': every thread's index would pay for
/// them.
pub fn brief_wiki_entry(entry: Value) -> Value {
    let Value::Object(row) = entry else { return entry };
    let mut out = Map::new();
    for key in ["slug", "title", "summary", "version", "freshness"] {
        take(&row, &mut out, key);
    }
    for key in ["pinned", "archived"] {
        if row.get(key) == Some(&json!(true)) {
            out.insert(key.into(), json!(true));
        }
    }
    take(&row, &mut out, "stale_reason");
    // Its size always (an empty stub is 0), and past the soft limit only
    // when it is: oversized pages and stubs are seen from a brief index.
    take(&row, &mut out, "body_bytes");
    if row.get("over_soft_limit") == Some(&json!(true)) {
        out.insert("over_soft_limit".into(), json!(true));
    }
    // Which files a page is about: one that watches none pays no byte.
    take(&row, &mut out, "watch_paths");
    Value::Object(out)
}

/// The most characters of a page's body a brief `wiki.read` previews.
pub const WIKI_PREVIEW_CHARS: usize = 600;

/// A `wiki.read` answer made brief: the page's metadata, its headings
/// ([`listed_headings`]), and the first [`WIKI_PREVIEW_CHARS`] characters
/// of its body. A cut preview's note says how to read on: a page past the
/// soft limit ([`pill_proto::WIKI_BODY_SOFT`]) one heading at a time
/// first, any other whole first. An earlier version (`revision`) is made
/// brief alike, its note naming the version to read on with: without it, the
/// page as it is now would be answered.
pub fn brief_wiki_page(answer: &mut Value) {
    let key = if answer.get("page").is_some() { "page" } else { "revision" };
    let Some(Value::Object(page)) = answer.get_mut(key) else { return };
    let Some(Value::String(body)) = page.remove("body") else { return };
    let (preview, truncated) = truncate_utf8_chars(&body, WIKI_PREVIEW_CHARS);
    put_headings(page, listed_headings(&atx_headings(&body)));
    page.insert("preview".into(), json!(preview));
    page.insert("body_bytes".into(), json!(body.len()));
    if truncated {
        page.insert("preview_truncated".into(), json!(true));
        let version = page.get("version").and_then(Value::as_u64);
        answer["note"] = if let ("revision", Some(version)) = (key, version) {
            json!(format!("a preview of version {version} ({} bytes): pass version={version} with section=\"<heading>\" (shown in headings) for one section, or with view=\"full\" for the whole body", body.len()))
        } else if body.len() > pill_proto::WIKI_BODY_SOFT {
            json!(format!("oversized page ({} bytes): read one heading at a time with section=\"<heading>\" (shown in headings), or omit view for the whole body", body.len()))
        } else {
            json!("a preview: read it again with view=\"full\" (the default) for the whole body, or pass section=\"<heading>\" for one section")
        };
    }
}

/// Whether a thread's `wiki.read` that names no `view` and no `section` is
/// answered with the page's outline (Hill-Climb Wave 24B): its body is past
/// [`AGENT_READ_ESCAPED`] bytes as sent, and has two headings or more, so
/// there is one to choose with `section`.
pub fn outlined_for_a_thread(answer: &Value) -> bool {
    let Some(Value::String(body)) = answer["page"].get("body") else { return false };
    escaped_over(body) && atx_headings(body).len() >= 2
}

/// Whether a body takes more than [`AGENT_READ_ESCAPED`] bytes in JSON,
/// without its quotes.
fn escaped_over(body: &str) -> bool {
    body.len() > AGENT_READ_ESCAPED || json_bytes(&json!(body)) - 2 > AGENT_READ_ESCAPED
}

/// How many of a page's source threads and commits a thread is given.
const WIKI_PROVENANCE_TAIL: usize = 3;
/// A page's lists of where its words came from, newest last.
const WIKI_PROVENANCE: [&str; 2] = ["source_threads", "source_commits"];

/// A thread's `wiki.read`, whatever its view, with the newest
/// [`WIKI_PROVENANCE_TAIL`] of the page's source threads and commits (Hill-Climb
/// Wave 29A). Sent back in a `wiki.write`, which only adds to them, they
/// take none away. An earlier version (`revision`) has neither.
pub fn cap_wiki_read_provenance(answer: &mut Value) {
    let Some(page) = answer.get_mut("page") else { return };
    for key in WIKI_PROVENANCE {
        bound_tail(page, key, WIKI_PROVENANCE_TAIL);
    }
}

/// The most bytes, as sent, an outline over its size keeps of its preview.
const OUTLINE_PREVIEW_BYTES: usize = 2 * 1024;

/// [`brief_wiki_page`] as a thread reads it, by default or asked. Of a page
/// it is not given whole when it leaves `view` out, the note never says to
/// leave it out: that would answer the same outline again.
///
/// The outline itself, a page's or an earlier version's (`revision`), is
/// held to [`AGENT_READ_ESCAPED`] bytes, asked or not, so `brief` never
/// lists less than leaving `view` out does: headings, a flag's reason,
/// watched paths and what a version says it changed are of any length. Its
/// provenance goes first, then its last headings, counted in
/// `headings_more`; those listed stay whole, so `section` can name them,
/// but for one past [`ENTRY_TEXT_BYTES`]. Words cut from an answer with no
/// note yet (a body previewed whole) are given one: `view=\"full\"`, and
/// of an earlier version which.
pub fn brief_wiki_page_for_a_thread(answer: &mut Value) {
    let long = answer["page"].get("body").and_then(Value::as_str).filter(|body| escaped_over(body)).map(str::len);
    brief_wiki_page(answer);
    answer["view"] = json!(ReadView::Brief);
    if let Some(bytes) = long {
        answer["note"] = json!(format!("an outline and preview of a {bytes}-byte page, not its body: pass section=\"<heading>\" (shown in headings) for one section, or view=\"full\" for the whole body"));
    }
    if json_bytes(answer) <= AGENT_READ_ESCAPED {
        return;
    }
    let key = if answer.get("page").is_some() { "page" } else { "revision" };
    let unsaid = answer.get("note").is_none();
    let Some(page) = answer.get_mut(key).filter(|page| page["headings"].is_array()) else { return };
    let mut cut_words = false;
    for text in ["stale_reason", "change_summary", "superseded"] {
        cut_words |= bound_text(page, text);
    }
    for key in ["watch_paths", "review_paths", "retention_sources"] {
        bound_names(page, key);
    }
    // The newest, and as many of them as fit: a commit is of any length.
    // The commits that flagged it are newest last too.
    for key in WIKI_PROVENANCE.into_iter().chain(["review_commits"]) {
        for keep in (0..=WIKI_PROVENANCE_TAIL).rev() {
            bound_tail(page, key, keep);
            if json_bytes(&page[key]) <= ENTRY_TEXT_BYTES {
                break;
            }
        }
    }
    if let (cut, true) = truncate_json_bytes(page["preview"].as_str().unwrap_or_default(), OUTLINE_PREVIEW_BYTES) {
        page["preview"] = json!(cut);
        page["preview_truncated"] = json!(true);
        cut_words = true;
    }
    let Value::Array(mut headings) = page["headings"].take() else { return };
    for heading in &mut headings {
        if let (cut, true) = truncate_json_bytes(heading.as_str().unwrap_or_default(), ENTRY_TEXT_BYTES) {
            *heading = json!(cut);
            cut_words = true;
        }
    }
    // Measured with a count of them all, which is never shorter.
    let more = page["headings_more"].as_u64().unwrap_or(0) as usize;
    page["headings"] = json!([]);
    page["headings_more"] = json!(more + headings.len());
    // Measured with its note too, taken back if nothing was cut.
    if unsaid {
        let version = page.get("version").and_then(Value::as_u64);
        answer["note"] = match (key, version) {
            ("revision", Some(version)) => json!(format!("cut to fit: pass version={version} with view=\"full\" for all of it")),
            _ => json!("cut to fit: pass view=\"full\" for all of it"),
        };
    }
    let overhead = json_bytes(answer);
    let (kept, dropped) = cap_json_array(headings, AGENT_READ_ESCAPED, overhead);
    let page = &mut answer[key];
    page["headings"] = json!(kept);
    page["headings_more"] = json!(more + dropped);
    if more + dropped == 0 {
        if let Value::Object(page) = page {
            page.remove("headings_more");
        }
    }
    if unsaid && !cut_words && dropped == 0 {
        if let Value::Object(answer) = answer {
            answer.remove("note");
        }
    }
}

/// The most headings a page's `headings` lists.
pub const WIKI_HEADINGS_LISTED: usize = 60;

/// A `wiki.read` answer held to one heading's section (`section`): the
/// ATX heading whose words are `requested`'s (in any case, with any `#`s
/// it names holding its level too), through the next heading of the same
/// or a higher level outside code fences, or the end of the page.
///
/// The words as written are matched first, so a heading that itself
/// holds ` > ` or ` #2` is found as it is; the first of several alike is
/// read, the note saying which of how many and how to ask for the next.
/// Only when nothing matches so are `Parent > Child` (each part a heading
/// among the matched one's ancestors, in order) and a trailing ` #N` (the
/// Nth match, from 1) read. The page (or the earlier version read) says
/// the heading it matched, the section's and the whole body's bytes and
/// the page's headings ([`listed_headings`]); the note how to read on. None
/// matched: refused, naming the page's headings, or saying it has none.
pub fn section_wiki_page(answer: &mut Value, requested: &str) -> Result<(), String> {
    let key = if answer.get("page").is_some_and(|page| page.get("body").is_some()) { "page" } else { "revision" };
    let Some(Value::Object(page)) = answer.get_mut(key) else { return Ok(()) };
    let Some(Value::String(body)) = page.get("body") else { return Ok(()) };
    let headings = atx_headings(body);
    let Some(found) = find_section(&headings, requested) else {
        return Err(no_section(&headings, requested));
    };
    let matched = &headings[found.at];
    let end = section_end(body, &headings, found.at);
    let slice = body[matched.start..end].trim_end().to_owned();
    let heading = matched.line.to_owned();
    let whole = body.len();
    let note = match found.of {
        1 => format!("section `{heading}` ({} of {whole} bytes); pass another heading in `section` or omit `section` for the whole page", slice.len()),
        of => {
            let next = if found.nth < of { found.nth + 1 } else { 1 };
            format!(
                "section `{heading}` (occurrence {} of {of}, {} of {whole} bytes); pass `{} #{next}` or another heading in `section`, or omit `section` for the whole page",
                found.nth,
                slice.len(),
                found.base
            )
        }
    };
    let listed = listed_headings(&headings);
    put_headings(page, listed);
    page.insert("section_bytes".into(), json!(slice.len()));
    page.insert("body".into(), Value::String(slice));
    page.insert("section".into(), json!(heading));
    page.insert("body_bytes".into(), json!(whole));
    answer["note"] = json!(note);
    Ok(())
}

/// A page's `headings`: its ATX headings as written, each one a `section`
/// can name, at most [`WIKI_HEADINGS_LISTED`]; and how many more there
/// are when that cuts them (`pill_proto::listed_headings`).
fn listed_headings(headings: &[AtxHeading<'_>]) -> (Vec<Value>, usize) {
    let (listed, more) = pill_proto::listed_headings(headings, WIKI_HEADINGS_LISTED);
    (listed.into_iter().map(|line| json!(line)).collect(), more)
}

/// A page given its `headings` ([`listed_headings`]), and `headings_more`
/// when some were left out.
fn put_headings(page: &mut serde_json::Map<String, Value>, (listed, more): (Vec<Value>, usize)) {
    page.insert("headings".into(), Value::Array(listed));
    if more > 0 {
        page.insert("headings_more".into(), json!(more));
    }
}

// --------------------------------------------------- payload statistics

/// What agents' calls of one tool answered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct ToolPayloadBucket {
    pub calls: u64,
    pub oversized_calls: u64,
    pub total_bytes: u64,
    pub max_bytes: u64,
}

/// What agents' tool calls answered, by tool (and `record_rows` by
/// collection too, as `record_rows:<collection>`), since the hub started:
/// in memory alone, never sent anywhere.
#[derive(Debug, Default)]
pub struct ToolPayloadStats {
    buckets: Mutex<HashMap<String, ToolPayloadBucket>>,
}

/// The bucket of a call of a tool the hub does not have.
pub const UNKNOWN_TOOL: &str = "(unknown)";

/// How many tools `hub.status` names.
pub const STATUS_TOP_TOOLS: usize = 15;

impl ToolPayloadStats {
    /// One agent's call of `tool` answered `bytes`, with its arguments.
    /// `tool` is a tool the hub has, or [`UNKNOWN_TOOL`] (the caller
    /// checks: never a name an agent made up, so the buckets stay bounded);
    /// a `record_rows` call is counted under its collection too, only one
    /// that names a real [`RowCollection`]. An oversized answer is said on
    /// the hub's log the first time a bucket goes over, and again when it
    /// sets a new largest or its count of oversized calls doubles: never
    /// for every call.
    pub fn record(&self, tool: &str, arguments: &Value, bytes: usize) {
        let mut keys = vec![tool.to_owned()];
        if tool == "record_rows" {
            if let Ok(collection) = serde_json::from_value::<RowCollection>(arguments.get("collection").cloned().unwrap_or(Value::Null)) {
                if let Some(name) = serde_json::to_value(collection).ok().and_then(|name| name.as_str().map(str::to_owned)) {
                    keys.push(format!("record_rows:{name}"));
                }
            }
        }
        let oversized = bytes > AGENT_READ_BYTE_CAP;
        let mut said = None;
        {
            let mut buckets = self.buckets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for key in &keys {
                let bucket = buckets.entry(key.clone()).or_default();
                let new_max = bytes as u64 > bucket.max_bytes;
                bucket.calls += 1;
                bucket.total_bytes += bytes as u64;
                bucket.max_bytes = bucket.max_bytes.max(bytes as u64);
                if oversized {
                    bucket.oversized_calls += 1;
                    if said.is_none() && (new_max || bucket.oversized_calls.is_power_of_two()) {
                        said = Some((key.clone(), bucket.oversized_calls));
                    }
                }
            }
        }
        // Said on the hub's own log, as its other lines are (the hub keeps
        // no `tracing` subscriber): local alone, never sent anywhere. The key
        // is the hub's own name for the tool, never the caller's words.
        if let Some((key, times)) = said {
            eprintln!("pill-hub: tool_payload tool={key} bytes={bytes} threshold={AGENT_READ_BYTE_CAP} oversized_calls={times}: tool payload exceeded inline cap");
        }
    }

    /// Every bucket, by its key.
    pub fn snapshot(&self) -> HashMap<String, ToolPayloadBucket> {
        self.buckets.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// The whole picture (the socket's `tool_stats`): each tool and
    /// collection, sorted as `hub.status` sorts them.
    pub fn full(&self) -> Value {
        let (totals, sorted) = self.sorted();
        json!({
            "threshold_bytes": AGENT_READ_BYTE_CAP,
            "total_calls": totals.calls,
            "oversized_calls": totals.oversized_calls,
            "spill_rate_pct": rate(&totals),
            "tools": sorted.into_iter().map(|(key, b)| entry(&key, &b)).collect::<Vec<_>>(),
        })
    }

    /// What `hub.status` says: the totals over tools (never the
    /// collections twice) and the [`STATUS_TOP_TOOLS`] tools that spilled
    /// most.
    pub fn summary(&self) -> Value {
        let (totals, sorted) = self.sorted();
        json!({
            "threshold_bytes": AGENT_READ_BYTE_CAP,
            "total_calls": totals.calls,
            "oversized_calls": totals.oversized_calls,
            "spill_rate_pct": rate(&totals),
            "top_tools": sorted.into_iter().take(STATUS_TOP_TOOLS).map(|(key, b)| entry(&key, &b)).collect::<Vec<_>>(),
        })
    }

    /// The totals over tools alone (a `record_rows:<collection>` key is
    /// already in `record_rows`), and every key, most spilled first, then
    /// largest.
    fn sorted(&self) -> (ToolPayloadBucket, Vec<(String, ToolPayloadBucket)>) {
        let snapshot = self.snapshot();
        let mut totals = ToolPayloadBucket::default();
        for (key, bucket) in &snapshot {
            if !key.contains(':') {
                totals.calls += bucket.calls;
                totals.oversized_calls += bucket.oversized_calls;
                totals.total_bytes += bucket.total_bytes;
                totals.max_bytes = totals.max_bytes.max(bucket.max_bytes);
            }
        }
        let mut sorted: Vec<(String, ToolPayloadBucket)> = snapshot.into_iter().collect();
        sorted.sort_by(|(ka, a), (kb, b)| b.oversized_calls.cmp(&a.oversized_calls).then(b.max_bytes.cmp(&a.max_bytes)).then(ka.cmp(kb)));
        (totals, sorted)
    }
}

fn rate(bucket: &ToolPayloadBucket) -> f64 {
    if bucket.calls == 0 {
        return 0.0;
    }
    (bucket.oversized_calls as f64 * 10_000.0 / bucket.calls as f64).round() / 100.0
}

fn entry(key: &str, bucket: &ToolPayloadBucket) -> Value {
    json!({
        "tool": key,
        "calls": bucket.calls,
        "oversized_calls": bucket.oversized_calls,
        "total_bytes": bucket.total_bytes,
        "max_bytes": bucket.max_bytes,
        "avg_bytes": bucket.total_bytes.checked_div(bucket.calls).unwrap_or(0),
        "spill_rate_pct": rate(bucket),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    fn index_like() -> EntryKeys {
        let mut keys = EntryKeys::new("a thread's entry", &["thread", "state", "history", "lineage"], &["thread", "state", "parent"]);
        keys.unknown_hint = Some("A thread's title is in `current`".into());
        keys.brief_only_hint = Some("`lineage` on a full entry".into());
        keys
    }

    /// MCP Surface follow-up: `fields` is held to an entry's keys in the
    /// view read. All unknown: refused, naming the keys of this view (and
    /// those of the other one only, said as such). Some unknown: said.
    /// A key of the other view only: said to want it, never refused, never
    /// silent.
    #[test]
    fn fields_are_held_to_the_keys_of_the_view_read() {
        let keys = index_like();
        let why = check_fields(&names(&["title", "description"]), &keys, ReadView::Full).unwrap_err();
        assert!(why.starts_with("`fields`: `title`, `description` are no key of a thread's entry: its keys are `thread`, `state`, `history`, `lineage` (and, in a brief entry only, `parent`)"), "{why}");
        assert!(why.contains("A thread's title is in `current`"), "{why}");
        let why = check_fields(&names(&["title"]), &keys, ReadView::Brief).unwrap_err();
        assert!(why.contains("its keys are `thread`, `state`, `parent` (and, in a full entry only, `history`, `lineage`)"), "{why}");

        let partly = check_fields(&names(&["thread", "title", " title "]), &keys, ReadView::Full).unwrap();
        assert_eq!(partly.unknown, vec!["title".to_owned()]);
        assert!(partly.note.as_deref().unwrap().starts_with("`title` is no key"), "{partly:?}");

        // A brief entry's own key in a full read: said, with where a full
        // entry has it; alone it is never refused nor silent.
        let parent = check_fields(&names(&["parent"]), &keys, ReadView::Full).unwrap();
        assert!(parent.unknown.is_empty());
        assert_eq!(parent.note.as_deref(), Some("`parent` is in a brief entry only: ask `view: \"brief\"`, or `lineage` on a full entry"));
        let both = check_fields(&names(&["parent", "thread"]), &keys, ReadView::Full).unwrap();
        assert_eq!(both.note, parent.note);
        assert!(check_fields(&names(&["parent"]), &keys, ReadView::Brief).unwrap() == FieldsCheck::default());
        let history = check_fields(&names(&["thread", "history"]), &keys, ReadView::Brief).unwrap();
        assert_eq!(history.note.as_deref(), Some("`history` is in a full entry only: ask `view: \"full\"`"), "no brief-only hint in a brief read");
        // A key of the other view only beside an unknown one, and nothing
        // of this view: refused, both said.
        let why = check_fields(&names(&["parent", "title"]), &keys, ReadView::Full).unwrap_err();
        assert!(why.contains("`title` is no key") && why.contains("`parent` is in a brief entry only"), "{why}");
        // No names: nothing checked.
        assert_eq!(check_fields(&names(&[" ", ""]), &keys, ReadView::Full).unwrap(), FieldsCheck::default());
        // Open keys: an unknown name is said, never refused.
        let mut open = index_like();
        open.open = true;
        let said = check_fields(&names(&["title"]), &open, ReadView::Full).unwrap();
        assert_eq!(said.unknown, vec!["title".to_owned()]);
        // What a page holds counts for open keys.
        open.observe(&[json!({ "title": "T" })], false);
        assert_eq!(check_fields(&names(&["title"]), &open, ReadView::Full).unwrap(), FieldsCheck::default());
    }

    /// The note and `unknown_fields` are part of what a page costs: an
    /// answer measured with them, its note's bytes in its overhead, stays
    /// under the cap whatever its paging note says.
    #[test]
    fn a_fields_note_is_counted_before_the_page_is_cut() {
        let keys = index_like();
        let check = check_fields(&names(&["thread", "title"]), &keys, ReadView::Full).unwrap();
        let mut out = json!({ "view": "full", "threads": [] });
        check.mark(&mut out);
        assert_eq!(out["unknown_fields"], json!(["title"]));
        let items: Vec<Value> = (0..200).map(|n| json!({ "thread": format!("thr_{n:026}") })).collect();
        let overhead = json_bytes(&out) + NOTE_RESERVE + check.note_bytes();
        let (kept, dropped) = cap_json_array(items, AGENT_READ_BYTE_CAP, overhead);
        assert!(dropped > 0);
        out["threads"] = Value::Array(kept);
        out["next_cursor"] = json!("u:1796999999999:thr_01M9JVDZAA4TWNQYDY8P0BV71W");
        out["has_more"] = json!(true);
        out["remaining"] = json!(dropped);
        // A thread's full page, capped whatever its view: no `view="full"`.
        out["note"] = json!(format!("{dropped} more; pass cursor=\"u:1796999999999:thr_01M9JVDZAA4TWNQYDY8P0BV71W\""));
        check.say(&mut out);
        assert!(out["note"].as_str().unwrap().starts_with("`title` is no key") && out["note"].as_str().unwrap().ends_with("pass cursor=\"u:1796999999999:thr_01M9JVDZAA4TWNQYDY8P0BV71W\""), "{out}");
        assert!(json_bytes(&out) <= AGENT_READ_BYTE_CAP, "{} B: {out}", json_bytes(&out));
        // With no paging note, the fields' note alone.
        let mut alone = json!({});
        check.say(&mut alone);
        assert!(alone["note"].as_str().unwrap().ends_with("in `current`."), "{alone}");
        assert!(json_bytes(&alone) <= check.note_bytes() + 2, "{alone}");
    }

    /// A project's description (HM-10): brief, cut at 160 characters with
    /// `description_truncated` past it; whole and unmarked when short; none
    /// when it has none. The full row is the record's own, whole.
    #[test]
    fn a_projects_brief_row_says_its_description_short() {
        let long = "d".repeat(300);
        let row = |description: Option<&str>| json!({ "id": "prj_1", "name": "Launch", "state": "active", "rank": "000001", "description": description });
        let brief = brief_row(RowCollection::Projects, row(Some(&long)));
        assert_eq!(brief["description"], json!(format!("{}...", "d".repeat(160))), "{brief}");
        assert_eq!(brief["description_truncated"], json!(true), "{brief}");
        let brief = brief_row(RowCollection::Projects, row(Some("Ships the spring campaign.")));
        assert_eq!(brief["description"], json!("Ships the spring campaign."));
        assert!(brief.get("description_truncated").is_none(), "{brief}");
        let brief = brief_row(RowCollection::Projects, row(None));
        assert!(brief.get("description").is_none(), "{brief}");
        let (full, _) = RowCollection::Projects.row_keys();
        assert!(full.iter().any(|key| key == "description"), "the full row carries it whole: {full:?}");
    }

    /// Each collection with a brief shape of its own gives exactly the keys
    /// [`brief_row_keys`] says, from a row holding every key its type has.
    #[test]
    fn brief_row_keys_are_what_brief_rows_hold() {
        let long = "x".repeat(400);
        let shaped = |key: &str| -> Value {
            match key {
                "claim" => json!({ "thread": "thr_1", "lease_until": 1 }),
                "stuck" => json!({ "reason": long }),
                "waits_on" | "steps" => json!([{}]),
                "parts" => json!([{ "spec": { "kind": "choice" }, "answer": { "at": 5 } }]),
                "raised" => json!({ "at": 1 }),
                "blocking" | "reads_only" => json!(true),
                "parent" => json!({ "thread": "thr_1" }),
                "last_at" | "last_started" | "next_at" => json!(1),
                "scope" => json!({ "kind": "project", "project": "prj_1" }),
                "kind" => json!({ "kind": "way" }),
                "when" => json!({ "kind": "every" }),
                "state" => json!("on"),
                "icon" => json!("x"),
                "versions" => json!([{ "number": 1, "at": 2 }]),
                _ => json!(long),
            }
        };
        for collection in [
            RowCollection::Items,
            RowCollection::Asks,
            RowCollection::Threads,
            RowCollection::Roles,
            RowCollection::Outcomes,
            RowCollection::Playbooks,
            RowCollection::Rules,
            RowCollection::Routines,
            RowCollection::Projects,
            RowCollection::Pages,
        ] {
            let (full, _) = collection.row_keys();
            let mut row: Map<String, Value> = full.iter().map(|key| (key.clone(), shaped(key))).collect();
            let brief = brief_row(collection, Value::Object(row.clone()));
            let mut got: Vec<&str> = brief.as_object().unwrap().keys().map(String::as_str).collect();
            // An ask raised to Hive says `for_hive`, any other `audience`:
            // never both.
            if collection == RowCollection::Asks {
                assert!(!got.contains(&"audience"), "{brief}");
                row.remove("for_hive");
                let members = brief_row(collection, Value::Object(row));
                assert!(members["audience"] == "member" && members.get("for_hive").is_none(), "{members}");
                got.push("audience");
            }
            got.sort_unstable();
            let mut said: Vec<&str> = brief_row_keys(collection).unwrap().to_vec();
            said.sort_unstable();
            assert_eq!(got, said, "{collection:?}: {brief}");
        }
        assert!(brief_row_keys(RowCollection::Channels).is_none());
        let channels = row_entry_keys(RowCollection::Channels);
        assert!(channels.brief == channels.full && channels.entry == "a row of `channels`", "{channels:?}");
    }

    /// Wave TP-2's collections have no brief shape of their own: a brief
    /// row is the generic one (empties dropped, long text cut), and
    /// `fields` is held to each type's own keys, brief or full.
    #[test]
    fn tp2_collections_are_brief_by_the_generic_shape() {
        for collection in [
            RowCollection::Workspace,
            RowCollection::Health,
            RowCollection::Sources,
            RowCollection::Plugins,
            RowCollection::ChannelRules,
            RowCollection::PrLinks,
            RowCollection::Jobs,
            RowCollection::Runs,
            RowCollection::QueueEntries,
            RowCollection::SignIns,
            RowCollection::Things,
            RowCollection::ItemThings,
            RowCollection::RuleUses,
            RowCollection::Snippets,
        ] {
            assert!(brief_row_keys(collection).is_none(), "{collection:?}");
            let keys = row_entry_keys(collection);
            assert!(!keys.full.is_empty() && keys.brief == keys.full, "{collection:?}: {keys:?}");
        }
        assert!(row_entry_keys(RowCollection::SignIns).full.iter().any(|key| key == "account"));
        assert!(row_entry_keys(RowCollection::Jobs).full.iter().any(|key| key == "command"));
        let brief = brief_row(RowCollection::Jobs, json!({ "id": "job_1", "command": "x".repeat(300), "produced": [], "state": "done" }));
        assert_eq!(brief["command_truncated"], json!(true), "{brief}");
        assert!(brief.get("produced").is_none() && brief["state"] == json!("done"), "{brief}");
    }

    #[test]
    fn the_view_is_the_members_choice_and_an_agents_list_is_brief() {
        assert_eq!(effective_view(None, false, false, false), ReadView::Full);
        assert_eq!(effective_view(Some(ReadView::Brief), false, true, false), ReadView::Brief);
        assert_eq!(effective_view(None, true, false, false), ReadView::Brief);
        assert_eq!(effective_view(None, true, true, false), ReadView::Full, "fields pick from whole rows");
        assert_eq!(effective_view(None, true, false, true), ReadView::Full);
        assert_eq!(effective_view(Some(ReadView::Brief), true, true, true), ReadView::Brief);
    }

    #[test]
    fn fields_keep_only_the_keys_named() {
        let row = json!({ "id": "a", "title": "T", "body": "B" });
        assert_eq!(select_fields(row.clone(), &["id".into(), " title ".into(), "".into()]), json!({ "id": "a", "title": "T" }));
        assert_eq!(select_fields(row.clone(), &[]), row);
        assert_eq!(select_fields(row.clone(), &["  ".into()]), row, "blank names name nothing");
        assert_eq!(select_fields(json!([1]), &["id".into()]), json!([1]));
    }

    #[test]
    fn text_is_cut_on_a_characters_boundary() {
        assert_eq!(truncate_utf8_chars("hello", 5), ("hello".into(), false));
        assert_eq!(truncate_utf8_chars("hello", 3), ("hel...".into(), true));
        let (cut, truncated) = truncate_utf8_chars("héllo wörld 🎉🎉🎉", 13);
        assert!(truncated);
        assert_eq!(cut, "héllo wörld 🎉...");
        assert_eq!(truncate_utf8_chars("🎉🎉", 1), ("🎉...".into(), true));
        assert_eq!(truncate_utf8_chars("", 0), (String::new(), false));
    }

    #[test]
    fn a_capped_list_fits_its_budget_and_always_keeps_one() {
        let items: Vec<Value> = (0..50).map(|n| json!({ "n": n, "text": "x".repeat(90) })).collect();
        let one = json_bytes(&items[0]);
        let (kept, dropped) = cap_json_array(items.clone(), 1_000, 100);
        assert_eq!(kept.len() + dropped, 50);
        assert!(json_bytes(&Value::Array(kept.clone())) <= 900, "{}", json_bytes(&Value::Array(kept.clone())));
        assert_eq!(kept.len(), (900 - 2 + 1) / (one + 1));
        assert_eq!(kept[0]["n"], 0);
        let (kept, dropped) = cap_json_array(items.clone(), 10, 100);
        assert_eq!((kept.len(), dropped), (1, 49), "one always moves the page on");
        assert_eq!(cap_json_array(Vec::new(), 10, 0), (Vec::new(), 0));
        let (tail, dropped) = cap_json_array_tail(items, 1_000, 100);
        assert_eq!(tail.last().unwrap()["n"], 49);
        assert_eq!(tail.len() + dropped, 50);
    }

    /// Wave 23B: a text is held to its bytes as sent, escapes counted, cut
    /// between characters; one that fits, to the last byte, is left alone.
    #[test]
    fn text_is_held_to_its_bytes_as_sent() {
        let sent = |text: &str| json_bytes(&json!(text)) - 2;
        assert_eq!(truncate_json_bytes(&"x".repeat(20), 20), ("x".repeat(20), false));
        assert_eq!(truncate_json_bytes(&"x".repeat(21), 20), (format!("{}…", "x".repeat(17)), true));
        assert_eq!(truncate_json_bytes("", 0), (String::new(), false));
        assert_eq!(truncate_json_bytes("x", 0), ("…".into(), true));
        for letter in ["x", "é", "字", "🚀", "\"", "\n", "\u{1}"] {
            let (cut, was) = truncate_json_bytes(&letter.repeat(600_000 / letter.len()), ENTRY_TEXT_BYTES);
            let most = ENTRY_TEXT_BYTES;
            assert!(was && cut.ends_with('…') && (most - 6..=most).contains(&sent(&cut)), "{letter:?}: {} B", sent(&cut));
            assert!(cut.trim_end_matches('…').chars().all(|c| c.to_string() == letter), "{letter:?}: {cut}");
        }
    }

    /// Wave 23B: names are kept whole or not at all, saying how many were
    /// left out only when some were.
    #[test]
    fn names_are_kept_whole_or_counted() {
        let mut fits = json!({ "ids": ["a", "b"] });
        bound_names(&mut fits, "ids");
        bound_names(&mut fits, "none");
        assert_eq!(fits, json!({ "ids": ["a", "b"] }));
        let mut many = json!({ "ids": (0..200).map(|n| format!("id-{n:03}")).collect::<Vec<_>>() });
        bound_names(&mut many, "ids");
        let kept = many["ids"].as_array().unwrap().len();
        assert!(kept > 0 && json_bytes(&many["ids"]) <= ENTRY_TEXT_BYTES + 1, "{many}");
        assert_eq!((many["ids"][kept - 1].clone(), many["ids_omitted"].clone()), (json!(format!("id-{:03}", kept - 1)), json!(200 - kept)));
        let mut long = json!({ "ids": ["x".repeat(600), "b"] });
        bound_names(&mut long, "ids");
        assert_eq!(long, json!({ "ids": [], "ids_omitted": 2 }));
    }

    /// Wave 29A: a list newest last keeps its last entries, in their order,
    /// saying how many older ones were left out only when some were.
    #[test]
    fn a_tail_keeps_the_newest_in_order_or_is_untouched() {
        for few in [json!({ "ids": [] }), json!({ "ids": ["a", "b", "c"] }), json!({ "ids": "abcd" }), json!({}), json!(null)] {
            let mut same = few.clone();
            bound_tail(&mut same, "ids", 3);
            assert_eq!(same, few);
        }
        let mut many = json!({ "ids": ["a", "b", "c", "d", "e"] });
        for _ in 0..2 {
            bound_tail(&mut many, "ids", 3);
            assert_eq!(many, json!({ "ids": ["c", "d", "e"], "ids_omitted": 2 }));
        }
        bound_tail(&mut many, "ids", 1);
        assert_eq!(many, json!({ "ids": ["e"], "ids_omitted": 4 }), "all those left out are counted");
    }

    /// Wave 29A: a page's source threads and commits alone are held to their
    /// newest three, and an earlier version is given no `page`.
    #[test]
    fn a_pages_provenance_alone_is_held_to_its_newest() {
        let ten = json!((0..10).collect::<Vec<_>>());
        let mut answer = json!({ "page": { "source_threads": ten, "source_commits": ten, "watch_paths": ten, "review_paths": ten, "review_commits": ten, "retention_sources": ten } });
        cap_wiki_read_provenance(&mut answer);
        assert_eq!(answer, json!({ "page": { "source_threads": [7, 8, 9], "source_threads_omitted": 7, "source_commits": [7, 8, 9], "source_commits_omitted": 7, "watch_paths": ten, "review_paths": ten, "review_commits": ten, "retention_sources": ten } }));
        let old = json!({ "revision": { "body": "Words." } });
        let mut same = old.clone();
        cap_wiki_read_provenance(&mut same);
        assert_eq!(same, old);
    }

    /// Wave 29A: an outline over its size keeps the newest of its provenance,
    /// held to it before or not, and commits of any length never spill it.
    #[test]
    fn an_outline_keeps_the_newest_provenance_and_counts_the_rest_once() {
        let commits = |long: usize| json!((0..10).map(|n| format!("{n}{}", "c".repeat(long))).collect::<Vec<_>>());
        let page = |long: usize| {
            let body: String = (0..60).map(|n| format!("## Part {n:02} {}\n{}\n", "of a long heading ".repeat(16).trim_end(), "w".repeat(400))).collect();
            json!({ "page": { "slug": "big", "body": body, "source_threads": (0..10).map(|n| format!("thr_{n}")).collect::<Vec<_>>(), "source_commits": commits(long) }, "rev": 1 })
        };
        for (long, kept) in [(39, 3), (300, 1), (20_000, 0)] {
            let mut direct = page(long);
            brief_wiki_page_for_a_thread(&mut direct);
            let mut held = page(long);
            cap_wiki_read_provenance(&mut held);
            brief_wiki_page_for_a_thread(&mut held);
            assert_eq!(direct, held, "{long}");
            let page = &held["page"];
            assert_eq!((&page["source_threads"], &page["source_threads_omitted"]), (&json!(["thr_7", "thr_8", "thr_9"]), &json!(7)));
            assert_eq!((&page["source_commits"], &page["source_commits_omitted"]), (&json!(commits(long).as_array().unwrap()[10 - kept..]), &json!(10 - kept)));
            assert!(json_bytes(&held) <= AGENT_READ_ESCAPED && !page["headings"].as_array().unwrap().is_empty(), "{} B", json_bytes(&held));
        }
    }

    /// Wave 29A: an outline over its size keeps the newest of the commits
    /// that flagged its page, and the first of its paths and retention
    /// sources; one that fits keeps every one of them.
    #[test]
    fn an_outline_keeps_the_newest_review_commits_and_the_first_paths() {
        let names = |of: &str| (0..32).map(|n| format!("{of}{n:038}")).collect::<Vec<_>>();
        let page = |heading: &str| {
            let body: String = (0..60).map(|n| format!("## Part {n:02}{heading}\n{}\n", "w".repeat(400))).collect();
            json!({ "page": { "slug": "big", "body": body, "watch_paths": names("w/"), "review_paths": names("r/"), "review_commits": names("c0"), "retention_sources": names("s/") }, "rev": 1 })
        };
        let mut over = page(&" of a long heading".repeat(16));
        brief_wiki_page_for_a_thread(&mut over);
        let cut = &over["page"];
        assert_eq!((&cut["review_commits"], &cut["review_commits_omitted"]), (&json!(names("c0")[29..]), &json!(29)));
        for (key, of) in [("watch_paths", "w/"), ("review_paths", "r/"), ("retention_sources", "s/")] {
            let kept = cut[key].as_array().unwrap().len();
            assert!(kept > 0 && kept < 32, "{key}: {cut}");
            assert_eq!((&cut[key], &cut[format!("{key}_omitted")]), (&json!(names(of)[..kept]), &json!(32 - kept)), "{key}");
        }
        assert!(json_bytes(&over) <= AGENT_READ_ESCAPED, "{} B", json_bytes(&over));
        // One that fits is left as it is.
        let mut fits = page("");
        brief_wiki_page_for_a_thread(&mut fits);
        assert!(json_bytes(&fits) <= AGENT_READ_ESCAPED, "the premise: {} B", json_bytes(&fits));
        assert_eq!((&fits["page"]["review_commits"], fits["page"].get("review_commits_omitted")), (&json!(names("c0")), None));
    }

    /// Wave 23C follow-up: an earlier version's outline is held as a page's
    /// is, its `revision` alone changed: what it says it changed and
    /// replaced cut as sent, its last headings counted, no `page` made up.
    #[test]
    fn an_earlier_versions_outline_is_held_as_a_pages_is() {
        let version = |heading: &str, said: &str| {
            let body: String = (0..70).map(|n| format!("## Part {n:02}{heading}\n{}\n", "w".repeat(400))).collect();
            json!({ "revision": { "slug": "big", "version": 3, "body": body, "change_summary": said, "superseded": said }, "current_version": 9, "rev": 1 })
        };
        for said in ["x", "é", "\"", "\u{1}"] {
            let mut over = version(&" of a long heading".repeat(16), &said.repeat(20_000));
            brief_wiki_page_for_a_thread(&mut over);
            assert!(json_bytes(&over) <= AGENT_READ_ESCAPED && over.get("page").is_none(), "{said:?}: {} B", json_bytes(&over));
            assert_eq!((&over["view"], &over["current_version"]), (&json!("brief"), &json!(9)));
            assert!(over["note"].as_str().unwrap().contains("pass version=3 with section="), "{over}");
            let one = &over["revision"];
            for key in ["change_summary", "superseded"] {
                let text = one[key].as_str().unwrap();
                assert!(text.ends_with('…') && json_bytes(&one[key]) - 2 <= ENTRY_TEXT_BYTES, "{said:?} {key}: {text}");
            }
            let listed = one["headings"].as_array().unwrap();
            assert!(!listed.is_empty() && listed.len() < WIKI_HEADINGS_LISTED, "{one}");
            assert_eq!(one["headings_more"], json!(70 - listed.len()), "those past the sixty listed are counted too");
            assert_eq!(listed[0], json!(format!("## Part 00{}", " of a long heading".repeat(16))), "whole, so `section` can name it");
        }
        // Headings alone over it, each past what one text may take.
        let mut long = version(&"h".repeat(9_000), "Written");
        brief_wiki_page_for_a_thread(&mut long);
        let one = &long["revision"];
        assert!(json_bytes(&long) <= AGENT_READ_ESCAPED && one["change_summary"] == "Written", "{} B", json_bytes(&long));
        assert!(one["headings"].as_array().unwrap().iter().all(|heading| heading.as_str().unwrap().ends_with('…') && json_bytes(heading) - 2 <= ENTRY_TEXT_BYTES), "{one}");
        // One that fits says its own words whole.
        let mut fits = version("", &"y".repeat(2 * ENTRY_TEXT_BYTES));
        brief_wiki_page_for_a_thread(&mut fits);
        assert_eq!((&fits["revision"]["change_summary"], &fits["revision"]["headings_more"]), (&json!("y".repeat(2 * ENTRY_TEXT_BYTES)), &json!(10)));
        // Neither a page nor a version: nothing to hold.
        let mut none = json!({ "rows": "z".repeat(AGENT_READ_ESCAPED) });
        brief_wiki_page_for_a_thread(&mut none);
        assert!(none.get("page").is_none() && none.get("revision").is_none());
    }

    /// Wave 23C follow-up: a short body is previewed whole, so its preview
    /// gives no note: words cut from beside it do, naming the version they
    /// are of; one with nothing cut, or only lists that count what they
    /// left out, says nothing.
    #[test]
    fn a_short_pages_cut_words_say_how_to_read_them_whole() {
        let long = "why it was so ".repeat(5_000);
        let outline = |key: &str, body: &str, extra: Value| {
            let mut one = json!({ "slug": "short", "version": 3, "body": body });
            one.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            let mut answer = json!({ "rev": 1 });
            answer[key] = one;
            brief_wiki_page_for_a_thread(&mut answer);
            assert!(json_bytes(&answer) <= AGENT_READ_ESCAPED, "{} B", json_bytes(&answer));
            answer
        };
        let said = |key: &str| match key {
            "revision" => json!("cut to fit: pass version=3 with view=\"full\" for all of it"),
            _ => json!("cut to fit: pass view=\"full\" for all of it"),
        };
        let short = "# Guide\nShort.";
        for (key, text) in [("page", "stale_reason"), ("revision", "change_summary"), ("revision", "superseded")] {
            let answer = outline(key, short, json!({ text: long }));
            let one = &answer[key];
            assert!(one[text].as_str().unwrap().ends_with('…'), "{text}: {answer}");
            assert_eq!((&answer["note"], &one["preview"], one.get("preview_truncated")), (&said(key), &json!(short), None), "{text}");
        }
        for key in ["page", "revision"] {
            // Six hundred characters, more bytes than a preview or a heading
            // keeps: each is cut, and says so.
            let paths = json!({ "watch_paths": (0..32).map(|n| format!("{n}/{}", "deep/".repeat(60))).collect::<Vec<_>>() });
            let wide = outline(key, &"\u{1}".repeat(WIKI_PREVIEW_CHARS), paths.clone());
            assert_eq!((&wide["note"], &wide[key]["preview_truncated"]), (&said(key), &json!(true)), "{key}");
            let heading = outline(key, &format!("# {}", "h".repeat(WIKI_PREVIEW_CHARS - 2)), paths.clone());
            assert!(heading[key]["headings"][0].as_str().unwrap().ends_with('…') && heading[key].get("preview_truncated").is_none(), "{heading}");
            assert_eq!(heading["note"], said(key), "{key}");
            // A list left short counts what it left out.
            let listed = outline(key, short, paths);
            assert!(listed[key]["watch_paths_omitted"].as_u64() > Some(0) && listed.get("note").is_none(), "{listed}");
            // Nothing cut.
            let fits = outline(key, short, json!({ "stale_reason": "old", "change_summary": "y".repeat(2 * ENTRY_TEXT_BYTES) }));
            assert!(fits.get("note").is_none() && fits[key]["change_summary"] == json!("y".repeat(2 * ENTRY_TEXT_BYTES)), "{fits}");
            // A cut preview's own note stays the one.
            let more = outline(key, &"w ".repeat(WIKI_PREVIEW_CHARS), json!({ "change_summary": long }));
            assert!(more["note"].as_str().unwrap().starts_with("a preview"), "{more}");
        }
    }

    /// Wave 23B: a list that fits, to the last byte, is left as it is; one
    /// that does not keeps its first or its last entries, in their order,
    /// at least one, under the cap with what it says of the rest.
    #[test]
    fn a_held_list_is_untouched_or_says_what_it_left_off() {
        let bare = json_bytes(&json!({ "rev": 1, "rows": [""] }));
        let mut full = json!({ "rev": 1, "rows": ["x".repeat(AGENT_READ_BYTE_CAP - bare)] });
        let before = full.to_string();
        assert_eq!((hold_list(&mut full, "rows", Keep::First, 0, "why"), full.to_string()), (0, before));
        let rows: Vec<Value> = (0..100).map(|n| json!({ "n": n, "text": "x".repeat(90) })).collect();
        for keep in [Keep::First, Keep::Last] {
            let mut out = json!({ "rev": 1, "rows": rows });
            let left = hold_list(&mut out, "rows", keep, 0, "why");
            let kept = out["rows"].as_array().unwrap().clone();
            assert!(left > 0 && kept.len() + left == 100, "{out}");
            assert_eq!((out["truncated"].clone(), out["remaining"].clone(), out["note"].clone()), (json!(true), json!(left), json!("why")));
            assert_eq!(kept, if keep == Keep::First { rows[..kept.len()].to_vec() } else { rows[left..].to_vec() });
            assert!((AGENT_READ_BYTE_CAP - 120..=AGENT_READ_BYTE_CAP).contains(&json_bytes(&out)), "{} B", json_bytes(&out));
        }
        let mut one = json!({ "rows": ["x".repeat(9_000), "y"] });
        assert_eq!((hold_list(&mut one, "rows", Keep::First, 0, "why"), one["rows"].as_array().unwrap().len()), (1, 1));
    }

    #[test]
    fn cursors_read_as_offsets() {
        assert_eq!(parse_offset_cursor(None), Ok(0));
        assert_eq!(parse_offset_cursor(Some("offset:20")), Ok(20));
        assert_eq!(parse_offset_cursor(Some("7")), Ok(7));
        assert!(parse_offset_cursor(Some("offset:x")).unwrap_err().contains("offset:<N>"));
        assert!(parse_offset_cursor(Some("-1")).is_err());
        assert_eq!(offset_cursor(40), "offset:40");
    }

    #[test]
    fn a_brief_item_previews_its_body_and_a_brief_ask_its_title() {
        let item = json!({ "id": "itm_1", "title": "Fix", "body": "b".repeat(400), "state": "open", "rank": "a", "holder": { "kind": "agent" }, "claim": { "thread": "thr_1", "lease_until": 5, "epoch": 2 }, "sources": [], "rev": 3 });
        let brief = brief_row(RowCollection::Items, item);
        assert_eq!(brief["body_preview"].as_str().unwrap().chars().count(), 163);
        assert_eq!(brief["body_preview_truncated"], true);
        assert_eq!(brief["claim"], json!({ "thread": "thr_1", "lease_until": 5 }));
        // A claim whose thread is not told says so by leaving it out.
        for claim in [json!({ "lease_until": 5, "epoch": 2 }), json!({ "thread": null, "lease_until": 5 })] {
            assert_eq!(brief_row(RowCollection::Items, json!({ "id": "itm_1", "claim": claim }))["claim"], json!({ "lease_until": 5 }));
        }
        assert!(brief.get("body").is_none() && brief.get("rev").is_none() && brief.get("sources").is_none());
        // Off by leaving it out, said off; no note, none said.
        assert_eq!(brief["auto_dispatch"], json!(false));
        assert!(brief.get("held_note").is_none(), "{brief}");
        let ask = json!({ "id": "ask_1", "state": "answered", "title": "t".repeat(300), "raised": { "by": {}, "at": 10 }, "parts": [{ "spec": { "kind": "choice" }, "answer": { "at": 20 } }, { "spec": { "kind": "choice" } }], "project": "prj_1", "brief": { "why": "long" } });
        let brief = brief_row(RowCollection::Asks, ask);
        assert_eq!((brief["kind"].clone(), brief["created_at"].clone(), brief["answered_at"].clone(), brief["parts"].clone()), (json!("choice"), json!(10), json!(20), json!(2)));
        assert_eq!(brief["title_truncated"], true);
        assert!(brief.get("brief").is_none());
    }

    /// A brief ask says where it waits: with a Hive thread (`for_hive`),
    /// held by its paused project (`held`), one member's (`to`), come
    /// through a Hive thread (`via`); and says nothing of them unset.
    #[test]
    fn a_brief_ask_says_where_it_waits_and_stays_small() {
        let base = json!({ "id": "ask_1", "state": "open", "title": "Ship it?", "raised": { "by": {}, "at": 10 }, "parts": [{ "spec": { "kind": "choice" } }], "project": "prj_1", "item": "itm_1" });
        let plain = brief_row(RowCollection::Asks, base.clone());
        for key in ["for_hive", "held", "to", "via"] {
            assert!(plain.get(key).is_none(), "{key} unset is left out: {plain}");
        }
        let mut nulls = base.clone();
        for key in ["for_hive", "held", "to", "via"] {
            nulls[key] = Value::Null;
        }
        assert_eq!(brief_row(RowCollection::Asks, nulls), plain, "nulls say nothing");

        let mut hive = base.clone();
        hive["for_hive"] = json!("thr_hive");
        let brief = brief_row(RowCollection::Asks, hive);
        assert_eq!(brief["for_hive"], "thr_hive");
        assert!(brief.get("held").is_none() && brief.get("to").is_none() && brief.get("via").is_none());

        let mut routed = base.clone();
        routed["held"] = json!(1_700_000_000_000_i64);
        routed["to"] = json!("mem_1");
        routed["via"] = json!("thr_hive");
        let brief = brief_row(RowCollection::Asks, routed);
        assert_eq!((brief["held"].clone(), brief["to"].clone(), brief["via"].clone()), (json!(1_700_000_000_000_i64), json!("mem_1"), json!("thr_hive")));
        assert!(brief.get("for_hive").is_none());

        // Still compact: the routing keys add only their ids, nothing of the
        // ask's brief, blocks or updates.
        let mut full = base.clone();
        full["for_hive"] = json!("thr_01M9HIVE0000000000000000000");
        full["held"] = json!(1_700_000_000_000_i64);
        full["to"] = json!("mem_01M9MEMBER00000000000000000");
        full["via"] = json!("thr_01M9VIA00000000000000000000");
        full["brief"] = json!({ "why": "w".repeat(4_000) });
        full["updates"] = json!([{ "note": "u".repeat(2_000) }]);
        let brief = brief_row(RowCollection::Asks, full);
        assert!(json_bytes(&brief) <= json_bytes(&plain) + 160, "{} vs {}: {brief}", json_bytes(&brief), json_bytes(&plain));
    }

    /// Hill-Climb 13B: an ask that is not Hive's says `audience: member`,
    /// brief and whole; one raised to Hive is not a byte different, and no
    /// other collection's row gains the key.
    #[test]
    fn a_members_ask_says_its_audience_and_hives_is_left_as_it_is() {
        let base = json!({ "id": "ask_1", "state": "open", "title": "Ship it?", "raised": { "by": {}, "at": 10 }, "parts": [{ "spec": { "kind": "choice" } }], "project": "prj_1" });
        let with = |key: &str, value: Value| {
            let mut ask = base.clone();
            ask[key] = value;
            ask
        };
        for ask in [base.clone(), with("for_hive", Value::Null), with("to", json!("mem_1")), with("via", json!("thr_hive")), with("held", json!(5)), with("state", json!("answered"))] {
            assert_eq!(brief_row(RowCollection::Asks, ask.clone())["audience"], "member", "{ask}");
            let mut full = ask.clone();
            tell_ask_audience(&mut full);
            assert_eq!(full["audience"], "member", "{full}");
            full.as_object_mut().unwrap().remove("audience");
            assert_eq!(full, ask, "nothing else changed");
        }
        let hives = with("for_hive", json!("thr_hive"));
        assert_eq!(brief_row(RowCollection::Asks, hives.clone()), json!({ "id": "ask_1", "state": "open", "kind": "choice", "title": "Ship it?", "project": "prj_1", "for_hive": "thr_hive", "created_at": 10, "parts": 1 }));
        let mut full = hives.clone();
        tell_ask_audience(&mut full);
        assert_eq!(full.to_string(), hives.to_string());
        // A key `fields` may name on an ask, in either view, and on no
        // other collection's row.
        let named = ["audience".to_owned()];
        for view in [ReadView::Brief, ReadView::Full] {
            assert_eq!(check_fields(&named, &row_entry_keys(RowCollection::Asks), view), Ok(FieldsCheck::default()));
            assert!(check_fields(&named, &row_entry_keys(RowCollection::Items), view).is_err());
        }
        assert!(brief_row(RowCollection::Items, base.clone()).get("audience").is_none());
    }

    #[test]
    fn a_generic_brief_drops_empties_and_cuts_long_strings() {
        let row = json!({ "id": "x", "none": null, "list": [], "note": "n".repeat(300), "deep": { "text": "d".repeat(300) } });
        let brief = generic_brief(row);
        assert!(brief.get("none").is_none() && brief.get("list").is_none());
        assert_eq!(brief["note_truncated"], true);
        assert_eq!(brief["deep"]["text"].as_str().unwrap().chars().count(), 203);
    }

    #[test]
    fn a_brief_board_message_cuts_its_body_and_summarizes_its_data() {
        let mut post = json!({ "id": "bpo_1", "seq": 4, "path": "dev/hub", "handle": "w", "body": "é".repeat(400), "at": 1, "kind": "post", "data": { "blob": "z".repeat(400) }, "attachments": [{ "name": "a.txt", "file": "f", "size": 3 }] });
        assert!(brief_board_post(&mut post));
        assert_eq!(post["body_truncated"], true);
        assert_eq!(post["body_bytes"], 800);
        assert!(post.get("data").is_none() && post["data_bytes"].as_u64().unwrap() > 256);
        assert_eq!(post["attachments"], json!(["a.txt"]));
        assert!(post.get("id").is_none());
        for key in ["seq", "path", "handle", "body", "at", "kind"] {
            assert!(post.get(key).is_some(), "{key}");
        }
    }

    #[test]
    fn payload_stats_count_calls_by_tool_and_collection() {
        let stats = ToolPayloadStats::default();
        stats.record("record_rows", &json!({ "collection": "asks" }), 5_000);
        stats.record("record_rows", &json!({ "collection": "items" }), 1_000);
        stats.record("board_read", &json!({}), 100);
        let all = stats.snapshot();
        assert_eq!(all["record_rows"], ToolPayloadBucket { calls: 2, oversized_calls: 1, total_bytes: 6_000, max_bytes: 5_000 });
        assert_eq!(all["record_rows:asks"].oversized_calls, 1);
        // A collection that is none, or no collection: no key of its own.
        stats.record("record_rows", &json!({ "collection": "nope-really-long" }), 10);
        stats.record("record_rows", &json!({}), 10);
        stats.record(UNKNOWN_TOOL, &json!({}), 10);
        let all = stats.snapshot();
        assert_eq!(all.len(), 5, "{all:?}");
        assert_eq!(all["record_rows"].calls, 4);
        assert!(all.keys().all(|key| key == UNKNOWN_TOOL || key.starts_with("record_rows") || key == "board_read"), "{all:?}");
        let summary = stats.summary();
        assert_eq!((summary["total_calls"].clone(), summary["oversized_calls"].clone()), (json!(6), json!(1)));
        assert_eq!(summary["spill_rate_pct"], 16.67);
        assert_eq!(summary["top_tools"][0]["tool"], "record_rows", "{summary}");
        assert_eq!(stats.full()["tools"].as_array().unwrap().len(), 5);
    }

    #[test]
    fn rows_cursors_read_as_keysets_or_offsets() {
        assert_eq!(parse_rows_cursor(None), Ok(RowsCursor::Offset(0)));
        assert_eq!(parse_rows_cursor(Some("offset:5")), Ok(RowsCursor::Offset(5)));
        assert_eq!(parse_rows_cursor(Some("rev:42:thr_01")), Ok(RowsCursor::After { rev: 42, id: "thr_01".into() }));
        assert_eq!(parse_rows_cursor(Some(&rows_cursor(7, "ask:a:b"))), Ok(RowsCursor::After { rev: 7, id: "ask:a:b".into() }));
        for bad in ["rev:x:y", "rev:3", "rev:3:", "page-two"] {
            assert!(parse_rows_cursor(Some(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn headings_skip_fenced_code() {
        let body = "# Top\n```sh\n# not a heading\n```\n## Next\n~~~\n# nor this\n~~~\n### Last";
        assert_eq!(listed_headings(&atx_headings(body)), (vec![json!("# Top"), json!("## Next"), json!("### Last")], 0));
    }

    #[test]
    fn brief_rows_keep_what_tells_them_apart() {
        let item = json!({ "id": "itm_1", "project": "prj_1", "thread": "thr_1", "title": "T", "state": "open", "stuck": { "reason": "r".repeat(200), "by": {}, "at": 1 }, "waits_on": [{}, {}], "closes_on": {} });
        let brief = brief_row(RowCollection::Items, item);
        assert_eq!((brief["stuck"].clone(), brief["waits"].clone(), brief["thread"].clone(), brief["project"].clone()), (json!(true), json!(2), json!("thr_1"), json!("prj_1")));
        assert_eq!(brief["stuck_reason_truncated"], true);
        let rule = brief_row(RowCollection::Rules, json!({ "id": "rul_1", "kind": { "kind": "standing", "standing": { "x": 1 } }, "text": "t", "scope": { "kind": "workspace" } }));
        assert_eq!((rule["kind"].clone(), rule["scope"].clone()), (json!("standing"), json!("workspace")));
        let thread = brief_row(RowCollection::Threads, json!({ "id": "thr_1", "handle": "worker-1", "state": "archived" }));
        assert_eq!(thread["handle"], "worker-1");
        assert!(thread.get("archived").is_none());
        let playbook = brief_row(RowCollection::Playbooks, json!({ "id": "pbk_1", "name": "Ship", "guidance": "g", "steps": [{}], "version": 2, "scope": { "kind": "project", "project": "prj_1" } }));
        assert_eq!(playbook, json!({ "id": "pbk_1", "name": "Ship", "version": 2, "scope": "prj_1", "guidance": "g", "steps": 1 }));
    }

    /// A brief index entry keeps the body's size always and says it is
    /// past the soft limit only when it is, as a full one does.
    #[test]
    fn brief_wiki_entries_keep_the_body_size_and_the_soft_limit_flag() {
        use pill_proto::{Actor, WikiFreshness, WikiIndexEntry, WIKI_BODY_SOFT};
        let entry = |body_bytes: usize| WikiIndexEntry {
            slug: "ports".into(),
            title: "Ports".into(),
            summary: "Which port each service listens on".into(),
            version: 2,
            freshness: WikiFreshness::Fresh,
            pinned: false,
            archived: false,
            stale_reason: None,
            review_paths: vec![],
            watch_paths: vec!["crates/hub/".into()],
            updated_at: 1,
            verified_at: 1,
            updated_by: Actor::Hub,
            body_bytes,
            over_soft_limit: body_bytes > WIKI_BODY_SOFT,
        };
        for (bytes, over) in [(0, false), (512, false), (WIKI_BODY_SOFT, false), (WIKI_BODY_SOFT + 1, true)] {
            let full = serde_json::to_value(entry(bytes)).unwrap();
            assert_eq!(full["body_bytes"], json!(bytes), "full {bytes}");
            assert_eq!(full.get("over_soft_limit").cloned(), over.then_some(json!(true)), "full {bytes}");
            let brief = brief_wiki_entry(full);
            assert_eq!(brief["body_bytes"], json!(bytes), "brief {bytes}: {brief}");
            assert_eq!(brief.get("over_soft_limit").cloned(), over.then_some(json!(true)), "brief {bytes}: {brief}");
            assert_eq!(brief["watch_paths"], json!(["crates/hub/"]), "{brief}");
            assert!(brief.get("updated_by").is_none(), "{brief}");
        }
        // WB-4A: the paths a page watches are said when it has any, and cost
        // no byte when it has none; those that changed are left to a full
        // entry or `fields`.
        let flagged = brief_wiki_entry(serde_json::to_value(WikiIndexEntry { review_paths: vec!["crates/hub/src/wiki.rs".into()], ..entry(512) }).unwrap());
        assert!(flagged.get("review_paths").is_none() && flagged["watch_paths"] == json!(["crates/hub/"]), "{flagged}");
        let none = brief_wiki_entry(serde_json::to_value(WikiIndexEntry { watch_paths: vec![], ..entry(512) }).unwrap());
        assert!(none.get("watch_paths").is_none(), "{none}");
        assert_eq!(brief_wiki_entry(json!({ "slug": "a", "watch_paths": [] })), json!({ "slug": "a" }));
        // A false flag sent anyway is left out of a brief entry.
        let brief = brief_wiki_entry(json!({ "slug": "a", "body_bytes": 3, "over_soft_limit": false }));
        assert_eq!(brief, json!({ "slug": "a", "body_bytes": 3 }));
    }

    /// A page with nested sections, a fenced block holding `#` lines, a
    /// closing run of `#`s and a `C#` heading, as `section` reads it.
    const SECTIONED: &str = "# Guide\nIntro.\n\n## Overview\nWhat it is.\n\n### Detail\nDeeper.\n\n```sh\n## not a heading\n# nor this\n```\nStill the detail.\n\n## Setup ##\nInstall it.\n\n## C#\nSharp.\n\n#hashtag line\n## Overview\nA second one.\n";

    fn sectioned(requested: &str) -> Result<Value, String> {
        let mut answer = json!({ "page": { "slug": "guide", "version": 3, "body": SECTIONED }, "freshness": "fresh", "rev": 9 });
        section_wiki_page(&mut answer, requested).map(|()| answer)
    }

    /// WB-3C: `section` reads one heading through the next of its level or
    /// higher (nested subsections kept, fenced `#` lines no heading), by
    /// its whole line or its words alone in any case, a closing run of
    /// `#`s matched either way; the page says what it matched, both sizes
    /// and every heading, and the note how to read on.
    #[test]
    fn a_section_is_one_heading_through_the_next_of_its_level() {
        let overview = "## Overview\nWhat it is.\n\n### Detail\nDeeper.\n\n```sh\n## not a heading\n# nor this\n```\nStill the detail.";
        for asked in ["## Overview", "Overview", "  overview  ", "OVERVIEW", "## overview ##", "##   Overview"] {
            let answer = sectioned(asked).unwrap_or_else(|err| panic!("{asked}: {err}"));
            let page = &answer["page"];
            assert_eq!(page["body"], json!(overview), "{asked}");
            assert_eq!(page["section"], json!("## Overview"), "the first of two: {asked}");
            assert_eq!(page["section_bytes"], json!(overview.len()));
            assert_eq!(page["body_bytes"], json!(SECTIONED.len()));
            assert_eq!((page["slug"].clone(), page["version"].clone(), answer["rev"].clone()), (json!("guide"), json!(3), json!(9)), "the rest kept");
            // Another heading has the same words: the note says so, and how to read it.
            // Asked with a level, the next is named by the matched line;
            // by its words alone, by those words.
            let note = answer["note"].as_str().unwrap();
            let next = if asked.trim_start().starts_with('#') { "## Overview".to_owned() } else { asked.trim().to_owned() };
            assert_eq!(note, format!("section `## Overview` (occurrence 1 of 2, {} of {} bytes); pass `{next} #2` or another heading in `section`, or omit `section` for the whole page", overview.len(), SECTIONED.len()));
            let mut again = json!({ "page": { "body": SECTIONED } });
            section_wiki_page(&mut again, &format!("{next} #2")).unwrap_or_else(|err| panic!("{asked}: {err}"));
            assert_eq!(again["page"]["body"], json!("## Overview\nA second one."), "{asked}");
        }
        // Only the headings a `section` can name are listed: `#hashtag` is none.
        let page = sectioned("Overview").unwrap()["page"].clone();
        assert_eq!(page["headings"], json!(["# Guide", "## Overview", "### Detail", "## Setup ##", "## C#", "## Overview"]));
        assert!(page.get("headings_more").is_none(), "{page}");
        let setup = sectioned("Setup").unwrap();
        assert_eq!(setup["note"], json!(format!("section `## Setup ##` ({} of {} bytes); pass another heading in `section` or omit `section` for the whole page", "## Setup ##\nInstall it.".len(), SECTIONED.len())), "a heading alone of its words says no occurrence");
        // A nested heading reads to the next of its level or higher.
        assert_eq!(sectioned("### Detail").unwrap()["page"]["body"], json!("### Detail\nDeeper.\n\n```sh\n## not a heading\n# nor this\n```\nStill the detail."));
        assert_eq!(sectioned("Detail").unwrap()["page"]["section"], json!("### Detail"));
        // The top heading holds the whole page.
        assert_eq!(sectioned("# Guide").unwrap()["page"]["body"], json!(SECTIONED.trim_end()));
        // A closing run of `#`s, asked with or without it; `C#` keeps its own.
        for asked in ["Setup", "## Setup", "## Setup ##", "setup #"] {
            let answer = sectioned(asked).unwrap();
            assert_eq!((answer["page"]["section"].clone(), answer["page"]["body"].clone()), (json!("## Setup ##"), json!("## Setup ##\nInstall it.")), "{asked}");
        }
        assert_eq!(sectioned("C#").unwrap()["page"]["body"], json!("## C#\nSharp.\n\n#hashtag line"), "`#hashtag` is no ATX heading, so no end");
        assert!(sectioned("C").is_err());
        // The level named is held: no `#` Overview at level 1 or 3.
        for asked in ["# Overview", "### Overview"] {
            assert!(sectioned(asked).unwrap_err().contains(&format!("no section `{asked}`")), "{asked}");
        }
        // The last section runs to the page's end: the second `## Overview`, by ` #2`.
        let second = sectioned("## Overview #2").unwrap();
        assert_eq!(second["page"]["body"], json!("## Overview\nA second one."));
        assert!(SECTIONED.trim_end().ends_with("## Overview\nA second one."));
        assert_eq!(second["note"], json!(format!("section `## Overview` (occurrence 2 of 2, {} of {} bytes); pass `## Overview #1` or another heading in `section`, or omit `section` for the whole page", "## Overview\nA second one.".len(), SECTIONED.len())));
        assert_eq!(sectioned("overview #2").unwrap()["page"]["body"], json!("## Overview\nA second one."));
        let fenced = sectioned("not a heading").unwrap_err();
        assert!(fenced.starts_with("no section `not a heading` on this page; its headings: # Guide, ## Overview, ### Detail, ## Setup ##, ## C#, ## Overview"), "{fenced}");
    }

    /// WB-3C: a missing section is refused naming the page's headings (at
    /// most 20, saying how many more), or saying it has none; a historical
    /// version's body is sectioned as the page's is; an answer with no body
    /// is left as it is.
    #[test]
    fn a_missing_section_names_the_headings_and_an_earlier_version_is_sectioned_too() {
        let many: String = (0..25).map(|n| format!("## Part {n}\nWords {n}.\n")).collect();
        let mut answer = json!({ "page": { "body": many } });
        let why = section_wiki_page(&mut answer, "Nowhere").unwrap_err();
        assert!(why.starts_with("no section `Nowhere` on this page; its headings: ## Part 0, ## Part 1,"), "{why}");
        assert!(why.contains("## Part 19 and 5 more") && !why.contains("## Part 20"), "{why}");
        assert_eq!(answer["page"]["body"], json!(many), "a refusal leaves the answer");
        let mut flat = json!({ "page": { "body": "No headings.\n```\n# fenced\n```\n" } });
        assert_eq!(section_wiki_page(&mut flat, "## Any").unwrap_err(), "no section `## Any`: this page has no Markdown headings; omit `section` to read it whole");
        let mut old = json!({ "revision": { "version": 1, "body": "# A\none\n## B\ntwo\n" }, "current_version": 2 });
        section_wiki_page(&mut old, "b").unwrap();
        assert_eq!((old["revision"]["body"].clone(), old["revision"]["section"].clone(), old["revision"]["body_bytes"].clone()), (json!("## B\ntwo"), json!("## B"), json!(17)));
        let mut none = json!({ "page": { "slug": "x" } });
        section_wiki_page(&mut none, "A").unwrap();
        assert_eq!(none, json!({ "page": { "slug": "x" } }));
    }

    /// WB-3C fix round: headings alike are told apart. The words as
    /// written match first (a heading holding ` #2` or ` > ` is found as it
    /// is); only then is `Parent > Child` (its parts among the heading's
    /// ancestors, in order) or a trailing ` #N` read, N from 1 and within
    /// the matches, else refused naming the headings.
    #[test]
    fn headings_alike_are_read_by_occurrence_or_path_after_the_words_as_written() {
        let body = "# Plan\n## Billing\nMoney.\n### Notes\nBilling notes.\n## Shipping\nBoxes.\n### Notes\nShipping notes.\n#### Notes\nDeep notes.\n## Phase #2\nLiteral phase.\n## A > B\nLiteral arrow.\n## Phase\nPlain phase.\n## A\n### B\nNested b.\n";
        let read = |asked: &str| -> Result<Value, String> {
            let mut answer = json!({ "page": { "body": body } });
            section_wiki_page(&mut answer, asked).map(|()| answer)
        };
        let section = |asked: &str| read(asked).unwrap_or_else(|err| panic!("{asked}: {err}"))["page"]["body"].as_str().unwrap().to_owned();
        // The first `### Notes`, said to be one of two at its level.
        let first = read("### Notes").unwrap();
        assert_eq!(first["page"]["body"], json!("### Notes\nBilling notes."));
        assert!(first["note"].as_str().unwrap().contains("(occurrence 1 of 2, ") && first["note"].as_str().unwrap().contains("pass `### Notes #2`"), "{first}");
        // `Notes` at any level matches three: the note counts them all.
        assert!(read("Notes").unwrap()["note"].as_str().unwrap().contains("(occurrence 1 of 3, "));
        assert_eq!(section("### Notes #2"), "### Notes\nShipping notes.\n#### Notes\nDeep notes.");
        assert_eq!(section("Notes #3"), "#### Notes\nDeep notes.");
        // A path: each part a heading above it, in order.
        assert_eq!(section("## Shipping > ### Notes"), "### Notes\nShipping notes.\n#### Notes\nDeep notes.");
        assert_eq!(section("Shipping > Notes > Notes"), "#### Notes\nDeep notes.");
        assert_eq!(section("# Plan > Shipping > #### Notes"), "#### Notes\nDeep notes.", "an ancestor further up counts");
        assert_eq!(section("Billing > Notes"), "### Notes\nBilling notes.");
        let path = read("## Shipping > Notes").unwrap();
        assert!(path["note"].as_str().unwrap().contains("(occurrence 1 of 2, ") && path["note"].as_str().unwrap().contains("pass `## Shipping > Notes #2`"), "{path}");
        assert_eq!(section("## Shipping > Notes #2"), "#### Notes\nDeep notes.");
        // The words as written come first.
        assert_eq!(section("## Phase #2"), "## Phase #2\nLiteral phase.");
        assert_eq!(section("Phase"), "## Phase\nPlain phase.");
        assert_eq!(section("## A > B"), "## A > B\nLiteral arrow.");
        assert_eq!(section("## A > ### B"), "### B\nNested b.", "only a path once the words match nothing");
        // Out of range, zero, a part that matches nothing, or an empty part: refused.
        for wrong in ["### Notes #9", "### Notes #0", "Billing > Shipping", "Billing > ", " > Notes", "## Overview #2"] {
            let why = read(wrong).unwrap_err();
            assert!(why.starts_with(&format!("no section `{}` on this page; its headings: # Plan, ## Billing, ### Notes,", wrong.trim())), "{wrong}: {why}");
        }
    }

    /// WB-3C fix round: `~~~` fences (and a `~~~` inside a ```` ``` ````
    /// one) hold no heading, `\r\n` lines are read as lines, and a
    /// heading's words match in any case, beyond ASCII too.
    #[test]
    fn sections_read_tilde_fences_crlf_and_any_case() {
        let body = "# Doc\r\n## Überblick\r\nText.\r\n~~~\r\n## not one\r\n~~~\r\nAfter.\r\n```\r\n~~~\r\n## nor this\r\n```\r\nStill.\r\n## Ende\r\nEnd.\r\n";
        let mut answer = json!({ "page": { "body": body } });
        section_wiki_page(&mut answer, "ÜBERBLICK").unwrap();
        let page = &answer["page"];
        assert_eq!(page["body"], json!("## Überblick\r\nText.\r\n~~~\r\n## not one\r\n~~~\r\nAfter.\r\n```\r\n~~~\r\n## nor this\r\n```\r\nStill."));
        assert_eq!(page["section"], json!("## Überblick"));
        assert_eq!(page["headings"], json!(["# Doc", "## Überblick", "## Ende"]));
        let mut end = json!({ "page": { "body": body } });
        section_wiki_page(&mut end, "## ende").unwrap();
        assert_eq!(end["page"]["body"], json!("## Ende\r\nEnd."));
    }

    /// WB-3C fix round: past 60 headings, the list says how many more
    /// (brief and section reads alike), each listed one nameable; a long
    /// `section` refused is said back cut to 200 characters.
    #[test]
    fn many_headings_say_how_many_more_and_a_long_refusal_is_cut() {
        let body: String = (0..75).map(|n| format!("## Part {n}\nWords.\n")).collect();
        let mut answer = json!({ "page": { "body": body } });
        section_wiki_page(&mut answer, "Part 70").unwrap();
        assert_eq!((answer["page"]["headings"].as_array().unwrap().len(), answer["page"]["headings_more"].clone()), (60, json!(15)));
        assert_eq!(answer["page"]["body"], json!("## Part 70\nWords."), "past the list, still read");
        let mut brief = json!({ "page": { "body": body } });
        brief_wiki_page(&mut brief);
        assert_eq!((brief["page"]["headings"].as_array().unwrap().len(), brief["page"]["headings_more"].clone()), (60, json!(15)));
        let long = "x".repeat(5_000);
        let why = section_wiki_page(&mut json!({ "page": { "body": body } }), &long).unwrap_err();
        assert!(why.starts_with(&format!("no section `{}...` on this page;", "x".repeat(200))), "{}", &why[..300]);
        assert!(why.len() < 1_000, "{} B", why.len());
    }

    /// WB-3C: a brief read cut says how to read the whole body or one
    /// section, and a large page's brief answer stays under the cap.
    #[test]
    fn a_brief_page_says_how_to_read_a_section_and_stays_under_the_cap() {
        let body: String = (0..200).map(|n| format!("## Section {n:03} heading\n{}\n", "w".repeat(400))).collect();
        let mut answer = json!({ "page": { "slug": "big", "title": "Big", "summary": "s".repeat(120), "version": 7, "body": body }, "freshness": "fresh", "body_over_soft_limit": true, "rev": 1 });
        let bytes = body.len();
        assert!(bytes > pill_proto::WIKI_BODY_SOFT);
        brief_wiki_page(&mut answer);
        assert_eq!(answer["note"], json!(format!("oversized page ({bytes} bytes): read one heading at a time with section=\"<heading>\" (shown in headings), or omit view for the whole body")));
        assert_eq!((answer["page"]["headings"].as_array().unwrap().len(), answer["page"]["headings_more"].clone()), (60, json!(140)));
        assert!(json_bytes(&answer) < AGENT_READ_BYTE_CAP, "{} B", json_bytes(&answer));
        let mut short = json!({ "page": { "body": "# Short\nAll of it." } });
        brief_wiki_page(&mut short);
        assert!(short.get("note").is_none() && short["page"].get("preview_truncated").is_none(), "{short}");
    }

    /// WB-3D: a cut preview of a page within the soft limit keeps saying
    /// to read it whole first; one past it says to read it one heading at a
    /// time first, at the soft limit's edge as well; both stay under the cap.
    #[test]
    fn a_brief_page_past_the_soft_limit_says_to_read_it_by_section_first() {
        let soft = pill_proto::WIKI_BODY_SOFT;
        let page = |bytes: usize| -> Value {
            let mut body = String::from("# Guide\n## Part one\n");
            body.push_str(&"w".repeat(bytes - body.len()));
            assert_eq!(body.len(), bytes);
            let mut answer = json!({ "page": { "slug": "guide", "title": "Guide", "version": 1, "body": body }, "freshness": "fresh", "rev": 1 });
            brief_wiki_page(&mut answer);
            assert!(json_bytes(&answer) < AGENT_READ_BYTE_CAP, "{} B", json_bytes(&answer));
            answer
        };
        for bytes in [WIKI_PREVIEW_CHARS + 1, soft] {
            let answer = page(bytes);
            assert_eq!(answer["note"], json!("a preview: read it again with view=\"full\" (the default) for the whole body, or pass section=\"<heading>\" for one section"), "{bytes}");
            assert_eq!(answer["page"]["body_bytes"], json!(bytes));
        }
        for bytes in [soft + 1, 4 * soft] {
            let answer = page(bytes);
            let note = answer["note"].as_str().unwrap();
            assert_eq!(note, format!("oversized page ({bytes} bytes): read one heading at a time with section=\"<heading>\" (shown in headings), or omit view for the whole body"));
            assert!(note.find("section=").unwrap() < note.find("omit view").unwrap(), "{note}");
            assert_eq!(answer["page"]["headings"], json!(["# Guide", "## Part one"]));
        }
    }

    /// WB-3D (WB-3C Review 2 Minor 1): a heading's words alone that match
    /// headings at different levels name the next by those words, so the
    /// ` #2` the note offers reads the second; asked with a level, only
    /// that level's are counted and named by the matched line.
    #[test]
    fn headings_alike_at_different_levels_are_read_on_by_the_words_asked() {
        let body = "# Doc\n## Overview\nTop.\n## Usage\n### Overview\nInner.\n#### Overview\nDeepest.\n";
        let read = |asked: &str| -> Result<Value, String> {
            let mut answer = json!({ "page": { "body": body } });
            section_wiki_page(&mut answer, asked).map(|()| answer)
        };
        let first = read("Overview").unwrap();
        assert_eq!(first["page"]["body"], json!("## Overview\nTop."));
        let note = first["note"].as_str().unwrap();
        assert!(note.contains("(occurrence 1 of 3, ") && note.contains("pass `Overview #2`"), "{note}");
        let second = read("Overview #2").unwrap();
        assert_eq!(second["page"]["body"], json!("### Overview\nInner.\n#### Overview\nDeepest."));
        assert!(second["note"].as_str().unwrap().contains("(occurrence 2 of 3, ") && second["note"].as_str().unwrap().contains("pass `Overview #3`"), "{second}");
        assert_eq!(read("Overview #3").unwrap()["page"]["body"], json!("#### Overview\nDeepest."));
        // In any case, the words asked are said back trimmed.
        let lower = read("  overview ").unwrap();
        assert!(lower["note"].as_str().unwrap().contains("pass `overview #2`"), "{lower}");
        assert_eq!(read("overview #2").unwrap()["page"]["section"], json!("### Overview"));
        // With a level: only that level's, named by the matched line.
        let leveled = read("### Overview").unwrap();
        assert_eq!(leveled["page"]["body"], json!("### Overview\nInner.\n#### Overview\nDeepest."));
        assert!(leveled["note"].as_str().unwrap().contains("pass another heading"), "one at its level: {leveled}");
    }

    /// Wave 24B: the worst outline (60 headings of any length, a preview of
    /// escapes, every list full of long names, a reason without end) is held
    /// under what a harness keeps inline, its listed headings whole and
    /// nameable, the rest counted; one that fits loses nothing.
    #[test]
    fn a_threads_outline_never_spills_whatever_the_page_holds() {
        let outline = |heading: &dyn Fn(usize) -> String, opening: &str, extra: Value| -> (Value, String) {
            let body = format!("{opening}\n{}", (0..60).map(|n| format!("{}\n{}\n", heading(n), "w".repeat(400))).collect::<String>());
            let mut page = json!({ "slug": "s".repeat(160), "title": "\u{1}".repeat(120), "summary": "\u{1}".repeat(120), "version": 7, "body": body });
            page.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            let mut answer = json!({ "page": page, "freshness": "fresh", "body_over_soft_limit": true, "rev": 1 });
            assert!(outlined_for_a_thread(&answer));
            brief_wiki_page_for_a_thread(&mut answer);
            assert!(json_bytes(&answer) <= AGENT_READ_ESCAPED && json_bytes(&answer) < 10_000, "{} B", json_bytes(&answer));
            assert!(answer["page"].get("body").is_none() && !answer["note"].as_str().unwrap().contains("omit view"), "{answer}");
            (answer, body)
        };
        let names = |of: &str| json!((0..32).map(|n| format!("{of}/{}/{n}", "deep/".repeat(60))).collect::<Vec<_>>());
        let full = json!({ "stale_reason": "out of date ".repeat(5_000), "watch_paths": names("crates"), "review_paths": names("crates"), "source_threads": names("thr"), "source_commits": names("c") });
        let long = |n: usize| format!("## Part {n:02} {}", "of a long heading ".repeat(16).trim_end());

        for (opening, extra) in [("Intro.".to_owned(), json!({})), ("\u{1}".repeat(700), full.clone())] {
            let (answer, body) = outline(&long, &opening, extra);
            let listed = answer["page"]["headings"].as_array().unwrap();
            assert!(!listed.is_empty() && listed.len() < 60, "{answer}");
            assert_eq!(answer["page"]["headings_more"], json!(60 - listed.len()));
            for heading in listed {
                section_wiki_page(&mut json!({ "page": { "body": body } }), heading.as_str().unwrap()).unwrap();
            }
        }
        // One heading longer than any answer: cut, and the list goes on.
        let (giant, _) = outline(&|n| if n == 0 { format!("# {}", "x".repeat(50_000)) } else { format!("## Part {n}") }, "Intro.", json!({}));
        assert!(giant["page"]["headings"][0].as_str().unwrap().ends_with('…') && giant["page"]["headings"][59] == json!("## Part 59"), "{giant}");
        assert!(giant["page"].get("headings_more").is_none(), "{giant}");
        // Sixty of ordinary length are all listed, and nothing is left out.
        let watched = json!({ "watch_paths": ["crates/hub/src/wiki.rs"] });
        let (plain, _) = outline(&|n| format!("## Part {n:02}: how it is set up and run"), "Intro.", watched.clone());
        assert_eq!((plain["page"]["headings"].as_array().unwrap().len(), &plain["page"]["watch_paths"]), (60, &watched["watch_paths"]));
        assert!(plain["page"].get("headings_more").is_none() && plain["page"].get("watch_paths_omitted").is_none(), "{plain}");
    }

    /// Wave 24B: a page's size is its body's as sent, escapes counted.
    #[test]
    fn a_page_is_outlined_past_its_size_as_sent_and_from_two_headings() {
        let page = |opening: &str, fill: &str, sent: usize| {
            let mut body = opening.to_owned();
            let (own, each) = (json_bytes(&json!(body)) - 2, json_bytes(&json!(fill)) - 2);
            assert_eq!((sent - own) % each, 0, "the premise");
            body.push_str(&fill.repeat((sent - own) / each));
            assert_eq!(json_bytes(&json!(body)) - 2, sent);
            json!({ "page": { "body": body } })
        };
        // `# A\n## B\n` is 11 bytes sent, `# A\n` 5.
        let two = "# A\n## B\n";
        for (opening, fill, sent, outlined) in [
            (two, "w", AGENT_READ_ESCAPED, false),
            (two, "w", AGENT_READ_ESCAPED + 1, true),
            // Half the bytes, but sent as many.
            (two, "\"", AGENT_READ_ESCAPED - 1, false),
            (two, "\"", AGENT_READ_ESCAPED + 1, true),
            ("", "w", 4 * AGENT_READ_ESCAPED, false),
            ("# A\n", "w", 4 * AGENT_READ_ESCAPED, false),
            // A fenced line is no heading.
            ("# A\n```\n## B\n```\n", "w", 4 * AGENT_READ_ESCAPED, false),
        ] {
            assert_eq!(outlined_for_a_thread(&page(opening, fill, sent)), outlined, "{opening:?} {fill:?} {sent}");
        }
        // An earlier version (`revision`) has no brief: never outlined.
        assert!(!outlined_for_a_thread(&json!({ "revision": page(two, "w", 4 * AGENT_READ_ESCAPED)["page"] })));
    }
}
