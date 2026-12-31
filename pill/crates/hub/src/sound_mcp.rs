//! pill-router's Sound MCP server (OpenAI's sound generation), as one of
//! the hub's own (`architecture/codex-sound-generation`): given to threads
//! of work while the workspace's pill-router is on, answers and serves it
//! (`PillRouterStatus::sound_now`), wherever they run and whatever their
//! harness; never to a contact's conversation.
//!
//! [`crate::mcp_proxy::McpHub`] says whose it is, holds each call to its
//! turn and stops it; this is what a call comes to:
//!
//! - **Its session is the hub's.** `initialize` and `ping` are answered
//!   here, a notification goes nowhere: pill-router's side keeps no
//!   session. Only `tools/list` and `tools/call` are asked of it, at the
//!   address the owner gave it, with its key where the hub holds one, no
//!   redirect followed, within [`MCP_PROXY_REPLY_MOST`].
//! - **Five tools, no other.** The list is held to [`TOOLS`], and a call of
//!   any other is refused before pill-router hears of it.
//! - **A render is asked for once.** [`RENDERS`] cost money and may have
//!   happened whatever the line says: none is ever sent again. One whose
//!   answer was lost is said as `unknown_outcome`, and so is one whose
//!   server is taken from its thread under it ([`lost_render`]).
//! - **A turn that has it keeps it.** pill-router says it is not available
//!   while no account can take a new render: no new turn is given it
//!   ([`plan_now`]), but one that has it goes on asking for what it
//!   rendered, as through a look that failed ([`plan_held`]).
//! - **A thread's tasks are its own.** `get_audio_result` goes on only for
//!   a task the asking thread's own render named ([`TaskOwners`]).
//! - **A finished sound is kept at once.** pill-router forgets its tasks
//!   as it restarts, so the WAV is fetched the moment an answer names it:
//!   by its path alone ([`file_path_of`]), from the owner's pill-router
//!   alone, streamed to disk, at most [`SOUND_FILE_MOST`]; kept for its
//!   thread and project ([`crate::attachments::keep_fetched_for`]); and
//!   named by its `pill-att://` link everywhere the answer named its
//!   address ([`with_kept_file`]). Once for each task, one call at a time
//!   ([`KeptOnce`]): asked for again, it is the same file.
//! - **A task outlives the hub's restart.** Whose it is, the file it was
//!   kept as and the answer that named it are in `keys.db` too
//!   ([`Keys::sound_task_bind`]), read again as the hub starts; a note that
//!   was missed is made as its thread next asks for the task. A finished
//!   one pill-router no longer keeps is answered from there, while its file
//!   is still its thread's ([`SoundBridge::recall_kept_result`]).
//! - **No address or key goes on.** An answer carries no `_meta`, no web
//!   address and never the key ([`Upstream::hide`]); a failure's words are
//!   the hub's own. The key goes to the address it was given for alone
//!   ([`SoundBridge::key_for`]).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::header::{HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE};
use pill_proto::{mcp_request_id, mcp_rpc_error, AttachmentId, AttachmentMeta, McpServerId, Millis, Thread, ThreadId, ThreadState, Workspace, MCP_ACCESS_DENIED, MCP_HOST_OFFLINE, MCP_PROXY_REPLY_MOST, WORKSPACE_KEY};
use pill_record::{SqliteStore, StoreError};
use serde_json::{json, Map, Value};
use tokio::io::AsyncWriteExt;
use zeroize::Zeroizing;

use crate::access_policy::Audience;
use crate::attachments::{Fetching, Sender, Stores};
use crate::decisions::Https;
use crate::keys::Keys;
use crate::record::Record;
use crate::remote_mcp::{SseReader, ToolPolicy};

/// The tools pill-router's Sound server offers threads: any other it lists
/// is left out, and any other called is refused.
pub const TOOLS: [&str; 5] = ["generate_audio", "extend_audio", GET_RESULT, "list_voices", "get_voice"];
/// The ones that render: never sent twice.
pub const RENDERS: [&str; 2] = ["generate_audio", "extend_audio"];
const GET_RESULT: &str = "get_audio_result";
/// What its server's id is worked out under ([`server_id`]).
pub const SERVER_ID_DOMAIN: &[u8] = b"pill.router.sound.mcp.v1\0";
/// Its names, the first a turn's other servers leave free ([`server_name`]).
pub const SERVER_NAMES: [&str; 2] = ["sound", "pill_sound"];
/// The largest sound kept: what a thread can save into its folder.
pub const SOUND_FILE_MOST: u64 = crate::file_save::SAVE_FILE_MOST;
/// The longest a sound is fetched for (less where its call's time is).
pub const FETCH_WITHIN: Duration = Duration::from_secs(60);
/// Kept back of a call's time once its file is fetched: to read it whole,
/// store it and flush it to disk ([`SOUND_FILE_MOST`] of it on a busy
/// disk), then answer. pill-router answers within 90 s of a call's 120.
const KEEP_MARGIN: Duration = Duration::from_secs(14);
/// Kept back of that, to answer in: a file not stored by then is said so,
/// with its task, before the call's own time runs out.
const ANSWER_MARGIN: Duration = Duration::from_secs(2);
/// How long each of a list's two attempts is waited on: both end within a
/// harness's own wait for a list (30 s).
const LIST_ATTEMPT_WITHIN: Duration = Duration::from_secs(10);
/// The most tasks whose thread is remembered; past it the oldest go.
pub const TASKS_MOST: usize = 4096;
/// The longest answer kept with its task's file: past it the file alone is,
/// and the answer is made again from it ([`kept_result`]).
const SOUND_RESULT_JSON_MOST: usize = 64 * 1024;
/// How long a call waits to note its task in `keys.db`, where a move or a
/// change of the master key holds it: a render is never lost to that.
const NOTE_WITHIN: Duration = Duration::from_secs(1);
/// The longest id of a task that is remembered.
const TASK_ID_MOST: usize = 256;
/// Where pill-router serves a finished sound: one plain segment after it.
const FILES_AT: &str = "/v1/sound/files/";
/// The MCP versions answered as asked for; for any other, [`PROTOCOL`].
const PROTOCOLS: [&str; 4] = ["2024-11-05", "2025-03-26", PROTOCOL, "2025-11-25"];
/// The version pill-router is spoken to in (its results are structured).
const PROTOCOL: &str = "2025-06-18";
/// What a web address in an answer is put as.
const ADDRESS_HIDDEN: &str = "[address removed]";

/// What a caller is told when pill-router's tools could not be listed.
pub const NOT_LISTED: &str = "pill-router's Sound tools could not be listed just now: try again shortly";
/// What a caller is told of a method the server has not.
const NO_METHOD: &str = "the Sound server has no such method";
const MCP_NO_METHOD: i64 = -32601;
const AWAY: &str = "Sound is not available just now: try again shortly";
const LOST: &str = "the render's outcome is not known: it may have happened, so it was not sent again. Ask the user before rendering it again";
/// The same for a task never made, one forgotten and another thread's: it
/// never says which.
const NOT_FOUND: &str = "sound task not found (only tasks started in this thread can be looked up here, or this task is no longer retained)";
const ANOTHER_TASK: &str = "pill-router answered of another sound: ask for this one again with get_audio_result";
const NOT_KEPT: &str = "the sound was made, but its file could not be kept. Ask for it again with get_audio_result";
const TOO_LARGE: &str = "it is too large";
const OVER_MOST: &str = "the sound was made, but its file is over the 64 MiB the hub keeps. Do not ask for it again: it will never fit. A shorter one would; ask the user before rendering it";
const _: () = assert!(SOUND_FILE_MOST == 64 << 20, "OVER_MOST says how large");
/// What each render's description ends with, for a model whose harness gave
/// up on the call and so never read [`LOST`].
const RENDER_NOTE: &str = "If a call is lost or times out, the sound may have been rendered all the same: confirm with the user before rendering it again.";
/// What [`GET_RESULT`]'s description ends with.
const GET_RESULT_NOTE: &str = "Only tasks started in this thread can be looked up here; share a finished clip with other threads using its pill-att:// attachment ID.";
const NO_STORE: &str = "the hub cannot keep a sound's file just now, so nothing was rendered: try again shortly";

/// The Sound server's id: worked out, the same on every start, under a
/// domain of its own, so never an Integration's
/// ([`crate::mcp_proxy::integration_server_id`]) nor, being a hash, one a
/// server added by hand is given.
pub fn server_id() -> McpServerId {
    static ID: OnceLock<McpServerId> = OnceLock::new();
    ID.get_or_init(|| {
        use sha2::{Digest, Sha256};
        crate::mcp_proxy::server_id_of(&Sha256::digest(SERVER_ID_DOMAIN).into())
    })
    .clone()
}

/// The name a turn is given the Sound server under, beside the servers it
/// is given already (`taken`), which keep theirs: `sound`, else
/// `pill_sound`, else that with its id's end. None where all are taken: it
/// is left out, never put over another. Names are alike whatever their
/// case, `-` read as `_` (some harnesses write one for the other).
pub fn server_name(taken: &[&str]) -> Option<String> {
    let plain = |name: &str| name.to_ascii_lowercase().replace('-', "_");
    let taken: Vec<String> = taken.iter().map(|name| plain(name)).collect();
    let last = crate::mcp_proxy::deduped_server_name(SERVER_NAMES[1], &server_id());
    SERVER_NAMES.into_iter().map(str::to_owned).chain([last]).find(|name| !taken.contains(&plain(name)))
}

/// Where the Sound server is called: the owner's pill-router, and its path
/// there. Its address is in no log (`Debug`).
#[derive(Clone, PartialEq, Eq)]
pub struct SoundPlan {
    /// What pill-router's paths go after ([`crate::pill_router::root_of`]).
    root: String,
    path: String,
    has_key: bool,
}

#[cfg(test)]
impl SoundPlan {
    /// One where nothing listens.
    pub(crate) fn nowhere() -> SoundPlan {
        SoundPlan { root: "http://127.0.0.1:9".into(), path: "/v1/mcp/sound".into(), has_key: false }
    }
}

impl std::fmt::Debug for SoundPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SoundPlan").field("path", &self.path).field("has_key", &self.has_key).finish_non_exhaustive()
    }
}

/// The Sound server as a turn of `audience` may be given it: a thread of
/// work's alone, while pill-router is connected and on, answered its last
/// look and has an account to render with. Otherwise none.
pub fn plan_now(store: &SqliteStore, audience: &Audience) -> Result<Option<SoundPlan>, StoreError> {
    plan(store, audience, pill_proto::PillRouterStatus::sound_now)
}

/// The Sound server as a turn of `audience` that was given it may go on
/// calling it: while pill-router is connected and on and last named one,
/// whether or not it can render now. None once an answer names none.
pub fn plan_held(store: &SqliteStore, audience: &Audience) -> Result<Option<SoundPlan>, StoreError> {
    plan(store, audience, pill_proto::PillRouterStatus::sound_held)
}

