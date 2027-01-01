//! The history after a revision (`events_since`, what every reader catching
//! up and every member's unseen list reads) is read down `events_rev`, a
//! range of the index from that revision on, never a scan of every event
//! sorted again: its cost is the events after the revision, however long the
//! history. And it is still the history's own order, `seq` by `seq`, every
//! change's events together under its one revision.
//!
//! Run with `cargo test -p pill-record --test invariants events_since_plan::`.

use crate::common;

use common::*;
use pill_proto::*;
use pill_record::{RecordStore, SqliteStore};

/// SQLite's plan for `sql` read with `explain`, held to a walk of `index`:
/// a search of it, no scan of the table, no sort after.
fn walks(plan: &str, index: &str) {
    assert!(plan.contains(&format!("SEARCH events USING INDEX {index}")) || plan.contains(&format!("SEARCH events USING COVERING INDEX {index}")), "{plan}");
    assert!(!plan.contains("SCAN events"), "{plan}");
    assert!(!plan.contains("TEMP B-TREE"), "{plan}");
}

/// `sql` with its placeholders (`?1`, `?2`, ...) given these values, for
/// [`SqliteStore::explain`], which binds none: the last first, so `?1` is
/// never taken for the start of `?10`.
fn with_values(sql: &str, values: &[&str]) -> String {
    let mut out = sql.to_owned();
    for (n, value) in values.iter().enumerate().rev() {
        let at = format!("?{}", n + 1);
        assert!(out.contains(&at), "{sql} has no {at}");
        out = out.replace(&at, value);
    }
    assert!(!out.contains('?'), "{out} has a placeholder left");
    out
}

/// A history with changes of one event and of many, over several revisions.
fn history(w: &mut World) {
    for n in 0..3 {
        let project = w.project(&format!("Project {n}"));
        for m in 0..4 {
            w.outcome(&project, &format!("Outcome {n}.{m}"));
        }
        w.thread(Some(&project), &format!("Work {n}"));
    }
}

#[test]
fn events_since_walks_the_revision_index() {
    let store = SqliteStore::in_memory().unwrap();
    let sql = with_values(SqliteStore::events_since_sql(), &["5"]);
    let plan = store.explain(&sql).unwrap_or_else(|| panic!("a plan for {sql}"));
    walks(&plan, "events_rev");
}

