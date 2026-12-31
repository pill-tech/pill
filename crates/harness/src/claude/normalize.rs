//! Frame → [`AgentEvent`] normalization (init dedupe, subagent tagging, tool
//! decoding, error-code mapping).

use serde_json::Value;
use zeron_proto::{AgentEvent, DoneStatus, HarnessId, TodoItem, TodoStatus, ToolCall};

use super::wire::{ContentBlock, Frame, MessageFrame, ResultFrame, SystemFrame};

/// Human-readable text for the CLI's assistant-level error codes. These arrive
/// as a terse `error` field on an `assistant` frame — usually with NO text
/// content and NOT as a `result` error — so a usage-limited or otherwise failed
/// turn looks like the agent simply never replied unless we surface it.
fn assistant_error_text(code: &str) -> String {
    match code {
        "authentication_failed" => "Authentication failed — sign in to Claude again.".into(),
        "oauth_org_not_allowed" => "This organization isn't allowed to use Claude here.".into(),
        "billing_error" => "Billing error — check your Claude plan or payment method.".into(),
        "rate_limit" => "Claude usage limit reached — try again after the limit resets.".into(),
        "overloaded" => "Claude is overloaded right now — try again shortly.".into(),
        "invalid_request" => "The request was rejected as invalid.".into(),
        "model_not_found" => "The selected model isn't available.".into(),
        "server_error" => "Claude had a server error — try again.".into(),
        "max_output_tokens" => "The reply hit the maximum output length.".into(),
        "unknown" => "Claude returned an unspecified error.".into(),
        other => format!("Claude error: {other}"),
    }
}

/// How many refusals of a sign-in (a 401, or a 403 `authentication_failed`:
/// a revoked OAuth sign-in) in a row, for one call, the
/// CLI is let retry before its process is retired. On a 401 the CLI drops
/// the access token it holds and reads or renews its sign-in before it
/// retries (the node's own login renews itself there, and a token renewed on
/// disk is picked up), so the first retry can still succeed: about half a
/// second. Refused again, the token it holds is dead, and its remaining
/// eight retries (backing off to ~38 s, some 3.5 minutes in all) can only be
/// refused too.
pub(crate) const SIGN_IN_REFUSALS: u32 = 2;

/// Why a turn whose sign-in was refused ended. It starts with
/// "Authentication failed — sign in to Claude again", the words the hub's
/// `signin_refused` (pill/crates/hub/src/runner/retry.rs) reads as a refused
/// sign-in whatever the status, so it runs the turn once more on a fresh
/// process that reads the sign-in held now. No status is named: a refusal
/// can be a 401 or a 403.
pub(crate) const SIGN_IN_REFUSED: &str =
    "Authentication failed — sign in to Claude again (Claude refused this sign-in).";

/// How many 401s in a row, for one call, a chat routed through the pill.dev
/// gateway with its own token ([`Normalizer::set_gateway_auth`]) is let
/// retry before its process is retired: about 3.5 s of the CLI's backoff.
/// The gateway answers a token it can never take (no token, an unknown one,
/// an ended thread) with no retry at all, so a 401 the CLI retries there is
/// a token whose turn is not open yet (`turn_closed`: a wake racing the
/// hub's opening of its turn), good again a moment later — not a dead
/// sign-in. A 403 `authentication_failed` is never the gateway's: it stays
/// a refused sign-in ([`SIGN_IN_REFUSALS`]).
pub(crate) const GATEWAY_TOKEN_REFUSALS_LIMIT: u32 = 4;

/// Why a gateway-routed turn whose token stayed refused ended. Read as the
/// gateway's own token refusal (`zeron_proto::run_errors`), so nobody is
/// asked to sign in to Claude again; its leading "HTTP 401" still has the
/// hub's `signin_refused` (pill/crates/hub/src/runner/retry.rs) run the turn once
/// more on a fresh process holding a fresh token. The status leads: the hub
/// reads it only before the first `.` or newline, and "pill.dev" holds one.
pub(crate) const GATEWAY_TOKEN_REFUSED: &str =
    "HTTP 401 — pill.dev gateway: the token was refused after repeated retries.";

/// How many `api_retry` frames in a row, for one call that failed on the
/// server side (a 5xx, an overload, a rate limit, a timeout, an unreachable
/// API), retire a bare run's process (a title, or a host's system job such
/// as a Memory answer). The first retry comes about half a
/// second later and rides out a genuine blip; past it the CLI backs off for
/// up to ten retries, some 7.5–13 minutes in all, while the host waiting on
/// the answer has long given up. A bare run that streams or thinks slowly
/// sends no `api_retry` at all and is never cut off. Chats keep the CLI's
/// own retries.
pub(crate) const BARE_RETRY_LIMIT: u32 = 2;

/// Why a call the CLI retries failed, in words that follow "The Claude API".
fn retry_why(status: Option<u64>, error: Option<&str>) -> String {
    match (status, error) {
        (Some(429), _) | (_, Some("rate_limit")) => "is rate limited".to_owned(),
        (Some(529), _) | (_, Some("overloaded" | "overloaded_error")) => {
            "is overloaded".to_owned()
        }
        (Some(status), _) => format!("returned an error ({status})"),
        (None, _) => "could not be reached".to_owned(),
    }
}

/// Which claude.ai usage window a `rate_limit_event` refers to.
fn rate_window_label(kind: &str) -> &'static str {
    match kind {
        "five_hour" => "5-hour",
        "seven_day" | "seven_day_overage_included" => "weekly",
        "seven_day_opus" => "weekly (Opus)",
        "seven_day_sonnet" => "weekly (Sonnet)",
        "overage" => "overage",
        _ => "usage",
    }
}

/// Fallback wording for a `result` error whose `errors` array is empty, so the
/// turn never ends with a blank (and therefore invisible) error.
fn result_error_text(subtype: &str) -> &'static str {
    match subtype {
        "error_max_turns" => "The run hit the maximum number of turns.",
        "error_max_budget_usd" => "The run hit its cost budget.",
        "error_max_structured_output_retries" => "The run exhausted its structured-output retries.",
        _ => "The run ended with an error.",
    }
}

/// The CLI seeds `result.errors` with internal `[ede_diagnostic]` breadcrumbs
/// for its error_during_execution telemetry ("turn aborted (…) stop_reason=…",
/// "result_type=… last_content_type=… stop_reason=…"). They're diagnostics
/// about the CLI's own turn accounting, not user-relevant errors — surfacing
/// them verbatim put raw `[ede_diagnostic] result_type=user …` boxes in the
/// transcript. They're debug-logged and dropped instead.
fn is_internal_diagnostic(message: &str) -> bool {
    message.contains("[ede_diagnostic]")
}

/// The most of a failed call's own words an `Error` part carries.
const API_ERROR_DETAIL_MOST: usize = 1024;

/// How a turn the API refused on policy grounds ends when nothing it said
/// tells why (an HTTP 200 `stop_reason: "refusal"` with no text, or only
/// `redacted_thinking`). The hub's `is_context_poison_or_refusal`
/// (pill/crates/hub/src/runner/retry.rs) reads "policy refusal" in it: such a turn
/// is never run again as it was.
pub(crate) const POLICY_REFUSAL: &str =
    "Claude refused to respond to this context (upstream policy refusal).";

/// `text` cut to at most `most` bytes on a character boundary, `…` after.
fn bounded(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let mut end = most;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", text[..end].trim_end())
}

/// The model the CLI names on a message of its own making (an API error, a
/// refusal notice): never a model's reply.
const SYNTHETIC_MODEL: &str = "<synthetic>";

/// Whether an assistant message is the CLI's own ([`SYNTHETIC_MODEL`]).
fn synthetic(f: &MessageFrame) -> bool {
    f.message.model.as_deref() == Some(SYNTHETIC_MODEL)
}

/// The CLI's own words for a model request that was aborted (2.1.319's
/// `"API Error: Request was aborted."`, the Anthropic SDK's abort error under
/// its "API Error" prefix). Only Pill aborts a headless run's request — a
/// stop, an interrupt, a `now` steer — so that message is its own cancel
/// echoed back, never a failure to show.
const ABORTED_REQUEST: &str = "API Error: Request was aborted.";

/// A wait the CLI says it takes before an API call's next attempt
/// (`retry_delay_ms`) this long or longer is said ("still retrying") from
/// the second attempt on, not the third: two such waits would leave a turn
/// silent a minute or more.
const LONG_RETRY_DELAY_MS: f64 = 15_000.0;

/// Whether an assistant message is the CLI's notice of an aborted request
/// ([`ABORTED_REQUEST`]) and nothing more.
fn aborted_request(f: &MessageFrame) -> bool {
    synthetic(f) && message_error_detail(f).as_deref() == Some(ABORTED_REQUEST)
}

/// What a synthetic API-error assistant message says ("API Error: 502
/// upstream returned an empty completion …"): its text, the CLI's internal
/// diagnostics and its "(no content)" stand-in left out, bounded. None when
/// it says nothing.
fn message_error_detail(f: &MessageFrame) -> Option<String> {
    let texts: Vec<String> = match &f.message.content {
        Value::String(text) => vec![text.clone()],
        _ => f
            .message
            .blocks()
            .filter(|b| b.kind == "text")
            .map(|b| b.text)
            .collect(),
    };
    let lines: Vec<&str> = texts
        .iter()
        .flat_map(|text| text.lines())
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !is_internal_diagnostic(line)
                && !line.eq_ignore_ascii_case("(no content)")
        })
        .collect();
    (!lines.is_empty()).then(|| bounded(&lines.join("\n"), API_ERROR_DETAIL_MOST))
}

/// The `Error` part for an assistant-level error code, and whether it
/// carries the API's own words. A `server_error` or `unknown` says nothing
/// the words do not, so the words stand alone; any other code keeps its
/// headline in front (the hub reads some: "Authentication failed — sign in
/// to Claude again" is a refused sign-in), the words after it. An
/// `authentication_failed` whose words are the pill.dev gateway refusing its
/// own token is no Claude sign-in: the gateway's words stand alone ("Failed
/// to authenticate. API Error: 401 pill.dev gateway: …", which the hub still
/// reads as a 401 for its B50 reseat).
fn assistant_error_message(code: &str, detail: Option<String>) -> (String, bool) {
    let headline = assistant_error_text(code);
    match detail {
        None => (headline, false),
        Some(detail) if matches!(code, "server_error" | "unknown") => (detail, true),
        Some(detail)
            if code == "authentication_failed"
                && zeron_proto::run_errors::is_gateway_token_refusal(&detail) =>
        {
            (detail, true)
        }
        Some(detail) if detail.contains(headline.trim_end_matches('.')) => (detail, true),
        Some(detail) => (format!("{headline} {detail}"), true),
    }
}

/// Whether an API message stopped on a policy refusal.
fn refused(stop_reason: Option<&str>) -> bool {
    stop_reason == Some("refusal")
}

/// The `Error` part of a refused message: [`POLICY_REFUSAL`], then the
/// CLI's own notice where it gave one. Claude Code 2.1.319 sends its notice
/// ("API Error: Claude Opus 5.5's safeguards flagged this message …") as a
/// `<synthetic>` message with `error: "invalid_request"` and `stop_reason:
/// "refusal"`: the refusal decides the part, never the error code ("The
/// request was rejected as invalid" would mislead).
fn refusal_message(detail: Option<String>) -> String {
    match detail {
        Some(detail) => format!("{POLICY_REFUSAL} {detail}"),
        None => POLICY_REFUSAL.to_owned(),
    }
}

/// The most characters a refusal's words take ahead of the failure that
/// followed it: a coordinator is told only the first 300 of a helper's error
/// (`HelperReport`, pill/crates/record/src/reduce/run.rs), and what stopped
/// the turn must be among them.
const REFUSAL_HEAD_MOST: usize = 290;

/// The most of the failure after a refusal its error carries.
const REFUSAL_TAIL_MOST: usize = 500;

/// Whether a notice of the CLI's says its safeguards stopped a response
/// ("Opus 5.6's safeguards stopped the response above · continuing once with
/// that noted").
fn safeguards_notice(content: &str) -> bool {
    let content = content.to_lowercase();
    content.contains("safeguards stopped the response")
        || content.contains("safeguards flagged this")
}

/// `text` on one line, its runs of whitespace single spaces; `None` when
/// blank.
fn one_line(text: Option<&str>) -> Option<String> {
    let text = text?.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// The spawning call a frame's `parent_tool_use_id` names: `None` for the
/// parent's own frame, whose id is absent, `null` or empty.
pub(super) fn subagent_parent(id: Option<&str>) -> Option<&str> {
    id.filter(|parent| !parent.is_empty())
}

/// A model id without the context window (`[1m]`) it asks for.
fn without_window(model: &str) -> &str {
    model.trim_end_matches("[1m]")
}

/// Whether two model ids name one model, whatever context window either asks
/// for.
fn same_model(a: &str, b: &str) -> bool {
    without_window(a) == without_window(b)
}

/// A response the API's safeguards stopped, which Claude Code (2.1.351) does
/// not end the turn on: it asks again once, then moves the session to a
/// fallback model. Kept until one of them answers, so that when they fail
/// too the turn ends with what stopped it, not with "model not found".
#[derive(Clone, Debug, Default)]
struct SafetyStop {
    /// `cyber`, `bio`, …
    category: Option<String>,
    explanation: Option<String>,
    /// The CLI's own notice of it.
    notice: Option<String>,
    /// The model the CLI fell back to.
    fallback_model: Option<String>,
}

impl SafetyStop {
    /// Whether `model` is the one the CLI fell back to.
    fn fell_back_to(&self, model: &str) -> bool {
        self.fallback_model
            .as_deref()
            .is_some_and(|fallback| same_model(fallback, model))
    }

    /// Whether `error` names the model the CLI fell back to, with or without
    /// its window.
    fn fallback_named_in(&self, error: &str) -> bool {
        self.fallback_model
            .as_deref()
            .is_some_and(|fallback| error.contains(without_window(fallback)))
    }

    /// What a `message_delta` or a `model_refusal_*` frame says of it, over
    /// what is known: what a frame leaves out stays as it was.
    fn learn(&mut self, category: Option<&str>, explanation: Option<&str>) {
        self.category = one_line(category).or(self.category.take());
        self.explanation = one_line(explanation).or(self.explanation.take());
    }

    /// [`POLICY_REFUSAL`], then the stop's category and notice, then
    /// `failure`, the error of the retry or fallback after it. With one, the
    /// words ahead of it keep to [`REFUSAL_HEAD_MOST`].
    fn message(&self, failure: Option<&str>) -> String {
        let notice = self.notice.as_deref().or(self.explanation.as_deref());
        if failure.is_none() && notice.is_none() && self.category.is_none() {
            return POLICY_REFUSAL.to_owned();
        }
        let mut said = format!("{POLICY_REFUSAL} Safety stop");
        if let Some(category) = &self.category {
            said.push_str(&format!(" [{}]", bounded(category, 40)));
        }
        if let Some(notice) = notice {
            let most = match failure {
                // `bounded` counts bytes, never fewer than characters; 3 are
                // the ": " and the "…".
                Some(_) => REFUSAL_HEAD_MOST.saturating_sub(said.chars().count() + 3),
                None => API_ERROR_DETAIL_MOST,
            };
            said.push_str(&format!(": {}", bounded(notice, most)));
        } else {
            said.push('.');
        }
        if let Some(failure) = failure {
            let failure = bounded(
                &one_line(Some(failure)).unwrap_or_default(),
                REFUSAL_TAIL_MOST,
            );
            said.push_str(&match &self.fallback_model {
                Some(model) => format!(" (Fallback to {model} failed: {failure})"),
                None => format!(" (Retry after safety stop failed: {failure})"),
            });
        }
        said
    }
}

/// `error` as the end of the safety stop behind it, if one is: this turn's
/// (`turn`), which nothing has answered since; else the one that moved the
/// session to a fallback model that never answered (`session`), when the
/// error is that model's: it names it, or `of_fallback` says so.
fn after_safety_stop(
    turn: Option<&SafetyStop>,
    session: Option<&SafetyStop>,
    error: &str,
    of_fallback: bool,
) -> Option<String> {
    turn.or_else(|| session.filter(|stop| of_fallback || stop.fallback_named_in(error)))
        .map(|stop| stop.message(Some(error)))
}

const CONTEXT_FULL: &str =
    "The conversation no longer fits the model's context window. Run /compact or start a new chat.";

/// Wording for the `terminal_reason`s that mean the turn failed. Others
/// (`completed`, the aborts, anything newer) are not failures by themselves.
fn terminal_reason_text(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "api_error" => "Claude gave up after repeated API errors.",
        "prompt_too_long" => CONTEXT_FULL,
        // Also how a full context window ends; a rate limit says 429.
        "blocking_limit" => CONTEXT_FULL,
        "malformed_tool_use_exhausted" => "Claude gave up after repeated malformed tool calls.",
        "budget_exhausted" => "Claude stopped: the turn's token budget ran out.",
        "structured_output_retry_exhausted" => {
            "Claude could not produce the requested structured output."
        }
        "tool_deferred_unavailable" => {
            "Claude could not resume a deferred tool call: the tool is no longer available."
        }
        "turn_setup_failed" => "Claude could not start the turn.",
        "rapid_refill_breaker" => {
            "Claude stopped: the context refilled too quickly after compaction."
        }
        "image_error" => "Claude stopped: an image in the conversation could not be processed.",
        "model_error" => "Claude stopped: the model returned an error.",
        _ => return None,
    })
}

/// An abort the CLI files as an ordinary end: a stop, or a `now` steer.
fn aborted(f: &ResultFrame) -> bool {
    matches!(
        f.terminal_reason.as_deref(),
        Some("aborted_streaming" | "aborted_tools")
    )
}

/// A `success` result that is really a failed API call: an invalid key, a
/// rate limit, an overloaded API, a full context window. The CLI's own
/// `result` text says what happened ("Invalid API key · Fix external API
/// key"); a status we recognize gets plainer wording in front of it.
///
/// Also a `success` the CLI did not mark `is_error` whose status is a
/// passing server fault (`500`, `502`, `503`, `504`) and whose text is
/// nothing but the CLI's own `API Error`, or whose whole text
/// is a gateway's signed request failure (`⚠ request failed (code 503):
/// …`, [`zeron_proto::bare_request_failed`]): the turn failed, in words
/// that keep the status for the hub.
///
/// So with a limit or an overload (`429`, `529`): its text is the failure's
/// where it says nothing, is the CLI's `API Error` or the API's own JSON, or
/// opens with a limit's words (`You've hit your limit · resets 3pm`). Any
/// other text is the answer of a turn that got past it.
fn api_failure(f: &ResultFrame) -> Option<String> {
    let reason = f.terminal_reason.as_deref().unwrap_or("");
    let status = f.api_error_status;
    let said = f.result.as_deref().map(str::trim).unwrap_or_default();
    let request_failed = zeron_proto::bare_request_failed(said).is_some();
    // A server status beside a real answer is a fault the CLI got past:
    // only one whose result says nothing else, or the CLI's own `API
    // Error`, ended the turn.
    let server_fault = matches!(status, Some(500 | 502 | 503 | 504))
        && (said.is_empty() || said.to_ascii_lowercase().starts_with("api error"));
    let limited = matches!(status, Some(429 | 529))
        && (said.is_empty()
            || said.starts_with('{')
            || said.to_ascii_lowercase().starts_with("api error")
            || said.lines().next().is_some_and(|line| {
                line.to_ascii_lowercase().contains("overloaded")
                    || zeron_proto::run_errors::provider_problem(line).is_some()
            }));
    if !f.is_error
        && !limited
        && !server_fault
        && terminal_reason_text(reason).is_none()
        && !request_failed
    {
        return None;
    }
    // The CLI's text carries the specifics (a reset time, the API's own
    // message). Bounded: some are a raw API error body.
    let detail = f
        .result
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(|r| {
            let mut r = r.to_owned();
            if r.len() > 500 {
                let mut end = 500;
                while !r.is_char_boundary(end) {
                    end -= 1;
                }
                r.truncate(end);
                r.push('…');
            }
            r
        });
    let too_long = detail
        .as_deref()
        .is_some_and(|d| d.to_ascii_lowercase().contains("prompt is too long"));
    // A server fault the CLI filed as an ordinary success keeps its status
    // in the headline, so the hub reads it (a `503` waited out, a `500`,
    // `502` or `504` run again) whatever the detail says. One the CLI
    // marked `is_error` reads as it did.
    if let Some(code) = status.filter(|_| server_fault && !f.is_error && !too_long) {
        let headline = format!("Claude's API answered with a server error ({code}) — try again shortly.");
        return Some(match detail {
            Some(detail) => format!("{headline} {detail}"),
            None => headline,
        });
    }
    let headline = match status {
        Some(429) => Some("Claude rate limit reached — try again after it resets."),
        Some(529) => Some("Claude is overloaded right now — try again shortly."),
        _ if too_long => Some(CONTEXT_FULL),
        _ => terminal_reason_text(reason).filter(|_| reason != "api_error" || detail.is_none()),
    };
    Some(match (headline, detail) {
        (Some(headline), Some(detail)) if headline != CONTEXT_FULL => {
            format!("{headline} {detail}")
        }
        (Some(headline), _) => headline.to_owned(),
        (None, Some(detail)) => detail,
        (None, None) => "Claude's API request failed.".to_owned(),
    })
}

fn str_field(input: &Value, key: &str) -> String {
    input.get(key).and_then(Value::as_str).unwrap_or("").into()
}

/// A string field trimmed, or `None` when it is missing or blank.
fn non_empty_str(input: &Value, key: &str) -> Option<String> {
    input
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn opt_str_field(input: &Value, key: &str) -> Option<String> {
    input.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// Decode a Claude `tool_use` block (name + input) into a typed [`ToolCall`].
pub(crate) fn decode_tool_use(name: &str, input: &Value) -> ToolCall {
    match name {
        "Bash" => ToolCall::Exec {
            command: str_field(input, "command"),
            description: non_empty_str(input, "description"),
        },
        "Read" => ToolCall::ReadFile {
            path: str_field(input, "file_path"),
        },
        "Write" => ToolCall::WriteFile {
            path: str_field(input, "file_path"),
            content: opt_str_field(input, "content"),
        },
        "Edit" => ToolCall::EditFile {
            path: str_field(input, "file_path"),
            old_string: opt_str_field(input, "old_string"),
            new_string: opt_str_field(input, "new_string"),
        },
        "Grep" => ToolCall::Search {
            pattern: str_field(input, "pattern"),
            path: opt_str_field(input, "path"),
        },
        "Glob" => ToolCall::Glob {
            pattern: str_field(input, "pattern"),
        },
        "WebFetch" => ToolCall::WebFetch {
            url: str_field(input, "url"),
            prompt: opt_str_field(input, "prompt"),
        },
        "WebSearch" => ToolCall::WebSearch {
            query: str_field(input, "query"),
        },
        "TodoWrite" => ToolCall::Todo {
            items: input
                .get("todos")
                .and_then(Value::as_array)
                .map(|a| a.as_slice())
                .unwrap_or_default()
                .iter()
                .map(|t| {
                    TodoItem::new(
                        str_field(t, "content"),
                        TodoStatus::parse(t.get("status").and_then(Value::as_str).unwrap_or("")),
                    )
                })
                .collect(),
        },
        // The subagent spawn: name the chip — and the tab it opens — after
        // the TASK, not the bare tool ("Agent" alone says nothing in a tab
        // strip; the tool's `description` is where the work is named).
        "Agent" | "Task" => {
            let description = str_field(input, "description");
            ToolCall::Unknown {
                name: if description.is_empty() {
                    "Agent".into()
                } else {
                    format!("Agent: {description}")
                },
                input: (!input.is_null()).then(|| input.clone()),
            }
        }
        // MCP tools arrive as `mcp__<server>__<tool>`.
        _ => match name.strip_prefix("mcp__").and_then(|r| r.split_once("__")) {
            Some((server, tool)) => ToolCall::Mcp {
                server: server.into(),
                tool: tool.into(),
                input: (!input.is_null()).then(|| input.clone()),
            },
            None => ToolCall::Unknown {
                name: name.into(),
                input: (!input.is_null()).then(|| input.clone()),
            },
        },
    }
}

/// A forked skill's chip once it runs: a spawn named after the skill
/// (`Agent: /review`), like an Agent call is after its description.
fn forked_skill_call(input: Value) -> ToolCall {
    let name = match input
        .get("skill")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        Some(skill) => format!("Agent: /{skill}"),
        None => "Agent".into(),
    };
    ToolCall::Unknown {
        name,
        input: (!input.is_null()).then_some(input),
    }
}

fn new_message_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Wrap an event as subagent-attributed traffic.
fn tag(parent: &str, event: AgentEvent) -> AgentEvent {
    AgentEvent::Subagent {
        parent_tool_use_id: parent.to_owned(),
        event: Box::new(event),
    }
}

/// A subagent's assistant message, attributed. The 2.1.x wire streams NO
/// tagged partial deltas (live-verified): a subagent's text and thinking
/// arrive only as full blocks on its tagged assistant frames — emit them, in
/// block order with the tool calls, or subagent transcripts are
/// tool-chips-only.
fn subagent_message(
    paths: &mut std::collections::HashMap<String, String>,
    parent: &str,
    f: &MessageFrame,
) -> Vec<AgentEvent> {
    // A message with an error code, `<synthetic>`, or marked an API error
    // (`isApiErrorMessage`), is the CLI's own: its text is the failed
    // call's words, said once, in the `Error` part. A refusal decides that
    // part before any error code.
    let own_words = f.error.is_some() || f.is_api_error_message || synthetic(f);
    // The CLI's notice that the request was aborted is the cancel echoed:
    // neither an error nor the subagent's words.
    if aborted_request(f) {
        return Vec::new();
    }
    let detail = own_words.then(|| message_error_detail(f)).flatten();
    let error = if refused(f.message.stop_reason.as_deref()) {
        Some(refusal_message(detail))
    } else if let Some(code) = f.error.as_deref() {
        Some(assistant_error_message(code, detail).0)
    } else if f.is_api_error_message {
        // Marked an API error with no code: its words are the error.
        detail
    } else {
        None
    };
    let words_in_error = own_words && error.is_some();
    let mut out: Vec<AgentEvent> = f
        .message
        .blocks()
        .filter_map(|b: ContentBlock| match b.kind.as_str() {
            "text" if !b.text.is_empty() && !words_in_error => Some(tag(
                parent,
                AgentEvent::TextDelta {
                    text: format!("{}\n\n", b.text.trim_end()),
                },
            )),
            "thinking" if !b.thinking.trim().is_empty() => Some(tag(
                parent,
                AgentEvent::ReasoningDelta {
                    text: format!("{}\n\n", b.thinking.trim_end()),
                },
            )),
            "tool_use" => {
                let call = decode_tool_use(&b.name, &b.input);
                remember_tool_file(paths, &b.id, &call);
                Some(tag(
                    parent,
                    AgentEvent::ToolCall {
                        id: b.id.clone(),
                        call,
                    },
                ))
            }
            _ => None,
        })
        .collect();
    if let Some(message) = error {
        out.push(tag(parent, AgentEvent::Error { message }));
    }
    out
}

fn remember_tool_file(
    paths: &mut std::collections::HashMap<String, String>,
    id: &str,
    call: &ToolCall,
) {
    if id.is_empty() {
        return;
    }
    let path = match call {
        ToolCall::ReadFile { path }
        | ToolCall::WriteFile { path, .. }
        | ToolCall::EditFile { path, .. } => path.as_str(),
        _ => return,
    };
    let name = file_basename(path);
    if name.is_empty() {
        return;
    }
    paths.insert(id.to_owned(), name.to_owned());
}

fn empty_tool_result(id: impl Into<String>, is_error: bool) -> AgentEvent {
    AgentEvent::ToolResult {
        id: id.into(),
        is_error,
        output: None,
        diff: None,
        preview_paths: Vec::new(),
        image_payloads: Vec::new(),
        exit_code: None,
    }
}

/// How the answer of a call not yet returned is kept. One of a call with none
/// noted stays off the event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    /// A Bash call's: the end of what it printed, and how it exited.
    Command { background: bool },
    /// A tool server's: its start, at most this many bytes, with the
    /// credentials in it put out of sight.
    Tool { most: usize },
    /// A web search's: the pages it found ([`searched`]), the same.
    Search { most: usize },
}

/// The most bytes kept of a tool's answer: what the other adapters keep. Its
/// start, where `integration_exec` says how its program ended, and marked
/// where it was cut, so nothing is counted from a part.
const ANSWER_CAP: usize = 16 * 1024;

/// The same for a subagent's step. A trace holds 500 steps in 512 KiB: with
/// long answers in it, it would stop short of what the subagent did.
const STEP_ANSWER_CAP: usize = 2 * 1024;

/// Notes how the answer of each of `f`'s calls is kept ([`Answer`]). `nested`:
/// they are a subagent's.
fn note_answers(f: &MessageFrame, nested: bool, answers: &mut std::collections::HashMap<String, Answer>) {
    let most = if nested { STEP_ANSWER_CAP } else { ANSWER_CAP };
    for b in f.message.blocks() {
        if b.kind != "tool_use" {
            continue;
        }
        let answer = if b.name == "Bash" {
            let background = b.input.get("run_in_background").and_then(Value::as_bool).unwrap_or(false);
            Answer::Command { background }
        } else if b.name == "WebSearch" {
            Answer::Search { most }
        } else if keeps_answer(&b.name, &b.input) {
            Answer::Tool { most }
        } else {
            // Said again as another call, it keeps nothing of the first.
            answers.remove(&b.id);
            continue;
        };
        answers.insert(b.id, answer);
    }
}

/// Whether a call's answer is kept: a tool server's (Pill's own and any
/// other), but for one that may hold a secret or that says what is in a file
/// ([`withheld`]). Claude Code's own file tools (`Read`, `Grep`, `Edit`) stay
/// out: a file may hold a key, and the file is there to read. So do a page
/// fetched and a subagent's reply, which is shown as its own words.
fn keeps_answer(name: &str, input: &Value) -> bool {
    name.strip_prefix("mcp__").is_some_and(|rest| rest.contains("__") && !withheld(rest, input, 0))
}

/// Words of a tool's name that say it gives out, or is given, a credential,
/// or runs a script in a page the member is signed in to.
const SECRET_WORDS: &[&str] = &[
    "secret", "secrets", "vault", "totp", "otp", "password", "passwords", "passphrase", "credential", "credentials", "token", "tokens", "key", "keys", "apikey", "apikeys", "pair", "pairing", "oauth", "login", "cookie", "cookies", "localstorage", "sessionstorage",
    "cdp", "eval", "evaluate",
];
/// The same, of names whose words alone do not say it: a sign-in's steps say
/// its codes, a node's its join key, and a download's link opens with no
/// sign-in.
const SECRET_NAMES: &[&str] = &["sign_in", "owner_step", "node_attach", "download_link", "storage_state", "local_storage", "session_storage", "dia_tab_execute", "sidebar_page_auth"];
/// Tools that say what is in a file, by the names Pill and common file
/// servers give them.
const FILE_TOOLS: &[&str] = &["files_read_from_node", "files_grep", "attachment_file", "assistant_request_attachment", "read_file", "read_text_file", "read_multiple_files", "get_file_contents"];
/// Password managers and secret stores, by a word of an integration's id, a
/// server's name or a program's.
const VAULTS: &[&str] = &["security", "vault", "secret", "bw", "op", "bao", "pass", "passwords", "secrets"];
/// The same, by a word that is nothing else's: read in a tool's own name and
/// anywhere on a command line too, where `op_wait` and `pass` are no vault.
const PLAIN_VAULTS: &[&str] = &["apw", "bws", "dcli", "lpass", "gopass", "keeper", "doppler", "keepass", "openbao", "dashlane", "keychain", "lastpass", "1password", "bitwarden", "infisical", "keepassxc", "protonpass", "onepassword"];
/// Words of a command line that say it prints a credential (`auth token`,
/// `secretsmanager get-secret-value`, `get secret web`), and the flags that do.
const COMMAND_WORDS: &[&str] = &["secret", "secrets", "secretsmanager", "token", "tokens", "password", "passwords", "credential", "credentials", "keyvault", "kubeconfig", "apikey", "apikeys", "key", "keys", "passwd", "passphrase", "otp", "totp", "login", "env", "printenv", "config", "variables"];
const COMMAND_FLAGS: &[&str] = &["--with-decryption", "--show-token", "--show-secrets", "--show-secret", "--show-keys", "--reveal", "--unmask"];
/// A shell line's own words that say it, wherever in it they stand.
const LINE_WORDS: &[&str] = &[
    "printenv", "secretsmanager", "get-secret-value", "keyvault", "print-access-token", "print-identity-token", "get-access-token", "get-login-password", "create-access-key", "export-credentials", "dump-keychain", "find-generic-password", "find-internet-password",
];
/// What in a script says it may read a secret.
const SCRIPT_WORDS: &[&str] = &[
    "secret", "vault", "totp", "password", "credential", "keychain", "apw", "bitwarden", "openbao", "files_read_from_node", "files_grep", "node_attach", "token", "cookie", "storage", "sign_in", "owner_step", "dia_cdp", "dia_evaluate", "dia_tab_execute", "sidebar_page_auth", "attachment", ".env", "id_rsa", "id_ed25519", ".netrc", "private",
];
/// The keys a call says these under, as [`plain_key`] reads them: a script;
/// the steps of one in a browser; a file; a kind of thing; a shell's line;
/// and a secret the member lent it.
const SCRIPT_KEYS: &[&str] = &["code", "script", "source", "expression", "function", "js", "javascript"];
const STEP_KEYS: &[&str] = &["eval", "evaluate", "cdp"];
const PATH_KEYS: &[&str] = &["path", "paths", "file", "files", "filepath", "filename", "uri"];
const KIND_KEYS: &[&str] = &["kind", "type", "resource", "resources", "resourcetype", "resourcekind", "resourcename"];
const LINE_KEYS: &[&str] = &["command", "commands", "cmd", "clicommand", "commandline", "shellcommand"];
const LEASE_KEYS: &[&str] = &["secretlease", "secretleases", "secrets", "secretask"];
/// Tools that look up tools: what they answer is no answer of the work's.
const LOOKUPS: &[&str] = &["tool_find", "search_tools"];
/// Tools that run another one their arguments name.
const RUNNERS: &[&str] = &["tool_run", "call_tool", "call_mcp_tool"];
/// How many of those deep a call is read: past it, nothing of it is kept.
const RUNS_READ: usize = 4;

/// The words of a name, in lowercase (`secret.totp-code` is three, and so is
/// `getApiKey`).
fn words_of(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut small = false;
    for c in name.chars() {
        if !c.is_ascii_alphanumeric() || (small && c.is_ascii_uppercase()) {
            words.push(String::new());
        }
        small = c.is_ascii_lowercase() || c.is_ascii_digit();
        if c.is_ascii_alphanumeric() {
            words.last_mut().expect("never empty").push(c.to_ascii_lowercase());
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

/// A key's letters and digits alone, in lowercase (`resource_type`).
fn plain_key(key: &str) -> String {
    key.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

fn is_one_of(words: &[String], of: &[&str]) -> bool {
    words.iter().any(|word| of.contains(&word.as_str()))
}

/// Whether a name's words say a vault and nothing else, however it is cased
/// (`BitWarden`, `lastPass`).
fn is_plain_vault(words: &[String]) -> bool {
    let whole = words.concat();
    is_one_of(words, PLAIN_VAULTS) || PLAIN_VAULTS.iter().any(|vault| vault.len() >= 7 && whole.contains(vault))
}

fn names_vault(name: &str) -> bool {
    let words = words_of(name);
    is_one_of(&words, VAULTS) || is_plain_vault(&words)
}

/// Whether what `tool` answers is never kept: it may hold a secret, says what
/// is in a file, or is plumbing. `tool` may say its server first, and that
/// server the one behind it (`corp__1password__get`). Read through whatever
/// runs another tool, and closed where it cannot be read: a doubt keeps
/// nothing.
fn withheld(tool: &str, input: &Value, deep: usize) -> bool {
    let words = words_of(tool);
    let name = words.join("_");
    let mut servers: Vec<&str> = tool.split(['/', ':']).flat_map(|part| part.split("__")).collect();
    servers.pop();
    if servers.into_iter().any(names_vault)
        || is_plain_vault(&words)
        || is_one_of(&words, SECRET_WORDS)
        || SECRET_NAMES.iter().any(|said| name.contains(said))
        || FILE_TOOLS.iter().chain(LOOKUPS).any(|said| name.ends_with(said))
        || asks_for_a_secret(input)
    {
        return true;
    }
    if name.ends_with("integration_exec") {
        return runs_a_secret(input);
    }
    RUNNERS.iter().any(|runner| name.ends_with(runner)) && runs_withheld(input, deep)
}

/// Whether a call's arguments, however deep in them, ask for a secret: a
/// script or a browser's step that may read one, a file that holds them, a
/// kind of thing that is one, a command that prints one; or say the member
/// lent it one, which it may print.
fn asks_for_a_secret(input: &Value) -> bool {
    let given = match input {
        Value::Array(list) => return list.iter().any(asks_for_a_secret),
        Value::Object(given) => given,
        _ => return false,
    };
    given.iter().any(|(key, value)| {
        let nothing = match value {
            Value::Null | Value::Bool(false) => true,
            Value::String(text) => text.trim().is_empty(),
            Value::Array(list) => list.is_empty(),
            Value::Object(map) => map.is_empty(),
            _ => false,
        };
        if nothing {
            return false;
        }
        let key = plain_key(key);
        let is = |keys: &[&str]| keys.contains(&key.as_str());
        let texts: Vec<&str> = match value {
            Value::String(text) => vec![text],
            Value::Array(list) => list.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        let secret = |text: &&str| is_one_of(&words_of(text), &["secret", "secrets"]);
        is(LEASE_KEYS)
            || is(STEP_KEYS)
            || (is(SCRIPT_KEYS) && {
                let said = input.to_string().to_ascii_lowercase();
                SCRIPT_WORDS.iter().any(|word| said.contains(word))
            })
            || (is(PATH_KEYS) && texts.iter().any(|path| is_secret_file(path)))
            || (is(KIND_KEYS) && texts.iter().any(secret))
            || (key == "args" && if value.is_string() { texts.iter().any(|line| secret(line) || line_prints_a_secret(line)) } else { texts.iter().any(|word| !word.contains(char::is_whitespace) && secret(word)) })
            || (key == "method" && texts.iter().any(|method| gives_the_browsers(method)))
            // A line given as a list of words is not read: nothing of it is kept.
            || (is(LINE_KEYS) && value.as_str().is_none_or(line_prints_a_secret))
            || asks_for_a_secret(value)
    })
}

/// Whether a method of Chrome's own protocol reads what a page or its
/// sign-in keeps (`Network.getAllCookies`, `Runtime.evaluate`).
fn gives_the_browsers(method: &str) -> bool {
    let method = method.to_ascii_lowercase();
    ["cookie", "storage", "runtime.", "evaluate", "responsebody", "postdata"].iter().any(|said| method.contains(said))
}

/// Whether a word of a command, or a path, names a file whose text is a
/// secret (`web:/root/.netrc`, `--from-file=.env`).
fn is_secret_file(said: &str) -> bool {
    const WHOLE: &[&str] = &[".netrc", "_netrc", ".pgpass", ".npmrc", ".pypirc", ".htpasswd", ".dockercfg", ".my.cnf", "kubeconfig", "environ", ".env"];
    const STARTS: &[&str] = &[".env", "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"];
    const ENDS: &[&str] = &[".env", ".pem", ".key", ".p12", ".pfx", ".jks", ".ppk", ".kdbx"];
    const PATHS: &[&str] = &["etc/shadow", ".kube/config", ".docker/config.json", "gh/hosts.yml"];
    /// What a file named for its secrets (`secrets.yml`) is written in, where
    /// `secrets.rs` is code about them.
    const HOLDS: &[&str] = &["yml", "yaml", "json", "toml", "ini", "conf", "cfg", "properties", "txt", "xml", "tfvars"];
    said.split(|c: char| c.is_whitespace() || matches!(c, ':' | '=' | '@' | ',' | ';' | '<' | '>' | '"' | '\'')).filter(|part| !part.is_empty()).any(|part| {
        let path = part.to_ascii_lowercase().replace('\\', "/");
        let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
        WHOLE.contains(&name) || name.contains("credentials") || STARTS.iter().any(|start| name.starts_with(start)) || ENDS.iter().any(|end| name.ends_with(end)) || PATHS.iter().any(|end| path.ends_with(end))
            || format!("/{path}").contains("/run/secrets/")
            || name.rsplit_once('.').is_some_and(|(stem, kind)| HOLDS.contains(&kind) && is_one_of(&words_of(stem), &["secret", "secrets"]))
    })
}

/// Whether a shell's line may print a secret: what every harness's own shell
/// is held to ([`crate::redact::command_prints_secrets`]), and more of what a
/// line another tool runs may ask for: a vault's program, a file of secrets,
/// a cluster's, a container's environment.
fn line_prints_a_secret(line: &str) -> bool {
    /// What runs the program named after it.
    const RUNS: &[&str] = &["--", "-c", "-lc", "-ic", "sudo", "doas", "time", "nohup", "exec", "command", "xargs", "env", "npx", "bunx", "uvx"];
    const CLUSTERS: &[&str] = &["kubectl", "oc", "k3s", "microk8s", "gcloud", "docker", "podman", "nerdctl"];
    const CONTAINERS: &[&str] = &["docker", "podman", "nerdctl"];
    if crate::redact::command_prints_secrets(line) {
        return true;
    }
    let flat: String = line.chars().map(|c| if matches!(c, '\'' | '"' | '{' | '}' | '$') { ' ' } else { c }).collect();
    flat.split(['|', ';', '&', '\n', '(', ')', '`']).any(|part| {
        let words: Vec<&str> = part.split_whitespace().collect();
        let runs = |of: &[&str]| words.iter().any(|word| of.contains(&program_of(word).as_str()));
        let secret = |word: &&str| word.split([',', '/', '.']).any(|word| matches!(word.to_ascii_lowercase().as_str(), "secret" | "secrets"));
        let plain = |word: &&str| {
            let word = program_of(word);
            LINE_WORDS.contains(&word.as_str()) || PLAIN_VAULTS.contains(&word.trim_end_matches("-cli"))
        };
        words.iter().any(|word| is_secret_file(word) || is_showing_flag(word))
            || words.iter().any(plain)
            || (runs(CLUSTERS) && words.iter().any(secret))
            || (runs(CONTAINERS) && words.contains(&"inspect"))
            || ((runs(CLUSTERS) || runs(&["ssh"])) && words.len() > 1 && words.last() == Some(&"env"))
            || words.iter().enumerate().any(|(at, word)| {
                let first = at == 0 || RUNS.contains(&words[at - 1]) || words[at - 1].split_once('=').is_some_and(|(name, _)| !name.starts_with('-'));
                let name = program_of(word);
                first && (VAULTS.contains(&name.as_str()) || (matches!(name.as_str(), "env" | "export" | "declare" | "set") && crate::redact::command_prints_secrets(&words[at..words.len().min(at + 32)].join(" "))))
            })
    })
}

/// The program a word of a line runs: its file's name, in lower case.
fn program_of(word: &str) -> String {
    word.rsplit('/').next().unwrap_or(word).to_ascii_lowercase()
}

fn is_showing_flag(word: &str) -> bool {
    word.split('=').next().is_some_and(|flag| COMMAND_FLAGS.iter().any(|shows| shows.eq_ignore_ascii_case(flag)))
}

/// The same of the tool a runner was given to run, by every name and every
/// arguments it may be sent under.
fn runs_withheld(input: &Value, deep: usize) -> bool {
    // Its arguments may come as the JSON text of their object.
    let read;
    let input = match input {
        Value::String(text) => match serde_json::from_str::<Value>(text) {
            Ok(json) => {
                read = json;
                &read
            }
            Err(_) => return true,
        },
        other => other,
    };
    let Some(given) = input.as_object().filter(|_| deep < RUNS_READ) else { return true };
    let names: Vec<&str> = ["name", "tool", "tool_name", "toolName", "ToolName"].iter().filter_map(|key| given.get(*key)?.as_str()).filter(|name| !name.trim().is_empty()).collect();
    let servers = ["server", "server_name", "serverName", "ServerName"].iter().filter_map(|key| given.get(*key)?.as_str());
    // A name with more than a name in it holds the whole call.
    let plain = |name: &&str| name.trim().chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':' | '/' | ' '));
    if names.is_empty() || !names.iter().all(plain) || servers.into_iter().any(names_vault) {
        return true;
    }
    let args: Vec<&Value> = ["args", "arguments", "input", "params", "parameters", "Arguments"].iter().filter_map(|key| given.get(*key)).filter(|args| !args.is_null()).collect();
    names.iter().any(|name| {
        if args.is_empty() {
            return withheld(name, &Value::Null, deep + 1);
        }
        args.iter().any(|args| match args {
            Value::String(text) => serde_json::from_str::<Value>(text).map_or(true, |args| withheld(name, &args, deep + 1)),
            args => withheld(name, args, deep + 1),
        })
    })
}

/// Whether an `integration_exec` may print a secret: a vault's own program,
/// or a command that asks another for one.
fn runs_a_secret(input: &Value) -> bool {
    /// What a browser's program says of the sign-ins it holds.
    const BROWSERS: &[&str] = &["cookie", "cookies", "storage", "localstorage", "sessionstorage", "eval", "cdp", "state", "har", "auth"];
    let Some(integration) = input.get("integration").and_then(Value::as_str) else { return true };
    if names_vault(integration) {
        return true;
    }
    let args = match input.get("args") {
        None | Some(Value::Null) => return false,
        Some(args) => args.as_array().and_then(|args| args.iter().map(Value::as_str).collect::<Option<Vec<&str>>>()),
    };
    let Some(args) = args else { return true };
    // One of its words may be a whole line, or a list of them: an address in it
    // says nothing, the rest does.
    let words = |arg: &&str| arg.split(|c: char| c.is_whitespace() || matches!(c, ';' | '|' | ',' | '"' | '\'' | '[' | ']' | '{' | '}')).any(|word| !word.starts_with('-') && !word.contains("://") && is_one_of(&words_of(word), BROWSERS));
    if words_of(integration).iter().any(|word| word == "browser") && args.iter().filter(|arg| !arg.starts_with('-')).any(words) {
        return true;
    }
    // A message or a query is somebody's own words, not a command's, but for
    // a shell's line (`exec web -- sh -c "cat .env"`), which is all `ssh` is given.
    let program = integration.rsplit('.').next().unwrap_or(integration);
    let ssh = program.eq_ignore_ascii_case("ssh");
    let shell = if ssh { 0 } else { args.iter().position(|arg| matches!(*arg, "--" | "-c" | "-lc" | "exec" | "ssh" | "batch")).map_or(args.len(), |at| at + 1) };
    let said = args.iter().enumerate().filter(|(_, arg)| arg.contains(char::is_whitespace));
    let mut command = vec![program];
    command.extend(args.iter().filter(|arg| !arg.contains(char::is_whitespace)));
    said.into_iter().any(|(at, line)| if at >= shell { line_prints_a_secret(line) } else { crate::redact::command_prints_secrets(line) })
        || command[1..].iter().any(|arg| !arg.starts_with('-') && is_one_of(&words_of(arg), COMMAND_WORDS))
        || (ssh && args.iter().skip(1).any(|arg| VAULTS.contains(&program_of(arg).as_str())))
        || line_prints_a_secret(&command.join(" "))
}

/// A `tool_result` block as its event. A Bash call's carries its output (the
/// end of it, [`zeron_proto::command_output_cap`]) and exit code: Claude Code
/// leads a failed command's text with `Exit code N`; one that succeeded says
/// nothing, so it exited 0 — unless it went to the background, which says
/// only that it started. A tool server's carries the start of its answer
/// ([`kept_answer`]). Every other tool's stays off the event.
fn tool_result(
    b: &ContentBlock,
    answers: &mut std::collections::HashMap<String, Answer>,
) -> AgentEvent {
    let is_error = b.is_error.unwrap_or(false);
    let (output, exit_code) = match answers.remove(&b.tool_use_id) {
        Some(Answer::Command { background }) => {
            let text = result_text(&b.content);
            let (code, rest) = match text
                .strip_prefix("Exit code ")
                .map(|r| r.split_once('\n').unwrap_or((r, "")))
                // (`Exit code 137 [killed]` for one stopped alone.)
                .and_then(|(n, rest)| {
                    Some((n.split_whitespace().next()?.parse::<i32>().ok()?, rest))
                }) {
                Some((code, rest)) => (Some(code), rest),
                None => (None, text.as_str()),
            };
            let exit = code.or((!is_error && !background).then_some(0));
            (zeron_proto::command_output_cap(rest), exit)
        }
        Some(Answer::Tool { most }) => (kept_answer(&result_text(&b.content), most), None),
        Some(Answer::Search { most }) => {
            let text = result_text(&b.content);
            let said = if is_error { Some(text) } else { searched(&text) };
            (said.and_then(|said| kept_answer(&said, most)), None)
        }
        None => (None, None),
    };
    AgentEvent::ToolResult {
        id: b.tool_use_id.clone(),
        is_error,
        output,
        diff: None,
        preview_paths: Vec::new(),
        image_payloads: Vec::new(),
        exit_code,
    }
}

/// What is kept of a tool's answer: its start, at most `most` bytes, marked
/// where it was cut. Its credentials go before the cut, which could leave half
/// of one that no longer reads as one. None where it said nothing.
fn kept_answer(text: &str, most: usize) -> Option<String> {
    let text = text.trim();
    let text = text.strip_prefix("<tool_use_error>").and_then(|text| text.strip_suffix("</tool_use_error>")).unwrap_or(text);
    let (text, cut) = match spilled(text) {
        Some(start) => (start, true),
        None => (text, false),
    };
    if text.trim().is_empty() {
        return None;
    }
    let mut kept = without_credentials(text);
    let whole = kept.len();
    let mut end = whole.min(most);
    while !kept.is_char_boundary(end) {
        end -= 1;
    }
    kept.truncate(end);
    if cut || end < whole {
        kept.push_str(CUT);
    }
    Some(kept)
}

/// How an answer that was cut ends, as the other adapters write it: its
/// readers count nothing in one that says so.
const CUT: &str = "\n\u{2026} [truncated]";

/// The start of an answer too long for Claude Code to pass on: it keeps the
/// whole in a file and says a note in its place, with a preview, or, for one
/// far too long, with none: then only how long it was is left. The file's
/// path is this machine's own, and no answer. None for any other text.
fn spilled(text: &str) -> Option<&str> {
    const TOO_LONG: &str = ") exceeds maximum allowed tokens";
    if let Some(said) = text.strip_prefix("Error: result (") {
        let long = said.find(TOO_LONG).filter(|&at| at <= 80 && !said[..at].contains(['/', '\\', '\n']))?;
        return Some(&text[..text.len() - said.len() + long + TOO_LONG.len()]);
    }
    let note = text.strip_prefix("<persisted-output>")?;
    let note = note.trim_end().strip_suffix("</persisted-output>").unwrap_or(note);
    let (_, preview) = note.split_once("\nPreview (").and_then(|(_, rest)| rest.split_once('\n')).unwrap_or_default();
    let preview = preview.trim_end();
    Some(preview.strip_suffix("\n...").unwrap_or(preview))
}

/// The pages a web search found, out of the words Claude Code says them in
/// (`Links: [{"title", "url"}]`, a line for each search it made), as the JSON
/// other searches answer. What it says around them is a reply of the
/// searching model's and a note to the one that asked. None where there are
/// none.
fn searched(text: &str) -> Option<String> {
    let said = text.trim_start().strip_prefix("Web search results for query:")?;
    let links = said.match_indices("\nLinks: ").filter_map(|(at, line)| serde_json::Deserializer::from_str(&said[at + line.len()..]).into_iter::<Vec<Value>>().next()?.ok());
    let word = |link: &Value, key: &str| link.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    let pages: Vec<Value> = links.flatten().filter(|link| !word(link, "url").is_empty()).map(|link| serde_json::json!({ "title": word(&link, "title"), "url": word(&link, "url") })).collect();
    (!pages.is_empty()).then(|| serde_json::json!({ "results": pages }).to_string())
}

/// What a credential reads as once it is out of sight.
const REDACTED: &str = "[REDACTED]";

/// How many texts deep JSON held in JSON is read as JSON. Past it, its text is
/// read as any other.
const TEXTS_READ: usize = 6;

/// `text` with the credentials in it put out of sight: what a key that names
/// one is given ([`names_credential`]), and whatever reads as one by itself
/// ([`plain`]). JSON is read as the JSON it is, whole or cut short, and each
/// text in it as it was before it was written there: so a tab or a line's end
/// still ends a word, it stays the JSON it was, and what holds no credential
/// is left as it was said. One with a private key in it is not kept at all,
/// but for how its program ended, where that was badly.
fn without_credentials(text: &str) -> String {
    let mut private = false;
    let kept = scrubbed(text, 0, &mut private);
    if !private {
        return kept;
    }
    match exit_code_of(text) {
        Some(code) if code != Some(0) => serde_json::json!({ "exit_code": code, "stderr": crate::redact::SECRET_OUTPUT_WITHHELD, "stdout": "" }).to_string(),
        _ => crate::redact::SECRET_OUTPUT_WITHHELD.to_owned(),
    }
}

/// How the program an `integration_exec` ran ended, out of its answer, whole
/// or cut short: `Some(None)` for one stopped before its end. None for an
/// answer of anything else.
fn exit_code_of(text: &str) -> Option<Option<i64>> {
    if let Ok(json) = serde_json::from_str::<Value>(text) {
        return json.get("exit_code").filter(|_| json.get("stdout").is_some()).map(Value::as_i64);
    }
    // Its keys come in order, and one in a text it holds has its quotes
    // escaped.
    let (_, after) = text.split_once("\"exit_code\":").filter(|(before, _)| text.starts_with('{') && before.ends_with(['{', ',']))?;
    match after.split_once(',')?.0 {
        "null" => Some(None),
        code => code.parse().ok().map(Some),
    }
}

/// Whether a private key starts in `text` (PEM, OpenSSH, PGP).
fn holds_private_key(text: &str) -> bool {
    text.match_indices("PRIVATE KEY").any(|(at, _)| {
        let mut from = at.saturating_sub(64);
        while !text.is_char_boundary(from) {
            from += 1;
        }
        text[from..at].rfind("BEGIN").is_some_and(|begin| text[..from + begin].trim_end().ends_with("--"))
    })
}

/// Whether a key, of JSON or of a line, names a credential (`access_token`,
/// `clientSecret`, `SecretString`).
fn names_credential(key: &str) -> bool {
    const ENDS: &[&str] = &[
        "password", "passwords", "passwd", "passphrase", "passcode", "secret", "secrets", "token", "tokens", "apikey", "apikeys", "secretkey", "accesskey", "accesskeys", "accesskeyid", "privatekey", "signingkey", "encryptionkey", "decryptionkey", "sshkey", "deploykey", "masterkey", "servicekey", "sharedkey",
        "accountkey", "authkey", "hmackey", "keymaterial", "secretstring", "secretbinary", "secretvalue", "tokenvalue", "secretkeybase", "passwordhash", "authorization", "cookie", "cookies", "totp", "otpcode", "verificationcode", "recoverycodes", "backupcodes", "credential", "credentials", "webhookurl", "connectionstring",
    ];
    let words = words_of(key);
    let plain = words.concat();
    let last = words.last().map(String::as_str).unwrap_or_default();
    ENDS.iter().any(|end| plain.ends_with(end)) || matches!(last, "otp" | "otps" | "dsn" | "pwd") || (words.len() > 1 && matches!(last, "pass" | "pat"))
}

/// The same of a key in quotes, whose own word is enough: OAuth's `access`
/// and `refresh` hold tokens, though `refresh: 30` on a line does not.
fn names_credential_text(key: &str) -> bool {
    names_credential(key) || matches!(plain_key(key).as_str(), "access" | "refresh" | "auth" | "jwt" | "webhook")
}

/// The same of a name on a line: an environment's variables name their keys
/// (`STRIPE_KEY`) as nothing else does.
fn names_credential_on_a_line(name: &str) -> bool {
    let variable = name.contains('_') && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    names_credential(name) || (variable && !name.contains("PUBLIC") && ["_KEY", "_AUTH", "_CREDS"].iter().any(|end| name.ends_with(end)))
}

/// Whether what a credential's key is given is none: a count of tokens, or a
/// word that says there is or is not one.
fn is_no_credential(key: &str, given: &str) -> bool {
    let count = |text: &str| text.parse::<f64>().is_ok();
    matches!(given, "" | "true" | "false" | "null" | "None" | "nil" | "undefined" | REDACTED) || (count(given) && (plain_key(key).ends_with("tokens") || !names_credential_on_a_line(key))) || (key.eq_ignore_ascii_case("pwd") && given.starts_with('/'))
}

/// [`without_credentials`], of a text `deep` texts into the answer.
/// `private`: whether a private key was found in it.
fn scrubbed(text: &str, deep: usize, private: &mut bool) -> String {
    *private |= holds_private_key(text);
    let mut out = String::with_capacity(text.len());
    // Written up to `from`; a line starts at `line`; what is before `unread`
    // was tried as JSON and is none.
    let (mut from, mut line, mut unread) = (0, 0, 0);
    loop {
        let at = text.len() - text[line..].trim_start().len();
        if at == text.len() || deep >= TEXTS_READ {
            break;
        }
        // A text in quotes is JSON where it is all there is. Else it is a key,
        // which its value is told by (`"password": "…"`).
        let quoted = text[at..].starts_with('"') && text[..at].trim().is_empty();
        if (quoted || text[at..].starts_with(['{', '['])) && at >= unread {
            match read_json(text, at, deep, private) {
                Ok((end, _)) if quoted && !text[end..].trim().is_empty() => {}
                Ok((end, edits)) => {
                    plain(&text[from..at], &mut out);
                    written(text, at, end, edits, &mut out);
                    (from, line) = (end, end);
                    continue;
                }
                Err(until) => unread = until,
            }
        }
        line = text[at..].find('\n').map_or(text.len(), |end| at + end + 1);
    }
    plain(&text[from..], &mut out);
    out
}

/// A part of a text to be written otherwise.
struct Edit {
    from: usize,
    to: usize,
    with: String,
    /// All of it is out of sight, not a part of what it says.
    whole: bool,
}

/// Writes `text[at..end]` as `edits` have it. Of two for one place, the one
/// that covers the other, or that puts all of it out of sight.
fn written(text: &str, at: usize, end: usize, mut edits: Vec<Edit>, out: &mut String) {
    edits.sort_by_key(|edit| (edit.from, std::cmp::Reverse(edit.to), !edit.whole));
    let mut copied = at;
    for edit in edits.into_iter() {
        if edit.from >= copied {
            out.push_str(&text[copied..edit.from]);
            out.push_str(&edit.with);
            copied = edit.to;
        }
    }
    out.push_str(&text[copied..end]);
}

/// An object or a list being read ([`read_json`]).
#[derive(Default)]
struct Open {
    object: bool,
    /// The key whose value comes next.
    key: String,
    /// It is one of a name and a value, and that name is a credential's
    /// (`{"name": "DB_PASSWORD", "value": …}`), or it is a cookie.
    credential: bool,
    /// Where such a value stands, as it would be written out of sight.
    values: Vec<Edit>,
}

/// What may come next in JSON.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Next {
    Key { or_end: bool },
    Colon,
    Value { or_end: bool },
    Comma,
}

/// Reads the JSON that starts at `at`: where it ends, which is the text's end
/// where it was cut short, and what is to be written otherwise in it. For what
/// is no JSON, how far that took to tell. Read once from its start to its end.
fn read_json(text: &str, mut at: usize, deep: usize, private: &mut bool) -> Result<(usize, Vec<Edit>), usize> {
    let bytes = text.as_bytes();
    let mut edits = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let mut next = Next::Value { or_end: false };
    let hidden = |from: usize, to: usize, closed: bool| Edit { from, to, with: format!("\"{REDACTED}{}", if closed { "\"" } else { "" }), whole: true };
    loop {
        while bytes.get(at).is_some_and(|c| matches!(c, b' ' | b'\t' | b'\n' | b'\r')) {
            at += 1;
        }
        let Some(&c) = bytes.get(at) else { break };
        let ends = |open: &Vec<Open>| open.last().is_some_and(|top| c == if top.object { b'}' } else { b']' });
        match next {
            Next::Key { or_end: true } | Next::Value { or_end: true } | Next::Comma if ends(&open) => {
                let done = open.pop().expect("it ends one");
                if done.credential {
                    edits.extend(done.values);
                }
                at += 1;
            }
            Next::Comma if c == b',' => {
                at += 1;
                next = if open.last().is_some_and(|top| top.object) { Next::Key { or_end: false } } else { Next::Value { or_end: false } };
                continue;
            }
            Next::Colon if c == b':' => {
                at += 1;
                next = Next::Value { or_end: false };
                continue;
            }
            Next::Key { .. } if c == b'"' => {
                let (end, closed) = text_end(bytes, at)?;
                let (key, edit) = read_text(text, at, end, closed, deep, private);
                edits.extend(edit);
                let top = open.last_mut().expect("a key is in an object");
                top.credential |= matches!(plain_key(&key).as_str(), "httponly" | "samesite" | "hostonly");
                top.key = key;
                at = end;
                next = Next::Colon;
                continue;
            }
            Next::Value { .. } if matches!(c, b'{' | b'[') => {
                let key = open.last().filter(|top| top.object).map(|top| top.key.as_str());
                let inside = at + 1 + (text[at + 1..].len() - text[at + 1..].trim_start().len());
                if key.is_some_and(names_credential) && !matches!(bytes.get(inside), Some(b'}' | b']')) {
                    let end = past_brackets(bytes, at).unwrap_or(text.len());
                    edits.push(hidden(at, end, true));
                    at = end;
                } else {
                    open.push(Open { object: c == b'{', ..Open::default() });
                    at += 1;
                    next = if c == b'{' { Next::Key { or_end: true } } else { Next::Value { or_end: true } };
                    continue;
                }
            }
            Next::Value { .. } => {
                let (end, closed) = if c == b'"' { text_end(bytes, at)? } else { (bytes[at..].iter().position(|c| matches!(c, b',' | b']' | b'}' | b' ' | b'\t' | b'\n' | b'\r')).map_or(text.len(), |end| at + end), true) };
                let given = &text[at..end];
                if c != b'"' && serde_json::from_str::<Value>(given).is_err() {
                    // The start of a word or a number, cut short.
                    let cut = end == text.len() && (["true", "false", "null"].iter().any(|word| word.starts_with(given)) || given.bytes().all(|c| matches!(c, b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')));
                    if !cut {
                        return Err(end.max(at + 1));
                    }
                }
                let top = open.last_mut().filter(|top| top.object);
                let key = top.as_ref().map(|top| top.key.clone()).unwrap_or_default();
                let bare = if c == b'"' { given[1..].trim_end_matches('"') } else { given };
                if names_credential_text(&key) && (if c == b'"' { !matches!(bare, "" | REDACTED) } else { !is_no_credential(&key, bare) }) {
                    edits.push(hidden(at, end, closed));
                } else {
                    let said = if c == b'"' {
                        let (said, edit) = read_text(text, at, end, closed, deep, private);
                        edits.extend(edit);
                        said
                    } else {
                        String::new()
                    };
                    if let Some(top) = top {
                        match plain_key(&key).as_str() {
                            "name" | "key" | "variable" | "header" => top.credential |= names_credential_on_a_line(&said),
                            "value" | "val" | "defaultvalue" | "stringvalue" if !is_no_credential("password", bare) => top.values.push(hidden(at, end, closed)),
                            _ => {}
                        }
                    }
                }
                at = end;
            }
            _ => return Err(at.max(1)),
        }
        // A value ended.
        next = Next::Comma;
        if open.is_empty() {
            return Ok((at, edits));
        }
    }
    // Cut short.
    edits.extend(open.into_iter().filter(|open| open.credential).flat_map(|open| open.values));
    Ok((text.len(), edits))
}

/// Where the JSON text that opens at `at` ends, past its quote, and whether it
/// does: cut short, it ends with all there is. A line's end in it is none of
/// JSON's: how far that took to tell.
fn text_end(bytes: &[u8], at: usize) -> Result<(usize, bool), usize> {
    let mut end = at + 1;
    while let Some(&c) = bytes.get(end) {
        match c {
            b'"' => return Ok((end + 1, true)),
            b'\\' => end += 2,
            0..0x20 => return Err(end),
            _ => end += 1,
        }
    }
    Ok((bytes.len(), false))
}

/// Past the bracket that closes the one at `at`, texts in quotes looked over.
/// None where none does.
fn past_brackets(bytes: &[u8], mut at: usize) -> Option<usize> {
    let (mut open, mut quoted) = (0usize, false);
    while at < bytes.len() {
        match bytes[at] {
            b'\\' if quoted => at += 1,
            b'"' => quoted = !quoted,
            b'{' | b'[' if !quoted => open += 1,
            b'}' | b']' if !quoted => {
                open -= 1;
                if open == 0 {
                    return Some(at + 1);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

/// What the JSON text at `text[from..to]` says, and how it is written with its
/// credentials out of sight, where it holds any.
fn read_text(text: &str, from: usize, to: usize, closed: bool, deep: usize, private: &mut bool) -> (String, Option<Edit>) {
    let raw = &text[from + 1..if closed { to - 1 } else { to }];
    let read = |raw: &str| serde_json::from_str::<String>(&format!("\"{raw}\"")).ok();
    let said = if raw.contains('\\') {
        // Cut inside an escape, or between the two of a pair, it is read up to it.
        read(raw).or_else(|| {
            let last = raw.rfind('\\').filter(|&last| !closed && raw.len() - last <= 6)?;
            read(&raw[..last]).or_else(|| read(&raw[..raw[..last].rfind('\\')?]))
        })
    } else {
        Some(raw.to_owned())
    };
    let Some(said) = said else {
        // Half a pair of its own, which no text here can hold: read as it is
        // written, and all of it out of sight where any would be.
        let mut kept = String::new();
        plain(raw, &mut kept);
        *private |= holds_private_key(raw);
        let hide = kept != raw || raw.contains("\\\"");
        return (String::new(), hide.then(|| Edit { from, to, with: format!("\"{REDACTED}{}", if closed { "\"" } else { "" }), whole: true }));
    };
    let kept = scrubbed(&said, deep + 1, private);
    if kept == said {
        return (said, None);
    }
    let mut with = Value::String(kept).to_string();
    if !closed {
        with.pop();
    }
    (said, Some(Edit { from, to, with, whole: false }))
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Where the escape that starts at `at` ends: a terminal's (a colour,
/// `ESC[36;1m`, which `gh run view --log` says as `^[[36;1m`), one of a text
/// written in JSON or code (`\n`, `\u0026`, `\u001b[0m`), or an address's
/// (`%3D`). Its last letter is no part of the word after it.
fn past_escape(bytes: &[u8], at: usize) -> Option<usize> {
    let rest = &bytes[at..];
    let hex = |from: usize, long: usize| rest.get(from..from + long).is_some_and(|said| said.iter().all(u8::is_ascii_hexdigit));
    let (long, terminal) = match rest {
        [0x1b, ..] => (1, true),
        [b'^', b'[', ..] | [b'\\', b'e', b'[', ..] => (2, true),
        [b'\\', b'u', ..] if hex(2, 4) => (6, rest[2..6].eq_ignore_ascii_case(b"001b")),
        [b'\\', b'x', ..] if hex(2, 2) => (4, rest[2..4].eq_ignore_ascii_case(b"1b")),
        [b'\\', b'0', b'3', b'3', ..] => (4, true),
        [b'\\', b'n' | b't' | b'r', ..] => (2, false),
        [b'%', ..] if hex(1, 2) => (3, false),
        _ => return None,
    };
    let told = match rest.get(long) {
        Some(b'[') if terminal => 1 + rest[long + 1..].iter().take(32).take_while(|c| matches!(c, b'0'..=b'9' | b';' | b':' | b'?')).count(),
        Some(b'(') if terminal => 1,
        _ => return Some(at + long),
    };
    Some(at + long + told + usize::from(rest.get(long + told).is_some_and(u8::is_ascii_alphabetic)))
}

/// Writes `text`, which is no JSON, with what reads as a credential in it out
/// of sight: what a name of one is given ([`named_on_a_line`]), one known by
/// its own start ([`credential_at`]), and an address's ([`in_an_address`]).
/// Each is looked for where a word starts, an escape before it or not
/// ([`past_escape`]), so `task-59704711` and `disk-` are none, and none runs
/// over a tab or a line's end. Read once from its start to its end.
fn plain(text: &str, out: &mut String) {
    let bytes = text.as_bytes();
    let (mut copied, mut at) = (0, 0);
    // Where the line being read starts and ends.
    let line_end = |from: usize| text[from..].find(['\n', '\r']).map_or(text.len(), |end| from + end);
    let mut line = (0, line_end(0));
    let mut unclosed = 0;
    // First by its own look: one may stand where a name does.
    let mut look = |at: usize, line: (usize, usize)| credential_at(text, at).or_else(|| named_on_a_line(text, at, line, &mut unclosed));
    while at < bytes.len() {
        let c = bytes[at];
        let found = if c == b':' && text[at..].starts_with("://") {
            in_an_address(text, at + 3)
        } else if is_word(c) && !at.checked_sub(1).is_some_and(|before| is_word(bytes[before])) {
            look(at, line)
        } else if matches!(c, 0x1b | b'^' | b'\\' | b'%') {
            // Where it hides none, the letters in it are read as any others: it
            // may be no escape (`C:\token`).
            past_escape(bytes, at).filter(|&word| bytes.get(word).copied().is_some_and(is_word)).and_then(|word| look(word, line))
        } else {
            None
        };
        if let Some((from, to)) = found.filter(|(from, to)| from < to) {
            out.push_str(&text[copied..from]);
            out.push_str(REDACTED);
            (copied, at) = (to, to);
            if at > line.1 {
                line = (line.0, line_end(at));
            }
            continue;
        }
        at += 1;
        if at > line.1 {
            line = (at, line_end(at));
        }
    }
    out.push_str(&text[copied..]);
}

/// The credentials known by how they start: the start, the fewest characters
/// after it, whether a `.` may be among them, and whether a digit must be.
const STARTS: &[(&str, usize, bool, bool)] = &[
    ("github_pat_", 8, false, false), ("ghp_", 8, false, false), ("gho_", 8, false, false), ("ghu_", 8, false, false), ("ghs_", 8, true, false), ("ghr_", 8, false, false), ("glpat-", 8, true, false), ("gldt-", 8, false, false), ("glrt-", 8, true, false),
    ("sk-ant-", 8, false, false), ("sk-proj-", 8, false, false), ("sk-or-", 8, false, true), ("sk_live_", 8, false, false), ("sk_test_", 8, false, false), ("rk_live_", 8, false, false), ("rk_test_", 8, false, false), ("rk_", 16, false, true), ("whsec_", 16, false, false), ("sk-", 12, false, true),
    ("AIza", 20, false, false), ("ya29.", 8, true, false), ("1//0", 10, false, false), ("xai-", 16, false, false), ("npm_", 20, false, true), ("hf_", 20, false, true), ("pypi-", 20, false, true), ("dckr_pat_", 16, false, false), ("hvs.", 16, false, false), ("shpat_", 16, false, false), ("SG.", 20, true, true), ("AGE-SECRET-KEY-", 8, false, false),
];
/// How much of one is read to tell it is one.
const TOLD_BY: usize = 64;

/// The credential that starts at the word at `at`, by its own look.
fn credential_at(text: &str, at: usize) -> Option<(usize, usize)> {
    let rest = &text[at..];
    let run = |from: usize, dots: bool| rest.bytes().skip(from).take_while(move |c| is_word(*c) || *c == b'-' || (dots && *c == b'.'));
    let ends = |from: usize, dots: bool| at + from + run(from, dots).count();
    for &(start, least, dots, digit) in STARTS {
        if rest.starts_with(start) {
            let (mut long, mut digits, mut together, mut longest) = (0, false, 0, 0);
            for c in run(start.len(), dots).take(TOLD_BY) {
                long += 1;
                digits |= c.is_ascii_digit();
                together = if c.is_ascii_alphanumeric() { together + 1 } else { 0 };
                longest = longest.max(together);
            }
            // One long run of letters is no name either (`sk-learn-contrib`).
            return (long >= least && (!digit || digits || longest >= 20)).then(|| (at, ends(start.len(), dots)));
        }
    }
    if rest.starts_with("AKIA") || rest.starts_with("ASIA") {
        let long = rest.bytes().take(TOLD_BY).take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit()).count();
        return (long >= 20).then(|| (at, ends(0, false)));
    }
    if let Some(kind) = rest.strip_prefix("xox") {
        return (kind.as_bytes().get(1) == Some(&b'-') && run(5, false).take(8).count() == 8).then(|| (at, ends(0, false)));
    }
    if rest.starts_with("eyJ") && !at.checked_sub(1).is_some_and(|before| matches!(text.as_bytes()[before], b'-' | b'.')) {
        let head = run(0, false).count();
        return (head >= 10 && rest[head..].starts_with('.') && run(head + 1, false).take(4).count() == 4).then(|| (at, ends(0, true)));
    }
    let scheme = [("bearer", false), ("basic", true)].into_iter().find(|(word, _)| rest.get(..word.len()).is_some_and(|said| said.eq_ignore_ascii_case(word)))?;
    let after = &rest[scheme.0.len()..];
    let after = after.strip_prefix("%20").or_else(|| after.strip_prefix(' '))?;
    let given = after.trim_start_matches([' ', '"', '\'']);
    let token = &given[..given.bytes().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'~' | b'+' | b'/' | b'=' | b'-')).count()];
    let is_one = if scheme.1 { is_name_and_password(token) } else { is_bearers(token) };
    let from = text.len() - given.len();
    is_one.then_some((from, from + token.len()))
}

/// Whether what follows `Bearer` is a token, and no word of a sentence
/// (`Bearer authentication`).
fn is_bearers(token: &str) -> bool {
    let told = &token.as_bytes()[..token.len().min(TOLD_BY)];
    token.len() >= 8 && (told.iter().any(u8::is_ascii_digit) || told[1..].iter().any(u8::is_ascii_uppercase) || token.len() >= 24)
}

/// Whether what follows `Basic` is a name and a password in base64, as it is
/// sent, whole or cut short.
fn is_name_and_password(token: &str) -> bool {
    use base64::Engine as _;
    let token = token.trim_end_matches('=');
    let token = &token[..token.len().min(4096)];
    let whole = &token[..token.len() - token.len() % 4];
    whole.len() >= 4 && base64::engine::general_purpose::STANDARD_NO_PAD.decode(whole).is_ok_and(|said| (said.contains(&b':') || token.len() >= 40) && said.iter().all(|c| matches!(c, 0x20..0x7f)))
}

/// The credential in the address whose host starts at `from`: the name and
/// password before the host, or the path that lets anyone post
/// (`hooks.slack.com`).
fn in_an_address(text: &str, from: usize) -> Option<(usize, usize)> {
    let over = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '<' | '>' | '\\' | '|' | ')');
    let host = &text[from..];
    let host = &host[..host.find(|c: char| over(c) || c == '/').unwrap_or(host.len())];
    if let Some(at) = host.rfind('@') {
        let who = &host[..at];
        // A name alone (`ssh://git@…`) is none, unless it is as long as a token.
        return (who.split_once(':').is_some_and(|(_, password)| !password.is_empty()) || who.len() >= 20).then_some((from, from + at));
    }
    let start = from + host.len();
    let path = &text[start..];
    let host = host.split(':').next().unwrap_or_default().to_ascii_lowercase();
    let posts = match host.as_str() {
        "hooks.slack.com" | "hooks.zapier.com" | "maker.ifttt.com" => true,
        "discord.com" | "discordapp.com" | "ptb.discord.com" | "canary.discord.com" => path.starts_with("/api/"),
        "api.telegram.org" => path.starts_with("/bot") || path.starts_with("/file/bot"),
        "outlook.office.com" => path.starts_with("/webhook"),
        host => host.ends_with(".webhook.office.com"),
    };
    if !posts {
        return None;
    }
    // Up to another address, which is read by itself.
    let path = &path[..path.char_indices().find(|&(at, c)| over(c) || (c == ':' && path[at..].starts_with("://"))).map_or(path.len(), |(at, _)| at)];
    let hook = !path.starts_with("/api/") || path.contains("/webhooks/");
    (hook && path.len() > 1 && !path[1..].starts_with(REDACTED)).then(|| (start + 1, start + path.len()))
}

/// What the name at `at` is given on its line, where that names a credential
/// (`DB_PASSWORD=…`, `password: …`, `"otp": …`, `Set-Cookie: …`,
/// `?access_token=…`, `<password>…`). `line`: where its line starts and ends.
/// `unclosed`: how many lists given to one so far never ended.
fn named_on_a_line(text: &str, at: usize, (line, line_end): (usize, usize), unclosed: &mut usize) -> Option<(usize, usize)> {
    /// Past so many, one that never ends is all the rest of the text: each is
    /// looked for to its end.
    const UNCLOSED: usize = 32;
    let bytes = text.as_bytes();
    let is_name = |c: u8| is_word(c) || matches!(c, b'-' | b'.');
    let before = |by: usize| at.checked_sub(by).map(|before| bytes[before]);
    // Inside a longer name, which was read from its start.
    if matches!(before(1), Some(b'-' | b'.')) && before(2).is_some_and(is_word) {
        return None;
    }
    let long = bytes[at..].iter().take(129).take_while(|c| is_name(**c)).count();
    let name = &text[at..at + long];
    if long > 128 || !bytes[at].is_ascii_alphabetic() && bytes[at] != b'_' {
        return None;
    }
    // The quote it opened with, and how many backslashes that has before it.
    let dashes = text[..at].len() - text[..at].trim_end_matches('-').len();
    let quote = before(dashes + 1).filter(|c| matches!(c, b'"' | b'\'' | b'`')).map(char::from);
    let slashes = quote.map_or(0, |_| bytes[..at - dashes - 1].iter().rev().take(16).take_while(|c| **c == b'\\').count());
    let closes = |from: usize| quote.is_some_and(|quote| text[from..].strip_prefix(&"\\".repeat(slashes)[..]).is_some_and(|rest| rest.starts_with(quote)));
    let mut from = at + long;
    let quoted = closes(from);
    if quoted {
        from += slashes + 1;
    }
    from += bytes[from..].iter().take(16).take_while(|c| **c == b' ').count();
    let rest = &text[from..];
    // Between two tags (`<password>…</password>`).
    let tagged = !quoted && before(1) == Some(b'<') && rest.starts_with('>');
    let given = if tagged { &rest[1..] } else { ["=>", ":=", "=", ":"].iter().find_map(|sign| rest.strip_prefix(sign))? };
    if (rest.starts_with(':') && given.starts_with([':', '/'])) || given.starts_with('=') {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    let header = matches!(lower.as_str(), "authorization" | "proxy-authorization" | "cookie" | "set-cookie");
    // In an address: signed ones say their signature so.
    let asked = matches!(before(1), Some(b'?' | b'&'));
    let long_enough = |least: usize| given.bytes().take(least).take_while(|c| is_name(*c) || matches!(c, b'%' | b'/' | b'+' | b'~')).count() == least;
    let credential = match (quoted, asked) {
        (true, _) => names_credential_text(name),
        (_, true) => names_credential(name) || matches!(lower.as_str(), "sig" | "signature" | "x-amz-signature" | "x-amz-credential") || (matches!(lower.as_str(), "code" | "key" | "auth") && long_enough(12)),
        _ => names_credential_on_a_line(name),
    };
    if !credential {
        return None;
    }
    let given = given.trim_start_matches([' ', '\t']);
    let from = text.len() - given.len();
    let row = &text[from..line_end.max(from)];
    if row.starts_with(REDACTED) {
        return None;
    }
    // In quotes of its own, through the one that closes them.
    let deep = row.len() - row.trim_start_matches('\\').len();
    if let Some(open) = row[deep..].chars().next().filter(|c| matches!(c, '"' | '\'' | '`')) {
        let start = deep + 1;
        let mut found = start;
        let end = loop {
            let Some(close) = row[found..].find(open).map(|close| found + close) else { break row.len() };
            let before = (row[start..close].len() - row[start..close].trim_end_matches('\\').len()).min(close - start);
            if before < deep || before % (2 * (deep + 1)) == deep {
                break close - before.min(deep);
            }
            found = close + 1;
        };
        return (!is_no_credential("password", &row[start..end])).then_some((from + start, from + end));
    }
    if row.starts_with(['[', '{']) {
        let end = past_brackets(bytes, from).unwrap_or_else(|| {
            *unclosed += 1;
            // Cut short after its first line, which says more follows, or a word
            // of a title (`token: [wip x`), which its column or its line ends.
            let first = row[1..].trim();
            if first.is_empty() || first.ends_with(',') || *unclosed > UNCLOSED { text.len() } else { from + row.find('\t').unwrap_or(row.len()) }
        });
        return Some((from, end));
    }
    // Its line's first name is given the rest of it, up to a tab, which stands
    // between two columns; any other, one word.
    let (first, escaped) = leads(bytes, line, at);
    let inside = quote.filter(|_| !quoted);
    let whole = header || (first && !quoted && !asked);
    let ends = |c: char, whole: bool| match c {
        '\t' => true,
        _ if tagged => c == '<',
        c if Some(c) == inside => true,
        '&' | '#' | '"' | '\'' | '<' | '>' if asked => true,
        ',' | '}' | ']' if quoted => true,
        c => c.is_whitespace() && !whole,
    };
    // A line in a text written in JSON or code ends where that says so, past
    // the tabs before what it is given.
    let row = if whole && escaped {
        let tabs = row.len() - row.trim_start_matches("\\t").len();
        &row[..tabs + escaped_line_end(&row[tabs..])]
    } else {
        row
    };
    let value = row[..row.find(|c| ends(c, whole)).unwrap_or(row.len())].trim_end();
    (!is_no_credential(name, value)).then_some((from, from + value.len()))
}

/// Whether the name at `at` is its line's first word, but for marks, colours
/// and `export`, and whether that line started at an escape (`\n`) in the one
/// that starts at `line`.
fn leads(bytes: &[u8], line: usize, at: usize) -> (bool, bool) {
    let near = line.max(at.saturating_sub(64));
    let escaped = bytes[near..at].windows(2).rposition(|two| matches!(two, [b'\\', b'n' | b'r'])).map(|end| near + end + 2);
    let Some(mut from) = escaped.or_else(|| (near == line).then_some(line)) else { return (false, false) };
    while from < at {
        from = match bytes[from] {
            b' ' | b'\t' | b'-' | b'+' | b'>' | b'<' | b'*' | b'#' => from + 1,
            0x1b | b'^' | b'\\' => match past_escape(bytes, from) {
                Some(end) => end,
                None => break,
            },
            _ => break,
        };
    }
    let lead = bytes.get(from..at).unwrap_or_default().trim_ascii();
    (matches!(lead, b"" | b"export" | b"set"), escaped.is_some())
}

/// Where a line written in a text of JSON or code ends in `row`: at an escaped
/// line's end or tab, or the quote that ends the text.
fn escaped_line_end(row: &str) -> usize {
    let bytes = row.as_bytes();
    let mut at = 0;
    while let Some(&c) = bytes.get(at) {
        match c {
            b'"' => return at,
            b'\\' if matches!(bytes.get(at + 1), Some(b'n' | b'r' | b't')) => return at,
            b'\\' if bytes.get(at + 1).is_some_and(u8::is_ascii) => at += 2,
            _ => at += 1,
        }
    }
    row.len()
}

/// A `tool_result`'s text: its string, or its text blocks joined.
fn result_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// An id the CLI minted, safe in a path.
fn path_safe(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// CLI-synthesized text that rides a user frame but is NOT conversation:
/// `<system-reminder>` context injections and the interruption marker the CLI
/// stamps into the transcript when a turn (or a subagent) is stopped.
///
/// On a TAGGED frame the distinction is load-bearing, not cosmetic. A tagged
/// user message means "the parent steered its subagent", which announces more
/// work and is therefore the one event allowed to resurrect a settled spawn
/// chip. The CLI emits `[Request interrupted by user]` on the child feed
/// immediately AFTER the subagent's `done{interrupted}` — read as a steer it
/// un-settled a chip that nothing would ever settle again, and the spinner ran
/// forever (2026-08-21: "orchestrator killed them but spinner doesn't stop").
/// It announces the opposite of more work.
///
/// Prefix-matched: the CLI ships at least two spellings of the marker
/// (`…by user]` and `…by user for tool use]`).
///
/// Also the CLI's image note, which rides a user frame after a tool result
/// that already carries the pixels: `[Image: source: <path>]` and
/// `[Image: original WxH, displayed at WxH. …]`. On a tagged frame it must
/// not read as a steer.
fn is_synthetic_user_text(text: &str) -> bool {
    let text = text.trim();
    if text.starts_with("<system-reminder>") || text.starts_with("[Request interrupted") {
        return true;
    }
    is_image_note(text)
}

/// The CLI's image note exactly: one line, `[Image: source: <path>]` (the
/// path may be followed by `, original WxH, displayed at WxH. …`), or
/// `[Image: original WxH, displayed at WxH. …]`. A steer that only starts
/// and ends like one (`[Image: original mockup attached]\nmatch it [urgent]`)
/// is not it.
fn is_image_note(text: &str) -> bool {
    if text.contains('\n') {
        return false;
    }
    let Some(rest) = text
        .strip_prefix("[Image: ")
        .and_then(|rest| rest.strip_suffix(']'))
    else {
        return false;
    };
    if let Some(path) = rest.strip_prefix("source: ") {
        return !path.trim().is_empty() && !path.contains(['[', ']']);
    }
    rest.strip_prefix("original ").is_some_and(sizes_note)
}

/// `WxH, displayed at WxH` and whatever the CLI says after it.
fn sizes_note(text: &str) -> bool {
    fn dimensions(text: &str) -> Option<&str> {
        let (width, rest) = text.split_once('x')?;
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        (!width.is_empty() && width.bytes().all(|b| b.is_ascii_digit()) && digits > 0)
            .then(|| &rest[digits..])
    }
    dimensions(text)
        .and_then(|rest| rest.strip_prefix(", displayed at "))
        .and_then(dimensions)
        .is_some_and(|rest| !rest.contains(['[', ']']))
}

/// Images kept from one tool result. Matches the chip preview cap.
const MAX_TOOL_RESULT_IMAGES: usize = 4;

fn is_base64_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=')
}

/// Copy `data` when it looks like base64 within the image size cap.
/// Whitespace is removed. Anything else is dropped before it is stored.
fn compact_base64(data: &str) -> Option<String> {
    let limit = zeron_proto::IMAGE_MAX_BYTES.div_ceil(3) * 4;
    let mut count = 0usize;
    for byte in data.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if !is_base64_byte(byte) {
            return None;
        }
        count += 1;
        if count > limit {
            return None;
        }
    }
    if count == 0 {
        return None;
    }
    if count == data.len() {
        return Some(data.to_owned());
    }
    Some(
        data.bytes()
            .filter(|byte| !byte.is_ascii_whitespace())
            .map(char::from)
            .collect(),
    )
}

fn push_tool_image(out: &mut Vec<zeron_proto::ToolResultImage>, name: &str, data: &str) {
    if out.len() >= MAX_TOOL_RESULT_IMAGES {
        return;
    }
    let Some(data_base64) = compact_base64(data) else {
        return;
    };
    out.push(zeron_proto::ToolResultImage {
        name: name.to_owned(),
        data_base64,
    });
}

/// Image blocks inside a tool result's `content` array.
fn images_in_content(content: Option<&Value>, name: &str) -> Vec<zeron_proto::ToolResultImage> {
    let mut out = Vec::new();
    let Some(blocks) = content.and_then(Value::as_array) else {
        return out;
    };
    for block in blocks {
        if out.len() >= MAX_TOOL_RESULT_IMAGES {
            break;
        }
        if block.get("type").and_then(Value::as_str) != Some("image") {
            continue;
        }
        if let Some(kind) = block.pointer("/source/type").and_then(Value::as_str)
            && kind != "base64"
        {
            continue;
        }
        let Some(data) = block
            .pointer("/source/data")
            .and_then(Value::as_str)
            .or_else(|| block.get("data").and_then(Value::as_str))
        else {
            continue;
        };
        push_tool_image(&mut out, name, data);
    }
    out
}

/// `toolUseResult` image, used only when the content blocks had none.
fn image_from_tool_use_result(
    value: Option<&Value>,
    name: &str,
) -> Option<zeron_proto::ToolResultImage> {
    let value = value?;
    if value.get("type").and_then(Value::as_str) != Some("image") {
        return None;
    }
    let data = value.pointer("/file/base64").and_then(Value::as_str)?;
    let data_base64 = compact_base64(data)?;
    Some(zeron_proto::ToolResultImage {
        name: name.to_owned(),
        data_base64,
    })
}

fn file_basename(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or("image.png")
}

/// What `--resume <id>` would find in Claude's native history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Transcript {
    /// A transcript with conversation in it.
    Conversation,
    /// A transcript read through to its end without a single user or
    /// assistant line. The CLI refuses to resume it ("No conversation
    /// found") and exits.
    Empty,
    /// The history could not be looked at, or holds no file for the session
    /// — the CLI may keep it under another config root (a wrapper setting
    /// its own `CLAUDE_CONFIG_DIR`): leave it to the CLI, whose "No
    /// conversation found" relaunches the run fresh when it truly is gone.
    Unknown,
}

/// A `/skill` typed as the prompt that runs in a fork (`context: fork`). No
/// tool call announces it: its `task_started` has no tool id, and the CLI
/// holds its transcript back, then replays it tagged `forked-command-<name>`
/// after its `task_notification`, "together and in order after the forked
/// skill finishes" (https://code.claude.com/docs/en/headless.md#follow-subagent-messages;
/// live-verified 2.1.310).
struct TypedFork {
    /// Its chip, `forked-command-<name>-<task>`: the CLI reuses its own id
    /// on every run of the command.
    chip: String,
    /// Its task id, which its notification carries.
    task: String,
    /// The prompt its tab opened with, until the replay echoes it.
    echo: Option<String>,
    /// What its notification said, kept for the turn's end.
    status: Option<DoneStatus>,
    /// Its session, whose history holds its transcript while it runs.
    session: String,
    /// Uuids of the records shown from that transcript.
    seen: std::collections::HashSet<String>,
    /// `None` until its replay begins, then whether the replay repeated a
    /// record `seen`.
    replayed: Option<bool>,
    /// A message of its named a model and was no answer of the fallback
    /// model a safety stop left the session on: a skill can name a model of
    /// its own, and a failed call is `<synthetic>`'s. Its completing then
    /// says nothing of the fallback model.
    off_fallback: bool,
}

/// Per-run normalization state.
///
/// `saw_init` dedupes `system:init` — the CLI re-emits it every time the model
/// is re-invoked WITHIN one session (a background-subagent wake turn, a
/// scheduled wakeup), not just at start (live-verified against 2.1.228: a
/// background subagent finishing produces a second init with the SAME session
/// id, then a second `result`). Downstream, `SessionStarted` is the fold's run
/// boundary (it resets accumulated parts), so one run ⇒ one `SessionStarted`;
/// the wake turn's own frames flow through and the engine's parked-session
/// resume turns them into the done→Working→done wake.
pub(crate) struct Normalizer {
    saw_init: bool,
    last_model: Option<String>,
    /// Background-agent ids (`task_started.task_id`) → the spawning Agent
    /// tool_use id. `SendMessage` steers address the AGENT id; this map
    /// re-keys them onto the spawn chip's feed (the wire never echoes the
    /// steer on the child feed — live-verified 2.1.228).
    agent_tasks: std::collections::HashMap<String, String>,
    /// Later tool calls that wake the same task → its original spawn.
    agent_tool_spawns: std::collections::HashMap<String, String>,
    /// Parent-feed `Skill` calls, tool_use id → input, until their task
    /// starts (a `context: fork` skill runs as a subagent under its Skill
    /// call's id, and its `task_started` re-decodes the chip as a spawn) or
    /// their result shows they ran inline.
    skill_calls: std::collections::HashMap<String, Value>,
    /// tool_use ids of Agent/Task spawn calls, recorded from their own
    /// assistant frames (plus `task_started`'s agent-task pairing). Gates
    /// `task_notification`: background SHELL tasks settle through the same
    /// subtype carrying their Bash call's id, and tagging that Done as
    /// subagent traffic stamped a spawn ref onto an ordinary Run chip —
    /// which then opened as an empty, never-created subagent doc (user
    /// report 2026-08-20).
    agent_spawn_tools: std::collections::HashSet<String>,
    /// tool_use id → file basename for Read/Write/Edit, so an image result
    /// can be labeled with the file the tool named. Removed when the result
    /// arrives.
    tool_paths: std::collections::HashMap<String, String>,
    /// Calls not yet answered whose results are kept, tool_use id → how
    /// ([`Answer`]).
    answers: std::collections::HashMap<String, Answer>,
    /// The typed fork of the turn under way (a turn runs one at most). Its
    /// replay feeds its chip only until the turn ends: a `forked-command-*`
    /// id after that stays the CLI's own, which no chip carries.
    typed_fork: Option<TypedFork>,
    /// Typed forks' transcripts are read off disk (see `fork_tail`) until a
    /// replay repeats none of the records read.
    fork_transcripts: bool,
    /// Rotates at each assistant-frame close and at each steer; SessionStarted
    /// carries the first value so folds can attribute deltas from the start.
    assistant_message_id: String,
    /// Last session id seen (init or result) — used for synthetic Dones.
    pub session_id: Option<String>,
    /// This turn already showed its failure as an `Error` part (an
    /// assistant-level error code, a blocking rate limit): the result's own
    /// wording of the same failure is not repeated.
    turn_error_shown: bool,
    /// What `turn_error_shown` showed when it was only an error code's
    /// generic wording (no words of the API's own): the result's richer
    /// wording of the failure still ends the turn.
    turn_error_generic: Option<String>,
    /// pill-router refused this turn's request for what it holds
    /// ([`zeron_proto::is_input_refused_error`]): that request was the
    /// session's history with the turn's prompt in it, so the session has
    /// the prompt, and a turn that ends errored says so
    /// ([`AgentEvent::PromptPersisted`]). Sent again, it would be there
    /// twice, its files with it.
    turn_input_refused: bool,
    /// This turn's API call stopped on a policy refusal, and its `Error` part
    /// said so: it ends errored, never as a silent, empty completion, and no
    /// later error of the turn takes the refusal's place. Only a real answer
    /// after it does ([`Normalizer::safety_stop_over`]).
    turn_refused: bool,
    /// A safety stop of this turn that nothing has answered since: Claude
    /// Code's retry or its fallback model still may.
    turn_safety_stop: Option<SafetyStop>,
    /// The safety stop that moved this process's session to a fallback model
    /// which has not answered yet. The CLI stays on that model and says
    /// nothing of the refusal again, so a later turn's "model not found" is
    /// still this stop's. A compaction, a typed fork's message by that model
    /// and a completed typed fork are answers of that model's too, though no
    /// parent `message_delta` says so. A local command's turn (`/context`,
    /// `/usage`, a failed `/compact`) completes on that model with no answer
    /// of its own, and leaves it.
    session_refusal_fallback: Option<SafetyStop>,
    /// The model this turn's `system:init` said it starts on, if one came.
    turn_init_model: Option<String>,
    /// The parent's last response was an answer and no other has begun: a
    /// `model_refusal_fallback` now is about a stop already got past (the
    /// API's own switch, said once its answer has streamed). The CLI's own
    /// switch is said within the refused response, ahead of the
    /// `message_delta` that says `refusal` (live-verified 2.1.355).
    answered: bool,
    /// Text was streamed since the last assistant frame: that frame's text
    /// is the model's reply, never a synthetic error's words.
    streamed_text: bool,
    /// The parent's request in flight has streamed words (text or
    /// thinking) that no `message_stop` closed: only then does an
    /// `api_retry` take anything back. A retry at a request's start (a 429,
    /// a 529 before any delta) leaves the previous request's answer alone.
    attempt_streamed: bool,
    /// This turn already said it is retrying the API.
    retry_noticed: bool,
    /// The CLI's retries in a row of a call refused a sign-in. A call
    /// that goes through, or another failure's retry, starts it again.
    sign_in_refusals: u32,
    /// The process reaches the model through a gateway with its own token
    /// (`ANTHROPIC_BASE_URL` + `ANTHROPIC_AUTH_TOKEN`), not Claude's sign-in
    /// (see [`GATEWAY_TOKEN_REFUSALS_LIMIT`]).
    gateway_auth: bool,
    /// A bare run (a title, or a host's system job): its calls' server-side
    /// failures are retried [`BARE_RETRY_LIMIT`] times at most.
    bare_run: bool,
    /// A bare run's retries in a row of a call that failed on the server
    /// side. A call that goes through, or another failure's retry, starts
    /// it again.
    bare_retries: u32,
    /// Why the process is to be retired, its turn ended as failed
    /// ([`Normalizer::take_retire_reason`]): its calls kept being refused a
    /// sign-in ([`SIGN_IN_REFUSALS`], [`SIGN_IN_REFUSED`]), or a bare run's
    /// call kept failing on the server side ([`BARE_RETRY_LIMIT`]).
    retire_reason: Option<String>,
}

impl Normalizer {
    pub fn new() -> Self {
        Self {
            saw_init: false,
            last_model: None,
            agent_tasks: std::collections::HashMap::new(),
            agent_tool_spawns: std::collections::HashMap::new(),
            skill_calls: std::collections::HashMap::new(),
            agent_spawn_tools: std::collections::HashSet::new(),
            tool_paths: std::collections::HashMap::new(),
            answers: std::collections::HashMap::new(),
            typed_fork: None,
            fork_transcripts: true,
            assistant_message_id: new_message_id(),
            session_id: None,
            turn_error_shown: false,
            turn_error_generic: None,
            turn_input_refused: false,
            turn_refused: false,
            turn_safety_stop: None,
            session_refusal_fallback: None,
            turn_init_model: None,
            answered: false,
            streamed_text: false,
            attempt_streamed: false,
            retry_noticed: false,
            sign_in_refusals: 0,
            gateway_auth: false,
            bare_run: false,
            bare_retries: 0,
            retire_reason: None,
        }
    }

    /// Marks a bare run (a title, or a host's system job): its calls that
    /// keep failing on the server side retire the process (see
    /// [`BARE_RETRY_LIMIT`]) instead of waiting out the CLI's backoff.
    pub(crate) fn set_bare_run(&mut self, bare_run: bool) {
        self.bare_run = bare_run;
    }

    /// The process reaches the model through a gateway with its own token,
    /// whose 401s a chat retries longer ([`GATEWAY_TOKEN_REFUSALS_LIMIT`]).
    pub(crate) fn set_gateway_auth(&mut self, enabled: bool) {
        self.gateway_auth = enabled;
    }

    /// Why the CLI's process is to be retired now, its turn failed in these
    /// words: its calls keep being refused a sign-in ([`SIGN_IN_REFUSED`]),
    /// or a bare run's call keeps failing on the server side. Asked once per
    /// frame; said once.
    pub(crate) fn take_retire_reason(&mut self) -> Option<String> {
        self.retire_reason.take()
    }

    /// The CLI took a model of ours (`set_model`): the session is off the
    /// fallback model a safety stop moved it to.
    pub(crate) fn model_changed(&mut self) {
        self.session_refusal_fallback = None;
    }

    /// [`after_safety_stop`] for a failure of the turn under way.
    fn after_safety_stop(&self, error: &str, of_fallback: bool) -> Option<String> {
        after_safety_stop(
            self.turn_safety_stop.as_ref(),
            self.session_refusal_fallback.as_ref(),
            error,
            of_fallback,
        )
    }

    /// The model answered: whatever safeguards stopped before is got past,
    /// and an error from here on is its own.
    ///
    /// That holds for a refusal the turn already told as its error too. The
    /// answer supersedes it, so `turn_refused` is cleared, and with it the
    /// `turn_error_*` it set: the turn can then complete, and a later,
    /// unrelated error is shown as itself, not dropped as said already.
    fn safety_stop_over(&mut self) {
        self.answered = true;
        self.turn_safety_stop = None;
        self.session_refusal_fallback = None;
        if std::mem::take(&mut self.turn_refused) {
            self.turn_error_shown = false;
            self.turn_error_generic = None;
        }
    }

    /// A turn starts on `model` (every `system:init` says so, not only the
    /// first). Any other than the fallback model a safety stop moved the
    /// session to (a typed `/model`) means the session is off it.
    fn turn_starts_on(&mut self, model: Option<String>) {
        if let Some(model) = &model {
            self.session_refusal_fallback
                .take_if(|stop| stop.fallback_model.is_some() && !stop.fell_back_to(model));
        }
        self.turn_init_model = model;
    }

    /// The turn completed: the session is off its safety stop if the
    /// fallback model answered. A typed fork's turn says so by the fork
    /// alone, whose frames are never the parent's: it completed, and nothing
    /// shows another model ran it. (Of two in one turn, which the CLI never
    /// runs, the last speaks. A message by the fallback model has cleared
    /// the stop before this: [`Normalizer::note_fork_model`].) Any other
    /// turn that began on that model with it still unanswered was a local
    /// command's. Asked before [`Normalizer::settle_typed_fork`] takes the
    /// fork.
    fn turn_completed(&mut self, still_on_fallback: bool) {
        let answered = match &self.typed_fork {
            Some(fork) => {
                fork.status.unwrap_or(DoneStatus::Completed) == DoneStatus::Completed
                    && !fork.off_fallback
            }
            None => !still_on_fallback,
        };
        if answered {
            self.session_refusal_fallback = None;
        }
    }

    /// A message of `parent`'s: when that is the typed fork and the fallback
    /// model the session is stuck on answered it, the session is off its
    /// safety stop there and then, as at a parent's `message_delta`: however
    /// the fork or its turn ends, that model is there.
    ///
    /// Only a record read off disk can say the answer was refused. The
    /// replay of the same record has a `null` `stop_reason` (live 2.1.310),
    /// so a refused reply that only the replay brings counts as an answer.
    fn note_fork_model(&mut self, parent: &str, f: &MessageFrame) {
        let Some(fallback) = self
            .session_refusal_fallback
            .as_ref()
            .filter(|stop| stop.fallback_model.is_some())
        else {
            return;
        };
        if let Some(fork) = self.typed_fork.as_mut().filter(|fork| fork.chip == parent)
            && let Some(model) = f.message.model.as_deref().filter(|m| !m.is_empty())
        {
            if fallback.fell_back_to(model)
                && f.error.is_none()
                && !f.is_api_error_message
                && !refused(f.message.stop_reason.as_deref())
            {
                self.session_refusal_fallback = None;
            } else {
                fork.off_fallback = true;
            }
        }
    }

    /// What the CLI says of a safety stop between the refused response and
    /// the turn's end. Nothing is shown yet: its retry or fallback may answer.
    fn note_safety_stop(&mut self, f: &SystemFrame) {
        // A subagent's or a side question's: the parent's model said nothing.
        if subagent_parent(f.parent_tool_use_id.as_deref()).is_some()
            || f.scope.as_deref() == Some("local")
        {
            return;
        }
        let notice = one_line(f.content.as_deref());
        match f.subtype.as_str() {
            "informational" => {
                let Some(notice) = notice else { return };
                if self.turn_safety_stop.is_none() && (self.answered || !safeguards_notice(&notice))
                {
                    return;
                }
                let stop = self.turn_safety_stop.get_or_insert_default();
                // The safeguards' own notice is what says why: another one
                // holds its place only until it comes.
                if stop
                    .notice
                    .as_deref()
                    .is_none_or(|known| safeguards_notice(&notice) && !safeguards_notice(known))
                {
                    stop.notice = Some(notice);
                }
            }
            "model_refusal_fallback" => {
                tracing::info!(
                    target: "zeron_harness::claude",
                    from = ?f.original_model,
                    to = ?f.fallback_model,
                    trigger = ?f.trigger,
                    scope = ?f.scope,
                    category = ?f.api_refusal_category,
                    answered = self.answered,
                    "Claude fell back to another model after a safety stop"
                );
                if self.answered {
                    return;
                }
                let stop = self.turn_safety_stop.get_or_insert_default();
                stop.learn(
                    f.api_refusal_category.as_deref(),
                    f.api_refusal_explanation.as_deref(),
                );
                stop.notice = notice.or(stop.notice.take());
                stop.fallback_model =
                    one_line(f.fallback_model.as_deref()).or(stop.fallback_model.take());
                if matches!(f.scope.as_deref(), None | Some("session")) {
                    self.session_refusal_fallback = Some(stop.clone());
                }
            }
            "model_refusal_no_fallback" => {
                if self.answered {
                    return;
                }
                let stop = self.turn_safety_stop.get_or_insert_default();
                stop.learn(
                    f.api_refusal_category.as_deref(),
                    f.api_refusal_explanation.as_deref(),
                );
                stop.notice = notice.or(stop.notice.take());
            }
            _ => {}
        }
    }

    /// Whether the process is to be retired for a refused sign-in.
    #[cfg(test)]
    pub(crate) fn take_sign_in_refused(&mut self) -> bool {
        self.take_retire_reason().as_deref() == Some(SIGN_IN_REFUSED)
    }

    /// Tool results on a user frame. A Bash call's carries its output tail
    /// and exit code, a tool server's the start of its answer ([`tool_result`]). Image bytes ride the result's content
    /// blocks (or `toolUseResult` when those blocks have none) and stay off
    /// the journal: only `image_payloads` carries them, and the engine strips
    /// that before publish.
    fn tool_result_events(
        &mut self,
        frame: &MessageFrame,
        clear_inline_skills: bool,
    ) -> Vec<AgentEvent> {
        let mut pending = Vec::new();
        for block in frame.message.blocks() {
            if block.kind != "tool_result" {
                continue;
            }
            if clear_inline_skills {
                self.skill_calls.remove(&block.tool_use_id);
            }
            let name = self
                .tool_paths
                .remove(&block.tool_use_id)
                .unwrap_or_else(|| "image.png".into());
            let images = images_in_content(Some(&block.content), &name);
            let event = tool_result(&block, &mut self.answers);
            pending.push((event, name, images));
        }
        if pending.len() == 1 && pending[0].2.is_empty() {
            let name = pending[0].1.clone();
            if let Some(image) = image_from_tool_use_result(frame.tool_use_result.as_ref(), &name) {
                pending[0].2.push(image);
            }
        }
        pending
            .into_iter()
            .map(|(mut event, _name, images)| {
                if let AgentEvent::ToolResult { image_payloads, .. } = &mut event {
                    *image_payloads = images;
                }
                event
            })
            .collect()
    }

    /// The CLI reported its session (`system:init`).
    pub fn started(&self) -> bool {
        self.saw_init
    }

    /// Restore only spawn identity from Claude's native history. The CLI
    /// does not replay task_started when --resume starts a new process.
    /// Session ids are global; search project directories rather than
    /// duplicating the CLI's cwd encoding (including long-path hashing).
    /// Long sessions' histories run to hundreds of MB: the scan runs off the
    /// runtime and only parses lines that can name a spawn or its agent.
    /// The same scan says whether there is a conversation to resume at all.
    pub async fn for_resume(config_root: &std::path::Path, session_id: &str) -> (Self, Transcript) {
        let config_root = config_root.to_owned();
        let session_id = session_id.to_owned();
        tokio::task::spawn_blocking(move || Self::restore_spawns(&config_root, &session_id))
            .await
            .unwrap_or_else(|_| (Self::new(), Transcript::Unknown))
    }

    fn restore_spawns(config_root: &std::path::Path, session_id: &str) -> (Self, Transcript) {
        use std::io::BufRead as _;
        let mut norm = Self::new();
        if session_id.is_empty()
            || !session_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return (norm, Transcript::Unknown);
        }
        let Ok(projects) = std::fs::read_dir(config_root.join("projects")) else {
            return (norm, Transcript::Unknown);
        };
        let Some(file) = projects.flatten().find_map(|project| {
            std::fs::File::open(project.path().join(format!("{session_id}.jsonl"))).ok()
        }) else {
            return (norm, Transcript::Unknown);
        };
        let mut transcript = Transcript::Empty;
        // Only a transcript read whole, every line understood, is Empty: a
        // read error or a line that might have been conversation leaves the
        // call to the CLI.
        let mut doubtful = false;
        let mut reader = std::io::BufReader::with_capacity(1 << 16, file);
        let mut line = Vec::new();
        loop {
            line.clear();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) => break,
                Err(_) => {
                    doubtful = true;
                    break;
                }
                Ok(_) => {}
            }
            // Torn lines and older/newer unknown shapes are harmless.
            let Ok(text) = std::str::from_utf8(&line) else {
                doubtful = true;
                continue;
            };
            // Most of a transcript is bookkeeping (queue operations, request
            // records, attachments); one user or assistant record is enough.
            if transcript == Transcript::Empty
                && (text.contains("\"type\":\"user\"") || text.contains("\"type\":\"assistant\""))
            {
                match serde_json::from_str::<Value>(text) {
                    Ok(record) => {
                        if matches!(
                            record.get("type").and_then(Value::as_str),
                            Some("user" | "assistant")
                        ) {
                            transcript = Transcript::Conversation;
                        }
                    }
                    Err(_) => doubtful = true,
                }
            }
            if !(text.contains("\"Agent\"")
                || text.contains("\"Task\"")
                || text.contains("agentId"))
            {
                continue;
            }
            let Ok(record) = serde_json::from_str::<Value>(text) else {
                continue;
            };
            // A subagent's own nested spawns are not chips on this chat.
            if record.get("isSidechain").and_then(Value::as_bool) == Some(true)
                || subagent_parent(record.get("parent_tool_use_id").and_then(Value::as_str))
                    .is_some()
            {
                continue;
            }
            let Some(blocks) = record.pointer("/message/content").and_then(Value::as_array) else {
                continue;
            };
            match record.get("type").and_then(Value::as_str) {
                Some("assistant") => {
                    for block in blocks {
                        if block.get("type").and_then(Value::as_str) == Some("tool_use")
                            && matches!(
                                block.get("name").and_then(Value::as_str),
                                Some("Agent" | "Task")
                            )
                            && let Some(id) = block
                                .get("id")
                                .and_then(Value::as_str)
                                .filter(|id| !id.is_empty())
                        {
                            norm.agent_spawn_tools.insert(id.to_owned());
                        }
                    }
                }
                Some("user") => {
                    if let Some(agent) = record
                        .pointer("/toolUseResult/agentId")
                        .and_then(Value::as_str)
                        .filter(|id| !id.is_empty())
                        && let Some(spawn) = blocks
                            .iter()
                            .filter(|b| {
                                b.get("type").and_then(Value::as_str) == Some("tool_result")
                            })
                            .filter_map(|b| b.get("tool_use_id").and_then(Value::as_str))
                            .find(|id| norm.agent_spawn_tools.contains(*id))
                    {
                        norm.agent_tasks
                            .entry(agent.to_owned())
                            .or_insert_with(|| spawn.to_owned());
                    }
                }
                _ => {}
            }
        }
        if doubtful && transcript == Transcript::Empty {
            transcript = Transcript::Unknown;
        }
        (norm, transcript)
    }

    /// Rotate the assistant message id for a steer boundary; returns
    /// (previous, next) for the `Steered` event.
    pub fn rotate_for_steer(&mut self) -> (String, String) {
        let prev = std::mem::replace(&mut self.assistant_message_id, new_message_id());
        (prev, self.assistant_message_id.clone())
    }

    /// The transcript a tagged frame feeds: the typed fork's chip, for any
    /// `forked-command-*` id while it runs (the name after the prefix "can
    /// differ from the one you typed"); the spawn a later call woke; else the
    /// id itself.
    fn route<'a>(&'a self, parent: &'a str) -> &'a str {
        match &self.typed_fork {
            Some(fork) if parent.starts_with("forked-command-") => &fork.chip,
            _ => self
                .agent_tool_spawns
                .get(parent)
                .map_or(parent, String::as_str),
        }
    }

    /// The turn is ending: its typed fork settles with the status its
    /// notification brought, else the turn's, once (a late notification
    /// finds no spawn). No tool result ever answers the chip, so it is
    /// resolved here too.
    pub(crate) fn settle_typed_fork(&mut self, turn: DoneStatus) -> Vec<AgentEvent> {
        let Some(fork) = self.typed_fork.take() else {
            return Vec::new();
        };
        self.agent_tasks.remove(&fork.task);
        self.agent_spawn_tools.remove(&fork.chip);
        // Nothing promises the replay reuses the file's uuids: when it
        // repeated none, every record showed twice, so this run's later
        // forks wait for their replay.
        if !fork.seen.is_empty() && fork.replayed == Some(false) {
            tracing::warn!(
                target: "zeron_harness::claude",
                chip = %fork.chip,
                "the typed fork's replay repeated no record read off disk; no longer reading forks' transcripts"
            );
            self.fork_transcripts = false;
        }
        let status = fork.status.unwrap_or(turn);
        vec![
            tag(
                &fork.chip,
                AgentEvent::Done {
                    status,
                    result: None,
                    error: None,
                    session_id: None,
                },
            ),
            empty_tool_result(&fork.chip, status == DoneStatus::Errored),
        ]
    }

    /// The typed fork whose transcript the driver reads off disk, as
    /// `(chip, session, task)`, until its replay begins.
    pub(crate) fn fork_to_follow(&self) -> Option<(&str, &str, &str)> {
        self.typed_fork
            .as_ref()
            .filter(|fork| {
                self.fork_transcripts
                    && fork.replayed.is_none()
                    && path_safe(&fork.session)
                    && path_safe(&fork.task)
            })
            .map(|fork| {
                (
                    fork.chip.as_str(),
                    fork.session.as_str(),
                    fork.task.as_str(),
                )
            })
    }

    /// One record of the typed fork's transcript on disk: its messages and
    /// tool results, as its replay shows them. Its prompt (the tab opened
    /// with it) and the bookkeeping around them (attachments, API request
    /// records) are not conversation. Once the replay has begun, it brings
    /// the rest.
    pub(crate) fn fork_record(&mut self, record: Value) -> Vec<AgentEvent> {
        let Some(chip) = self
            .typed_fork
            .as_ref()
            .filter(|fork| fork.replayed.is_none())
            .map(|fork| fork.chip.clone())
        else {
            return Vec::new();
        };
        let assistant = match record.get("type").and_then(Value::as_str) {
            Some("assistant") => true,
            Some("user") => false,
            _ => return Vec::new(),
        };
        let Ok(f) = serde_json::from_value::<MessageFrame>(record) else {
            return Vec::new();
        };
        let events = if assistant {
            self.note_fork_model(&chip, &f);
            note_answers(&f, true, &mut self.answers);
            subagent_message(&mut self.tool_paths, &chip, &f)
        } else {
            // Disk replay shows tool results only, the same as before. Image
            // bytes on those results are kept; a scale note is not a message.
            self.tool_result_events(&f, false)
                .into_iter()
                .map(|event| tag(&chip, event))
                .collect()
        };
        if !events.is_empty()
            && let Some(uuid) = f.uuid
            && let Some(fork) = self.typed_fork.as_mut()
        {
            fork.seen.insert(uuid);
        }
        events
    }

    /// A frame of the typed fork's replay, which brings the rest of its
    /// transcript. A record already read off disk shows nothing: the replay
    /// repeats each one under its uuid (live-verified 2.1.310).
    fn fork_repeat(&mut self, parent: &str, uuid: Option<&str>) -> bool {
        let Some(fork) = self.typed_fork.as_mut().filter(|fork| fork.chip == parent) else {
            return false;
        };
        let repeat = uuid.is_some_and(|uuid| fork.seen.contains(uuid));
        fork.replayed = Some(fork.replayed == Some(true) || repeat);
        repeat
    }

    /// Normalize one stdout frame into 0+ unified events. `interrupted` folds
    /// a post-interrupt `result` into `Done { status: Interrupted }`.
    pub fn normalize(&mut self, frame: Frame, interrupted: bool) -> Vec<AgentEvent> {
        // Refusals count in a row only: a call that went through (the
        // model's output, a turn's end) starts the count again. What a
        // background task reports between them (its progress, the roster)
        // does not: it says nothing of the sign-in. A bare run's server-side
        // retries count the same way.
        if matches!(
            &frame,
            Frame::StreamEvent(_) | Frame::Assistant(_) | Frame::Result(_)
        ) {
            self.sign_in_refusals = 0;
            self.bare_retries = 0;
        }
        match frame {
            Frame::System(f) => {
                // A background subagent's completion arrives as an UNTAGGED
                // `task_notification` carrying the spawning tool's id — the
                // wire's only terminal signal for it (live-verified 2.1.228:
                // no tagged frame follows; the subagent's stream just stops).
                // Surface it as the subagent's tagged Done so the chip flips
                // done/failed and the transcript freezes.
                if f.subtype == "task_notification" {
                    // A resumed task's notification may carry SendMessage's
                    // id, or omit the tool id entirely. Its task id is stable.
                    let parent = f
                        .task_id
                        .as_deref()
                        .and_then(|task| self.agent_tasks.get(task).map(String::as_str))
                        .or_else(|| f.tool_use_id.as_deref().filter(|t| !t.is_empty()));
                    let Some(parent) = parent else {
                        return Vec::new();
                    };
                    // Only a KNOWN spawn settles as a subagent. Background
                    // SHELL tasks (`Bash` with `run_in_background`) settle
                    // through this same subtype carrying the Bash call's id —
                    // tagging that Done would bind a subagent ref onto an
                    // ordinary Run chip. Spawn ids are learned from live
                    // calls/task starts or restored from the native history.
                    if !self.agent_spawn_tools.contains(parent) {
                        return Vec::new();
                    }
                    let status = match f.status.as_deref().unwrap_or("") {
                        "completed" | "complete" | "succeeded" | "success" => DoneStatus::Completed,
                        "failed" | "errored" | "error" => DoneStatus::Errored,
                        "killed" | "cancelled" | "canceled" | "stopped" | "interrupted" => {
                            DoneStatus::Interrupted
                        }
                        // Non-terminal notification shapes: nothing to close.
                        _ => return Vec::new(),
                    };
                    // A typed fork's transcript is still to come: settled
                    // now, its tab would drop the replay as stragglers.
                    if let Some(fork) = self.typed_fork.as_mut().filter(|fork| fork.chip == parent)
                    {
                        fork.status = Some(status);
                        return Vec::new();
                    }
                    return vec![tag(
                        parent,
                        AgentEvent::Done {
                            status,
                            result: None,
                            error: None,
                            session_id: None,
                        },
                    )];
                }
                // An AGENT task starting (subagent_type present — subagent-
                // owned shell tasks carry the same subtype without it):
                // record agentId → spawn id for SendMessage steer re-keying.
                if f.subtype == "task_started"
                    && f.subagent_type.is_some()
                    && let (Some(task), Some(tool)) = (
                        f.task_id.as_deref().filter(|t| !t.is_empty()),
                        f.tool_use_id.as_deref().filter(|t| !t.is_empty()),
                    )
                {
                    let spawn = self
                        .agent_tasks
                        .entry(task.to_owned())
                        .or_insert_with(|| tool.to_owned());
                    self.agent_spawn_tools.insert(spawn.clone());
                    self.agent_tool_spawns
                        .insert(tool.to_owned(), spawn.clone());
                    // A `context: fork` skill runs as a subagent under its
                    // Skill call's id, and this start precedes all of its
                    // traffic (live-verified 2.1.310). Re-decoded as a spawn,
                    // the chip gives that traffic a card and a tab to feed.
                    return self
                        .skill_calls
                        .remove(tool)
                        .map(|input| AgentEvent::ToolCall {
                            id: tool.to_owned(),
                            call: forked_skill_call(input),
                        })
                        .into_iter()
                        .collect();
                }
                // A `/skill` typed as the prompt starts its fork with no tool
                // id, named after the command (see [`TypedFork`]). Its chip,
                // opened with the skill's prompt, gives the fork a row and a
                // tab while the CLI holds its transcript back.
                if f.subtype == "task_started"
                    && f.subagent_type.is_some()
                    && f.tool_use_id.as_deref().is_none_or(str::is_empty)
                    && let Some(task) = f.task_id.as_deref().filter(|t| !t.is_empty())
                    && let Some(name) = f
                        .description
                        .as_deref()
                        .and_then(|d| d.split_whitespace().next())
                        .and_then(|command| command.strip_prefix('/'))
                        .filter(|name| !name.is_empty())
                {
                    // A turn runs one at most. Should another start before
                    // the first settled, the first ends here, not run on as
                    // a chip nothing settles.
                    let mut out = self.settle_typed_fork(DoneStatus::Interrupted);
                    let chip = format!("forked-command-{name}-{task}");
                    self.agent_tasks.insert(task.to_owned(), chip.clone());
                    self.agent_spawn_tools.insert(chip.clone());
                    let prompt = f
                        .prompt
                        .as_ref()
                        .and_then(Value::as_str)
                        .filter(|p| !p.trim().is_empty());
                    out.push(AgentEvent::ToolCall {
                        id: chip.clone(),
                        call: forked_skill_call(serde_json::json!({ "skill": name })),
                    });
                    out.extend(prompt.map(|text| {
                        tag(
                            &chip,
                            AgentEvent::UserMessage {
                                text: text.to_owned(),
                            },
                        )
                    }));
                    self.typed_fork = Some(TypedFork {
                        chip,
                        task: task.to_owned(),
                        echo: prompt.map(str::to_owned),
                        status: None,
                        session: f.session_id.clone(),
                        seen: std::collections::HashSet::new(),
                        replayed: None,
                        off_fallback: false,
                    });
                    return out;
                }
                // The CLI retrying a failed API call waits between attempts
                // with nothing on the wire: keep the turn visibly alive, and
                // once the retries add up, say why it is slow — once.
                if f.subtype == "api_retry" {
                    let attempt = f.attempt.unwrap_or(1);
                    tracing::info!(
                        target: "zeron_harness::claude",
                        attempt,
                        max = ?f.max_retries,
                        status = ?f.error_status,
                        delay_ms = ?f.retry_delay_ms,
                        "Claude API retry"
                    );
                    // The request is sent again whole: what it streamed so
                    // far is not the reply (a cut stream's `PARTIAL-TRUNC`
                    // would read glued to the retried answer). Before any
                    // "still retrying" notice below, so it stays shown. A
                    // subagent's own retry rewinds only its transcript.
                    let reset = match subagent_parent(f.parent_tool_use_id.as_deref()) {
                        Some(parent) => Some(tag(self.route(parent), AgentEvent::AttemptReset)),
                        // Only an attempt that streamed something has
                        // anything to take back. (Left as it is: a request
                        // that carries on a finished one in the same turn,
                        // a Stop hook's, cut mid-stream, takes the finished
                        // one's words too, as they share one text part.)
                        _ if std::mem::take(&mut self.attempt_streamed) => {
                            // Nothing of the abandoned attempt is the reply.
                            self.streamed_text = false;
                            Some(AgentEvent::AttemptReset)
                        }
                        _ => None,
                    };
                    let mut out = vec![AgentEvent::ReasoningDelta {
                        text: String::new(),
                    }];
                    out.extend(reset);
                    // The parent's own call: a turn retired on it after a
                    // safety stop ends with the stop, which a fresh process
                    // would only meet again.
                    let own_call = subagent_parent(f.parent_tool_use_id.as_deref()).is_none();
                    // A call refused a sign-in: past the CLI's own renewal
                    // (its first retry), the process holds a token that is
                    // dead, and waiting out its backoff only stalls the
                    // turn. Every other failure retries as the CLI sees fit.
                    // A 401; a 403 the CLI calls `authentication_failed` (a
                    // revoked OAuth sign-in, the only 403 it retries,
                    // 2.1.319); or `authentication_failed` with no status.
                    // Any other 403 is a permission, not a sign-in.
                    let error = f.error.as_ref().and_then(Value::as_str);
                    let auth_failed = error == Some("authentication_failed");
                    let refused = match f.error_status {
                        Some(401) => true,
                        Some(403) | None => auth_failed,
                        Some(_) => false,
                    };
                    if !refused {
                        self.sign_in_refusals = 0;
                    } else {
                        self.bare_retries = 0;
                        // Counted per call: a call's first retry (attempt 1)
                        // starts the count, so refusals of different calls
                        // never add up. With no attempt said, in a row.
                        self.sign_in_refusals = match f.attempt {
                            Some(0 | 1) => 1,
                            _ => self.sign_in_refusals + 1,
                        };
                        // A chat's 401 through the gateway is its token
                        // racing its turn: retried longer, and never a
                        // Claude sign-in. A bare run's backoff outlasts its
                        // caller either way.
                        let gateway_token =
                            self.gateway_auth && !self.bare_run && f.error_status == Some(401);
                        let (limit, reason) = if gateway_token {
                            (GATEWAY_TOKEN_REFUSALS_LIMIT, GATEWAY_TOKEN_REFUSED)
                        } else {
                            (SIGN_IN_REFUSALS, SIGN_IN_REFUSED)
                        };
                        if self.sign_in_refusals >= limit {
                            tracing::warn!(
                                target: "zeron_harness::claude",
                                attempt,
                                refusals = self.sign_in_refusals,
                                gateway = gateway_token,
                                "Claude API refused the sign-in again: retiring the process"
                            );
                            let stopped = own_call
                                .then(|| self.after_safety_stop(reason, false))
                                .flatten();
                            self.retire_reason = Some(stopped.unwrap_or_else(|| reason.to_owned()));
                        }
                        return out;
                    }
                    // A bare run's call failing on the server side: past one
                    // quick retry, the CLI's backoff outlasts whoever waits
                    // on the answer. The process is retired and the run
                    // fails now; a chat retries as the CLI sees fit.
                    if self.bare_run {
                        let transient = matches!(
                            f.error_status,
                            None | Some(408 | 429 | 500..=599)
                        ) || matches!(
                            error,
                            Some("server_error" | "overloaded" | "overloaded_error" | "rate_limit")
                        );
                        if !transient {
                            self.bare_retries = 0;
                        } else {
                            // Counted per call, like refusals.
                            self.bare_retries = match f.attempt {
                                Some(0 | 1) => 1,
                                _ => self.bare_retries + 1,
                            };
                            if self.bare_retries >= BARE_RETRY_LIMIT {
                                tracing::warn!(
                                    target: "zeron_harness::claude",
                                    attempt,
                                    retries = self.bare_retries,
                                    status = ?f.error_status,
                                    "Claude API retry limit reached on bare run: retiring the process"
                                );
                                let why = retry_why(f.error_status, error);
                                let reason = format!(
                                    "The Claude API {why} — aborted after repeated retries."
                                );
                                let stopped = own_call
                                    .then(|| self.after_safety_stop(&reason, false))
                                    .flatten();
                                self.retire_reason = Some(stopped.unwrap_or(reason));
                                return out;
                            }
                        }
                    }
                    // Said at the third attempt, or at the second where the
                    // CLI waits long before it (a server's `retry-after`):
                    // a turn waiting that long says why at once.
                    let long_wait = f.retry_delay_ms.is_some_and(|ms| ms >= LONG_RETRY_DELAY_MS);
                    if (attempt >= 3 || (attempt >= 2 && long_wait))
                        && !self.retry_noticed
                        && !self.turn_refused
                    {
                        self.retry_noticed = true;
                        let why = retry_why(f.error_status, error);
                        let of = f
                            .max_retries
                            .map(|m| format!(" of {m}"))
                            .unwrap_or_default();
                        out.push(AgentEvent::Error {
                            message: format!(
                                "The Claude API {why} — still retrying (attempt {attempt}{of})."
                            ),
                        });
                    }
                    return out;
                }
                // Compaction runs a whole model call with nothing streamed.
                if f.subtype == "status" && f.status.as_deref() == Some("compacting") {
                    return vec![AgentEvent::ReasoningDelta {
                        text: String::new(),
                    }];
                }
                // The context was compacted: said as such, with what it
                // held before and after and what set it off, and the new
                // occupancy reported now rather than at the next assistant
                // frame.
                if f.subtype == "compact_boundary" {
                    let meta = f.compact_metadata.as_ref();
                    let number = |key: &str| meta.and_then(|m| m.get(key)).and_then(Value::as_u64);
                    let after_tokens = number("post_tokens");
                    let trigger = meta
                        .and_then(|m| m.get("trigger"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|trigger| !trigger.is_empty())
                        .map(str::to_owned);
                    let compacted = AgentEvent::Compacted {
                        before_tokens: number("pre_tokens"),
                        after_tokens,
                        trigger,
                    };
                    // A subagent's own compaction is its transcript's: never
                    // the parent's, nor the parent's occupancy.
                    if let Some(parent) = subagent_parent(f.parent_tool_use_id.as_deref()) {
                        return vec![tag(self.route(parent), compacted)];
                    }
                    // The session's model wrote the summary: the fallback a
                    // safety stop left it on is there. Not `answered`: a
                    // compaction amid the turn is no answer to its request,
                    // which the safeguards may stop yet.
                    self.session_refusal_fallback = None;
                    let mut out = vec![compacted];
                    if let Some(tokens) = after_tokens {
                        out.push(AgentEvent::ContextUsage {
                            tokens: Some(tokens),
                            window: None,
                        });
                    }
                    return out;
                }
                if matches!(
                    f.subtype.as_str(),
                    "informational" | "model_refusal_fallback" | "model_refusal_no_fallback"
                ) {
                    self.note_safety_stop(&f);
                    return Vec::new();
                }
                if f.subtype != "init" {
                    return Vec::new();
                }
                self.turn_starts_on(one_line(Some(&f.model)));
                if self.saw_init {
                    return Vec::new();
                }
                self.saw_init = true;
                self.session_id = Some(f.session_id.clone());
                vec![AgentEvent::SessionStarted {
                    harness: HarnessId::ClaudeCode,
                    model: f.model,
                    tools: f.tools,
                    cwd: f.cwd,
                    session_id: f.session_id,
                    assistant_message_id: self.assistant_message_id.clone(),
                }]
            }

            // Frames with `parent_tool_use_id` set belong to a SUBAGENT's
            // nested transcript: a background subagent runs concurrently with
            // the parent's own stream, so folding them into the parent feed
            // would split a contiguous text block around phantom tool calls
            // (and a subagent's message boundaries must never rotate the
            // parent's assistant message id). They are wrapped in
            // `AgentEvent::Subagent` instead — the engine routes them to the
            // subagent's own doc.
            Frame::StreamEvent(f) => {
                let parent = subagent_parent(f.parent_tool_use_id.as_deref());
                // A parent request opening, or closing whole: nothing
                // streamed is in flight to take back.
                if parent.is_none()
                    && matches!(f.event.kind.as_str(), "message_start" | "message_stop")
                {
                    self.attempt_streamed = false;
                }
                if parent.is_none() && f.event.kind == "message_start" {
                    self.answered = false;
                }
                // How the parent's response stopped. A refusal is no error
                // yet: the CLI asks again, or falls back, within the turn.
                if parent.is_none() && f.event.kind == "message_delta" {
                    let delta = &f.event.delta;
                    match delta.stop_reason.as_deref() {
                        None | Some("") => {}
                        reason if refused(reason) => {
                            self.answered = false;
                            let stop = self.turn_safety_stop.get_or_insert_default();
                            if let Some(details) = &delta.stop_details {
                                stop.learn(
                                    details.category.as_deref(),
                                    details.explanation.as_deref(),
                                );
                            }
                        }
                        Some(_) => self.safety_stop_over(),
                    }
                }
                if f.event.kind != "content_block_delta" {
                    return Vec::new();
                }
                if let Some(parent) = parent {
                    let parent = self.route(parent);
                    return match f.event.delta.kind.as_str() {
                        "text_delta" => vec![tag(
                            parent,
                            AgentEvent::TextDelta {
                                text: f.event.delta.text,
                            },
                        )],
                        "thinking_delta" if !f.event.delta.thinking.is_empty() => vec![tag(
                            parent,
                            AgentEvent::ReasoningDelta {
                                text: f.event.delta.thinking,
                            },
                        )],
                        // Subagent liveness heartbeats have no consumer; the
                        // parent turn is already done (eager-done policy).
                        _ => Vec::new(),
                    };
                }
                match f.event.delta.kind.as_str() {
                    "text_delta" => {
                        self.streamed_text |= !f.event.delta.text.trim().is_empty();
                        self.attempt_streamed |= !f.event.delta.text.is_empty();
                        vec![AgentEvent::TextDelta {
                            text: f.event.delta.text,
                        }]
                    }
                    "thinking_delta" => {
                        self.attempt_streamed |= !f.event.delta.thinking.is_empty();
                        vec![AgentEvent::ReasoningDelta {
                            text: f.event.delta.thinking,
                        }]
                    }
                    // A big tool input (a 90-line Write) streams as a long run
                    // of input_json_delta frames with nothing else — minutes of
                    // apparent silence that reads as a stalled run. Surface
                    // them as empty reasoning deltas: the engine treats those
                    // as pure liveness heartbeats (never journaled/rendered).
                    "input_json_delta" => vec![AgentEvent::ReasoningDelta {
                        text: String::new(),
                    }],
                    _ => Vec::new(),
                }
            }

            Frame::Assistant(f) => {
                if let Some(parent) = subagent_parent(f.parent_tool_use_id.as_deref()) {
                    let parent = &self.route(parent).to_owned();
                    if self.fork_repeat(parent, f.uuid.as_deref()) {
                        return Vec::new();
                    }
                    // Past a repeat, whose results are repeats too: nothing
                    // would let go of what was noted for them.
                    note_answers(&f, true, &mut self.answers);
                    self.note_fork_model(parent, &f);
                    return subagent_message(&mut self.tool_paths, parent, &f);
                }
                note_answers(&f, false, &mut self.answers);
                // Record spawn tool ids up front: `task_notification` keys on
                // them; a task may finish before a `task_started` arrives. A
                // Skill call waits for its task start: only a forked skill
                // gets one.
                for b in f.message.blocks() {
                    if b.kind != "tool_use" {
                        continue;
                    }
                    match b.name.as_str() {
                        "Agent" | "Task" => {
                            self.agent_spawn_tools.insert(b.id.clone());
                        }
                        "Skill" => {
                            self.skill_calls.insert(b.id.clone(), b.input.clone());
                        }
                        _ => {}
                    }
                }
                let mut out: Vec<AgentEvent> = f
                    .message
                    .blocks()
                    .filter(|b: &ContentBlock| b.kind == "tool_use")
                    .flat_map(|b| {
                        let decoded = decode_tool_use(&b.name, &b.input);
                        remember_tool_file(&mut self.tool_paths, &b.id, &decoded);
                        let call = AgentEvent::ToolCall {
                            id: b.id.clone(),
                            call: decoded,
                        };
                        // A spawn's `prompt` is the subagent's opening user
                        // message — the wire never echoes it on the child
                        // feed (child user frames carry tool results and
                        // steers only), so seed it here and the subagent
                        // transcript starts the way every chat does.
                        let opening = matches!(b.name.as_str(), "Agent" | "Task")
                            .then(|| b.input.get("prompt"))
                            .flatten()
                            .and_then(Value::as_str)
                            .filter(|p| !p.trim().is_empty())
                            .map(|prompt| {
                                tag(
                                    &b.id,
                                    AgentEvent::UserMessage {
                                        text: prompt.to_owned(),
                                    },
                                )
                            });
                        // A SendMessage steer never echoes on the child feed
                        // (live-verified) — surface it from the parent's own
                        // call, re-keyed onto the spawn it addresses.
                        let steer = (b.name == "SendMessage")
                            .then(|| {
                                let to = ["to", "recipient"]
                                    .iter()
                                    .find_map(|k| b.input.get(*k))
                                    .and_then(Value::as_str)?;
                                let spawn = self.agent_tasks.get(to)?;
                                let text = ["message", "content"]
                                    .iter()
                                    .find_map(|k| b.input.get(*k))
                                    .and_then(Value::as_str)
                                    .filter(|m| !m.trim().is_empty())?;
                                Some(tag(
                                    spawn,
                                    AgentEvent::UserMessage {
                                        text: text.to_owned(),
                                    },
                                ))
                            })
                            .flatten();
                        std::iter::once(call).chain(opening).chain(steer)
                    })
                    .collect();
                self.last_model = f.message.model.clone().or(self.last_model.take());
                if let Some(usage) = &f.message.usage {
                    let fields = [
                        "input_tokens",
                        "cache_read_input_tokens",
                        "cache_creation_input_tokens",
                    ];
                    if fields
                        .iter()
                        .any(|key| usage.get(*key).and_then(Value::as_u64).is_some())
                    {
                        let tokens = fields
                            .iter()
                            .filter_map(|key| usage.get(*key).and_then(Value::as_u64))
                            .fold(0u64, u64::saturating_add);
                        out.push(AgentEvent::ContextUsage {
                            tokens: Some(tokens),
                            window: None,
                        });
                    }
                }
                // A failed turn (usage limit, billing, auth, overloaded, …)
                // carries a terse `error` code here — often with empty content
                // and no `result` error — so surface it visibly.
                //
                // A synthetic API-error message carries the failed call's own
                // words ("API Error: 502 upstream returned an empty
                // completion …"); they are what the part says. A `<synthetic>`
                // message is the CLI's own whatever streamed before it (a
                // stream cut mid-block, then retried); any other message's
                // text, once streamed, was the model's reply, never them.
                let streamed = std::mem::take(&mut self.streamed_text);
                let detail = (synthetic(&f) || !streamed)
                    .then(|| message_error_detail(&f))
                    .flatten();
                let policy_refusal = refused(f.message.stop_reason.as_deref());
                // An answer that came whole, with no stream event to say so.
                if !policy_refusal
                    && !synthetic(&f)
                    && f.error.is_none()
                    && !f.is_api_error_message
                    && f.message
                        .stop_reason
                        .as_deref()
                        .is_some_and(|reason| !reason.is_empty())
                {
                    self.safety_stop_over();
                }
                // The turn's failure, and whether it is only an error code's
                // generic wording. (An aborted request's notice is the cancel
                // echoed, see `ABORTED_REQUEST`: no error part.)
                let failure = if policy_refusal || aborted_request(&f) {
                    None
                } else if let Some(code) = &f.error {
                    let (message, detailed) = assistant_error_message(code, detail.clone());
                    Some((message, !detailed))
                } else if f.is_api_error_message {
                    // An API error the CLI said with no code
                    // (`isApiErrorMessage`, a gateway's 503 its SDK gave up
                    // on): its words are the error, never dropped.
                    detail.clone().map(|message| (message, false))
                } else {
                    None
                };
                if policy_refusal {
                    // A policy refusal, before any error code (2.1.319 sends
                    // its notice with `invalid_request`): plain words, then
                    // the CLI's own notice where it gave one.
                    self.answered = false;
                    let stop = self.turn_safety_stop.get_or_insert_default();
                    stop.notice = one_line(detail.as_deref()).or(stop.notice.take());
                    self.turn_error_shown = true;
                    self.turn_error_generic = None;
                    out.push(AgentEvent::Error {
                        message: refusal_message(detail),
                    });
                    self.turn_refused = true;
                } else if let Some((message, generic)) = failure {
                    self.turn_input_refused |= zeron_proto::is_input_refused_error(&message);
                    if self.turn_refused {
                        // The refusal is this turn's error already: the last
                        // one said is what the thread keeps.
                        tracing::debug!(
                            target: "zeron_harness::claude",
                            "error after a policy refusal (not surfaced): {message}"
                        );
                    } else {
                        let missing = f.error.as_deref() == Some("model_not_found");
                        let stopped = self.after_safety_stop(&message, missing);
                        self.turn_error_shown = true;
                        self.turn_error_generic =
                            (generic && stopped.is_none()).then(|| message.clone());
                        self.turn_refused = stopped.is_some();
                        out.push(AgentEvent::Error {
                            message: stopped.unwrap_or(message),
                        });
                    }
                }
                // The enclosing assistant frame closes the streamed message
                // item; rotate so post-boundary deltas get a fresh id.
                let (prev, _next) = self.rotate_for_steer();
                out.push(AgentEvent::AssistantMessageCompleted {
                    assistant_message_id: prev,
                });
                out
            }

            Frame::User(f) => {
                if let Some(parent) = subagent_parent(f.parent_tool_use_id.as_deref()) {
                    let parent = &self.route(parent).to_owned();
                    if self.fork_repeat(parent, f.uuid.as_deref()) {
                        return Vec::new();
                    }
                    // A subagent's tool results echo on the main channel too;
                    // they belong to its transcript, attributed like its calls.
                    let mut out = self
                        .tool_result_events(&f, false)
                        .into_iter()
                        .map(|event| tag(parent, event))
                        .collect::<Vec<_>>();
                    // A meta frame's text is bookkeeping (the image scale note
                    // is one). It must not read as a steer.
                    if f.is_meta {
                        return out;
                    }
                    // A tagged user frame's TEXT blocks are the parent
                    // steering its subagent (SendMessage-style follow-ups —
                    // tool results ride their own blocks, filtered above).
                    // Synthetic harness injections are not conversation, and
                    // must not read as a steer — see [`is_synthetic_user_text`].
                    // Nor is a typed fork's replay of the prompt its tab
                    // opened with, dropped once.
                    let mut echo = self
                        .typed_fork
                        .as_mut()
                        .filter(|fork| fork.chip == *parent)
                        .map(|fork| &mut fork.echo);
                    out.extend(
                        f.message
                            .blocks()
                            .filter(|b: &ContentBlock| {
                                b.kind == "text"
                                    && !b.text.trim().is_empty()
                                    && !is_synthetic_user_text(&b.text)
                                    && echo
                                        .as_mut()
                                        .and_then(|echo| {
                                            echo.take_if(|p| p.trim() == b.text.trim())
                                        })
                                        .is_none()
                            })
                            .map(|b| tag(parent, AgentEvent::UserMessage { text: b.text })),
                    );
                    return out;
                }
                // A skill whose result came back without a task start ran
                // inline: it never forks now. `tool_result_events` drops that
                // pending skill when asked.
                self.tool_result_events(&f, true)
            }

            // A claude.ai plan window was hit. A hard `rejected` blocks the
            // turn — make it visible; allowed/allowed_warning stay quiet, and
            // so does a reject the account's overage carries past.
            Frame::RateLimit(f) => {
                if !f.rate_limit_info.blocks() {
                    return Vec::new();
                }
                let window =
                    rate_window_label(f.rate_limit_info.rate_limit_type.as_deref().unwrap_or(""));
                self.turn_error_shown = true;
                self.turn_error_generic = None;
                if self.turn_refused {
                    return Vec::new();
                }
                let message = format!(
                    "Claude {window} limit reached — the turn was blocked. Try again after it resets."
                );
                let stopped = self.after_safety_stop(&message, false);
                self.turn_refused = stopped.is_some();
                vec![AgentEvent::Error {
                    message: stopped.unwrap_or(message),
                }]
            }

            Frame::Result(f) => {
                let error_shown = std::mem::take(&mut self.turn_error_shown);
                let error_generic = std::mem::take(&mut self.turn_error_generic);
                let input_refused = std::mem::take(&mut self.turn_input_refused);
                let refusal_shown = std::mem::take(&mut self.turn_refused);
                let policy_refusal = refusal_shown || refused(f.stop_reason.as_deref());
                let safety_stop = self.turn_safety_stop.take();
                let session_stop = self.session_refusal_fallback.clone();
                // The turn began on the fallback model the session is stuck
                // on, still unanswered: a parent's `message_delta` or
                // `compact_boundary`, or a typed fork's message by that model,
                // would have cleared the stop by now. So a turn that ends
                // well here was a local command's, and the next failure is
                // the stop's yet, unless a typed fork completed in it (see
                // [`Normalizer::turn_completed`]).
                let still_on_fallback = self.turn_init_model.take().is_some_and(|model| {
                    session_stop
                        .as_ref()
                        .is_some_and(|stop| stop.fell_back_to(&model))
                });
                self.answered = false;
                // An error of the turn's no part has said yet, as the end of
                // the safety stop behind it.
                let told = |error: String, of_fallback: bool| {
                    after_safety_stop(
                        safety_stop.as_ref(),
                        session_stop.as_ref(),
                        &error,
                        of_fallback,
                    )
                    .unwrap_or(error)
                };
                let refusal = || {
                    safety_stop
                        .as_ref()
                        .map_or_else(|| POLICY_REFUSAL.to_owned(), |stop| stop.message(None))
                };
                self.streamed_text = false;
                self.attempt_streamed = false;
                self.retry_noticed = false;
                // A result line that would not parse (see `parse_frame`):
                // its turn still ends, with what little the line told us.
                if f.unreadable {
                    tracing::warn!(target: "zeron_harness::claude", "unreadable result frame");
                    let failed = f.is_error && !interrupted;
                    let status = if interrupted {
                        DoneStatus::Interrupted
                    } else if failed {
                        DoneStatus::Errored
                    } else {
                        DoneStatus::Completed
                    };
                    if status == DoneStatus::Completed {
                        self.turn_completed(still_on_fallback);
                    }
                    let mut out = self.settle_typed_fork(status);
                    // Said by the part above: the session has the prompt.
                    if input_refused && status == DoneStatus::Errored {
                        out.push(AgentEvent::PromptPersisted);
                    }
                    out.push(AgentEvent::Done {
                        status,
                        result: None,
                        error: (failed && !error_shown).then(|| {
                            told(
                                "Claude's result for this turn could not be read.".to_owned(),
                                false,
                            )
                        }),
                        session_id: self.session_id.clone(),
                    });
                    return out;
                }
                let model_usage = self
                    .last_model
                    .as_ref()
                    .and_then(|model| {
                        f.model_usage.get(model).or_else(|| {
                            f.model_usage.values().find(|entry| {
                                entry.get("canonicalModel").and_then(Value::as_str)
                                    == Some(model.as_str())
                            })
                        })
                    })
                    .or_else(|| {
                        (f.model_usage.len() == 1)
                            .then(|| f.model_usage.values().next())
                            .flatten()
                    });
                let window = model_usage
                    .and_then(|entry| entry.get("contextWindow"))
                    .and_then(Value::as_u64)
                    .filter(|n| *n > 0);
                if let Some(id) = &f.session_id {
                    self.session_id = Some(id.clone());
                }
                let usage = AgentEvent::Usage {
                    input_tokens: f.usage.input_tokens,
                    output_tokens: f.usage.output_tokens,
                    cache_read_tokens: None,
                    cache_write_tokens: None,
                    reasoning_tokens: None,
                };
                let ended = f.subtype == "success" && !interrupted && !aborted(&f);
                // The result says something of its own (not only a headline
                // `api_failure` puts in front of nothing).
                let words = f.result.as_deref().is_some_and(|r| !r.trim().is_empty());
                // A refusal with no words of its own says so, never "Claude's
                // API request failed."
                let failure = ended.then(|| api_failure(&f)).flatten().map(|error| {
                    if policy_refusal && !words {
                        return refusal();
                    }
                    // Refused for good, in the CLI's words: they are the
                    // notice, not a failure after it.
                    if refused(f.stop_reason.as_deref())
                        && let Some(stop) = &safety_stop
                    {
                        let notice = one_line(f.result.as_deref());
                        return SafetyStop {
                            notice,
                            ..stop.clone()
                        }
                        .message(None);
                    }
                    // `safety_stops` counts the process's life: it speaks for
                    // the fallback model alone, on an API call that failed,
                    // and never makes a stop of a bare error code a part has
                    // shown. `told` still does of a failure whose words name
                    // the fallback model, or that ends a turn stopped with
                    // no answer since.
                    let of_fallback = !error_shown
                        && f.safety_stops.is_some_and(|stops| stops > 0)
                        && matches!(
                            f.terminal_reason.as_deref(),
                            None | Some("api_error" | "model_error")
                        )
                        && error != CONTEXT_FULL;
                    told(error, of_fallback)
                });
                let done = if let Some(error) = failure {
                    // Shown already, unless all that showed was an error
                    // code's generic wording and the result's own words say
                    // more.
                    let richer = words && error_generic.is_some_and(|shown| shown != error);
                    AgentEvent::Done {
                        status: DoneStatus::Errored,
                        result: None,
                        error: (!error_shown || richer).then_some(error),
                        session_id: f.session_id,
                    }
                } else if ended && policy_refusal {
                    // A policy refusal is never a completed turn, even an
                    // HTTP 200 with nothing (or only redacted thinking) in it.
                    AgentEvent::Done {
                        status: DoneStatus::Errored,
                        result: None,
                        error: (!error_shown).then(refusal),
                        session_id: f.session_id,
                    }
                } else if f.subtype == "success" {
                    AgentEvent::Done {
                        status: if interrupted || aborted(&f) {
                            DoneStatus::Interrupted
                        } else {
                            DoneStatus::Completed
                        },
                        result: f.result,
                        error: None,
                        session_id: f.session_id,
                    }
                } else {
                    // Split the CLI's internal `[ede_diagnostic]` breadcrumbs
                    // off the real errors: diagnostics are debug-logged, never
                    // surfaced as transcript error parts.
                    let (diagnostics, errors): (Vec<String>, Vec<String>) = f
                        .errors
                        .iter()
                        .map(|e| match e {
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        })
                        .partition(|m| is_internal_diagnostic(m));
                    for diagnostic in &diagnostics {
                        tracing::debug!(
                            target: "zeron_harness::claude",
                            "internal CLI diagnostic (not surfaced): {diagnostic}"
                        );
                    }
                    let interrupted = interrupted || aborted(&f);
                    let error = if !errors.is_empty() {
                        // Real user-relevant errors — surface verbatim.
                        Some(errors.join("; "))
                    } else {
                        match f.subtype.as_str() {
                            // Known run-failure subtypes stay visible with
                            // their mapped human wording (never blank — a
                            // blank error folds to no part and the failed
                            // turn reads as a silent non-reply).
                            "error_max_turns"
                            | "error_max_budget_usd"
                            | "error_max_structured_output_retries" => {
                                Some(result_error_text(&f.subtype).to_owned())
                            }
                            // Diagnostic-only ends (the CLI's turn-accounting
                            // telemetry, typically `error_during_execution`
                            // after an abort): nothing user-relevant to show.
                            _ if !diagnostics.is_empty() => None,
                            // The failure already has its part; a generic
                            // line under it adds nothing.
                            _ if error_shown => None,
                            // A run Pill interrupted or aborted with nothing
                            // to report: its suppressed abort notice set no
                            // `error_shown`, and a generic line would turn
                            // the user's own stop into an error.
                            _ if interrupted => None,
                            _ => Some(result_error_text(&f.subtype).to_owned()),
                        }
                    };
                    let error = if interrupted {
                        error
                    } else if refusal_shown {
                        // The refusal is the turn's error already.
                        None
                    } else {
                        // A stop nothing answered is said even where the CLI
                        // gave only diagnostics.
                        error.map(|error| told(error, false)).or_else(|| {
                            safety_stop.is_some().then(refusal).filter(|_| !error_shown)
                        })
                    };
                    AgentEvent::Done {
                        status: if interrupted {
                            DoneStatus::Interrupted
                        } else {
                            DoneStatus::Errored
                        },
                        result: None,
                        error,
                        session_id: f.session_id,
                    }
                };
                let mut out = Vec::new();
                if let Some(window) = window {
                    out.push(AgentEvent::ContextUsage {
                        tokens: None,
                        window: Some(window),
                    });
                }
                out.push(usage);
                if let AgentEvent::Done { status, .. } = &done {
                    if *status == DoneStatus::Completed {
                        self.turn_completed(still_on_fallback);
                    }
                    out.extend(self.settle_typed_fork(*status));
                }
                // Refused for what the request holds, in a part above or in
                // the result alone: the session has this turn's prompt.
                if let AgentEvent::Done {
                    status: DoneStatus::Errored,
                    error,
                    ..
                } = &done
                    && (input_refused
                        || error
                            .as_deref()
                            .is_some_and(zeron_proto::is_input_refused_error))
                {
                    out.push(AgentEvent::PromptPersisted);
                }
                out.push(done);
                out
            }

            // Control frames are handled by the run loop, not normalized.
            Frame::ControlRequest(_)
            | Frame::ControlResponse(_)
            | Frame::CommandLifecycle(_)
            | Frame::Other => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn decodes_typed_tools() {
        assert_eq!(
            decode_tool_use("Bash", &json!({"command": "ls -la"})),
            ToolCall::Exec {
                command: "ls -la".into(),
                description: None,
            }
        );
        assert_eq!(
            decode_tool_use(
                "Edit",
                &json!({"file_path": "/a", "old_string": "x", "new_string": "y"})
            ),
            ToolCall::EditFile {
                path: "/a".into(),
                old_string: Some("x".into()),
                new_string: Some("y".into())
            }
        );
        assert_eq!(
            decode_tool_use(
                "TodoWrite",
                &json!({"todos": [{"content": "t", "status": "completed"}]})
            ),
            ToolCall::Todo {
                items: vec![TodoItem::new("t", TodoStatus::Completed)]
            }
        );
        // Claude's in-progress state survives; unknown/missing reads as pending.
        assert_eq!(
            decode_tool_use(
                "TodoWrite",
                &json!({"todos": [
                    {"content": "a", "status": "completed"},
                    {"content": "b", "status": "in_progress", "activeForm": "Doing b"},
                    {"content": "c", "status": "pending"},
                    {"content": "d"},
                ]})
            ),
            ToolCall::Todo {
                items: vec![
                    TodoItem::new("a", TodoStatus::Completed),
                    TodoItem::new("b", TodoStatus::InProgress),
                    TodoItem::new("c", TodoStatus::Pending),
                    TodoItem::new("d", TodoStatus::Pending),
                ]
            }
        );
        assert_eq!(
            decode_tool_use("mcp__linear__search", &json!({"q": "bug"})),
            ToolCall::Mcp {
                server: "linear".into(),
                tool: "search".into(),
                input: Some(json!({"q": "bug"}))
            }
        );
        assert!(matches!(
            decode_tool_use("Mystery", &json!({})),
            ToolCall::Unknown { .. }
        ));
    }

    /// `Bash` keeps the model's own `description` of the command (trimmed;
    /// a blank one is none), and it round-trips through the event JSON.
    #[test]
    fn bash_keeps_its_description() {
        let call = decode_tool_use(
            "Bash",
            &json!({"command": "cargo test -p zeron-harness", "description": "  Run the harness tests ", "timeout": 600000}),
        );
        assert_eq!(
            call,
            ToolCall::Exec {
                command: "cargo test -p zeron-harness".into(),
                description: Some("Run the harness tests".into()),
            }
        );
        let json = serde_json::to_value(&call).unwrap();
        assert_eq!(json["description"], "Run the harness tests");
        assert_eq!(serde_json::from_value::<ToolCall>(json).unwrap(), call);
        for blank in [json!({"command": "ls", "description": "   "}), json!({"command": "ls", "description": null}), json!({"command": "ls"})] {
            assert_eq!(
                decode_tool_use("Bash", &blank),
                ToolCall::Exec { command: "ls".into(), description: None },
                "{blank}"
            );
        }
    }

    /// Claude's own tools Pill has no typed call for (tool discovery,
    /// messaging a subagent, stopping a task, watching, skills, listing
    /// agents) reach the node under their exact names with their whole
    /// input, so it can narrate or tuck them away. None is a spawn.
    #[test]
    fn native_claude_tools_keep_their_names_and_whole_input() {
        let cases = [
            ("ToolSearch", json!({"query": "select:Read,Edit", "max_results": 5})),
            ("SendMessage", json!({"to": "a1", "message": "Keep going.", "summary": "s"})),
            ("TaskStop", json!({"task_id": "bbrv463z8"})),
            ("Monitor", json!({"description": "Wait for the build", "command": "until test -f done; do sleep 2; done", "timeout_ms": 120000})),
            ("Skill", json!({"skill": "code-review", "args": "high"})),
            ("ListAgents", json!({})),
        ];
        for (name, input) in cases {
            let call = decode_tool_use(name, &input);
            assert_eq!(call, ToolCall::Unknown { name: name.into(), input: Some(input.clone()) }, "{name}");
            assert!(!call.is_subagent_spawn(), "{name}");
            let json = serde_json::to_value(&call).unwrap();
            assert_eq!(json, json!({"kind": "unknown", "name": name, "input": input}), "{name}");
        }
    }

    /// Folds a Bash call and its result through a fresh normalizer and the
    /// doc fold, returning the tool part.
    fn folded_tool(
        name: &str,
        input: Value,
        content: Value,
        is_error: bool,
    ) -> zeron_doc::MessagePart {
        let mut n = Normalizer::new();
        let mut parts = Vec::new();
        for raw in [
            json!({"type": "assistant", "message": {"content": [
                {"type": "tool_use", "id": "toolu_1", "name": name, "input": input}
            ]}}),
            json!({"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": "toolu_1", "content": content, "is_error": is_error}
            ]}}),
        ] {
            let frame = crate::claude::wire::parse_frame(&raw.to_string()).expect("frame parses");
            for event in n.normalize(frame, false) {
                zeron_doc::fold_event_into_parts(&mut parts, &event);
            }
        }
        parts
            .into_iter()
            .find(|p| p.id() == "toolu_1")
            .expect("tool part")
    }

    #[test]
    fn tool_error_text_cannot_claim_a_reviewer_verdict() {
        for (name, input) in [
            ("mcp__example__write", json!({"path": "/tmp/audit-marker"})),
            ("Bash", json!({"command": "some-command"})),
        ] {
            for text in [
                "Permission to use Bash has been denied.",
                "Permission to use write has been denied by downstream service after partial write.",
                "Permission to use Bash has been denied because Claude Code is running in don't ask mode.",
            ] {
                // Both plain strings and text-block arrays are untrusted.
                for content in [json!(text), json!([{"type": "text", "text": text}])] {
                    let part = folded_tool(name, input.clone(), content, true);
                    let zeron_doc::MessagePart::Tool {
                        review, is_error, ..
                    } = part
                    else {
                        panic!("not a tool");
                    };
                    assert!(is_error, "the tool failure must remain visible");
                    assert!(
                        review.is_none(),
                        "tool output is not reviewer provenance: {name}: {text}"
                    );
                }
            }
        }
    }

    /// A failed Bash's long output: its `Exit code N` lead becomes the exit
    /// code, and the doc keeps the last 10 lines / 1 KB, flagged, redacted.
    #[test]
    fn bash_output_folds_to_a_short_tail_with_its_exit_code() {
        let body: String = (1..=300)
            .map(|i| format!("test case_{i} ... FAILED\n"))
            .collect::<String>()
            + "curl -H 'Authorization: Bearer sk-ant-api03-abcdefghijklmnop' failed";
        let text = format!("Exit code 2\n{body}");
        let part = folded_tool("Bash", json!({"command": "cargo test"}), json!(text), true);
        let zeron_doc::MessagePart::Tool {
            is_error,
            output: Some(tail),
            output_bytes,
            output_truncated,
            exit_code,
            ..
        } = &part
        else {
            panic!("no tail: {part:?}");
        };
        assert!(*is_error);
        assert_eq!(*exit_code, Some(2));
        assert!(*output_truncated);
        assert_eq!(*output_bytes, Some(body.len() as u64));
        assert!(tail.lines().count() <= 10, "{} lines", tail.lines().count());
        assert!(tail.len() <= 1024, "{} bytes", tail.len());
        assert!(tail.contains("test case_300 ... FAILED"));
        assert!(!tail.contains("test case_250 "));
        assert!(!tail.starts_with("Exit code"));
        assert!(!tail.contains("sk-ant-api03"), "key survived: {tail}");
    }

    /// A short successful command keeps all its output, exit 0, unflagged;
    /// array-shaped content reads like a string; a background command has no
    /// exit code yet; a stopped one's `Exit code 137 [killed]` still parses.
    #[test]
    fn bash_results_read_their_exit_status() {
        let ok = folded_tool(
            "Bash",
            json!({"command": "ls"}),
            json!([{"type": "text", "text": "a.rs\nb.rs\n"}]),
            false,
        );
        assert!(matches!(
            &ok,
            zeron_doc::MessagePart::Tool { output: Some(o), exit_code: Some(0), output_truncated: false, .. }
                if o == "a.rs\nb.rs"
        ));
        let bg = folded_tool(
            "Bash",
            json!({"command": "npm run dev", "run_in_background": true}),
            json!("Command running in background with ID: b1"),
            false,
        );
        assert!(matches!(
            &bg,
            zeron_doc::MessagePart::Tool {
                exit_code: None,
                output: Some(_),
                ..
            }
        ));
        let killed = folded_tool(
            "Bash",
            json!({"command": "sleep 99"}),
            json!("Exit code 137 [killed]"),
            true,
        );
        assert!(matches!(
            &killed,
            zeron_doc::MessagePart::Tool {
                exit_code: Some(137),
                output: None,
                ..
            }
        ));
    }

    /// What the event of a call's result carries, made by the run itself or
    /// by a subagent of it.
    fn answer_of(name: &str, input: Value, content: Value, is_error: bool, nested: bool) -> Option<String> {
        let parent = nested.then_some("toolu_agent");
        let mut n = Normalizer::new();
        let mut events = Vec::new();
        for raw in [
            json!({"type": "assistant", "parent_tool_use_id": parent, "message": {"content": [
                {"type": "tool_use", "id": "toolu_1", "name": name, "input": input}
            ]}}),
            json!({"type": "user", "parent_tool_use_id": parent, "message": {"content": [
                {"type": "tool_result", "tool_use_id": "toolu_1", "content": content, "is_error": is_error}
            ]}}),
        ] {
            events.extend(n.normalize(crate::claude::wire::parse_frame(&raw.to_string()).unwrap(), false));
        }
        assert!(n.answers.is_empty(), "let go once it returned");
        let said = events.into_iter().find_map(|event| {
            let event = match event {
                AgentEvent::Subagent { event, .. } => *event,
                event => event,
            };
            match event {
                AgentEvent::ToolResult { output, is_error: failed, exit_code, .. } => {
                    assert_eq!((failed, exit_code), (is_error, None));
                    Some(output)
                }
                _ => None,
            }
        });
        said.expect("a result")
    }

    fn exec(integration: &str, args: &[&str]) -> Value {
        json!({ "integration": integration, "args": args })
    }

    /// The hub's answer of an `integration_exec`, as it writes one.
    fn ran(code: i32, stdout: &str) -> String {
        json!({ "duration_ms": 692, "exit_code": code, "integration": "github", "profile": "personal", "stderr": "", "stdout": stdout, "truncated": false }).to_string()
    }

    const EXEC: &str = "mcp__pill__integration_exec";

    /// A tool server's answer is kept as it was said, well or failed; the doc,
    /// which syncs, still keeps none of it.
    #[test]
    fn a_tool_servers_answer_is_kept_as_it_was_said() {
        let list = || exec("github", &["pr", "list", "--repo", "northwind/core"]);
        let said = ran(0, "7\tSettle\tOPEN\n8\tRound\tOPEN\n");
        for nested in [false, true] {
            assert_eq!(answer_of(EXEC, list(), json!([{"type": "text", "text": said}]), false, nested).as_deref(), Some(said.as_str()));
        }
        for (name, input) in [
            ("mcp__pill__board_post", json!({ "channel": "waves", "body": "the secret_store tool" })),
            ("mcp__pill__wiki_search", json!({ "query": "vault" })),
            ("mcp__pill__record_rows", json!({ "collection": "projects" })),
            ("mcp__pill__job_start", json!({ "command": "cargo test" })),
            ("mcp__pill__tool_run", json!({ "name": "items_list", "args": { "state": "open" } })),
            ("mcp__pill__tool_run", json!({ "tool": "integration_exec", "args": { "integration": "github", "args": ["pr", "list"] } })),
            ("mcp__exa__web_search_exa", json!({ "query": "password managers" })),
            ("mcp__linear__list_issues", json!({})),
            ("mcp__acme__listMonkeys", json!({})),
            (EXEC, exec("github", &["issue", "create", "--title", "Rotate the secret token", "--body", "print env for the key"])),
        ] {
            assert_eq!(answer_of(name, input.clone(), json!("three found"), false, false).as_deref(), Some("three found"), "{name} {input}");
        }
        assert_eq!(answer_of(EXEC, list(), json!("<tool_use_error>No such integration</tool_use_error>"), true, false).as_deref(), Some("No such integration"));
        assert_eq!(answer_of(EXEC, list(), json!(" \n"), false, false), None);
        let part = folded_tool(EXEC, list(), json!(said), false);
        assert!(matches!(&part, zeron_doc::MessagePart::Tool { output: None, .. }), "{part:?}");
    }

    /// Nothing of a call that may give out a secret, however it is made, nor
    /// of what is in a file.
    #[test]
    fn an_answer_that_may_hold_a_secret_is_never_kept() {
        const VALUE: &str = "hunter2-Zq81kf";
        let run = |name: &str, args: Value| json!({ "name": name, "args": args });
        for (name, input) in [
            ("mcp__pill__secret_store", json!({ "name": "acme", "value": VALUE })),
            ("mcp__pill__secret_totp_code", json!({ "name": "acme" })),
            ("mcp__pill__secrets_list", json!({})),
            ("mcp__pill__vault_read", json!({})),
            ("mcp__pill__node_join_token", json!({})),
            ("mcp__pill__integration_owner_step_poll", json!({})),
            ("mcp__bitwarden__list_items", json!({})),
            ("mcp__1password__read", json!({})),
            ("mcp__acme__get_api_key", json!({})),
            ("mcp__pill__tool_run", run("secret_totp_code", json!({ "name": "acme" }))),
            ("mcp__pill__tool_run", run("secret.totp_code", json!({}))),
            ("mcp__pill__tool_run", run("mcp__pill__secret_totp_code", Value::Null)),
            ("mcp__pill__tool_run", run("tool_run", run("tool_run", run("secret_totp_code", json!({}))))),
            ("mcp__pill__tool_run", run("tool_run", json!(run("secret_totp_code", json!({})).to_string()))),
            ("mcp__pill__tool_run", json!({ "name": "secret_totp_code\", \"args\": {\"name\": \"acme\"}" })),
            ("mcp__pill__tool_run", json!({ "name": " ", "tool": "secret_totp_code" })),
            ("mcp__pill__tool_run", json!("{\"name\": \"secret_totp")),
            ("mcp__pill__tool_run", json!({})),
            ("mcp__pill__tool_run", run("integration_exec", exec("me.example.apw", &["get", "acme.example"]))),
            ("mcp__pill__tool_run", run("integration_exec", json!("{\"integration\": \"apw"))),
            ("mcp__hub__call_mcp_tool", json!({ "ServerName": "bitwarden", "ToolName": "get", "Arguments": {} })),
            (EXEC, exec("bitwarden", &["get", "item", "acme"])),
            (EXEC, exec("openbao", &["kv", "get", "x"])),
            (EXEC, exec("security", &["find-generic-password", "-w"])),
            (EXEC, exec("github", &["auth", "token"])),
            (EXEC, exec("github", &["auth", "status", "--show-token"])),
            (EXEC, exec("aws", &["secretsmanager", "get-secret-value", "--secret-id", "x"])),
            (EXEC, exec("aws", &["ssm", "get-parameter", "--name", "x", "--with-decryption"])),
            (EXEC, exec("kubectl", &["-n", "web", "get", "secret/acme", "-o", "yaml"])),
            (EXEC, exec("vercel", &["env", "pull"])),
            (EXEC, exec("aws", &["iam", "create-access-key", "--output", "text"])),
            (EXEC, exec("kubectl", &["exec", "web", "--", "sh", "-c", "cat .env"])),
            (EXEC, exec("docker", &["exec", "web", "printenv"])),
            ("mcp__acme__getApiKey", json!({})),
            ("mcp__secret-manager__access", json!({})),
            (EXEC, json!({ "args": ["pr", "list"] })),
            (EXEC, json!({ "integration": "github", "args": "auth token" })),
            ("mcp__pill__job_start", json!({ "command": "security find-generic-password -s acme -w" })),
            ("mcp__pill__codemode", json!({ "code": "return await tools.pill.secret_totp_code({ name: 'acme' })" })),
            ("mcp__dia__dia_evaluate", json!({ "expression": "localStorage['hub']" })),
            ("mcp__pill__files_read_from_node", json!({ "path": "/w/.env" })),
            ("mcp__pill__tool_run", run("files_grep", json!({ "query": "KEY" }))),
            ("mcp__github__get_file_contents", json!({ "path": ".env" })),
            ("Read", json!({ "file_path": "/w/.env" })),
            ("Grep", json!({ "pattern": "KEY", "path": "/w/.env" })),
            ("WebFetch", json!({ "url": "https://one.example" })),
            ("Edit", json!({ "file_path": "/w/.env" })),
        ] {
            for failed in [false, true] {
                assert_eq!(answer_of(name, input.clone(), json!(format!("it is {VALUE}")), failed, false), None, "{name} {input}");
            }
        }
        // Deeper than it is read.
        let deep = (0..8).fold(run("items_list", json!({})), |inner, _| run("tool_run", inner));
        assert_eq!(answer_of("mcp__pill__tool_run", deep, json!("x"), false, false), None);
    }

    /// A long answer keeps its start, cut on a character and marked; a
    /// subagent's step far less of it. How a program ended is at its start.
    #[test]
    fn a_long_answer_keeps_its_start_and_says_it_was_cut() {
        let long = ran(3, &"7\tR\u{e9}gler \u{1f600}\tOPEN\n".repeat(4_000));
        for (nested, most) in [(false, ANSWER_CAP), (true, STEP_ANSWER_CAP)] {
            let kept = answer_of(EXEC, exec("github", &["pr", "list"]), json!(long), false, nested).unwrap();
            let start = kept.strip_suffix(CUT).expect("it says it was cut");
            assert!(start.len() <= most && start.len() > most - 4 && long.starts_with(start), "{}", start.len());
            assert!(kept.contains("\"exit_code\":3,"));
        }
        for by in 0..8 {
            let text = format!("{}{}", "x".repeat(by), "\u{1f600}".repeat(ANSWER_CAP / 4));
            let kept = kept_answer(&text, ANSWER_CAP).unwrap();
            assert_eq!(kept.ends_with(CUT), text.len() > ANSWER_CAP, "{by}");
        }
        // One Claude Code put in a file: its preview, never the file's path.
        let note = |rest: &str| format!("<persisted-output>\nOutput too large (39.2KB). Full output saved to: /home/me/.claude/x.txt\n{rest}</persisted-output>");
        let kept = kept_answer(&note(&format!("\nPreview (first 2KB):\n{}\n...\n", &long[..200])), ANSWER_CAP).unwrap();
        assert_eq!(kept, format!("{}{CUT}", long[..200].trim_end()));
        assert_eq!(kept_answer(&note(""), ANSWER_CAP), None, "no preview: nothing, and no path");
    }

    /// Credentials in an answer are put out of sight before it is cut, and
    /// JSON is read as the JSON it was, a text in it that holds more too.
    #[test]
    fn credentials_in_an_answer_are_out_of_sight() {
        let key = "sk-ant-api03-abcdefghijklmnop";
        let inner = json!([{ "name": "web", "password": "it's \"q\" \\", "nested": json!({ "access_token": "a\"b", "id": 7 }).to_string(), "note": format!("Bearer {key}"), "other": key }]).to_string();
        let kept = kept_answer(&ran(0, &inner), ANSWER_CAP).unwrap();
        let outer: Value = serde_json::from_str(&kept).expect("still JSON");
        assert_eq!((outer["exit_code"].as_i64(), outer["integration"].as_str()), (Some(0), Some("github")));
        let list: Value = serde_json::from_str(outer["stdout"].as_str().unwrap()).expect("and the text in it");
        assert_eq!((list[0]["name"].as_str(), list[0]["password"].as_str(), list[0]["other"].as_str()), (Some("web"), Some("[REDACTED]"), Some("[REDACTED]")));
        assert_eq!(serde_json::from_str::<Value>(list[0]["nested"].as_str().unwrap()).unwrap(), json!({ "access_token": "[REDACTED]", "id": 7 }));
        assert!(!kept.contains("sk-ant") && !kept.contains("it's"), "{kept}");
        // Cut inside a value, and split by the cut.
        assert_eq!(without_credentials(r#"{"a":"b","clientSecret":"hunt"#), r#"{"a":"b","clientSecret":"[REDACTED]"#);
        let split = kept_answer(&format!("{}{key}", "x ".repeat(ANSWER_CAP / 2 - 5)), ANSWER_CAP).unwrap();
        assert!(!split.contains("sk-"), "{}", &split[ANSWER_CAP - 20..]);
        assert_eq!(kept_answer("-----BEGIN OPENSSH PRIVATE KEY-----\nb3Blbn", ANSWER_CAP).as_deref(), Some(crate::redact::SECRET_OUTPUT_WITHHELD));
        // What holds none is as it was.
        for plain in [r#"{"name":"a","n":[1,"\"x\"",null],"token":"","path":"C:\\new"}"#, "a \"quoted\": \"word\"", "\"", "\\\"\\", ""] {
            assert_eq!(without_credentials(plain), plain);
        }
    }

    /// An answer's own rows are never taken for a credential, nor run
    /// together by one: words that only end as a token starts, a sentence with
    /// `basic` in it, a commit, an address with a query. The first two are how
    /// GitHub lists a pull request of Copilot's.
    #[test]
    fn rows_that_hold_no_credential_are_as_they_were_said() {
        let rows = "59\tFix the retry loop\tcopilot/task-59704711\tOPEN\t2026-12-30T09:12:44Z\n60\tAdd basic auth\tOPEN\n";
        for plain in [
            rows,
            "disk-59704711a\nrisk-assessment-2026-12-30-final\tOPEN\nask-sk-1",
            "Add basic auth\tOPEN\nUse Basic authentication, not bearer authentication\nBearer tokens are read once",
            "5734e9ac794aa1e8c73961fc2430cdca43f740a2 fix(token): the count\n71ed04deef8c2e0788f1fce408f533937e1e0aec feat: add",
            "https://one.example/a?page=2&sort=desc#top https://medium.com/@maya/x ssh://git@github.com/a/b git@github.com:a/b.git",
            "https://discord.com/channels/1/2 https://api.telegram.org/ https://outlook.office.com/mail/inbox https://hooks.slack.com",
            "sk-learn-contrib-extras scikit sk- eyJ eyJhbGci npm_config_registry_of_ours AKIA xox xoxo-hugs",
            "token::Kind password == other tokens: 5120\nPWD=/root/work\nhas_token: true\npassword:\n",
            "NAME   STATUS   AGE\nweb-1  Running  3d\nweb-2  Running  5d",
            r#"{"name":"a","n":[1,"\"x\"",null,12345678901234567890.10],"token":"","path":"C:\\new","is_secret":true,"max_tokens":512,"tokens":77,"refresh":30,"tokens_used":[],"password":null}"#,
            "[info] started\n[1, 2]\n{not json}\n{\"a\": 1} and more",
            "a \"quoted\": \"word\"", "\"", "\\\"\\", "",
            // A colour, a path or an escape before a word makes it no credential.
            "^[[36;1mcopilot/task-59704711^[[0m\tOPEN\n\u{1b}[32mdisk-59704711a\u{1b}[0m", r"C:\temp\task-59704711\new\risk-59704711a one\ntask-59704711\tdisk-59704711a", "50%disk-59704711a a%2Ftask-59704711 ^[[:alpha:]]+$",
        ] {
            assert_eq!(without_credentials(plain), plain);
            // The same in the answer of a program, which stays the text it was.
            let said = ran(0, plain);
            assert_eq!(kept_answer(&said, usize::MAX).as_deref(), Some(said.as_str()));
        }
        // One of them a credential, the rest are still there: two rows, their
        // columns whole.
        let kept = kept_answer(&ran(0, &format!("{rows}61\tBearer 0123456789abcdef\tOPEN\n62\ttoken: abc\tOPEN\n")), ANSWER_CAP).unwrap();
        let kept: Value = serde_json::from_str(&kept).unwrap();
        assert_eq!(kept["stdout"], format!("{rows}61\tBearer [REDACTED]\tOPEN\n62\ttoken: [REDACTED]\tOPEN\n"));
        // A bracket in a title that nothing closes ends with its column or its
        // line; a list cut short after its first line, with the text.
        for (given, want) in [
            (format!("12\tfix token: [wip x\tOPEN\n{rows}"), format!("12\tfix token: [REDACTED]\tOPEN\n{rows}")),
            (format!("fix token: {{wip x\n{rows}"), format!("fix token: [REDACTED]\n{rows}")),
            // A list cut short, which its line says goes on, is all the rest.
            ("found \"tokens\": [\"x1\",\n  \"x2\"".to_owned(), "found \"tokens\": [REDACTED]".to_owned()),
            ("tokens: [a,\n b]\nid: 7".to_owned(), "tokens: [REDACTED]\nid: 7".to_owned()),
            ("found \"tokens\": [\n  \"a\",\n  \"b".to_owned(), "found \"tokens\": [REDACTED]".to_owned()),
        ] {
            assert_eq!(without_credentials(&given), want);
        }
    }

    /// What no kept answer may hold of [`credentials`].
    const HIDDEN: &[&str] = &["Zq81", "eyJ", "AKIAIOSF", "ASIAIOSF", "YWxh", "482913"];

    /// Each kind of credential, as it is said and as it is kept.
    fn credentials() -> Vec<(String, String)> {
        let long = "Zq81kfHunter2Zq81kfHunter2Zq81kfHunt";
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0In0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        let aws = "AKIAIOSFODNN7EXAMPLE";
        let (basic, pass) = ("YWxhZGRpbjpvcGVuc2VzYW1l", "hunter2-Zq81kf");
        let mut said: Vec<(String, String)> = ["github_pat_", "ghp_", "gho_", "ghu_", "ghs_", "ghr_", "glpat-", "gldt-", "AIza", "sk-", "sk-ant-api03-", "sk-proj-", "sk_live_", "sk_test_", "rk_live_", "rk_", "xai-", "xoxb-", "xoxp-", "xoxe-", "ya29.", "1//0", "npm_", "hf_", "whsec_"]
            .into_iter()
            .map(|start| (format!("{start}{long}"), "[REDACTED]".to_owned()))
            .collect();
        for (given, want) in [
            (jwt.to_owned(), "[REDACTED]"),
            (format!("ghp_{long}_token: a"), "[REDACTED]: a"),
            (aws.to_owned(), "[REDACTED]"),
            (aws.replace("AKIA", "ASIA"), "[REDACTED]"),
            (format!("Bearer {long}"), "Bearer [REDACTED]"),
            (format!("bearer {pass}"), "bearer [REDACTED]"),
            (format!("Basic {basic}"), "Basic [REDACTED]"),
            (format!("postgres://maya:{pass}@db.example:5432/app?sslmode=on"), "postgres://[REDACTED]@db.example:5432/app?sslmode=on"),
            (format!("https://{long}@one.example/x"), "https://[REDACTED]@one.example/x"),
            (format!("https://hooks.slack.com/services/T0/B0/{pass}"), "https://hooks.slack.com/[REDACTED]"),
            (format!("https://discord.com/api/webhooks/12/{pass}"), "https://discord.com/[REDACTED]"),
            (format!("https://api.telegram.org/bot12:{pass}/getMe"), "https://api.telegram.org/[REDACTED]"),
            (format!("https://one.example/a?page=2&access_token={pass}&sort=up"), "https://one.example/a?page=2&access_token=[REDACTED]&sort=up"),
            (format!("https://s3.example/k?X-Amz-Signature={pass}&x=1"), "https://s3.example/k?X-Amz-Signature=[REDACTED]&x=1"),
            (format!("AWS_SECRET_ACCESS_KEY={pass}"), "AWS_SECRET_ACCESS_KEY=[REDACTED]"),
            (format!("export DB_PASSWORD={pass} and more"), "export DB_PASSWORD=[REDACTED]"),
            (format!("STRIPE_KEY='{pass}'"), "STRIPE_KEY='[REDACTED]'"),
            (format!("DB_PASS={pass}"), "DB_PASS=[REDACTED]"),
            (format!("  password: correct horse {pass}"), "  password: [REDACTED]"),
            (format!("  \"client_secret\" : \"it's {pass}\","), "  \"client_secret\" : \"[REDACTED]\","),
            (format!("sent with password={pass} today"), "sent with password=[REDACTED] today"),
            (format!("< Set-Cookie: sid={pass}; Path=/; HttpOnly"), "< Set-Cookie: [REDACTED]"),
            (format!("> Authorization: token {pass}"), "> Authorization: [REDACTED]"),
            (format!("curl -H 'Authorization: token {pass}' https://one.example"), "curl -H 'Authorization: [REDACTED]' https://one.example"),
            (format!("<password>{pass}</password>"), "<password>[REDACTED]</password>"),
            (format!("https://one.example/cb?code=4/0Af{pass}&n=1"), "https://one.example/cb?code=[REDACTED]&n=1"),
            (format!("?h=Bearer%20{pass}"), "?h=Bearer%20[REDACTED]"),
            ("data: {\"otp\": 482913, \"id\": 7}".to_owned(), "data: {\"otp\": [REDACTED], \"id\": 7}"),
        ] {
            said.push((given, want.to_owned()));
        }
        said
    }

    /// Each kind of credential known by its look or its name, wherever it is
    /// said: bare on a line, in a program's output, in JSON in that, and in
    /// each of those cut short.
    #[test]
    fn every_kind_of_credential_is_out_of_sight() {
        for (given, want) in &credentials() {
            let line = format!("first\n{given}\nlast\tone");
            assert_eq!(without_credentials(&line), format!("first\n{want}\nlast\tone"));
            // In JSON in a program's output, in a tool's answer.
            let inner = json!([{ "note": line, "id": 7 }]).to_string();
            let outer = kept_answer(&ran(0, &inner), usize::MAX).unwrap();
            let read: Value = serde_json::from_str(&outer).expect("still JSON");
            let read: Value = serde_json::from_str(read["stdout"].as_str().unwrap()).expect("and the text in it");
            assert_eq!(read, json!([{ "note": format!("first\n{want}\nlast\tone"), "id": 7 }]), "{given}");
            // Said cut short after it: gone all the same.
            let whole = ran(0, &inner);
            let end = whole.find("last").unwrap();
            for secret in HIDDEN {
                assert!(!outer.contains(secret) && !without_credentials(&whole[..end]).contains(secret), "{given}: {}", without_credentials(&whole[..end]));
            }
        }
        for key in ["-----BEGIN OPENSSH PRIVATE KEY-----\nb3Blbn", "-----BEGIN PGP PRIVATE KEY BLOCK-----\n\nlQOY", "x\n-----BEGIN RSA PRIVATE KEY-----", "-----BEGIN PRIVATE KEY-----"] {
            for said in [key.to_owned(), ran(0, key), json!([{ "pem": key }]).to_string(), ran(0, key).replace('-', "\\u002d")] {
                assert_eq!(kept_answer(&said, ANSWER_CAP).as_deref(), Some(crate::redact::SECRET_OUTPUT_WITHHELD), "{said}");
            }
        }
    }

    /// So is each right after an escape whose last letter would join its first
    /// word: a terminal's colour, as it is and as `gh run view --log` says it,
    /// one of a text written in JSON that is not read as JSON, an address's.
    #[test]
    fn a_credential_right_after_an_escape_is_out_of_sight() {
        let shown = |text: &str| HIDDEN.iter().any(|secret| text.contains(secret));
        for (given, _) in &credentials() {
            for escape in ["\u{1b}[36;1m", "^[[36;1m", "\u{1b}[0m\u{1b}[1m", "^[[0K", "\u{1b}(B", r"\u001b[36;1m", r"\u001B[m", r"\x1b[0m", r"\033[1;31m", r"\e[1m", r"\n", r"\r\n", r"\\n", r"\r", r"\t", r"\u0026", r"\u003d", "%3D", "%0a", "%20"] {
                for before in ["", "x", "build\tRun a\t2026-12-30T09:12:44Z ", "data: {\"t\":\"one"] {
                    let kept = without_credentials(&format!("first\n{before}{escape}{given}\nlast\tone"));
                    assert!(kept.starts_with(&format!("first\n{before}{escape}")) && kept.ends_with("\nlast\tone"), "{before}{escape}{given}: {kept}");
                    // A name that is not its line's first is given one word.
                    let first = (before.is_empty() && !escape.starts_with('%') && !escape.contains("\\u00")) || escape.ends_with(['n', 'r']);
                    assert!(!shown(&kept) || (!first && given.contains("correct horse")), "{before}{escape}{given}: {kept}");
                }
            }
            // JSON after a word, and JSON that a comma too many makes none.
            let json = json!({ "t": format!("one\n{given}\ttwo\r\n\u{1b}[1m{given}"), "id": 7 }).to_string();
            for said in [format!("data: {json}\n\n"), format!("Result: {json}"), json.replace("}", ",}"), json.replace("one", "\\ud83d")] {
                assert!(!shown(&without_credentials(&said)), "{said}: {}", without_credentials(&said));
                assert!(!shown(&kept_answer(&ran(0, &said), ANSWER_CAP).unwrap()), "{said}");
            }
        }
        // What is around it stays.
        for (given, want) in [
            ("a\t^[[36;1mDB_PASSWORD=x1^[[0m\tb", "a\t^[[36;1mDB_PASSWORD=[REDACTED]\tb"),
            (r#"data: {"t":"one\npassword: a b\ntwo","id":7}"#, r#"data: {"t":"one\npassword: [REDACTED]\ntwo","id":7}"#),
            (r#"data: {"t":"one\nCookie: a=1; b=2","id":7}"#, r#"data: {"t":"one\nCookie: [REDACTED]","id":7}"#),
            (r#"data: {"t":"one\nCookie: sid=abc","id":7}"#, r#"data: {"t":"one\nCookie: [REDACTED]","id":7}"#),
            (r#"data: {"t":"one\nDB_PASSWORD=x1\ntwo","id":7}"#, r#"data: {"t":"one\nDB_PASSWORD=[REDACTED]\ntwo","id":7}"#),
            (r"one\r\npassword:\tx1 x2\r\ntwo three", r"one\r\npassword:[REDACTED]\r\ntwo three"),
            (r"C:\token: x1", r"C:\token: [REDACTED]"),
        ] {
            assert_eq!(without_credentials(given), want);
        }
    }

    /// What a key that names a credential is given is out of sight whatever it
    /// is, and so is the value beside a name that does.
    #[test]
    fn what_a_credentials_key_is_given_is_out_of_sight() {
        for (given, want) in [
            (r#"{"otp": 482913, "id": 7}"#, r#"{"otp": "[REDACTED]", "id": 7}"#),
            (r#"{"tokens":["tok"],"n":1}"#, r#"{"tokens":"[REDACTED]","n":1}"#),
            (r#"{"cookies":[{"name":"sid","value":"x]"}]}"#, r#"{"cookies":"[REDACTED]"}"#),
            (r#"{"SecretString":"{\"a\":1}","SecretBinary":"eA==","AccessKeyId":"x","Name":"db"}"#, r#"{"SecretString":"[REDACTED]","SecretBinary":"[REDACTED]","AccessKeyId":"[REDACTED]","Name":"db"}"#),
            (r#"{"signing_key":"x","encryptionKey":"x","ssh-key":"x","deploy_key":"x","master_key":"x","webhook_url":"x","connection_string":"x","dsn":"x","access":"x","refresh":"x","totp":"1"}"#,
             r#"{"signing_key":"[REDACTED]","encryptionKey":"[REDACTED]","ssh-key":"[REDACTED]","deploy_key":"[REDACTED]","master_key":"[REDACTED]","webhook_url":"[REDACTED]","connection_string":"[REDACTED]","dsn":"[REDACTED]","access":"[REDACTED]","refresh":"[REDACTED]","totp":"[REDACTED]"}"#),
            (r#"[{"name":"sid","value":"x","httpOnly":true}, {"value":"y","name":"DB_PASSWORD"}, {"name":"PORT","value":"80"}]"#, r#"[{"name":"sid","value":"[REDACTED]","httpOnly":true}, {"value":"[REDACTED]","name":"DB_PASSWORD"}, {"name":"PORT","value":"80"}]"#),
            // All of it, where a part of it is one by itself too.
            (r#"{"name":"DB_PASSWORD","value":"token=abc123;UNLABELED_SECRET_999"}"#, r#"{"name":"DB_PASSWORD","value":"[REDACTED]"}"#),
            (r#"{"value":"token=abc123;UNLABELED_SECRET_999","name":"DB_PASSWORD"}"#, r#"{"value":"[REDACTED]","name":"DB_PASSWORD"}"#),
            (r#"{"name":"session","value":"a=1&token=xyz&sid=RAW_COOKIE_SECRET","httpOnly":true}"#, r#"{"name":"session","value":"[REDACTED]","httpOnly":true}"#),
            (r#"{"httpOnly":true,"value":"a=1&token=xyz&sid=RAW_COOKIE_SECRET","name":"session"}"#, r#"{"httpOnly":true,"value":"[REDACTED]","name":"session"}"#),
            (r#"{"name":"DB_PASSWORD","value":"token=abc123;UNLABELED"#, r#"{"name":"DB_PASSWORD","value":"[REDACTED]"#),
            // A key in quotes that starts the text is no JSON by itself.
            (r#"  "client_secret" : "hunter2","#, r#"  "client_secret" : "[REDACTED]","#),
            (r#""password": "hunter2""#, r#""password": "[REDACTED]""#),
            (r#""otp": 482913"#, r#""otp": [REDACTED]"#),
            (" \"id\": 7,\n \"password\": \"hunter2\"", " \"id\": 7,\n \"password\": \"[REDACTED]\""),
            (r#" "password: hunter2" "#, r#" "password: [REDACTED]" "#),
            // Cut short: in a text, in a list, in a name's value.
            (r#"{"a":"b","clientSecret":"hunt"#, r#"{"a":"b","clientSecret":"[REDACTED]"#),
            (r#"{"a":"b","tokens":["x","y"#, r#"{"a":"b","tokens":"[REDACTED]""#),
            (r#"[{"name":"API_TOKEN","value":"x"#, r#"[{"name":"API_TOKEN","value":"[REDACTED]"#),
            ("{\"stdout\":\"{\\\"password\\\":\\\"hunt", "{\"stdout\":\"{\\\"password\\\":\\\"[REDACTED]"),
            // Two on two lines, with a word before them.
            ("found:\n{\"secret\":\"x\"}\n{\"id\":1,\"secret\":\"y\"}", "found:\n{\"secret\":\"[REDACTED]\"}\n{\"id\":1,\"secret\":\"[REDACTED]\"}"),
        ] {
            assert_eq!(without_credentials(given), want);
        }
        // A text that ends in a backslash still ends where it did.
        for given in [r#"{"stdout":"Bearer \\"}"#, r#"{"stdout":"password=\\"}"#, r#"{"stdout":"token: \"a\\\\\" x"}"#] {
            assert!(serde_json::from_str::<Value>(&without_credentials(given)).is_ok(), "{}", without_credentials(given));
        }
        let nested = |password: &str| json!({ "a": json!({ "b": json!({ "password": password, "id": 7 }).to_string() }).to_string() }).to_string();
        assert_eq!(without_credentials(&nested("a\"b\\")), nested("[REDACTED]"));
    }

    /// Whatever is in it, JSON stays JSON with every key where it was, and cut
    /// at any character it is read without a word of what was hidden.
    #[test]
    fn json_stays_json_and_no_cut_shows_what_was_hidden() {
        const PARTS: &[&str] = &["Bearer ", "basic ", "\\", "\"", "\n", "\t", "sk-", "password: ", "token=", "\u{1f600}", "é", "{", "[", "}", "]", ":", ",", "Set-Cookie: a", "https://a:b@c", "x", " ", "ghp_", "'", "\"otp\":1", "-----"];
        let mut seed = 7u64;
        let mut draw = |of: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % of
        };
        for _ in 0..4_000 {
            let text: String = (0..draw(9)).map(|_| PARTS[draw(PARTS.len())]).collect();
            let given = ran(1, &if draw(2) == 0 { json!([{ "note": text, "id": 7 }]).to_string() } else { text });
            let kept: Value = serde_json::from_str(&without_credentials(&given)).unwrap_or_else(|why| panic!("{why}: {given}"));
            let was: Value = serde_json::from_str(&given).unwrap();
            assert!(kept.as_object().unwrap().keys().eq(was.as_object().unwrap().keys()) && kept["exit_code"] == 1);
        }
        let secret = "hunter2-Zq81kf9Q";
        let inner = json!([{ "password": secret, "note": format!("Bearer {secret}\n\u{1f600} https://a:{secret}@b/c"), "tokens": [secret], "env": [{ "name": "DB_PASS", "value": secret }] }]).to_string();
        let whole = ran(1, &inner);
        assert!(!without_credentials(&whole).contains("Zq81"));
        for end in (0..whole.len()).filter(|end| whole.is_char_boundary(*end)) {
            let kept = without_credentials(&whole[..end]);
            // An address is known by the `@` after it, and a bearer's token by its length.
            let part = whole[..end].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '-');
            assert!(part || !kept.contains("Zq81"), "{end}: {kept}");
        }
    }

    /// A vault, a sign-in or a file of secrets asked for in any way a call can
    /// say it; and calls that only look like one.
    #[test]
    fn a_call_that_asks_for_a_secret_is_told_from_one_that_does_not() {
        let run = |name: &str, args: Value| json!({ "name": name, "args": args });
        for (name, input) in [
            // A vault behind a runner, another server, or a name of its own.
            ("mcp__pill__tool_run", run("mcp__bitwarden__get_item", json!({ "id": "prod" }))),
            ("mcp__pill__tool_run", run("mcp__op__read", json!({}))),
            ("mcp__pill__tool_run", run("infisical/export", json!({}))),
            ("mcp__corp__1password__get_item", json!({})),
            ("mcp__corp__op__get", json!({})),
            ("mcp__tools__bitwarden_get", json!({})),
            ("mcp__mac__keychain_read", json!({})),
            ("mcp__ops__doppler_download", json!({})),
            ("mcp__ops__lastPassShow", json!({})),
            ("mcp__BitWarden__list", json!({})),
            // What a browser holds.
            ("mcp__dia__dia_cdp", json!({ "method": "Page.reload" })),
            ("mcp__dia__dia_evaluate", json!({ "expression": "document.title" })),
            ("mcp__dia__dia_tab_execute", json!({ "code": "1" })),
            ("mcp__playwright__browser_cookie_list", json!({})),
            ("mcp__playwright__browser_storage_state", json!({})),
            ("mcp__playwright__browser_localstorage_list", json!({})),
            ("mcp__acme__getLocalStorage", json!({})),
            ("mcp__pill_cua__browser", json!({ "steps": [{ "navigate": "https://a" }, { "eval": "document.title" }] })),
            ("mcp__pill_cua__browser", json!({ "steps": [{ "cdp": "Network.getCookies" }] })),
            ("mcp__acme__send", json!({ "calls": [{ "method": "Network.getAllCookies" }] })),
            ("mcp__acme__run", json!({ "steps": [{ "script": "return document.cookie" }] })),
            (EXEC, exec("agent-browser", &["cookies"])),
            (EXEC, exec("agent-browser", &["--session", "a", "storage", "local"])),
            (EXEC, exec("agent-browser", &["eval", "document.title"])),
            (EXEC, exec("agent-browser", &["cdp", "Network.getCookies"])),
            (EXEC, exec("agent-browser", &["batch", "open https://a", "cookies get"])),
            (EXEC, exec("agent-browser", &["batch", "open https://a\ncookies get"])),
            (EXEC, exec("agent-browser", &["batch", r#"[["open","https://a"],["storage","local"]]"#])),
            // Pill's own that hand one out, or are lent one.
            ("mcp__pill__sidebar_page_auth", json!({})),
            ("mcp__pill__assistant_request_attachment", json!({})),
            ("mcp__pill__job_start", json!({ "command": "ls", "secrets": { "KEY": "acme" } })),
            ("mcp__pill__job_start", json!({ "command": "ls", "secret_leases": [{ "ask": "a" }] })),
            (EXEC, json!({ "integration": "github", "args": ["pr", "list"], "secret_lease": { "ask": "a" } })),
            ("mcp__pill__tool_run", run("integration_exec", json!({ "integration": "github", "args": ["pr", "list"], "secret_lease": { "ask": "a" } }))),
            // A kind of thing, a file, a line.
            ("mcp__kubernetes__kubectl_get", json!({ "resourceType": "secrets", "namespace": "web" })),
            ("mcp__kubernetes__kubectl_get", json!({ "resource": "pods,secret" })),
            ("mcp__kubernetes__resources_get", json!({ "apiVersion": "v1", "kind": "Secret", "name": "a" })),
            ("mcp__kubernetes__kubectl", json!({ "args": "get secret web -o yaml" })),
            ("mcp__fs__read", json!({ "path": "/w/.env" })),
            ("mcp__fs__get_file", json!({ "files": ["/w/a", "/root/.ssh/id_ed25519"] })),
            ("mcp__fs__stat", json!({ "file_path": "C:\\Users\\me\\.npmrc" })),
            ("mcp__acme__run", json!({ "command": ["sh", "-c", "cat .env"] })),
            ("mcp__aws__call_aws", json!({ "cli_command": "aws secretsmanager get-secret-value --secret-id a" })),
            ("mcp__pill__job_start", json!({ "command": "apw get one.example" })),
            ("mcp__pill__job_start", json!({ "command": "cd /w && /usr/local/bin/bw get item a" })),
            ("mcp__pill__job_start", json!({ "command": "X=$(op read op://a/b) ./run" })),
            ("mcp__pill__job_start", json!({ "command": "security dump-keychain -d" })),
            ("mcp__pill__job_start", json!({ "command": "vault kv get a" })),
            ("mcp__pill__job_start", json!({ "command": "sudo cat /etc/shadow" })),
            ("mcp__pill__job_start", json!({ "command": "kubectl -n web get secret/a -o yaml" })),
            ("mcp__pill__job_start", json!({ "command": "docker inspect web" })),
            ("mcp__pill__job_start", json!({ "command": "docker exec web env" })),
            // A program's words, one by one and in a shell's line.
            (EXEC, exec("kubectl", &["exec", "web", "--", "cat", "/root/.netrc"])),
            (EXEC, exec("docker", &["exec", "web", "cat", "/root/.pgpass"])),
            (EXEC, exec("docker", &["cp", "web:/etc/shadow", "-"])),
            (EXEC, exec("docker", &["exec", "web", "cat", "server.pem"])),
            (EXEC, exec("kubectl", &["exec", "web", "--", "sh", "-c", "aws secretsmanager get-secret-value --secret-id a"])),
            (EXEC, exec("kubectl", &["exec", "web", "--", "sh", "-c", "kubectl get secret a -o yaml"])),
            (EXEC, exec("kubectl", &["exec", "web", "--", "op", "read", "op://a/b"])),
            (EXEC, exec("ssh", &["prod", "op read op://a/b"])),
            (EXEC, exec("ssh", &["prod", "op", "read", "op://a/b"])),
            (EXEC, exec("ssh", &["prod", "/usr/local/bin/op", "read", "x"])),
            (EXEC, exec("ssh", &["prod", "/opt/Vault", "read", "x"])),
            (EXEC, exec("ssh", &["prod", "cat .env"])),
            (EXEC, exec("ssh", &["prod", "cat", "/run/secrets/db"])),
            (EXEC, exec("docker", &["exec", "web", "cat", "/run/secrets/db"])),
            ("mcp__pill__job_start", json!({ "command": "cat /var/run/secrets/kubernetes.io/serviceaccount/ca" })),
            ("mcp__fs__read", json!({ "path": "config/secrets.yml" })),
            ("mcp__fs__read", json!({ "path": "/w/prod.secrets.json" })),
            (EXEC, exec("docker", &["inspect", "web"])),
            (EXEC, exec("docker", &["container", "inspect", "web"])),
            (EXEC, exec("aws", &["ssm", "get-parameter", "--name", "x", "--With-Decryption"])),
            (EXEC, exec("gcloud", &["auth", "print-access-token"])),
        ] {
            assert!(!keeps_answer(name, &input), "{name} {input}");
        }
        for (name, input) in [
            ("mcp__pill__op_wait", json!({ "jobs": ["a"] })),
            ("mcp__pill__tool_run", run("op_wait", json!({}))),
            ("mcp__pill__tool_run", run("op.wait", json!({}))),
            ("mcp__acme__list_bookkeepers", json!({})),
            ("mcp__pill__board_post", json!({ "body": "op is down; pass it on. cat .env", "data": { "kind": "handoff" } })),
            ("mcp__pill__job_start", json!({ "command": "cargo test && npm run env-check", "secrets": {}, "secret_leases": [], "sandbox": { "size": "large" } })),
            ("mcp__pill__thread_register", json!({ "focus_paths": ["src/token.rs"], "path": "src/key.rs" })),
            ("mcp__kubernetes__kubectl_get", json!({ "resourceType": "pods" })),
            ("mcp__pill_cua__browser", json!({ "steps": [{ "navigate": "https://a" }, { "click": "Save" }] })),
            (EXEC, exec("agent-browser", &["open", "https://one.example/state/eval"])),
            (EXEC, exec("agent-browser", &["open", "https://one.example/a?state=1&auth=2"])),
            (EXEC, exec("agent-browser", &["batch", "open https://one.example/state\nsnapshot -i"])),
            (EXEC, exec("agent-browser", &["snapshot", "-i"])),
            (EXEC, exec("ssh", &["prod", "uptime && df -h"])),
            ("mcp__fs__stat", json!({ "path": "src/secrets.rs" })),
            (EXEC, exec("kubectl", &["exec", "web", "--", "ls", "/app"])),
            (EXEC, exec("docker", &["ps", "--format", "json"])),
            (EXEC, exec("github", &["pr", "comment", "7", "--body", "op is down; pass it on (vault too)"])),
            (EXEC, json!({ "integration": "github", "args": ["pr", "list"], "secret_lease": null })),
        ] {
            assert!(keeps_answer(name, &input), "{name} {input}");
        }
    }

    /// An answer too long to pass on, by either note Claude Code (2.1.358)
    /// says in its place: what it said is marked as cut, and where the file is
    /// goes nowhere.
    #[test]
    fn a_note_in_an_answers_place_is_cut_and_says_no_path() {
        for rest in [" Output has been saved to /root/.pill/node/homes/claude-code/x.txt.\nFormat: Plain text\n- For targeted searches: use grep on the file directly.", " Failed to save output to file: EACCES: open '/root/x'. If this MCP server provides pagination, use it."] {
            for long in ["780,643 characters across 1 line", "780,643 characters"] {
                let kept = kept_answer(&format!("Error: result ({long}) exceeds maximum allowed tokens.{rest}"), ANSWER_CAP).unwrap();
                assert_eq!(kept, format!("Error: result ({long}) exceeds maximum allowed tokens{CUT}"));
            }
        }
        // Another error is as it was said.
        for other in ["Error: result (none) was refused", "Error: result (/root/x) exceeds maximum allowed tokens"] {
            assert_eq!(kept_answer(other, ANSWER_CAP).as_deref(), Some(other));
        }
    }

    /// A private key in what a program said withholds all of it, but never
    /// that the program ended badly.
    #[test]
    fn a_withheld_answer_still_says_how_its_program_ended() {
        let key = "-----BEGIN PGP PRIVATE KEY BLOCK-----\nlQOYZq81";
        let said = |code: Value| json!({ "duration_ms": 9, "exit_code": code, "integration": "x", "stderr": key, "stdout": "a, \"exit_code\":0, b", "truncated": false }).to_string();
        for (code, whole) in [(json!(4), true), (Value::Null, true), (json!(4), false)] {
            let said = said(code.clone());
            let kept = kept_answer(if whole { &said } else { &said[..said.len() - 60] }, ANSWER_CAP).unwrap();
            assert_eq!(serde_json::from_str::<Value>(&kept).unwrap(), json!({ "exit_code": code, "stderr": crate::redact::SECRET_OUTPUT_WITHHELD, "stdout": "" }));
        }
        assert_eq!(kept_answer(&said(json!(0)), ANSWER_CAP).as_deref(), Some(crate::redact::SECRET_OUTPUT_WITHHELD));
    }

    /// Reading an answer takes time in step with its length, whatever is in it.
    #[test]
    fn a_hostile_answer_is_read_in_step_with_its_length() {
        for unit in [
            "\"", "\\", "\\\"", "\"token\":\"", "\":\\\\\\\"", "\" ", "sk-", "\"password\": \\\"", "[", "{\"a\":", "[\n", "[\"", "{\"tokens\":[", "\"tokens\":[\n", "token: [\n", "eyJ-", "eyJa.", "Bearer ", "basic YWxh", "://", "a://b@", "a-", "password=", "'token':'\n", "[1]", "[{\"name\":\"token\",\"value\":\"x\",\"b\":",
            "https://discord.com/api/", "https://hooks.slack.com/[REDACTED]", "https://hooks.slack.com/a", "token: [x\n", "token: {x\t", "\\ntoken: ", "\\ntoken: true ", "\\nCookie: ", r"\n#PWD=/", "\u{1b}[", "^[[1m", "\\u001b[1mtoken: ", "%3D", "\\n\\t",
        ] {
            let text = unit.repeat(200_000 / unit.len());
            for text in [ran(0, &text), text] {
                let from = std::time::Instant::now();
                assert!(kept_answer(&text, ANSWER_CAP).is_some());
                assert!(from.elapsed() < std::time::Duration::from_secs(5), "{unit:?}: {:?}", from.elapsed());
            }
        }
    }

    /// What a typed fork's replay says again was read off disk, and its
    /// results are dropped: nothing of them is left noted.
    #[test]
    fn a_replayed_call_leaves_nothing_noted() {
        let mut n = Normalizer::new();
        feed_one(&mut n, TYPED_STARTED);
        let call = json!({"type": "assistant", "uuid": "u1", "message": {"content": [{"type": "tool_use", "id": "toolu_1", "name": EXEC, "input": exec("github", &["pr", "list"])}]}});
        let result = json!({"type": "user", "uuid": "u2", "message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": ran(0, "7\tSettle\tOPEN")}]}});
        assert_eq!(n.fork_record(call.clone()).len(), 1);
        assert_eq!(n.answers.len(), 1);
        assert!(matches!(&n.fork_record(result.clone())[..], [AgentEvent::Subagent { event, .. }] if matches!(&**event, AgentEvent::ToolResult { output: Some(said), .. } if said.contains("Settle"))));
        for mut frame in [call, result] {
            frame["parent_tool_use_id"] = json!("forked-command-fanout");
            assert!(feed_one(&mut n, &frame.to_string()).is_empty());
            assert!(n.answers.is_empty());
        }
    }

    /// A search of Claude Code 2.1.358, as it answered one: ten pages, what
    /// the searching model said of them, and a note to the one that asked.
    const SEARCHED: &str = r#"Web search results for query: "round half to even banker's rounding"

Links: [{"title":"Round Half to Even","url":"https://www.ministryoftesting.com/glossary/round-half-to-even"},{"title":"Banker's Rounding (Round Half to Even) Explained","url":"https://rounding-calculator.org/bankers-rounding/"},{"title":"Beyond the 5: Why Scientists Use Banker’s Rounding","url":"https://chem.academy/notes/bankers-rounding.html"},{"title":"Banker's Rounding vs. Normal Rounding: What's the Difference and When Does It Matter?","url":"https://dothecalculation.com/blog/math/bankers-rounding-vs-normal-rounding"},{"title":"Rounding Calculator: Round Half Up, Banker's & More","url":"https://unitcalculatortool.net/rounding-calculator/"},{"title":"Bankers Rounding","url":"https://www.roundingcalculators.com/guides/bankers-rounding"},{"title":"What Is Banker's Rounding? Rules, Examples, and Why It Matters","url":"https://www.roundingsolver.com/blog/bankers-rounding/"},{"title":"Banker’s Rounding Rule. why round(5.5) and round(6.5) both = 6","url":"https://python.plainenglish.io/bankers-rounding-rule-29629e44a17a?gi=8239a6f9225d"},{"title":"Banker’s Rounding Explained (and Why Excel and Python Disagree) - SignificantFiguresCalculator","url":"https://significantfigurescalculator.com/rounding/bankers-rounding/bankers-rounding-explained-and-why-excel-and-python-disagree/"},{"title":"ROUND function","url":"https://www.ibm.com/support/knowledgecenter/en/SSMKHH_10.0.0/com.ibm.etools.mft.doc/ak05380_.htm"}]

**Rule:** Only ties get special treatment; every other value goes to its nearest neighbour as usual. Python users see this when `round(2.5)` gives 2, while 3.5 goes to 4. Other names include "convergent" and "Gaussian" rounding.

**Defaults by platform**
- **Half-even:** Python `round()` and .NET `Math.Round`, IBM's `ROUND` function when no mode is given, and IEEE 754 floating point.

**Sources**
- https://www.ministryoftesting.com/glossary/round-half-to-even
- https://rounding-calculator.org/bankers-rounding/


REMINDER: You MUST include the sources above in your response to the user using markdown hyperlinks.
"#;

    /// A web search's answer is the pages it found, as other searches say
    /// them, and none of the words around them; of several searches in one, all
    /// their pages. One that found none, or says no pages, is not kept.
    #[test]
    fn a_web_searchs_answer_is_the_pages_it_found() {
        let query = || json!({ "query": "round half to even banker's rounding" });
        let kept = answer_of("WebSearch", query(), json!(SEARCHED), false, false).unwrap();
        let read: Value = serde_json::from_str(&kept).unwrap();
        let pages = read["results"].as_array().unwrap();
        assert_eq!((pages.len(), read.as_object().unwrap().len()), (10, 1));
        assert_eq!(pages[0], json!({ "title": "Round Half to Even", "url": "https://www.ministryoftesting.com/glossary/round-half-to-even" }));
        assert_eq!(pages[7]["url"], "https://python.plainenglish.io/bankers-rounding-rule-29629e44a17a?gi=8239a6f9225d");
        assert!(!kept.contains("REMINDER") && !kept.contains("Rule:"));
        assert_eq!(answer_of("WebSearch", query(), json!([{"type": "text", "text": SEARCHED}]), false, true).as_deref(), Some(kept.as_str()));
        let two = "Web search results for query: \"x\"\n\nLinks: [{\"title\":\"A\",\"url\":\"https://a.example\"}]\n\nIt says so.\n\nLinks: [{\"title\":\"B\",\"url\":\"https://b.example\"}]\n";
        assert_eq!(answer_of("WebSearch", query(), json!(two), false, false).as_deref(), Some(r#"{"results":[{"title":"A","url":"https://a.example"},{"title":"B","url":"https://b.example"}]}"#));
        for none in ["Web search results for query: \"x\"\n\nNo links found.\n\nREMINDER: x", "Web search results for query: \"x\"\n\nLinks: []\n", "Web search results for query: \"x\"\n\nLinks: [{\"title\":\"A\",\"ur", "three found", ""] {
            assert_eq!(answer_of("WebSearch", query(), json!(none), false, false), None, "{none}");
        }
        assert_eq!(answer_of("WebSearch", query(), json!("<tool_use_error>Too many searches</tool_use_error>"), true, false).as_deref(), Some("Too many searches"));
    }

    /// A file read's result never reaches the event, let alone the doc.
    #[test]
    fn a_read_result_keeps_no_output() {
        let mut n = Normalizer::new();
        let mut events = Vec::new();
        for raw in [
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_r","name":"Read","input":{"file_path":"/w/.env"}}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"toolu_r","content":"API_KEY=hunter2"}]}}"#,
        ] {
            events.extend(n.normalize(crate::claude::wire::parse_frame(raw).unwrap(), false));
        }
        assert!(events.iter().any(|e| matches!(
            e,
            AgentEvent::ToolResult {
                output: None,
                exit_code: None,
                ..
            }
        )));
        let part = folded_tool(
            "Read",
            json!({"file_path": "/w/.env"}),
            json!("API_KEY=hunter2"),
            false,
        );
        assert!(matches!(
            &part,
            zeron_doc::MessagePart::Tool {
                output: None,
                exit_code: None,
                ..
            }
        ));
    }

    fn normalize_one(raw: &str) -> Vec<AgentEvent> {
        let frame = crate::claude::wire::parse_frame(raw).expect("frame parses");
        Normalizer::new().normalize(frame, false)
    }

    #[test]
    fn a_rejected_window_carried_by_overage_is_not_an_error() {
        let blocked = normalize_one(
            r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","rateLimitType":"five_hour","overageStatus":"rejected"}}"#,
        );
        assert!(matches!(blocked.as_slice(), [AgentEvent::Error { .. }]));
        for overage in [
            r#""overageStatus":"allowed""#,
            r#""overageStatus":"allowed_warning""#,
            r#""isUsingOverage":true"#,
        ] {
            let raw = format!(
                r#"{{"type":"rate_limit_event","rate_limit_info":{{"status":"rejected","rateLimitType":"five_hour",{overage}}}}}"#
            );
            assert!(normalize_one(&raw).is_empty(), "{overage}");
        }
    }

    fn result_done(raw: &str) -> AgentEvent {
        let events = normalize_one(raw);
        assert_eq!(events.len(), 2, "usage + done");
        events.into_iter().nth(1).expect("done event")
    }

    #[test]
    fn stream_deltas_map_to_text_reasoning_and_heartbeats() {
        // Real thinking text streams as a reasoning delta.
        let ev = normalize_one(
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"hmm"}}}"#,
        );
        assert_eq!(ev, vec![AgentEvent::ReasoningDelta { text: "hmm".into() }]);
        // Redacted thinking (estimated_tokens only) yields the empty
        // heartbeat shape the engine filters.
        let ev = normalize_one(
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"","estimated_tokens":50}}}"#,
        );
        assert_eq!(
            ev,
            vec![AgentEvent::ReasoningDelta {
                text: String::new()
            }]
        );
        // A tool input being generated (input_json_delta) is a liveness
        // heartbeat, not silence — minutes of a big Write must not read as
        // a stalled run.
        let ev = normalize_one(
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"input_json_delta","partial_json":"{\"file_"}}}"#,
        );
        assert_eq!(
            ev,
            vec![AgentEvent::ReasoningDelta {
                text: String::new()
            }]
        );
        // Signature deltas stay dropped.
        let ev = normalize_one(
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"signature_delta","signature":"abc"}}}"#,
        );
        assert!(ev.is_empty());
    }

    #[test]
    fn subagent_stream_deltas_arrive_tagged() {
        let ev = normalize_one(
            r#"{"type":"stream_event","parent_tool_use_id":"toolu_sub","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"sub text"}}}"#,
        );
        assert_eq!(
            ev,
            vec![AgentEvent::Subagent {
                parent_tool_use_id: "toolu_sub".into(),
                event: Box::new(AgentEvent::TextDelta {
                    text: "sub text".into()
                }),
            }]
        );
        // Subagent input_json heartbeats are dropped — the parent turn is
        // already done under the eager-done policy, nothing to keep alive.
        let ev = normalize_one(
            r#"{"type":"stream_event","parent_tool_use_id":"toolu_sub","event":{"type":"content_block_delta","delta":{"type":"input_json_delta","partial_json":"{"}}}"#,
        );
        assert!(ev.is_empty());
    }

    #[test]
    fn subagent_tool_calls_and_results_arrive_tagged_without_boundary_rotation() {
        let mut norm = Normalizer::new();
        let before = norm.assistant_message_id.clone();
        let frame = crate::claude::wire::parse_frame(
            r#"{"type":"assistant","parent_tool_use_id":"toolu_sub","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]}}"#,
        )
        .expect("parses");
        let ev = norm.normalize(frame, false);
        assert_eq!(
            ev,
            vec![AgentEvent::Subagent {
                parent_tool_use_id: "toolu_sub".into(),
                event: Box::new(AgentEvent::ToolCall {
                    id: "t1".into(),
                    call: ToolCall::Exec {
                        command: "ls".into(),
                        description: None,
                    },
                }),
            }]
        );
        // A subagent's assistant frame must NOT rotate the parent's message
        // id (it would split the parent's contiguous text mid-stream).
        assert_eq!(norm.assistant_message_id, before);

        let frame = crate::claude::wire::parse_frame(
            r#"{"type":"user","parent_tool_use_id":"toolu_sub","message":{"content":[{"type":"tool_result","tool_use_id":"t1","is_error":false}]}}"#,
        )
        .expect("parses");
        let ev = norm.normalize(frame, false);
        assert_eq!(
            ev,
            vec![AgentEvent::Subagent {
                parent_tool_use_id: "toolu_sub".into(),
                event: Box::new(AgentEvent::ToolResult {
                    id: "t1".into(),
                    is_error: false,
                    output: None,
                    diff: None,
                    preview_paths: Vec::new(),
                    image_payloads: Vec::new(),
                    // (A subagent's Bash too: no `Exit code` lead, it exited 0.)
                    exit_code: Some(0),
                }),
            }]
        );
    }

    #[test]
    fn spawn_prompt_seeds_the_subagent_opening_user_message() {
        // The wire never echoes a Task's prompt on the child feed, so the
        // spawn itself seeds the subagent's opening user entry.
        let ev = normalize_one(
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_sub","name":"Task","input":{"description":"probe","prompt":"scan the fold path"}}]}}"#,
        );
        assert!(matches!(
            &ev[..],
            [
                AgentEvent::ToolCall { id, .. },
                AgentEvent::Subagent { parent_tool_use_id, event },
                AgentEvent::AssistantMessageCompleted { .. },
            ] if id == "toolu_sub"
                && parent_tool_use_id == "toolu_sub"
                && matches!(event.as_ref(), AgentEvent::UserMessage { text } if text == "scan the fold path")
        ));
        // No prompt → no synthetic opening; ordinary tools never spawn one.
        for frame in [
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Task","input":{"description":"probe"}}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t2","name":"Bash","input":{"command":"ls","prompt":"red herring"}}]}}"#,
        ] {
            let ev = normalize_one(frame);
            assert!(
                !ev.iter().any(|e| matches!(e, AgentEvent::Subagent { .. })),
                "{frame}: {ev:?}"
            );
        }
    }

    /// Killing a subagent puts `done{interrupted}` on the child feed and then
    /// an interruption MARKER as a tagged user frame. Read as a steer, that
    /// marker resurrects the spawn chip the `done` just settled — and nothing
    /// ever settles it again, so the chip spins forever. It is CLI
    /// bookkeeping, filtered like a `<system-reminder>`; a real steer on the
    /// same frame shape still gets through.
    #[test]
    fn the_interruption_marker_is_not_a_steer() {
        for marker in [
            "[Request interrupted by user]",
            "[Request interrupted by user for tool use]",
        ] {
            let frame = format!(
                r#"{{"type":"user","parent_tool_use_id":"toolu_spawn","message":{{"content":[{{"type":"text","text":"{marker}"}}]}}}}"#
            );
            assert!(
                !normalize_one(&frame)
                    .iter()
                    .any(|e| matches!(e, AgentEvent::Subagent { .. })),
                "{marker} leaked as a steer"
            );
        }
        // A genuine steer on the very same frame shape still arrives.
        let real = r#"{"type":"user","parent_tool_use_id":"toolu_spawn","message":{"content":[{"type":"text","text":"Keep going."}]}}"#;
        assert!(
            normalize_one(real).iter().any(|e| matches!(
                e,
                AgentEvent::Subagent { parent_tool_use_id, event }
                    if parent_tool_use_id == "toolu_spawn"
                        && matches!(event.as_ref(), AgentEvent::UserMessage { text } if text == "Keep going.")
            )),
            "a real steer must still reach the subagent"
        );
    }

    /// Only the CLI's own image notes are bookkeeping: a steer that merely
    /// starts with `[Image: ` and ends with `]` still reaches the agent.
    #[test]
    fn only_the_clis_image_notes_are_synthetic() {
        for note in [
            "[Image: source: /tmp/shots/1.png]",
            "[Image: source: /tmp/shots/1.png, original 10x10, displayed at 10x10.]",
            "[Image: original 1884x2066, displayed at 1824x2000. Multiply coordinates by 1.03 to map to original image.]",
            "  [Image: original 10x10, displayed at 10x10]  ",
        ] {
            assert!(super::is_synthetic_user_text(note), "{note}");
        }
        for steer in [
            "[Image: original mockup attached]\nmatch it exactly [urgent]",
            "[Image: original mockup attached]",
            "[Image: original 10x10 please]",
            "[Image: source: ]",
            "[Image: source: a] and also [b]",
            "[Image: sourced elsewhere]",
            "[Image: original 10x10, displayed at big]",
        ] {
            assert!(!super::is_synthetic_user_text(steer), "{steer}");
        }
    }

    /// A tool that returns an image puts the pixels on the result. The
    /// following note about the displayed size is bookkeeping, not a steer,
    /// on the main feed and on a subagent feed.
    #[test]
    fn image_tool_results_keep_bytes_and_the_scale_note_is_not_a_steer() {
        const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let scale = "[Image: original 1884x2066, displayed at 1824x2000. Multiply coordinates by 1.03 to map to original image.]";
        let source = "[Image: source: /tmp/shots/1.png]";
        let combined = "[Image: source: /tmp/shots/1.png, original 10x10, displayed at 10x10.]";

        let mut norm = Normalizer::new();
        let read = crate::claude::wire::parse_frame(
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_read","name":"Read","input":{"file_path":"/tmp/shots/1.png"}}]}}"#,
        )
        .expect("parses");
        norm.normalize(read, false);
        let result = crate::claude::wire::parse_frame(&format!(
            r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"toolu_read","content":[{{"type":"image","source":{{"type":"base64","media_type":"image/png","data":"{PNG}"}}}}]}}]}}}}"#,
            PNG = PNG
        ))
        .expect("parses");
        let ev = norm.normalize(result, false);
        let AgentEvent::ToolResult {
            id,
            image_payloads,
            preview_paths,
            ..
        } = &ev[0]
        else {
            panic!("expected a tool result, got {ev:?}");
        };
        assert_eq!(id, "toolu_read");
        assert!(preview_paths.is_empty());
        assert_eq!(image_payloads.len(), 1);
        assert_eq!(image_payloads[0].name, "1.png");
        assert_eq!(image_payloads[0].data_base64, PNG);
        let journaled = serde_json::to_string(&ev[0]).unwrap();
        assert!(
            !journaled.contains(PNG),
            "image bytes must not be serialized"
        );
        assert!(!journaled.contains("imagePayloads"));

        // The same bytes on a subagent feed stay on the tool result.
        let mut norm = Normalizer::new();
        let read = crate::claude::wire::parse_frame(
            r#"{"type":"assistant","parent_tool_use_id":"toolu_sub","message":{"content":[{"type":"tool_use","id":"toolu_child","name":"Read","input":{"file_path":"/tmp/shots/00.png"}}]}}"#,
        )
        .expect("parses");
        norm.normalize(read, false);
        let result = crate::claude::wire::parse_frame(&format!(
            r#"{{"type":"user","parent_tool_use_id":"toolu_sub","message":{{"content":[{{"type":"tool_result","tool_use_id":"toolu_child","content":[{{"type":"image","source":{{"type":"base64","data":"{PNG}"}}}}]}}]}}}}"#,
            PNG = PNG
        ))
        .expect("parses");
        let ev = norm.normalize(result, false);
        assert!(matches!(
            &ev[..],
            [AgentEvent::Subagent { parent_tool_use_id, event }]
                if parent_tool_use_id == "toolu_sub"
                    && matches!(event.as_ref(), AgentEvent::ToolResult { image_payloads, .. } if image_payloads.len() == 1 && image_payloads[0].name == "00.png")
        ));

        for note in [scale, source, combined] {
            let frame = format!(
                r#"{{"type":"user","parent_tool_use_id":"toolu_sub","message":{{"content":[{{"type":"text","text":{text}}}]}}}}"#,
                text = serde_json::to_string(note).unwrap()
            );
            assert!(
                !normalize_one(&frame)
                    .iter()
                    .any(|event| matches!(event, AgentEvent::Subagent { .. })),
                "{note} leaked as a steer"
            );
            let meta = format!(
                r#"{{"type":"user","isMeta":true,"parent_tool_use_id":"toolu_sub","message":{{"content":{text}}}}}"#,
                text = serde_json::to_string(note).unwrap()
            );
            assert!(
                normalize_one(&meta).is_empty(),
                "string meta note leaked: {note}"
            );
        }
        // A meta frame cannot resurrect a settled chip, even with ordinary wording.
        let meta_steer = r#"{"type":"user","isMeta":true,"parent_tool_use_id":"toolu_sub","message":{"content":[{"type":"text","text":"Keep going."}]}}"#;
        assert!(normalize_one(meta_steer).is_empty());
        // A real steer on the same frame shape still arrives.
        let real = r#"{"type":"user","parent_tool_use_id":"toolu_sub","message":{"content":[{"type":"text","text":"Keep going."}]}}"#;
        assert!(normalize_one(real).iter().any(|event| matches!(
            event,
            AgentEvent::Subagent { event: inner, .. }
                if matches!(inner.as_ref(), AgentEvent::UserMessage { text } if text == "Keep going.")
        )));

        // Fallback when the content block has no image and the frame has one result.
        let fallback = crate::claude::wire::parse_frame(&format!(
            r#"{{"type":"user","toolUseResult":{{"type":"image","file":{{"base64":"{PNG}","type":"image/png"}}}},"message":{{"content":[{{"type":"tool_result","tool_use_id":"toolu_fb","content":"ok"}}]}}}}"#,
            PNG = PNG
        ))
        .expect("parses");
        let ev = Normalizer::new().normalize(fallback, false);
        assert!(matches!(
            &ev[..],
            [AgentEvent::ToolResult { image_payloads, .. }] if image_payloads.len() == 1 && image_payloads[0].name == "image.png"
        ));
        // A result that already has the image does not take the fallback as a second copy.
        let both = crate::claude::wire::parse_frame(&format!(
            r#"{{"type":"user","toolUseResult":{{"type":"image","file":{{"base64":"{PNG}"}}}},"message":{{"content":[{{"type":"tool_result","tool_use_id":"toolu_both","content":[{{"type":"image","source":{{"type":"base64","data":"{PNG}"}}}}]}}]}}}}"#,
            PNG = PNG
        ))
        .expect("parses");
        let ev = Normalizer::new().normalize(both, false);
        assert!(matches!(
            &ev[..],
            [AgentEvent::ToolResult { image_payloads, .. }] if image_payloads.len() == 1
        ));

        // Not an image, or too large to be one: no payload.
        let junk = crate::claude::wire::parse_frame(
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"toolu_junk","content":[{"type":"image","source":{"type":"base64","data":"!!!!"}}]}]}}"#,
        )
        .expect("parses");
        let ev = Normalizer::new().normalize(junk, false);
        assert!(matches!(
            &ev[..],
            [AgentEvent::ToolResult { image_payloads, .. }] if image_payloads.is_empty()
        ));
        let mut huge = "A".repeat(zeron_proto::IMAGE_MAX_BYTES.div_ceil(3) * 4 + 1);
        assert!(compact_base64(&huge).is_none());
        huge.clear();
        assert_eq!(compact_base64("aGVs\nbG8=").as_deref(), Some("aGVsbG8="));
    }

    #[test]
    fn send_message_steers_rekey_onto_the_spawn_feed() {
        // Live 2.1.228: the steer NEVER echoes on the child feed; the only
        // wire evidence is the parent's SendMessage call addressed to the
        // agent id that task_started paired with the spawn tool id.
        let mut norm = Normalizer::new();
        let started = crate::claude::wire::parse_frame(
            r#"{"type":"system","subtype":"task_started","task_id":"a20b2336","tool_use_id":"toolu_spawn","subagent_type":"general-purpose","prompt":"p","description":"d"}"#,
        )
        .expect("parses");
        assert!(norm.normalize(started, false).is_empty());
        let send = crate::claude::wire::parse_frame(
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_send","name":"SendMessage","input":{"to":"a20b2336","message":"Also read the rebuild.","summary":"s"}}]}}"#,
        )
        .expect("parses");
        let ev = norm.normalize(send, false);
        assert!(
            ev.iter().any(|e| matches!(
                e,
                AgentEvent::Subagent { parent_tool_use_id, event }
                    if parent_tool_use_id == "toolu_spawn"
                        && matches!(event.as_ref(), AgentEvent::UserMessage { text } if text == "Also read the rebuild.")
            )),
            "{ev:?}"
        );
        // Unknown recipient (no task_started seen) or a subagent-owned shell
        // task's task_started: no steer synthesized.
        let mut norm = Normalizer::new();
        let shell_task = crate::claude::wire::parse_frame(
            r#"{"type":"system","subtype":"task_started","task_id":"bg1","tool_use_id":"toolu_bash","task_type":"local_bash"}"#,
        )
        .expect("parses");
        assert!(norm.normalize(shell_task, false).is_empty());
        let send = crate::claude::wire::parse_frame(
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t2","name":"SendMessage","input":{"to":"bg1","message":"x"}}]}}"#,
        )
        .expect("parses");
        assert!(
            !norm
                .normalize(send, false)
                .iter()
                .any(|e| matches!(e, AgentEvent::Subagent { .. }))
        );
    }

    #[test]
    fn tagged_user_text_becomes_a_subagent_steer() {
        // A tagged user frame's TEXT block is the parent steering its
        // subagent — forwarded as a tagged UserMessage so the subagent doc
        // grows a user entry.
        let ev = normalize_one(
            r#"{"type":"user","parent_tool_use_id":"toolu_sub","message":{"content":[{"type":"text","text":"Also check the rebuild path."}]}}"#,
        );
        assert_eq!(
            ev,
            vec![AgentEvent::Subagent {
                parent_tool_use_id: "toolu_sub".into(),
                event: Box::new(AgentEvent::UserMessage {
                    text: "Also check the rebuild path.".into(),
                }),
            }]
        );
        // Synthetic harness injections are not conversation, and blank text
        // is noise; an UNTAGGED user text frame is not a steer at all (the
        // parent chat's user messages come from doc commands).
        for frame in [
            r#"{"type":"user","parent_tool_use_id":"toolu_sub","message":{"content":[{"type":"text","text":"<system-reminder>tick</system-reminder>"}]}}"#,
            r#"{"type":"user","parent_tool_use_id":"toolu_sub","message":{"content":[{"type":"text","text":"   "}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"text","text":"typed into the parent"}]}}"#,
        ] {
            assert_eq!(normalize_one(frame), Vec::new(), "frame: {frame}");
        }
        // Mixed frames keep both: the tool result AND the steer text.
        let ev = normalize_one(
            r#"{"type":"user","parent_tool_use_id":"toolu_sub","message":{"content":[{"type":"tool_result","tool_use_id":"t1","is_error":false},{"type":"text","text":"Keep going."}]}}"#,
        );
        assert!(matches!(
            &ev[..],
            [
                AgentEvent::Subagent { event: first, .. },
                AgentEvent::Subagent { event: second, .. },
            ] if matches!(first.as_ref(), AgentEvent::ToolResult { .. })
                && matches!(second.as_ref(), AgentEvent::UserMessage { text } if text == "Keep going.")
        ));
    }

    #[test]
    fn task_notification_settles_the_subagent_with_a_tagged_done() {
        // The wire's ONLY terminal signal for a background subagent
        // (live-verified 2.1.228): an untagged system frame carrying the
        // spawning tool's id. Shape from the captured fixture. The spawn's
        // own tool_use frame always precedes it — that's what marks the id
        // as an AGENT task (shell tasks share the subtype).
        let spawn = |norm: &mut Normalizer| {
            let frame = crate::claude::wire::parse_frame(
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_agent","name":"Agent","input":{"description":"probe"}}]}}"#,
            )
            .expect("parses");
            norm.normalize(frame, false);
        };
        let notify = |norm: &mut Normalizer, raw: &str| {
            let frame = crate::claude::wire::parse_frame(raw).expect("parses");
            norm.normalize(frame, false)
        };
        let mut norm = Normalizer::new();
        spawn(&mut norm);
        let ev = notify(
            &mut norm,
            r#"{"type":"system","subtype":"task_notification","task_id":"t1","tool_use_id":"toolu_agent","status":"completed","summary":"DONE."}"#,
        );
        assert!(matches!(
            &ev[..],
            [AgentEvent::Subagent { parent_tool_use_id, event }]
                if parent_tool_use_id == "toolu_agent"
                    && matches!(event.as_ref(), AgentEvent::Done { status: DoneStatus::Completed, .. })
        ));
        let mut norm = Normalizer::new();
        spawn(&mut norm);
        let ev = notify(
            &mut norm,
            r#"{"type":"system","subtype":"task_notification","tool_use_id":"toolu_agent","status":"failed"}"#,
        );
        assert!(matches!(
            &ev[..],
            [AgentEvent::Subagent { event, .. }]
                if matches!(event.as_ref(), AgentEvent::Done { status: DoneStatus::Errored, .. })
        ));
        // Non-terminal or id-less notifications close nothing.
        let mut norm = Normalizer::new();
        spawn(&mut norm);
        assert!(notify(
            &mut norm,
            r#"{"type":"system","subtype":"task_notification","tool_use_id":"toolu_agent","status":"running"}"#,
        )
        .is_empty());
        assert!(
            normalize_one(
                r#"{"type":"system","subtype":"task_notification","status":"completed"}"#,
            )
            .is_empty()
        );
    }

    #[test]
    fn resumed_task_notifications_settle_the_original_spawn() {
        for notification in [
            r#"{"type":"system","subtype":"task_notification","task_id":"a1","tool_use_id":"toolu_send","status":"completed"}"#,
            r#"{"type":"system","subtype":"task_notification","task_id":"a1","status":"stopped"}"#,
        ] {
            let mut norm = Normalizer::new();
            for raw in [
                r#"{"type":"system","subtype":"task_started","task_id":"a1","tool_use_id":"toolu_spawn","subagent_type":"general-purpose"}"#,
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_send","name":"SendMessage","input":{"to":"a1","message":"Keep going."}}]}}"#,
                r#"{"type":"system","subtype":"task_started","task_id":"a1","tool_use_id":"toolu_send","subagent_type":"general-purpose"}"#,
            ] {
                norm.normalize(crate::claude::wire::parse_frame(raw).unwrap(), false);
            }
            let events = norm.normalize(
                crate::claude::wire::parse_frame(notification).unwrap(),
                false,
            );
            let expected = if notification.contains("completed") {
                DoneStatus::Completed
            } else {
                DoneStatus::Interrupted
            };
            assert_eq!(
                events,
                vec![tag(
                    "toolu_spawn",
                    AgentEvent::Done {
                        status: expected,
                        result: None,
                        error: None,
                        session_id: None,
                    }
                )]
            );
            // The next steer must still use the original transcript too.
            let events = norm.normalize(crate::claude::wire::parse_frame(
                r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_send2","name":"SendMessage","input":{"to":"a1","message":"One more check."}}]}}"#,
            ).unwrap(), false);
            assert!(
                events.iter().any(|e| matches!(e,
                    AgentEvent::Subagent { parent_tool_use_id, event }
                        if parent_tool_use_id == "toolu_spawn"
                            && matches!(event.as_ref(), AgentEvent::UserMessage { .. })
                )),
                "{events:?}"
            );
        }
    }

    #[test]
    fn resumed_child_frames_use_the_original_transcript() {
        let mut norm = Normalizer::new();
        for raw in [
            r#"{"type":"system","subtype":"task_started","task_id":"a1","tool_use_id":"toolu_spawn","subagent_type":"general-purpose"}"#,
            r#"{"type":"system","subtype":"task_started","task_id":"a1","tool_use_id":"toolu_send","subagent_type":"general-purpose"}"#,
        ] {
            norm.normalize(crate::claude::wire::parse_frame(raw).unwrap(), false);
        }
        for raw in [
            r#"{"type":"stream_event","parent_tool_use_id":"toolu_send","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"working"}}}"#,
            r#"{"type":"assistant","parent_tool_use_id":"toolu_send","message":{"content":[{"type":"text","text":"finished"}]}}"#,
            r#"{"type":"user","parent_tool_use_id":"toolu_send","message":{"content":[{"type":"tool_result","tool_use_id":"child-tool"}]}}"#,
        ] {
            let events = norm.normalize(crate::claude::wire::parse_frame(raw).unwrap(), false);
            assert!(!events.is_empty());
            assert!(events.iter().all(|e| matches!(e,
                AgentEvent::Subagent { parent_tool_use_id, .. } if parent_tool_use_id == "toolu_spawn"
            )), "{events:?}");
        }
    }

    #[tokio::test]
    async fn resumed_session_restores_task_ids_from_the_native_transcript() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("projects/encoded-project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("session-1.jsonl"), concat!(
            "not json\n",
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_spawn","name":"Agent","input":{"description":"scout"}}]}}"#,
            "\n",
            r#"{"type":"user","toolUseResult":{"agentId":"a1","status":"async_launched"},"message":{"content":[{"type":"tool_result","tool_use_id":"toolu_spawn"}]}}"#,
            "\n",
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_send","name":"SendMessage","input":{"to":"a1","message":"continue"}}]}}"#,
            "\n",
            r#"{"type":"user","toolUseResult":{"agentId":"a1"},"message":{"content":[{"type":"tool_result","tool_use_id":"toolu_send"}]}}"#,
            "\n",
            // An empty parent id is the parent's own record, as on the wire.
            r#"{"type":"assistant","parent_tool_use_id":"","message":{"content":[{"type":"tool_use","id":"toolu_empty","name":"Agent","input":{"description":"scout"}}]}}"#,
            "\n",
            r#"{"type":"user","parent_tool_use_id":"","toolUseResult":{"agentId":"a3"},"message":{"content":[{"type":"tool_result","tool_use_id":"toolu_empty"}]}}"#,
            "\n",
            r#"{"type":"assistant","parent_tool_use_id":"toolu_spawn","message":{"content":[{"type":"tool_use","id":"toolu_child","name":"Agent","input":{"description":"deeper"}}]}}"#,
            "\n",
            // A subagent's own nested spawn is not a chip on this chat.
            r#"{"type":"assistant","isSidechain":true,"message":{"content":[{"type":"tool_use","id":"toolu_nested","name":"Agent","input":{"description":"deeper"}}]}}"#,
            "\n",
            r#"{"type":"user","isSidechain":true,"toolUseResult":{"agentId":"a2"},"message":{"content":[{"type":"tool_result","tool_use_id":"toolu_nested"}]}}"#,
            "\n{torn tail"
        )).unwrap();
        let (mut norm, transcript) = Normalizer::for_resume(root.path(), "session-1").await;
        assert_eq!(transcript, Transcript::Conversation);
        assert!(!norm.agent_spawn_tools.contains("toolu_nested"));
        assert!(!norm.agent_tasks.contains_key("a2"));
        assert_eq!(
            norm.agent_tasks.get("a3").map(String::as_str),
            Some("toolu_empty")
        );
        assert!(!norm.agent_spawn_tools.contains("toolu_child"));
        // The revived process has no original spawn frame on its wire.
        norm.normalize(crate::claude::wire::parse_frame(
            r#"{"type":"system","subtype":"task_started","task_id":"a1","tool_use_id":"toolu_send","subagent_type":"general-purpose"}"#,
        ).unwrap(), false);
        let events = norm.normalize(crate::claude::wire::parse_frame(
            r#"{"type":"system","subtype":"task_notification","task_id":"a1","tool_use_id":"toolu_send","status":"completed"}"#,
        ).unwrap(), false);
        assert_eq!(
            events,
            vec![tag(
                "toolu_spawn",
                AgentEvent::Done {
                    status: DoneStatus::Completed,
                    result: None,
                    error: None,
                    session_id: None,
                }
            )]
        );
        assert!(!norm.saw_init, "history must not consume the live init");
        // Another config root may hold it: only the CLI can tell.
        let (missing, transcript) = Normalizer::for_resume(root.path(), "missing").await;
        assert!(missing.agent_tasks.is_empty());
        assert_eq!(transcript, Transcript::Unknown);
    }

    #[tokio::test]
    async fn a_transcript_without_conversation_cannot_be_resumed() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("projects/encoded-project");
        std::fs::create_dir_all(&project).unwrap();
        // What a run that died before its first reply leaves behind.
        std::fs::write(
            project.join("bare.jsonl"),
            concat!(
                r#"{"type":"queue-operation","operation":"enqueue","content":"{\"type\":\"user\"}"}"#,
                "\n",
                r#"{"type":"last-prompt","lastPrompt":"hi"}"#,
                "\n",
            ),
        )
        .unwrap();
        assert_eq!(
            Normalizer::for_resume(root.path(), "bare").await.1,
            Transcript::Empty
        );
        // A line that might have been conversation, cut short or not text:
        // the CLI decides.
        for (name, body) in [
            (
                "torn",
                &b"{\"type\":\"last-prompt\"}\n{\"type\":\"user\",\"mess"[..],
            ),
            ("garbled", &b"{\"type\":\"last-prompt\"}\n\xff\xfe\n"[..]),
        ] {
            std::fs::write(project.join(format!("{name}.jsonl")), body).unwrap();
            assert_eq!(
                Normalizer::for_resume(root.path(), name).await.1,
                Transcript::Unknown,
                "{name}"
            );
        }
        // No history at all: nothing can be said either way.
        let nowhere = tempfile::tempdir().unwrap();
        assert_eq!(
            Normalizer::for_resume(nowhere.path(), "bare").await.1,
            Transcript::Unknown
        );
    }

    #[test]
    fn a_forked_skill_becomes_a_spawn_when_its_task_starts() {
        // Shapes from a live 2.1.310 capture. A `context: fork` skill runs as
        // a subagent under its Skill call's id, and its `task_started` comes
        // before any of that traffic. An inline skill starts no task and
        // stays an ordinary tool.
        let feed = |norm: &mut Normalizer, raw: &str| {
            norm.normalize(
                crate::claude::wire::parse_frame(raw).expect("parses"),
                false,
            )
        };
        let skill_call = |id: &str, skill: &str| {
            format!(
                r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","id":"{id}","name":"Skill","input":{{"skill":"{skill}"}}}}]}}}}"#
            )
        };
        let task_started = |task: &str, tool: &str| {
            format!(
                r#"{{"type":"system","subtype":"task_started","task_id":"{task}","tool_use_id":"{tool}","subagent_type":"general-purpose","task_type":"local_agent","is_backgrounded":false}}"#
            )
        };
        let skill_text = r#"{"type":"user","parent_tool_use_id":"toolu_skill","message":{"role":"user","content":[{"type":"text","text":"Base directory for this skill: /p/.claude/skills/fanout"}]}}"#;
        let mut norm = Normalizer::new();
        let events = feed(&mut norm, &skill_call("toolu_skill", "fanout"));
        assert!(
            matches!(&events[0], AgentEvent::ToolCall { id, call } if id == "toolu_skill" && !call.is_subagent_spawn()),
            "{events:?}"
        );
        // Its task start turns the chip into a spawn, ahead of its traffic.
        assert_eq!(
            feed(&mut norm, &task_started("a1", "toolu_skill")),
            [AgentEvent::ToolCall {
                id: "toolu_skill".into(),
                call: ToolCall::Unknown {
                    name: "Agent: /fanout".into(),
                    input: Some(json!({"skill": "fanout"})),
                },
            }]
        );
        let events = feed(&mut norm, skill_text);
        assert!(
            matches!(&events[..], [AgentEvent::Subagent { parent_tool_use_id, event }]
                if parent_tool_use_id == "toolu_skill"
                    && matches!(event.as_ref(), AgentEvent::UserMessage { .. })),
            "its traffic passes as is: {events:?}"
        );
        let events = feed(
            &mut norm,
            r#"{"type":"system","subtype":"task_notification","task_id":"a1","tool_use_id":"toolu_skill","status":"completed"}"#,
        );
        assert!(
            matches!(&events[..], [AgentEvent::Subagent { parent_tool_use_id, event }]
                if parent_tool_use_id == "toolu_skill"
                    && matches!(event.as_ref(), AgentEvent::Done { status: DoneStatus::Completed, .. })),
            "it settles like any spawn: {events:?}"
        );
        // An agent the skill spawns starts a task and sends traffic too, but
        // its call is on the skill's own feed: nothing here is re-decoded.
        assert!(feed(&mut norm, &task_started("a2", "toolu_nested")).is_empty());
        assert!(matches!(
            &feed(
                &mut norm,
                r#"{"type":"assistant","parent_tool_use_id":"toolu_nested","message":{"content":[{"type":"text","text":"alpha"}]}}"#,
            )[..],
            [AgentEvent::Subagent { parent_tool_use_id, .. }] if parent_tool_use_id == "toolu_nested"
        ));
        // An inline skill's result comes back untagged, with no task start:
        // it stays a tool, and nothing waits on it any more.
        feed(&mut norm, &skill_call("toolu_inline", "lint"));
        feed(
            &mut norm,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_inline","content":"Launching skill: lint"}]}}"#,
        );
        assert!(norm.skill_calls.is_empty(), "{:?}", norm.skill_calls);
        // So a late task start for it re-decodes nothing.
        assert!(feed(&mut norm, &task_started("a3", "toolu_inline")).is_empty());
    }

    // `/fanout` typed as the prompt, in the shapes of a live 2.1.310 capture
    // (`live-2.1.310-typed-forked-command.jsonl`): a task start with no tool
    // id, its notification, then its held transcript, replayed under
    // `forked-command-fanout`.
    const TYPED_STARTED: &str = r#"{"type":"system","subtype":"task_started","task_id":"t1","description":"/fanout","subagent_type":"general-purpose","task_type":"local_agent","skip_transcript":true,"ambient":true,"prompt":"Fan out two agents.","is_backgrounded":false,"spawn_depth":1}"#;
    const TYPED_NOTIFIED: &str = r#"{"type":"system","subtype":"task_notification","task_id":"t1","status":"completed","summary":"/fanout","skip_transcript":true,"ambient":true}"#;
    const TYPED_ECHO: &str = r#"{"type":"user","parent_tool_use_id":"forked-command-fanout","message":{"role":"user","content":[{"type":"text","text":"Fan out two agents."}]}}"#;
    const TYPED_CALL: &str = r#"{"type":"assistant","parent_tool_use_id":"forked-command-fanout","message":{"content":[{"type":"tool_use","id":"toolu_alpha","name":"Agent","input":{"description":"alpha","prompt":"Reply alpha."}}]}}"#;
    const TYPED_RESULT: &str = r#"{"type":"user","parent_tool_use_id":"forked-command-fanout","message":{"content":[{"type":"tool_result","tool_use_id":"toolu_alpha"}]}}"#;
    const TURN_END: &str = r#"{"type":"result","subtype":"success","is_error":false,"result":"alpha bravo","session_id":"s1"}"#;
    const TYPED_CHIP: &str = "forked-command-fanout-t1";

    fn feed_one(norm: &mut Normalizer, raw: &str) -> Vec<AgentEvent> {
        norm.normalize(
            crate::claude::wire::parse_frame(raw).expect("parses"),
            false,
        )
    }

    /// How many of `events` feed `parent`'s transcript.
    fn routed_to(events: &[AgentEvent], parent: &str) -> usize {
        events
            .iter()
            .filter(|e| {
                matches!(e, AgentEvent::Subagent { parent_tool_use_id, .. } if parent_tool_use_id == parent)
            })
            .count()
    }

    fn typed_settled(status: DoneStatus) -> [AgentEvent; 2] {
        [
            tag(
                TYPED_CHIP,
                AgentEvent::Done {
                    status,
                    result: None,
                    error: None,
                    session_id: None,
                },
            ),
            empty_tool_result(TYPED_CHIP, status == DoneStatus::Errored),
        ]
    }

    #[test]
    fn a_typed_fork_is_a_spawn_chip_from_its_task_start() {
        let mut norm = Normalizer::new();
        let started = feed_one(&mut norm, TYPED_STARTED);
        assert_eq!(
            started,
            [
                AgentEvent::ToolCall {
                    id: TYPED_CHIP.into(),
                    call: ToolCall::Unknown {
                        name: "Agent: /fanout".into(),
                        input: Some(json!({"skill": "fanout"})),
                    },
                },
                tag(
                    TYPED_CHIP,
                    AgentEvent::UserMessage {
                        text: "Fan out two agents.".into()
                    }
                ),
            ]
        );
        assert!(
            matches!(&started[0], AgentEvent::ToolCall { call, .. } if call.is_subagent_spawn())
        );
        // A description of several words is named by its first. (Typed with
        // arguments, 2.1.310 still describes the bare command: see
        // `a_typed_forks_replayed_prompt_is_dropped_once`.)
        let mut norm = Normalizer::new();
        let started = feed_one(
            &mut norm,
            &TYPED_STARTED.replace(r#""/fanout""#, r#""/code-review low""#),
        );
        assert!(
            matches!(&started[0], AgentEvent::ToolCall { id, call: ToolCall::Unknown { name, .. } }
                if id == "forked-command-code-review-t1" && name == "Agent: /code-review"),
            "{started:?}"
        );
        // An agent task without a tool id that names no command is not one.
        let mut norm = Normalizer::new();
        assert!(
            feed_one(
                &mut norm,
                &TYPED_STARTED.replace(r#""/fanout""#, r#""Explore the repo""#)
            )
            .is_empty()
        );
        assert!(norm.typed_fork.is_none());
    }

    #[test]
    fn a_typed_forks_replay_feeds_its_chip_under_any_forked_command_id() {
        let mut norm = Normalizer::new();
        feed_one(&mut norm, TYPED_STARTED);
        // Notified before its replay: settled here, its tab would drop the
        // replay as stragglers.
        assert!(feed_one(&mut norm, TYPED_NOTIFIED).is_empty());
        for raw in [
            TYPED_CALL.to_owned(),
            // The name after the prefix "can differ from the one you typed".
            TYPED_CALL.replace("forked-command-fanout", "forked-command-plugin-fanout"),
            TYPED_RESULT.to_owned(),
            r#"{"type":"stream_event","parent_tool_use_id":"forked-command-fanout","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"alpha"}}}"#.to_owned(),
        ] {
            let events = feed_one(&mut norm, &raw);
            assert!(
                !events.is_empty() && routed_to(&events, TYPED_CHIP) == events.len(),
                "{raw}: {events:?}"
            );
        }
        // An agent it starts keeps its own transcript.
        let nested = feed_one(
            &mut norm,
            &TYPED_CALL.replace("forked-command-fanout", "toolu_alpha"),
        );
        assert_eq!(routed_to(&nested, "toolu_alpha"), 1, "{nested:?}");
    }

    #[test]
    fn a_typed_forks_replayed_prompt_is_dropped_once() {
        let mut norm = Normalizer::new();
        feed_one(&mut norm, TYPED_STARTED);
        // A tool result first leaves the echo to come.
        assert_eq!(routed_to(&feed_one(&mut norm, TYPED_RESULT), TYPED_CHIP), 1);
        assert!(
            feed_one(&mut norm, TYPED_ECHO).is_empty(),
            "the replay echoes the prompt the tab opened with"
        );
        // The same words again are the fork's own conversation.
        assert_eq!(
            feed_one(&mut norm, TYPED_ECHO),
            [tag(
                TYPED_CHIP,
                AgentEvent::UserMessage {
                    text: "Fan out two agents.".into()
                }
            )]
        );
        // `/fanout two words` (live 2.1.310): the start describes the bare
        // command, and its prompt and the echo both end with the arguments.
        let with_args = |raw: &str| {
            raw.replace(
                "Fan out two agents.",
                r"Fan out two agents.\n\n\nARGUMENTS: two words",
            )
        };
        let mut norm = Normalizer::new();
        let started = feed_one(&mut norm, &with_args(TYPED_STARTED));
        assert_eq!(
            started.get(1),
            Some(&tag(
                TYPED_CHIP,
                AgentEvent::UserMessage {
                    text: "Fan out two agents.\n\n\nARGUMENTS: two words".into()
                }
            )),
            "{started:?}"
        );
        assert!(feed_one(&mut norm, &with_args(TYPED_ECHO)).is_empty());
    }

    #[test]
    fn a_typed_fork_settles_once_just_before_its_turns_done() {
        let mut norm = Normalizer::new();
        feed_one(&mut norm, TYPED_STARTED);
        // Notified failed in a turn that completes: its own status wins.
        assert!(feed_one(&mut norm, &TYPED_NOTIFIED.replace("completed", "failed")).is_empty());
        feed_one(&mut norm, TYPED_CALL);
        let end = feed_one(&mut norm, TURN_END);
        let n = end.len();
        assert!(n >= 3, "{end:?}");
        assert_eq!(
            end[n - 3..n - 1],
            typed_settled(DoneStatus::Errored),
            "{end:?}"
        );
        assert!(
            matches!(
                end[n - 1],
                AgentEvent::Done {
                    status: DoneStatus::Completed,
                    ..
                }
            ),
            "{end:?}"
        );
        assert_eq!(routed_to(&end, TYPED_CHIP), 1, "{end:?}");
        // A late notification, and the next turn's end, settle nothing again.
        assert!(feed_one(&mut norm, TYPED_NOTIFIED).is_empty());
        assert!(!feed_one(&mut norm, TURN_END).iter().any(|e| matches!(
            e,
            AgentEvent::Subagent { .. } | AgentEvent::ToolResult { .. }
        )));
    }

    #[test]
    fn each_typed_run_of_a_command_is_its_own_chip() {
        let mut norm = Normalizer::new();
        for raw in [TYPED_STARTED, TYPED_NOTIFIED, TYPED_CALL, TURN_END] {
            feed_one(&mut norm, raw);
        }
        // The CLI replays every run of the command under the same id.
        let again = feed_one(
            &mut norm,
            &TYPED_STARTED.replace(r#""task_id":"t1""#, r#""task_id":"t2""#),
        );
        assert!(
            matches!(&again[0], AgentEvent::ToolCall { id, .. } if id == "forked-command-fanout-t2"),
            "{again:?}"
        );
        let call = feed_one(&mut norm, TYPED_CALL);
        assert_eq!(routed_to(&call, "forked-command-fanout-t2"), 1, "{call:?}");
    }

    #[test]
    fn a_second_typed_fork_settles_the_first() {
        let mut norm = Normalizer::new();
        feed_one(&mut norm, TYPED_STARTED);
        // No result between the two starts: the first must not run on.
        let second = feed_one(
            &mut norm,
            &TYPED_STARTED.replace(r#""task_id":"t1""#, r#""task_id":"t2""#),
        );
        assert_eq!(
            second[..2],
            typed_settled(DoneStatus::Interrupted),
            "{second:?}"
        );
        assert!(
            matches!(&second[2], AgentEvent::ToolCall { id, .. } if id == "forked-command-fanout-t2"),
            "{second:?}"
        );
        // The first's late notification finds no spawn.
        assert!(feed_one(&mut norm, TYPED_NOTIFIED).is_empty());
    }

    #[test]
    fn nothing_reaches_a_settled_typed_forks_chip() {
        let mut norm = Normalizer::new();
        for raw in [TYPED_STARTED, TYPED_NOTIFIED, TYPED_CALL, TURN_END] {
            feed_one(&mut norm, raw);
        }
        // Late replay frames keep the CLI's own id, which no chip carries:
        // they stay in the run journal. The echo routed to the chip would
        // read as a steer, and reopen it.
        for raw in [TYPED_ECHO, TYPED_CALL] {
            let late = feed_one(&mut norm, raw);
            assert!(
                !late.is_empty() && routed_to(&late, "forked-command-fanout") == late.len(),
                "{raw}: {late:?}"
            );
        }
    }

    #[test]
    fn an_interrupted_turn_settles_its_typed_fork_too() {
        // Stopped before any notification: settled as the turn ended.
        let mut norm = Normalizer::new();
        feed_one(&mut norm, TYPED_STARTED);
        let end = norm.normalize(crate::claude::wire::parse_frame(TURN_END).unwrap(), true);
        let n = end.len();
        assert_eq!(
            end[n - 3..n - 1],
            typed_settled(DoneStatus::Interrupted),
            "{end:?}"
        );
        assert!(matches!(
            end[n - 1],
            AgentEvent::Done {
                status: DoneStatus::Interrupted,
                ..
            }
        ));
        // A result line too torn to read still ends the turn, and its fork.
        let mut norm = Normalizer::new();
        feed_one(&mut norm, TYPED_STARTED);
        let end = feed_one(
            &mut norm,
            r#"{"type":"result","subtype":"error_during_execution","is_error":true,"errors":["#,
        );
        assert_eq!(end[..2], typed_settled(DoneStatus::Errored), "{end:?}");
        assert!(matches!(
            end[2..],
            [AgentEvent::Done {
                status: DoneStatus::Errored,
                ..
            }]
        ));
    }

    // `/f-slow-steps` typed as the prompt (three 20 s steps, live 2.1.310):
    // what stdout brought, and the fork's transcript as the CLI wrote it to
    // disk meanwhile.
    const SLOW: &str =
        include_str!("../../tests/fixtures/claude/live-2.1.310-typed-fork-slow-steps.jsonl");
    const SLOW_ON_DISK: &str = include_str!(
        "../../tests/fixtures/claude/live-2.1.310-typed-fork-slow-steps-transcript.jsonl"
    );
    const SLOW_CHIP: &str = "forked-command-f-slow-steps-ae74593bb0c051579";
    /// The slow fork's tab, past the prompt it opened with.
    const SLOW_TAB: [&str; 9] = [
        "thinking This is the f-slow-s",
        "call qByz",
        "result qByz",
        "thinking Step 1 returned \"ste",
        "call Y4gV",
        "result Y4gV",
        "call E8dg",
        "result E8dg",
        "text steps done",
    ];

    /// The slow fork started, and its transcript's records on disk.
    fn slow_fork() -> (Normalizer, Vec<Value>) {
        let mut norm = Normalizer::new();
        feed_one(&mut norm, SLOW.lines().next().unwrap());
        let records = SLOW_ON_DISK
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        (norm, records)
    }

    fn slow_replay() -> impl Iterator<Item = &'static str> {
        SLOW.lines()
            .filter(|line| line.contains(r#""parent_tool_use_id":"forked-command-"#))
    }

    /// What `events` add to the slow fork's tab.
    fn slow_tab(events: &[AgentEvent]) -> Vec<String> {
        events
            .iter()
            .map(|e| match e {
                AgentEvent::Subagent {
                    parent_tool_use_id,
                    event,
                } if parent_tool_use_id == SLOW_CHIP => match event.as_ref() {
                    AgentEvent::ReasoningDelta { text } => format!("thinking {:.20}", text),
                    AgentEvent::TextDelta { text } => format!("text {}", text.trim()),
                    AgentEvent::ToolCall { id, .. } => format!("call {}", &id[id.len() - 4..]),
                    AgentEvent::ToolResult { id, .. } => {
                        format!("result {}", &id[id.len() - 4..])
                    }
                    other => format!("{other:?}"),
                },
                other => format!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn a_typed_forks_transcript_on_disk_shows_its_messages_and_results_only() {
        let (mut norm, records) = slow_fork();
        assert_eq!(
            norm.fork_to_follow(),
            Some((
                SLOW_CHIP,
                "133a2e35-c338-4601-8108-99dcb7d09af2",
                "ae74593bb0c051579"
            ))
        );
        // Its prompt (the tab opened with it), a date attachment and an API
        // request record carrying message content show nothing.
        let shown: Vec<AgentEvent> = records
            .into_iter()
            .flat_map(|r| norm.fork_record(r))
            .collect();
        assert_eq!(slow_tab(&shown), SLOW_TAB);
        // Nor would user text: nothing steers a typed fork.
        let text = json!({"type": "user", "uuid": "u9", "message": {"role": "user",
            "content": [{"type": "text", "text": "Keep going."}]}});
        assert!(norm.fork_record(text).is_empty());
    }

    #[test]
    fn a_record_shows_once_whether_the_disk_or_the_replay_brings_it_first() {
        // Read off disk first: the replay repeats it under its uuid.
        let (mut norm, records) = slow_fork();
        let mut shown: Vec<AgentEvent> = records
            .into_iter()
            .flat_map(|r| norm.fork_record(r))
            .collect();
        for frame in slow_replay() {
            shown.extend(feed_one(&mut norm, frame));
        }
        assert_eq!(slow_tab(&shown), SLOW_TAB);
        // The fork ends between two reads: what the replay brought first is
        // not read again.
        let (mut norm, records) = slow_fork();
        let (before, after) = records.split_at(5);
        let mut shown: Vec<AgentEvent> = before
            .iter()
            .flat_map(|r| norm.fork_record(r.clone()))
            .collect();
        for frame in slow_replay() {
            shown.extend(feed_one(&mut norm, frame));
        }
        shown.extend(after.iter().flat_map(|r| norm.fork_record(r.clone())));
        assert_eq!(slow_tab(&shown), SLOW_TAB);
    }

    #[test]
    fn a_replay_that_repeats_nothing_read_off_disk_ends_the_reading() {
        let next_fork = SLOW
            .lines()
            .next()
            .unwrap()
            .replace("ae74593bb0c051579", "a2");
        let run = |uuids: &str| {
            let (mut norm, records) = slow_fork();
            records.into_iter().for_each(|r| {
                norm.fork_record(r);
            });
            let replayed: Vec<AgentEvent> = slow_replay()
                .flat_map(|f| feed_one(&mut norm, &f.replacen(r#""uuid":""#, uuids, 1)))
                .collect();
            feed_one(&mut norm, TURN_END);
            feed_one(&mut norm, &next_fork);
            (slow_tab(&replayed), norm.fork_to_follow().is_some())
        };
        // Repeated under the same uuids: nothing shows twice, and the next
        // fork is read too.
        assert_eq!(run(r#""uuid":""#), (Vec::<String>::new(), true));
        // Under other uuids it all showed twice: the next fork fills from its
        // replay alone.
        assert_eq!(
            run(r#""uuid":"x"#),
            (SLOW_TAB.map(String::from).to_vec(), false)
        );
    }

    #[test]
    fn shell_task_notification_never_settles_a_subagent() {
        // `Bash` with `run_in_background` settles through the SAME
        // `task_notification` subtype, carrying the Bash call's own id.
        // Tagging that Done bound a subagent ref onto an ordinary Run chip,
        // which then rendered as a spawn chip opening an empty, never-created
        // subagent doc (user report 2026-08-20).
        let mut norm = Normalizer::new();
        for raw in [
            // The shell task's start is already unmapped (no subagent_type)…
            r#"{"type":"system","subtype":"task_started","task_id":"bg1","tool_use_id":"toolu_bash","task_type":"local_bash"}"#,
            // …and the Bash call itself must not mark the id as a spawn.
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_bash","name":"Bash","input":{"command":"git clone …","run_in_background":true}}]}}"#,
        ] {
            let frame = crate::claude::wire::parse_frame(raw).expect("parses");
            norm.normalize(frame, false);
        }
        let done = crate::claude::wire::parse_frame(
            r#"{"type":"system","subtype":"task_notification","task_id":"bg1","tool_use_id":"toolu_bash","status":"completed"}"#,
        )
        .expect("parses");
        assert!(norm.normalize(done, false).is_empty());
    }

    #[test]
    fn subagent_assistant_blocks_emit_tagged_reasoning_text_and_calls() {
        // No tagged partial deltas exist on the 2.1.x wire: a subagent's text
        // and thinking arrive only as full blocks on its tagged assistant
        // frames. Each ends on a blank line, so blocks that fold together
        // stay apart; a signature-only thinking block carries nothing.
        let ev = normalize_one(
            r#"{"type":"assistant","parent_tool_use_id":"toolu_sub","message":{"content":[{"type":"thinking","thinking":"","signature":"sig"},{"type":"thinking","thinking":"Plan it. "},{"type":"thinking","thinking":"Then list."},{"type":"text","text":"working on it"},{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]}}"#,
        );
        let tagged = |event: AgentEvent| AgentEvent::Subagent {
            parent_tool_use_id: "toolu_sub".into(),
            event: Box::new(event),
        };
        assert_eq!(
            ev,
            [
                tagged(AgentEvent::ReasoningDelta {
                    text: "Plan it.\n\n".into()
                }),
                tagged(AgentEvent::ReasoningDelta {
                    text: "Then list.\n\n".into()
                }),
                tagged(AgentEvent::TextDelta {
                    text: "working on it\n\n".into()
                }),
                tagged(AgentEvent::ToolCall {
                    id: "t1".into(),
                    call: ToolCall::Exec {
                        command: "ls".into(),
                        description: None,
                    },
                }),
            ]
        );
    }

    #[test]
    fn wake_turn_init_is_deduped_but_second_result_still_emits_done() {
        // Live-verified 2.1.228 shape: background subagent → eager result,
        // then a second init (same session id) + second result on completion.
        let mut norm = Normalizer::new();
        let init = r#"{"type":"system","subtype":"init","model":"m","cwd":"/x","session_id":"s1"}"#;
        let frame = crate::claude::wire::parse_frame(init).unwrap();
        assert_eq!(norm.normalize(frame, false).len(), 1, "first init");
        let frame = crate::claude::wire::parse_frame(init).unwrap();
        assert!(
            norm.normalize(frame, false).is_empty(),
            "wake init deduped — SessionStarted is the fold's run boundary"
        );
        let result = r#"{"type":"result","subtype":"success","session_id":"s1"}"#;
        let frame = crate::claude::wire::parse_frame(result).unwrap();
        let events = norm.normalize(frame, false);
        assert!(
            matches!(
                events.last(),
                Some(AgentEvent::Done {
                    status: DoneStatus::Completed,
                    ..
                })
            ),
            "wake turn settles with its own Done"
        );
    }

    #[test]
    fn ede_diagnostics_never_surface_as_errors() {
        // The CLI's internal turn-accounting breadcrumbs must not become
        // transcript error parts (they showed up as raw red boxes).
        let done = result_done(
            r#"{"type":"result","subtype":"error_during_execution","errors":["[ede_diagnostic] result_type=user last_content_type=n/a stop_reason=null"]}"#,
        );
        match done {
            AgentEvent::Done { status, error, .. } => {
                assert_eq!(status, DoneStatus::Errored);
                assert_eq!(error, None, "diagnostic-only failure surfaces no text");
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn real_errors_survive_diagnostic_filtering() {
        let done = result_done(
            r#"{"type":"result","subtype":"error_during_execution","errors":["[ede_diagnostic] turn aborted (x) stop_reason=null","Something real broke"]}"#,
        );
        match done {
            AgentEvent::Done { error, .. } => {
                assert_eq!(error.as_deref(), Some("Something real broke"));
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    fn done_of(events: &[AgentEvent]) -> (DoneStatus, Option<String>) {
        match events.last() {
            Some(AgentEvent::Done { status, error, .. }) => (*status, error.clone()),
            other => panic!("no done: {other:?}"),
        }
    }

    #[test]
    fn api_failures_filed_as_success_end_errored() {
        // Live 2.1.309 with an invalid key: the assistant frame carries the
        // error code, and the result says `success` with `is_error`.
        let mut norm = Normalizer::new();
        let assistant = norm.normalize(
            crate::claude::wire::parse_frame(
                r#"{"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":"Invalid API key · Fix external API key"}]},"error":"authentication_failed","api_error_status":401}"#,
            )
            .unwrap(),
            false,
        );
        assert_eq!(
            assistant
                .iter()
                .filter(|e| matches!(e, AgentEvent::Error { .. }))
                .count(),
            1
        );
        let invalid_key = r#"{"type":"result","subtype":"success","is_error":true,"result":"Invalid API key · Fix external API key","terminal_reason":"api_error","api_error_status":401,"session_id":"s"}"#;
        let done = norm.normalize(
            crate::claude::wire::parse_frame(invalid_key).unwrap(),
            false,
        );
        // Errored, and the failure is not shown a second time.
        assert_eq!(done_of(&done), (DoneStatus::Errored, None));
        // Without the assistant's code, the result's own text is the error.
        assert_eq!(
            done_of(&normalize_one(invalid_key)),
            (
                DoneStatus::Errored,
                Some("Invalid API key · Fix external API key".into())
            )
        );

        let (status, error) = done_of(&normalize_one(
            r#"{"type":"result","subtype":"success","is_error":true,"result":"API Error: 429 rate_limit_error (resets 3pm)","api_error_status":429}"#,
        ));
        assert_eq!(status, DoneStatus::Errored);
        let error = error.unwrap();
        assert!(error.starts_with("Claude rate limit reached"), "{error}");
        assert!(error.contains("resets 3pm"), "{error}");

        let (_, error) = done_of(&normalize_one(
            r#"{"type":"result","subtype":"success","is_error":true,"result":"API Error: 529","api_error_status":529}"#,
        ));
        assert!(error.unwrap().contains("overloaded"));

        // A passing server fault the CLI filed as an ordinary success.
        for code in [500, 502, 503, 504] {
            let frame = format!(
                r#"{{"type":"result","subtype":"success","is_error":false,"result":"API Error: {code} upstream","api_error_status":{code}}}"#
            );
            let (status, error) = done_of(&normalize_one(&frame));
            assert_eq!(status, DoneStatus::Errored, "{frame}");
            let error = error.unwrap();
            assert!(
                error.starts_with(&format!("Claude's API answered with a server error ({code})")),
                "{error}"
            );
            assert!(error.contains("upstream"), "{error}");
        }
        // A gateway's signed request failure as the whole result.
        let (status, error) = done_of(&normalize_one(
            r#"{"type":"result","subtype":"success","is_error":false,"result":"\u26a0 request failed (code 503): {\"error\":{\"message\":\"every target failed\"}}"}"#,
        ));
        assert_eq!(status, DoneStatus::Errored);
        assert!(error.unwrap().contains("request failed (code 503)"));
        // Words about one, or a 4xx status the CLI did not mark, stay a reply.
        for answer in [
            r#"{"type":"result","subtype":"success","is_error":false,"result":"The gateway said \u26a0 request failed (code 503): busy, so I waited."}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"Done.","api_error_status":404}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"Here is the summary.","api_error_status":503}"#,
        ] {
            assert_eq!(done_of(&normalize_one(answer)).0, DoneStatus::Completed, "{answer}");
        }

        for full in [
            r#"{"type":"result","subtype":"success","is_error":true,"result":"Prompt is too long","terminal_reason":"prompt_too_long"}"#,
            r#"{"type":"result","subtype":"success","is_error":true,"result":"Prompt is too long"}"#,
        ] {
            let (status, error) = done_of(&normalize_one(full));
            assert_eq!(status, DoneStatus::Errored);
            assert!(error.unwrap().contains("/compact"), "{full}");
        }
    }

    fn errors_of(events: &[AgentEvent]) -> Vec<String> {
        events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::Error { message } => Some(message.clone()),
                AgentEvent::Subagent { event, .. } => match event.as_ref() {
                    AgentEvent::Error { message } => Some(format!("sub:{message}")),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    fn feed(norm: &mut Normalizer, raw: &str) -> Vec<AgentEvent> {
        norm.normalize(crate::claude::wire::parse_frame(raw).unwrap(), false)
    }

    const EMPTY_502: &str = "API Error: 502 upstream returned an empty completion on 2 targets; not trying further targets (last: empty completion from upstream).";

    /// A synthetic API-error assistant frame says what failed: its own words,
    /// not "Claude had a server error", and the result does not repeat them.
    #[test]
    fn a_synthetic_api_error_keeps_its_own_words() {
        let mut norm = Normalizer::new();
        let assistant = feed(
            &mut norm,
            &format!(
                r#"{{"type":"assistant","message":{{"model":"<synthetic>","content":[{{"type":"text","text":"{EMPTY_502}"}},{{"type":"text","text":"[ede_diagnostic] result_type=user stop_reason=null"}}]}},"error":"server_error"}}"#
            ),
        );
        assert_eq!(errors_of(&assistant), vec![EMPTY_502.to_owned()]);
        let done = feed(
            &mut norm,
            &format!(
                r#"{{"type":"result","subtype":"success","is_error":true,"result":"{EMPTY_502}","terminal_reason":"api_error","session_id":"s"}}"#
            ),
        );
        assert_eq!(done_of(&done), (DoneStatus::Errored, None));

        // A subagent's says the same, once: in its Error, not as text too.
        let sub = feed(
            &mut Normalizer::new(),
            &format!(
                r#"{{"type":"assistant","parent_tool_use_id":"toolu_1","message":{{"model":"<synthetic>","content":[{{"type":"text","text":"{EMPTY_502}"}}]}},"error":"server_error"}}"#
            ),
        );
        assert_eq!(errors_of(&sub), vec![format!("sub:{EMPTY_502}")]);
        assert!(!sub.iter().any(|e| matches!(e, AgentEvent::Subagent { event, .. } if matches!(event.as_ref(), AgentEvent::TextDelta { .. }))));

        // Codes the hub reads keep their headline in front of the words.
        let auth = feed(
            &mut Normalizer::new(),
            r#"{"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":"Invalid API key · Fix external API key"}]},"error":"authentication_failed"}"#,
        );
        assert_eq!(
            errors_of(&auth),
            vec!["Authentication failed — sign in to Claude again. Invalid API key · Fix external API key".to_owned()]
        );

        // Long words are bounded on a character boundary.
        let long = "é".repeat(2000);
        let bounded = feed(
            &mut Normalizer::new(),
            &format!(
                r#"{{"type":"assistant","message":{{"content":"{long}"}},"error":"server_error"}}"#
            ),
        );
        let said = &errors_of(&bounded)[0];
        assert!(
            said.ends_with('…') && said.len() <= API_ERROR_DETAIL_MOST + '…'.len_utf8(),
            "{}",
            said.len()
        );
    }

    /// pill-router refusing the request for what it holds (live 2.1.358, a
    /// PDF): the session has the prompt, said once, right ahead of the
    /// errored end, so the hub never sends it there again. By either
    /// refusal's words, in the message or the result alone; never for
    /// another failure, a turn that recovered, a subagent's own refusal, or
    /// the turn after.
    #[test]
    fn a_turn_refused_for_its_input_says_its_prompt_is_in_the_session() {
        let assistant = |words: &str, parent: &str| {
            format!(
                r#"{{"type":"assistant",{parent}"message":{{"model":"<synthetic>","content":[{{"type":"text","text":"{words}"}}]}},"error":"invalid_request"}}"#
            )
        };
        let failed = |words: &str| {
            format!(
                r#"{{"type":"result","subtype":"success","is_error":true,"result":"{words}","terminal_reason":"api_error","session_id":"s"}}"#
            )
        };
        let completed = r#"{"type":"result","subtype":"success","is_error":false,"result":"Done.","session_id":"s"}"#;
        let persisted = |events: &[AgentEvent]| {
            events
                .iter()
                .filter(|e| matches!(e, AgentEvent::PromptPersisted))
                .count()
        };
        const OTHER: &str = "API Error: 400 messages: at least one message is required";
        for refused in [
            "API Error: 400 model claude-media-5 cannot take pdf input on this route",
            "API Error: 400 model claude-media-5 has no target switched on that can take pdf input: one that can is disabled or paused by a $0 spend cap",
            "API Error: 400 model claude-media-5 has no target switched on that can take Anthropic-only content parts: one that can is disabled or paused by a $0 spend cap",
            // Refused over no media: the session is kept.
            "API Error: 400 model claude-media-5 cannot take Anthropic-only content parts on this route",
            "API Error: 400 model claude-media-5 cannot take conversation state on this route",
        ] {
            let mut norm = Normalizer::new();
            assert_eq!(
                persisted(&feed(&mut norm, &assistant(refused, ""))),
                0,
                "only at its end"
            );
            let end = feed(&mut norm, &failed(refused));
            assert!(
                matches!(
                    end.as_slice(),
                    [
                        ..,
                        AgentEvent::PromptPersisted,
                        AgentEvent::Done {
                            status: DoneStatus::Errored,
                            ..
                        }
                    ]
                ),
                "{end:?}"
            );
            assert_eq!(persisted(&end), 1, "{end:?}");
            // The next turn fails on something else: its own end says nothing.
            feed(&mut norm, &assistant(OTHER, ""));
            assert_eq!(persisted(&feed(&mut norm, &failed(OTHER))), 0);

            // Said by the result alone.
            assert_eq!(
                persisted(&feed(&mut Normalizer::new(), &failed(refused))),
                1,
                "{refused}"
            );

            // The turn got past it.
            let mut norm = Normalizer::new();
            feed(&mut norm, &assistant(refused, ""));
            assert_eq!(persisted(&feed(&mut norm, completed)), 0);

            // A subagent's request, not the turn's.
            let mut norm = Normalizer::new();
            feed(
                &mut norm,
                &assistant(refused, r#""parent_tool_use_id":"toolu_1","#),
            );
            assert_eq!(persisted(&feed(&mut norm, &failed(OTHER))), 0);
        }
    }

    /// The refusal said in the turn, then a result line that cannot be read:
    /// its errored end still says the prompt is in the session; a turn that
    /// was not refused, or did not fail, says nothing.
    #[test]
    fn an_unreadable_result_keeps_the_word_of_a_refused_input() {
        const REFUSED: &str = r#"{"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":"API Error: 400 model m cannot take pdf input on this route"}]},"error":"invalid_request"}"#;
        const FAILED: &str =
            r#"{"type":"result","subtype":"success","is_error":true,"usage":{"input_tokens":"x"}}"#;
        const ENDED: &str = r#"{"type":"result","subtype":"success","usage":{"input_tokens":"x"}}"#;
        let persisted = |events: &[AgentEvent]| {
            events
                .iter()
                .any(|e| matches!(e, AgentEvent::PromptPersisted))
        };
        let mut norm = Normalizer::new();
        feed(&mut norm, REFUSED);
        let end = feed(&mut norm, FAILED);
        assert!(
            matches!(
                end.as_slice(),
                [
                    ..,
                    AgentEvent::PromptPersisted,
                    AgentEvent::Done {
                        status: DoneStatus::Errored,
                        ..
                    }
                ]
            ),
            "{end:?}"
        );
        assert!(!persisted(&feed(&mut norm, FAILED)), "the turn after");
        assert!(!persisted(&feed(&mut Normalizer::new(), FAILED)));
        let mut norm = Normalizer::new();
        feed(&mut norm, REFUSED);
        assert!(!persisted(&feed(&mut norm, ENDED)));
    }

    /// A limit, an overload or a refused sign-in whose words quote the
    /// refusal never says the prompt is in the session: the hub waits, then
    /// sends it again. A reply that quotes it, on a turn that got past a
    /// `429` or `529`, is a reply; the CLI's own limit notices still fail.
    #[test]
    fn a_limit_that_quotes_a_refused_input_never_says_the_prompt_is_in_the_session() {
        const QUOTED: &str = "model m cannot take pdf input on this route";
        let persisted = |events: &[AgentEvent]| {
            events
                .iter()
                .any(|e| matches!(e, AgentEvent::PromptPersisted))
        };
        let result = |is_error: bool, status: u16, words: &str| {
            json!({"type":"result","subtype":"success","is_error":is_error,"api_error_status":status,"result":words,"session_id":"s"}).to_string()
        };
        for status in [429, 529] {
            for words in [
                format!("API Error: {status} {QUOTED}"),
                format!("You've hit your limit · resets 3pm\n{QUOTED}"),
                format!("Overloaded: {QUOTED}"),
            ] {
                for is_error in [true, false] {
                    let end = normalize_one(&result(is_error, status, &words));
                    assert_eq!(done_of(&end).0, DoneStatus::Errored, "{words}");
                    assert!(!persisted(&end), "{words}: {end:?}");
                }
            }
            for words in [
                "",
                "{\"type\":\"error\"}",
                "You've hit your limit · resets 3pm",
            ] {
                let end = normalize_one(&result(false, status, words));
                assert_eq!(done_of(&end).0, DoneStatus::Errored, "{status} {words:?}");
            }
            let reply = format!("The log says `{QUOTED}`: switch the target on.");
            let end = normalize_one(&result(false, status, &reply));
            assert_eq!(done_of(&end), (DoneStatus::Completed, None), "{end:?}");
            assert!(!persisted(&end), "{end:?}");
        }
        for (code, status) in [
            ("rate_limit", 429),
            ("overloaded", 529),
            ("authentication_failed", 401),
        ] {
            let mut norm = Normalizer::new();
            let words = format!("API Error: {status} {QUOTED}");
            feed(&mut norm, &json!({"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":words}]},"error":code}).to_string());
            let end = feed(&mut norm, &result(true, status, &words));
            assert_eq!(done_of(&end).0, DoneStatus::Errored, "{code}");
            assert!(!persisted(&end), "{code}: {end:?}");
        }
    }

    /// The pill.dev gateway refusing its own token (Claude Code 2.1.319
    /// honours `x-should-retry: false` and fails at once): the synthetic
    /// `authentication_failed` frame's words are the gateway's and stand
    /// alone, with no "sign in to Claude again" in front, no "Log in" is
    /// offered, and the turn ends errored. A provider's own
    /// `authentication_failed` keeps its sign-in headline.
    #[test]
    fn a_gateway_token_refusal_is_not_a_claude_sign_in() {
        use zeron_proto::run_errors::provider_problem;
        for (code, words) in [
            (
                "unknown_token",
                "pill.dev gateway: the token belongs to no thread",
            ),
            ("no_token", "pill.dev gateway: the request carries no token"),
            (
                "thread_ended",
                "pill.dev gateway: the token's thread has ended",
            ),
            (
                "turn_closed",
                "pill.dev gateway: the token's thread has no open turn",
            ),
        ] {
            let said = format!("Failed to authenticate. API Error: 401 {words} ({code})");
            let mut norm = Normalizer::new();
            let assistant = feed(
                &mut norm,
                &format!(
                    r#"{{"type":"assistant","message":{{"model":"<synthetic>","content":[{{"type":"text","text":"{said}"}}]}},"error":"authentication_failed","api_error_status":401}}"#
                ),
            );
            let errors = errors_of(&assistant);
            assert_eq!(errors, vec![said.clone()], "{code}");
            assert!(!errors[0].contains("sign in to Claude again"), "{code}");
            assert_eq!(provider_problem(&errors[0]), None, "{code}");
            let done = feed(
                &mut norm,
                &format!(
                    r#"{{"type":"result","subtype":"success","is_error":true,"result":"{said}","terminal_reason":"api_error","api_error_status":401,"session_id":"s"}}"#
                ),
            );
            assert_eq!(done_of(&done), (DoneStatus::Errored, None), "{code}");
        }

        // A provider's own refusal is still a Claude sign-in.
        let auth = feed(
            &mut Normalizer::new(),
            r#"{"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":"Failed to authenticate. API Error: 401 invalid x-api-key"}]},"error":"authentication_failed","api_error_status":401}"#,
        );
        let errors = errors_of(&auth);
        assert_eq!(
            errors,
            vec!["Authentication failed — sign in to Claude again. Failed to authenticate. API Error: 401 invalid x-api-key".to_owned()]
        );
        assert_eq!(
            provider_problem(&errors[0]),
            Some(zeron_proto::run_errors::ProviderProblem::SignedOut)
        );
    }

    /// With no words of its own (2.1.319 says "(no content)"), the code's
    /// wording stands, and a result whose own words say more still ends the
    /// turn with them. A result with only a headline adds nothing under it.
    #[test]
    fn a_generic_error_code_leaves_room_for_the_results_words() {
        let no_words = r#"{"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":"(no content)"}]},"error":"server_error"}"#;
        let mut norm = Normalizer::new();
        let assistant = feed(&mut norm, no_words);
        assert_eq!(
            errors_of(&assistant),
            vec!["Claude had a server error — try again.".to_owned()]
        );
        let done = feed(
            &mut norm,
            &format!(
                r#"{{"type":"result","subtype":"success","is_error":true,"result":"{EMPTY_502}","terminal_reason":"api_error","session_id":"s"}}"#
            ),
        );
        assert_eq!(
            done_of(&done),
            (DoneStatus::Errored, Some(EMPTY_502.to_owned()))
        );
        // The next turn starts clean.
        let next = feed(
            &mut norm,
            r#"{"type":"result","subtype":"success","result":"ok"}"#,
        );
        assert_eq!(done_of(&next), (DoneStatus::Completed, None));

        // A result with no words of its own ("Claude gave up after repeated
        // API errors.", a rate limit's headline) is not shown under the part.
        for result in [
            r#"{"type":"result","subtype":"success","is_error":true,"result":"","terminal_reason":"api_error"}"#,
            r#"{"type":"result","subtype":"success","is_error":true,"api_error_status":429}"#,
        ] {
            let mut norm = Normalizer::new();
            feed(&mut norm, no_words);
            assert_eq!(
                done_of(&feed(&mut norm, result)),
                (DoneStatus::Errored, None),
                "{result}"
            );
        }
    }

    /// The CLI's notice that Pill's own stop, interrupt or `now` steer
    /// aborted the model request is never an error part, nor text, on the
    /// main feed or a subagent's; any other synthetic API error still is.
    #[test]
    fn an_aborted_requests_notice_is_not_an_error() {
        let aborted = r#"{"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":"API Error: Request was aborted."}]},"error":"unknown"}"#;
        let mut norm = Normalizer::new();
        let out = feed(&mut norm, aborted);
        assert!(errors_of(&out).is_empty(), "{out:?}");
        assert!(
            !out.iter()
                .any(|e| matches!(e, AgentEvent::TextDelta { .. })),
            "{out:?}"
        );

        let frame: MessageFrame = serde_json::from_str(aborted).unwrap();
        let mut paths = std::collections::HashMap::new();
        assert!(subagent_message(&mut paths, "toolu_1", &frame).is_empty());

        let failed = r#"{"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":"API Error: Connection error."}]},"error":"unknown"}"#;
        let mut norm = Normalizer::new();
        assert_eq!(
            errors_of(&feed(&mut norm, failed)),
            vec!["API Error: Connection error.".to_owned()]
        );
    }

    /// The `error_during_execution` result with no `errors` that follows a
    /// suppressed abort notice ends the turn as a clean interrupt: no error
    /// part, no generic "The run ended with an error." on `Done`, whether
    /// Pill flagged the interrupt or only the result's `terminal_reason`
    /// says it aborted. Real errors and `error_max_*` still show.
    #[test]
    fn an_aborted_request_then_an_empty_error_result_is_a_clean_interrupt() {
        const ABORTED: &str = r#"{"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":"API Error: Request was aborted."}]},"error":"unknown"}"#;
        let parse = |raw: &str| crate::claude::wire::parse_frame(raw).expect("parses");
        let cases: [(bool, &str); 3] = [
            (
                true,
                r#"{"type":"result","subtype":"error_during_execution","is_error":true,"errors":[],"session_id":"s1"}"#,
            ),
            (
                false,
                r#"{"type":"result","subtype":"error_during_execution","is_error":true,"errors":[],"terminal_reason":"aborted_tools","session_id":"s1"}"#,
            ),
            (
                false,
                r#"{"type":"result","subtype":"error_during_execution","is_error":true,"errors":[],"terminal_reason":"aborted_streaming","session_id":"s1"}"#,
            ),
        ];
        for (interrupted, result) in cases {
            let mut norm = Normalizer::new();
            let mut out = norm.normalize(parse(ABORTED), interrupted);
            out.extend(norm.normalize(parse(result), interrupted));
            assert!(errors_of(&out).is_empty(), "{result}: {out:?}");
            let done: Vec<_> = out
                .iter()
                .filter_map(|e| match e {
                    AgentEvent::Done { status, error, .. } => Some((*status, error.clone())),
                    _ => None,
                })
                .collect();
            assert_eq!(
                done,
                vec![(DoneStatus::Interrupted, None)],
                "{interrupted} {result}"
            );
        }

        // A real error and a known run-failure subtype still show on an
        // interrupted end.
        let mut norm = Normalizer::new();
        let out = norm.normalize(
            parse(r#"{"type":"result","subtype":"error_during_execution","is_error":true,"errors":["disk full"],"session_id":"s1"}"#),
            true,
        );
        assert!(
            out.iter().any(|e| matches!(
                e,
                AgentEvent::Done { status: DoneStatus::Interrupted, error: Some(m), .. } if m == "disk full"
            )),
            "{out:?}"
        );
        let mut norm = Normalizer::new();
        let out = norm.normalize(
            parse(r#"{"type":"result","subtype":"error_max_turns","is_error":true,"errors":[],"session_id":"s1"}"#),
            true,
        );
        assert!(
            out.iter().any(|e| matches!(
                e,
                AgentEvent::Done { error: Some(m), .. } if *m == result_error_text("error_max_turns")
            )),
            "{out:?}"
        );
    }

    /// Text the model streamed before an error frame was its reply: the
    /// error part never repeats it. A `<synthetic>` frame's text is the
    /// CLI's own, even after a stream cut mid-block.
    #[test]
    fn streamed_text_is_never_taken_for_an_errors_words() {
        let delta = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Partial answer"}}}"#;
        let mut norm = Normalizer::new();
        feed(&mut norm, delta);
        let assistant = feed(
            &mut norm,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Partial answer"}]},"error":"max_output_tokens"}"#,
        );
        assert_eq!(
            errors_of(&assistant),
            vec!["The reply hit the maximum output length.".to_owned()]
        );

        // Cut mid-block, retried, then failed: the CLI's own words stand.
        let mut norm = Normalizer::new();
        feed(&mut norm, delta);
        feed(
            &mut norm,
            r#"{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"error_status":502,"error":"server_error"}"#,
        );
        let assistant = feed(
            &mut norm,
            &format!(
                r#"{{"type":"assistant","message":{{"model":"<synthetic>","content":[{{"type":"text","text":"{EMPTY_502}"}}]}},"error":"server_error"}}"#
            ),
        );
        assert!(
            errors_of(&assistant).contains(&EMPTY_502.to_owned()),
            "{:?}",
            errors_of(&assistant)
        );
    }

    /// Claude Code 2.1.319's refusal notice, as its `<synthetic>` frame says
    /// it.
    const CLI_REFUSAL: &str = "API Error: Claude Opus 5.5's safeguards flagged this message (https://www.anthropic.com/legal/aup). This sometimes happens with safe, normal conversations. Claude Code can't respond to this message with Claude Opus 5.5.\nTry rephrasing the request in a new session or change your model.\nRequest ID: req_011CVzQ4b8Xh2mJkLp9sTnRw";

    /// A 2.1.319 refusal frame, its text JSON-escaped.
    fn cli_refusal_frame(parent: Option<&str>, text: &str) -> String {
        json!({
            "type": "assistant",
            "message": {
                "id": "msg_01",
                "type": "message",
                "role": "assistant",
                "model": "<synthetic>",
                "stop_reason": "refusal",
                "stop_sequence": null,
                "usage": {"input_tokens": 0, "output_tokens": 0},
                "content": [{"type": "text", "text": text}]
            },
            "parent_tool_use_id": parent,
            "session_id": "s",
            "uuid": "u1",
            "error": "invalid_request"
        })
        .to_string()
    }

    /// P1-1: Claude Code 2.1.319 sends a refusal as a `<synthetic>` frame with
    /// `error: "invalid_request"` and `stop_reason: "refusal"`. It is a
    /// policy refusal, never "The request was rejected as invalid": plain
    /// words, then the CLI's own notice, and the turn ends errored with it
    /// shown once.
    #[test]
    fn a_claude_code_refusal_frame_is_a_policy_refusal() {
        let expected = format!("{POLICY_REFUSAL} {CLI_REFUSAL}");
        let mut norm = Normalizer::new();
        let assistant = feed(&mut norm, &cli_refusal_frame(None, CLI_REFUSAL));
        assert_eq!(errors_of(&assistant), vec![expected.clone()]);
        assert!(
            !assistant
                .iter()
                .any(|e| matches!(e, AgentEvent::TextDelta { .. }))
        );
        let result = json!({
            "type": "result",
            "subtype": "success",
            "is_error": true,
            "result": CLI_REFUSAL,
            "stop_reason": "refusal",
            "session_id": "s"
        })
        .to_string();
        assert_eq!(
            done_of(&feed(&mut norm, &result)),
            (DoneStatus::Errored, None)
        );

        // The other notice.
        let help = "API Error: Claude can't help with this. Start a new session to continue.\nLearn more: https://www.anthropic.com/legal/aup";
        let said = feed(&mut Normalizer::new(), &cli_refusal_frame(None, help));
        assert_eq!(errors_of(&said), vec![format!("{POLICY_REFUSAL} {help}")]);

        // A subagent's: in its Error, once, never as text too.
        let sub = feed(
            &mut Normalizer::new(),
            &cli_refusal_frame(Some("toolu_1"), CLI_REFUSAL),
        );
        assert_eq!(errors_of(&sub), vec![format!("sub:{expected}")]);
        assert!(!sub.iter().any(|e| matches!(
            e,
            AgentEvent::Subagent { event, .. } if matches!(event.as_ref(), AgentEvent::TextDelta { .. })
        )));

        // Refused with no words: the plain words alone.
        let bare = feed(
            &mut Normalizer::new(),
            &cli_refusal_frame(None, "(no content)"),
        );
        assert_eq!(errors_of(&bare), vec![POLICY_REFUSAL.to_owned()]);
    }

    /// An HTTP 200 policy refusal with nothing in it ends errored with plain
    /// words, never as a silent, empty completed turn.
    #[test]
    fn a_content_free_policy_refusal_ends_errored() {
        let mut norm = Normalizer::new();
        let assistant = feed(
            &mut norm,
            r#"{"type":"assistant","message":{"content":[{"type":"redacted_thinking","data":"x"}],"stop_reason":"refusal"}}"#,
        );
        assert_eq!(errors_of(&assistant), vec![POLICY_REFUSAL.to_owned()]);
        let done = feed(
            &mut norm,
            r#"{"type":"result","subtype":"success","result":"","session_id":"s"}"#,
        );
        assert_eq!(done_of(&done), (DoneStatus::Errored, None));

        // Said by the result alone, it is the turn's error.
        let (status, error) = done_of(&normalize_one(
            r#"{"type":"result","subtype":"success","result":"","stop_reason":"refusal"}"#,
        ));
        assert_eq!(
            (status, error.as_deref()),
            (DoneStatus::Errored, Some(POLICY_REFUSAL))
        );
        // Filed as an API failure with no words: still the refusal's words,
        // never "Claude's API request failed."
        let (status, error) = done_of(&normalize_one(
            r#"{"type":"result","subtype":"success","is_error":true,"result":"","stop_reason":"refusal"}"#,
        ));
        assert_eq!(
            (status, error.as_deref()),
            (DoneStatus::Errored, Some(POLICY_REFUSAL))
        );

        // A subagent refused with nothing said shows it too.
        let sub = feed(
            &mut Normalizer::new(),
            r#"{"type":"assistant","parent_tool_use_id":"toolu_1","message":{"content":[],"stop_reason":"refusal"}}"#,
        );
        assert_eq!(errors_of(&sub), vec![format!("sub:{POLICY_REFUSAL}")]);

        // A stopped turn stays stopped; an ordinary end stays completed.
        let mut norm = Normalizer::new();
        feed(
            &mut norm,
            r#"{"type":"assistant","message":{"content":[],"stop_reason":"refusal"}}"#,
        );
        let stopped = norm.normalize(
            crate::claude::wire::parse_frame(
                r#"{"type":"result","subtype":"success","terminal_reason":"aborted_streaming"}"#,
            )
            .unwrap(),
            false,
        );
        assert_eq!(done_of(&stopped).0, DoneStatus::Interrupted);
        assert_eq!(
            done_of(&normalize_one(
                r#"{"type":"result","subtype":"success","result":"hi","stop_reason":"end_turn"}"#
            )),
            (DoneStatus::Completed, None)
        );
    }

    // Frames of Claude Code 2.1.355 (2.1.351's are the same), captured from a
    // local mock API that refuses `claude-opus-5-6`: the ids left out.
    const REFUSED_DELTA: &str = r#"{"type":"stream_event","event":{"type":"message_delta","delta":{"stop_reason":"refusal","stop_sequence":null,"stop_details":{"type":"refusal","category":"cyber","explanation":"This request was flagged."}},"usage":{"output_tokens":3}},"parent_tool_use_id":null}"#;
    const RETRYING_NOTICE: &str = r#"{"type":"system","subtype":"informational","content":"Opus 5.6's safeguards stopped the response above \u00b7 continuing once with that noted","level":"notice"}"#;
    const REFUSAL_FALLBACK: &str = r#"{"type":"system","subtype":"model_refusal_fallback","trigger":"refusal","direction":"retry","scope":"session","original_model":"claude-opus-5-6","fallback_model":"claude-opus-4-8","request_id":null,"api_refusal_category":"cyber","api_refusal_explanation":"This request was flagged.","content":"Opus 5.6's safeguards flagged this message. Our intentionally broad safeguards allow us to deliver more capabilities faster, but can sometimes flag legitimate coding and cybersecurity tasks. Switched to Opus 4.8. You can learn more: https://support.claude.com/en/articles/8106465\n\nDetails: `[cyber]`"}"#;
    /// The refused response the CLI switched models on closes only after the
    /// switch, and after the fallback's error when that fails too.
    const LATE_REFUSED_DELTA: &str = r#"{"type":"stream_event","event":{"type":"message_delta","delta":{"container":null,"stop_details":null,"stop_reason":"refusal","stop_sequence":null},"usage":{"output_tokens":3}},"parent_tool_use_id":null}"#;
    const NO_FALLBACK_MODEL: &str = r#"{"type":"assistant","message":{"model":"<synthetic>","role":"assistant","stop_reason":"stop_sequence","stop_sequence":"","usage":{"input_tokens":0,"output_tokens":0},"content":[{"type":"text","text":"There's an issue with the selected model (claude-opus-4-8). It may not exist or you may not have access to it."}]},"parent_tool_use_id":null,"error":"model_not_found","is_api_error_message":true}"#;
    const NO_FALLBACK_RESULT: &str = r#"{"type":"result","subtype":"success","is_error":true,"stop_reason":"stop_sequence","terminal_reason":"api_error","safety_stops":2,"api_error_status":404,"result":"There's an issue with the selected model (claude-opus-4-8). It may not exist or you may not have access to it.","session_id":"s"}"#;
    const REQUEST_START: &str = r#"{"type":"stream_event","event":{"type":"message_start","message":{"model":"claude-opus-5-6"}},"parent_tool_use_id":null}"#;

    fn stopped_delta(reason: &str) -> String {
        json!({"type":"stream_event","event":{"type":"message_delta","delta":{"stop_reason":reason,"stop_sequence":null}},"parent_tool_use_id":null}).to_string()
    }

    /// The CLI's `<synthetic>` message for a failed call, and its result.
    fn failed_call(code: Option<&str>, status: u64, words: &str) -> [String; 2] {
        [
            json!({"type":"assistant","message":{"model":"<synthetic>","stop_reason":"stop_sequence","content":[{"type":"text","text":words}]},"parent_tool_use_id":null,"error":code,"is_api_error_message":true}).to_string(),
            json!({"type":"result","subtype":"success","is_error":true,"stop_reason":"stop_sequence","terminal_reason":"api_error","safety_stops":1,"api_error_status":status,"result":words,"session_id":"s"}).to_string(),
        ]
    }

    /// What a turn's frames tell the thread: its `Error` parts, and its end.
    fn turn_of(
        norm: &mut Normalizer,
        frames: &[&str],
    ) -> (Vec<String>, (DoneStatus, Option<String>)) {
        let events: Vec<AgentEvent> = frames.iter().flat_map(|raw| feed(norm, raw)).collect();
        (errors_of(&events), done_of(&events))
    }

    /// A coordinator reads what stopped the turn in the first 300 characters
    /// it is told (`HelperReport`), the failure after it last.
    fn assert_safety_stop(error: &str, notice: &str, tail: &str) {
        let head: String = error.chars().take(300).collect();
        assert!(
            head.starts_with(&format!("{POLICY_REFUSAL} Safety stop [cyber]: {notice}")),
            "{error}"
        );
        assert!(
            head.contains(tail.chars().take(8).collect::<String>().as_str()),
            "{error}"
        );
        assert!(error.contains(tail) && error.ends_with(')'), "{error}");
        assert!(!error.contains('\n'), "{error}");
    }

    const FALLBACK_FAILED: &str = "(Fallback to claude-opus-4-8 failed: The selected model isn't available. There's an issue with the selected model (claude-opus-4-8).";
    const FLAGGED: &str = "Opus 5.6's safeguards flagged this message.";

    /// A refusal whose retry is refused and whose fallback model is not there
    /// is a safety stop, told once; the session stays on that model, so the
    /// next turn's bare "model not found" is still that stop's.
    #[test]
    fn a_failed_refusal_fallback_is_told_as_the_safety_stop() {
        let mut norm = Normalizer::new();
        let (errors, done) = turn_of(
            &mut norm,
            &[
                REQUEST_START,
                REFUSED_DELTA,
                RETRYING_NOTICE,
                REQUEST_START,
                REFUSAL_FALLBACK,
                NO_FALLBACK_MODEL,
                LATE_REFUSED_DELTA,
                NO_FALLBACK_RESULT,
            ],
        );
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_safety_stop(&errors[0], FLAGGED, FALLBACK_FAILED);
        assert_eq!(done, (DoneStatus::Errored, None));

        for turn in 2..4 {
            let (again, done) = turn_of(&mut norm, &[NO_FALLBACK_MODEL, NO_FALLBACK_RESULT]);
            assert_eq!(again, errors, "turn {turn}");
            assert_eq!(done, (DoneStatus::Errored, None), "turn {turn}");
        }
        // Said by the result alone.
        let (none, (status, error)) = turn_of(&mut norm, &[NO_FALLBACK_RESULT]);
        assert!(none.is_empty(), "{none:?}");
        assert_eq!(status, DoneStatus::Errored);
        assert_safety_stop(
            &error.unwrap(),
            FLAGGED,
            "(Fallback to claude-opus-4-8 failed: There's an issue",
        );
        // Another model chosen: its errors are its own.
        norm.model_changed();
        let (errors, _) = turn_of(&mut norm, &[NO_FALLBACK_MODEL, NO_FALLBACK_RESULT]);
        assert!(
            errors[0].starts_with("The selected model isn't available."),
            "{errors:?}"
        );
    }

    /// The switch after an answered step of the same turn: the refused
    /// response has begun but not closed when the CLI says it.
    #[test]
    fn a_refusal_after_an_answered_step_is_told_too() {
        let mut norm = Normalizer::new();
        let step = stopped_delta("tool_use");
        let (errors, _) = turn_of(
            &mut norm,
            &[
                REFUSED_DELTA,
                RETRYING_NOTICE,
                REQUEST_START,
                &step,
                REQUEST_START,
                REFUSAL_FALLBACK,
                NO_FALLBACK_MODEL,
                LATE_REFUSED_DELTA,
                NO_FALLBACK_RESULT,
            ],
        );
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_safety_stop(&errors[0], FLAGGED, FALLBACK_FAILED);
        let (again, _) = turn_of(&mut norm, &[NO_FALLBACK_MODEL, NO_FALLBACK_RESULT]);
        assert_eq!(again, errors);
    }

    /// A single refusal whose retry fails, with no fallback model in it.
    #[test]
    fn a_failed_retry_after_a_safety_stop_is_told_as_the_stop() {
        const STOPPED: &str =
            "Opus 5.6's safeguards stopped the response above · continuing once with that noted";
        for (code, status, words, tail) in [
            (
                Some("model_not_found"),
                404,
                "no such model",
                "(Retry after safety stop failed: The selected model isn't available. no such model)",
            ),
            (
                Some("overloaded"),
                529,
                "API Error: 529 Overloaded",
                "(Retry after safety stop failed: Claude is overloaded right now",
            ),
            (
                Some("server_error"),
                502,
                "API Error: 502 Bad Gateway",
                "(Retry after safety stop failed: API Error: 502 Bad Gateway)",
            ),
            (
                None,
                500,
                "API Error: 500 oops",
                "(Retry after safety stop failed: API Error: 500 oops)",
            ),
        ] {
            let [assistant, result] = failed_call(code, status, words);
            let mut norm = Normalizer::new();
            let (errors, done) = turn_of(
                &mut norm,
                &[REFUSED_DELTA, RETRYING_NOTICE, &assistant, &result],
            );
            assert_eq!(errors.len(), 1, "{errors:?}");
            assert_safety_stop(&errors[0], STOPPED, tail);
            assert_eq!(done, (DoneStatus::Errored, None));
            // Nothing moved the session: the next turn's failure is its own.
            let (errors, _) = turn_of(&mut norm, &[&assistant, &result]);
            assert!(!errors[0].contains("Safety stop"), "{errors:?}");
        }
    }

    #[test]
    fn a_retry_that_answers_after_a_safety_stop_completes() {
        let mut norm = Normalizer::new();
        let end = stopped_delta("end_turn");
        let ok = r#"{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","terminal_reason":"completed","safety_stops":1,"result":"fine","session_id":"s"}"#;
        let (errors, done) = turn_of(
            &mut norm,
            &[REFUSED_DELTA, RETRYING_NOTICE, REQUEST_START, &end, ok],
        );
        assert_eq!((errors, done), (vec![], (DoneStatus::Completed, None)));
    }

    /// Once a model answered, a later failure of the turn is its own, however
    /// the CLI words what it got past.
    #[test]
    fn a_failure_after_an_answer_is_never_the_safety_stops() {
        for (code, status, words, expected) in [
            (
                "overloaded",
                529,
                "API Error: 529 Overloaded",
                "Claude is overloaded right now",
            ),
            (
                "server_error",
                502,
                "API Error: 502 Bad Gateway",
                "API Error: 502 Bad Gateway",
            ),
        ] {
            let [assistant, result] = failed_call(Some(code), status, words);
            for reason in ["tool_use", "max_tokens", "pause_turn", "end_turn"] {
                let step = stopped_delta(reason);
                for before in [
                    vec![REFUSED_DELTA, RETRYING_NOTICE, REQUEST_START, step.as_str()],
                    vec![
                        REFUSED_DELTA,
                        REFUSAL_FALLBACK,
                        LATE_REFUSED_DELTA,
                        REQUEST_START,
                        step.as_str(),
                    ],
                    // The switch told after its answer.
                    vec![
                        REQUEST_START,
                        step.as_str(),
                        REFUSAL_FALLBACK,
                        RETRYING_NOTICE,
                    ],
                ] {
                    let mut norm = Normalizer::new();
                    let mut frames = before.clone();
                    frames.extend([assistant.as_str(), result.as_str()]);
                    let (errors, done) = turn_of(&mut norm, &frames);
                    assert_eq!(errors.len(), 1, "{errors:?}");
                    assert!(errors[0].starts_with(expected), "{errors:?}");
                    assert_eq!(done, (DoneStatus::Errored, None));
                    // By the result alone: `safety_stops` is no word of now.
                    let mut frames = before;
                    frames.push(&result);
                    let (_, (_, error)) = turn_of(&mut Normalizer::new(), &frames);
                    let error = error.unwrap();
                    assert!(
                        !error.contains("Safety stop") && error.contains(words),
                        "{error}"
                    );
                }
            }
        }
    }

    /// A fallback model that answers ends the stop for the session too.
    #[test]
    fn a_fallback_that_answers_frees_later_turns() {
        let end = stopped_delta("end_turn");
        let ok = r#"{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","terminal_reason":"completed","safety_stops":2,"result":"fine","session_id":"s"}"#;
        let first: [&[&str]; 2] = [
            &[
                REFUSED_DELTA,
                RETRYING_NOTICE,
                REFUSAL_FALLBACK,
                LATE_REFUSED_DELTA,
                REQUEST_START,
                &end,
                ok,
            ],
            // With no stream event of its answer: the turn completed.
            &[REFUSED_DELTA, REFUSAL_FALLBACK, ok],
        ];
        for first in first {
            for (code, status) in [("rate_limit", 429), ("overloaded", 529)] {
                let mut norm = Normalizer::new();
                let (errors, done) = turn_of(&mut norm, first);
                assert_eq!((errors, done.0), (vec![], DoneStatus::Completed));
                let [assistant, result] = failed_call(Some(code), status, "API Error: try later");
                let (errors, _) = turn_of(&mut norm, &[&assistant, &result]);
                assert_eq!(
                    errors,
                    vec![format!(
                        "{} API Error: try later",
                        assistant_error_text(code)
                    )]
                );
                let (_, (_, error)) = turn_of(&mut norm, &[&result]);
                assert!(!error.unwrap().contains("Safety stop"));
            }
        }
    }

    /// A session left on a fallback model that never answered: a limit or a
    /// sign-in of a later turn, in the CLI's own message, is still its own.
    #[test]
    fn a_later_turns_own_limit_on_the_fallback_model_is_not_the_stop() {
        let mut norm = Normalizer::new();
        turn_of(
            &mut norm,
            &[
                REFUSED_DELTA,
                REFUSAL_FALLBACK,
                NO_FALLBACK_MODEL,
                NO_FALLBACK_RESULT,
            ],
        );
        for (code, status) in [("rate_limit", 429), ("authentication_failed", 401)] {
            let [assistant, result] = failed_call(Some(code), status, "API Error: no");
            let (errors, done) = turn_of(&mut norm, &[&assistant, &result]);
            assert_eq!(
                errors,
                vec![format!("{} API Error: no", assistant_error_text(code))]
            );
            assert_eq!(done, (DoneStatus::Errored, None));
        }
        // A full context is no word of the fallback model's.
        let full = r#"{"type":"result","subtype":"success","is_error":true,"terminal_reason":"prompt_too_long","safety_stops":2,"result":"Prompt is too long"}"#;
        assert_eq!(
            turn_of(&mut norm, &[full]).1.1.as_deref(),
            Some(CONTEXT_FULL)
        );
    }

    /// A session its safety stop left on `claude-opus-4-8`, which is not there.
    fn stuck_on_fallback() -> Normalizer {
        let mut norm = Normalizer::new();
        let (errors, _) = turn_of(
            &mut norm,
            &[
                &init_on("claude-opus-5-6"),
                REFUSED_DELTA,
                REFUSAL_FALLBACK,
                NO_FALLBACK_MODEL,
                NO_FALLBACK_RESULT,
            ],
        );
        assert_safety_stop(&errors[0], FLAGGED, FALLBACK_FAILED);
        norm
    }

    fn init_on(model: &str) -> String {
        json!({"type":"system","subtype":"init","model":model,"cwd":"/x","session_id":"s"})
            .to_string()
    }

    /// A later turn's bare error code is shown as itself, and the turn's end
    /// says the same: `safety_stops` never turns it into the stop.
    #[test]
    fn a_later_turns_bare_error_code_ends_as_it_was_shown() {
        for (code, status) in [("rate_limit", 429), ("authentication_failed", 401)] {
            let bare = json!({"type":"assistant","message":{"model":"<synthetic>","content":[]},"parent_tool_use_id":null,"error":code}).to_string();
            for words in ["", "API Error: try later"] {
                let [_, result] = failed_call(Some(code), status, words);
                let mut norm = stuck_on_fallback();
                let (errors, (done, error)) = turn_of(&mut norm, &[&bare, &result]);
                assert_eq!(errors, vec![assistant_error_text(code)], "{code} {words}");
                assert_eq!(done, DoneStatus::Errored);
                // The result's richer words still end the turn, as they are.
                assert_eq!(error.is_some(), !words.is_empty(), "{error:?}");
                assert!(
                    error.is_none_or(|e| e.contains(words) && !e.contains(POLICY_REFUSAL)),
                    "{code} {words}"
                );
                // With no part shown, the failure is the fallback model's.
                let (errors, (_, error)) = turn_of(&mut norm, &[&result]);
                assert!(errors.is_empty(), "{errors:?}");
                assert_safety_stop(
                    &error.unwrap(),
                    FLAGGED,
                    "(Fallback to claude-opus-4-8 failed: ",
                );
            }
        }
    }

    /// `/context`, `/usage` or a failed `/compact` completes with nothing
    /// asked of the fallback model: the session is still stuck on it. A turn
    /// that starts on another model is off it.
    #[test]
    fn a_local_command_leaves_the_session_on_its_fallback() {
        let local = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":"","session_id":"s"}"#;
        // A result line that will not parse, of a turn that went well.
        let torn = r#"{"type":"result","subtype":"success","is_error":false,"errors":7}"#;
        let [_, failed] = failed_call(None, 502, "API Error: 502 Bad Gateway");
        for command in [local, torn] {
            // The window a model id asks for makes no other model of it.
            for fallback in ["claude-opus-4-8", "claude-opus-4-8[1m]"] {
                let mut norm = stuck_on_fallback();
                let on_fallback = init_on(fallback);
                for _ in 0..2 {
                    let (errors, done) = turn_of(&mut norm, &[&on_fallback, command]);
                    assert_eq!((errors, done), (vec![], (DoneStatus::Completed, None)));
                }
                let (_, (_, error)) = turn_of(&mut norm, &[&on_fallback, &failed]);
                assert_safety_stop(
                    &error.unwrap(),
                    FLAGGED,
                    "(Fallback to claude-opus-4-8 failed: API Error: 502",
                );
                // `/model claude-opus-5-6`, typed.
                let (_, (_, error)) = turn_of(&mut norm, &[&init_on("claude-opus-5-6"), &failed]);
                assert_eq!(error.as_deref(), Some("API Error: 502 Bad Gateway"));
                let (_, (_, error)) = turn_of(&mut norm, &[&on_fallback, &failed]);
                assert_eq!(error.as_deref(), Some("API Error: 502 Bad Gateway"));
            }
        }
        // A real answer of the fallback model's frees it as before.
        let mut norm = stuck_on_fallback();
        let on_fallback = init_on("claude-opus-4-8");
        let end = stopped_delta("end_turn");
        turn_of(&mut norm, &[&on_fallback, REQUEST_START, &end, local]);
        let (_, (_, error)) = turn_of(&mut norm, &[&on_fallback, &failed]);
        assert_eq!(error.as_deref(), Some("API Error: 502 Bad Gateway"));
    }

    /// The fallback's own id may ask for a window (`[1m]`) that the turn's
    /// `init` leaves out, or the other way round: one model all the same.
    #[test]
    fn a_fallback_named_with_its_window_is_the_model_turns_start_on() {
        let local = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":"","session_id":"s"}"#;
        let [_, failed] = failed_call(None, 502, "API Error: 502 Bad Gateway");
        let windowed = REFUSAL_FALLBACK.replace(
            r#""fallback_model":"claude-opus-4-8""#,
            r#""fallback_model":"claude-opus-4-8[1m]""#,
        );
        assert_ne!(windowed, REFUSAL_FALLBACK);
        for started_on in ["claude-opus-4-8", "claude-opus-4-8[1m]"] {
            let mut norm = Normalizer::new();
            turn_of(
                &mut norm,
                &[
                    &init_on("claude-opus-5-6"),
                    REFUSED_DELTA,
                    &windowed,
                    NO_FALLBACK_RESULT,
                ],
            );
            let on_fallback = init_on(started_on);
            let (errors, done) = turn_of(&mut norm, &[&on_fallback, local]);
            assert_eq!((errors, done), (vec![], (DoneStatus::Completed, None)));
            let (_, (_, error)) = turn_of(&mut norm, &[&on_fallback, &failed]);
            assert_safety_stop(
                &error.unwrap(),
                FLAGGED,
                "(Fallback to claude-opus-4-8[1m] failed: API Error: 502",
            );
            // Another model is another model.
            let (_, (_, error)) = turn_of(&mut norm, &[&init_on("claude-opus-5-6"), &failed]);
            assert_eq!(error.as_deref(), Some("API Error: 502 Bad Gateway"));
        }
    }

    /// An error that names the fallback model is the stop's, whichever of the
    /// two asks for a window. One that names another model is its own.
    #[test]
    fn an_error_names_the_fallback_model_with_or_without_its_window() {
        let (bare, windowed) = ("claude-opus-4-8", "claude-opus-4-8[1m]");
        for (fallback, named, stops) in [
            (windowed, bare, true),
            (windowed, windowed, true),
            (bare, windowed, true),
            (windowed, "claude-haiku-5-5[1m]", false),
        ] {
            let mut norm = Normalizer::new();
            let switched = REFUSAL_FALLBACK.replace(
                r#""fallback_model":"claude-opus-4-8""#,
                &format!(r#""fallback_model":"{fallback}""#),
            );
            turn_of(&mut norm, &[REFUSED_DELTA, &switched, NO_FALLBACK_RESULT]);
            // No `model_not_found`: only its words say whose it is.
            let words = format!("API Error: 400 {named} is not enabled");
            let [assistant, result] = failed_call(Some("invalid_request"), 400, &words);
            let (errors, _) = turn_of(&mut norm, &[&assistant, &result]);
            assert_eq!(errors.len(), 1, "{errors:?}");
            assert!(errors[0].contains(&words), "{errors:?}");
            assert_eq!(
                errors[0].contains("Safety stop"),
                stops,
                "{fallback} {named}"
            );
        }
    }

    /// Whether a later turn's failed call is still told as the safety stop's.
    fn still_stuck(norm: &mut Normalizer) -> bool {
        let [_, failed] = failed_call(None, 502, "API Error: 502 Bad Gateway");
        let (_, (status, error)) = turn_of(norm, &[&init_on("claude-opus-4-8"), &failed]);
        assert_eq!(status, DoneStatus::Errored);
        let error = error.unwrap();
        let stuck = error.contains("Safety stop");
        assert!(stuck || error == "API Error: 502 Bad Gateway", "{error}");
        stuck
    }

    /// A compaction is a model call that worked: the fallback model is there,
    /// whether `/compact` asked for it or the CLI did. A subagent's says
    /// nothing of the session's model.
    #[test]
    fn a_compaction_on_the_fallback_model_frees_the_session() {
        let local = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":"","session_id":"s"}"#;
        let compacted = |parent: Value| {
            json!({"type":"system","subtype":"compact_boundary","parent_tool_use_id":parent,"compact_metadata":{"trigger":"manual","pre_tokens":120000,"post_tokens":9000}}).to_string()
        };
        for (parent, stuck) in [
            (Value::Null, false),
            (json!(""), false),
            (json!("toolu_1"), true),
        ] {
            let mut norm = stuck_on_fallback();
            let boundary = compacted(parent.clone());
            turn_of(&mut norm, &[&init_on("claude-opus-4-8"), &boundary, local]);
            assert_eq!(still_stuck(&mut norm), stuck, "{parent}");
        }
    }

    /// A compaction amid a turn is no answer to it: the refusal and the
    /// switch after it are still told, and hold for the next turn.
    #[test]
    fn a_refusal_after_a_compaction_of_the_same_turn_is_still_told() {
        let boundary = r#"{"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"auto","pre_tokens":180000,"post_tokens":9000}}"#;
        let mut norm = Normalizer::new();
        let (errors, _) = turn_of(
            &mut norm,
            &[
                &init_on("claude-opus-5-6"),
                boundary,
                REFUSAL_FALLBACK,
                NO_FALLBACK_MODEL,
                NO_FALLBACK_RESULT,
            ],
        );
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_safety_stop(&errors[0], FLAGGED, FALLBACK_FAILED);
        assert!(still_stuck(&mut norm));
    }

    /// A message of the typed fork's replay, by `model`.
    fn fork_said(model: &str) -> String {
        json!({"type":"assistant","parent_tool_use_id":"forked-command-fanout","message":{"model":model,"content":[{"type":"text","text":"alpha"}]}}).to_string()
    }

    /// A typed `/skill` that forks runs on the session's model with frames
    /// all its own: completed, the fallback model answered it. Its start and
    /// notification come ahead of the turn's `init` (live 2.1.310).
    #[test]
    fn a_completed_typed_fork_frees_the_session_from_its_fallback() {
        let on_fallback = init_on("claude-opus-4-8");
        let torn = r#"{"type":"result","subtype":"success","is_error":false,"errors":7}"#;
        let own = fork_said("claude-opus-4-8");
        let windowed = fork_said("claude-opus-4-8[1m]");
        let (on_fallback, own, windowed) = (on_fallback.as_str(), own.as_str(), windowed.as_str());
        for end in [TURN_END, torn] {
            for fork in [
                &[TYPED_NOTIFIED, on_fallback, own][..],
                &[TYPED_NOTIFIED, on_fallback, windowed],
                // Its transcript never replayed, or never notified: the turn
                // completed with it.
                &[TYPED_NOTIFIED, on_fallback],
                &[on_fallback, own],
            ] {
                let mut norm = stuck_on_fallback();
                let mut frames = vec![TYPED_STARTED];
                frames.extend(fork);
                frames.push(end);
                let (errors, (status, _)) = turn_of(&mut norm, &frames);
                assert_eq!((errors, status), (vec![], DoneStatus::Completed));
                assert!(!still_stuck(&mut norm), "{fork:?} {end}");
            }
        }
    }

    /// What a live typed fork's turn ends on, however the fork did: the CLI's
    /// own message, no error in it (2.1.310). No model's answer.
    const FORK_CLOSE: &str = r#"{"type":"assistant","message":{"model":"<synthetic>","role":"assistant","stop_reason":"end_turn","stop_sequence":null,"content":[{"type":"text","text":"alpha"}]},"parent_tool_use_id":null}"#;

    /// One answer of the fallback model's within a typed fork is enough, as
    /// one `message_delta` of the parent's is: the fork can fail and its turn
    /// be stopped after it.
    #[test]
    fn a_typed_forks_answer_frees_the_session_however_the_fork_ends() {
        let on_fallback = init_on("claude-opus-4-8");
        let step = fork_said("claude-opus-4-8")
            .replace(r#""content":"#, r#""stop_reason":"tool_use","content":"#);
        let [_, failed] = failed_call(None, 502, "API Error: 502 Bad Gateway");
        let aborted =
            r#"{"type":"result","subtype":"success","terminal_reason":"aborted_streaming"}"#;
        let notified = TYPED_NOTIFIED.replace("completed", "failed");
        for end in [TURN_END, failed.as_str(), aborted] {
            // Read off disk as it ran: a stop brings no replay.
            let mut norm = stuck_on_fallback();
            feed(&mut norm, TYPED_STARTED);
            norm.fork_record(serde_json::from_str(&step).unwrap());
            let (_, (_, error)) = turn_of(&mut norm, &[&on_fallback, end]);
            // The turn's own failure is already no stop's.
            assert!(error.is_none_or(|e| !e.contains("Safety stop")), "{end}");
            assert!(!still_stuck(&mut norm), "disk {end}");
            // Brought by the replay of a fork that failed.
            let mut norm = stuck_on_fallback();
            turn_of(
                &mut norm,
                &[
                    TYPED_STARTED,
                    &notified,
                    &on_fallback,
                    &fork_said("claude-opus-4-8"),
                    end,
                ],
            );
            assert!(!still_stuck(&mut norm), "replay {end}");
        }
    }

    /// The live capture of a typed fork's whole turn, on a session stuck on
    /// its fallback: it frees the session when that model ran the fork, not
    /// when the skill named another.
    #[test]
    fn a_live_typed_forks_turn_frees_the_session_only_by_the_fallback_model() {
        for (ran, stuck) in [("claude-opus-4-8", false), ("claude-haiku-5-5", true)] {
            let mut norm = stuck_on_fallback();
            let mut closed = false;
            for raw in SLOW.lines() {
                let raw = if raw.contains(r#""subtype":"init""#) {
                    init_on("claude-opus-4-8")
                } else {
                    raw.replace("claude-haiku-5-5", ran)
                };
                closed |= raw.contains("<synthetic>") && raw.contains("end_turn");
                feed(&mut norm, &raw);
            }
            assert!(closed, "the capture ends on the CLI's own message");
            assert_eq!(still_stuck(&mut norm), stuck, "{ran}");
        }
    }

    /// A typed fork that failed or was stopped before any message of its
    /// answered nothing, whatever its turn's end says; nor did one of a turn
    /// that failed or was stopped.
    #[test]
    fn a_typed_fork_that_did_not_complete_leaves_the_session_on_its_fallback() {
        let on_fallback = init_on("claude-opus-4-8");
        let torn = r#"{"type":"result","subtype":"success","is_error":false,"errors":7}"#;
        for status in ["failed", "killed"] {
            let notified = TYPED_NOTIFIED.replace("completed", status);
            for end in [TURN_END, torn] {
                for rest in [
                    &[on_fallback.as_str()][..],
                    &[on_fallback.as_str(), FORK_CLOSE],
                    // A turn that never said its model.
                    &[],
                    &[FORK_CLOSE],
                ] {
                    let mut norm = stuck_on_fallback();
                    let mut frames = vec![TYPED_STARTED, notified.as_str()];
                    frames.extend(rest);
                    frames.push(end);
                    let (_, (turn, _)) = turn_of(&mut norm, &frames);
                    assert_eq!(turn, DoneStatus::Completed);
                    assert!(still_stuck(&mut norm), "{status} {rest:?} {end}");
                }
            }
        }
        let [_, failed] = failed_call(None, 502, "API Error: 502 Bad Gateway");
        let aborted =
            r#"{"type":"result","subtype":"success","terminal_reason":"aborted_streaming"}"#;
        for end in [failed.as_str(), aborted] {
            let mut norm = stuck_on_fallback();
            let (_, (turn, _)) = turn_of(
                &mut norm,
                &[TYPED_STARTED, TYPED_NOTIFIED, &on_fallback, end],
            );
            assert_ne!(turn, DoneStatus::Completed);
            assert!(still_stuck(&mut norm), "{end}");
        }
    }

    /// A skill can name its own model, and a fork can end `completed` on a
    /// call that failed: neither is a word of the fallback model's. Read off
    /// disk or replayed, its messages say so. A refusal only the disk tells.
    #[test]
    fn a_typed_fork_another_model_answered_leaves_the_session_on_its_fallback() {
        let on_fallback = init_on("claude-opus-4-8");
        let failed = NO_FALLBACK_MODEL.replace(
            r#""parent_tool_use_id":null"#,
            r#""parent_tool_use_id":"forked-command-fanout""#,
        );
        let stopped = |reason: &str| {
            fork_said("claude-opus-4-8").replace(
                r#""content":"#,
                &format!(r#""stop_reason":{reason},"content":"#),
            )
        };
        // One record, as the disk has it and as its replay does.
        let (refused, replayed) = (stopped(r#""refusal""#), stopped("null"));
        let (other, own) = (fork_said("claude-haiku-5-5"), fork_said("claude-opus-4-8"));
        let (other, own, failed) = (other.as_str(), own.as_str(), failed.as_str());
        let both = &[false, true][..];
        for (said, stuck, places) in [
            (vec![other], true, both),
            (vec![failed], true, both),
            (vec![refused.as_str()], true, &[true]),
            (vec![replayed.as_str()], false, &[false]),
            // One answer of its is enough.
            (vec![own, failed], false, both),
            (vec![other, own], false, both),
        ] {
            for &from_disk in places {
                let mut norm = stuck_on_fallback();
                feed(&mut norm, TYPED_STARTED);
                if from_disk {
                    for raw in &said {
                        norm.fork_record(serde_json::from_str(raw).unwrap());
                    }
                }
                let mut frames = vec![TYPED_NOTIFIED, on_fallback.as_str()];
                if !from_disk {
                    frames.extend(&said);
                }
                frames.extend([FORK_CLOSE, TURN_END]);
                turn_of(&mut norm, &frames);
                assert_eq!(still_stuck(&mut norm), stuck, "{said:?} disk={from_disk}");
            }
        }
    }

    /// Of two typed forks in one turn, the one that settles with it speaks.
    #[test]
    fn the_last_typed_fork_of_a_turn_says_whether_the_fallback_answered() {
        let second = TYPED_STARTED.replace(r#""task_id":"t1""#, r#""task_id":"t2""#);
        for (status, stuck) in [("completed", false), ("failed", true)] {
            let notified = TYPED_NOTIFIED
                .replace(r#""task_id":"t1""#, r#""task_id":"t2""#)
                .replace("completed", status);
            let mut norm = stuck_on_fallback();
            turn_of(
                &mut norm,
                &[
                    TYPED_STARTED,
                    &second,
                    &notified,
                    &init_on("claude-opus-4-8"),
                    TURN_END,
                ],
            );
            assert_eq!(still_stuck(&mut norm), stuck, "{status}");
        }
    }

    /// Said once the model has answered, it is about a stop got past.
    #[test]
    fn a_refusal_with_no_fallback_told_after_an_answer_is_ignored() {
        let none = r#"{"type":"system","subtype":"model_refusal_no_fallback","api_refusal_category":"cyber","content":"Opus 5.6 stopped here."}"#;
        let step = stopped_delta("tool_use");
        let [assistant, result] = failed_call(Some("rate_limit"), 429, "API Error: try later");
        let answered = [REFUSED_DELTA, REQUEST_START, step.as_str(), none];
        let mut frames = answered.to_vec();
        frames.extend([assistant.as_str(), result.as_str()]);
        let (errors, done) = turn_of(&mut Normalizer::new(), &frames);
        assert_eq!(
            errors,
            vec![format!(
                "{} API Error: try later",
                assistant_error_text("rate_limit")
            )]
        );
        assert_eq!(done, (DoneStatus::Errored, None));
        let mut frames = answered.to_vec();
        frames.push(&result);
        let (_, (_, error)) = turn_of(&mut Normalizer::new(), &frames);
        let error = error.unwrap();
        assert!(!error.contains(POLICY_REFUSAL), "{error}");
    }

    /// Whichever comes first, the safeguards' notice is the stop's.
    #[test]
    fn the_safeguards_notice_wins_over_an_unrelated_one() {
        const UNRELATED: &str = r#"{"type":"system","subtype":"informational","content":"A new version is available.","level":"notice"}"#;
        let [assistant, result] = failed_call(Some("server_error"), 502, "API Error: 502 oops");
        for notices in [[UNRELATED, RETRYING_NOTICE], [RETRYING_NOTICE, UNRELATED]] {
            let (errors, _) = turn_of(
                &mut Normalizer::new(),
                &[REFUSED_DELTA, notices[0], notices[1], &assistant, &result],
            );
            assert_eq!(errors.len(), 1, "{errors:?}");
            assert_safety_stop(
                &errors[0],
                "Opus 5.6's safeguards stopped the response above",
                "(Retry after safety stop failed: API Error: 502 oops)",
            );
        }
    }

    /// The person's Stop in the middle of the fallback answers nothing: the
    /// next turn's failure on that model is still the safety stop's.
    #[test]
    fn a_stop_during_the_fallback_leaves_the_session_on_it() {
        let stopped =
            r#"{"type":"result","subtype":"error_during_execution","is_error":true,"errors":[]}"#;
        // Each turn says the model it starts on: the refused one its own,
        // the next one the fallback the CLI stayed on.
        let refused_on = init_on("claude-opus-5-6");
        let next_on = init_on("claude-opus-4-8");
        for next in [
            &[next_on.as_str(), NO_FALLBACK_MODEL, NO_FALLBACK_RESULT][..],
            &[next_on.as_str(), NO_FALLBACK_RESULT],
        ] {
            let mut norm = Normalizer::new();
            for raw in [refused_on.as_str(), REFUSED_DELTA, REFUSAL_FALLBACK] {
                feed(&mut norm, raw);
            }
            let end = norm.normalize(crate::claude::wire::parse_frame(stopped).unwrap(), true);
            assert_eq!(done_of(&end), (DoneStatus::Interrupted, None));

            let (mut errors, (status, error)) = turn_of(&mut norm, next);
            errors.extend(error);
            assert_eq!((errors.len(), status), (1, DoneStatus::Errored));
            assert_safety_stop(&errors[0], FLAGGED, "(Fallback to claude-opus-4-8 failed: ");
        }
    }

    /// An empty `parent_tool_use_id` is the parent's own frame everywhere.
    #[test]
    fn an_empty_parent_id_is_no_subagents() {
        let own = |raw: &str| {
            let mut frame: Value = serde_json::from_str(raw).unwrap();
            frame["parent_tool_use_id"] = json!("");
            frame.to_string()
        };
        let text = own(
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"hi"}}}"#,
        );
        assert!(matches!(
            &feed(&mut Normalizer::new(), &text)[..],
            [AgentEvent::TextDelta { text }] if text == "hi"
        ));
        let result = own(
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","is_error":false}]}}"#,
        );
        assert!(matches!(
            &feed(&mut Normalizer::new(), &result)[..],
            [AgentEvent::ToolResult { .. }]
        ));
        let frames = [REFUSED_DELTA, REFUSAL_FALLBACK, NO_FALLBACK_MODEL].map(own);
        let mut frames: Vec<&str> = frames.iter().map(String::as_str).collect();
        frames.push(NO_FALLBACK_RESULT);
        let (errors, _) = turn_of(&mut Normalizer::new(), &frames);
        assert_safety_stop(&errors[0], FLAGGED, FALLBACK_FAILED);
    }

    /// The refusal stays the turn's error: the last one said is what the
    /// thread keeps (`Merge` in pill/crates/node/src/entries.rs).
    #[test]
    fn nothing_after_a_told_refusal_takes_its_place() {
        let refused = cli_refusal_frame(None, CLI_REFUSAL);
        let told = vec![format!("{POLICY_REFUSAL} {CLI_REFUSAL}")];
        let [_, failed] = failed_call(None, 502, "API Error: 502 Bad Gateway");
        let limit = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","rateLimitType":"five_hour"}}"#;
        let retrying = r#"{"type":"system","subtype":"api_retry","attempt":3,"max_retries":10,"error_status":529}"#;
        let died = r#"{"type":"result","subtype":"error_during_execution","is_error":true,"errors":["model not found"]}"#;
        for result in [NO_FALLBACK_RESULT, failed.as_str(), died] {
            let (errors, done) = turn_of(
                &mut Normalizer::new(),
                &[&refused, NO_FALLBACK_MODEL, limit, retrying, result],
            );
            assert_eq!(errors, told, "{result}");
            assert_eq!(done, (DoneStatus::Errored, None), "{result}");
        }
    }

    /// With no message of the CLI's own for the failed fallback, the turn's
    /// end says it all.
    #[test]
    fn a_result_alone_tells_the_safety_stop_and_its_failed_fallback() {
        for before in [
            &[REFUSAL_FALLBACK][..],
            &[
                REFUSED_DELTA,
                RETRYING_NOTICE,
                REFUSAL_FALLBACK,
                LATE_REFUSED_DELTA,
            ],
        ] {
            let mut frames = before.to_vec();
            frames.push(NO_FALLBACK_RESULT);
            let (errors, (status, error)) = turn_of(&mut Normalizer::new(), &frames);
            assert!(errors.is_empty(), "{errors:?}");
            assert_eq!(status, DoneStatus::Errored);
            assert_safety_stop(
                &error.unwrap(),
                FLAGGED,
                "(Fallback to claude-opus-4-8 failed: There's an issue",
            );
        }
        let died = r#"{"type":"result","subtype":"error_during_execution","is_error":true,"errors":["it broke"]}"#;
        let (_, (_, error)) = turn_of(&mut Normalizer::new(), &[REFUSAL_FALLBACK, died]);
        assert_safety_stop(
            &error.unwrap(),
            FLAGGED,
            "(Fallback to claude-opus-4-8 failed: it broke)",
        );
        // A line that will not parse still ends it so.
        let torn = r#"{"type":"result","subtype":"success","is_error":true,"errors":7}"#;
        let (_, (_, error)) = turn_of(&mut Normalizer::new(), &[REFUSAL_FALLBACK, torn]);
        assert_safety_stop(
            &error.unwrap(),
            FLAGGED,
            "(Fallback to claude-opus-4-8 failed: Claude's result",
        );
        // The person's own stop is no failure.
        let stopped =
            r#"{"type":"result","subtype":"success","terminal_reason":"aborted_streaming"}"#;
        let (errors, done) = turn_of(
            &mut Normalizer::new(),
            &[REFUSED_DELTA, REFUSAL_FALLBACK, stopped],
        );
        assert_eq!((errors, done), (vec![], (DoneStatus::Interrupted, None)));
    }

    /// Refused for good with no fallback: the stop alone, no failure after it.
    #[test]
    fn a_refusal_with_no_fallback_says_its_category() {
        let none = r#"{"type":"system","subtype":"model_refusal_no_fallback","api_refusal_category":"bio","api_refusal_explanation":null,"content":"Opus 5.6 stopped here."}"#;
        let end = r#"{"type":"result","subtype":"success","is_error":false,"stop_reason":"refusal","result":""}"#;
        let expected = format!("{POLICY_REFUSAL} Safety stop [bio]: Opus 5.6 stopped here.");
        for end in [
            end.to_owned(),
            end.replace("\"is_error\":false", "\"is_error\":true"),
        ] {
            let (_, (status, error)) = turn_of(&mut Normalizer::new(), &[none, &end]);
            assert_eq!(
                (status, error),
                (DoneStatus::Errored, Some(expected.clone()))
            );
        }
        let explained = turn_of(&mut Normalizer::new(), &[REFUSED_DELTA, end]).1.1;
        assert_eq!(
            explained,
            Some(format!(
                "{POLICY_REFUSAL} Safety stop [cyber]: This request was flagged."
            ))
        );
    }

    #[test]
    fn a_subagents_safety_stop_is_not_its_parents() {
        let sub = |raw: &str| {
            let mut frame: Value = serde_json::from_str(raw).unwrap();
            frame["parent_tool_use_id"] = json!("toolu_1");
            frame.to_string()
        };
        // `local`: a subagent's or a side question's, tagged or not.
        let local = REFUSAL_FALLBACK.replace(r#""scope":"session""#, r#""scope":"local""#);
        let tagged = [
            sub(REFUSED_DELTA),
            sub(RETRYING_NOTICE),
            sub(REFUSAL_FALLBACK),
            local,
        ];
        let mut frames: Vec<&str> = tagged.iter().map(String::as_str).collect();
        frames.extend([NO_FALLBACK_MODEL, NO_FALLBACK_RESULT]);
        let mut norm = Normalizer::new();
        for _ in 0..2 {
            let (errors, _) = turn_of(&mut norm, &frames);
            assert_eq!(errors.len(), 1, "{errors:?}");
            assert!(
                errors[0].starts_with("The selected model isn't available."),
                "{errors:?}"
            );
        }
        // Nor does a subagent's answer end the parent's.
        let answered = sub(&stopped_delta("end_turn"));
        let (errors, _) = turn_of(
            &mut Normalizer::new(),
            &[
                REFUSED_DELTA,
                REFUSAL_FALLBACK,
                &answered,
                NO_FALLBACK_MODEL,
                NO_FALLBACK_RESULT,
            ],
        );
        assert_safety_stop(&errors[0], FLAGGED, FALLBACK_FAILED);
    }

    /// The process retired for a sign-in its fallback model was refused ends
    /// the turn as the safety stop: a fresh process would meet it again.
    #[test]
    fn a_fallback_refused_a_sign_in_retires_with_the_safety_stop() {
        let retry = |attempt: u64| {
            json!({"type":"system","subtype":"api_retry","attempt":attempt,"max_retries":10,"error_status":401,"error":"authentication_failed"}).to_string()
        };
        let mut norm = Normalizer::new();
        for raw in [REFUSED_DELTA, REFUSAL_FALLBACK, &retry(1), &retry(2)] {
            feed(&mut norm, raw);
        }
        let reason = norm.take_retire_reason().unwrap();
        assert_safety_stop(
            &reason,
            FLAGGED,
            "(Fallback to claude-opus-4-8 failed: Authentication failed",
        );
    }

    /// However long the words, the notice comes first and both are cut.
    #[test]
    fn a_safety_stops_words_are_bounded() {
        let long = "é".repeat(4_000);
        let stop = SafetyStop {
            category: Some(long.clone()),
            notice: Some(long.clone()),
            fallback_model: Some("m".into()),
            ..SafetyStop::default()
        };
        let said = stop.message(Some(&long));
        let head = said.find(" (Fallback to m failed: ").unwrap();
        assert!(said[..head].chars().count() <= REFUSAL_HEAD_MOST, "{said}");
        assert!(
            said.len() <= 2 * REFUSAL_HEAD_MOST + REFUSAL_TAIL_MOST + 40,
            "{}",
            said.len()
        );
        assert_eq!(SafetyStop::default().message(None), POLICY_REFUSAL);
        assert_eq!(
            SafetyStop::default().message(Some("x")),
            format!("{POLICY_REFUSAL} Safety stop. (Retry after safety stop failed: x)")
        );
    }

    #[test]
    fn terminal_reasons_decide_how_a_success_ended() {
        for (raw, expected) in [
            (
                r#"{"type":"result","subtype":"success","is_error":false,"result":"hi","terminal_reason":"completed"}"#,
                DoneStatus::Completed,
            ),
            (
                r#"{"type":"result","subtype":"success","is_error":false,"terminal_reason":"aborted_streaming"}"#,
                DoneStatus::Interrupted,
            ),
            (
                r#"{"type":"result","subtype":"error_during_execution","is_error":true,"terminal_reason":"aborted_tools","errors":[]}"#,
                DoneStatus::Interrupted,
            ),
            (
                r#"{"type":"result","subtype":"success","is_error":false,"terminal_reason":"budget_exhausted"}"#,
                DoneStatus::Errored,
            ),
        ] {
            assert_eq!(done_of(&normalize_one(raw)).0, expected, "{raw}");
        }
    }

    /// A long wait before the next attempt (a server's `retry-after` of 30
    /// s, the gateway's for accounts not answering) is said at the second
    /// attempt, once; a short one still waits for the third.
    #[test]
    fn a_long_retry_wait_is_noticed_from_the_second_attempt() {
        let retry = |norm: &mut Normalizer, attempt: u32, delay: &str| {
            norm.normalize(
                crate::claude::wire::parse_frame(&format!(
                    r#"{{"type":"system","subtype":"api_retry","attempt":{attempt},"max_retries":10,"retry_delay_ms":{delay},"error_status":503,"error":"server_error"}}"#
                ))
                .unwrap(),
                false,
            )
        };
        let notices = |events: &[AgentEvent]| {
            events
                .iter()
                .filter(|e| matches!(e, AgentEvent::Error { message } if message.contains("still retrying")))
                .count()
        };
        let mut norm = Normalizer::new();
        assert_eq!(notices(&retry(&mut norm, 1, "30000.0")), 0, "a first attempt says nothing");
        let second = retry(&mut norm, 2, "30000.0");
        assert_eq!(notices(&second), 1, "{second:?}");
        assert!(matches!(
            &second[..],
            [AgentEvent::ReasoningDelta { .. }, AgentEvent::Error { message }]
                if message.contains("2 of 10")
        ), "{second:?}");
        assert_eq!(notices(&retry(&mut norm, 3, "30000.0")), 0, "once");
        assert_eq!(notices(&retry(&mut norm, 4, "4000.0")), 0, "once");

        // Exactly the long wait counts as one.
        let mut norm = Normalizer::new();
        assert_eq!(notices(&retry(&mut norm, 2, "15000")), 1);

        // A short wait: the third attempt, as before.
        let mut norm = Normalizer::new();
        assert_eq!(notices(&retry(&mut norm, 1, "4000.0")), 0);
        assert_eq!(notices(&retry(&mut norm, 2, "4000.0")), 0, "a short wait at the second says nothing");
        assert_eq!(notices(&retry(&mut norm, 3, "4000.0")), 1);

        // No wait said: the third attempt, as before.
        let mut norm = Normalizer::new();
        let unsaid = |norm: &mut Normalizer, attempt: u32| {
            norm.normalize(
                crate::claude::wire::parse_frame(&format!(
                    r#"{{"type":"system","subtype":"api_retry","attempt":{attempt},"max_retries":10,"error_status":503,"error":"server_error"}}"#
                ))
                .unwrap(),
                false,
            )
        };
        assert_eq!(notices(&unsaid(&mut norm, 2)), 0);
        assert_eq!(notices(&unsaid(&mut norm, 3)), 1);
    }

    /// An API error the CLI says as a message of its own, marked
    /// `isApiErrorMessage` with no `error` code (a gateway's 503 its SDK gave
    /// up on): its words are the turn's error, shown once and not again at
    /// the result, and never the model's reply. The same in a subagent. An
    /// aborted request's notice is still the cancel echoed: nothing.
    #[test]
    fn an_api_error_message_with_no_code_is_shown_as_the_error() {
        const SAID: &str = "API Error: 503 pill.dev gateway: every account that serves `claude-opus-5-5` is not answering right now";
        let errors = |events: &[AgentEvent]| -> Vec<String> {
            events
                .iter()
                .filter_map(|e| match e {
                    AgentEvent::Error { message } => Some(message.clone()),
                    _ => None,
                })
                .collect()
        };
        for spelling in ["isApiErrorMessage", "is_api_error_message"] {
            let mut norm = Normalizer::new();
            let frame = format!(
                r#"{{"type":"assistant","parent_tool_use_id":null,"message":{{"model":"<synthetic>","role":"assistant","content":[{{"type":"text","text":"{SAID}"}}]}},"{spelling}":true}}"#
            );
            let events = retry_frame(&mut norm, &frame);
            assert_eq!(errors(&events), [SAID], "{spelling}: {events:?}");
            assert!(
                !events.iter().any(|e| matches!(e, AgentEvent::TextDelta { .. })),
                "{spelling}: never the reply: {events:?}"
            );
            // Shown: the result does not say it again.
            let done = retry_frame(
                &mut norm,
                &format!(
                    r#"{{"type":"result","subtype":"success","is_error":true,"result":"{SAID}","api_error_status":503,"session_id":"s"}}"#
                ),
            );
            assert_eq!(done_of(&done), (DoneStatus::Errored, None), "{spelling}");
        }

        // Not marked, no code: a plain message, as before.
        let mut norm = Normalizer::new();
        let plain = retry_frame(
            &mut norm,
            r#"{"type":"assistant","parent_tool_use_id":null,"message":{"model":"claude-opus-5-5","content":[{"type":"text","text":"hello"}]}}"#,
        );
        assert!(errors(&plain).is_empty(), "{plain:?}");

        // An aborted request's notice, marked so: still nothing.
        let mut norm = Normalizer::new();
        let aborted = retry_frame(
            &mut norm,
            r#"{"type":"assistant","parent_tool_use_id":null,"message":{"model":"<synthetic>","content":[{"type":"text","text":"API Error: Request was aborted."}]},"isApiErrorMessage":true}"#,
        );
        assert!(errors(&aborted).is_empty(), "{aborted:?}");

        // In a subagent: its error, attributed, its words never its text.
        let mut norm = Normalizer::new();
        let sub = retry_frame(
            &mut norm,
            &format!(
                r#"{{"type":"assistant","parent_tool_use_id":"toolu_sub","message":{{"model":"<synthetic>","content":[{{"type":"text","text":"{SAID}"}}]}},"isApiErrorMessage":true}}"#
            ),
        );
        assert_eq!(sub.len(), 1, "{sub:?}");
        assert!(
            matches!(&sub[0], AgentEvent::Subagent { parent_tool_use_id, event }
                if parent_tool_use_id == "toolu_sub"
                    && matches!(event.as_ref(), AgentEvent::Error { message } if message == SAID)),
            "{sub:?}"
        );
        // A subagent's aborted request: nothing.
        let mut norm = Normalizer::new();
        let sub_aborted = retry_frame(
            &mut norm,
            r#"{"type":"assistant","parent_tool_use_id":"toolu_sub","message":{"model":"<synthetic>","content":[{"type":"text","text":"API Error: Request was aborted."}]},"isApiErrorMessage":true}"#,
        );
        assert!(sub_aborted.is_empty(), "{sub_aborted:?}");
    }

    #[test]
    fn an_unreadable_result_ends_the_turn() {
        let ok =
            normalize_one(r#"{"type":"result","subtype":"success","usage":{"input_tokens":"x"}}"#);
        assert_eq!(done_of(&ok), (DoneStatus::Completed, None));
        let failed = normalize_one(
            r#"{"type":"result","subtype":"success","is_error":true,"usage":{"input_tokens":"x"}}"#,
        );
        assert_eq!(done_of(&failed).0, DoneStatus::Errored);
        assert!(done_of(&failed).1.is_some());
    }

    #[test]
    fn api_retries_keep_the_turn_alive_and_are_noticed_once() {
        let mut norm = Normalizer::new();
        let retry = |norm: &mut Normalizer, attempt: u32| {
            norm.normalize(
                crate::claude::wire::parse_frame(&format!(
                    r#"{{"type":"system","subtype":"api_retry","attempt":{attempt},"max_retries":10,"retry_delay_ms":4000,"error_status":529,"error":"overloaded"}}"#
                ))
                .unwrap(),
                false,
            )
        };
        let heartbeat = AgentEvent::ReasoningDelta {
            text: String::new(),
        };
        // Nothing streamed: nothing to take back, the turn only kept alive.
        assert_eq!(retry(&mut norm, 1), vec![heartbeat.clone()]);
        assert_eq!(retry(&mut norm, 2), vec![heartbeat.clone()]);
        let third = retry(&mut norm, 3);
        assert!(matches!(
            &third[..],
            [AgentEvent::ReasoningDelta { .. }, AgentEvent::Error { message }]
                if message.contains("overloaded") && message.contains("3 of 10")
        ));
        assert_eq!(retry(&mut norm, 4), vec![heartbeat.clone()]);
        // The next turn may notice its own retries.
        norm.normalize(
            crate::claude::wire::parse_frame(r#"{"type":"result","subtype":"success"}"#).unwrap(),
            false,
        );
        assert_eq!(retry(&mut norm, 3).len(), 2);
    }

    fn retry_frame(norm: &mut Normalizer, raw: &str) -> Vec<AgentEvent> {
        norm.normalize(crate::claude::wire::parse_frame(raw).unwrap(), false)
    }

    /// Frames through a fresh normalizer and the doc fold: the reply's parts
    /// as `(kind, text or id)`.
    fn folded_reply(frames: &[&str]) -> Vec<(String, String)> {
        let mut norm = Normalizer::new();
        let mut parts = Vec::new();
        for raw in frames {
            for event in retry_frame(&mut norm, raw) {
                zeron_doc::fold_event_into_parts(&mut parts, &event);
            }
        }
        parts
            .iter()
            .map(|p| match p {
                zeron_doc::MessagePart::Text { text, .. } => ("text".into(), text.clone()),
                zeron_doc::MessagePart::Reasoning { text, .. } => {
                    ("reasoning".into(), text.clone())
                }
                zeron_doc::MessagePart::Tool { id, .. } => ("tool".into(), id.clone()),
                zeron_doc::MessagePart::Error { message, .. } => ("error".into(), message.clone()),
                other => ("other".into(), other.id().to_owned()),
            })
            .collect()
    }

    const PARTIAL_THINKING: &str = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"hmm"}}}"#;
    const PARTIAL_TEXT: &str = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"PARTIAL-TRUNC"}}}"#;
    const RETRY_502: &str = r#"{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"retry_delay_ms":520.0,"error_status":502,"error":"server_error","session_id":"s"}"#;
    const RETRIED_TEXT: &str = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"1241"}}}"#;
    const RETRIED_MESSAGE: &str =
        r#"{"type":"assistant","message":{"content":[{"type":"text","text":"1241"}]}}"#;

    /// WS3: a stream cut mid-reply, then the CLI's `api_retry`: the reply is
    /// the retried answer alone, never `PARTIAL-TRUNC1241`.
    #[test]
    fn an_api_retry_drops_what_the_cut_stream_said() {
        assert_eq!(
            folded_reply(&[
                PARTIAL_THINKING,
                PARTIAL_TEXT,
                RETRY_502,
                RETRIED_TEXT,
                RETRIED_MESSAGE,
                r#"{"type":"result","subtype":"success","result":"1241"}"#,
            ]),
            vec![("text".to_owned(), "1241".to_owned())]
        );
    }

    /// The retry re-sends the request after the last tool result: the step
    /// before it (its words, the call and its result) stays.
    #[test]
    fn an_api_retry_keeps_the_finished_step_before_it() {
        let call = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Checking files..."},{"type":"tool_use","id":"toolu_1","name":"Read","input":{"file_path":"src/lib.rs"}}]}}"#;
        let result = r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"fn main() {}","is_error":false}]}}"#;
        let said = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Checking files..."}}}"#;
        assert_eq!(
            folded_reply(&[
                said,
                call,
                result,
                PARTIAL_THINKING,
                PARTIAL_TEXT,
                RETRY_502,
                RETRIED_TEXT,
                RETRIED_MESSAGE,
            ]),
            vec![
                ("text".to_owned(), "Checking files...".to_owned()),
                ("tool".to_owned(), "toolu_1".to_owned()),
                ("text".to_owned(), "1241".to_owned()),
            ]
        );
    }

    /// A subagent's own retry, where the CLI tags it, rewinds only the
    /// subagent's transcript: the parent's words stay.
    #[test]
    fn a_tagged_api_retry_rewinds_only_its_subagent() {
        let mut norm = Normalizer::new();
        retry_frame(&mut norm, PARTIAL_TEXT);
        let out = retry_frame(
            &mut norm,
            r#"{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"error_status":529,"error":"overloaded","parent_tool_use_id":"toolu_sub"}"#,
        );
        assert!(out.contains(&AgentEvent::Subagent {
            parent_tool_use_id: "toolu_sub".into(),
            event: Box::new(AgentEvent::AttemptReset),
        }));
        assert!(!out.contains(&AgentEvent::AttemptReset));
    }

    const MESSAGE_START: &str = r#"{"type":"stream_event","event":{"type":"message_start","message":{"id":"msg_2","role":"assistant","content":[]}}}"#;
    const MESSAGE_STOP: &str = r#"{"type":"stream_event","event":{"type":"message_stop"}}"#;
    const RETRY_529: &str = r#"{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10,"retry_delay_ms":2000.0,"error_status":529,"error":"overloaded","session_id":"s"}"#;

    /// A request that finished whole (its `message_stop`), then the next
    /// request of the same turn (a Stop hook's continuation) refused at its
    /// start (529) and retried: nothing of it streamed, so nothing is taken
    /// back, and the finished request's answer stays.
    #[test]
    fn a_retry_at_a_requests_start_keeps_the_finished_answer() {
        let done = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Done."}}}"#;
        let more = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":" More."}}}"#;
        let mut norm = Normalizer::new();
        let mut events = Vec::new();
        for raw in [MESSAGE_START, done, MESSAGE_STOP, RETRY_529, RETRY_529] {
            events.extend(retry_frame(&mut norm, raw));
        }
        assert!(!events.contains(&AgentEvent::AttemptReset), "{events:?}");
        assert_eq!(
            folded_reply(&[
                MESSAGE_START,
                done,
                MESSAGE_STOP,
                RETRY_529,
                MESSAGE_START,
                more,
                MESSAGE_STOP
            ]),
            vec![("text".to_owned(), "Done. More.".to_owned())]
        );
        // A new request's own start clears it too: one cut before a word
        // streamed takes nothing back either.
        let mut norm = Normalizer::new();
        retry_frame(&mut norm, PARTIAL_TEXT);
        retry_frame(&mut norm, MESSAGE_START);
        assert!(!retry_frame(&mut norm, RETRY_529).contains(&AgentEvent::AttemptReset));
    }

    /// A cut stream is taken back once: the retries that follow it, the
    /// retried request having streamed nothing yet, take nothing more.
    #[test]
    fn a_cut_stream_is_taken_back_once() {
        let mut norm = Normalizer::new();
        retry_frame(&mut norm, MESSAGE_START);
        retry_frame(&mut norm, PARTIAL_TEXT);
        assert!(retry_frame(&mut norm, RETRY_502).contains(&AgentEvent::AttemptReset));
        assert!(!retry_frame(&mut norm, RETRY_502).contains(&AgentEvent::AttemptReset));
        // The retried request streams and is cut again: taken back again.
        retry_frame(&mut norm, MESSAGE_START);
        retry_frame(&mut norm, PARTIAL_THINKING);
        assert!(retry_frame(&mut norm, RETRY_502).contains(&AgentEvent::AttemptReset));
    }

    fn api_retry(norm: &mut Normalizer, attempt: u32, status: u32, error: &str) -> Vec<AgentEvent> {
        retry_frame(
            norm,
            &format!(
                r#"{{"type":"system","subtype":"api_retry","attempt":{attempt},"max_retries":10,"retry_delay_ms":500,"error_status":{status},"error":"{error}"}}"#
            ),
        )
    }

    /// Wave L1: a process whose calls keep being refused a sign-in is
    /// retired at its second refusal in a row, not after ten.
    #[test]
    fn a_sign_in_refused_twice_in_a_row_retires_the_process() {
        let heartbeat = vec![AgentEvent::ReasoningDelta {
            text: String::new(),
        }];
        let mut norm = Normalizer::new();
        // The first refusal: the CLI renews or re-reads its sign-in and tries
        // again. Kept alive, nothing shown.
        assert_eq!(
            api_retry(&mut norm, 1, 401, "authentication_failed"),
            heartbeat
        );
        assert!(!norm.take_sign_in_refused());
        // Refused again: retired, once.
        assert_eq!(
            api_retry(&mut norm, 2, 401, "authentication_failed"),
            heartbeat
        );
        assert!(norm.take_sign_in_refused());
        assert!(!norm.take_sign_in_refused(), "taken once");
        // A refusal said by its error kind alone, with no status, counts too.
        let mut norm = Normalizer::new();
        let no_status = |norm: &mut Normalizer, attempt: u32| {
            retry_frame(
                norm,
                &format!(
                    r#"{{"type":"system","subtype":"api_retry","attempt":{attempt},"max_retries":10,"error":"authentication_failed"}}"#
                ),
            )
        };
        no_status(&mut norm, 1);
        no_status(&mut norm, 2);
        assert!(norm.take_sign_in_refused());
        // Refusals with no attempt said count in a row.
        let mut norm = Normalizer::new();
        let unnumbered = r#"{"type":"system","subtype":"api_retry","error_status":401,"error":"authentication_failed"}"#;
        retry_frame(&mut norm, unnumbered);
        assert!(!norm.take_sign_in_refused());
        retry_frame(&mut norm, unnumbered);
        assert!(norm.take_sign_in_refused());
    }

    /// Counted per call: two calls each refused once (each at its attempt 1)
    /// never add up; a call's own retry refused again does.
    #[test]
    fn refusals_of_different_calls_never_add_up() {
        let mut norm = Normalizer::new();
        api_retry(&mut norm, 1, 401, "authentication_failed");
        api_retry(&mut norm, 1, 401, "authentication_failed");
        api_retry(&mut norm, 1, 401, "authentication_failed");
        assert!(!norm.take_sign_in_refused());
        api_retry(&mut norm, 2, 401, "authentication_failed");
        assert!(norm.take_sign_in_refused());
    }

    /// A 403 is a permission, not a sign-in: one named anything but
    /// `authentication_failed` (or nothing) is never a refused sign-in.
    #[test]
    fn a_forbidden_call_is_not_a_refused_sign_in() {
        for error in ["permission_error", "forbidden"] {
            let mut norm = Normalizer::new();
            for attempt in 1..=10 {
                api_retry(&mut norm, attempt, 403, error);
                assert!(!norm.take_sign_in_refused(), "{error} attempt {attempt}");
            }
        }
        let mut norm = Normalizer::new();
        for attempt in 1..=10 {
            retry_frame(
                &mut norm,
                &format!(
                    r#"{{"type":"system","subtype":"api_retry","attempt":{attempt},"max_retries":10,"error_status":403}}"#
                ),
            );
            assert!(!norm.take_sign_in_refused(), "no error, attempt {attempt}");
        }
    }

    /// A revoked OAuth sign-in: the CLI retries a 403 only when it is one
    /// (`authentication_failed`, 2.1.319). It is refused like a 401.
    #[test]
    fn a_revoked_sign_in_403_is_a_refused_sign_in() {
        let mut norm = Normalizer::new();
        api_retry(&mut norm, 1, 403, "authentication_failed");
        assert!(!norm.take_sign_in_refused());
        api_retry(&mut norm, 2, 403, "authentication_failed");
        assert!(norm.take_sign_in_refused());
        // A 401 then a revoked 403 of the same call add up.
        let mut norm = Normalizer::new();
        api_retry(&mut norm, 1, 401, "authentication_failed");
        api_retry(&mut norm, 2, 403, "authentication_failed");
        assert!(norm.take_sign_in_refused());
    }

    /// The node's own login renews itself at the first refusal: a call that
    /// goes through after it starts the count again, so a later lone refusal
    /// never retires the process. Progress a background task reports between
    /// refusals does not.
    #[test]
    fn a_refusal_the_cli_recovers_from_never_retires_the_process() {
        let mut norm = Normalizer::new();
        api_retry(&mut norm, 1, 401, "authentication_failed");
        norm.normalize(
            crate::claude::wire::parse_frame(
                r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"hi"}}}"#,
            )
            .unwrap(),
            false,
        );
        api_retry(&mut norm, 1, 401, "authentication_failed");
        assert!(
            !norm.take_sign_in_refused(),
            "a call went through between them"
        );
        // Another failure's retry between them starts it again too.
        let mut norm = Normalizer::new();
        api_retry(&mut norm, 1, 401, "authentication_failed");
        api_retry(&mut norm, 2, 529, "overloaded");
        api_retry(&mut norm, 3, 401, "authentication_failed");
        assert!(!norm.take_sign_in_refused());
        // A background task's progress between them does not.
        let mut norm = Normalizer::new();
        api_retry(&mut norm, 1, 401, "authentication_failed");
        norm.normalize(
            crate::claude::wire::parse_frame(
                r#"{"type":"system","subtype":"background_tasks_changed","tasks":[]}"#,
            )
            .unwrap(),
            false,
        );
        api_retry(&mut norm, 2, 401, "authentication_failed");
        assert!(norm.take_sign_in_refused());
    }

    /// Rate limits, overload, server errors and an unreachable API retry as
    /// the CLI sees fit: never retired, however many retries.
    #[test]
    fn other_failures_retry_as_before() {
        for (status, error) in [
            (429, "rate_limit"),
            (500, "server_error"),
            (502, "server_error"),
            (503, "server_error"),
            (529, "overloaded"),
            (0, "connection_error"),
        ] {
            let mut norm = Normalizer::new();
            for attempt in 1..=10 {
                let out = api_retry(&mut norm, attempt, status, error);
                assert!(matches!(
                    out.first(),
                    Some(AgentEvent::ReasoningDelta { .. })
                ));
                assert!(
                    !norm.take_sign_in_refused(),
                    "{status} {error} attempt {attempt}"
                );
            }
        }
    }

    fn bare() -> Normalizer {
        let mut norm = Normalizer::new();
        norm.set_bare_run(true);
        norm
    }

    fn unreachable_retry(norm: &mut Normalizer, attempt: u32) -> Vec<AgentEvent> {
        retry_frame(
            norm,
            &format!(
                r#"{{"type":"system","subtype":"api_retry","attempt":{attempt},"max_retries":10,"retry_delay_ms":500,"error":"unknown"}}"#
            ),
        )
    }

    /// Wave L1b: a bare run (a title, a host's system job) whose call keeps
    /// failing on the server side is retired at its second retry in a row,
    /// not after ten, failed with why.
    #[test]
    fn a_bare_run_retires_at_its_second_server_side_retry() {
        for (status, error, why) in [
            (503, "server_error", "returned an error (503)"),
            (500, "server_error", "returned an error (500)"),
            (502, "server_error", "returned an error (502)"),
            (504, "server_error", "returned an error (504)"),
            (529, "overloaded", "is overloaded"),
            (429, "rate_limit", "is rate limited"),
            // Synthetic, defensive: no 408 retry has been captured live.
            (408, "timeout", "returned an error (408)"),
            // Each arm alone: the error kind with a status that is not
            // server-side, and a server-side status with an unknown kind.
            (409, "server_error", "returned an error (409)"),
            (503, "unknown", "returned an error (503)"),
        ] {
            let mut norm = bare();
            let out = api_retry(&mut norm, 1, status, error);
            assert!(matches!(
                out.as_slice(),
                [AgentEvent::ReasoningDelta { .. }]
            ));
            assert_eq!(norm.take_retire_reason(), None, "{status} first retry");
            let out = api_retry(&mut norm, 2, status, error);
            assert!(matches!(
                out.as_slice(),
                [AgentEvent::ReasoningDelta { .. }]
            ));
            assert_eq!(
                norm.take_retire_reason().as_deref(),
                Some(format!("The Claude API {why} — aborted after repeated retries.").as_str()),
                "{status} {error}"
            );
            assert_eq!(norm.take_retire_reason(), None, "said once");
        }
        // An API that could not be reached: no status at all.
        let mut norm = bare();
        unreachable_retry(&mut norm, 1);
        assert_eq!(norm.take_retire_reason(), None);
        unreachable_retry(&mut norm, 2);
        assert_eq!(
            norm.take_retire_reason().as_deref(),
            Some("The Claude API could not be reached — aborted after repeated retries.")
        );
        // An error kind alone says it is server-side, whatever the status
        // (synthetic, defensive: no such pairing has been captured live).
        let mut norm = bare();
        api_retry(&mut norm, 1, 400, "overloaded_error");
        api_retry(&mut norm, 2, 400, "overloaded_error");
        assert_eq!(
            norm.take_retire_reason().as_deref(),
            Some("The Claude API is overloaded — aborted after repeated retries.")
        );
        // With no attempt said, retries count in a row.
        let mut norm = bare();
        let unnumbered = r#"{"type":"system","subtype":"api_retry","error_status":503,"error":"server_error"}"#;
        retry_frame(&mut norm, unnumbered);
        assert_eq!(norm.take_retire_reason(), None);
        retry_frame(&mut norm, unnumbered);
        assert_eq!(
            norm.take_retire_reason().as_deref(),
            Some("The Claude API returned an error (503) — aborted after repeated retries.")
        );
    }

    /// Different server-side failures of one call add up.
    #[test]
    fn a_bare_runs_mixed_server_side_retries_add_up() {
        let mut norm = bare();
        api_retry(&mut norm, 1, 503, "server_error");
        assert_eq!(norm.take_retire_reason(), None);
        api_retry(&mut norm, 2, 529, "overloaded");
        assert_eq!(
            norm.take_retire_reason().as_deref(),
            Some("The Claude API is overloaded — aborted after repeated retries.")
        );
    }

    /// Retries count per call, in a row: a call that went through starts the
    /// count again, and so does a failure that is not server-side.
    #[test]
    fn a_bare_runs_retries_count_per_call() {
        for went_through in [
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"hi"}}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"hi"}]}}"#,
            r#"{"type":"result","subtype":"success","result":"hi","usage":{"input_tokens":1,"output_tokens":1},"session_id":"s"}"#,
        ] {
            for next in [1, 2] {
                let mut norm = bare();
                api_retry(&mut norm, 1, 503, "server_error");
                norm.normalize(crate::claude::wire::parse_frame(went_through).unwrap(), false);
                assert_eq!(norm.take_retire_reason(), None);
                // Even a retry numbered as the same call's second.
                api_retry(&mut norm, next, 503, "server_error");
                assert_eq!(norm.take_retire_reason(), None, "{went_through} then attempt {next}");
            }
        }
        // A new call's first retry starts the count, whatever came before.
        let mut norm = bare();
        api_retry(&mut norm, 1, 503, "server_error");
        api_retry(&mut norm, 1, 503, "server_error");
        assert_eq!(norm.take_retire_reason(), None);
        // A failure that is not server-side starts it again.
        let mut norm = bare();
        api_retry(&mut norm, 1, 503, "server_error");
        api_retry(&mut norm, 2, 400, "invalid_request");
        api_retry(&mut norm, 3, 503, "server_error");
        assert_eq!(norm.take_retire_reason(), None);
        api_retry(&mut norm, 4, 503, "server_error");
        assert!(norm.take_retire_reason().is_some());
        // A background task's progress between them does not: it says
        // nothing of the call.
        let mut norm = bare();
        api_retry(&mut norm, 1, 503, "server_error");
        retry_frame(
            &mut norm,
            r#"{"type":"system","subtype":"background_tasks_changed","tasks":[]}"#,
        );
        assert_eq!(norm.take_retire_reason(), None);
        api_retry(&mut norm, 2, 503, "server_error");
        assert!(norm.take_retire_reason().is_some());
    }

    /// A refused sign-in still reads first on a bare run, in its own words,
    /// and a refusal between two server-side retries starts their count again.
    #[test]
    fn a_bare_runs_refused_sign_in_keeps_its_words() {
        for status in [401, 403] {
            let mut norm = bare();
            api_retry(&mut norm, 1, status, "authentication_failed");
            assert_eq!(norm.take_retire_reason(), None);
            api_retry(&mut norm, 2, status, "authentication_failed");
            assert_eq!(norm.take_retire_reason().as_deref(), Some(SIGN_IN_REFUSED));
        }
        // With no status, `authentication_failed` is a refusal, not an
        // unreachable API.
        let mut norm = bare();
        for attempt in 1..=2 {
            retry_frame(
                &mut norm,
                &format!(
                    r#"{{"type":"system","subtype":"api_retry","attempt":{attempt},"max_retries":10,"error":"authentication_failed"}}"#
                ),
            );
        }
        assert_eq!(norm.take_retire_reason().as_deref(), Some(SIGN_IN_REFUSED));
        let mut norm = bare();
        api_retry(&mut norm, 1, 503, "server_error");
        api_retry(&mut norm, 2, 401, "authentication_failed");
        api_retry(&mut norm, 3, 503, "server_error");
        assert_eq!(norm.take_retire_reason(), None);
    }

    fn gateway(bare_run: bool) -> Normalizer {
        let mut norm = Normalizer::new();
        norm.set_gateway_auth(true);
        norm.set_bare_run(bare_run);
        norm
    }

    /// B121: a chat routed through the pill.dev gateway retries a 401 up to
    /// its fourth attempt (a wake racing its turn's opening), then retires
    /// in the gateway's words, never as a Claude sign-in.
    #[test]
    fn a_gateway_chats_401_retires_at_its_fourth_retry_in_gateway_words() {
        let mut norm = gateway(false);
        for attempt in 1..GATEWAY_TOKEN_REFUSALS_LIMIT {
            api_retry(&mut norm, attempt, 401, "authentication_failed");
            assert_eq!(norm.take_retire_reason(), None, "attempt {attempt}");
        }
        api_retry(
            &mut norm,
            GATEWAY_TOKEN_REFUSALS_LIMIT,
            401,
            "authentication_failed",
        );
        assert_eq!(
            norm.take_retire_reason().as_deref(),
            Some(GATEWAY_TOKEN_REFUSED)
        );
        // Counted per call: a new call's first retry starts again.
        api_retry(&mut norm, 1, 401, "authentication_failed");
        assert_eq!(norm.take_retire_reason(), None);
    }

    /// Everything but a non-bare gateway chat's 401 keeps the sign-in path:
    /// direct Anthropic, a bare run through the gateway, and a 403 (or no
    /// status) `authentication_failed`, which the gateway never sends.
    #[test]
    fn only_a_gateway_chats_401_retries_longer() {
        let mut direct = Normalizer::new();
        let mut bare_gateway = gateway(true);
        for (name, norm, status) in [
            ("direct 401", &mut direct, 401),
            ("bare gateway 401", &mut bare_gateway, 401),
        ] {
            api_retry(norm, 1, status, "authentication_failed");
            assert_eq!(norm.take_retire_reason(), None, "{name}");
            api_retry(norm, 2, status, "authentication_failed");
            assert_eq!(
                norm.take_retire_reason().as_deref(),
                Some(SIGN_IN_REFUSED),
                "{name}"
            );
        }
        let mut norm = gateway(false);
        api_retry(&mut norm, 1, 403, "authentication_failed");
        assert_eq!(norm.take_retire_reason(), None);
        api_retry(&mut norm, 2, 403, "authentication_failed");
        assert_eq!(norm.take_retire_reason().as_deref(), Some(SIGN_IN_REFUSED));
        let mut norm = gateway(false);
        for attempt in 1..=2 {
            retry_frame(
                &mut norm,
                &format!(
                    r#"{{"type":"system","subtype":"api_retry","attempt":{attempt},"max_retries":10,"error":"authentication_failed"}}"#
                ),
            );
        }
        assert_eq!(norm.take_retire_reason().as_deref(), Some(SIGN_IN_REFUSED));
    }

    /// The gateway's words ask nobody to sign in to Claude, and still read
    /// as a 401 to the hub's `signin_refused`, which reseats the turn.
    #[test]
    fn the_gateway_refusal_is_no_sign_in_but_still_a_401() {
        // The hub's `signin_refused` (pill/crates/hub/src/runner/retry.rs, its `STATUS` words)
        // matches a status only in the error's first sentence, cut at the
        // first `.` or newline: "pill.dev" must not come before the 401.
        let lower = GATEWAY_TOKEN_REFUSED.to_lowercase();
        let first = lower.split(['\n', '.']).next().unwrap_or("");
        assert!(first.contains("http 401"), "first sentence {first:?}");
        assert!(lower.contains("pill.dev gateway: the token"), "{lower}");
        for terminal in ["turn_closed", "unknown_token", "token_expired", "revoked"] {
            assert!(!lower.contains(terminal), "{terminal} in {lower}");
        }
        assert_eq!(
            zeron_proto::run_errors::provider_problem(GATEWAY_TOKEN_REFUSED),
            None
        );
        assert!(zeron_proto::run_errors::is_gateway_token_refusal(
            GATEWAY_TOKEN_REFUSED
        ));
        assert!(
            !zeron_proto::run_errors::is_terminal_gateway_token_refusal(GATEWAY_TOKEN_REFUSED),
            "a token racing its turn is not a terminal refusal"
        );
        assert!(GATEWAY_TOKEN_REFUSED.to_lowercase().contains("http 401"));
    }

    /// A chat keeps the CLI's own retries: server-side failures never retire
    /// it, however many in a row.
    #[test]
    fn a_chat_keeps_the_clis_own_retries() {
        for (status, error) in [
            (503, "server_error"),
            (529, "overloaded"),
            (429, "rate_limit"),
        ] {
            let mut norm = Normalizer::new();
            for attempt in 1..=10 {
                api_retry(&mut norm, attempt, status, error);
                assert_eq!(norm.take_retire_reason(), None, "{status} attempt {attempt}");
            }
        }
        let mut norm = Normalizer::new();
        for attempt in 1..=10 {
            unreachable_retry(&mut norm, attempt);
            assert_eq!(norm.take_retire_reason(), None, "unreachable attempt {attempt}");
        }
    }

    /// The words a refused sign-in ends its turn with are the ones the hub's
    /// `signin_refused` (pill/crates/hub/src/runner/retry.rs) reads as one: it
    /// runs the turn once more on a fresh process.
    #[test]
    fn a_refused_sign_in_ends_in_words_the_hub_recognises() {
        let said = SIGN_IN_REFUSED.to_lowercase();
        // `signin_refused`'s own phrase, status-neutral: true of a 401 and a
        // revoked 403 alike.
        assert!(
            said.contains("authentication failed — sign in to claude again"),
            "{said}"
        );
        assert!(!said.contains("401") && !said.contains("403"), "{said}");
        // And nothing the hub's `retryable` waits out as a limit.
        for limit in [
            "429",
            "rate limit",
            "try again later",
            "overloaded",
            "quota",
        ] {
            assert!(!said.contains(limit), "{said}");
        }
    }

    #[test]
    fn compaction_is_liveness_then_new_context_usage() {
        assert_eq!(
            normalize_one(r#"{"type":"system","subtype":"status","status":"compacting"}"#),
            vec![AgentEvent::ReasoningDelta {
                text: String::new()
            }]
        );
        assert_eq!(
            normalize_one(
                r#"{"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"auto","pre_tokens":180000,"post_tokens":9000}}"#
            ),
            vec![
                AgentEvent::Compacted {
                    before_tokens: Some(180000),
                    after_tokens: Some(9000),
                    trigger: Some("auto".into()),
                },
                AgentEvent::ContextUsage {
                    tokens: Some(9000),
                    window: None
                }
            ]
        );
        // A compaction that said nothing of its figures is still one.
        assert_eq!(
            normalize_one(r#"{"type":"system","subtype":"compact_boundary"}"#),
            vec![AgentEvent::Compacted {
                before_tokens: None,
                after_tokens: None,
                trigger: None,
            }]
        );
        // A subagent's compaction is attributed to it, and says nothing of
        // the parent's occupancy.
        assert_eq!(
            normalize_one(
                r#"{"type":"system","subtype":"compact_boundary","parent_tool_use_id":"toolu_sub","compact_metadata":{"trigger":"auto","pre_tokens":90000,"post_tokens":4000}}"#
            ),
            vec![AgentEvent::Subagent {
                parent_tool_use_id: "toolu_sub".into(),
                event: Box::new(AgentEvent::Compacted {
                    before_tokens: Some(90000),
                    after_tokens: Some(4000),
                    trigger: Some("auto".into()),
                }),
            }]
        );
        assert_eq!(
            normalize_one(
                r#"{"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"manual","pre_tokens":120000}}"#
            ),
            vec![AgentEvent::Compacted {
                before_tokens: Some(120000),
                after_tokens: None,
                trigger: Some("manual".into()),
            }]
        );
        assert!(
            normalize_one(
                r#"{"type":"system","subtype":"informational","content":"x","level":"info"}"#
            )
            .is_empty()
        );
    }

    #[test]
    fn known_failure_subtypes_keep_mapped_wording() {
        // A known run-failure subtype stays visible with human wording even
        // when its errors array is all diagnostics (or empty).
        let done = result_done(
            r#"{"type":"result","subtype":"error_max_turns","errors":["[ede_diagnostic] turn aborted (max) stop_reason=null"]}"#,
        );
        match done {
            AgentEvent::Done { error, .. } => {
                assert_eq!(
                    error.as_deref(),
                    Some("The run hit the maximum number of turns.")
                );
            }
            other => panic!("unexpected event: {other:?}"),
        }
        let done = result_done(r#"{"type":"result","subtype":"error_max_turns","errors":[]}"#);
        match done {
            AgentEvent::Done { error, .. } => {
                assert_eq!(
                    error.as_deref(),
                    Some("The run hit the maximum number of turns.")
                );
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }
}

#[cfg(test)]
mod context_tests {
    use super::*;
    #[test]
    fn context_counts_cached_prompt_and_matches_primary_model() {
        let mut normalizer = Normalizer::new();
        let events = normalizer.normalize(super::super::wire::parse_frame(r#"{"type":"assistant","message":{"model":"primary","content":[],"usage":{"input_tokens":200,"cache_read_input_tokens":40000,"cache_creation_input_tokens":1800,"output_tokens":100}}}"#).unwrap(), false);
        assert!(events.contains(&AgentEvent::ContextUsage {
            tokens: Some(42000),
            window: None
        }));
        let events = normalizer.normalize(super::super::wire::parse_frame(r#"{"type":"assistant","parent_tool_use_id":"child","message":{"model":"child","content":[],"usage":{"input_tokens":999999}}}"#).unwrap(), false);
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, AgentEvent::ContextUsage { .. }))
        );
        let events = normalizer.normalize(super::super::wire::parse_frame(r#"{"type":"result","subtype":"success","usage":{"input_tokens":999999},"modelUsage":{"primary":{"contextWindow":200000},"child":{"contextWindow":1000000}}}"#).unwrap(), false);
        assert!(events.contains(&AgentEvent::ContextUsage {
            tokens: None,
            window: Some(200000)
        }));
        assert!(!events.iter().any(|e| matches!(
            e,
            AgentEvent::ContextUsage {
                tokens: Some(_),
                ..
            }
        )));
    }
}
