//! Files a thread sends on a channel with `channel_send(attachments)`: a
//! file on its own machine by its path, read there by the hub through its
//! node, typed by its bytes and held to what the line carries; and a
//! picture the hub drew for it with `render_image`, by the id it was
//! given. Each is kept as the sender's own before it goes.
//!
//! The plugin is the legacy webhook fixture
//! (`crates/plugin/tests/fixtures/webhook-channel`), copied,
//! its `send` writing down what it was asked to send, its files held to
//! 2 MiB of pictures and PDFs. It needs `node` on the machine, as the
//! plugin crate's tests do.
//!
//! Run with `cargo test -p pill-hub --test channels channel_files::`.

use crate::common;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use common::*;
use pill_plugin::manifest::Package;
use pill_proto::wire::{FilePiece, HubFrame, NodeFrame, ReadFile, StartTurn, ToolCallFrame, ToolResult};
use pill_proto::{PluginSource, ThreadId};
use serde_json::{json, Value};

const SECRET: &str = "a-webhook-secret";
const LINE: &str = "Example line";

/// The legacy webhook fixture, copied: each send written down as a line of `sent.jsonl`
/// in its data folder, the bytes of each file it was handed as `sent` (the
/// copy it reads is gone once it answers), its files held to 2 MiB.
fn package(dir: &Path) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugin/tests/fixtures/webhook-channel");
    let to = dir.join("example-channel");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(from.join("icon.svg"), to.join("icon.svg")).unwrap();
    let main = std::fs::read_to_string(from.join("main.mjs")).unwrap();
    let writes_down = main.replacen(
        "    const id = `example-${Date.now()}`;",
        "    appendFileSync(`${config.data_dir}/sent.jsonl`, JSON.stringify({ to, parts: parts.map((part) => (part.path ? { ...part, sent: readFileSync(part.path).toString(\"base64\") } : part)) }) + \"\\n\");\n    const id = `example-${Date.now()}`;",
        1,
    );
    let writes_down = writes_down.replacen("import { createWriteStream,", "import { appendFileSync, createWriteStream,", 1);
    assert_eq!(writes_down.matches("sent.jsonl`, JSON.stringify({ to, parts:").count(), 1, "the fixture's send was patched");
    std::fs::write(to.join("main.mjs"), writes_down).unwrap();
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(from.join("pill-plugin.json")).unwrap()).unwrap();
    for field in manifest["auth"].as_array_mut().unwrap() {
        if field["kind"] == "webhook_secret" {
            field["verify"] = json!({ "header": "x-secret", "scheme": "equals" });
        }
    }
    manifest["capabilities"]["limits"]["media_bytes"] = json!(2 << 20);
    manifest["capabilities"]["limits"]["media_mimes"] = json!(["image/*", "application/pdf"]);
    std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
    to
}

fn post(address: &str, path: &str, secret: &str, body: &Value) -> u16 {
    let body = body.to_string();
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\nx-secret: {secret}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    answer.split_whitespace().nth(1).and_then(|code| code.parse().ok()).unwrap_or(0)
}

/// The bytes of a file the plugin was handed to send.
fn sent_bytes(file: &Value) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.decode(file["sent"].as_str().unwrap_or_else(|| panic!("read by the plugin: {file}"))).unwrap()
}

/// The files the plugin was asked to send, in order.
fn files_sent(data: &Path) -> Vec<Value> {
    let Ok(folders) = std::fs::read_dir(data.join("channels")) else { return Vec::new() };
    let mut out = Vec::new();
    for folder in folders.flatten() {
        let Ok(lines) = std::fs::read_to_string(folder.path().join("sent.jsonl")) else { continue };
        for line in lines.lines() {
            let sent: Value = serde_json::from_str(line).unwrap();
            out.extend(sent["parts"].as_array().cloned().unwrap_or_default().into_iter().filter(|part| part["kind"] == "image" || part["kind"] == "file"));
        }
    }
    out
}

