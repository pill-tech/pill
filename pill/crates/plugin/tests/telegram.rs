//! The built-in Telegram plugin (the Bot API), run as the host runs it and
//! straight over its standard input and output, against a stand-in Bot API
//! that answers as Telegram's documentation says: `getMe`, `deleteWebhook`,
//! the long poll (`getUpdates`, held, `409` when another poller or a
//! webhook is in the way, `429` with `retry_after`), sends of every kind,
//! inline keyboards and their taps, edits, deletes, reactions, uploads and
//! `getFile` downloads. Synthetic fixtures only.

mod common;

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use common::{allow, pill_dir, scratch, spec, until};
use pill_plugin::book::{Book, ChannelSpec, Fut};
use pill_plugin::conformance;
use pill_plugin::host::{Host, Options};
use pill_plugin::manifest::{Address, Audience, AuthKind, ConversationKind, Feature, Inbound, Package, PartKind};
use pill_plugin::protocol::{code, method, Button, ConversationRef, Health, HealthState, InboundEvent, Part, ProfilePhotoResult, Received, RpcError, Send, SetProfilePhoto, Target, VOIDED_IN_GROUP};
use pill_plugin::rpc::{Note, Process, Spawn};
use serde_json::{json, Value};

const TOKEN: &str = "123456:TEST_synthetic-token";
const BOT_ID: i64 = 900_001;
const BOT_NAME: &str = "pill_test_bot";
/// Another bot's token, for a channel pointed at another bot.
const OTHER_TOKEN: &str = "654321:TEST_other-token";
const OTHER_BOT_ID: i64 = 900_002;
const PERSON: i64 = 100_001;
const GROUP: i64 = -100_200_300_400;
const CHANNEL: &str = "tg";

fn programs() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_pill-telegram")).parent().unwrap().to_path_buf()
}

fn person() -> Target {
    Target { kind: Address::UserId, address: PERSON.to_string() }
}

fn group() -> Target {
    Target { kind: Address::GroupId, address: GROUP.to_string() }
}

fn in_group() -> Option<ConversationRef> {
    Some(ConversationRef { kind: ConversationKind::Group, key: GROUP.to_string() })
}

/// Now, in Telegram's seconds: fixtures are newer than a fresh channel's floor.
fn now_s() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

/// No answer, error or health reason ever holds the token.
fn clean(words: &str) -> bool {
    !words.contains(TOKEN) && !words.contains("TEST_synthetic") && !words.contains("TEST_other")
}

/// A message's id as the plugin gives it: `<bot>:<chat>:<message>`.
fn mid(chat: i64, message: i64) -> String {
    format!("{BOT_ID}:{chat}:{message}")
}

// --- updates as Telegram gives them ------------------------------------------------

fn sam() -> Value {
    json!({ "id": PERSON, "is_bot": false, "first_name": "Sam", "last_name": "Example", "username": "sam_example" })
}

fn sam_chat() -> Value {
    json!({ "id": PERSON, "type": "private", "first_name": "Sam", "last_name": "Example", "username": "sam_example" })
}

fn group_chat() -> Value {
    json!({ "id": GROUP, "type": "supergroup", "title": "Example Group" })
}

fn dm(message_id: i64, text: &str, date: i64) -> Value {
    json!({ "message_id": message_id, "date": date, "chat": sam_chat(), "from": sam(), "text": text })
}

fn said_in_group(message_id: i64, text: &str, date: i64) -> Value {
    json!({ "message_id": message_id, "date": date, "chat": group_chat(), "from": sam(), "text": text })
}

fn update(id: i64, kind: &str, value: Value) -> Value {
    let mut update = json!({ "update_id": id });
    update[kind] = value;
    update
}

fn tap(id: i64, query: &str, data: &str, chat: i64, message_id: i64) -> Value {
    let chat = if chat < 0 { group_chat() } else { json!({ "id": chat, "type": "private", "first_name": "Sam" }) };
    update(id, "callback_query", json!({ "id": query, "from": sam(), "chat_instance": "9001", "data": data,
        "message": { "message_id": message_id, "date": now_s(), "chat": chat, "from": { "id": BOT_ID, "is_bot": true, "first_name": "Pill Test" }, "text": "Shall I?" } }))
}

fn reacted(id: i64, message_id: i64, old: Value, new: Value) -> Value {
    reacted_by(id, sam(), message_id, old, new)
}

fn reacted_by(id: i64, user: Value, message_id: i64, old: Value, new: Value) -> Value {
    update(id, "message_reaction", json!({ "chat": sam_chat(), "message_id": message_id, "user": user, "date": now_s(), "old_reaction": old, "new_reaction": new }))
}

fn ok(result: Value) -> Value {
    json!({ "ok": true, "result": result })
}

fn refused(code: u16, description: &str) -> Value {
    json!({ "ok": false, "error_code": code, "description": description })
}

fn limited(seconds: u64) -> Value {
    json!({ "ok": false, "error_code": 429, "description": format!("Too Many Requests: retry after {seconds}"), "parameters": { "retry_after": seconds } })
}

// --- a stand-in Bot API -----------------------------------------------------------

/// A multipart form: its fields, and its file.
#[derive(Clone, Debug, Default)]
struct Form {
    fields: HashMap<String, String>,
    field: String,
    filename: String,
    mime: String,
    bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
struct Seen {
    /// The Bot API method, or `file` for a download.
    call: String,
    /// The path as asked, the token in it.
    path: String,
    body: Vec<u8>,
    form: Option<Form>,
    at: Instant,
}

impl Seen {
    /// The JSON body, or a form's fields as an object.
    fn json(&self) -> Value {
        match &self.form {
            Some(form) => json!(form.fields),
            None => serde_json::from_slice(&self.body).unwrap_or(Value::Null),
        }
    }
}

struct File {
    path: String,
    bytes: Vec<u8>,
    /// What `getFile` says its size is.
    size: Option<u64>,
}

#[derive(Default)]
struct State {
    seen: Vec<Seen>,
    /// Telegram's queue: updates not yet confirmed by an offset past them.
    pending: Vec<Value>,
    /// Refusals for the live poll, in order, before any update.
    live: VecDeque<(u16, Value)>,
    /// Polls held now, and the most at once.
    polling: usize,
    most_polling: usize,
    /// The next this many polls are answered 409 for another poller.
    busy: usize,
    /// The next this many polls are answered 409 for a webhook.
    hooked: usize,
    /// Answers for a method, before anything else it would say.
    script: HashMap<String, VecDeque<(u16, Value)>>,
    next: i64,
    files: HashMap<String, File>,
    flaked: HashSet<String>,
    in_flight: HashMap<String, usize>,
    most_in_flight: usize,
    /// `gate:` sends and edits are held while this is set.
    gated: bool,
}

#[derive(Clone)]
struct Telegram {
    addr: SocketAddr,
    state: Arc<(Mutex<State>, Condvar)>,
}

impl Telegram {
    fn start() -> Telegram {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let telegram = Telegram { addr: listener.local_addr().unwrap(), state: Arc::new((Mutex::new(State { next: 500, ..State::default() }), Condvar::new())) };
        let serving = telegram.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let telegram = serving.clone();
                std::thread::spawn(move || telegram.serve(stream));
            }
        });
        telegram
    }

    fn base(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.0.lock().unwrap()
    }

    fn push(&self, status: u16, body: Value) {
        self.state().live.push_back((status, body));
        self.state.1.notify_all();
    }

    fn updates(&self, updates: Vec<Value>) {
        self.state().pending.extend(updates);
        self.state.1.notify_all();
    }

    fn script(&self, call: &str, status: u16, body: Value) {
        self.state().script.entry(call.into()).or_default().push_back((status, body));
    }

    fn seen(&self) -> Vec<Seen> {
        self.state().seen.clone()
    }

    fn calls(&self, call: &str) -> Vec<Seen> {
        self.seen().into_iter().filter(|seen| seen.call == call).collect()
    }

    fn bodies(&self, call: &str) -> Vec<Value> {
        self.calls(call).iter().map(Seen::json).collect()
    }

    fn polls(&self) -> Vec<Value> {
        self.bodies("getUpdates")
    }

    /// Holds `gate:` sends and edits until it is opened again.
    fn gate(&self, closed: bool) {
        self.state().gated = closed;
        self.state.1.notify_all();
    }

    /// A send's or an edit's answer held by its first words: `hold:` 300ms,
    /// `gate:` for as long as the gate is closed.
    fn hold(&self, words: &str) {
        if words.starts_with("hold:") {
            std::thread::sleep(Duration::from_millis(300));
        }
        if words.starts_with("gate:") {
            let mut state = self.state();
            while state.gated {
                state = self.state.1.wait(state).unwrap();
            }
        }
    }

    fn add_file(&self, id: &str, path: &str, bytes: Vec<u8>, size: Option<u64>) {
        self.state().files.insert(id.into(), File { path: path.into(), bytes, size });
    }

    fn serve(&self, mut stream: TcpStream) {
        let Ok(reading) = stream.try_clone() else { return };
        let mut reader = BufReader::new(reading);
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            return;
        }
        let target = line.split_whitespace().nth(1).unwrap_or_default().to_owned();
        // Through the proxy a plain request names the whole address.
        let path = target.split_once("://").map_or(target.clone(), |(_, rest)| rest.find('/').map_or("/".to_owned(), |at| rest[at..].to_owned()));
        let mut headers = HashMap::new();
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
                break;
            }
            if let Some((name, value)) = header.split_once(':') {
                headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
            }
        }
        let length = headers.get("content-length").and_then(|length| length.parse().ok()).unwrap_or(0usize);
        let mut body = vec![0; length];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        let form = headers.get("content-type").filter(|kind| kind.starts_with("multipart/form-data")).map(|kind| multipart(kind, &body));
        // `/bot<token>/<method>`, or `/file/bot<token>/<path>`.
        let (file, rest) = match path.strip_prefix("/file/bot") {
            Some(rest) => (true, rest),
            None => (false, path.strip_prefix("/bot").unwrap_or_default()),
        };
        let (token, call) = rest.split_once('/').unwrap_or((rest, ""));
        let seen = Seen { call: if file { "file".into() } else { call.to_owned() }, path: path.clone(), body, form, at: Instant::now() };
        self.state().seen.push(seen.clone());
        if token.starts_with("404") {
            return reply(&mut stream, 404, &refused(404, "Not Found"));
        }
        let me = match token {
            TOKEN => json!({ "id": BOT_ID, "is_bot": true, "first_name": "Pill Test", "username": BOT_NAME }),
            OTHER_TOKEN => json!({ "id": OTHER_BOT_ID, "is_bot": true, "first_name": "Pill Other", "username": "pill_other_bot" }),
            _ => return reply(&mut stream, 401, &refused(401, "Unauthorized")),
        };
        if file {
            return self.download(&mut stream, call);
        }
        let scripted = self.state().script.get_mut(call).and_then(VecDeque::pop_front);
        if let Some((status, said)) = scripted {
            return reply(&mut stream, status, &said);
        }
        let asked = seen.json();
        match call {
            "getMe" => reply(&mut stream, 200, &ok(me)),
            "deleteWebhook" | "sendChatAction" | "setMessageReaction" | "answerCallbackQuery" | "editMessageReplyMarkup" | "deleteMessage" | "setMyProfilePhoto" | "removeMyProfilePhoto" => reply(&mut stream, 200, &ok(json!(true))),
            "editMessageText" | "editMessageCaption" => {
                self.hold(asked["text"].as_str().or_else(|| asked["caption"].as_str()).unwrap_or_default());
                reply(&mut stream, 200, &ok(json!({ "message_id": asked["message_id"], "date": now_s(), "chat": { "id": asked["chat_id"] } })))
            }
            "getUpdates" => {
                {
                    let mut state = self.state();
                    state.polling += 1;
                    state.most_polling = state.most_polling.max(state.polling);
                }
                self.poll(&mut stream, &asked);
                self.state().polling -= 1;
            }
            "getFile" => {
                let id = asked["file_id"].as_str().unwrap_or_default().to_owned();
                let found = self.state().files.get(&id).map(|file| (file.path.clone(), file.size));
                match found {
                    Some((path, size)) => reply(&mut stream, 200, &ok(json!({ "file_id": id, "file_unique_id": "u", "file_size": size, "file_path": path }))),
                    None => reply(&mut stream, 400, &refused(400, "Bad Request: invalid file_id")),
                }
            }
            send if send.starts_with("send") => self.send(&mut stream, &asked),
            _ => reply(&mut stream, 404, &refused(404, "Not Found")),
        }
    }

    /// The long poll, as Telegram answers it: an offset confirms every
    /// update below it, unless it is past the end of the queue (after a
    /// quiet week the numbers start afresh, lower): then the oldest come,
    /// and none is confirmed. A refusal queued comes first; else updates,
    /// held for up to the poll's `timeout` (at most 3 s here). A poll
    /// whose caller hung up takes nothing.
    fn poll(&self, stream: &mut TcpStream, asked: &Value) {
        let timeout = asked["timeout"].as_u64().unwrap_or(0);
        let offset = asked["offset"].as_i64();
        let limit = asked["limit"].as_u64().unwrap_or(100) as usize;
        {
            let mut state = self.state();
            if state.busy > 0 {
                state.busy -= 1;
                drop(state);
                return reply(stream, 409, &refused(409, "Conflict: terminated by other getUpdates request; make sure that only one bot instance is running"));
            }
            if state.hooked > 0 {
                state.hooked -= 1;
                drop(state);
                return reply(stream, 409, &refused(409, "Conflict: can't use getUpdates method while webhook is active; use deleteWebhook to delete the webhook first"));
            }
        }
        let deadline = Instant::now() + Duration::from_secs(timeout.min(3));
        let mut state = self.state();
        loop {
            if hung_up(stream) {
                return;
            }
            if let Some((status, body)) = state.live.pop_front() {
                drop(state);
                return reply(stream, status, &body);
            }
            let id = |update: &Value| update["update_id"].as_i64().unwrap_or_default();
            if let Some(offset) = offset {
                let past_end = state.pending.iter().map(id).max().is_some_and(|most| offset > most + 1);
                if !past_end {
                    state.pending.retain(|update| id(update) >= offset);
                }
            }
            if !state.pending.is_empty() {
                let batch: Vec<Value> = state.pending.iter().take(limit).cloned().collect();
                drop(state);
                return reply(stream, 200, &ok(json!(batch)));
            }
            let now = Instant::now();
            if now >= deadline {
                drop(state);
                return reply(stream, 200, &ok(json!([])));
            }
            state = self.state.1.wait_timeout(state, (deadline - now).min(Duration::from_millis(100))).unwrap().0;
        }
    }

    /// A message sent, of any kind: its words say how it goes.
    fn send(&self, stream: &mut TcpStream, asked: &Value) {
        let chat = asked["chat_id"].as_i64().or_else(|| asked["chat_id"].as_str().and_then(|chat| chat.parse().ok())).unwrap_or_default();
        let words = asked["text"].as_str().or_else(|| asked["caption"].as_str()).unwrap_or_default().to_owned();
        if words.starts_with("flaky:") && self.state().flaked.insert(words.clone()) {
            return reply(stream, 429, &limited(1));
        }
        let failure = match words.split(' ').next().unwrap_or_default() {
            "fail:400" => Some((400, refused(400, "Bad Request: chat not found"))),
            "fail:401" => Some((401, refused(401, "Unauthorized"))),
            "fail:403" => Some((403, refused(403, "Forbidden: bot was blocked by the user"))),
            "fail:429" => Some((429, limited(7))),
            "fail:500" => Some((500, refused(500, "Internal Server Error"))),
            _ => None,
        };
        if let Some((status, said)) = failure {
            return reply(stream, status, &said);
        }
        let id = {
            let mut state = self.state();
            state.next += 1;
            let now = state.in_flight.entry(chat.to_string()).or_default();
            *now += 1;
            let now = *now;
            state.most_in_flight = state.most_in_flight.max(now);
            state.next
        };
        self.hold(&words);
        *self.state().in_flight.entry(chat.to_string()).or_default() -= 1;
        reply(stream, 200, &ok(json!({ "message_id": id, "date": now_s(), "chat": { "id": chat }, "text": words })));
    }

    fn download(&self, stream: &mut TcpStream, path: &str) {
        if path.starts_with("hop/") {
            let _ = stream.write_all(format!("HTTP/1.1 302 Found\r\nlocation: http://{}/elsewhere\r\ncontent-length: 0\r\nconnection: close\r\n\r\n", self.addr).as_bytes());
            return;
        }
        let found = self.state().files.values().find(|file| file.path == path).map(|file| file.bytes.clone());
        match found {
            Some(bytes) => {
                let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: application/octet-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", bytes.len()).as_bytes());
                let _ = stream.write_all(&bytes);
                let _ = stream.flush();
            }
            None => reply(stream, 404, &refused(404, "Not Found")),
        }
    }
}

/// Whether the other end closed the connection.
fn hung_up(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return false;
    }
    let closed = matches!(stream.peek(&mut [0u8; 1]), Ok(0));
    let _ = stream.set_nonblocking(false);
    closed
}

fn reply(stream: &mut TcpStream, status: u16, body: &Value) {
    let body = body.to_string();
    let _ = stream.write_all(format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes());
    let _ = stream.flush();
}

fn split<'a>(hay: &'a [u8], needle: &[u8]) -> Vec<&'a [u8]> {
    let mut out = Vec::new();
    let mut rest = hay;
    while let Some(at) = rest.windows(needle.len()).position(|window| window == needle) {
        out.push(&rest[..at]);
        rest = &rest[at + needle.len()..];
    }
    out.push(rest);
    out
}

fn multipart(content_type: &str, body: &[u8]) -> Form {
    let boundary = content_type.split("boundary=").nth(1).unwrap_or_default().to_owned();
    let mut form = Form::default();
    for part in split(body, format!("--{boundary}").as_bytes()) {
        let part = part.strip_prefix(b"\r\n").unwrap_or(part);
        let Some(end) = part.windows(4).position(|window| window == b"\r\n\r\n") else { continue };
        let head = String::from_utf8_lossy(&part[..end]).into_owned();
        let content = &part[end + 4..];
        let content = content.strip_suffix(b"\r\n").unwrap_or(content);
        let name = head.split("name=\"").nth(1).and_then(|rest| rest.split('"').next()).unwrap_or_default().to_owned();
        match head.split("filename=\"").nth(1).and_then(|rest| rest.split('"').next()) {
            Some(filename) => {
                form.field = name;
                form.filename = filename.to_owned();
                form.mime = head.split("Content-Type: ").nth(1).map(|rest| rest.trim().to_owned()).unwrap_or_default();
                form.bytes = content.to_vec();
            }
            None => {
                form.fields.insert(name, String::from_utf8_lossy(content).into_owned());
            }
        }
    }
    form
}

