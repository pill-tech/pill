//! Memory's budget for a caller whose harness gives up on a tool before
//! Memory would be done (`pill_hub::recall_budget`):
//!
//! - its answer's model is stopped near the budget's end, and the evidence
//!   found is the answer, said as late, never lost with the answer;
//! - a search that has not found its evidence by the budget's end says so,
//!   with what to do, well before the harness would cut the call off;
//! - a caller with no budget waits for its answer as long as it takes.
//!
//! Every name here is synthetic.
//!
//! Run with `cargo test -p pill-hub --test recall recall_budget::`.

use crate::common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use pill_hub::decisions::{ChatFallback, Decider};
use pill_hub::recall_budget::{RecallBudget, ANTIGRAVITY_TOOL_CEILING, RECALL_BUDGET};
use pill_hub::registry::{read as registry_read, ReadWith, SYNTHESIS_LATE};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::{Actor, ThreadId};
use serde_json::{json, Value};

const MINUTE: i64 = 60_000;

/// A chat model that writes every answer after `delay`.
struct Slow {
    addr: SocketAddr,
    asked: Arc<AtomicUsize>,
}

impl Slow {
    fn start(delay: Duration) -> Slow {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let asked = Arc::new(AtomicUsize::new(0));
        let counted = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let counted = counted.clone();
                std::thread::spawn(move || serve(stream, delay, &counted));
            }
        });
        Slow { addr, asked }
    }

    fn decider(&self, hub: &Hub) -> Arc<Decider> {
        let fallback = ChatFallback { base_url: format!("http://{}/v1", self.addr), model: "a-slow-model".into(), key_ref: String::new() };
        Decider::new(hub.record.clone(), hub.keys.clone(), Vec::new(), Some(fallback))
    }
}

fn serve(stream: std::net::TcpStream, delay: Duration, asked: &AtomicUsize) {
    let mut reader = BufReader::new(stream);
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() {
            return;
        }
        // The request line and headers, up to the blank line.
        if line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut body = vec![0; length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    asked.fetch_add(1, Ordering::SeqCst);
    std::thread::sleep(delay);
    let said = json!({ "choices": [{ "message": { "role": "assistant", "content": "Written from the evidence." } }] }).to_string();
    let reply = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}", said.len());
    let stream = reader.get_mut();
    let _ = stream.write_all(reply.as_bytes());
    let _ = stream.flush();
}

struct Started {
    _scratch: Scratch,
    hub: Hub,
    thread: Actor,
}

/// A hub with one project, a page in it, and a thread of it.
async fn start(name: &str, t0: i64) -> Started {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let acme = member.created("project.create", json!({ "name": "Acme" }));
    member.done(
        "wiki.write",
        json!({ "project": acme, "slug": "heron-gate", "title": "Heron gate", "summary": "Heron gate", "body": "# Heron gate\nThe heron gate opens at dawn.", "change_summary": "Written" }),
    );
    let thread = member.created("thread.create", json!({ "title": "Survey", "project": acme }));
    Started { _scratch: scratch, hub, thread: Actor::Thread { thread: ThreadId::parse(&thread).unwrap() } }
}

async fn ask(hub: &Hub, decider: &Arc<Decider>, now: i64, actor: &Actor) -> Result<Value, String> {
    let with = ReadWith { now, transcripts: Some(&hub.transcripts), past: None, places: None, way: None, stores: None, decider: Some(decider), outbox: None, shown: pill_proto::Shown::Unsaid };
    registry_read(&hub.record, &with, actor, "recall.ask", json!({ "question": "when does the heron gate open?" })).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_answer_is_stopped_at_the_budget_and_the_evidence_is_the_answer() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, thread } = start("recall-budget-late", t0).await;
    let slow = Slow::start(Duration::from_secs(30));
    let decider = slow.decider(&hub);
    // Seven seconds: the model is stopped five before its end.
    let began = Instant::now();
    let budget = RecallBudget::within(tokio::time::Instant::now(), Duration::from_secs(7), ANTIGRAVITY_TOOL_CEILING);
    let asked = RECALL_BUDGET.scope(budget, ask(&hub, &decider, t0 + MINUTE, &thread)).await.expect("answered with its evidence");
    let took = began.elapsed();
    assert!(took < Duration::from_secs(5), "never waited on the late model past its budget: {took:?}");
    assert_eq!(slow.asked.load(Ordering::SeqCst), 1, "the model was asked");
    let said = asked["synthesis_error"].as_str().unwrap_or_else(|| panic!("said late: {asked}"));
    assert!(said.starts_with(SYNTHESIS_LATE) && said.contains("180 s"), "{said}");
    assert!(!said.contains("127.0.0.1") && !said.contains("a-slow-model"), "no provider is named to a thread: {said}");
    assert_eq!(asked["synthesized_by"], "snippets", "{asked}");
    assert!(asked["answer"].as_str().unwrap().contains("heron gate opens at dawn"), "the evidence is the answer: {asked}");
    assert!(asked["evidence"].as_array().is_some_and(|e| !e.is_empty()), "the evidence is given whole: {asked}");
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_search_not_done_by_the_budget_says_so_and_what_to_do() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, thread } = start("recall-budget-spent", t0).await;
    let slow = Slow::start(Duration::from_secs(30));
    let decider = slow.decider(&hub);
    // Spent before it starts: nothing is found in time.
    let budget = RecallBudget::within(tokio::time::Instant::now(), Duration::ZERO, ANTIGRAVITY_TOOL_CEILING);
    let began = Instant::now();
    let why = RECALL_BUDGET.scope(budget, ask(&hub, &decider, t0 + MINUTE, &thread)).await.expect_err("late");
    assert!(began.elapsed() < Duration::from_secs(2), "answered at once");
    assert!(why.contains("could not gather its evidence") && why.contains("180 s") && why.contains("recall_search"), "{why}");
    assert_eq!(slow.asked.load(Ordering::SeqCst), 0, "no model was asked");
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_with_no_budget_waits_for_its_answer() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, thread } = start("recall-budget-none", t0).await;
    // Slower than the late test's budget leaves its model: never cut here.
    let slow = Slow::start(Duration::from_secs(3));
    let decider = slow.decider(&hub);
    let asked = ask(&hub, &decider, t0 + MINUTE, &thread).await.expect("answered");
    assert!(asked.get("synthesis_error").is_none_or(Value::is_null), "{asked}");
    assert_eq!(asked["synthesized_by"], "chat:a-slow-model", "{asked}");
    assert_eq!(asked["answer"], "Written from the evidence.", "{asked}");
    hub.stop().await;
}
