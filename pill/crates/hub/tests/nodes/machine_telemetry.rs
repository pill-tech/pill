//! A machine's live telemetry through a live hub and stand-in machines
//! (`node.telemetry`, waves/active #45262): asked of the machine itself over
//! its own line and answered as it says it; a machine from before telemetry
//! or one offline is answered `available: false` with why, never a fault,
//! and nothing is asked of it; a machine the caller is not told of is none.
//!
//! Run with `cargo test -p pill-hub --test nodes machine_telemetry::`.

use crate::common::*;
use pill_proto::telemetry::{AppPowerRow, AppUsageRow, BatteryTelemetry, CpuTelemetry, DiskTelemetry, GpuTelemetry, MachineTelemetry, MemorySegment, MemoryTelemetry, NetworkTelemetry};
use pill_proto::wire::{HubFrame, MachineTelemetryFrame, NodeFrame, MACHINE_TELEMETRY_FEATURE};
use serde_json::{json, Value};

fn read(client: &mut Client, name: &str, args: Value) -> Result<Value, String> {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    if answer["ok"] == true {
        Ok(answer["result"].clone())
    } else {
        Err(answer["error"].as_str().map(str::to_owned).unwrap_or_else(|| answer.to_string()))
    }
}

async fn speaking(hub: &HubProcess, id: &str, key: &str, telemetry: bool) -> StandIn {
    let features: &[&str] = if telemetry { &["durable_steer", MACHINE_TELEMETRY_FEATURE] } else { &["durable_steer"] };
    match StandIn::hello_full(&hub.address(), id, key, None, false, features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

fn sample() -> MachineTelemetry {
    MachineTelemetry {
        sampled_at_ms: 1_797_876_508_744,
        interval_ms: 2_000,
        os: "macos".into(),
        cpu: Some(CpuTelemetry { usage_pct: 91.0, user_pct: Some(63.0), system_pct: Some(28.0), cores: 16, load_1m: Some(18.4), history_pct: vec![80, 88, 91] }),
        memory: Some(MemoryTelemetry { used_bytes: 60, total_bytes: 100, used_pct: 60.0, pressure: Some("normal".into()), ..MemoryTelemetry::default() }),
        memory_by_app: vec![AppUsageRow { app_name: "Google Chrome".into(), bytes: 40, pct: 40.0, process_count: 23 }],
        power_by_app: vec![AppPowerRow { app_name: "Visual Studio Code".into(), cpu_pct: 46.2, energy_score: 38.5, process_count: 14 }],
        ..MachineTelemetry::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machines_telemetry_is_asked_of_it_and_answered_as_it_says() {
    let scratch = Scratch::new("machine-telemetry");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let (id, key) = hub.pair("the studio");
    let mut node = speaking(&hub, &id, &key, true).await;
    shown_connected(&mut hub.client(), &id);

    let mut asking = hub.client();
    let at = id.clone();
    let asked = tokio::task::spawn_blocking(move || read(&mut asking, "node.telemetry", json!({ "node": at })));
    let order = node.until("the read of its telemetry", |frame| if let HubFrame::ReadMachineTelemetry(order) = frame { Some(order.clone()) } else { None }).await;
    node.send(&NodeFrame::MachineTelemetry(MachineTelemetryFrame { id: order.id.clone(), telemetry: Some(sample()), error: None })).await;
    let said = asked.await.unwrap().unwrap();
    assert_eq!(said["node"], json!(id));
    assert_eq!(said["available"], json!(true));
    assert_eq!(said["os"], "macos");
    assert_eq!(said["cpu"]["usage_pct"], json!(91.0));
    assert_eq!(said["cpu"]["history_pct"], json!([80, 88, 91]));
    assert_eq!(said["memory_by_app"][0], json!({ "app_name": "Google Chrome", "bytes": 40, "pct": 40.0, "process_count": 23 }));
    assert_eq!(said["power_by_app"][0]["energy_score"], json!(38.5));
    // What the machine cannot say is left out, never null.
    assert!(said.get("battery").is_none() && said.get("gpu").is_none(), "{said}");

    // What the machine could not sample: said as the read's error.
    let mut asking = hub.client();
    let at = id.clone();
    let asked = tokio::task::spawn_blocking(move || read(&mut asking, "node.telemetry", json!({ "node": at })));
    let order = node.until("the read again", |frame| if let HubFrame::ReadMachineTelemetry(order) = frame { Some(order.clone()) } else { None }).await;
    node.send(&NodeFrame::MachineTelemetry(MachineTelemetryFrame { id: order.id, telemetry: None, error: Some("the machine could not be sampled yet: retry in a moment".into()) })).await;
    assert_eq!(asked.await.unwrap().unwrap_err(), "the machine could not be sampled yet: retry in a moment");

    // A machine that says too much is held to what the read promises: a
    // minute of history (the newest), eight apps a list, short names.
    let mut big = sample();
    if let Some(cpu) = big.cpu.as_mut() {
        cpu.history_pct = (0..90u8).collect();
    }
    big.memory_by_app = (0..12).map(|n| AppUsageRow { app_name: format!("{n}{}", "x".repeat(80)), bytes: 100 - n, pct: 1.0, process_count: 1 }).collect();
    big.power_by_app = (0..12).map(|n| AppPowerRow { app_name: format!("app {n}"), cpu_pct: 1.0, energy_score: 1.0, process_count: 1 }).collect();
    let mut asking = hub.client();
    let at = id.clone();
    let asked = tokio::task::spawn_blocking(move || read(&mut asking, "node.telemetry", json!({ "node": at })));
    let order = node.until("the read once more", |frame| if let HubFrame::ReadMachineTelemetry(order) = frame { Some(order.clone()) } else { None }).await;
    node.send(&NodeFrame::MachineTelemetry(MachineTelemetryFrame { id: order.id, telemetry: Some(big), error: None })).await;
    let said = asked.await.unwrap().unwrap();
    let history = said["cpu"]["history_pct"].as_array().unwrap();
    assert_eq!((history.len(), history.first().cloned(), history.last().cloned()), (30, Some(json!(60)), Some(json!(89))));
    assert_eq!(said["memory_by_app"].as_array().unwrap().len(), 8);
    assert_eq!(said["power_by_app"].as_array().unwrap().len(), 8);
    assert_eq!(said["memory_by_app"][0]["app_name"].as_str().unwrap().chars().count(), 48);
    node.close().await;
}

/// Every text and list a machine says is held to a size, whatever it sent:
/// its memory's parts and their labels, its one-word facts, its disk's and
/// GPU's names, every history, and why it could not be sampled. Cut by
/// characters, never inside one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_that_says_too_much_is_held_to_what_the_read_promises() {
    let scratch = Scratch::new("machine-telemetry-oversized");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let (id, key) = hub.pair("the loud one");
    let mut node = speaking(&hub, &id, &key, true).await;
    shown_connected(&mut hub.client(), &id);

    let long = "é".repeat(5_000);
    let mut big = sample();
    big.os = long.clone();
    big.memory = Some(MemoryTelemetry {
        pressure: Some(long.clone()),
        breakdown: (0..500).map(|n| MemorySegment { label: format!("{n} {long}"), bytes: n }).collect(),
        history_pct: (0..90).collect(),
        ..MemoryTelemetry::default()
    });
    big.gpu = Some(GpuTelemetry { name: long.clone(), history_pct: (0..90).collect(), ..GpuTelemetry::default() });
    big.disk = Some(DiskTelemetry { volume_name: long.clone(), mount_point: format!("/{long}"), ..DiskTelemetry::default() });
    big.network = Some(NetworkTelemetry { history_rx: (0..90).collect(), history_tx: (0..90).collect(), ..NetworkTelemetry::default() });
    big.battery = Some(BatteryTelemetry { power_source: long.clone(), ..BatteryTelemetry::default() });
    let mut asking = hub.client();
    let at = id.clone();
    let asked = tokio::task::spawn_blocking(move || read(&mut asking, "node.telemetry", json!({ "node": at })));
    let order = node.until("the read of its telemetry", |frame| if let HubFrame::ReadMachineTelemetry(order) = frame { Some(order.clone()) } else { None }).await;
    node.send(&NodeFrame::MachineTelemetry(MachineTelemetryFrame { id: order.id, telemetry: Some(big), error: None })).await;
    let said = asked.await.unwrap().unwrap();
    let parts = said["memory"]["breakdown"].as_array().unwrap();
    assert_eq!((parts.len(), &parts[0]["bytes"], &parts[7]["bytes"]), (8, &json!(0), &json!(7)), "the first eight, in order");
    for part in parts {
        assert_eq!(part["label"].as_str().unwrap().chars().count(), 32);
    }
    for (path, most) in [("/os", 32), ("/memory/pressure", 32), ("/battery/power_source", 32), ("/gpu/name", 48), ("/disk/volume_name", 256), ("/disk/mount_point", 256)] {
        assert_eq!(said.pointer(path).and_then(Value::as_str).unwrap().chars().count(), most, "{path}");
    }
    for path in ["/memory/history_pct", "/gpu/history_pct", "/network/history_rx", "/network/history_tx"] {
        let history = said.pointer(path).and_then(Value::as_array).unwrap();
        assert_eq!((history.len(), &history[0], &history[29]), (30, &json!(60), &json!(89)), "{path}: the newest minute");
    }

    // Why it could not be sampled, too.
    let mut asking = hub.client();
    let at = id.clone();
    let asked = tokio::task::spawn_blocking(move || read(&mut asking, "node.telemetry", json!({ "node": at })));
    let order = node.until("the read again", |frame| if let HubFrame::ReadMachineTelemetry(order) = frame { Some(order.clone()) } else { None }).await;
    node.send(&NodeFrame::MachineTelemetry(MachineTelemetryFrame { id: order.id, telemetry: None, error: Some(long) })).await;
    assert_eq!(asked.await.unwrap().unwrap_err(), "é".repeat(300));
    node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_that_cannot_answer_is_said_unavailable_and_never_asked() {
    let scratch = Scratch::new("machine-telemetry-unavailable");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();

    // A machine from before telemetry, connected: never sent the read.
    let (old_id, old_key) = hub.pair("an older machine");
    let old = speaking(&hub, &old_id, &old_key, false).await;
    shown_connected(&mut client, &old_id);
    let said = read(&mut client, "node.telemetry", json!({ "node": old_id })).unwrap();
    assert_eq!(said, json!({ "node": old_id, "available": false, "why": "update_needed" }));
    old.close().await;

    // A machine paired and never connected (or gone): offline, not a fault.
    let (away_id, _) = hub.pair("a machine away");
    let said = read(&mut client, "node.telemetry", json!({ "node": away_id })).unwrap();
    assert_eq!(said, json!({ "node": away_id, "available": false, "why": "offline" }));

    // A machine that is none of the workspace's: none.
    let stranger = "nod_01JD0000000000000000000000";
    let refused = read(&mut client, "node.telemetry", json!({ "node": stranger })).unwrap_err();
    assert!(refused.contains("no node"), "{refused}");
    // No node named: the read's arguments refuse it.
    assert!(read(&mut client, "node.telemetry", json!({})).is_err());
}