// --- the plugin over its standard input and output ----------------------------------

/// The plugin's program run straight, as a host would, with no proxy in
/// between: every call and every notification seen.
struct Direct {
    process: Arc<Process>,
    notes: Arc<Mutex<Vec<Note>>>,
    dir: PathBuf,
}

fn settings(telegram: &Telegram, more: &Value) -> Value {
    let mut settings = json!({ "base_url": telegram.base(), "poll_hold_s": 1, "retry_ms": 100, "rate_window_ms": 1000, "timeout_ms": 2000 });
    for (name, value) in more.as_object().into_iter().flatten() {
        settings[name] = value.clone();
    }
    settings
}

fn configure(dir: &Path, telegram: &Telegram, token: &str, more: &Value) -> Value {
    json!({ "channel": CHANNEL, "settings": settings(telegram, more), "secrets": { "bot_token": token }, "data_dir": dir.join("data").display().to_string(), "protocol": { "version": 2 } })
}

impl Direct {
    async fn start(dir: &Path, telegram: &Telegram, token: &str, more: Value) -> (Direct, Result<Value, RpcError>) {
        Direct::start_as(dir, telegram, token, more, false).await
    }

    /// Configured only to check the token (`check_only`), as `channel.check` does.
    async fn checking(dir: &Path, telegram: &Telegram, token: &str) -> (Direct, Result<Value, RpcError>) {
        Direct::start_as(dir, telegram, token, json!({}), true).await
    }

    async fn start_as(dir: &Path, telegram: &Telegram, token: &str, more: Value, check_only: bool) -> (Direct, Result<Value, RpcError>) {
        let program = programs().join("pill-telegram");
        let env = vec![("PATH".to_owned(), std::env::var("PATH").unwrap_or_default()), ("HOME".to_owned(), dir.display().to_string())];
        let (process, mut notified) = Process::start(Spawn { program: &program, args: &[], cwd: dir, env }).unwrap();
        let notes: Arc<Mutex<Vec<Note>>> = Arc::default();
        let kept = notes.clone();
        tokio::spawn(async move {
            while let Some(note) = notified.recv().await {
                kept.lock().unwrap().push(note);
            }
        });
        let mut params = configure(dir, telegram, token, &more);
        if check_only {
            params["check_only"] = json!(true);
        }
        let configured = process.call(method::CONFIGURE, params, Duration::from_secs(30)).await;
        (Direct { process, notes, dir: dir.to_path_buf() }, configured)
    }

    async fn call(&self, name: &str, params: Value) -> Result<Value, RpcError> {
        self.process.call(name, params, Duration::from_secs(30)).await
    }

    async fn send(&self, send: Send) -> Result<Value, RpcError> {
        self.call(method::SEND, serde_json::to_value(send).unwrap()).await
    }

    fn notes(&self, name: &str) -> Vec<Value> {
        self.notes.lock().unwrap().iter().filter(|note| note.method == name).map(|note| note.params.clone()).collect()
    }

    fn received(&self) -> Vec<Received> {
        self.notes(method::RECEIVED).into_iter().map(|params| serde_json::from_value(params).unwrap()).collect()
    }

    fn healths(&self) -> Vec<Health> {
        self.notes(method::HEALTH_CHANGED).into_iter().map(|params| serde_json::from_value(params).unwrap()).collect()
    }

    async fn health(&self) -> Health {
        serde_json::from_value(self.call(method::HEALTH, json!({})).await.unwrap()).unwrap()
    }

    fn kept(&self, name: &str) -> Value {
        serde_json::from_slice(&std::fs::read(self.dir.join("data").join(name)).unwrap_or_default()).unwrap_or(Value::Null)
    }

    async fn stop(&self) {
        assert!(self.process.stop(Duration::from_secs(5)).await, "it stops when asked");
    }
}

async fn direct(name: &str, telegram: &Telegram) -> Direct {
    direct_with(name, telegram, json!({})).await
}

async fn direct_with(name: &str, telegram: &Telegram, more: Value) -> Direct {
    let dir = scratch(&format!("telegram-{name}"));
    let (plugin, configured) = Direct::start(&dir, telegram, TOKEN, more).await;
    configured.unwrap();
    plugin
}

fn send_text(words: &str) -> Send {
    Send::to(person(), vec![Part::text(words)])
}

fn with_buttons(send: Send, labels: &[(&str, &str)]) -> Send {
    Send { buttons: labels.iter().map(|(id, label)| Button { id: (*id).into(), label: (*label).into() }).collect(), ..send }
}

/// The tokens of a keyboard, row by row.
fn tokens(markup: &Value) -> Vec<(String, String)> {
    markup["inline_keyboard"].as_array().into_iter().flatten().flat_map(|row| row.as_array().cloned().unwrap_or_default()).map(|button| (button["text"].as_str().unwrap().to_owned(), button["callback_data"].as_str().unwrap().to_owned())).collect()
}

/// The message number in an id this plugin gave.
fn number(id: &Value) -> i64 {
    id.as_str().unwrap().rsplit(':').next().unwrap().parse().unwrap()
}

// --- the plugin as the host runs it ---------------------------------------------------

#[derive(Default)]
struct Kept {
    token: String,
    received: Mutex<Vec<Received>>,
    health: Mutex<Vec<Health>>,
}

impl Book for Kept {
    fn channels(&self) -> Fut<'_, Result<Vec<ChannelSpec>, String>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn secret(&self, name: &str) -> Option<String> {
        (name == "token").then(|| self.token.clone())
    }

    fn received(&self, _channel: &str, received: Received) -> Fut<'_, Result<(), String>> {
        self.received.lock().unwrap().push(received);
        Box::pin(async { Ok(()) })
    }

    fn health(&self, _channel: &str, health: Health, _next: Option<Duration>) -> Fut<'_, ()> {
        self.health.lock().unwrap().push(health);
        Box::pin(async {})
    }
}

struct Hosted {
    host: Arc<Host>,
    kept: Arc<Kept>,
    health: Health,
    data: PathBuf,
}

impl Hosted {
    fn received(&self) -> Vec<Received> {
        self.kept.received.lock().unwrap().clone()
    }
}

async fn hosted(name: &str, telegram: &Telegram, token: &str) -> Hosted {
    let dir = scratch(&format!("telegram-hosted-{name}"));
    let mut channel = spec(CHANNEL, &pill_dir().join("plugins/telegram"), &dir);
    channel.approved = allow(channel.approved, "127.0.0.1");
    channel.settings = settings(telegram, &json!({}));
    channel.secrets = vec![("bot_token".into(), "token".into())];
    let data = channel.data_dir.clone();
    let kept = Arc::new(Kept { token: token.into(), ..Kept::default() });
    let options = Options { built_in_programs: vec![programs()], call_wait: Duration::from_secs(10), check_every: None, restart: false, ..Options::default() };
    let host = Host::new(kept.clone(), options);
    let health = host.start(channel).await.unwrap();
    Hosted { host, kept, health, data }
}

// --- the package ---------------------------------------------------------------------

#[test]
fn the_package_is_sound_built_in_texting_native_and_takes_no_webhooks() {
    let dir = pill_dir().join("plugins/telegram");
    let package = Package::open(&dir).unwrap();
    assert_eq!(package.manifest.check(Some(&dir)), Vec::<String>::new());
    let manifest = package.manifest;
    assert!(manifest.built_in && manifest.id == "dev.pill.telegram" && manifest.run.command == "pill-telegram" && manifest.spec == 2);
    assert_eq!(manifest.setup_url.as_deref(), Some("https://t.me/BotFather"));
    let caps = &manifest.capabilities;
    assert_eq!(caps.inbound, Some(Inbound::Poll), "it polls; nothing posts to it");
    assert!(manifest.webhook_secret().is_none() && !manifest.permissions.public_webhook);
    assert_eq!((caps.audience, caps.reaches()), (Audience::Groups, Audience::Groups));
    assert_eq!(caps.conversation_kinds(), vec![ConversationKind::Direct, ConversationKind::Group]);
    for feature in [Feature::Typing, Feature::Reaction, Feature::ReplyTo, Feature::Buttons, Feature::Edit, Feature::Delete] {
        assert!(caps.has(ConversationKind::Direct, feature) && caps.has(ConversationKind::Group, feature), "{}", feature.as_str());
    }
    assert!(!caps.has(ConversationKind::Direct, Feature::ReadReceipt), "a bot sees no read receipts");
    assert!(caps.backfill && caps.emits.is_empty());
    assert!(caps.send.contains(&PartKind::VoiceNote) && caps.send.contains(&PartKind::Reaction) && caps.send.contains(&PartKind::Location));
    assert_eq!(caps.limits.media_bytes, Some(20_000_000), "Telegram's 20 MB, in decimal");
    assert!(caps.limits.takes_mime("application/zip"));
    assert!(manifest.address_ok(Address::UserId, "100001").is_ok() && manifest.address_ok(Address::UserId, "-100").is_err() && manifest.address_ok(Address::UserId, "0123").is_err());
    assert!(manifest.address_ok(Address::GroupId, "-100200300400").is_ok() && manifest.address_ok(Address::GroupId, "100").is_err() && manifest.address_ok(Address::GroupId, "-0012").is_err());
    assert_eq!(manifest.permissions.network, vec!["api.telegram.org".to_owned()]);
    assert_eq!(manifest.auth.iter().map(|field| (field.name.as_str(), field.kind, field.required)).collect::<Vec<_>>(), vec![("bot_token", AuthKind::Secret, true), ("owner", AuthKind::Pairing, false)]);
    assert!(manifest.features.contains(&"pairing".to_owned()));
    assert!(caps.profile_photo, "it sets the bot's profile photo");
}

// --- configure and the long poll -------------------------------------------------------

#[tokio::test]
async fn configure_checks_the_token_removes_a_webhook_and_a_fresh_channel_keeps_a_floor() {
    let telegram = Telegram::start();
    let run = hosted("fresh", &telegram, TOKEN).await;
    assert_eq!(run.health.state, HealthState::Ok, "{:?}", run.health);
    // What the token signs in to: the bot, its id and where to chat with it.
    assert_eq!(run.health.account_label.as_deref(), Some(&*format!("@{BOT_NAME}")), "{:?}", run.health);
    assert_eq!(run.health.own_address, Some(Target { kind: Address::UserId, address: BOT_ID.to_string() }));
    assert_eq!(run.health.chat_url.as_deref(), Some(&*format!("https://t.me/{BOT_NAME}")));
    assert_eq!(run.health.error_kind, None);
    let first = until("a long poll", || telegram.polls().into_iter().next()).await;
    let calls: Vec<String> = telegram.seen().iter().map(|seen| seen.call.clone()).collect();
    assert_eq!(calls[..3], ["getMe", "deleteWebhook", "getUpdates"], "the token checked, the webhook gone, then the poll");
    assert_eq!(telegram.bodies("deleteWebhook")[0], json!({ "drop_pending_updates": false }), "updates waiting are kept");
    assert!(telegram.calls("getMe")[0].path.starts_with(&format!("/bot{TOKEN}/")), "the token goes in the path, as Telegram wants");
    let cursor: Value = serde_json::from_slice(&std::fs::read(run.data.join("cursor.json")).unwrap()).unwrap();
    let floor = cursor["floor_ms"].as_i64().expect("a fresh channel keeps its floor");
    assert!((now_s() * 1000 - floor - 5_000).abs() < 10_000, "made now, less 5 s: {floor}");
    assert_eq!(first, json!({ "limit": 100, "timeout": 1, "allowed_updates": ["message", "edited_message", "callback_query", "message_reaction"] }), "no offset until Telegram gives one");
    run.host.stop(CHANNEL).await;
}

#[tokio::test]
async fn a_refused_token_needs_setup_in_words_that_never_hold_it() {
    for (name, token) in [("revoked", "123456:WRONG_synthetic-token"), ("not-found", "404404:REVOKED_synthetic-token")] {
        let telegram = Telegram::start();
        let run = hosted(name, &telegram, token).await;
        assert_eq!(run.health.state, HealthState::NeedsSetup, "{name}: {:?}", run.health);
        let reason = run.health.reason.clone().unwrap_or_default();
        assert!(reason.contains("Invalid or revoked Telegram bot token") && !reason.contains(token) && clean(&reason), "{reason}");
        assert_eq!((run.health.error_kind.as_deref(), run.health.invalid.clone()), (Some("auth_failed"), vec!["bot_token".to_owned()]), "{name}: {:?}", run.health);
        assert!(telegram.calls("deleteWebhook").is_empty(), "nothing more with a token refused");
        let send = run.host.send(CHANNEL, Send::to(person(), vec![Part::text("hello")])).await.unwrap_err();
        assert_eq!(send.code, code::AUTH_FAILED, "{name}: {send:?}");
        assert!(!send.message.contains(token), "{send:?}");
        for health in run.kept.health.lock().unwrap().iter() {
            assert!(!health.reason.as_deref().unwrap_or_default().contains(token));
        }
        run.host.stop(CHANNEL).await;
    }
}

#[tokio::test]
async fn configure_refuses_a_token_that_is_not_one_line_and_plain_http_but_on_this_machine() {
    let telegram = Telegram::start();
    for (name, token, base) in [("spaced", "123456:TEST synthetic", None), ("newline", "123456:TEST\nsynthetic", None), ("path", "123456:../x", None), ("plain-http", TOKEN, Some("http://api.telegram.org"))] {
        let dir = scratch(&format!("telegram-refused-{name}"));
        let more = base.map_or(json!({}), |base| json!({ "base_url": base }));
        let (plugin, configured) = Direct::start(&dir, &telegram, token, more).await;
        let refused = configured.unwrap_err();
        assert_eq!(refused.code, code::INVALID_PARAMS, "{name}: {refused:?}");
        assert!(!refused.message.contains("synthetic"), "{refused:?}");
        plugin.stop().await;
    }
    assert!(telegram.seen().is_empty());
    // No token: set up first, and nothing asked.
    let dir = scratch("telegram-no-token");
    let (plugin, configured) = Direct::start(&dir, &telegram, "", json!({})).await;
    configured.unwrap();
    let health = plugin.health().await;
    assert_eq!((health.state, health.reason.as_deref()), (HealthState::NeedsSetup, Some("the Telegram bot token is not set")));
    assert_eq!(plugin.send(send_text("hello")).await.unwrap_err().code, code::AUTH_FAILED);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(telegram.seen().is_empty());
    plugin.stop().await;
}

#[tokio::test]
async fn messages_in_dms_and_groups_come_in_through_the_host_once_with_their_conversation() {
    let telegram = Telegram::start();
    let run = hosted("inbound", &telegram, TOKEN).await;
    let t = now_s();
    let mut quoted = dm(1, "hello", t);
    quoted["reply_to_message"] = json!({ "message_id": 501, "date": t, "chat": sam_chat(), "text": "earlier" });
    let mut edited = dm(1, "hello again", t);
    edited["edit_date"] = json!(t + 2);
    let photo = json!({ "message_id": 3, "date": t + 3, "chat": sam_chat(), "from": sam(), "caption": "look",
        "photo": [{ "file_id": "photo-small", "file_unique_id": "a", "width": 90, "height": 90, "file_size": 1000 }, { "file_id": "photo-big", "file_unique_id": "b", "width": 1280, "height": 960, "file_size": 90000 }] });
    let voice = json!({ "message_id": 4, "date": t + 4, "chat": sam_chat(), "from": sam(), "voice": { "file_id": "voice-1", "file_unique_id": "c", "duration": 3, "mime_type": "audio/ogg", "file_size": 4000 } });
    let document = json!({ "message_id": 5, "date": t + 5, "chat": sam_chat(), "from": sam(), "document": { "file_id": "doc-1", "file_unique_id": "d", "file_name": "report.pdf", "mime_type": "application/pdf", "file_size": 3 } });
    let place = json!({ "message_id": 6, "date": t + 6, "chat": sam_chat(), "from": sam(), "location": { "latitude": 25.2048, "longitude": 55.2708 } });
    let own = json!({ "message_id": 7, "date": t + 7, "chat": sam_chat(), "from": { "id": BOT_ID, "is_bot": true, "first_name": "Pill Test" }, "text": "mine" });
    let channel = json!({ "message_id": 8, "date": t + 8, "chat": { "id": -100_999, "type": "channel", "title": "News" }, "from": sam(), "text": "a post" });
    let sticker = json!({ "message_id": 9, "date": t + 9, "chat": sam_chat(), "from": sam(), "sticker": { "file_id": "sticker-1", "file_unique_id": "e", "width": 512, "height": 512, "is_animated": false, "is_video": false } });
    telegram.updates(vec![
        update(1, "message", quoted),
        update(2, "message", said_in_group(2, "hi all", t + 1)),
        update(3, "edited_message", edited),
        update(4, "message", photo),
        update(5, "message", voice),
        update(6, "message", document),
        update(7, "message", place),
        update(8, "message", own),
        update(9, "message", channel),
        update(10, "message", sticker),
        update(11, "message", json!({ "message_id": 10, "date": t + 10, "chat": group_chat(), "from": { "id": 1_087_968_824, "is_bot": true, "first_name": "Group" }, "sender_chat": group_chat(), "text": "as the group" })),
    ]);
    let got = until("eight messages", || Some(run.received()).filter(|got| got.len() >= 8)).await;
    let ids: Vec<&str> = got.iter().map(|got| got.id.as_deref().unwrap()).collect();
    assert!(ids[2].starts_with(&format!("{}:edit:{}:", mid(PERSON, 1), t + 2)), "{}", ids[2]);
    let expected = [mid(PERSON, 1), mid(GROUP, 2), ids[2].to_owned(), mid(PERSON, 3), mid(PERSON, 4), mid(PERSON, 5), mid(PERSON, 6), mid(PERSON, 9)];
    assert_eq!(ids, expected.iter().map(String::as_str).collect::<Vec<_>>(), "never the bot's own, a channel's post, or one sent as a chat");
    assert_eq!((got[0].at, got[0].reply_to.clone(), got[0].from_name.as_deref()), (t * 1000, Some(mid(PERSON, 501)), Some("Sam Example (@sam_example)")));
    assert_eq!(got[0].from, person());
    assert_eq!(got[0].conversation.as_ref().map(|conversation| (conversation.kind, conversation.key.clone())), Some((ConversationKind::Direct, Some("100001".into()))));
    let in_the_group = got[1].conversation.clone().unwrap();
    assert_eq!((in_the_group.kind, in_the_group.key.as_deref(), in_the_group.name.as_deref()), (ConversationKind::Group, Some("-100200300400"), Some("Example Group")));
    assert_eq!(got[1].from, person(), "a group message is from the person who said it");
    assert_eq!((got[2].event, got[2].parts[0].text.as_deref(), got[2].parts[0].to.as_deref()), (InboundEvent::Edit, Some("hello again"), Some(mid(PERSON, 1).as_str())));
    let kinds = |n: usize| got[n].parts.iter().map(|part| part.kind).collect::<Vec<_>>();
    assert_eq!(kinds(3), vec![PartKind::Image, PartKind::Text]);
    assert_eq!((got[3].parts[0].media_ref.as_deref(), got[3].parts[0].size), (Some("photo-big"), Some(90_000)), "the largest size, by its file_id");
    assert_eq!((kinds(4), got[4].parts[0].mime.as_deref()), (vec![PartKind::VoiceNote], Some("audio/ogg")));
    assert_eq!((kinds(5), got[5].parts[0].name.as_deref()), (vec![PartKind::File], Some("report.pdf")));
    assert_eq!((kinds(6), got[6].parts[0].lat, got[6].parts[0].lon), (vec![PartKind::Location], Some(25.2048), Some(55.2708)));
    assert_eq!((kinds(7), got[7].parts[0].mime.as_deref()), (vec![PartKind::Image], Some("image/webp")));
    // The same message again is passed on once.
    telegram.updates(vec![update(12, "message", dm(1, "hello", t)), update(13, "message", dm(10, "again", t + 20))]);
    until("the new one", || run.received().into_iter().find(|got| got.id == Some(mid(PERSON, 10)))).await;
    assert_eq!(run.received().iter().filter(|got| got.id == Some(mid(PERSON, 1))).count(), 1);
    let next = until("a poll from 14", || telegram.polls().into_iter().find(|poll| poll["offset"] == 14)).await;
    assert_eq!(next["limit"], 100);
    run.host.stop(CHANNEL).await;
}

