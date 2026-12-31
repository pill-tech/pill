//! Request formats.
//!
//! A caller speaks its provider's own format, and the gateway
//! answers in the same one. A format is one small module behind the trait
//! [`Format`]: which paths are its own, where a caller puts its token, how
//! the gateway's own refusal must look for that format's callers to read
//! it, what to send during a long silence, and where a provider's answer
//! says how much was used. Nothing outside this folder knows one format
//! from another, so a third is added by writing one module and naming it in
//! [`all`].
//!
//! The gateway changes two things in a request and no more: the key, and
//! the model's name where the account calls it something else. The body is
//! never parsed and written out again: [`Reading`] finds where the model's
//! name sits, as the body arrives, and only those bytes are replaced. Where
//! a provider would refuse a request for how it is asked, or not say what it
//! used, a format may change those few bytes too
//! ([`messages::normalize_thinking`], [`chat::with_usage`]).

pub mod chat;
pub mod gemini;
pub mod messages;
pub mod responses;
mod scan;
mod top;

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use hyper::http::{HeaderMap, Method};
use serde_json::{json, Map, Value};

pub use scan::{find_usage, find_usage_at, nested_id, Kept, SseScan};
pub use top::{Found, Top, What};

use crate::error::{Origin, Refusal};
use crate::hub::{KeyIn, Sizes};

/// What one event of a streamed answer is, to a caller waiting for the
/// answer to begin ([`Format::peek_event`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeekEvent {
    /// Framing only: the answer opened, a block opened empty, a ping, the
    /// end. A stream of these alone has said nothing.
    Structural,
    /// Something of the answer itself: text, thinking, a tool call, a
    /// refusal, an error. And any event this format does not know: a new
    /// kind of event is taken to say something, never held back.
    Substantive,
}

/// Whether a JSON value holds nothing: null, an empty string, array or
/// object, or `false`.
pub(crate) fn blank(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

/// Whether a field of a JSON object is absent or holds nothing ([`blank`]).
pub(crate) fn blank_at(value: &Value, key: &str) -> bool {
    value.get(key).is_none_or(blank)
}

/// Whether some key in a JSON document holds a string that is not empty,
/// found in its bytes alone: for an event too long to be held whole, of
/// which only the first and the last parts are read. A key quoted inside a
/// string (`\"key\"`) is not a key.
pub(crate) fn says_string(bytes: &[u8], key: &str) -> bool {
    let quoted = format!("\"{key}\"");
    let quoted = quoted.as_bytes();
    let mut from = 0;
    while from + quoted.len() <= bytes.len() {
        let Some(at) = bytes[from..].windows(quoted.len()).position(|w| w == quoted) else {
            return false;
        };
        let at = from + at;
        from = at + quoted.len();
        if at > 0 && bytes[at - 1] == b'\\' {
            continue;
        }
        let mut rest = bytes[from..].iter().skip_while(|b| b.is_ascii_whitespace());
        if rest.next() != Some(&b':') {
            continue;
        }
        let mut rest = rest.skip_while(|b| b.is_ascii_whitespace());
        if rest.next() == Some(&b'"') && rest.next().is_some_and(|b| *b != b'"') {
            return true;
        }
    }
    false
}

/// What a path asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// A model request. Its answer may be streamed.
    Ask,
    /// A request beside it that names a model and is answered whole.
    Side,
}

