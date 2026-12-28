//! A Mac's Spotlight exclusions, with a stand-in node: the member's settings
//! and its projects' folders reach it at once, how it says they stand
//! reaches its row, and a fresh look reaches it as an order; a Mac on a Pill
//! from before them is sent nothing of it and is said to need an update.
//!
//! Run with `cargo test -p pill-hub --test nodes node_spotlight::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_proto::spotlight::{NodeSpotlightEntry, NodeSpotlightReport, SpotlightCategory, SpotlightEntryState, NODE_SPOTLIGHT_EXCLUSIONS_FEATURE};
use pill_proto::wire::{HubFrame, NodeFrame, Settings};
use serde_json::{json, Value};

const QUICK: Duration = Duration::from_secs(20);

async fn mac(hub: &HubProcess, id: &str, key: &str, features: &[&str], os: &str) -> StandIn {
    match StandIn::hello_os(&hub.address(), id, key, features, os).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

async fn settings(node: &mut StandIn, what: &str, wanted: impl Fn(&Settings) -> bool) -> Settings {
    let seen = node.until(what, |frame| match frame {
        HubFrame::Settings(settings) if wanted(settings) => Some(settings.clone()),
        _ => None,
    });
    tokio::time::timeout(QUICK, seen).await.unwrap_or_else(|_| panic!("not in time: {what}"))
}

fn status(client: &mut Client, id: &str, what: &str, wanted: impl Fn(&Value) -> bool) -> Value {
    wait(what, QUICK, || {
        let row = client.get("row", json!({ "kind": "node", "id": id }))["row"].clone();
        wanted(&row["spotlight_status"]).then_some(row)
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_macs_spotlight_exclusions_are_set_reported_and_looked_at_through_the_hub() {
    let scratch = Scratch::new("node-spotlight");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", "127.0.0.1:0")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (old_id, old_key) = hub.pair("Old Mac");
    let (mac_id, mac_key) = hub.pair("MacBook Pro");
    let (linux_id, linux_key) = hub.pair("Build server");

    // A Mac from before: its page is told so, and nothing is asked of it.
    let _old = mac(&hub, &old_id, &old_key, &[], "macOS 15.6").await;
    let row = status(&mut client, &old_id, "the old Mac needs an update", |said| said["unavailable_reason"] == "needs_update");
    assert_eq!(row["spotlight_status"]["available"], false, "{row}");
    shown_connected(&mut client, &old_id);
    let refused = client.cmd("node.spotlight_refresh", json!({ "node": old_id })).unwrap_err();
    assert!(refused.to_string().contains("update it"), "{refused}");

    // No Mac: refused, whatever it speaks, and nothing on its row.
    let _linux = mac(&hub, &linux_id, &linux_key, &[NODE_SPOTLIGHT_EXCLUSIONS_FEATURE], "Ubuntu 24.04").await;
    shown_connected(&mut client, &linux_id);
    wait("its system on its row", QUICK, || (client.get("row", json!({ "kind": "node", "id": linux_id }))["row"]["os"] == "Ubuntu 24.04").then_some(()));
    for (name, args) in [("node.spotlight_configure", json!({ "node": linux_id, "enabled": true })), ("node.spotlight_refresh", json!({ "node": linux_id }))] {
        let refused = client.cmd(name, args).unwrap_err();
        assert!(refused.to_string().contains("only a Mac"), "{name}: {refused}");
    }

    let mut node = mac(&hub, &mac_id, &mac_key, &[NODE_SPOTLIGHT_EXCLUSIONS_FEATURE], "macOS 27").await;
    let first = settings(&mut node, "its first settings", |_| true).await;
    assert!(first.spotlight.is_default() && first.spotlight_project_folders.is_empty(), "off until it is turned on");

    // On: its settings and its projects' folders reach it at once, and a
    // project's change after.
    let project = client.created("project.create", json!({ "name": "Atlas" }));
    client.done("project.set_sent", json!({ "project": project, "sent": { "folders": ["~/work/atlas"] } }));
    client.done("node.spotlight_configure", json!({ "node": mac_id, "enabled": true, "add_extra_paths": ["~/Exports"] }));
    let on = settings(&mut node, "it is on", |s| s.spotlight.enabled).await;
    assert_eq!((on.spotlight.rev, on.spotlight.extra_paths.as_slice(), on.spotlight_project_folders.as_slice()), (1, &["~/Exports".to_owned()][..], &["~/work/atlas".to_owned()][..]));
    client.done("project.set_sent", json!({ "project": project, "sent": { "folders": ["~/work/atlas", "~/work/borealis"] } }));
    let more = settings(&mut node, "the project's new folder", |s| s.spotlight_project_folders.len() == 2).await;
    assert_eq!(more.spotlight.rev, 1, "the member's settings are as they were");
    client.done("project.archive", json!({ "project": project }));
    settings(&mut node, "an archived project's folders let go", |s| s.spotlight.enabled && s.spotlight_project_folders.is_empty()).await;

    // How it says they stand reaches its row.
    let report = NodeSpotlightReport {
        available: true,
        enabled: true,
        settings_rev: 1,
        managed_count: 1,
        entries: vec![NodeSpotlightEntry { path: "~/Exports".into(), category: SpotlightCategory::Custom, state: SpotlightEntryState::ExcludedByPill, reason: None }],
        home: Some("/Users/sam".into()),
        checked_at: Some(5),
        ..Default::default()
    };
    node.send(&NodeFrame::Spotlight(report.clone())).await;
    let row = status(&mut client, &mac_id, "its report on its row", |said| said["checked_at"] == 5);
    assert_eq!(row["spotlight_status"], serde_json::to_value(&report).unwrap(), "{row}");

    // A fresh look reaches it as an order.
    client.done("node.spotlight_refresh", json!({ "node": mac_id }));
    let order = node.until("a fresh look", |frame| match frame {
        HubFrame::SpotlightRefresh(order) => Some(order.id.clone()),
        _ => None,
    });
    let order = tokio::time::timeout(QUICK, order).await.expect("the fresh look in time");
    assert!(order.starts_with(&format!("spotlight-refresh:{mac_id}:")), "{order}");

    // Away: a fresh look is refused, a setting is kept for it.
    drop(node);
    wait("it is away", QUICK, || client.cmd("node.spotlight_refresh", json!({ "node": mac_id })).err().filter(|err| err.to_string().contains("is away")));
    client.done("node.spotlight_configure", json!({ "node": mac_id, "enabled": false }));
    let mut node = mac(&hub, &mac_id, &mac_key, &[NODE_SPOTLIGHT_EXCLUSIONS_FEATURE], "macOS 27").await;
    let off = settings(&mut node, "off, as it is back", |s| s.spotlight.rev == 2).await;
    assert!(!off.spotlight.enabled, "told it is off, so it gives back what it excluded");

    // Back on a Pill from before: sent nothing of it, its page says why.
    drop(node);
    let mut node = mac(&hub, &mac_id, &mac_key, &[], "macOS 27").await;
    let old = settings(&mut node, "an older Pill's settings", |_| true).await;
    assert!(old.spotlight.is_default());
    status(&mut client, &mac_id, "it needs an update", |said| said["unavailable_reason"] == "needs_update");
}

const T0: i64 = 1_900_000_000_000;

/// A hub told `features` (`PILL_HUB_FEATURES`), with a Mac on its line and a
/// thread of the member's own running there.
struct Home {
    _scratch: Scratch,
    hub: pill_hub::Hub,
    client: Client,
    node: StandIn,
    mac: String,
    thread: String,
    calls: usize,
}

impl Home {
    async fn start(name: &str, features: Option<&str>) -> Home {
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = std::sync::Arc::new(pill_hub::ManualClock::at(T0));
        let mut config = pill_hub::Config::at(&data);
        config.tick_ms = 50;
        config.features_override = features.map(str::to_owned);
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = pill_hub::Hub::start(config, clock).await.unwrap();
        let mac_id: pill_proto::NodeId = pill_proto::IdGen::new().id(1);
        let key = "the-key-this-node-was-given";
        let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        client.done("node.pair", json!({ "id": mac_id, "name": "MacBook Pro", "public_key": pill_hub::keys::digest(key) }));
        client.harness("a-harness");
        let mut node = match StandIn::hello_os(&format!("ws://{}", hub.node_address()), mac_id.as_str(), key, &[NODE_SPOTLIGHT_EXCLUSIONS_FEATURE], "macOS 27").await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        };
        wait("its system on its row", QUICK, || (client.get("row", json!({ "kind": "node", "id": mac_id }))["row"]["os"] == "macOS 27").then_some(()));
        let thread = client.created("thread.create", json!({ "title": "Tidy up", "harness": "a-harness" }));
        let id = thread_id(&thread);
        client.done("thread.send", json!({ "thread": thread, "text": "Go on" }));
        let turn = node
            .until("its turn", |frame| match frame {
                HubFrame::StartTurn(turn) if turn.thread == id => Some(turn.clone()),
                _ => None,
            })
            .await;
        node.applied(&turn.id).await;
        node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
        node.until("the start, acknowledged", |frame| acked(frame, &id, 1)).await;
        Home { _scratch: scratch, hub, client, node, mac: mac_id.to_string(), thread, calls: 0 }
    }

    async fn call(&mut self, tool: &str, arguments: Value) -> Result<String, String> {
        self.calls += 1;
        let call = format!("c{}", self.calls);
        self.node.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: call.clone(), thread: thread_id(&self.thread), tool: tool.into(), arguments, at: now_ms() })).await;
        let result = self
            .node
            .until("the tool's result", |frame| match frame {
                HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
                _ => None,
            })
            .await;
        result.error.map_or(Ok(result.content), Err)
    }

    fn settings(&mut self) -> Value {
        self.client.get("row", json!({ "kind": "node", "id": self.mac }))["row"]["spotlight"].clone()
    }
}

