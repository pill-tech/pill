//! The format whose model requests are posted to `/v1/messages`.

use std::ops::Range;

use hyper::http::{HeaderMap, HeaderValue, Method};
use serde_json::{json, Map, Value};

use super::top::{Top, What};
use super::{bearer, blank_at, header_token, Format, PeekEvent, Route};
use crate::error::{Fault, Origin, Refusal};
use crate::hub::{KeyIn, Sizes};

pub struct Messages;

/// The header this format's callers put a key in when they do not use
/// `authorization`.
const KEY_HEADER: &str = "x-api-key";

/// The header that names the version of the format a request is written
/// in. Its callers always send it; an address of this format may refuse a
/// request without it.
const VERSION_HEADER: &str = "anthropic-version";
const VERSION: &str = "2023-06-01";

/// The word this format uses for each kind of refusal. Its callers decide
/// whether to try again from this word and from the status.
fn kind(refusal: &Refusal) -> &'static str {
    match refusal.fault {
        Fault::NoToken | Fault::UnknownToken | Fault::ThreadEnded | Fault::TurnClosed => "authentication_error",
        Fault::NoSuchPath | Fault::NoSuchModel => "not_found_error",
        Fault::BadRequest | Fault::NotServed => "invalid_request_error",
        Fault::OutOfReach => "permission_error",
        Fault::TooLarge => "request_too_large",
        // "No room" its caller is told not to send again (every account
        // that serves the model not answering): never `overloaded_error`.
        // Claude Code counts any error of that type as a 529 whatever its
        // status and `x-should-retry: false`: it sends the same request up
        // to 10 times, waiting at least each `retry-after` (minutes, its
        // turn silent), and on Opus ends with "Repeated 529 Overloaded
        // errors" in place of the gateway's words. As `api_error` it ends
        // at once, on one send, in the gateway's words.
        Fault::NoRoom if refusal.should_retry == Some(false) => "api_error",
        Fault::NoRoom | Fault::NoCredential | Fault::Again => "overloaded_error",
        // Never `overloaded_error`: Claude Code counts any error of that
        // type as a 529, whatever its status, and a hub restart would then
        // read "Repeated 529 Overloaded errors".
        Fault::HubAway | Fault::Stopping => "api_error",
        Fault::Slow | Fault::Silent | Fault::Deadline | Fault::CallerStalled => "timeout_error",
        Fault::Unreachable | Fault::Cut => "api_error",
    }
}

fn error(refusal: &Refusal) -> Value {
    json!({
        "type": "error",
        "error": {
            "type": kind(refusal),
            "message": refusal.text(),
            "code": refusal.fault.code(),
            "origin": refusal.fault.origin().as_str(),
        }
    })
}

