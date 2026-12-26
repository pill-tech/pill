//! A thread answers on the channel its message came in on only by sending
//! with `channel_send`: the member's assistant line here, carried by the
//! Sendblue plugin. What a turn ends with is never sent by itself.
//!
//! Sendblue is a stand-in: the real one is never called, and no real line
//! or key is used. His message comes in over the event stream the plugin
//! opens to it (no webhook, no public address). The plugin is the shipped
//! package, copied with the stand-in's address as the one host it may
//! reach and its program beside it, so it is installed as any package from
//! a folder is.
//!
//! Run with `cargo test -p pill-hub --test channels replies:: -- --include-ignored`
//! once `pill-sendblue` is built beside the hub's program.

use crate::common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use pill_plugin::manifest::Package;
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, ToolCallFrame, ToolsOrder, TurnOutcome};
use pill_proto::PluginSource;
use serde_json::{json, Value};

const QUICK: Duration = Duration::from_secs(20);
const KEY_ID: &str = "stand-in-key-id";
const SECRET: &str = "stand-in-secret-key";
const HIS: &str = "+15550000001";
/// The copied Sendblue package's id: one of its own, never pill's.
const PLUGIN: &str = "com.example.sendblue";

/// What the stand-in Sendblue was sent: each path and its JSON.
type Seen = Arc<Mutex<Vec<(String, Value)>>>;

/// The event streams the plugin opened (each one's writer, and how many),
/// and what came in, as the message list shows it.
#[derive(Clone, Default)]
struct Streams(Arc<Mutex<(Vec<std::sync::mpsc::Sender<String>>, usize)>>, Arc<Mutex<Vec<Value>>>);

impl Streams {
    fn opened(&self) -> usize {
        self.0.lock().unwrap().1
    }

    /// A message in: listed, and named on every open stream as Sendblue
    /// does, by its handle alone.
    fn event(&self, body: &Value) {
        self.1.lock().unwrap().push(body.clone());
        let text = format!("data: {}\n\n", json!({ "type": "message.received", "data": { "message_handle": body["message_handle"] } }));
        self.0.lock().unwrap().0.retain(|stream| stream.send(text.clone()).is_ok());
    }
}

/// Answers as Sendblue does, for the key it was given.
fn stand_in_sendblue() -> (String, Seen, Streams) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let seen: Seen = Arc::default();
    let streams = Streams::default();
    let kept = seen.clone();
    let open = streams.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let kept = kept.clone();
            let open = open.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    return;
                }
                let mut words = line.split_whitespace();
                let (method, path) = (words.next().unwrap_or_default().to_owned(), words.next().unwrap_or_default().to_owned());
                let (mut length, mut key_id, mut secret) = (0usize, String::new(), String::new());
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
                        break;
                    }
                    let (name, value) = header.split_once(':').unwrap_or_default();
                    match name.trim().to_ascii_lowercase().as_str() {
                        "content-length" => length = value.trim().parse().unwrap_or(0),
                        "sb-api-key-id" => key_id = value.trim().to_owned(),
                        "sb-api-secret-key" => secret = value.trim().to_owned(),
                        _ => {}
                    }
                }
                let mut body = vec![0; length];
                if reader.read_exact(&mut body).is_err() {
                    return;
                }
                if method == "GET" && path.starts_with("/api/v2/events") && key_id == KEY_ID && secret == SECRET {
                    let stream = reader.get_mut();
                    if stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n").is_err() {
                        return;
                    }
                    let (tx, rx) = std::sync::mpsc::channel::<String>();
                    {
                        let mut open = open.0.lock().unwrap();
                        open.0.push(tx);
                        open.1 += 1;
                    }
                    while let Ok(text) = rx.recv() {
                        if stream.write_all(text.as_bytes()).and_then(|()| stream.flush()).is_err() {
                            return;
                        }
                    }
                    return;
                }
                if method == "GET" && path.starts_with("/api/v2/messages") && key_id == KEY_ID && secret == SECRET {
                    let rows = if path.contains("is_outbound=false") { open.1.lock().unwrap().clone() } else { Vec::new() };
                    let said = json!({ "data": rows }).to_string();
                    kept.lock().unwrap().push((path, Value::Null));
                    let reply = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}", said.len());
                    let _ = reader.get_mut().write_all(reply.as_bytes());
                    return;
                }
                let (status, said) = match (method.as_str(), path.as_str(), key_id == KEY_ID && secret == SECRET) {
                    (_, _, false) => (401, r#"{"message":"Unauthorized"}"#),
                    ("POST", "/api/send-message", true) => (200, r#"{"status":"QUEUED","message_handle":"out-1"}"#),
                    _ => (404, r#"{"message":"no such path"}"#),
                };
                kept.lock().unwrap().push((path, serde_json::from_slice(&body).unwrap_or(Value::Null)));
                let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}", said.len());
                let _ = reader.get_mut().write_all(reply.as_bytes());
            });
        }
    });
    (format!("http://{address}"), seen, streams)
}