pub trait Format: Send + Sync + 'static {
    /// The format's name, as an account names the format it speaks.
    fn name(&self) -> &'static str;

    /// What a request to this path asks for, if the path is this format's.
    fn route(&self, method: &Method, path: &str) -> Option<Route>;

    /// The token a caller sent, from where this format's callers put it.
    fn token<'a>(&self, headers: &'a HeaderMap) -> Option<&'a str> {
        bearer(headers)
    }

    /// The headers a caller's token may be in. They are taken off before a
    /// request goes on.
    fn token_headers(&self) -> &'static [&'static str] {
        &["authorization"]
    }

    /// The token a caller sent in the address's query, where this format's
    /// callers may put it there (the Gemini API's `?key=`).
    fn query_token<'a>(&self, _query: Option<&'a str>) -> Option<&'a str> {
        None
    }

    /// The path and query with any token taken out of the query: the
    /// caller's token goes no further.
    fn strip_query_token<'a>(&self, path_and_query: &'a str) -> Cow<'a, str> {
        Cow::Borrowed(path_and_query)
    }

    /// The model, where this format names it in the path rather than the
    /// body (the Gemini API's `/v1beta/models/<model>:generateContent`).
    fn model_in_path<'a>(&self, _path: &'a str) -> Option<&'a str> {
        None
    }

    /// Whether a request is streamed, where this format says so in the
    /// path rather than the body.
    fn streamed_by_path(&self, _path: &str) -> Option<bool> {
        None
    }

    /// Whether what an account answers at `path` is held for or against
    /// it: its health, its sign-in, its locks, and the thread it is bound
    /// to. A path that does not judge its account is answered whole.
    fn judges_account(&self, _path: &str) -> bool {
        true
    }

    /// Whether a request to `path` with this `stream` field is streamed.
    fn is_streamed(&self, path: &str, flag: Option<bool>) -> bool {
        self.streamed_by_path(path).unwrap_or_else(|| self.streamed(flag))
    }

    /// The key a provider of this format reports its sizes under.
    fn usage_key(&self) -> &'static str {
        "usage"
    }

    /// How an account of this format takes its key, unless it says
    /// otherwise.
    fn key_in(&self) -> KeyIn {
        KeyIn::Bearer
    }

    /// Whether a request is streamed, from its `stream` field. Both formats
    /// here answer whole unless asked to stream.
    fn streamed(&self, flag: Option<bool>) -> bool {
        flag.unwrap_or(false)
    }

    /// The gateway's own refusal, as a body this format's callers read.
    fn refusal(&self, refusal: &Refusal) -> Vec<u8>;

    /// The same, as the last event of a stream that has already begun.
    fn refusal_event(&self, refusal: &Refusal) -> Vec<u8>;

    /// A provider's own refusal of a request over the model's context
    /// window, in this format's error shape with OpenAI's `code:
    /// "context_length_exceeded"`. `message` is the whole message, the
    /// provider's own words in it; it is what pi-ai, the Pi driver and
    /// Claude Code read an overflow from. It is still the provider's
    /// refusal: `origin` says `provider`.
    fn context_overflow(&self, message: &str) -> Vec<u8>;

    /// What to send during a long silence in a streamed answer. It must
    /// mean nothing to a caller reading the stream.
    fn keep_alive(&self) -> &'static [u8] {
        b": keep-alive\n\n"
    }

    /// The kinds of event that end a streamed answer: after one of them
    /// nothing more of the answer comes, so a caller that hangs up then has
    /// had the whole of it, and one that hangs up sooner has left.
    fn last_events(&self) -> &'static [&'static str];

    /// Whether this event ends a streamed answer. `name` is the event's
    /// name, empty where the stream gave none, and `data` the first part of
    /// what it holds.
    fn ends(&self, name: &str, data: &[u8]) -> bool {
        let last = self.last_events();
        if !name.is_empty() {
            return last.contains(&name);
        }
        // No name on the event: its kind is in what it holds.
        top::top_string(data, &["type"]).is_some_and(|kind| last.contains(&kind.as_str()))
    }

    /// The same, given all that is held of the event: its first part and,
    /// for a long one, its last. A format whose last word can come at the
    /// end of a long event looks there too.
    fn ends_kept(&self, name: &str, event: &Kept) -> bool {
        self.ends(name, event.head())
    }

    /// Whether an event of a streamed answer says something of the answer,
    /// or is only its framing ([`PeekEvent`]). `name` is the event's name,
    /// empty where the stream gave none, and `data` the first part of what
    /// it holds. An event this cannot read is taken to say something.
    fn peek_event(&self, _name: &str, _data: &[u8]) -> PeekEvent {
        PeekEvent::Substantive
    }

    /// The same, given all that is held of the event. An event held whole
    /// (its head and tail together) is read whole; a longer one by its head.
    fn peek_event_kept(&self, name: &str, event: &Kept) -> PeekEvent {
        match event.joined() {
            Some(whole) => self.peek_event(name, &whole),
            None => self.peek_event(name, event.head()),
        }
    }

    /// Whether a framing event is the provider's sign that it is working on
    /// the answer, as it does about once a second while a model thinks with
    /// its thinking withheld. One says nothing; a run of them means the
    /// work, and its cost, has begun ([`PeekEvent`]). `data` is the whole
    /// event: a longer one is never a pulse.
    fn pulse(&self, _name: &str, _data: &[u8]) -> bool {
        false
    }

    /// The sizes in a `usage` object of this format.
    fn sizes(&self, usage: &Value) -> Sizes;

    /// The id the provider gave its answer, from the first part of a whole
    /// answer (`whole`) or of one event of a streamed one.
    fn message_id(&self, _head: &[u8], _whole: bool) -> Option<String> {
        None
    }

    /// What this format's callers expect of one model in the model list.
    fn list_entry(&self, name: &str, entry: &mut Map<String, Value>);

    /// What this format's callers expect around the model list.
    fn list_frame(&self, names: &[String], list: &mut Map<String, Value>);

    /// Where an account of this format posts a model request.
    fn ask_path(&self) -> &'static str;

    /// Where an account of this format posts a model request for `model`:
    /// the same for every model unless the format names it in the path.
    fn ask_path_for(&self, _model: &str) -> String {
        self.ask_path().to_owned()
    }

    /// Where an account of this format lists its models.
    fn list_path(&self) -> &'static str {
        "/v1/models"
    }

    /// Headers this format's callers always send, which the gateway puts on
    /// a request of its own to an account: one that tries a key.
    fn own_headers(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }

    /// The smallest model request this format has, for one model: a word
    /// in, as little as the format allows out, not streamed.
    fn smallest(&self, model: &str) -> Vec<u8>;
}

