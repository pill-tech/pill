//! What a page of events, or a state, comes to: what is new or changed since
//! the last, kept before it is passed on.

use std::collections::{BTreeMap, BTreeSet};

use pill_proto::integrations_exec::{
    check_tool_params, check_trigger_params, fill_tool_args, substitute_trigger_args, tool_args_params, trigger_items_path_ok, whole_value_pattern, EscapeOptions, IntegrationRunOutput, MCP_TOOL_NAME_MOST,
};
use pill_proto::wire::IntegrationTriggerRun;
use pill_proto::{dedupe_id, json_path, normalize_trigger_event, Millis, NormalizedTriggerEvent, TriggerRunKind, ROUTINE_PAYLOAD_MAX, TRIGGER_FIELDS_MAX, TRIGGER_ITEMS_PER_POLL_MAX, TRIGGER_KEY_MAX};
use sha2::{Digest, Sha256};

use crate::read::{at_items_path, poll_stdout, PollMiss};
use crate::store::{TriggerKey, TriggerStore, TRIGGER_SNAPSHOTS_MAX};

fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// How an event is known when it is seen again: its id (the manifest's
/// `dedupe_key`; hashed when it would not fit [`TRIGGER_KEY_MAX`], so a
/// long id is still kept and never passed on twice), else its payload's
/// hash.
pub fn seen_key(event: &NormalizedTriggerEvent) -> String {
    match &event.item_id {
        Some(id) => id_key(id),
        None => format!("sha256:{}", sha256_hex(&serde_json::to_string(&event.payload).unwrap_or_default())),
    }
}

/// How a thing with an id is known, within [`TRIGGER_KEY_MAX`].
pub fn id_key(id: &str) -> String {
    let key = format!("id:{id}");
    if key.len() <= TRIGGER_KEY_MAX { key } else { format!("idsha256:{}", sha256_hex(id)) }
}

/// A cursor a later run may be given: never one read as a flag, nor one
/// naming a path a call held in its sandbox is refused, under the run's own
/// switches and this machine's OS (`opts`,
/// [`pill_proto::integrations_exec::escapes_with`]: a bare `$NAME` where the
/// manifest blocks one, a drive-relative `C:x` or bare `%NAME%` on
/// Windows): kept, it would have every later poll refused until a reset.
pub fn cursor_ok(cursor: &str, opts: EscapeOptions) -> bool {
    !cursor.is_empty()
        && !cursor.starts_with('-')
        && cursor.len() <= TRIGGER_KEY_MAX
        && !cursor.chars().any(char::is_control)
        && !pill_proto::integrations_exec::escapes_with(cursor, opts)
}

/// What a trigger run's cursors are held to: its manifest's switches, on
/// this machine's OS.
pub fn cursor_options(run: &IntegrationTriggerRun) -> EscapeOptions {
    EscapeOptions::of_run_on(&run.run, cfg!(windows))
}

/// Whether a parameter's value is, whole, what its `pattern` says: the
/// engine the hub's check runs too (linear in time, its size bounded).
fn param_matches(pattern: &str, value: &str) -> Result<bool, String> {
    let compiled = |text: &str| regex::RegexBuilder::new(text).size_limit(1 << 20).build().map_err(|err| err.to_string());
    compiled(pattern)?;
    Ok(compiled(&whole_value_pattern(pattern))?.is_match(value))
}