fn plan(store: &SqliteStore, audience: &Audience, sound: fn(&pill_proto::PillRouterStatus) -> Option<&pill_proto::PillRouterSound>) -> Result<Option<SoundPlan>, StoreError> {
    if !matches!(audience, Audience::Work(_)) {
        return Ok(None);
    }
    let Some(router) = store.find::<Workspace>(WORKSPACE_KEY)?.and_then(|ws| ws.pill_router).filter(|router| router.enabled) else { return Ok(None) };
    Ok(router.status.as_ref().and_then(sound).map(|sound| SoundPlan { root: crate::pill_router::root_of(&router.url).to_owned(), path: sound.mcp.clone(), has_key: router.has_key }))
}

/// The file a task's sound was kept as, once it was. Held by the one call
/// that is keeping it, until it is kept or let go again: so a late store
/// let go never takes the bytes from under the call after it, and a task
/// asked for again is given the file it has.
type KeptOnce = tokio::sync::Mutex<Option<AttachmentId>>;

/// Whose each render's task is: the thread its answer went to, and the
/// file it was kept as. The newest [`TASKS_MOST`], as `keys.db` has them
/// too ([`SoundBridge::new`]).
#[derive(Debug, Default)]
pub struct TaskOwners {
    of: HashMap<String, (ThreadId, Arc<KeptOnce>)>,
    order: VecDeque<String>,
}

impl TaskOwners {
    /// As `keys.db` kept them ([`Keys::sound_tasks_load`]), oldest first.
    fn kept(tasks: Vec<(String, ThreadId, Option<AttachmentId>)>) -> TaskOwners {
        let mut owners = TaskOwners::default();
        for (task, thread, file) in tasks {
            owners.order.push_back(task.clone());
            owners.of.insert(task, (thread, Arc::new(KeptOnce::new(file))));
        }
        owners
    }

    /// Notes `task` as `thread`'s, the newest: whether it is. One that is
    /// another thread's stays theirs.
    pub fn bind(&mut self, task: &str, thread: &ThreadId) -> bool {
        match self.of.get(task) {
            Some((owner, _)) if owner != thread => return false,
            Some(_) => self.order.retain(|held| held != task),
            None => drop(self.of.insert(task.to_owned(), (thread.clone(), Arc::default()))),
        }
        self.order.push_back(task.to_owned());
        while self.order.len() > TASKS_MOST {
            if let Some(oldest) = self.order.pop_front() {
                self.of.remove(&oldest);
            }
        }
        true
    }

    /// Lets `task` go, where it is `thread`'s.
    fn let_go(&mut self, task: &str, thread: &ThreadId) {
        if self.owns(task, thread) {
            self.of.remove(task);
            self.order.retain(|held| held != task);
        }
    }

    pub fn owns(&self, task: &str, thread: &ThreadId) -> bool {
        self.kept_once(task, thread).is_some()
    }

    /// Where the file of `task` is noted, where it is `thread`'s.
    fn kept_once(&self, task: &str, thread: &ThreadId) -> Option<&Arc<KeptOnce>> {
        self.of.get(task).filter(|(owner, _)| owner == thread).map(|(_, kept)| kept)
    }
}

/// The path a finished sound is fetched at, from the address an answer
/// names it by: `/v1/sound/files/<id>` and nothing else, its id one plain
/// segment. Its scheme and host are passed over, never asked; one with a
/// query, a fragment, an escape, `..` or another path is none.
pub fn file_path_of(url: &str) -> Option<String> {
    let path = match url.split_once("://") {
        // Its host ends at the first of these: one with a query or a
        // fragment before any path has no path.
        Some((_, rest)) => &rest[rest.find(['/', '?', '#', '\\'])?..],
        None => url,
    };
    let id = path.strip_prefix(FILES_AT)?;
    let plain = !id.is_empty() && id.len() <= TASK_ID_MOST && id != "." && !id.contains("..") && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    plain.then(|| path.to_owned())
}

/// Every web address in `text` put out of sight, up to the space, quote or
/// bracket that ends it; its slashes and characters escaped as JSON may
/// (`\/`, `\u0026`) are its own. Text that is one address and nothing
/// else goes whole, whatever is in it.
fn without_addresses(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    // Each `http` looked at once, whatever follows it: never the whole rest
    // of the text again for a scheme that is not in it.
    let next = |mut from: usize| loop {
        let at = from + lower[from..].find("http")?;
        from = at + "http".len();
        let rest = &lower[from..];
        let rest = rest.strip_prefix('s').unwrap_or(rest);
        if rest.starts_with("://") || rest.starts_with(":\\/\\/") {
            return Some(at);
        }
    };
    let mut at = next(0)?;
    if lower[..at].trim().is_empty() && !text.trim().contains(char::is_whitespace) {
        return Some(ADDRESS_HIDDEN.to_owned());
    }
    let (mut out, mut from) = (String::with_capacity(text.len()), 0);
    loop {
        out.push_str(&text[from..at]);
        out.push_str(ADDRESS_HIDDEN);
        let ends = |(n, c): &(usize, char)| match c {
            '\\' => !text[at + n + 1..].starts_with(['/', 'u']),
            c => c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']' | '}' | '`'),
        };
        from = text[at..].char_indices().find(ends).map_or(text.len(), |(end, _)| at + end);
        match next(from) {
            Some(found) => at = found,
            None => break,
        }
    }
    out.push_str(&text[from..]);
    Some(out)
}

/// Takes every `_meta` and web address out of what pill-router said, at any
/// depth, an object's keys too (of keys left alike, the one last in the
/// map's own order, by its bytes, stays): in JSON written as text too, read
/// first, so an address is seen whole however it was escaped. Such text is
/// written again, its keys in that order, where anything was taken out of
/// it, or where it says a key twice ([`says_a_key_twice`]): only the last
/// is read, and what the others hold would go on unseen. Any other stays
/// as it was written.
fn plain_result(value: &mut Value) {
    match value {
        Value::String(text) => {
            if text.trim_start().starts_with(['{', '[']) {
                if let Ok(said) = serde_json::from_str::<Value>(text) {
                    let mut plain = said.clone();
                    plain_result(&mut plain);
                    if plain != said || says_a_key_twice(text) {
                        *text = plain.to_string();
                    }
                    return;
                }
            }
            if let Some(hidden) = without_addresses(text) {
                *text = hidden;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(plain_result),
        Value::Object(map) => {
            map.remove("_meta");
            map.values_mut().for_each(plain_result);
            let named: Vec<(String, String)> = map.keys().filter_map(|key| Some((key.clone(), without_addresses(key)?))).collect();
            for (key, plain) in named {
                if let Some(item) = map.remove(&key) {
                    map.insert(plain, item);
                }
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// Whether an object in `text`, JSON, says a key twice, at any depth,
/// however each is escaped.
fn says_a_key_twice(text: &str) -> bool {
    use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
    struct Twice(bool);
    struct Look;
    impl<'de> Deserialize<'de> for Twice {
        fn deserialize<D: Deserializer<'de>>(said: D) -> Result<Twice, D::Error> {
            said.deserialize_any(Look).map(Twice)
        }
    }
    impl<'de> Visitor<'de> for Look {
        type Value = bool;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("JSON")
        }
        fn visit_unit<E>(self) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_bool<E>(self, _: bool) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_i64<E>(self, _: i64) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_u64<E>(self, _: u64) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_f64<E>(self, _: f64) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_str<E>(self, _: &str) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<bool, A::Error> {
            let mut twice = false;
            while let Some(Twice(inside)) = items.next_element()? {
                twice |= inside;
            }
            Ok(twice)
        }
        fn visit_map<A: MapAccess<'de>>(self, mut items: A) -> Result<bool, A::Error> {
            let (mut keys, mut twice) = (HashSet::new(), false);
            while let Some((key, Twice(inside))) = items.next_entry::<String, Twice>()? {
                twice |= inside | !keys.insert(key);
            }
            Ok(twice)
        }
    }
    serde_json::from_str(text).is_ok_and(|Twice(twice)| twice)
}

/// Takes a schema's `$schema` out at any depth: an address no one reads,
/// which put out of sight would leave the schema one no harness takes.
fn without_dialect(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(without_dialect),
        Value::Object(map) => {
            if map.get("$schema").is_some_and(Value::is_string) {
                map.remove("$schema");
            }
            map.values_mut().for_each(without_dialect);
        }
        _ => {}
    }
}

/// What a call answered with, structured: its `structuredContent`, or the
/// same said as JSON in a `text` block.
fn structured_of(result: &Value) -> Option<Map<String, Value>> {
    if let Some(said) = result.get("structuredContent").and_then(Value::as_object) {
        return Some(said.clone());
    }
    result.get("content")?.as_array()?.iter().find_map(json_text)
}

/// Whether an answer of a task says it may still be finished: it is under
/// way, or pill-router lost track of it.
fn may_yet_finish(said: &Map<String, Value>) -> bool {
    said.get("status").and_then(Value::as_str) == Some("pending") || said.get("error").and_then(|error| error.get("code")).and_then(Value::as_str) == Some("unknown_outcome")
}

/// A `text` block that is a JSON object, read.
fn json_text(block: &Value) -> Option<Map<String, Value>> {
    let text = block.get("text").filter(|_| block.get("type").and_then(Value::as_str) == Some("text"))?.as_str()?;
    serde_json::from_str(text).ok()
}

/// A finished call's result with its file named as the hub keeps it, in all
/// three places it was named: the structured content (its `file`'s `url`
/// and `attachment_id`, and how to save it), the same as JSON in its `text`
/// block, and the `resource_link` (its name and type kept). Any other text
/// stays; any other block, which could carry the file or its address
/// again, goes.
pub fn with_kept_file(result: &Value, mut said: Map<String, Value>, attachment: &str) -> Value {
    let uri = format!("pill-att://{attachment}");
    let hint = format!("Use attachment_save(attachment, to) to copy this WAV into your workspace, or link it as [name]({uri}).");
    if let Some(file) = said.get_mut("file").and_then(Value::as_object_mut) {
        file.insert("url".into(), json!(uri));
        file.insert("attachment_id".into(), json!(attachment));
    }
    said.insert("save_hint".into(), json!(hint));
    let mut said = Value::Object(said);
    plain_result(&mut said);

    let blocks = result.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let kind = |block: &Value| block.get("type").and_then(Value::as_str).map(str::to_owned);
    let mut link = blocks.iter().find(|block| kind(block).as_deref() == Some("resource_link")).cloned().unwrap_or_else(|| {
        let of = |key: &str, or: &str| said.pointer(&format!("/file/{key}")).and_then(Value::as_str).unwrap_or(or).to_owned();
        json!({ "type": "resource_link", "name": of("name", "sound.wav"), "mimeType": of("mime_type", "audio/wav") })
    });
    plain_result(&mut link);
    link["uri"] = json!(uri);
    let mut content = vec![json!({ "type": "text", "text": said.to_string() })];
    for block in blocks.iter().filter(|block| kind(block).as_deref() == Some("text") && json_text(block).is_none()) {
        let mut block = block.clone();
        plain_result(&mut block);
        content.push(block);
    }
    content.push(link);
    json!({ "content": content, "structuredContent": said, "isError": false })
}

/// The answer a finished `task` is given from its file alone.
fn kept_result(task: &str, file: &AttachmentMeta) -> Value {
    let mut said = Map::new();
    said.insert("task_id".into(), json!(task));
    said.insert("status".into(), json!("completed"));
    said.insert("file".into(), json!({ "name": file.name, "mime_type": file.mime, "size": file.size }));
    with_kept_file(&json!({}), said, file.id.as_str())
}

/// An answer kept as JSON, where it is a finished one that names `file`.
fn kept_answer(raw: &str, file: &AttachmentId) -> Option<Value> {
    let said: Value = serde_json::from_str(raw).ok()?;
    let names = said.pointer("/structuredContent/file/attachment_id").and_then(Value::as_str) == Some(file.as_str());
    (names && said.get("isError").and_then(Value::as_bool) == Some(false)).then_some(said)
}

/// A tool's own error, as pill-router says one: its code and words, and the
/// task it is of where there is one to ask for again.
fn tool_error(code: &str, message: &str, task: Option<&str>) -> Value {
    let mut said = json!({ "error": { "code": code, "message": message } });
    if let Some(task) = task {
        said["task_id"] = json!(task);
    }
    json!({ "content": [{ "type": "text", "text": said.to_string() }], "structuredContent": said, "isError": true })
}

/// What a render's caller is answered where it is stopped by the hub
/// before pill-router answered: it may have happened. None for a message
/// that is no render.
pub(crate) fn lost_render(message: &Value) -> Option<Value> {
    let id = mcp_request_id(message)?;
    let called = message.get("method").and_then(Value::as_str) == Some("tools/call");
    let tool = message.pointer("/params/name").and_then(Value::as_str).filter(|_| called)?;
    RENDERS.contains(&tool).then(|| json!({ "jsonrpc": "2.0", "id": id, "result": tool_error("unknown_outcome", LOST, None) }))
}

/// When a call's parts must be done by, for it to answer in its time.
#[derive(Clone, Copy, Debug)]
struct Until {
    /// Its answer read, and its file fetched.
    fetched: Instant,
    /// Its file stored.
    kept: Instant,
}

impl Until {
    /// Of a call that must have answered by `deadline`. A call given less
    /// than its usual time keeps back its share of it.
    fn before(deadline: Instant, now: Instant) -> Until {
        let left = deadline.saturating_duration_since(now);
        let back = |margin: Duration, share: u32| deadline.checked_sub(margin.min(left / share)).unwrap_or(now);
        Until { fetched: back(KEEP_MARGIN, 3), kept: back(ANSWER_MARGIN, 10) }
    }
}

fn left_until(at: Instant) -> Duration {
    at.saturating_duration_since(Instant::now())
}

/// Why pill-router gave no answer to a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failed {
    /// It was never reached: nothing was sent.
    NotReached,
    /// It refused the message (a 3xx or 4xx).
    Refused(u16),
    /// Its answer was lost, broken, too large or late, or a 5xx: what it
    /// did is not known.
    Lost,
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failed::NotReached => f.write_str("it could not be reached"),
            Failed::Refused(status) => write!(f, "it answered {status}"),
            Failed::Lost => f.write_str("its answer was lost"),
        }
    }
}

