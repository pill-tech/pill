//! AppDrop, first class (`dev.pill.appdrop`, Slice 1): an agent shares an
//! iPhone, Android or Mac build as an `https://appdrop.app/d/<id>` link,
//! publishes later builds to the same link, and reads the crash reports
//! testers chose to share, with the drop's manage key never leaving the hub.
//!
//! - **Two planes.** Where the build is (the calling thread's cloud
//!   sandbox over its link, else the machine it runs on) the node installs
//!   the pinned `appdrop`, reads the build offline
//!   ([`IntegrationOp::AppDropInspect`]) and uploads it
//!   ([`IntegrationOp::AppDropUpload`]), held to the folders the thread may
//!   read there ([`crate::deliverables::thread_reach_for`]). The hub alone
//!   registers the drop or its new version with AppDrop's API and keeps the
//!   manage key, so a build made in an ephemeral sandbox is shared without
//!   the 64 MiB deliverable cap and without any key reaching the sandbox.
//! - **The manage key, sealed and scoped.** Kept in `keys.db`
//!   ([`crate::keys::Keys::appdrop_save`]) under XChaCha20-Poly1305, bound
//!   to its scope (`project:<prj_id>`, or `home`), drop, app and platform;
//!   saved only once the upload succeeded; opened only inside the hub's own
//!   calls to AppDrop; never in an answer, a frame or a log.
//! - **One server.** Every call goes to [`APPDROP_ORIGIN`] (a test alone
//!   names another, `with_origin`), never through a redirect (the hub's
//!   client follows none, and a 3xx is refused).
//! - **Held to the thread's access.** Each tool needs AppDrop connected and
//!   on, the thread to use it at `standard` (publishing) or `read_only`
//!   (listing, crash reports), and AppDrop reachable from where the thread
//!   runs (`proxy_allowed`, or the machine that keeps it). Never a contact's
//!   conversation; publishing never from a thread that only reads.

use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use pill_proto::integrations_exec::{AppDropEndpointKind, AppDropMetadata, AppDropUploadToken, IntegrationOp, IntegrationResult, APPDROP_ORIGIN};
use pill_proto::wire::ToolSpec;
use pill_proto::{Actor, AttachmentId, CapabilityTier, Deliverable, DeliverableId, DeliverableRevisionId, EffectiveIntegrationAccess, EffectiveRuntime, IntegrationProfileRow, OutcomeId, Output, ProjectId, Rejected, Thread, ThreadId};
use serde_json::{json, Map, Value};

use super::{granted, kind, outage_said, plan_install, text_arg, Entry, Granted, Unavailable, ANSWER_GRACE, INSTALL_WAIT, RUNTIME_UNKNOWN};
use crate::keys::{AppDropDrop, AppDropManageKey};
use crate::way_in::WayIn;

/// The catalog's id of AppDrop.
pub const INTEGRATION: &str = "appdrop";
/// Shares a build as an AppDrop link, or publishes it to the same link.
pub const PUBLISH_TOOL: &str = "integration_appdrop_publish";
/// The drops this thread's project (or Personal & Home) keeps.
pub const DROPS_TOOL: &str = "integration_appdrop_drops";
/// The crash reports testers shared for a drop.
pub const CRASHES_TOOL: &str = "integration_appdrop_crashes";
/// The AppDrop tools.
pub const TOOLS: [&str; 3] = [PUBLISH_TOOL, DROPS_TOOL, CRASHES_TOOL];

/// How long a call to AppDrop's API waits to connect.
const CONNECT_WITHIN: Duration = Duration::from_secs(10);
/// How long a call to AppDrop's API waits for the whole of its answer.
const ANSWER_WITHIN: Duration = Duration::from_secs(60);
/// The most of a JSON answer read.
const JSON_MOST: usize = 1024 * 1024;
/// The most of one crash report read.
const REPORT_MOST: usize = 2 * 1024 * 1024;
/// How much of one crash report is said back, in KiB: by default, and at
/// most (`max_kb`).
const REPORT_SAID_KB: usize = 64;
const REPORT_SAID_MOST_KB: usize = 256;
/// The most crash reports listed.
const CRASHES_MOST: usize = 200;
/// The most of AppDrop's own error words said back.
const DETAIL_MOST: usize = 300;
/// How long a build's read may take on its machine (a Mac `.app` zipped
/// first), and its upload.
const INSPECT_WAIT: Duration = Duration::from_secs(12 * 60);
const UPLOAD_WAIT: Duration = Duration::from_secs(60 * 60);
/// The longest label a build carries.
const LABEL_MOST: usize = 60;
/// What a published build's release card is kept as (`NI-P2`): one link's
/// builds as one deliverable, each build a revision of it.
pub const RELEASE_MEDIA_TYPE: &str = "application/vnd.pill.release+json";
/// The largest icon a release card carries, decoded: within what AppDrop
/// takes ([`pill_proto::integrations_exec::APPDROP_ICON_MAX_BYTES`]), and
/// what the client's card reads (350,000 base64 characters).
const RELEASE_ICON_MOST: usize = 256 * 1024;
/// A PNG's first eight bytes.
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The most warnings a release card keeps, and the longest one.
const RELEASE_WARNINGS_MOST: usize = 8;
const RELEASE_WARNING_MOST: usize = 300;

#[cfg(test)]
thread_local! {
    /// The server a test's calls go to in place of [`APPDROP_ORIGIN`].
    static TEST_ORIGIN: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Runs `body` with AppDrop's API at `origin`: for tests alone.
#[cfg(test)]
pub(crate) async fn with_origin<F: std::future::Future>(origin: &str, body: F) -> F::Output {
    TEST_ORIGIN.with(|o| *o.borrow_mut() = Some(origin.to_owned()));
    let out = body.await;
    TEST_ORIGIN.with(|o| *o.borrow_mut() = None);
    out
}

/// The server every call goes to: [`APPDROP_ORIGIN`], never a caller's,
/// an environment's or a manifest's.
fn origin() -> String {
    #[cfg(test)]
    if let Some(origin) = TEST_ORIGIN.with(|o| o.borrow().clone()) {
        return origin;
    }
    APPDROP_ORIGIN.to_owned()
}

// ------------------------------------------------------------------ specs

/// The AppDrop tools, found with `tool_find` as the other integration
/// tools are.
pub fn specs() -> Vec<ToolSpec> {
    let text = |description: &str| json!({ "type": "string", "description": description });
    let flag = |description: &str| json!({ "type": "boolean", "description": description });
    vec![
        ToolSpec {
            name: PUBLISH_TOOL.to_owned(),
            description: "Share an iPhone, Android or Mac build (.ipa, .apk, .aab, .apks, a Mac .app, .zip, .dmg or .pkg) as an AppDrop link anyone can install from, or publish a new build of the same app to its link (people who installed it are offered the update). Works from a cloud sandbox. For personal installs and friends-and-family testing, not App Store or Play releases. Answers the link and what was published; the link's manage key stays with Pill.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "path": text("The build's full path where this thread runs."),
                    "label": text("What to call this build beside others of its link (default: its folder's git branch)."),
                    "force": flag("Allow an .apks split archive, or reuse a published build number."),
                    "new_drop": flag("Make a new link even if this app has one here; the old link stays live, its crashes readable by `drop_id`."),
                    "drop_id": text("Publish to this drop of this project's (from `integration_appdrop_drops`): e.g. a Mac build onto an iPhone app's link."),
                },
                "required": ["path"],
            })),
            label: Some("Published an app with AppDrop".to_owned()),
            reads: false,
        },
        ToolSpec {
            name: DROPS_TOOL.to_owned(),
            description: "The AppDrop links this project (or Personal & Home) published: each app's link, platform, latest version and revision.".to_owned(),
            input: crate::tools::compact_schema(json!({ "type": "object", "properties": {} })),
            label: Some("Listed AppDrop links".to_owned()),
            reads: true,
        },
        ToolSpec {
            name: CRASHES_TOOL.to_owned(),
            description: "The crash reports testers chose to share for one of this project's AppDrop links (newest first, kept 30 days), or one report in full by `crash_id`.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "drop_id": text("The drop's id."),
                    "bundle_id": text("Or the app's bundle id."),
                    "platform": text("With `bundle_id`, when it has links on more than one: `ios`, `android` or `macos`."),
                    "crash_id": text("One report, by its id."),
                    "max_kb": json!({ "type": "integer", "description": "With `crash_id`: KiB said (default 64, max 256)." }),
                },
            })),
            label: Some("Read AppDrop crash reports".to_owned()),
            reads: true,
        },
    ]
}

/// One call of an AppDrop tool by `thread`.
pub async fn call(way: &WayIn, thread: &ThreadId, tool: &str, args: &Value) -> Result<Value, String> {
    match tool {
        PUBLISH_TOOL => publish(way, thread, args).await,
        DROPS_TOOL => drops(way, thread).await,
        CRASHES_TOOL => crashes(way, thread, args).await,
        other => Err(format!("`{other}` is not an AppDrop tool")),
    }
}

// ----------------------------------------------------------------- access

/// What a thread may do with AppDrop, as the record says.
#[derive(Debug)]
struct Allowed {
    /// `project:<prj_id>`, or `home`.
    scope: String,
    /// The thread's outcome, when it works on exactly one: its builds'
    /// release deliverable is filed under it.
    outcome: Option<OutcomeId>,
}

/// The scope a thread's drops are kept under: its project's, else
/// Personal & Home's.
pub fn scope_of(row: &Thread) -> String {
    match &row.project {
        Some(project) => format!("project:{project}"),
        None => "home".to_owned(),
    }
}

/// Whether `thread` may use AppDrop at `least`: AppDrop connected and on,
/// a profile it uses at that level or above (within the levels AppDrop
/// offers), reachable from where it runs (`proxy_allowed`, or the machine
/// that keeps it), never a contact's conversation, and, for a `writes`
/// call, never a thread that only reads.
async fn allowed(way: &WayIn, thread: &ThreadId, least: CapabilityTier, writes: bool) -> Result<(Entry, Allowed), String> {
    let entry = way.custom_plugins.for_agents().get(INTEGRATION).cloned().ok_or("AppDrop is not in this workspace's catalog")?;
    if let crate::attachments::Sender::Contact(_) = way.sender_of(&pill_proto::Actor::Thread { thread: thread.clone() }).await {
        return Err("this conversation does not use AppDrop".into());
    }
    let offered = entry.offered_tiers();
    let (id, now, checked) = (thread.clone(), way.clock.now(), entry.clone());
    let decided = way
        .record
        .read(move |store| {
            let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(Err(format!("there is no thread {id}"))) };
            if row.contact_conversation() {
                return Ok(Err("this conversation does not use AppDrop".to_owned()));
            }
            if writes && crate::runner::reads_only_of(store, &row)? {
                return Ok(Err("this thread only reads: it may list AppDrop links and read crash reports, never publish".to_owned()));
            }
            let Some(runtime) = crate::access_policy::runtime_of(store, &row)? else { return Ok(Err(RUNTIME_UNKNOWN.to_owned())) };
            let Some(connection) = store.integration_connection_of(INTEGRATION)? else {
                return Ok(Err("AppDrop is not connected: suggest it to the owner (`integration_suggest`)".to_owned()));
            };
            if !connection.enabled {
                return Ok(Err("AppDrop is turned off: the owner turns it on in Settings, Integrations".to_owned()));
            }
            let profiles = store.integration_profiles_of(INTEGRATION)?;
            let Granted { usable, unavailable } = granted(store, &id, INTEGRATION, &profiles, Some(&runtime), now)?;
            let reach = checked.proxy_allowed_for(Some(&connection));
            let enough = |profile: Option<&IntegrationProfileRow>, access: &EffectiveIntegrationAccess| {
                let own = profile.map_or(CapabilityTier::Admin, |p| p.capability_tier);
                pill_proto::clamp_to_offered(&offered, access.capability_tier.min(own)).is_some_and(|level| level >= least)
            };
            let fits = usable.iter().any(|(profile, access)| {
                let on_host = matches!((&runtime, &access.node_id), (EffectiveRuntime::Node { node }, Some(host)) if node == host);
                (reach || on_host) && enough(profile.as_ref(), access)
            });
            let given_none = usable.is_empty() && unavailable.is_empty();
            if !fits {
                // Given at this level, but signed out or locked: said to be
                // that, never as a use to ask for.
                let held: Vec<Unavailable> = unavailable.into_iter().filter(|(profile, access, _)| enough(profile.as_ref(), access)).collect();
                if let Some(outage) = outage_said(store, &checked, reach, &runtime, &held, None, INTEGRATION) {
                    return Ok(Err(outage));
                }
            }
            if given_none {
                return Ok(Err("this thread may not use AppDrop: ask the owner for it (`integration_request_access`)".to_owned()));
            }
            if !fits {
                let need = if least >= CapabilityTier::Standard { "publish (`standard`)" } else { "read it (`read_only`)" };
                return Ok(Err(format!("this thread may not {need} with AppDrop from where it runs: ask the owner for it (`integration_request_access`)")));
            }
            let outcome = match row.outcomes.as_slice() {
                [one] if row.project.is_some() => Some(one.clone()),
                _ => None,
            };
            Ok(Ok(Allowed { scope: scope_of(&row), outcome }))
        })
        .await
        .map_err(|err| err.to_string())??;
    Ok((entry, decided))
}

// ------------------------------------------------------------ AppDrop API

/// An answer from AppDrop: its status and body.
struct Answer {
    status: u16,
    body: Vec<u8>,
}

/// How AppDrop is called: `Authorization`, when one is sent.
enum Auth<'a> {
    None,
    Bearer(&'a AppDropManageKey),
}

