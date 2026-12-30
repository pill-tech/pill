//! #46938: the hub runner's reads that once took every row of a kind (every
//! item for a pickup's fence, every past-session folder on a node's coming
//! and going, every running or queued thread whole for a sweep that reads
//! each again by its key) read only what they need, through an index, and
//! answer as the whole read did.

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, SqliteStore};
use rusqlite::Connection;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-runner-index-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A record made new, with `sql` written into it underneath the store.
fn record_with(name: &str, sql: &str) -> (PathBuf, PathBuf) {
    let dir = folder(name);
    let path = dir.join("record.db");
    drop(SqliteStore::open(&path).unwrap());
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(sql).unwrap();
    drop(conn);
    (dir, path)
}

fn plan(path: &Path, sql: &str) -> Vec<String> {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
    let nulls = vec![rusqlite::types::Null; stmt.parameter_count()];
    stmt.query_map(rusqlite::params_from_iter(nulls), |row| row.get::<_, String>(3)).unwrap().collect::<Result<_, _>>().unwrap()
}

fn no_full_scan(steps: &[String]) -> bool {
    !steps.iter().any(|step| step.starts_with("SCAN ") && !step.contains("VIRTUAL TABLE"))
}

fn thread(n: char) -> ThreadId {
    format!("thr_01M9K3NH02N5Z28C400CYWZF1{n}").parse().unwrap()
}

fn node(n: char) -> NodeId {
    NodeId::parse(&format!("nod_01M9K3NH02N5Z28C400CYWZF1{n}")).unwrap()
}

/// What every item's `past_claims` says, read whole: the newest end of
/// each thread's claims (`limit_watch::claims_ended_at` on the hub).
fn ended_by_reading_all(path: &Path) -> HashMap<String, i64> {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn
        .prepare("SELECT json_extract(p.value, '$.thread'), MAX(json_extract(p.value, '$.ended_at')) FROM r_item i, json_each(i.body, '$.past_claims') p WHERE i.gone = 0 GROUP BY 1")
        .unwrap();
    stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap()
}