/// The owner's pill-router, to be asked for Sound: made for one message, on
/// a connection of its own, so nothing is ever sent again on another.
struct Upstream {
    client: Https,
    root: String,
    path: String,
    key: Option<Zeroizing<String>>,
}

impl Upstream {
    fn request(&self, method: hyper::Method, path: &str) -> Result<hyper::http::request::Builder, Failed> {
        let mut request = hyper::Request::builder().method(method).uri(format!("{}{path}", self.root));
        if let Some(key) = &self.key {
            let mut value = HeaderValue::from_str(&format!("Bearer {}", key.as_str())).map_err(|_| Failed::NotReached)?;
            value.set_sensitive(true);
            request = request.header(AUTHORIZATION, value);
        }
        Ok(request)
    }

    async fn send(&self, request: hyper::Request<Full<Bytes>>) -> Result<hyper::Response<hyper::body::Incoming>, Failed> {
        let response = self.client.request(request).await.map_err(|err| if err.is_connect() { Failed::NotReached } else { Failed::Lost })?;
        match response.status().as_u16() {
            200..=299 => Ok(response),
            status @ 300..=499 => Err(Failed::Refused(status)),
            _ => Err(Failed::Lost),
        }
    }

    /// One JSON-RPC request, sent once: its answer, said as JSON or on an
    /// event stream, read no further than it.
    async fn post(&self, message: &Value, id: &Value, within: Duration) -> Result<Value, Failed> {
        let request = self
            .request(hyper::Method::POST, &self.path)?
            .header(CONTENT_TYPE, HeaderValue::from_static("application/json"))
            .header(ACCEPT, HeaderValue::from_static("application/json, text/event-stream"))
            .header("mcp-protocol-version", HeaderValue::from_static(PROTOCOL))
            .body(Full::new(Bytes::from(message.to_string())))
            .map_err(|_| Failed::NotReached)?;
        let answered = async {
            let response = self.send(request).await?;
            let stream = response.headers().get(CONTENT_TYPE).and_then(|kind| kind.to_str().ok()).is_some_and(|kind| kind.trim_start().to_ascii_lowercase().starts_with("text/event-stream"));
            let mut body = response.into_body();
            let (mut events, mut whole, mut read) = (SseReader::new(MCP_PROXY_REPLY_MOST), Vec::new(), 0usize);
            while let Some(frame) = body.frame().await {
                let Ok(data) = frame.map_err(|_| Failed::Lost)?.into_data() else { continue };
                read = read.saturating_add(data.len());
                if read > MCP_PROXY_REPLY_MOST {
                    return Err(Failed::Lost);
                }
                if !stream {
                    whole.extend_from_slice(&data);
                } else if let Some(answer) = events.push(&data).iter().find_map(|event| answer_to(event.as_bytes(), id)) {
                    return Ok(answer);
                }
            }
            let last = if stream { events.finish().iter().find_map(|event| answer_to(event.as_bytes(), id)) } else { answer_to(&whole, id) };
            last.ok_or(Failed::Lost)
        };
        tokio::time::timeout(within, answered).await.unwrap_or(Err(Failed::Lost))
    }

    /// The file at `path`, streamed to where the hub keeps files from,
    /// whole: a WAV of at most `most` bytes, or why not in fixed words.
    async fn fetch(&self, path: &str, stores: &Stores, most: u64) -> Result<Fetching, &'static str> {
        const BROKE_OFF: &str = "it could not be fetched";
        const NOT_WRITTEN: &str = "it could not be written";
        let request = self.request(hyper::Method::GET, path).and_then(|request| request.body(Full::default()).map_err(|_| Failed::NotReached)).map_err(|_| BROKE_OFF)?;
        let response = self.send(request).await.map_err(|_| BROKE_OFF)?;
        let says = response.headers().get(CONTENT_LENGTH).and_then(|size| size.to_str().ok()).and_then(|size| size.trim().parse::<u64>().ok());
        if says.is_some_and(|size| size > most) {
            return Err(TOO_LARGE);
        }
        let stores = stores.clone();
        let fetching = tokio::task::spawn_blocking(move || Fetching::start(&stores)).await.map_err(|_| NOT_WRITTEN)?.map_err(|_| NOT_WRITTEN)?;
        let mut file = tokio::fs::File::from_std(fetching.writer().map_err(|_| NOT_WRITTEN)?);
        let (mut body, mut size, mut head) = (response.into_body(), 0u64, Vec::with_capacity(12));
        while let Some(frame) = body.frame().await {
            let Ok(data) = frame.map_err(|_| BROKE_OFF)?.into_data() else { continue };
            size = size.saturating_add(data.len() as u64);
            if size > most {
                return Err(TOO_LARGE);
            }
            head.extend_from_slice(&data[..data.len().min(12 - head.len())]);
            file.write_all(&data).await.map_err(|_| NOT_WRITTEN)?;
        }
        file.flush().await.map_err(|_| NOT_WRITTEN)?;
        if head.len() < 12 || !head.starts_with(b"RIFF") || &head[8..] != b"WAVE" {
            return Err("it is not a WAV");
        }
        Ok(fetching)
    }

    /// Puts the key and pill-router's address out of sight in what it said.
    fn hide(&self, value: &mut Value) {
        let host = self.root.split_once("://").map_or("", |(_, rest)| rest.split('/').next().unwrap_or_default());
        let mut hidden = vec![self.root.clone()];
        hidden.extend(self.key.as_ref().map(|key| key.to_string()));
        // A bare word is no address told apart from any other.
        hidden.extend(host.contains(['.', ':']).then(|| host.to_owned()));
        crate::remote_mcp::scrub_secrets(value, &hidden);
    }
}

/// The JSON-RPC answer to `id` in what pill-router said, if it is there.
fn answer_to(said: &[u8], id: &Value) -> Option<Value> {
    let answers = |one: &Value| one.get("id") == Some(id) && one.get("method").is_none() && (one.get("result").is_some() || one.get("error").is_some());
    match serde_json::from_slice(said).ok()? {
        Value::Array(items) => items.into_iter().find(answers),
        one => Some(one).filter(answers),
    }
}

/// A file just kept, let go again unless its answer is given: a call
/// stopped as its file is kept leaves none that nothing names.
struct JustKept {
    stores: Stores,
    meta: Option<AttachmentMeta>,
    /// Its task's, held until it is given or (a field goes after `drop`)
    /// let go again.
    once: Option<tokio::sync::OwnedMutexGuard<Option<AttachmentId>>>,
}

impl JustKept {
    /// Its answer is given: noted as its task's file.
    fn given(mut self) -> Option<AttachmentMeta> {
        let meta = self.meta.take()?;
        if let Some(once) = &mut self.once {
            **once = Some(meta.id.clone());
        }
        Some(meta)
    }
}

impl Drop for JustKept {
    fn drop(&mut self) {
        if let Some(meta) = self.meta.take() {
            crate::attachments::forget(&self.stores.uploads, &meta.id);
        }
    }
}

