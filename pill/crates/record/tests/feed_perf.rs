//! The feed's whole read (`SqliteStore::rows_in`, what a device starting
//! afresh and the hub as it starts read of every collection) is one query a
//! kind: it keeps exactly the rows, in exactly the order, that weighing each
//! row on its own (`changes_since` from revision zero, the feed's `belongs`)
//! keeps; a record the size of a long-lived hub's is read whole in well
//! under the watchdog's patience; and the jobs and runs the record lets go
//! of leave what every device is told, from any revision, as it was.
//!
//! Run with `cargo test -p pill-record --test feed_perf`.

mod common;

use std::time::Instant;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, Retention, SqliteStore, JOBS_HELD, JOBS_RETAINED, RECALLS_HELD, RUNS_HELD, RUNS_KEPT_FOR, RUNS_RETAINED};
use rusqlite::types::Value as Sql;
use rusqlite::Connection;
use serde_json::{json, Value};

/// How long reading every collection whole may take, on a record the size
/// of the live one (`RecordRows::whole` says so past it, per collection).
const WHOLE_READ_MOST_MS: u128 = 2_000;

/// A test's folder, removed with everything in it when the test ends.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A store of its own in a file, so a second connection can plant rows in
/// it as an older hub, or a long life, left them; and its folder, gone
/// when the test ends. The folder comes first: bound first, it is dropped
/// last, once the store (and any connection bound after it) has closed its
/// files.
fn world(name: &str) -> (Scratch, World, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-feed-perf-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let scratch = Scratch(dir);
    (scratch, World::with(SqliteStore::open(&path).unwrap()), path)
}

/// A typed id whose order is not the order it was made in: `n` scattered
/// over the ULID's random part, so ties on a time are broken by an id
/// order that differs from the planting order.
fn id(prefix: &str, n: u64) -> String {
    let scattered = (u128::from(n).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5bd1_e995) & ((1u128 << 80) - 1);
    format!("{prefix}{}", ulid::Ulid::from_parts(1_700_000_000_000 + (n % 7), scattered))
}

/// Plants one row as the record keeps it.
fn plant(raw: &Connection, table: &str, id: &str, rev: i64, gone: bool, body: &Value, cols: &[(&str, Sql)]) {
    let mut names = vec!["id".to_owned(), "rev".to_owned(), "created_rev".to_owned(), "gone".to_owned(), "body".to_owned()];
    let mut values = vec![Sql::Text(id.to_owned()), Sql::Integer(rev), Sql::Integer(rev), Sql::Integer(i64::from(gone)), Sql::Text(body.to_string())];
    for (name, value) in cols {
        names.push(format!("\"{name}\""));
        values.push(value.clone());
    }
    // A job's thread and state stand beside its body, as every write of
    // one leaves them.
    if table == "r_job" {
        for name in ["thread", "state"] {
            names.push(name.to_owned());
            values.push(body[name].as_str().map_or(Sql::Null, |value| Sql::Text(value.to_owned())));
        }
    }
    let marks = vec!["?"; values.len()].join(", ");
    raw.prepare_cached(&format!("INSERT INTO {table} ({}) VALUES ({marks})", names.join(", ")))
        .unwrap()
        .execute(rusqlite::params_from_iter(values.iter()))
        .unwrap();
}

/// A copy of a row the record made, under a new id, with `body` fields and
/// `cols` columns set as given: every other column as the row had it.
fn clone_row(raw: &Connection, table: &str, from: &str, to: &str, gone: bool, body: &[(&str, Value)], cols: &[(&str, Sql)]) {
    let names: Vec<String> = raw
        .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let list = names.iter().map(|name| format!("\"{name}\"")).collect::<Vec<_>>().join(", ");
    let mut values: Vec<Sql> = raw
        .query_row(&format!("SELECT {list} FROM {table} WHERE id = ?"), [from], |row| (0..names.len()).map(|n| row.get::<_, Sql>(n)).collect())
        .unwrap();
    for (n, name) in names.iter().enumerate() {
        match name.as_str() {
            "id" => values[n] = Sql::Text(to.to_owned()),
            "gone" => values[n] = Sql::Integer(i64::from(gone)),
            "body" => {
                let Sql::Text(text) = &values[n] else { panic!("{table}: a body is text") };
                let mut parsed: Value = serde_json::from_str(text).unwrap();
                parsed["id"] = json!(to);
                for (field, value) in body {
                    parsed[*field] = value.clone();
                }
                values[n] = Sql::Text(parsed.to_string());
            }
            other => {
                if let Some((_, value)) = cols.iter().find(|(col, _)| *col == other) {
                    values[n] = value.clone();
                }
            }
        }
    }
    let marks = vec!["?"; values.len()].join(", ");
    raw.execute(&format!("INSERT INTO {table} ({list}) VALUES ({marks})"), rusqlite::params_from_iter(values.iter())).unwrap();
}

fn job_body(id: &str, thread: &str, at: i64, state: &str, pad: usize) -> Value {
    json!({
        "id": id, "thread": thread, "command": "cargo test -p pill-record", "state": state, "at": at,
        "log": "x".repeat(pad), "rev": 1, "created_rev": 1,
    })
}

