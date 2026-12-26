//! The built-in Sendblue plugin, run as the host runs it, against a
//! stand-in Sendblue that behaves as the real one was seen to: its live
//! event stream (server-sent events, dropped and refused at will), groups,
//! SMS, our own sends echoed, tapbacks, sends that land after they timed
//! out, uploads, the message list, typing on old firmware, and files. No
//! webhook reaches it: everything comes in over the stream it opens, or the
//! history it reads.

mod common;

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{allow, pill_dir, programs, scratch, spec, until, KEY_ID, SECRET};
use pill_plugin::book::{Book, ChannelSpec, Fut};
use pill_plugin::host::{Host, HookRefused, Options};
use pill_plugin::manifest::{Address, ConversationKind, PartKind};
use pill_plugin::protocol::{
    code, method, ConversationRef, DeliveryState, Health, HealthState, InboundEvent, LocationFix, LocationQuery, LocationRequest, LocationState, Membership, Part, ProfilePhotoResult, Received, Send, SendState,
    SetProfilePhoto, Status, Target, Transport, Typing,
};
use serde_json::{json, Value};

const CHANNEL: &str = "sb";
const LINE: &str = "+15550000002";
const PERSON: &str = "+15550000001";
/// The check health and Sendblue's clock make: one row of the message list.
const PROBE: &str = "/api/v2/messages?limit=1";
/// A number whose Messages has iMessage off.
const SMS: &str = "+15550000777";
/// One that refuses a threaded reply though nothing said it was SMS.
const UNTHREADED: &str = "+15550000778";
/// A shared line, whose contact card is not the account's to change.
const SHARED_LINE: &str = "+15550000003";
/// A line past Sendblue's limit for contact cards.
const LIMITED_LINE: &str = "+15550000004";

// --- a record that keeps everything ------------------------------------------

#[derive(Default)]
struct Kept {
    received: Mutex<Vec<Received>>,
    typing: Mutex<Vec<Typing>>,
    status: Mutex<Vec<Status>>,
    membership: Mutex<Vec<Membership>>,
    health: Mutex<Vec<Health>>,
}

impl Kept {
    fn received(&self) -> Vec<Received> {
        self.received.lock().unwrap().clone()
    }
}

impl Book for Kept {
    fn channels(&self) -> Fut<'_, Result<Vec<ChannelSpec>, String>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn secret(&self, name: &str) -> Option<String> {
        match name {
            "key" => Some(KEY_ID.into()),
            "secret" => Some(SECRET.into()),
            _ => None,
        }
    }

    fn received(&self, _channel: &str, received: Received) -> Fut<'_, Result<(), String>> {
        self.received.lock().unwrap().push(received);
        Box::pin(async { Ok(()) })
    }

    fn health(&self, _channel: &str, health: Health, _next: Option<Duration>) -> Fut<'_, ()> {
        self.health.lock().unwrap().push(health);
        Box::pin(async {})
    }

    fn status(&self, _channel: &str, status: Status) -> Fut<'_, ()> {
        self.status.lock().unwrap().push(status);
        Box::pin(async {})
    }

    fn membership(&self, _channel: &str, membership: Membership) -> Fut<'_, ()> {
        self.membership.lock().unwrap().push(membership);
        Box::pin(async {})
    }

    fn typing(&self, _channel: &str, typing: Typing) -> Fut<'_, ()> {
        self.typing.lock().unwrap().push(typing);
        Box::pin(async {})
    }
}

// --- a stand-in Sendblue -------------------------------------------------------

#[derive(Default)]
struct Said {
    /// Every request: method, path with its query, body.
    requests: Vec<(String, String, Vec<u8>)>,
    /// What it sent, as its message list shows it.
    outbound: Vec<Value>,
    /// What came in, for the list.
    inbound: Vec<Value>,
    /// Uploads: file name, content type, bytes.
    uploads: Vec<(String, String, Vec<u8>)>,
    /// What an upload is answered instead, when set: its status and body.
    upload_refused: Option<(u16, String)>,
    next: u32,
    /// What `/api/lines` and `/api/accounts/limits` answer; none, a 404 (as
    /// Sendblue does for an endpoint an account does not have).
    lines: Option<Value>,
    limits: Option<Value>,
    /// The plan endpoints never answer (as long as a test cares).
    stall_probes: bool,
    /// Typing indicators held unanswered until the test lets them go.
    typing_hold: Option<Arc<Hold>>,
    /// Reads of the inbound history held so, as a message list slow to
    /// come.
    list_hold: Option<Arc<Hold>>,
    /// Sends whose words start `held:`: taken at once, answered only once
    /// let go.
    send_hold: Option<Arc<Hold>>,
    /// Each open event stream: what is written to it, `None` to close it.
    streams: Vec<std::sync::mpsc::Sender<Option<String>>>,
    /// The headers each opening of the stream came with.
    stream_heads: Vec<HashMap<String, String>>,
    /// How many streams were answered 200.
    opened: usize,
    /// Answered instead of a stream, while set.
    refuse_stream: Option<u16>,
    /// Each stream gives one heartbeat and closes at once.
    flap_stream: bool,
    /// How far Sendblue's clock is from this machine's, in ms: when set, its
    /// check answers with a `Date` by that clock (none otherwise).
    clock_ms: Option<i64>,
    /// Connections kept open after each answer (no `connection: close`),
    /// each serving requests one after another until it closes, as
    /// Sendblue's front does ([`Fake::keep_alive`]).
    keep_alive: bool,
    /// How many connections were made to it.
    connections: usize,
    /// Each request's connection (numbered from 1 as they came) and route.
    on: Vec<(usize, String)>,
}

/// Requests the stand-in keeps unanswered until the test lets them go: the
/// proof that another went beside them while they were still out, however
/// loaded the machine is, where a stall of a set length only races its
/// clock.
#[derive(Default)]
struct Hold {
    held: Mutex<Held>,
    changed: std::sync::Condvar,
}

#[derive(Clone, Copy, Debug, Default)]
struct Held {
    /// How many came to it.
    came: usize,
    /// How many it holds now.
    now: usize,
    /// Let go: whatever comes after goes at once.
    open: bool,
}

/// The longest a request is held, should a test fail before it lets go.
const HELD_MOST: Duration = Duration::from_secs(60);

/// The longest a send asked beside a held request may take: well past the
/// host's own wait (`call_wait`, 10 s in [`start`]) and well short of
/// [`HELD_MOST`] and the plugin's 60 s wait, so a send that queues behind a
/// held request fails here whatever those waits become, never passing once
/// the hold times out.
const BESIDE_MOST: Duration = Duration::from_secs(20);

/// What is asked beside a held request, within [`BESIDE_MOST`].
async fn beside<F: std::future::Future>(what: &str, asked: F) -> F::Output {
    tokio::time::timeout(BESIDE_MOST, asked).await.unwrap_or_else(|_| panic!("{what} waited {BESIDE_MOST:?} behind a held request"))
}

impl Hold {
    fn new() -> Arc<Hold> {
        Arc::default()
    }

    /// On the request's own thread: back once let go.
    fn wait(&self) {
        let mut held = self.held.lock().unwrap();
        held.came += 1;
        held.now += 1;
        let (mut held, _) = self.changed.wait_timeout_while(held, HELD_MOST, |held| !held.open).unwrap();
        held.now -= 1;
    }

    fn state(&self) -> Held {
        *self.held.lock().unwrap()
    }

    fn open(&self) {
        self.held.lock().unwrap().open = true;
        self.changed.notify_all();
    }

