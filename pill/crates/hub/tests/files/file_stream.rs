//! A file's raw bytes over HTTP, end to end through a hub: the member's app
//! asks for a short-lived ticket (`files.stream_ticket`) and reads
//! `GET /files/stream/<ticket>` on the clients' address, whole or by
//! `Range`; a kept file under the same rules as `attachment.file`, and a
//! file named by a thread's path read in pieces through the hub's own file
//! reads. Only the member gets a ticket. A file of a thread with no machine
//! of its own is looked for on every connected machine once, and read from
//! the one that had it from then on.
//!
//! Run with `cargo test -p pill-hub --test files file_stream::`.

use crate::common;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{connect_thread, demo_seats, Client, Scratch, StandIn};
use pill_hub::attachments::{keep_bytes, keep_upload, remember, Sender, Stores};
use pill_proto::wire::{FilePiece, HubFrame, NodeFrame, ReadFile};
use pill_proto::{IdGen, NodeId};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;

/// A hub of its own, listening for clients, and its member.
async fn a_hub(name: &str) -> (Scratch, pill_hub::Hub, Client, SocketAddr) {
    let (scratch, hub, member) = a_hub_listening(name, true).await;
    let address = hub.clients.as_ref().expect("listening for clients").address();
    (scratch, hub, member, address)
}

/// A hub of its own, listening for clients or not, and its member.
async fn a_hub_listening(name: &str, listening: bool) -> (Scratch, pill_hub::Hub, Client) {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(pill_hub::ManualClock::at(T0));
    let mut config = pill_hub::Config::at(&data);
    config.tick_ms = 50;
    config.clients = listening.then(|| "127.0.0.1:0".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    (scratch, hub, member)
}

/// What the clients' address answers `request`: its head (lower case) and
/// its body's bytes.
fn http(address: SocketAddr, request: &str) -> (String, Vec<u8>) {
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5)).expect("the clients' address");
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut all = Vec::new();
    let _ = stream.read_to_end(&mut all);
    let end = all.windows(4).position(|w| w == b"\r\n\r\n").expect("a head");
    (String::from_utf8_lossy(&all[..end]).to_ascii_lowercase(), all[end + 4..].to_vec())
}

fn request(method: &str, path: &str, extra: &str) -> String {
    format!("{method} {path} HTTP/1.1\r\nhost: hub\r\norigin: https://app.pill.link\r\n{extra}connection: close\r\n\r\n")
}

fn has(head: &str, line: &str) -> bool {
    head.split("\r\n").any(|l| l == line)
}

fn ticket(member: &mut Client, args: Value) -> Result<Value, String> {
    member.try_get("read", json!({ "name": "files.stream_ticket", "args": args })).map_err(|refused| refused.to_string())
}