/// A file kept before, while it is there and still `row`'s thread's to send.
async fn still_kept(stores: &Stores, id: AttachmentId, row: &Thread) -> Option<AttachmentMeta> {
    let (uploads, sender) = (stores.uploads.clone(), Sender::Work(row.project.clone()));
    let there = tokio::task::spawn_blocking(move || crate::attachments::recall(&uploads, &id).filter(|_| crate::attachments::may_send(&uploads, &id, &sender))).await;
    there.ok().flatten()
}

/// The hub's side of the Sound server: what [`crate::mcp_proxy::McpHub`]
/// hands each admitted message to.
pub struct SoundBridge {
    record: Record,
    keys: Arc<Keys>,
    stores: OnceLock<Stores>,
    owners: Mutex<TaskOwners>,
    /// How much longer each file takes to store than it does.
    #[cfg(test)]
    slow_store: Duration,
}

impl SoundBridge {
    /// With the tasks `keys` kept from before the hub started; none of them
    /// where they cannot be read, which stops nothing else.
    pub fn new(record: Record, keys: Arc<Keys>) -> SoundBridge {
        let tasks = keys.sound_tasks_load(TASKS_MOST).unwrap_or_else(|why| {
            eprintln!("pill-hub: whose each Sound task is could not be read: {why}");
            Vec::new()
        });
        SoundBridge {
            record,
            keys,
            stores: OnceLock::new(),
            owners: Mutex::new(TaskOwners::kept(tasks)),
            #[cfg(test)]
            slow_store: Duration::ZERO,
        }
    }

    /// Where sounds are kept. The first one set stays; until then nothing
    /// is rendered.
    pub fn set_stores(&self, stores: Stores) {
        let _ = self.stores.set(stores);
    }

    fn owners(&self) -> std::sync::MutexGuard<'_, TaskOwners> {
        self.owners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Writes what a call notes of its task to `keys.db`. The call goes on
    /// without it where it cannot be written now: none.
    async fn note<T>(&self, work: impl FnOnce(&Keys) -> Result<T, String>) -> Option<T> {
        let noted = tokio::time::timeout(NOTE_WITHIN, self.keys.write(work)).await.unwrap_or_else(|_| Err("it took too long".to_owned()));
        noted.inspect_err(|why| eprintln!("pill-hub: a Sound task was not noted: {why}")).ok()
    }

    /// pill-router as `plan` says; none where its key is no longer held or
    /// is another address's now ([`SoundBridge::key_for`]), or no client can
    /// be made.
    async fn upstream(&self, plan: &SoundPlan) -> Option<Upstream> {
        let key = if plan.has_key { Some(self.key_for(plan).await?) } else { None };
        let client = crate::pill_router::client().ok()?;
        Some(Upstream { client, root: plan.root.clone(), path: plan.path.clone(), key })
    }

    /// The key kept for pill-router at `plan`'s address: read with the
    /// address the record has now ([`crate::pill_router::connected`]). None where pill-router was switched
    /// off or has moved since `plan` was made: its key is never sent to
    /// where it was.
    async fn key_for(&self, plan: &SoundPlan) -> Option<Zeroizing<String>> {
        let now = crate::pill_router::connected(&self.record, &self.keys).await.ok()??;
        if !now.router.enabled || crate::pill_router::root_of(&now.router.url) != plan.root {
            return None;
        }
        now.key.map(|(key, _)| key)
    }

    /// The answer to one message of `thread`'s harness, before `deadline`;
    /// none for a notification or a response, which goes nowhere.
    pub async fn answer(&self, thread: &ThreadId, plan: &SoundPlan, message: &Value, deadline: Instant, now: Millis) -> Option<Value> {
        let id = mcp_request_id(message)?;
        let result = |result: Value| json!({ "jsonrpc": "2.0", "id": id, "result": result });
        Some(match message.get("method").and_then(Value::as_str) {
            Some("initialize") => {
                let asked = message.pointer("/params/protocolVersion").and_then(Value::as_str);
                let version = PROTOCOLS.into_iter().find(|known| asked == Some(*known)).unwrap_or(PROTOCOL);
                result(json!({ "protocolVersion": version, "capabilities": { "tools": {} }, "serverInfo": { "name": "pill-sound", "version": env!("CARGO_PKG_VERSION") } }))
            }
            Some("ping") => result(json!({})),
            Some("tools/list") => match self.list(plan, message, id).await {
                Some(tools) => result(tools),
                None => mcp_rpc_error(Some(id), MCP_HOST_OFFLINE, NOT_LISTED),
            },
            Some("tools/call") => {
                let tool = message.pointer("/params/name").and_then(Value::as_str).and_then(|name| TOOLS.into_iter().find(|tool| *tool == name));
                match tool {
                    Some(tool) => self.call(thread, plan, tool, message, id, deadline, now).await,
                    None => mcp_rpc_error(Some(id), MCP_ACCESS_DENIED, crate::mcp_proxy::TOOL_REFUSED),
                }
            }
            _ => mcp_rpc_error(Some(id), MCP_NO_METHOD, NO_METHOD),
        })
    }

    /// pill-router's tools, held to [`TOOLS`], with no `_meta` or web
    /// address at any depth, each render's description ending with
    /// [`RENDER_NOTE`] and [`GET_RESULT`]'s with [`GET_RESULT_NOTE`]. A list
    /// changes nothing, so it alone is asked for once more where the first
    /// got no answer.
    async fn list(&self, plan: &SoundPlan, message: &Value, id: &Value) -> Option<Value> {
        let mut params = Map::new();
        if let Some(cursor) = message.pointer("/params/cursor").filter(|cursor| cursor.is_string()) {
            params.insert("cursor".into(), cursor.clone());
        }
        let ask = json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list", "params": params });
        let upstream = self.upstream(plan).await?;
        let mut answered = upstream.post(&ask, id, LIST_ATTEMPT_WITHIN).await;
        if matches!(answered, Err(Failed::NotReached | Failed::Lost)) {
            answered = upstream.post(&ask, id, LIST_ATTEMPT_WITHIN).await;
        }
        let answer = answered.inspect_err(|why| eprintln!("pill-hub: pill-router's Sound tools were not listed: {why}")).ok()?;
        let mut listed = crate::remote_mcp::tools_for_model(answer.get("result")?, &ToolPolicy::standard()).ok()?;
        let tools = listed["tools"].as_array_mut()?;
        tools.retain(|tool| tool.get("name").and_then(Value::as_str).is_some_and(|name| TOOLS.contains(&name)));
        for tool in tools.iter_mut() {
            let note = match tool.get("name").and_then(Value::as_str) {
                Some(GET_RESULT) => GET_RESULT_NOTE,
                Some(name) if RENDERS.contains(&name) => RENDER_NOTE,
                _ => continue,
            };
            let said = tool.get("description").and_then(Value::as_str).unwrap_or_default().trim_end();
            tool["description"] = json!(format!("{said} {note}").trim_start());
        }
        without_dialect(&mut listed);
        plain_result(&mut listed);
        upstream.hide(&mut listed);
        Some(listed)
    }

    /// One call of `tool` ([`TOOLS`]), sent to pill-router once at most.
    #[allow(clippy::too_many_arguments)]
    async fn call(&self, thread: &ThreadId, plan: &SoundPlan, tool: &'static str, message: &Value, id: &Value, deadline: Instant, now: Millis) -> Value {
        let result = |result: Value| json!({ "jsonrpc": "2.0", "id": id, "result": result });
        let render = RENDERS.contains(&tool);
        let arguments = message.pointer("/params/arguments").filter(|given| !given.is_null()).cloned().unwrap_or_else(|| json!({}));
        // The task asked for, its thread's own: what its answer is of,
        // whatever that says.
        let asked = arguments.get("task_id").and_then(Value::as_str).filter(|_| tool == GET_RESULT).map(str::to_owned);
        if tool == GET_RESULT && !asked.as_deref().is_some_and(|task| self.owners().owns(task, thread)) {
            return result(tool_error("not_found", NOT_FOUND, None));
        }
        if render && self.stores.get().is_none() {
            return result(tool_error("unavailable", NO_STORE, None));
        }
        let Some(upstream) = self.upstream(plan).await else { return result(tool_error("unavailable", AWAY, None)) };
        // The tool and its arguments alone: nothing else the harness put
        // beside them (`_meta`) leaves the hub.
        let ask = json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": tool, "arguments": arguments } });
        let until = Until::before(deadline, Instant::now());
        let mut answer = match upstream.post(&ask, id, left_until(until.fetched)).await {
            Ok(answer) => answer,
            Err(why) => {
                eprintln!("pill-hub: pill-router's Sound tool {tool} gave no answer: {why}");
                return result(match why {
                    Failed::Lost if render => tool_error("unknown_outcome", LOST, None),
                    _ => tool_error("unavailable", AWAY, None),
                });
            }
        };
        let Some(said) = answer.get("result").filter(|said| said.is_object()) else {
            // A JSON-RPC error, or no result a tool gives.
            plain_result(&mut answer);
            upstream.hide(&mut answer);
            return answer;
        };
        let failed = said.get("isError").and_then(Value::as_bool) == Some(true);
        let mut out = said.clone();
        let mut finished = None;
        if let Some(structured) = structured_of(said) {
            let named = structured.get("task_id").filter(|task| !task.is_null());
            if let Some(asked) = asked.as_deref().filter(|asked| named.is_some_and(|named| named != asked)) {
                eprintln!("pill-hub: pill-router's Sound tool {tool} answered of another task than thread {thread} asked for");
                return result(tool_error("unavailable", ANOTHER_TASK, Some(asked)));
            }
            let named = named.and_then(Value::as_str).filter(|task| !task.is_empty() && task.len() <= TASK_ID_MOST);
            let task = asked.or_else(|| named.map(str::to_owned));
            if let Some(task) = task.as_deref().filter(|_| render || tool == GET_RESULT && may_yet_finish(&structured)) {
                // A render's, whatever became of it: pill-router names the
                // task of one it lost track of, which may yet be finished.
                // And before its file is fetched: one that could not be
                // kept can be asked for again, after a restart too. Noted
                // again as it is asked for until it is finished, where that
                // was missed before.
                let its = self.owners().bind(task, thread);
                if its && self.note(|keys| keys.sound_task_bind(task, thread, TASKS_MOST, now)).await == Some(false) {
                    // Another thread's from before what is in memory.
                    self.owners().let_go(task, thread);
                }
            }
            if let Some(task) = task.as_deref().filter(|_| failed && tool == GET_RESULT) {
                // pill-router keeps a sound for a day, and none as it
                // restarts: what the hub kept of it is given still.
                if structured.get("error").and_then(|error| error.get("code")).and_then(Value::as_str) == Some("not_found") {
                    if let Some(kept) = self.recall_kept_result(thread, task, &upstream).await {
                        return result(kept);
                    }
                }
            }
            if !failed && (render || tool == GET_RESULT) && structured.get("status").and_then(Value::as_str) == Some("completed") {
                match self.keep(&upstream, thread, task.as_deref(), &structured, until, now).await {
                    Ok(kept) => {
                        out = with_kept_file(said, structured, kept.id.as_str());
                        finished = task.map(|task| (task, kept.id));
                    }
                    Err(why) => {
                        eprintln!("pill-hub: a sound made for thread {thread} was not kept: {why}");
                        if why == TOO_LARGE {
                            return result(tool_error("unavailable", OVER_MOST, None));
                        }
                        return result(tool_error("unavailable", &format!("{NOT_KEPT} ({why})"), task.as_deref()));
                    }
                }
            }
        }
        plain_result(&mut out);
        upstream.hide(&mut out);
        if let Some((task, file)) = finished.filter(|(task, _)| self.owners().owns(task, thread)) {
            // As it is given, with no address or key in it.
            let said = Some(out.to_string()).filter(|said| said.len() <= SOUND_RESULT_JSON_MOST);
            // Noted as its thread's too, where that was missed before.
            if self.note(|keys| keys.sound_task_mark_kept(&task, thread, &file, said.as_deref(), TASKS_MOST, now)).await == Some(false) {
                self.owners().let_go(&task, thread);
            }
        }
        result(out)
    }