    /// Until `n` requests have come to it (looked at often: what is sent
    /// next is sent as soon as they are held).
    async fn came(&self, n: usize) {
        for _ in 0..2000 {
            if self.state().came >= n {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("waited 10 s for {n} held: {:?}", self.state());
    }
}

thread_local! {
    /// Whether the connection this thread serves is kept alive: its
    /// answers then leave out `connection: close`.
    static KEEP_ALIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[derive(Clone)]
struct Fake {
    addr: SocketAddr,
    said: Arc<Mutex<Said>>,
}

impl Fake {
    fn start() -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let fake = Fake { addr: listener.local_addr().unwrap(), said: Arc::default() };
        let serving = fake.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let number = {
                    let mut said = serving.said.lock().unwrap();
                    said.connections += 1;
                    said.connections
                };
                let fake = serving.clone();
                std::thread::spawn(move || fake.serve(stream, number));
            }
        });
        fake
    }

    /// A stand-in whose connections are kept alive, so the plugin's kept
    /// connections are reused for real.
    fn keep_alive() -> Fake {
        let fake = Fake::start();
        fake.said.lock().unwrap().keep_alive = true;
        fake
    }

    /// The connections the requests to `route` came on, in order.
    fn connections_of(&self, route: &str) -> Vec<usize> {
        self.said.lock().unwrap().on.iter().filter(|(_, at)| at == route).map(|(number, _)| *number).collect()
    }

    fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// The bodies posted to a path, in order.
    fn posted(&self, path: &str) -> Vec<Value> {
        self.said.lock().unwrap().requests.iter().filter(|(method, at, _)| method == "POST" && at == path).map(|(_, _, body)| serde_json::from_slice(body).unwrap_or(Value::Null)).collect()
    }

    /// The message list's reads, but for the one-row check health and the
    /// clock make.
    fn queries(&self) -> Vec<String> {
        self.said.lock().unwrap().requests.iter().filter(|(_, at, _)| at.starts_with("/api/v2/messages") && at != PROBE).map(|(_, at, _)| at.clone()).collect()
    }

    /// Whether anything asked a webhook endpoint.
    fn asked_webhooks(&self) -> bool {
        self.said.lock().unwrap().requests.iter().any(|(_, at, _)| at.contains("webhook"))
    }

    /// The inbound history's reads (the poll's, a backfill's).
    fn inbound_reads(&self) -> Vec<String> {
        self.queries().into_iter().filter(|query| query.contains("is_outbound=false")).collect()
    }

    fn opened(&self) -> usize {
        self.said.lock().unwrap().opened
    }

    fn stream_tries(&self) -> usize {
        self.said.lock().unwrap().stream_heads.len()
    }

    /// Written to every open stream as it is.
    fn write(&self, raw: &str) {
        self.said.lock().unwrap().streams.retain(|stream| stream.send(Some(raw.to_owned())).is_ok());
    }

    /// One event, as `data:` with an id.
    fn event(&self, id: &str, body: &Value) {
        self.write(&format!("id: {id}\ndata: {body}\n\n"));
    }

    /// Every open stream closed, as a dropped connection.
    fn drop_streams(&self) {
        for stream in self.said.lock().unwrap().streams.drain(..) {
            let _ = stream.send(None);
        }
    }

    /// The stream's answer: held open, written to as events come.
    fn stream(&self, stream: &mut std::net::TcpStream, headers: HashMap<String, String>) {
        let refused = {
            let mut said = self.said.lock().unwrap();
            said.stream_heads.push(headers);
            said.refuse_stream
        };
        if let Some(status) = refused {
            return reply(stream, status, r#"{"message":"the stream is not open to you"}"#, &[]);
        }
        let (tx, rx) = std::sync::mpsc::channel::<Option<String>>();
        // No length and no chunks: the body is what comes until it closes.
        if stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncache-control: no-cache\r\n\r\n").is_err() {
            return;
        }
        let _ = stream.flush();
        if self.said.lock().unwrap().flap_stream {
            self.said.lock().unwrap().opened += 1;
            let _ = stream.write_all(b"event: heartbeat\ndata: {}\n\n");
            let _ = stream.flush();
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
        {
            let mut said = self.said.lock().unwrap();
            said.streams.push(tx);
            said.opened += 1;
        }
        while let Ok(Some(text)) = rx.recv() {
            if stream.write_all(text.as_bytes()).and_then(|()| stream.flush()).is_err() {
                return;
            }
        }
        let _ = stream.shutdown(Shutdown::Both);
    }

    /// A connection served: one request, or with [`Fake::keep_alive`] one
    /// after another until it closes (an event stream or a file holds it
    /// to the end).
    fn serve(&self, stream: std::net::TcpStream, number: usize) {
        let keep = self.said.lock().unwrap().keep_alive;
        KEEP_ALIVE.with(|on| on.set(keep));
        let mut reader = BufReader::new(stream);
        while let Some((method, path, headers, body)) = read_request(&mut reader) {
            let route = path.split('?').next().unwrap_or_default().to_owned();
            self.said.lock().unwrap().on.push((number, route.clone()));
            let held = route == "/api/v2/events" || route.starts_with("/media/");
            self.answer(reader.get_mut(), method, path, headers, body);
            if !keep || held {
                return;
            }
        }
    }

    fn answer(&self, stream: &mut std::net::TcpStream, method: String, path: String, headers: HashMap<String, String>, body: Vec<u8>) {
        self.said.lock().unwrap().requests.push((method.clone(), path.clone(), body.clone()));
        let keyed = headers.get("sb-api-key-id").map(String::as_str) == Some(KEY_ID) && headers.get("sb-api-secret-key").map(String::as_str) == Some(SECRET);
        let route = path.split('?').next().unwrap_or_default().to_owned();
        if route.starts_with("/media/") {
            return media(stream, &route);
        }
        if !keyed {
            return reply(stream, 401, "{\"message\":\"Unauthorized\"}", &[]);
        }
        let json: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        match (method.as_str(), route.as_str()) {
            ("GET", "/api/v2/events") => self.stream(stream, headers),
            ("GET", "/api/lines" | "/api/accounts/limits") => {
                if self.said.lock().unwrap().stall_probes {
                    std::thread::sleep(Duration::from_secs(15));
                    return;
                }
                let said = self.said.lock().unwrap();
                let body = if route == "/api/lines" { said.lines.clone() } else { said.limits.clone() };
                drop(said);
                match body {
                    Some(body) => reply(stream, 200, &body.to_string(), &[]),
                    None => reply(stream, 404, r#"{"message":"no such path"}"#, &[]),
                }
            }
            ("POST", "/api/send-group-message") if json["group_id"] == "g-planless" => {
                reply(stream, 400, r#"{"status":"ERROR","error_message":"Group messaging is not available on your plan. Upgrade to Blue Ocean."}"#, &[])
            }
            ("POST", "/api/send-group-message") if json["group_id"] == "g-planless-403" => {
                reply(stream, 403, r#"{"status":"ERROR","error_message":"This feature is not included in your plan. Upgrade to Blue Ocean."}"#, &[])
            }
            ("POST", "/api/send-message" | "/api/send-group-message") => {
                let content = json["content"].as_str().unwrap_or_default().to_owned();
                let number = json["number"].as_str().unwrap_or_default();
                if json.get("reply_to").is_some() && (number == SMS || number == UNTHREADED) {
                    return reply(stream, 400, r#"{"status":"ERROR","error_message":"threaded replies are not supported over SMS"}"#, &[]);
                }
                // A handle it does not know: the send's own refusal.
                if json["reply_to"]["message_handle"] == "no-such" {
                    return reply(stream, 400, r#"{"status":"ERROR","error_message":"The message to reply to was not found"}"#, &[]);
                }
                let handle = {
                    let mut said = self.said.lock().unwrap();
                    said.next += 1;
                    let handle = format!("sb-{}", said.next);
                    // Lost on the way: it lands, and nothing says so yet.
                    // Kept as Messages shows it: straight quotes, one space.
                    if !content.starts_with("lost:") {
                        let shown = content.replace(['‘', '’'], "'").replace(['“', '”'], "\"").split_whitespace().collect::<Vec<_>>().join(" ");
                        said.outbound.push(json!({ "message_handle": handle, "number": json["number"], "group_id": json["group_id"], "content": shown,
                            "media_url": json["media_url"], "is_outbound": true, "status": "QUEUED", "sendblue_number": json["from_number"] }));
                    }
                    handle
                };
                // It took the message and answers after the caller gave up.
                if content.starts_with("slow:") || content.starts_with("lost:") {
                    std::thread::sleep(Duration::from_millis(1500));
                }
                // It took the message and answers once the test lets it.
                let hold = self.said.lock().unwrap().send_hold.clone().filter(|_| content.starts_with("held:"));
                if let Some(hold) = hold {
                    hold.wait();
                }
                reply(stream, 200, &format!(r#"{{"status":"QUEUED","message_handle":"{handle}"}}"#), &[]);
            }
            ("POST", "/api/upload-file") if self.said.lock().unwrap().upload_refused.is_some() => {
                let (status, said) = self.said.lock().unwrap().upload_refused.clone().unwrap();
                reply(stream, status, &said, &[]);
            }
            ("POST", "/api/upload-file") => {
                let text = String::from_utf8_lossy(&body).into_owned();
                let name = text.split("filename=\"").nth(1).and_then(|rest| rest.split('"').next()).unwrap_or_default().to_owned();
                let kind = text.split("Content-Type: ").nth(1).and_then(|rest| rest.split("\r\n").next()).unwrap_or_default().to_owned();
                let start = body.windows(4).position(|window| window == b"\r\n\r\n").map_or(0, |at| at + 4);
                let end = body.windows(4).rposition(|window| window == b"\r\n--").unwrap_or(body.len());
                self.said.lock().unwrap().uploads.push((name.clone(), kind, body[start..end].to_vec()));
                reply(stream, 200, &format!(r#"{{"status":"OK","media_url":"https://cdn.sendblue.co/uploads/{name}"}}"#), &[]);
            }
            ("POST", "/api/send-typing-indicator") if self.said.lock().unwrap().typing_hold.is_some() => {
                let hold = self.said.lock().unwrap().typing_hold.clone();
                if let Some(hold) = hold {
                    hold.wait();
                }
                reply(stream, 200, r#"{"status":"OK"}"#, &[]);
            }
            // As Sendblue answers typing-v2 (`state`, `max_duration_ms`)
            // from a line on older firmware.
            ("POST", "/api/send-typing-indicator") if json.get("state").is_some() => reply(
                stream,
                503,
                r#"{"status":"ERROR","error_message":"Worker firmware 1.4.2 does not yet support typing-v2 (state, max_duration_ms). Update the worker, or send the typing indicator without them."}"#,
                &[],
            ),
            // As Sendblue: a reaction's answer echoes the message reacted to.
            ("POST", "/api/send-reaction") => {
                let target = json["message_handle"].as_str().unwrap_or_default().to_owned();
                reply(stream, 200, &format!(r#"{{"status":"OK","message":"Reaction request sent","message_handle":"{target}","reaction":"like"}}"#), &[]);
            }
            ("POST", "/api/send-typing-indicator" | "/api/mark-read") => reply(stream, 200, r#"{"status":"OK"}"#, &[]),
            // As Sendblue's live location: by the contact's number, from
            // the line asked about.
            ("GET", location) if location.starts_with("/api/location/") => match location.trim_start_matches("/api/location/") {
                "%2B15550000001" => reply(
                    stream,
                    200,
                    r#"{"status":"OK","state":"shared_with_fix","location":{"latitude":25.2048,"longitude":55.2708,"accuracy":12.5,"at":"2026-12-13T03:30:00.000Z"}}"#,
                    &[],
                ),
                // The placeholder Sendblue shows before a fix comes.
                "%2B15550000010" => reply(stream, 200, r#"{"state":"shared_with_fix","location":{"latitude":0,"longitude":0}}"#, &[]),
                "%2B15550000012" => reply(stream, 200, r#"{"data":{"state":"not_shared"}}"#, &[]),
                "%2B15550000013" => reply(stream, 200, r#"{"state":"shared_no_fix_yet"}"#, &[]),
                "%2B15550000014" => reply(stream, 429, r#"{"message":"slow down"}"#, &[("retry-after", "2")]),
                _ => reply(stream, 404, r#"{"message":"no location shared"}"#, &[]),
            },
            ("POST", "/api/request-location") => reply(stream, 200, r#"{"status":"OK","message_handle":"loc-req-1"}"#, &[]),
            // As Sendblue's contact card: a dedicated line takes its photo; a
            // shared one, or one past the limit, does not.
            ("POST", "/api/v2/contact-sharing/profile") => match json["fromNumber"].as_str().unwrap_or_default() {
                SHARED_LINE => reply(stream, 403, r#"{"status":"ERROR","error_message":"Contact card customization is not available on shared lines"}"#, &[]),
                LIMITED_LINE => reply(stream, 429, r#"{"message":"slow down"}"#, &[("retry-after", "600")]),
                _ => reply(stream, 200, r#"{"status":"OK"}"#, &[]),
            },
            ("GET", "/api/v2/messages") => {
                let hold = self.said.lock().unwrap().list_hold.clone().filter(|_| path.contains("is_outbound=false"));
                if let Some(hold) = hold {
                    hold.wait();
                }
                let query: HashMap<String, String> = path.split_once('?').map(|(_, query)| query).unwrap_or_default().split('&').filter_map(|pair| pair.split_once('=')).map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
                let offset: usize = query.get("offset").and_then(|n| n.parse().ok()).unwrap_or(0);
                let limit: usize = query.get("limit").and_then(|n| n.parse().ok()).unwrap_or(100);
                // As Sendblue: only rows changed at or after the time asked
                // (the same ISO form sorts as text); a row with no date always.
                let from = query.get("updated_at_gte").map(|at| at.replace("%3A", ":")).unwrap_or_default();
                let said = self.said.lock().unwrap();
                let rows = if query.get("is_outbound").map(String::as_str) == Some("true") { &said.outbound } else { &said.inbound };
                let changed = |row: &&Value| ["date_updated", "date_sent"].iter().find_map(|key| row[*key].as_str()).is_none_or(|at| at >= from.as_str());
                let page: Vec<Value> = rows.iter().filter(changed).skip(offset).take(limit).cloned().collect();
                let body = json!({ "data": page }).to_string();
                // Its clock, on every answer (the check reads it from here).
                let date = said.clock_ms.map(|off| http_date(now_ms() + off));
                drop(said);
                let headers: Vec<(&str, &str)> = date.as_deref().map(|date| ("date", date)).into_iter().collect();
                reply(stream, 200, &body, &headers);
            }
            _ => reply(stream, 404, r#"{"message":"no such path"}"#, &[]),
        }
    }
}

/// A request as the stand-in reads it: method, path (its query too),
/// headers and body.
type Request = (String, String, HashMap<String, String>, Vec<u8>);

/// One request; none once the connection closes.
fn read_request(reader: &mut BufReader<std::net::TcpStream>) -> Option<Request> {
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return None;
    }
    let mut words = line.split_whitespace();
    let (method, target) = (words.next().unwrap_or_default().to_owned(), words.next().unwrap_or_default().to_owned());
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
    reader.read_exact(&mut body).ok()?;
    Some((method, path, headers, body))
}

fn reply(stream: &mut std::net::TcpStream, status: u16, body: &str, headers: &[(&str, &str)]) {
    let close = if KEEP_ALIVE.with(std::cell::Cell::get) { "" } else { "connection: close\r\n" };
    let mut head = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\n{close}", body.len());
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    let _ = stream.write_all(format!("{head}\r\n{body}").as_bytes());
    let _ = stream.flush();
}

/// Files: a small picture, a large file that says its size, one that does
/// not (streamed in chunks), and a redirect.
fn media(stream: &mut std::net::TcpStream, route: &str) {
    let bytes = |n: usize| (0..n).map(|i| (i % 251) as u8).collect::<Vec<u8>>();
    match route {
        "/media/small.png" => {
            let body = bytes(1000);
            let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: image/png\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).as_bytes());
            let _ = stream.write_all(&body);
        }
        "/media/big.bin" => {
            let body = bytes(5000);
            let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: application/octet-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).as_bytes());
            let _ = stream.write_all(&body);
        }
        "/media/stream.bin" => {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/octet-stream\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n");
            for _ in 0..10 {
                let chunk = bytes(500);
                let _ = stream.write_all(format!("{:x}\r\n", chunk.len()).as_bytes());
                let _ = stream.write_all(&chunk);
                let _ = stream.write_all(b"\r\n");
                let _ = stream.flush();
            }
            let _ = stream.write_all(b"0\r\n\r\n");
        }
        "/media/hop" => reply(stream, 302, "", &[("location", "/media/small.png")]),
        _ => reply(stream, 404, "", &[]),
    }
    let _ = stream.flush();
}

// --- the host, the plugin and the stand-in together ----------------------------

struct Run {
    host: Arc<Host>,
    kept: Arc<Kept>,
    fake: Fake,
    dir: PathBuf,
    /// What the plugin said when it started.
    health: Health,
}

async fn run(name: &str, line: Option<&str>) -> Run {
    run_on(name, line, Fake::start()).await
}

async fn run_on(name: &str, line: Option<&str>, fake: Fake) -> Run {
    run_waiting(name, line, fake, 400).await
}

async fn run_waiting(name: &str, line: Option<&str>, fake: Fake, timeout_ms: u64) -> Run {
    let dir = scratch(&format!("sendblue-{name}"));
    start(dir, line, fake, json!({ "timeout_ms": timeout_ms })).await
}

/// The plugin started in `dir` (kept from an earlier run, if there was
/// one), its stream opened. The poll is an hour apart and the stream's
/// first wait short unless `more` says otherwise.
async fn start(dir: PathBuf, line: Option<&str>, fake: Fake, more: Value) -> Run {
    let kept = Arc::new(Kept::default());
    let mut channel = spec(CHANNEL, &pill_dir().join("plugins/sendblue"), &dir);
    channel.approved = allow(channel.approved, "127.0.0.1");
    let mut settings = json!({ "base_url": fake.url(), "timeout_ms": 400, "poll_ms": 3_600_000, "stream_retry_ms": 50 });
    for (name, value) in more.as_object().unwrap() {
        settings[name] = value.clone();
    }
    if let Some(line) = line {
        settings["from_number"] = json!(line);
    }
    channel.settings = settings;
    channel.secrets = vec![("api_key_id".into(), "key".into()), ("api_secret".into(), "secret".into())];
    let options = Options { built_in_programs: vec![programs()], call_wait: Duration::from_secs(10), check_every: None, restart: false, ..Options::default() };
    let host = Host::new(kept.clone(), options);
    let before = fake.opened();
    let refused = fake.said.lock().unwrap().refuse_stream.is_some();
    let health = host.start(channel).await.unwrap();
    assert_eq!(health.state, HealthState::Ok, "{health:?}");
    assert_eq!(host.version(CHANNEL), Some(2));
    if !refused {
        until("the event stream, open", || (fake.opened() > before).then_some(())).await;
    }
    Run { host, kept, fake, dir, health }
}

impl Run {
    /// One row as Sendblue gives it: a message lands in the message list
    /// and the stream says so with minimal data (its handle, and a plan when
    /// it names one), so what is passed on is always the listed row; typing
    /// and our own statuses come over the stream whole. A row given with no
    /// `service` came by iMessage: Sendblue names one on every message.
    async fn deliver(&self, body: Value) {
        let n = DELIVERED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.deliver_as(&format!("evt_{n}"), body).await;
    }

    async fn deliver_as(&self, id: &str, mut body: Value) {
        if body["is_typing"].is_null() && body["is_outbound"] != true && body.get("service").is_none() {
            body["service"] = json!("iMessage");
        }
        let (kind, data) = if body["is_typing"].is_boolean() {
            ("typing.changed", body)
        } else if body["is_outbound"] == true {
            ("message.updated", body)
        } else {
            let mut listed = body.clone();
            if listed.get("service").is_none() {
                listed["service"] = json!("iMessage");
            }
            self.fake.said.lock().unwrap().inbound.push(listed);
            let mut minimal = json!({ "message_handle": body["message_handle"] });
            if let Some(plan) = body.get("plan") {
                minimal["plan"] = plan.clone();
            }
            ("message.received", minimal)
        };
        let envelope = json!({ "id": id, "type": kind, "occurred_at": "2026-12-07T10:00:00.000Z", "version": 1, "data": data });
        self.fake.event(id, &envelope);
    }

    /// Waits until the plugin has said everything about a marker message.
    async fn settle(&self) {
        let before = self.kept.received().len();
        let marker = format!("marker-{before}");
        self.deliver(json!({ "content": "marker", "number": "+15550000555", "message_handle": marker, "sendblue_number": LINE })).await;
        until("the marker", || self.kept.received().iter().find(|one| one.id.as_deref() == Some(marker.as_str())).map(|_| ())).await;
        self.kept.received.lock().unwrap().retain(|one| one.id.as_deref() != Some(marker.as_str()));
    }

    async fn stop(self) {
        let dir = self.dir.clone();
        self.stop_keeping().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Stopped, its folder kept for the next start.
    async fn stop_keeping(self) -> PathBuf {
        self.host.stop_all().await;
        self.dir
    }
}

static DELIVERED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);

fn person(address: &str) -> Target {
    Target { kind: Address::Phone, address: address.into() }
}

fn text_to(to: &str, text: &str, key: &str) -> Send {
    Send { idempotency_key: Some(key.into()), ..Send::to(person(to), vec![Part::text(text)]) }
}

// --- the tests -----------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn group_messages_are_kept_with_their_group_key_members_and_name_and_one_to_one_is_direct() {
    let run = run("groups", Some(LINE)).await;
    run.deliver(json!({ "content": "Who's in for dinner?", "from_number": "+15550000003", "number": "+15550000003", "message_type": "group", "group_id": "g-1234",
        "group_display_name": "Dinner", "participants": ["+15550000001", "+1 555 000 0003"], "message_handle": "g-1", "sendblue_number": LINE, "service": "iMessage" }))
        .await;
    run.deliver(json!({ "content": "hello", "from_number": PERSON, "number": PERSON, "message_type": "message", "message_handle": "d-1", "sendblue_number": LINE })).await;
    let received = until("both", || Some(run.kept.received()).filter(|all| all.len() == 2)).await;
    let group = &received[0];
    assert_eq!(group.from, person("+15550000003"));
    let talk = group.conversation.clone().unwrap();
    assert_eq!((talk.kind, talk.key.as_deref(), talk.name.as_deref()), (ConversationKind::Group, Some("group:g-1234"), Some("Dinner")));
    assert_eq!(talk.participants, vec![person(PERSON), person("+15550000003")]);
    assert_eq!(group.parts, vec![Part::text("Who's in for dinner?")]);
    let direct = &received[1];
    assert_eq!(direct.conversation.as_ref().map(|talk| talk.kind), Some(ConversationKind::Direct));
    // The group's members, seen for the first time.
    let membership = until("membership", || run.kept.membership.lock().unwrap().first().cloned()).await;
    assert_eq!(membership.conversation.key.as_deref(), Some("group:g-1234"));
    assert_eq!(membership.participants.len(), 2);
    // A send to the group goes to Sendblue's group send.
    let to_group = Send {
        conversation: Some(ConversationRef { kind: ConversationKind::Group, key: "group:g-1234".into() }),
        idempotency_key: Some("group-1".into()),
        ..Send::to(Target { kind: Address::GroupId, address: "group:g-1234".into() }, vec![Part::text("I'm in")])
    };
    let sent = run.host.send_full(CHANNEL, to_group).await.unwrap();
    assert_eq!(sent.state, SendState::Accepted);
    let posted = run.fake.posted("/api/send-group-message");
    assert_eq!(posted.len(), 1);
    assert_eq!((posted[0]["group_id"].as_str(), posted[0]["from_number"].as_str(), posted[0]["content"].as_str()), (Some("g-1234"), Some(LINE), Some("I'm in")));
    assert!(run.fake.posted("/api/send-message").is_empty());
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sms_is_the_basic_transport_and_a_reply_over_it_goes_unthreaded() {
    let run = run("sms", Some(LINE)).await;
    run.deliver(json!({ "content": "On my way", "number": SMS, "from_number": SMS, "message_handle": "s-1", "sendblue_number": LINE, "service": "SMS", "was_downgraded": true })).await;
    let received = until("the SMS", || run.kept.received().first().cloned()).await;
    assert_eq!(received.transport, Some(Transport::Basic));
    let threaded = Send { reply_to: Some("s-1".into()), ..text_to(SMS, "See you", "sms-1") };
    run.host.send_full(CHANNEL, threaded).await.unwrap();
    let posted = run.fake.posted("/api/send-message");
    assert_eq!(posted.len(), 1);
    assert!(posted[0].get("reply_to").is_none(), "{posted:?}");
    // Where nothing said it was SMS, a refused thread goes once without it.
    let threaded = Send { reply_to: Some("x-1".into()), ..text_to(UNTHREADED, "See you", "sms-2") };
    let sent = run.host.send_full(CHANNEL, threaded).await.unwrap();
    assert_eq!(sent.state, SendState::Accepted);
    let posted: Vec<Value> = run.fake.posted("/api/send-message").into_iter().filter(|body| body["number"] == UNTHREADED).collect();
    assert_eq!(posted.len(), 2);
    assert_eq!(posted[0]["reply_to"]["message_handle"], "x-1");
    assert!(posted[1].get("reply_to").is_none());
    // A rich one keeps its thread.
    run.deliver(json!({ "content": "hi", "number": PERSON, "message_handle": "r-1", "sendblue_number": LINE, "service": "iMessage" })).await;
    until("the iMessage", || (run.kept.received().len() == 2).then_some(())).await;
    run.host.send_full(CHANNEL, Send { reply_to: Some("r-1".into()), ..text_to(PERSON, "yes", "rich-1") }).await.unwrap();
    let last = run.fake.posted("/api/send-message").pop().unwrap();
    assert_eq!(last["reply_to"]["message_handle"], "r-1");
    // A thread onto a message Sendblue does not know is refused as it is:
    // not sent again unthreaded, and the conversation is no SMS for it.
    let before = run.fake.posted("/api/send-message").len();
    let refused = run.host.send_full(CHANNEL, Send { reply_to: Some("no-such".into()), ..text_to(PERSON, "that one", "rich-2") }).await.unwrap_err();
    assert!(refused.message.contains("was not found"), "{refused:?}");
    assert_eq!(run.fake.posted("/api/send-message").len(), before + 1, "tried once, never again unthreaded");
    run.host.send_full(CHANNEL, Send::to(person(PERSON), vec![Part::of(PartKind::Typing)])).await.expect("still iMessage: typing goes");
    run.host.send_full(CHANNEL, Send::to(person(PERSON), vec![Part::of(PartKind::ReadReceipt)])).await.expect("and a read receipt");
    run.host.send_full(CHANNEL, Send { reply_to: Some("r-1".into()), ..text_to(PERSON, "still threads", "rich-3") }).await.unwrap();
    assert_eq!(run.fake.posted("/api/send-message").pop().unwrap()["reply_to"]["message_handle"], "r-1", "and still threads");
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn our_own_echoes_never_become_messages_only_statuses() {
    let run = run("echoes", Some(LINE)).await;
    run.deliver(json!({ "content": "sent from the line", "is_outbound": true, "number": PERSON, "message_handle": "out-1", "status": "DELIVERED", "sendblue_number": LINE })).await;
    run.deliver(json!({ "content": "sent", "is_outbound": true, "number": PERSON, "message_handle": "out-2", "status": "ERROR", "error_code": 5504, "error_message": "threaded onto a tapback" })).await;
    run.settle().await;
    assert!(run.kept.received().is_empty(), "{:?}", run.kept.received());
    let status = until("both statuses", || Some(run.kept.status.lock().unwrap().clone()).filter(|all| all.len() == 2)).await;
    assert_eq!((status[0].id.as_str(), status[0].state), ("out-1", DeliveryState::Delivered));
    assert_eq!(status[1].state, DeliveryState::Failed);
    assert!(status[1].error.as_deref().unwrap().contains("5504"));
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_is_passed_on_once_by_the_stream_twice_or_by_backfill() {
    let run = run("dedupe", Some(LINE)).await;
    let message = json!({ "content": "once", "number": PERSON, "from_number": PERSON, "message_handle": "dup-1", "sendblue_number": LINE, "date_sent": "2099-01-01T10:00:00.000Z" });
    run.deliver(message.clone()).await;
    run.deliver(message.clone()).await;
    run.settle().await;
    assert_eq!(run.kept.received().len(), 1);
    // Well after the channel's setup, so its floor is far under the
    // overlap: the backfill reads from 2 minutes before `since`.
    let since = now_ms() + 3_600_000;
    let at = |ms: i64| iso_query(since + ms).replace("%3A", ":");
    {
        let mut said = run.fake.said.lock().unwrap();
        said.inbound.push(message.clone());
        said.inbound.push(json!({ "content": "later", "number": PERSON, "from_number": PERSON, "message_handle": "new-2", "sendblue_number": LINE, "date_sent": at(120_000), "is_outbound": false }));
        said.inbound.push(json!({ "content": "earlier", "number": PERSON, "from_number": PERSON, "message_handle": "new-1", "sendblue_number": LINE, "date_sent": at(60_000), "is_outbound": false }));
    }
    let count = run.host.backfill(CHANNEL, since).await.unwrap();
    assert_eq!(count, 2, "the one already seen is not given again");
    let texts: Vec<String> = run.kept.received().iter().map(|one| one.parts[0].text.clone().unwrap()).collect();
    assert_eq!(texts, vec!["once", "earlier", "later"]);
    let query = run.fake.queries().pop().unwrap();
    assert!(query.contains("is_outbound=false") && query.contains("sendblue_number=%2B15550000002") && query.contains("order_by=updated_at") && query.contains("updated_at_gte="), "{query}");
    // From 2 minutes before `since`, as Sendblue's ISO form, encoded.
    assert_eq!(iso_query(1_795_000_000_000 - 120_000), "2026-11-18T11%3A04%3A40.000Z");
    assert!(query.contains(&format!("updated_at_gte={}", iso_query(since - 120_000))), "{query}");
    assert_eq!(query_from(&query), iso_query(since - 120_000));
    // Again: nothing new.
    assert_eq!(run.host.backfill(CHANNEL, since).await.unwrap(), 0);
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_swiped_message_is_the_reply_target_and_a_tapback_is_a_reaction() {
    let run = run("threads", Some(LINE)).await;
    run.deliver(json!({ "content": "that one", "number": PERSON, "message_handle": "m-3", "sendblue_number": LINE, "reply_to": { "message_handle": "m-2" }, "thread_originator": { "message_handle": "m-1" } })).await;
    run.deliver(json!({ "content": "Loved “Book the venue”", "number": PERSON, "message_handle": "t-1", "sendblue_number": LINE })).await;
    let received = until("both", || Some(run.kept.received()).filter(|all| all.len() == 2)).await;
    assert_eq!(received[0].reply_to.as_deref(), Some("m-1"));
    assert_eq!(received[0].event, InboundEvent::Message);
    assert_eq!(received[1].event, InboundEvent::Reaction);
    assert_eq!(received[1].parts.len(), 1);
    assert_eq!((received[1].parts[0].kind, received[1].parts[0].emoji.as_deref()), (PartKind::Reaction, Some("❤️")));
    // A reply is never threaded onto a tapback, nor a tapback reacted to.
    run.host.send_full(CHANNEL, Send { reply_to: Some("t-1".into()), ..text_to(PERSON, "glad you like it", "after-tapback") }).await.unwrap();
    assert!(run.fake.posted("/api/send-message").pop().unwrap().get("reply_to").is_none());
    let react = |to: &str| Send::to(person(PERSON), vec![Part { to: Some(to.into()), emoji: Some("👍".into()), ..Part::of(PartKind::Reaction) }]);
    assert!(run.host.send_full(CHANNEL, react("t-1")).await.is_err());
    let sent = run.host.send_full(CHANNEL, react("m-3")).await.unwrap();
    assert_eq!(sent.id, "", "the handle Sendblue echoes is the message reacted to, not a message sent");
    let reaction = run.fake.posted("/api/send-reaction").pop().unwrap();
    assert_eq!((reaction["message_handle"].as_str(), reaction["reaction"].as_str(), reaction["from_number"].as_str()), (Some("m-3"), Some("like"), Some(LINE)));
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_long_text_goes_in_order_in_bubbles_within_the_limit() {
    let run = run("chunks", Some(LINE)).await;
    let words: Vec<String> = (0..1334).map(|n| format!("w{n:04}")).collect();
    let text = words.join(" ");
    assert_eq!(text.chars().count(), 8003);
    // Past the host, which would shape it first: the plugin is careful too.
    let process = run.host.process(CHANNEL).unwrap();
    let send = Send { idempotency_key: Some("long-1".into()), ..Send::to(person(PERSON), vec![Part::text(text.clone())]) };
    let answer = process.call(method::SEND, serde_json::to_value(&send).unwrap(), Duration::from_secs(10)).await.unwrap();
    assert_eq!(answer["state"], "accepted");
    let posted = run.fake.posted("/api/send-message");
    assert_eq!(posted.len(), 3);
    let bubbles: Vec<&str> = posted.iter().map(|body| body["content"].as_str().unwrap()).collect();
    assert!(bubbles.iter().all(|bubble| bubble.chars().count() <= 3500), "{:?}", bubbles.iter().map(|b| b.len()).collect::<Vec<_>>());
    assert_eq!(bubbles.join(" "), text, "in order, nothing lost");
    assert_eq!(answer["id"], "sb-3", "the last bubble's handle");
    // Sent again with its key: nothing goes twice.
    let again = process.call(method::SEND, serde_json::to_value(&send).unwrap(), Duration::from_secs(10)).await.unwrap();
    assert_eq!(again["id"], "sb-3");
    assert_eq!(run.fake.posted("/api/send-message").len(), 3);
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_is_uploaded_then_sent_by_its_media_url() {
    let run = run("upload", Some(LINE)).await;
    let path = run.dir.join("report.pdf");
    let bytes: Vec<u8> = (0..300_000u32).map(|n| (n % 253) as u8).collect();
    std::fs::write(&path, &bytes).unwrap();
    let part = Part { path: Some(path.to_string_lossy().into_owned()), mime: Some("application/pdf".into()), name: Some("Q3 report.pdf".into()), ..Part::of(PartKind::File) };
    let sent = run.host.send_full(CHANNEL, Send { idempotency_key: Some("file-1".into()), ..Send::to(person(PERSON), vec![part]) }).await.unwrap();
    assert_eq!(sent.state, SendState::Accepted);
    let uploads = run.fake.said.lock().unwrap().uploads.clone();
    assert_eq!(uploads.len(), 1);
    assert_eq!((uploads[0].0.as_str(), uploads[0].1.as_str()), ("Q3 report.pdf", "application/pdf"));
    assert!(uploads[0].2 == bytes, "the file's bytes, whole");
    let posted = run.fake.posted("/api/send-message");
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0]["media_url"], "https://cdn.sendblue.co/uploads/Q3 report.pdf");
    assert!(posted[0].get("content").is_none());
    // A spec-1 file by its address goes as it is, with no upload.
    let by_url = Part { url: Some("https://cdn.sendblue.co/x/a.png".into()), mime: Some("image/png".into()), ..Part::of(PartKind::Image) };
    run.host.send_full(CHANNEL, Send::to(person(PERSON), vec![by_url])).await.unwrap();
    assert_eq!(run.fake.posted("/api/send-message").pop().unwrap()["media_url"], "https://cdn.sendblue.co/x/a.png");
    assert_eq!(run.fake.said.lock().unwrap().uploads.len(), 1);
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_uncertain_send_is_looked_for_before_it_is_ever_sent_again() {
    let run = run("idempotent", Some(LINE)).await;
    // It lands, and the answer comes after the plugin gave up.
    let first = run.host.send_full(CHANNEL, text_to(PERSON, "slow: it’s  “on”", "k-slow")).await.unwrap();
    assert_eq!(first.state, SendState::Uncertain);
    assert_eq!(first.id, "");
    assert_eq!(run.fake.posted("/api/send-message").len(), 1);
    // Tried again with its key: found among what the line sent, not sent.
    let again = run.host.send_full(CHANNEL, text_to(PERSON, "slow: it’s  “on”", "k-slow")).await.unwrap();
    assert_eq!((again.state, again.id.as_str()), (SendState::Accepted, "sb-1"));
    assert_eq!(run.fake.posted("/api/send-message").len(), 1, "never posted twice");
    let query = run.fake.queries().pop().unwrap();
    assert!(query.contains("is_outbound=true") && query.contains("number=%2B15550000001"), "{query}");
    // Known now: answered from the journal, with no look and no send.
    let looks = run.fake.queries().len();
    let third = run.host.send_full(CHANNEL, text_to(PERSON, "slow: it’s  “on”", "k-slow")).await.unwrap();
    assert_eq!((third.state, third.id.as_str()), (SendState::Accepted, "sb-1"));
    assert_eq!(run.fake.queries().len(), looks);
    // Lost on the way and not in the list yet: within 2 minutes it is
    // still uncertain, and never sent again.
    assert_eq!(run.host.send_full(CHANNEL, text_to(PERSON, "lost: where", "k-lost")).await.unwrap().state, SendState::Uncertain);
    assert_eq!(run.host.send_full(CHANNEL, text_to(PERSON, "lost: where", "k-lost")).await.unwrap().state, SendState::Uncertain);
    let lost: Vec<Value> = run.fake.posted("/api/send-message").into_iter().filter(|body| body["content"] == "lost: where").collect();
    assert_eq!(lost.len(), 1);
    // The journal outlives the plugin: started again, the key is known.
    let journal: Value = serde_json::from_slice(&std::fs::read(run.dir.join(CHANNEL).join("sends.json")).unwrap()).unwrap();
    assert_eq!(journal["k-slow"]["handle"], "sb-1");
    assert!(journal["k-lost"].get("handle").is_none());
    assert!(!String::from_utf8_lossy(&std::fs::read(run.dir.join(CHANNEL).join("sends.json")).unwrap()).contains("where"), "the words are kept as a digest only");
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typing_comes_in_as_a_signal_and_goes_out_on_old_firmware_too() {
    let run = run("typing", Some(LINE)).await;
    run.deliver(json!({ "number": PERSON, "is_typing": true, "from_number": LINE, "timestamp": "2026-11-22T10:04:00.000Z" })).await;
    // Another line's typing is not ours.
    run.deliver(json!({ "number": PERSON, "is_typing": true, "from_number": "+15550000009", "timestamp": "2026-11-22T10:05:00.000Z" })).await;
    run.settle().await;
    let typing = run.kept.typing.lock().unwrap().clone();
    assert_eq!(typing.len(), 1, "{typing:?}");
    assert_eq!((typing[0].from.clone(), typing[0].on), (person(PERSON), true));
    assert_eq!(typing[0].conversation.as_ref().map(|talk| talk.kind), Some(ConversationKind::Direct));
    assert_eq!(typing[0].at, 1_795_341_840_000);
    assert!(run.kept.received().is_empty());
    // Out: v2 fields answered 503, then the bare start.
    run.host.send_full(CHANNEL, Send::to(person(PERSON), vec![Part::of(PartKind::Typing)])).await.unwrap();
    let posted = run.fake.posted("/api/send-typing-indicator");
    assert_eq!(posted.len(), 2);
    assert_eq!((posted[0]["state"].as_str(), posted[0]["max_duration_ms"].as_u64()), (Some("start"), Some(15_000)));
    assert_eq!(posted[1], json!({ "number": PERSON, "from_number": LINE }));
    // Learned: the next is the bare start alone, never a 503 first.
    run.host.send_full(CHANNEL, Send::to(person(PERSON), vec![Part::of(PartKind::Typing)])).await.unwrap();
    let posted = run.fake.posted("/api/send-typing-indicator");
    assert_eq!(posted.len(), 3);
    assert_eq!(posted[2], json!({ "number": PERSON, "from_number": LINE }));
    // Read receipts, 1:1.
    run.host.send_full(CHANNEL, Send::to(person(PERSON), vec![Part::of(PartKind::ReadReceipt)])).await.unwrap();
    assert_eq!(run.fake.posted("/api/mark-read"), vec![json!({ "number": PERSON, "from_number": LINE })]);
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stalled_typing_indicator_is_given_up_quickly_and_never_holds_a_send() {
    // Sendblue never answers the typing, and its own wait is long here: only
    // the typing's own limit cuts it.
    let fake = Fake::start();
    let (held, message_held) = (Hold::new(), Hold::new());
    fake.said.lock().unwrap().typing_hold = Some(held.clone());
    fake.said.lock().unwrap().send_hold = Some(message_held.clone());
    let run = run_waiting("typing-stall", Some(LINE), fake, 60_000).await;
    let typing = run.host.send_full(CHANNEL, Send::to(person(PERSON), vec![Part::of(PartKind::Typing)]));
    let message = run.host.send_full(CHANNEL, text_to(PERSON, "held: hello", "k-typing-stall"));
    let (sent, typing) = beside_typing(&held, &message_held, typing, message).await;
    assert!(typing.is_err(), "a stalled typing is given up: {typing:?}");
    let sent = sent.expect("the message goes beside the stalled typing");
    assert_eq!(sent.state, SendState::Accepted);
    held.open();
    run.stop().await;
}

/// A message, its words `held:`, held at Sendblue (`message_held`, fresh)
/// once its turn, its journal and its POST are done; then, while it is
/// still out, a typing to the same person, which hangs at Sendblue
/// (`typing_held`, fresh): the typing reaches Sendblue all the same, so it
/// shares no turn, lock, connection or queue with the message, and both are
/// out at once. Ordered by what Sendblue holds, never by a clock: the only
/// limit in play is the typing's own (the plugin's `TYPING_WAIT`), over its
/// own path alone. The message is then let go and answered, and the typing
/// is given up at its own limit, never Sendblue's wait or the host's.
async fn beside_typing<T, M>(typing_held: &Hold, message_held: &Hold, typing: impl std::future::Future<Output = T>, message: impl std::future::Future<Output = M>) -> (M, T)
where
    T: std::fmt::Debug,
    M: std::fmt::Debug,
{
    let mut message = std::pin::pin!(message);
    tokio::select! {
        sent = &mut message => panic!("the message was answered ({sent:?}) though Sendblue holds it"),
        () = message_held.came(1) => {}
    }
    let began = std::time::Instant::now();
    let mut typing = std::pin::pin!(typing);
    tokio::select! {
        typing = &mut typing => panic!("the typing ended ({typing:?}) before it reached Sendblue: it waited behind the held message"),
        sent = &mut message => panic!("the message was answered ({sent:?}) though Sendblue holds it"),
        () = typing_held.came(1) => {}
    }
    let holding = message_held.state();
    assert_eq!(holding.now, 1, "the message was out at Sendblue all along, beside the typing: {holding:?}");
    message_held.open();
    let (sent, typing) = tokio::join!(beside("the held message, let go", message), typing);
    let gave_up = began.elapsed();
    assert!(gave_up < Duration::from_secs(5), "typing gave up after {gave_up:?}");
    assert_eq!(message_held.state().came, 1, "the message came to Sendblue once");
    (sent, typing)
}

/// Two sends to one conversation, the first held at Sendblue (`held`,
/// fresh) until the second is seen waiting its turn: they go one at a
/// time, in order, however loaded the machine. Both are accepted.
async fn in_turn(run: &Run, held: &Hold) {
    let first = run.host.send_full(CHANNEL, text_to(PERSON, "held: first", "k-first"));
    let second = async {
        // The first has its turn, held at Sendblue.
        held.came(1).await;
        let mut second = std::pin::pin!(run.host.send_full(CHANNEL, text_to(PERSON, "second", "k-second")));
        // The second waits it out: never answered, nor sent, while the
        // first is out.
        let early = tokio::time::timeout(Duration::from_millis(300), &mut second).await;
        assert!(early.is_err(), "the second was answered while the first was out: {early:?}");
        let sent = run.fake.posted("/api/send-message").iter().filter(|body| body["content"] == "second").count();
        assert_eq!(sent, 0, "the second was sent while the first was out");
        held.open();
        second.await
    };
    let (first, second) = tokio::join!(first, second);
    assert_eq!((first.unwrap().state, second.unwrap().state), (SendState::Accepted, SendState::Accepted));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_send_to_one_conversation_never_holds_a_send_to_another() {
    // Sendblue takes the group's message and answers it only once let go;
    // the plugin's own wait is long, so it is still out until then.
    let fake = Fake::start();
    let held = Hold::new();
    fake.said.lock().unwrap().send_hold = Some(held.clone());
    let run = run_waiting("beside", Some(LINE), fake, 60_000).await;
    let slow = run.host.send_full(CHANNEL, Send { parts: vec![Part::text("held: hello all")], ..to_group("g-slow", "k-slow") });
    let quick = async {
        held.came(1).await;
        let quick = beside("the 1:1 send", run.host.send_timed(CHANNEL, text_to(PERSON, "quick one", "k-quick"))).await;
        // Answered while the group's was held: let it go only now.
        let holding = held.state();
        held.open();
        (quick, holding)
    };
    let (slow, (quick, holding)) = tokio::join!(slow, quick);
    let (quick, timing) = quick.expect("the 1:1 send goes beside the group's, never behind it");
    assert_eq!(quick.state, SendState::Accepted);
    assert_eq!(holding.now, 1, "the group's send was out all along: {holding:?}, the 1:1's timing {timing:?}");
    assert_eq!(slow.unwrap().state, SendState::Accepted, "the group's, let go, is answered");

    // Polled meanwhile too: a read of the history held at Sendblue holds
    // no send either.
    let list = Hold::new();
    run.fake.said.lock().unwrap().list_hold = Some(list.clone());
    let backfill = run.host.backfill(CHANNEL, now_ms() - 60_000);
    let sent = async {
        list.came(1).await;
        let sent = beside("the send", run.host.send_full(CHANNEL, text_to(PERSON, "and another", "k-after"))).await;
        let holding = list.state();
        list.open();
        (sent, holding)
    };
    let (filled, (sent, holding)) = tokio::join!(backfill, sent);
    assert_eq!(sent.expect("the send goes beside the held read").state, SendState::Accepted);
    assert!(holding.now >= 1, "the read was out all along: {holding:?}");
    filled.expect("the backfill, let go, ends");
    run.stop().await;
}

/// The poll stuck in a read of the history (Sendblue's message list slow
/// to come) holds no send and no typing: they go beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stalled_poll_never_holds_a_send_or_typing() {
    let fake = Fake::start();
    // The plugin's own wait is long: the poll's read is never given up
    // while the test holds it.
    let run = start(scratch("sendblue-poll-stall"), Some(LINE), fake.clone(), json!({ "timeout_ms": 60_000, "poll_ms": 200 })).await;
    // One typing first, so the plugin knows the line's firmware: the typing
    // beside the poll then takes one trip to Sendblue, not two, within its
    // own limit.
    run.host.send_full(CHANNEL, Send::to(person(PERSON), vec![Part::of(PartKind::Typing)])).await.expect("the first typing");
    // Every read from here on held; one is under way before the sends.
    let list = Hold::new();
    fake.said.lock().unwrap().list_hold = Some(list.clone());
    list.came(1).await;
    let (sent, typing, read) = beside(
        "the send, typing or read receipt",
        async {
            tokio::join!(
                run.host.send_full(CHANNEL, text_to(PERSON, "while the poll waits", "k-poll-stall")),
                run.host.send_full(CHANNEL, Send::to(person(PERSON), vec![Part::of(PartKind::Typing)])),
                run.host.send_full(CHANNEL, Send::to(person(PERSON), vec![Part::of(PartKind::ReadReceipt)])),
            )
        },
    )
    .await;
    // All answered while the poll was still stuck in its read, never let
    // go and never given up.
    let holding = list.state();
    list.open();
    assert_eq!(sent.expect("the send goes beside the stalled poll").state, SendState::Accepted);
    typing.expect("typing goes beside the stalled poll");
    read.expect("the read receipt goes beside the stalled poll");
    assert!(holding.now >= 1, "the poll was stuck in its read all along: {holding:?}");
    run.stop().await;
}

/// Sendblue's connections kept alive, as its front keeps them: the
/// plugin's sends reuse one for real, still go in order, a stalled typing
/// holds none of them, and none is ever told apart by the reuse.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kept_connections_are_reused_in_order_and_beside_a_stalled_typing() {
    let fake = Fake::keep_alive();
    let (first_held, typing_held) = (Hold::new(), Hold::new());
    fake.said.lock().unwrap().send_hold = Some(first_held.clone());
    let run = run_waiting("keep-alive", Some(LINE), fake, 10_000).await;
    assert_eq!(run.host.send_full(CHANNEL, text_to(PERSON, "warm", "k-warm")).await.unwrap().state, SendState::Accepted);
    // Whatever the start still had going settles.
    tokio::time::sleep(Duration::from_millis(300)).await;
    for n in 0..3 {
        let sent = run.host.send_full(CHANNEL, text_to(PERSON, &format!("one after another {n}"), &format!("k-seq-{n}"))).await.unwrap();
        assert_eq!(sent.state, SendState::Accepted);
    }
    let on = run.fake.connections_of("/api/send-message");
    assert_eq!(on.len(), 4);
    assert!(on[1..].iter().all(|number| *number == on[1]), "three sends one after another, one kept connection: {on:?}");

    // In order with reuse on: the second waits its turn, then takes the
    // connection the first gave back.
    in_turn(&run, &first_held).await;
    let order: Vec<String> = run.fake.posted("/api/send-message").iter().map(|body| body["content"].as_str().unwrap_or_default().to_owned()).collect();
    assert_eq!(order[4..], ["held: first", "second"]);
    let on = run.fake.connections_of("/api/send-message");
    assert_eq!(on[4], on[5], "the second reused the first's connection: {on:?}");

    // A held message and a typing that stalls beside it hold a connection
    // each: neither queues on the other's.
    let beside_held = Hold::new();
    run.fake.said.lock().unwrap().typing_hold = Some(typing_held.clone());
    run.fake.said.lock().unwrap().send_hold = Some(beside_held.clone());
    let typing = run.host.send_full(CHANNEL, Send::to(person(PERSON), vec![Part::of(PartKind::Typing)]));
    let message = run.host.send_full(CHANNEL, text_to(PERSON, "held: beside the typing", "k-beside"));
    let (sent, typing) = beside_typing(&typing_held, &beside_held, typing, message).await;
    assert!(typing.is_err(), "a stalled typing is given up: {typing:?}");
    assert_eq!(sent.unwrap().state, SendState::Accepted);
    let typed_on = *run.fake.connections_of("/api/send-typing-indicator").last().unwrap();
    assert_ne!(*run.fake.connections_of("/api/send-message").last().unwrap(), typed_on, "the message and the stalled typing never shared a connection");
    typing_held.open();
    // The given-up typing's connection is never handed out again.
    assert_eq!(run.host.send_full(CHANNEL, text_to(PERSON, "after", "k-after")).await.unwrap().state, SendState::Accepted);
    assert_ne!(*run.fake.connections_of("/api/send-message").last().unwrap(), typed_on);
    run.stop().await;
}

/// With connections kept alive, an uncertain send is still looked for
/// before it is ever sent again, and one lost on the way stays uncertain
/// and is never sent twice: a timed-out connection is never reused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kept_connections_change_nothing_for_an_uncertain_send() {
    let run = run_on("keep-alive-uncertain", Some(LINE), Fake::keep_alive()).await;
    assert_eq!(run.host.send_full(CHANNEL, text_to(PERSON, "warm", "k-warm")).await.unwrap().state, SendState::Accepted);
    // It lands, and the answer comes after the plugin gave up (400 ms).
    assert_eq!(run.host.send_full(CHANNEL, text_to(PERSON, "slow: kept", "k-slow")).await.unwrap().state, SendState::Uncertain);
    let again = run.host.send_full(CHANNEL, text_to(PERSON, "slow: kept", "k-slow")).await.unwrap();
    assert_eq!(again.state, SendState::Accepted, "found among what the line sent");
    let slow: Vec<Value> = run.fake.posted("/api/send-message").into_iter().filter(|body| body["content"] == "slow: kept").collect();
    assert_eq!(slow.len(), 1, "never posted twice");
    // Lost on the way: uncertain, and never sent again.
    assert_eq!(run.host.send_full(CHANNEL, text_to(PERSON, "lost: kept", "k-lost")).await.unwrap().state, SendState::Uncertain);
    assert_eq!(run.host.send_full(CHANNEL, text_to(PERSON, "lost: kept", "k-lost")).await.unwrap().state, SendState::Uncertain);
    let lost: Vec<Value> = run.fake.posted("/api/send-message").into_iter().filter(|body| body["content"] == "lost: kept").collect();
    assert_eq!(lost.len(), 1);
    // The look for it went on a kept connection, and the next send reuses
    // that one: the timed-out ones were let go, the whole answers kept.
    assert_eq!(run.host.send_full(CHANNEL, text_to(PERSON, "after", "k-after")).await.unwrap().state, SendState::Accepted);
    let looked_on = *run.fake.connections_of("/api/v2/messages").last().unwrap();
    let sends = run.fake.connections_of("/api/send-message");
    assert_eq!(*sends.last().unwrap(), looked_on, "the send reused the look's connection: {sends:?}");
    let timed_out = [sends[1], sends[2]];
    assert!(!timed_out.contains(&looked_on), "a connection given up on is never reused: {sends:?}");
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sends_to_one_conversation_still_go_in_order() {
    let fake = Fake::start();
    let held = Hold::new();
    fake.said.lock().unwrap().send_hold = Some(held.clone());
    let run = run_waiting("in-order", Some(LINE), fake, 10_000).await;
    in_turn(&run, &held).await;
    let order: Vec<String> = run.fake.posted("/api/send-message").iter().map(|body| body["content"].as_str().unwrap_or_default().to_owned()).collect();
    assert_eq!(order, ["held: first", "second"]);
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_send_answers_where_its_time_went() {
    let run = run("timing", Some(LINE)).await;
    let (sent, timing) = run.host.send_timed(CHANNEL, text_to(PERSON, "timed", "k-timed")).await.unwrap();
    assert_eq!(sent.state, SendState::Accepted);
    let timing = timing.expect("Sendblue's plugin says where a send's time went");
    for phase in ["lock_wait_ms", "reconcile_ms", "upload_ms", "http_ms", "total_ms"] {
        assert!(timing[phase].is_u64(), "{phase} in {timing}");
    }
    assert!(timing["total_ms"].as_u64() >= timing["http_ms"].as_u64());
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_is_fetched_streamed_to_its_place_and_held_to_its_limit() {
    let run = run("fetch", Some(LINE)).await;
    let dest = run.dir.join("in.bin");
    std::fs::write(&dest, b"").unwrap();
    let base = run.fake.url();
    let fetched = run.host.fetch_media(CHANNEL, &format!("{base}/media/small.png"), &dest, 4000).await.unwrap();
    assert_eq!((fetched.size, fetched.mime.as_deref()), (1000, Some("image/png")));
    assert_eq!(std::fs::read(&dest).unwrap(), (0..1000).map(|i| (i % 251) as u8).collect::<Vec<u8>>());
    // A redirect, followed.
    std::fs::write(&dest, b"stale").unwrap();
    assert_eq!(run.host.fetch_media(CHANNEL, &format!("{base}/media/hop"), &dest, 4000).await.unwrap().size, 1000);
    // Too large by its own word: refused before a byte is written.
    std::fs::write(&dest, b"").unwrap();
    assert!(run.host.fetch_media(CHANNEL, &format!("{base}/media/big.bin"), &dest, 4000).await.is_err());
    assert!(std::fs::metadata(&dest).map_or(true, |meta| meta.len() == 0));
    // Too large as it streams: stopped, and nothing left behind.
    std::fs::write(&dest, b"").unwrap();
    let streamed = run.host.fetch_media(CHANNEL, &format!("{base}/media/stream.bin"), &dest, 4000).await;
    assert!(streamed.is_err(), "{streamed:?}");
    assert!(std::fs::metadata(&dest).map_or(true, |meta| meta.len() == 0));
    // Only https, apart from Sendblue's own configured address.
    std::fs::write(&dest, b"").unwrap();
    let plain = run.host.fetch_media(CHANNEL, "http://cdn.sendblue.co/media/small.png", &dest, 4000).await.unwrap_err();
    assert!(plain.message.contains("https"), "{plain:?}");
    // Never through a link.
    #[cfg(unix)]
    {
        let link = run.dir.join("link.bin");
        std::os::unix::fs::symlink(run.dir.join("elsewhere.bin"), &link).unwrap();
        assert!(run.host.fetch_media(CHANNEL, &format!("{base}/media/small.png"), &link, 4000).await.is_err());
        assert!(!run.dir.join("elsewhere.bin").exists());
    }
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_event_for_another_line_of_the_account_is_dropped() {
    let run = run("lines", Some(LINE)).await;
    run.deliver(json!({ "content": "for the other line", "number": PERSON, "message_handle": "o-1", "sendblue_number": "+15550000003" })).await;
    run.deliver(json!({ "content": "for us", "number": PERSON, "message_handle": "o-2", "to_number": LINE })).await;
    let received = until("ours", || run.kept.received().first().cloned()).await;
    run.settle().await;
    assert_eq!(run.kept.received().len(), 1);
    assert_eq!(received.id.as_deref(), Some("o-2"));
    run.stop().await;
}

// --- in: the stream and the poll ------------------------------------------------

/// Milliseconds since 1970 as the plugin asks for them, percent-encoded
/// as in its query: `2026-11-18T11%3A04%3A40.000Z`.
fn iso_query(ms: i64) -> String {
    let (days, rest) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}%3A{:02}%3A{:02}.{:03}Z", rest / 3_600_000, rest / 60_000 % 60, rest / 1000 % 60, rest % 1000)
}

/// Milliseconds since 1970 as an HTTP `Date`, to the second.
fn http_date(ms: i64) -> String {
    let iso = iso_query(ms).replace("%3A", ":");
    let (y, m, d) = (&iso[0..4], iso[5..7].parse::<usize>().unwrap(), &iso[8..10]);
    let weekday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][ms.div_euclid(86_400_000).rem_euclid(7) as usize];
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][m - 1];
    format!("{weekday}, {d} {month} {y} {} GMT", &iso[11..19])
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

fn query_from(query: &str) -> String {
    query.split("updated_at_gte=").nth(1).and_then(|rest| rest.split('&').next()).unwrap_or_default().to_owned()
}

/// A row as the inbound history lists it.
fn inbound_row(handle: &str, text: &str, at: &str) -> Value {
    json!({ "content": text, "number": PERSON, "from_number": PERSON, "message_handle": handle, "sendblue_number": LINE, "date_sent": at, "is_outbound": false, "service": "iMessage" })
}

/// The stream is opened by the plugin, outbound, with the key, asking for
/// the events it reads; a message it names, in Sendblue's envelope or as a
/// bare row named by `event:`, is given from the message list. Heartbeats
/// and events that are not messages become nothing, and the hub's webhook
/// address is no way in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn messages_come_in_over_the_stream_it_opens_and_no_webhook_is_taken() {
    let run = run("stream", Some(LINE)).await;
    let head = run.fake.said.lock().unwrap().stream_heads[0].clone();
    assert_eq!((head.get("sb-api-key-id").map(String::as_str), head.get("sb-api-secret-key").map(String::as_str)), (Some(KEY_ID), Some(SECRET)));
    assert_eq!(head.get("accept").map(String::as_str), Some("text/event-stream"));
    assert!(!head.contains_key("last-event-id"), "nothing was given yet");
    let opened: Vec<String> = run.fake.said.lock().unwrap().requests.iter().filter(|(_, at, _)| at.starts_with("/api/v2/events")).map(|(_, at, _)| at.clone()).collect();
    assert_eq!(opened, ["/api/v2/events?types=message.received,message.created,message.updated,typing.changed"]);
    // Health and the clock ask the message list, never a webhook endpoint.
    assert!(run.fake.said.lock().unwrap().requests.iter().any(|(method, at, _)| method == "GET" && at == PROBE), "the check");
    assert!(!run.fake.asked_webhooks());

    run.fake.write(": keep-alive\n\nevent: ping\ndata: {}\n\ndata: {\"type\":\"heartbeat\"}\n\ndata: not json\n\n");
    run.fake.event("evt_a", &json!({ "id": "evt_a", "type": "contact.created", "occurred_at": "2026-12-07T10:00:00Z", "version": 1, "data": { "number": PERSON, "content": "not a message" } }));
    run.deliver(json!({ "content": "in the envelope", "number": PERSON, "message_handle": "s-1", "sendblue_number": LINE })).await;
    let bare = json!({ "content": "bare", "number": PERSON, "message_handle": "s-2", "sendblue_number": LINE });
    run.fake.said.lock().unwrap().inbound.push(bare.clone());
    run.fake.write(&format!("id: evt_b\nevent: message.received\ndata: {bare}\n\n"));
    let received = until("both", || Some(run.kept.received()).filter(|all| all.len() == 2)).await;
    run.settle().await;
    assert_eq!(received.iter().map(|one| one.id.clone().unwrap()).collect::<Vec<_>>(), ["s-1", "s-2"]);
    assert_eq!(run.kept.received().len(), 2, "{:?}", run.kept.received());

    // The hub's webhook address does not reach it, whatever it carries.
    let hook = run.host.webhook(CHANNEL, vec![("sb-signing-secret".into(), "anything".into())], br#"{"content":"hi","number":"+15550000001","message_handle":"w-1"}"#).await;
    assert_eq!(hook.unwrap_err(), HookRefused::NoChannel);
    // Nor a `webhook` call made to it straight.
    let process = run.host.process(CHANNEL).unwrap();
    let call = process.call(method::WEBHOOK, json!({ "headers": [], "body": "e30=" }), Duration::from_secs(5)).await.unwrap_err();
    assert_eq!(call.code, code::NOT_SUPPORTED);
    assert!(run.kept.received().iter().all(|one| one.id.as_deref() != Some("w-1")));
    run.stop().await;
}

/// An event's `data` is minimal: a message it names is given as the message
/// list has it (its group, its file, SMS), never from the event; one not
/// listed yet is read for again shortly, and given once it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_event_gives_the_full_listed_row_and_waits_for_one_not_listed_yet() {
    let run = run("partial", Some(LINE)).await;
    let full = json!({ "content": "Look", "message_handle": "g-9", "number": "+15550000003", "from_number": "+15550000003", "sendblue_number": LINE, "message_type": "group",
        "group_id": "g-77", "group_display_name": "Trip", "participants": [PERSON, "+15550000003"], "service": "SMS", "media_url": "https://cdn.sendblue.co/a/b.jpg" });
    run.fake.said.lock().unwrap().inbound.push(full);
    // What the stream says of it: a 1:1 text from the sender, as it stands.
    run.fake.event("e-9", &json!({ "id": "e-9", "type": "message.received", "data": { "message_handle": "g-9", "content": "Look", "number": "+15550000003", "sendblue_number": LINE } }));
    let got = until("the listed row", || run.kept.received().first().cloned()).await;
    let talk = got.conversation.clone().unwrap();
    assert_eq!((talk.kind, talk.key.as_deref(), talk.name.as_deref()), (ConversationKind::Group, Some("group:g-77"), Some("Trip")));
    assert_eq!(got.transport, Some(Transport::Basic));
    assert_eq!(got.parts.iter().map(|part| part.kind).collect::<Vec<_>>(), [PartKind::Text, PartKind::Image]);

    // Named before it is listed: read for again, and given when it is.
    let reads = run.fake.inbound_reads().len();
    run.fake.event("e-10", &json!({ "id": "e-10", "type": "message.received", "data": { "message_handle": "late-1" } }));
    until("a read that misses it", || (run.fake.inbound_reads().len() > reads).then_some(())).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    run.fake.said.lock().unwrap().inbound.push(inbound_row("late-1", "listed late", "2099-01-01T00:00:00.000Z"));
    let late = until("the late one", || run.kept.received().iter().find(|one| one.id.as_deref() == Some("late-1")).cloned()).await;
    assert_eq!(late.parts, vec![Part::text("listed late")]);
    assert!(run.fake.inbound_reads().len() >= reads + 2, "read for again, not left a minute");
    assert_eq!(run.kept.received().len(), 2);
    run.stop().await;
}

/// Dropped, the stream is opened again with the last event's id, and what
/// came while it was down is read from the history at once, given once
/// however many times it comes after.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_stream_comes_back_with_its_last_event_and_the_gap_is_caught_up_at_once() {
    let run = run("reconnect", Some(LINE)).await;
    run.deliver_as("e-41", inbound_row("r-1", "before", "2099-01-01T00:00:00.000Z")).await;
    until("the first", || run.kept.received().first().cloned()).await;

    run.fake.drop_streams();
    // While it is down: one in the history, never on the stream.
    run.fake.said.lock().unwrap().inbound.push(inbound_row("r-2", "while down", "2099-01-01T00:01:00.000Z"));
    until("the stream, again", || (run.fake.opened() >= 2).then_some(())).await;
    let head = run.fake.said.lock().unwrap().stream_heads.last().cloned().unwrap();
    assert_eq!(head.get("last-event-id").map(String::as_str), Some("e-41"));
    let caught = until("the gap, caught up", || run.kept.received().iter().find(|one| one.id.as_deref() == Some("r-2")).cloned()).await;
    assert_eq!(caught.parts, vec![Part::text("while down")]);

    // The same message on the stream after all, and in a backfill: once.
    run.fake.event("e-42", &json!({ "id": "e-42", "type": "message.received", "data": { "message_handle": "r-2" } }));
    run.settle().await;
    run.host.backfill(CHANNEL, 1_795_000_000_000).await.unwrap();
    let ids: Vec<String> = run.kept.received().iter().filter_map(|one| one.id.clone()).collect();
    assert_eq!(ids, ["r-1", "r-2"]);
    run.stop().await;
}

/// A stream that opens, gives a heartbeat and drops, again and again, waits
/// longer each time (heartbeats never count as steady) and wakes the read
/// once, not on every reopen.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_flapping_stream_backs_off_and_never_floods_the_message_list() {
    let fake = Fake::start();
    fake.said.lock().unwrap().flap_stream = true;
    let run = start(scratch("sendblue-flap"), Some(LINE), fake.clone(), json!({})).await;
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let tries = fake.stream_tries();
    // 50 ms doubling, a quarter of jitter: about 6 in 2.5 s; reset on every
    // heartbeat it would be some 40.
    assert!((3..=8).contains(&tries), "{tries} tries");
    assert!(fake.inbound_reads().len() <= 1, "{:?}", fake.inbound_reads());
    run.stop().await;
}

/// The last event's id is forgotten once Sendblue refuses the stream: it
/// resumes from nothing after.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_last_event_id_is_forgotten_after_a_refusal() {
    let run = run("forget-id", Some(LINE)).await;
    run.deliver_as("e-7", inbound_row("f-1", "hi", "2099-01-01T00:00:00.000Z")).await;
    until("the message", || run.kept.received().first().cloned()).await;
    let tries = run.fake.stream_tries();
    run.fake.said.lock().unwrap().refuse_stream = Some(404);
    run.fake.drop_streams();
    until("a refusal", || (run.fake.stream_tries() > tries).then_some(())).await;
    run.fake.said.lock().unwrap().refuse_stream = None;
    until("open again", || (run.fake.opened() >= 2).then_some(())).await;
    let heads = run.fake.said.lock().unwrap().stream_heads.clone();
    assert_eq!(heads[tries].get("last-event-id").map(String::as_str), Some("e-7"), "sent while it held");
    assert!(!heads.last().unwrap().contains_key("last-event-id"), "{heads:?}");
    run.stop().await;
}

/// A stream that goes quiet past its idle limit is taken as dead and
/// opened again; keep-alive comments are not quiet.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_silent_stream_is_opened_again_and_keepalives_hold_it() {
    let fake = Fake::start();
    // A comment every 150 ms against a 1.5 s limit: kept past the limit
    // by them alone, with room for a loaded machine's late wake-ups.
    let run = start(scratch("sendblue-idle"), Some(LINE), fake, json!({ "stream_idle_ms": 1_500 })).await;
    for _ in 0..16 {
        tokio::time::sleep(Duration::from_millis(150)).await;
        run.fake.write(": ping\n\n");
    }
    assert_eq!(run.fake.opened(), 1, "kept alive by its comments");
    until("the silent stream, opened again", || (run.fake.opened() >= 2).then_some(())).await;
    run.stop().await;
}

/// Sendblue failing to open the stream is tried again with a growing wait;
/// a refused key waits the longest and never hammers it; and the poll goes
/// on beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stream_that_will_not_open_is_tried_again_with_growing_waits() {
    let fake = Fake::start();
    fake.said.lock().unwrap().refuse_stream = Some(503);
    let run = start(scratch("sendblue-backoff"), Some(LINE), fake.clone(), json!({})).await;
    until("several tries", || (fake.stream_tries() >= 4).then_some(())).await;
    fake.said.lock().unwrap().refuse_stream = None;
    until("open at last", || (fake.opened() >= 1).then_some(())).await;
    run.deliver(json!({ "content": "through", "number": PERSON, "message_handle": "b-1", "sendblue_number": LINE })).await;
    until("the message", || run.kept.received().first().cloned()).await;
    run.stop().await;

    let fake = Fake::start();
    fake.said.lock().unwrap().refuse_stream = Some(401);
    let run = start(scratch("sendblue-refused"), Some(LINE), fake.clone(), json!({ "poll_ms": 300 })).await;
    until("the first try", || (fake.stream_tries() >= 1).then_some(())).await;
    until("the poll, beside it", || (fake.inbound_reads().len() >= 2).then_some(())).await;
    assert_eq!(fake.stream_tries(), 1, "a refused key is not tried again at once");
    run.stop().await;
}

/// The history is read every interval from a fresh start with nothing in
/// yet (no `last_in`): never from before the start (a minute's clock slack
/// aside, as this Sendblue says no `Date`), and what it gives is passed on
/// once, whether the stream named it too or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_history_is_read_each_interval_from_a_fresh_start_without_replaying_the_past() {
    let fake = Fake::start();
    let started = now_ms();
    // A minute and a half before the channel was added: within the
    // overlap, past the slack, still the past.
    fake.said.lock().unwrap().inbound.push(inbound_row("old-1", "a minute and a half ago", &iso_query(started - 90_000).replace("%3A", ":")));
    let run = start(scratch("sendblue-poll"), Some(LINE), fake.clone(), json!({ "poll_ms": 400 })).await;
    let path = run.dir.join(CHANNEL).join("inbound.json");
    let cursor = until("the cursor", || serde_json::from_slice::<Value>(&std::fs::read(&path).ok()?).ok().filter(|cursor| cursor["floor"].is_i64())).await;
    let (since, floor) = (cursor["since"].as_i64().unwrap(), cursor["floor"].as_i64().unwrap());
    assert!(since >= started - 1000, "the cursor starts when it does, not before: {since} < {started}");
    assert_eq!(floor, since - 60_000, "no clock from Sendblue: the floor is the start less a minute of slack: {cursor}");

    fake.said.lock().unwrap().inbound.push(inbound_row("p-1", "by the poll", "2099-01-01T00:00:00.000Z"));
    until("the poll's", || run.kept.received().iter().find(|one| one.id.as_deref() == Some("p-1")).cloned()).await;
    // Named by the stream too, and read again: still once.
    run.deliver(inbound_row("p-1", "by the poll", "2099-01-01T00:00:00.000Z")).await;
    let reads = fake.inbound_reads().len();
    until("two more reads", || (fake.inbound_reads().len() >= reads + 2).then_some(())).await;
    run.settle().await;
    let ids: Vec<String> = run.kept.received().iter().filter_map(|one| one.id.clone()).collect();
    assert_eq!(ids, ["p-1"], "the past is not replayed and nothing is given twice");
    let first = fake.inbound_reads()[0].clone();
    assert!(first.contains("is_outbound=false") && first.contains("sendblue_number=%2B15550000002") && first.contains("order_by=updated_at") && first.contains("order_direction=asc"), "{first}");
    // Never under the floor, though the overlap would go 2 minutes back.
    assert_eq!(query_from(&first), iso_query(floor), "{first}");
    run.stop().await;
}

/// This machine's clock runs ahead of Sendblue's: a new channel's floor is
/// set by Sendblue's own clock (the `Date` it answers with), so the first
/// messages after setup, dated by Sendblue, are read and not hidden under a
/// floor this machine's clock put in their future.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_channel_on_a_clock_ahead_of_sendblues_still_takes_the_first_messages() {
    let fake = Fake::start();
    // Sendblue's clock is 30 s behind this machine's.
    fake.said.lock().unwrap().clock_ms = Some(-30_000);
    let started = now_ms();
    // From before setup by Sendblue's clock: never replayed.
    fake.said.lock().unwrap().inbound.push(inbound_row("before-1", "before setup", &iso_query(started - 30_000 - 20_000).replace("%3A", ":")));
    let run = start(scratch("sendblue-skew"), Some(LINE), fake.clone(), json!({ "poll_ms": 400 })).await;
    let path = run.dir.join(CHANNEL).join("inbound.json");
    let cursor = until("the cursor", || serde_json::from_slice::<Value>(&std::fs::read(&path).ok()?).ok().filter(|cursor| cursor["floor"].is_i64())).await;
    let (since, floor) = (cursor["since"].as_i64().unwrap(), cursor["floor"].as_i64().unwrap());
    let sendblue_then = since - 30_000;
    // Sendblue's now (to the second, as `Date` says it, a moment after this
    // machine read its own) less 5 s: not this machine's now less 5 s.
    assert!(floor <= sendblue_then - 4_000 && floor >= sendblue_then - 7_000, "the floor is by Sendblue's clock: {cursor}");

    // Just after setup by Sendblue's clock, and only in the list (the
    // stream never named it): this machine's now less 5 s is in its future.
    let first = iso_query(sendblue_then + 1_000).replace("%3A", ":");
    fake.said.lock().unwrap().inbound.push(inbound_row("first-1", "hello new line", &first));
    let got = until("the first message", || run.kept.received().iter().find(|one| one.id.as_deref() == Some("first-1")).cloned()).await;
    assert_eq!(got.parts, vec![Part::text("hello new line")]);
    run.settle().await;
    let ids: Vec<String> = run.kept.received().iter().filter_map(|one| one.id.clone()).collect();
    assert_eq!(ids, ["first-1"], "what came before setup is not replayed");
    let first_read = fake.inbound_reads()[0].clone();
    assert_eq!(query_from(&first_read), iso_query(floor), "{first_read}");
    run.stop().await;
}

/// The hub backfills a new channel soon after its setup (its 10-minute
/// tick, or a restart, after the first message came in): it asks from that
/// message's `last_in` less a minute, and the read starts at the channel's
/// floor, never the overlap before it, so nothing from before setup is
/// replayed, while what came after it still is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_backfill_just_after_setup_replays_nothing_from_before_it() {
    let fake = Fake::start();
    // Sendblue's clock agrees with this machine's, so the floor is its
    // `Date` less 5 s, not a minute back.
    fake.said.lock().unwrap().clock_ms = Some(0);
    let started = now_ms();
    let iso = |ms: i64| iso_query(ms).replace("%3A", ":");
    {
        let mut said = fake.said.lock().unwrap();
        // Five minutes before setup: inside the look back and the overlap.
        said.inbound.push(inbound_row("pre-1", "five minutes before setup", &iso(started - 300_000)));
        // Half a minute before: inside even the no-`Date` slack.
        said.inbound.push(inbound_row("pre-2", "just before setup", &iso(started - 30_000)));
    }
    let run = start(scratch("sendblue-backfill-floor"), Some(LINE), fake.clone(), json!({})).await;
    let path = run.dir.join(CHANNEL).join("inbound.json");
    let cursor = until("the cursor", || serde_json::from_slice::<Value>(&std::fs::read(&path).ok()?).ok().filter(|cursor| cursor["floor"].is_i64())).await;
    let (since, floor) = (cursor["since"].as_i64().unwrap(), cursor["floor"].as_i64().unwrap());
    assert!(floor > started - 30_000 && floor <= since - 4_000, "the floor is Sendblue's now less 5 s: {cursor}");

    assert_eq!(cursor["made"].as_i64(), Some(since), "{cursor}");

    // Just after setup, in the list only: the hub's `last_in`.
    let last_in = since + 1_000;
    fake.said.lock().unwrap().inbound.push(inbound_row("post-1", "after setup", &iso(last_in)));
    let reads = fake.inbound_reads().len();
    let count = run.host.backfill(CHANNEL, last_in - 60_000).await.unwrap();
    assert_eq!(count, 1, "only what came after setup");
    let ids: Vec<String> = run.kept.received().iter().filter_map(|one| one.id.clone()).collect();
    assert_eq!(ids, ["post-1"], "what came before setup is not replayed");
    let query = fake.inbound_reads()[reads].clone();
    assert_eq!(query_from(&query), iso_query(floor), "from the floor, not 3 minutes before `last_in`: {query}");
    // Again, from the same `last_in`: still the floor, nothing new.
    assert_eq!(run.host.backfill(CHANNEL, last_in - 60_000).await.unwrap(), 0);
    assert_eq!(query_from(fake.inbound_reads().last().unwrap()), iso_query(floor));
    run.stop().await;
}

/// The plugin's `inbound.json` is lost while the hub still knows the line:
/// the plugin starts over with a new cursor and floor, but the hub's
/// backfill from its older `last_in` is read whole, so what came in while
/// the plugin was away is still given, not hidden under the new floor.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lost_cursor_never_hides_what_the_hubs_backfill_asks_for() {
    let fake = Fake::start();
    fake.said.lock().unwrap().clock_ms = Some(0);
    let run = start(scratch("sendblue-lost-cursor"), Some(LINE), fake.clone(), json!({})).await;
    let path = run.dir.join(CHANNEL).join("inbound.json");
    until("the first cursor", || serde_json::from_slice::<Value>(&std::fs::read(&path).ok()?).ok().filter(|cursor| cursor["floor"].is_i64())).await;
    let dir = run.stop_keeping().await;
    std::fs::remove_file(&path).unwrap();

    // The hub's last message in was ten minutes ago; this one came after
    // it, while the plugin was away, five minutes ago.
    let restarted = now_ms();
    let last_in = restarted - 600_000;
    fake.said.lock().unwrap().inbound.push(inbound_row("gap-1", "while away", &iso_query(restarted - 300_000).replace("%3A", ":")));
    let run = start(dir, Some(LINE), fake.clone(), json!({})).await;
    let cursor = until("a new cursor", || serde_json::from_slice::<Value>(&std::fs::read(&path).ok()?).ok().filter(|cursor| cursor["floor"].is_i64())).await;
    let floor = cursor["floor"].as_i64().unwrap();
    assert!(floor > restarted - 300_000, "the new floor is above the gap: {cursor}");

    let reads = fake.inbound_reads().len();
    let count = run.host.backfill(CHANNEL, last_in - 60_000).await.unwrap();
    assert_eq!(count, 1, "the gap is given");
    let ids: Vec<String> = run.kept.received().iter().filter_map(|one| one.id.clone()).collect();
    assert_eq!(ids, ["gap-1"]);
    let query = fake.inbound_reads()[reads].clone();
    assert_eq!(query_from(&query), iso_query(last_in - 60_000 - 120_000), "the whole overlap, not the new floor: {query}");
    run.stop().await;
}

/// Stopped and started again, it reads from where it was: what came while
/// it was away is given, and so is what it gave just before, which the hub
/// may not have kept (it holds a message a moment before it commits it, and
/// its record knows a repeat by its handle). No handle is kept on disk.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restart_reads_on_from_its_cursor_and_gives_again_what_the_hub_may_not_have_kept() {
    let fake = Fake::start();
    let run = start(scratch("sendblue-restart"), Some(LINE), fake.clone(), json!({})).await;
    run.deliver(inbound_row("k-1", "before the restart", "2099-01-01T00:00:00.000Z")).await;
    until("the first", || run.kept.received().first().cloned()).await;
    let path = run.dir.join(CHANNEL).join("inbound.json");
    let dir = run.stop_keeping().await;
    let cursor: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(cursor.get("seen").is_none() && cursor.get("last_event_id").is_none(), "{cursor}");
    let (since, floor) = (cursor["since"].as_i64().unwrap(), cursor["floor"].as_i64().unwrap());

    // While it was away: one it never saw.
    fake.said.lock().unwrap().inbound.push(inbound_row("k-2", "while away", "2099-01-01T00:02:00.000Z"));
    let reads = fake.inbound_reads().len();
    let run = start(dir, Some(LINE), fake.clone(), json!({})).await;
    until("the catch-up read", || (fake.inbound_reads().len() > reads).then_some(())).await;
    until("both", || (run.kept.received().len() == 2).then_some(())).await;
    run.settle().await;
    let ids: Vec<String> = run.kept.received().iter().filter_map(|one| one.id.clone()).collect();
    assert_eq!(ids, ["k-1", "k-2"], "k-1 is given again: the record, not the plugin, knows it was kept");
    assert_eq!(run.kept.received()[0].parts, vec![Part::text("before the restart")]);
    // From the cursor less the overlap, never under the floor.
    let query = fake.inbound_reads()[reads].clone();
    assert_eq!(query_from(&query), iso_query((since - 120_000).max(floor)), "{query}");
    let saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(saved["since"].as_i64().unwrap() >= since, "the cursor only moves on");
    run.stop().await;
}

// --- plans ---------------------------------------------------------------------

fn to_group(id: &str, key: &str) -> Send {
    Send {
        conversation: Some(ConversationRef { kind: ConversationKind::Group, key: format!("group:{id}") }),
        idempotency_key: Some(key.into()),
        ..Send::to(Target { kind: Address::GroupId, address: format!("group:{id}") }, vec![Part::text("Hello all")])
    }
}

fn restricted(health: &Health) -> Vec<String> {
    health.tier.as_ref().map(|tier| tier.unavailable.iter().map(|r| r.feature.clone()).collect()).unwrap_or_default()
}

/// A free account (only shared lines, as `/api/lines` says) is said from
/// `health` as the Free plan, with what it lacks. A group send names a group
/// that exists, so nothing is held back before Sendblue is asked (and no
/// list of groups is kept): a refusal for the plan is Sendblue's own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_free_account_is_told_from_its_lines_and_its_groups_are_never_held_back() {
    let fake = Fake::start();
    fake.said.lock().unwrap().lines = Some(json!({ "data": [{ "number": "+15550000002", "shared": true, "outbound_enabled": false }] }));
    let run = run_on("free", Some(LINE), fake).await;
    let tier = run.health.tier.clone().expect("a tier");
    assert_eq!((tier.id.as_str(), tier.label.as_str(), tier.source.as_str()), ("free", "Free (shared line)", "api"), "{tier:?}");
    assert_eq!(tier.available, vec!["direct_dm", "verified_contacts", "media", "voice_note", "reaction", "reply_to", "typing", "read_receipt"]);
    assert_eq!(restricted(&run.health), vec!["proactive_outbound", "group_reply", "group_create", "dedicated_line"]);
    assert_eq!(tier.restriction("group_reply").unwrap().reason, "Group messaging is not available on Sendblue's Free plan");
    assert_eq!(tier.restriction("group_create").unwrap().reason, "Group messaging requires a paid Sendblue plan (Blue Ocean for outbound group creation)");

    // A group never seen here (from before an upgrade, a backfill) is sent.
    run.host.send_full(CHANNEL, to_group("g-existing", "new-1")).await.unwrap();
    assert_eq!(run.fake.posted("/api/send-group-message").len(), 1);
    assert!(!run.dir.join(CHANNEL).join("groups.json").exists(), "no list of groups is kept");

    // Sendblue's own refusal comes back as one, with the plan named.
    let refused = run.host.send_full(CHANNEL, to_group("g-planless", "pl-1")).await.unwrap_err();
    assert_eq!(refused.code, code::REFUSED, "{refused:?}");
    assert!(refused.message.contains("not available on your plan") && refused.message.contains("Free (shared line)"), "{}", refused.message);
    assert!(refused.message.contains("Group messaging is not available on Sendblue's Free plan"), "{}", refused.message);
    // One-to-one is not held back.
    run.host.send_full(CHANNEL, text_to(PERSON, "hello", "dm-1")).await.unwrap();
    run.stop().await;
}

/// Dedicated lines that may write first are how Blue Ocean and Enterprise
/// look too, so with no plan named nothing is said to be missing; a plan
/// named that is not known is pending, whatever the lines say.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dedicated_lines_and_unknown_plans_restrict_nothing() {
    let fake = Fake::start();
    fake.said.lock().unwrap().lines = Some(json!({ "data": [{ "number": LINE, "shared": false, "outbound_enabled": true }] }));
    let run = run_on("dedicated", Some(LINE), fake.clone()).await;
    let tier = run.health.tier.clone().expect("a tier");
    assert_eq!(tier.id, "paid", "{tier:?}");
    assert!(tier.unavailable.is_empty(), "{tier:?}");
    run.stop().await;

    let fake = Fake::start();
    {
        let mut said = fake.said.lock().unwrap();
        said.lines = Some(json!({ "data": [{ "number": LINE, "shared": false, "outbound_enabled": false }] }));
        said.limits = Some(json!({ "plan": "premium" }));
    }
    let run = run_on("premium", Some(LINE), fake).await;
    let tier = run.health.tier.clone().expect("a tier");
    assert_eq!(tier.id, "unknown", "{tier:?}");
    assert!(tier.unavailable.is_empty(), "{tier:?}");
    run.stop().await;
}

/// The newest word on the plan wins: an event naming Blue Ocean replaces
/// the Free plan the limits endpoint named, and the host is told at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_events_plan_replaces_the_probes_at_once() {
    let fake = Fake::start();
    fake.said.lock().unwrap().limits = Some(json!({ "plan": "free" }));
    let run = run_on("event-over-probe", Some(LINE), fake).await;
    assert_eq!(run.health.tier.as_ref().map(|tier| tier.id.as_str()), Some("free"));
    run.deliver(json!({ "content": "hey", "number": PERSON, "message_handle": "bo-1", "sendblue_number": LINE, "plan": "blue_ocean" })).await;
    let tier = until("Blue Ocean", || run.host.last_health(CHANNEL).and_then(|health| health.tier).filter(|tier| tier.id == "blue_ocean")).await;
    assert_eq!(tier.source, "api", "the stream is Sendblue's API too");
    assert!(tier.unavailable.is_empty(), "{tier:?}");
    assert!(run.kept.health.lock().unwrap().iter().any(|health| health.tier.as_ref().is_some_and(|tier| tier.id == "blue_ocean")), "said as health_changed");
    run.stop().await;
}

/// Plan endpoints that never answer hold the health check up for at most
/// one short wait in all, and it is still `ok`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stalled_plan_probes_never_hold_health_up() {
    let fake = Fake::start();
    fake.said.lock().unwrap().stall_probes = true;
    let started = std::time::Instant::now();
    let run = run_waiting("stalled-probes", Some(LINE), fake, 30_000).await;
    let took = started.elapsed();
    assert!(took < Duration::from_secs(8), "health took {took:?}");
    assert_eq!(run.health.state, HealthState::Ok);
    assert_eq!(run.health.tier.as_ref().map(|tier| tier.id.as_str()), Some("unknown"));
    run.fake.said.lock().unwrap().stall_probes = false;
    run.stop().await;
}

/// A plan named by the API (in `/api/accounts/limits`) wins: Blue Ocean
/// lacks nothing, so a new group goes to Sendblue.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plan_the_api_names_is_the_tier_and_blue_ocean_starts_groups() {
    let fake = Fake::start();
    fake.said.lock().unwrap().limits = Some(json!({ "account": { "plan": "Blue Ocean", "messages_per_day": 10000 } }));
    let run = run_on("blue-ocean", Some(LINE), fake).await;
    let tier = run.health.tier.clone().expect("a tier");
    assert_eq!((tier.id.as_str(), tier.label.as_str(), tier.source.as_str()), ("blue_ocean", "Blue Ocean", "api"), "{tier:?}");
    assert!(tier.unavailable.is_empty() && tier.available.contains(&"group_create".to_owned()), "{tier:?}");
    run.host.send_full(CHANNEL, to_group("g-brand-new", "bo-1")).await.unwrap();
    assert_eq!(run.fake.posted("/api/send-group-message").len(), 1);
    run.stop().await;
}

/// With no plan from the API (its endpoints missing), health is still `ok`
/// and the plan pending; an event that names the plan makes it known at
/// once (`health_changed`), once per change.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plan_is_pending_until_an_event_names_it() {
    let run = run("event-plan", Some(LINE)).await;
    assert_eq!(run.health.state, HealthState::Ok, "a missing endpoint never fails the check");
    let pending = run.health.tier.clone().expect("a tier");
    assert_eq!((pending.id.as_str(), pending.label.as_str(), pending.source.as_str()), ("unknown", "Plan pending detection", "unknown"));
    assert_eq!(pending.available, vec!["direct_dm"]);
    assert!(pending.unavailable.is_empty());
    // Pending: nothing is refused for the plan.
    run.host.send_full(CHANNEL, to_group("g-any", "any-1")).await.unwrap();

    let tiers = |kept: &Kept| kept.health.lock().unwrap().iter().filter_map(|h| h.tier.as_ref().map(|t| (t.id.clone(), t.source.clone()))).collect::<Vec<_>>();
    run.deliver(json!({ "content": "hey", "number": PERSON, "message_handle": "p-1", "sendblue_number": LINE, "plan": "ai_agent" })).await;
    until("the AI Agent plan", || tiers(&run.kept).contains(&("ai_agent".into(), "api".into())).then_some(())).await;
    let health = run.host.last_health(CHANNEL).unwrap();
    assert_eq!(health.state, HealthState::Ok);
    let tier = health.tier.unwrap();
    assert_eq!(tier.label, "AI Agent (dedicated)");
    assert_eq!(tier.available, vec!["direct_dm", "dedicated_line", "group_reply", "media", "voice_note", "reaction", "reply_to", "typing", "read_receipt"]);
    assert_eq!(tier.unavailable.iter().map(|r| r.feature.as_str()).collect::<Vec<_>>(), ["proactive_outbound", "group_create"]);
    // Still never held back here: the group exists, and Sendblue decides.
    run.host.send_full(CHANNEL, to_group("g-other", "other-1")).await.unwrap();

    // The same plan again says nothing new; another plan, on a status, does.
    let before = tiers(&run.kept).len();
    run.deliver(json!({ "content": "again", "number": PERSON, "message_handle": "p-2", "sendblue_number": LINE, "plan": "AI Agent" })).await;
    run.settle().await;
    assert_eq!(tiers(&run.kept).len(), before, "no news for the same plan");
    run.deliver(json!({ "is_outbound": true, "message_handle": "sb-1", "status": "DELIVERED", "number": PERSON, "plan": "free" })).await;
    until("the Free plan", || tiers(&run.kept).contains(&("free".into(), "api".into())).then_some(())).await;
    run.stop().await;
}

/// Sendblue's API names the AI Agent plan `inbound_only`: known at once, it
/// never writes first and starts no group.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_api_slug_inbound_only_is_the_ai_agent_plan() {
    let fake = Fake::start();
    fake.said.lock().unwrap().limits = Some(json!({ "plan": "inbound_only" }));
    let run = run_on("inbound-only", Some(LINE), fake).await;
    let tier = run.health.tier.clone().expect("a tier");
    assert_eq!((tier.id.as_str(), tier.label.as_str(), tier.source.as_str()), ("ai_agent", "AI Agent (dedicated)", "api"), "{tier:?}");
    assert_eq!(restricted(&run.health), vec!["proactive_outbound", "group_create"]);
    assert!(!tier.available.contains(&"proactive_outbound".to_owned()) && tier.available.contains(&"group_reply".to_owned()), "{tier:?}");
    run.stop().await;
}

/// A refusal Sendblue itself gives for the plan comes back as a refusal in
/// plain words, never as a raw provider error.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sendblues_own_plan_refusal_is_said_plainly() {
    let run = run("plan-refused", Some(LINE)).await;
    let refused = run.host.send_full(CHANNEL, to_group("g-planless", "pl-1")).await.unwrap_err();
    assert_eq!(refused.code, code::REFUSED, "{refused:?}");
    assert_eq!(refused.code, 1005);
    assert!(refused.message.starts_with("Sendblue's plan does not allow it"), "{}", refused.message);
    // A 403 for the plan is the same refusal, never a bad key.
    let refused = run.host.send_full(CHANNEL, to_group("g-planless-403", "pl-2")).await.unwrap_err();
    assert_eq!(refused.code, code::REFUSED, "{refused:?}");
    assert!(refused.message.contains("not included in your plan"), "{}", refused.message);
    run.stop().await;
}

/// Every built-in plugin links out to where it is set up.
#[test]
fn the_manifest_says_where_sendblue_is_set_up() {
    let manifest = pill_plugin::manifest::Package::open(&pill_dir().join("plugins/sendblue")).unwrap().manifest;
    assert_eq!(manifest.setup_url.as_deref(), Some("https://sendblue.com/dashboard"));
    assert!(manifest.setup_note.as_deref().is_some_and(|note| note.contains("API Key ID")));
    let mut missing = manifest.clone();
    missing.setup_url = None;
    assert!(missing.check(None).iter().any(|wrong| wrong.contains("setup_url")), "a built-in plugin must say it");
    let mut plain = manifest.clone();
    plain.setup_url = Some("http://sendblue.com/dashboard".into());
    assert!(plain.check(None).iter().any(|wrong| wrong.contains("https://")));
    let mut theirs = manifest;
    theirs.built_in = false;
    theirs.setup_url = None;
    assert!(!theirs.check(None).iter().any(|wrong| wrong.contains("setup_url")), "optional for a plugin not built in");
}

// --- live location ---------------------------------------------------------------

fn location_of(to: &str) -> LocationQuery {
    LocationQuery { to: person(to), conversation: None }
}

/// The latest location a contact shares is read from Sendblue by their
/// number (its `+` encoded), from the line: a real fix with its accuracy
/// and time; the `0,0` shown before a fix, or a `shared_no_fix_yet`, is no
/// fix; a 404 or `not_shared` is no sharing. Nothing asks a webhook.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shared_location_is_read_by_number_and_a_placeholder_is_no_fix() {
    let run = run("location", Some(LINE)).await;
    let read = run.host.location(CHANNEL, location_of(PERSON)).await.unwrap();
    assert_eq!(read.state, LocationState::SharedWithFix);
    let fix = read.location.unwrap();
    assert_eq!((fix.latitude, fix.longitude, fix.accuracy), (25.2048, 55.2708, Some(12.5)));
    assert_eq!(fix.at, Some(1_797_132_600_000));
    let asked: Vec<String> = run.fake.said.lock().unwrap().requests.iter().filter(|(method, at, _)| method == "GET" && at.starts_with("/api/location/")).map(|(_, at, _)| at.clone()).collect();
    assert_eq!(asked, ["/api/location/%2B15550000001?from_number=%2B15550000002"]);

    let placeholder = run.host.location(CHANNEL, location_of("+15550000010")).await.unwrap();
    assert_eq!((placeholder.state, placeholder.location.clone()), (LocationState::SharedNoFixYet, None));
    let missing = run.host.location(CHANNEL, location_of("+15550000011")).await.unwrap();
    assert_eq!((missing.state, missing.location.clone()), (LocationState::NotShared, None));
    let not_shared = run.host.location(CHANNEL, location_of("+15550000012")).await.unwrap();
    assert_eq!((not_shared.state, not_shared.location.clone()), (LocationState::NotShared, None));
    let waiting = run.host.location(CHANNEL, location_of("+15550000013")).await.unwrap();
    assert_eq!((waiting.state, waiting.location.clone()), (LocationState::SharedNoFixYet, None));
    let limited = run.host.location(CHANNEL, location_of("+15550000014")).await.unwrap_err();
    assert_eq!(limited.code, code::RATE_LIMITED, "{limited:?}");
    // As a JSON answer: the state by name, no location without a fix.
    assert_eq!(serde_json::to_value(&waiting).unwrap(), json!({ "state": "shared_no_fix_yet" }));
    assert!(!run.fake.asked_webhooks());
    run.stop().await;
}

/// A contact is asked to share their location by number, from the line.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_location_request_goes_to_the_number_from_the_line() {
    let run = run("location-request", Some(LINE)).await;
    let requested = run.host.request_location(CHANNEL, LocationRequest { to: person(PERSON), conversation: None }).await.unwrap();
    assert!(requested.requested);
    assert_eq!(requested.id.as_deref(), Some("loc-req-1"));
    assert_eq!(run.fake.posted("/api/request-location"), [json!({ "number": PERSON, "from_number": LINE })]);
    assert!(!run.fake.asked_webhooks());
    run.stop().await;
}

/// Location is 1:1 only: a group is refused before the plugin is asked,
/// and by the plugin itself when asked straight.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn location_is_never_read_or_requested_in_a_group() {
    let run = run("location-group", Some(LINE)).await;
    let group = Target { kind: Address::GroupId, address: "group:g-1234".into() };
    let read = run.host.location(CHANNEL, LocationQuery { to: group.clone(), conversation: None }).await.unwrap_err();
    assert_eq!(read.code, code::REFUSED, "{read:?}");
    assert!(read.message.contains("1:1"), "{}", read.message);
    let asked = run.host.request_location(CHANNEL, LocationRequest { to: group.clone(), conversation: None }).await.unwrap_err();
    assert_eq!(asked.code, code::REFUSED, "{asked:?}");
    let in_group = ConversationRef { kind: ConversationKind::Group, key: "group:g-1234".into() };
    let read = run.host.location(CHANNEL, LocationQuery { to: person(PERSON), conversation: Some(in_group.clone()) }).await.unwrap_err();
    assert_eq!(read.code, code::REFUSED, "{read:?}");
    // Straight to the plugin, past the host's check.
    let process = run.host.process(CHANNEL).unwrap();
    let straight = process.call(method::LOCATION, json!({ "to": { "kind": "group_id", "address": "group:g-1234" } }), Duration::from_secs(5)).await.unwrap_err();
    assert_eq!(straight.code, code::REFUSED, "{straight:?}");
    assert!(straight.message.contains("1:1 direct chats"), "{}", straight.message);
    let straight = process.call(method::REQUEST_LOCATION, json!({ "to": { "kind": "phone", "address": PERSON }, "conversation": in_group }), Duration::from_secs(5)).await.unwrap_err();
    assert_eq!(straight.code, code::REFUSED, "{straight:?}");
    assert!(run.fake.posted("/api/request-location").is_empty());
    assert!(!run.fake.said.lock().unwrap().requests.iter().any(|(_, at, _)| at.starts_with("/api/location/")));
    run.stop().await;
}

/// A location a contact shares comes in as a location part (its accuracy
/// and time kept, the words with it kept too); one with only the `0,0`
/// placeholder or no coordinates comes in as nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shared_location_comes_in_as_a_location_part() {
    let run = run("location-in", Some(LINE)).await;
    run.deliver(json!({ "content": "here I am", "number": PERSON, "from_number": PERSON, "message_type": "location", "message_handle": "loc-1", "sendblue_number": LINE,
        "location": { "latitude": 25.2048, "longitude": 55.2708, "accuracy": 8, "at": "2026-12-13T03:30:00.000Z" } }))
        .await;
    run.deliver(json!({ "number": PERSON, "from_number": PERSON, "message_type": "location", "message_handle": "loc-0", "sendblue_number": LINE, "location": { "latitude": 0, "longitude": 0 } })).await;
    run.deliver(json!({ "number": PERSON, "from_number": PERSON, "message_type": "location", "message_handle": "loc-none", "sendblue_number": LINE })).await;
    run.deliver(json!({ "number": PERSON, "from_number": PERSON, "message_type": "location", "message_handle": "loc-top", "sendblue_number": LINE, "latitude": "51.5", "lng": -0.12 })).await;
    let received = until("both locations", || Some(run.kept.received()).filter(|all| all.len() == 2)).await;
    run.settle().await;
    assert_eq!(run.kept.received().len(), 2, "{:?}", run.kept.received());
    let shared = &received[0];
    assert_eq!(shared.id.as_deref(), Some("loc-1"));
    assert_eq!(shared.parts.len(), 2, "{:?}", shared.parts);
    assert_eq!(shared.parts[0], Part::text("here I am"));
    let place = &shared.parts[1];
    assert_eq!(place.kind, PartKind::Location);
    assert_eq!((place.lat, place.lon, place.accuracy, place.at), (Some(25.2048), Some(55.2708), Some(8.0), Some(1_797_132_600_000)));
    let top = &received[1];
    assert_eq!(top.id.as_deref(), Some("loc-top"));
    assert_eq!((top.parts[0].kind, top.parts[0].lat, top.parts[0].lon), (PartKind::Location, Some(51.5), Some(-0.12)));
    run.stop().await;
}

/// The host passes a location on only when it is a real place, and its
/// answers to `location` are checked the same way.
#[test]
fn the_host_keeps_only_real_places() {
    let manifest = pill_plugin::manifest::Package::open(&pill_dir().join("plugins/sendblue")).unwrap().manifest;
    assert!(manifest.capabilities.has(ConversationKind::Direct, pill_plugin::manifest::Feature::LocationRead));
    assert!(manifest.capabilities.has(ConversationKind::Direct, pill_plugin::manifest::Feature::LocationRequest));
    assert!(!manifest.capabilities.has(ConversationKind::Group, pill_plugin::manifest::Feature::LocationRead));
    assert!(!manifest.capabilities.has(ConversationKind::Group, pill_plugin::manifest::Feature::LocationRequest));
    assert!(manifest.capabilities.receive.contains(&PartKind::Location));
    let place = |lat: f64, lon: f64, accuracy: Option<f64>| Part { lat: Some(lat), lon: Some(lon), accuracy, ..Part::of(PartKind::Location) };
    let with = |parts: Vec<Part>| Received::of(person(PERSON), parts, 1);
    let kept = pill_plugin::host::admit(&manifest, 2, with(vec![place(25.2, 55.3, Some(-3.0))])).unwrap();
    assert_eq!(kept.parts[0].accuracy, None, "a negative accuracy is none");
    assert!(pill_plugin::host::admit(&manifest, 2, with(vec![place(0.0, 0.0, None)])).is_none());
    assert!(pill_plugin::host::admit(&manifest, 2, with(vec![place(95.0, 10.0, None)])).is_none());
    assert!(pill_plugin::host::admit(&manifest, 2, with(vec![place(f64::NAN, 10.0, None)])).is_none());
    let words = pill_plugin::host::admit(&manifest, 2, with(vec![Part::text("hi"), place(0.0, 0.0, None)])).unwrap();
    assert_eq!(words.parts, [Part::text("hi")]);

    use pill_plugin::protocol::LocationResult;
    let checked = |state, location| pill_plugin::host::checked_location(LocationResult { state, location });
    let fix = |latitude: f64, longitude: f64| Some(LocationFix { latitude, longitude, accuracy: Some(f64::INFINITY), at: None });
    assert_eq!(checked(LocationState::SharedWithFix, fix(0.0, 0.0)), LocationResult { state: LocationState::SharedNoFixYet, location: None });
    assert_eq!(checked(LocationState::SharedWithFix, None), LocationResult { state: LocationState::SharedNoFixYet, location: None });
    assert_eq!(checked(LocationState::NotShared, fix(1.0, 1.0)), LocationResult { state: LocationState::NotShared, location: None });
    let real = checked(LocationState::SharedWithFix, fix(1.0, 2.0));
    assert_eq!((real.state, real.location.unwrap().accuracy), (LocationState::SharedWithFix, None));

    // Group targets are refused by the host's own check too.
    let group = Target { kind: Address::GroupId, address: "group:g-1".into() };
    assert!(pill_plugin::host::allowed_location_read(&manifest, None, &LocationQuery { to: group.clone(), conversation: None }).is_err());
    assert!(pill_plugin::host::allowed_location_request(&manifest, None, &LocationRequest { to: group, conversation: None }).is_err());
    assert!(pill_plugin::host::allowed_location_read(&manifest, None, &location_of(PERSON)).is_ok());
}

/// Reading and asking for a location are spec 2's, 1:1 only (never named
/// for groups), and need no words sent; a request answered with nothing
/// said of it was taken, and `requested: false` was not.
#[test]
fn locations_are_spec_2s_one_to_one_and_need_no_text() {
    use pill_plugin::manifest::{Feature, Manifest};
    let sendblue = pill_plugin::manifest::Package::open(&pill_dir().join("plugins/sendblue")).unwrap().manifest;
    let about_location = |wrong: Vec<String>| wrong.into_iter().filter(|wrong| wrong.contains("location_")).collect::<Vec<_>>();
    assert!(about_location(sendblue.check(None)).is_empty(), "{:?}", sendblue.check(None));
    let old = Manifest { spec: 1, ..sendblue.clone() };
    let wrong = about_location(old.check(None));
    for feature in ["location_read", "location_request"] {
        assert!(wrong.iter().any(|wrong| wrong.contains(&format!("features.direct names {feature}, which needs spec 2"))), "{feature}: {wrong:?}");
    }
    let mut wordless = sendblue.clone();
    wordless.capabilities.send = vec![PartKind::Image];
    assert!(about_location(wordless.check(None)).is_empty(), "no words needed: {:?}", wordless.check(None));
    let mut grouped = sendblue.clone();
    grouped.capabilities.features.group.extend([Feature::LocationRead, Feature::LocationRequest]);
    let wrong = about_location(grouped.check(None));
    for feature in ["location_read", "location_request"] {
        assert!(wrong.iter().any(|wrong| wrong.contains(&format!("features.group names {feature}, which is 1:1 only"))), "{feature}: {wrong:?}");
    }
    use pill_plugin::protocol::LocationRequested;
    assert!(serde_json::from_value::<LocationRequested>(json!({ "id": "r-1" })).unwrap().requested, "said nothing of it: taken");
    assert!(!serde_json::from_value::<LocationRequested>(json!({ "requested": false })).unwrap().requested);
}

// --- the line's contact-card photo -------------------------------------------

/// The smallest JPEG and PNG heads: what the plugin knows a picture by.
const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0xff, 0xd9];
const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0];