#[tokio::test]
async fn a_fresh_channel_skips_what_came_before_it_until_a_poll_finds_nothing_waiting() {
    let telegram = Telegram::start();
    let plugin = direct("floor", &telegram).await;
    until("a first poll", || telegram.polls().into_iter().next()).await;
    let reaction_before = update(3, "message_reaction", json!({ "chat": sam_chat(), "message_id": 1, "user": sam(), "date": 1_000, "old_reaction": [], "new_reaction": [{ "type": "emoji", "emoji": "👍" }] }));
    telegram.updates(vec![update(1, "message", dm(1, "from before the channel", 1_000)), update(2, "message", dm(2, "hello", now_s())), reaction_before]);
    let got = until("the new message", || plugin.received().first().cloned()).await;
    assert_eq!(got.id, Some(mid(PERSON, 2)));
    until("a poll from 4", || telegram.polls().into_iter().find(|poll| poll["offset"] == 4)).await;
    assert_eq!(plugin.received().len(), 1, "what came before the floor is skipped, reactions too");
    // Caught up: the floor goes, so a clock that ran fast never skips anything after.
    until("the floor gone", || plugin.kept("cursor.json").get("floor_ms").is_none().then_some(())).await;
    assert_eq!(plugin.kept("cursor.json")["next_offset"], 4);
    telegram.updates(vec![update(4, "message", dm(3, "sent while the clock was off", now_s() - 3_600))]);
    until("the late one", || plugin.received().into_iter().find(|got| got.id == Some(mid(PERSON, 3)))).await;
    // Skipped, never seen: a backfill does not have it either.
    let answer = plugin.call(method::BACKFILL, json!({ "since": 0 })).await.unwrap();
    assert_eq!(answer["received"].as_array().unwrap().len(), 2);
    plugin.stop().await;
}

#[tokio::test]
async fn the_offset_the_recent_messages_and_the_buttons_sent_survive_a_restart() {
    let telegram = Telegram::start();
    let dir = scratch("telegram-restart");
    let (first, configured) = Direct::start(&dir, &telegram, TOKEN, json!({})).await;
    configured.unwrap();
    telegram.updates(vec![update(41, "message", dm(41, "hello", now_s()))]);
    until("the message", || first.received().first().cloned()).await;
    until("the offset kept", || (first.kept("cursor.json")["next_offset"] == 42).then_some(())).await;
    let sent = first.send(with_buttons(send_text("Shall I?"), &[("yes", "Yes"), ("no", "No")])).await.unwrap();
    let keyboard = tokens(&telegram.bodies("sendMessage")[0]["reply_markup"]);
    assert_eq!(first.kept("callbacks.json").as_array().map(Vec::len), Some(2), "the buttons are kept on disk");
    first.stop().await;
    let polls_before = telegram.polls().len();
    let (second, configured) = Direct::start(&dir, &telegram, TOKEN, json!({})).await;
    configured.unwrap();
    let resumed = until("the first live poll", || telegram.polls().into_iter().nth(polls_before)).await;
    assert_eq!(resumed["offset"], 42, "it goes on from where it was");
    // A tap on a button sent before the restart is still known.
    telegram.updates(vec![tap(42, "q-restart", &keyboard[1].1, PERSON, number(&sent["id"]))]);
    let got = until("the tap", || second.received().first().cloned()).await;
    assert_eq!((got.parts[0].text.as_deref(), got.reply_to.as_deref()), (Some("No"), sent["id"].as_str()));
    // A backfill after the restart still has what came in, from recent.json.
    let answer = second.call(method::BACKFILL, json!({ "since": 0 })).await.unwrap();
    assert_eq!(answer["received"][0]["id"], mid(PERSON, 41));
    second.stop().await;
}

#[tokio::test]
async fn a_cursor_there_and_unreadable_is_never_written_over_nor_taken_for_a_fresh_channel() {
    let telegram = Telegram::start();
    // A folder where cursor.json is: there, and not readable as a file.
    let dir = scratch("telegram-unreadable-cursor");
    std::fs::create_dir_all(dir.join("data/cursor.json")).unwrap();
    let (plugin, configured) = Direct::start(&dir, &telegram, TOKEN, json!({})).await;
    configured.unwrap();
    until("the cursor said", || plugin.healths().into_iter().find(|health| health.state == HealthState::Degraded && health.reason.as_deref().unwrap_or_default().contains("cursor.json could not be read"))).await;
    telegram.updates(vec![update(5, "message", dm(5, "from a while ago", 1_000))]);
    until("the old message, with no floor", || plugin.received().first().cloned()).await;
    until("a poll from 6", || telegram.polls().into_iter().find(|poll| poll["offset"] == 6)).await;
    // Still said after several good polls: the offset is not being kept.
    let polls = telegram.polls().len();
    until("three more polls", || (telegram.polls().len() >= polls + 3).then_some(())).await;
    let health = plugin.health().await;
    assert_eq!(health.state, HealthState::Degraded, "{health:?}");
    assert!(health.reason.as_deref().unwrap_or_default().contains("cursor.json could not be read"), "{health:?}");
    assert!(!plugin.healths().iter().any(|health| health.state == HealthState::Ok), "never Ok while the offset cannot be kept: {:?}", plugin.healths());
    assert!(dir.join("data/cursor.json").is_dir(), "left as it was");
    plugin.stop().await;
    // A damaged one: kept aside, and not a fresh channel either.
    let telegram = Telegram::start();
    let dir = scratch("telegram-damaged-cursor");
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(dir.join("data/cursor.json"), b"{not json").unwrap();
    let (plugin, configured) = Direct::start(&dir, &telegram, TOKEN, json!({})).await;
    configured.unwrap();
    assert_eq!(std::fs::read(dir.join("data/cursor.json.unreadable")).unwrap(), b"{not json");
    assert!(plugin.kept("cursor.json").get("floor_ms").is_none());
    plugin.stop().await;
}

#[tokio::test]
async fn another_poller_or_a_webhook_backs_the_poll_off_says_so_and_it_recovers() {
    let telegram = Telegram::start();
    telegram.state().busy = 1000;
    let plugin = direct("replaced", &telegram).await;
    let degraded = until("degraded health", || plugin.healths().into_iter().find(|health| health.state == HealthState::Degraded)).await;
    assert!(degraded.reason.as_deref().unwrap_or_default().contains("another program is polling this Telegram bot token"), "{degraded:?}");
    assert_eq!(degraded.error_kind.as_deref(), Some("conflict_in_use"), "{degraded:?}");
    let since = telegram.polls().len();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let tried = telegram.polls().len() - since;
    assert!(tried <= 6, "it backs off instead of asking again at once: {tried} polls in 1.5 s");
    telegram.state().busy = 0;
    until("health back to ok", || plugin.healths().last().filter(|health| health.state == HealthState::Ok).cloned()).await;
    plugin.stop().await;
    // A webhook set meanwhile: said, removed again, and polling goes on.
    let telegram = Telegram::start();
    telegram.state().hooked = 1;
    let plugin = direct("webhook", &telegram).await;
    until("the webhook said", || plugin.healths().into_iter().find(|health| health.reason.as_deref().unwrap_or_default().contains("webhook"))).await;
    until("the webhook removed again", || (telegram.calls("deleteWebhook").len() >= 2).then_some(())).await;
    until("health back to ok", || plugin.healths().last().filter(|health| health.state == HealthState::Ok).cloned()).await;
    plugin.stop().await;
}

#[tokio::test]
async fn a_429_or_a_server_error_on_the_poll_asks_again_later_from_the_same_offset() {
    let telegram = Telegram::start();
    let plugin = direct("poll-errors", &telegram).await;
    telegram.updates(vec![update(30, "message", dm(30, "first", now_s()))]);
    until("the offset kept", || (plugin.kept("cursor.json")["next_offset"] == 31).then_some(())).await;
    telegram.push(429, limited(1));
    telegram.push(500, refused(500, "Internal Server Error"));
    telegram.updates(vec![update(31, "message", dm(31, "made it", now_s()))]);
    until("the message after the errors", || plugin.received().into_iter().find(|got| got.id == Some(mid(PERSON, 31)))).await;
    let from_31: Vec<Seen> = telegram.calls("getUpdates").into_iter().filter(|poll| poll.json()["offset"] == 31).collect();
    assert!(from_31.len() >= 3, "each try asks from the same offset: {}", from_31.len());
    let gap = from_31[1].at.duration_since(from_31[0].at);
    assert!(gap >= Duration::from_millis(950), "retry_after is honoured: {gap:?}");
    // The words are plain; the status is in the detail.
    assert!(plugin.healths().iter().any(|health| health.state == HealthState::Degraded && health.reason.as_deref().unwrap_or_default().contains("slow down") && health.detail.as_deref().unwrap_or_default().contains("429")));
    assert!(plugin.healths().iter().filter_map(|health| health.reason.as_deref()).all(|reason| !reason.contains("429") && !reason.contains("500") && !reason.contains("409")), "{:?}", plugin.healths());
    assert!(plugin.healths().iter().any(|health| health.error_kind.as_deref() == Some("rate_limited") && health.retry_after_ms == Some(1000)), "{:?}", plugin.healths());
    assert!(plugin.healths().iter().any(|health| health.error_kind.as_deref() == Some("provider_error")), "{:?}", plugin.healths());
    assert!(plugin.healths().iter().any(|health| health.state == HealthState::Degraded && health.error_kind.as_deref() == Some("provider_error") && health.detail.as_deref().unwrap_or_default().contains("500")));
    until("health back to ok", || plugin.healths().last().filter(|health| health.state == HealthState::Ok).cloned()).await;
    plugin.stop().await;
}

// --- pairing --------------------------------------------------------------------------

#[tokio::test]
async fn one_start_in_a_private_chat_claims_the_bot_and_nothing_else_does() {
    let telegram = Telegram::start();
    let run = hosted("pairing", &telegram, TOKEN).await;
    let pairing = run.host.pair_start(CHANNEL).await.unwrap();
    assert_eq!(pairing.kind, "link");
    let nonce = pairing.value.strip_prefix(format!("https://t.me/{BOT_NAME}?start=").as_str()).expect("a link to the bot").to_owned();
    assert!(nonce.starts_with("pill_") && nonce.len() == 29 && nonce[5..].bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'), "{nonce}");
    assert_eq!(pairing.code.as_deref(), Some(&*format!("/start {nonce}")));
    assert_eq!(pairing.to.as_deref(), Some(&*format!("@{BOT_NAME}")), "where the member goes");
    let host = run.host.clone();
    let finishing = tokio::spawn(async move { host.pair_finish(CHANNEL).await });
    let t = now_s();
    // A wrong guess, in private or in a group: neither claims, and neither uses the link up.
    telegram.updates(vec![update(1, "message", dm(1, "/start pill_AAAAAAAAAAAAAAAAAAAAAAAA", t)), update(2, "message", said_in_group(2, "/start pill_BBBBBBBBBBBBBBBBBBBBBBBB", t))]);
    until("both as messages", || Some(run.received()).filter(|got| got.len() >= 2)).await;
    assert!(!finishing.is_finished());
    telegram.updates(vec![update(3, "message", dm(3, &format!("/start@{BOT_NAME} {nonce}"), t))]);
    let paired = tokio::time::timeout(Duration::from_secs(10), finishing).await.unwrap().unwrap().unwrap();
    assert!(paired.paired);
    assert_eq!(paired.member_address, Some(person()));
    assert_eq!(paired.own_address, Some(Target { kind: Address::UserId, address: BOT_ID.to_string() }));
    assert_eq!(paired.label.as_deref(), Some("Sam Example (@sam_example)"));
    assert_eq!(paired.chat_url.as_deref(), Some(&*format!("https://t.me/{BOT_NAME}")));
    assert!(!paired.voided);
    // Nothing is sent back on a claim: the agent says what it says.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(telegram.calls("sendMessage").is_empty(), "the plugin sends nothing on a claim");
    // Used once: the same /start again is a message like any other.
    telegram.updates(vec![update(4, "message", dm(4, &format!("/start {nonce}"), t))]);
    until("the replay as a message", || run.received().into_iter().find(|got| got.id == Some(mid(PERSON, 4)))).await;
    let ids: Vec<String> = run.received().iter().filter_map(|got| got.id.clone()).collect();
    assert_eq!(ids, [mid(PERSON, 1), mid(GROUP, 2), mid(PERSON, 4)], "the claim itself never comes in");
    let again = tokio::time::timeout(Duration::from_secs(5), run.host.pair_finish(CHANNEL)).await.unwrap().unwrap();
    assert!(!again.paired && again.member_address.is_none(), "no link given out: not paired");
    assert!(telegram.calls("sendMessage").is_empty(), "nothing sent, all told");
    run.host.stop(CHANNEL).await;
}

#[tokio::test]
async fn a_late_or_replaced_pairing_link_claims_nothing() {
    let telegram = Telegram::start();
    let plugin = direct_with("pairing-late", &telegram, json!({ "pair_ttl_ms": 300 })).await;
    let started = plugin.call(method::PAIR_START, json!({})).await.unwrap();
    let nonce = started["show"]["code"].as_str().unwrap().strip_prefix("/start ").unwrap().to_owned();
    tokio::time::sleep(Duration::from_millis(500)).await;
    telegram.updates(vec![update(1, "message", dm(1, &format!("/start {nonce}"), now_s()))]);
    until("a message like any other", || plugin.received().first().cloned()).await;
    let finished = plugin.call(method::PAIR_FINISH, json!({})).await.unwrap();
    assert_eq!(finished, json!({ "paired": false }));
    plugin.stop().await;
    // A new link replaces the old: the old one claims nothing.
    let telegram = Telegram::start();
    let plugin = direct("pairing-replaced", &telegram).await;
    let old = plugin.call(method::PAIR_START, json!({})).await.unwrap()["show"]["code"].as_str().unwrap().to_owned();
    let new = plugin.call(method::PAIR_START, json!({})).await.unwrap()["show"]["code"].as_str().unwrap().to_owned();
    assert_ne!(old, new, "a fresh nonce each time");
    telegram.updates(vec![update(2, "message", dm(2, &old, now_s()))]);
    until("the old link as a message", || plugin.received().first().cloned()).await;
    telegram.updates(vec![update(3, "message", dm(3, &new, now_s()))]);
    let finished = plugin.call(method::PAIR_FINISH, json!({})).await.unwrap();
    assert_eq!(finished["paired"], true);
    assert_eq!(finished["member_address"], json!({ "kind": "user_id", "address": "100001" }));
    plugin.stop().await;
}

#[tokio::test]
async fn the_right_nonce_posted_in_a_group_voids_the_link_and_claims_nothing() {
    let telegram = Telegram::start();
    let plugin = direct("pairing-group", &telegram).await;
    let code = plugin.call(method::PAIR_START, json!({})).await.unwrap()["show"]["code"].as_str().unwrap().to_owned();
    let process = plugin.process.clone();
    let finishing = tokio::spawn(async move { process.call(method::PAIR_FINISH, json!({}), Duration::from_secs(30)).await });
    let t = now_s();
    telegram.updates(vec![update(1, "message", said_in_group(1, "/start pill_AAAAAAAAAAAAAAAAAAAAAAAA", t))]);
    until("the wrong guess as a message", || plugin.received().first().cloned()).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!finishing.is_finished(), "a wrong guess in a group leaves the link as it was");
    telegram.updates(vec![update(2, "message", said_in_group(2, &format!("/start@{BOT_NAME} {}", code.strip_prefix("/start ").unwrap()), t))]);
    let finished = tokio::time::timeout(Duration::from_secs(5), finishing).await.unwrap().unwrap().unwrap();
    assert_eq!(finished, json!({ "paired": false, "voided": true, "reason": VOIDED_IN_GROUP, "chat_url": format!("https://t.me/{BOT_NAME}") }), "voided, and the waiting pair_finish hears so at once, with why");
    // Anyone in the group saw it: in private it now claims nothing.
    telegram.updates(vec![update(3, "message", dm(3, &code, t))]);
    until("the late claim as a message", || plugin.received().into_iter().find(|got| got.id == Some(mid(PERSON, 3)))).await;
    assert_eq!(plugin.received().len(), 3, "both group messages and the private one come in as messages");
    assert!(telegram.calls("sendMessage").is_empty());
    assert_eq!(plugin.call(method::PAIR_FINISH, json!({})).await.unwrap(), json!({ "paired": false }));
    plugin.stop().await;
}