/// How many sends the plugin was asked to make to `address`.
fn sends_to(data: &Path, address: &str) -> usize {
    let Ok(folders) = std::fs::read_dir(data.join("channels")) else { return 0 };
    let mut n = 0;
    for folder in folders.flatten() {
        let Ok(lines) = std::fs::read_to_string(folder.path().join("sent.jsonl")) else { continue };
        n += lines.lines().filter(|line| serde_json::from_str::<Value>(line).is_ok_and(|sent| sent["to"]["address"] == address)).count();
    }
    n
}

/// The words the plugin was asked to send, in order.
fn texts_sent(data: &Path) -> Vec<String> {
    let Ok(folders) = std::fs::read_dir(data.join("channels")) else { return Vec::new() };
    let mut out = Vec::new();
    for folder in folders.flatten() {
        let Ok(lines) = std::fs::read_to_string(folder.path().join("sent.jsonl")) else { continue };
        for line in lines.lines() {
            let sent: Value = serde_json::from_str(line).unwrap();
            out.extend(sent["parts"].as_array().cloned().unwrap_or_default().into_iter().filter_map(|part| part["text"].as_str().map(str::to_owned)));
        }
    }
    out
}

fn turn_of(frame: &HubFrame) -> Option<StartTurn> {
    match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        _ => None,
    }
}

fn result_of(frame: &HubFrame) -> Option<ToolResult> {
    match frame {
        HubFrame::ToolResult(result) => Some(result.clone()),
        _ => None,
    }
}

fn read_of(frame: &HubFrame) -> Option<ReadFile> {
    match frame {
        HubFrame::ReadFile(order) => Some(order.clone()),
        _ => None,
    }
}

fn call(call: &str, thread: &ThreadId, tool: &str, arguments: Value) -> NodeFrame {
    NodeFrame::ToolCall(ToolCallFrame { call: call.into(), thread: thread.clone(), tool: tool.into(), arguments, at: now_ms() })
}

/// A file on the node, answered whole in one piece.
fn piece(order: &ReadFile, bytes: &[u8]) -> NodeFrame {
    NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), offset: 0, size: bytes.len() as u64, base64: Some(pill_hub::pictures::base64_encode(bytes)), length: bytes.len() as u64, ..FilePiece::default() })
}