    /// The answer a finished `task` of `thread`'s was given, for one
    /// pill-router no longer has: none where it never finished, or its file
    /// is gone or no longer its thread's to send.
    async fn recall_kept_result(&self, thread: &ThreadId, task: &str, upstream: &Upstream) -> Option<Value> {
        let kept = self.keys.sound_task_kept(task, thread).inspect_err(|why| eprintln!("pill-hub: a finished Sound task could not be read: {why}"));
        let (id, said) = kept.ok()??;
        let row = self.keeps_files(thread).await?;
        let file = still_kept(self.stores.get()?, id, &row).await?;
        let mut out = said.and_then(|said| kept_answer(&said, &file.id)).unwrap_or_else(|| kept_result(task, &file));
        plain_result(&mut out);
        upstream.hide(&mut out);
        Some(out)
    }

    /// `thread` as the record has it now, while it may keep files: none for
    /// one gone, archived or a contact's.
    async fn keeps_files(&self, thread: &ThreadId) -> Option<Thread> {
        let of = thread.clone();
        let row = self.record.read(move |store| store.find::<Thread>(of.as_str())).await.ok().flatten();
        row.filter(|row| row.state != ThreadState::Archived && !row.contact_conversation())
    }

    /// The file a finished call names, fetched and kept for `thread`, or
    /// the one `task` was kept as already, while it is there and still its
    /// thread's to send: why not, in fixed words that name no address.
    async fn keep(&self, upstream: &Upstream, thread: &ThreadId, task: Option<&str>, said: &Map<String, Value>, until: Until, now: Millis) -> Result<AttachmentMeta, &'static str> {
        const NOT_STORED: &str = "it could not be stored";
        let file = said.get("file").and_then(Value::as_object).ok_or("no file was named")?;
        let path = file.get("url").and_then(Value::as_str).and_then(file_path_of).ok_or("its address is not one of pill-router's files")?;
        let stores = self.stores.get().ok_or(NOT_STORED)?.clone();
        // One call at a time for a task: the one before is waited for, a
        // store it gave up on too.
        let once = task.and_then(|task| self.owners().kept_once(task, thread).cloned());
        let once = match once {
            Some(once) => Some(tokio::time::timeout(left_until(until.kept), once.lock_owned()).await.map_err(|_| "it is still being stored")?),
            None => None,
        };
        let row = self.keeps_files(thread).await.ok_or("its thread keeps no files")?;
        if let Some(id) = once.as_ref().and_then(|once| (**once).clone()) {
            if let Some(kept) = still_kept(&stores, id, &row).await {
                return Ok(kept);
            }
        }
        let within = FETCH_WITHIN.min(left_until(until.fetched));
        let fetched = tokio::time::timeout(within, upstream.fetch(&path, &stores, SOUND_FILE_MOST)).await.map_err(|_| "it took too long to fetch")??;
        let text = |key: &str| file.get(key).and_then(Value::as_str).map(str::to_owned);
        let (name, mime, thread) = (text("name"), text("mime_type"), thread.clone());
        #[cfg(test)]
        let slow_store = self.slow_store;
        let kept = tokio::task::spawn_blocking(move || {
            #[cfg(test)]
            std::thread::sleep(slow_store);
            crate::attachments::keep_fetched_for(&stores, &fetched, name.as_deref(), mime.as_deref(), &thread, row.project.as_ref(), now, SOUND_FILE_MOST).map(|meta| JustKept { stores, meta: Some(meta), once })
        });
        // Not waited for past its time: stored after it, it is let go again
        // ([`JustKept`]), and its task can be asked for once more.
        let kept = tokio::time::timeout(left_until(until.kept), kept).await.map_err(|_| "it took too long to store")?;
        kept.ok().and_then(Result::ok).and_then(JustKept::given).ok_or(NOT_STORED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only the path of one of pill-router's files, whoever's address it
    /// is given with.
    #[test]
    fn a_files_path_is_one_plain_segment_and_its_host_is_passed_over() {
        for ok in ["https://router.example/v1/sound/files/snd_1.a-b", "http://169.254.169.254/v1/sound/files/snd_1.a-b", "https://user:pw@evil.example:99/v1/sound/files/snd_1.a-b", "/v1/sound/files/snd_1.a-b"] {
            assert_eq!(file_path_of(ok).as_deref(), Some("/v1/sound/files/snd_1.a-b"), "{ok}");
        }
        for bad in [
            "",
            "snd_1",
            "https://router.example",
            "/v1/sound/files/",
            "/v1/sound/files/.",
            "/v1/sound/files/..",
            "/v1/sound/files/a..b",
            "/v1/sound/files/../../admin",
            "/v1/sound/files/a/b",
            "/v1/sound/files//a",
            "/v1/sound/files/a/",
            "/v1/sound/files/a?token=1",
            "/v1/sound/files/a#b",
            "/v1/sound/files/%2e%2e",
            "/v1/sound/files/a b",
            "/v1/sound/files/a\n",
            "/v1/sound/files/a\\b",
            "/v1/sound/files/é",
            "https://router.example/x/v1/sound/files/a",
            "https://router.example?/v1/sound/files/a",
            "https://router.example#/v1/sound/files/a",
            "https://router.example\\/v1/sound/files/a",
            "file:///etc/passwd",
            "//evil.example/v1/sound/files/a",
        ] {
            assert_eq!(file_path_of(bad), None, "{bad:?}");
        }
        assert_eq!(file_path_of(&format!("/v1/sound/files/{}", "a".repeat(TASK_ID_MOST + 1))), None);
    }

    #[test]
    fn addresses_and_meta_are_taken_out_and_json_stays_json() {
        assert_eq!(without_addresses("no address: pill-att://att_1"), None);
        assert_eq!(without_addresses("see HTTPS://a.example/x?y=1 and (http://b/c) é").as_deref(), Some("see [address removed] and ([address removed]) é"));
        for alone in ["https://", " https://a.example/x\"y?sig=1\n", "https://a.example/(x)[y]'z`?sig=1", "https://a.example/x\\y?sig=1"] {
            assert_eq!(without_addresses(alone).as_deref(), Some(ADDRESS_HIDDEN), "{alone:?}");
        }
        // Escaped as JSON may, in text that is not JSON on its own.
        assert_eq!(without_addresses(r#"got {"u":"https:\/\/a.example\/x?a=1\u0026sig=2","n":1} back"#).as_deref(), Some(r#"got {"u":"[address removed]","n":1} back"#));
        let inner = json!({ "url": "https://a.example/x\"y?sig=1", "n": 1, "_meta": 2, "deep": json!({ "u": "http://b.example/z" }).to_string() }).to_string();
        let mut result = json!({ "_meta": { "t": 1 }, "content": [{ "type": "text", "text": inner, "_meta": {} }], "structuredContent": { "_meta": 1, "voices": [{ "sample": "http://10.0.0.1/a" }] } });
        plain_result(&mut result);
        assert!(!result.to_string().contains("_meta") && !result.to_string().contains("http"), "{result}");
        assert_eq!(result["structuredContent"]["voices"][0]["sample"], ADDRESS_HIDDEN);
        let read: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(read, json!({ "url": ADDRESS_HIDDEN, "n": 1, "deep": json!({ "u": ADDRESS_HIDDEN }).to_string() }), "nothing of an address is left after its escapes");
        // Every escape JSON has for an address's own characters.
        let mut escaped = json!(r#"{"u":"https:\/\/a.example\/x?a=1\u0026sig=2","v":"\u0068ttps://c.example/s"}"#);
        plain_result(&mut escaped);
        assert_eq!(serde_json::from_str::<Value>(escaped.as_str().unwrap()).unwrap(), json!({ "u": ADDRESS_HIDDEN, "v": ADDRESS_HIDDEN }));
        // Text with nothing to take out is left as it was written.
        let mut same = json!("{ \"a\":  1 }");
        plain_result(&mut same);
        assert_eq!(same, "{ \"a\":  1 }");
        // `http` alone, or before another word, is no address; one right
        // after it is.
        assert_eq!(without_addresses("http https http:/x httpd https:\\/x"), None);
        assert_eq!(without_addresses("an httphttps://a.example/x b").as_deref(), Some("an http[address removed] b"));
    }

    /// An address in a key, or under a key said twice, goes as one in a
    /// value does: in an object, and in JSON written as text, which stays
    /// JSON.
    #[test]
    fn addresses_in_keys_and_under_keys_said_twice_are_taken_out() {
        let mut keyed = json!({ "https://a.example/x?sig=1": 1, "see http://b.example/y": { "HTTPS://c.example": 2 }, "plain": 3 });
        plain_result(&mut keyed);
        assert_eq!(keyed, json!({ "[address removed]": 1, "see [address removed]": { "[address removed]": 2 }, "plain": 3 }));
        for (text, left) in [
            (r#"{"https://a.example/x\"y?sig=1":1,"n":2}"#, json!({ "[address removed]": 1, "n": 2 })),
            (r#"{"\u0068ttps:\/\/a.example\/x":1}"#, json!({ "[address removed]": 1 })),
            (r#"{"u":"https://a.example/x\"y?sig=1","u":"none"}"#, json!({ "u": "none" })),
            (r#"[{"u":{"v":"https:\/\/a.example\/x?sig=1"},"u":2}]"#, json!([{ "u": 2 }])),
            // However it is escaped there, in JSON in JSON, or a `_meta`.
            (r#"{"u":"\u0068ttp://a.example/x?sig=1","u":"none"}"#, json!({ "u": "none" })),
            (r#"{"u":"http\u003a//a.example/x?sig=1","u":"none"}"#, json!({ "u": "none" })),
            (r#"{"u":"https:\u002f\u002fa.example/x?sig=1","u":"none"}"#, json!({ "u": "none" })),
            (r#"{"a":"{\"u\":\"https:\\/\\/a.example\\/x?sig=1\"}","a":"ok"}"#, json!({ "a": "ok" })),
            (r#"{"a":{"_meta":{"sig":"x"}},"a":1}"#, json!({ "a": 1 })),
            (r#"{"\u0061":"http\u003a//a.example/x?sig=1","a":1}"#, json!({ "a": 1 })),
            (r#"{"in":"{\"a\":{\"_meta\":{\"sig\":1}},\"a\":1}"}"#, json!({ "in": "{\"a\":1}" })),
        ] {
            let mut said = json!(text);
            plain_result(&mut said);
            let said = said.as_str().unwrap();
            assert_eq!(serde_json::from_str::<Value>(said).unwrap(), left, "{text}");
            assert!(!said.contains("example") && !said.contains("sig"), "{said}");
        }
        // With nothing to take out and each key once in its object, it is
        // left as it was written.
        for clean in [r#"{ "b": [1, -2, 0.5, null, true],  "a": { "b": "\u0068i" } }"#, r#"[ {"a":1}, {"a":2} ]"#] {
            let mut same = json!(clean);
            plain_result(&mut same);
            assert_eq!(same, clean);
        }
    }

    /// Text full of addresses, or of what only begins like one, is read
    /// through once: were it read to its end again for each, a few MiB
    /// would take minutes.
    #[test]
    fn text_full_of_addresses_is_read_through_once() {
        const TIMES: usize = 200_000;
        let began = Instant::now();
        assert_eq!(without_addresses(&"http://a.example/x ".repeat(TIMES)).unwrap(), format!("{ADDRESS_HIDDEN} ").repeat(TIMES));
        assert_eq!(without_addresses(&"https:/ http ".repeat(TIMES)), None);
        assert!(began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());
    }

    /// All three places name the kept file, and nothing else of the answer
    /// can name its address again.
    #[test]
    fn a_kept_file_is_named_in_all_three_places() {
        let url = "https://router.example/v1/sound/files/f1";
        let said = json!({ "task_id": "snd_1", "status": "completed", "seconds": 1.0, "file": { "url": url, "name": "rain.wav", "mime_type": "audio/wav", "size": 48 } });
        let result = json!({
            "content": [
                { "type": "text", "text": said.to_string() },
                { "type": "text", "text": format!("Ready at {url}") },
                { "type": "resource", "resource": { "uri": url, "blob": "AAAA" } },
                { "type": "resource_link", "uri": url, "name": "rain.wav", "mimeType": "audio/wav", "_meta": { "x": 1 } },
            ],
            "structuredContent": said,
        });
        let kept = with_kept_file(&result, structured_of(&result).unwrap(), "att_1");
        let structured = &kept["structuredContent"];
        assert_eq!((structured["file"]["url"].as_str(), structured["file"]["attachment_id"].as_str()), (Some("pill-att://att_1"), Some("att_1")));
        assert_eq!((structured["task_id"].as_str(), structured["file"]["size"].as_u64()), (Some("snd_1"), Some(48)));
        assert_eq!(structured["save_hint"], "Use attachment_save(attachment, to) to copy this WAV into your workspace, or link it as [name](pill-att://att_1).");
        let content = kept["content"].as_array().unwrap();
        assert_eq!(&serde_json::from_str::<Value>(content[0]["text"].as_str().unwrap()).unwrap(), structured);
        assert_eq!(content[1]["text"], "Ready at [address removed]");
        assert_eq!(content[2], json!({ "type": "resource_link", "uri": "pill-att://att_1", "name": "rain.wav", "mimeType": "audio/wav" }));
        assert_eq!(content.len(), 3);
        assert!(!kept.to_string().contains("router.example"), "{kept}");
        // Said as text alone, with no link: read from it, and both made.
        let bare = json!({ "content": [{ "type": "text", "text": said.to_string() }] });
        let kept = with_kept_file(&bare, structured_of(&bare).unwrap(), "att_2");
        assert_eq!(kept["content"][1], json!({ "type": "resource_link", "uri": "pill-att://att_2", "name": "rain.wav", "mimeType": "audio/wav" }));
        assert_eq!(kept["structuredContent"]["file"]["url"], "pill-att://att_2");
    }

    #[test]
    fn the_server_has_an_id_of_its_own_and_never_takes_anothers_name() {
        let id = server_id();
        assert_eq!(id, server_id());
        for other in ["sound", "pill-router", ""] {
            assert_ne!(id, crate::mcp_proxy::integration_server_id(other, ""));
        }
        assert_eq!(server_name(&["docs"]).as_deref(), Some("sound"));
        assert_eq!(server_name(&["Sound"]).as_deref(), Some("pill_sound"));
        let last = server_name(&["sound", "pill-sound"]).unwrap();
        assert!(last.starts_with("pill_sound_") && last.len() <= crate::mcp_proxy::INTEGRATION_SERVER_NAME_MOST, "{last}");
        assert_eq!(server_name(&["sound", "pill_sound", &last]), None, "left out, never put over another");
        // Every tool's composed name fits what a provider takes.
        for tool in TOOLS {
            assert!(tool.len() <= crate::mcp_proxy::tool_name_most(&last), "{tool}");
        }
        assert!(RENDERS.iter().all(|render| TOOLS.contains(render)));
    }

    #[test]
    fn a_task_is_its_own_threads_and_the_oldest_are_forgotten() {
        let (a, b): (ThreadId, ThreadId) = ("thr_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), "thr_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap());
        let mut owners = TaskOwners::default();
        owners.bind("t-0", &a);
        owners.bind("t-1", &a);
        assert!(owners.owns("t-0", &a) && !owners.owns("t-0", &b) && !owners.owns("t-9", &a));
        // Never another's: it stays whose it was.
        owners.bind("t-0", &b);
        assert!(owners.owns("t-0", &a) && !owners.owns("t-0", &b));
        // Named again, it is the newest, and still has its file.
        *owners.kept_once("t-0", &a).unwrap().try_lock().unwrap() = Some("att_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap());
        owners.bind("t-0", &a);
        assert!(owners.kept_once("t-0", &a).unwrap().try_lock().unwrap().is_some() && owners.kept_once("t-0", &b).is_none());
        for n in 2..=TASKS_MOST {
            owners.bind(&format!("t-{n}"), &b);
        }
        assert!(!owners.owns("t-1", &a) && owners.owns("t-0", &a));
        assert_eq!((owners.of.len(), owners.order.len()), (TASKS_MOST, TASKS_MOST));
    }

    /// Tasks kept from before are their threads' in the same order, each
    /// with its file; one let go is let go by its own thread alone.
    #[test]
    fn tasks_kept_from_before_are_as_they_were() {
        let (a, b): (ThreadId, ThreadId) = ("thr_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap(), "thr_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap());
        let file: AttachmentId = "att_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
        let mut owners = TaskOwners::kept(vec![("t-0".into(), a.clone(), Some(file.clone())), ("t-1".into(), b.clone(), None)]);
        assert_eq!(*owners.kept_once("t-0", &a).unwrap().try_lock().unwrap(), Some(file));
        assert_eq!(*owners.kept_once("t-1", &b).unwrap().try_lock().unwrap(), None);
        assert_eq!((owners.bind("t-1", &a), owners.bind("t-0", &a)), (false, true));
        assert_eq!(owners.order, ["t-1", "t-0"]);
        owners.let_go("t-0", &b);
        assert!(owners.owns("t-0", &a));
        owners.let_go("t-0", &a);
        assert!(!owners.owns("t-0", &a) && owners.owns("t-1", &b));
        assert_eq!((owners.of.len(), owners.order.len()), (1, 1));
    }

    #[test]
    fn an_answer_is_the_one_to_its_request() {
        let id = json!(7);
        assert_eq!(answer_to(br#"{"jsonrpc":"2.0","id":7,"result":{}}"#, &id).unwrap()["result"], json!({}));
        assert!(answer_to(br#"[{"id":6,"result":{}},{"id":7,"error":{"code":1}}]"#, &id).unwrap().get("error").is_some());
        for not in [&br#"{"id":"7","result":{}}"#[..], br#"{"id":7,"method":"ping"}"#, br#"{"method":"notifications/progress"}"#, b"", b"<html>"] {
            assert_eq!(answer_to(not, &id), None);
        }
    }

    /// A call's time is shared out so that a file fetched to the last
    /// moment still has 10 s to be stored in, and a render pill-router's
    /// whole 90 s.
    #[test]
    fn a_calls_time_leaves_its_file_room_to_be_stored() {
        let now = Instant::now();
        let whole = Until::before(now + Duration::from_millis(pill_proto::MCP_PROXY_CALL_TIMEOUT_MS), now);
        assert!(whole.fetched - now >= Duration::from_secs(90) && whole.kept - whole.fetched >= Duration::from_secs(10), "{whole:?}");
        assert!(now + Duration::from_millis(pill_proto::MCP_PROXY_CALL_TIMEOUT_MS) - whole.kept >= Duration::from_secs(1));
        let short = Until::before(now + Duration::from_secs(3), now);
        assert!(now < short.fetched && short.fetched < short.kept && short.kept < now + Duration::from_secs(3), "{short:?}");
        let none = Until::before(now, now + Duration::from_secs(1));
        assert_eq!((left_until(none.fetched), left_until(none.kept)), (Duration::ZERO, Duration::ZERO));
    }

    #[test]
    fn a_render_stopped_is_said_as_one_that_may_have_happened() {
        let call = |tool: &str| json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": tool, "arguments": {} } });
        for tool in RENDERS {
            let said = lost_render(&call(tool)).unwrap();
            assert_eq!((said["id"].as_i64(), said["result"]["isError"].as_bool(), said["result"]["structuredContent"]["error"]["code"].as_str()), (Some(4), Some(true), Some("unknown_outcome")));
        }
        for none in [call(GET_RESULT), call("list_voices"), json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/list" }), json!({ "jsonrpc": "2.0", "method": "tools/call", "params": { "name": "generate_audio" } })] {
            assert_eq!(lost_render(&none), None, "{none}");
        }
    }

    /// A bridge to a stand-in pill-router whose every answer names the one
    /// finished task `snd_1`, for a thread of work.
    struct OneSound {
        dir: std::path::PathBuf,
        owner: pill_proto::MemberId,
        bridge: SoundBridge,
        stores: Stores,
        thread: ThreadId,
        plan: SoundPlan,
        /// How often its file was fetched.
        fetched: Arc<std::sync::atomic::AtomicUsize>,
    }

    async fn one_sound(name: &str) -> OneSound {
        one_sound_saying(name, json!({})).await
    }

    /// [`one_sound`], its every answer saying `more` too.
    async fn one_sound_saying(name: &str, more: Value) -> OneSound {
        let wav = [b"RIFF\x24\0\0\0WAVE".as_slice(), &[0u8; 88]].concat();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let root = format!("http://{}", listener.local_addr().unwrap());
        let fetched = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let fetches = fetched.clone();
        tokio::spawn(async move {
            use tokio::io::AsyncReadExt;
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut asked = [0u8; 4096];
                let n = stream.read(&mut asked).await.unwrap_or(0);
                let mut said = json!({ "task_id": "snd_1", "status": "completed", "file": { "url": "/v1/sound/files/f1", "name": "a.wav" } });
                said.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
                let body = if asked[..n].starts_with(b"GET") {
                    fetches.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    wav.clone()
                } else {
                    json!({ "jsonrpc": "2.0", "id": 1, "result": { "content": [], "structuredContent": said } }).to_string().into_bytes()
                };
                let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).as_bytes()).await;
                let _ = stream.write_all(&body).await;
            }
        });
        let dir = crate::nodes::door_tests::scratch(name);
        let (record, owner, _node, _transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let made = pill_proto::Command::ThreadCreate(serde_json::from_value(json!({ "title": "film" })).unwrap());
        let made = record.apply(pill_proto::Envelope::new("t-1", pill_proto::Actor::Member { member: owner.clone() }, made)).await.unwrap();
        let pill_proto::Output::Created { row } = made.output else { panic!("{:?}", made.output) };
        let thread: ThreadId = row.id.parse().unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let bridge = SoundBridge::new(record, keys);
        let stores = Stores::under(&dir);
        bridge.set_stores(stores.clone());
        let plan = SoundPlan { root, path: "/v1/mcp/sound".into(), has_key: false };
        OneSound { dir, owner, bridge, stores, thread, plan, fetched }
    }

    impl OneSound {
        /// Has the owner send one command: the id of the row it made, if any.
        async fn send(&self, id: &str, name: &str, args: Value) -> Option<String> {
            let command: pill_proto::Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            let sent = self.bridge.record.apply(pill_proto::Envelope::new(id, pill_proto::Actor::Member { member: self.owner.clone() }, command)).await.unwrap();
            match sent.output {
                pill_proto::Output::Created { row } => Some(row.id.to_string()),
                _ => None,
            }
        }

        /// The answer to its finished task from what was kept alone.
        async fn recalled(&self) -> Option<Value> {
            let upstream = self.bridge.upstream(&self.plan).await.unwrap();
            self.bridge.recall_kept_result(&self.thread, "snd_1", &upstream).await
        }

        /// The structured answer to one call of `tool`, within `budget`.
        async fn call(&self, tool: &str, budget: Duration) -> Value {
            let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": { "task_id": "snd_1" } } });
            let answer = self.bridge.answer(&self.thread, &self.plan, &call, Instant::now() + budget, 1).await.unwrap();
            answer["result"]["structuredContent"].clone()
        }

        /// The file a finished call was answered with: there to be read.
        async fn file(&self, tool: &str) -> AttachmentId {
            let said = self.call(tool, Duration::from_secs(30)).await;
            let id: AttachmentId = said["file"]["attachment_id"].as_str().unwrap_or_else(|| panic!("{said}")).parse().unwrap();
            assert!(crate::attachments::recall(&self.stores.uploads, &id).is_some(), "its file is there");
            id
        }

        /// How many files are kept.
        fn kept(&self) -> usize {
            std::fs::read_dir(self.stores.uploads.join(".index")).map_or(0, |list| list.flatten().filter(|entry| entry.file_name().to_string_lossy().ends_with(".json")).count())
        }

        fn fetched(&self) -> usize {
            self.fetched.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    /// Step 3 P2-1: a file that takes too long to store is given up in
    /// time for the call to say so itself, its task named and still its
    /// thread's; what is stored after that is let go again. Asked for
    /// meanwhile, its task waits for that, so the file it is then given
    /// is not let go with it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_file_too_slow_to_store_is_said_with_its_task_in_time() {
        let mut one = one_sound("sound-slow-store").await;
        one.bridge.slow_store = Duration::from_secs(6);
        let (began, budget) = (Instant::now(), Duration::from_secs(4));
        let said = one.call("generate_audio", budget).await;
        assert!(began.elapsed() < budget, "before the call's own time ran out: {:?}", began.elapsed());
        assert_eq!((said["error"]["code"].as_str(), said["task_id"].as_str()), (Some("unavailable"), Some("snd_1")), "{said}");
        assert!(said["error"]["message"].as_str().unwrap().contains(GET_RESULT), "{said}");
        assert!(one.bridge.owners().owns("snd_1", &one.thread));

        // Asked for again while that store is still under way, by a call
        // with no time to wait it out, then by one with.
        one.bridge.slow_store = Duration::ZERO;
        let said = one.call(GET_RESULT, Duration::from_secs(1)).await;
        assert_eq!((said["error"]["code"].as_str(), said["task_id"].as_str()), (Some("unavailable"), Some("snd_1")), "{said}");
        assert_eq!((one.fetched(), one.kept()), (1, 0), "still being stored");
        one.file(GET_RESULT).await;
        assert!(began.elapsed() >= Duration::from_secs(6), "it waited: {:?}", began.elapsed());
        assert_eq!((one.fetched(), one.kept()), (2, 1), "the late one let go, nothing having named it");
        let _ = std::fs::remove_dir_all(&one.dir);
    }

    /// A finished task asked for again, or by several calls at once, is
    /// given the one file it was kept as, fetched once; only where that is
    /// gone is it kept anew.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_task_asked_for_again_is_given_the_file_it_has() {
        let one = one_sound("sound-once-kept").await;
        one.bridge.owners().bind("snd_1", &one.thread);
        let (a, b, c) = tokio::join!(one.file(GET_RESULT), one.file(GET_RESULT), one.file(GET_RESULT));
        assert!(a == b && b == c, "{a} {b} {c}");
        assert_eq!(one.file(GET_RESULT).await, a);
        assert_eq!((one.fetched(), one.kept()), (1, 1));
        crate::attachments::forget(&one.stores.uploads, &a);
        let anew = one.file(GET_RESULT).await;
        assert_ne!(anew, a);
        assert_eq!(one.file(GET_RESULT).await, anew);
        assert_eq!((one.fetched(), one.kept()), (2, 1));
        let _ = std::fs::remove_dir_all(&one.dir);
    }

    /// A finished task is answered from what the hub kept: the answer as it
    /// was given, or one made from its file where that was too long to keep
    /// or names another; never to another thread, nor once its file is gone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_finished_task_is_answered_from_what_was_kept() {
        let one = one_sound("sound-recalled").await;
        let upstream = one.bridge.upstream(&one.plan).await.unwrap();
        let recalled = |thread: &ThreadId| {
            let (thread, bridge, upstream) = (thread.clone(), &one.bridge, &upstream);
            async move { bridge.recall_kept_result(&thread, "snd_1", upstream).await }
        };
        assert_eq!(recalled(&one.thread).await, None, "never made");
        let file = one.file("generate_audio").await;
        let given = recalled(&one.thread).await.expect("kept");
        assert_eq!((given["isError"].as_bool(), given["structuredContent"]["file"]["name"].as_str()), (Some(false), Some("a.wav")));
        let stranger: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5F09".parse().unwrap();
        assert_eq!(recalled(&stranger).await, None);

        let other = json!({ "isError": false, "structuredContent": { "file": { "attachment_id": "att_01ARZ3NDEKTSV4RRFFQ69G5F09" } } }).to_string();
        let failed = json!({ "isError": true, "structuredContent": { "file": { "attachment_id": file } } }).to_string();
        for said in [None, Some("no JSON"), Some(other.as_str()), Some(failed.as_str())] {
            one.bridge.keys.sound_task_mark_kept("snd_1", &one.thread, &file, said, 9, 2).unwrap();
            let made = recalled(&one.thread).await.unwrap_or_else(|| panic!("{said:?}"));
            let uri = format!("pill-att://{file}");
            let structured = &made["structuredContent"];
            assert_eq!((structured["task_id"].as_str(), structured["status"].as_str(), made["isError"].as_bool()), (Some("snd_1"), Some("completed"), Some(false)), "{said:?}");
            assert_eq!(structured["file"], json!({ "url": uri, "attachment_id": file, "name": "a.wav", "mime_type": "audio/wav", "size": 100 }), "{said:?}");
            assert!(structured["save_hint"].as_str().unwrap().contains(&uri));
            assert_eq!(made["content"][1], json!({ "type": "resource_link", "uri": uri, "name": "a.wav", "mimeType": "audio/wav" }));
        }
        crate::attachments::forget(&one.stores.uploads, &file);
        assert_eq!(recalled(&one.thread).await, None, "its file is gone");
        let _ = std::fs::remove_dir_all(&one.dir);
    }

    /// What was kept is given to a thread only while it may send the file:
    /// not once it is moved to another project, until it is back, nor once
    /// it is archived.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_was_kept_is_not_given_to_a_thread_moved_or_archived() {
        let one = one_sound("sound-moved").await;
        let film = one.send("p-1", "project.create", json!({ "name": "Film" })).await.unwrap();
        let other = one.send("p-2", "project.create", json!({ "name": "Other" })).await.unwrap();
        one.send("m-1", "thread.move", json!({ "thread": one.thread, "project": film })).await;
        one.file("generate_audio").await;
        let given = one.recalled().await;
        assert!(given.is_some());
        one.send("m-2", "thread.move", json!({ "thread": one.thread, "project": other })).await;
        assert_eq!(one.recalled().await, None, "moved to another project");
        one.send("m-3", "thread.move", json!({ "thread": one.thread, "project": film })).await;
        assert_eq!(one.recalled().await, given, "back in its own");
        one.send("a-1", "thread.archive", json!({ "thread": one.thread })).await;
        assert_eq!(one.recalled().await, None, "archived");
        assert!(one.bridge.keys.sound_task_kept("snd_1", &one.thread).unwrap().is_some(), "refused, not forgotten");
        let _ = std::fs::remove_dir_all(&one.dir);
    }

    /// An answer too long to keep is given whole, its file alone noted: it
    /// is made again from that once pill-router no longer has the task.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_answer_too_long_to_keep_is_made_again_from_its_file() {
        let notes = "x".repeat(SOUND_RESULT_JSON_MOST);
        let one = one_sound_saying("sound-too-long", json!({ "notes": notes })).await;
        let said = one.call("generate_audio", Duration::from_secs(30)).await;
        assert_eq!(said["notes"].as_str().map(str::len), Some(SOUND_RESULT_JSON_MOST), "given whole");
        let file: AttachmentId = said["file"]["attachment_id"].as_str().unwrap().parse().unwrap();
        assert_eq!(one.bridge.keys.sound_task_kept("snd_1", &one.thread), Ok(Some((file.clone(), None))));
        let meta = crate::attachments::recall(&one.stores.uploads, &file).unwrap();
        assert_eq!(one.recalled().await, Some(kept_result("snd_1", &meta)));
        let _ = std::fs::remove_dir_all(&one.dir);
    }

    /// A task whose first note was missed is noted once it is asked for and
    /// finished: its thread's, and its file, after a restart too. One that
    /// `keys.db` has as another thread's by then stays theirs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_task_not_noted_at_first_is_noted_with_its_file() {
        let one = one_sound("sound-noted-late").await;
        let held = one.bridge.keys.vault_rekey.write().await;
        let file = one.file("generate_audio").await;
        drop(held);
        assert_eq!(one.bridge.keys.sound_tasks_load(9), Ok(Vec::new()), "missed");
        assert_eq!(one.file(GET_RESULT).await, file);
        assert_eq!(one.bridge.keys.sound_tasks_load(9), Ok(vec![("snd_1".to_owned(), one.thread.clone(), Some(file.clone()))]));
        let again = SoundBridge::new(one.bridge.record.clone(), one.bridge.keys.clone());
        assert!(again.owners().owns("snd_1", &one.thread), "after a restart");
        assert!(one.recalled().await.is_some());

        let _ = std::fs::remove_dir_all(&one.dir);

        let one = one_sound("sound-noted-late-taken").await;
        let stranger: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5F09".parse().unwrap();
        one.bridge.owners().bind("snd_1", &one.thread);
        one.bridge.keys.sound_task_bind("snd_1", &stranger, 9, 1).unwrap();
        one.file(GET_RESULT).await;
        assert_eq!(one.bridge.keys.sound_tasks_load(9), Ok(vec![("snd_1".to_owned(), stranger, None)]), "taken from no one");
        assert!(!one.bridge.owners().owns("snd_1", &one.thread));
        let _ = std::fs::remove_dir_all(&one.dir);
    }

    /// A task whose first note was missed is noted as it is asked for
    /// before it is finished too, under way or lost track of: its thread's
    /// after a restart. One that `keys.db` has as another thread's by then
    /// stays theirs, and one refused for good is not noted.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_task_not_noted_at_first_is_noted_while_under_way() {
        let stranger: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5F09".parse().unwrap();
        let within = Duration::from_secs(30);
        let lost = json!({ "status": "unknown", "error": { "code": "unknown_outcome", "message": "The render may have happened." } });
        for (name, says) in [("sound-pending-late", json!({ "status": "pending" })), ("sound-lost-late", lost)] {
            let one = one_sound_saying(name, says.clone()).await;
            let held = one.bridge.keys.vault_rekey.write().await;
            assert_eq!(one.call("generate_audio", within).await["status"], says["status"], "{name}");
            drop(held);
            assert_eq!(one.bridge.keys.sound_tasks_load(9), Ok(Vec::new()), "{name}: missed");
            for _ in 0..2 {
                assert_eq!(one.call(GET_RESULT, within).await["status"], says["status"], "{name}");
                assert_eq!(one.bridge.keys.sound_tasks_load(9), Ok(vec![("snd_1".to_owned(), one.thread.clone(), None)]), "{name}");
            }
            let again = SoundBridge::new(one.bridge.record.clone(), one.bridge.keys.clone());
            assert!(again.owners().owns("snd_1", &one.thread), "{name}: after a restart");
            assert!(!again.owners().owns("snd_1", &stranger), "{name}");
            assert_eq!((one.fetched(), one.kept()), (0, 0), "{name}");
            let _ = std::fs::remove_dir_all(&one.dir);
        }

        let one = one_sound_saying("sound-pending-taken", json!({ "status": "pending" })).await;
        one.bridge.owners().bind("snd_1", &one.thread);
        one.bridge.keys.sound_task_bind("snd_1", &stranger, 9, 1).unwrap();
        one.call(GET_RESULT, within).await;
        assert_eq!(one.bridge.keys.sound_tasks_load(9), Ok(vec![("snd_1".to_owned(), stranger, None)]), "taken from no one");
        assert_eq!(one.call(GET_RESULT, within).await["error"]["code"], "not_found");
        let _ = std::fs::remove_dir_all(&one.dir);

        let one = one_sound_saying("sound-blocked-late", json!({ "status": "failed", "error": { "code": "blocked", "message": "Refused." } })).await;
        one.bridge.owners().bind("snd_1", &one.thread);
        assert_eq!(one.call(GET_RESULT, within).await["error"]["code"], "blocked");
        assert_eq!(one.bridge.keys.sound_tasks_load(9), Ok(Vec::new()), "refused for good");
        let _ = std::fs::remove_dir_all(&one.dir);
    }

    /// A finished render is answered though its task cannot be noted, and
    /// one `keys.db` holds as another thread's is taken from no one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_render_is_answered_whatever_keys_db_says_of_its_task() {
        let one = one_sound("sound-unnoted").await;
        let held = one.bridge.keys.vault_rekey.write().await;
        one.file("generate_audio").await;
        drop(held);
        assert_eq!(one.bridge.keys.sound_tasks_load(9), Ok(Vec::new()), "not noted");
        assert!(one.bridge.owners().owns("snd_1", &one.thread), "its thread's all the same");

        let stranger: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5F09".parse().unwrap();
        one.bridge.keys.sound_task_bind("snd_1", &stranger, 9, 1).unwrap();
        one.file("generate_audio").await;
        assert_eq!(one.bridge.keys.sound_tasks_load(9), Ok(vec![("snd_1".to_owned(), stranger, None)]));
        assert_eq!(one.call(GET_RESULT, Duration::from_secs(30)).await["error"]["code"], "not_found");
        let _ = std::fs::remove_dir_all(&one.dir);
    }

    /// pill-router's key goes with the address it was given for alone: a
    /// change of the two is waited for, and a call planned before it is
    /// told Sound is away, the new key never read for the old address.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_key_is_never_read_for_an_address_it_was_not_given_for() {
        let dir = crate::nodes::door_tests::scratch("sound-key-moved");
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let send = |name: &'static str, args: Value| {
            let (way, owner) = (hub.way.clone(), pill_proto::Actor::Member { member: owner.clone() });
            async move { way.send(owner, None, name, args, vec![]).await.map(|_| ()) }
        };
        let bridge = Arc::new(SoundBridge::new(hub.record.clone(), hub.keys.clone()));
        let plan = |root: &str| SoundPlan { root: root.into(), path: "/v1/mcp/sound".into(), has_key: true };
        let kept = || hub.keys.secret(crate::way_in::PILL_ROUTER_KEY_SECRET).map(|(key, _)| key);
        async fn read(bridge: &SoundBridge, plan: &SoundPlan) -> Option<String> {
            bridge.upstream(plan).await.map(|upstream| upstream.key.unwrap().to_string())
        }
        let (old, new) = (plan("http://127.0.0.1:1"), plan("http://127.0.0.1:2"));
        send("pill_router.connect", json!({ "url": "http://127.0.0.1:1/v1", "key": "sk-old", "verify": false })).await.expect("connected");
        assert_eq!(read(&bridge, &old).await.as_deref(), Some("sk-old"));

        // Moved while a call reads the two: neither changes until it has.
        let reading = hub.keys.pill_router_change.read().await;
        let moved = tokio::spawn(send("pill_router.update", json!({ "url": "http://127.0.0.1:2/v1", "key": "sk-new", "verify": false })));
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!moved.is_finished());
        assert_eq!(kept().as_deref(), Some("sk-old"));
        drop(reading);
        moved.await.unwrap().expect("moved");
        assert_eq!(kept().as_deref(), Some("sk-new"));
        assert_eq!(read(&bridge, &old).await, None, "planned before it moved");
        assert_eq!(read(&bridge, &new).await.as_deref(), Some("sk-new"));

        // Read while they change: once they have.
        let changing = hub.keys.pill_router_change.write().await;
        let (reader, its) = (bridge.clone(), new.clone());
        let reading = tokio::spawn(async move { read(&reader, &its).await });
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!reading.is_finished());
        drop(changing);
        assert_eq!(reading.await.unwrap().as_deref(), Some("sk-new"));

        // Switched off since: not read. On again, it is.
        send("pill_router.update", json!({ "enabled": false, "verify": false })).await.expect("off");
        assert_eq!(read(&bridge, &new).await, None);
        send("pill_router.update", json!({ "enabled": true, "verify": false })).await.expect("on");
        assert_eq!(read(&bridge, &new).await.as_deref(), Some("sk-new"));

        // A key put in place of another at one address goes there.
        send("pill_router.update", json!({ "key": "sk-newer", "verify": false })).await.expect("rotated");
        assert_eq!(read(&bridge, &new).await.as_deref(), Some("sk-newer"));
        send("pill_router.update", json!({ "clear_key": true, "verify": false })).await.expect("let go");
        assert_eq!(read(&bridge, &new).await, None);
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file past the most is given up as it comes, said up front or not,
    /// and nothing is left where it was being written.
    #[tokio::test]
    async fn a_file_over_the_most_is_given_up_and_leaves_nothing() {
        let wav = [b"RIFF\x24\0\0\0WAVE".as_slice(), &[0u8; 88]].concat();
        let chunked = [format!("{:x}\r\n", wav.len()).into_bytes(), wav.clone(), b"\r\n0\r\n\r\n".to_vec()].concat();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let root = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            use tokio::io::AsyncReadExt;
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut asked = [0u8; 1024];
                let n = stream.read(&mut asked).await.unwrap_or(0);
                let (head, body) = if asked[..n].windows(8).any(|w| w == b"/chunked") { ("transfer-encoding: chunked".to_owned(), &chunked) } else { (format!("content-length: {}", wav.len()), &wav) };
                let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\n{head}\r\nconnection: close\r\n\r\n").as_bytes()).await;
                let _ = stream.write_all(body).await;
            }
        });
        let dir = std::env::temp_dir().join(format!("pill-sound-fetch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let stores = Stores::under(&dir);
        let upstream = Upstream { client: crate::pill_router::client().unwrap(), root, path: "/x".into(), key: None };
        for path in ["/chunked", "/sized"] {
            assert_eq!(upstream.fetch(path, &stores, 99).await.err(), Some("it is too large"), "{path}");
            let fetched = upstream.fetch(path, &stores, 100).await.unwrap_or_else(|why| panic!("{path}: {why}"));
            drop(fetched);
        }
        assert_eq!(std::fs::read_dir(stores.uploads.join(crate::attachments::STAGING)).unwrap().count(), 0, "nothing left behind");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