/// The claim kept in `cursor.json` before anyone hears of it: a restart
/// that reads the `/start <nonce>` again (the poll stopped before its
/// offset was confirmed) never passes it on, nor does a backfill, and
/// nothing is ever sent back.
#[tokio::test]
async fn a_claim_read_again_after_a_restart_is_never_passed_on() {
    let telegram = Telegram::start();
    let dir = scratch("telegram-pairing-restart");
    let (first, configured) = Direct::start(&dir, &telegram, TOKEN, json!({})).await;
    configured.unwrap();
    let code = first.call(method::PAIR_START, json!({})).await.unwrap()["show"]["code"].as_str().unwrap().to_owned();
    let t = now_s();
    let claim = update(7, "message", dm(7, &code, t));
    telegram.updates(vec![claim.clone()]);
    let finished = first.call(method::PAIR_FINISH, json!({})).await.unwrap();
    assert_eq!(finished["paired"], true, "{finished}");
    let kept = until("the claim kept", || Some(first.kept("cursor.json")).filter(|cursor| cursor["swallowed"].as_array().is_some_and(|all| !all.is_empty()))).await;
    assert_eq!(kept["swallowed"][0][0], mid(PERSON, 7), "{kept}");
    first.stop().await;
    // The offset as if the claim's poll never confirmed it.
    let mut cursor = first.kept("cursor.json");
    cursor["next_offset"] = json!(7);
    std::fs::write(dir.join("data/cursor.json"), cursor.to_string()).unwrap();
    // Started again on the same folder: Telegram gives the claim again,
    // and a message after it.
    let (again, configured) = Direct::start(&dir, &telegram, TOKEN, json!({})).await;
    configured.unwrap();
    telegram.updates(vec![claim, update(8, "message", dm(8, "hello", t))]);
    until("the message after the claim", || again.received().into_iter().find(|got| got.id == Some(mid(PERSON, 8)))).await;
    let ids: Vec<String> = again.received().iter().filter_map(|got| got.id.clone()).collect();
    assert_eq!(ids, [mid(PERSON, 8)], "the claim never comes in");
    let backfilled = again.call(method::BACKFILL, json!({ "since": 0 })).await.unwrap();
    assert!(!backfilled.to_string().contains(&code), "nor through a backfill: {backfilled}");
    assert!(telegram.calls("sendMessage").is_empty(), "nothing is ever sent back");
    again.stop().await;
}

#[tokio::test]
async fn a_cancelled_pairing_link_claims_nothing_and_the_waiting_finish_hears_so_at_once() {
    let telegram = Telegram::start();
    let plugin = direct("pairing-cancelled", &telegram).await;
    // Nothing given out: nothing to cancel, and no error.
    assert_eq!(plugin.call(method::PAIR_CANCEL, json!({})).await.unwrap(), json!({}));
    let code = plugin.call(method::PAIR_START, json!({})).await.unwrap()["show"]["code"].as_str().unwrap().to_owned();
    let process = plugin.process.clone();
    let finishing = tokio::spawn(async move { process.call(method::PAIR_FINISH, json!({}), Duration::from_secs(30)).await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!finishing.is_finished(), "a finish waits on the link");
    assert_eq!(plugin.call(method::PAIR_CANCEL, json!({})).await.unwrap(), json!({}));
    let finished = tokio::time::timeout(Duration::from_secs(5), finishing).await.unwrap().unwrap().unwrap();
    assert_eq!(finished, json!({ "paired": false }), "cancelled, and the waiting pair_finish hears so at once");
    // The link tapped after: a message like any other, never a claim.
    telegram.updates(vec![update(1, "message", dm(1, &code, now_s()))]);
    until("the late claim as a message", || plugin.received().into_iter().find(|got| got.id == Some(mid(PERSON, 1)))).await;
    assert!(telegram.calls("sendMessage").is_empty(), "nothing is sent");
    assert_eq!(plugin.call(method::PAIR_FINISH, json!({})).await.unwrap(), json!({ "paired": false }));
    // Cancelled twice: the same.
    assert_eq!(plugin.call(method::PAIR_CANCEL, json!({})).await.unwrap(), json!({}));
    // A link given out after pairs as ever.
    let fresh = plugin.call(method::PAIR_START, json!({})).await.unwrap()["show"]["code"].as_str().unwrap().to_owned();
    telegram.updates(vec![update(2, "message", dm(2, &fresh, now_s()))]);
    let finished = plugin.call(method::PAIR_FINISH, json!({})).await.unwrap();
    assert_eq!(finished["paired"], true, "{finished}");
    plugin.stop().await;
}

// --- a check ------------------------------------------------------------------------------

#[tokio::test]
async fn a_check_only_asks_telegram_who_the_bot_is_and_polls_removes_keeps_and_sends_nothing() {
    let telegram = Telegram::start();
    let dir = scratch("telegram-check-only");
    let (plugin, configured) = Direct::checking(&dir, &telegram, TOKEN).await;
    configured.unwrap();
    let health = plugin.health().await;
    assert_eq!((health.state, health.error_kind.as_deref()), (HealthState::Ok, None), "{health:?}");
    assert_eq!(health.account_label.as_deref(), Some(&*format!("@{BOT_NAME}")));
    assert_eq!(health.own_address, Some(Target { kind: Address::UserId, address: BOT_ID.to_string() }));
    assert_eq!(health.chat_url.as_deref(), Some(&*format!("https://t.me/{BOT_NAME}")));
    tokio::time::sleep(Duration::from_millis(600)).await;
    let calls: Vec<String> = telegram.seen().iter().map(|seen| seen.call.clone()).collect();
    assert_eq!(calls, ["getMe"], "no poll, no webhook removed, nothing sent");
    assert!(!dir.join("data").exists(), "nothing kept in its folder");
    plugin.stop().await;
    // A refused token: needs setup, the token named, never shown.
    let telegram = Telegram::start();
    let dir = scratch("telegram-check-only-refused");
    let (plugin, configured) = Direct::checking(&dir, &telegram, "123456:WRONG_synthetic-token").await;
    configured.unwrap();
    let health = plugin.health().await;
    assert_eq!((health.state, health.error_kind.as_deref(), health.invalid.clone()), (HealthState::NeedsSetup, Some("auth_failed"), vec!["bot_token".to_owned()]), "{health:?}");
    assert!(clean(health.reason.as_deref().unwrap_or_default()) && !health.reason.as_deref().unwrap_or_default().contains("WRONG"));
    assert_eq!(telegram.seen().iter().map(|seen| seen.call.clone()).collect::<Vec<_>>(), ["getMe"]);
    assert!(!dir.join("data").exists());
    plugin.stop().await;
    // Telegram not there at all: failing, and unreachable.
    let nowhere = Telegram { addr: "127.0.0.1:9".parse().unwrap(), state: Arc::new((Mutex::new(State::default()), Condvar::new())) };
    let dir = scratch("telegram-check-only-gone");
    let (plugin, configured) = Direct::start_as(&dir, &nowhere, TOKEN, json!({ "timeout_ms": 500 }), true).await;
    configured.unwrap();
    let health = plugin.health().await;
    assert_eq!((health.state, health.error_kind.as_deref()), (HealthState::Failing, Some("unreachable")), "{health:?}");
    plugin.stop().await;
}

// --- buttons ----------------------------------------------------------------------------

#[tokio::test]
async fn buttons_go_out_with_tokens_of_ours_and_a_tap_comes_back_as_its_label() {
    let telegram = Telegram::start();
    let plugin = direct("buttons", &telegram).await;
    let long_id = "x".repeat(64);
    let send = Send { reply_to: Some("100001:5".into()), ..with_buttons(send_text("Shall I book it?"), &[(long_id.as_str(), "Yes"), ("no", "No"), ("later", "Ask me again tomorrow morning")]) };
    let sent = plugin.send(send).await.unwrap();
    assert_eq!(sent["state"], "accepted");
    let message = number(&sent["id"]);
    assert_eq!(sent["id"], mid(PERSON, message));
    let body = &telegram.bodies("sendMessage")[0];
    assert_eq!(body["reply_parameters"], json!({ "message_id": 5, "allow_sending_without_reply": true }));
    let rows: Vec<usize> = body["reply_markup"]["inline_keyboard"].as_array().unwrap().iter().map(|row| row.as_array().unwrap().len()).collect();
    assert_eq!(rows, vec![2, 1], "short labels two to a row, a long one alone");
    let keyboard = tokens(&body["reply_markup"]);
    assert_eq!(keyboard.iter().map(|(label, _)| label.as_str()).collect::<Vec<_>>(), ["Yes", "No", "Ask me again tomorrow morning"]);
    for (_, token) in &keyboard {
        assert!(token.starts_with("cb:") && token.len() <= 64, "{token}");
        assert!(![long_id.as_str(), "no", "later"].contains(&token.as_str()), "never the caller's id");
    }
    // A tap: answered, its buttons taken off, and passed on as the label.
    telegram.updates(vec![tap(1, "q1", &keyboard[0].1, PERSON, message)]);
    let got = until("the tap", || plugin.received().first().cloned()).await;
    assert_eq!(got.parts, vec![Part::text("Yes")], "the label, never the id");
    assert_eq!((got.event, got.reply_to.as_deref(), got.from.clone()), (InboundEvent::Message, sent["id"].as_str(), person()));
    assert_eq!(got.conversation.map(|conversation| conversation.kind), Some(ConversationKind::Direct));
    // Passed on first, then its buttons taken off.
    until("the buttons taken off", || telegram.bodies("editMessageReplyMarkup").into_iter().next()).await;
    assert_eq!(telegram.bodies("editMessageReplyMarkup"), vec![json!({ "chat_id": PERSON, "message_id": message, "reply_markup": { "inline_keyboard": [] } })]);
    // Spent, forged, or another chat's: answered, and never passed on.
    let other = plugin.send(with_buttons(send_text("And this?"), &[("ok", "OK")])).await.unwrap();
    let other_token = tokens(&telegram.bodies("sendMessage")[1]["reply_markup"])[0].1.clone();
    telegram.updates(vec![
        tap(2, "q2", &keyboard[1].1, PERSON, message),
        tap(3, "q3", "cb:0000000000000000", PERSON, message),
        tap(4, "q4", "no", PERSON, message),
        tap(5, "q5", &other_token, GROUP, number(&other["id"])),
        tap(6, "q6", &other_token, PERSON, message),
        tap(7, "q7", &other_token, PERSON, number(&other["id"])),
    ]);
    until("the good tap", || plugin.received().into_iter().find(|got| got.parts[0].text.as_deref() == Some("OK"))).await;
    assert_eq!(plugin.received().len(), 2, "only the two taps on buttons this bot sent there");
    let answered: Vec<Value> = telegram.bodies("answerCallbackQuery").into_iter().map(|body| body["callback_query_id"].clone()).collect();
    assert_eq!(answered, ["q1", "q2", "q3", "q4", "q5", "q6", "q7"].map(Value::from), "every tap is answered");
    until("the second keyboard taken off", || (telegram.bodies("editMessageReplyMarkup").len() == 2).then_some(())).await;
    let kept = plugin.kept("callbacks.json");
    assert!(kept.as_array().unwrap().is_empty(), "both messages' buttons are spent: {kept}");
    // Over several messages: threaded on the first, buttons on the last.
    plugin.send(Send { reply_to: Some("100001:6".into()), ..with_buttons(send_text(&"word ".repeat(1200)), &[("done", "Done")]) }).await.unwrap();
    let pieces = &telegram.bodies("sendMessage")[2..];
    assert_eq!(pieces.len(), 2);
    assert!(pieces[0].get("reply_parameters").is_some() && pieces[0].get("reply_markup").is_none());
    assert!(pieces[1].get("reply_parameters").is_none() && pieces[1].get("reply_markup").is_some());
    plugin.stop().await;
}

#[tokio::test]
async fn buttons_work_in_a_group_and_a_tap_there_is_the_groups() {
    let telegram = Telegram::start();
    let plugin = direct("group-buttons", &telegram).await;
    let sent = plugin.send(Send { conversation: in_group(), ..with_buttons(Send::to(group(), vec![Part::text("Who is in?")]), &[("in", "I'm in")]) }).await.unwrap();
    assert_eq!(telegram.bodies("sendMessage")[0]["chat_id"], GROUP);
    assert!(sent["id"].as_str().unwrap().starts_with(&format!("{BOT_ID}:-100200300400:")));
    let token = tokens(&telegram.bodies("sendMessage")[0]["reply_markup"])[0].1.clone();
    telegram.updates(vec![tap(1, "qg", &token, GROUP, number(&sent["id"]))]);
    let got = until("the tap", || plugin.received().first().cloned()).await;
    let conversation = got.conversation.unwrap();
    assert_eq!((conversation.kind, conversation.key.as_deref(), conversation.name.as_deref()), (ConversationKind::Group, Some("-100200300400"), Some("Example Group")));
    assert_eq!((got.from, got.parts[0].text.as_deref()), (person(), Some("I'm in")));
    plugin.stop().await;
}

// --- edits, deletes, reactions, typing ---------------------------------------------------

#[tokio::test]
async fn edits_take_new_words_and_buttons_and_deletes_take_messages_back() {
    let telegram = Telegram::start();
    let plugin = direct("edit-delete", &telegram).await;
    let sent = plugin.send(send_text("To edit.")).await.unwrap();
    let id = sent["id"].as_str().unwrap().to_owned();
    let message = number(&sent["id"]);
    let edit = |text: &str, buttons: Vec<Button>| json!({ "to": person(), "id": id, "text": text, "buttons": buttons });
    plugin.call(method::EDIT, edit("Edited.", vec![Button { id: "confirm".into(), label: "Confirm".into() }])).await.unwrap();
    let body = telegram.bodies("editMessageText")[0].clone();
    assert_eq!((body["chat_id"].clone(), body["message_id"].clone(), body["text"].clone()), (json!(PERSON), json!(message), json!("Edited.")));
    let keyboard = tokens(&body["reply_markup"]);
    assert_eq!(keyboard[0].0, "Confirm");
    telegram.updates(vec![tap(1, "qe", &keyboard[0].1, PERSON, message)]);
    let got = until("the tap on the edited message", || plugin.received().first().cloned()).await;
    assert_eq!(got.parts[0].text.as_deref(), Some("Confirm"));
    // No buttons: the ones it had are taken off.
    plugin.call(method::EDIT, edit("Again.", Vec::new())).await.unwrap();
    assert_eq!(telegram.bodies("editMessageText")[1]["reply_markup"], json!({ "inline_keyboard": [] }));
    // The same words again: done already.
    telegram.script("editMessageText", 400, refused(400, "Bad Request: message is not modified: specified new message content and reply markup are exactly the same as a current content and reply markup of the message"));
    plugin.call(method::EDIT, edit("Again.", Vec::new())).await.unwrap();
    // An edit refused: its buttons were kept before it went, and are forgotten.
    telegram.script("editMessageText", 400, refused(400, "Bad Request: chat not found"));
    let refused_edit = plugin.call(method::EDIT, edit("Never.", vec![Button { id: "later".into(), label: "Later".into() }])).await.unwrap_err();
    assert_eq!(refused_edit.code, code::REFUSED);
    assert!(!plugin.kept("callbacks.json").to_string().contains("Later"), "{}", plugin.kept("callbacks.json"));
    // A file's words are its caption.
    telegram.script("editMessageText", 400, refused(400, "Bad Request: there is no text in the message to edit"));
    plugin.call(method::EDIT, edit("A caption.", Vec::new())).await.unwrap();
    assert_eq!(telegram.bodies("editMessageCaption")[0]["caption"], "A caption.");
    // Another chat's message is never edited.
    let elsewhere = plugin.call(method::EDIT, json!({ "to": person(), "id": "100002:5", "text": "x" })).await.unwrap_err();
    assert_eq!(elsewhere.code, code::INVALID_PARAMS);
    plugin.call(method::DELETE, json!({ "to": person(), "id": id })).await.unwrap();
    assert_eq!(telegram.bodies("deleteMessage"), vec![json!({ "chat_id": PERSON, "message_id": message })]);
    telegram.script("deleteMessage", 400, refused(400, "Bad Request: message to delete not found"));
    plugin.call(method::DELETE, json!({ "to": person(), "id": id })).await.unwrap();
    telegram.script("deleteMessage", 400, refused(400, "Bad Request: message can't be deleted for everyone"));
    assert_eq!(plugin.call(method::DELETE, json!({ "to": person(), "id": id })).await.unwrap_err().code, code::REFUSED);
    // In a group, by the group's key.
    plugin.call(method::DELETE, json!({ "to": group(), "conversation": { "kind": "group", "key": GROUP.to_string() }, "id": "-100200300400:77" })).await.unwrap();
    assert_eq!(telegram.bodies("deleteMessage").last().unwrap(), &json!({ "chat_id": GROUP, "message_id": 77 }));
    plugin.stop().await;
}

#[tokio::test]
async fn reactions_go_both_ways() {
    let telegram = Telegram::start();
    let plugin = direct("reactions", &telegram).await;
    let thumbs = json!({ "type": "emoji", "emoji": "👍" });
    let itself = json!({ "id": BOT_ID, "is_bot": true, "first_name": "Pill Test", "username": BOT_NAME });
    telegram.updates(vec![reacted_by(1, itself, 9, json!([]), json!([thumbs.clone()])), reacted(2, 9, json!([]), json!([thumbs.clone()])), reacted(3, 9, json!([thumbs]), json!([]))]);
    let got = until("two reactions", || Some(plugin.received()).filter(|got| got.len() >= 2)).await;
    until("a poll from 4", || telegram.polls().into_iter().find(|poll| poll["offset"] == 4)).await;
    assert_eq!(plugin.received().len(), 2, "never the bot's own reaction");
    for (n, emoji) in [(0, "👍"), (1, "")] {
        assert_eq!(got[n].event, InboundEvent::Reaction);
        assert_eq!((got[n].parts[0].kind, got[n].parts[0].to.as_deref(), got[n].parts[0].emoji.as_deref()), (PartKind::Reaction, Some(mid(PERSON, 9).as_str()), Some(emoji)), "an empty emoji takes the reaction away");
        assert_eq!(got[n].from, person());
    }
    let react = |emoji: &str| Send::to(person(), vec![Part { to: Some(mid(PERSON, 9)), emoji: Some(emoji.into()), ..Part::of(PartKind::Reaction) }]);
    assert_eq!(plugin.send(react("👍")).await.unwrap(), json!({ "id": "", "state": "accepted" }));
    plugin.send(react("")).await.unwrap();
    assert_eq!(
        telegram.bodies("setMessageReaction"),
        vec![json!({ "chat_id": PERSON, "message_id": 9, "reaction": [{ "type": "emoji", "emoji": "👍" }] }), json!({ "chat_id": PERSON, "message_id": 9, "reaction": [] })]
    );
    assert!(telegram.calls("sendMessage").is_empty(), "a reaction is never a message");
    plugin.stop().await;
}

#[tokio::test]
async fn typing_is_shown_while_there_is_room_and_never_holds_a_message() {
    let telegram = Telegram::start();
    let plugin = direct_with("typing", &telegram, json!({ "rate_window_ms": 60_000 })).await;
    assert_eq!(plugin.send(Send::to(person(), vec![Part::of(PartKind::Typing)])).await.unwrap(), json!({ "id": "", "state": "accepted" }));
    assert_eq!(telegram.bodies("sendChatAction"), vec![json!({ "chat_id": PERSON, "action": "typing" })]);
    let started = Instant::now();
    for _ in 0..34 {
        plugin.send(Send::to(person(), vec![Part::of(PartKind::Typing)])).await.unwrap();
    }
    assert_eq!(telegram.calls("sendChatAction").len(), 30, "a full window drops typing");
    plugin.send(send_text("still goes")).await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(10), "typing never waits for its slot");
    plugin.stop().await;
}