/// What a trigger asks beyond its command, held here to the rules the hub
/// held it to: its parameters, its filter, and the fields whose change it
/// watches.
pub fn check_run(run: &IntegrationTriggerRun) -> Result<(), String> {
    match (&run.mcp, run.kind) {
        (Some(call), TriggerRunKind::McpPoll) => {
            // Its server runs with its manifest's words alone.
            if !run.run.argv.is_empty() || run.empty_exit.is_some() {
                return Err("a tool's poll runs no words of a program's".into());
            }
            if call.tool_name.is_empty() || call.tool_name.len() > MCP_TOOL_NAME_MOST {
                return Err("a tool's poll names the tool it calls".into());
            }
            tool_args_params(&call.tool_args)?;
        }
        (None, TriggerRunKind::McpPoll) => return Err("a tool's poll names the tool it calls".into()),
        (Some(_), _) => return Err("only a tool's poll calls a tool".into()),
        (None, _) => {}
    }
    check_params(run)?;
    if let Some(filter) = &run.match_filter {
        filter.validate()?;
    }
    if run.shared && run.match_filter.is_some() {
        return Err("a trigger several listen to passes every event on: its filters are the hub's to read".into());
    }
    if run.diff_fields.is_empty() {
        return Ok(());
    }
    if !run.kind.polls() || pages_by_cursor(run) {
        return Err("only a poll with no {cursor} watches for a change of state".into());
    }
    if run.diff_fields.len() > TRIGGER_FIELDS_MAX || !run.diff_fields.iter().all(|field| trigger_items_path_ok(field)) {
        return Err(format!("the fields a poll watches are at most {TRIGGER_FIELDS_MAX} dotted paths of letters, digits, `_` and `-`"));
    }
    Ok(())
}

/// A run's parameters, held to what its trigger declares: as a program's
/// words, or as a tool's arguments.
fn check_params(run: &IntegrationTriggerRun) -> Result<(), String> {
    let check = if run.kind == TriggerRunKind::McpPoll { check_tool_params } else { check_trigger_params };
    check(&run.param_specs, &run.params, cursor_options(run), &param_matches)
}

/// The arguments of one call of a tool's poll, as [`args_of`]: filled value
/// by value in the JSON itself ([`fill_tool_args`]).
pub fn tool_args_of(run: &IntegrationTriggerRun, cursor: &str) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let call = run.mcp.as_ref().ok_or("the trigger names no tool to call")?;
    check_params(run)?;
    fill_tool_args(&call.tool_args, cursor, &run.params, &run.param_specs)
}

/// The arguments of one run: the trigger's own, its parameters and where it
/// stopped reading filled in. Checked again each time, before anything runs.
pub fn args_of(run: &IntegrationTriggerRun, cursor: &str) -> Result<Vec<String>, String> {
    check_params(run)?;
    substitute_trigger_args(&run.run.argv, cursor, &run.params, &run.param_specs)
}

/// The mark a trigger's state is kept under: the routine's last reset, and,
/// where it sets parameters, watches a state, knows an event by several
/// fields or calls a tool, what it reads. Another
/// repository's cursor, or another flight's state, is never read as this
/// one's: the state starts afresh. One with none of them keeps the mark it always
/// had, so nothing kept before is lost.
pub fn state_epoch(run: &IntegrationTriggerRun) -> String {
    if let Some(call) = &run.mcp {
        let reads = serde_json::json!([run.cursor_epoch, run.params, run.diff_fields, run.items_path, run.dedupe_key, call.server_id, call.tool_name]);
        return format!("{}#{}", run.cursor_epoch, sha256_hex(&reads.to_string()));
    }
    if run.params.is_empty() && run.diff_fields.is_empty() && !run.dedupe_key.as_deref().is_some_and(pill_proto::is_composite_key) {
        return run.cursor_epoch.clone();
    }
    let reads = serde_json::json!([run.cursor_epoch, run.params, run.diff_fields, run.items_path, run.dedupe_key]);
    format!("{}#{}", run.cursor_epoch, sha256_hex(&reads.to_string()))
}

