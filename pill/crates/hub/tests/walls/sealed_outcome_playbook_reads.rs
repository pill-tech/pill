//! An outcome a thread reads is told the thread that keeps it and the
//! playbook it started from only where the thread sees each (`#9129` N1,
//! `#12882` N1): `record.rows` listed, by `id` and with `fields` alike.
//!
//! - An open outcome kept by a straddler (an open project's Hive thread
//!   under a sealed thread) is read by the open project's threads with no
//!   `keeper`: the straddler's id, which no other read gives them, is not
//!   named. One kept by a thread they see names it.
//! - A sealed outcome started from a legacy workspace playbook is read by
//!   its own compartment's threads with no `playbook`: sealed work does not
//!   see what is outside projects (`Viewer::sees_playbook`). Its keeper, a
//!   thread of the compartment, is named.
//! - A straddler reads no project's outcomes at all.
//! - The member reads every one whole.
//!
//! `itm_01M9NNK5R289DMMZ0RGVQRGK2K`, `itm_01M9TYR3DP13R03TQ8V0ZNA3AF`.
//!
//! Run with `cargo test -p pill-hub --test walls sealed_outcome_playbook_reads::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::ThreadId;
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const HARNESS: &str = "a-harness";

struct Started {
    _scratch: Scratch,
    hub: Hub,
    member: Client,
}

async fn start(name: &str) -> Started {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness(HARNESS);
    Started { _scratch: scratch, hub, member }
}

fn as_thread(hub: &Hub, thread: &str) -> Client {
    connect_thread(hub, &ThreadId::parse(thread).unwrap(), T0)
}

fn read(client: &mut Client, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "read", "name": "record.rows", "args": args }));
    assert_eq!(answer["ok"], true, "record.rows {args}: {answer}");
    answer["result"].clone()
}

fn rows(answer: &Value) -> Vec<Value> {
    answer["rows"].as_array().unwrap_or_else(|| panic!("no rows: {answer}")).clone()
}

/// The outcome `id` as `client` reads it each way: in the list of every
/// outcome, by its id, and with only the fields asked. None where it is
/// not read.
fn told(client: &mut Client, id: &str) -> [Option<Value>; 3] {
    let find = |rows: Vec<Value>| rows.into_iter().find(|row| row["id"] == id);
    let listed = find(rows(&read(client, json!({ "collection": "outcomes", "state": "all", "view": "full", "limit": 500 }))));
    let one = client.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "outcomes", "id": id, "state": "all", "view": "full" } }));
    let by_id = if one["ok"] == true { find(rows(&one["result"])) } else { None };
    let fields = find(rows(&read(client, json!({ "collection": "outcomes", "state": "all", "fields": ["id", "title", "keeper", "playbook"], "limit": 500 }))));
    [listed, by_id, fields]
}

/// Every way `client` reads the outcome `id` names `keeper` and
/// `playbook` as given (none: not named at all), and never `hidden`.
fn reads_as(client: &mut Client, id: &str, keeper: Option<&str>, playbook: Option<&str>, hidden: &[&str], who: &str) {
    for (row, how) in told(client, id).into_iter().zip(["listed", "by its id", "with fields"]) {
        let row = row.unwrap_or_else(|| panic!("{who} reads the outcome {id} {how}"));
        assert_eq!(row.get("keeper").and_then(Value::as_str), keeper, "{who}, {how}: its keeper: {row}");
        assert_eq!(row.get("playbook").and_then(Value::as_str), playbook, "{who}, {how}: its playbook: {row}");
        for word in hidden {
            assert!(!row.to_string().contains(word), "{who}, {how}: names `{word}`: {row}");
        }
    }
}

fn unread(client: &mut Client, id: &str, who: &str) {
    for (row, how) in told(client, id).into_iter().zip(["listed", "by its id", "with fields"]) {
        assert!(row.is_none(), "{who} reads the outcome {id} {how}: {row:?}");
    }
}