#[tokio::test]
async fn text_goes_threaded_to_people_and_groups_and_long_text_in_pieces() {
    let telegram = Telegram::start();
    let plugin = direct("text", &telegram).await;
    plugin.send(Send { reply_to: Some("100001:5".into()), ..send_text("hello") }).await.unwrap();
    assert_eq!(telegram.bodies("sendMessage")[0], json!({ "chat_id": PERSON, "text": "hello", "reply_parameters": { "message_id": 5, "allow_sending_without_reply": true } }));
    plugin.send(Send { conversation: in_group(), reply_to: Some("-100200300400:8".into()), ..Send::to(group(), vec![Part::text("hi all")]) }).await.unwrap();
    assert_eq!(telegram.bodies("sendMessage")[1], json!({ "chat_id": GROUP, "text": "hi all", "reply_parameters": { "message_id": 8, "allow_sending_without_reply": true } }));
    // A reply to another chat's message is not threaded.
    plugin.send(Send { reply_to: Some("100002:5".into()), ..send_text("no thread") }).await.unwrap();
    assert!(telegram.bodies("sendMessage")[2].get("reply_parameters").is_none());
    let long = "é".repeat(5000);
    let sent = plugin.send(Send { reply_to: Some("100001:6".into()), ..send_text(&long) }).await.unwrap();
    let pieces = &telegram.bodies("sendMessage")[3..];
    assert_eq!(pieces.iter().map(|piece| piece["text"].as_str().unwrap().chars().count()).collect::<Vec<_>>(), vec![4096, 904]);
    assert!(pieces[0].get("reply_parameters").is_some() && pieces[1].get("reply_parameters").is_none(), "threaded on the first only");
    assert_eq!(pieces.iter().map(|piece| piece["text"].as_str().unwrap()).collect::<String>(), long);
    assert_eq!(number(&sent["id"]), telegram.state().next, "the last piece's id");
    plugin.send(Send::to(person(), vec![Part { lat: Some(25.2048), lon: Some(55.2708), ..Part::of(PartKind::Location) }])).await.unwrap();
    assert_eq!(telegram.bodies("sendLocation"), vec![json!({ "chat_id": PERSON, "latitude": 25.2048, "longitude": 55.2708 })]);
    // Neither a person nor a group by Telegram's numbers: refused before anything goes.
    for to in [json!({ "kind": "user_id", "address": "-5" }), json!({ "kind": "group_id", "address": "5" }), json!({ "kind": "phone", "address": "+15550000001" })] {
        let refused = plugin.call(method::SEND, json!({ "to": to, "parts": [{ "kind": "text", "text": "x" }] })).await.unwrap_err();
        assert_eq!(refused.code, code::INVALID_PARAMS, "{to}");
    }
    assert_eq!(telegram.calls("sendMessage").len(), 5);
    plugin.stop().await;
}

// --- files --------------------------------------------------------------------------------

#[tokio::test]
async fn files_are_uploaded_by_path_or_data_by_the_method_telegram_wants() {
    let telegram = Telegram::start();
    let plugin = direct("files", &telegram).await;
    let write = |name: &str, bytes: &[u8]| {
        let path = plugin.dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path.display().to_string()
    };
    let file = |kind: PartKind, path: String, mime: &str, words: Option<&str>| Part { path: Some(path), mime: Some(mime.into()), text: words.map(str::to_owned), ..Part::of(kind) };
    let parts = vec![
        file(PartKind::Image, write("photo.png", b"png-bytes"), "image/png", Some("a photo")),
        Part { data: Some(pill_plugin::base64_encode(b"ogg-bytes")), mime: Some("audio/ogg".into()), name: Some("note.ogg".into()), ..Part::of(PartKind::VoiceNote) },
        Part { name: Some("report.pdf".into()), ..file(PartKind::File, write("upload-1234", b"pdf-bytes"), "application/pdf", Some("the report")) },
        file(PartKind::File, write("clip.mp4", b"mp4-bytes"), "video/mp4", None),
        file(PartKind::File, write("song.mp3", b"mp3-bytes"), "audio/mpeg", None),
        Part { lat: Some(1.5), lon: Some(-2.5), ..Part::of(PartKind::Location) },
    ];
    let send = Send { reply_to: Some("100001:5".into()), ..with_buttons(Send::to(person(), parts), &[("done", "Done")]) };
    assert_eq!(plugin.send(send).await.unwrap()["state"], "accepted");
    let sends: Vec<Seen> = telegram.seen().into_iter().filter(|seen| seen.call.starts_with("send")).collect();
    assert_eq!(sends.iter().map(|seen| seen.call.as_str()).collect::<Vec<_>>(), ["sendPhoto", "sendVoice", "sendDocument", "sendVideo", "sendAudio", "sendLocation"]);
    let forms: Vec<Form> = sends[..5].iter().map(|seen| seen.form.clone().expect("a file goes as a form")).collect();
    assert_eq!(
        forms.iter().map(|form| (form.field.as_str(), form.filename.as_str(), form.mime.as_str(), form.bytes.as_slice())).collect::<Vec<_>>(),
        vec![
            ("photo", "photo.png", "image/png", &b"png-bytes"[..]),
            ("voice", "note.ogg", "audio/ogg", &b"ogg-bytes"[..]),
            ("document", "report.pdf", "application/pdf", &b"pdf-bytes"[..]),
            ("video", "clip.mp4", "video/mp4", &b"mp4-bytes"[..]),
            ("audio", "song.mp3", "audio/mpeg", &b"mp3-bytes"[..]),
        ]
    );
    assert!(forms.iter().all(|form| form.fields.get("chat_id").map(String::as_str) == Some("100001")));
    assert_eq!(forms[0].fields.get("caption").map(String::as_str), Some("a photo"));
    assert_eq!(forms[2].fields.get("caption").map(String::as_str), Some("the report"));
    let threaded: Value = serde_json::from_str(forms[0].fields.get("reply_parameters").unwrap()).unwrap();
    assert_eq!(threaded, json!({ "message_id": 5, "allow_sending_without_reply": true }), "threaded on the first");
    assert!(forms[1..].iter().all(|form| !form.fields.contains_key("reply_parameters") && !form.fields.contains_key("reply_markup")));
    let place = sends[5].json();
    assert_eq!((place["latitude"].clone(), place["longitude"].clone()), (json!(1.5), json!(-2.5)));
    assert_eq!(tokens(&place["reply_markup"])[0].0, "Done", "buttons on the last");
    // A caption over 1024 characters is never cut: the file, then all the words.
    let long = "w".repeat(1500);
    plugin.send(Send::to(person(), vec![file(PartKind::Image, write("second.jpg", b"jpg"), "image/jpeg", Some(&long))])).await.unwrap();
    assert!(!telegram.calls("sendPhoto")[1].form.clone().unwrap().fields.contains_key("caption"));
    assert_eq!(telegram.bodies("sendMessage").last().unwrap()["text"], long);
    // Over the limit, or by address only: refused before anything is uploaded.
    let asked = || telegram.seen().iter().filter(|seen| seen.call != "getUpdates").count();
    let before = asked();
    let big = write("big.pdf", &vec![0u8; 20_000_001]);
    assert_eq!(plugin.send(Send::to(person(), vec![file(PartKind::File, big, "application/pdf", None)])).await.unwrap_err().code, code::REFUSED);
    let by_address = Part { url: Some("https://files.example/photo.png".into()), mime: Some("image/png".into()), ..Part::of(PartKind::Image) };
    let refused = plugin.send(Send::to(person(), vec![by_address])).await.unwrap_err();
    assert_eq!((refused.code, refused.message.as_str()), (code::INVALID_PARAMS, "Telegram takes uploaded files only: provide a path or data"));
    assert_eq!(asked(), before);
    plugin.stop().await;
}

#[tokio::test]
async fn a_file_is_fetched_by_its_id_within_its_limit_and_nothing_else_is() {
    let telegram = Telegram::start();
    let plugin = direct("fetch", &telegram).await;
    let bytes: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
    telegram.add_file("f-ok", "photos/file_1.jpg", bytes.clone(), Some(1000));
    telegram.add_file("f-quiet", "photos/file_2.jpg", bytes.clone(), None);
    telegram.add_file("f-lies", "photos/file_3.jpg", bytes.clone(), Some(999));
    telegram.add_file("f-up", "../../secret", bytes.clone(), None);
    telegram.add_file("f-away", "https://evil.example/x", bytes.clone(), None);
    telegram.add_file("f-hop", "hop/file_4.jpg", bytes.clone(), None);
    let fetch = |media_ref: &str, name: &str, most: u64| {
        let dest = plugin.dir.join(name);
        std::fs::write(&dest, b"").unwrap();
        (json!({ "media_ref": media_ref, "dest": dest.display().to_string(), "max_bytes": most }), dest)
    };
    let (params, dest) = fetch("f-ok", "ok.jpg", 1 << 20);
    assert_eq!(plugin.call(method::FETCH_MEDIA, params).await.unwrap(), json!({ "size": 1000, "mime": "image/jpeg" }));
    assert_eq!(std::fs::read(&dest).unwrap(), bytes);
    assert_eq!(telegram.bodies("getFile")[0], json!({ "file_id": "f-ok" }));
    assert_eq!(telegram.calls("file")[0].path, format!("/file/bot{TOKEN}/photos/file_1.jpg"));
    let mut failures = Vec::new();
    // Larger than allowed, said up front: never downloaded.
    let downloads = telegram.calls("file").len();
    let (params, _) = fetch("f-ok", "big.jpg", 500);
    let big = plugin.call(method::FETCH_MEDIA, params).await.unwrap_err();
    assert_eq!(big.code, code::REFUSED);
    assert_eq!(telegram.calls("file").len(), downloads);
    failures.push(big);
    // Larger than allowed, found on the way: cut off and removed.
    let (params, dest) = fetch("f-quiet", "quiet.jpg", 500);
    let overflow = plugin.call(method::FETCH_MEDIA, params).await.unwrap_err();
    assert!(overflow.message.contains("media integrity check failed") && !dest.exists(), "{overflow:?}");
    failures.push(overflow);
    // Not the size Telegram said.
    let (params, dest) = fetch("f-lies", "lies.jpg", 1 << 20);
    let lies = plugin.call(method::FETCH_MEDIA, params).await.unwrap_err();
    assert!(lies.message.contains("media integrity check failed") && !dest.exists(), "{lies:?}");
    failures.push(lies);
    // A path that climbs, or an address: never fetched.
    for id in ["f-up", "f-away"] {
        let (params, _) = fetch(id, "away.jpg", 1 << 20);
        let away = plugin.call(method::FETCH_MEDIA, params).await.unwrap_err();
        assert_eq!((away.code, away.message.as_str()), (code::PROVIDER, "Telegram gave no usable path for the file"));
        failures.push(away);
    }
    assert_eq!(telegram.calls("file").len(), downloads + 2, "only the two that were downloads");
    // A redirect is never followed.
    let (params, dest) = fetch("f-hop", "hop.jpg", 1 << 20);
    let hop = plugin.call(method::FETCH_MEDIA, params).await.unwrap_err();
    assert!(hop.message.contains("redirected") && !dest.exists(), "{hop:?}");
    failures.push(hop);
    // Over what a bot may fetch: refused, not "no such file".
    telegram.script("getFile", 400, refused(400, "Bad Request: file is too big"));
    let (params, _) = fetch("f-ok", "huge.jpg", 1 << 20);
    let huge = plugin.call(method::FETCH_MEDIA, params).await.unwrap_err();
    assert_eq!(huge.code, code::REFUSED, "{huge:?}");
    failures.push(huge);
    // Unknown, or not a file id at all.
    let (params, _) = fetch("f-none", "none.jpg", 1 << 20);
    let gone = plugin.call(method::FETCH_MEDIA, params).await.unwrap_err();
    assert_eq!(gone.code, code::PROVIDER);
    failures.push(gone);
    let (params, _) = fetch("../../etc/passwd", "path.jpg", 1 << 20);
    let path = plugin.call(method::FETCH_MEDIA, params).await.unwrap_err();
    assert_eq!(path.code, code::INVALID_PARAMS);
    failures.push(path);
    for failure in &failures {
        assert!(clean(&failure.message), "{failure:?}");
    }
    assert_eq!(plugin.health().await.state, HealthState::Ok);
    assert!(!plugin.healths().iter().any(|health| health.state == HealthState::NeedsSetup), "a download never says the token is gone");
    plugin.stop().await;
}

// --- sending: order, keys, refusals ----------------------------------------------------------

#[tokio::test]
async fn sends_to_one_chat_go_one_at_a_time() {
    let telegram = Telegram::start();
    let plugin = direct("serial", &telegram).await;
    let (a, b, c) = tokio::join!(plugin.send(send_text("hold: one")), plugin.send(send_text("hold: two")), plugin.send(send_text("hold: three")));
    for sent in [a, b, c] {
        assert_eq!(sent.unwrap()["state"], "accepted");
    }
    assert_eq!(telegram.calls("sendMessage").len(), 3);
    assert_eq!(telegram.state().most_in_flight, 1, "never two at once to the same chat");
    plugin.stop().await;
}

#[tokio::test]
async fn an_idempotency_key_never_lands_a_message_twice() {
    let telegram = Telegram::start();
    let dir = scratch("telegram-journal");
    let (plugin, configured) = Direct::start(&dir, &telegram, TOKEN, json!({ "timeout_ms": 2000 })).await;
    configured.unwrap();
    let keyed = |words: &str, key: &str| Send { idempotency_key: Some(key.into()), ..send_text(words) };
    let first = plugin.send(keyed("hello", "k1")).await.unwrap();
    let again = plugin.send(keyed("hello", "k1")).await.unwrap();
    assert_eq!(first, again);
    assert_eq!(first["state"], "accepted");
    assert_eq!(telegram.calls("sendMessage").len(), 1, "the same key is the same message");
    // A server error after it went out: it may have landed.
    let uncertain = plugin.send(keyed("fail:500 boom", "k2")).await.unwrap();
    assert_eq!(uncertain, json!({ "id": "", "state": "uncertain" }));
    assert_eq!(plugin.send(keyed("fail:500 boom", "k2")).await.unwrap()["state"], "uncertain");
    assert_eq!(telegram.calls("sendMessage").len(), 2, "never sent blind again");
    // No answer in time: the same.
    telegram.gate(true);
    let unanswered = plugin.send(keyed("gate: hello", "k3")).await;
    telegram.gate(false);
    assert_eq!(unanswered.unwrap()["state"], "uncertain");
    plugin.stop().await;
    // The journal outlives the process.
    let (second, configured) = Direct::start(&dir, &telegram, TOKEN, json!({})).await;
    configured.unwrap();
    assert_eq!(second.send(keyed("hello", "k1")).await.unwrap(), first);
    assert_eq!(second.send(keyed("gate: hello", "k3")).await.unwrap()["state"], "uncertain");
    assert_eq!(telegram.calls("sendMessage").len(), 3);
    second.stop().await;
}

#[tokio::test]
async fn a_keyed_send_of_several_messages_goes_on_from_where_it_failed_and_stops_at_an_uncertain_one() {
    let telegram = Telegram::start();
    let plugin = direct("pieces", &telegram).await;
    let texts = || telegram.bodies("sendMessage").iter().map(|body| body["text"].as_str().unwrap_or_default().to_owned()).collect::<Vec<_>>();
    // The second piece is refused once (429: not taken): the retry skips the first.
    let pieces = Send { idempotency_key: Some("k5".into()), ..Send::to(person(), vec![Part::text("first piece"), Part::text("flaky: second piece")]) };
    let limited = plugin.send(pieces.clone()).await.unwrap_err();
    assert_eq!(limited.code, code::RATE_LIMITED);
    assert_eq!(limited.data, Some(json!({ "retry_after_ms": 1000 })));
    // Typing comes and goes between tries; it never shifts the pieces' numbers.
    let retried = Send { parts: [vec![Part::of(PartKind::Typing)], pieces.parts.clone()].concat(), ..pieces.clone() };
    let sent = plugin.send(retried).await.unwrap();
    assert_eq!(sent["state"], "accepted");
    assert_eq!(texts(), ["first piece", "flaky: second piece", "flaky: second piece"], "the accepted piece is never sent again");
    assert_eq!(plugin.send(pieces).await.unwrap(), sent, "done: answered from the journal");
    // An uncertain piece stops the rest, and stays uncertain.
    let uncertain = Send { idempotency_key: Some("k6".into()), ..Send::to(person(), vec![Part::text("a"), Part::text("fail:500 b"), Part::text("c")]) };
    assert_eq!(plugin.send(uncertain.clone()).await.unwrap(), json!({ "id": "", "state": "uncertain" }));
    assert_eq!(plugin.send(uncertain).await.unwrap(), json!({ "id": "", "state": "uncertain" }));
    assert_eq!(texts()[3..], ["a", "fail:500 b"], "nothing after it, and nothing again");
    plugin.stop().await;
}