/// With the history's statistics gathered (`ANALYZE`), SQLite still walks
/// the index rather than read every event and sort them.
#[test]
fn events_since_walks_the_revision_index_on_an_analyzed_history() {
    let dir = std::env::temp_dir().join(format!("pill-events-since-plan-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    history(&mut w);
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch("ANALYZE").unwrap();
    let plan: Vec<String> = raw
        .prepare(&format!("EXPLAIN QUERY PLAN {}", SqliteStore::events_since_sql()))
        .unwrap()
        .query_map([5_i64], |row| row.get::<_, String>(3))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    walks(&plan.join("; "), "events_rev");
    drop(raw);
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The other reads of whole events are equalities on an index's columns,
/// whose rows the index holds in `seq` order already: none of them scans or
/// sorts either. (The conditions are `read_events`' own callers'.)
#[test]
fn the_other_event_reads_walk_their_indexes() {
    let store = SqliteStore::in_memory().unwrap();
    const COLUMNS: &str = "SELECT seq, rev, at, actor, cause, kind, row_kind, row_id, detail FROM events";
    for (cond, values, index) in [
        // A command's replay: its events, by its id and revision.
        ("cause = ?1 AND rev = ?2", &["'c1'", "5"][..], None),
        // `events_of`: a row's events of one kind.
        ("row_kind = ?1 AND row_id = ?2 AND kind = ?3", &["'item'", "'itm_1'", "'item.filed'"][..], Some("events_row")),
    ] {
        let sql = with_values(&format!("{COLUMNS} WHERE {cond} ORDER BY seq"), values);
        let plan = store.explain(&sql).unwrap_or_else(|| panic!("a plan for {sql}"));
        match index {
            Some(index) => walks(&plan, index),
            None => {
                assert!(plan.contains("SEARCH events USING INDEX"), "{plan}");
                assert!(!plan.contains("SCAN events"), "{plan}");
                assert!(!plan.contains("TEMP B-TREE"), "{plan}");
            }
        }
    }
}

#[test]
fn events_since_is_the_history_in_its_own_order() {
    let mut w = World::new();
    history(&mut w);
    let all = w.store.events_since(Revision::ZERO).expect("the history reads");
    assert!(all.len() > 20, "a history of {} events", all.len());

    // Every event, `seq` by `seq` with none missed, under revisions that only
    // go up and never skip one.
    let mut last = Revision::ZERO;
    for (n, event) in all.iter().enumerate() {
        assert_eq!(event.seq, n as u64 + 1, "event {n} out of order");
        assert!(event.rev == last || event.rev == last.next(), "revision {:?} after {:?}", event.rev, last);
        last = event.rev;
    }
    assert_eq!(last, w.store.revision());

    // Changes of many events (the workspace's making, a project's) and of
    // several revisions.
    let revs: Vec<Revision> = {
        let mut revs: Vec<Revision> = all.iter().map(|e| e.rev).collect();
        revs.dedup();
        revs
    };
    assert!(revs.len() >= 10, "{} revisions", revs.len());
    assert!(revs.iter().any(|rev| all.iter().filter(|e| e.rev == *rev).count() > 1), "no change of many events");

    // From any revision, exactly the events after it, in the same order.
    for from in std::iter::once(Revision::ZERO).chain(revs.iter().copied()) {
        let since: Vec<(u64, Revision)> = w.store.events_since(from).unwrap().iter().map(|e| (e.seq, e.rev)).collect();
        let want: Vec<(u64, Revision)> = all.iter().filter(|e| e.rev > from).map(|e| (e.seq, e.rev)).collect();
        assert_eq!(since, want, "the events after {from:?}");
    }
    assert!(w.store.events_since(last).unwrap().is_empty());
}

/// What a hub starting again reads of one kind after the last event it
/// took (`events_of_kind_after`) walks the history's own key from that
/// number: no scan of every event, and no sort after.
#[test]
fn events_of_kind_after_walks_the_history_key() {
    let store = SqliteStore::in_memory().unwrap();
    let sql = with_values(SqliteStore::events_of_kind_after_sql(), &["5", "'thread.steered'", "256"]);
    let plan = store.explain(&sql).unwrap_or_else(|| panic!("a plan for {sql}"));
    assert!(plan.contains("SEARCH events USING INTEGER PRIMARY KEY"), "{plan}");
    assert!(!plan.contains("SCAN events"), "{plan}");
    assert!(!plan.contains("TEMP B-TREE"), "{plan}");
}

/// Exactly that kind's events after the number, in the history's order,
/// at most as many as asked; and the history's last number.
#[test]
fn events_of_kind_after_is_that_kind_in_order() {
    let mut w = World::new();
    history(&mut w);
    let all = w.store.events_since(Revision::ZERO).unwrap();
    assert_eq!(w.store.last_seq().unwrap(), all.last().unwrap().seq);
    let kind = all.iter().map(|e| e.kind).find(|kind| all.iter().filter(|e| e.kind == *kind).count() >= 3).expect("a kind of several events");
    let of_kind: Vec<u64> = all.iter().filter(|e| e.kind == kind).map(|e| e.seq).collect();
    for from in [0, of_kind[0], of_kind[1], *of_kind.last().unwrap()] {
        let read: Vec<u64> = w.store.events_of_kind_after(kind, from, 1_000).unwrap().iter().map(|e| e.seq).collect();
        let want: Vec<u64> = of_kind.iter().copied().filter(|seq| *seq > from).collect();
        assert_eq!(read, want, "{kind:?} after {from}");
    }
    let two: Vec<u64> = w.store.events_of_kind_after(kind, 0, 2).unwrap().iter().map(|e| e.seq).collect();
    assert_eq!(two, of_kind[..2], "at most as many as asked");
    assert_eq!(SqliteStore::in_memory().unwrap().last_seq().unwrap(), 0, "none: 0");
}