/// Every format the gateway speaks.
pub fn all() -> Vec<Arc<dyn Format>> {
    vec![Arc::new(messages::Messages), Arc::new(responses::Responses), Arc::new(chat::Chat), Arc::new(gemini::Gemini)]
}

/// The token in `authorization: Bearer <token>`.
pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get("authorization")?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
}

/// The value of a header that holds a token alone.
pub fn header_token<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let value = headers.get(name)?.to_str().ok()?.trim();
    (!value.is_empty()).then_some(value)
}

/// The model list every format's callers can read: each format adds the
/// fields its own callers look for, and ignores the rest.
pub fn model_list(formats: &[Arc<dyn Format>], names: &[String]) -> Vec<u8> {
    model_list_with_caps(formats, names, &std::collections::BTreeMap::new())
}

/// The model list, each model with what it is known to do (`caps`, by its
/// name): its context window, its most output, whether it reasons, takes
/// pictures (`input_modalities` too) or calls tools. Only what is known is
/// said; a model with nothing known is listed as before.
pub fn model_list_with_caps(
    formats: &[Arc<dyn Format>],
    names: &[String],
    caps: &std::collections::BTreeMap<String, pill_proto::GatewayModelCaps>,
) -> Vec<u8> {
    let data: Vec<Value> = names
        .iter()
        .map(|name| {
            let mut entry = Map::new();
            entry.insert("id".into(), Value::String(name.clone()));
            for format in formats {
                format.list_entry(name, &mut entry);
            }
            if let Some(known) = caps.get(name) {
                if let Some(window) = known.context_window {
                    entry.insert("context_window".into(), window.into());
                }
                if let Some(most) = known.max_output_tokens {
                    entry.insert("max_output_tokens".into(), most.into());
                }
                if let Some(on) = known.supports_reasoning {
                    entry.insert("supports_reasoning".into(), on.into());
                }
                if let Some(on) = known.supports_vision {
                    entry.insert("supports_vision".into(), on.into());
                }
                if let Some(modalities) = known.input_modalities() {
                    entry.insert("input_modalities".into(), modalities.into_iter().map(Value::from).collect());
                }
                if let Some(on) = known.supports_tools {
                    entry.insert("supports_tools".into(), on.into());
                }
            }
            Value::Object(entry)
        })
        .collect();
    let mut list = Map::new();
    list.insert("data".into(), Value::Array(data));
    for format in formats {
        format.list_frame(names, &mut list);
    }
    serde_json::to_vec(&Value::Object(list)).unwrap_or_default()
}