/// Takes over what the watchers a trigger goes on from kept
/// ([`IntegrationTriggerRun::adopt`]): the cursor, the seen items and the
/// state read last of the oldest that still has them, where it read the very
/// same thing. Whether there was any: none once it was done, and what
/// `routine` keeps of its own stands.
pub fn adopt(store: &TriggerStore, routine: &str, run: &IntegrationTriggerRun, now: Millis) -> Result<bool, String> {
    let to = TriggerKey::of(routine, run);
    for from in &run.adopt {
        let was = TriggerKey { routine: from.routine.clone(), profile: from.profile_id.clone(), ..to.clone() };
        let mark = state_epoch(&IntegrationTriggerRun { cursor_epoch: from.cursor_epoch.clone(), ..run.clone() });
        if was == to {
            // It ran under this very id before, and never left it here.
            if store.kept_epoch(&to)?.as_deref() == Some(mark.as_str()) {
                return Ok(false);
            }
        } else if store.move_state(&was, &mark, &to, &state_epoch(run), now)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether the routine asked for an event like this one.
fn wanted(run: &IntegrationTriggerRun, event: &NormalizedTriggerEvent) -> bool {
    run.match_filter.as_ref().is_none_or(|filter| filter.matches(event))
}

/// The most polls a `{cursor}` trigger runs to catch up before it passes
/// anything on: past it, it takes what it has seen as caught up.
pub const TRIGGER_PRIME_POLLS_MAX: u32 = 50;

/// How a run's items are taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taking {
    /// Caught up: what is new is passed on.
    Live,
    /// Catching up: what is there is noted, nothing passed on. `settle`:
    /// this run counts as caught up whatever it finds (a trigger with no
    /// `{cursor}` sees its whole window at once; or the catch-up's cap).
    Priming { settle: bool },
}

/// Whether a trigger's arguments read where it stopped (`{cursor}`): it
/// then pages through what is there before it is caught up.
pub fn pages_by_cursor(run: &IntegrationTriggerRun) -> bool {
    match &run.mcp {
        Some(call) => call.reads_cursor(),
        None => run.run.argv.iter().any(|arg| arg.contains(pill_proto::integrations_exec::CURSOR_PLACEHOLDER)),
    }
}

/// What one run read, kept before it is passed on: the events not seen
/// before (each one JSON line, [`NormalizedTriggerEvent::line`]), with the
/// cursor moved to the last that says one. While it catches up
/// ([`Taking::Priming`]) nothing is passed on, and it is caught up once a
/// run finds nothing it had not seen (or `settle`). An event the routine's
/// filter does not match is noted as seen all the same, and not passed on.
/// Whether it is caught up now comes back with the lines.
pub fn take_items(store: &TriggerStore, key: &TriggerKey, run: &IntegrationTriggerRun, items: Vec<serde_json::Value>, taking: Taking, now: Millis) -> Result<(Vec<String>, bool), String> {
    let mut lines = Vec::new();
    let mut fresh: Vec<String> = Vec::new();
    let mut cursor: Option<String> = None;
    let opts = cursor_options(run);
    for item in items.into_iter().take(TRIGGER_ITEMS_PER_POLL_MAX) {
        let event = normalize_trigger_event(&run.integration_id, &run.profile_id, &run.trigger_id, run.cursor_field.as_deref(), run.dedupe_key.as_deref(), item, now);
        if let Some(at) = event.cursor.as_deref().filter(|c| cursor_ok(c, opts)) {
            cursor = Some(at.to_owned());
        }
        let known = seen_key(&event);
        if fresh.contains(&known) || store.is_seen(key, &known)? {
            continue;
        }
        fresh.push(known);
        if wanted(run, &event) {
            lines.push(event.line_keeping(&run.keep_fields));
        }
    }
    let caught_up = match taking {
        Taking::Live => true,
        Taking::Priming { settle } => settle || fresh.is_empty(),
    };
    store.record(key, cursor.as_deref(), &fresh, caught_up, now)?;
    Ok((if taking == Taking::Live { lines } else { Vec::new() }, caught_up))
}

// -------------------------------------------------------- a change of state

/// The watched fields of one thing, by their dotted paths: null for one that
/// is not there.
pub type WatchedFields = BTreeMap<String, serde_json::Value>;

/// What a poll for a change of state printed.
#[derive(Clone, Debug, PartialEq)]
pub enum StateRead {
    /// Nothing at all: it says nothing of the state.
    Nothing,
    /// The one thing it watches: an object, or null for nothing now (no
    /// ride in progress; a list that is empty).
    One(serde_json::Value),
    /// Several, told apart by the trigger's `dedupe_key`.
    Many(Vec<serde_json::Value>),
}

/// The key the one thing a [`StateRead::One`] watches is kept under. Never
/// one an id gives ([`id_key`]).
const ONE: &str = "";

/// Reads what a poll for a change of state printed: one JSON value, or the
/// one at `items_path` in the object it printed. A path that is not there,
/// or a value that is no object, null or array of objects, is an error: a
/// failed read is never taken for a state. The quiet ending its manifest
/// names (`empty_exit`) says it found nothing, as null does.
pub fn read_state(out: &IntegrationRunOutput, run: &IntegrationTriggerRun) -> Result<StateRead, PollMiss> {
    let text = match poll_stdout(out, run)? {
        Some(text) if text.trim().is_empty() => return Ok(StateRead::Nothing),
        Some(text) => text.trim(),
        None => return Ok(StateRead::One(serde_json::Value::Null)),
    };
    let printed: serde_json::Value = serde_json::from_str(text).map_err(|err| PollMiss::Failed(format!("the poll printed something that is not one JSON value: {err}")))?;
    state_in(printed, run)
}

/// [`read_state`] of an answer already read as JSON.
pub(crate) fn state_in(printed: serde_json::Value, run: &IntegrationTriggerRun) -> Result<StateRead, PollMiss> {
    let state = match run.items_path.as_deref() {
        None => printed,
        Some(path) => at_items_path(printed, path).map_err(PollMiss::Failed)?,
    };
    match state {
        serde_json::Value::Object(_) | serde_json::Value::Null => Ok(StateRead::One(state)),
        serde_json::Value::Array(items) => match items.iter().position(|item| !item.is_object()) {
            Some(at) => Err(PollMiss::Failed(format!("item {at} of what the poll printed is not a JSON object"))),
            None => Ok(StateRead::Many(items)),
        },
        _ => Err(PollMiss::Failed("what the poll printed is neither a JSON object, null nor an array of objects".into())),
    }
}

/// What changed since the poll before, kept before it is passed on: one
/// event for each thing, `{change, previous, current, changed_fields,
/// snapshot}`. The first poll (`primed` false) only takes note. Of the one
/// thing a state is, a watched field that is not what it was is a change
/// (`changed`). Of a list, each item is told apart by its `dedupe_key`: one
/// with a watched field that changed, one not there before (`added`,
/// `previous` null) and one no longer there (`removed`, `current` null).
/// Nothing printed says nothing of the state: no item is removed by it, and
/// a first poll that prints nothing has taken note of nothing, so the next
/// is still the first.
/// More changes than one poll passes on ([`TRIGGER_ITEMS_PER_POLL_MAX`])
/// are found again by the next. A change the routine's filter does not
/// match is kept all the same, and not passed on.
pub fn take_state(store: &TriggerStore, key: &TriggerKey, run: &IntegrationTriggerRun, read: StateRead, primed: bool, now: Millis) -> Result<Vec<String>, String> {
    let before = store.snapshots(key)?;
    let listed_before = || before.keys().any(|known| known != ONE);
    // A tool that answers a bare `null` where it gave a list says nothing of
    // what became of it: taking it for an empty one would say each was gone.
    if run.mcp.is_some() && run.items_path.is_none() && matches!(read, StateRead::One(serde_json::Value::Null)) && listed_before() {
        return Err("the tool answered `null` where it gave a list before: nothing is taken as gone".into());
    }
    // Null where a list was: a program that writes an empty one so.
    let read = match read {
        StateRead::One(serde_json::Value::Null) if listed_before() => StateRead::Many(Vec::new()),
        read => read,
    };
    let mut things: Vec<(String, Option<String>, serde_json::Value)> = Vec::new();
    let mut present = BTreeSet::new();
    let listed = matches!(read, StateRead::Many(_));
    match read {
        StateRead::Nothing => return Ok(Vec::new()),
        StateRead::One(state) => {
            present.insert(ONE.to_owned());
            things.push((ONE.to_owned(), run.dedupe_key.as_deref().and_then(|path| dedupe_id(&state, path)), state));
        }
        StateRead::Many(items) => {
            if items.len() > TRIGGER_SNAPSHOTS_MAX {
                return Err(format!("the poll printed {} things to watch, and a trigger watches at most {TRIGGER_SNAPSHOTS_MAX}", items.len()));
            }
            let path = run.dedupe_key.as_deref().ok_or("the poll printed an array, and its trigger names no dedupe_key to tell its items apart")?;
            for (at, item) in items.into_iter().enumerate() {
                let id = dedupe_id(&item, path).ok_or_else(|| format!("item {at} of what the poll printed has no `{path}` to tell it apart"))?;
                let known = id_key(&id);
                // Listed twice: the first is it.
                if present.insert(known.clone()) {
                    things.push((known, Some(id), item));
                }
            }
        }
    }
    let watched: Vec<WatchedFields> = things.iter().map(|(_, _, state)| run.diff_fields.iter().map(|field| (field.clone(), json_path(state, field).cloned().unwrap_or_default())).collect()).collect();
    let mut lines = Vec::new();
    let mut say = |id: Option<String>, change: &str, previous: Option<&WatchedFields>, current: Option<&WatchedFields>, changed_fields: Vec<&String>, snapshot: &serde_json::Value| {
        let payload = serde_json::json!({ "change": change, "previous": previous, "current": current, "changed_fields": changed_fields, "snapshot": snapshot });
        let mut event = normalize_trigger_event(&run.integration_id, &run.profile_id, &run.trigger_id, None, None, payload, now);
        event.item_id = id;
        if wanted(run, &event) {
            lines.push(state_line(event, &run.keep_fields));
        }
        lines.len() < TRIGGER_ITEMS_PER_POLL_MAX
    };
    let mut room = true;
    let mut gone = Vec::new();
    for (known, previous) in before.iter().filter(|(known, _)| !present.contains(*known)) {
        // What it was before it was a list (or one thing) is no item.
        if primed && listed && known != ONE {
            if !room {
                break;
            }
            let had = previous.iter().filter(|(_, value)| !value.is_null()).map(|(field, _)| field).collect();
            // An id kept by its hash is not known again.
            room = say(known.strip_prefix("id:").map(str::to_owned), "removed", Some(previous), None, had, &serde_json::Value::Null);
        }
        gone.push(known.clone());
    }
    let mut changed = Vec::new();
    for ((known, id, state), current) in things.iter().zip(&watched) {
        let previous = before.get(known);
        let kept = as_kept(current)?;
        if previous == Some(&kept) {
            continue;
        }
        let changed_fields: Vec<&String> = kept.iter().filter(|(field, value)| previous.and_then(|p| p.get(*field)).unwrap_or(&serde_json::Value::Null) != *value).filter_map(|(field, _)| current.get_key_value(field)).map(|(field, _)| field).collect();
        let change = if listed && previous.is_none() { "added" } else { "changed" };
        if primed && (change == "added" || !changed_fields.is_empty()) {
            if !room {
                break;
            }
            room = say(id.clone(), change, previous, Some(current), changed_fields, state);
        }
        changed.push((known.clone(), current));
    }
    if !primed || !changed.is_empty() || !gone.is_empty() {
        store.record_snapshots(key, &changed, &gone, now)?;
    }
    Ok(lines)
}

/// Watched fields as they read back once kept: written as JSON and read
/// again. What is kept is compared with this, never with the fields as they
/// were printed: unless serde_json is built with `float_roundtrip`, some
/// numbers read back a hair off, and would be a change at every poll.
fn as_kept(fields: &WatchedFields) -> Result<WatchedFields, String> {
    serde_json::to_string(fields).and_then(|text| serde_json::from_str(&text)).map_err(|err| format!("the state could not be written: {err}"))
}

/// A change's line: one too long to pass on whole goes without its
/// `snapshot` (`snapshot_dropped`), so what changed still reaches the
/// routine; of one the hub reads the filters of, the snapshot's own `keep`
/// fields stay.
fn state_line(mut event: NormalizedTriggerEvent, keep: &[String]) -> String {
    if serde_json::to_string(&event).is_ok_and(|text| text.len() > ROUTINE_PAYLOAD_MAX) {
        let of_snapshot: Vec<String> = keep.iter().filter(|field| field.starts_with("snapshot.")).cloned().collect();
        let mut left = pill_proto::picked_fields(&event.payload, &of_snapshot);
        event.payload["snapshot"] = left["snapshot"].take();
        event.payload["snapshot_dropped"] = true.into();
    }
    event.line_keeping(keep)
}