/// The shipped Sendblue package, copied: not built in and under an id of
/// its own (`dev.pill.*` is pill's alone), reaching only the stand-in, its
/// program beside its manifest.
fn package(dir: &Path, program: &Path) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/sendblue");
    let to = dir.join("sendblue");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(from.join("icon.svg"), to.join("icon.svg")).unwrap();
    std::fs::copy(program, to.join("pill-sendblue")).unwrap();
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(from.join("pill-plugin.json")).unwrap()).unwrap();
    manifest["id"] = json!(PLUGIN);
    manifest["built_in"] = json!(false);
    manifest["run"] = json!({ "command": "./pill-sendblue" });
    manifest["permissions"]["network"] = json!(["127.0.0.1"]);
    std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
    to
}

fn turn_of(frame: &HubFrame) -> Option<StartTurn> {
    match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        _ => None,
    }
}

/// The connections a thread's tools let it name.
fn connections_in(tools: &ToolsOrder) -> Vec<String> {
    fn find(value: &Value) -> Option<&Value> {
        match value {
            Value::Object(map) if map.get("pattern").and_then(Value::as_str).is_some_and(|pattern| pattern.starts_with("^con_")) => Some(value),
            Value::Object(map) => map.values().find_map(find),
            Value::Array(items) => items.iter().find_map(find),
            _ => None,
        }
    }
    let test = tools.tools.iter().find(|tool| tool.name == "connection_test").expect("connection_test is offered");
    let schema = find(&test.input).expect("it names a connection");
    let mut ids: Vec<String> = schema["enum"].as_array().map(|ids| ids.iter().filter_map(|id| id.as_str().map(str::to_owned)).collect()).unwrap_or_default();
    ids.sort();
    ids
}