fn run_body(id: &str, routine: &str, started: i64, ended: Option<i64>, result: Option<&str>, items: &[String], pad: usize) -> Value {
    json!({
        "id": id, "routine": routine, "started": started, "ended": ended, "result": result,
        "items": items, "summary": "y".repeat(pad), "rev": 1, "created_rev": 1,
    })
}

fn recall_body(id: &str, at: i64, by: &Value) -> Value {
    json!({ "id": id, "question": "what was decided?", "by": by, "at": at, "answer": "this", "rev": 1, "created_rev": 1 })
}

fn thing_body(id: &str, key: &str) -> Value {
    json!({ "id": id, "kind": "issue", "source": "test", "key": key, "rev": 1, "created_rev": 1 })
}

fn pr_body(id: &str, number: u64, state: Option<&str>, item: Option<&str>) -> Value {
    let mut body = json!({ "id": id, "git_account": id_of("gac_", 1), "repo": "pill-tech/pill", "number": number, "rev": 1, "created_rev": 1 });
    if let Some(state) = state {
        body["state"] = json!(state);
    }
    if let Some(item) = item {
        body["item"] = json!(item);
    }
    body
}

fn ask_body(id: &str, state: &str, by: &Value) -> Value {
    json!({ "id": id, "title": "Ship it?", "state": state, "parts": [], "raised": { "by": by, "at": START }, "rev": 1, "created_rev": 1 })
}

fn access_request_body(id: &str, thread: &str, state: &str) -> Value {
    json!({
        "id": id, "thread": thread, "place": { "kind": "home" }, "integration_id": "github",
        "requested_tier": "standard", "asked_tier": "standard", "reason": "to list pull requests",
        "state": state, "created_at": 1, "rev": 1, "created_rev": 1,
    })
}

fn id_of(prefix: &str, n: u64) -> String {
    id(prefix, n)
}

/// What the feed kept before it read each kind with one query: every row
/// `changes_since` from revision zero puts (each weighed on its own by
/// `belongs`), kind by kind in the collection's order and each kind's in
/// key order, as the old `rows_in` read them.
fn by_each_row(store: &SqliteStore, collection: SyncCollection) -> Vec<AnyRow> {
    let puts: Vec<AnyRow> = store
        .changes_since(collection, Revision::ZERO)
        .unwrap()
        .into_iter()
        .filter_map(|change| match change {
            Change::Put { row } => Some(row),
            Change::Gone { .. } => None,
        })
        .collect();
    let mut out = Vec::new();
    for kind in collection.kinds() {
        let mut of: Vec<AnyRow> = puts.iter().filter(|row| row.kind() == *kind).cloned().collect();
        of.sort_by_key(|row| row.key());
        out.extend(of);
    }
    out
}

fn keys(rows: &[AnyRow]) -> Vec<(RowKind, String)> {
    rows.iter().map(|row| (row.kind(), row.key())).collect()
}

fn count_of(rows: &[AnyRow], kind: RowKind) -> usize {
    rows.iter().filter(|row| row.kind() == kind).count()
}

