//! What a poll came back with: a program's output, or an MCP tool's answer,
//! read as its trigger's manifest says; or why it is neither a page nor a
//! state.

use pill_proto::integrations_exec::{trigger_items_path_ok, IntegrationRunOutput, McpPollRun, TriggerOrder, EXEC_OUTPUT_MOST};
use pill_proto::wire::IntegrationTriggerRun;
use pill_proto::{json_path, parse_poll_items, says_rate_limited, ROUTINE_ERROR_MAX};
use serde_json::Value;

use crate::take::{state_in, StateRead};

/// How a poll did not pass anything on.
#[derive(Debug, PartialEq, Eq)]
pub enum PollMiss {
    /// It was told to wait: what it said, for its `Retry-After`.
    RateLimited(String),
    Failed(String),
}

/// The last `max` bytes of a text, from a character's start.
fn last_bytes(text: &str, max: usize) -> &str {
    let mut at = text.len().saturating_sub(max);
    while !text.is_char_boundary(at) {
        at += 1;
    }
    &text[at..]
}

/// What a poll's run said, read as its trigger reads its page
/// ([`poll_items`]): its events oldest first, or why not.
pub fn read_poll(out: &IntegrationRunOutput, run: &IntegrationTriggerRun) -> Result<Vec<serde_json::Value>, PollMiss> {
    match poll_stdout(out, run)? {
        Some(stdout) => poll_items(stdout, run.items_path.as_deref(), run.order).map_err(PollMiss::Failed),
        None => Ok(Vec::new()),
    }
}

/// What a poll that worked printed, whole; none for the quiet ending its
/// manifest names (`empty_exit`); or why it did not work.
pub(crate) fn poll_stdout<'a>(out: &'a IntegrationRunOutput, run: &IntegrationTriggerRun) -> Result<Option<&'a str>, PollMiss> {
    if out.exit_code != Some(0) {
        // Its quiet ending, as its manifest names it: found nothing, no
        // failure (jira-cli's `issue list`). A cut stderr is still read: the
        // words it holds are its program's own.
        if run.empty_exit.as_ref().is_some_and(|quiet| quiet.matches(out.exit_code, &out.stdout, &out.stderr)) {
            return Ok(None);
        }
        let said = if out.stderr.trim().is_empty() { out.stdout.trim() } else { out.stderr.trim() };
        let said = last_bytes(said, ROUTINE_ERROR_MAX / 2).to_owned();
        if says_rate_limited(&said) {
            return Err(PollMiss::RateLimited(said));
        }
        let code = out.exit_code.map_or_else(|| "a signal".to_owned(), |code| format!("code {code}"));
        return Err(PollMiss::Failed(format!("the poll exited with {code}: {said}")));
    }
    // Cut: only stdout at the cap is told as too long; otherwise a reading
    // that stopped short (a cut-off character, secret or redaction's edge)
    // or stderr running over is told as cut.
    if out.truncated {
        return Err(PollMiss::Failed(if out.stdout.len() >= EXEC_OUTPUT_MOST {
            format!("the poll printed more than {EXEC_OUTPUT_MOST} bytes: its items were not read")
        } else {
            format!("the poll's output was truncated or incomplete (limit {EXEC_OUTPUT_MOST} bytes): its items were not read")
        }));
    }
    Ok(Some(&out.stdout))
}

/// A poll's page as its items, oldest first. With no `items_path`, a JSON
/// array of objects or one object per line ([`parse_poll_items`]); with
/// one, a single JSON object whose array of objects is at that dotted path
/// (`data` in `{"object": "list", "data": [...]}`). A page listed newest
/// first (`order: newest_first`) is turned around, so its events are
/// passed on oldest first and the cursor ends on the newest. Nothing
/// printed is no item; a path not there, or not an array of objects, is an
/// error: the poll failed, and its cursor does not move.
pub fn poll_items(stdout: &str, items_path: Option<&str>, order: TriggerOrder) -> Result<Vec<serde_json::Value>, String> {
    let mut items = match items_path {
        None => parse_poll_items(stdout)?,
        Some(path) => envelope_items(stdout, path)?,
    };
    if order == TriggerOrder::NewestFirst {
        items.reverse();
    }
    Ok(items)
}