impl Format for Messages {
    fn name(&self) -> &'static str {
        "messages"
    }

    fn route(&self, method: &Method, path: &str) -> Option<Route> {
        if method != Method::POST {
            return None;
        }
        match path {
            "/v1/messages" => Some(Route::Ask),
            "/v1/messages/count_tokens" => Some(Route::Side),
            _ => None,
        }
    }

    fn token<'a>(&self, headers: &'a HeaderMap) -> Option<&'a str> {
        header_token(headers, KEY_HEADER).or_else(|| bearer(headers))
    }

    fn token_headers(&self) -> &'static [&'static str] {
        &[KEY_HEADER, "authorization"]
    }

    fn key_in(&self) -> KeyIn {
        KeyIn::Header(KEY_HEADER.into())
    }

    fn refusal(&self, refusal: &Refusal) -> Vec<u8> {
        serde_json::to_vec(&error(refusal)).unwrap_or_default()
    }

    fn refusal_event(&self, refusal: &Refusal) -> Vec<u8> {
        format!("event: error\ndata: {}\n\n", error(refusal)).into_bytes()
    }

    fn context_overflow(&self, message: &str) -> Vec<u8> {
        let body = json!({
            "type": "error",
            "error": {
                "type": "invalid_request_error",
                "message": message,
                "code": super::OVERFLOW_CODE,
                "origin": Origin::Provider.as_str(),
            }
        });
        serde_json::to_vec(&body).unwrap_or_default()
    }

    fn keep_alive(&self) -> &'static [u8] {
        // The format has an event of its own that means "still here".
        b"event: ping\ndata: {\"type\": \"ping\"}\n\n"
    }

    fn last_events(&self) -> &'static [&'static str] {
        // An `error` event is the provider's last word on an answer too.
        &["message_stop", "error"]
    }

    fn peek_event(&self, name: &str, data: &[u8]) -> PeekEvent {
        use PeekEvent::{Structural, Substantive};
        let Ok(value) = serde_json::from_slice::<Value>(data) else {
            return Substantive;
        };
        let kind = match name {
            "" => value.get("type").and_then(Value::as_str).unwrap_or_default(),
            name => name,
        };
        match kind {
            "ping" | "content_block_stop" | "message_stop" => Structural,
            // The message opens: framing, unless something already came in it.
            "message_start" => match value.get("message") {
                Some(message) if !blank_at(message, "content") => Substantive,
                _ => Structural,
            },
            // A block opens: only an empty text or thinking block is framing.
            // A tool call, a redacted thinking block, anything else, is
            // something said.
            "content_block_start" => {
                let Some(block) = value.get("content_block") else {
                    return Substantive;
                };
                match block.get("type").and_then(Value::as_str) {
                    Some("text") if blank_at(block, "text") && blank_at(block, "citations") => Structural,
                    Some("thinking") if blank_at(block, "thinking") && blank_at(block, "signature") => Structural,
                    _ => Substantive,
                }
            }
            "content_block_delta" => {
                let Some(delta) = value.get("delta") else {
                    return Substantive;
                };
                let field = match delta.get("type").and_then(Value::as_str) {
                    Some("text_delta") => "text",
                    // Thinking whose text is withheld still says how much
                    // was thought: something said, though its text is empty.
                    Some("thinking_delta")
                        if delta.get("estimated_tokens").and_then(Value::as_u64).is_some_and(|n| n > 0) =>
                    {
                        return Substantive
                    }
                    Some("thinking_delta") => "thinking",
                    Some("input_json_delta") => "partial_json",
                    Some("signature_delta") => "signature",
                    Some("citations_delta") => "citation",
                    _ => return Substantive,
                };
                if blank_at(delta, field) {
                    Structural
                } else {
                    Substantive
                }
            }
            // The answer's end: framing only where it is a normal stop. Any
            // other reason (a refusal, the context window, the token limit,
            // a stop sequence, a pause) is the provider's last word, never
            // asked for again.
            "message_delta" => match value.get("delta").and_then(|d| d.get("stop_reason")) {
                None | Some(Value::Null) => Structural,
                Some(Value::String(reason)) if reason.is_empty() || reason == "end_turn" => Structural,
                Some(_) => Substantive,
            },
            // An error, and every event not known here.
            _ => Substantive,
        }
    }

    /// An empty `thinking_delta`: Claude 5.6 sends one about once a second
    /// while it thinks with nothing to show yet (a summary comes only at the
    /// block's end), counted (`estimated_tokens`) only for a caller that
    /// asked for the count. Uncounted, each is framing; the run is not.
    fn pulse(&self, name: &str, data: &[u8]) -> bool {
        let Ok(value) = serde_json::from_slice::<Value>(data) else {
            return false;
        };
        let kind = match name {
            "" => value.get("type").and_then(Value::as_str).unwrap_or_default(),
            name => name,
        };
        kind == "content_block_delta"
            && value.get("delta").is_some_and(|delta| {
                delta.get("type").and_then(Value::as_str) == Some("thinking_delta") && blank_at(delta, "thinking")
            })
    }

    fn sizes(&self, usage: &Value) -> Sizes {
        let n = |key: &str| usage.get(key).and_then(Value::as_u64);
        // The writes' breakdown by lifetime, where the provider gives it.
        let breakdown = |key: &str| usage.get("cache_creation").and_then(|c| c.get(key)).and_then(Value::as_u64);
        let (long, short) = (breakdown("ephemeral_1h_input_tokens"), breakdown("ephemeral_5m_input_tokens"));
        let (input, read) = (n("input_tokens"), n("cache_read_input_tokens"));
        // The writes are the parts where both are given: the larger of the
        // two readings, so a total missing from a breakdown-only answer is
        // not read as nothing (as `pill_proto::usage::from_anthropic`).
        let write = match (n("cache_creation_input_tokens"), long, short) {
            (None, None, None) => None,
            (total, long, short) => Some(total.unwrap_or(0).max(long.unwrap_or(0) + short.unwrap_or(0))),
        };
        let prompt = input.map(|input| input + read.unwrap_or(0) + write.unwrap_or(0));
        Sizes {
            input,
            output: n("output_tokens"),
            cache_read: read,
            cache_write: write,
            reasoning: None,
            cache_write_long: long,
            prompt,
            fast: usage.get("speed").and_then(Value::as_str).map(|speed| speed == "fast"),
            geo_us: usage.get("inference_geo").and_then(Value::as_str).map(|geo| geo.eq_ignore_ascii_case("us")),
        }
    }

    fn message_id(&self, head: &[u8], whole: bool) -> Option<String> {
        if whole {
            super::top::top_string(head, &["id"])
        } else {
            // `message_start` carries the message, with its id first.
            super::nested_id(head, Some("message"), "id")
        }
    }

    fn list_entry(&self, name: &str, entry: &mut Map<String, Value>) {
        entry.insert("type".into(), "model".into());
        entry.insert("display_name".into(), name.into());
        entry.insert("created_at".into(), "1970-01-01T00:00:00Z".into());
    }

    fn list_frame(&self, names: &[String], list: &mut Map<String, Value>) {
        list.insert("has_more".into(), false.into());
        list.insert("first_id".into(), names.first().cloned().into());
        list.insert("last_id".into(), names.last().cloned().into());
    }

    fn ask_path(&self) -> &'static str {
        "/v1/messages"
    }

    fn list_path(&self) -> &'static str {
        // The list comes in pages; one page as long as the format allows.
        "/v1/models?limit=1000"
    }

    fn own_headers(&self) -> &'static [(&'static str, &'static str)] {
        &[(VERSION_HEADER, VERSION)]
    }

    fn smallest(&self, model: &str) -> Vec<u8> {
        let body = json!({
            "model": model,
            "max_tokens": 1,
            "messages": [{"role": "user", "content": "hi"}],
        });
        serde_json::to_vec(&body).unwrap_or_default()
    }
}

// ----------------------------------------------------------------- thinking

/// The header that names the betas a request asks for, by commas.
const BETA_HEADER: &str = "anthropic-beta";
/// The beta that goes with thinking by a budget of tokens. Adaptive
/// thinking has what it gave, and no use for it.
const INTERLEAVED_BETA: &str = "interleaved-thinking-2025-05-14";

/// The families of Claude models whose thinking is known by their version.
const FAMILIES: [&str; 5] = ["opus", "sonnet", "haiku", "fable", "mythos"];