fn staged(run: &Run, name: &str, bytes: &[u8], media_type: &str) -> SetProfilePhoto {
    let path = run.dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    SetProfilePhoto {
        path: Some(path.to_string_lossy().into_owned()),
        media_type: Some(media_type.into()),
        sha256: Some(format!("sha256:{}", "a".repeat(64))),
        assistant_name: Some("Juniper".into()),
    }
}

fn profile_posts(run: &Run) -> Vec<Value> {
    run.fake.posted("/api/v2/contact-sharing/profile")
}

/// The assistant's picture goes up as a file first, then becomes the
/// line's contact-card photo by its address, with no name field; cleared,
/// only `clearPhoto` is sent. No webhook is ever asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_assistants_picture_becomes_the_lines_contact_card_photo() {
    let run = run("profile-set", Some(LINE)).await;
    assert!(run.host.sets_profile_photo(CHANNEL));
    let set = run.host.set_profile_photo(CHANNEL, staged(&run, "avatar.jpg", JPEG, "image/jpeg")).await.unwrap();
    assert_eq!(set, ProfilePhotoResult::applied());
    let uploads = run.fake.said.lock().unwrap().uploads.clone();
    assert_eq!(uploads.len(), 1);
    assert_eq!((uploads[0].0.as_str(), uploads[0].1.as_str(), uploads[0].2.as_slice()), ("profile.jpg", "image/jpeg", JPEG));
    assert_eq!(profile_posts(&run), [json!({ "fromNumber": LINE, "photoUrl": "https://cdn.sendblue.co/uploads/profile.jpg" })]);
    // A PNG goes as one.
    let png = run.host.set_profile_photo(CHANNEL, staged(&run, "avatar.png", PNG, "image/png")).await.unwrap();
    assert!(png.applied);
    assert_eq!(profile_posts(&run)[1], json!({ "fromNumber": LINE, "photoUrl": "https://cdn.sendblue.co/uploads/profile.png" }));
    let cleared = run.host.set_profile_photo(CHANNEL, SetProfilePhoto { assistant_name: Some("Juniper".into()), ..SetProfilePhoto::default() }).await.unwrap();
    assert_eq!(cleared, ProfilePhotoResult::applied());
    assert_eq!(profile_posts(&run)[2], json!({ "fromNumber": LINE, "clearPhoto": true }));
    assert_eq!(run.fake.said.lock().unwrap().uploads.len(), 2, "a clear uploads nothing");
    assert!(!run.fake.asked_webhooks());
    run.stop().await;
}