/// What is at `path` (a trigger's `items_path`) of the JSON object a poll
/// printed.
pub(crate) fn at_items_path(mut page: serde_json::Value, path: &str) -> Result<serde_json::Value, String> {
    // The hub held the manifest to it; the node holds it again.
    if !trigger_items_path_ok(path) {
        return Err("the trigger's items_path is not a dotted path of letters, digits, `_` and `-`".into());
    }
    if !page.is_object() {
        return Err(format!("the poll printed something other than a JSON object holding its items at `{path}`"));
    }
    let pointer: String = path.split('.').map(|part| format!("/{part}")).collect();
    page.pointer_mut(&pointer).map(serde_json::Value::take).ok_or_else(|| format!("what the poll printed has no `{path}`"))
}

/// The items at `path` of the one JSON object a poll printed.
fn envelope_items(stdout: &str, path: &str) -> Result<Vec<serde_json::Value>, String> {
    let text = stdout.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    items_in(serde_json::from_str(text).map_err(|err| format!("the poll printed something that is not one JSON object: {err}"))?, path)
}

fn items_in(page: serde_json::Value, path: &str) -> Result<Vec<serde_json::Value>, String> {
    let serde_json::Value::Array(items) = at_items_path(page, path)? else {
        return Err(format!("`{path}` of what the poll printed is not a JSON array"));
    };
    if let Some(at) = items.iter().position(|item| !item.is_object()) {
        return Err(format!("item {at} at `{path}` of what the poll printed is not a JSON object"));
    }
    Ok(items)
}

// ----------------------------------------------------------- a tool's answer

/// What a tool that did not fail said.
#[derive(Clone, Debug, PartialEq)]
pub enum ToolSaid {
    /// Its words for having found nothing (`empty_text_match`).
    Empty,
    Json(Value),
}

/// A failure in a tool's own words: told to wait, where they say so.
fn tool_failed(tool: &str, said: &str) -> PollMiss {
    let said = last_bytes(said.trim(), ROUTINE_ERROR_MAX / 2);
    if says_rate_limited(said) {
        return PollMiss::RateLimited(said.to_owned());
    }
    PollMiss::Failed(if said.is_empty() { format!("`{tool}` failed and did not say why") } else { format!("`{tool}` failed: {said}") })
}

fn holds_any(said: &str, words: &[String]) -> bool {
    let said = said.to_lowercase();
    words.iter().any(|word| !word.trim().is_empty() && said.contains(&word.to_lowercase()))
}

/// The JSON a text is, whole, or that follows the first blank line in it (a
/// server that heads its answer with the request it made), with what came
/// before it. A text that is one bare number or word is no JSON here.
fn json_in(text: &str) -> Option<(&str, Value)> {
    let read = |text: &str| serde_json::from_str::<Value>(text.trim()).ok().filter(|value| value.is_object() || value.is_array() || value.is_null());
    if let Some(value) = read(text) {
        return Some(("", value));
    }
    let text = text.trim_start();
    let at = text.find("\n\n").or_else(|| text.find("\r\n\r\n"))?;
    let (before, after) = text.split_at(at);
    read(after).filter(|value| !value.is_null()).map(|value| (before, value))
}

