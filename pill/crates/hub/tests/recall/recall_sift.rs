//! Memory's search among many threads and many past sessions of other
//! projects: a search held to one project looks through the matches of
//! every other in a few reads of the record, whatever its limit, and finds
//! its own behind them; and a busy thread's revisions outside the range
//! asked for never cost one read of its history each.
//!
//! Run with `cargo test -p pill-hub --test recall recall_sift::`; the measurement on
//! a large record, `-- --ignored --nocapture`.

use crate::common;

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use pill_hub::past::Past;
use pill_hub::record::{bulk_reads_for, search_reads_for, CallTimes, CallTiming, CALL_TIMING};
use pill_hub::registry::{read as registry_read, ReadWith};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::wire::{SessionRow, SessionsFrame};
use pill_proto::{Actor, NodeId, ThreadId};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const DAY: i64 = 24 * 60 * 60_000;

struct Started {
    scratch: Scratch,
    hub: Hub,
    member: Client,
}

async fn start(name: &str) -> Started {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let clock = Arc::new(ManualClock::at(T0));
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock).await.unwrap();
    let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    Started { scratch, hub, member }
}

/// `others` past sessions of the project Elsewhere, all about zebras, and
/// three older ones of Books that mention one in passing.
fn past_sessions(at: &Path, member: &mut Client, books: &str, others: usize) -> Arc<Past> {
    let past = Past::open(at).unwrap();
    let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
    let elsewhere = member.created("project.create", json!({ "name": "Elsewhere" }));
    member.done("source.add", json!({ "node": node, "path": "/books", "format": { "kind": "open" }, "project": books }));
    member.done("source.add", json!({ "node": node, "path": "/elsewhere", "format": { "kind": "open" }, "project": elsewhere }));
    let row = |id: String, title: &str, changed: i64| SessionRow { id, version: 1, title: title.into(), changed, ..Default::default() };
    let theirs = (0..others).map(|n| row(format!("elsewhere-{n:04}"), "Zebra audit attestation", T0 - DAY + n as i64)).collect();
    past.take(&node, &SessionsFrame { source: "/elsewhere".into(), rows: theirs, bodies: None }).unwrap();
    let title = "Notes from the week on the shelves, the till and the orders, an audit of them, an attestation and once a zebra";
    let own = (0..3).map(|n| row(format!("books-{n}"), title, T0 - 2 * DAY + n)).collect();
    past.take(&node, &SessionsFrame { source: "/books".into(), rows: own, bodies: None }).unwrap();
    past
}

/// `recall.search` as a thread asks it, with what it read of the record.
async fn search(hub: &Hub, past: &Arc<Past>, by: &str, args: Value) -> (Value, CallTimes, Duration) {
    let me = Actor::Thread { thread: ThreadId::parse(by).unwrap() };
    let with = ReadWith { now: T0, transcripts: None, past: Some(past), places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let timing = Arc::new(CallTiming::new());
    let began = Instant::now();
    let found = CALL_TIMING.scope(timing.clone(), registry_read(&hub.record, &with, &me, "recall.search", args)).await.unwrap();
    (found, timing.times(), began.elapsed())
}

fn session_ids(answer: &Value) -> Vec<String> {
    let mut ids: Vec<String> = answer["sessions"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_owned()).collect();
    ids.sort();
    ids
}

/// A search for three whose matches are nearly all another project's finds
/// its own past them all, reading the record a few times, not a few times
/// for each sixteen it passes over.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_small_limit_passes_over_another_projects_sessions_in_a_few_reads() {
    let Started { scratch, hub, mut member } = start("recall-sift").await;
    let books = member.created("project.create", json!({ "name": "Books" }));
    let asker = member.created("thread.create", json!({ "title": "Asks", "project": books }));
    let past = past_sessions(&scratch.dir.join("past.db"), &mut member, &books, 1_000);
    let args = |limit: u32| json!({ "query": "zebra audit attestation", "before": T0, "limit": limit, "project": "Books" });
    let (few, times, _) = search(&hub, &past, &asker, args(3)).await;
    assert_eq!(session_ids(&few), ["books-0", "books-1", "books-2"], "{few}");
    assert!(times.reads <= 40, "a thousand of another project's passed over in {} reads of the record", times.reads);
    let (many, _, _) = search(&hub, &past, &asker, args(100)).await;
    assert_eq!(session_ids(&many), session_ids(&few), "whatever the limit: {many}");
    hub.stop().await;
}

