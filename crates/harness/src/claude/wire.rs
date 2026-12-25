//! Claude CLI stream-json wire frames (stdout JSONL + stdin lines).
//!
//! Tolerant by construction: every field defaults, unknown frame types map to
//! [`Frame::Other`], so a newer CLI never breaks parsing — we only read the
//! fields the normalizer needs (spec: docs/research/harness.md).

use serde::Deserialize;
use serde_json::{Value, json};
use zeron_proto::ReasoningLevel;

use super::catalog::apply_ultrathink;

/// One parsed stdout line.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub(crate) enum Frame {
    System(SystemFrame),
    StreamEvent(StreamEventFrame),
    Assistant(MessageFrame),
    User(MessageFrame),
    RateLimit(RateLimitFrame),
    Result(ResultFrame),
    ControlRequest(ControlRequestFrame),
    /// The CLI's answer to one of our control requests.
    ControlResponse(ControlResponseFrame),
    /// Where the CLI has taken one of our stdin user messages.
    CommandLifecycle(CommandLifecycleFrame),
    /// control_cancel_request / anything unknown.
    Other,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ControlResponseFrame {
    #[serde(default)]
    pub response: ControlResponseBody,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ControlResponseBody {
    #[serde(default)]
    pub request_id: String,
    /// `success` or `error`.
    #[serde(default)]
    pub subtype: String,
    /// Why an `error` response failed (a string on every CLI seen so far).
    #[serde(default)]
    pub error: Option<Value>,
}

impl ControlResponseBody {
    /// The failure text of an `error` response; `None` for a success.
    pub fn error_message(&self) -> Option<String> {
        if self.subtype != "error" {
            return None;
        }
        Some(match &self.error {
            Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_owned(),
            Some(other @ Value::Object(_)) => other
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| other.to_string()),
            _ => "the request failed".to_owned(),
        })
    }
}

/// `{"type":"command_lifecycle","command_uuid":…,"state":…}` — emitted for
/// every stdin user message carrying a `uuid` (verified live against CLI
/// 2.1.286): `queued` when read, `started` when a turn takes it up (a `next`
/// steer starts mid-turn, at the step boundary it folds into), then
/// `completed` or `cancelled` (its turn was aborted by a later `now` steer
/// or an interrupt). Background-task wake turns carry no command at all.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct CommandLifecycleFrame {
    #[serde(default)]
    pub command_uuid: String,
    #[serde(default)]
    pub state: String,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct SystemFrame {
    #[serde(default)]
    pub subtype: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub session_id: String,
    /// `task_notification`: the spawning Agent tool's id, or the latest
    /// SendMessage id after a resume. Stop notifications may omit it.
    #[serde(default, alias = "toolUseId")]
    pub tool_use_id: Option<String>,
    /// `task_notification` terminal status (`completed`/`failed`/`killed`…).
    #[serde(default)]
    pub status: Option<String>,
    /// `task_started` / `task_notification`: stable agent/task id
    /// (`SendMessage`'s `to:` address), used to retain spawn identity.
    #[serde(default, alias = "taskId")]
    pub task_id: Option<String>,
    /// `task_started`: the task is a subagent's own (a background command a
    /// subagent ran), not the main agent's. `Option`: a `null` must not cost
    /// the frame.
    #[serde(default)]
    pub owned_by_subagent: Option<bool>,
    /// `task_started`: present only for AGENT tasks (a subagent spawning),
    /// absent on subagent-owned background shell tasks.
    #[serde(default)]
    pub subagent_type: Option<String>,
    /// `task_started`: the task's one-line name, `/<skill>` for a forked
    /// skill (live-verified 2.1.310).
    #[serde(default)]
    pub description: Option<String>,
    /// `task_started`: the subagent's opening prompt, a forked skill's body.
    /// A `Value`: a shape we don't expect must not cost the frame.
    #[serde(default)]
    pub prompt: Option<Value>,
    /// `background_tasks_changed`: every background task the session holds
    /// now (agents and shells) — the authoritative set, not a delta.
    #[serde(default)]
    pub tasks: Option<Vec<Value>>,
    /// `api_retry`: which retry this is, of how many, and the wait before it.
    #[serde(default)]
    pub attempt: Option<u64>,
    #[serde(default)]
    pub max_retries: Option<u64>,
    #[serde(default)]
    pub retry_delay_ms: Option<f64>,
    /// `api_retry`: the HTTP status and a terse error kind (`rate_limit`, …).
    #[serde(default)]
    pub error_status: Option<u64>,
    #[serde(default)]
    pub error: Option<Value>,
    /// `api_retry` of a subagent's own request, where the CLI tags it: the
    /// spawning call's id. Absent on the parent's own retries.
    #[serde(default)]
    pub parent_tool_use_id: Option<String>,
    /// `compact_boundary`: `{trigger, pre_tokens, post_tokens}`.
    #[serde(default)]
    pub compact_metadata: Option<Value>,
    /// `init` and `status`: the permission mode the CLI is in now. A `status`
    /// follows every change, ours or its own (leaving plan mode).
    #[serde(default, rename = "permissionMode")]
    pub permission_mode: Option<String>,
    /// `thinking_tokens`: how many thinking tokens the model produced since
    /// the last such frame. Positive, the model is generating (its thinking
    /// may be summarized or redacted, so no delta carries it).
    #[serde(default)]
    pub estimated_tokens_delta: Option<u64>,
    /// `informational`, `model_refusal_fallback`, `model_refusal_no_fallback`:
    /// the notice the CLI shows a person.
    #[serde(default, deserialize_with = "text_or_none")]
    pub content: Option<String>,
    /// `model_refusal_fallback`: what set the switch off (`refusal`).
    #[serde(default, deserialize_with = "text_or_none")]
    pub trigger: Option<String>,
    /// `model_refusal_fallback`: `session` (the main thread fell back and the
    /// session stays on the fallback model) or `local` (only a subagent's or
    /// a side question's answer came from it). Absent on older CLIs, which
    /// the CLI's own schema says to read as `session`.
    #[serde(default, deserialize_with = "text_or_none")]
    pub scope: Option<String>,
    #[serde(default, deserialize_with = "text_or_none")]
    pub original_model: Option<String>,
    #[serde(default, deserialize_with = "text_or_none")]
    pub fallback_model: Option<String>,
    /// `model_refusal_*`: the refused response's `stop_details` (`cyber`, …),
    /// an open set; often `null`.
    #[serde(default, deserialize_with = "text_or_none")]
    pub api_refusal_category: Option<String>,
    #[serde(default, deserialize_with = "text_or_none")]
    pub api_refusal_explanation: Option<String>,
}