/// Where Muse Code lists its models: at the origin's root, whatever path its
/// `endpoint_transport.base_url` carries.
pub const MUSE_CODE_MODELS: &str = "/muse-code/models";
/// Every path under it: Meta's own routes, of which the gateway serves the
/// model list alone.
pub const MUSE_CODE_ROOT: &str = "/muse-code/";

/// A release date every model Muse Code is listed carries: Muse resolves
/// its default model only among models that have one.
pub const MUSE_CODE_RELEASE_DATE: &str = "2026-10-12";
/// What Muse Code is told of a model nothing is known of: room enough for
/// a turn, never zero.
pub const MUSE_CODE_CONTEXT: u64 = 200_000;
pub const MUSE_CODE_OUTPUT: u64 = 32_000;

/// The model list as Muse Code reads it (`GET /muse-code/models`): OpenAI's
/// list, each model with Muse's own `metadata["muse-code"]` (its name, a
/// release date, visible, whether it reasons and calls tools, its context
/// and most output). What is known of a model (`caps`) is said; what is not
/// is said as the most a Muse turn needs, so Muse never drops one for a
/// field it lacks.
pub fn muse_code_model_list(names: &[String], caps: &std::collections::BTreeMap<String, pill_proto::GatewayModelCaps>) -> Vec<u8> {
    let data: Vec<Value> = names
        .iter()
        .map(|name| {
            let known = caps.get(name).cloned().unwrap_or_default();
            let context = known.context_window.filter(|n| *n > 0).unwrap_or(MUSE_CODE_CONTEXT);
            let output = known.max_output_tokens.filter(|n| *n > 0).unwrap_or(MUSE_CODE_OUTPUT);
            json!({
                "id": name,
                "object": "model",
                "created": 1_700_000_000u64,
                "owned_by": "pill",
                "metadata": {
                    "muse-code": {
                        "name": name,
                        "release_date": MUSE_CODE_RELEASE_DATE,
                        "is_hidden": false,
                        "reasoning": known.supports_reasoning.unwrap_or(true),
                        "tool_call": known.supports_tools.unwrap_or(true),
                        "limit": { "context": context, "output": output },
                    }
                }
            })
        })
        .collect();
    serde_json::to_vec(&json!({ "object": "list", "data": data })).unwrap_or_default()
}

/// The code OpenAI's errors give a request over the model's context window,
/// and the one every format's [`Format::context_overflow`] carries.
pub const OVERFLOW_CODE: &str = "context_length_exceeded";

/// A provider's context overflow in OpenAI's shape, which both the chat
/// completions and the responses formats use.
fn openai_overflow(message: &str) -> Value {
    json!({
        "error": {
            "message": message,
            "type": "invalid_request_error",
            "param": null,
            "code": OVERFLOW_CODE,
            "origin": Origin::Provider.as_str(),
        }
    })
}

/// A refusal for a request that belongs to no format.
pub fn plain_refusal(refusal: &Refusal) -> Vec<u8> {
    let body = serde_json::json!({
        "error": {
            "type": refusal.fault.code(),
            "code": refusal.fault.code(),
            "message": refusal.text(),
            "origin": refusal.fault.origin().as_str(),
        }
    });
    serde_json::to_vec(&body).unwrap_or_default()
}

// --------------------------------------------------------------------- peek

/// Where a request names its model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelIn {
    /// In the body's `model` field, at `Peek::model_at`.
    #[default]
    Body,
    /// In the path. Renaming it rewrites the path; the body is untouched.
    Path,
}

/// What the gateway reads of a request's body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peek {
    /// The model the caller named.
    pub model: String,
    /// Where that name sits in the body, quotes included. Empty where the
    /// model is in the path.
    pub model_at: Range<usize>,
    /// The `stream` field, if it is there and is true or false.
    pub stream: Option<bool>,
    pub model_in: ModelIn,
}

