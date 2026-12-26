//! The real Claude Code CLI, driven by [`ClaudeHarness`] against a stub of the
//! Messages API on this machine: a message's own words reach the API as a user
//! text block of their own, on a run's first turn, on the next turn of the
//! same process and on a steer that starts one. No model is called.
//!
//! ZERON_TEST_CLAUDE=/path/to/claude cargo test -p zeron-harness --test claude_text_blocks_live -- --ignored --nocapture

#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use zeron_harness::{CancellationToken, ClaudeHarness, Harness, RunControls, SteerMessage};
use zeron_proto::{AgentEvent, ReasoningLevel, RunRequest};

const FRAMING: &str =
    "<pill_instructions>\nBe brief.\n</pill_instructions>\n\n[From Owner (member)]";
const NEXT: &str = "[From Owner (member)]";

/// Answers every message request with "ok", noting its body.
fn stub_api() -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
    let noted = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let noted = noted.clone();
            std::thread::spawn(move || answer(stream, &noted));
        }
    });
    (url, seen)
}

fn answer(mut stream: TcpStream, seen: &Mutex<Vec<Value>>) -> Option<()> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut first = String::new();
    reader.read_line(&mut first).ok()?;
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let line = line.trim().to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("content-length:") {
            length = value.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let messages = first.starts_with("POST /v1/messages") && !first.contains("count_tokens");
    let (kind, reply) = if messages {
        seen.lock()
            .unwrap()
            .push(serde_json::from_slice(&body).ok()?);
        let events = [
            json!({ "type": "message_start", "message": { "id": "msg_1", "type": "message", "role": "assistant", "model": "stub", "content": [], "stop_reason": null, "stop_sequence": null, "usage": { "input_tokens": 1, "output_tokens": 1 } } }),
            json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "text", "text": "" } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "ok" } }),
            json!({ "type": "content_block_stop", "index": 0 }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn", "stop_sequence": null }, "usage": { "output_tokens": 1 } }),
            json!({ "type": "message_stop" }),
        ];
        let events = events
            .iter()
            .map(|event| {
                format!(
                    "event: {}\ndata: {event}\n\n",
                    event["type"].as_str().unwrap()
                )
            })
            .collect();
        ("text/event-stream", events)
    } else {
        ("application/json", json!({ "input_tokens": 1 }).to_string())
    };
    write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len()).ok()
}

/// The text blocks of the last user message of `request`.
fn last_user_texts(request: &Value) -> Vec<String> {
    let message = request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|message| message["role"] == "user")
        .unwrap();
    match &message["content"] {
        Value::String(text) => vec![text.clone()],
        blocks => blocks
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|block| block["text"].as_str().map(str::to_owned))
            .collect(),
    }
}

fn request(
    home: &std::path::Path,
    url: &str,
    reasoning: Option<ReasoningLevel>,
    prompt: &str,
) -> RunRequest {
    let mut request: RunRequest = serde_json::from_value(json!({
        "prompt": prompt, "promptPrefix": FRAMING, "model": "claude-sonnet-5-6", "reasoning": reasoning,
        "cwd": home, "sandbox": "danger-full-access", "autoApprove": true, "resume": null,
    }))
    .unwrap();
    for (name, value) in [
        ("HOME", home.to_str().unwrap()),
        ("CLAUDE_CONFIG_DIR", home.join("config").to_str().unwrap()),
        ("ANTHROPIC_BASE_URL", url),
        ("ANTHROPIC_API_KEY", "sk-ant-stub"),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
        ("DISABLE_AUTOUPDATER", "1"),
        ("IS_SANDBOX", "1"),
    ] {
        request.env.insert(name.into(), value.into());
    }
    request
}

/// Runs `prompt`, then each of `steers` once the turn before it ended: the
/// requests the API had, one a turn.
async fn turns(
    reasoning: Option<ReasoningLevel>,
    prompt: &str,
    steers: Vec<SteerMessage>,
) -> Vec<Value> {
    let home = tempfile::tempdir().unwrap();
    let (url, seen) = stub_api();
    let mut harness = ClaudeHarness::new();
    if let Ok(cli) = std::env::var("ZERON_TEST_CLAUDE") {
        harness = harness.with_executable(cli);
    }
    let (steer, steering) = mpsc::channel(4);
    let interrupt = CancellationToken::new();
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(|_| oneshot::channel().1),
        steering,
        interrupt: interrupt.clone(),
        turn: Default::default(),
    };
    let expected = 1 + steers.len();
    let mut steers = steers.into_iter();
    let mut stream = harness
        .run(request(home.path(), &url, reasoning, prompt), controls)
        .await
        .expect("claude starts");
    tokio::time::timeout(Duration::from_secs(60), async {
        while let Some(event) = stream.next().await {
            if let AgentEvent::Done { error, .. } = event.expect("an event") {
                assert_eq!(error, None);
                match steers.next() {
                    Some(next) => steer.send(next).await.unwrap(),
                    None => break,
                }
            }
        }
    })
    .await
    .expect("the turns end");
    interrupt.cancel();
    drop(stream);
    let seen = seen.lock().unwrap().clone();
    for request in &seen {
        println!(
            "/v1/messages last user text blocks: {}",
            json!(last_user_texts(request))
        );
    }
    assert_eq!(seen.len(), expected, "one request a turn");
    seen
}

fn framed(prefix: &str, prompt: &str, non_preemptive: bool) -> SteerMessage {
    SteerMessage {
        prompt_prefix: Some(prefix.into()),
        non_preemptive,
        ..SteerMessage::text(prompt)
    }
}

#[tokio::test]
#[ignore = "needs the Claude Code CLI"]
async fn a_messages_words_reach_the_api_as_a_block_of_their_own() {
    let seen = turns(
        None,
        "replay:seed",
        vec![
            framed(NEXT, "replay:seed", false),
            framed(NEXT, "replay:seed", true),
        ],
    )
    .await;
    for (request, prefix) in seen.iter().zip([FRAMING, NEXT, NEXT]) {
        let texts = last_user_texts(request);
        let at = texts
            .iter()
            .position(|text| text == "replay:seed")
            .unwrap_or_else(|| panic!("no block of its own: {texts:?}"));
        assert_eq!(texts[at - 1], prefix);
    }
}

/// A command's words behind Pill's stay the plain text they were: never run.
#[tokio::test]
#[ignore = "needs the Claude Code CLI"]
async fn a_framed_command_is_still_no_command() {
    let seen = turns(None, "/compact", vec![]).await;
    assert!(last_user_texts(&seen[0]).contains(&format!("{FRAMING}\n\n/compact")));
}

/// Ultrathink is on for a framed message, whose words stay their own.
#[tokio::test]
#[ignore = "needs the Claude Code CLI"]
async fn ultrathink_is_on_for_a_framed_message() {
    let on = |request: &Value| request["messages"].to_string().contains("deeper reasoning");
    let seen = turns(Some(ReasoningLevel::Ultrathink), "replay:seed", vec![]).await;
    assert!(
        last_user_texts(&seen[0])
            .iter()
            .any(|text| text == "replay:seed")
    );
    assert!(on(&seen[0]), "{}", seen[0]["messages"]);
    assert!(
        !on(&turns(None, "replay:seed", vec![]).await[0]),
        "the check tells them apart"
    );
}
