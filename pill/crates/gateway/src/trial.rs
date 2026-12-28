//! A key tried before its account is added.
//!
//! An account added with a key, at the address it names, is tried before
//! the hub writes its row. The gateway lists the models at that address
//! with that key. Where the address has no list, it makes one smallest
//! request instead, to the first model the account names. Refused, the
//! hub writes nothing and gives the reason.
//!
//! The hub calls this itself, in its own process, with the same trusted
//! certificates its gateway is given: [`Trier::try_key`]. Nothing is
//! written anywhere, and the key is never in what comes back.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper::http::header::{HeaderName, HeaderValue, ACCEPT, ACCEPT_ENCODING, CONTENT_TYPE};
use hyper::http::{HeaderMap, Method};
use hyper::{Request, Uri};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use serde::Serialize;
use serde_json::Value;
use tokio::time::Instant;

use crate::connect::{tcp, Tcp};
use crate::error::Origin;
use crate::format::{self, Format};
use crate::hub::{KeyIn, Secret};
use crate::upstream;

/// The most of an answer read while trying a key. A list longer than this
/// is not a list the gateway takes.
const MOST: usize = 4 * 1024 * 1024;
/// The most of a provider's reason given back.
const REASON: usize = 300;

/// Why a key is not tried at an address with no list of models where the
/// account names none: nothing is wrong with the key or the address, a
/// model named is all that is missing ([`Refused::wants_model`]).
const WANTS_MODEL: &str = "the address lists no models, and the account names no model to try one request with";

/// What is tried.
#[derive(Clone, Debug)]
pub struct Trial {
    /// The request format the address speaks, by the format's name.
    pub format: String,
    /// Where it is reached: everything before the format's own paths.
    pub address: String,
    pub key: Secret,
    /// How the key is put on a request. None: the way its format does.
    pub key_in: Option<KeyIn>,
    /// The models the account says it serves, by their names there. The
    /// first is the one a smallest request goes to.
    pub models: Vec<String>,
    /// Where the address lists its models, where not where its format
    /// does ([`Format::list_path`]): Meta's API answers
    /// `/muse-code/models` at once and never answers `/v1/models`
    /// ([`list_path_for`]).
    pub list_path: Option<String>,
}

/// Where Meta's API lists its models: `/v1/models` there never answers.
pub const META_LIST_PATH: &str = "/muse-code/models";

/// An address's origin: its scheme and authority, with no path, query or
/// fragment (`https://api.meta.ai/v1` is `https://api.meta.ai`).
pub(crate) fn origin_of(address: &str) -> &str {
    let after_scheme = address.find("://").map_or(0, |at| at + 3);
    let end = address[after_scheme..].find(['/', '?', '#']).map_or(address.len(), |at| after_scheme + at);
    &address[..end]
}

/// Where an address lists its models, where not where its format does:
/// Meta's API (`api.meta.ai`) at [`META_LIST_PATH`]. None: its format's.
pub fn list_path_for(address: &str) -> Option<String> {
    let rest = address.trim().split_once("://").map(|(_, rest)| rest)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    let host = host.split(':').next().unwrap_or_default().trim_end_matches('.').to_ascii_lowercase();
    (host == "api.meta.ai").then(|| META_LIST_PATH.to_owned())
}

/// How the key was shown to work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Tried {
    /// The address listed its models for the key.
    Listed {
        /// What it listed.
        models: Vec<String>,
        /// Models the account names that the list does not have.
        missing: Vec<String>,
        /// What it listed, with what the list says each can do (its context
        /// window, its most output, whether it reasons, takes pictures or
        /// calls tools), each by its id.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        found: Vec<pill_proto::FoundModel>,
    },
    /// The address has no list, and answered one smallest request.
    Answered { model: String },
}

/// Why the key was not taken.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Refused {
    pub reason: String,
    /// The status the address answered with, where it answered.
    pub status: Option<u16>,
    /// `provider` where the address said no; `gateway` where it was not
    /// reached, did not answer in time, or what was given cannot be tried.
    pub origin: Origin,
    /// Trying again later may work: the address was not reached, did not
    /// answer in time, was busy or failed on its own side. False: the key
    /// or the address is wrong as given.
    pub later: bool,
    /// The address took the one smallest request for what it is and turned
    /// down the model it named: neither the key nor the address is at
    /// fault. False where that is not plain from its answer (a page not
    /// found, by a server that serves no models).
    pub model: bool,
}

impl Refused {
    /// Whether a model named is all the trial wanted: the address answered
    /// that it has no list, and the account names none to ask one of.
    pub fn wants_model(&self) -> bool {
        self.origin == Origin::Gateway && self.reason == WANTS_MODEL
    }

    fn gateway(reason: impl Into<String>, later: bool) -> Refused {
        Refused {
            reason: reason.into(),
            status: None,
            origin: Origin::Gateway,
            later,
            model: false,
        }
    }
}

/// Tries keys. Made once: reading the system's certificates takes long
/// enough to matter.
pub struct Trier {
    client: Client<HttpsConnector<Tcp>, Full<Bytes>>,
    formats: Vec<Arc<dyn Format>>,
    within: Duration,
}

impl Trier {
    /// `trusted` names files of certificates, in PEM, trusted besides the
    /// system's, as the gateway's own setting does. `connect` is how long
    /// reaching the address may take, `within` how long the whole trial
    /// may.
    pub fn new(trusted: &[PathBuf], connect: Duration, within: Duration) -> Result<Trier, String> {
        let tls = upstream::tls(trusted)?;
        let connector = HttpsConnector::from((tcp(connect, None), tls));
        let client = Client::builder(TokioExecutor::new())
            .pool_max_idle_per_host(0)
            .build(connector);
        Ok(Trier {
            client,
            formats: format::all(),
            within,
        })
    }