/// The keys the gateway reads at the top level of a request.
const READ: &[&str] = &["model", "stream"];
const MODEL: usize = 0;
const STREAM: usize = 1;

/// Reads a request's body as it arrives: the model's name, where it sits,
/// and the `stream` field. It keeps those and nothing else of the body.
#[derive(Debug)]
pub struct Reading {
    top: Top,
    /// The body must name its model: false where the path names it.
    needs_model: bool,
}

impl Default for Reading {
    fn default() -> Self {
        Self {
            top: Top::new(READ),
            needs_model: true,
        }
    }
}

impl Reading {
    /// A reading of a body whose model is named in the path: a `model`
    /// field in it, if any, is not the gateway's concern.
    pub fn model_in_path() -> Self {
        Self {
            top: Top::new(READ),
            needs_model: false,
        }
    }

    /// Takes the next bytes of the body.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.top.feed(bytes);
    }

    /// The model's name and where it sits, once all of the name has
    /// arrived. None until then, and where the name cannot be used:
    /// [`Reading::fault`] says why.
    pub fn model(&self) -> Option<(String, Range<usize>)> {
        let found = self.top.found(MODEL)?;
        let name = found.string().filter(|name| !name.is_empty())?;
        Some((name, found.at.start as usize..found.at.end as usize))
    }

    /// The `stream` field as far as the body has been read: the last one,
    /// if it is true or false.
    pub fn stream(&self) -> Option<bool> {
        match self.top.found(STREAM)?.raw.as_slice() {
            b"true" => Some(true),
            b"false" => Some(false),
            _ => None,
        }
    }

    /// What is wrong with the request, as far as it has been read. `whole`
    /// says that all of it has been.
    ///
    /// A body that names its model twice is refused: which of the two a
    /// provider would go by is not for the gateway to guess, and the
    /// account is picked, and the request recorded, by one of them.
    pub fn fault(&self, whole: bool) -> Option<&'static str> {
        if self.top.bad() {
            return Some("the request is not a JSON object");
        }
        if !self.needs_model {
            return self.unfinished(whole);
        }
        if self.top.times(MODEL) > 1 {
            return Some("the request names its model twice");
        }
        if let Some(found) = self.top.found(MODEL) {
            return match (found.what, found.string()) {
                (What::String, Some(name)) if name.is_empty() => {
                    Some("the request's model is empty")
                }
                (What::String, Some(_)) => self.unfinished(whole),
                (What::Long, _) => Some("the request's model is longer than a name can be"),
                _ => Some("the request's model is not a string"),
            };
        }
        if self.top.ended() {
            return Some("the request names no model");
        }
        self.unfinished(whole)
    }

    fn unfinished(&self, whole: bool) -> Option<&'static str> {
        if whole && !self.top.ended() {
            return Some("the request is not a whole JSON object");
        }
        if self.top.trailing() {
            return Some("the request has something after its JSON object");
        }
        None
    }
}

/// Finds the model's name and the `stream` field in a whole body, without
/// changing a byte of it.
pub fn peek(body: &[u8]) -> Result<Peek, String> {
    let mut reading = Reading::default();
    reading.feed(body);
    if let Some(why) = reading.fault(true) {
        return Err(why.into());
    }
    let (model, model_at) = reading
        .model()
        .ok_or_else(|| "the request names no model".to_string())?;
    Ok(Peek {
        model,
        model_at,
        stream: reading.stream(),
        model_in: ModelIn::Body,
    })
}

/// A path with the model segment `model` (as it sits there) replaced by
/// `name_there`. Only the first occurrence after `/models/` is replaced.
pub fn path_with_model(path_and_query: &str, model: &str, name_there: &str) -> String {
    let Some(at) = path_and_query.find("/models/") else { return path_and_query.to_owned() };
    let start = at + "/models/".len();
    let rest = &path_and_query[start..];
    match rest.strip_prefix(model) {
        Some(after) if after.is_empty() || after.starts_with([':', '/', '?']) => {
            format!("{}{name_there}{after}", &path_and_query[..start])
        }
        _ => path_and_query.to_owned(),
    }
}