/// Status reads made at once by many threads hold every bulk place, with
/// more of them queued: a search made meanwhile is answered, not left to
/// wait them out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_search_is_answered_while_status_reads_hold_every_bulk_place() {
    let Started { scratch, hub, mut member } = start("recall-behind-bulk").await;
    let books = member.created("project.create", json!({ "name": "Books" }));
    let asker = member.created("thread.create", json!({ "title": "Asks", "project": books }));
    let past = past_sessions(&scratch.dir.join("past.db"), &mut member, &books, 20);
    // Where few files may be open there is no place to keep for searches.
    if search_reads_for(hub.record.readers()) == 0 {
        hub.stop().await;
        return;
    }
    let most = bulk_reads_for(hub.record.readers());
    let running = Arc::new(AtomicUsize::new(0));
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = Arc::new(Mutex::new(held));
    let status: Vec<_> = (0..most + 12)
        .map(|_| {
            let (record, running, held) = (hub.record.clone(), running.clone(), held.clone());
            tokio::spawn(async move {
                record
                    .read_bulk("test.status", move |_| {
                        running.fetch_add(1, Ordering::SeqCst);
                        // Held until the test lets it go, or its sender is gone.
                        while matches!(held.lock().unwrap().recv_timeout(Duration::from_millis(5)), Err(RecvTimeoutError::Timeout)) {}
                        Ok(())
                    })
                    .await
            })
        })
        .collect();
    let began = Instant::now();
    while running.load(Ordering::SeqCst) < most {
        assert!(began.elapsed() < Duration::from_secs(10), "the status reads begin");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let args = json!({ "query": "zebra audit attestation", "before": T0, "limit": 3, "project": "Books" });
    let found = tokio::time::timeout(Duration::from_secs(10), search(&hub, &past, &asker, args)).await;
    let still = running.load(Ordering::SeqCst);
    drop(release);
    for read in status {
        read.await.unwrap().unwrap();
    }
    let (found, _, _) = found.expect("a search waits for no status read");
    assert_eq!(session_ids(&found), ["books-0", "books-1", "books-2"], "{found}");
    assert_eq!(still, most, "answered with every bulk place still held");
    hub.stop().await;
}

/// The search that timed out, on a record of `PILL_RECALL_THREADS` threads
/// (34,000 when unset), 1,400 past sessions of another project (under the
/// most a search keeps, so Books's three are still among them), and one
/// thread with 1,000 revisions about the words, all outside the range.
/// Prints what each took.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement on a large record"]
async fn measure_a_search_on_a_large_record() {
    let threads: i64 = std::env::var("PILL_RECALL_THREADS").ok().and_then(|n| n.parse().ok()).unwrap_or(34_000);
    let Started { scratch, hub, mut member } = start("recall-sift-large").await;
    let books = member.created("project.create", json!({ "name": "Books" }));
    let asker = member.created("thread.create", json!({ "title": "Asks", "project": books }));
    let busy = member.created("thread.create", json!({ "title": "Busy", "project": books, "short_desc": "Counting the herd." }));
    let like = member.created("thread.create", json!({ "title": "Like", "project": books, "short_desc": "One of many." }));
    let past = past_sessions(&scratch.dir.join("past.db"), &mut member, &books, 1_400);
    let config = (*hub.config).clone();
    drop(member);
    hub.stop().await;
    grow(&config.record_path(), &like, &busy, threads);
    let hub = Hub::start(config, Arc::new(ManualClock::at(T0))).await.unwrap();
    for (what, words, before) in [("sessions", "zebra audit attestation", T0), ("revisions", "giraffe", T0 - DAY)] {
        for limit in [3, 5, 100] {
            let (found, times, took) = search(&hub, &past, &asker, json!({ "query": words, "before": before, "limit": limit, "project": "Books" })).await;
            assert_eq!(session_ids(&found).len(), if what == "sessions" { 3 } else { 0 }, "{found}");
            println!("MEASURED {what} threads={threads} limit={limit} took_ms={} store_ms={} reads={} worst_op_ms={} sessions={} threads_found={}", took.as_millis(), times.store_ms, times.reads, times.worst_op_ms, session_ids(&found).len(), found["threads"].as_array().map_or(0, Vec::len));
        }
    }
    // As the hub was when it timed out: fourteen calls at once.
    let mut slowest = Duration::ZERO;
    let began = Instant::now();
    let args = json!({ "query": "zebra audit attestation", "before": T0, "limit": 3, "project": "Books" });
    let (hub_ref, past_ref, by) = (&hub, &past, asker.as_str());
    for (_, _, took) in futures_util::future::join_all((0..14).map(|_| search(hub_ref, past_ref, by, args.clone()))).await {
        slowest = slowest.max(took);
    }
    println!("MEASURED fourteen at once threads={threads} limit=3 slowest_ms={} all_ms={}", slowest.as_millis(), began.elapsed().as_millis());
    hub.stop().await;
}