/// The version an id that says `latest` in place of one is read as
/// (`~anthropic/claude-opus-latest`): such a name moves on to each new
/// model, and every one of these since 4.7 refuses a budget of tokens.
const LATEST: (u8, u8) = (5, 6);

/// A Claude model, as its id names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Claude {
    family: Option<&'static str>,
    version: Option<(u8, u8)>,
}

impl Claude {
    /// Reads a model's id however its provider writes it: `claude-opus-5-6`,
    /// `anthropic/claude-opus-5.6:thinking`,
    /// `us.anthropic.claude-opus-5-5-v1:0`, `claude-opus-5-5@20261001`,
    /// `claude-opus-5-6[1m]`, `claude-3-5-sonnet-20241022`. A date is no
    /// version, nor is Bedrock's `v1`. An Opus, Sonnet or Haiku that is
    /// `latest` and has no version of its own is [`LATEST`]. None for an id
    /// that is not a Claude model's own, one that only has the name inside
    /// it (`qwen-claude-4.7-opus-distill`) included. Pi's extension reads
    /// names the same way (`harnesses/pi/pill.ts`, `parseClaude`): change
    /// both.
    fn of(id: &str) -> Option<Claude> {
        let id = id.trim().to_ascii_lowercase();
        let name = id.match_indices("claude").find_map(|(at, word)| {
            let own = at == 0 || matches!(id.as_bytes()[at - 1], b'/' | b'.' | b':' | b'~');
            let rest = &id[at + word.len()..];
            (own && rest.starts_with(['-', '_', '.'])).then_some(rest)
        })?;
        let name = name.split(['/', ':', '@', '[']).next().unwrap_or_default();
        let words: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).collect();
        let number = |word: &&str| (word.len() <= 2).then(|| word.parse::<u8>().ok()).flatten();
        let family = words.iter().find_map(|word| FAMILIES.into_iter().find(|family| family == word));
        let version = words
            .iter()
            .position(|word| number(word).is_some())
            .and_then(|at| Some((number(&words[at])?, words.get(at + 1).and_then(number).unwrap_or(0))))
            .or_else(|| (words.contains(&"latest") && matches!(family, Some("opus" | "sonnet" | "haiku"))).then_some(LATEST));
        Some(Claude { family, version })
    }

    fn from(self, major: u8, minor: u8) -> bool {
        self.version.is_some_and(|version| version >= (major, minor))
    }

    /// Whether it refuses thinking by a budget of tokens (400, "This model
    /// requires adaptive thinking"): Claude 4.7 and later, every Fable, and
    /// every Mythos but the Preview, which has no version.
    fn adaptive_only(self) -> bool {
        match self.family {
            Some("fable") => true,
            Some("mythos") => self.version.is_some(),
            Some(_) => self.from(4, 7),
            None => self.from(6, 0),
        }
    }

    /// Whether it refuses to be told not to think, at the effort asked for:
    /// some never may be, some only at the highest efforts.
    fn refuses_disabled(self, effort: Option<&str>) -> bool {
        match self.family {
            Some("fable" | "mythos") => true,
            _ if self.from(6, 0) => true,
            Some("opus") => self.from(5, 5) || (self.from(5, 0) && past_high(effort)),
            Some("sonnet") => self.from(5, 5),
            Some("haiku") => self.from(5, 0) && past_high(effort),
            _ => false,
        }
    }

    /// Whether it refuses to think only before its tools: all but Sonnet
    /// 5.5, and that one too at the highest efforts.
    fn refuses_between_tools(self, effort: Option<&str>) -> bool {
        self.family != Some("sonnet") || self.version != Some((5, 5)) || past_high(effort)
    }
}

fn past_high(effort: Option<&str>) -> bool {
    matches!(effort, Some("xhigh" | "max"))
}

/// A request whose `thinking` was made what its model takes.
#[derive(Debug, PartialEq, Eq)]
pub struct Thinking {
    pub body: Vec<u8>,
    /// It asked for thinking by a budget, and now asks for adaptive
    /// thinking: the beta that went with the budget is to go too
    /// ([`drop_interleaved_beta`]).
    pub converted: bool,
}