/// What a tool's answer (`tools/call`'s `result`) says, as its trigger's
/// manifest reads it. JSON is read from `structuredContent`, else from the
/// first text of `content` that holds any. A server that answers in texts
/// alone may have had them wrapped as `{"result": "<text>"}`: read as the
/// text it is.
///
/// Never taken for a page or a state: `isError`; words that are no JSON,
/// but for those its manifest says mean nothing was found; words its
/// manifest says mean it failed (`error_text_match`), which are looked for
/// before those for nothing found, and never in the JSON itself, where a
/// message someone wrote may hold them; JSON whose `error_field` is there
/// (and not null, false or empty); and an answer that says nothing at all.
/// `scrub` goes over the JSON once read out of a text, where a secret
/// written with JSON's escapes shows only then.
pub fn read_tool_result(result: &Value, call: &McpPollRun, scrub: &dyn Fn(&mut Value)) -> Result<ToolSaid, PollMiss> {
    let tool = &call.tool_name;
    if !result.is_object() {
        return Err(PollMiss::Failed(format!("`{tool}` gave no result")));
    }
    let content: Vec<&str> = result.get("content").and_then(Value::as_array).into_iter().flatten().filter(|item| item.get("type").and_then(Value::as_str) == Some("text")).filter_map(|item| item.get("text").and_then(Value::as_str)).collect();
    if result.get("isError").and_then(Value::as_bool) == Some(true) {
        return Err(tool_failed(tool, &content.join("\n")));
    }
    let structured = result.get("structuredContent").filter(|value| !value.is_null());
    let wrapped = structured.and_then(Value::as_object).filter(|map| map.len() == 1).and_then(|map| map.get("result")).and_then(Value::as_str);
    let texts: Vec<&str> = wrapped.map_or(content, |text| vec![text]);
    let found = match structured.filter(|_| wrapped.is_none()) {
        Some(value) => Some((String::new(), value.clone())),
        None => texts.iter().find_map(|text| json_in(text)).map(|(before, value)| (before.to_owned(), value)),
    };
    let Some((before, mut json)) = found else {
        let said = texts.join("\n");
        if holds_any(&said, &call.error_text_match) {
            return Err(tool_failed(tool, &said));
        }
        if holds_any(&said, &call.empty_text_match) {
            return Ok(ToolSaid::Empty);
        }
        if said.trim().is_empty() {
            return Err(PollMiss::Failed(format!("`{tool}` answered nothing")));
        }
        if says_rate_limited(&said) {
            return Err(tool_failed(tool, &said));
        }
        return Err(PollMiss::Failed(format!("`{tool}` answered something that is not JSON: {}", last_bytes(said.trim(), ROUTINE_ERROR_MAX / 2))));
    };
    scrub(&mut json);
    if holds_any(&before, &call.error_text_match) {
        return Err(tool_failed(tool, &before));
    }
    if let Some(why) = call.error_field.as_deref().and_then(|field| json_path(&json, field)).filter(|why| !nothing(why)) {
        return Err(tool_failed(tool, &why.as_str().map_or_else(|| why.to_string(), str::to_owned)));
    }
    Ok(ToolSaid::Json(json))
}

/// Whether an `error_field` says there was no error.
fn nothing(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

/// A tool's answer as its events, oldest first, as [`crate::read_poll`]
/// reads a program's: the array of objects at `items_path`, or the answer
/// itself, one object being one event.
pub fn tool_items(said: ToolSaid, run: &IntegrationTriggerRun) -> Result<Vec<Value>, PollMiss> {
    let mut items = match (said, run.items_path.as_deref()) {
        (ToolSaid::Empty, _) => Vec::new(),
        (ToolSaid::Json(page), Some(path)) => items_in(page, path).map_err(PollMiss::Failed)?,
        (ToolSaid::Json(Value::Array(items)), None) => match items.iter().position(|item| !item.is_object()) {
            Some(at) => return Err(PollMiss::Failed(format!("item {at} of what the tool answered is not a JSON object"))),
            None => items,
        },
        (ToolSaid::Json(one @ Value::Object(_)), None) => vec![one],
        (ToolSaid::Json(_), None) => return Err(PollMiss::Failed("the tool answered neither a JSON object nor an array of them".into())),
    };
    if run.order == TriggerOrder::NewestFirst {
        items.reverse();
    }
    Ok(items)
}

/// A tool's answer as a state, as [`crate::read_state`] reads a program's.
/// Its words for nothing found are an empty list, or, for the one thing it
/// watches (no `dedupe_key` tells several apart), nothing now.
pub fn tool_state(said: ToolSaid, run: &IntegrationTriggerRun) -> Result<StateRead, PollMiss> {
    match said {
        ToolSaid::Empty if run.dedupe_key.is_some() => Ok(StateRead::Many(Vec::new())),
        ToolSaid::Empty => Ok(StateRead::One(Value::Null)),
        ToolSaid::Json(state) => state_in(state, run),
    }
}