/// The set-based read keeps exactly what weighing each row keeps, in the
/// same order: ties on a time broken by id, removed rows, closed, dropped
/// and parked items and their links and things, each group past what the
/// feed holds (recalls, a routine's runs, a thread's jobs), and pull
/// requests of every state with and without an item.
#[test]
fn the_set_based_read_keeps_exactly_what_each_rows_own_read_keeps() {
    let (_scratch, mut w, path) = world("equivalence");
    let p = w.project("Launch");
    let o = w.outcome(&p, "Ship it");
    let mut items = Vec::new();
    for (n, title) in ["Open one", "Later one", "Closed one", "Dropped one", "Gone one"].iter().enumerate() {
        let mut file = item_under(&o, title);
        file.things = vec![about(&format!("issue-{n}"))];
        items.push(w.file(w.member(), file).0);
    }
    let thread = w.thread(None, "Talk");
    w.ok(w.member(), Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "Built".into(), key: None, project: None, thread: None, supersedes: Vec::new() }));
    w.ok(w.member(), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: thread.clone() }, due_at: Some(w.now + DAY), event: None }));
    let by = serde_json::to_value(w.member()).unwrap();

    let raw = Connection::open(&path).unwrap();
    raw.execute_batch("BEGIN").unwrap();
    // Items in each state, written as the record writes them (column and
    // body agree); one removed.
    let set_item = |item: &ItemId, state: &str| {
        raw.execute("UPDATE r_item SET state = ?1, body = json_set(body, '$.state', ?1) WHERE id = ?2", rusqlite::params![state, item.as_str()]).unwrap();
    };
    set_item(&items[1], "later");
    set_item(&items[2], "closed");
    set_item(&items[3], "dropped");
    raw.execute("UPDATE r_item SET gone = 1 WHERE id = ?", [items[4].as_str()]).unwrap();
    for (n, state) in ["open", "later", "closed", "dropped"].iter().enumerate() {
        clone_row(&raw, "r_item", items[0].as_str(), &id_of("itm_", 100 + n as u64), false, &[("state", json!(state))], &[("state", Sql::Text((*state).into()))]);
    }
    clone_row(&raw, "r_item", items[0].as_str(), &id_of("itm_", 200), true, &[], &[]);
    // Things: linked to items in each state, by a removed link, to a
    // removed item, and to none.
    for (n, (item, link_gone)) in [(&items[0], false), (&items[1], false), (&items[2], false), (&items[3], false), (&items[4], false), (&items[0], true)].iter().enumerate() {
        let thing = id_of("thg_", 300 + n as u64);
        plant(&raw, "r_thing", &thing, 2, false, &thing_body(&thing, &format!("planted-{n}")), &[("key", Sql::Text(format!("planted-{n}")))]);
        let link = format!("{item}:{thing}");
        plant(&raw, "r_item_thing", &link, 2, *link_gone, &json!({ "item": item, "thing": thing, "rev": 2, "created_rev": 2 }), &[("item", Sql::Text(item.to_string())), ("thing", Sql::Text(thing.clone()))]);
    }
    let lonely = id_of("thg_", 399);
    plant(&raw, "r_thing", &lonely, 2, false, &thing_body(&lonely, "lonely"), &[("key", Sql::Text("lonely".into()))]);
    // Pull requests of every state (and none said), with no item, an item
    // in each state, a removed item and one never there; one removed.
    let missing = id_of("itm_", 999);
    let pr_items: Vec<Option<&str>> = vec![None, Some(items[0].as_str()), Some(items[1].as_str()), Some(items[2].as_str()), Some(items[3].as_str()), Some(items[4].as_str()), Some(missing.as_str())];
    let mut number = 0;
    for state in [None, Some("open"), Some("draft"), Some("merged"), Some("closed")] {
        for item in &pr_items {
            number += 1;
            let pr = id_of("prl_", 400 + number);
            plant(&raw, "r_pr_link", &pr, 3, false, &pr_body(&pr, number, state, *item), &[]);
        }
    }
    let gone_pr = id_of("prl_", 499);
    plant(&raw, "r_pr_link", &gone_pr, 3, true, &pr_body(&gone_pr, 999, Some("open"), None), &[]);
    // Notices and wakes in each state.
    let notice: String = raw.query_row("SELECT id FROM r_notice LIMIT 1", [], |row| row.get(0)).unwrap();
    clone_row(&raw, "r_notice", &notice, &id_of("ntc_", 1), false, &[("past", json!(true))], &[("past", Sql::Integer(1))]);
    clone_row(&raw, "r_notice", &notice, &id_of("ntc_", 2), false, &[("past", json!(false))], &[("past", Sql::Integer(0))]);
    clone_row(&raw, "r_notice", &notice, &id_of("ntc_", 3), true, &[], &[]);
    let wake: String = raw.query_row("SELECT id FROM r_wake LIMIT 1", [], |row| row.get(0)).unwrap();
    for (n, state) in ["pending", "fired", "cancelled"].iter().enumerate() {
        clone_row(&raw, "r_wake", &wake, &id_of("wak_", n as u64), false, &[("state", json!(state))], &[("state", Sql::Text((*state).into()))]);
    }
    // Recalls past what the feed holds, with ties on the time and some
    // of the newest removed.
    let recalls = RECALLS_HELD as u64 + 40;
    for n in 0..recalls {
        let recall = id_of("rcl_", n);
        let at = START + (n / 3) as i64;
        let gone = n % 17 == 0;
        plant(&raw, "r_recall", &recall, 4, gone, &recall_body(&recall, at, &by), &[("at", Sql::Integer(at))]);
    }
    // Runs of routines past what the feed holds, with ties and removed
    // rows, one routine under it, one at it exactly.
    for (r, count) in [(0u64, RUNS_HELD as u64 + 7), (1, 3), (2, RUNS_HELD as u64)] {
        let routine = id_of("rtn_", r);
        for n in 0..count {
            let run = id_of("run_", r * 1_000 + n);
            let started = START + (n / 2) as i64;
            plant(&raw, "r_run", &run, 5, n % 5 == 4, &run_body(&run, &routine, started, Some(started + 1), Some("ok"), &[], 8), &[]);
        }
    }
    // Jobs of threads past what the feed holds, with ties, removed rows
    // among the newest, one thread under it and one at it exactly.
    for (t, count) in [(0u64, JOBS_HELD as u64 + 9), (1, 4), (2, JOBS_HELD as u64)] {
        let thread = id_of("thr_", t);
        for n in 0..count {
            let job = id_of("job_", t * 1_000 + n);
            let at = START + (n / 3) as i64;
            let state = if n % 4 == 0 { "running" } else { "done" };
            plant(&raw, "r_job", &job, 6, n % 6 == 5, &job_body(&job, &thread, at, state, 16), &[]);
        }
    }
    // Asks and threads' requests for an integration, open and not; one
    // of each removed.
    for (n, (state, gone)) in [("open", false), ("answered", false), ("withdrawn", false), ("open", true)].iter().enumerate() {
        let ask = id_of("ask_", n as u64);
        plant(&raw, "r_ask", &ask, 7, *gone, &ask_body(&ask, state, &by), &[("state", Sql::Text((*state).into()))]);
    }
    for (n, (state, gone)) in [("open", false), ("answered", false), ("open", true)].iter().enumerate() {
        let request = id_of("irq_", n as u64);
        let asker = id_of("thr_", 50);
        plant(
            &raw,
            "r_integration_access_request",
            &request,
            7,
            *gone,
            &access_request_body(&request, &asker, state),
            &[("thread", Sql::Text(asker.clone())), ("integration_id", Sql::Text("github".into())), ("state", Sql::Text((*state).into()))],
        );
    }
    raw.execute_batch("COMMIT").unwrap();
    drop(raw);

    for collection in SyncCollection::ALL {
        let (_, set_based) = w.store.rows_in(collection).unwrap();
        let each = by_each_row(&w.store, collection);
        assert_eq!(keys(&set_based), keys(&each), "{collection:?}: the same rows in the same order");
        assert_eq!(set_based, each, "{collection:?}: the same rows, whole");
    }
    // Not vacuous: each group is cut to what the feed holds, and every
    // kind with a condition kept some rows and left some out.
    let (_, open) = w.store.rows_in(SyncCollection::Open).unwrap();
    assert_eq!(count_of(&open, RowKind::Recall), RECALLS_HELD as usize);
    assert_eq!(count_of(&open, RowKind::Run), RUNS_HELD as usize + 3 + 8, "{open:?}");
    assert_eq!(count_of(&open, RowKind::Job), JOBS_HELD as usize + 4 + 17);
    for kind in [RowKind::Item, RowKind::Thing, RowKind::ItemThing, RowKind::Wake, RowKind::Notice, RowKind::PrLink, RowKind::Ask, RowKind::IntegrationAccessRequest] {
        let kept = count_of(&open, kind);
        let all = w.store.rows(kind).unwrap().len();
        assert!(kept > 0 && kept < all, "{kind:?}: {kept} of {all} kept");
    }
}