/// One call to AppDrop's API at [`origin`], never following a redirect,
/// within [`ANSWER_WITHIN`], reading at most `most` of its answer. Why
/// not, in words that never carry the key.
async fn request(method: hyper::Method, path: &str, auth: Auth<'_>, body: Option<Vec<u8>>, most: usize) -> Result<Answer, String> {
    use hyper::header::{HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE};
    let tls = pill_gateway::tls::client_config(&[])?;
    let client: crate::decisions::Https = hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new()).build(hyper_rustls::HttpsConnector::from((crate::decisions::reaching(CONNECT_WITHIN), tls)));
    let url = format!("{}{path}", origin());
    let mut builder = hyper::Request::builder().method(method).uri(&url).header(ACCEPT, HeaderValue::from_static("application/json"));
    if body.is_some() {
        builder = builder.header(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    }
    if let Auth::Bearer(key) = auth {
        let mut value = HeaderValue::from_str(&format!("Bearer {}", key.expose())).map_err(|_| "the drop's key cannot go in a header".to_owned())?;
        value.set_sensitive(true);
        builder = builder.header(AUTHORIZATION, value);
    }
    let request = builder.body(Full::new(Bytes::from(body.unwrap_or_default()))).map_err(|_| "AppDrop's address cannot be asked".to_owned())?;
    tokio::time::timeout(ANSWER_WITHIN, async {
        let response = client.request(request).await.map_err(|err| if err.is_connect() { "AppDrop could not be reached".to_owned() } else { "AppDrop's answer could not be read".to_owned() })?;
        let status = response.status().as_u16();
        if (300..400).contains(&status) {
            return Err("AppDrop answered with a redirect, which is never followed".to_owned());
        }
        let said = response.headers().get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
        if said.is_some_and(|n| n > most as u64) {
            return Err("AppDrop's answer is larger than Pill reads".to_owned());
        }
        let body = Limited::new(response.into_body(), most).collect().await.map_err(|_| "AppDrop's answer could not be read (or is larger than Pill reads)".to_owned())?;
        Ok(Answer { status, body: body.to_bytes().to_vec() })
    })
    .await
    .map_err(|_| "AppDrop did not answer in time".to_owned())?
}

/// `text` without anything that publishes to a drop: `key` (where one is
/// known), and any manage or claim link's fragment and `manageKey`,
/// `manageUrl` or `claimUrl` value AppDrop's words might carry.
pub fn redact(text: &str, key: Option<&AppDropManageKey>) -> String {
    let mut out = text.to_owned();
    if let Some(key) = key {
        out = out.replace(key.expose(), "[REDACTED]");
        // Its URL-encoded form too, as a link or query would carry it.
        for upper in [true, false] {
            let encoded = url_encoded(key.expose(), upper);
            if encoded != key.expose() {
                out = out.replace(&encoded, "[REDACTED]");
            }
        }
    }
    for marker in ["/manage#", "/claim#"] {
        let mut from = 0;
        while let Some(at) = out[from..].find(marker).map(|i| i + from) {
            let start = at + marker.len();
            let end = out[start..].find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ',' | '\\')).map_or(out.len(), |i| i + start);
            out.replace_range(start..end, "[REDACTED]");
            from = start + "[REDACTED]".len();
        }
    }
    for field in ["manageKey", "manageUrl", "claimUrl"] {
        let mut from = 0;
        while let Some(at) = out[from..].find(field).map(|i| i + from) {
            from = at + field.len();
            // The field's name as a JSON key: `"manageKey"`, or `\"manageKey\"`
            // inside a JSON string that holds JSON (one level escaped).
            let before = &out[..at];
            let escaped = if before.ends_with("\\\"") {
                true
            } else if before.ends_with('"') {
                false
            } else {
                continue;
            };
            let quote = if escaped { "\\\"" } else { "\"" };
            let rest = &out[from..];
            let Some(rest) = rest.strip_prefix(quote) else { continue };
            let Some(colon) = rest.find(':').filter(|i| rest[..*i].trim().is_empty()) else { continue };
            let after = out.len() - rest.len() + colon + 1;
            let skip = out[after..].len() - out[after..].trim_start().len();
            let open = after + skip;
            if !out[open..].starts_with(quote) {
                continue;
            }
            let start = open + quote.len();
            let end = string_end(&out[start..], escaped).map_or(out.len(), |i| start + i);
            let close = (end + quote.len()).min(out.len());
            let mark = format!("{quote}[REDACTED]{quote}");
            out.replace_range(open..close, &mark);
            from = open + mark.len();
        }
    }
    out
}

/// Where a JSON string's value ends in `rest` (the byte its closing quote
/// starts at): at the first `"` not escaped by a backslash, or, for a
/// value inside a JSON string that holds JSON (`escaped`), at the first
/// `\"` (an escaped quote inside it being `\\\"`).
fn string_end(rest: &str, escaped: bool) -> Option<usize> {
    let bytes = rest.as_bytes();
    let mut run = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'\\' => run += 1,
            b'"' if !escaped && run.is_multiple_of(2) => return Some(i),
            b'"' if escaped && run == 1 => return Some(i - 1),
            _ => run = 0,
        }
        if b == b'"' {
            run = 0;
        }
    }
    None
}

/// `text` URL-encoded as a query or fragment carries it: every byte but
/// the unreserved ones as `%XX`, its hex `upper` or lower case.
fn url_encoded(text: &str, upper: bool) -> String {
    text.bytes()
        .map(|b| match (b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~'), upper) {
            (true, _) => (b as char).to_string(),
            (false, true) => format!("%{b:02X}"),
            (false, false) => format!("%{b:02x}"),
        })
        .collect()
}

/// Why a call to AppDrop failed, as the CLI says it (`<action> failed
/// (HTTP <status>): <its words>`), its words redacted and cut short.
fn failure(answer: &Answer, action: &str, key: Option<&AppDropManageKey>) -> String {
    let text = String::from_utf8_lossy(&answer.body);
    let detail = serde_json::from_str::<Value>(&text).ok().and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_owned)).unwrap_or_default();
    let mut detail = redact(detail.trim(), key);
    if detail.len() > DETAIL_MOST {
        let mut cut = DETAIL_MOST;
        while !detail.is_char_boundary(cut) {
            cut -= 1;
        }
        detail.truncate(cut);
        detail.push('…');
    }
    if detail.is_empty() {
        format!("{action} failed (HTTP {})", answer.status)
    } else {
        format!("{action} failed (HTTP {}): {detail}", answer.status)
    }
}

/// A JSON object AppDrop answered.
fn object(answer: &Answer, action: &str) -> Result<Map<String, Value>, String> {
    match serde_json::from_slice::<Value>(&answer.body) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(format!("{action}: AppDrop's answer is not one Pill reads")),
    }
}

/// The metadata a drop is registered with, as the CLI sends it.
fn metadata_body(meta: &AppDropMetadata, label: Option<&str>, force: bool) -> Value {
    let mut body = Map::new();
    if let Some(label) = label {
        body.insert("label".into(), json!(label));
    }
    body.insert("name".into(), json!(meta.name));
    body.insert("bundleId".into(), json!(meta.bundle_id));
    body.insert("version".into(), json!(meta.version));
    body.insert("shortVersion".into(), json!(meta.short_version));
    body.insert("icon".into(), json!(meta.icon_base64));
    // An iPhone app says no kind, as the CLI's own `metadata` leaves it out.
    if meta.artifact_type != "ipa" {
        body.insert("artifactType".into(), json!(meta.artifact_type));
    }
    if meta.vision_os {
        body.insert("visionOS".into(), json!(true));
    }
    if force {
        body.insert("force".into(), json!(true));
    }
    Value::Object(body)
}

/// A drop's share link: `https://appdrop.app/d/<drop_id>`, as its id
/// makes it, whatever AppDrop's answer says (never another host's link,
/// nor a manage or claim link).
fn share_url(drop_id: &str) -> String {
    crate::keys::appdrop_share_url(drop_id)
}

/// A drop newly registered: its id, link, one-time upload token and
/// manage key.
struct Registered {
    drop_id: String,
    share_url: String,
    token: AppDropUploadToken,
    key: AppDropManageKey,
}

/// `POST /api/drops`: a new drop for `meta`.
async fn register(meta: &AppDropMetadata, label: Option<&str>, force: bool) -> Result<Registered, String> {
    let body = serde_json::to_vec(&metadata_body(meta, label, force)).map_err(|_| "the drop's metadata could not be written".to_owned())?;
    let answer = request(hyper::Method::POST, "/api/drops", Auth::None, Some(body), JSON_MOST).await?;
    if !(200..300).contains(&answer.status) {
        return Err(failure(&answer, "Creating the drop", None));
    }
    let said = object(&answer, "Creating the drop")?;
    let key = AppDropManageKey::new(said.get("manageKey").and_then(Value::as_str).unwrap_or_default().to_owned()).map_err(|_| "Creating the drop: AppDrop gave no manage key".to_owned())?;
    let drop_id = said.get("id").and_then(Value::as_str).filter(|id| pill_proto::integrations_exec::appdrop_drop_id_ok(id)).ok_or("Creating the drop: AppDrop gave no drop id Pill reads")?.to_owned();
    let token = AppDropUploadToken::new(said.get("uploadToken").and_then(Value::as_str).unwrap_or_default().to_owned()).map_err(|_| "Creating the drop: AppDrop gave no upload token".to_owned())?;
    let share_url = share_url(&drop_id);
    Ok(Registered { drop_id, share_url, token, key })
}

/// A new version of a kept drop started: its upload token, revision,
/// link, warnings, and which build of the link it is (`visionos` or
/// `macos` for a link's Apple Vision Pro or Mac build).
struct Started {
    token: AppDropUploadToken,
    revision: Option<u64>,
    share_url: String,
    warnings: Vec<String>,
    build: Option<String>,
}

/// `POST /api/drops/{id}/versions`, with the drop's manage key.
async fn start_version(drop_id: &str, key: &AppDropManageKey, meta: &AppDropMetadata, label: Option<&str>, force: bool) -> Result<Started, String> {
    let body = serde_json::to_vec(&metadata_body(meta, label, force)).map_err(|_| "the drop's metadata could not be written".to_owned())?;
    let answer = request(hyper::Method::POST, &format!("/api/drops/{drop_id}/versions"), Auth::Bearer(key), Some(body), JSON_MOST).await?;
    if !(200..300).contains(&answer.status) {
        return Err(failure(&answer, "Starting the update", Some(key)));
    }
    let said = object(&answer, "Starting the update")?;
    let token = AppDropUploadToken::new(said.get("uploadToken").and_then(Value::as_str).unwrap_or_default().to_owned()).map_err(|_| "Starting the update: AppDrop gave no upload token".to_owned())?;
    let warnings = said
        .get("warnings")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|w| w.get("message").and_then(Value::as_str).or(w.as_str())).take(8).map(|w| redact(w, Some(key))).collect())
        .unwrap_or_default();
    let build = said.get("build").and_then(Value::as_str).filter(|b| matches!(*b, "visionos" | "macos")).map(str::to_owned);
    Ok(Started { token, revision: said.get("revision").and_then(Value::as_u64), share_url: share_url(drop_id), warnings, build })
}

// ----------------------------------------------------------------- publish

/// One lock per `(scope, bundle id, platform)`: two publishes of one app
/// at once never both make a new drop, nor race one drop's revisions.
fn app_lock(scope: &str, bundle_id: &str, platform: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    type AppLockMap = std::collections::HashMap<(String, String, String), std::sync::Arc<tokio::sync::Mutex<()>>>;
    static LOCKS: std::sync::LazyLock<std::sync::Mutex<AppLockMap>> = std::sync::LazyLock::new(Default::default);
    let mut locks = LOCKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // Those no publish holds or waits on are let go.
    locks.retain(|_, lock| std::sync::Arc::strong_count(lock) > 1);
    locks.entry((scope.to_owned(), bundle_id.to_owned(), platform.to_owned())).or_default().clone()
}

/// A `bool` argument: absent is `false`.
fn flag(args: &Value, name: &str) -> Result<bool, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("`{name}` is true or false")),
    }
}

/// What a publish asks for, beside the build.
#[derive(Clone, Debug, Default)]
struct PublishAsk {
    label: Option<String>,
    force: bool,
    new_drop: bool,
    drop_id: Option<String>,
}

type BoxFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// What AppDrop said of a build once it was up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Uploaded {
    size_bytes: u64,
    has_icon: Option<bool>,
}

/// Where a build is read and uploaded: the calling thread's machine or
/// cloud sandbox ([`NodeSite`]), or a test's stand-in.
trait BuildSite: Sync {
    /// What the build is, read offline where it is.
    fn inspect(&self) -> BoxFuture<'_, Result<AppDropMetadata, String>>;
    /// The build uploaded to `drop_id` with `token`.
    fn upload(&self, drop_id: String, endpoint: AppDropEndpointKind, token: AppDropUploadToken, expect_size: u64) -> BoxFuture<'_, Result<Uploaded, String>>;
}

/// A build on a node (a machine, or a thread's sandbox over its link),
/// held to `within` there.
struct NodeSite {
    files: std::sync::Arc<crate::files::Files>,
    node: pill_proto::NodeId,
    path: String,
    within: Vec<String>,
}

impl BuildSite for NodeSite {
    fn inspect(&self) -> BoxFuture<'_, Result<AppDropMetadata, String>> {
        Box::pin(async move {
            let op = IntegrationOp::AppDropInspect { path: self.path.clone(), within: self.within.clone() };
            match self.files.integration(&self.node, op, INSPECT_WAIT + ANSWER_GRACE).await? {
                IntegrationResult::AppDropInspected(meta) => Ok(meta),
                IntegrationResult::Refused { reason } => Err(reason),
                other => Err(format!("the machine answered something else: {}", kind(&other))),
            }
        })
    }

    fn upload(&self, drop_id: String, endpoint: AppDropEndpointKind, token: AppDropUploadToken, expect_size: u64) -> BoxFuture<'_, Result<Uploaded, String>> {
        Box::pin(async move {
            let op = IntegrationOp::AppDropUpload { path: self.path.clone(), within: self.within.clone(), drop_id, endpoint, upload_token: token, expect_size };
            match self.files.integration(&self.node, op, UPLOAD_WAIT + ANSWER_GRACE).await? {
                IntegrationResult::AppDropUploaded { size_bytes, has_icon, .. } => Ok(Uploaded { size_bytes, has_icon }),
                IntegrationResult::Refused { reason } => Err(reason),
                other => Err(format!("the machine answered something else: {}", kind(&other))),
            }
        })
    }
}

