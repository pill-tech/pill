//! A hub no one has worked in since it started never keeps the integrations
//! catalog, some 10 MB of every built-in's manifest: not as it starts, not
//! for the app that opens and asks for it (`integration.catalog`, in full or
//! in part), and not for the retention sweep, one with something to look at
//! included; with integrations connected as with none. Each reads what it
//! needs and lets go of it; what the app is answered is what the kept catalog
//! would say.
//!
//! Alone in its file: the catalog is the whole process's, and any other test
//! keeps it.
//!
//! Run with `cargo test -p pill-hub --test idle_catalog`.

mod common;

use std::sync::Arc;

use common::{Client, Scratch};
use pill_hub::integrations::{catalog, catalog_kept};
use pill_proto::transcript::{ActionState, EntryBody};
use pill_proto::wire::{ActionDetail, EntryFrame};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const DAY_MS: i64 = 86_400_000;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_hub_never_keeps_the_catalog() {
    std::env::remove_var("PILL_HUB_PLUGINS");
    let scratch = Scratch::new("idle-catalog");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(pill_hub::ManualClock::at(T0));
    let mut config = pill_hub::Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    assert!(!catalog_kept(), "as it starts");

    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let mut ask = |args: Value| member.try_get("read", json!({ "name": "integration.catalog", "args": args })).unwrap();
    let opened = ask(json!({}));
    assert!(opened["entries"].as_array().unwrap().len() > 100, "every built-in: {}", opened["entries"].as_array().unwrap().len());
    assert_eq!(ask(json!({ "only": "plugins" })), json!({ "only": "plugins", "plugins": [] }), "the plugins alone, said to be that");
    assert_eq!(ask(json!({ "only": "node_capabilities" }))["only"], "node_capabilities");
    assert!(!catalog_kept(), "as the app opens");

    // The same with built-ins connected, one of them on the custom tier, and
    // a plugin's connection whose plugin is lost: that one alone is listed.
    use pill_proto::IntegrationTier::{Custom, OfficialRemoteMcp, OpenSourceCli};
    for (id, tier) in [("github", OpenSourceCli), ("notion", OfficialRemoteMcp), ("linear", Custom), ("com.example.lost", Custom)] {
        let connect = pill_proto::IntegrationConnect { integration_id: id.into(), tier, default_node: None, way: None, vault: None, enabled: None, capability_tiers: Vec::new() };
        let by = pill_proto::Actor::Member { member: owner.parse().unwrap() };
        hub.record.apply(pill_proto::Envelope::new(format!("connect-{id}"), by, pill_proto::Command::IntegrationConnect(connect))).await.unwrap();
    }
    assert!(!catalog_kept(), "as they are connected");
    let plugins = ask(json!({ "only": "plugins" }))["plugins"].clone();
    assert_eq!(plugins.as_array().unwrap().iter().map(|row| &row["id"]).collect::<Vec<_>>(), ["com.example.lost"]);
    assert!(!catalog_kept(), "the plugins alone, with built-ins connected");
    let again = ask(json!({}));
    assert_eq!((&again["entries"], &again["plugins"]), (&opened["entries"], &plugins));
    assert!(!catalog_kept(), "the whole catalog, with built-ins connected");

    // An action long past a day old: the sweep looks for what is due.
    let node: pill_proto::NodeId = pill_proto::IdGen::new().id(T0);
    let action = EntryFrame {
        thread: pill_proto::IdGen::new().id(T0),
        seq: 1,
        at: T0,
        block: 1,
        open: false,
        entry: Some(EntryBody::Action { label: "Read the board".into(), state: ActionState::Done, output: Some("ok".into()), job: None, subagent: None, category: None, tool_id: Some("board_read".into()), visibility: None, integration: None, row_hint: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new(), inner_past: 0, images: Vec::new() }),
        detail: Some(ActionDetail { tool: "board_read".into(), input: Some(json!({})), output: Some("ok".into()), ..ActionDetail::default() }),
        turn: None,
        ask: None,
        retract: false,
    };
    assert_eq!(hub.transcripts.take(&node, &action), pill_hub::transcripts::Taken::Next);
    hub.transcripts.write(&node, action).await;
    hub.transcripts.flush().await;
    let now = T0 + 40 * DAY_MS;
    clock.set(now);
    assert_eq!(hub.transcripts.retention_could_take(now - DAY_MS), Ok(true), "the premise: a sweep is due");
    let started = std::time::Instant::now();
    while hub.transcripts.swept_to("google-workspace") != Some(now - 30 * DAY_MS) {
        assert!(started.elapsed() < std::time::Duration::from_secs(60), "not swept: {:?}", hub.transcripts.retention_jobs());
        pill_hub::retention::Sweep::default().run(&hub.way).await;
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!catalog_kept(), "as it sweeps");

    // Kept (a turn ran), it says the same.
    assert!(catalog().len() > 100 && catalog_kept());
    let kept = ask(json!({}));
    assert_eq!((&kept["entries"], &kept["plugins"]), (&opened["entries"], &plugins));
}