fn rows(client: &mut Client, kind: &str) -> Vec<Value> {
    client.get("rows", json!({ "kind": kind })).as_array().cloned().unwrap_or_default().into_iter().map(|row| row["row"].clone()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the Sendblue plugin's program: `pill-sendblue` built beside the hub's"]
async fn a_thread_answers_on_the_channel_its_message_came_in_on_by_sending() {
    let program = beside_hub("pill-sendblue");
    assert!(program.is_file(), "{}: build pill-plugin's programs first", program.display());
    let (sendblue, seen, streams) = stand_in_sendblue();
    let scratch = Scratch::new("replies");
    let hub = HubProcess::start(&scratch.dir, &[FULL_SURFACE, ("PILL_HUB_HARNESS", "a-harness")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;

    for (name, value) in [("sendblue/key-id", KEY_ID), ("sendblue/secret", SECRET)] {
        client.get("secret", json!({ "name": name, "value": value }));
    }
    let dir = package(&scratch.dir, &program);
    let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    client.done("plugin.install", serde_json::to_value(&install).unwrap());
    client.done(
        "channel.add",
        json!({
            "name": "iMessage",
            "plugin": PLUGIN,
            "assistant": true,
            "member_address": { "kind": "phone", "address": HIS },
            "settings": { "base_url": sendblue },
            "secrets": [
                { "name": "api_key_id", "secret_ref": "sendblue/key-id" },
                { "name": "api_secret", "secret_ref": "sendblue/secret" }
            ]
        }),
    );
    // Started, it asks Sendblue how it is with the key, and is good: its
    // first check makes the channel's health row, good, with when it is
    // checked next (the hub's cadence, five minutes).
    wait("the channel's health, asked", QUICK, || seen.lock().unwrap().iter().any(|(path, _)| path == "/api/v2/messages?limit=1").then_some(()));
    let health = wait("the channel's health row", QUICK, || rows(&mut client, "health").into_iter().find(|row| row["of"]["kind"] == "channel" && row["of"]["channel"] == "iMessage"));
    assert_eq!(health["state"], "good", "{health}");
    let (checked, next) = (health["checked_at"].as_i64().unwrap(), health["next_check_at"].as_i64().unwrap_or_else(|| panic!("{health}")));
    assert!(next > checked + 240_000 && next <= checked + 300_000, "{health}");

    // An inbox for his line's threads alone, and one for a project.
    let make = |client: &mut Client, name: &str| {
        let made = json!({ "name": name, "reader": "blob:reader-1", "runs_on": { "on": "kind", "kind": "any" }, "declares": { "reads": [{ "what": "inbox" }] } });
        client.created("connection.make", made)
    };
    let notes = make(&mut client, "Notes email");
    let work = make(&mut client, "Work email");
    let launch = client.created("project.create", json!({ "name": "Spring launch" }));
    let scope = |client: &mut Client, connection: &str, scope: Value| {
        client.done("reach.set", json!({ "target": { "kind": "connection", "connection": connection }, "reach": scope }));
    };
    scope(&mut client, &notes, json!({ "projects": { "kind": "none" }, "threads": { "kind": "none" }, "lines": ["iMessage"] }));
    scope(&mut client, &work, json!({ "projects": { "kind": "only", "projects": [launch] }, "threads": { "kind": "none" } }));

    // He texts his line: over the stream, a turn of his assistant thread.
    wait("the event stream, open", QUICK, || (streams.opened() >= 1).then_some(()));
    streams.event(&json!({ "content": "What is on today?", "is_outbound": false, "number": HIS, "message_handle": "m1", "service": "iMessage" }));
    let mut tools = None;
    let turn = node
        .until("his message as a turn", |frame| {
            if let HubFrame::Tools(order) = frame {
                tools = Some(order.clone());
            }
            turn_of(frame)
        })
        .await;
    assert_eq!(connections_in(&tools.expect("the thread's tools")), std::slice::from_ref(&notes), "the line's inbox, offered in the line's thread alone");
    let workspace = rows(&mut client, "workspace").remove(0);
    assert_eq!(turn.thread.as_str(), workspace["assistant_thread"].as_str().unwrap());
    assert!(serde_json::to_string(&turn.message).unwrap().contains("What is on today?"));
    // It is told, above his words, that they came in on his line and that
    // an answer there is a `channel_send`; his words stay as he wrote them.
    assert_eq!(turn.message.text, "What is on today?");
    let context = turn.message.context.as_deref().expect("the channel it came in on, said");
    assert!(context.contains("Incoming message on iMessage") && context.contains("`channel_send`"), "{context}");
    assert!(context.contains("leave `to` out"), "his own line: a send with no `to` answers him: {context}");
    assert!(seen.lock().unwrap().iter().all(|(path, _)| path != "/api/send-message"), "nothing is sent before the turn ends");

    // What the turn ends with is not sent; what it sends is, once.
    node.applied(&turn.id).await;
    let id = turn.thread.clone();
    node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&id, 2, 1, false, "Looking."))).await;
    let call = NodeFrame::ToolCall(ToolCallFrame { call: "c1".into(), thread: id.clone(), tool: "channel_send".into(), arguments: json!({ "messages": ["Two things: the call at 3, and the banners."] }), at: now_ms() });
    node.send(&call).await;
    let result = node.until("the send's result", |frame| match frame {
        HubFrame::ToolResult(result) => Some(result.clone()),
        _ => None,
    }).await;
    assert_eq!(result.error, None, "{result:?}");
    node.send(&NodeFrame::Entry(mark_piece(&id, 3, ended(TurnOutcome::Completed)))).await;
    let sent = wait("the answer, sent back", QUICK, || seen.lock().unwrap().iter().find(|(path, _)| path == "/api/send-message").map(|(_, body)| body.clone()));
    assert_eq!((&sent["number"], &sent["content"]), (&json!(HIS), &json!("Two things: the call at 3, and the banners.")), "{sent}");
    tokio::time::sleep(Duration::from_secs(1)).await;
    let sends = || seen.lock().unwrap().iter().filter(|(path, _)| path == "/api/send-message").count();
    assert_eq!(sends(), 1, "the turn's own last words are not sent");

    // A thread of the project is offered its own inbox, not the line's.
    let launched = client.created("thread.create", json!({ "title": "Launch mail", "project": launch, "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": launched, "text": "Read the launch mail" }));
    let mut tools = None;
    let other = node
        .until("the project's turn", |frame| {
            if let HubFrame::Tools(order) = frame {
                tools = Some(order.clone());
            }
            turn_of(frame).filter(|turn| turn.thread.as_str() == launched)
        })
        .await;
    node.applied(&other.id).await;
    assert_eq!(connections_in(&tools.expect("the thread's tools")), std::slice::from_ref(&work));
    // Written in the app, it is not marked as from any channel.
    assert_eq!(other.message.text, "Read the launch mail");
    assert_eq!(other.message.context.as_deref(), Some("[From Its owner (member)]"), "only who wrote it, no channel");

    // The hub restarts over the thread, its turn finished and answered:
    // nothing is sent again, though the record changes around it.
    let received_lines = |client: &mut Client| client.events().into_iter().filter(|event| event["kind"] == "channel.received").count();
    assert_eq!(received_lines(&mut client), 1, "his one message is one line in the record");
    node.close().await;
    let reads = || seen.lock().unwrap().iter().filter(|(path, _)| path.starts_with("/api/v2/messages") && path.contains("is_outbound=false")).count();
    let before = reads();
    let mut hub = hub;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    wait("the channel, running again", QUICK, || (streams.opened() >= 2).then_some(()));
    // Started again, the plugin reads on from its cursor and gives his
    // message again (it keeps no handle on disk); the record knows it.
    wait("the history, read again", QUICK, || (reads() > before).then_some(()));
    client.get("secret", json!({ "name": "unrelated", "value": "x" }));
    client.done("project.create", json!({ "name": "Something else" }));
    // Past the line's quiet (2 s) and the debounce's hold of the message
    // given again: it reached the record and was known there by its
    // handle, not merely kept from a closed node.
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(received_lines(&mut client), 1, "the message given again after the restart is no second line in the record");
    // And the restarted line still carries what is new: a second message
    // comes in over the stream it opened again, once, beside the first.
    streams.event(&json!({ "content": "And tomorrow?", "is_outbound": false, "number": HIS, "message_handle": "m2", "service": "iMessage" }));
    wait("his second message, in the record", QUICK, || (received_lines(&mut client) >= 2).then_some(()));
    tokio::time::sleep(Duration::from_secs(4)).await;
    let received: Vec<Value> = client.events().into_iter().filter(|event| event["kind"] == "channel.received").collect();
    assert_eq!(received.len(), 2, "m1 once and m2 once: {received:?}");
    assert_ne!(received[0]["detail"]["message"], received[1]["detail"]["message"], "{received:?}");
    let assistant = workspace["assistant_thread"].as_str().unwrap();
    let thread = rows(&mut client, "thread").into_iter().find(|row| row["id"] == assistant).expect("his assistant thread");
    let heard = |id: &str| thread["heard"].as_array().into_iter().flatten().filter(|heard| heard["id"] == id).count();
    assert_eq!((heard("m1"), heard("m2")), (1, 1), "both heard on his line: {}", thread["heard"]);
    let queued = |id: &str| thread["queued"].as_array().into_iter().flatten().filter(|queued| queued["via_id"] == id).count();
    assert_eq!(queued("m1"), 0, "m1, answered before the restart, is not queued again: {}", thread["queued"]);
    assert!(queued("m2") <= 1, "{}", thread["queued"]);
    assert_eq!(sends(), 1, "a finished, answered turn is never sent again");
    let sent_lines = client.events().into_iter().filter(|event| event["kind"] == "channel.sent").count();
    assert_eq!(sent_lines, 1, "the send is a line in the record");
}