#[tokio::test]
async fn telegrams_refusals_are_the_protocols_and_only_configure_and_the_poll_change_health() {
    let telegram = Telegram::start();
    let plugin = direct("refusals", &telegram).await;
    let blocked = plugin.send(send_text("fail:403")).await.unwrap_err();
    assert_eq!(blocked.code, code::UNREACHABLE);
    assert!(blocked.message.contains("blocked"), "{blocked:?}");
    assert_eq!(plugin.send(send_text("fail:400")).await.unwrap_err().code, code::REFUSED);
    let limited = plugin.send(send_text("fail:429")).await.unwrap_err();
    assert_eq!((limited.code, limited.data), (code::RATE_LIMITED, Some(json!({ "retry_after_ms": 7000 }))));
    let gone = plugin.send(send_text("fail:401")).await.unwrap_err();
    assert_eq!(gone.code, code::AUTH_FAILED);
    assert!(clean(&gone.message), "{gone:?}");
    assert_eq!(plugin.health().await.state, HealthState::Ok);
    assert!(!plugin.healths().iter().any(|health| health.state == HealthState::NeedsSetup), "a send never says the token is gone");
    plugin.stop().await;
    // A token revoked after it was configured: the poll says so.
    let telegram = Telegram::start();
    let dir = scratch("telegram-revoked-later");
    let (plugin, configured) = Direct::start(&dir, &telegram, TOKEN, json!({})).await;
    configured.unwrap();
    plugin.call(method::CONFIGURE, configure(&dir, &telegram, "123456:REVOKED_synthetic-token", &json!({}))).await.unwrap();
    assert_eq!(plugin.send(send_text("hello")).await.unwrap_err().code, code::AUTH_FAILED);
    let health = plugin.health().await;
    assert_eq!(health.state, HealthState::NeedsSetup);
    assert!(!health.reason.unwrap_or_default().contains("REVOKED"));
    plugin.stop().await;
}

// --- backfill -------------------------------------------------------------------------------

