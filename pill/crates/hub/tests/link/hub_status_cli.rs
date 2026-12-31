//! `hub.status` tells the member how to reach this hub from a shell on its
//! machine (`cli`: the CLI it runs as and its folder, what `pill-hub --data`
//! names), so the setup guide's agent prompt runs as written; a thread is
//! never told. It tells whether Memory's search index is in use as well,
//! which damage to the record can put out of use.
//!
//! Run with `cargo test -p pill-hub --test link hub_status_cli::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::ThreadId;
use serde_json::json;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hub_status_tells_the_member_its_cli_and_never_a_thread() {
    let scratch = Scratch::new("hub-status-cli");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    let mine = member.ask(json!({ "do": "read", "name": "hub.status", "args": {} }));
    assert_eq!(mine["ok"], true, "{mine}");
    let cli = &mine["result"]["cli"];
    assert_eq!(cli["data"], hub.config.data.display().to_string(), "the hub's own folder: {mine}");
    assert!(cli["bin"].as_str().is_some_and(|b| !b.is_empty()), "the CLI it runs as: {mine}");

    let project = member.created("project.create", json!({ "name": "Engineering" }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Work" }));
    let mut worker = connect_thread(&hub, &ThreadId::parse(&thread).unwrap(), t0);
    let theirs = worker.ask(json!({ "do": "read", "name": "hub.status", "args": {} }));
    assert_eq!(theirs["ok"], true, "{theirs}");
    assert!(theirs["result"].get("cli").is_none(), "a thread is never told the hub's folder: {theirs}");
}

/// A hub whose record lost a page of Memory's search index starts, and says
/// the index is out of use rather than failing its status: to the member and
/// to a thread alike, but not to one sealed in, and nothing of it where all
/// is well but that.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hub_status_tells_whether_memorys_index_is_in_use() {
    for damaged in [false, true] {
        let scratch = Scratch::new(&format!("hub-status-index-{damaged}"));
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let t0 = 1_900_000_000_000;
        let clock = Arc::new(ManualClock::at(t0));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        let record = config.record_path();
        let owner = pill_hub::record::init(&record, "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        if damaged {
            let conn = rusqlite::Connection::open(&record).unwrap();
            conn.execute_batch("UPDATE curated_state SET dirty = 1").unwrap();
            let number = |sql: &str| conn.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap() as usize;
            let (page, size) = (number("SELECT rootpage FROM sqlite_master WHERE name = 'curated_doc_scope'"), number("PRAGMA page_size"));
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
            drop(conn);
            let mut bytes = std::fs::read(&record).unwrap();
            bytes[(page - 1) * size..page * size].fill(0);
            std::fs::write(&record, bytes).unwrap();
        }
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        let project = member.created("project.create", json!({ "name": "Engineering" }));
        let thread = member.created("thread.create", json!({ "project": project, "title": "Work" }));
        let mut worker = connect_thread(&hub, &ThreadId::parse(&thread).unwrap(), t0);
        let expected = json!({ "state": if damaged { "out_of_use" } else { "in_use" }, "in_doubt": damaged, "set_aside_tables": 0, "set_aside_rounds": 0 });
        for (who, client) in [("the member", &mut member), ("a thread", &mut worker)] {
            let status = client.ask(json!({ "do": "read", "name": "hub.status", "args": {} }));
            assert_eq!(status["ok"], true, "{who}, damaged: {damaged}: {status}");
            assert_eq!(status["result"]["health"]["memory_index"], expected, "{who}, damaged: {damaged}");
            assert!(status["result"]["health"]["by_state"].is_object() && status["result"]["health"]["not_good"].is_array(), "{who}: as before besides");
        }
        // Behind a wall, nothing that is the whole workspace's.
        let sealed = member.created("compartment.create", json!({ "name": "Clients", "sealed": true }));
        member.done("project.set_compartment", json!({ "project": project, "compartment": sealed }));
        let status = worker.ask(json!({ "do": "read", "name": "hub.status", "args": {} }));
        assert_eq!(status["ok"], true, "a thread sealed in, damaged: {damaged}: {status}");
        assert!(status["result"]["health"]["by_state"].is_object(), "a thread sealed in still has the rest: {status}");
        assert!(status["result"]["health"].get("memory_index").is_none(), "a thread sealed in is not told, damaged: {damaged}: {status}");
    }
}