/// A hub that does not offer the page tells no thread of it: neither tool is
/// found, and each is refused however it is sent, so the member is never
/// asked. His own command is his all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_that_does_not_offer_the_page_offers_no_thread_its_tools() {
    const NOT_OFFERED: &str = "does not offer a Mac's Spotlight exclusions";
    let mut home = Home::start("spotlight-dark", Some("-spotlight_exclusions_ui")).await;
    assert!(!home.hub.way.offers_feature("spotlight_exclusions_ui"));
    let (on, refresh) = (json!({ "node": home.mac, "enabled": true }), json!({ "node": home.mac }));
    let found = home.call("tool_find", json!({ "query": "spotlight exclusions of a mac" })).await.unwrap();
    assert!(!found.contains("node_spotlight"), "{found}");
    for (tool, args) in [("node_spotlight_configure", &on), ("node_spotlight_refresh", &refresh)] {
        for (called, args) in [(tool, args.clone()), ("tool_run", json!({ "name": tool, "args": args }))] {
            let refused = home.call(called, args).await.unwrap_err();
            assert!(refused.contains(NOT_OFFERED), "{called} {tool}: {refused}");
        }
    }
    let mut socket = connect_thread(&home.hub, &thread_id(&home.thread), T0);
    for (command, args) in [("node.spotlight_configure", &on), ("node.spotlight_refresh", &refresh)] {
        let refused = socket.cmd(command, args.clone()).unwrap_err();
        assert!(refused.to_string().contains(NOT_OFFERED), "{command}: {refused}");
    }
    assert!(home.settings().is_null());
    home.client.done("node.spotlight_configure", on);
    assert_eq!(home.settings()["enabled"], true);
    home.hub.stop().await;

    // Offered, as a hub told nothing does, both are there: a change is asked
    // of the member.
    let mut home = Home::start("spotlight-lit", None).await;
    let found = home.call("tool_find", json!({ "query": "spotlight exclusions of a mac" })).await.unwrap();
    assert!(found.contains("node_spotlight_configure"), "{found}");
    let mut socket = connect_thread(&home.hub, &thread_id(&home.thread), T0);
    let said = socket.cmd("node.spotlight_configure", json!({ "node": home.mac, "add_extra_paths": ["~/Documents"] })).unwrap_err();
    assert!(said.to_string().contains("too broad"), "refused now, not on the member's yes: {said}");
    socket.cmd("node.spotlight_configure", json!({ "node": home.mac, "enabled": true })).unwrap();
    home.hub.stop().await;
}