/// Adds `threads` archived threads like `like` to a record at rest, each
/// about 3 KB, and 1,000 revisions about giraffes to `busy`, all from `T0`.
fn grow(record: &Path, like: &str, busy: &str, threads: i64) {
    let conn = rusqlite::Connection::open(record).unwrap();
    let columns = |table: &str| -> Vec<String> {
        let mut stmt = conn.prepare(&format!("SELECT name FROM pragma_table_info('{table}')")).unwrap();
        let names = stmt.query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        names
    };
    let copy = |table: &str, key: &str| {
        let names = columns(table);
        let values: Vec<String> = names
            .iter()
            .map(|name| match name.as_str() {
                name if name == key => "printf('thr_01JD%022d', 100000 + n)".to_owned(),
                "body" => "json_set(replace(body, ?1, printf('thr_01JD%022d', 100000 + n)), '$.state', 'archived', '$.title', printf('%.*c', 3000, 'x'))".to_owned(),
                "state" => "'archived'".to_owned(),
                "handle" => "NULL".to_owned(),
                "root_thread" => "printf('thr_01JD%022d', 100000 + n)".to_owned(),
                name => format!("\"{name}\""),
            })
            .collect();
        let quoted: Vec<String> = names.iter().map(|name| format!("\"{name}\"")).collect();
        conn.execute(
            &format!(
                "WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < ?2) INSERT INTO {table} ({}) SELECT {} FROM {table}, c WHERE \"{key}\" = ?1",
                quoted.join(", "),
                values.join(", ")
            ),
            rusqlite::params![like, threads],
        )
        .unwrap()
    };
    conn.execute_batch("BEGIN").unwrap();
    assert_eq!(copy("r_thread", "id") as i64, threads);
    assert_eq!(copy("thread_registry", "thread_id") as i64, threads);
    let by: String = conn.query_row("SELECT by_json FROM thread_registry_history WHERE thread_id = ?1 LIMIT 1", [busy], |row| row.get(0)).unwrap();
    for seq in 2..=1_001i64 {
        conn.execute(
            "INSERT INTO thread_registry_history (thread_id, seq, at, title, short_desc, by_json, reason) VALUES (?1, ?2, ?3, 'Giraffe', 'Counting the giraffe herd.', ?4, 'update')",
            rusqlite::params![busy, seq, T0, by],
        )
        .unwrap();
        conn.execute("INSERT INTO thread_registry_fts (thread_id, seq, title, short_desc, focus_paths) VALUES (?1, ?2, 'Giraffe', 'Counting the giraffe herd.', '')", rusqlite::params![busy, seq]).unwrap();
    }
    conn.execute_batch("COMMIT").unwrap();
}