/// A pull request is open to the feed's query exactly when `PrState::open`
/// says so, for every state there is: a state added later must be said in
/// the query too.
#[test]
fn every_pull_request_state_reads_open_as_pr_state_open_says() {
    let (_scratch, w, path) = world("pr-states");
    let raw = Connection::open(&path).unwrap();
    let states = [PrState::Open, PrState::Draft, PrState::Merged, PrState::Closed];
    for state in states {
        // Every state is listed above: a new one fails to build here.
        match state {
            PrState::Open | PrState::Draft | PrState::Merged | PrState::Closed => {}
        }
    }
    for (n, state) in states.iter().enumerate() {
        let pr = id_of("prl_", n as u64);
        let word = serde_json::to_value(state).unwrap();
        plant(&raw, "r_pr_link", &pr, 1, false, &pr_body(&pr, n as u64, word.as_str(), None), &[]);
    }
    let unsaid = id_of("prl_", 99);
    plant(&raw, "r_pr_link", &unsaid, 1, false, &pr_body(&unsaid, 99, None, None), &[]);
    drop(raw);
    let (_, open) = w.store.rows_in(SyncCollection::Open).unwrap();
    for (n, state) in states.iter().enumerate() {
        let pr = id_of("prl_", n as u64);
        let kept = open.iter().any(|row| row.kind() == RowKind::PrLink && row.key() == pr);
        assert_eq!(kept, state.open(), "{state:?}");
    }
    assert_eq!(PrState::default(), PrState::Open);
    assert!(open.iter().any(|row| row.key() == unsaid), "a link that says no state is open, as it reads");
}

