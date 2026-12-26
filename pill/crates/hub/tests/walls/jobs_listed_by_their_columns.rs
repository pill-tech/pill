//! Jobs are listed, and what waits in the queue is held to the thread of
//! its job, by the columns beside each job's body (`r_job`'s `thread` and
//! `state`, schema 20), never by the body: `record.rows` of `jobs` and of
//! `queue_entries` tell the member and a thread what the bodies say, for a
//! record this build writes and for one brought up from schema 19, and
//! nothing across a sealed wall.
//!
//! Run with `cargo test -p pill-hub --test walls jobs_listed_by_their_columns::`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use pill_hub::record::Record;
use pill_hub::registry::ReadWith;
use pill_hub::transcripts::{Grouping, Transcripts};
use pill_hub::ManualClock;
use pill_proto::{Actor, Command, Envelope, MemberId, Output, ThreadId};
use rusqlite::Connection;
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const STATES: [&str; 5] = ["queued", "running", "done", "failed", "stopped"];

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A record with no hub running on it, so no job in it moves.
struct World {
    record: Record,
    _transcripts: Transcripts,
    owner: MemberId,
    n: u32,
}

impl World {
    fn open(dir: &Path, owner: MemberId) -> World {
        let clock = Arc::new(ManualClock::at(T0));
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = Transcripts::open(&dir.join("transcripts.db"), grouping, pill_hub::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&dir.join("record.db"), transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        World { record, _transcripts: transcripts, owner, n: 0 }
    }

    fn me(&self) -> Actor {
        Actor::Member { member: self.owner.clone() }
    }

    async fn made(&mut self, actor: Actor, name: &str, args: Value) -> String {
        self.n += 1;
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
        match self.record.apply(Envelope::new(format!("c{}", self.n), actor, command)).await.unwrap_or_else(|why| panic!("{name}: {why}")).output {
            Output::Created { row } => row.id,
            _ => String::new(),
        }
    }

    /// The ids `actor` is told of a collection, asked as `more` says.
    async fn ids(&self, actor: &Actor, collection: &str, more: Value) -> BTreeSet<String> {
        let mut args = more;
        args["collection"] = json!(collection);
        args["limit"] = json!(1000);
        args["view"] = json!("full");
        let with = ReadWith { now: T0 + 60_000, transcripts: Some(&self._transcripts), past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        let answer = pill_hub::reads::read(&self.record, &with, actor, "record.rows", args.clone()).await.unwrap_or_else(|why| panic!("{args}: {why}"));
        let rows = answer["rows"].as_array().unwrap_or_else(|| panic!("no rows: {answer}"));
        rows.iter().map(|row| row["id"].as_str().or_else(|| row["who"]["job"].as_str()).unwrap_or_else(|| panic!("no job: {row}")).to_owned()).collect()
    }
}

/// The live jobs of these threads, in `state` if one is named, as their
/// bodies say.
fn said(path: &Path, threads: &[&str], state: Option<&str>) -> BTreeSet<String> {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn.prepare("SELECT id, json_extract(body, '$.thread'), json_extract(body, '$.state') FROM r_job WHERE gone = 0").unwrap();
    let rows = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))).unwrap();
    rows.map(Result::unwrap).filter(|(_, thread, of)| threads.contains(&thread.as_str()) && state.is_none_or(|state| state == of)).map(|(id, ..)| id).collect()
}