/// A request to a model that takes adaptive thinking alone, its `thinking`
/// made what the model takes (`model` is its name at the account): a budget
/// of tokens becomes the effort nearest it, unless the request says its
/// effort, and what the model refuses to be told (`disabled`,
/// `between_tools`) is left out. A caller that does not know the model asks
/// it the older way, and every one of its requests would be refused.
///
/// None where nothing is to be done: another model, a request that says
/// nothing of thinking or says what the model takes, a kind of thinking not
/// known here, a body that cannot be followed. Only the bytes of `thinking`,
/// `output_config` and `temperature` change: the tools and the messages go
/// on as they came, so a prompt the provider has cached is still that prompt.
pub fn normalize_thinking(body: &[u8], model: &str) -> Option<Thinking> {
    const KEY: &[u8] = b"\"thinking\"";
    let claude = Claude::of(model).filter(|claude| claude.adaptive_only())?;
    if !body.windows(KEY.len()).any(|part| part == KEY) {
        return None;
    }
    let mut top = Top::new(&["thinking", "output_config", "temperature"]);
    top.feed(body);
    // A key that came twice is the provider's to refuse or to read.
    if !top.ended() || top.trailing() || (0..3).any(|key| top.times(key) > 1) {
        return None;
    }
    let (mut thinking, thinking_at) = object_at(body, top.found(0).filter(|found| found.what == What::Nested)?.at.start)?;
    let config = match top.found(1) {
        Some(found) if found.what == What::Nested => Some(object_at(body, found.at.start)?),
        _ => None,
    };
    let effort = config.as_ref().and_then(|(config, _)| config.get("effort")).and_then(Value::as_str);

    // What to put in place of which bytes: no two of them overlap.
    let mut edits: Vec<(Range<usize>, Vec<u8>)> = Vec::new();
    let kind = thinking.get("type").and_then(Value::as_str)?.to_owned();
    let converted = kind == "enabled";
    match kind.as_str() {
        "enabled" | "adaptive" => {
            let budget = thinking.remove("budget_tokens");
            if !converted && budget.is_none() {
                return None;
            }
            thinking.insert("type".into(), "adaptive".into());
            let mut put = serde_json::to_vec(&thinking).ok()?;
            if converted {
                let effort = match budget.as_ref().and_then(Value::as_u64).unwrap_or(4096) {
                    0..=4096 => "low",
                    4097..=12_000 => "medium",
                    _ => "high",
                };
                match (&config, top.found(1)) {
                    (Some((config, _)), _) if config.contains_key("effort") => {}
                    (Some((config, at)), _) => {
                        let comma = if config.is_empty() { "" } else { "," };
                        edits.push((at.start + 1..at.start + 1, format!("\"effort\":\"{effort}\"{comma}").into_bytes()));
                    }
                    (None, Some(found)) if found.raw == b"null" => {
                        edits.push((span(&found.at)?, format!("{{\"effort\":\"{effort}\"}}").into_bytes()));
                    }
                    // Not an object: the provider's to refuse.
                    (None, Some(_)) => {}
                    (None, None) => put.extend_from_slice(format!(",\"output_config\":{{\"effort\":\"{effort}\"}}").as_bytes()),
                }
            }
            edits.push((thinking_at, put));
            // Adaptive thinking takes no temperature.
            if let Some(found) = top.found(2).filter(|found| found.what != What::Nested) {
                edits.push((member(body, span(&found.at)?)?, Vec::new()));
            }
        }
        "disabled" if claude.refuses_disabled(effort) => edits.push((member(body, thinking_at)?, Vec::new())),
        "between_tools" if claude.refuses_between_tools(effort) => edits.push((member(body, thinking_at)?, Vec::new())),
        _ => return None,
    }

    edits.sort_by_key(|(at, _)| at.start);
    let mut out = Vec::with_capacity(body.len() + 64);
    let mut from = 0;
    for (at, put) in edits {
        out.extend_from_slice(body.get(from..at.start)?);
        out.extend_from_slice(&put);
        from = at.end;
    }
    out.extend_from_slice(body.get(from..)?);
    Some(Thinking { body: out, converted })
}

fn span(at: &Range<u64>) -> Option<Range<usize>> {
    Some(usize::try_from(at.start).ok()?..usize::try_from(at.end).ok()?)
}

/// The object that begins at `from`, and the bytes it takes.
fn object_at(body: &[u8], from: u64) -> Option<(Map<String, Value>, Range<usize>)> {
    let from = usize::try_from(from).ok()?;
    let mut values = serde_json::Deserializer::from_slice(body.get(from..)?).into_iter::<Map<String, Value>>();
    let object = values.next()?.ok()?;
    Some((object, from..from + values.byte_offset()))
}

/// The bytes to take out of an object for the member whose value is at
/// `value` to be gone: its key, its value, and one comma beside them.
fn member(body: &[u8], value: Range<usize>) -> Option<Range<usize>> {
    let before = |end: usize| body.get(..end)?.iter().rposition(|b| !b.is_ascii_whitespace());
    let colon = before(value.start)?;
    // None of the keys asked for has a quote in it, escaped or not.
    let key_end = before(colon)?;
    let key = body[..key_end].iter().rposition(|b| *b == b'"')?;
    let previous = before(key)?;
    if body[previous] == b',' {
        return Some(previous..value.end);
    }
    let next = value.end + body.get(value.end..)?.iter().position(|b| !b.is_ascii_whitespace())?;
    Some(key..if body[next] == b',' { next + 1 } else { value.end })
}