/// `integration_appdrop_publish`.
async fn publish(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    let path = text_arg(args, "path").ok_or("name the build's `path` where this thread runs")?.to_owned();
    let label = match text_arg(args, "label") {
        Some(label) if label.chars().count() > LABEL_MOST || label.chars().any(char::is_control) => return Err(format!("a `label` is at most {LABEL_MOST} characters")),
        other => other.map(str::to_owned),
    };
    let ask = PublishAsk { label, force: flag(args, "force")?, new_drop: flag(args, "new_drop")?, drop_id: text_arg(args, "drop_id").map(str::to_owned) };
    if ask.drop_id.as_deref().is_some_and(|id| !pill_proto::integrations_exec::appdrop_drop_id_ok(id)) {
        return Err("`drop_id` is a drop's id, as `integration_appdrop_drops` lists it".into());
    }
    if ask.new_drop && ask.drop_id.is_some() {
        return Err("name `drop_id` to publish to a drop, or `new_drop` for a new one: not both".into());
    }
    let (entry, allowed) = allowed(way, thread, CapabilityTier::Standard, true).await?;
    let (node, within) = crate::deliverables::thread_reach_for(way, thread, &path).await?;
    let files = way.files().cloned().ok_or("the hub is still starting: retry")?;
    // A machine that is away is said to be away; one from before AppDrop
    // uploads is told so at once, before AppDrop is installed on it for
    // nothing. Away first: after a hub restart a machine's features are
    // unknown until it connects again (Review 2 P2-A).
    let inspect = IntegrationOp::AppDropInspect { path: path.clone(), within: within.clone() };
    crate::files::appdrop_reach_gate(&inspect, files.node_online(&node), files.uploads_appdrop(&node), &files.name_of(&node))?;

    // The pinned package where the build is: found, or installed.
    let order = plan_install(&entry)?;
    match files.integration(&node, IntegrationOp::Install { install: order }, INSTALL_WAIT + ANSWER_GRACE).await? {
        IntegrationResult::Installed { installed: true, .. } => {}
        IntegrationResult::Installed { reason, .. } => return Err(format!("AppDrop could not be installed where this thread runs: {}", reason.unwrap_or_else(|| "no reason given".into()))),
        IntegrationResult::Refused { reason } => return Err(format!("AppDrop could not be installed where this thread runs: {reason}")),
        other => return Err(format!("the machine answered something else: {}", kind(&other))),
    }
    let site = NodeSite { files, node, path, within };
    let book = WayBook { way, actor: Actor::Thread { thread: thread.clone() }, outcome: allowed.outcome.clone() };
    publish_build(&site, &way.keys, &allowed.scope, &ask, way.clock.now(), Some(&book as &dyn ReleaseBook)).await
}

/// A build published from `site` for `scope`: read; registered as a new
/// drop or a new version of the one kept (its key opened in the hub
/// alone); uploaded with its one-time token; and only then its key sealed
/// (a new drop) or its new build noted (a kept one). The answer carries
/// nothing that publishes to the drop.
#[cfg(test)]
async fn publish_with(site: &dyn BuildSite, keys: &crate::keys::Keys, scope: &str, ask: &PublishAsk, now: pill_proto::Millis) -> Result<Value, String> {
    publish_build(site, keys, scope, ask, now, None).await
}

/// [`publish_with`], and then, while the app's lock is still held (so one
/// link's builds land as revisions in the order they were published), the
/// build kept as its link's release deliverable in `book` (Slice 2): its
/// `deliverable_id` and `revision_id` said, or, the build being live
/// either way, a warning that says why not.
async fn publish_build(site: &dyn BuildSite, keys: &crate::keys::Keys, scope: &str, ask: &PublishAsk, now: pill_proto::Millis, book: Option<&dyn ReleaseBook>) -> Result<Value, String> {
    let meta = site.inspect().await?;
    if meta.artifact_type == "apks" && !ask.force {
        return Err("an .apks archive needs a separate split APK installer on the recipient's phone: upload a standalone .apk or an .aab, or pass `force: true` to share this archive anyway".into());
    }
    let label = ask.label.clone().or_else(|| meta.default_label.clone()).map(|l| l.chars().take(LABEL_MOST).collect::<String>());
    // Held until this build is up and noted: another publish of the same
    // app here waits, then finds the drop this one kept.
    let lock = app_lock(scope, &meta.bundle_id, &meta.platform);
    let _held = lock.lock().await;
    // Before AppDrop is asked for anything: a link made as a move copies the
    // hub would have its manage key kept nowhere.
    keys.stays()?;

    // The drop it goes to: the one named, else the one kept for this app
    // and platform here (unless a new one is asked for), else a new one.
    let kept = match (&ask.drop_id, ask.new_drop) {
        (Some(id), _) => Some(keys.appdrop_manage_key(scope, id)?.ok_or_else(|| format!("no AppDrop drop {id} is kept for this project: `integration_appdrop_drops` lists them"))?),
        (None, true) => None,
        (None, false) => match keys.appdrop_get(scope, &meta.bundle_id, &meta.platform)? {
            Some(found) => keys.appdrop_manage_key(scope, &found.drop_id)?,
            None => None,
        },
    };
    let replaced = if ask.new_drop { keys.appdrop_get(scope, &meta.bundle_id, &meta.platform)?.map(|d| d.drop_id) } else { None };
    let endpoint = AppDropEndpointKind::of_artifact(&meta.artifact_type);
    // Set by whichever drop the build went to, once it is up.
    let uploaded: Uploaded;

    let (drop_id, share, revision, updated, warnings, build) = match kept {
        Some((drop, key)) => {
            let started = start_version(&drop.drop_id, &key, &meta, label.as_deref(), ask.force).await?;
            let up = site.upload(drop.drop_id.clone(), endpoint, started.token, meta.size_bytes).await.map_err(|why| format!("{why} (the link {} still serves its earlier build)", started.share_url))?;
            uploaded = up;
            // Noted once uploaded: the link's own build; a link's Apple
            // Vision Pro or Mac build keeps its own revisions at AppDrop and
            // leaves the link's as they were.
            let revision = started.revision.unwrap_or(drop.revision + 1);
            if started.build.is_none() {
                let noted = AppDropDrop {
                    share_url: started.share_url.clone(),
                    app_name: meta.name.clone(),
                    latest_version: meta.short_version.clone(),
                    latest_build: meta.version.clone(),
                    revision,
                    artifact_type: meta.artifact_type.clone(),
                    has_icon: up.has_icon.unwrap_or(meta.icon_base64.is_some()),
                    size_bytes: up.size_bytes,
                    updated_at: now,
                    ..drop.clone()
                };
                keys.appdrop_note_build(scope, &drop.drop_id, &noted)?;
            }
            (drop.drop_id.clone(), started.share_url, revision, true, started.warnings, started.build)
        }
        None => {
            let made = register(&meta, label.as_deref(), ask.force).await?;
            let up = site
                .upload(made.drop_id.clone(), endpoint, made.token, meta.size_bytes)
                .await
                .map_err(|why| format!("{why} (AppDrop made the link {} but it holds no build, and Pill did not keep it: publishing again makes a new link)", made.share_url))?;
            uploaded = up;
            // The key, sealed, only now that the build is up.
            let drop = AppDropDrop {
                scope: scope.to_owned(),
                bundle_id: meta.bundle_id.clone(),
                platform: meta.platform.clone(),
                drop_id: made.drop_id.clone(),
                share_url: made.share_url.clone(),
                app_name: meta.name.clone(),
                latest_version: meta.short_version.clone(),
                latest_build: meta.version.clone(),
                revision: 1,
                artifact_type: meta.artifact_type.clone(),
                has_icon: up.has_icon.unwrap_or(meta.icon_base64.is_some()),
                size_bytes: up.size_bytes,
                created_at: now,
                updated_at: now,
                active: true,
            };
            keys.appdrop_save(&drop, &made.key).map_err(|why| format!("the build is up at {} but its manage key could not be kept, so later builds will need a new link: {why}", made.share_url))?;
            (made.drop_id, made.share_url, 1, false, Vec::new(), None)
        }
    };
    let mut all_warnings = meta.warnings.clone();
    all_warnings.extend(warnings);
    let has_icon = uploaded.has_icon.unwrap_or(meta.icon_base64.is_some());
    let size_bytes = uploaded.size_bytes;
    // The shape Slice 2's release card reads as it is (`drop_json`'s, with
    // `updated` and `warnings`): nothing that publishes to the drop.
    let mut answer = json!({
        "drop_id": drop_id,
        "share_url": share,
        "updated": updated,
        "name": meta.name,
        "bundle_id": meta.bundle_id,
        "platform": meta.platform,
        "version": meta.version,
        "short_version": meta.short_version,
        "revision": revision,
        "artifact_type": meta.artifact_type,
        "has_icon": has_icon,
        "size_bytes": size_bytes,
        "warnings": all_warnings,
    });
    if let Some(build) = build {
        answer["build"] = json!(build);
    }
    if let Some(old) = replaced.filter(|old| *old != drop_id) {
        answer["replaced_note"] = json!(format!("The earlier link {} stays live for people who installed from it, and its crash reports stay readable with drop_id {old}.", share_url(&old)));
        answer["replaced_drop_id"] = json!(old);
    }
    if let Some(book) = book {
        // Published once its upload is done (which may take an hour), not
        // when it was asked for.
        let snapshot = release_snapshot(&answer, meta.icon_base64.as_deref(), label.as_deref(), book.now());
        match keep_release(book, &snapshot).await {
            Ok((deliverable, revision)) => {
                answer["deliverable_id"] = json!(deliverable);
                answer["revision_id"] = json!(revision);
            }
            Err(why) => {
                let said = format!("The build is live at {}, but Pill could not keep it as a deliverable: {}", answer["share_url"].as_str().unwrap_or_default(), redact(&why, None));
                if let Some(warnings) = answer["warnings"].as_array_mut() {
                    warnings.push(json!(said));
                }
            }
        }
    }
    Ok(answer)
}

// ---------------------------------------------------------------- release

/// A build's icon as a release card carries it: base64 that decodes to a
/// PNG (its first eight bytes) of at most [`RELEASE_ICON_MOST`], written
/// again canonically; none for anything else.
fn release_icon(icon: Option<&str>) -> Option<String> {
    use base64::Engine as _;
    let icon = icon?.trim();
    if icon.is_empty() || icon.len() > RELEASE_ICON_MOST.div_ceil(3) * 4 + 4 {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(icon).ok()?;
    (bytes.len() <= RELEASE_ICON_MOST && bytes.starts_with(PNG_MAGIC)).then(|| base64::engine::general_purpose::STANDARD.encode(&bytes))
}

/// A build's kind as a release card says it: AppDrop's Mac kinds by their
/// file's (`macos-dmg` is `dmg`), any other as it is.
fn release_artifact(artifact_type: &str) -> &str {
    artifact_type.strip_prefix("macos-").unwrap_or(artifact_type)
}

/// `text` held to one line of at most `most` characters, with no mid-dot
/// (a release card's words never carry one).
fn one_line(text: &str, most: usize) -> String {
    let line: String = text.chars().map(|c| if c.is_control() || c == '\u{b7}' { ' ' } else { c }).collect();
    let mut line: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > most {
        line = line.chars().take(most.saturating_sub(1)).collect::<String>() + "…";
    }
    line
}

/// A build's revision summary: `v1.2 (42)` for a link's first build,
/// `Update #2, v1.2 (42)` for a later one (`Build 42` with no version
/// people see).
fn release_summary(revision: u64, short_version: Option<&str>, version: &str) -> String {
    let version = one_line(version, 40);
    let built = match short_version.map(|s| one_line(s, 40)).filter(|s| !s.is_empty()) {
        Some(short) => format!("v{short} ({version})"),
        None => format!("Build {version}"),
    };
    let summary = if revision > 1 { format!("Update #{revision}, {built}") } else { built };
    one_line(&summary, pill_proto::REVISION_SUMMARY_MOST)
}

/// A published build's release card (`ReleaseDeliverableV1`), from what
/// the publish answered: its link made again from its id, its icon only
/// when it is a PNG within [`RELEASE_ICON_MOST`], its warnings redacted
/// and bounded, and nothing that publishes to the drop (no manage key,
/// manage link or claim link is ever in it).
fn release_snapshot(answer: &Value, icon: Option<&str>, label: Option<&str>, published_at: pill_proto::Millis) -> Value {
    let drop_id = answer["drop_id"].as_str().unwrap_or_default();
    let text = |key: &str| answer[key].as_str().map(str::to_owned);
    let icon = release_icon(icon);
    let warnings: Vec<String> = answer["warnings"]
        .as_array()
        .map(|items| items.iter().filter_map(Value::as_str).take(RELEASE_WARNINGS_MOST).map(|w| one_line(&redact(w, None), RELEASE_WARNING_MOST)).filter(|w| !w.is_empty()).collect())
        .unwrap_or_default();
    let revision = answer["revision"].as_u64().unwrap_or(1).max(1);
    json!({
        "schema": 1,
        "kind": "app_build",
        "provider": INTEGRATION,
        "provider_name": "AppDrop",
        "drop_id": drop_id,
        "share_url": share_url(drop_id),
        "name": text("name"),
        "bundle_id": text("bundle_id"),
        "platform": text("platform"),
        "artifact_type": answer["artifact_type"].as_str().map(release_artifact),
        "version": text("version"),
        "short_version": text("short_version"),
        "revision": revision,
        "updated": revision > 1,
        "size_bytes": answer["size_bytes"].as_u64().unwrap_or(0),
        "has_icon": answer["has_icon"].as_bool().unwrap_or(false),
        "icon_png_base64": icon,
        "label": label.map(|l| one_line(l, LABEL_MOST)).filter(|l| !l.is_empty()),
        "build": text("build").filter(|b| matches!(b.as_str(), "visionos" | "macos")),
        "warnings": warnings,
        "published_at": published_at,
    })
}

/// Where a release deliverable is registered and its revisions committed:
/// the record, as the publishing thread ([`WayBook`]), or a test's.
trait ReleaseBook: Sync {
    /// A command, as the publishing thread.
    fn send(&self, name: &'static str, args: Value) -> BoxFuture<'_, Result<Output, Rejected>>;
    /// A deliverable's row.
    fn find(&self, id: DeliverableId) -> BoxFuture<'_, Result<Option<Deliverable>, String>>;
    /// Bytes kept as a file, in `project` when there is one.
    fn keep(&self, bytes: Vec<u8>, name: String, project: Option<ProjectId>) -> BoxFuture<'_, Result<AttachmentId, String>>;
    /// A kept file let go of: a revision refused.
    fn forget(&self, attachment: AttachmentId) -> BoxFuture<'_, ()>;
    /// The outcome the deliverable is filed under, when there is one.
    fn outcome(&self) -> Option<OutcomeId>;
    /// Now, as the hub's clock says it.
    fn now(&self) -> pill_proto::Millis;
}

/// The record, as the publishing thread.
struct WayBook<'a> {
    way: &'a WayIn,
    actor: Actor,
    outcome: Option<OutcomeId>,
}

impl ReleaseBook for WayBook<'_> {
    fn send(&self, name: &'static str, args: Value) -> BoxFuture<'_, Result<Output, Rejected>> {
        Box::pin(async move { Box::pin(self.way.send(self.actor.clone(), None, name, args, Vec::new())).await.map(|applied| applied.output) })
    }

    fn find(&self, id: DeliverableId) -> BoxFuture<'_, Result<Option<Deliverable>, String>> {
        Box::pin(async move { self.way.record.read_fast(move |store| store.find::<Deliverable>(id.as_str())).await.map_err(|err| err.to_string()) })
    }

    fn keep(&self, bytes: Vec<u8>, name: String, project: Option<ProjectId>) -> BoxFuture<'_, Result<AttachmentId, String>> {
        Box::pin(async move { crate::deliverables::keep_new(self.way, &bytes, &name, RELEASE_MEDIA_TYPE, project.as_ref()).await.map_err(|err| err.to_string()) })
    }

    fn forget(&self, attachment: AttachmentId) -> BoxFuture<'_, ()> {
        Box::pin(async move { crate::deliverables::forget_kept(self.way, &attachment).await })
    }

    fn outcome(&self) -> Option<OutcomeId> {
        self.outcome.clone()
    }

    fn now(&self) -> pill_proto::Millis {
        self.way.clock.now()
    }
}