/// A record the size of a long-lived hub's (10,000 jobs of ~2.5 KB over
/// 200 threads, 10,000 runs over 50 routines, 500 recalls, and items,
/// things and pull requests) is read whole in under two seconds.
#[test]
fn a_large_record_is_read_whole_in_under_two_seconds() {
    let (_scratch, mut w, path) = world("large");
    let p = w.project("Launch");
    let o = w.outcome(&p, "Ship it");
    let item = w.file(w.member(), item_under(&o, "Template")).0;
    let by = serde_json::to_value(w.member()).unwrap();
    let raw = Connection::open(&path).unwrap();
    raw.execute_batch("BEGIN").unwrap();
    for n in 0..10_000u64 {
        let job = id_of("job_", n);
        let thread = id_of("thr_", n % 200);
        let state = if n % 50 == 0 { "running" } else { "done" };
        plant(&raw, "r_job", &job, 2, false, &job_body(&job, &thread, START + n as i64, state, 2_300), &[]);
    }
    for n in 0..10_000u64 {
        let run = id_of("run_", n);
        let routine = id_of("rtn_", n % 50);
        let started = START + n as i64;
        plant(&raw, "r_run", &run, 2, false, &run_body(&run, &routine, started, Some(started + 5), Some("ok"), &[], 200), &[]);
    }
    for n in 0..500u64 {
        let recall = id_of("rcl_", n);
        let at = START + n as i64;
        plant(&raw, "r_recall", &recall, 2, false, &recall_body(&recall, at, &by), &[("at", Sql::Integer(at))]);
    }
    let states = ["open", "later", "closed", "dropped"];
    for n in 0..1_000u64 {
        let copy = id_of("itm_", n);
        let state = states[n as usize % states.len()];
        clone_row(&raw, "r_item", item.as_str(), &copy, false, &[("state", json!(state))], &[("state", Sql::Text(state.into()))]);
        if n % 2 == 0 {
            let thing = id_of("thg_", n);
            plant(&raw, "r_thing", &thing, 2, false, &thing_body(&thing, &format!("k-{n}")), &[("key", Sql::Text(format!("k-{n}")))]);
            plant(&raw, "r_item_thing", &format!("{copy}:{thing}"), 2, false, &json!({ "item": copy, "thing": thing, "rev": 2, "created_rev": 2 }), &[("item", Sql::Text(copy.clone())), ("thing", Sql::Text(thing.clone()))]);
            let pr = id_of("prl_", n);
            let pr_state = if n % 4 == 0 { "merged" } else { "open" };
            plant(&raw, "r_pr_link", &pr, 2, false, &pr_body(&pr, n, Some(pr_state), Some(copy.as_str())), &[]);
        }
    }
    raw.execute_batch("COMMIT").unwrap();
    drop(raw);

    let began = Instant::now();
    let mut counts = Vec::new();
    for collection in SyncCollection::ALL {
        let (_, rows) = w.store.rows_in(collection).unwrap();
        counts.push((collection, rows.len()));
        if collection == SyncCollection::Open {
            assert_eq!(count_of(&rows, RowKind::Job), 200 * JOBS_HELD as usize);
            assert_eq!(count_of(&rows, RowKind::Run), 50 * RUNS_HELD as usize);
            assert_eq!(count_of(&rows, RowKind::Recall), RECALLS_HELD as usize);
        }
    }
    let ms = began.elapsed().as_millis();
    eprintln!("feed_perf: rows_in over every collection of 10,000 jobs, 10,000 runs, 500 recalls and 1,000 items took {ms}ms: {counts:?}");
    // For comparison, the read of each row on its own.
    let began = Instant::now();
    let mut each = 0;
    for collection in SyncCollection::ALL {
        each += by_each_row(&w.store, collection).len();
    }
    eprintln!("feed_perf: changes_since(0) with each row weighed on its own took {}ms ({each} rows)", began.elapsed().as_millis());
    assert!(ms < WHOLE_READ_MOST_MS, "reading every collection whole took {ms}ms, past {WHOLE_READ_MOST_MS}ms");
}

/// What every device is told: the whole read, and the changes since each
/// revision from zero to the record's.
fn told(store: &SqliteStore) -> Vec<(Vec<AnyRow>, Vec<Vec<Change>>)> {
    let top = store.revision().0;
    SyncCollection::ALL
        .iter()
        .map(|collection| {
            let (_, rows) = store.rows_in(*collection).unwrap();
            let since = (0..=top).map(|rev| store.changes_since(*collection, Revision(rev)).unwrap()).collect();
            (rows, since)
        })
        .collect()
}

fn live(raw: &Connection, table: &str, group: &str, of: &str) -> i64 {
    raw.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE gone = 0 AND json_extract(body, '$.{group}') = ?"), [of], |row| row.get(0)).unwrap()
}