    /// Tries a key at an address: its list of models, or where it has
    /// none, one smallest request.
    pub async fn try_key(&self, trial: &Trial) -> Result<Tried, Refused> {
        let Some(format) = self.formats.iter().find(|f| f.name() == trial.format) else {
            return Err(Refused::gateway(
                format!(
                    "the gateway speaks no format named `{}`; nothing was sent",
                    trial.format
                ),
                false,
            ));
        };
        let base = trial.address.trim().trim_end_matches('/');
        if !(base.starts_with("http://") || base.starts_with("https://")) {
            return Err(Refused::gateway(
                "the address must begin with http:// or https://; nothing was sent",
                false,
            ));
        }
        // Its own list path is at the address's origin (Meta's
        // `/muse-code/models`, whatever path the base URL carries: never
        // under `/v1`, where Meta's catch-all never answers); else its
        // format's, under the address.
        let list_url = match trial.list_path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            Some(path) if path.starts_with('/') && !path.starts_with("//") && !path.contains("://") => format!("{}{path}", origin_of(base)),
            Some(_) => {
                return Err(Refused::gateway("the list path must begin with `/`; nothing was sent", false));
            }
            None => crate::subscription::join(base, format.list_path()),
        };
        let by = Instant::now() + self.within;
        let seconds = self.within.as_secs_f32();
        let late = || Refused::gateway(format!("the address did not answer in {seconds} s"), true);

        let listed = tokio::time::timeout_at(
            by,
            self.send(format, trial, &list_url, Method::GET, Vec::new()),
        )
        .await
        .map_err(|_| late())??;
        let listed = match listed {
            (status, body) if (200..300).contains(&status) => listed_in(&body),
            // No list at this address.
            (404 | 405 | 501, _) => None,
            (status, body) => return Err(refused(status, &body, trial)),
        };
        if let Some(found) = listed {
            // A model id that repeats the key is never passed on: a
            // provider listing it would put the key in the record.
            let found = unechoed_found(found, trial.key.expose());
            let models: Vec<String> = found.iter().map(|f| f.name.clone()).collect();
            let missing = trial
                .models
                .iter()
                .filter(|name| !models.contains(name))
                .cloned()
                .collect();
            return Ok(Tried::Listed { models, missing, found });
        }

        let Some(model) = trial.models.first() else {
            return Err(Refused::gateway(WANTS_MODEL, false));
        };
        let (status, body) = tokio::time::timeout_at(
            by,
            self.send(
                format,
                trial,
                &crate::subscription::join(base, &format.ask_path_for(model)),
                Method::POST,
                format.smallest(model),
            ),
        )
        .await
        .map_err(|_| late())??;
        if (200..300).contains(&status) {
            Ok(Tried::Answered {
                model: model.clone(),
            })
        } else {
            Err(Refused { model: turns_down_model(status, &body, model), ..refused(status, &body, trial) })
        }
    }

    /// One request to `url`, and the status and the first part of its answer.
    async fn send(
        &self,
        format: &Arc<dyn Format>,
        trial: &Trial,
        url: &str,
        method: Method,
        body: Vec<u8>,
    ) -> Result<(u16, Bytes), Refused> {
        let uri: Uri = url.parse().map_err(|_| {
            Refused::gateway("the address cannot be called; nothing was sent", false)
        })?;
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
        if method == Method::POST {
            headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        }
        for (name, value) in format.own_headers() {
            headers.insert(
                HeaderName::from_static(name),
                HeaderValue::from_static(value),
            );
        }
        let how = trial.key_in.clone().unwrap_or_else(|| format.key_in());
        format::put_key(&mut headers, &how, trial.key.expose())
            .map_err(|why| Refused::gateway(format!("{why}; nothing was sent"), false))?;
        let mut request = Request::new(Full::new(Bytes::from(body)));
        *request.method_mut() = method;
        *request.uri_mut() = uri;
        *request.headers_mut() = headers;

        let answer = self.client.request(request).await.map_err(|error| {
            if error.is_connect() {
                match upstream::tls_failure(&error) {
                    // The key goes only to an address that has shown a
                    // certificate the gateway accepts.
                    Some(why) => Refused::gateway(
                        format!("the TLS handshake with the address failed, and nothing was sent ({why})"),
                        false,
                    ),
                    None => Refused::gateway("the address could not be reached", true),
                }
            } else {
                Refused::gateway("the connection was cut before the address answered", true)
            }
        })?;
        let status = answer.status().as_u16();
        let body = Limited::new(answer.into_body(), MOST)
            .collect()
            .await
            .map_err(|_| Refused {
                reason: format!(
                    "the address's answer was cut, or longer than {} MiB",
                    MOST / (1024 * 1024)
                ),
                status: Some(status),
                origin: Origin::Gateway,
                later: true,
                model: false,
            })?
            .to_bytes();
        Ok((status, body))
    }
}

/// The model ids in a list, if the answer is one.
#[cfg(test)]
fn models_in(body: &[u8]) -> Option<Vec<String>> {
    listed_in(body).map(|found| found.into_iter().map(|f| f.name).collect())
}