/// A picture of a kind the contact card does not take, or no line to set
/// it on, is skipped before Sendblue is asked anything.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_photo_sendblue_cannot_take_is_skipped_without_asking_it() {
    let run = run("profile-skip", Some(LINE)).await;
    let gif = run.host.set_profile_photo(CHANNEL, staged(&run, "avatar.gif", b"GIF89a\x01\x00", "image/gif")).await.unwrap();
    assert!(!gif.applied);
    assert!(gif.skipped_reason.as_deref().unwrap().contains("JPEG or PNG"), "{gif:?}");
    let missing = SetProfilePhoto { path: Some(run.dir.join("nothing.jpg").to_string_lossy().into_owned()), ..SetProfilePhoto::default() };
    let why = run.host.set_profile_photo(CHANNEL, missing).await.unwrap_err().message;
    assert!(why.contains("nothing.jpg") && !why.contains("JPEG or PNG"), "a missing file is the host's to say, and not called the wrong kind: {why}");
    assert!(run.fake.said.lock().unwrap().uploads.is_empty());
    assert!(profile_posts(&run).is_empty());
    run.stop().await;

    let lineless = run_on("profile-lineless", None, Fake::start()).await;
    let skipped = lineless.host.set_profile_photo(CHANNEL, staged(&lineless, "avatar.jpg", JPEG, "image/jpeg")).await.unwrap();
    assert!(!skipped.applied);
    assert!(skipped.skipped_reason.as_deref().unwrap().contains("from_number"), "{skipped:?}");
    assert!(lineless.fake.said.lock().unwrap().uploads.is_empty());
    assert!(profile_posts(&lineless).is_empty());
    assert!(!lineless.fake.asked_webhooks());
    lineless.stop().await;
}

