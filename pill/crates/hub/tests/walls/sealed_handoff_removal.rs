//! `#5282` Note 1, end to end: a sealed thread's helper outside projects
//! hands off under itself, outside projects. The handoff is the sealed
//! compartment's work only through its parents, so an open thread is never
//! given it; and once the member removes the sealed thread it is removed
//! with it, never left standing alone as open work an open thread is given.
//!
//! Run with `cargo test -p pill-hub --test walls sealed_handoff_removal::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_helpers_handoff_never_becomes_open_work() {
    let t0 = 1_900_000_000_000;
    let scratch = Scratch::new("sealed-handoff-removal");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    // Made before any thread calls: left to the first call, it would be made,
    // seconds on a machine under load, inside the time a token has to be good.
    hub.tools.digest();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");

    let vault = member.created("project.create", json!({ "name": "Vault" }));
    let sealed = member.created("compartment.create", json!({ "name": "Sealed", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let audit = ThreadId::parse(&member.created("thread.create", json!({ "title": "Audit", "project": vault, "harness": "a-harness" }))).unwrap();
    let digger = ThreadId::parse(&member.created("thread.create", json!({ "title": "Dig", "harness": "a-harness", "parent": { "thread": audit, "as": "helper" } }))).unwrap();
    let home = ThreadId::parse(&member.created("thread.create", json!({ "title": "Home plans", "harness": "a-harness" }))).unwrap();

    // The sealed helper hands off under itself, outside projects.
    let carry = ThreadCreate {
        id: None,
        project: None,
        title: "Carry".into(),
        ask: None,
        role: None,
        model: None,
        harness: Some("a-harness".into()),
        place: None,
        origin: None,
        parent: Some(ThreadParent { thread: digger.clone(), parent_as: ParentAs::Handoff }),
        outcomes: Vec::new(),
        short_desc: None,
        focus_paths: Vec::new(),
        target: None,
        anywhere: false,
        paths: Vec::new(),
        folder: None,
        effort: None,
        claim_item: None,
        worktree: None,
        claim_lease_ms: None,
        expected_holder_role: None,
        sandbox_image: None,
        first_message: None,
        speed: None,
        source: None,
        handoff: None,
        handoff_post: None,
    };
    let applied = hub
        .record
        .apply(Envelope::new("carry", Actor::Thread { thread: digger.clone() }, Command::ThreadCreate(carry)))
        .await
        .unwrap_or_else(|why| panic!("the sealed helper's handoff was refused: {why:?}"));
    let carry: ThreadId = match &applied.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let there = |id: &ThreadId| {
        let id = id.clone();
        let hub = &hub;
        async move { hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap() }
    };
    let premise = there(&carry).await.expect("the handoff");
    assert_eq!(premise.project, None, "the premise: the handoff is outside projects");

    let threads_of = |thread: &ThreadId| {
        let token = hub.tokens.for_thread(thread, t0).unwrap();
        let mut client = Client::connect(&hub.config.socket, json!({ "kind": "thread", "token": token }));
        wait("the thread's token to be good", Duration::from_secs(10), || (client.ask(json!({ "do": "read", "name": "hub.status", "args": {} }))["ok"] == true).then_some(()));
        let answer: Value = client.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "threads", "limit": 1000 } }));
        assert_eq!(answer["ok"], true, "{answer}");
        answer["result"]["rows"].as_array().unwrap_or_else(|| panic!("no rows: {answer}")).iter().map(|row| row["id"].as_str().unwrap_or_default().to_owned()).collect::<Vec<String>>()
    };

    let seen = threads_of(&home);
    assert!(!seen.contains(&carry.to_string()), "an open thread is given the sealed helper's handoff: {seen:?}");
    assert!(seen.contains(&home.to_string()), "the open thread is held from itself: {seen:?}");

    // The member removes the sealed thread: its helper goes, and the
    // handoff the helper started outside projects with it.
    member.done("thread.remove", json!({ "thread": audit }));
    for (name, gone) in [("Audit", &audit), ("Dig", &digger), ("Carry", &carry)] {
        assert!(there(gone).await.is_none(), "{name} is still there once the sealed thread is removed");
    }
    let seen = threads_of(&home);
    assert!(!seen.contains(&carry.to_string()), "an open thread is given the sealed helper's handoff once the sealed thread is removed: {seen:?}");
    hub.stop().await;
}