/// The models in a list, if the answer is one, with what the list says
/// each can do: `data`, each with an `id` (OpenAI's, Anthropic's,
/// OpenRouter's, Meta's), or the Gemini API's `models`, each with a `name`.
/// One Meta hides (`metadata["muse-code"].is_hidden`: its image models and
/// contributors' builds) is no model of the list.
fn listed_in(body: &[u8]) -> Option<Vec<pill_proto::FoundModel>> {
    let list: Value = serde_json::from_slice(body).ok()?;
    if let Some(data) = list.get("data").and_then(Value::as_array) {
        let mut found = Vec::new();
        for entry in data {
            let id = entry.get("id").and_then(Value::as_str)?;
            if muse_code(entry).and_then(|m| m.get("is_hidden")).and_then(Value::as_bool) == Some(true) {
                continue;
            }
            found.push(found_in(id, entry));
        }
        return Some(found);
    }
    // The Gemini API's list: `{"models": [{"name": "models/<id>"}]}`.
    let models = list.get("models")?.as_array()?;
    models
        .iter()
        .map(|entry| {
            let name = entry.get("name").and_then(Value::as_str)?;
            Some(found_in(name.strip_prefix("models/").unwrap_or(name), entry))
        })
        .collect()
}

/// Meta's own word on a model in its list: `metadata["muse-code"]`.
fn muse_code(entry: &Value) -> Option<&Value> {
    entry.get("metadata")?.get("muse-code").filter(|m| m.is_object())
}

/// One listed model, with what its entry says it can do. A field the entry
/// does not say is left unknown. Anthropic's `capabilities` (image and PDF
/// input, thinking, effort levels) are read first, as for a Claude sign-in;
/// then the entry's own fields, OpenCode Zen's (`capabilities.tools`,
/// `capabilities.reasoning`, `limit`, `modalities`) among them; Meta's
/// (`metadata["muse-code"]`) where those say nothing.
fn found_in(id: &str, entry: &Value) -> pill_proto::FoundModel {
    let muse = muse_code(entry);
    let at = |path: &str| -> Option<&Value> {
        match path.strip_prefix("muse:") {
            Some(rest) => rest.split('.').try_fold(muse?, |v, key| v.get(key)),
            None => path.split('.').try_fold(entry, |v, key| v.get(key)),
        }
    };
    let number = |paths: &[&str]| paths.iter().find_map(|p| at(p).and_then(Value::as_u64)).filter(|n| *n > 0);
    let flag = |paths: &[&str]| paths.iter().find_map(|p| at(p).and_then(Value::as_bool));
    let strings = |path: &str| -> Option<Vec<String>> {
        at(path).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_ascii_lowercase).collect())
    };
    let parameters = strings("supported_parameters").unwrap_or_default();
    let has_parameter = |names: &[&str]| parameters.iter().any(|p| names.contains(&p.as_str()));
    let display_name = ["display_name", "displayName"]
        .iter()
        .find_map(|k| entry.get(*k).and_then(Value::as_str))
        .or_else(|| entry.get("name").and_then(Value::as_str).filter(|n| !n.starts_with("models/") && *n != id))
        .or_else(|| at("muse:name").and_then(Value::as_str).filter(|n| *n != id))
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_owned);
    let claude = |key: &str| pill_proto::api::claude_capability(entry, key);
    let supports_reasoning = claude("thinking")
        .or_else(|| flag(&["supports_reasoning", "reasoning", "supportsThinking", "thinking", "capabilities.reasoning.supported", "muse:reasoning"]))
        .or_else(|| at("supported_reasoning_levels").and_then(Value::as_array).filter(|a| !a.is_empty()).map(|_| true))
        .or_else(|| has_parameter(&["reasoning", "include_reasoning"]).then_some(true));
    // Some and empty: it says it takes none, so not its family's either.
    let efforts = pill_proto::api::claude_efforts(entry).or_else(|| zen_efforts(entry));
    // OpenRouter's `architecture.input_modalities` names PDFs `file`; Zen's
    // `modalities.input` names each by its MIME type.
    let (modalities, file_is_pdf) = match strings("input_modalities").filter(|m| !m.is_empty()) {
        Some(own) => (Some(own), false),
        None => match strings("architecture.input_modalities").filter(|m| !m.is_empty()) {
            Some(openrouter) => (Some(openrouter), true),
            None => match strings("modalities.input").filter(|m| !m.is_empty()) {
                Some(zen) => (Some(zen.iter().map(|m| modality_of_mime(m).to_owned()).collect()), false),
                None => (strings("muse:modalities.input").filter(|m| !m.is_empty()), false),
            },
        },
    };
    let media = pill_proto::catalog::media_said(modalities.iter().flatten().map(String::as_str), file_is_pdf);
    let supports_vision = claude("image_input")
        .or_else(|| flag(&["supports_vision", "supportsImages"]))
        .or_else(|| modalities.map(|m| m.iter().any(|m| m == "image")));
    let supports_tools = flag(&["supports_tools", "capabilities.tools.supported", "muse:tool_call"]).or_else(|| has_parameter(&["tools"]).then_some(true));
    pill_proto::FoundModel {
        name: id.to_owned(),
        id: id.to_owned(),
        display_name,
        context_window: number(&["context_window", "context_length", "max_input_tokens", "max_context_window", "max_model_len", "max_context_length", "inputTokenLimit", "top_provider.context_length", "limit.context", "muse:limit.context"]),
        max_output_tokens: number(&["max_output_tokens", "max_tokens", "max_completion_tokens", "outputTokenLimit", "top_provider.max_completion_tokens", "limit.output", "muse:limit.output"]),
        supports_tools,
        supports_reasoning,
        supports_vision,
        supports_pdf: claude("pdf_input").or(media.pdf),
        supports_audio: media.audio,
        supports_video: media.video,
        small_fast: None,
        no_efforts: efforts.as_ref().is_some_and(Vec::is_empty),
        efforts: efforts.unwrap_or_default(),
        speeds: Vec::new(),
    }
}