/// A shared line's card is not the account's to change, and Sendblue's
/// limit is waited out until the picture changes again: both are skips with
/// Sendblue's reason, never failures, and the channel's health is as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shared_or_limited_line_is_a_skip_that_leaves_health_alone() {
    for (name, line, said) in [("profile-shared", SHARED_LINE, "shared lines"), ("profile-limited", LIMITED_LINE, "limit")] {
        let run = run(name, Some(line)).await;
        let health_before = run.kept.health.lock().unwrap().len();
        let result = run.host.set_profile_photo(CHANNEL, staged(&run, "avatar.jpg", JPEG, "image/jpeg")).await.unwrap();
        assert!(!result.applied, "{name}: {result:?}");
        assert!(result.skipped_reason.as_deref().unwrap().contains(said), "{name}: {result:?}");
        assert_eq!(profile_posts(&run).len(), 1, "{name}: asked once, never again by itself");
        let cleared = run.host.set_profile_photo(CHANNEL, SetProfilePhoto::default()).await.unwrap();
        assert!(!cleared.applied, "{name}: {cleared:?}");
        assert_eq!(profile_posts(&run)[1], json!({ "fromNumber": line, "clearPhoto": true }));
        assert_eq!(run.kept.health.lock().unwrap().len(), health_before, "{name}: no health passed on");
        let health = run.host.health(CHANNEL).await;
        assert_eq!(health.map(|health| health.state).ok(), Some(HealthState::Ok), "{name}");
        assert!(!run.fake.asked_webhooks());
        run.stop().await;
    }
}