/// A deliverable's name as a release card goes by: the app's, on one line
/// (`AppDrop build` when it has none), with ` (Mac)` or ` (Vision Pro)`
/// for a Mac or Apple Vision Pro build published onto an iPhone app's link
/// (its own deliverable beside the iPhone build's, so the two never read
/// as one name twice). The suffix always stands: a long name gives way.
fn release_name(name: &str, build: Option<&str>) -> String {
    let suffix = match build {
        Some("macos") => " (Mac)",
        Some("visionos") => " (Vision Pro)",
        _ => "",
    };
    let name = one_line(name, pill_proto::DELIVERABLE_NAME_MOST - suffix.chars().count());
    let name = if name.is_empty() { "AppDrop build".to_owned() } else { name };
    name + suffix
}

/// The provider document id a release deliverable goes by: the drop's id
/// for its link's own build, and `<drop_id>:macos` or `<drop_id>:visionos`
/// for a Mac or Apple Vision Pro build published onto an iPhone app's
/// link (AppDrop keeps their revisions apart, and so does Pill: one never
/// moves the other's head).
fn release_external_id(drop_id: &str, build: Option<&str>) -> String {
    match build {
        Some(build @ ("macos" | "visionos")) => format!("{drop_id}:{build}"),
        _ => drop_id.to_owned(),
    }
}

/// `snapshot` kept as its link's release deliverable: registered once per
/// link and build (`DeliverableSource::Provider` `appdrop`, its
/// [`release_external_id`], the link's share URL; the same found again),
/// brought back if archived (the record refuses a revision on an archived
/// one), and the build committed as its next revision over the head (a
/// kept file, so it is read as any other revision). A head that moved
/// meanwhile is read again and the commit tried once more over it. Its
/// deliverable and new revision.
async fn keep_release(book: &dyn ReleaseBook, snapshot: &Value) -> Result<(DeliverableId, DeliverableRevisionId), String> {
    let drop_id = snapshot["drop_id"].as_str().filter(|id| pill_proto::integrations_exec::appdrop_drop_id_ok(id)).ok_or("the drop's id is not one Pill reads")?;
    let revision = snapshot["revision"].as_u64().unwrap_or(1);
    let external_id = release_external_id(drop_id, snapshot["build"].as_str());
    let mut args = json!({
        "name": release_name(snapshot["name"].as_str().unwrap_or_default(), snapshot["build"].as_str()),
        "media_type": RELEASE_MEDIA_TYPE,
        "source": { "kind": "provider", "provider": INTEGRATION, "external_id": external_id, "url": share_url(drop_id) },
    });
    let registered = match book.outcome() {
        Some(outcome) => {
            let mut filed = args.clone();
            filed["outcome"] = json!(outcome);
            // An outcome the record will not file it under: registered
            // without one rather than not at all.
            match book.send("deliverable.register", filed).await {
                Ok(output) => Ok(output),
                Err(_) => book.send("deliverable.register", args.take()).await,
            }
        }
        None => book.send("deliverable.register", args.take()).await,
    }
    .map_err(|refused| refused.to_string())?;
    let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable: id, .. } } = registered else {
        return Err("the record answered the registration with something else".into());
    };
    let deliverable = book.find(id.clone()).await?.ok_or("the registered deliverable is not there")?;
    if deliverable.media_type.split(';').next().unwrap_or_default().trim() != RELEASE_MEDIA_TYPE {
        return Err(format!("{} already holds this link as {}", deliverable.id, deliverable.media_type));
    }
    if deliverable.archived {
        book.send("deliverable.archive", json!({ "deliverable": id, "archived": false })).await.map_err(|refused| refused.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(snapshot).map_err(|_| "the release card could not be written".to_owned())?;
    let sha256 = pill_proto::sha256_hex(&bytes);
    let file_name = match snapshot["build"].as_str() {
        Some(build @ ("macos" | "visionos")) => format!("appdrop-{drop_id}-{build}-rev-{revision}.json"),
        _ => format!("appdrop-{drop_id}-rev-{revision}.json"),
    };
    let attachment = book.keep(bytes.clone(), file_name, deliverable.project.clone()).await?;
    let summary = release_summary(revision, snapshot["short_version"].as_str(), snapshot["version"].as_str().unwrap_or_default());
    let commit = |head: Option<&DeliverableRevisionId>| {
        let mut commit = json!({
            "deliverable": id,
            "state": "committed",
            "content_ref": { "kind": "attachment", "attachment": attachment },
            "sha256": sha256,
            "byte_size": bytes.len(),
            "summary": summary,
            "external_version": format!("rev-{revision}"),
        });
        if let Some(head) = head {
            commit["expect_head"] = json!(head);
            commit["parents"] = json!([head]);
        }
        commit
    };
    let mut said = book.send("deliverable.commit_revision", commit(deliverable.head_revision.as_ref())).await;
    // The head moved under it (another writer, or a race the app's lock
    // does not cover): read once more and build on the head as it is now.
    if matches!(said, Err(Rejected::Conflict { .. })) {
        said = match book.find(id.clone()).await {
            Ok(Some(now)) => book.send("deliverable.commit_revision", commit(now.head_revision.as_ref())).await,
            Ok(None) => Err(Rejected::invalid("the deliverable is no longer there")),
            Err(why) => Err(Rejected::invalid(why)),
        };
    }
    match said {
        Ok(Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } }) => Ok((id, revision)),
        Ok(_) => {
            book.forget(attachment).await;
            Err("the record answered the revision with something else".into())
        }
        Err(refused) => {
            book.forget(attachment).await;
            Err(refused.to_string())
        }
    }
}

// ------------------------------------------------------------ drops, crashes

/// What a listing says of a drop: never its key.
fn drop_json(drop: &AppDropDrop) -> Value {
    json!({
        "drop_id": drop.drop_id,
        "share_url": drop.share_url,
        "name": drop.app_name,
        "bundle_id": drop.bundle_id,
        "platform": drop.platform,
        "version": drop.latest_build,
        "short_version": drop.latest_version,
        "revision": drop.revision,
        "artifact_type": drop.artifact_type,
        "has_icon": drop.has_icon,
        "size_bytes": drop.size_bytes,
        "updated_at": drop.updated_at,
        "active": drop.active,
    })
}

/// `integration_appdrop_drops`.
async fn drops(way: &WayIn, thread: &ThreadId) -> Result<Value, String> {
    let (_, allowed) = allowed(way, thread, CapabilityTier::ReadOnly, false).await?;
    let list = way.keys.appdrop_list(&allowed.scope)?;
    Ok(json!({ "drops": list.iter().map(drop_json).collect::<Vec<_>>() }))
}

/// The fields of a crash report listed, as the CLI prints them.
const CRASH_FIELDS: [&str; 8] = ["id", "tester", "name", "date", "appVersion", "buildVersion", "deviceModel", "osVersion"];

/// `integration_appdrop_crashes`.
async fn crashes(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    let (_, allowed) = allowed(way, thread, CapabilityTier::ReadOnly, false).await?;
    crashes_with(&way.keys, &allowed.scope, args).await
}