/// Takes the beta that goes with thinking by a budget out of a request's
/// headers. Every other beta is still asked for.
pub fn drop_interleaved_beta(headers: &mut HeaderMap) {
    let asks = |value: &HeaderValue| value.to_str().is_ok_and(|text| text.split(',').any(|beta| beta.trim() == INTERLEAVED_BETA));
    if !headers.get_all(BETA_HEADER).iter().any(asks) {
        return;
    }
    let kept: Vec<HeaderValue> = headers
        .get_all(BETA_HEADER)
        .iter()
        .filter_map(|value| {
            if !asks(value) {
                return Some(value.clone());
            }
            let left: Vec<&str> = value.to_str().ok()?.split(',').map(str::trim).filter(|beta| !beta.is_empty() && *beta != INTERLEAVED_BETA).collect();
            (!left.is_empty()).then(|| HeaderValue::from_str(&left.join(",")).ok()).flatten()
        })
        .collect();
    headers.remove(BETA_HEADER);
    for value in kept {
        headers.append(BETA_HEADER, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a request to `model` goes out as, and whether it was converted.
    fn normal(model: &str, body: &str) -> Option<(String, bool)> {
        normalize_thinking(body.as_bytes(), model).map(|out| {
            serde_json::from_slice::<Value>(&out.body).expect("still JSON");
            (String::from_utf8(out.body).unwrap(), out.converted)
        })
    }

    #[test]
    fn a_claude_models_family_and_version_are_read_however_its_provider_writes_it() {
        for (id, family, version) in [
            ("claude-opus-5-6", Some("opus"), Some((5, 6))),
            ("anthropic/claude-opus-5.6", Some("opus"), Some((5, 6))),
            ("~Anthropic/Claude-Opus-5.6:thinking", Some("opus"), Some((5, 6))),
            ("claude-sonnet-5-6[1m]", Some("sonnet"), Some((5, 6))),
            ("us.anthropic.claude-opus-5-5-v1:0", Some("opus"), Some((5, 5))),
            ("arn:aws:bedrock:us-east-1::foundation-model/anthropic.claude-haiku-5-5-v1:0", Some("haiku"), Some((5, 5))),
            ("publishers/anthropic/models/claude-opus-5@20261001", Some("opus"), Some((5, 0))),
            ("claude-opus-5-20260101", Some("opus"), Some((5, 0))),
            ("claude-3-5-sonnet-20241022", Some("sonnet"), Some((3, 5))),
            ("anthropic/claude-4.7-opus-20260416", Some("opus"), Some((4, 7))),
            ("~anthropic/claude-opus-latest", Some("opus"), Some((5, 6))),
            ("~anthropic/claude-sonnet-latest", Some("sonnet"), Some((5, 6))),
            ("~anthropic/claude-haiku-latest", Some("haiku"), Some((5, 6))),
            ("claude-opus-latest", Some("opus"), Some((5, 6))),
            ("claude-sonnet-latest", Some("sonnet"), Some((5, 6))),
            ("claude-haiku-latest", Some("haiku"), Some((5, 6))),
            // A version of its own is the one it is.
            ("claude-3-5-sonnet-latest", Some("sonnet"), Some((3, 5))),
            ("claude-opus-4-7-latest", Some("opus"), Some((4, 7))),
            ("claude-opus", Some("opus"), None),
            ("claude-mythos-latest", Some("mythos"), None),
            ("claude-latest", None, None),
            ("claude-fable", Some("fable"), None),
            ("claude-mythos-preview", Some("mythos"), None),
            ("anthropic.claude-v2:1", None, None),
        ] {
            assert_eq!(Claude::of(id), Some(Claude { family, version }), "{id}");
        }
        for id in ["gpt-6-sol", "glm-5", "house-large", "qwen-claude-4.7-opus-distill", "notclaude-opus-5-6", "claude", ""] {
            assert_eq!(Claude::of(id), None, "{id}");
        }
    }

    #[test]
    fn a_budget_becomes_adaptive_thinking_only_for_a_model_that_takes_nothing_else() {
        let body = r#"{"model":"m","thinking":{"type":"enabled","budget_tokens":16000},"messages":[]}"#;
        for model in [
            "anthropic/claude-opus-5.6",
            "anthropic/claude-sonnet-5.6",
            "claude-opus-4-7",
            "claude-opus-4-8",
            "claude-opus-5",
            "claude-sonnet-5",
            "claude-haiku-5-5",
            "claude-fable-5-2",
            "claude-fable",
            "claude-mythos-5",
            "claude-opus-6",
            "us.anthropic.claude-opus-5-5-v1:0",
            "~anthropic/claude-opus-latest",
            "~anthropic/claude-sonnet-latest",
            "~anthropic/claude-haiku-latest",
            "claude-opus-latest",
            "claude-sonnet-latest",
            "claude-haiku-latest",
        ] {
            let want = r#"{"model":"m","thinking":{"type":"adaptive"},"output_config":{"effort":"high"},"messages":[]}"#;
            assert_eq!(normal(model, body), Some((want.into(), true)), "{model}");
        }
        for model in ["claude-opus-4-6", "claude-sonnet-4-6", "claude-sonnet-4-5-20250929", "claude-3-5-sonnet-20241022", "claude-3-5-sonnet-latest", "claude-instant-1", "claude-mythos-preview", "gpt-6-sol", "glm-5", "house-large", "qwen-claude-4.7-opus-distill"] {
            assert_eq!(normal(model, body), None, "{model}");
        }
    }

    #[test]
    fn a_budget_becomes_the_effort_nearest_it_unless_the_request_says_its_own() {
        for (budget, effort) in [("1024", "low"), ("4096", "low"), ("4097", "medium"), ("12000", "medium"), ("12001", "high"), ("64000", "high"), ("null", "low")] {
            let (out, _) = normal("claude-opus-5-6", &format!(r#"{{"thinking":{{"type":"enabled","budget_tokens":{budget}}}}}"#)).unwrap();
            assert_eq!(out, format!(r#"{{"thinking":{{"type":"adaptive"}},"output_config":{{"effort":"{effort}"}}}}"#), "{budget}");
        }
        for (body, want) in [
            // No budget at all.
            (r#"{"thinking":{"type":"enabled"}}"#, r#"{"thinking":{"type":"adaptive"},"output_config":{"effort":"low"}}"#),
            // Its own effort, and what else it says of the output, as they came.
            (
                r#"{"output_config":{"effort":"max"},"thinking":{"type":"enabled","budget_tokens":2000}}"#,
                r#"{"output_config":{"effort":"max"},"thinking":{"type":"adaptive"}}"#,
            ),
            (
                r#"{"thinking":{"type":"enabled","budget_tokens":9000}, "output_config": { "format":{"z":1,"a":2}}}"#,
                r#"{"thinking":{"type":"adaptive"}, "output_config": {"effort":"medium", "format":{"z":1,"a":2}}}"#,
            ),
            (r#"{"output_config":{},"thinking":{"type":"enabled"}}"#, r#"{"output_config":{"effort":"low"},"thinking":{"type":"adaptive"}}"#),
            (r#"{"output_config":null,"thinking":{"type":"enabled"}}"#, r#"{"output_config":{"effort":"low"},"thinking":{"type":"adaptive"}}"#),
        ] {
            assert_eq!(normal("claude-opus-5-6", body), Some((want.into(), true)), "{body}");
        }
    }

    /// The rest of the request is the provider's cached prompt: byte for
    /// byte as it came, its keys in their own order.
    #[test]
    fn only_the_thinking_the_effort_and_the_temperature_change() {
        let rest = r#""tools":[{"name":"z","input_schema":{"type":"object","properties":{"b":{},"a":{"const":1.10}}}}], "messages":[{"role":"assistant","content":[{"type":"thinking","thinking":"hm","signature":"s"}]}]"#;
        let body = format!(r#"{{ "temperature" : 1 , "model":"m", {rest}, "thinking": {{"type":"enabled","budget_tokens":16000,"display":"summarized","block_binding":{{"x":1}}}} }}"#);
        let want = format!(r#"{{  "model":"m", {rest}, "thinking": {{"block_binding":{{"x":1}},"display":"summarized","type":"adaptive"}},"output_config":{{"effort":"high"}} }}"#);
        assert_eq!(normal("claude-opus-5-6", &body), Some((want, true)));
        // The temperature wherever it stands.
        for (body, want) in [
            (r#"{"thinking":{"type":"adaptive","budget_tokens":1},"temperature":0.5}"#, r#"{"thinking":{"type":"adaptive"}}"#),
            (r#"{"thinking":{"type":"adaptive","budget_tokens":1} , "temperature":0.5, "stream":true}"#, r#"{"thinking":{"type":"adaptive"} , "stream":true}"#),
            (r#"{"temperature":0.5,"thinking":{"type":"adaptive","budget_tokens":1}}"#, r#"{"thinking":{"type":"adaptive"}}"#),
        ] {
            assert_eq!(normal("claude-opus-5-6", body), Some((want.into(), false)), "{body}");
        }
    }

    #[test]
    fn what_a_model_refuses_to_be_told_is_left_out_at_the_efforts_it_refuses_it() {
        let told = |model: &str, kind: &str, effort: Option<&str>| {
            let config = effort.map(|effort| format!(r#","output_config":{{"effort":"{effort}"}}"#)).unwrap_or_default();
            let body = format!(r#"{{"model":"m","thinking":{{"type":"{kind}"}}{config},"stream":true}}"#);
            let out = normal(model, &body);
            if let Some(out) = &out {
                assert_eq!(*out, (format!(r#"{{"model":"m"{config},"stream":true}}"#), false), "{model} {kind} {effort:?}");
            }
            out.is_none()
        };
        for model in ["claude-opus-5-5", "anthropic/claude-opus-5.6", "claude-sonnet-5-5", "claude-sonnet-5-6", "claude-opus-6", "claude-haiku-6", "claude-fable-5", "claude-mythos-5", "~anthropic/claude-opus-latest", "~anthropic/claude-sonnet-latest", "claude-opus-latest", "claude-sonnet-latest"] {
            assert!(!told(model, "disabled", None), "{model}");
            assert!(!told(model, "disabled", Some("low")), "{model}");
        }
        for model in ["claude-opus-5", "claude-haiku-5-5", "~anthropic/claude-haiku-latest", "claude-haiku-latest"] {
            assert!(told(model, "disabled", None) && told(model, "disabled", Some("high")), "{model}");
            assert!(!told(model, "disabled", Some("xhigh")) && !told(model, "disabled", Some("max")), "{model}");
        }
        for model in ["claude-opus-4-7", "claude-opus-4-8", "claude-sonnet-5"] {
            assert!(told(model, "disabled", None) && told(model, "disabled", Some("max")), "{model}");
        }
        assert!(told("claude-sonnet-5-5", "between_tools", None) && told("claude-sonnet-5-5", "between_tools", Some("high")));
        assert!(!told("claude-sonnet-5-5", "between_tools", Some("xhigh")));
        for model in ["claude-sonnet-5-6", "claude-opus-5-5", "claude-sonnet-5", "claude-opus-4-7"] {
            assert!(!told(model, "between_tools", None), "{model}");
        }
        // The only member there is.
        assert_eq!(normal("claude-opus-5-6", r#"{ "thinking" : {"type":"disabled"} }"#), Some(("{  }".into(), false)));
    }

    #[test]
    fn a_request_that_says_what_the_model_takes_or_cannot_be_followed_is_left_alone() {
        for body in [
            r#"{"model":"m","messages":[]}"#,
            r#"{"thinking":{"type":"adaptive","display":"summarized"},"temperature":1}"#,
            r#"{"thinking":{"type":"some_new_kind","budget_tokens":5}}"#,
            r#"{"thinking":{"budget_tokens":5}}"#,
            r#"{"thinking":null}"#,
            r#"{"thinking":"enabled"}"#,
            r#"{"thinking":["enabled"]}"#,
            // Thinking said before, not asked for.
            r#"{"messages":[{"role":"assistant","content":[{"type":"thinking","thinking":"hm"}]}]}"#,
            // Twice, cut short, more than one document, not an object.
            r#"{"thinking":{"type":"enabled"},"thinking":{"type":"enabled"}}"#,
            r#"{"thinking":{"type":"enabled"}"#,
            r#"{"thinking":{"type":"enabled"}} {}"#,
            r#"["thinking"]"#,
        ] {
            assert_eq!(normalize_thinking(body.as_bytes(), "claude-opus-5-6"), None, "{body}");
        }
    }

    #[test]
    fn the_beta_of_a_budget_is_dropped_and_every_other_kept() {
        let after = |values: &[&str]| {
            let mut headers = HeaderMap::new();
            for value in values {
                headers.append(BETA_HEADER, value.parse().unwrap());
            }
            drop_interleaved_beta(&mut headers);
            headers.get_all(BETA_HEADER).iter().map(|value| value.to_str().unwrap().to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(after(&["interleaved-thinking-2025-05-14,fine-grained-tool-streaming-2025-05-14"]), ["fine-grained-tool-streaming-2025-05-14"]);
        assert_eq!(after(&["a-1 , interleaved-thinking-2025-05-14, b-2"]), ["a-1,b-2"]);
        assert!(after(&["interleaved-thinking-2025-05-14"]).is_empty());
        assert_eq!(after(&["a-1, b-2", "interleaved-thinking-2025-05-14", "c-3"]), ["a-1, b-2", "c-3"]);
        assert_eq!(after(&["a-1, b-2"]), ["a-1, b-2"]);
        assert!(after(&[]).is_empty());
    }

    #[test]
    fn its_paths() {
        let f = Messages;
        assert_eq!(f.route(&Method::POST, "/v1/messages"), Some(Route::Ask));
        assert_eq!(
            f.route(&Method::POST, "/v1/messages/count_tokens"),
            Some(Route::Side)
        );
        assert_eq!(f.route(&Method::GET, "/v1/messages"), None);
        assert_eq!(f.route(&Method::POST, "/v1/responses"), None);
    }

    #[test]
    fn the_token_is_found_in_either_place() {
        let f = Messages;
        let mut headers = HeaderMap::new();
        assert_eq!(f.token(&headers), None);
        headers.insert("authorization", "Bearer abc".parse().unwrap());
        assert_eq!(f.token(&headers), Some("abc"));
        headers.insert(KEY_HEADER, "xyz".parse().unwrap());
        assert_eq!(f.token(&headers), Some("xyz"));
    }

    #[test]
    fn sizes_are_read_from_its_usage() {
        let usage = json!({"input_tokens": 12, "cache_creation_input_tokens": 3,
            "cache_read_input_tokens": 400, "output_tokens": 55});
        assert_eq!(
            Messages.sizes(&usage),
            Sizes {
                input: Some(12),
                output: Some(55),
                cache_read: Some(400),
                cache_write: Some(3),
                reasoning: None,
                prompt: Some(415),
                ..Sizes::default()
            }
        );
        // The writes split by lifetime, and fast mode, where it says.
        let usage = json!({"input_tokens": 2, "cache_creation_input_tokens": 30, "cache_creation": {"ephemeral_5m_input_tokens": 20, "ephemeral_1h_input_tokens": 10},
            "output_tokens": 1, "speed": "fast", "inference_geo": "us"});
        let sizes = Messages.sizes(&usage);
        assert_eq!((sizes.cache_write, sizes.cache_write_long, sizes.fast, sizes.geo_us), (Some(30), Some(10), Some(true), Some(true)));
        let tokens = crate::usage::tokens(Some("messages"), &sizes);
        assert_eq!((tokens.cache_write_short, tokens.cache_write_long, tokens.input), (20, 10, 2));
    }

    #[test]
    fn the_answers_id_is_read_from_a_whole_answer_and_from_message_start() {
        assert_eq!(Messages.message_id(br#"{"id":"msg_01A","type":"message","content":[]}"#, true).as_deref(), Some("msg_01A"));
        let event = br#"{"type":"message_start","message":{"id":"msg_01B","type":"message","usage":{"input_tokens":1}}}"#;
        assert_eq!(Messages.message_id(event, false).as_deref(), Some("msg_01B"));
        assert_eq!(Messages.message_id(br#"{"type":"content_block_delta","delta":{"text":"\"id\": \"x\""}}"#, false), None);
    }

    #[test]
    fn it_says_which_event_ends_an_answer() {
        let f = Messages;
        assert!(f.ends("message_stop", br#"{"type":"message_stop"}"#));
        assert!(f.ends("", br#"{"type":"message_stop"}"#));
        assert!(f.ends("error", br#"{"type":"error","error":{}}"#));
        assert!(!f.ends("message_delta", br#"{"type":"message_delta"}"#));
        assert!(!f.ends("", br#"{"type":"content_block_stop","index":0}"#));
        // A kind named inside a piece of the answer is not the event's.
        assert!(!f.ends("", br#"{"delta":{"type":"message_stop"}}"#));
    }

    #[test]
    fn its_framing_is_told_from_what_an_answer_says() {
        use PeekEvent::{Structural, Substantive};
        let f = Messages;
        let peek = |name: &str, data: &str| f.peek_event(name, data.as_bytes());
        for (name, data) in [
            ("message_start", r#"{"type":"message_start","message":{"id":"m","content":[],"usage":{"input_tokens":1}}}"#),
            ("ping", r#"{"type":"ping"}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":""}}"#),
            // Empty thinking that counts nothing is framing.
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"","estimated_tokens":0}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":""}}"#),
            // No estimate (`null`, as Claude Code's own streams carry), or
            // one that is no count of tokens: framing, as if absent.
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"","estimated_tokens":null}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"","estimated_tokens":-5}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"","estimated_tokens":1.5}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"","estimated_tokens":"150"}}"#),
            ("content_block_stop", r#"{"type":"content_block_stop","index":0}"#),
            ("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#),
            ("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":null}}"#),
            ("message_stop", r#"{"type":"message_stop"}"#),
            // No name: the kind is in the data.
            ("", r#"{"type":"message_stop"}"#),
        ] {
            assert_eq!(peek(name, data), Structural, "{name}: {data}");
        }
        for (name, data) in [
            ("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"redacted_thinking","data":"EuYB"}}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t","name":"x","input":{}}}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"server_tool_use","id":"t"}}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":"hi"}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hi"}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}}"#),
            // Thinking withheld but counted (Claude 5.6) is something said.
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"","estimated_tokens":150}}"#),
            // The same in a redacted thinking block: no `thinking` at all.
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","estimated_tokens":50}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{"}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"s"}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"new_kind_delta"}}"#),
            ("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"refusal"}}"#),
            ("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"model_context_window_exceeded"}}"#),
            ("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"max_tokens"}}"#),
            ("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"stop_sequence"}}"#),
            ("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"pause_turn"}}"#),
            ("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"schema_enforcement_failed"}}"#),
            ("error", r#"{"type":"error","error":{"type":"overloaded_error"}}"#),
            // Events not known here say something: never held back.
            ("thinking", r#"{"type":"thinking","text":"still thinking"}"#),
            ("tick", "{}"),
            ("delta", r#"{"type":"delta","text":"x"}"#),
            // Not JSON, or not whole.
            ("content_block_delta", r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"hal"#),
        ] {
            assert_eq!(peek(name, data), Substantive, "{name}: {data}");
        }
    }

    /// Claude 5.6's empty `thinking_delta`s while it thinks are pulses,
    /// counted or not; nothing else is.
    #[test]
    fn an_empty_thinking_delta_is_a_pulse_and_nothing_else_is() {
        let f = Messages;
        for (name, data) in [
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":""}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"","estimated_tokens":null}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"","estimated_tokens":150}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","estimated_tokens":50}}"#),
            ("", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":""}}"#),
        ] {
            assert!(f.pulse(name, data.as_bytes()), "{name}: {data}");
        }
        for (name, data) in [
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":""}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":""}}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#),
            ("ping", r#"{"type":"ping"}"#),
            ("message_start", r#"{"type":"message_start","message":{"id":"m","content":[]}}"#),
            // Not JSON, or not whole.
            ("content_block_delta", r#"{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":""#),
        ] {
            assert!(!f.pulse(name, data.as_bytes()), "{name}: {data}");
        }
    }

    #[test]
    fn a_refusal_says_it_is_the_gateways() {
        let refusal = Refusal::new(
            Fault::NoRoom,
            "every account that serves small-one is limited",
        );
        let body: Value = serde_json::from_slice(&Messages.refusal(&refusal)).unwrap();
        assert_eq!(body["type"], "error");
        assert_eq!(body["error"]["origin"], "gateway");
        assert_eq!(body["error"]["code"], "no_room");
        assert!(body["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("pill.dev gateway: "));
        let event = String::from_utf8(Messages.refusal_event(&refusal)).unwrap();
        assert!(event.starts_with("event: error\ndata: {"));
        assert!(event.ends_with("\n\n"));
    }

    /// The hub away, or the gateway stopping, is never typed
    /// `overloaded_error` (which Claude Code counts as a 529 whatever the
    /// status); "no room" still is.
    #[test]
    fn a_hub_away_or_stopping_is_never_an_overloaded_error() {
        for fault in [Fault::HubAway, Fault::Stopping] {
            let refusal = Refusal::new(fault, "the hub cannot be asked now; try again").after(1);
            for bytes in [Messages.refusal(&refusal), Messages.refusal_event(&refusal)] {
                let text = String::from_utf8(bytes).unwrap();
                assert!(!text.contains("overloaded_error"), "{fault:?}: {text}");
                assert!(text.contains(r#""type":"api_error""#), "{fault:?}: {text}");
                assert!(text.contains(r#""origin":"gateway""#), "{fault:?}: {text}");
            }
        }
        for fault in [Fault::NoRoom, Fault::NoCredential, Fault::Again] {
            let body: Value = serde_json::from_slice(&Messages.refusal(&Refusal::new(fault, "x"))).unwrap();
            assert_eq!(body["error"]["type"], "overloaded_error", "{fault:?}");
        }
    }

    /// "No room" its caller is told not to send again (every account that
    /// serves the model not answering) is an `api_error`, never an
    /// `overloaded_error` Claude Code would send again as a 529, in the
    /// whole answer and in a stream's `error` event alike; still `no_room`
    /// of the gateway's. "No room" that may be sent again stays
    /// `overloaded_error`.
    #[test]
    fn no_room_not_to_be_sent_again_is_an_api_error_never_an_overloaded_error() {
        let down = Refusal::new(Fault::NoRoom, "every account that serves `m` is not answering right now").after(30).no_retry();
        for bytes in [Messages.refusal(&down), Messages.refusal_event(&down)] {
            let text = String::from_utf8(bytes).unwrap();
            assert!(!text.contains("overloaded_error"), "{text}");
            assert!(text.contains(r#""type":"api_error""#), "{text}");
            assert!(text.contains(r#""code":"no_room""#), "{text}");
            assert!(text.contains(r#""origin":"gateway""#), "{text}");
            assert!(text.contains("pill.dev gateway: every account that serves `m` is not answering right now"), "{text}");
        }
        let body: Value = serde_json::from_slice(&Messages.refusal(&down)).unwrap();
        assert_eq!(body["error"]["type"], "api_error");
        let again = Refusal::new(Fault::NoRoom, "every account that serves `m` is at a limit, with no end known");
        for bytes in [Messages.refusal(&again), Messages.refusal_event(&again)] {
            let text = String::from_utf8(bytes).unwrap();
            assert!(text.contains(r#""type":"overloaded_error""#), "{text}");
        }
    }
}