fn steps() -> Value {
    json!([{ "title": "Look", "closes_on": { "kind": "manual" } }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_outcome_names_only_the_keeper_and_playbook_its_reader_sees() {
    let Started { _scratch, hub, mut member } = start("sealed-outcome-keeper-playbook").await;
    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let vault = member.created("project.create", json!({ "name": "Client A" }));
    let print = member.created("thread.create", json!({ "project": launch, "title": "Print run", "harness": HARNESS }));
    let talk = member.created("thread.create", json!({ "project": launch, "title": "The press kit", "harness": HARNESS }));
    let clause = member.created("thread.create", json!({ "project": vault, "title": "Clause review", "harness": HARNESS }));
    // An open project's thread under the sealed one: it straddles the wall.
    let straddler = member.created("thread.create", json!({ "project": launch, "title": "Launch, from Client A", "parent": { "thread": clause, "as": "helper" }, "harness": HARNESS }));

    let launch_book = member.created("playbook.create", json!({ "scope": { "kind": "project", "project": launch }, "name": "Launch steps", "steps": steps() }));
    let legacy = member.created("playbook.create", json!({ "scope": { "kind": "project", "project": vault }, "name": "Old steps", "steps": steps() }));

    // Kept by the straddler, and by a thread the launch sees; a sealed one
    // kept by its own thread.
    let posters = member.created("outcome.create", json!({ "project": launch, "title": "Posters" }));
    let flyers = member.created("outcome.create", json!({ "project": launch, "title": "Flyers" }));
    let contract = member.created("outcome.create", json!({ "project": vault, "title": "Contract" }));
    for (outcome, keeper) in [(&posters, &straddler), (&flyers, &talk), (&contract, &clause)] {
        member.done("outcome.hand_over", json!({ "outcome": outcome, "to": keeper, "why": "It runs this." }));
    }
    // Sealed before any step is filed: a step is an agent's to do, so filing
    // it opens a hidden Hive worker, and once that one's turn began
    // (`gather_ms` after, in real time) the vault could not be sealed.
    let sealed = member.created("compartment.create", json!({ "name": "Vault", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    for (outcome, book) in [(&posters, &launch_book), (&flyers, &launch_book), (&contract, &legacy)] {
        member.done("playbook.file", json!({ "playbook": book, "outcome": outcome, "title": "Go" }));
    }
    // The vault's playbook as a record from before project scopes keeps
    // it: the workspace's.
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
    let changed = raw.execute("UPDATE r_playbook SET body = json_set(body, '$.scope', json(?1)) WHERE id = ?2", rusqlite::params![json!({ "kind": "workspace" }).to_string(), legacy]).unwrap();
    assert_eq!(changed, 1, "the premise: the playbook is there");
    drop(raw);

    // The launch's own threads: the straddler is not named; the rest is.
    for (reader, who) in [(&print, "a launch thread"), (&talk, "the launch's other keeper")] {
        let mut client = as_thread(&hub, reader);
        reads_as(&mut client, &posters, None, Some(&launch_book), &[&straddler], who);
        reads_as(&mut client, &flyers, Some(&talk), Some(&launch_book), &[], who);
        unread(&mut client, &contract, who);
    }
    // The vault's own thread: a workspace playbook is not named to sealed
    // work, its own keeper is.
    let mut clause_client = as_thread(&hub, &clause);
    reads_as(&mut clause_client, &contract, Some(&clause), None, &[&legacy], "the vault's thread");
    for outcome in [&posters, &flyers] {
        unread(&mut clause_client, outcome, "the vault's thread");
    }
    // A straddler reads no project's outcome.
    let mut straddling = as_thread(&hub, &straddler);
    for outcome in [&posters, &flyers, &contract] {
        unread(&mut straddling, outcome, "the straddler");
    }
    // The member reads every one whole.
    reads_as(&mut member, &posters, Some(&straddler), Some(&launch_book), &[], "the member");
    reads_as(&mut member, &flyers, Some(&talk), Some(&launch_book), &[], "the member");
    reads_as(&mut member, &contract, Some(&clause), Some(&legacy), &[], "the member");
    hub.stop().await;
}
