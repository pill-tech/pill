//! A hidden hub worker the record removes (the check-in retention sweep's
//! `thread.removed`, or a member's `thread.remove`) takes its transcript and
//! what Memory indexed of it with it at the hub, and a hub that was stopped
//! when one was removed drops what is left of it when it starts. Any other
//! thread's transcript stays. A node that still sends pieces of a removed
//! hidden worker, even to a hub started long after it was dropped, is told
//! it may drop them, and nothing of the worker comes back.
//!
//! Run with `cargo test -p pill-hub --test threads removed_transcripts::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::registry::{read as registry_read, ReadWith};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::{OnThread, ThreadCreate};
use pill_proto::transcript::{EntryBody, MessageFrom};
use pill_proto::wire::{EntryFrame, HubFrame, NodeFrame};
use pill_proto::{Actor, Command, Envelope, MemberId, NodeId, Output, ThreadId, ThreadOrigin};
use pill_record::RecordStore as _;
use serde_json::json;

const T0: i64 = 1_900_000_000_000;

/// The key the stand-in node was paired with.
const NODE_KEY: &str = "the-key-this-node-was-given";

fn config(data: &std::path::Path) -> Config {
    let mut config = Config::at(data);
    config.tick_ms = 50;
    config
}

fn said(thread: &ThreadId, seq: u64, member: &MemberId, words: &str) -> EntryFrame {
    EntryFrame {
        thread: thread.clone(),
        seq,
        at: T0 + seq as i64,
        block: seq,
        open: false,
        entry: Some(EntryBody::Message { from: MessageFrom::Member { member: member.clone() }, text: words.to_owned(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }),
        detail: None,
        turn: None,
        ask: None,
        retract: false,
    }
}

/// A member's message and the agent's answer, written into the hub's
/// transcripts as a node's would be, on disk once this returns.
async fn write(hub: &Hub, thread: &ThreadId, member: &MemberId, words: &str) {
    let node = NodeId::parse("nod_01JD0000000000000000000009").unwrap();
    for piece in [said(thread, 1, member, &format!("{words}, asked")), text_piece(thread, 2, 2, false, &format!("{words}, answered"))] {
        let _ = hub.transcripts.take(&node, &piece);
        hub.transcripts.write(&node, piece).await;
    }
    hub.transcripts.flush().await;
}

/// A hidden hub worker in `project`, made as the hub makes a check-in.
async fn hidden_worker(hub: &Hub, project: &str, title: &str) -> ThreadId {
    let mut create: ThreadCreate = serde_json::from_value(json!({ "title": title, "project": project, "harness": "a-harness" })).unwrap();
    create.origin = Some(ThreadOrigin::Hub { why: "a check-in".into(), hidden: true, scope: None });
    let applied = hub.record.apply(Envelope::new(format!("make-{title}"), Actor::Hub, Command::ThreadCreate(create))).await.expect("the worker is made");
    match applied.output {
        Output::Created { row } => ThreadId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    }
}

/// The threads whose transcripts hold `words`, as the hub's index has them.
fn indexed(hub: &Hub, words: &str) -> Vec<ThreadId> {
    let query = pill_hub::transcripts::said::match_all(words).unwrap();
    let mut found: Vec<ThreadId> = hub.transcripts.search(&query, 50, 50).unwrap().into_iter().map(|hit| hit.thread).collect();
    found.sort();
    found.dedup();
    found
}

/// How many pieces of a thread's transcript the hub holds.
fn pieces(hub: &Hub, thread: &ThreadId) -> usize {
    hub.transcripts.read(thread, 0, 100, false).unwrap().len()
}

/// The threads a member's `recall.search` finds `words` in.
async fn recalled(hub: &Hub, member: &MemberId, words: &str) -> Vec<String> {
    let with = ReadWith { now: T0 + 60_000, transcripts: Some(&hub.transcripts), past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let found = registry_read(&hub.record, &with, &Actor::Member { member: member.clone() }, "recall.search", json!({ "query": words, "project": "all", "limit": 50 }))
        .await
        .unwrap();
    found["transcripts"].as_array().unwrap().iter().map(|hit| hit["thread"].as_str().unwrap_or_default().to_owned()).collect()
}

/// How many rows the hub's transcript store holds of `thread`: its own row,
/// its pieces and what Memory indexed of it, on disk.
fn rows_on_disk(data: &std::path::Path, thread: &ThreadId) -> i64 {
    let conn = rusqlite::Connection::open(config(data).transcripts_path()).unwrap();
    let count = |sql: &str| -> i64 { conn.query_row(sql, [thread.as_str()], |row| row.get(0)).unwrap() };
    count("SELECT count(*) FROM thread WHERE thread = ?1")
        + count("SELECT count(*) FROM piece WHERE t IN (SELECT id FROM thread WHERE thread = ?1)")
        + count("SELECT count(*) FROM said2 WHERE t IN (SELECT id FROM thread WHERE thread = ?1)")
        + count("SELECT count(*) FROM runs_on WHERE thread = ?1")
}

/// Sends `piece` from the stand-in node and waits for the hub to say it
/// may drop it: the line stays open (a gap would close it).
async fn acked(node: &mut StandIn, piece: EntryFrame) {
    let (thread, seq) = (piece.thread.clone(), piece.seq);
    node.send(&NodeFrame::Entry(piece)).await;
    node.until(&format!("the ack of piece {seq} of {thread}"), |frame| match frame {
        HubFrame::Ack(ack) if ack.thread == thread && ack.seq >= seq => Some(()),
        _ => None,
    })
    .await;
}

/// Waits until the hub's runner has heard the record removed `thread` and
/// dropped its transcript.
async fn dropped(hub: &Hub, thread: &ThreadId) {
    for _ in 0..250 {
        if hub.transcripts.view(thread).is_none() {
            hub.transcripts.flush().await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the transcript of {thread} was never dropped");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removed_hidden_workers_transcript_goes_with_it_and_any_other_stays() {
    let scratch = Scratch::new("removed-transcripts");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let owner = pill_hub::record::init(&config(&data).record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config(&data), clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let project = member.created("project.create", json!({ "name": "Spring launch" }));
    // The node `write` hands every piece in as.
    let node_id = NodeId::parse("nod_01JD0000000000000000000009").unwrap();
    member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(NODE_KEY) }));

    let worker = hidden_worker(&hub, &project, "Check-in").await;
    let missed = hidden_worker(&hub, &project, "Check-in later").await;
    let shown = ThreadId::parse(&member.created("thread.create", json!({ "title": "Old notes", "project": project, "harness": "a-harness" }))).unwrap();
    let live = ThreadId::parse(&member.created("thread.create", json!({ "title": "Launch plan", "project": project, "harness": "a-harness" }))).unwrap();
    for thread in [&worker, &missed, &shown, &live] {
        write(&hub, thread, &owner, "marmoset rollout").await;
    }
    let mut all = vec![worker.clone(), missed.clone(), shown.clone(), live.clone()];
    all.sort();
    assert_eq!(indexed(&hub, "marmoset"), all);
    assert!(recalled(&hub, &owner, "marmoset").await.contains(&live.to_string()));

    // The hidden worker and a member's thread are removed: only the
    // worker's transcript goes, and Memory never finds it again.
    member.done("thread.remove", json!({ "thread": worker }));
    member.done("thread.remove", json!({ "thread": shown }));
    dropped(&hub, &worker).await;
    assert_eq!(pieces(&hub, &worker), 0);
    assert_eq!(indexed(&hub, "marmoset"), {
        let mut kept = vec![missed.clone(), shown.clone(), live.clone()];
        kept.sort();
        kept
    });
    assert!(!recalled(&hub, &owner, "marmoset").await.contains(&worker.to_string()));
    assert_eq!(pieces(&hub, &shown), 2, "a member's removed thread keeps its transcript");
    assert!(hub.transcripts.view(&shown).is_some());
    assert_eq!(pieces(&hub, &live), 2);

    // The record removes the other while no hub is there to hear it: the
    // next hub drops what is left of it as it starts.
    hub.stop().await;
    drop(member);
    {
        let mut store = pill_record::SqliteStore::open(config(&data).record_path()).unwrap();
        let remove = Envelope::new("remove-missed", Actor::Member { member: owner.clone() }, Command::ThreadRemove(OnThread { thread: missed.clone() }.into()));
        store.apply(&remove, T0 + 30_000).expect("removed while the hub is stopped");
    }
    let hub = Hub::start(config(&data), clock.clone()).await.unwrap();
    assert!(hub.transcripts.view(&missed).is_none());
    hub.transcripts.flush().await;
    assert_eq!(pieces(&hub, &missed), 0);
    let mut kept = vec![shown.clone(), live.clone()];
    kept.sort();
    assert_eq!(indexed(&hub, "marmoset"), kept, "only what is not a removed hidden worker's");
    let found = recalled(&hub, &owner, "marmoset").await;
    assert!(found.contains(&live.to_string()) && !found.contains(&missed.to_string()) && !found.contains(&worker.to_string()), "{found:?}");
    assert_eq!(pieces(&hub, &shown), 2);

    // A node that never heard either was removed still holds pieces of
    // them and sends them again as it reconnects: one dropped by a hub
    // before (the worker), one by this hub as it started (the other). Each
    // is acknowledged, so the node lets it go, and the line stays open:
    // nothing of either is kept, and no gap is marked for either.
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY).await;
    for thread in [&worker, &missed] {
        acked(&mut node, said(thread, 5, &owner, "marmoset rollout, sent again")).await;
        acked(&mut node, said(thread, 6, &owner, "marmoset rollout, sent again")).await;
    }
    // Still the same line: a piece of a thread that is kept is taken.
    let next = pieces(&hub, &live) as u64 + 1;
    acked(&mut node, said(&live, next, &owner, "marmoset follow-up")).await;
    hub.transcripts.flush().await;
    for thread in [&worker, &missed] {
        assert!(hub.transcripts.view(thread).is_none(), "nothing of {thread} held again");
        assert_eq!(pieces(&hub, thread), 0);
        assert_eq!(rows_on_disk(&data, thread), 0, "no row or stub of {thread} on disk");
    }
    assert_eq!(pieces(&hub, &live), next as usize);
    let found = recalled(&hub, &owner, "marmoset").await;
    assert!(!found.contains(&missed.to_string()) && !found.contains(&worker.to_string()), "{found:?}");
    node.close().await;
    hub.stop().await;
}
