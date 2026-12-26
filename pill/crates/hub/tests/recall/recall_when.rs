//! Memory by when: `recall.search` and `recall.ask` with `after` and
//! `before` (epoch ms or ISO-8601) keep what went on at some time between
//! them, the same way for every kind of hit (registrations, live
//! transcripts and imported past sessions); left out, everything as
//! before; a range backwards or not a time is refused.
//!
//! Run with `cargo test -p pill-hub --test recall recall_when::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::past::Past;
use pill_hub::registry::{read as registry_read, ReadWith};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::transcript::EntryBody;
use pill_proto::wire::{EntryFrame, SessionRow, SessionsFrame};
use pill_proto::{Actor, MemberId, NodeId, ThreadId};
use serde_json::{json, Value};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

fn said(thread: &ThreadId, seq: u64, at: i64, words: &str) -> EntryFrame {
    EntryFrame {
        thread: thread.clone(),
        seq,
        at,
        block: seq,
        open: false,
        entry: Some(EntryBody::Text { text: words.to_owned() }),
        detail: None,
        turn: None,
        ask: None,
        retract: false,
    }
}

fn ids(answer: &Value, kind: &str, key: &str) -> Vec<String> {
    let mut out: Vec<String> = answer[kind].as_array().unwrap_or(&Vec::new()).iter().map(|hit| hit[key].as_str().unwrap_or_default().to_owned()).collect();
    out.sort();
    out.dedup();
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn memory_keeps_what_went_on_between_after_and_before() {
    let scratch = Scratch::new("recall-when");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    // 2030-03-18T00:00:00Z: a day's start, so dates are easy to give.
    let t0: i64 = 1_900_022_400_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let books = member.created("project.create", json!({ "name": "Books" }));

    // Day 0: the first thread registers and talks about okra.
    let early = member.created("thread.create", json!({ "title": "Okra harvest", "project": books, "short_desc": "Counting the okra crates." }));
    let early_id = ThreadId::parse(&early).unwrap();
    // Day 2: a second one.
    clock.set(t0 + 2 * DAY);
    let late = member.created("thread.create", json!({ "title": "Okra prices", "project": books, "short_desc": "Pricing the okra for market." }));
    let late_id = ThreadId::parse(&late).unwrap();
    let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
    for piece in [said(&early_id, 1, t0 + MINUTE, "the okra crates are counted"), said(&late_id, 1, t0 + 2 * DAY + MINUTE, "okra sells at four a crate")] {
        let _ = hub.transcripts.take(&node, &piece);
        hub.transcripts.write(&node, piece).await;
    }
    hub.transcripts.flush().await;

    // Past sessions: one a week before, one that ran from day -1 to day 3.
    let past = Past::open(&scratch.dir.join("past.db")).unwrap();
    let row = |id: &str, began: i64, changed: i64| SessionRow {
        id: id.into(),
        version: 1,
        title: format!("Okra notes {id}"),
        first: "write down the okra plan".into(),
        began: Some(began),
        changed,
        ..Default::default()
    };
    past.take(&node, &SessionsFrame { source: "/sessions".into(), rows: vec![row("week-before", t0 - 7 * DAY, t0 - 7 * DAY + HOUR), row("long", t0 - DAY, t0 + 3 * DAY)], bodies: None })
        .unwrap();

    let me = Actor::Member { member: MemberId::parse(&owner).unwrap() };
    let with = ReadWith { now: t0 + 4 * DAY, transcripts: Some(&hub.transcripts), past: Some(&past), places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let (record, with_ref, me_ref) = (&hub.record, &with, &me);
    let search = move |args: Value| async move { registry_read(record, with_ref, me_ref, "recall.search", args).await };

    // No range: everything, as before.
    let all = search(json!({ "query": "okra", "project": "all" })).await.unwrap();
    assert_eq!(ids(&all, "threads", "thread"), sorted(&[&early, &late]), "{all}");
    assert_eq!(ids(&all, "transcripts", "thread"), sorted(&[&early, &late]), "{all}");
    assert_eq!(ids(&all, "sessions", "id"), ["long", "week-before"], "{all}");

    // Day 2 on, as an ISO date: the late thread's words and registration,
    // and the session still going on then.
    let since = search(json!({ "query": "okra", "project": "all", "after": "2030-03-20" })).await.unwrap();
    assert_eq!(ids(&since, "transcripts", "thread"), [late.as_str()], "{since}");
    assert_eq!(ids(&since, "sessions", "id"), ["long"], "{since}");
    // The early thread's registration was last confirmed on day 0.
    assert_eq!(ids(&since, "threads", "thread"), [late.as_str()], "{since}");

    // Before day 1, in epoch ms: the early thread, and both sessions.
    let first_day = search(json!({ "query": "okra", "project": "all", "before": t0 + DAY })).await.unwrap();
    assert_eq!(ids(&first_day, "threads", "thread"), [early.as_str()], "{first_day}");
    assert_eq!(ids(&first_day, "transcripts", "thread"), [early.as_str()], "{first_day}");
    assert_eq!(ids(&first_day, "sessions", "id"), ["long", "week-before"], "{first_day}");

    // A week before alone: only that session.
    let then = search(json!({ "query": "okra", "project": "all", "after": "2030-03-11", "before": "2030-03-12" })).await.unwrap();
    assert_eq!(ids(&then, "sessions", "id"), ["week-before"], "{then}");
    assert!(ids(&then, "threads", "thread").is_empty() && ids(&then, "transcripts", "thread").is_empty(), "{then}");

    // `recall.ask` holds to the range the same way.
    let asked = registry_read(&hub.record, &with, &me, "recall.ask", json!({ "question": "what about okra?", "project": "all", "after": "2030-03-20" })).await.unwrap();
    let text = asked.to_string();
    assert!(text.contains("four a crate") && !text.contains("crates are counted"), "{asked}");
    let none = registry_read(&hub.record, &with, &me, "recall.ask", json!({ "question": "what about okra?", "project": "all", "after": "2031-01-01" })).await.unwrap();
    assert_eq!(none["answer"], "Nothing in memory matches that in that time range.", "{none}");

    // Refused: backwards, empty, or not a time.
    for args in [
        json!({ "query": "okra", "after": "2030-03-20", "before": "2030-03-19" }),
        json!({ "query": "okra", "after": "2030-03-20", "before": "2030-03-20" }),
        json!({ "query": "okra", "after": "last tuesday" }),
    ] {
        let refused = search(args.clone()).await.unwrap_err();
        assert!(refused.contains("after") || refused.contains("before"), "{args}: {refused}");
    }
    // And through the hub's socket, as the app and threads ask it.
    let over = member.get("read", json!({ "name": "recall.search", "args": { "query": "okra", "after": "2030-03-20" } }));
    assert_eq!(ids(&over, "threads", "thread"), [late.as_str()], "{over}");
    hub.stop().await;
}

fn sorted(ids: &[&String]) -> Vec<String> {
    let mut out: Vec<String> = ids.iter().map(|id| (*id).clone()).collect();
    out.sort();
    out
}