/// The crash reports of a drop kept for `scope`, read with its key in the
/// hub alone, held to their listed fields and redacted.
async fn crashes_with(keys: &crate::keys::Keys, scope: &str, args: &Value) -> Result<Value, String> {
    let drop_id = match (text_arg(args, "drop_id"), text_arg(args, "bundle_id")) {
        (Some(id), _) => id.to_owned(),
        (None, Some(bundle)) => {
            let platform = text_arg(args, "platform");
            // Its active link per platform: a superseded one is read by its
            // `drop_id`.
            let found: Vec<AppDropDrop> = keys.appdrop_list(scope)?.into_iter().filter(|d| d.active && d.bundle_id == bundle && platform.is_none_or(|p| d.platform == p)).collect();
            match found.as_slice() {
                [one] => one.drop_id.clone(),
                [] => return Err(format!("no AppDrop link is kept here for {bundle}")),
                _ => return Err(format!("{bundle} has links on more than one platform here: name `platform` (ios, android or macos) or `drop_id`")),
            }
        }
        (None, None) => return Err("name the `drop_id`, or the app's `bundle_id`".into()),
    };
    if !pill_proto::integrations_exec::appdrop_drop_id_ok(&drop_id) {
        return Err("`drop_id` is a drop's id, as `integration_appdrop_drops` lists it".into());
    }
    let (drop, key) = keys.appdrop_manage_key(scope, &drop_id)?.ok_or_else(|| format!("no AppDrop drop {drop_id} is kept for this project: `integration_appdrop_drops` lists them"))?;
    if let Some(crash) = text_arg(args, "crash_id") {
        if crash.len() > 128 || !crash.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')) || crash.contains("..") || crash.bytes().all(|b| b == b'.') {
            return Err("`crash_id` is a report's id, as the listing gives it".into());
        }
        let most = match args.get("max_kb") {
            None | Some(Value::Null) => REPORT_SAID_KB,
            Some(value) => match value.as_u64() {
                Some(kb) if (1..=REPORT_SAID_MOST_KB as u64).contains(&kb) => kb as usize,
                _ => return Err(format!("`max_kb` is a whole number from 1 to {REPORT_SAID_MOST_KB}")),
            },
        } * 1024;
        let answer = request(hyper::Method::GET, &format!("/api/drops/{}/crashes/{crash}", drop.drop_id), Auth::Bearer(&key), None, REPORT_MOST).await?;
        if !(200..300).contains(&answer.status) {
            return Err(failure(&answer, "Reading the crash report", Some(&key)));
        }
        let total_bytes = answer.body.len();
        // Redacted whole, then cut: a key is never cut in two and left.
        let mut report = redact(&String::from_utf8_lossy(&answer.body), Some(&key));
        let truncated = report.len() > most;
        if truncated {
            let mut cut = most;
            while !report.is_char_boundary(cut) {
                cut -= 1;
            }
            report.truncate(cut);
        }
        return Ok(json!({ "drop_id": drop.drop_id, "crash_id": crash, "report": report, "truncated": truncated, "total_bytes": total_bytes }));
    }
    let answer = request(hyper::Method::GET, &format!("/api/drops/{}/crashes", drop.drop_id), Auth::Bearer(&key), None, JSON_MOST).await?;
    if !(200..300).contains(&answer.status) {
        return Err(failure(&answer, "Reading crash reports", Some(&key)));
    }
    let said = object(&answer, "Reading crash reports")?;
    let listed: Vec<Value> = said
        .get("crashes")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .take(CRASHES_MOST)
                .filter_map(Value::as_object)
                .map(|crash| {
                    let kept: Map<String, Value> = CRASH_FIELDS
                        .iter()
                        .filter_map(|field| crash.get(*field).filter(|v| v.is_string() || v.is_number()).map(|v| ((*field).to_owned(), match v {
                            Value::String(s) => json!(redact(s, Some(&key))),
                            other => other.clone(),
                        })))
                        .collect();
                    Value::Object(kept)
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(json!({ "drop_id": drop.drop_id, "name": drop.app_name, "crashes": listed }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_appdrop_says_never_carries_a_key_or_a_manage_link() {
        let key = AppDropManageKey::new("mk_123secret").unwrap();
        let said = r#"{"error":"bad key mk_123secret","manageUrl":"https://appdrop.app/d/abcde12345/manage#mk_123secret","claimUrl": "https://appdrop.app/claim#id=abcde12345&key=x%2Fy","manageKey":"zzz"} see https://appdrop.app/d/abcde12345/manage#other"#;
        let clean = redact(said, Some(&key));
        for leak in ["mk_123secret", "key=x%2Fy", "zzz", "#other"] {
            assert!(!clean.contains(leak), "{leak} in {clean}");
        }
        assert!(clean.contains("\"manageUrl\":\"[REDACTED]\"") && clean.contains("/manage#[REDACTED]"), "{clean}");
        // A word that only looks like a field is left as it is.
        assert_eq!(redact("manageKey is a word", None), "manageKey is a word");
    }

    #[test]
    fn a_url_encoded_key_and_escaped_quotes_are_redacted_too() {
        let key = AppDropManageKey::new("Mk/a+b=c").unwrap();
        let clean = redact("query ?key=Mk%2Fa%2Bb%3Dc and lower Mk%2fa%2bb%3dc and raw Mk/a+b=c", Some(&key));
        for leak in ["Mk%2Fa%2Bb%3Dc", "Mk%2fa%2bb%3dc", "Mk/a+b=c"] {
            assert!(!clean.contains(leak), "{leak} in {clean}");
        }
        // A value holding an escaped quote is redacted to its real end.
        let said = r#"{"manageKey":"ab\"cd\\\"ef","name":"Demo"}"#;
        assert_eq!(redact(said, None), r#"{"manageKey":"[REDACTED]","name":"Demo"}"#);
        // A value ending in an escaped backslash ends at its quote.
        assert_eq!(redact(r#"{"manageUrl":"x\\","n":1}"#, None), r#"{"manageUrl":"[REDACTED]","n":1}"#);
        // JSON inside a JSON string (a crash report quoting a response).
        let nested = r#"{"log":"got {\"manageKey\":\"s3cr\\\"et\",\"claimUrl\": \"https://appdrop.app/claim#id=x&key=y\"} ok"}"#;
        let clean = redact(nested, None);
        for leak in ["s3cr", "et\\", "key=y"] {
            assert!(!clean.contains(leak), "{leak} in {clean}");
        }
        assert!(clean.contains(r#"\"manageKey\":\"[REDACTED]\""#) && clean.ends_with(r#"} ok"}"#), "{clean}");
        // An unclosed value is redacted to the end.
        assert_eq!(redact(r#"{"manageKey":"abc"#, None), r#"{"manageKey":"[REDACTED]""#);
    }

    #[test]
    fn a_failure_is_said_as_the_cli_says_it_without_the_key() {
        let key = AppDropManageKey::new("mk_abc").unwrap();
        let answer = Answer { status: 403, body: br#"{"error":"mk_abc is not this drop's key"}"#.to_vec() };
        assert_eq!(failure(&answer, "Starting the update", Some(&key)), "Starting the update failed (HTTP 403): [REDACTED] is not this drop's key");
        let bare = Answer { status: 500, body: b"oops".to_vec() };
        assert_eq!(failure(&bare, "Creating the drop", None), "Creating the drop failed (HTTP 500)");
    }

    #[test]
    fn the_metadata_is_sent_as_the_cli_sends_it() {
        let ipa = AppDropMetadata { name: "Demo".into(), bundle_id: "dev.demo".into(), platform: "ios".into(), version: "7".into(), short_version: Some("1.2".into()), icon_base64: Some("iVBO".into()), artifact_type: "ipa".into(), size_bytes: 9, filename: "Demo.ipa".into(), ..AppDropMetadata::default() };
        let body = metadata_body(&ipa, Some("main"), false);
        assert_eq!(body, json!({ "label": "main", "name": "Demo", "bundleId": "dev.demo", "version": "7", "shortVersion": "1.2", "icon": "iVBO" }));
        let apk = AppDropMetadata { artifact_type: "apks".into(), vision_os: false, short_version: None, icon_base64: None, ..ipa.clone() };
        let body = metadata_body(&apk, None, true);
        assert_eq!(body, json!({ "name": "Demo", "bundleId": "dev.demo", "version": "7", "shortVersion": null, "icon": null, "artifactType": "apks", "force": true }));
        let vision = AppDropMetadata { vision_os: true, ..ipa };
        assert_eq!(metadata_body(&vision, None, false)["visionOS"], json!(true));
    }

    /// A drop's link is made from its id alone, whatever AppDrop answers:
    /// never another host's link, nor a manage link.
    #[tokio::test]
    async fn a_share_link_is_pinned_to_appdrop_app_whatever_appdrop_says() {
        assert_eq!(share_url("abcde12345"), "https://appdrop.app/d/abcde12345");
        let (at, _) = mock(vec![
            (200, r#"{"id":"abcde12345","uploadToken":"upl_1","manageKey":"mk_1","url":"https://evil.example/d/abcde12345"}"#.into()),
            (200, r#"{"uploadToken":"upl_2","revision":2,"url":"https://appdrop.app.evil.example/d/abcde12345"}"#.into()),
        ])
        .await;
        with_origin(&at, async {
            let made = register(&meta(), None, false).await.unwrap();
            assert_eq!(made.share_url, "https://appdrop.app/d/abcde12345");
            let started = start_version("abcde12345", &made.key, &meta(), None, false).await.unwrap();
            assert_eq!(started.share_url, "https://appdrop.app/d/abcde12345");
        })
        .await;
    }

    #[test]
    fn the_tools_are_named_as_the_hub_routes_them() {
        let names: Vec<String> = specs().into_iter().map(|s| s.name).collect();
        assert_eq!(names, TOOLS.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>());
        let reads: Vec<bool> = specs().into_iter().map(|s| s.reads).collect();
        assert_eq!(reads, vec![false, true, true]);
    }

    /// A stand-in for AppDrop's API: answers each request in turn with
    /// `(status, body)`, and keeps what it was asked (method, path,
    /// authorization, body).
    async fn mock(answers: Vec<(u16, String)>) -> (String, std::sync::Arc<std::sync::Mutex<Vec<(String, String, Option<String>, String)>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = seen.clone();
        tokio::spawn(async move {
            for (status, body) in answers {
                let Ok((mut socket, _)) = listener.accept().await else { return };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 8192];
                let (head, rest) = loop {
                    let n = socket.read(&mut chunk).await.unwrap();
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break (String::from_utf8_lossy(&buf[..end]).into_owned(), buf[end + 4..].to_vec());
                    }
                };
                let length = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                let mut sent = rest;
                while sent.len() < length {
                    let n = socket.read(&mut chunk).await.unwrap();
                    sent.extend_from_slice(&chunk[..n]);
                }
                let first = head.lines().next().unwrap_or_default().to_owned();
                let mut words = first.split_whitespace();
                let (method, path) = (words.next().unwrap_or_default().to_owned(), words.next().unwrap_or_default().to_owned());
                let auth = head.lines().find_map(|l| l.strip_prefix("authorization: ").or_else(|| l.strip_prefix("Authorization: ")).map(str::to_owned));
                kept.lock().unwrap().push((method, path, auth, String::from_utf8_lossy(&sent).into_owned()));
                let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(reply.as_bytes()).await;
            }
        });
        (at, seen)
    }

    fn meta() -> AppDropMetadata {
        AppDropMetadata { name: "Demo".into(), bundle_id: "dev.demo".into(), platform: "ios".into(), version: "7".into(), short_version: Some("1.2".into()), artifact_type: "ipa".into(), size_bytes: 9, filename: "Demo.ipa".into(), ..AppDropMetadata::default() }
    }

    /// A new drop registered, then a new version of it started with its
    /// key, against a stand-in for AppDrop: the key goes only in the
    /// `Authorization` of the version call, never in what is said.
    #[tokio::test]
    async fn a_drop_is_registered_then_updated_with_its_key_alone() {
        let (at, seen) = mock(vec![
            (200, r#"{"id":"abcde12345","uploadToken":"upl_1","manageKey":"mk_secret","url":"https://appdrop.app/d/abcde12345","manageUrl":"https://appdrop.app/d/abcde12345/manage#mk_secret"}"#.into()),
            (200, r#"{"uploadToken":"upl_2","revision":2,"url":"https://appdrop.app/d/abcde12345","warnings":[{"message":"Build mk_secret reused"}]}"#.into()),
            (403, r#"{"error":"wrong key mk_secret"}"#.into()),
            (302, String::new()),
        ])
        .await;
        with_origin(&at, async {
            let made = register(&meta(), Some("main"), false).await.unwrap();
            assert_eq!((made.drop_id.as_str(), made.share_url.as_str(), made.token.expose(), made.key.expose()), ("abcde12345", "https://appdrop.app/d/abcde12345", "upl_1", "mk_secret"));
            let started = start_version("abcde12345", &made.key, &meta(), None, false).await.unwrap();
            assert_eq!((started.token.expose(), started.revision), ("upl_2", Some(2)));
            assert_eq!(started.warnings, vec!["Build [REDACTED] reused".to_owned()]);
            let refused = start_version("abcde12345", &made.key, &meta(), None, false).await.err().unwrap();
            assert!(refused.contains("HTTP 403") && !refused.contains("mk_secret"), "{refused}");
            let redirected = start_version("abcde12345", &made.key, &meta(), None, false).await.err().unwrap();
            assert!(redirected.contains("redirect"), "{redirected}");
        })
        .await;
        let seen = seen.lock().unwrap().clone();
        assert_eq!((seen[0].0.as_str(), seen[0].1.as_str(), seen[0].2.as_deref()), ("POST", "/api/drops", None));
        let body: Value = serde_json::from_str(&seen[0].3).unwrap();
        assert_eq!((body["bundleId"].as_str(), body["label"].as_str()), (Some("dev.demo"), Some("main")));
        assert_eq!((seen[1].1.as_str(), seen[1].2.as_deref()), ("/api/drops/abcde12345/versions", Some("Bearer mk_secret")));
    }

    /// Crash reports read with the drop's key from a stand-in, held to
    /// their listed fields, and redacted.
    #[tokio::test]
    async fn crash_reports_are_read_with_the_key_and_held_to_their_fields() {
        let (at, seen) = mock(vec![(200, r#"{"crashes":[{"id":"c1","tester":"t1","name":"Demo-2026.ips","date":"2026-12-19","appVersion":"1.2","extra":"mk_k","manageKey":"mk_k"}]}"#.into())]).await;
        let key = AppDropManageKey::new("mk_k").unwrap();
        let answer = with_origin(&at, request(hyper::Method::GET, "/api/drops/abcde12345/crashes", Auth::Bearer(&key), None, JSON_MOST)).await.unwrap();
        assert_eq!(answer.status, 200);
        assert_eq!(seen.lock().unwrap()[0].2.as_deref(), Some("Bearer mk_k"));
        let said = object(&answer, "x").unwrap();
        let crash = said["crashes"][0].as_object().unwrap();
        let kept: Map<String, Value> = CRASH_FIELDS.iter().filter_map(|f| crash.get(*f).map(|v| ((*f).to_owned(), v.clone()))).collect();
        assert!(!Value::Object(kept).to_string().contains("mk_k"));
    }

    /// A build site that answers `meta` and keeps the tokens it was given.
    struct FakeSite {
        meta: AppDropMetadata,
        fail_upload: bool,
        tokens: std::sync::Mutex<Vec<(String, String, AppDropEndpointKind, u64)>>,
    }

    impl BuildSite for FakeSite {
        fn inspect(&self) -> BoxFuture<'_, Result<AppDropMetadata, String>> {
            Box::pin(async move { Ok(self.meta.clone()) })
        }

        fn upload(&self, drop_id: String, endpoint: AppDropEndpointKind, token: AppDropUploadToken, expect_size: u64) -> BoxFuture<'_, Result<Uploaded, String>> {
            Box::pin(async move {
                self.tokens.lock().unwrap().push((drop_id, token.expose().to_owned(), endpoint, expect_size));
                if self.fail_upload {
                    return Err("Uploading the app failed (HTTP 500)".into());
                }
                Ok(Uploaded { size_bytes: expect_size, has_icon: Some(true) })
            })
        }
    }

    fn keys_in(name: &str) -> (std::path::PathBuf, crate::keys::Keys) {
        let dir = std::env::temp_dir().join(format!("pill-hub-appdrop-{name}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = crate::keys::Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), crate::keys::Kek::random().unwrap()).unwrap();
        (dir, keys)
    }

    /// AppDrop Slice 1, end to end in the hub: a new drop published, its
    /// key sealed only once the upload succeeded; the next build published
    /// to the same link with that key; crash reports read with it; and
    /// nothing that publishes to the drop in any answer.
    #[tokio::test]
    async fn a_build_is_published_then_updated_on_the_same_link_and_no_secret_leaks() {
        let (dir, keys) = keys_in("flow");
        let scope = "home";
        let (at, seen) = mock(vec![
            // A first try whose upload fails: registered, never kept.
            (200, r#"{"id":"fffff00000","uploadToken":"upl_lost","manageKey":"mk_lost","url":"https://appdrop.app/d/fffff00000"}"#.into()),
            (200, r#"{"id":"abcde12345","uploadToken":"upl_1","manageKey":"mk_secret","url":"https://appdrop.app/d/abcde12345","manageUrl":"https://appdrop.app/d/abcde12345/manage#mk_secret"}"#.into()),
            (200, r#"{"uploadToken":"upl_2","revision":2,"url":"https://appdrop.app/d/abcde12345","warnings":[]}"#.into()),
            (200, r#"{"crashes":[{"id":"c1","tester":"t1","name":"Demo.ips","date":"2026-12-19","note":"mk_secret"}]}"#.into()),
            (200, "Exception mk_secret at https://appdrop.app/d/abcde12345/manage#mk_secret".into()),
        ])
        .await;
        let failing = FakeSite { meta: meta(), fail_upload: true, tokens: Default::default() };
        let site = FakeSite { meta: meta(), fail_upload: false, tokens: Default::default() };
        let answers = with_origin(&at, async {
            let lost = publish_with(&failing, &keys, scope, &PublishAsk::default(), 5).await.unwrap_err();
            assert!(lost.contains("HTTP 500") && !lost.contains("upl_lost"), "{lost}");
            // The link AppDrop made is said, with what became of it.
            assert!(lost.contains("https://appdrop.app/d/fffff00000") && lost.contains("did not keep it"), "{lost}");
            assert!(keys.appdrop_list(scope).unwrap().is_empty(), "a drop whose upload failed is never kept");
            let first = publish_with(&site, &keys, scope, &PublishAsk { label: Some("main".into()), ..PublishAsk::default() }, 10).await.unwrap();
            let mut next_meta = meta();
            next_meta.version = "8".into();
            let next_site = FakeSite { meta: next_meta, fail_upload: false, tokens: Default::default() };
            let second = publish_with(&next_site, &keys, scope, &PublishAsk::default(), 20).await.unwrap();
            let crashes = crashes_with(&keys, scope, &json!({ "bundle_id": "dev.demo" })).await.unwrap();
            let report = crashes_with(&keys, scope, &json!({ "drop_id": "abcde12345", "crash_id": "c1" })).await.unwrap();
            let elsewhere = crashes_with(&keys, "project:prj_01M97EWDP5QCEZDEZM20FGYDE0", &json!({ "drop_id": "abcde12345" })).await.unwrap_err();
            (first, second, crashes, report, elsewhere, next_site)
        })
        .await;
        let (first, second, crashes, report, elsewhere, next_site) = answers;
        assert_eq!((first["drop_id"].as_str(), first["updated"].as_bool(), first["revision"].as_u64(), first["share_url"].as_str()), (Some("abcde12345"), Some(false), Some(1), Some("https://appdrop.app/d/abcde12345")));
        assert_eq!((second["drop_id"].as_str(), second["updated"].as_bool(), second["revision"].as_u64(), second["version"].as_str()), (Some("abcde12345"), Some(true), Some(2), Some("8")));
        assert_eq!(site.tokens.lock().unwrap()[0], ("abcde12345".to_owned(), "upl_1".to_owned(), AppDropEndpointKind::Ipa, 9));
        assert_eq!(next_site.tokens.lock().unwrap()[0].1, "upl_2");
        assert_eq!(crashes["crashes"][0]["id"], "c1");
        assert!(crashes["crashes"][0].get("note").is_none(), "only the listed fields");
        assert!(elsewhere.contains("no AppDrop drop"), "another scope never reads this one's drop: {elsewhere}");
        for answer in [&first, &second, &crashes, &report] {
            let text = answer.to_string();
            // A redacted manage link may still say `manage#[REDACTED]`: never
            // what follows it.
            for secret in ["mk_secret", "upl_1", "upl_2", "upl_lost", "mk_lost", "manage#mk"] {
                assert!(!text.contains(secret), "{secret} in {text}");
            }
        }
        let kept = keys.appdrop_get_by_id(scope, "abcde12345").unwrap().unwrap();
        assert_eq!((kept.revision, kept.latest_build.as_str(), kept.created_at, kept.updated_at, kept.has_icon, kept.size_bytes), (2, "8", 10, 20, true, 9));
        // Slice 2's card reads the publish answer and a listing alike.
        for key in ["drop_id", "share_url", "platform", "name", "bundle_id", "version", "short_version", "revision", "artifact_type", "has_icon", "size_bytes", "updated", "warnings"] {
            assert!(second.get(key).is_some(), "publish says {key}: {second}");
        }
        let listed = drop_json(&kept);
        assert_eq!((listed["has_icon"].as_bool(), listed["size_bytes"].as_u64(), listed["version"].as_str()), (Some(true), Some(9), Some("8")));
        let seen = seen.lock().unwrap().clone();
        assert_eq!((seen[2].1.as_str(), seen[2].2.as_deref()), ("/api/drops/abcde12345/versions", Some("Bearer mk_secret")));
        assert_eq!((seen[3].1.as_str(), seen[3].2.as_deref()), ("/api/drops/abcde12345/crashes", Some("Bearer mk_secret")));
        assert_eq!(seen[4].1.as_str(), "/api/drops/abcde12345/crashes/c1");
        // No call but the version and crash calls carried the key.
        assert!(seen[..2].iter().all(|(_, _, auth, _)| auth.is_none()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A new drop asked for replaces the one kept for that app (said), a
    /// drop named that is not kept here is refused, and an .apks archive
    /// needs `force`.
    #[tokio::test]
    async fn a_new_drop_replaces_the_kept_one_and_an_apks_needs_force() {
        let (dir, keys) = keys_in("replace");
        keys.appdrop_save(&AppDropDrop { scope: "home".into(), bundle_id: "dev.demo".into(), platform: "ios".into(), drop_id: "aaaaa11111".into(), share_url: "https://appdrop.app/d/aaaaa11111".into(), app_name: "Demo".into(), latest_version: None, latest_build: "1".into(), revision: 1, artifact_type: "ipa".into(), has_icon: false, size_bytes: 1, created_at: 1, updated_at: 1, active: true }, &AppDropManageKey::new("mk_old").unwrap()).unwrap();
        let (at, seen) = mock(vec![
            (200, r#"{"id":"bbbbb22222","uploadToken":"upl_n","manageKey":"mk_new","url":"https://appdrop.app/d/bbbbb22222"}"#.into()),
            // The superseded drop's crash reports, read with its own key.
            (200, r#"{"crashes":[{"id":"old1","tester":"t1"}]}"#.into()),
            (200, r#"{"crashes":[]}"#.into()),
        ])
        .await;
        let site = FakeSite { meta: meta(), fail_upload: false, tokens: Default::default() };
        let (made, old_crashes, new_crashes) = with_origin(&at, async {
            let made = publish_with(&site, &keys, "home", &PublishAsk { new_drop: true, ..PublishAsk::default() }, 5).await.unwrap();
            let old = crashes_with(&keys, "home", &json!({ "drop_id": "aaaaa11111" })).await.unwrap();
            // By bundle id, the active link alone: never "more than one".
            let new = crashes_with(&keys, "home", &json!({ "bundle_id": "dev.demo" })).await.unwrap();
            (made, old, new)
        })
        .await;
        assert_eq!((made["drop_id"].as_str(), made["replaced_drop_id"].as_str()), (Some("bbbbb22222"), Some("aaaaa11111")));
        let note = made["replaced_note"].as_str().unwrap();
        assert!(note.contains("https://appdrop.app/d/aaaaa11111") && note.contains("stays live") && note.contains("aaaaa11111"), "{note}");
        assert_eq!(keys.appdrop_manage_key("home", "bbbbb22222").unwrap().unwrap().1.expose(), "mk_new");
        // The superseded drop keeps its key, and its crash reports are read
        // with it by its id.
        assert_eq!(keys.appdrop_manage_key("home", "aaaaa11111").unwrap().unwrap().1.expose(), "mk_old");
        assert_eq!((old_crashes["drop_id"].as_str(), old_crashes["crashes"][0]["id"].as_str()), (Some("aaaaa11111"), Some("old1")));
        assert_eq!(new_crashes["drop_id"].as_str(), Some("bbbbb22222"));
        let asked = seen.lock().unwrap().clone();
        assert_eq!((asked[1].1.as_str(), asked[1].2.as_deref()), ("/api/drops/aaaaa11111/crashes", Some("Bearer mk_old")));
        assert_eq!((asked[2].1.as_str(), asked[2].2.as_deref()), ("/api/drops/bbbbb22222/crashes", Some("Bearer mk_new")));
        let listed: Vec<(String, bool)> = keys.appdrop_list("home").unwrap().into_iter().map(|d| (d.drop_id, d.active)).collect();
        assert_eq!(listed, vec![("bbbbb22222".to_owned(), true), ("aaaaa11111".to_owned(), false)]);
        assert_eq!(drop_json(&keys.appdrop_get_by_id("home", "aaaaa11111").unwrap().unwrap())["active"], json!(false));
        let missing = publish_with(&site, &keys, "home", &PublishAsk { drop_id: Some("zzzzz99999".into()), ..PublishAsk::default() }, 6).await.unwrap_err();
        assert!(missing.contains("no AppDrop drop zzzzz99999"), "{missing}");
        let apks = FakeSite { meta: AppDropMetadata { artifact_type: "apks".into(), platform: "android".into(), ..meta() }, fail_upload: false, tokens: Default::default() };
        assert!(publish_with(&apks, &keys, "home", &PublishAsk::default(), 7).await.unwrap_err().contains("force"));
        assert!(apks.tokens.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// A report read in full is held to `max_kb` (64 KiB by default, 256
    /// at most), says whether it was cut and how large it was; `.` is no
    /// report's id.
    #[tokio::test]
    async fn one_crash_report_is_capped_and_a_dot_is_no_report() {
        let (dir, keys) = keys_in("crash-cap");
        keys.appdrop_save(&AppDropDrop { scope: "home".into(), bundle_id: "dev.demo".into(), platform: "ios".into(), drop_id: "aaaaa11111".into(), share_url: "https://appdrop.app/d/aaaaa11111".into(), app_name: "Demo".into(), latest_version: None, latest_build: "1".into(), revision: 1, artifact_type: "ipa".into(), has_icon: false, size_bytes: 1, created_at: 1, updated_at: 1, active: true }, &AppDropManageKey::new("mk_cap").unwrap()).unwrap();
        let big = format!("mk_cap {}", "x".repeat(100 * 1024));
        let (at, seen) = mock(vec![(200, big.clone()), (200, big.clone()), (200, "short".into())]).await;
        let (default, wider, short) = with_origin(&at, async {
            let default = crashes_with(&keys, "home", &json!({ "drop_id": "aaaaa11111", "crash_id": "c1" })).await.unwrap();
            let wider = crashes_with(&keys, "home", &json!({ "drop_id": "aaaaa11111", "crash_id": "c1", "max_kb": 256 })).await.unwrap();
            let short = crashes_with(&keys, "home", &json!({ "drop_id": "aaaaa11111", "crash_id": "c2", "max_kb": 1 })).await.unwrap();
            (default, wider, short)
        })
        .await;
        assert_eq!((default["report"].as_str().unwrap().len(), default["truncated"].as_bool(), default["total_bytes"].as_u64()), (64 * 1024, Some(true), Some(big.len() as u64)));
        assert!(default["report"].as_str().unwrap().starts_with("[REDACTED] "));
        assert_eq!((wider["truncated"].as_bool(), wider["total_bytes"].as_u64()), (Some(false), Some(big.len() as u64)));
        assert_eq!((short["report"].as_str(), short["truncated"].as_bool(), short["total_bytes"].as_u64()), (Some("short"), Some(false), Some(5)));
        for bad in [json!({ "crash_id": "." }), json!({ "crash_id": ".." }), json!({ "crash_id": "..." }), json!({ "crash_id": "a/b" }), json!({ "crash_id": "c1", "max_kb": 0 }), json!({ "crash_id": "c1", "max_kb": 257 }), json!({ "crash_id": "c1", "max_kb": "64" })] {
            let mut args = bad.clone();
            args["drop_id"] = json!("aaaaa11111");
            assert!(crashes_with(&keys, "home", &args).await.is_err(), "{bad}");
        }
        assert_eq!(seen.lock().unwrap().len(), 3, "a refused report is never asked for");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A build site that takes its time uploading, so two publishes overlap.
    struct SlowSite(FakeSite);

    impl BuildSite for SlowSite {
        fn inspect(&self) -> BoxFuture<'_, Result<AppDropMetadata, String>> {
            self.0.inspect()
        }

        fn upload(&self, drop_id: String, endpoint: AppDropEndpointKind, token: AppDropUploadToken, expect_size: u64) -> BoxFuture<'_, Result<Uploaded, String>> {
            Box::pin(async move {
                tokio::time::sleep(Duration::from_millis(150)).await;
                self.0.upload(drop_id, endpoint, token, expect_size).await
            })
        }
    }

    /// Two first publishes of one app at once make one drop: the second
    /// waits for the first, then publishes to the drop it kept.
    #[tokio::test]
    async fn two_first_publishes_of_one_app_at_once_make_one_drop() {
        let (dir, keys) = keys_in("race");
        let (at, seen) = mock(vec![
            (200, r#"{"id":"abcde12345","uploadToken":"upl_1","manageKey":"mk_race","url":"https://appdrop.app/d/abcde12345"}"#.into()),
            (200, r#"{"uploadToken":"upl_2","revision":2,"url":"https://appdrop.app/d/abcde12345","warnings":[]}"#.into()),
        ])
        .await;
        let one = SlowSite(FakeSite { meta: meta(), fail_upload: false, tokens: Default::default() });
        let two = SlowSite(FakeSite { meta: meta(), fail_upload: false, tokens: Default::default() });
        let ask = PublishAsk::default();
        let (a, b) = with_origin(&at, async { tokio::join!(publish_with(&one, &keys, "home", &ask, 10), publish_with(&two, &keys, "home", &ask, 11)) }).await;
        let (a, b) = (a.unwrap(), b.unwrap());
        let mut updated = vec![a["updated"].as_bool().unwrap(), b["updated"].as_bool().unwrap()];
        updated.sort();
        assert_eq!(updated, vec![false, true]);
        assert_eq!((a["drop_id"].as_str(), b["drop_id"].as_str()), (Some("abcde12345"), Some("abcde12345")));
        assert_eq!(keys.appdrop_list("home").unwrap().len(), 1);
        let asked = seen.lock().unwrap().clone();
        assert_eq!((asked[0].1.as_str(), asked[1].1.as_str()), ("/api/drops", "/api/drops/abcde12345/versions"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------------------------------------ release

    /// A tiny PNG's bytes (its signature and a header chunk's start), in
    /// base64.
    fn png_base64(extra: usize) -> String {
        use base64::Engine as _;
        let mut bytes = PNG_MAGIC.to_vec();
        bytes.extend_from_slice(b"\0\0\0\rIHDR");
        bytes.extend(std::iter::repeat_n(7u8, extra));
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    #[test]
    fn a_release_icon_is_a_png_within_its_cap_or_none() {
        use base64::Engine as _;
        let png = png_base64(16);
        assert_eq!(release_icon(Some(&png)).as_deref(), Some(png.as_str()));
        // Not a PNG (a JPEG's start), not base64, empty, or too large.
        let jpeg = base64::engine::general_purpose::STANDARD.encode(b"\xff\xd8\xff\xe0JFIF0000");
        for bad in [jpeg.as_str(), "not base64 at all!", "", "   "] {
            assert_eq!(release_icon(Some(bad)), None, "{bad}");
        }
        assert_eq!(release_icon(None), None);
        assert!(release_icon(Some(&png_base64(RELEASE_ICON_MOST - 16))).is_some(), "exactly the cap is kept");
        assert_eq!(release_icon(Some(&png_base64(RELEASE_ICON_MOST))), None, "over the cap is dropped");
        // What the client reads: at most 350,000 base64 characters.
        assert!(release_icon(Some(&png_base64(RELEASE_ICON_MOST - 16))).unwrap().len() <= 350_000);
    }

    #[test]
    fn a_release_summary_says_the_build_with_no_mid_dot() {
        assert_eq!(release_summary(1, Some("1.2"), "42"), "v1.2 (42)");
        assert_eq!(release_summary(2, Some("1.2"), "43"), "Update #2, v1.2 (43)");
        assert_eq!(release_summary(1, None, "7"), "Build 7");
        assert_eq!(release_summary(3, Some("  "), "9"), "Update #3, Build 9");
        assert_eq!(release_summary(2, Some("1\u{b7}2"), "4\n2"), "Update #2, v1 2 (4 2)");
        assert_eq!((release_artifact("macos-dmg"), release_artifact("macos-zip"), release_artifact("ipa"), release_artifact("apk")), ("dmg", "zip", "ipa", "apk"));
        assert_eq!(release_name("  My\tApp  ", None), "My App");
        assert_eq!(release_name("", None), "AppDrop build");
        // A companion build on an iPhone app's link says which it is; any other build word adds nothing.
        assert_eq!((release_name("Tideline", Some("macos")), release_name("Tideline", Some("visionos")), release_name("Tideline", Some("other"))), ("Tideline (Mac)".to_owned(), "Tideline (Vision Pro)".to_owned(), "Tideline".to_owned()));
        assert_eq!(release_name(" ", Some("visionos")), "AppDrop build (Vision Pro)");
        // A name at the most still keeps its suffix, the whole within the record's bound.
        let long = release_name(&"x".repeat(pill_proto::DELIVERABLE_NAME_MOST + 10), Some("visionos"));
        assert!(long.ends_with("\u{2026} (Vision Pro)"), "{long}");
        assert_eq!(long.chars().count(), pill_proto::DELIVERABLE_NAME_MOST);
    }

    #[test]
    fn a_release_snapshot_keeps_its_fields_and_nothing_that_publishes() {
        let answer = json!({
            "drop_id": "abcde12345", "share_url": "https://evil.example/d/abcde12345", "updated": true, "name": "Demo", "bundle_id": "dev.demo",
            "platform": "macos", "version": "8", "short_version": "1.2", "revision": 2, "artifact_type": "macos-dmg", "has_icon": true, "size_bytes": 9,
            "warnings": ["see https://appdrop.app/d/abcde12345/manage#mk_secret", "{\"manageKey\":\"mk_secret\"}", "a", "b", "c", "d", "e", "f", "g", "h"],
            "build": "macos", "manageKey": "mk_secret", "manageUrl": "https://appdrop.app/d/abcde12345/manage#mk_secret", "claimUrl": "https://appdrop.app/claim#x",
        });
        let png = png_base64(4);
        let snapshot = release_snapshot(&answer, Some(&png), Some("main"), 1_797_760_000_000);
        assert_eq!(snapshot["share_url"], "https://appdrop.app/d/abcde12345", "made again from its id");
        assert_eq!((snapshot["schema"].as_u64(), snapshot["kind"].as_str(), snapshot["provider"].as_str(), snapshot["provider_name"].as_str()), (Some(1), Some("app_build"), Some("appdrop"), Some("AppDrop")));
        assert_eq!((snapshot["artifact_type"].as_str(), snapshot["revision"].as_u64(), snapshot["updated"].as_bool(), snapshot["build"].as_str()), (Some("dmg"), Some(2), Some(true), Some("macos")));
        assert_eq!((snapshot["label"].as_str(), snapshot["icon_png_base64"].as_str(), snapshot["published_at"].as_i64()), (Some("main"), Some(png.as_str()), Some(1_797_760_000_000)));
        assert_eq!(snapshot["warnings"].as_array().unwrap().len(), RELEASE_WARNINGS_MOST);
        let text = snapshot.to_string();
        for leak in ["mk_secret", "manageKey\":\"mk", "claimUrl", "manageUrl", "evil.example", "claim#x"] {
            assert!(!text.contains(leak), "{leak} in {text}");
        }
        let keys: Vec<&String> = snapshot.as_object().unwrap().keys().collect();
        for key in ["schema", "kind", "provider", "provider_name", "drop_id", "share_url", "name", "bundle_id", "platform", "artifact_type", "version", "short_version", "revision", "updated", "size_bytes", "has_icon", "icon_png_base64", "label", "build", "warnings", "published_at"] {
            assert!(keys.contains(&&key.to_owned()), "{key}");
        }
        assert_eq!(keys.len(), 21, "nothing beside ReleaseDeliverableV1's fields: {keys:?}");
        // No icon that is not a PNG; no label that is blank.
        let bare = release_snapshot(&answer, Some("aGVsbG8="), Some("  "), 1);
        assert_eq!((bare["icon_png_base64"].clone(), bare["label"].clone()), (Value::Null, Value::Null));
    }

    /// A record of its own, for a release deliverable's commands, with a
    /// project and a thread in it.
    struct TestRecord {
        dir: std::path::PathBuf,
        record: crate::record::Record,
        _transcripts: crate::transcripts::Transcripts,
        member: Actor,
        project: String,
        thread: ThreadId,
    }

    async fn test_record(name: &str) -> TestRecord {
        let dir = std::env::temp_dir().join(format!("pill-hub-appdrop-release-{name}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()));
        std::fs::create_dir_all(&dir).unwrap();
        let clock = std::sync::Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = crate::record::Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let member = Actor::Member { member: owner };
        let command = |name: &str, args: Value| -> pill_proto::Command { serde_json::from_value(json!({ "name": name, "args": args })).unwrap() };
        let project = match record.apply(pill_proto::Envelope::new("release-project", member.clone(), command("project.create", json!({ "name": "Builds" })))).await.unwrap().output {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let thread = match record.apply(pill_proto::Envelope::new("release-thread", member.clone(), command("thread.create", json!({ "project": project, "title": "Ship it" })))).await.unwrap().output {
            Output::Created { row } => ThreadId::parse(row.id.as_str()).unwrap(),
            other => panic!("{other:?}"),
        };
        TestRecord { dir, record, _transcripts: transcripts, member, project: project.clone(), thread }
    }

    /// The time a test's book says the upload finished.
    const BOOK_NOW: pill_proto::Millis = 1_800_000_000_500;

    /// The record as a thread, keeping files in memory.
    struct RecordBook<'a> {
        record: &'a crate::record::Record,
        actor: Actor,
        fail: bool,
        outcome: Option<OutcomeId>,
        now: pill_proto::Millis,
        made: std::sync::atomic::AtomicU32,
        kept: std::sync::Mutex<Vec<(AttachmentId, Vec<u8>, String)>>,
        forgot: std::sync::Mutex<Vec<AttachmentId>>,
    }

    impl<'a> RecordBook<'a> {
        fn new(record: &'a crate::record::Record, actor: Actor) -> Self {
            RecordBook { record, actor, fail: false, outcome: None, now: BOOK_NOW, made: Default::default(), kept: Default::default(), forgot: Default::default() }
        }
    }

    impl ReleaseBook for RecordBook<'_> {
        fn send(&self, name: &'static str, args: Value) -> BoxFuture<'_, Result<Output, Rejected>> {
            Box::pin(async move {
                if self.fail {
                    return Err(Rejected::invalid("the record is away"));
                }
                // One count for every book: two books on one record never
                // send the same command id.
                static SENT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                let n = SENT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                self.made.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let command: pill_proto::Command = serde_json::from_value(json!({ "name": name, "args": args })).map_err(|e| Rejected::invalid(e.to_string()))?;
                self.record.apply(pill_proto::Envelope::new(format!("release-{n}"), self.actor.clone(), command)).await.map(|a| a.output)
            })
        }

        fn find(&self, id: DeliverableId) -> BoxFuture<'_, Result<Option<Deliverable>, String>> {
            Box::pin(async move { self.record.read(move |store| store.find::<Deliverable>(id.as_str())).await.map_err(|e| e.to_string()) })
        }

        fn keep(&self, bytes: Vec<u8>, name: String, _project: Option<ProjectId>) -> BoxFuture<'_, Result<AttachmentId, String>> {
            Box::pin(async move {
                let n = self.kept.lock().unwrap().len();
                let id = AttachmentId::parse(&format!("att_01ARZ3NDEKTSV4RRFFQ69G5F{n:02}")).unwrap();
                self.kept.lock().unwrap().push((id.clone(), bytes, name));
                Ok(id)
            })
        }

        fn forget(&self, attachment: AttachmentId) -> BoxFuture<'_, ()> {
            Box::pin(async move { self.forgot.lock().unwrap().push(attachment) })
        }

        fn outcome(&self) -> Option<OutcomeId> {
            self.outcome.clone()
        }

        fn now(&self) -> pill_proto::Millis {
            self.now
        }
    }

    /// AppDrop Slice 2, in the hub: a link's first build registers its
    /// release deliverable (an AppDrop provider document holding the
    /// release card as a kept file) as revision 1; the next build to the
    /// same link is revision 2 of the same deliverable, over the first; an
    /// archived one is brought back for the next; the card holds nothing
    /// that publishes; and a record that refuses leaves the build live,
    /// with a warning.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn each_build_of_a_link_is_the_next_revision_of_its_release_deliverable() {
        let (dir, keys) = keys_in("release");
        let at_record = test_record("flow").await;
        let book = RecordBook::new(&at_record.record, Actor::Thread { thread: at_record.thread.clone() });
        let (at, _) = mock(vec![
            (200, r#"{"id":"abcde12345","uploadToken":"upl_1","manageKey":"mk_secret","url":"https://appdrop.app/d/abcde12345","manageUrl":"https://appdrop.app/d/abcde12345/manage#mk_secret"}"#.into()),
            (200, r#"{"uploadToken":"upl_2","revision":2,"url":"https://appdrop.app/d/abcde12345","warnings":[{"message":"Build reused, see https://appdrop.app/d/abcde12345/manage#mk_secret"}]}"#.into()),
            (200, r#"{"uploadToken":"upl_3","revision":3,"url":"https://appdrop.app/d/abcde12345","warnings":[]}"#.into()),
            (200, r#"{"uploadToken":"upl_4","revision":4,"url":"https://appdrop.app/d/abcde12345","warnings":[]}"#.into()),
        ])
        .await;
        let with_icon = AppDropMetadata { icon_base64: Some(png_base64(32)), ..meta() };
        let site = |version: &str| FakeSite { meta: AppDropMetadata { version: version.into(), ..with_icon.clone() }, fail_upload: false, tokens: Default::default() };
        let failing = RecordBook { fail: true, ..RecordBook::new(&at_record.record, Actor::Thread { thread: at_record.thread.clone() }) };
        let (first, second, third, fourth) = with_origin(&at, async {
            let first = publish_build(&site("7"), &keys, "home", &PublishAsk { label: Some("main".into()), ..PublishAsk::default() }, 10, Some(&book as &dyn ReleaseBook)).await.unwrap();
            let second = publish_build(&site("8"), &keys, "home", &PublishAsk::default(), 20, Some(&book as &dyn ReleaseBook)).await.unwrap();
            // Archived by the member meanwhile: the next build brings it back.
            let command: pill_proto::Command = serde_json::from_value(json!({ "name": "deliverable.archive", "args": { "deliverable": first["deliverable_id"] } })).unwrap();
            at_record.record.apply(pill_proto::Envelope::new("release-archive", at_record.member.clone(), command)).await.unwrap();
            let third = publish_build(&site("9"), &keys, "home", &PublishAsk::default(), 30, Some(&book as &dyn ReleaseBook)).await.unwrap();
            let fourth = publish_build(&site("10"), &keys, "home", &PublishAsk::default(), 40, Some(&failing as &dyn ReleaseBook)).await.unwrap();
            (first, second, third, fourth)
        })
        .await;
        let deliverable: DeliverableId = serde_json::from_value(first["deliverable_id"].clone()).unwrap();
        assert_eq!(second["deliverable_id"], first["deliverable_id"], "the same link is the same deliverable");
        assert_eq!(third["deliverable_id"], first["deliverable_id"]);
        let row = book.find(deliverable.clone()).await.unwrap().unwrap();
        assert_eq!(row.media_type, RELEASE_MEDIA_TYPE);
        assert_eq!(row.source, pill_proto::DeliverableSource::Provider { provider: "appdrop".into(), external_id: "abcde12345".into(), url: Some("https://appdrop.app/d/abcde12345".into()) });
        assert_eq!((row.name.as_str(), row.revision_count, row.archived, row.thread.as_ref()), ("Demo", 3, false, Some(&at_record.thread)));
        assert_eq!(row.head_revision.as_ref().map(|r| r.to_string()), third["revision_id"].as_str().map(str::to_owned));
        assert_eq!(row.external_version.as_deref(), Some("rev-3"));
        let revisions = {
            let id = deliverable.clone();
            at_record.record.read(move |store| store.all::<pill_proto::DeliverableRevision>()).await.unwrap().into_iter().filter(|r| r.deliverable == id).collect::<Vec<_>>()
        };
        let mut said: Vec<(u64, String, usize)> = revisions.iter().map(|r| (r.seq, r.summary.clone(), r.parents.len())).collect();
        said.sort();
        assert_eq!(said, vec![(1, "v1.2 (7)".into(), 0), (2, "Update #2, v1.2 (8)".into(), 1), (3, "Update #3, v1.2 (9)".into(), 1)]);
        let rev = |n: u64| revisions.iter().find(|r| r.seq == n).unwrap();
        assert_eq!(rev(2).parents, vec![rev(1).id.clone()], "each build over the one before");
        assert_eq!(second["revision_id"].as_str(), Some(rev(2).id.as_str()));
        // The cards kept: one per build, read as the client reads them.
        let kept = book.kept.lock().unwrap().clone();
        assert_eq!(kept.len(), 3);
        for (n, (attachment, bytes, name)) in kept.iter().enumerate() {
            let card: Value = serde_json::from_slice(bytes).unwrap();
            assert_eq!(rev(n as u64 + 1).content_ref, pill_proto::RevisionContentRef::Attachment { attachment: attachment.clone() });
            assert_eq!(rev(n as u64 + 1).sha256, pill_proto::sha256_hex(bytes));
            assert_eq!(name, &format!("appdrop-abcde12345-rev-{}.json", n + 1));
            assert_eq!((card["revision"].as_u64(), card["share_url"].as_str(), card["platform"].as_str()), (Some(n as u64 + 1), Some("https://appdrop.app/d/abcde12345"), Some("ios")));
            assert_eq!(card["icon_png_base64"].as_str(), Some(png_base64(32).as_str()), "a PNG icon is carried");
            let text = String::from_utf8_lossy(bytes);
            for secret in ["mk_secret", "upl_", "manage#mk", "manageKey", "claimUrl", "manageUrl"] {
                assert!(!text.contains(secret), "{secret} in card {n}: {text}");
            }
        }
        let card: Value = serde_json::from_slice(&kept[0].1).unwrap();
        // Published when its upload finished (the book's clock), not when asked (10).
        assert_eq!((card["label"].as_str(), card["updated"].as_bool(), card["published_at"].as_i64()), (Some("main"), Some(false), Some(BOOK_NOW)));
        let card: Value = serde_json::from_slice(&kept[1].1).unwrap();
        assert_eq!(card["warnings"][0], "Build reused, see https://appdrop.app/d/abcde12345/manage#[REDACTED]");
        // A record that refuses: the build is live, its link said, and why.
        assert_eq!((fourth["share_url"].as_str(), fourth["revision"].as_u64()), (Some("https://appdrop.app/d/abcde12345"), Some(4)));
        assert!(fourth.get("deliverable_id").is_none() && fourth.get("revision_id").is_none(), "{fourth}");
        let warned = fourth["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).find(|w| w.contains("could not keep it as a deliverable")).unwrap_or_default().to_owned();
        assert!(warned.contains("https://appdrop.app/d/abcde12345") && warned.contains("the record is away"), "{fourth}");
        for answer in [&first, &second, &third, &fourth] {
            let text = answer.to_string();
            for secret in ["mk_secret", "upl_1", "upl_2", "upl_3", "manage#mk"] {
                assert!(!text.contains(secret), "{secret} in {text}");
            }
        }
        drop(at_record.record);
        let _ = std::fs::remove_dir_all(&at_record.dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A book whose first `corrupt` commits name a head that is not there,
    /// as a commit racing another writer would.
    struct Stale<'a> {
        book: &'a RecordBook<'a>,
        corrupt: std::sync::atomic::AtomicU32,
    }

    impl ReleaseBook for Stale<'_> {
        fn send(&self, name: &'static str, mut args: Value) -> BoxFuture<'_, Result<Output, Rejected>> {
            if name == "deliverable.commit_revision" && self.corrupt.load(std::sync::atomic::Ordering::Relaxed) > 0 {
                self.corrupt.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
                args["expect_head"] = json!("rev_01ARZ3NDEKTSV4RRFFQ69G5FAV");
                args["parents"] = json!([]);
            }
            self.book.send(name, args)
        }
        fn find(&self, id: DeliverableId) -> BoxFuture<'_, Result<Option<Deliverable>, String>> {
            self.book.find(id)
        }
        fn keep(&self, bytes: Vec<u8>, name: String, project: Option<ProjectId>) -> BoxFuture<'_, Result<AttachmentId, String>> {
            self.book.keep(bytes, name, project)
        }
        fn forget(&self, attachment: AttachmentId) -> BoxFuture<'_, ()> {
            self.book.forget(attachment)
        }
        fn outcome(&self) -> Option<OutcomeId> {
            None
        }
        fn now(&self) -> pill_proto::Millis {
            self.book.now()
        }
    }

    /// A head that moved under a commit is read again and built on once
    /// more; a second refusal lets the kept card go and is said, the head
    /// as it was.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_moved_head_is_read_again_once_and_a_refused_revision_lets_its_card_go() {
        let at_record = test_record("refused").await;
        let book = RecordBook::new(&at_record.record, Actor::Thread { thread: at_record.thread.clone() });
        let snapshot = release_snapshot(&json!({ "drop_id": "abcde12345", "name": "Demo", "version": "1", "revision": 1, "warnings": [] }), None, None, 1);
        let (deliverable, first) = keep_release(&book, &snapshot).await.unwrap();
        // Once stale: read again, committed over the head as it is.
        let once = Stale { book: &book, corrupt: 1.into() };
        let next = release_snapshot(&json!({ "drop_id": "abcde12345", "name": "Demo", "version": "2", "revision": 2, "warnings": [] }), None, None, 2);
        let (same, second) = keep_release(&once, &next).await.unwrap();
        assert_eq!(same, deliverable);
        let row = {
            let id = second.clone();
            at_record.record.read(move |store| store.find::<pill_proto::DeliverableRevision>(id.as_str())).await.unwrap().unwrap()
        };
        assert_eq!((row.seq, row.parents.clone()), (2, vec![first.clone()]), "built on the head it read again");
        assert!(book.forgot.lock().unwrap().is_empty(), "nothing let go of when the retry lands");
        // Stale twice: refused, its card let go of, the head as it was.
        let twice = Stale { book: &book, corrupt: 2.into() };
        let third = release_snapshot(&json!({ "drop_id": "abcde12345", "name": "Demo", "version": "3", "revision": 3, "warnings": [] }), None, None, 3);
        let refused = keep_release(&twice, &third).await.unwrap_err();
        assert!(!refused.is_empty());
        assert_eq!(book.forgot.lock().unwrap().len(), 1, "the refused revision's card is let go of");
        assert_eq!(book.find(deliverable).await.unwrap().unwrap().head_revision, Some(second), "the head is as it was");
        drop(at_record.record);
        let _ = std::fs::remove_dir_all(&at_record.dir);
    }

    /// A Mac build published onto an iPhone app's link (AppDrop answers
    /// `build: macos`, with its own revisions) is a release deliverable of
    /// its own (`<drop_id>:macos`, the same share link): it never moves the
    /// iPhone build's head, nor is refused over it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_mac_build_on_an_iphone_link_is_its_own_release_deliverable() {
        let (dir, keys) = keys_in("companion");
        let at_record = test_record("companion").await;
        let book = RecordBook::new(&at_record.record, Actor::Thread { thread: at_record.thread.clone() });
        let (at, _) = mock(vec![
            (200, r#"{"id":"abcde12345","uploadToken":"upl_1","manageKey":"mk_secret","url":"https://appdrop.app/d/abcde12345"}"#.into()),
            (200, r#"{"uploadToken":"upl_m","revision":1,"build":"macos","url":"https://appdrop.app/d/abcde12345","warnings":[]}"#.into()),
            (200, r#"{"uploadToken":"upl_2","revision":2,"url":"https://appdrop.app/d/abcde12345","warnings":[]}"#.into()),
        ])
        .await;
        let ios = FakeSite { meta: meta(), fail_upload: false, tokens: Default::default() };
        let mac = FakeSite { meta: AppDropMetadata { platform: "macos".into(), artifact_type: "macos-zip".into(), filename: "Demo.zip".into(), ..meta() }, fail_upload: false, tokens: Default::default() };
        let next_ios = FakeSite { meta: AppDropMetadata { version: "8".into(), ..meta() }, fail_upload: false, tokens: Default::default() };
        let (first, companion, second) = with_origin(&at, async {
            let first = publish_build(&ios, &keys, "home", &PublishAsk::default(), 10, Some(&book as &dyn ReleaseBook)).await.unwrap();
            let companion = publish_build(&mac, &keys, "home", &PublishAsk { drop_id: Some("abcde12345".into()), ..PublishAsk::default() }, 20, Some(&book as &dyn ReleaseBook)).await.unwrap();
            let second = publish_build(&next_ios, &keys, "home", &PublishAsk::default(), 30, Some(&book as &dyn ReleaseBook)).await.unwrap();
            (first, companion, second)
        })
        .await;
        assert_eq!(companion["build"].as_str(), Some("macos"));
        assert_ne!(companion["deliverable_id"], first["deliverable_id"], "a deliverable of its own");
        assert_eq!(second["deliverable_id"], first["deliverable_id"]);
        let id = |answer: &Value| -> DeliverableId { serde_json::from_value(answer["deliverable_id"].clone()).unwrap() };
        let iphone = book.find(id(&first)).await.unwrap().unwrap();
        let macos = book.find(id(&companion)).await.unwrap().unwrap();
        assert_eq!(macos.source, pill_proto::DeliverableSource::Provider { provider: "appdrop".into(), external_id: "abcde12345:macos".into(), url: Some("https://appdrop.app/d/abcde12345".into()) });
        assert_eq!((iphone.revision_count, macos.revision_count), (2, 1), "the Mac build never moved the iPhone build's head");
        assert_eq!((iphone.name.as_str(), macos.name.as_str()), ("Demo", "Demo (Mac)"), "the companion's name says which build it is");
        assert_eq!(iphone.head_revision.as_ref().map(|r| r.to_string()), second["revision_id"].as_str().map(str::to_owned));
        let kept = book.kept.lock().unwrap().clone();
        let mac_card: Value = serde_json::from_slice(&kept[1].1).unwrap();
        assert_eq!(kept[1].2, "appdrop-abcde12345-macos-rev-1.json");
        assert_eq!((mac_card["build"].as_str(), mac_card["platform"].as_str(), mac_card["artifact_type"].as_str(), mac_card["share_url"].as_str()), (Some("macos"), Some("macos"), Some("zip"), Some("https://appdrop.app/d/abcde12345")));
        assert_eq!((release_external_id("abcde12345", Some("visionos")), release_external_id("abcde12345", Some("other")), release_external_id("abcde12345", None)), ("abcde12345:visionos".to_owned(), "abcde12345".to_owned(), "abcde12345".to_owned()));
        drop(at_record.record);
        let _ = std::fs::remove_dir_all(&at_record.dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A thread on one outcome files its builds' deliverable under it; an
    /// outcome the record refuses (not there) still registers it, without.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_release_is_filed_under_the_threads_outcome_or_registered_without_one() {
        let at_record = test_record("outcome").await;
        let command: pill_proto::Command = serde_json::from_value(json!({ "name": "outcome.create", "args": { "project": at_record.project, "title": "Ship the beta" } })).unwrap();
        let outcome: OutcomeId = match at_record.record.apply(pill_proto::Envelope::new("release-outcome", at_record.member.clone(), command)).await.unwrap().output {
            Output::Created { row } => OutcomeId::parse(row.id.as_str()).unwrap(),
            other => panic!("{other:?}"),
        };
        let filed = RecordBook { outcome: Some(outcome.clone()), ..RecordBook::new(&at_record.record, Actor::Thread { thread: at_record.thread.clone() }) };
        let snapshot = release_snapshot(&json!({ "drop_id": "abcde12345", "name": "Demo", "version": "1", "revision": 1, "warnings": [] }), None, None, 1);
        let (one, _) = keep_release(&filed, &snapshot).await.unwrap();
        assert_eq!(filed.find(one).await.unwrap().unwrap().outcome, Some(outcome));
        let missing = RecordBook { outcome: Some(OutcomeId::parse("out_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap()), ..RecordBook::new(&at_record.record, Actor::Thread { thread: at_record.thread.clone() }) };
        let other = release_snapshot(&json!({ "drop_id": "fffff00000", "name": "Other", "version": "1", "revision": 1, "warnings": [] }), None, None, 1);
        let (two, _) = keep_release(&missing, &other).await.unwrap();
        let row = missing.find(two).await.unwrap().unwrap();
        assert_eq!((row.outcome, row.name.as_str()), (None, "Other"), "registered without the outcome the record refused");
        drop(at_record.record);
        let _ = std::fs::remove_dir_all(&at_record.dir);
    }

    /// Whether a thread may use AppDrop is read past another integration's
    /// connection or profile that does not read; its own that does not is an
    /// error.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn whether_a_thread_may_publish_is_read_past_another_integrations_rows() {
        use crate::integrations::tests::{Unread, UnreadHub};
        let w = UnreadHub::new("appdrop-past", &[INTEGRATION, "docker"]).await;
        let may = async || allowed(&w.hub.way, &w.thread, CapabilityTier::Standard, true).await.map(|(entry, _)| entry.id);
        assert_eq!(may().await, Ok(INTEGRATION.to_owned()), "the premise");
        for table in [Unread::CONNECTIONS, Unread::PROFILES] {
            assert_eq!(w.spoiled(table, "docker", may()).await, Ok(INTEGRATION.to_owned()), "another's {table}");
            let own = w.spoiled(table, INTEGRATION, may()).await;
            assert!(own.is_err(), "its own {table}: {own:?}");
        }
        w.end().await;
    }

    /// AppDrop given to a thread but not running now is said to be that, and
    /// never asked for; asked for still where what it is given is too low,
    /// and, in the words there were, by a thread given nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn appdrop_given_but_not_running_is_never_asked_for() {
        use crate::integrations::tests::UnreadHub;
        use pill_proto::ProfileAuthState;
        let w = UnreadHub::new("appdrop-held", &[INTEGRATION]).await;
        let outsider = w.outsider().await;
        let may = async |thread: &ThreadId, least: CapabilityTier| allowed(&w.hub.way, thread, least, false).await.map(|_| ());
        let ungiven = "this thread may not use AppDrop: ask the owner for it (`integration_request_access`)";
        assert_eq!((may(&w.thread, CapabilityTier::Standard).await, may(&outsider, CapabilityTier::Standard).await), (Ok(()), Err(ungiven.to_owned())), "the premise");

        let work = w.profile(INTEGRATION).await;
        w.finds("gone", &work, ProfileAuthState::MissingBinary, Some("appdrop: not found")).await;
        let held = |why: &str| {
            for part in ["appdrop is given to this thread but cannot run now", "profile `work`: its program is missing", "Studio", "appdrop: not found", "no access request needed"] {
                assert!(why.contains(part), "{part:?} in {why}");
            }
            assert!(!why.contains("integration_request_access"), "{why}");
        };
        for least in [CapabilityTier::ReadOnly, CapabilityTier::Standard] {
            held(&may(&w.thread, least).await.unwrap_err());
            assert_eq!(may(&outsider, least).await, Err(ungiven.to_owned()), "nothing of it is said");
        }

        // One that only reads runs: it reads, and what would publish is said.
        let reads = w.owner("reads", "integration.profile_add", json!({ "integration_id": INTEGRATION, "name": "Reads", "slug": "reads", "capability_tier": "read_only" })).await;
        w.finds("reads-ok", &reads, ProfileAuthState::Ok, None).await;
        assert_eq!(may(&w.thread, CapabilityTier::ReadOnly).await, Ok(()));
        held(&may(&w.thread, CapabilityTier::Standard).await.unwrap_err());

        // Given no more than reading, publishing is still to be asked for.
        w.owner("lower", "integration.set_access", json!({ "place": { "kind": "project", "project": w.project }, "integration_id": INTEGRATION, "all_profiles": true, "max_capability_tier": "read_only" })).await;
        w.finds("reads-gone", &reads, ProfileAuthState::MissingBinary, None).await;
        let why = may(&w.thread, CapabilityTier::Standard).await.unwrap_err();
        assert!(why.contains("may not publish (`standard`)") && why.contains("integration_request_access"), "{why}");
        w.end().await;
    }
}