/// The record keeps each thread's newest `JOBS_RETAINED` jobs and each
/// routine's newest `RUNS_RETAINED` runs, and lets go of the older ones
/// that ended (a run once a day old), never a job or run still under way,
/// a routine's newest `ok` run nor its newest that touched items. What
/// every device is told, from every revision, is as it was; a second
/// prune lets go of nothing more.
#[test]
fn old_ended_jobs_and_runs_are_let_go_of_and_devices_are_told_the_same() {
    let (_scratch, mut w, path) = world("retention");
    // Revisions for the planted rows to carry, as rows written over time.
    for n in 0..12 {
        w.ok(w.member(), Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: format!("Built {n}"), key: None, project: None, thread: None, supersedes: Vec::new() }));
    }
    let top = w.store.revision().0 as i64;
    let rev_of = |n: u64| 1 + (n as i64 % top);
    let busy = id_of("thr_", 1);
    let quiet = id_of("thr_", 2);
    let routine = id_of("rtn_", 1);
    let old = w.now - 3 * RUNS_KEPT_FOR;
    let raw = Connection::open(&path).unwrap();
    raw.execute_batch("BEGIN").unwrap();
    // The busy thread: 160 jobs, the two oldest still under way.
    for n in 0..160u64 {
        let job = id_of("job_", n);
        let state = match n {
            0 => "running",
            1 => "queued",
            _ if n % 3 == 0 => "failed",
            _ => "done",
        };
        plant(&raw, "r_job", &job, rev_of(n), false, &job_body(&job, &busy, old + n as i64, state, 2_000), &[]);
    }
    // A quiet thread under what is kept.
    for n in 0..30u64 {
        let job = id_of("job_", 1_000 + n);
        plant(&raw, "r_job", &job, rev_of(n), false, &job_body(&job, &quiet, old + n as i64, "done", 100), &[]);
    }
    // The routine: 160 runs a few days old, the oldest still under way,
    // the only `ok` one and the only one that touched items deep among
    // them; and 30 more within the last day, past what is kept too.
    let touched = vec![id_of("itm_", 1)];
    for n in 0..160u64 {
        let run = id_of("run_", n);
        let started = old + n as i64;
        let (ended, result) = match n {
            0 => (None, None),
            5 => (Some(started + 1), Some("ok")),
            _ => (Some(started + 1), Some("failed")),
        };
        let items = if n == 6 { touched.clone() } else { Vec::new() };
        plant(&raw, "r_run", &run, rev_of(n), false, &run_body(&run, &routine, started, ended, result, &items, 500), &[]);
    }
    for n in 0..30u64 {
        let run = id_of("run_", 1_000 + n);
        let started = w.now - DAY / 2 - (30 - n as i64);
        plant(&raw, "r_run", &run, rev_of(n), false, &run_body(&run, &routine, started, Some(started + 1), Some("failed"), &[], 500), &[]);
    }
    raw.execute_batch("COMMIT").unwrap();

    let before = told(&w.store);

    let pruned = w.store.prune(&Retention::default(), w.now).unwrap();
    // Jobs: past the newest 100 of the busy thread, all but the two under way.
    let jobs_retired = 160 - JOBS_RETAINED as u64 - 2;
    // Runs: of the 190 the newest 100 are kept (the 30 of the last day and
    // 70 older); of the 90 older still, the one under way, the newest
    // `ok` and the newest that touched items stay.
    let runs_retired = 190 - RUNS_RETAINED as u64 - 3;
    assert_eq!((pruned.retired_jobs, pruned.retired_runs), (jobs_retired, runs_retired), "{pruned:?}");
    assert_eq!(live(&raw, "r_job", "thread", &busy), JOBS_RETAINED + 2);
    assert_eq!(live(&raw, "r_job", "thread", &quiet), 30, "a thread under what is kept keeps every job");
    assert_eq!(live(&raw, "r_run", "routine", &routine), RUNS_RETAINED + 3);
    for kept in [id_of("job_", 0), id_of("job_", 1)] {
        assert!(w.store.find::<Job>(&kept).unwrap().is_some(), "a job under way is kept");
    }
    for kept in [id_of("run_", 0), id_of("run_", 5), id_of("run_", 6)] {
        assert!(w.store.find::<Run>(&kept).unwrap().is_some(), "{kept} is kept");
    }
    let routine_id: RoutineId = routine.parse().unwrap();
    assert!(w.store.has_ok_run_of(&routine_id).unwrap(), "the routine has still run ok");
    assert_eq!(w.store.newest_filing_run_of(&routine_id).unwrap().map(|run| run.id.to_string()), Some(id_of("run_", 6)));
    assert!(w.store.find::<Job>(&id_of("job_", 2)).unwrap().is_none(), "an old ended job is let go of");
    // Each let go of is a marker, its body cut to what names it.
    let marker: String = raw.query_row("SELECT body FROM r_job WHERE id = ? AND gone = 1", [id_of("job_", 2)], |row| row.get(0)).unwrap();
    let marker: Value = serde_json::from_str(&marker).unwrap();
    assert_eq!((marker["thread"].as_str(), marker["state"].as_str()), (Some(busy.as_str()), Some("done")));
    let most: i64 = raw.query_row("SELECT MAX(length(body)) FROM r_job WHERE gone = 1", [], |row| row.get(0)).unwrap();
    assert!(most < 300, "the room an old job's output and command took is let go of: {most} bytes kept");
    // Devices are told exactly what they were, from every revision.
    assert_eq!(told(&w.store), before, "the feed is as it was");
    // Nothing more goes.
    assert_eq!(w.store.prune(&Retention::default(), w.now).unwrap().total(), 0);
    // A day on, the runs of the last day are old enough, but are among
    // the newest kept: still nothing.
    w.pass(DAY);
    assert_eq!(w.store.prune(&Retention::default(), w.now).unwrap().total(), 0);
    // New jobs push the oldest kept past what is kept: those go next.
    raw.execute_batch("BEGIN").unwrap();
    for n in 0..10u64 {
        let job = id_of("job_", 2_000 + n);
        plant(&raw, "r_job", &job, top, false, &job_body(&job, &busy, w.now + n as i64, "done", 100), &[]);
    }
    raw.execute_batch("COMMIT").unwrap();
    let pruned = w.store.prune(&Retention::default(), w.now).unwrap();
    assert_eq!((pruned.retired_jobs, pruned.retired_runs), (10, 0), "{pruned:?}");
    assert_eq!(live(&raw, "r_job", "thread", &busy), JOBS_RETAINED + 2, "bounded");
}

/// Only retirement: no command results, history or compaction.
fn retiring_only(at_most: usize) -> Retention {
    Retention { commands_for: None, events_for: None, history_for: None, at_most, ..Retention::default() }
}