/// Whose a kept attachment is, as the hub wrote it beside it.
fn owner_of(data: &Path, id: &str) -> Option<String> {
    std::fs::read_to_string(data.join("uploads").join(".index").join(format!("{id}.owner"))).ok().map(|s| s.trim().to_owned())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_sends_its_own_files_and_the_pictures_drawn_for_it() {
    let scratch = Scratch::new("channel-files");
    let hub = HubProcess::start(&scratch.dir, &[FULL_SURFACE, ("PILL_HUB_HOOKS", "127.0.0.1:0"), ("PILL_HUB_HOOKS_URL", "https://hub.example"), ("PILL_HUB_HARNESS", "a-harness")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    client.get("secret", json!({ "name": "example/token", "value": "a-token" }));
    client.get("secret", json!({ "name": "example/webhook", "value": SECRET }));
    let dir = package(&scratch.dir);
    let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    client.done("plugin.install", serde_json::to_value(&install).unwrap());
    client.done(
        "channel.add",
        json!({
            "name": LINE,
            "plugin": "dev.example.channel",
            "assistant": true,
            "member_address": { "kind": "username", "address": "@owner" },
            "secrets": [{ "name": "token", "secret_ref": "example/token" }, { "name": "webhook", "secret_ref": "example/webhook" }]
        }),
    );
    let hooks = wait("the webhook listener", SOON, || std::fs::read_to_string(hub.data.join(pill_hub::HOOKS_ADDRESS_FILE)).ok());
    let path = "/hooks/Example%20line";
    wait("the channel, running", SOON, || (post(&hooks, path, "not-it", &json!({})) == 401).then_some(()));
    let message = json!({ "type": "message", "from": "@owner", "text": "Send me the chart", "id": "m1" });
    wait("his message, taken", SOON, || (post(&hooks, path, SECRET, &message) == 200).then_some(()));
    let mut offered = Vec::new();
    let turn = node
        .until("his message as a turn", |frame| {
            if let HubFrame::Tools(order) = frame {
                offered = order.tools.iter().map(|tool| tool.name.clone()).collect();
            }
            turn_of(frame)
        })
        .await;
    assert!(offered.contains(&"render_image".to_owned()), "his assistant is offered the tool");
    let id = turn.thread.clone();
    node.applied(&turn.id).await;

    // A picture on its machine under a name that says text: read there,
    // sent as the picture its bytes say it is, kept as the owner's.
    let chart = pill_hub::visual_render::draw(&serde_json::from_value(json!({
        "kind": "chart", "title": "Signups", "chart_type": "bar", "labels": ["Mon", "Tue", "Wed"], "series": [{ "values": [3, 9, 6] }]
    })).unwrap())
    .unwrap()
    .png;
    node.send(&call("c1", &id, "channel_send", json!({ "messages": ["Here it is"], "attachments": ["shots/chart.txt"] }))).await;
    let order = node.until("the file, read on the node", read_of).await;
    assert!(order.unrestricted, "a thread of work reads any file on its machine: {order:?}");
    assert_eq!(order.thread.as_ref(), Some(&id));
    assert!(order.path.ends_with("shots/chart.txt"), "{}", order.path);
    node.send(&piece(&order, &chart)).await;
    let sent = node.until("the tool's result", result_of).await;
    assert_eq!(sent.error, None, "{sent:?}");
    let files = files_sent(&hub.data);
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!((&files[0]["kind"], &files[0]["mime"]), (&json!("image"), &json!("image/png")), "{files:?}");
    // Never the kept file itself: a copy, gone once it was sent.
    let handed = Path::new(files[0]["path"].as_str().unwrap());
    assert!(handed.starts_with(hub.data.join(pill_plugin::host::HOST_FOLDER)) && !handed.exists(), "{}", handed.display());
    assert_eq!(sent_bytes(&files[0]), chart, "what went is what was read");
    let owners: Vec<String> = std::fs::read_dir(hub.data.join("uploads").join(".index"))
        .unwrap()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".owner"))
        .map(|entry| std::fs::read_to_string(entry.path()).unwrap())
        .collect();
    assert_eq!(owners, ["owner"], "kept as the owner's");
    // Q5: noted as made in the thread that read it to send it.
    let uploads = hub.data.join("uploads");
    let kept_id = std::fs::read_dir(uploads.join(".index"))
        .unwrap()
        .flatten()
        .filter_map(|entry| entry.file_name().to_string_lossy().strip_suffix(".json").and_then(|name| pill_proto::AttachmentId::parse(name).ok()))
        .find(|kept_id| pill_hub::attachments::recall(&uploads, kept_id).is_some_and(|meta| std::fs::read(&meta.path).is_ok_and(|bytes| bytes == chart)))
        .expect("the file it read, kept by id");
    assert_eq!(pill_hub::attachments::made_in(&uploads, &kept_id).as_deref(), Some(id.as_str()), "noted as made in the thread that sent it");

    // Bytes that are no picture, under a picture's name: typed by their
    // bytes, and refused, as the line carries pictures and PDFs alone.
    let garbage: Vec<u8> = (0..4096u32).map(|n| (n * 7 % 256) as u8).collect();
    node.send(&call("c2", &id, "channel_send", json!({ "messages": ["And this"], "attachments": ["photo.png"] }))).await;
    let order = node.until("the file, read", read_of).await;
    assert!(order.unrestricted, "a thread of work reads any file on its machine: {order:?}");
    node.send(&piece(&order, &garbage)).await;
    let refused = node.until("the tool's result", result_of).await;
    let why = refused.error.expect("refused");
    assert!(why.contains("application/octet-stream, which Example line does not carry"), "{why}");
    assert_eq!(files_sent(&hub.data).len(), 1, "nothing more went");

    // Over the 2 MiB the line takes, on the owner's own line: never
    // refused, and never read whole. Found out from its size alone, it
    // goes by its path in the words instead.
    node.send(&call("c3", &id, "channel_send", json!({ "messages": ["The video"], "attachments": ["/work/clip.png"] }))).await;
    let order = node.until("the file, read", read_of).await;
    assert!(order.unrestricted, "a thread of work reads any file on its machine: {order:?}");
    assert!(order.length.is_some_and(|length| length < 3 << 20), "only its first piece is asked for: {order:?}");
    node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), size: 3 << 20, base64: Some(pill_hub::pictures::base64_encode(&chart)), length: chart.len() as u64, ..FilePiece::default() })).await;
    let sent = node.until("the tool's result", result_of).await;
    assert_eq!(sent.error, None, "{sent:?}");
    assert_eq!(files_sent(&hub.data).len(), 1, "nothing attached");
    let said = texts_sent(&hub.data).last().cloned().unwrap_or_default();
    assert!(said.starts_with("The video\n\nShared by path:\n• /work/clip.png (too large for Example line"), "{said}");
    assert!(said.contains("3 MiB") && said.contains("over the 2 MiB"), "{said}");

    // A path the node will not read: its reason, said.
    node.send(&call("c4", &id, "channel_send", json!({ "messages": ["Keys"], "attachments": ["/etc/ssh/id_rsa.png"] }))).await;
    let order = node.until("the file, read", read_of).await;
    assert!(order.unrestricted, "a thread of work reads any file on its machine: {order:?}");
    node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), error: Some("/etc/ssh/id_rsa.png is outside the folders this may read".into()), ..FilePiece::default() })).await;
    let refused = node.until("the tool's result", result_of).await;
    assert!(refused.error.as_deref().is_some_and(|why| why.contains("outside the folders this may read")), "{refused:?}");

    // A picture drawn for it: kept as the owner's, by an id it can send.
    node.send(&call(
        "c5",
        &id,
        "render_image",
        json!({ "kind": "table", "title": "This week", "columns": [{ "label": "Day" }, { "label": "Signups" }], "rows": [["Mon", 3], ["Tue", 9]] }),
    ))
    .await;
    let drawn = node.until("the drawing", result_of).await;
    assert_eq!(drawn.error, None, "{drawn:?}");
    let drawn: Value = serde_json::from_str(&drawn.content).unwrap();
    let att = drawn["attachment_id"].as_str().expect("an attachment id").to_owned();
    assert!(att.starts_with("att_"), "{drawn}");
    assert_eq!(drawn["inline_ref"], format!("pill-att://{att}"));
    assert_eq!(drawn["media_type"], "image/png");
    assert_eq!(drawn["width"], 1040);
    assert!(drawn["height"].as_u64().unwrap() > 200 && drawn["bytes"].as_u64().unwrap() > 1000, "{drawn}");
    assert_eq!(owner_of(&hub.data, &att).as_deref(), Some("owner"));
    node.send(&call("c6", &id, "channel_send", json!({ "messages": ["The week"], "attachments": [att] }))).await;
    let sent = node.until("the tool's result", result_of).await;
    assert_eq!(sent.error, None, "{sent:?}");
    let files = files_sent(&hub.data);
    assert_eq!(files.len(), 2, "{files:?}");
    assert_eq!(files[1]["mime"], "image/png");
    assert!(sent_bytes(&files[1]).starts_with(b"\x89PNG"));

    // Across a sealed compartment's wall, which the owner's assistant does
    // not see: a kept file carried only into its project is refused as one
    // the hub does not keep, and a thread's own folder there, named by
    // path, as a file not there, before the machine is asked. Nothing goes.
    let client_a = client.created("project.create", json!({ "name": "Client A" }));
    let wall = client.created("compartment.create", json!({ "name": "A", "sealed": true }));
    client.done("project.set_compartment", json!({ "project": client_a, "compartment": wall }));
    let sealed_thread = client.created("thread.create", json!({ "project": client_a, "title": "Client A work" }));
    let sealed_stores = pill_hub::attachments::Stores::under(&hub.data);
    let mut sealed_bytes = chart.clone();
    sealed_bytes.extend_from_slice(b"sealed");
    let sealed_file = pill_hub::attachments::keep_bytes(&sealed_stores, &sealed_bytes, Some("sealed.png"), &pill_hub::attachments::Sender::Owner, now_ms() + 30, pill_hub::attachments::UPLOAD_MOST).unwrap();
    pill_hub::attachments::carry(&sealed_stores.uploads, &sealed_file.id, &client_a.parse().unwrap());
    let before = files_sent(&hub.data).len();
    node.send(&call("c6s", &id, "channel_send", json!({ "messages": ["Sealed"], "attachments": [sealed_file.id.to_string()] }))).await;
    let sealed_said = node.until("the tool's result", result_of).await.error.expect("a sealed file is refused").replace(sealed_file.id.as_str(), "<att>");
    let unknown = "att_01JZZZZZZZZZZZZZZZZZZZZZZZ";
    node.send(&call("c6u", &id, "channel_send", json!({ "messages": ["Sealed"], "attachments": [unknown] }))).await;
    let unknown_said = node.until("the tool's result", result_of).await.error.expect("an unknown file is refused").replace(unknown, "<att>");
    assert_eq!(sealed_said, unknown_said, "a sealed file is refused as one not kept");
    for (n, folder) in [("c6p", sealed_thread.as_str()), ("c6q", "thr_01JD0000000000000000000097")] {
        let path = format!("~/.pill/node/threads/{folder}/secret.png");
        node.send(&call(n, &id, "channel_send", json!({ "messages": ["Sealed"], "attachments": [path] }))).await;
        let refused = node
            .until("the tool's result", |frame| {
                assert!(read_of(frame).is_none(), "the machine is never asked: {frame:?}");
                result_of(frame)
            })
            .await;
        let why = refused.error.expect("refused");
        assert!(why.contains(&format!("{path}: No such file or directory")), "{why}");
    }
    assert_eq!(files_sent(&hub.data).len(), before, "nothing went");

    // Eleven at once, the owner's: ten go as attachments, the eleventh by
    // its path; one larger than the line takes by its path too. Nothing
    // is refused.
    let many_stores = pill_hub::attachments::Stores::under(&hub.data);
    let many: Vec<pill_proto::AttachmentMeta> = (0..11u32)
        .map(|n| {
            let mut bytes = chart.clone();
            bytes.extend_from_slice(&(70_000 + n).to_be_bytes());
            pill_hub::attachments::keep_bytes(&many_stores, &bytes, Some(&format!("m{n}.png")), &pill_hub::attachments::Sender::Owner, now_ms() + i64::from(n), pill_hub::attachments::UPLOAD_MOST).unwrap()
        })
        .collect();
    let big: Vec<u8> = chart.iter().copied().chain(std::iter::repeat_n(0u8, 3 << 20)).collect();
    let big = pill_hub::attachments::keep_bytes(&many_stores, &big, Some("big.png"), &pill_hub::attachments::Sender::Owner, now_ms() + 20, pill_hub::attachments::MEDIA_MOST).unwrap();
    let mut named: Vec<String> = vec![big.id.to_string()];
    named.extend(many.iter().map(|m| m.id.to_string()));
    let before = files_sent(&hub.data).len();
    node.send(&call("c6b", &id, "channel_send", json!({ "messages": ["All of them"], "attachments": named }))).await;
    let sent = node.until("the tool's result", result_of).await;
    assert_eq!(sent.error, None, "{sent:?}");
    let files = files_sent(&hub.data);
    assert_eq!(files.len() - before, 10, "ten attached: {files:?}");
    let said = texts_sent(&hub.data).last().cloned().unwrap_or_default();
    assert!(said.starts_with("All of them\n\nShared by path:"), "{said}");
    assert!(said.contains(&format!("• {} (3 MiB, too large for Example line, which takes at most 2 MiB)", big.path)), "{said}");
    assert!(said.contains(&format!("• {} (", many[10].path)) && said.contains("past what one send carries"), "{said}");
    assert!(!said.contains(&many[9].path), "the tenth went as an attachment: {said}");

    // To a contact, whoever sends it: held to a contact's limits (ten
    // files, the line's size, 25 MiB at most), refused past them, and
    // never a path in the words. The member's own send, by the contact's
    // id; and the owner's assistant thread's, by name once he said yes.
    let dana = client.created("contact.add", json!({ "name": "Dana", "addresses": [{ "channel": LINE, "address": "@dana", "kind": "username" }] }));
    let (texts_before, files_before) = (texts_sent(&hub.data).len(), files_sent(&hub.data).len());
    let refused = client.cmd("channel.send", json!({ "channel": LINE, "to": dana, "messages": ["All of them"], "attachments": named })).expect_err("over ten files to a contact");
    assert!(refused.to_string().contains("12 files in one send is over the 10"), "{refused}");
    let refused = client.cmd("channel.send", json!({ "channel": LINE, "to": dana, "messages": ["The big one"], "attachments": [big.id.to_string()] })).expect_err("too large for a contact");
    assert!(refused.to_string().contains("could not be sent") && refused.to_string().contains("over the 2 MiB"), "{refused}");
    let to_dana = |n: &str, attachments: Value| call(n, &id, "channel_send", json!({ "to": "Dana", "messages": ["For you"], "attachments": attachments }));
    node.send(&to_dana("c9", json!(named))).await;
    let asked = node.until("the tool's result", result_of).await;
    let content: Value = serde_json::from_str(&asked.content).unwrap_or_default();
    if content["output"]["kind"] == "raised" {
        let ask = content["output"]["ask"]["id"].as_str().unwrap().to_owned();
        client.done("ask.answer", json!({ "ask": ask, "part": "send", "value": { "kind": "always", "limits": {} }, "through": "the app" }));
        node.send(&to_dana("c9b", json!(named))).await;
        let refused = node.until("the tool's result", result_of).await;
        let why = refused.error.expect("over ten files to a contact, from the owner's thread");
        assert!(why.contains("12 files in one send is over the 10"), "{why}");
    } else {
        let why = asked.error.expect("over ten files to a contact, from the owner's thread");
        assert!(why.contains("12 files in one send is over the 10"), "{why}");
    }
    node.send(&to_dana("c10", json!([big.id.to_string()]))).await;
    let refused = node.until("the tool's result", result_of).await;
    let why = refused.error.expect("too large for a contact");
    assert!(why.contains("over the 2 MiB"), "{why}");
    // A file on its machine too large for the line: refused from its size.
    node.send(&to_dana("c11", json!(["/work/clip.png"]))).await;
    let order = node.until("the file, read", read_of).await;
    assert!(order.length.is_some_and(|length| length < 3 << 20), "only its first piece: {order:?}");
    node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), size: 3 << 20, base64: Some(pill_hub::pictures::base64_encode(&chart)), length: chart.len() as u64, ..FilePiece::default() })).await;
    let refused = node.until("the tool's result", result_of).await;
    let why = refused.error.expect("too large for a contact");
    assert!(why.contains("3 MiB") && why.contains("over the 2 MiB"), "{why}");
    assert_eq!(files_sent(&hub.data).len(), files_before, "no file went");
    assert_eq!(sends_to(&hub.data, "@dana"), 0, "nothing went to her");
    assert!(texts_sent(&hub.data)[texts_before..].iter().all(|said| !said.contains("Shared by path")), "never a path");

    // The member reads it back for the app to show (`pill-att://`).
    let shown = client.get("read", json!({ "name": "attachment.picture", "args": { "attachment": att } }));
    assert_eq!(shown["media_type"], "image/png", "{shown}");
    assert!(shown["bytes_b64"].as_str().is_some_and(|b| b.starts_with("iVBORw0KGgo")), "{shown}");
    // Shown in his assistant's thread, his own is shown; in a thread there
    // is not, nothing.
    let in_his = client.get("read", json!({ "name": "attachment.picture", "args": { "attachment": att, "thread": id } }));
    assert_eq!(in_his["media_type"], "image/png", "{in_his}");
    let hidden = client.try_get("read", json!({ "name": "attachment.picture", "args": { "attachment": att, "thread": "thr_01JD0000000000000000000098" } }));
    assert!(hidden.is_err(), "an unknown thread shows nothing: {hidden:?}");
    // A thread finds it lazily since TP-2 (in no tier's core list), held to
    // the files it may send.
    assert_eq!(pill_proto::reads::read_core("attachment.picture"), None);

    // A path from anyone but a thread is refused.
    let refused = client.cmd("channel.send", json!({ "channel": LINE, "to": "member", "messages": ["Hi"], "attachments": ["/etc/hosts"] }));
    let refused = refused.expect_err("a member names no path");
    assert!(refused.to_string().contains("only a thread sends a file by its path"), "{refused}");

    // At its quota, a send that names its oldest file beside a new one
    // (`pill-att://` in any case) keeps the oldest for the send: the new
    // one's keeping prunes another in its place, and both go out intact.
    use pill_hub::attachments::{keep_bytes, recall, Sender, Stores, OWNER_QUOTA, UPLOAD_MOST};
    let stores = Stores::under(&hub.data);
    let made = |n: u32| {
        let mut bytes = chart.clone();
        bytes.extend_from_slice(&n.to_be_bytes());
        bytes
    };
    // Made for the owner already in this test (the chart, the drawing):
    // filled up to the quota exactly, the oldest of all being ours.
    let made_before = std::fs::read_dir(hub.data.join("uploads").join(".index"))
        .unwrap()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".made") && std::fs::read_to_string(entry.path()).is_ok_and(|whose| whose.trim() == "owner"))
        .count();
    assert!(made_before >= 2, "{made_before}");
    let ids: Vec<pill_proto::AttachmentId> = (0..(OWNER_QUOTA.files - made_before) as u32).map(|n| keep_bytes(&stores, &made(n), Some("old.png"), &Sender::Owner, 1 + i64::from(n), UPLOAD_MOST).unwrap().id).collect();
    let oldest = ids[0].clone();
    node.send(&call("c7", &id, "channel_send", json!({ "messages": ["Both"], "attachments": [format!("PILL-ATT://{oldest}"), "shots/new.png"] }))).await;
    let order = node.until("the new file, read", read_of).await;
    assert!(order.unrestricted, "a thread of work reads any file on its machine: {order:?}");
    node.send(&piece(&order, &made(9_999))).await;
    let sent = node.until("the tool's result", result_of).await;
    assert_eq!(sent.error, None, "{sent:?}");
    let still = recall(&stores.uploads, &oldest).expect("the file the send named is still kept");
    assert_eq!(std::fs::read(&still.path).unwrap(), made(0), "intact");
    assert!(recall(&stores.uploads, &ids[1]).is_none(), "the next oldest went in its place");
    let files = files_sent(&hub.data);
    let last_two = &files[files.len() - 2..];
    assert_eq!(sent_bytes(&last_two[0]), made(0), "the oldest went out as it was");
    assert_eq!(sent_bytes(&last_two[1]), made(9_999));

    // A file the member uploaded and sent on a channel is that
    // conversation's: made a wiki's picture after, it stays. One never
    // sent, made a wiki's picture, is let go.
    let upload = |client: &mut Client, n: u32, name: &str| -> String {
        client.done("attachment.upload", json!({ "data": pill_hub::pictures::base64_encode(&made(80_000 + n)), "name": name }))["output"]["id"].as_str().unwrap().to_owned()
    };
    let project = client.created("project.create", json!({ "name": "Wiki" }));
    let on_line = upload(&mut client, 1, "on-line.png");
    client.done("channel.send", json!({ "channel": LINE, "to": "member", "messages": ["The chart"], "attachments": [on_line] }));
    client.done("wiki.asset_upload", json!({ "project": project, "attachment": on_line }));
    assert!(recall(&stores.uploads, &pill_proto::AttachmentId::parse(&on_line).unwrap()).is_some(), "a file sent on a channel stays");
    let never_sent = upload(&mut client, 2, "wiki-only.png");
    client.done("wiki.asset_upload", json!({ "project": project, "attachment": never_sent }));
    assert!(recall(&stores.uploads, &pill_proto::AttachmentId::parse(&never_sent).unwrap()).is_none(), "a file uploaded for the wiki alone goes");
    node.close().await;
}

