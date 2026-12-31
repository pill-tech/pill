//! The model a real Muse Code asks for, run by the node as the hub's shipped
//! settings have it, against a stand-in for the gateway on this machine that
//! notes the model of every request.
//!
//! It needs a Muse Code of its own (`pill-node install-harness muse`), so it is
//! not run unless asked for:
//!
//! ```text
//! PATH="<folder of muse>:$PATH" cargo test --test muse_model -- --ignored --nocapture
//! ```
#![cfg(unix)]

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use pill_proto::ThreadId;
use pill_proto::wire::{HarnessSettings, HubFrame, Settings, TurnOutcome};
use serde_json::{Value, json};

const SOON: Duration = Duration::from_secs(90);

/// The newest listed is what Muse runs on when it is told none.
const MUSES_DEFAULT: &str = "openai/gpt-5.6-luna";
const ANOTHER: &str = "glm-5.3-flash";

/// A gateway with two models, both answering "Done.": its address, and the
/// model of each request for an answer.
fn gateway() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let noted = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let noted = noted.clone();
            std::thread::spawn(move || answer(stream, &noted));
        }
    });
    (address, asked)
}

fn answer(mut stream: std::net::TcpStream, noted: &Mutex<Vec<String>>) -> Option<()> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let (mut line, mut length) = (String::new(), 0);
    reader.read_line(&mut line).ok()?;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        if header.trim().is_empty() {
            break;
        }
        if let Some((_, value)) = header.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length")) {
            length = value.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let (kind, said) = if line.starts_with("POST") && line.contains("/responses") {
        let model = serde_json::from_slice::<Value>(&body).ok()?["model"].as_str().unwrap_or_default().to_owned();
        noted.lock().unwrap().push(model.clone());
        ("text/event-stream", done(&model))
    } else if line.contains("/models") {
        let row = |(at, id): (usize, &&str)| {
            let muse = json!({ "name": id, "release_date": format!("2026-10-{}", 20 - at), "is_hidden": false, "reasoning": true, "tool_call": true, "limit": { "context": 200_000, "output": 32_000 } });
            json!({ "id": id, "object": "model", "created": 1, "owned_by": "a-test", "metadata": { "muse-code": muse } })
        };
        let rows: Vec<Value> = [MUSES_DEFAULT, ANOTHER].iter().enumerate().map(row).collect();
        ("application/json", json!({ "object": "list", "data": rows }).to_string())
    } else {
        ("application/json", "{}".to_owned())
    };
    write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}", said.len()).ok()
}

/// "Done.", as the responses API streams it.
fn done(model: &str) -> String {
    let part = |text: &str| json!({ "type": "output_text", "text": text, "annotations": [] });
    let item = |status: &str, content: Value| json!({ "type": "message", "id": "m", "role": "assistant", "status": status, "content": content });
    let whole = |status: &str, output: Value| json!({ "response": { "id": "r", "object": "response", "status": status, "model": model, "output": output, "usage": { "input_tokens": 1, "output_tokens": 1, "total_tokens": 2 } } });
    let at = |more: Value| {
        let mut at = json!({ "item_id": "m", "output_index": 0, "content_index": 0 });
        at.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        at
    };
    [
        ("response.created", whole("in_progress", json!([]))),
        ("response.output_item.added", json!({ "output_index": 0, "item": item("in_progress", json!([])) })),
        ("response.content_part.added", at(json!({ "part": part("") }))),
        ("response.output_text.delta", at(json!({ "delta": "Done." }))),
        ("response.output_text.done", at(json!({ "text": "Done." }))),
        ("response.content_part.done", at(json!({ "part": part("Done.") }))),
        ("response.output_item.done", json!({ "output_index": 0, "item": item("completed", json!([part("Done.")])) })),
        ("response.completed", whole("completed", json!([item("completed", json!([part("Done.")]))]))),
    ]
    .into_iter()
    .enumerate()
    .map(|(n, (name, mut data))| {
        data["type"] = name.into();
        data["sequence_number"] = n.into();
        format!("event: {name}\ndata: {data}\n\n")
    })
    .collect()
}

/// A turn of `thread` on `model`, to its end.
async fn turn_on(hub: &Hub, node: &NodeProcess, thread: &ThreadId, model: &str, nth: usize) {
    let (id, mut frame) = hub.turn_frame(thread, "Say done.", None);
    let HubFrame::StartTurn(turn) = &mut frame else { unreachable!() };
    turn.model = Some(model.to_owned());
    let applied = hub.order(&id, &frame).await;
    assert!(applied.ok, "{:?}", applied.error);
    let ended = hub.turns_ended(thread, nth, SOON).await;
    assert_eq!(ended.last(), Some(&TurnOutcome::Completed), "{}\n{}", joined(hub.seen(|seen| seen.list(thread).to_vec()).as_slice()).join("\n"), node.log_tail());
}

/// A Muse thread runs on its own model, not Muse's default: the first turn,
/// one that changes it on the live process, and after the node started again
/// and resumed the session. Not told it (`model_in_run` off), the same thread's
/// turn runs on Muse's default: what this is for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs a real Muse Code on PATH"]
async fn a_muse_thread_asks_for_its_own_model() {
    let shipped: HarnessSettings = serde_json::from_str(include_str!("../../../harnesses/muse.json")).unwrap();
    let (address, asked) = gateway();
    let since = |from: usize| asked.lock().unwrap()[from..].to_vec();
    let scratch = Scratch::new("muse-model");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let settings = |id: &str, muse: &HarnessSettings| HubFrame::Settings(Settings { id: id.into(), address: Some(address.clone()), harnesses: vec![muse.clone()], ..Settings::default() });
    assert!(hub.order("settings-1", &settings("settings-1", &shipped)).await.ok);

    let thread = hub.create("On its own model", "muse").await;
    let mut from = 0;
    let mut check = |what: &str, wanted: &str| {
        let models = since(from);
        from += models.len();
        println!("{what}: asked for {wanted}, Muse requested {models:?}");
        assert!(!models.is_empty() && models.iter().all(|model| model == wanted), "{what}: {models:?}");
    };
    turn_on(&hub, &node, &thread, ANOTHER, 1).await;
    check("a first turn", ANOTHER);
    turn_on(&hub, &node, &thread, MUSES_DEFAULT, 2).await;
    check("a changed model", MUSES_DEFAULT);
    turn_on(&hub, &node, &thread, ANOTHER, 3).await;
    check("changed back", ANOTHER);
    node.stop();
    node.start_again(&[]);
    hub.hellos(2, SOON).await;
    turn_on(&hub, &node, &thread, MUSES_DEFAULT, 4).await;
    check("resumed on another model", MUSES_DEFAULT);

    let untold = HarnessSettings { model_in_run: false, ..shipped };
    assert!(hub.order("settings-2", &settings("settings-2", &untold)).await.ok);
    let thread = hub.create("Never told", "muse").await;
    turn_on(&hub, &node, &thread, ANOTHER, 1).await;
    check("without model_in_run", MUSES_DEFAULT);
}