/// A string field that anything but a string (a `null`, a later CLI's object)
/// leaves absent: it must not cost the frame.
fn text_or_none<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(from)? {
        Value::String(text) => Some(text),
        _ => None,
    })
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct StreamEventFrame {
    #[serde(default)]
    pub parent_tool_use_id: Option<String>,
    #[serde(default)]
    pub event: StreamEventBody,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct StreamEventBody {
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub delta: Delta,
    /// `content_block_start`: the block that opens. A `tool_use` one names
    /// its call's id before the whole `assistant` frame arrives.
    #[serde(default)]
    pub content_block: Option<StreamContentBlock>,
}

/// The block a `content_block_start` stream event opens (only what the
/// driver reads of it).
#[derive(Debug, Default, Deserialize)]
pub(crate) struct StreamContentBlock {
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct Delta {
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub thinking: String,
    /// `message_delta`: why the model stopped (`end_turn`, `tool_use`,
    /// `max_tokens`, …). The CLI's top-level `assistant` frames leave theirs
    /// `null` (live-verified 2.1.228, 2.1.310): this is where it says.
    #[serde(default)]
    pub stop_reason: Option<String>,
    /// `message_delta` that stopped on `refusal`: what the API says of it.
    #[serde(default, deserialize_with = "stop_details")]
    pub stop_details: Option<StopDetails>,
}

/// Why the API's safeguards stopped a message (`stop_details`).
#[derive(Debug, Default, Deserialize)]
pub(crate) struct StopDetails {
    /// `cyber`, `bio`, …: an open set.
    #[serde(default, deserialize_with = "text_or_none")]
    pub category: Option<String>,
    #[serde(default, deserialize_with = "text_or_none")]
    pub explanation: Option<String>,
}

/// `stop_details`, absent in any shape but the one we read.
fn stop_details<'de, D: serde::Deserializer<'de>>(
    from: D,
) -> Result<Option<StopDetails>, D::Error> {
    let value = Value::deserialize(from)?;
    Ok(value
        .is_object()
        .then(|| serde_json::from_value(value).ok())
        .flatten())
}

/// An `assistant` or `user` frame (an Anthropic API message envelope).
#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessageFrame {
    #[serde(default)]
    pub uuid: Option<String>,
    #[serde(default)]
    pub parent_tool_use_id: Option<String>,
    #[serde(default)]
    pub message: MessageBody,
    /// Terse assistant-level error code (`rate_limit`, `billing_error`, …).
    #[serde(default)]
    pub error: Option<String>,
    /// Bookkeeping frame, not a person typing. Image scale notes ride this.
    /// (`isMeta` in a saved transcript; the live stream spells its fields in
    /// snake case.)
    #[serde(default, rename = "isMeta", alias = "is_meta")]
    pub is_meta: bool,
    /// Structured tool outcome. An image result repeats its bytes here when
    /// the content blocks do not. (`toolUseResult` in a saved transcript,
    /// `tool_use_result` on the live stream.)
    #[serde(default, rename = "toolUseResult", alias = "tool_use_result")]
    pub tool_use_result: Option<Value>,
    /// The CLI's own words for an API call that failed, said as an
    /// assistant message of its own (`<synthetic>`), with or without a terse
    /// [`MessageFrame::error`] code. (`isApiErrorMessage` in a saved
    /// transcript, `is_api_error_message` on the live stream.)
    #[serde(default, rename = "isApiErrorMessage", alias = "is_api_error_message")]
    pub is_api_error_message: bool,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct MessageBody {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub usage: Option<Value>,
    /// Either a plain string or an array of content blocks.
    #[serde(default)]
    pub content: Value,
    /// Why the API stopped this message (`end_turn`, `tool_use`,
    /// `refusal`, …).
    #[serde(default)]
    pub stop_reason: Option<String>,
}

impl MessageBody {
    pub fn blocks(&self) -> impl Iterator<Item = ContentBlock> + '_ {
        self.content
            .as_array()
            .map(|a| a.as_slice())
            .unwrap_or_default()
            .iter()
            .filter_map(|b| serde_json::from_value(b.clone()).ok())
    }
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ContentBlock {
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub text: String,
    /// A `thinking` block's (summarized) text.
    #[serde(default)]
    pub thinking: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub input: Value,
    #[serde(default)]
    pub tool_use_id: String,
    #[serde(default)]
    pub is_error: Option<bool>,
    /// A `tool_result`'s content: a string, or an array of content blocks.
    #[serde(default)]
    pub content: Value,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RateLimitFrame {
    #[serde(default)]
    pub rate_limit_info: RateLimitInfo,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct RateLimitInfo {
    #[serde(default)]
    pub status: String,
    #[serde(rename = "rateLimitType", default)]
    pub rate_limit_type: Option<String>,
    /// `allowed`/`allowed_warning` when the account may spend provisioned
    /// overage past a rejected window.
    #[serde(rename = "overageStatus", default)]
    pub overage_status: Option<String>,
    #[serde(rename = "isUsingOverage", default)]
    pub is_using_overage: bool,
    #[serde(rename = "overageInUse", default)]
    pub overage_in_use: bool,
}

impl RateLimitInfo {
    /// A rejected window that actually blocks the turn: an account spending
    /// provisioned overage keeps running despite the reject.
    pub fn blocks(&self) -> bool {
        self.status == "rejected"
            && !matches!(
                self.overage_status.as_deref(),
                Some("allowed" | "allowed_warning")
            )
            && !self.is_using_overage
            && !self.overage_in_use
    }
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ResultFrame {
    #[serde(default, rename = "modelUsage")]
    pub model_usage: std::collections::BTreeMap<String, Value>,
    #[serde(default)]
    pub subtype: String,
    #[serde(default)]
    pub result: Option<String>,
    #[serde(default)]
    pub errors: Vec<Value>,
    #[serde(default)]
    pub usage: UsageBody,
    #[serde(default)]
    pub session_id: Option<String>,
    /// Set on API failures the CLI still files under `subtype: "success"`
    /// (an invalid key, an overloaded or rate-limited API): the turn did no
    /// real work.
    #[serde(default)]
    pub is_error: bool,
    /// Why the turn ended (`completed`, `aborted_streaming`, `api_error`,
    /// `prompt_too_long`, …).
    #[serde(default)]
    pub terminal_reason: Option<String>,
    #[serde(default)]
    pub api_error_status: Option<u64>,
    /// How many turns the CLI has queued behind this one (its wake
    /// notifications among them): more than none means another turn starts
    /// at once. Absent on CLIs that don't say.
    #[serde(default)]
    pub queued_turn_count: Option<u64>,
    /// The API's stop reason for the turn's last call, where the CLI says it
    /// (`refusal` is a policy refusal).
    #[serde(default)]
    pub stop_reason: Option<String>,
    /// How many times safeguards stopped a response, counted over the
    /// process's life and not this turn alone: a later turn repeats it
    /// (live-verified 2.1.351), so by itself it says nothing of this one.
    #[serde(default, deserialize_with = "count_or_none")]
    pub safety_stops: Option<u64>,
    /// Not a CLI field: the line said it was a result but could not be read
    /// (see [`parse_frame`]).
    #[serde(skip)]
    pub unreadable: bool,
}

/// A count that anything but a whole number leaves absent.
fn count_or_none<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<u64>, D::Error> {
    Ok(Value::deserialize(from)?.as_u64())
}

impl ResultFrame {
    /// Stands in for a `result` line that would not parse. Dropping it would
    /// leave the turn open forever: the CLI's result is the only turn end.
    fn unreadable(line: &str) -> Self {
        Self {
            is_error: line.contains("\"is_error\":true"),
            unreadable: true,
            ..Self::default()
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UsageBody {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
}

/// A CLI→client control request (`can_use_tool` is the one we act on).
#[derive(Debug, Default, Deserialize)]
pub(crate) struct ControlRequestFrame {
    #[serde(default)]
    pub request_id: String,
    #[serde(default)]
    pub request: ControlRequestBody,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ControlRequestBody {
    #[serde(default)]
    pub subtype: String,
    #[serde(default)]
    pub tool_name: String,
    /// `can_use_tool`: the tool's name as shown to people (an MCP tool's
    /// own), and what the model says the call is for.
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub input: Value,
}

/// Parse one stdout JSONL line. `Err` = not JSON; unknown types = `Other`.
///
/// Two repairs before giving up on a line. Node's `JSON.stringify` writes a
/// string cut through a surrogate pair as a lone `\uD83D` escape, which
/// serde_json rejects: those become U+FFFD. An explicit `null` where a field
/// is normally present fails its typed parse: nulls read as absent. A
/// `result` line that still won't parse becomes an unreadable result rather
/// than an error, so the turn it ends still ends.
pub(crate) fn parse_frame(line: &str) -> Result<Frame, serde_json::Error> {
    let error = match parse_value(line).and_then(typed_frame) {
        Ok(frame) => return Ok(frame),
        Err(error) => error,
    };
    if let Ok(mut value) = parse_value(line) {
        strip_nulls(&mut value);
        if let Ok(frame) = typed_frame(value) {
            return Ok(frame);
        }
    }
    if top_level_type(line) == Some("result") {
        return Ok(Frame::Result(ResultFrame::unreadable(line)));
    }
    Err(error)
}

/// The `type` of a JSON object line, read at its top level alone however
/// torn the rest is: a `"type":"result"` nested in some other frame (a
/// tool's output, a message's content) must not end the turn.
fn top_level_type(line: &str) -> Option<&str> {
    let bytes = line.as_bytes();
    let mut depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth = depth.checked_sub(1)?,
            b'"' => {
                let start = i + 1;
                let end = string_end(bytes, start)?;
                i = end + 1;
                if depth == 1
                    && &line[start..end] == "type"
                    && let Some(value) = line[i..].trim_start().strip_prefix(':')
                {
                    let value = value.trim_start().strip_prefix('"')?;
                    return Some(&value[..string_end(value.as_bytes(), 0)?]);
                }
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Index of the quote closing a JSON string whose contents start at `start`.
fn string_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return Some(i),
            _ => i += 1,
        }
    }
    None
}

fn parse_value(line: &str) -> Result<Value, serde_json::Error> {
    serde_json::from_str(line).or_else(|error| match repair_lone_surrogates(line) {
        Some(repaired) => serde_json::from_str(&repaired),
        None => Err(error),
    })
}

fn typed_frame(value: Value) -> Result<Frame, serde_json::Error> {
    let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
    let frame = match kind {
        "system" => Frame::System(serde_json::from_value(value)?),
        "stream_event" => Frame::StreamEvent(serde_json::from_value(value)?),
        "assistant" => Frame::Assistant(serde_json::from_value(value)?),
        "user" => Frame::User(serde_json::from_value(value)?),
        "rate_limit_event" => Frame::RateLimit(serde_json::from_value(value)?),
        "result" => Frame::Result(serde_json::from_value(value)?),
        "control_request" => Frame::ControlRequest(serde_json::from_value(value)?),
        "control_response" => Frame::ControlResponse(serde_json::from_value(value)?),
        "command_lifecycle" => Frame::CommandLifecycle(serde_json::from_value(value)?),
        _ => Frame::Other,
    };
    Ok(frame)
}

/// Drop every `null` object entry, so it reads as the absent field it means.
fn strip_nulls(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.retain(|_, v| !v.is_null());
            map.values_mut().for_each(strip_nulls);
        }
        Value::Array(items) => items.iter_mut().for_each(strip_nulls),
        _ => {}
    }
}

/// `line` with every unpaired `\uD800`–`\uDFFF` escape replaced by
/// `\uFFFD`; `None` when there are none. Backslashes only occur inside JSON
/// strings, so escapes can be walked without tracking string boundaries.
fn repair_lone_surrogates(line: &str) -> Option<String> {
    fn unit(bytes: &[u8], at: usize) -> Option<u16> {
        if bytes.get(at..at + 2)? != b"\\u" {
            return None;
        }
        let hex = std::str::from_utf8(bytes.get(at + 2..at + 6)?).ok()?;
        u16::from_str_radix(hex, 16).ok()
    }
    let high = |u: u16| (0xD800..0xDC00).contains(&u);
    let low = |u: u16| (0xDC00..0xE000).contains(&u);
    let bytes = line.as_bytes();
    let mut out = String::new();
    let (mut at, mut copied) = (0, 0);
    while at < bytes.len() {
        if bytes[at] != b'\\' {
            at += 1;
            continue;
        }
        let Some(u) = unit(bytes, at) else {
            // Any other escape: skip the escaped character with it.
            at += 2;
            continue;
        };
        if high(u) && unit(bytes, at + 6).is_some_and(low) {
            at += 12;
            continue;
        }
        if high(u) || low(u) {
            out.push_str(&line[copied..at]);
            out.push_str("\\uFFFD");
            copied = at + 6;
        }
        at += 6;
    }
    (copied > 0).then(|| {
        out.push_str(&line[copied..]);
        out
    })
}

/// A stdin user turn: `{"type":"user","message":{...},"parent_tool_use_id":null}`.
/// Steering = another such line mid-run (consumed at a step boundary).
#[cfg(test)]
pub(crate) fn user_message_line(text: &str) -> String {
    json!({
        "type": "user",
        "message": { "role": "user", "content": text },
        "parent_tool_use_id": null,
    })
    .to_string()
}

/// Fold this input into the next model step without aborting tools or tasks.
/// A steer line. `immediate` → `priority: "now"`: streaming text/thinking
/// stops at once and the steer is answered next (verified against CLI
/// 2.1.280). But `now` also aborts an in-flight MCP tool call ("The tool call
/// was interrupted before a result was received"), so while any tool is open
/// the steer goes as `next`: the tool finishes and the steer lands right after
/// its result, in the same turn. An interrupted turn still emits a `result`.
#[cfg(test)]
pub(crate) fn steer_message_line(text: &str, id: &str, immediate: bool) -> String {
    steer_message_line_with_images(&UserText::One(text.to_owned()), id, immediate, &[])
}

/// [`steer_message_line`] carrying inline images ahead of the text, in the
/// same block shape as [`user_message_line_with_images`].
pub(crate) fn steer_message_line_with_images(
    text: &UserText,
    id: &str,
    immediate: bool,
    images: &[ImageBlock],
) -> String {
    let content = text.content(images);
    serde_json::json!({"type":"user", "uuid":id, "priority": if immediate { "now" } else { "next" },
        "message":{"role":"user","content":content}, "parent_tool_use_id":null})
    .to_string()
}

/// The text of one user line.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum UserText {
    /// One text: a plain string, or the one text block after the files.
    One(String),
    /// The message's own words in a text block of their own, byte for byte,
    /// after a block of what the host says before them.
    Framed {
        prefix: String,
        words: String,
        /// The turn asks for ultrathink ([`ULTRATHINK_BLOCK`]).
        ultrathink: bool,
    },
}

/// The keyword that puts Claude Code in ultrathink, in a block of its own
/// after a framed message's words. The CLI looks for it in a line's LAST text
/// block alone (live-probed on 2.1.358): in the prefix block, or in one
/// between, the turn silently ran without it.
const ULTRATHINK_BLOCK: &str = "Ultrathink.";

impl UserText {
    /// `prompt` as a user line says it: `prefix` in a block before it where
    /// there is one, `told` adding what the text is told besides (the files
    /// left out). A framed message's words are left as they are: what would
    /// go around them in one text goes to the blocks beside.
    ///
    /// One text all the same, the one the two make
    /// ([`zeron_proto::agent::combine_prompt`]), where the words alone would
    /// not be read as the member's message: the CLI runs a last block that
    /// opens with `/` as a command (its framing kept it plain text), and
    /// drops a blank one. So too behind a blank prefix, which the CLI would
    /// drop as a block: still said before the words, never left out.
    pub(crate) fn new(
        prefix: Option<&str>,
        prompt: &str,
        reasoning: Option<ReasoningLevel>,
        told: impl FnOnce(String) -> String,
    ) -> Self {
        let words = prompt.trim_start();
        match prefix {
            Some(prefix)
                if !prefix.trim().is_empty() && !words.is_empty() && !words.starts_with('/') =>
            {
                Self::Framed {
                    prefix: told(prefix.to_owned()),
                    words: prompt.to_owned(),
                    ultrathink: reasoning == Some(ReasoningLevel::Ultrathink),
                }
            }
            _ => Self::One(told(apply_ultrathink(
                reasoning,
                &zeron_proto::agent::combine_prompt(prefix, prompt),
            ))),
        }
    }

    fn content(&self, images: &[ImageBlock]) -> Value {
        match self {
            Self::One(text) if images.is_empty() => Value::String(text.clone()),
            Self::One(text) => Value::Array(content_blocks([text.as_str()], images)),
            Self::Framed {
                prefix,
                words,
                ultrathink,
            } => Value::Array(content_blocks(
                [prefix.as_str(), words.as_str()]
                    .into_iter()
                    .chain(ultrathink.then_some(ULTRATHINK_BLOCK)),
                images,
            )),
        }
    }
}

/// One inline file for a stdin user turn, as an Anthropic base64 source: an
/// image block, or a `document` block for a PDF (`application/pdf`).
pub(crate) struct ImageBlock {
    /// One of the API-supported image types (png/jpeg/gif/webp), or
    /// `application/pdf`.
    pub media_type: String,
    /// Raw base64 (no data-URL prefix).
    pub data: String,
}

/// A stdin user turn whose content is an array of blocks: the attached images
/// first, then the text — the standard Anthropic image+text message shape
/// (verified against the real CLI: `--input-format stream-json` accepts image
/// content blocks in user frames). Empty `images` degrades to the plain line.
/// The run's opening prompt, tagged with `id` so its `command_lifecycle`
/// frames can be told apart from a steer's. Images precede the text, as in
/// [`user_message_line_with_images`].
pub(crate) fn prompt_line(text: &UserText, id: &str, images: &[ImageBlock]) -> String {
    let content = text.content(images);
    json!({
        "type": "user",
        "uuid": id,
        "message": { "role": "user", "content": content },
        "parent_tool_use_id": null,
    })
    .to_string()
}

#[cfg(test)]
pub(crate) fn user_message_line_with_images(text: &str, images: &[ImageBlock]) -> String {
    if images.is_empty() {
        return user_message_line(text);
    }
    json!({
        "type": "user",
        "message": { "role": "user", "content": content_blocks([text], images) },
        "parent_tool_use_id": null,
    })
    .to_string()
}

fn content_blocks<'a>(
    texts: impl IntoIterator<Item = &'a str>,
    images: &[ImageBlock],
) -> Vec<Value> {
    let mut blocks: Vec<Value> = images
        .iter()
        .map(|img| {
            json!({
                // The Messages API's PDF input: a base64 `document` block
                // (the CLI passes a user line's blocks through as they are).
                "type": if img.media_type == "application/pdf" { "document" } else { "image" },
                "source": {
                    "type": "base64",
                    "media_type": img.media_type,
                    "data": img.data,
                },
            })
        })
        .collect();
    blocks.extend(
        texts
            .into_iter()
            .map(|text| json!({ "type": "text", "text": text })),
    );
    blocks
}

/// The run's opening control request. `perTaskStopAffordance` tells the CLI
/// this host stops tasks individually, so an interrupt ends the turn and
/// spares background agents — without it the CLI stops every background
/// agent on interrupt (verified live against 2.1.285; background shells
/// survive either way).
pub(crate) fn initialize_request_line(request_id: &str) -> String {
    json!({
        "type": "control_request",
        "request_id": request_id,
        "request": { "subtype": "initialize", "perTaskStopAffordance": true },
    })
    .to_string()
}

/// Switch the live process's model (`None` = the user's default model).
pub(crate) fn set_model_request_line(request_id: &str, model: Option<&str>) -> String {
    json!({
        "type": "control_request",
        "request_id": request_id,
        "request": { "subtype": "set_model", "model": model },
    })
    .to_string()
}

/// Replace the live process's flag-layer settings (effort, fast mode, …).
pub(crate) fn apply_flag_settings_line(request_id: &str, settings: Value) -> String {
    json!({
        "type": "control_request",
        "request_id": request_id,
        "request": { "subtype": "apply_flag_settings", "settings": settings },
    })
    .to_string()
}

/// Switch the live process's permission mode. `bypassPermissions` only
/// works on a process launched with one of the skip-permissions flags
/// (verified live against 2.1.311).
pub(crate) fn set_permission_mode_line(request_id: &str, mode: &str) -> String {
    json!({
        "type": "control_request",
        "request_id": request_id,
        "request": { "subtype": "set_permission_mode", "mode": mode },
    })
    .to_string()
}

/// Stop the in-flight turn only. `cancel_queued` drops steers the CLI has
/// queued but not yet consumed: a stopped turn never continues into them.
pub(crate) fn stop_turn_request_line(request_id: &str) -> String {
    json!({
        "type": "control_request",
        "request_id": request_id,
        "request": { "subtype": "interrupt", "cancel_queued": true },
    })
    .to_string()
}

/// Stop one background task (`stop_task`): the CLI kills it, then reports
/// it `stopped` and the roster without it.
pub(crate) fn stop_task_request_line(request_id: &str, task_id: &str) -> String {
    json!({
        "type": "control_request",
        "request_id": request_id,
        "request": { "subtype": "stop_task", "task_id": task_id },
    })
    .to_string()
}

/// Success reply to a CLI control request (`can_use_tool` allow/deny payloads).
pub(crate) fn control_response_line(request_id: &str, response: Value) -> String {
    json!({
        "type": "control_response",
        "response": {
            "subtype": "success",
            "request_id": request_id,
            "response": response,
        },
    })
    .to_string()
}

/// Error reply to a CLI control request we cannot serve. The CLI waits for
/// an answer to every request it sends; silence would stall it.
pub(crate) fn control_error_line(request_id: &str, error: &str) -> String {
    json!({
        "type": "control_response",
        "response": {
            "subtype": "error",
            "request_id": request_id,
            "error": error,
        },
    })
    .to_string()
}

/// `can_use_tool` allow payload with the (possibly updated) tool input.
pub(crate) fn allow_response(updated_input: Value) -> Value {
    json!({ "behavior": "allow", "updatedInput": updated_input })
}

/// `can_use_tool` allow for `ExitPlanMode` that leaves plan mode for `mode`.
/// Without it the CLI drops to `default` (verified live against 2.1.311).
pub(crate) fn exit_plan_response(updated_input: Value, mode: &str) -> Value {
    json!({
        "behavior": "allow",
        "updatedInput": updated_input,
        "updatedPermissions": [{ "type": "setMode", "mode": mode, "destination": "session" }],
    })
}

/// `can_use_tool` deny payload: the model reads `message` as the result.
pub(crate) fn deny_response(message: &str) -> Value {
    json!({ "behavior": "deny", "message": message })
}

/// Client→CLI interrupt control request.
pub(crate) fn interrupt_request_line(request_id: &str) -> String {
    json!({
        "type": "control_request",
        "request_id": request_id,
        "request": { "subtype": "interrupt" },
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steer_priority_follows_tool_state() {
        let now: serde_json::Value =
            serde_json::from_str(&steer_message_line("hi", "u1", true)).unwrap();
        let next: serde_json::Value =
            serde_json::from_str(&steer_message_line("hi", "u2", false)).unwrap();
        assert_eq!(now["priority"], "now");
        assert_eq!(next["priority"], "next");
        assert_eq!(next["uuid"], "u2");
    }

    #[test]
    fn parses_known_and_unknown_frames() {
        let init = r#"{"type":"system","subtype":"init","model":"m","tools":["Bash"],"cwd":"/x","session_id":"s1"}"#;
        match parse_frame(init).expect("parses") {
            Frame::System(f) => {
                assert_eq!(f.subtype, "init");
                assert_eq!(f.session_id, "s1");
            }
            other => panic!("unexpected frame: {other:?}"),
        }
        assert!(matches!(
            parse_frame(r#"{"type":"mystery_frame"}"#).expect("parses"),
            Frame::Other
        ));
        assert!(parse_frame("not json").is_err());
    }

    #[test]
    fn lone_surrogate_escapes_are_repaired() {
        // A text delta cut through an emoji's surrogate pair.
        let line = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"a\ud83d b \ude00 \\ud83d 😀"}}}"#;
        assert!(serde_json::from_str::<Value>(line).is_err());
        match parse_frame(line).expect("repaired") {
            Frame::StreamEvent(f) => {
                // Lone halves become U+FFFD; an escaped backslash and a real
                // pair are left alone.
                assert_eq!(f.event.delta.text, "a\u{FFFD} b \u{FFFD} \\ud83d 😀");
            }
            other => panic!("unexpected frame: {other:?}"),
        }
        assert_eq!(repair_lone_surrogates(r#"{"a":"😀"}"#), None);
    }

    #[test]
    fn explicit_nulls_read_as_absent_fields() {
        let result = r#"{"type":"result","subtype":"success","usage":null,"modelUsage":null,"errors":null,"result":"ok","session_id":"s"}"#;
        match parse_frame(result).expect("parses") {
            Frame::Result(f) => {
                assert_eq!(f.result.as_deref(), Some("ok"));
                assert!(!f.unreadable);
            }
            other => panic!("unexpected frame: {other:?}"),
        }
        let init = r#"{"type":"system","subtype":"init","model":null,"cwd":null,"tools":null,"session_id":"s1"}"#;
        match parse_frame(init).expect("parses") {
            Frame::System(f) => assert_eq!(f.session_id, "s1"),
            other => panic!("unexpected frame: {other:?}"),
        }
    }

    #[test]
    fn an_unreadable_result_still_ends_the_turn() {
        // A wrong-typed field fails the typed parse; a torn line fails JSON.
        for line in [
            r#"{"type":"result","subtype":"success","usage":{"input_tokens":"many"}}"#,
            r#"{"type":"result","subtype":"success","is_error":true,"result":"tor"#,
        ] {
            match parse_frame(line).expect("result frame") {
                Frame::Result(f) => {
                    assert!(f.unreadable);
                    assert_eq!(f.is_error, line.contains("is_error"));
                }
                other => panic!("unexpected frame: {other:?}"),
            }
        }
        // Anything else torn stays an error.
        assert!(parse_frame(r#"{"type":"assistant","message":"#).is_err());
        // Only the line's own type counts: a result nested in another frame
        // is no result, while a result whose type comes later still is.
        for line in [
            r#"{"type":"user","message":{"content":[{"type":"result","text":"tor"#,
            r#"{"type":"system","subtype":"init","session_id":5,"x":{"type":"result"}}"#,
            r#"{"type":"assistant","message":"say \"type\":\"result\" {","#,
        ] {
            assert!(parse_frame(line).is_err(), "{line}");
        }
        assert!(matches!(
            parse_frame(r#"{"subtype":"success","note":"{\"type\":1}","type":"result","res"#),
            Ok(Frame::Result(f)) if f.unreadable
        ));
    }

    #[test]
    fn control_response_errors_are_read() {
        let line = r#"{"type":"control_response","response":{"subtype":"error","request_id":"zeron_model_1","error":"Unknown model"}}"#;
        match parse_frame(line).expect("parses") {
            Frame::ControlResponse(f) => {
                assert_eq!(f.response.request_id, "zeron_model_1");
                assert_eq!(f.response.error_message().as_deref(), Some("Unknown model"));
            }
            other => panic!("unexpected frame: {other:?}"),
        }
        let ok = r#"{"type":"control_response","response":{"subtype":"success","request_id":"x","response":{}}}"#;
        match parse_frame(ok).expect("parses") {
            Frame::ControlResponse(f) => assert_eq!(f.response.error_message(), None),
            other => panic!("unexpected frame: {other:?}"),
        }
        let reply: Value = serde_json::from_str(&control_error_line("r1", "nope")).unwrap();
        assert_eq!(reply["response"]["subtype"], "error");
        assert_eq!(reply["response"]["request_id"], "r1");
    }

    #[test]
    fn user_line_shape_matches_protocol() {
        let line = user_message_line("hi");
        let v: Value = serde_json::from_str(&line).expect("json");
        assert_eq!(v["type"], "user");
        assert_eq!(v["message"]["content"], "hi");
        assert!(v["parent_tool_use_id"].is_null());
    }

    /// A PDF rides as the Messages API's base64 `document` block, beside
    /// images, ahead of the text: on a run's first line and a steer's.
    #[test]
    fn a_pdf_rides_as_a_document_block() {
        let blocks = [
            ImageBlock {
                media_type: "application/pdf".into(),
                data: "JVBERi0=".into(),
            },
            ImageBlock {
                media_type: "image/png".into(),
                data: "QUJD".into(),
            },
        ];
        for line in [
            prompt_line(&UserText::One("summarize".into()), "u1", &blocks),
            steer_message_line_with_images(
                &UserText::One("summarize".into()),
                "u2",
                false,
                &blocks,
            ),
        ] {
            let v: Value = serde_json::from_str(&line).expect("json");
            let content = v["message"]["content"].as_array().expect("array content");
            assert_eq!(content.len(), 3);
            assert_eq!(
                content[0],
                json!({"type": "document", "source": {"type": "base64", "media_type": "application/pdf", "data": "JVBERi0="}})
            );
            assert_eq!(content[1]["type"], "image");
            assert_eq!(content[2], json!({"type": "text", "text": "summarize"}));
        }
    }

    const FRAMING: &str =
        "<pill_instructions>\nBe brief.\n</pill_instructions>\n\n[From Owner (member)]";

    fn image() -> ImageBlock {
        ImageBlock {
            media_type: "image/png".into(),
            data: "QUJD".into(),
        }
    }

    /// The content of the run's first line and of a steer's: the same.
    fn content_of(text: &UserText, images: &[ImageBlock]) -> Value {
        let of = |line: String| {
            serde_json::from_str::<Value>(&line).expect("json")["message"]["content"].clone()
        };
        let first = of(prompt_line(text, "u1", images));
        for immediate in [true, false] {
            assert_eq!(
                of(steer_message_line_with_images(
                    text, "u2", immediate, images
                )),
                first
            );
        }
        first
    }

    /// A message with a prefix is two text blocks, after any files: the
    /// host's framing, then the member's words as they wrote them.
    #[test]
    fn a_prefixed_message_is_a_text_block_of_its_own() {
        let text = |text: &str| json!({ "type": "text", "text": text });
        let framed = UserText::new(Some(FRAMING), "replay:seed", None, |text| text);
        assert_eq!(
            content_of(&framed, &[]),
            json!([text(FRAMING), text("replay:seed")])
        );
        let with_image = content_of(&framed, &[image()]);
        assert_eq!(with_image.as_array().unwrap().len(), 3);
        assert_eq!(with_image[0]["type"], "image");
        assert_eq!(
            (&with_image[1], &with_image[2]),
            (&text(FRAMING), &text("replay:seed"))
        );
        // Kept to the byte: nothing trimmed.
        let spaced = UserText::new(Some(FRAMING), "  look \n", None, |text| text);
        assert_eq!(content_of(&spaced, &[])[1], text("  look \n"));
    }

    /// Ultrathink and the note of files left out never touch the words of a
    /// prefixed message. The keyword goes last, where the CLI looks for it.
    #[test]
    fn what_goes_around_a_prefixed_message_leaves_its_words_alone() {
        let text = |text: &str| json!({ "type": "text", "text": text });
        let around = UserText::new(
            Some(FRAMING),
            "replay:seed",
            Some(ReasoningLevel::Ultrathink),
            |text| format!("{text}\n\n[a.mp4 left out]"),
        );
        assert_eq!(
            content_of(&around, &[]),
            json!([
                text(&format!("{FRAMING}\n\n[a.mp4 left out]")),
                text("replay:seed"),
                text("Ultrathink.")
            ])
        );
    }

    /// With no prefix (or an empty one) a line is what it always was.
    #[test]
    fn a_message_with_no_prefix_is_as_it_was() {
        for prefix in [None, Some("")] {
            assert_eq!(
                content_of(&UserText::new(prefix, "hi", None, |text| text), &[]),
                "hi"
            );
            assert_eq!(
                content_of(&UserText::new(prefix, "hi", None, |text| text), &[image()])[1],
                json!({ "type": "text", "text": "hi" })
            );
            assert_eq!(
                content_of(
                    &UserText::new(
                        prefix,
                        "hi",
                        Some(ReasoningLevel::Ultrathink),
                        |text| format!("{text}\n\nnote")
                    ),
                    &[]
                ),
                "Ultrathink:\nhi\n\nnote"
            );
            assert_eq!(
                content_of(
                    &UserText::new(
                        prefix,
                        "/compact",
                        Some(ReasoningLevel::Ultrathink),
                        |text| text
                    ),
                    &[]
                ),
                "/compact"
            );
        }
    }

    /// Words the CLI would run as a command, or drop, in a block of their
    /// own stay in the one text they were always sent in.
    #[test]
    fn words_that_would_be_a_command_or_blank_stay_behind_their_prefix() {
        for words in [
            "/compact",
            "/review the diff",
            "  /compact",
            "/",
            "/Users/me/x.png is broken",
            "",
            " \n",
        ] {
            assert_eq!(
                content_of(&UserText::new(Some(FRAMING), words, None, |text| text), &[]),
                format!("{FRAMING}\n\n{words}"),
                "{words:?}"
            );
        }
    }

    /// A blank prefix makes no block, and is still said: no byte of the text
    /// the two make goes, so a command behind it is not sent bare.
    #[test]
    fn a_blank_prefix_is_kept_in_the_one_text() {
        for words in ["/compact", "hi"] {
            assert_eq!(
                content_of(&UserText::new(Some("   "), words, None, |text| text), &[]),
                format!("   \n\n{words}")
            );
        }
    }

    #[test]
    fn user_line_with_images_is_blocks_then_text() {
        let line = user_message_line_with_images(
            "what is this?",
            &[ImageBlock {
                media_type: "image/png".into(),
                data: "QUJD".into(),
            }],
        );
        let v: Value = serde_json::from_str(&line).expect("json");
        assert_eq!(v["type"], "user");
        let content = v["message"]["content"].as_array().expect("array content");
        assert_eq!(content.len(), 2);
        assert_eq!(content[0]["type"], "image");
        assert_eq!(content[0]["source"]["type"], "base64");
        assert_eq!(content[0]["source"]["media_type"], "image/png");
        assert_eq!(content[0]["source"]["data"], "QUJD");
        assert_eq!(content[1]["type"], "text");
        assert_eq!(content[1]["text"], "what is this?");
        // No images ⇒ identical to the plain string line.
        assert_eq!(
            user_message_line_with_images("hi", &[]),
            user_message_line("hi")
        );
    }

    #[test]
    fn result_frame_parses_queued_turn_count_and_system_parses_owned_by_subagent() {
        let queued =
            r#"{"type":"result","subtype":"success","is_error":false,"queued_turn_count":2}"#;
        match parse_frame(queued).expect("parses") {
            Frame::Result(r) => assert_eq!(r.queued_turn_count, Some(2)),
            other => panic!("unexpected frame: {other:?}"),
        }
        let empty =
            r#"{"type":"result","subtype":"success","is_error":false,"queued_turn_count":0}"#;
        match parse_frame(empty).expect("parses") {
            Frame::Result(r) => assert_eq!(r.queued_turn_count, Some(0)),
            other => panic!("unexpected frame: {other:?}"),
        }
        let omitted = r#"{"type":"result","subtype":"success","is_error":false}"#;
        match parse_frame(omitted).expect("parses") {
            Frame::Result(r) => assert_eq!(r.queued_turn_count, None),
            other => panic!("unexpected frame: {other:?}"),
        }
        let started =
            r#"{"type":"system","subtype":"task_started","task_id":"b1","owned_by_subagent":true}"#;
        match parse_frame(started).expect("parses") {
            Frame::System(s) => assert_eq!(s.owned_by_subagent, Some(true)),
            other => panic!("unexpected frame: {other:?}"),
        }
        let unowned = r#"{"type":"system","subtype":"task_started","task_id":"b2"}"#;
        match parse_frame(unowned).expect("parses") {
            Frame::System(s) => assert_eq!(s.owned_by_subagent, None),
            other => panic!("unexpected frame: {other:?}"),
        }
        // An explicit null still reads the frame, its spawn identity kept.
        let null = r#"{"type":"system","subtype":"task_started","task_id":"b3","tool_use_id":"toolu_b3","owned_by_subagent":null}"#;
        match parse_frame(null).expect("parses") {
            Frame::System(s) => {
                assert_eq!(s.owned_by_subagent, None);
                assert_eq!(s.task_id.as_deref(), Some("b3"));
                assert_eq!(s.tool_use_id.as_deref(), Some("toolu_b3"));
            }
            other => panic!("unexpected frame: {other:?}"),
        }
    }

    /// A refusal's fields in a shape we don't expect cost no frame.
    #[test]
    fn refusal_fields_of_another_shape_read_as_absent() {
        let Frame::System(f) = parse_frame(r#"{"type":"system","subtype":"model_refusal_fallback","content":[{"type":"text"}],"trigger":7,"scope":{},"original_model":null,"fallback_model":"m","api_refusal_category":["cyber"],"api_refusal_explanation":null}"#).unwrap() else { panic!() };
        assert_eq!(f.fallback_model.as_deref(), Some("m"));
        assert!(
            f.content.is_none()
                && f.trigger.is_none()
                && f.scope.is_none()
                && f.original_model.is_none()
        );
        assert!(f.api_refusal_category.is_none() && f.api_refusal_explanation.is_none());
        for details in ["null", "\"cyber\"", "[1]"] {
            let line = format!(
                r#"{{"type":"stream_event","event":{{"type":"message_delta","delta":{{"stop_reason":"refusal","stop_details":{details}}}}}}}"#
            );
            let Frame::StreamEvent(f) = parse_frame(&line).unwrap() else {
                panic!()
            };
            assert_eq!(f.event.delta.stop_reason.as_deref(), Some("refusal"));
            assert!(f.event.delta.stop_details.is_none());
        }
        for (stops, read) in [
            ("2", Some(2)),
            ("null", None),
            ("-1", None),
            ("\"2\"", None),
        ] {
            let line = format!(r#"{{"type":"result","subtype":"success","safety_stops":{stops}}}"#);
            let Frame::Result(f) = parse_frame(&line).unwrap() else {
                panic!()
            };
            assert!(!f.unreadable);
            assert_eq!(f.safety_stops, read);
        }
    }
}