/// A run a thread still there names (a queued message it sent, in
/// `routine_runs`, or the turn under way that is its, `turn_routine_run`)
/// is kept however old and however far past what is kept: the turn reads
/// it by its id when it begins or ends. One named only by a removed thread
/// is let go of.
#[test]
fn a_run_a_live_thread_names_is_kept() {
    let (_scratch, mut w, path) = world("named-runs");
    let live = w.thread(None, "Live");
    let removed = w.thread(None, "Removed");
    let routine = id_of("rtn_", 1);
    let old = w.now - 3 * RUNS_KEPT_FOR;
    let raw = Connection::open(&path).unwrap();
    raw.execute_batch("BEGIN").unwrap();
    // 110 old runs that ended: the 10 oldest are past what is kept.
    let past = 110u64;
    for n in 0..past {
        let run = id_of("run_", n);
        let started = old + n as i64;
        plant(&raw, "r_run", &run, 1, false, &run_body(&run, &routine, started, Some(started + 1), Some("failed"), &[], 50), &[]);
    }
    let name = |thread: &ThreadId, queued: &str, turn: &str| {
        raw.execute(
            "UPDATE r_thread SET body = json_set(body, '$.routine_runs', json(?1), '$.turn_routine_run', ?2, '$.turn', ?3) WHERE id = ?4",
            rusqlite::params![json!({ "msg_1": queued }).to_string(), turn, id_of("trn_", 1), thread.as_str()],
        )
        .unwrap();
    };
    name(&live, &id_of("run_", 1), &id_of("run_", 2));
    name(&removed, &id_of("run_", 3), &id_of("run_", 4));
    raw.execute("UPDATE r_thread SET gone = 1 WHERE id = ?", [removed.as_str()]).unwrap();
    raw.execute_batch("COMMIT").unwrap();

    let before = told(&w.store);
    let pruned = w.store.prune(&retiring_only(1_000), w.now).unwrap();
    assert_eq!((pruned.retired_jobs, pruned.retired_runs), (0, 10 - 2), "{pruned:?}");
    for kept in [1, 2] {
        assert!(w.store.find::<Run>(&id_of("run_", kept)).unwrap().is_some(), "run {kept}, named by a live thread, is kept");
    }
    for gone in [0, 3, 4, 5] {
        assert!(w.store.find::<Run>(&id_of("run_", gone)).unwrap().is_none(), "run {gone} is let go of");
    }
    assert_eq!(told(&w.store), before, "the feed is as it was");
    assert_eq!(w.store.prune(&retiring_only(1_000), w.now).unwrap().total(), 0);
}