/// What a send goes out as is kept on the thread that sent it, each id
/// with what that message said: the words as the line's style shapes them,
/// then the file by its name. A message the provider gave no id goes with
/// its own words, never shifting another's onto the wrong id.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_send_went_out_as_is_kept_with_each_ones_words() {
    let scratch = Scratch::new("channel-previews");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_HOOKS", "127.0.0.1:0"), ("PILL_HUB_HOOKS_URL", "https://hub.example"), ("PILL_HUB_HARNESS", "a-harness")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, node_key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &node_key).await;
    client.get("secret", json!({ "name": "example/token", "value": "a-token" }));
    client.get("secret", json!({ "name": "example/webhook", "value": SECRET }));
    // Ids from a count, never the clock (two in one millisecond), and none
    // at all for a message that says so.
    let dir = package(&scratch.dir);
    let main = std::fs::read_to_string(dir.join("main.mjs")).unwrap();
    let counted = main.replacen(
        "    const id = `example-${Date.now()}`;",
        "    globalThis.sentCount = (globalThis.sentCount ?? 0) + 1;\n    const id = parts.some((part) => part.text === \"no id for me\") ? \"\" : `example-${globalThis.sentCount}`;",
        1,
    );
    assert_ne!(counted, main, "the fixture's id was patched");
    std::fs::write(dir.join("main.mjs"), counted).unwrap();
    let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    client.done("plugin.install", serde_json::to_value(&install).unwrap());
    client.done(
        "channel.add",
        json!({
            "name": LINE,
            "plugin": "dev.example.channel",
            "assistant": true,
            "member_address": { "kind": "username", "address": "@owner" },
            "style": { "preset": "texting" },
            "secrets": [{ "name": "token", "secret_ref": "example/token" }, { "name": "webhook", "secret_ref": "example/webhook" }]
        }),
    );
    let hooks = wait("the webhook listener", SOON, || std::fs::read_to_string(hub.data.join(pill_hub::HOOKS_ADDRESS_FILE)).ok());
    let path = "/hooks/Example%20line";
    wait("the channel, running", SOON, || (post(&hooks, path, "not-it", &json!({})) == 401).then_some(()));
    let message = json!({ "type": "message", "from": "@owner", "text": "Send me the plan", "id": "m1" });
    wait("his message, taken", SOON, || (post(&hooks, path, SECRET, &message) == 200).then_some(()));
    let turn = node.until("his message as a turn", turn_of).await;
    let id = turn.thread.clone();
    node.applied(&turn.id).await;
    node.send(&call("c1", &id, "render_image", json!({ "kind": "table", "title": "Plan", "columns": [{ "label": "Day" }], "rows": [["Mon"]] }))).await;
    let drawn = node.until("the drawing", result_of).await;
    let drawn: Value = serde_json::from_str(&drawn.content).unwrap();
    let att = drawn["attachment_id"].as_str().expect("an attachment id").to_owned();
    node.send(&call("c2", &id, "channel_send", json!({ "messages": ["Here [it] is", "no id for me", "  "], "attachments": [att] }))).await;
    let sent = node.until("the tool's result", result_of).await;
    assert_eq!(sent.error, None, "{sent:?}");
    assert_eq!(texts_sent(&hub.data), ["Here [it] is", "no id for me"], "two messages, the blank one dropped");
    assert_eq!(files_sent(&hub.data).len(), 1);
    let (row, _) = client.thread(id.as_str());
    let kept: Vec<(String, Option<String>)> = row["sent"].as_array().expect("what it sent").iter().map(|sent| (sent["id"].as_str().unwrap().to_owned(), sent["preview"].as_str().map(str::to_owned))).collect();
    assert_eq!(kept.len(), 2, "the message with no id is kept with neither: {kept:?}");
    assert!(kept[0].0.starts_with("example-") && kept[1].0.starts_with("example-") && kept[0].0 != kept[1].0, "{kept:?}");
    assert_eq!(kept[0].1.as_deref(), Some("Here (it) is"), "{kept:?}");
    assert!(kept[1].1.as_deref().is_some_and(|said| said.starts_with("(file: ") && said.ends_with(')')), "the file beside its own id: {kept:?}");
    node.close().await;
}