/// The levels of an OpenCode Zen entry's `capabilities.reasoning`
/// (`{"supported": true, "effort": ["low", "high"]}`), the known ones in
/// order, told as [`pill_proto::api::claude_efforts`] tells Claude's: `Some`
/// and empty where it says it does not reason, so takes no effort; None
/// where it names no known level (one that reasons on a token budget or a
/// switch alone), or does not say whether it reasons.
fn zen_efforts(entry: &Value) -> Option<Vec<String>> {
    let reasoning = entry.get("capabilities")?.get("reasoning")?;
    if !reasoning.get("supported")?.as_bool()? {
        return Some(Vec::new());
    }
    let said = reasoning.get("effort")?.as_array()?.iter().filter_map(Value::as_str);
    Some(pill_proto::api::known_efforts(said)).filter(|levels| !levels.is_empty())
}

/// The modality a MIME type is of (`image/png` is `image`,
/// `application/pdf` is `pdf`); any other word as it is.
fn modality_of_mime(token: &str) -> &str {
    match token.trim().split_once('/') {
        Some(("application", "pdf")) => "pdf",
        Some((kind @ ("text" | "image" | "audio" | "video"), _)) => kind,
        _ => token,
    }
}

/// The address said no.
fn refused(status: u16, body: &[u8], trial: &Trial) -> Refused {
    let said = reason_in(body).map(|said| hide(&said, trial.key.expose()));
    let what = match status {
        401 | 403 => "the key was refused",
        429 => "the address is busy",
        _ if status >= 500 => "the address failed",
        _ => "the address refused the request",
    };
    let reason = match said {
        Some(said) => format!("{what} ({status}): {said}"),
        None => format!("{what} ({status})"),
    };
    Refused {
        reason,
        status: Some(status),
        origin: Origin::Provider,
        later: status == 408 || status == 429 || status >= 500,
        model: false,
    }
}

/// Whether the answer to the one smallest request turns down the model it
/// named, rather than being any server's to a path it does not know. A
/// provider says so in JSON, with a reason: of a 400 or 422 that is enough,
/// the path being right; a 404 has to speak of the model, as anything else
/// may answer 404 in JSON too.
fn turns_down_model(status: u16, body: &[u8], model: &str) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(body) else { return false };
    let Some(said) = value.is_object().then(|| reason_in(body)).flatten() else { return false };
    let code = ["code", "type"].iter().filter_map(|k| value.get("error").unwrap_or(&value).get(*k)?.as_str()).any(|c| c.contains("model"));
    let said = said.to_ascii_lowercase();
    match status {
        400 | 422 => true,
        404 => code || said.contains("model") || said.contains(&model.trim().to_ascii_lowercase()),
        _ => false,
    }
}

/// What an error answer says, in either format's way or as plain text.
fn reason_in(body: &[u8]) -> Option<String> {
    let said = match serde_json::from_slice::<Value>(body) {
        Ok(value) => {
            let error = value.get("error");
            [
                error.and_then(|e| e.get("message")),
                error,
                value.get("message"),
                value.get("detail"),
            ]
            .into_iter()
            .flatten()
            .find_map(Value::as_str)
            .map(str::to_owned)?
        }
        Err(_) => String::from_utf8_lossy(body).into_owned(),
    };
    let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
    if said.is_empty() {
        return None;
    }
    let mut cut = said;
    if cut.len() > REASON {
        let at = (0..=REASON)
            .rev()
            .find(|at| cut.is_char_boundary(*at))
            .unwrap_or(0);
        cut.truncate(at);
        cut.push('…');
    }
    Some(cut)
}

/// The model ids a provider listed, but for any that repeat the key it was
/// given (whole, or its first part): `hide` would change them.
#[cfg(test)]
fn unechoed(models: Vec<String>, key: &str) -> Vec<String> {
    models.into_iter().filter(|id| !echoes(id, key)).collect()
}

/// The models a provider listed, but for any whose id repeats the key it
/// was given, as [`unechoed`] has it; a name for people that repeats it is
/// dropped too.
fn unechoed_found(found: Vec<pill_proto::FoundModel>, key: &str) -> Vec<pill_proto::FoundModel> {
    found
        .into_iter()
        .filter(|f| !echoes(&f.name, key) && !echoes(&f.id, key))
        .map(|mut f| {
            if f.display_name.as_deref().is_some_and(|d| echoes(d, key)) {
                f.display_name = None;
            }
            f
        })
        .collect()
}

/// Whether `said` repeats the key (whole, or a long enough first part).
fn echoes(said: &str, key: &str) -> bool {
    let key = key.trim();
    if key.is_empty() {
        return false;
    }
    // A long enough first part of the key is the key's too.
    let head = key.get(..ECHO_HEAD).filter(|_| key.len() > ECHO_HEAD);
    hide(said, key) != said || head.is_some_and(|head| said.contains(head))
}

/// How much of a key's start a listed id may not carry.
const ECHO_HEAD: usize = 16;