async fn assert_told_what_bodies_say(w: &World, path: &Path, launch: &str, builds: &str, audit: &str, when: &str) {
    let at = |thread: &str| Actor::Thread { thread: ThreadId::parse(thread).unwrap() };
    let readers = [(w.me(), vec![builds, audit]), (at(builds), vec![builds]), (at(audit), vec![audit])];
    for (reader, threads) in &readers {
        for state in [None, Some("no-such-state")].into_iter().chain(STATES.map(Some)) {
            let more = state.map_or(json!({}), |state| json!({ "state": state }));
            let want = said(path, threads, state);
            assert_eq!(want.is_empty(), state == Some("no-such-state"), "the premise: {when}: {state:?}");
            assert_eq!(w.ids(reader, "jobs", more).await, want, "{when}: {reader:?}: {state:?}");
        }
        // Held to a project the reader sees: it is its jobs' threads'. (One
        // it does not see is refused outright, before any job is read.)
        if threads.contains(&builds) {
            assert_eq!(w.ids(reader, "jobs", json!({ "project": launch })).await, said(path, &[builds], None), "{when}: {reader:?}");
        }
        for job in said(path, &[builds, audit], None) {
            let seen: BTreeSet<String> = said(path, threads, None).into_iter().filter(|id| *id == job).collect();
            assert_eq!(w.ids(reader, "jobs", json!({ "id": job })).await, seen, "{when}: {reader:?}: {job}");
        }
        // Every job waits in the queue, the removed ones too: a thread is
        // told those of the threads it sees (`About`'s jobs), the member
        // every one.
        let queued = w.ids(reader, "queue_entries", json!({})).await;
        assert!(queued.is_superset(&said(path, threads, None)), "{when}: {reader:?}: {queued:?}");
        if !matches!(reader, Actor::Member { .. }) {
            assert_eq!(queued, said(path, threads, None), "{when}: {reader:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn jobs_and_what_waits_are_told_by_their_columns_as_their_bodies_say() {
    let dir = Dir(std::env::temp_dir().join(format!("pill-hub-jobs-by-columns-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("record.db");
    let owner = pill_hub::record::init(&path, "A workspace", "Its owner", &ManualClock::at(T0)).unwrap();
    let mut w = World::open(&dir.0, owner.clone());
    let me = w.me();
    let launch = w.made(me.clone(), "project.create", json!({ "name": "Launch" })).await;
    let vault = w.made(me.clone(), "project.create", json!({ "name": "Vault" })).await;
    let sealed = w.made(me.clone(), "compartment.create", json!({ "name": "Sealed", "sealed": true })).await;
    w.made(me.clone(), "project.set_compartment", json!({ "project": vault, "compartment": sealed })).await;
    let builds = w.made(me.clone(), "thread.create", json!({ "project": launch, "title": "Builds" })).await;
    let audit = w.made(me.clone(), "thread.create", json!({ "project": vault, "title": "Audit" })).await;

    // On each side of the wall, a job in every state, one removed besides,
    // each written by the record's own commands and waiting in the queue.
    let mut jobs = Vec::new();
    for thread in [&builds, &audit] {
        for state in STATES.into_iter().chain(["done"]) {
            let job = w.made(me.clone(), "job.start", json!({ "thread": thread, "command": "make" })).await;
            let moves = match state {
                "queued" => vec![],
                "running" => vec!["running"],
                ended => vec!["running", ended],
            };
            for to in moves {
                w.made(Actor::Hub, "hub.job_state", json!({ "job": job, "state": to })).await;
            }
            jobs.push(job);
        }
    }
    let conn = Connection::open(&path).unwrap();
    conn.busy_timeout(Duration::from_secs(10)).unwrap();
    for (n, job) in jobs.iter().enumerate() {
        let who = json!({ "kind": "job", "job": job });
        let entry = json!({ "who": who, "waits_for": { "kind": "model", "model": "a-model" }, "entered_at": T0, "rev": 1, "created_rev": 1 });
        conn.execute("INSERT OR REPLACE INTO r_queue_entry (id, rev, created_rev, gone, body) VALUES (?1, 1, 1, 0, ?2)", [format!("job:{job}"), entry.to_string()]).unwrap();
        if n % 6 == 5 {
            conn.execute("UPDATE r_job SET gone = 1 WHERE id = ?1", [job]).unwrap();
        }
    }
    assert_told_what_bodies_say(&w, &path, &launch, &builds, &audit, "as written").await;
    drop(w);

    // Taken back to schema 19, as the build before left it, and opened.
    conn.execute_batch("DROP INDEX r_job_keys; ALTER TABLE r_job DROP COLUMN thread; ALTER TABLE r_job DROP COLUMN state; PRAGMA user_version = 19;").unwrap();
    drop(conn);
    let w = World::open(&dir.0, owner);
    assert_told_what_bodies_say(&w, &path, &launch, &builds, &audit, "brought up from schema 19").await;
}