fn bytes(n: usize) -> Vec<u8> {
    b"%PDF-1.4\n".iter().copied().chain((0..n).map(|i| (i * 13 % 251) as u8)).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kept_file_streams_whole_and_by_range_with_a_ticket_only_the_member_gets() {
    let (_scratch, hub, mut member, address) = a_hub("file-stream-kept").await;
    let stores = Stores::under(&hub.config.data);
    let body = bytes(2_500_000);
    let doc = keep_upload(&stores, &body, Some("q3 plan.pdf"), None, T0).unwrap();

    let minted = ticket(&mut member, json!({ "target": { "kind": "attachment", "attachment": doc.id } })).expect("a ticket");
    let id = minted["ticket"].as_str().unwrap().to_owned();
    assert!(id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()), "{minted}");
    assert_eq!(minted["url_path"], format!("/files/stream/{id}"));
    assert_eq!((minted["size"].as_u64(), minted["media_type"].as_str(), minted["name"].as_str()), (Some(body.len() as u64), Some("application/pdf"), Some("q3 plan.pdf")), "{minted}");
    assert_eq!(minted["expires_at"].as_i64(), Some(T0 + 120_000), "{minted}");
    let path = minted["url_path"].as_str().unwrap().to_owned();

    // Whole.
    let (head, got) = http(address, &request("GET", &path, ""));
    assert!(head.starts_with("http/1.1 200 "), "{head}");
    assert!(has(&head, &format!("content-length: {}", body.len())) && has(&head, "accept-ranges: bytes") && has(&head, "content-type: application/pdf"), "{head}");
    assert!(has(&head, "content-disposition: inline; filename=\"q3 plan.pdf\"; filename*=utf-8''q3%20plan.pdf"), "{head}");
    for line in ["cache-control: private, no-store", "x-content-type-options: nosniff", "referrer-policy: no-referrer", "content-security-policy: default-src 'none'; sandbox; frame-ancestors 'self'", "access-control-allow-origin: *"] {
        assert!(has(&head, line), "{line}: {head}");
    }
    assert!(!head.contains("access-control-allow-credentials") && !head.contains("set-cookie"), "{head}");
    assert!(got == body, "byte for byte");

    // HEAD, and ranges.
    let (head, got) = http(address, &request("HEAD", &path, ""));
    assert!(head.starts_with("http/1.1 200 ") && has(&head, &format!("content-length: {}", body.len())) && got.is_empty(), "{head}");
    let size = body.len();
    for (range, start, end) in [("bytes=0-99", 0, 99), ("bytes=100-", 100, size - 1), ("bytes=-50", size - 50, size - 1), ("bytes=1048570-1048600", 1_048_570, 1_048_600)] {
        let (head, got) = http(address, &request("GET", &path, &format!("range: {range}\r\n")));
        assert!(head.starts_with("http/1.1 206 ") && has(&head, &format!("content-range: bytes {start}-{end}/{size}")), "{range}: {head}");
        assert!(got == body[start..=end], "{range}");
    }
    let (head, _) = http(address, &request("GET", &path, &format!("range: bytes={size}-\r\n")));
    assert!(head.starts_with("http/1.1 416 ") && has(&head, &format!("content-range: bytes */{size}")), "{head}");

    // A preflight, a made-up ticket, another method.
    let (head, _) = http(address, &request("OPTIONS", &path, "access-control-request-method: GET\r\naccess-control-request-headers: range\r\n"));
    assert!(head.starts_with("http/1.1 204 ") && has(&head, "access-control-allow-headers: range, if-range, if-none-match, if-match") && has(&head, "access-control-allow-methods: get, head, options"), "{head}");
    let (head, _) = http(address, &request("GET", &format!("/files/stream/{}", "0".repeat(64)), ""));
    assert!(head.starts_with("http/1.1 404 ") && has(&head, "cache-control: private, no-store") && has(&head, "access-control-allow-origin: *"), "{head}");
    let (head, _) = http(address, &request("POST", &path, ""));
    assert!(head.starts_with("http/1.1 405 "), "{head}");

    // A page that could run script: always saved, never shown.
    let page = keep_upload(&stores, b"<!doctype html><html><script>alert(1)</script></html>", Some("x.html"), None, T0).unwrap();
    let minted = ticket(&mut member, json!({ "target": { "kind": "attachment", "attachment": page.id }, "disposition": "inline" })).expect("a ticket");
    let (head, _) = http(address, &request("GET", minted["url_path"].as_str().unwrap(), ""));
    assert!(head.starts_with("http/1.1 200 ") && head.contains("\r\ncontent-disposition: attachment; filename=\"x.html\""), "{head}");
    assert!(has(&head, "content-security-policy: default-src 'none'; sandbox; frame-ancestors 'self'") && has(&head, "x-content-type-options: nosniff"), "{head}");
    assert!(has(&head, "content-type: application/octet-stream"), "{head}");

    // Script, by its name: sent opaque with `nosniff`, so a `<script src>`
    // on the hub's own origin never runs it.
    for name in ["x.js", "x.mjs", "x.cjs", "x.svg", "x.xml", "x.htm", "x.xhtml"] {
        let script = keep_upload(&stores, format!("/* {name} */ alert(document.domain)").as_bytes(), Some(name), None, T0).unwrap();
        let minted = ticket(&mut member, json!({ "target": { "kind": "attachment", "attachment": script.id }, "disposition": "inline" })).expect("a ticket");
        for method in ["GET", "HEAD"] {
            let (head, _) = http(address, &request(method, minted["url_path"].as_str().unwrap(), ""));
            assert!(head.starts_with("http/1.1 200 ") && has(&head, "content-type: application/octet-stream") && has(&head, "x-content-type-options: nosniff"), "{name} {method}: {head}");
            assert!(head.contains(&format!("\r\ncontent-disposition: attachment; filename=\"{name}\"")), "{name} {method}: {head}");
        }
    }

    // Only the member: a thread of work is refused a ticket.
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Looks at files", "harness": "a-harness" }));
    let mut agent = connect_thread(&hub, &thread.parse().unwrap(), T0);
    let refused = ticket(&mut agent, json!({ "target": { "kind": "attachment", "attachment": doc.id } }));
    assert!(refused.as_ref().is_err_and(|why| !why.contains("/files/stream/")), "{refused:?}");

    // In a thread, only what that thread may send; an unknown thread or
    // file is the same words, so none says another's exists; a file kept on
    // another machine, said so.
    let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00".to_vec();
    let owners = keep_bytes(&stores, &png, Some("mine.png"), &Sender::Owner, T0, 25 << 20).unwrap();
    let danas = keep_bytes(&stores, &png, Some("danas.png"), &Sender::Contact("ctc_dana".into()), T0, 25 << 20).unwrap();
    ticket(&mut member, json!({ "target": { "kind": "attachment", "attachment": owners.id, "thread": thread } })).expect("the owner's, in a thread of work");
    ticket(&mut member, json!({ "target": { "kind": "attachment", "attachment": danas.id } })).expect("the member, with no thread, sees any");
    for args in [
        json!({ "target": { "kind": "attachment", "attachment": danas.id, "thread": thread } }),
        json!({ "target": { "kind": "attachment", "attachment": owners.id, "thread": "thr_01JD0000000000000000000099" } }),
        json!({ "target": { "kind": "attachment", "attachment": "att_01JD0000000000000000000099" } }),
    ] {
        let refused = ticket(&mut member, args.clone());
        assert!(refused.as_ref().is_err_and(|why| why.contains("no file is kept under that id")), "{args}: {refused:?}");
    }
    let mut away = keep_upload(&stores, b"elsewhere", Some("away.txt"), None, T0).unwrap();
    away.runs_at = Some(pill_proto::RunsAt::Node("nod_01JD0000000000000000000099".parse().unwrap()));
    remember(&stores.uploads, &away).unwrap();
    let refused = ticket(&mut member, json!({ "target": { "kind": "attachment", "attachment": away.id } }));
    assert!(refused.as_ref().is_err_and(|why| why.contains("kept on another machine")), "{refused:?}");

    // A file named by a thread's path, read through the hub's own file
    // reads in pieces of 1 MiB: the same bytes, across the pieces' edges.
    let minted = ticket(&mut member, json!({ "target": { "kind": "node", "thread": thread, "path": doc.path } })).expect("a ticket for a thread's file");
    assert_eq!((minted["size"].as_u64(), minted["media_type"].as_str(), minted["name"].as_str()), (Some(size as u64), Some("application/pdf"), Some("q3 plan.pdf")), "{minted}");
    let path = minted["url_path"].as_str().unwrap().to_owned();
    let (head, got) = http(address, &request("GET", &path, ""));
    assert!(head.starts_with("http/1.1 200 ") && has(&head, &format!("content-length: {size}")), "{head}");
    assert!(got == body, "byte for byte through the file reads");
    let (start, end) = ((1 << 20) - 5, (2 << 20) + 5);
    let (head, got) = http(address, &request("GET", &path, &format!("range: bytes={start}-{end}\r\n")));
    assert!(head.starts_with("http/1.1 206 ") && has(&head, &format!("content-range: bytes {start}-{end}/{size}")), "{head}");
    assert!(got == body[start..=end], "a range across two pieces");

    // A file on a machine, with none connected: no ticket.
    let refused = ticket(&mut member, json!({ "target": { "kind": "node", "path": "/tmp/clip.mp4" } }));
    assert!(refused.is_err(), "{refused:?}");
}