#[test]
fn claim_ends_since_a_time_are_read_through_the_newest_end_alone() {
    let (a, b, c) = (thread('1'), thread('2'), thread('3'));
    let past = |entries: &[(&ThreadId, i64)]| {
        let list: Vec<String> = entries.iter().map(|(t, at)| format!("json_object('thread', '{t}', 'role', '', 'ended_how', 'released', 'ended_at', {at}, 'round', 0)")).collect();
        format!("json_object('past_claims', json_array({}))", list.join(", "))
    };
    let sql = format!(
        "INSERT INTO r_item (id, rev, created_rev, body, state) VALUES \
           ('itm_old', 1, 1, {}, 'closed'), \
           ('itm_mixed', 1, 1, {}, 'open'), \
           ('itm_recent', 1, 1, {}, 'closed'), \
           ('itm_none', 1, 1, json_object('title', 'never claimed'), 'open'); \
         INSERT INTO r_item (id, rev, created_rev, gone, body, state) VALUES ('itm_gone', 1, 1, 1, {}, 'closed');",
        past(&[(&a, 100), (&b, 200)]),
        // `a`'s newer end here sits behind `c`'s, newer still.
        past(&[(&b, 300), (&a, 1_000), (&c, 1_200)]),
        past(&[(&b, 1_500)]),
        past(&[(&a, 9_000)]),
    );
    let (dir, path) = record_with("claim-ends", &sql);
    let store = SqliteStore::open(&path).unwrap();
    let all = [a.clone(), b.clone(), c.clone()];
    let whole = ended_by_reading_all(&path);

    for since in [0, 100, 150, 1_000, 1_001, 1_200, 1_500, 1_501] {
        let ended = store.claims_ended_since(&all, since).unwrap();
        for t in &all {
            // A thread's newest end at or after `since` is read exactly as
            // the whole read says it; one older than that is not there.
            let want = whole.get(t.as_str()).copied().filter(|at| *at >= since);
            assert_eq!(ended.get(t).copied(), want, "{t} since {since}");
        }
    }
    // Only the threads asked for; a removed item says nothing.
    let only_b = store.claims_ended_since(std::slice::from_ref(&b), 0).unwrap();
    assert_eq!(only_b, HashMap::from([(b.clone(), 1_500)]));
    assert!(store.claims_ended_since(&[], 0).unwrap().is_empty());

    // In one snapshot with the threads' open claims (none here).
    let (items, ended) = store.pickup_claims(&all, Some((std::slice::from_ref(&a), 500))).unwrap();
    assert!(items.is_empty());
    assert_eq!(ended, Some(HashMap::from([(a.clone(), 1_000)])));
    let (_, unread) = store.pickup_claims(&all, None).unwrap();
    assert_eq!(unread, None, "never read where not asked");

    // Searched by the index on an item's newest end, never every item.
    let steps = plan(&path, "SELECT json_extract(p.value, '$.thread'), MAX(json_extract(p.value, '$.ended_at')) \
         FROM r_item i, json_each(i.body, '$.past_claims') p \
         WHERE i.gone = 0 AND json_extract(i.body, '$.past_claims[#-1].ended_at') >= ?1 \
         AND json_extract(p.value, '$.ended_at') >= ?1 GROUP BY 1");
    assert!(steps.iter().any(|step| step.starts_with("SEARCH i USING INDEX r_item_j5 (<expr>>?)")), "{steps:?}");
    assert!(no_full_scan(&steps), "{steps:?}");
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A live record from the build before the index on an item's newest ended
/// claim opens as it was: the index is made over the rows it holds, after
/// the ones already there, at the same revision, and the claims that ended
/// in it are found. Opened again, nothing changes.
#[test]
fn a_record_from_before_gains_the_claim_end_index_over_its_rows() {
    let a = thread('1');
    let (dir, path) = record_with(
        "claim-ends-upgrade",
        &format!(
            "DROP INDEX r_item_j5; \
             INSERT INTO r_item (id, rev, created_rev, body, state) VALUES \
               ('itm_ended', 1, 1, json_object('past_claims', json_array(json_object('thread', '{a}', 'ended_at', 700))), 'closed'), \
               ('itm_none', 1, 1, json_object('title', 'never claimed'), 'open');"
        ),
    );
    let indexes = || -> Vec<(String, String)> {
        let conn = Connection::open(&path).unwrap();
        let mut stmt = conn.prepare("SELECT name, sql FROM sqlite_master WHERE type = 'index' AND name GLOB 'r_item_j*' ORDER BY name").unwrap();
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap()
    };
    let before = indexes();
    assert!(!before.is_empty() && before.iter().all(|(name, _)| name != "r_item_j5"), "{before:?}");
    let mut revision = None;
    for _ in 0..2 {
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.claims_ended_since(std::slice::from_ref(&a), 700).unwrap(), HashMap::from([(a.clone(), 700)]));
        assert_eq!(*revision.get_or_insert(store.revision()), store.revision());
        drop(store);
        let after = indexes();
        assert_eq!(after[..before.len()], before[..], "those already there are left as they were");
        assert_eq!(after.len(), before.len() + 1);
        assert_eq!(after.last().map(|(name, _)| name.as_str()), Some("r_item_j5"));
        pill_record::verify_schema(&Connection::open(&path).unwrap()).unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_nodes_session_sources_are_read_by_their_key_range() {
    let (one, two) = (node('A'), node('B'));
    let source = |n: &NodeId, path: &str| {
        let body = serde_json::json!({ "node": n.to_string(), "path": path, "format": { "kind": "open" }, "rev": 1, "created_rev": 1 });
        format!("('{n}:{path}', 1, 1, '{body}')")
    };
    let gone = |n: &NodeId, path: &str| {
        let body = serde_json::json!({ "node": n.to_string(), "path": path, "format": { "kind": "open" }, "rev": 1, "created_rev": 1 });
        format!("('{n}:{path}', 1, 1, 1, '{body}')")
    };
    let sql = format!(
        "INSERT INTO r_source (id, rev, created_rev, body) VALUES {}, {}, {}; \
         INSERT INTO r_source (id, rev, created_rev, gone, body) VALUES {};",
        source(&one, "/a"),
        source(&one, "/b:c"),
        source(&two, "/a"),
        gone(&one, "/gone"),
    );
    let (dir, path) = record_with("session-sources", &sql);
    let store = SqliteStore::open(&path).unwrap();
    let mut paths: Vec<String> = store.session_sources_of(&one).unwrap().into_iter().map(|row| row.path).collect();
    paths.sort();
    assert_eq!(paths, ["/a", "/b:c"]);
    let theirs: Vec<SessionSource> = store.session_sources_of(&two).unwrap();
    assert_eq!(theirs.len(), 1);
    assert_eq!(theirs[0].node, two);
    assert!(store.session_sources_of(&node('C')).unwrap().is_empty());
    let steps = plan(&path, "SELECT body FROM r_source WHERE gone = 0 AND (id >= ?1 AND id < ?2)");
    assert!(steps.iter().any(|step| step.starts_with("SEARCH r_source USING PRIMARY KEY (id>? AND id<?)")), "{steps:?}");
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn running_and_queued_thread_ids_are_read_without_their_rows() {
    let (running, queued, both, idle, removed) = (thread('1'), thread('2'), thread('3'), thread('4'), thread('5'));
    let sql = format!(
        "INSERT INTO r_thread (id, rev, created_rev, body, state) VALUES \
           ('{running}', 1, 1, json_object('queued', json_array()), 'running'), \
           ('{queued}', 1, 1, json_object('queued', json_array(json_object('id', 'm1'))), 'warm'), \
           ('{both}', 1, 1, json_object('queued', json_array(json_object('id', 'm2'))), 'running'), \
           ('{idle}', 1, 1, json_object('queued', json_array()), 'asleep'), \
           ('not-a-thread-id', 1, 1, json_object('queued', json_array()), 'running'); \
         INSERT INTO r_thread (id, rev, created_rev, gone, body, state) VALUES \
           ('{removed}', 1, 1, 1, json_object('queued', json_array(json_object('id', 'm3'))), 'running');"
    );
    let (dir, path) = record_with("thread-ids", &sql);
    let store = SqliteStore::open(&path).unwrap();
    let mut ids = store.running_thread_ids().unwrap();
    ids.sort();
    assert_eq!(ids, [running.clone(), both.clone()], "running, not removed; an id that does not parse passed over");
    let mut ids = store.queued_thread_ids().unwrap();
    ids.sort();
    assert_eq!(ids, [queued.clone(), both.clone()]);
    assert_eq!(store.thread_ids_present(&[idle.clone(), removed.clone(), thread('6'), running.clone()]).unwrap(), [idle.clone(), running.clone()]);
    for sql in ["SELECT id FROM r_thread WHERE gone = 0 AND (state = 'running')", "SELECT id FROM r_thread WHERE gone = 0 AND (json_array_length(body, '$.queued') > 0)"] {
        let steps = plan(&path, sql);
        assert!(steps.iter().any(|step| step.starts_with("SEARCH r_thread USING ")), "{sql}: {steps:?}");
        assert!(no_full_scan(&steps), "{sql}: {steps:?}");
    }
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Claims ended through the record's own commands (a release, then a close
/// by another thread: `Item::push_past_claim`, written as the store writes
/// an item) are found as hand-written rows are: a thread's end behind a
/// newer one of another thread's on the same item, and its still-open claim
/// on another item read in the same snapshot.
#[test]
fn claims_ended_through_the_records_own_commands_are_found() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let scope = Scope::Project { project: launch.clone() };
    let writer = w.role("Writer", |r| r.scope = scope);
    let file = |w: &mut World, title: &str| {
        let mut file = item_under(&kit, title);
        file.holder = Some(Holder::Agent { role: None });
        file.auto_dispatch = Some(false);
        w.file(w.member(), file).0
    };
    let (text, notes) = (file(&mut w, "Write the release text"), file(&mut w, "Write the notes"));
    let (one, two) = (w.thread_in(&launch, &writer, "Writer one"), w.thread_in(&launch, &writer, "Writer two"));

    w.claim(&one, &text, HOUR).unwrap();
    let released = w.now;
    w.ok(World::agent(&one), Command::ItemRelease(ItemRelease { item: text.clone(), note: Some("over to someone else".into()) }));
    w.pass(MINUTE);
    w.claim(&two, &text, HOUR).unwrap();
    w.pass(MINUTE);
    let closed = w.now;
    w.ok(
        World::agent(&two),
        Command::ItemClose(ItemClose { retention_sources: Default::default(), item: text.clone(), proof: ProofOf::Manual { note: "sent".into() }, version: None, epoch: None, result: None, tags: Vec::new() }),
    );
    w.claim(&one, &notes, HOUR).unwrap();
    let past: Vec<(ThreadId, Millis)> = w.item(&text).past_claims.iter().map(|p| (p.thread.clone(), p.ended_at)).collect();
    assert_eq!(past, [(one.clone(), released), (two.clone(), closed)], "the premise: one's end behind two's");

    let both = [one.clone(), two.clone()];
    let ended = w.store.claims_ended_since(&both, released).unwrap();
    assert_eq!(ended, HashMap::from([(one.clone(), released), (two.clone(), closed)]));
    let ended = w.store.claims_ended_since(&both, released + 1).unwrap();
    assert_eq!(ended, HashMap::from([(two.clone(), closed)]), "one's end is older than that");

    let (items, ended) = w.store.pickup_claims(&both, Some((std::slice::from_ref(&one), released))).unwrap();
    let open: Vec<(ItemId, Option<ThreadId>)> = items.iter().map(|i| (i.id.clone(), i.claim.as_ref().map(|c| c.thread.clone()))).collect();
    assert_eq!(open, [(notes.clone(), Some(one.clone()))], "its open claim, in the same read");
    assert_eq!(ended, Some(HashMap::from([(one.clone(), released)])));
}