/// The body with the model's name replaced, and nothing else touched.
pub fn with_model(body: &[u8], peek: &Peek, name_there: &str) -> Vec<u8> {
    let quoted = serde_json::to_string(name_there).unwrap_or_else(|_| "\"\"".into());
    let mut out = Vec::with_capacity(body.len() + quoted.len());
    out.extend_from_slice(&body[..peek.model_at.start]);
    out.extend_from_slice(quoted.as_bytes());
    out.extend_from_slice(&body[peek.model_at.end..]);
    out
}

/// How a key is put on a request to an account. Every header that could
/// hold the caller's token has already been taken off. An account that
/// takes no key (`KeyIn::None`: the hub's views of a pill-router whose model
/// endpoints are open) is sent none: nothing is added.
pub fn put_key(headers: &mut HeaderMap, how: &KeyIn, key: &str) -> Result<(), String> {
    use hyper::http::header::{HeaderName, HeaderValue};
    let (name, value) = match how {
        KeyIn::None => return Ok(()),
        KeyIn::Bearer => (
            HeaderName::from_static("authorization"),
            HeaderValue::from_str(&format!("Bearer {key}")),
        ),
        KeyIn::Header(name) => (
            HeaderName::from_bytes(name.to_ascii_lowercase().as_bytes())
                .map_err(|_| "the account's key header is not a header name".to_string())?,
            HeaderValue::from_str(key),
        ),
    };
    let mut value = value.map_err(|_| "the account's key cannot go in a header".to_string())?;
    value.set_sensitive(true);
    headers.insert(name, value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No key: nothing is put on the request, whatever the credential
    /// holds. A bearer or a header of its own: the key, kept sensitive.
    #[test]
    fn a_key_goes_where_it_is_told_and_none_goes_nowhere() {
        let mut headers = HeaderMap::new();
        put_key(&mut headers, &KeyIn::None, "").unwrap();
        put_key(&mut headers, &KeyIn::None, "sk-never-sent").unwrap();
        assert!(headers.is_empty(), "{headers:?}");
        put_key(&mut headers, &KeyIn::Bearer, "sk-1").unwrap();
        assert_eq!(headers["authorization"], "Bearer sk-1");
        assert!(headers["authorization"].is_sensitive());
        put_key(&mut headers, &KeyIn::Header("X-Api-Key".into()), "sk-2").unwrap();
        assert_eq!(headers["x-api-key"], "sk-2");
        assert_eq!(headers.len(), 2);
    }

    #[test]
    fn peek_finds_the_model_and_leaves_the_body_alone() {
        let body = br#"{ "stream" : true, "input":"say \"model\": \"x\"", "model" :  "small-one" , "n": 1.0 }"#;
        let peek = peek(body).unwrap();
        assert_eq!(peek.model, "small-one");
        assert_eq!(peek.stream, Some(true));
        assert_eq!(&body[peek.model_at.clone()], br#""small-one""#);

        let out = with_model(body, &peek, "provider/its-name");
        let expected =
            String::from_utf8_lossy(body).replace("\"small-one\"", "\"provider/its-name\"");
        assert_eq!(String::from_utf8(out).unwrap(), expected);
    }

    #[test]
    fn peek_says_what_is_wrong() {
        let wrong = |body: &[u8]| peek(body).unwrap_err();
        assert!(wrong(b"not json").contains("not a JSON object"));
        assert!(wrong(br#"{"stream":true}"#).contains("names no model"));
        assert!(wrong(br#"{"model":7}"#).contains("not a string"));
        assert!(wrong(br#"{"model":["m"]}"#).contains("not a string"));
        assert!(wrong(br#"{"model":""}"#).contains("is empty"));
        assert!(wrong(br#"{"model":"m","model":"n"}"#).contains("twice"));
        assert!(wrong(br#"{"model":"m","input":["#).contains("not a whole"));
        assert!(wrong(br#"{"model":"m"} {"model":"n"}"#).contains("after its JSON object"));
        let long = format!(r#"{{"model":"{}"}}"#, "m".repeat(2000));
        assert!(wrong(long.as_bytes()).contains("longer than a name"));
        assert_eq!(
            peek(br#"{"model":"m","stream":null}"#).unwrap().stream,
            None
        );
        assert_eq!(peek(br#"{"model":"m"}"#).unwrap().stream, None);
        let spaced = peek(b" {\"stream\":false,\"model\":\"m\"}\n").unwrap();
        assert_eq!(spaced.stream, Some(false));
    }

    #[test]
    fn a_body_is_read_as_it_arrives() {
        let mut reading = Reading::default();
        reading.feed(br#"{"input":"long text", "mod"#);
        assert_eq!((reading.model(), reading.fault(false)), (None, None));
        reading.feed(br#"el":"small-o"#);
        assert_eq!(reading.model(), None);
        reading.feed(br#"ne","more":["#);
        assert_eq!(reading.model(), Some(("small-one".to_string(), 30..41)));
        assert_eq!((reading.stream(), reading.fault(false)), (None, None));
        // The rest passes, and the `stream` field is found where it comes.
        reading.feed(br#"1,2,3],"stream":true"#);
        assert_eq!(reading.stream(), None);
        reading.feed(b"}");
        assert_eq!((reading.stream(), reading.fault(true)), (Some(true), None));
    }

    #[test]
    fn what_is_wrong_is_known_as_soon_as_it_has_arrived() {
        let fault = |parts: &[&[u8]]| {
            let mut reading = Reading::default();
            for part in parts {
                reading.feed(part);
            }
            reading.fault(false)
        };
        assert_eq!(fault(&[b"  [1"]), Some("the request is not a JSON object"));
        assert_eq!(
            fault(&[br#"{"model":7,"#]),
            Some("the request's model is not a string")
        );
        assert_eq!(
            fault(&[br#"{"model":"a","x":[1,2],"#, br#""model":"b""#]),
            Some("the request names its model twice")
        );
        assert_eq!(
            fault(&[br#"{"model":"a","x":1,"mod\u0065l":"b","#]),
            Some("the request names its model twice")
        );
        assert_eq!(fault(&[br#"{"model":"a","x":"#]), None);
        assert_eq!(
            fault(&[br#"{"stream":true}"#]),
            Some("the request names no model")
        );
    }

    #[test]
    fn a_name_with_odd_letters_is_escaped() {
        let body = br#"{"model":"a"}"#;
        let peek = peek(body).unwrap();
        let out = with_model(body, &peek, "q\"uote");
        assert_eq!(out, br#"{"model":"q\"uote"}"#);
    }

    #[test]
    fn the_model_list_serves_every_format() {
        let list = model_list(&all(), &["small-one".to_string(), "large-one".to_string()]);
        let value: Value = serde_json::from_slice(&list).unwrap();
        assert_eq!(value["data"][0]["id"], "small-one");
        assert_eq!(value["data"][1]["id"], "large-one");
        // One format's callers look for these...
        assert_eq!(value["object"], "list");
        assert_eq!(value["data"][0]["object"], "model");
        // ...and the other's for these.
        assert_eq!(value["data"][0]["type"], "model");
        assert_eq!(value["has_more"], false);
        assert_eq!(value["first_id"], "small-one");
        assert_eq!(value["last_id"], "large-one");
        // ...and the Gemini API's for these.
        assert_eq!(value["models"][0]["name"], "models/small-one");
    }

    /// Muse Code's list: Spike 6's shape exactly, every model visible with
    /// a release date and limits, what is known said and the rest filled.
    #[test]
    fn muse_codes_model_list_is_the_shape_it_reads() {
        use pill_proto::GatewayModelCaps;
        let caps = std::collections::BTreeMap::from([(
            "gpt-6-sol".to_string(),
            GatewayModelCaps { context_window: Some(400_000), max_output_tokens: Some(128_000), supports_reasoning: Some(false), supports_tools: Some(true), ..Default::default() },
        )]);
        let body = muse_code_model_list(&["gpt-6-sol".into(), "house-large".into()], &caps);
        let list: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            list,
            json!({
                "object": "list",
                "data": [
                    {
                        "id": "gpt-6-sol", "object": "model", "created": 1_700_000_000u64, "owned_by": "pill",
                        "metadata": { "muse-code": { "name": "gpt-6-sol", "release_date": "2026-10-12", "is_hidden": false, "reasoning": false, "tool_call": true, "limit": { "context": 400_000, "output": 128_000 } } }
                    },
                    {
                        "id": "house-large", "object": "model", "created": 1_700_000_000u64, "owned_by": "pill",
                        "metadata": { "muse-code": { "name": "house-large", "release_date": "2026-10-12", "is_hidden": false, "reasoning": true, "tool_call": true, "limit": { "context": 200_000, "output": 32_000 } } }
                    }
                ]
            })
        );
        // A zero known is no limit at all: the fallback, never zero.
        let zero = std::collections::BTreeMap::from([("z".to_string(), GatewayModelCaps { context_window: Some(0), max_output_tokens: Some(0), ..Default::default() })]);
        let list: Value = serde_json::from_slice(&muse_code_model_list(&["z".into()], &zero)).unwrap();
        assert_eq!(list["data"][0]["metadata"]["muse-code"]["limit"], json!({ "context": 200_000, "output": 32_000 }));
        let empty: Value = serde_json::from_slice(&muse_code_model_list(&[], &zero)).unwrap();
        assert_eq!(empty, json!({ "object": "list", "data": [] }));
    }

    #[test]
    fn the_model_list_says_only_what_is_known_of_each_model() {
        use pill_proto::GatewayModelCaps;
        let names = ["claude-opus-5-5".to_string(), "old-chat".to_string(), "lab/x".to_string()];
        let caps = std::collections::BTreeMap::from([
            (
                "claude-opus-5-5".to_string(),
                GatewayModelCaps { context_window: Some(1_000_000), max_output_tokens: Some(64_000), supports_reasoning: Some(true), supports_vision: Some(true), supports_tools: Some(true), ..Default::default() },
            ),
            ("old-chat".to_string(), GatewayModelCaps { supports_reasoning: Some(false), supports_vision: Some(false), ..Default::default() }),
        ]);
        let value: Value = serde_json::from_slice(&model_list_with_caps(&all(), &names, &caps)).unwrap();
        let opus = &value["data"][0];
        assert_eq!((opus["context_window"].as_u64(), opus["max_output_tokens"].as_u64()), (Some(1_000_000), Some(64_000)));
        assert_eq!((opus["supports_reasoning"].as_bool(), opus["supports_vision"].as_bool(), opus["supports_tools"].as_bool()), (Some(true), Some(true), Some(true)));
        assert_eq!(opus["input_modalities"], serde_json::json!(["text", "image"]));
        assert_eq!(opus["type"], "model", "each format's fields stay");
        let old = &value["data"][1];
        assert_eq!((old["supports_reasoning"].as_bool(), old["input_modalities"].clone()), (Some(false), serde_json::json!(["text"])));
        assert!(old.get("context_window").is_none() && old.get("supports_tools").is_none());
        // Nothing known: nothing said, as the plain list.
        let x = value["data"][2].as_object().unwrap();
        for field in ["context_window", "max_output_tokens", "supports_reasoning", "supports_vision", "input_modalities", "supports_tools"] {
            assert!(!x.contains_key(field), "{field}");
        }
        assert_eq!(model_list(&all(), &names), model_list_with_caps(&all(), &names, &Default::default()));
    }

    #[test]
    fn a_model_in_the_path_is_renamed_there_alone() {
        assert_eq!(
            path_with_model("/v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse", "gemini-2.5-pro", "gemini-2.5-pro(high)"),
            "/v1beta/models/gemini-2.5-pro(high):streamGenerateContent?alt=sse"
        );
        // Only a whole segment is the model.
        assert_eq!(path_with_model("/v1beta/models/gemini-2.5-pro-x:generateContent", "gemini-2.5-pro", "y"), "/v1beta/models/gemini-2.5-pro-x:generateContent");
        let mut reading = Reading::model_in_path();
        reading.feed(br#"{"contents":[{"parts":[{"text":"hi"}]}]}"#);
        assert_eq!(reading.fault(true), None);
        assert_eq!(reading.model(), None);
    }
}