/// A routine that opens a new thread for each run (`NewThread`, the
/// default) leaves `turn_routine_run` naming the run on every thread it
/// opened once that turn is over, idle or archived: the name only matters
/// while the turn may still end or have its message put back. So old runs
/// whose turns ended over a day ago are let go of like any, while one
/// whose turn still runs, or ended within the day, is kept; and a thread
/// whose name, turn or last turn is null holds nothing back.
#[test]
fn old_runs_of_a_new_thread_routine_go_once_their_turns_are_over() {
    let (_scratch, mut w, path) = world("new-thread-runs");
    let does = RoutineDoes::turn("Sum up the night.");
    let create = RoutineCreate { id: None, scope: Scope::Workspace, name: "Night notes".into(), note: String::new(), reads: None, when: RoutineWhen::Manual, does, settings: RoutineSettings::default(), gate: None };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    let thread_of = |w: &World, id: &ThreadId| w.store.find::<Thread>(id.as_str()).unwrap().unwrap();
    // The 10 oldest of 110 runs are past what is kept: the first's turn
    // still runs, the second's runs until the end, the third's thread is
    // archived once its turn is over, the rest are idle.
    let past = 10usize;
    let mut runs: Vec<(RunId, ThreadId)> = Vec::new();
    for n in 0..(RUNS_RETAINED as usize + past) {
        w.pass(2 * MINUTE);
        w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: routine.clone() }));
        let routine_row = w.store.find::<Routine>(routine.as_str()).unwrap().unwrap();
        let at = routine_row.last_thread.clone().expect("a new thread for the run");
        assert!(runs.iter().all(|(_, other)| other != &at), "run {n}: a new thread each run");
        let mut all: Vec<Run> = w.store.all::<Run>().unwrap().into_iter().filter(|r| r.routine == routine).collect();
        all.sort_by_key(|r| (r.started, r.id.to_string()));
        let run = all.pop().expect("its run").id;
        if thread_of(&w, &at).state != ThreadState::Running {
            w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: at.clone(), person_waiting: false, move_up_only_if_queued: false }));
        }
        let row = thread_of(&w, &at);
        assert_eq!((row.state, row.turn_routine_run.as_ref()), (ThreadState::Running, Some(&run)), "run {n}: its turn is the run's");
        // The message is handed to the node: only the turn names the run.
        // Said or not yet said by the hub, the message the turn takes.
        let took = row.may_take().expect("the turn took the run's message").to_owned();
        w.hub(Command::HubQueuedSent(QueuedOne { thread: at.clone(), message: took })).unwrap();
        assert!(thread_of(&w, &at).routine_runs.is_empty(), "run {n}: no queued message names it");
        if n >= 2 {
            w.hub(Command::HubTurnEnd(TurnEnd { thread: at.clone(), turn: row.turn.clone(), how: HowEnded::Completed, reason: None })).unwrap();
            let row = thread_of(&w, &at);
            assert_eq!((row.turn.as_ref(), row.turn_routine_run.as_ref()), (None, Some(&run)), "run {n}: the name outlasts the turn");
        }
        if n == 2 {
            w.ok(w.member(), Command::ThreadArchive(OnThread { thread: at.clone() }));
            assert_eq!(thread_of(&w, &at).state, ThreadState::Archived);
        }
        runs.push((run, at));
    }
    w.pass(2 * DAY);
    // The second run's turn ends now: its message may still be put back.
    let (_, long) = &runs[1];
    let turn = thread_of(&w, long).turn.clone();
    assert!(turn.is_some(), "its turn still runs");
    w.hub(Command::HubTurnEnd(TurnEnd { thread: long.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap();
    assert!(thread_of(&w, long).last_turn.as_ref().is_some_and(|over| over.at == w.now));

    let raw = Connection::open(&path).unwrap();
    // Threads written otherwise, with nulls where the record leaves a
    // field out: one whose name is null (in the list, a null would hold
    // every run), one whose turn is null and whose last turn is not there
    // (its turn let go of while it waited), one whose last turn is null.
    let set = |thread: &ThreadId, sql: &str| {
        raw.execute(&format!("UPDATE r_thread SET body = {sql} WHERE id = ?1"), [thread.as_str()]).unwrap();
    };
    set(&runs[3].1, "json_set(body, '$.turn_routine_run', json('null'))");
    set(&runs[4].1, "json_set(json_remove(body, '$.last_turn'), '$.turn', json('null'))");
    set(&runs[5].1, "json_set(body, '$.last_turn', json('null'))");

    let before = told(&w.store);
    let pruned = w.store.prune(&retiring_only(1_000), w.now).unwrap();
    assert_eq!((pruned.retired_jobs, pruned.retired_runs), (0, past as u64 - 2), "{pruned:?}");
    for (n, (run, _)) in runs.iter().enumerate() {
        let there = w.store.find::<Run>(run.as_str()).unwrap().is_some();
        let kept = n < 2 || n >= past;
        assert_eq!(there, kept, "run {n}");
    }
    assert_eq!(live(&raw, "r_run", "routine", routine.as_str()), RUNS_RETAINED + 2);
    assert_eq!(told(&w.store), before, "the feed is as it was");
    assert_eq!(w.store.prune(&retiring_only(1_000), w.now).unwrap().total(), 0);

    // A day on, the turn that ended now ended past what may still be put
    // back: its run goes too. The one under way stays.
    w.pass(DAY + MINUTE);
    let pruned = w.store.prune(&retiring_only(1_000), w.now).unwrap();
    assert_eq!(pruned.retired_runs, 1, "{pruned:?}");
    assert!(w.store.find::<Run>(runs[0].0.as_str()).unwrap().is_some(), "a run whose turn still runs is kept");
    assert!(w.store.find::<Run>(runs[1].0.as_str()).unwrap().is_none());
}

/// A backlog larger than one call's `at_most` is let go of a chunk at a
/// time, oldest first: `Pruned::full` says more waits after each full
/// chunk and not after the last, and the feed is as it was after each.
#[test]
fn a_backlog_is_retired_a_chunk_at_a_time_oldest_first() {
    let (_scratch, mut w, path) = world("chunks");
    let busy = id_of("thr_", 1);
    let old = w.now - 3 * RUNS_KEPT_FOR;
    let past = 30u64;
    let raw = Connection::open(&path).unwrap();
    raw.execute_batch("BEGIN").unwrap();
    for n in 0..(JOBS_RETAINED as u64 + past) {
        let job = id_of("job_", n);
        plant(&raw, "r_job", &job, 1, false, &job_body(&job, &busy, old + n as i64, "done", 50), &[]);
    }
    raw.execute_batch("COMMIT").unwrap();
    let before = told(&w.store);
    let chunk = 8usize;
    let mut retired = 0u64;
    let mut chunks = Vec::new();
    loop {
        let pruned = w.store.prune(&retiring_only(chunk), w.now).unwrap();
        assert_eq!(pruned.retired_runs, 0);
        // The oldest go first: every job older than the newest let go of
        // is gone too.
        retired += pruned.retired_jobs;
        for n in 0..past {
            let there = w.store.find::<Job>(&id_of("job_", n)).unwrap().is_some();
            assert_eq!(there, n >= retired, "job {n} after {retired} retired");
        }
        assert_eq!(told(&w.store), before, "the feed is as it was after each chunk");
        chunks.push((pruned.retired_jobs, pruned.full(chunk)));
        if !pruned.full(chunk) {
            break;
        }
    }
    assert_eq!(chunks, vec![(8, true), (8, true), (8, true), (6, false)]);
    assert_eq!(live(&raw, "r_job", "thread", &busy), JOBS_RETAINED);
}