#[tokio::test]
async fn a_backfill_answers_from_what_came_in_and_never_asks_telegram() {
    let telegram = Telegram::start();
    let plugin = direct("backfill", &telegram).await;
    let t = now_s();
    telegram.updates(vec![update(20, "message", dm(1, "older", t)), update(21, "message", dm(2, "newer", t + 100))]);
    until("both messages", || (plugin.received().len() == 2).then_some(())).await;
    until("both kept for backfill", || plugin.kept("recent.json").as_array().map(Vec::len).filter(|count| *count == 2)).await;
    until("the offset kept", || (plugin.kept("cursor.json")["next_offset"] == 22).then_some(())).await;
    let recent_before = std::fs::metadata(plugin.dir.join("data/recent.json")).unwrap().modified().unwrap();
    let calls = telegram.seen().len();
    let answer = plugin.call(method::BACKFILL, json!({ "since": (t + 50) * 1000 })).await.unwrap();
    let ids = |answer: &Value| answer["received"].as_array().unwrap().iter().map(|one| one["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(ids(&answer), vec![mid(PERSON, 2)], "only what came in since");
    // A message during the backfill comes in on the live poll as ever.
    let (answer, ()) = tokio::join!(plugin.call(method::BACKFILL, json!({ "since": 0 })), async {
        telegram.updates(vec![update(22, "message", dm(3, "live", t + 200))]);
    });
    assert_eq!(ids(&answer.unwrap())[..2], [mid(PERSON, 1), mid(PERSON, 2)]);
    until("the live message", || plugin.received().into_iter().find(|got| got.id == Some(mid(PERSON, 3)))).await;
    assert!(telegram.seen()[calls..].iter().all(|seen| seen.call == "getUpdates" && seen.json()["limit"] == 100), "nothing asked of Telegram but the live poll");
    until("a poll from 23", || telegram.polls().into_iter().find(|poll| poll["offset"] == 23)).await;
    // Polls that bring nothing leave recent.json as it is.
    let recent_after_live = std::fs::metadata(plugin.dir.join("data/recent.json")).unwrap().modified().unwrap();
    assert!(recent_after_live >= recent_before);
    let polls = telegram.polls().len();
    until("two empty polls", || (telegram.polls().len() >= polls + 2).then_some(())).await;
    assert_eq!(std::fs::metadata(plugin.dir.join("data/recent.json")).unwrap().modified().unwrap(), recent_after_live, "written only when the ring changed");
    plugin.stop().await;
}

// --- conformance ----------------------------------------------------------------------------

#[tokio::test]
async fn the_telegram_plugin_passes_conformance_against_a_stand_in() {
    let telegram = Telegram::start();
    let mut options = conformance::Options { built_in: true, built_in_programs: vec![programs()], allow: vec!["127.0.0.1".into()], ..conformance::Options::default() };
    for (name, value) in settings(&telegram, &json!({})).as_object().unwrap() {
        options.settings.insert(name.clone(), value.clone());
    }
    options.secrets.insert("bot_token".into(), TOKEN.into());
    let report = conformance::run(&pill_dir().join("plugins/telegram"), options).await;
    println!("{}", report.text());
    assert!(report.passed(), "{}", report.text());
    let names: Vec<&str> = report.checks.iter().map(|check| check.name.as_str()).collect();
    for expected in ["sends text", "sends voice_note", "sends image", "sends file", "sends location", "sends typing", "sends reaction", "sends buttons", "edits a message", "deletes a message", "starts pairing"] {
        assert!(names.contains(&expected), "{expected}: {names:?}");
    }
    // Files are uploaded, by path and by data; never by address.
    assert_eq!(telegram.calls("sendVoice")[0].form.clone().unwrap().mime, "audio/ogg");
    assert_eq!(telegram.calls("sendPhoto")[0].form.clone().unwrap().filename, "conformance.png");
    assert!(telegram.calls("sendDocument")[0].form.clone().unwrap().bytes.starts_with(b"%PDF"));
    assert_eq!(tokens(&telegram.bodies("sendMessage").iter().find(|body| body.get("reply_markup").is_some()).unwrap()["reply_markup"]).len(), 2);
    assert_eq!(telegram.bodies("setMessageReaction")[0]["message_id"], "conformance-message", "an id not of ours goes as given");
    assert_eq!(telegram.calls("editMessageText").len(), 1);
    assert_eq!(telegram.calls("deleteMessage").len(), 1);
}

#[tokio::test]
async fn without_its_stand_in_allowed_the_telegram_plugin_reaches_nothing() {
    let telegram = Telegram::start();
    let mut options = conformance::Options { built_in: true, built_in_programs: vec![programs()], ..conformance::Options::default() };
    for (name, value) in settings(&telegram, &json!({})).as_object().unwrap() {
        options.settings.insert(name.clone(), value.clone());
    }
    options.secrets.insert("bot_token".into(), TOKEN.into());
    let report = conformance::run(&pill_dir().join("plugins/telegram"), options).await;
    assert!(!report.passed(), "{}", report.text());
    assert!(telegram.seen().is_empty(), "nothing got past the proxy");
    assert!(clean(&report.text()), "{}", report.text());
}

// --- fix round: offsets, bots, live places, taps, one poller, the log --------------------

#[tokio::test]
async fn after_a_quiet_week_telegrams_new_update_numbers_are_taken_even_when_lower() {
    let telegram = Telegram::start();
    let dir = scratch("telegram-update-ids");
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(dir.join("data/cursor.json"), json!({ "bot_id": BOT_ID, "next_offset": 879_582_700_i64 }).to_string()).unwrap();
    // Telegram numbered its updates afresh, far below the offset kept.
    telegram.updates(vec![update(30_739_880, "message", dm(1, "after a quiet week", now_s()))]);
    let (plugin, configured) = Direct::start(&dir, &telegram, TOKEN, json!({})).await;
    configured.unwrap();
    until("the message", || plugin.received().first().cloned()).await;
    assert_eq!(telegram.polls()[0]["offset"], 879_582_700_i64, "it asked from the offset it kept");
    until("a poll from the new numbers", || telegram.polls().into_iter().find(|poll| poll["offset"] == 30_739_881_i64)).await;
    until("the new offset kept", || (plugin.kept("cursor.json")["next_offset"] == 30_739_881_i64).then_some(())).await;
    telegram.updates(vec![update(30_739_881, "message", dm(2, "and after", now_s()))]);
    until("the next message", || plugin.received().into_iter().find(|got| got.id == Some(mid(PERSON, 2)))).await;
    let polls = telegram.polls().len();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let asked = telegram.polls().len() - polls;
    assert!(asked <= 4, "it does not spin: {asked} polls in 1.5 s");
    assert_eq!(plugin.received().len(), 2, "each once");
    plugin.stop().await;
}

#[tokio::test]
async fn another_bots_token_starts_fresh_and_its_ids_are_refused() {
    let telegram = Telegram::start();
    let dir = scratch("telegram-bot-swap");
    let (plugin, configured) = Direct::start(&dir, &telegram, TOKEN, json!({})).await;
    configured.unwrap();
    telegram.updates(vec![update(70, "message", dm(70, "hello", now_s()))]);
    until("the message", || plugin.received().first().cloned()).await;
    until("the offset kept", || (plugin.kept("cursor.json")["next_offset"] == 71).then_some(())).await;
    let sent = plugin.send(Send { idempotency_key: Some("k-old".into()), ..with_buttons(send_text("Shall I?"), &[("y", "Yes")]) }).await.unwrap();
    assert!(sent["id"].as_str().unwrap().starts_with(&format!("{BOT_ID}:{PERSON}:")));
    assert_eq!(plugin.kept("cursor.json")["bot_id"], BOT_ID);
    plugin.call(method::CONFIGURE, configure(&dir, &telegram, OTHER_TOKEN, &json!({}))).await.unwrap();
    let cursor = plugin.kept("cursor.json");
    assert_eq!(cursor["bot_id"], OTHER_BOT_ID);
    assert!(cursor.get("next_offset").is_none(), "{cursor}");
    assert!(cursor["floor_ms"].as_i64().is_some(), "a new floor: {cursor}");
    assert_eq!(plugin.kept("recent.json"), json!([]));
    assert_eq!(plugin.kept("callbacks.json"), json!([]));
    assert_eq!(plugin.kept("sends.json"), json!({}));
    let old = sent["id"].as_str().unwrap();
    let edit = plugin.call(method::EDIT, json!({ "to": person(), "id": old, "text": "x" })).await.unwrap_err();
    let delete = plugin.call(method::DELETE, json!({ "to": person(), "id": old })).await.unwrap_err();
    assert_eq!((edit.code, delete.code), (code::INVALID_PARAMS, code::INVALID_PARAMS));
    assert!(edit.message.contains("another bot"), "{edit:?}");
    assert!(telegram.calls("editMessageText").is_empty() && telegram.calls("deleteMessage").is_empty(), "never sent to the new bot");
    let new_poll = until("the new bot's poll", || telegram.calls("getUpdates").into_iter().find(|poll| poll.path.starts_with(&format!("/bot{OTHER_TOKEN}/")))).await;
    assert!(new_poll.json().get("offset").is_none(), "no offset of the old bot's");
    let again = plugin.send(Send { idempotency_key: Some("k-old".into()), ..send_text("Shall I?") }).await.unwrap();
    assert!(again["id"].as_str().unwrap().starts_with(&format!("{OTHER_BOT_ID}:{PERSON}:")), "the old bot's sends are none of this one's: {again}");
    plugin.stop().await;
}

#[tokio::test]
async fn a_live_location_comes_in_once_and_its_moves_never_do() {
    let telegram = Telegram::start();
    let plugin = direct("live-location", &telegram).await;
    let t = now_s();
    let place = |n: i64, edited: bool| {
        let mut message = json!({ "message_id": 5, "date": t, "chat": sam_chat(), "from": sam(), "location": { "latitude": 25.0 + n as f64 / 1000.0, "longitude": 55.0, "live_period": 900 } });
        if edited {
            message["edit_date"] = json!(t + n);
        }
        message
    };
    let mut batch = vec![update(1, "message", place(0, false))];
    batch.extend((1..=6).map(|n| update(1 + n, "edited_message", place(n, true))));
    batch.push(update(8, "message", dm(6, "after the walk", t + 10)));
    telegram.updates(batch);
    until("the message after", || plugin.received().into_iter().find(|got| got.id == Some(mid(PERSON, 6)))).await;
    let got = plugin.received();
    assert_eq!(got.len(), 2, "the place once, then the words");
    assert_eq!(got[0].parts[0].kind, PartKind::Location);
    until("recent.json written", || plugin.kept("recent.json").as_array().map(Vec::len).filter(|count| *count == 2)).await;
    plugin.stop().await;
}

#[tokio::test]
async fn configure_again_leaves_exactly_one_poller_and_a_refused_one_leaves_it_running() {
    let telegram = Telegram::start();
    let plugin = direct("one-poller", &telegram).await;
    until("a first poll", || telegram.polls().into_iter().next()).await;
    for _ in 0..3 {
        plugin.call(method::CONFIGURE, configure(&plugin.dir, &telegram, TOKEN, &json!({}))).await.unwrap();
    }
    let refused = plugin.call(method::CONFIGURE, configure(&plugin.dir, &telegram, "123456:not one line", &json!({}))).await.unwrap_err();
    assert_eq!(refused.code, code::INVALID_PARAMS);
    // An aborted poll ends within its hold; from then on, one at a time.
    tokio::time::sleep(Duration::from_millis(1300)).await;
    {
        let mut state = telegram.state();
        state.most_polling = state.polling;
    }
    let before = telegram.polls().len();
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert!(telegram.polls().len() > before, "still polling after the refused configure");
    assert_eq!(telegram.state().most_polling, 1, "never two polls at once");
    telegram.updates(vec![update(1, "message", dm(1, "still here", now_s()))]);
    until("the message", || plugin.received().first().cloned()).await;
    assert_eq!(plugin.health().await.state, HealthState::Ok);
    plugin.stop().await;
}

#[tokio::test]
async fn the_hosts_log_of_the_plugin_never_holds_the_token() {
    let telegram = Telegram::start();
    let run = hosted("log", &telegram, TOKEN).await;
    until("a first poll", || telegram.polls().into_iter().next()).await;
    telegram.push(409, refused(409, "Conflict: terminated by other getUpdates request"));
    telegram.push(500, refused(500, &format!("Internal Server Error at /bot{TOKEN}/getUpdates for {TOKEN}")));
    telegram.push(401, refused(401, "Unauthorized"));
    until("set up again and back", || {
        let health = run.kept.health.lock().unwrap().clone();
        (health.iter().any(|health| health.state == HealthState::NeedsSetup) && health.last().is_some_and(|health| health.state == HealthState::Ok)).then_some(())
    })
    .await;
    let log = run.host.log(CHANNEL).join("\n");
    assert!(log.contains("409") && log.contains("500") && log.contains("Invalid or revoked Telegram bot token"), "{log}");
    assert!(log.contains("/bot<redacted>"), "{log}");
    assert!(clean(&log), "{log}");
    for health in run.kept.health.lock().unwrap().iter() {
        assert!(clean(health.reason.as_deref().unwrap_or_default()), "{health:?}");
    }
    run.host.stop(CHANNEL).await;
}

#[tokio::test]
async fn a_tap_before_the_send_settles_spends_the_whole_keyboard() {
    let telegram = Telegram::start();
    let plugin = direct_with("tap-early", &telegram, json!({ "timeout_ms": 30000 })).await;
    telegram.gate(true);
    let process = plugin.process.clone();
    let send = serde_json::to_value(with_buttons(send_text("gate: Shall I?"), &[("y", "Yes"), ("n", "No")])).unwrap();
    let sending = tokio::spawn(async move { process.call(method::SEND, send, Duration::from_secs(30)).await });
    let body = until("the send asked", || telegram.bodies("sendMessage").first().cloned()).await;
    let keyboard = tokens(&body["reply_markup"]);
    // Telegram has not answered the send yet: its number is not known here.
    telegram.updates(vec![tap(1, "qa", &keyboard[0].1, PERSON, 777), tap(2, "qb", &keyboard[1].1, PERSON, 777)]);
    until("both answered", || (telegram.calls("answerCallbackQuery").len() >= 2).then_some(())).await;
    assert!(!sending.is_finished(), "the taps came while the send was held");
    telegram.gate(false);
    let sent = sending.await.unwrap().unwrap();
    telegram.updates(vec![tap(3, "qc", &keyboard[1].1, PERSON, number(&sent["id"]))]);
    until("the late tap answered", || (telegram.calls("answerCallbackQuery").len() >= 3).then_some(())).await;
    let got = plugin.received();
    assert_eq!(got.iter().map(|got| got.parts[0].text.clone().unwrap()).collect::<Vec<_>>(), ["Yes"], "the sibling never comes in, before or after");
    assert_eq!(got[0].reply_to, Some(mid(PERSON, 777)));
    assert_eq!(plugin.kept("callbacks.json"), json!([]));
    plugin.stop().await;
}

#[tokio::test]
async fn a_tap_after_an_uncertain_send_spends_the_keyboard_and_an_inline_tap_is_never_ours() {
    let telegram = Telegram::start();
    let plugin = direct("tap-uncertain", &telegram).await;
    let sent = plugin.send(with_buttons(send_text("fail:500 Shall I?"), &[("y", "Yes"), ("n", "No")])).await.unwrap();
    assert_eq!(sent["state"], "uncertain");
    let keyboard = tokens(&telegram.bodies("sendMessage")[0]["reply_markup"]);
    telegram.updates(vec![tap(1, "qa", &keyboard[0].1, PERSON, 888), tap(2, "qb", &keyboard[1].1, PERSON, 888)]);
    until("both answered", || (telegram.calls("answerCallbackQuery").len() >= 2).then_some(())).await;
    // A tap on a message sent inline has no message: answered, never ours.
    let again_sent = plugin.send(with_buttons(send_text("Again?"), &[("a", "Again")])).await.unwrap();
    let again = tokens(&telegram.bodies("sendMessage")[1]["reply_markup"])[0].1.clone();
    let inline = update(3, "callback_query", json!({ "id": "qi", "from": sam(), "chat_instance": "9001", "inline_message_id": "AAAAAQ", "data": again }));
    telegram.updates(vec![inline, tap(4, "qd", &again, PERSON, number(&again_sent["id"]))]);
    until("all four answered", || (telegram.calls("answerCallbackQuery").len() >= 4).then_some(())).await;
    until("the real tap", || plugin.received().into_iter().find(|got| got.parts[0].text.as_deref() == Some("Again"))).await;
    let labels: Vec<String> = plugin.received().iter().map(|got| got.parts[0].text.clone().unwrap()).collect();
    assert_eq!(labels, ["Yes", "Again"], "the sibling and the inline tap are dropped");
    let answered: Vec<Value> = telegram.bodies("answerCallbackQuery").into_iter().map(|body| body["callback_query_id"].clone()).collect();
    assert_eq!(answered, ["qa", "qb", "qi", "qd"].map(Value::from));
    plugin.stop().await;
}

#[tokio::test]
async fn a_tap_on_a_button_too_old_is_answered_its_keyboard_cleared_and_dropped() {
    let telegram = Telegram::start();
    let plugin = direct_with("tap-expired", &telegram, json!({ "callback_ttl_ms": 300 })).await;
    let sent = plugin.send(with_buttons(send_text("Book it?"), &[("y", "Yes"), ("n", "No")])).await.unwrap();
    assert_eq!(plugin.kept("callbacks.json").as_array().map(Vec::len), Some(2), "the buttons sent are kept: {}", plugin.kept("callbacks.json"));
    let keyboard = tokens(&telegram.bodies("sendMessage")[0]["reply_markup"]);
    tokio::time::sleep(Duration::from_millis(600)).await;
    let message = number(&sent["id"]);
    telegram.updates(vec![tap(1, "qx", &keyboard[0].1, PERSON, message)]);
    until("the keyboard cleared", || telegram.bodies("editMessageReplyMarkup").into_iter().next()).await;
    assert_eq!(telegram.bodies("answerCallbackQuery"), vec![json!({ "callback_query_id": "qx" })]);
    assert_eq!(telegram.bodies("editMessageReplyMarkup")[0], json!({ "chat_id": PERSON, "message_id": message, "reply_markup": { "inline_keyboard": [] } }));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(plugin.received().is_empty(), "an old tap never comes in as a fresh answer");
    assert_eq!(plugin.kept("callbacks.json"), json!([]));
    plugin.stop().await;
}

/// A send slower than `callback_ttl_ms` never prunes its own buttons as it
/// settles them: their age counts from the message landing, so a tap after
/// the TTL is still known, answered, its keyboard cleared, and dropped.
#[tokio::test]
async fn buttons_on_a_send_slower_than_their_ttl_are_kept_until_they_age_from_landing() {
    let telegram = Telegram::start();
    let plugin = direct_with("tap-slow-send", &telegram, json!({ "callback_ttl_ms": 200 })).await;
    // The stand-in holds `hold:` sends 300ms, longer than the TTL.
    let sent = plugin.send(with_buttons(send_text("hold: Book it?"), &[("y", "Yes"), ("n", "No")])).await.unwrap();
    assert_eq!(plugin.kept("callbacks.json").as_array().map(Vec::len), Some(2), "a slow send keeps its buttons: {}", plugin.kept("callbacks.json"));
    let keyboard = tokens(&telegram.bodies("sendMessage")[0]["reply_markup"]);
    assert_eq!(keyboard.len(), 2);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let message = number(&sent["id"]);
    telegram.updates(vec![tap(1, "qs", &keyboard[0].1, PERSON, message)]);
    until("the keyboard cleared", || telegram.bodies("editMessageReplyMarkup").into_iter().next()).await;
    assert_eq!(telegram.bodies("answerCallbackQuery"), vec![json!({ "callback_query_id": "qs" })]);
    assert_eq!(telegram.bodies("editMessageReplyMarkup")[0], json!({ "chat_id": PERSON, "message_id": message, "reply_markup": { "inline_keyboard": [] } }));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(plugin.received().is_empty(), "an old tap never comes in as a fresh answer");
    assert_eq!(plugin.kept("callbacks.json"), json!([]));
    plugin.stop().await;
}

/// The kept buttons' tokens, each with the message it is on (or none yet).
fn kept_buttons(plugin: &Direct) -> HashMap<String, Option<i64>> {
    plugin.kept("callbacks.json").as_array().into_iter().flatten().map(|callback| (callback["token"].as_str().unwrap().to_owned(), callback["message_id"].as_i64())).collect()
}

/// An edit slower than `callback_ttl_ms` never prunes the buttons it puts
/// on: they are refreshed as it is done and age from then, so a tap after
/// the TTL is still known, answered, its keyboard cleared, and dropped.
#[tokio::test]
async fn buttons_from_an_edit_slower_than_their_ttl_are_kept_until_they_age_from_the_edit() {
    let telegram = Telegram::start();
    let plugin = direct_with("tap-slow-edit", &telegram, json!({ "callback_ttl_ms": 200 })).await;
    let sent = plugin.send(send_text("Book it?")).await.unwrap();
    let message = number(&sent["id"]);
    // The stand-in holds `hold:` edits 300ms, longer than the TTL.
    let buttons = vec![Button { id: "y".into(), label: "Yes".into() }, Button { id: "n".into(), label: "No".into() }];
    plugin.call(method::EDIT, json!({ "to": person(), "id": sent["id"], "text": "hold: Book it now?", "buttons": buttons })).await.unwrap();
    let keyboard = tokens(&telegram.bodies("editMessageText")[0]["reply_markup"]);
    assert_eq!(keyboard.len(), 2);
    let kept = kept_buttons(&plugin);
    assert_eq!(kept, keyboard.iter().map(|(_, token)| (token.clone(), Some(message))).collect::<HashMap<_, _>>(), "a slow edit keeps its buttons, on its message");
    tokio::time::sleep(Duration::from_millis(500)).await;
    telegram.updates(vec![tap(1, "qe", &keyboard[0].1, PERSON, message)]);
    until("the keyboard cleared", || telegram.bodies("editMessageReplyMarkup").into_iter().next()).await;
    assert_eq!(telegram.bodies("answerCallbackQuery"), vec![json!({ "callback_query_id": "qe" })]);
    assert_eq!(telegram.bodies("editMessageReplyMarkup")[0], json!({ "chat_id": PERSON, "message_id": message, "reply_markup": { "inline_keyboard": [] } }));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(plugin.received().is_empty(), "an old tap never comes in as a fresh answer");
    assert_eq!(plugin.kept("callbacks.json"), json!([]));
    plugin.stop().await;
}

/// Buttons whose send or edit is still going are never pruned by another
/// chat's save, however long past `callback_ttl_ms` it takes: when it is
/// done they are on their message, known to a tap.
#[tokio::test]
async fn buttons_still_going_out_are_never_pruned_by_another_chats_save() {
    let telegram = Telegram::start();
    let plugin = direct_with("tap-going", &telegram, json!({ "callback_ttl_ms": 300, "timeout_ms": 30000 })).await;
    // A send held at the gate, past its buttons' TTL.
    telegram.gate(true);
    let process = plugin.process.clone();
    let send = serde_json::to_value(with_buttons(send_text("gate: Book it?"), &[("y", "Yes"), ("n", "No")])).unwrap();
    let sending = tokio::spawn(async move { process.call(method::SEND, send, Duration::from_secs(30)).await });
    let body = until("the send asked", || telegram.bodies("sendMessage").into_iter().find(|body| body["text"] == "gate: Book it?")).await;
    let keyboard = tokens(&body["reply_markup"]);
    tokio::time::sleep(Duration::from_millis(600)).await;
    // Another chat's send saves the buttons kept, pruning the old.
    let other = plugin.send(Send { conversation: in_group(), ..with_buttons(Send::to(group(), vec![Part::text("Who is in?")]), &[("in", "I'm in")]) }).await.unwrap();
    assert!(!sending.is_finished(), "the send is still held");
    let kept = kept_buttons(&plugin);
    for (_, token) in &keyboard {
        assert_eq!(kept.get(token), Some(&None), "buttons still going out are kept: {kept:?}");
    }
    telegram.gate(false);
    let sent = sending.await.unwrap().unwrap();
    assert_eq!(sent["state"], "accepted");
    let kept = kept_buttons(&plugin);
    for (_, token) in &keyboard {
        assert_eq!(kept.get(token), Some(&Some(number(&sent["id"]))), "settled on their message: {kept:?}");
    }
    // An edit held at the gate, the same.
    telegram.gate(true);
    let process = plugin.process.clone();
    let buttons = vec![Button { id: "maybe".into(), label: "Maybe".into() }];
    let edit = json!({ "to": group(), "conversation": { "kind": "group", "key": GROUP.to_string() }, "id": other["id"], "text": "gate: Who else?", "buttons": buttons });
    let editing = tokio::spawn(async move { process.call(method::EDIT, edit, Duration::from_secs(30)).await });
    let body = until("the edit asked", || telegram.bodies("editMessageText").into_iter().next()).await;
    let maybe = tokens(&body["reply_markup"])[0].1.clone();
    tokio::time::sleep(Duration::from_millis(600)).await;
    plugin.send(with_buttons(send_text("Anything else?"), &[("no", "No")])).await.unwrap();
    assert!(!editing.is_finished(), "the edit is still held");
    assert_eq!(kept_buttons(&plugin).get(&maybe), Some(&Some(number(&other["id"]))), "an edit's buttons still going out are kept");
    telegram.gate(false);
    editing.await.unwrap().unwrap();
    let kept = kept_buttons(&plugin);
    assert_eq!(kept.get(&maybe), Some(&Some(number(&other["id"]))), "{kept:?}");
    // Known to a tap: answered and its keyboard taken off.
    telegram.updates(vec![tap(1, "qm", &maybe, GROUP, number(&other["id"]))]);
    until("the keyboard cleared", || telegram.bodies("editMessageReplyMarkup").into_iter().next()).await;
    assert_eq!(telegram.bodies("editMessageReplyMarkup")[0], json!({ "chat_id": GROUP, "message_id": number(&other["id"]), "reply_markup": { "inline_keyboard": [] } }));
    assert!(!kept_buttons(&plugin).contains_key(&maybe));
    plugin.stop().await;
}

/// A tap on buttons whose send is still going is fresh however long the
/// send takes past `callback_ttl_ms`: passed on, its keyboard spent.
#[tokio::test]
async fn a_tap_on_buttons_still_going_out_is_fresh_however_long_the_send_takes() {
    let telegram = Telegram::start();
    let plugin = direct_with("tap-going-fresh", &telegram, json!({ "callback_ttl_ms": 300, "timeout_ms": 30000 })).await;
    telegram.gate(true);
    let process = plugin.process.clone();
    let send = serde_json::to_value(with_buttons(send_text("gate: Shall I?"), &[("y", "Yes"), ("n", "No")])).unwrap();
    let sending = tokio::spawn(async move { process.call(method::SEND, send, Duration::from_secs(30)).await });
    let body = until("the send asked", || telegram.bodies("sendMessage").first().cloned()).await;
    let keyboard = tokens(&body["reply_markup"]);
    tokio::time::sleep(Duration::from_millis(600)).await;
    // Telegram has shown it; its answer to the send has not come yet.
    telegram.updates(vec![tap(1, "qg", &keyboard[0].1, PERSON, 777)]);
    let got = until("the tap", || plugin.received().first().cloned()).await;
    assert_eq!((got.parts[0].text.as_deref(), got.reply_to), (Some("Yes"), Some(mid(PERSON, 777))));
    until("the keyboard cleared", || telegram.bodies("editMessageReplyMarkup").into_iter().next()).await;
    assert!(!sending.is_finished(), "the tap came while the send was held");
    telegram.gate(false);
    assert_eq!(sending.await.unwrap().unwrap()["state"], "accepted");
    assert_eq!(plugin.kept("callbacks.json"), json!([]), "spent by the tap");
    plugin.stop().await;
}

/// An uncertain send's buttons are no longer going out once it ends, so a
/// tap past `callback_ttl_ms` is answered, its keyboard cleared, and
/// dropped, never taken as fresh.
#[tokio::test]
async fn a_tap_past_their_ttl_on_an_uncertain_sends_buttons_is_dropped() {
    let telegram = Telegram::start();
    let plugin = direct_with("tap-uncertain-aged", &telegram, json!({ "callback_ttl_ms": 300 })).await;
    let sent = plugin.send(with_buttons(send_text("fail:500 Shall I?"), &[("y", "Yes"), ("n", "No")])).await.unwrap();
    assert_eq!(sent["state"], "uncertain");
    let keyboard = tokens(&telegram.bodies("sendMessage")[0]["reply_markup"]);
    assert_eq!(kept_buttons(&plugin), keyboard.iter().map(|(_, token)| (token.clone(), None)).collect::<HashMap<_, _>>(), "it may have landed: its buttons are kept");
    tokio::time::sleep(Duration::from_millis(600)).await;
    telegram.updates(vec![tap(1, "qu", &keyboard[0].1, PERSON, 888)]);
    until("the keyboard cleared", || telegram.bodies("editMessageReplyMarkup").into_iter().next()).await;
    assert_eq!(telegram.bodies("answerCallbackQuery"), vec![json!({ "callback_query_id": "qu" })]);
    assert_eq!(telegram.bodies("editMessageReplyMarkup")[0], json!({ "chat_id": PERSON, "message_id": 888, "reply_markup": { "inline_keyboard": [] } }));
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(plugin.received().is_empty(), "no longer going out: an old tap never comes in as a fresh answer");
    assert_eq!(plugin.kept("callbacks.json"), json!([]));
    plugin.stop().await;
}

/// An uncertain send's buttons age from its end, not from before it went:
/// a send cut off by `timeout_ms` past `callback_ttl_ms` leaves them
/// fresh, so a tap just after is passed on, its keyboard spent.
#[tokio::test]
async fn buttons_on_an_uncertain_send_age_from_its_end_so_a_tap_just_after_is_fresh() {
    let telegram = Telegram::start();
    let plugin = direct_with("tap-uncertain-restamped", &telegram, json!({ "callback_ttl_ms": 3000, "timeout_ms": 3500 })).await;
    // Held at the gate until it is cut off at 3.5s, past the 3s TTL.
    telegram.gate(true);
    let sent = plugin.send(with_buttons(send_text("gate: Shall I?"), &[("y", "Yes"), ("n", "No")])).await;
    telegram.gate(false);
    let sent = sent.unwrap();
    assert_eq!(sent["state"], "uncertain");
    let keyboard = tokens(&telegram.bodies("sendMessage")[0]["reply_markup"]);
    telegram.updates(vec![tap(1, "qr", &keyboard[0].1, PERSON, 889)]);
    let got = until("the tap", || plugin.received().first().cloned()).await;
    assert_eq!((got.parts[0].text.as_deref(), got.reply_to), (Some("Yes"), Some(mid(PERSON, 889))), "aged from the send's end: fresh");
    until("the keyboard cleared", || telegram.bodies("editMessageReplyMarkup").into_iter().next()).await;
    assert_eq!(plugin.kept("callbacks.json"), json!([]), "spent by the tap");
    plugin.stop().await;
}

/// A tap on a message's buttons while an edit putting new ones on it is
/// still going out spends the old keyboard only: the edit's buttons are
/// kept, so however the tap's clear and the edit land, the keyboard the
/// edit leaves showing is known to a tap.
#[tokio::test]
async fn a_tap_while_an_edit_is_going_out_on_its_message_keeps_the_edits_new_buttons() {
    let telegram = Telegram::start();
    let plugin = direct_with("tap-during-edit", &telegram, json!({ "timeout_ms": 30000 })).await;
    let sent = plugin.send(with_buttons(send_text("Book it?"), &[("y", "Yes"), ("n", "No")])).await.unwrap();
    let message = number(&sent["id"]);
    let old = tokens(&telegram.bodies("sendMessage")[0]["reply_markup"]);
    telegram.gate(true);
    let process = plugin.process.clone();
    let buttons = vec![Button { id: "s".into(), label: "Sure".into() }, Button { id: "l".into(), label: "Later".into() }];
    let edit = json!({ "to": person(), "id": sent["id"], "text": "gate: Book it now?", "buttons": buttons });
    let editing = tokio::spawn(async move { process.call(method::EDIT, edit, Duration::from_secs(30)).await });
    let body = until("the edit asked", || telegram.bodies("editMessageText").into_iter().next()).await;
    let new = tokens(&body["reply_markup"]);
    let on_message = |keyboard: &[(String, String)]| keyboard.iter().map(|(_, token)| (token.clone(), Some(message))).collect::<HashMap<_, _>>();
    // The old keyboard tapped while the edit is held: the clear goes first.
    telegram.updates(vec![tap(1, "qo", &old[0].1, PERSON, message)]);
    until("the old tap", || plugin.received().into_iter().find(|got| got.parts[0].text.as_deref() == Some("Yes"))).await;
    until("the keyboard cleared", || telegram.bodies("editMessageReplyMarkup").into_iter().next()).await;
    assert!(!editing.is_finished(), "the tap came while the edit was held");
    assert_eq!(kept_buttons(&plugin), on_message(&new), "the old keyboard is spent; the edit's buttons going out are kept");
    telegram.gate(false);
    editing.await.unwrap().unwrap();
    assert_eq!(kept_buttons(&plugin), on_message(&new), "the edit done, its buttons are on its message");
    // The keyboard the edit left showing is known to a tap.
    telegram.updates(vec![tap(2, "qn", &new[0].1, PERSON, message)]);
    until("the new tap", || plugin.received().into_iter().find(|got| got.parts[0].text.as_deref() == Some("Sure"))).await;
    until("both keyboards cleared", || (telegram.calls("editMessageReplyMarkup").len() >= 2).then_some(())).await;
    let labels: Vec<String> = plugin.received().iter().map(|got| got.parts[0].text.clone().unwrap()).collect();
    assert_eq!(labels, ["Yes", "Sure"]);
    assert_eq!(plugin.kept("callbacks.json"), json!([]));
    plugin.stop().await;
}

/// An edit that may have landed (a server error on its words or its
/// caption, or no answer in `timeout_ms`) keeps its new buttons beside the
/// old, as an uncertain send keeps its own: the error is still said, and a
/// tap on the keyboard it may have left showing is passed on, both spent.
#[tokio::test]
async fn an_edit_that_may_have_landed_keeps_its_new_buttons_known_to_a_tap() {
    let telegram = Telegram::start();
    let plugin = direct_with("edit-uncertain", &telegram, json!({ "timeout_ms": 1000 })).await;
    for (n, case) in ["500", "502", "caption 503", "timeout"].into_iter().enumerate() {
        let sent = plugin.send(with_buttons(send_text("Book it?"), &[("y", "Yes"), ("n", "No")])).await.unwrap();
        let message = number(&sent["id"]);
        let old = tokens(&telegram.bodies("sendMessage")[n]["reply_markup"]);
        let (text, call) = match case {
            // The first server error is one that may have landed.
            "500" => {
                telegram.script("editMessageText", 500, refused(500, "Internal Server Error"));
                ("Book it now?", "editMessageText")
            }
            "502" => {
                telegram.script("editMessageText", 502, refused(502, "Bad Gateway"));
                ("Book it now?", "editMessageText")
            }
            "caption 503" => {
                telegram.script("editMessageText", 400, refused(400, "Bad Request: there is no text in the message to edit"));
                telegram.script("editMessageCaption", 503, refused(503, "Service Unavailable"));
                ("Book it now?", "editMessageCaption")
            }
            // Held at the gate until it is cut off at 1s.
            _ => {
                telegram.gate(true);
                ("gate: Book it now?", "editMessageText")
            }
        };
        let buttons = vec![Button { id: "s".into(), label: "Sure".into() }, Button { id: "l".into(), label: "Later".into() }];
        let edit = plugin.call(method::EDIT, json!({ "to": person(), "id": sent["id"], "text": text, "buttons": buttons })).await;
        telegram.gate(false);
        let failed = edit.unwrap_err();
        assert_eq!(failed.code, code::PROVIDER, "{case}: the error is still said: {}", failed.message);
        assert!(failed.message.starts_with("Telegram may or may not have applied the edit: "), "{case}: said as one that may have landed: {}", failed.message);
        let new = tokens(&telegram.bodies(call).last().unwrap()["reply_markup"]);
        assert_eq!(new.len(), 2, "{case}");
        let kept = kept_buttons(&plugin);
        let both = old.iter().chain(&new).map(|(_, token)| (token.clone(), Some(message))).collect::<HashMap<_, _>>();
        assert_eq!(kept, both, "{case}: it may have landed, so its buttons are kept beside the old");
        // The keyboard it may have left showing is known to a tap.
        telegram.updates(vec![tap(n as i64 + 1, &format!("q{n}"), &new[0].1, PERSON, message)]);
        let got = until("the tap", || plugin.received().get(n).cloned()).await;
        assert_eq!((got.parts[0].text.as_deref(), got.reply_to), (Some("Sure"), Some(mid(PERSON, message))), "{case}");
        until("the keyboard cleared", || (telegram.calls("editMessageReplyMarkup").len() > n).then_some(())).await;
        assert_eq!(telegram.bodies("editMessageReplyMarkup")[n], json!({ "chat_id": PERSON, "message_id": message, "reply_markup": { "inline_keyboard": [] } }));
        assert_eq!(plugin.kept("callbacks.json"), json!([]), "{case}: both keyboards spent by the tap");
    }
    plugin.stop().await;
}

/// An edit surely refused (a 4xx on its words or on its caption, or a
/// caption too long to try) never landed: its new buttons are forgotten,
/// the old ones kept, and the refusal said as it is.
#[tokio::test]
async fn an_edit_surely_refused_forgets_its_new_buttons_and_keeps_the_old() {
    let telegram = Telegram::start();
    let plugin = direct("edit-refused", &telegram).await;
    let no_text = || refused(400, "Bad Request: there is no text in the message to edit");
    for (n, case) in ["499", "caption 400", "caption too long"].into_iter().enumerate() {
        let sent = plugin.send(with_buttons(send_text("Book it?"), &[("y", "Yes"), ("n", "No")])).await.unwrap();
        let message = number(&sent["id"]);
        let old = tokens(&telegram.bodies("sendMessage")[n]["reply_markup"]);
        let text = match case {
            "499" => {
                telegram.script("editMessageText", 499, refused(499, "Client Closed Request"));
                "Book it now?".to_owned()
            }
            "caption 400" => {
                telegram.script("editMessageText", 400, no_text());
                telegram.script("editMessageCaption", 400, refused(400, "Bad Request: message can't be edited"));
                "Book it now?".to_owned()
            }
            // At most 4096 characters of text, but 1024 of a caption.
            _ => {
                telegram.script("editMessageText", 400, no_text());
                "x".repeat(1025)
            }
        };
        let captions = telegram.calls("editMessageCaption").len();
        let buttons = vec![Button { id: "s".into(), label: "Sure".into() }, Button { id: "l".into(), label: "Later".into() }];
        let failed = plugin.call(method::EDIT, json!({ "to": person(), "id": sent["id"], "text": text, "buttons": buttons })).await.unwrap_err();
        assert_eq!(failed.code, code::REFUSED, "{case}: {}", failed.message);
        assert!(!failed.message.contains("may or may not"), "{case}: a sure refusal: {}", failed.message);
        let tried_caption = telegram.calls("editMessageCaption").len() > captions;
        assert_eq!(tried_caption, case == "caption 400", "{case}: a caption too long is never tried");
        let on_old = old.iter().map(|(_, token)| (token.clone(), Some(message))).collect::<HashMap<_, _>>();
        let kept = kept_buttons(&plugin);
        assert!(on_old.iter().all(|(token, at)| kept.get(token) == Some(at)), "{case}: the old buttons are kept: {kept:?}");
        assert!(!plugin.kept("callbacks.json").to_string().contains("Sure"), "{case}: the new buttons are forgotten: {}", plugin.kept("callbacks.json"));
    }
    plugin.stop().await;
}

/// An edit that may have landed, or land late (a server error, or no
/// answer in `timeout_ms`), keeps its new buttons through a tap on the
/// old keyboard: its keyboard showing later is still known to a tap,
/// rather than orphaned by the old one's clear.
#[tokio::test]
async fn a_tap_on_the_old_keyboard_after_an_edit_that_may_land_late_keeps_the_edits_new_buttons() {
    let telegram = Telegram::start();
    let plugin = direct_with("edit-late", &telegram, json!({ "timeout_ms": 1000 })).await;
    for (n, case) in ["502", "timeout"].into_iter().enumerate() {
        let sent = plugin.send(with_buttons(send_text("Book it?"), &[("y", "Yes"), ("n", "No")])).await.unwrap();
        let message = number(&sent["id"]);
        let old = tokens(&telegram.bodies("sendMessage")[n]["reply_markup"]);
        let text = if case == "502" {
            telegram.script("editMessageText", 502, refused(502, "Bad Gateway"));
            "Book it now?"
        } else {
            // Held at the gate until it is cut off at 1s.
            telegram.gate(true);
            "gate: Book it now?"
        };
        let buttons = vec![Button { id: "s".into(), label: "Sure".into() }, Button { id: "l".into(), label: "Later".into() }];
        let edit = plugin.call(method::EDIT, json!({ "to": person(), "id": sent["id"], "text": text, "buttons": buttons })).await;
        telegram.gate(false);
        let failed = edit.unwrap_err();
        assert_eq!(failed.code, code::PROVIDER, "{case}: {}", failed.message);
        let new = tokens(&telegram.bodies("editMessageText").last().unwrap()["reply_markup"]);
        let on_message = |keyboard: &[(String, String)]| keyboard.iter().map(|(_, token)| (token.clone(), Some(message))).collect::<HashMap<_, _>>();
        // The old keyboard tapped before the edit lands: it is spent, the
        // edit's buttons are spared.
        let at = 2 * n;
        telegram.updates(vec![tap(at as i64 + 1, &format!("qo{n}"), &old[0].1, PERSON, message)]);
        let got = until("the old tap", || plugin.received().get(at).cloned()).await;
        assert_eq!(got.parts[0].text.as_deref(), Some("Yes"), "{case}");
        until("the old keyboard cleared", || (telegram.calls("editMessageReplyMarkup").len() > at).then_some(())).await;
        assert_eq!(kept_buttons(&plugin), on_message(&new), "{case}: the old keyboard is spent; the edit's buttons that may land are kept");
        // The edit lands late, its keyboard showing: a tap on it is known.
        telegram.updates(vec![tap(at as i64 + 2, &format!("qn{n}"), &new[0].1, PERSON, message)]);
        let got = until("the late keyboard's tap", || plugin.received().get(at + 1).cloned()).await;
        assert_eq!((got.parts[0].text.as_deref(), got.reply_to), (Some("Sure"), Some(mid(PERSON, message))), "{case}");
        until("the late keyboard cleared", || (telegram.calls("editMessageReplyMarkup").len() > at + 1).then_some(())).await;
        assert_eq!(plugin.kept("callbacks.json"), json!([]), "{case}: both keyboards spent");
    }
    plugin.stop().await;
}

/// Buttons ride a send's last message: an earlier one uncertain stops the
/// send there, and its buttons, never sent, are not kept.
#[tokio::test]
async fn buttons_never_sent_after_an_uncertain_message_are_not_kept() {
    let telegram = Telegram::start();
    let plugin = direct("buttons-unsent", &telegram).await;
    let send = with_buttons(Send::to(person(), vec![Part::text("fail:500 First"), Part::text("Shall I?")]), &[("y", "Yes"), ("n", "No")]);
    assert_eq!(plugin.send(send).await.unwrap(), json!({ "id": "", "state": "uncertain" }));
    let bodies = telegram.bodies("sendMessage");
    assert_eq!(bodies.len(), 1, "nothing after the uncertain message");
    assert!(bodies[0].get("reply_markup").is_none(), "the buttons ride the last message: {}", bodies[0]);
    assert_eq!(plugin.kept("callbacks.json"), json!([]));
    plugin.stop().await;
}

/// A keyed send tried again after its buttoned message landed: that
/// message is never sent again, and the buttons of the try that finds it
/// landed, never sent, are not kept beside those that went out.
#[tokio::test]
async fn a_keyed_retry_finding_its_buttoned_message_landed_keeps_only_the_buttons_sent() {
    let telegram = Telegram::start();
    let plugin = direct("buttons-replayed", &telegram).await;
    let keyed = |to: &str| {
        let react = Part { to: Some(to.into()), emoji: Some("👍".into()), ..Part::of(PartKind::Reaction) };
        Send { idempotency_key: Some("k8".into()), ..with_buttons(Send::to(person(), vec![Part::text("Shall I?"), react]), &[("y", "Yes"), ("n", "No")]) }
    };
    // The message lands with its buttons; the reaction after it is refused.
    assert_eq!(plugin.send(keyed("not one")).await.unwrap_err().code, code::INVALID_PARAMS);
    let keyboard = tokens(&telegram.bodies("sendMessage")[0]["reply_markup"]);
    assert_eq!(keyboard.len(), 2);
    let sent = plugin.send(keyed(&mid(PERSON, 9))).await.unwrap();
    assert_eq!(sent["state"], "accepted");
    assert_eq!(telegram.calls("sendMessage").len(), 1, "the message landed is never sent again");
    assert_eq!(telegram.calls("setMessageReaction").len(), 1);
    let on_it = keyboard.iter().map(|(_, token)| (token.clone(), Some(number(&sent["id"])))).collect::<HashMap<_, _>>();
    assert_eq!(kept_buttons(&plugin), on_it, "only the buttons that went out are kept, on their message");
    plugin.stop().await;
}

// --- the bot's profile photo -----------------------------------------------------------

/// A small JPEG as its first and last bytes say: enough for the check.
fn jpeg() -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00];
    bytes.extend((0..200u16).map(|n| (n % 251) as u8));
    bytes.extend([0xFF, 0xD9]);
    bytes
}