/// How a stand-in machine answers a read of a file it has.
const SERVES: u8 = 0;
/// Every read fails.
const FAILS: u8 = 1;
/// The first piece is read; every later one fails.
const FAILS_LATER: u8 = 2;

/// A machine that answers reads of the files it holds (a `.txt` one as
/// text cut at a character's edge, as a node cuts it, else base64), and
/// says any other is not there. Every order it got is kept.
fn serve_files(mut node: StandIn, files: HashMap<String, Vec<u8>>, mode: Arc<AtomicU8>) -> (Arc<Mutex<Vec<ReadFile>>>, tokio::task::JoinHandle<()>) {
    let orders = Arc::new(Mutex::new(Vec::new()));
    let kept = orders.clone();
    let task = tokio::spawn(async move {
        loop {
            let frame = match node.next(Duration::from_secs(120)).await {
                Ok(frame) => frame,
                Err(_) => return,
            };
            let order = match frame {
                HubFrame::ReadFile(order) => order,
                HubFrame::CreateThread(create) => {
                    node.applied(&create.id).await;
                    continue;
                }
                HubFrame::Settings(settings) => {
                    node.applied(&settings.id).await;
                    continue;
                }
                HubFrame::Tools(tools) => {
                    node.applied(&tools.id).await;
                    continue;
                }
                _ => continue,
            };
            kept.lock().unwrap().push(order.clone());
            let mut piece = FilePiece { id: order.id.clone(), path: order.path.clone(), offset: order.offset, ..FilePiece::default() };
            let failing = match mode.load(Ordering::SeqCst) {
                FAILS => true,
                FAILS_LATER => order.offset > 0,
                _ => false,
            };
            match files.get(&order.path) {
                Some(_) if failing => piece.error = Some("the disk went away".into()),
                Some(file) => {
                    let from = (order.offset as usize).min(file.len());
                    let to = (order.offset + order.length.unwrap_or(256 << 10)).min(file.len() as u64) as usize;
                    let slice = &file[from..to];
                    let text_up_to = match std::str::from_utf8(slice) {
                        Ok(text) => text.len(),
                        Err(err) => err.valid_up_to(),
                    };
                    piece.size = file.len() as u64;
                    if order.path.ends_with(".txt") && text_up_to > 0 {
                        piece.text = Some(String::from_utf8(slice[..text_up_to].to_vec()).unwrap());
                        piece.length = text_up_to as u64;
                    } else {
                        piece.base64 = Some(pill_hub::pictures::base64_encode(slice));
                        piece.length = slice.len() as u64;
                    }
                }
                None => piece.error = Some("no such file".into()),
            }
            node.send(&NodeFrame::FilePiece(piece)).await;
        }
    });
    (orders, task)
}