/// The upload itself refused for the plan, a shared line or the limit
/// (402, 403, 429) is a skip with Sendblue's reason, the profile never
/// asked; a key it refuses is still a failure.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upload_sendblue_refuses_for_the_plan_or_its_limit_is_a_skip() {
    let run = run("profile-upload-refused", Some(LINE)).await;
    for (status, said, words) in [
        (402u16, r#"{"status":"ERROR","error_message":"Uploads need a paid plan"}"#, "paid plan"),
        (403, r#"{"status":"ERROR","error_message":"Uploads are not available on shared lines"}"#, "shared lines"),
        (429, r#"{"message":"slow down"}"#, "limit"),
    ] {
        run.fake.said.lock().unwrap().upload_refused = Some((status, said.into()));
        let result = run.host.set_profile_photo(CHANNEL, staged(&run, "avatar.jpg", JPEG, "image/jpeg")).await.unwrap();
        assert!(!result.applied, "{status}: {result:?}");
        assert!(result.skipped_reason.as_deref().unwrap().contains(words), "{status}: {result:?}");
    }
    assert!(profile_posts(&run).is_empty(), "the profile is never asked after a refused upload");
    run.fake.said.lock().unwrap().upload_refused = Some((401, r#"{"message":"bad key"}"#.into()));
    let refused = run.host.set_profile_photo(CHANNEL, staged(&run, "avatar.jpg", JPEG, "image/jpeg")).await.unwrap_err();
    assert_eq!(refused.code, code::AUTH_FAILED, "{refused:?}");
    assert!(!run.fake.asked_webhooks());
    run.stop().await;
}

/// The manifest says it sets the line's photo.
#[test]
fn sendblue_says_it_sets_the_profile_photo() {
    let sendblue = pill_plugin::manifest::Package::open(&pill_dir().join("plugins/sendblue")).unwrap().manifest;
    assert!(sendblue.capabilities.profile_photo);
    assert!(sendblue.check(None).iter().all(|wrong| !wrong.contains("profile_photo")), "{:?}", sendblue.check(None));
}