/// A provider may repeat the key it was given in its reason: it is never
/// passed on.
fn hide(said: &str, key: &str) -> String {
    let key = key.trim();
    if key.is_empty() {
        return said.to_owned();
    }
    let mut out = said.replace(key, "[the key]");
    // A reason cut short may end in the first part of the key.
    for keep in (8..key.len()).rev() {
        if let Some(head) = key.get(..keep) {
            if out.ends_with(&format!("{head}…")) {
                let at = out.len() - head.len() - '…'.len_utf8();
                out.truncate(at);
                out.push_str("[the key]…");
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_is_read_and_anything_else_is_not() {
        let list = br#"{"object":"list","data":[{"id":"small-one"},{"id":"large-one","x":1}]}"#;
        assert_eq!(
            models_in(list),
            Some(vec!["small-one".to_owned(), "large-one".to_owned()])
        );
        assert_eq!(models_in(br#"{"data":[]}"#), Some(vec![]));
        assert_eq!(models_in(br#"{"data":[{"name":"x"}]}"#), None);
        assert_eq!(models_in(b"<html>hello</html>"), None);
        assert_eq!(models_in(br#"{"models":[{"id":"x"}]}"#), None);
    }

    #[test]
    fn a_reason_is_found_in_either_format() {
        let messages = br#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
        assert_eq!(reason_in(messages).as_deref(), Some("invalid x-api-key"));
        let responses = br#"{"error":{"message":"Incorrect key", "type":"invalid_request_error"}}"#;
        assert_eq!(reason_in(responses).as_deref(), Some("Incorrect key"));
        assert_eq!(reason_in(br#"{"error":"no"}"#).as_deref(), Some("no"));
        assert_eq!(
            reason_in(br#"{"detail":"Not  allowed"}"#).as_deref(),
            Some("Not allowed")
        );
        assert_eq!(reason_in(b"  forbidden\n").as_deref(), Some("forbidden"));
        assert_eq!(reason_in(b""), None);
        let long = "a".repeat(1000);
        assert_eq!(
            reason_in(long.as_bytes()).unwrap().chars().count(),
            REASON + 1
        );
    }

    #[test]
    fn the_key_never_comes_back_in_a_reason() {
        let key = "made-up-key-0123456789";
        assert_eq!(
            hide("Incorrect key provided: made-up-key-0123456789.", key),
            "Incorrect key provided: [the key]."
        );
        assert_eq!(hide("bad key made-up-key-01…", key), "bad key [the key]…");
        assert_eq!(hide("nothing here", key), "nothing here");
    }

    #[test]
    fn a_listed_model_id_that_repeats_the_key_is_dropped() {
        let key = "made-up-key-0123456789abcdef";
        let listed = vec![
            "gpt-6".to_owned(),
            key.to_owned(),
            format!("prefix/{key}"),
            "made-up-key-0123456789-model".to_owned(),
            "claude-sonnet-5-5".to_owned(),
        ];
        assert_eq!(unechoed(listed.clone(), key), ["gpt-6", "claude-sonnet-5-5"]);
        assert_eq!(unechoed(listed.clone(), "  "), listed);
        // A short key: only the key itself.
        assert_eq!(unechoed(vec!["abc".into(), "xabcx".into(), "def".into()], "abc"), ["def"]);
        // The models found with what they can do: the same guard.
        let found = listed_in(
            format!(r#"{{"data":[{{"id":"gpt-6","display_name":"has {key} in it"}},{{"id":"{key}"}},{{"id":"made-up-key-0123456789-x"}},{{"id":"ok"}}]}}"#)
                .as_bytes(),
        )
        .unwrap();
        let found = unechoed_found(found, key);
        assert_eq!(found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["gpt-6", "ok"]);
        assert_eq!(found[0].display_name, None, "a name for people that repeats the key is dropped");
        assert_eq!(unechoed_found(listed_in(br#"{"data":[{"id":"a"}]}"#).unwrap(), " ").len(), 1);
    }

    #[test]
    fn what_a_list_says_each_model_can_do_is_read() {
        let list = br#"{"object":"list","data":[
            {"id":"claude-opus-5-5","display_name":"Claude Opus 5.5","max_input_tokens":1000000,"max_tokens":64000,"supports_reasoning":true,"supports_vision":true},
            {"id":"gpt-6-codex","context_window":400000,"max_output_tokens":128000,"supported_reasoning_levels":[{"effort":"high"}],"input_modalities":["text","image"],"supports_tools":true},
            {"id":"old-chat","context_length":16000,"max_completion_tokens":4096,"supports_reasoning":false,"input_modalities":["text"]},
            {"id":"deepseek/deepseek-v4","name":"DeepSeek V4","context_length":163840,
             "architecture":{"input_modalities":["text"]},
             "top_provider":{"context_length":131072,"max_completion_tokens":65536},
             "supported_parameters":["tools","reasoning","include_reasoning","temperature"]},
            {"id":"lab/plain","top_provider":{"context_length":32000,"max_completion_tokens":null},"supported_parameters":["temperature"]},
            {"id":"bare"}
        ]}"#;
        let found = listed_in(list).unwrap();
        let by = |id: &str| found.iter().find(|f| f.id == id).unwrap().clone();
        let opus = by("claude-opus-5-5");
        assert_eq!((opus.display_name.as_deref(), opus.context_window, opus.max_output_tokens, opus.supports_reasoning, opus.supports_vision), (Some("Claude Opus 5.5"), Some(1_000_000), Some(64_000), Some(true), Some(true)));
        assert_eq!(opus.name, "claude-opus-5-5");
        let codex = by("gpt-6-codex");
        assert_eq!((codex.context_window, codex.max_output_tokens, codex.supports_reasoning, codex.supports_vision, codex.supports_tools), (Some(400_000), Some(128_000), Some(true), Some(true), Some(true)));
        let old = by("old-chat");
        assert_eq!((old.context_window, old.max_output_tokens, old.supports_reasoning, old.supports_vision), (Some(16_000), Some(4_096), Some(false), Some(false)));
        // OpenRouter's: its own `context_length` before its top provider's.
        let ds = by("deepseek/deepseek-v4");
        assert_eq!((ds.display_name.as_deref(), ds.context_window, ds.max_output_tokens, ds.supports_reasoning, ds.supports_vision, ds.supports_tools), (Some("DeepSeek V4"), Some(163_840), Some(65_536), Some(true), Some(false), Some(true)));
        let plain = by("lab/plain");
        assert_eq!((plain.context_window, plain.max_output_tokens, plain.supports_reasoning, plain.supports_tools), (Some(32_000), None, None, None));
        // Nothing said: nothing known, never a guess.
        assert_eq!(by("bare"), pill_proto::FoundModel { name: "bare".into(), id: "bare".into(), ..Default::default() });
        // The Gemini API's list.
        let gemini = br#"{"models":[{"name":"models/gemini-4-neon","displayName":"Gemini 4 Neon","inputTokenLimit":1048576,"outputTokenLimit":65536,"thinking":true},{"name":"models/text-embedding-005","displayName":"Embedding","inputTokenLimit":2048,"outputTokenLimit":1}]}"#;
        let found = listed_in(gemini).unwrap();
        assert_eq!(found[0].name, "gemini-4-neon");
        assert_eq!((found[0].display_name.as_deref(), found[0].context_window, found[0].max_output_tokens, found[0].supports_reasoning), (Some("Gemini 4 Neon"), Some(1_048_576), Some(65_536), Some(true)));
        assert_eq!((found[1].name.as_str(), found[1].supports_reasoning), ("text-embedding-005", None));
    }

    /// PDFs, audio and video as a list says them, deny by default:
    /// OpenRouter's `file` is a PDF, `document` anywhere is one, and a list
    /// that names none of them says each is not taken. No list: nothing
    /// said.
    #[test]
    fn what_media_a_list_says_a_model_takes_is_read() {
        let list = br#"{"data":[
            {"id":"google/gemini-4-neon","architecture":{"input_modalities":["text","image","file","audio","video"]}},
            {"id":"anthropic/claude-opus-5-5","architecture":{"input_modalities":["image","text","file"]}},
            {"id":"lab/doc","input_modalities":["text","document"]},
            {"id":"lab/files","input_modalities":["text","file"]},
            {"id":"lab/text","input_modalities":["text","image"]},
            {"id":"lab/none"}
        ]}"#;
        let found = listed_in(list).unwrap();
        let media = |id: &str| {
            let f = found.iter().find(|f| f.id == id).unwrap();
            (f.supports_pdf, f.supports_audio, f.supports_video)
        };
        assert_eq!(media("google/gemini-4-neon"), (Some(true), Some(true), Some(true)));
        assert_eq!(media("anthropic/claude-opus-5-5"), (Some(true), Some(false), Some(false)));
        assert_eq!(media("lab/doc"), (Some(true), Some(false), Some(false)));
        assert_eq!(media("lab/files"), (Some(false), Some(false), Some(false)), "a `file` outside OpenRouter's list is no PDF");
        assert_eq!(media("lab/text"), (Some(false), Some(false), Some(false)));
        assert_eq!(media("lab/none"), (None, None, None));
    }

    /// An Anthropic API key's `/v1/models` says what each Claude takes in
    /// `capabilities`, as a Claude sign-in's does: image and PDF input,
    /// thinking and its effort levels are read the same way.
    #[test]
    fn anthropics_capabilities_are_read_as_for_a_claude_sign_in() {
        let list = br#"{"data":[
            {"type":"model","id":"claude-opus-5-6","display_name":"Claude Opus 5.6","max_input_tokens":1000000,"max_tokens":128000,
             "capabilities":{
                "batch":{"supported":true},
                "image_input":{"supported":true},
                "pdf_input":{"supported":true},
                "thinking":{"supported":true,"types":{"enabled":{"supported":false},"adaptive":{"supported":true}}},
                "effort":{"supported":true,"max":{"supported":true},"low":{"supported":true},"medium":{"supported":true},"high":{"supported":true},"xhigh":{"supported":true}}}},
            {"id":"claude-partial","capabilities":{
                "image_input":{"supported":false},
                "pdf_input":{},
                "thinking":{"supported":false},
                "effort":{"supported":true,"low":{"supported":true},"high":{"supported":false},"max":{"supported":true},"ultra":{"supported":true}}}},
            {"id":"claude-no-effort","capabilities":{"effort":{"supported":false,"low":{"supported":true}}}},
            {"id":"claude-effort-unsaid","capabilities":{"effort":{"low":{"supported":true}}}},
            {"id":"claude-effort-empty","capabilities":{"effort":{}}},
            {"id":"claude-both","capabilities":{"thinking":{"supported":true},"effort":{"supported":true,"low":{"supported":true}},"reasoning":{"supported":false,"effort":["max"]}}},
            {"id":"claude-sonnet-5-6","max_input_tokens":1000000,"max_tokens":128000}
        ]}"#;
        let found = listed_in(list).unwrap();
        let by = |id: &str| found.iter().find(|f| f.id == id).unwrap().clone();

        let opus = by("claude-opus-5-6");
        assert_eq!((opus.display_name.as_deref(), opus.context_window, opus.max_output_tokens), (Some("Claude Opus 5.6"), Some(1_000_000), Some(128_000)));
        assert_eq!((opus.supports_vision, opus.supports_pdf, opus.supports_reasoning), (Some(true), Some(true), Some(true)));
        assert_eq!(opus.efforts, ["low", "medium", "high", "xhigh", "max"], "known levels, in order");

        // Said false stays false; an empty leaf says nothing; unsupported or
        // unknown levels are left out.
        let partial = by("claude-partial");
        assert_eq!((partial.supports_vision, partial.supports_pdf, partial.supports_reasoning), (Some(false), None, Some(false)));
        assert_eq!(partial.efforts, ["low", "max"]);

        // Effort not supported: said to take none. Not said to be: no
        // levels, and not said to take none.
        for (id, none) in [("claude-no-effort", true), ("claude-effort-unsaid", false), ("claude-effort-empty", false)] {
            let f = by(id);
            assert_eq!((f.efforts.is_empty(), f.no_efforts), (true, none), "{id}");
        }
        assert!(!opus.no_efforts && !partial.no_efforts);

        // Claude's own words stand over Zen's in the same entry.
        let both = by("claude-both");
        assert_eq!((both.supports_reasoning, both.no_efforts), (Some(true), false));
        assert_eq!(both.efforts, ["low"]);

        // No `capabilities` (an older API version): nothing said, as before.
        let bare = by("claude-sonnet-5-6");
        assert_eq!((bare.supports_vision, bare.supports_pdf, bare.supports_reasoning), (None, None, None));
        assert!(bare.efforts.is_empty() && !bare.no_efforts);
        assert_eq!((bare.context_window, bare.max_output_tokens), (Some(1_000_000), Some(128_000)));
    }

    /// OpenCode Zen's `/zen/v1/models`: tools and reasoning (with its effort
    /// levels) from `capabilities`, its limits from `limit`, and what it
    /// takes from `modalities.input`, by MIME type. The first five are as
    /// Zen lists them, cut to the fields read.
    #[test]
    fn zens_capabilities_limits_and_modalities_are_read() {
        let list = br#"{"object":"list","data":[
            {"id":"claude-sonnet-5-6","object":"model","owned_by":"opencode","name":"Claude Sonnet 5.6","type":"chat",
             "modalities":{"input":["text","image/jpeg","image/png","image/gif","image/webp","application/pdf"],"output":["text"]},
             "capabilities":{"tools":{"supported":true},"reasoning":{"supported":true,"effort":["low","medium","high","xhigh","max"]},"temperature":false},
             "limit":{"context":1000000,"output":128000}},
            {"id":"claude-haiku-4-5","type":"chat","modalities":{"input":["text","image/png"]},
             "capabilities":{"tools":{"supported":true},"reasoning":{"supported":true,"budget":{"min":1024}}},"limit":{"context":200000,"output":64000}},
            {"id":"big-pickle","type":"chat","modalities":{"input":["text"]},
             "capabilities":{"tools":{"supported":true},"reasoning":{"supported":true}},"limit":{"context":200000,"input":160000,"output":32000}},
            {"id":"mimo-v2.6-flash-free","type":"chat","modalities":{"input":["text","image/jpeg","audio/mpeg","video/mp4"]},
             "capabilities":{"tools":{"supported":true},"reasoning":{"supported":true}},"limit":{"context":200000,"output":32000}},
            {"id":"jev-1.13","type":"decision","modalities":{"input":["text","image/png","image/jpeg"],"output":["decision"]},
             "capabilities":{"tools":{"supported":false},"reasoning":{"supported":false}},"limit":{"context":64000}},
            {"id":"odd-levels","capabilities":{"reasoning":{"supported":true,"effort":["High","turbo",7,"none","low","low"]}}},
            {"id":"unknown-levels","capabilities":{"reasoning":{"supported":true,"effort":["turbo"]}}},
            {"id":"no-levels","capabilities":{"reasoning":{"supported":true,"effort":[]}}},
            {"id":"off-with-levels","capabilities":{"reasoning":{"supported":false,"effort":["low","high"]}}},
            {"id":"unsaid","capabilities":{"tools":{},"reasoning":{"effort":["low"]}},"limit":{"context":0},"modalities":{"input":[]}},
            {"id":"other-shapes","capabilities":["tools","reasoning"],"limit":128000,"modalities":["text"]}
        ]}"#;
        let found = listed_in(list).unwrap();
        let by = |id: &str| found.iter().find(|f| f.id == id).unwrap().clone();
        let can = |id: &str| {
            let f = by(id);
            (f.supports_tools, f.supports_reasoning, f.supports_vision, f.supports_pdf, f.supports_audio, f.supports_video)
        };
        let (yes, no) = (Some(true), Some(false));

        let sonnet = by("claude-sonnet-5-6");
        assert_eq!((sonnet.display_name.as_deref(), sonnet.context_window, sonnet.max_output_tokens), (Some("Claude Sonnet 5.6"), Some(1_000_000), Some(128_000)));
        assert_eq!(can("claude-sonnet-5-6"), (yes, yes, yes, yes, no, no));
        assert_eq!(sonnet.efforts, ["low", "medium", "high", "xhigh", "max"]);

        assert_eq!(can("mimo-v2.6-flash-free"), (yes, yes, yes, no, yes, yes));
        assert_eq!(can("big-pickle"), (yes, yes, no, no, no, no));
        assert_eq!(by("big-pickle").context_window, Some(200_000), "the whole window, not its input's share");
        // It reasons, and names no level: not said, never none.
        for id in ["claude-haiku-4-5", "big-pickle", "unknown-levels", "no-levels", "unsaid", "other-shapes"] {
            let f = by(id);
            assert_eq!((f.efforts.is_empty(), f.no_efforts), (true, false), "{id}");
        }

        // It does not reason: it takes no effort, whatever it lists.
        let jev = by("jev-1.13");
        assert_eq!((jev.context_window, jev.max_output_tokens), (Some(64_000), None));
        assert_eq!(can("jev-1.13"), (no, no, yes, no, no, no));
        for id in ["jev-1.13", "off-with-levels"] {
            let f = by(id);
            assert_eq!((f.efforts.is_empty(), f.no_efforts), (true, true), "{id}");
        }

        // Known levels alone, once each and in order.
        assert_eq!(by("odd-levels").efforts, ["none", "low", "high"]);

        // Nothing said, or said in another shape: nothing known.
        for id in ["unsaid", "other-shapes"] {
            assert_eq!(by(id), pill_proto::FoundModel { name: id.into(), id: id.into(), ..Default::default() });
        }
    }

    /// Meta's list (`/muse-code/models`): what each model can do read from
    /// `metadata["muse-code"]`, and the models Meta hides (its image models,
    /// contributors' builds) no models of the list.
    #[test]
    fn metas_list_is_read_from_its_own_metadata_and_hidden_models_are_left_out() {
        let list = br#"{"object":"list","data":[
            {"id":"muse-wonder-1.0","object":"model","created":1700000000,"owned_by":"meta","metadata":{"muse-code":{"name":"Muse Wonder 1.0","release_date":"2026-10-12","is_hidden":false,"reasoning":true,"tool_call":true,"modalities":{"input":["text","image"],"output":["text"]},"limit":{"context":1007997,"output":128000},"background_agent_model":"muse-spark-1.3"}}},
            {"id":"muse-spark-1.3","metadata":{"muse-code":{"name":"muse-spark-1.3","is_hidden":false,"reasoning":false,"tool_call":true,"modalities":{"input":["text"]},"limit":{"context":200000,"output":32000}}}},
            {"id":"assetgen-image-2","metadata":{"muse-code":{"name":"AssetGen","is_hidden":true}}},
            {"id":"muse-wonder-1.0-contributor","metadata":{"muse-code":{"is_hidden":true,"limit":{"context":1,"output":1}}}},
            {"id":"no-metadata"}
        ]}"#;
        let found = listed_in(list).unwrap();
        let ids: Vec<&str> = found.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["muse-wonder-1.0", "muse-spark-1.3", "no-metadata"]);
        let wonder = &found[0];
        assert_eq!(
            (wonder.display_name.as_deref(), wonder.context_window, wonder.max_output_tokens, wonder.supports_reasoning, wonder.supports_tools, wonder.supports_vision),
            (Some("Muse Wonder 1.0"), Some(1_007_997), Some(128_000), Some(true), Some(true), Some(true))
        );
        let spark = &found[1];
        assert_eq!(
            (spark.display_name.as_deref(), spark.context_window, spark.max_output_tokens, spark.supports_reasoning, spark.supports_tools, spark.supports_vision),
            (None, Some(200_000), Some(32_000), Some(false), Some(true), Some(false)),
            "a name that is its id says nothing more"
        );
        assert_eq!(found[2], pill_proto::FoundModel { name: "no-metadata".into(), id: "no-metadata".into(), ..Default::default() });
        // The gateway's own `/muse-code/models` list reads back the same.
        let caps = std::collections::BTreeMap::from([(
            "gpt-6-sol".to_string(),
            pill_proto::GatewayModelCaps { context_window: Some(400_000), max_output_tokens: Some(128_000), supports_reasoning: Some(true), supports_tools: Some(true), ..Default::default() },
        )]);
        let ours = listed_in(&format::muse_code_model_list(&["gpt-6-sol".into()], &caps)).unwrap();
        assert_eq!((ours[0].context_window, ours[0].max_output_tokens, ours[0].supports_reasoning, ours[0].supports_tools), (Some(400_000), Some(128_000), Some(true), Some(true)));
    }

    #[test]
    fn an_origin_is_the_scheme_and_authority_alone() {
        for (address, origin) in [
            ("https://api.meta.ai", "https://api.meta.ai"),
            ("https://api.meta.ai/v1", "https://api.meta.ai"),
            ("https://api.meta.ai:443/v1/x?y=1#z", "https://api.meta.ai:443"),
            ("http://127.0.0.1:9/gw/v1", "http://127.0.0.1:9"),
            ("https://u@api.meta.ai?x", "https://u@api.meta.ai"),
        ] {
            assert_eq!(origin_of(address), origin, "{address}");
        }
    }

    /// Meta's API lists at `/muse-code/models`; every other address where
    /// its format does.
    #[test]
    fn metas_api_is_listed_at_its_own_path() {
        for meta in ["https://api.meta.ai", "https://api.meta.ai/", "https://API.Meta.AI/v1", "https://api.meta.ai:443", "https://api.meta.ai./v1"] {
            assert_eq!(list_path_for(meta).as_deref(), Some(META_LIST_PATH), "{meta}");
        }
        for other in ["https://api.openai.com", "https://api.meta.ai.example.com", "https://meta.ai", "http://127.0.0.1:8080/api.meta.ai", "api.meta.ai", ""] {
            assert_eq!(list_path_for(other), None, "{other}");
        }
    }

    /// vLLM says its window as `max_model_len`; Mistral and LM Studio as
    /// `max_context_length`.
    #[test]
    fn a_self_hosted_servers_window_is_read() {
        let list = br#"{"object":"list","data":[{"id":"Qwen/Qwen4-32B","object":"model","owned_by":"vllm","max_model_len":131072},{"id":"mistral-large-latest","max_context_length":128000},{"id":"lmstudio-local","max_context_length":32768,"max_tokens":8192}]}"#;
        let found = listed_in(list).unwrap();
        let window = |id: &str| found.iter().find(|f| f.id == id).and_then(|f| f.context_window);
        assert_eq!(window("Qwen/Qwen4-32B"), Some(131_072));
        assert_eq!(window("mistral-large-latest"), Some(128_000));
        assert_eq!(window("lmstudio-local"), Some(32_768));
        assert_eq!(found.iter().find(|f| f.id == "lmstudio-local").unwrap().max_output_tokens, Some(8_192));
    }
}