/// Waits a moment for a machine to have been asked `n` times in all: the
/// other machine may answer a look first.
async fn seen(orders: &Mutex<Vec<ReadFile>>, n: usize) {
    for _ in 0..100 {
        if orders.lock().unwrap().len() >= n {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
}

/// A ticket asked for off the runtime: the machines answer meanwhile.
async fn ticket_later(member: Client, args: Value) -> (Client, Result<Value, String>) {
    tokio::task::spawn_blocking(move || {
        let mut member = member;
        let got = ticket(&mut member, args);
        (member, got)
    })
    .await
    .unwrap()
}

/// What the clients' address answers, asked off the runtime.
async fn http_later(address: SocketAddr, request: String) -> (String, Vec<u8>) {
    tokio::task::spawn_blocking(move || http(address, &request)).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_file_with_no_machine_of_its_own_is_found_once_then_read_from_the_machine_that_had_it() {
    let (_scratch, hub, mut member, address) = a_hub("file-stream-nodes").await;
    // A thread made before any machine is there: it has none of its own.
    let project = member.created("project.create", json!({ "name": "Film" }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Cut the trailer" }));

    let clip = bytes(2_500_000);
    let line = "Notes — é 日本語 🎬 the cut, take 3.\n";
    let notes: Vec<u8> = line.repeat((2_200_000 / line.len()) + 1).into_bytes();
    let (clip_path, notes_path, gone_path) = ("/srv/media/clip.mp4", "/srv/media/notes.txt", "/srv/media/gone.mov");
    let mut ids = IdGen::new();
    let (a, b): (NodeId, NodeId) = (ids.id(T0), ids.id(T0));
    let (key_a, key_b) = ("the-key-of-suite-a", "the-key-of-suite-b");
    member.done("node.pair", json!({ "id": a, "name": "suite-a", "public_key": pill_hub::keys::digest(key_a) }));
    member.done("node.pair", json!({ "id": b, "name": "suite-b", "public_key": pill_hub::keys::digest(key_b) }));
    let nodes = format!("ws://{}", hub.node_address());
    let (node_a, _) = StandIn::welcomed(&nodes, a.as_str(), key_a).await;
    let (node_b, _) = StandIn::welcomed(&nodes, b.as_str(), key_b).await;
    let b_mode = Arc::new(AtomicU8::new(SERVES));
    let (a_orders, a_task) = serve_files(node_a, HashMap::new(), Arc::new(AtomicU8::new(SERVES)));
    let held = HashMap::from([(clip_path.to_owned(), clip.clone()), (notes_path.to_owned(), notes.clone()), (gone_path.to_owned(), clip.clone())]);
    let (b_orders, b_task) = serve_files(node_b, held, b_mode.clone());

    // Both machines counted connected: a file neither has is looked for on
    // both, and each says so.
    let mut waited = 0;
    loop {
        let (back, got) = ticket_later(member, json!({ "target": { "kind": "node", "thread": thread, "path": "/srv/media/nowhere.bin" } })).await;
        member = back;
        let why = got.expect_err("on neither machine");
        if why.contains("none of the connected machines") && why.contains("suite-a: no such file") && why.contains("suite-b: no such file") {
            break;
        }
        waited += 1;
        assert!(waited < 100, "both machines never counted connected: {why}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let looked = a_orders.lock().unwrap().len();
    b_orders.lock().unwrap().clear();

    // A ticket: its first byte looked for on every machine; suite-b has it,
    // so its size is the whole file's, as suite-b said.
    let (back, minted) = ticket_later(member, json!({ "target": { "kind": "node", "thread": thread, "path": clip_path } })).await;
    member = back;
    let minted = minted.expect("a ticket for a thread's file on suite-b");
    assert_eq!((minted["size"].as_u64(), minted["media_type"].as_str(), minted["name"].as_str()), (Some(clip.len() as u64), Some("video/mp4"), Some("clip.mp4")), "{minted}");
    seen(&a_orders, looked + 1).await;
    {
        let a_saw = a_orders.lock().unwrap();
        assert_eq!(a_saw.len(), looked + 1, "suite-a asked once, for the first byte");
        let probe = a_saw.last().unwrap();
        assert_eq!((probe.path.as_str(), probe.offset, probe.length), (clip_path, 0, Some(1)), "{probe:?}");
        assert!(probe.unrestricted, "a member's own read");
    }
    let clip_url = minted["url_path"].as_str().unwrap().to_owned();

    // Whole, and across a 1 MiB edge: every later piece from suite-b alone,
    // none over 1 MiB, base64 decoded byte for byte.
    let (head, got) = http_later(address, request("GET", &clip_url, "")).await;
    assert!(head.starts_with("http/1.1 200 ") && has(&head, &format!("content-length: {}", clip.len())) && has(&head, "content-type: video/mp4"), "{head}");
    assert!(got == clip, "byte for byte from suite-b");
    let size = clip.len();
    for (start, end) in [((1 << 20) - 7, (1 << 20) + 7), ((2 << 20) - 1, size - 1), (0, 0)] {
        let (head, got) = http_later(address, request("GET", &clip_url, &format!("range: bytes={start}-{end}\r\n"))).await;
        assert!(head.starts_with("http/1.1 206 ") && has(&head, &format!("content-range: bytes {start}-{end}/{size}")), "{start}-{end}: {head}");
        assert!(got == clip[start..=end], "{start}-{end}");
    }
    assert_eq!(a_orders.lock().unwrap().len(), looked + 1, "suite-a is never asked again");
    {
        let b_saw = b_orders.lock().unwrap();
        assert!(b_saw.iter().all(|order| order.path == clip_path && order.length.is_some_and(|length| length <= 1 << 20)), "{:?}", b_saw.iter().map(|o| (o.offset, o.length)).collect::<Vec<_>>());
        let whole: Vec<u64> = b_saw.iter().skip(1).take(3).map(|order| order.offset).collect();
        assert_eq!(whole, [0, 1 << 20, 2 << 20], "the whole file in 1 MiB pieces");
    }

    // Text pieces, cut at a character's edge, and a range that starts
    // inside a character (sent as base64): the same bytes.
    let (back, minted) = ticket_later(member, json!({ "target": { "kind": "node", "thread": thread, "path": notes_path }, "disposition": "attachment" })).await;
    member = back;
    let minted = minted.expect("a ticket for the notes");
    assert_eq!((minted["size"].as_u64(), minted["media_type"].as_str()), (Some(notes.len() as u64), Some("text/plain; charset=utf-8")), "{minted}");
    let notes_url = minted["url_path"].as_str().unwrap().to_owned();
    let (head, got) = http_later(address, request("GET", &notes_url, "")).await;
    assert!(head.starts_with("http/1.1 200 ") && head.contains("\r\ncontent-disposition: attachment; filename=\"notes.txt\""), "{head}");
    assert!(got == notes, "text pieces byte for byte across 1 MiB edges");
    let inside = ((1 << 20)..).find(|&i| notes[i] & 0xc0 == 0x80).unwrap();
    let (head, got) = http_later(address, request("GET", &notes_url, &format!("range: bytes={inside}-{}\r\n", inside + 99))).await;
    assert!(head.starts_with("http/1.1 206 ") && got == notes[inside..inside + 100], "{head}");
    assert!(b_orders.lock().unwrap().iter().any(|order| order.path == notes_path && order.offset > 0), "read from suite-b");
    seen(&a_orders, looked + 2).await;
    assert_eq!(a_orders.lock().unwrap().len(), looked + 2, "suite-a asked only for the notes' first byte");

    // suite-b fails: on the first piece, a 502 before anything is said; on
    // a later one, the answer is cut short, never padded or hung.
    let (back, minted) = ticket_later(member, json!({ "target": { "kind": "node", "thread": thread, "path": gone_path } })).await;
    drop(back);
    let gone_url = minted.expect("a ticket while suite-b still reads it")["url_path"].as_str().unwrap().to_owned();
    b_mode.store(FAILS, Ordering::SeqCst);
    let (head, got) = http_later(address, request("GET", &gone_url, "")).await;
    assert!(head.starts_with("http/1.1 502 ") && has(&head, "cache-control: private, no-store") && got.is_empty(), "{head}");
    b_mode.store(FAILS_LATER, Ordering::SeqCst);
    let (head, got) = tokio::time::timeout(Duration::from_secs(30), http_later(address, request("GET", &gone_url, ""))).await.expect("never hangs");
    assert!(head.starts_with("http/1.1 200 ") && has(&head, &format!("content-length: {}", clip.len())), "{head}");
    assert_eq!(got.len(), 1 << 20, "cut short after the first piece");
    assert!(got == clip[..1 << 20], "never padded");

    a_task.abort();
    b_task.abort();
}

/// A device's access revoked: every ticket goes, so a file it could have
/// been given a link to is not found; one made after is read as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_revoked_device_leaves_no_stream_ticket_behind() {
    demo_seats();
    let (_scratch, hub, mut member, address) = a_hub("file-stream-revoked").await;
    let stores = Stores::under(&hub.config.data);
    let body = bytes(10_000);
    let doc = keep_upload(&stores, &body, Some("notes.pdf"), None, T0).unwrap();
    let path = |minted: &Value| minted["url_path"].as_str().unwrap().to_owned();
    let before = path(&ticket(&mut member, json!({ "target": { "kind": "attachment", "attachment": doc.id } })).expect("a ticket"));
    let (head, got) = http(address, &request("GET", &before, ""));
    assert!(head.starts_with("http/1.1 200 ") && got == body, "{head}");

    let token = "a-token-made-for-this-phone";
    let device = member.created("device.pair", json!({ "name": "A phone", "public_key": pill_hub::keys::digest(token) }));
    let other = path(&ticket(&mut member, json!({ "target": { "kind": "attachment", "attachment": doc.id }, "disposition": "attachment" })).expect("a ticket"));
    assert_eq!(hub.way.file_streams().len(), 2);
    member.done("device.revoke", json!({ "device": device }));
    assert!(hub.way.file_streams().is_empty(), "every ticket went with the device's access");
    for gone in [&before, &other] {
        let (head, got) = http(address, &request("GET", gone, ""));
        assert!(head.starts_with("http/1.1 404 ") && got.is_empty(), "{head}");
    }

    let after = path(&ticket(&mut member, json!({ "target": { "kind": "attachment", "attachment": doc.id } })).expect("a ticket after"));
    let (head, got) = http(address, &request("GET", &after, ""));
    assert!(head.starts_with("http/1.1 200 ") && got == body, "{head}");
    hub.stop().await;
}

/// The clients' address stopped mid-answer: the file's bytes stop where
/// they were, the connection is closed, and no ticket is left.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_cuts_off_a_file_being_streamed_and_leaves_no_ticket() {
    let (_scratch, hub, mut member, address) = a_hub("file-stream-stopped").await;
    let stores = Stores::under(&hub.config.data);
    // Far more than a socket's buffers hold, both ends together.
    let body = bytes(48 << 20);
    let size = body.len();
    let doc = keep_bytes(&stores, &body, Some("film.mov"), &Sender::Owner, T0, 64 << 20).unwrap();
    drop(body);
    let minted = ticket(&mut member, json!({ "target": { "kind": "attachment", "attachment": doc.id } })).expect("a ticket");
    let path = minted["url_path"].as_str().unwrap().to_owned();

    // A screen that reads the head, then nothing for a while.
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    stream.write_all(request("GET", &path, "").as_bytes()).unwrap();
    let mut first = vec![0u8; 4096];
    let n = stream.read(&mut first).unwrap();
    assert!(String::from_utf8_lossy(&first[..n]).to_ascii_lowercase().starts_with("http/1.1 200 "), "{}", String::from_utf8_lossy(&first[..n]));
    tokio::time::sleep(Duration::from_millis(300)).await;

    hub.clients.as_ref().unwrap().stop();
    assert!(hub.way.file_streams().is_empty(), "no ticket outlives the stop");
    // What was already on its way, then the end: well short of the file.
    let read = tokio::task::spawn_blocking(move || {
        let mut rest = Vec::new();
        let ended = stream.read_to_end(&mut rest);
        (ended.map_err(|err| err.kind()), n + rest.len())
    });
    let (ended, got) = tokio::time::timeout(Duration::from_secs(15), read).await.expect("the connection closes").unwrap();
    assert!(ended.is_ok() || ended == Err(std::io::ErrorKind::ConnectionReset), "{ended:?}");
    assert!(got < size, "cut off: {got} of {size} bytes");
    hub.stop().await;
}

/// A hub with no clients' address: its stop still lets go of every ticket.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_with_no_clients_address_leaves_no_ticket_when_it_stops() {
    let (_scratch, hub, mut member) = a_hub_listening("file-stream-hub-stop", false).await;
    assert!(hub.clients.is_none());
    let stores = Stores::under(&hub.config.data);
    let doc = keep_upload(&stores, &bytes(1000), Some("a.pdf"), None, T0).unwrap();
    ticket(&mut member, json!({ "target": { "kind": "attachment", "attachment": doc.id } })).expect("a ticket");
    let streams = hub.way.file_streams().clone();
    assert_eq!(streams.len(), 1);
    drop(member);
    hub.stop().await;
    assert!(streams.is_empty(), "every ticket went with the hub");
}