fn png() -> Vec<u8> {
    let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    bytes.extend([0u8; 64]);
    bytes
}

/// The picture staged as the host stages it, in a file of its own.
fn staged(dir: &Path, name: &str, bytes: &[u8], media_type: &str) -> SetProfilePhoto {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    SetProfilePhoto { path: Some(path.display().to_string()), media_type: Some(media_type.into()), sha256: Some(format!("sha256:{}", "a".repeat(64))), assistant_name: Some("Juniper".into()) }
}

fn photo_result(answer: Value) -> ProfilePhotoResult {
    serde_json::from_value(answer).unwrap()
}

/// A JPEG goes up as Telegram's form wants it: a static photo that names
/// the file attached beside it. With no path, the photo is taken off.
#[tokio::test]
async fn the_bots_photo_is_set_from_a_staged_jpeg_and_cleared_with_none() {
    let telegram = Telegram::start();
    let plugin = direct("profile-photo", &telegram).await;
    let photo = staged(&plugin.dir, "profile-a.jpg", &jpeg(), "image/jpeg");
    let set = photo_result(plugin.call(method::SET_PROFILE_PHOTO, serde_json::to_value(&photo).unwrap()).await.unwrap());
    assert_eq!(set, ProfilePhotoResult::applied());
    let calls = telegram.calls("setMyProfilePhoto");
    assert_eq!(calls.len(), 1);
    let form = calls[0].form.clone().expect("a multipart form");
    let field: Value = serde_json::from_str(&form.fields["photo"]).unwrap();
    assert_eq!(field, json!({ "type": "static", "photo": "attach://avatar" }));
    assert_eq!((form.field.as_str(), form.filename.as_str(), form.mime.as_str()), ("avatar", "avatar.jpg", "image/jpeg"));
    assert_eq!(form.bytes, jpeg(), "the staged bytes, whole");
    assert!(calls[0].path.starts_with(&format!("/bot{TOKEN}/")));
    // Cleared: no path.
    let cleared = photo_result(plugin.call(method::SET_PROFILE_PHOTO, json!({})).await.unwrap());
    assert_eq!(cleared, ProfilePhotoResult::applied());
    assert_eq!(telegram.calls("removeMyProfilePhoto").len(), 1);
    assert_eq!(telegram.calls("setMyProfilePhoto").len(), 1, "clearing uploads nothing");
    plugin.stop().await;
}

/// Telegram takes a JPEG only: a PNG, said or found, is skipped in words
/// and never sent.
#[tokio::test]
async fn a_photo_that_is_not_a_jpeg_is_skipped_and_never_sent() {
    let telegram = Telegram::start();
    let plugin = direct("profile-photo-png", &telegram).await;
    for photo in [staged(&plugin.dir, "a.png", &png(), "image/png"), staged(&plugin.dir, "b.jpg", &png(), "image/jpeg"), staged(&plugin.dir, "c.jpg", &jpeg(), "image/webp")] {
        let skipped = photo_result(plugin.call(method::SET_PROFILE_PHOTO, serde_json::to_value(&photo).unwrap()).await.unwrap());
        assert!(!skipped.applied, "{skipped:?}");
        assert_eq!(skipped.skipped_reason.as_deref(), Some("Telegram takes only a JPEG profile photo"));
    }
    // A staged file that is not there is the host's mistake.
    let gone = SetProfilePhoto { path: Some(plugin.dir.join("gone.jpg").display().to_string()), media_type: Some("image/jpeg".into()), ..SetProfilePhoto::default() };
    let err = plugin.call(method::SET_PROFILE_PHOTO, serde_json::to_value(&gone).unwrap()).await.unwrap_err();
    assert_eq!(err.code, code::INVALID_PARAMS, "{err:?}");
    assert!(telegram.calls("setMyProfilePhoto").is_empty(), "nothing was sent");
    plugin.stop().await;
}

/// A check sets nothing: no upload, nothing taken off.
#[tokio::test]
async fn a_check_only_sets_no_profile_photo() {
    let telegram = Telegram::start();
    let dir = scratch("telegram-profile-photo-check");
    let (plugin, configured) = Direct::checking(&dir, &telegram, TOKEN).await;
    configured.unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let photo = staged(&dir, "p.jpg", &jpeg(), "image/jpeg");
    for params in [serde_json::to_value(&photo).unwrap(), json!({})] {
        let skipped = photo_result(plugin.call(method::SET_PROFILE_PHOTO, params).await.unwrap());
        assert!(!skipped.applied && skipped.skipped_reason.is_some(), "{skipped:?}");
    }
    assert_eq!(telegram.seen().iter().map(|seen| seen.call.clone()).collect::<Vec<_>>(), ["getMe"]);
    plugin.stop().await;
}

/// Through the host: Telegram's refusal and its limit are skips in words
/// that never hold the token, and the channel's health stays as it was.
#[tokio::test]
async fn a_refused_or_limited_profile_photo_is_a_skip_and_the_channel_stays_healthy() {
    let telegram = Telegram::start();
    let run = hosted("profile-photo", &telegram, TOKEN).await;
    assert_eq!(run.health.state, HealthState::Ok, "{:?}", run.health);
    assert!(run.host.sets_profile_photo(CHANNEL), "its manifest says profile_photo, spec 2");
    let dir = scratch("telegram-profile-photo-hosted");
    let photo = staged(&dir, "p.jpg", &jpeg(), "image/jpeg");
    telegram.script("setMyProfilePhoto", 400, refused(400, &format!("Bad Request: PHOTO_INVALID_DIMENSIONS at /bot{TOKEN}/setMyProfilePhoto")));
    let refused = run.host.set_profile_photo(CHANNEL, photo.clone()).await.unwrap();
    assert!(!refused.applied, "{refused:?}");
    let why = refused.skipped_reason.clone().unwrap();
    assert!(why.contains("PHOTO_INVALID_DIMENSIONS") && why.contains("400"), "{why}");
    assert!(clean(&why), "{why}");
    telegram.script("setMyProfilePhoto", 429, limited(30));
    let slowed = run.host.set_profile_photo(CHANNEL, photo.clone()).await.unwrap();
    assert!(!slowed.applied && slowed.skipped_reason.as_deref().unwrap_or_default().contains("429"), "{slowed:?}");
    assert_eq!(telegram.calls("setMyProfilePhoto").len(), 2, "a limit is never tried again at once");
    // A Bot API server that does not know these methods (404) is a skip,
    // never a bad token, whether setting or clearing.
    telegram.script("setMyProfilePhoto", 404, crate::refused(404, &format!("Not Found: /bot{TOKEN}/setMyProfilePhoto")));
    let unknown = run.host.set_profile_photo(CHANNEL, photo.clone()).await.unwrap();
    let why = unknown.skipped_reason.clone().unwrap_or_default();
    assert!(!unknown.applied && why.contains("does not set profile photos") && why.contains("404"), "{unknown:?}");
    assert!(clean(&why), "{why}");
    telegram.script("removeMyProfilePhoto", 404, crate::refused(404, "Not Found"));
    let unknown = run.host.set_profile_photo(CHANNEL, SetProfilePhoto::default()).await.unwrap();
    assert!(!unknown.applied && unknown.skipped_reason.as_deref().unwrap_or_default().contains("does not set profile photos"), "{unknown:?}");
    // And then it goes.
    assert_eq!(run.host.set_profile_photo(CHANNEL, photo).await.unwrap(), ProfilePhotoResult::applied());
    assert_eq!(run.host.set_profile_photo(CHANNEL, SetProfilePhoto::default()).await.unwrap(), ProfilePhotoResult::applied());
    tokio::time::sleep(Duration::from_millis(200)).await;
    let healths = run.kept.health.lock().unwrap().clone();
    assert!(healths.iter().all(|health| health.state == HealthState::Ok), "{healths:?}");
    run.host.stop(CHANNEL).await;
}
