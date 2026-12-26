//! A node's Isolated VM and where runs start, with a stand-in node
//! (`docs/microvm.md`): what the node says of its VM reaches Places, a run
//! whose target is the node's VM is sent to it isolated, the member's
//! settings and stops reach the node, the targets come in three groups, and
//! a run that cannot start where its target says fails with the reason.
//! Caps fitted to a node's machine when it says what it is reach the node.
//!
//! Run with `cargo test -p pill-hub --test sandbox_links microvm::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_proto::vm::{ActiveVm, VmDriverKind, VmNetwork, VmReport, VmSettings, VmState};
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, TurnOutcome};
use serde_json::json;

const QUICK: Duration = Duration::from_secs(20);

async fn a_turn(node: &mut StandIn) -> StartTurn {
    tokio::time::timeout(
        QUICK,
        node.until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .expect("a turn in time")
}

fn report(active: Vec<ActiveVm>) -> VmReport {
    VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active }
}

fn machine<'a>(places: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    places["machines"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap_or_else(|| panic!("no machine {id} in {places}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_whose_target_is_a_nodes_vm_runs_there_isolated() {
    let scratch = Scratch::new("microvm-run");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (mac_id, mac_key) = hub.pair("MacBook Pro");
    let (vps_id, vps_key) = hub.pair("Hetzner CPX41");
    let (mut mac, _) = StandIn::welcomed_with_vm(&hub.address(), &mac_id, &mac_key).await;
    let (mut vps, _) = StandIn::welcomed_with_vm(&hub.address(), &vps_id, &vps_key).await;
    mac.send(&NodeFrame::Vm(report(vec![]))).await;
    vps.send(&NodeFrame::Vm(VmReport::unavailable(VmDriverKind::None, "no KVM"))).await;

    // Places shows what each said, under the member's settings.
    let places = wait("both VMs in places", QUICK, || {
        let places = client.get("read", json!({ "name": "places.list" }));
        let r = &places;
        (machine(r, &vps_id)["microvm"]["reason"] == "no KVM" && machine(r, &mac_id)["microvm"]["available"] == true).then(|| r.clone())
    });
    let vm = &machine(&places, &mac_id)["microvm"];
    assert_eq!((vm["enabled"].as_bool(), vm["idle_sleep_ms"].as_u64(), vm["memory_mb"].as_u64()), (Some(true), Some(300_000), Some(2048)));

    // Three groups, read from places: no provider, one VM, two nodes.
    let targets = client.get("read", json!({ "name": "places.targets" }));
    let groups: Vec<(String, Vec<String>)> = targets["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| (g["name"].as_str().unwrap().to_owned(), g["targets"].as_array().unwrap().iter().map(|t| t["label"].as_str().unwrap().to_owned()).collect()))
        .collect();
    assert_eq!(
        groups,
        vec![
            ("Sandbox providers".to_owned(), vec![]),
            ("Isolated VMs on machines".to_owned(), vec!["MacBook Pro, Isolated VM".to_owned()]),
            ("Machines (direct)".to_owned(), vec!["Hetzner CPX41".to_owned(), "MacBook Pro".to_owned()]),
        ]
    );
    assert_eq!(targets["safest"], format!("vm:{mac_id}"));

    // New runs start in the MacBook's VM: the turn goes there, isolated.
    client.done("workspace.set_target", json!({ "target": format!("vm:{mac_id}") }));
    let thread = client.created("thread.create", json!({ "title": "Usage rollups", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Roll up the usage" }));
    let turn = a_turn(&mut mac).await;
    let iso = turn.isolated.expect("the turn names its VM");
    assert_eq!((iso.key.as_str(), iso.label.as_str()), (thread.as_str(), "Usage rollups"));
    let (row, _) = client.thread(&thread);
    assert_eq!(row["node"], mac_id.as_str(), "{row}");
    // Seen from the thread, inside the MacBook's Isolated VM: only an
    // Isolated VM can take its runs, or what it starts.
    let seen = client.get("read", json!({ "name": "places.targets", "args": { "thread": thread } }));
    let vps = seen["groups"][2]["targets"].as_array().unwrap().iter().find(|t| t["label"] == "Hetzner CPX41").unwrap().clone();
    assert_eq!((vps["available"].as_bool(), vps["reason"].as_str()), (Some(false), Some(pill_proto::targets::VM_CONFINED)), "{seen}");
    let in_vm = seen["groups"][1]["targets"].as_array().unwrap().iter().find(|t| t["label"] == "MacBook Pro, Isolated VM").unwrap().clone();
    assert_eq!(in_vm["available"].as_bool(), Some(true), "{seen}");

    // The member's settings reach the node.
    client.done("node.vm_configure", json!({ "node": mac_id, "memory_mb": 4096, "idle_sleep_ms": 900_000 }));
    let settings = tokio::time::timeout(QUICK, mac.until("the VM's settings", |f| match f {
        HubFrame::Settings(s) if s.vm.is_some() => s.vm,
        _ => None,
    }))
    .await
    .unwrap();
    assert_eq!(settings, VmSettings { enabled: true, idle_sleep_ms: 900_000, memory_mb: 4096, ..VmSettings::default() });

    // A VM it has is stopped by the member.
    let tid = thread_id(&thread);
    mac.send(&NodeFrame::Vm(report(vec![ActiveVm { id: "vm-1".into(), compartment: None, thread: Some(tid.clone()), label: "Usage rollups".into(), started_at: now_ms(), idle_since: None, state: VmState::Running, network: None }]))).await;
    wait("the VM in places", QUICK, || {
        let places = client.get("read", json!({ "name": "places.list" }));
        (machine(&places, &mac_id)["microvm"]["active_vms"][0]["id"] == "vm-1").then_some(())
    });
    client.done("node.vm_stop", json!({ "node": mac_id, "vm": "vm-1" }));
    let stop = tokio::time::timeout(QUICK, mac.until("the stop", |f| match f {
        HubFrame::VmStop(order) => Some(order.clone()),
        _ => None,
    }))
    .await
    .unwrap();
    assert_eq!(stop.vm, "vm-1");

    // Turned off, the node is told; where new runs start is kept as the
    // member chose it (fail loudly: never moved to the safest left).
    client.done("node.vm_configure", json!({ "node": mac_id, "enabled": false }));
    tokio::time::timeout(QUICK, mac.until("the VM off", |f| match f {
        HubFrame::Settings(s) if s.vm.is_some_and(|v| !v.enabled) => Some(()),
        _ => None,
    }))
    .await
    .unwrap();
    let targets = client.get("read", json!({ "name": "places.targets" }));
    assert!(targets["groups"][1]["targets"].as_array().unwrap().is_empty(), "{targets}");
    assert_eq!(targets["default"], format!("vm:{mac_id}"), "{targets}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_that_cannot_start_where_its_target_says_fails_with_the_reason() {
    let scratch = Scratch::new("microvm-wait");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "1500")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (mac_id, mac_key) = hub.pair("MacBook Pro");
    let (other_id, other_key) = hub.pair("Second Laptop");
    let (mut mac, _) = StandIn::welcomed_with_vm(&hub.address(), &mac_id, &mac_key).await;
    mac.send(&NodeFrame::Vm(report(vec![]))).await;
    wait("the VM in places", QUICK, || {
        let places = client.get("read", json!({ "name": "places.list" }));
        (machine(&places, &mac_id)["microvm"]["available"] == true).then_some(())
    });
    // The second laptop is offline: a thread set to run on it waits, then
    // fails saying so; the MacBook, connected, takes none of it.
    let thread = client.created("thread.create", json!({ "title": "Away work", "harness": "a-harness", "target": format!("node:{other_id}") }));
    client.done("thread.send", json!({ "thread": thread, "text": "Hello" }));
    let row = wait("the turn to fail", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["last_turn"]["how"] == "failed").then_some(row)
    });
    assert!(row["last_turn"]["reason"].as_str().unwrap_or_default().contains("Second Laptop is offline"), "{row}");
    let _ = other_key;
    // A target that does not reach a sealed compartment is refused.
    let refused = client.cmd("thread.set_target", json!({ "thread": thread, "target": "vm:nod_01JD00000000000000000000ZZ" })).unwrap_err();
    assert!(refused.to_string().contains("no such node"), "{refused}");
    drop(mac);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_without_isolated_vms_is_never_sent_an_isolated_turn() {
    let scratch = Scratch::new("microvm-old");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "1500")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (mac_id, mac_key) = hub.pair("MacBook Pro");
    // First on a version that runs one: its VM is in places.
    let (mut mac, _) = StandIn::welcomed_with_vm(&hub.address(), &mac_id, &mac_key).await;
    mac.send(&NodeFrame::Vm(report(vec![]))).await;
    wait("the VM in places", QUICK, || {
        let places = client.get("read", json!({ "name": "places.list" }));
        (machine(&places, &mac_id)["microvm"]["available"] == true).then_some(())
    });
    client.done("workspace.set_target", json!({ "target": format!("vm:{mac_id}") }));
    drop(mac);
    // Put back to a version from before Isolated VMs: what it said before
    // no longer holds, and what it says of a VM now is not taken.
    let (mut old, _) = StandIn::welcomed(&hub.address(), &mac_id, &mac_key).await;
    old.send(&NodeFrame::Vm(report(vec![]))).await;
    let places = wait("the VM unavailable", QUICK, || {
        let places = client.get("read", json!({ "name": "places.list" }));
        (machine(&places, &mac_id)["microvm"]["available"] == false).then_some(places)
    });
    let reason = machine(&places, &mac_id)["microvm"]["reason"].as_str().unwrap_or_default().to_owned();
    assert!(reason.contains("without Isolated VMs"), "{places}");
    // A run in its VM (where new runs start) is never sent to it: it fails
    // with the reason.
    let thread = client.created("thread.create", json!({ "title": "Old node", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Hello" }));
    let row = wait("the turn to fail", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["last_turn"]["how"] == "failed").then_some(row)
    });
    assert!(row["last_turn"]["reason"].as_str().unwrap_or_default().contains("Isolated VM"), "{row}");
    let sent = tokio::time::timeout(Duration::from_millis(500), old.until("a turn", |frame| match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        _ => None,
    }))
    .await;
    assert!(sent.is_err(), "an isolated turn was sent to a node without Isolated VMs: {sent:?}");
}

/// A 4-CPU machine runs one VM of 2 CPUs, not the default two: the hub
/// fits the caps when the node says what it is, and sends the node its
/// settings with the fitted caps in them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn caps_fitted_to_a_nodes_machine_reach_the_node() {
    let scratch = Scratch::new("microvm-fitted");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    let (mini_id, mini_key) = hub.pair("Mac mini");
    let machine_said = pill_proto::HostCapacity { total_ram_mb: 16_384, total_cpus: 4 };
    let (mut mini, _) = StandIn::welcomed_with_capacity(&hub.address(), &mini_id, &mini_key, machine_said).await;

    let vm = tokio::time::timeout(QUICK, mini.until("the fitted caps", |f| match f {
        HubFrame::Settings(s) => s.vm.filter(|vm| vm.max_vms == 1),
        _ => None,
    }))
    .await
    .expect("the fitted caps in time");
    assert_eq!((vm.max_vms, vm.cpus), (1, 2), "{vm:?}");
    // Places shows the fitted caps under what the node says of its VM.
    mini.send(&NodeFrame::Vm(report(vec![]))).await;
    wait("the fitted caps in places", QUICK, || {
        let places = client.get("read", json!({ "name": "places.list" }));
        let vm = &machine(&places, &mini_id)["microvm"];
        (vm["available"] == true && vm["max_vms"].as_u64() == Some(1) && vm["cpus"].as_u64() == Some(2)).then_some(())
    });
}

/// The record says a turn sent to a node's VM runs there, for that turn: set
/// to run on the machine meanwhile, it is in the VM to its end, as is a turn
/// that node begins by itself after it; the next one sent is the machine's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_sent_to_a_vm_is_said_to_run_there_until_one_is_sent_elsewhere() {
    let scratch = Scratch::new("microvm-turn-said");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (mac_id, mac_key) = hub.pair("MacBook Pro");
    let (mut mac, _) = StandIn::welcomed_with_vm(&hub.address(), &mac_id, &mac_key).await;
    mac.send(&NodeFrame::Vm(report(vec![]))).await;
    wait("the VM in places", QUICK, || {
        let places = client.get("read", json!({ "name": "places.list" }));
        (machine(&places, &mac_id)["microvm"]["available"] == true).then_some(())
    });
    let thread = client.created("thread.create", json!({ "title": "Moves on", "harness": "a-harness", "target": format!("vm:{mac_id}") }));
    let tid = thread_id(&thread);
    let mut said = |what: &str, state: &str, in_vm: bool| {
        wait(what, QUICK, || {
            let (row, _) = client.thread(&thread);
            (row["state"] == state && row["turn_in_vm"].as_bool().unwrap_or(false) == in_vm).then_some(())
        });
    };

    hub.client().done("thread.send", json!({ "thread": thread, "text": "Hello" }));
    let first = a_turn(&mut mac).await;
    assert!(first.isolated.is_some(), "the premise: sent to its VM");
    mac.applied(&first.id).await;
    mac.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    said("its turn, in the VM", "running", true);
    hub.client().done("thread.set_target", json!({ "thread": thread, "target": format!("node:{mac_id}") }));
    said("its turn, in the VM still", "running", true);
    mac.send(&NodeFrame::Entry(mark_piece(&tid, 2, ended(TurnOutcome::Completed)))).await;
    said("its turn over", "warm", false);

    mac.send(&NodeFrame::Entry(mark_piece(&tid, 3, started()))).await;
    said("a turn its node began there", "running", true);
    mac.send(&NodeFrame::Entry(mark_piece(&tid, 4, ended(TurnOutcome::Completed)))).await;
    said("that one over", "warm", false);

    hub.client().done("thread.send", json!({ "thread": thread, "text": "And now here" }));
    let next = a_turn(&mut mac).await;
    assert!(next.isolated.is_none(), "the premise: sent to the machine itself");
    said("its next turn, on the machine", "running", false);
}

async fn welcomed_speaking(address: &str, node: &str, key: &str, features: &[&str]) -> StandIn {
    match StandIn::hello_full(address, node, key, None, false, features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

/// A thread's VM network goes with its turn, narrowed by the node's
/// default, to a node that speaks `microvm_network`. A node that does not
/// is sent no network, and never a turn whose VM must be kept narrower than
/// the default: that turn fails with the reason.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_vms_network_goes_with_its_turn_and_a_node_that_cannot_keep_it_off_takes_none() {
    let scratch = Scratch::new("microvm-network");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "1500")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (mac_id, mac_key) = hub.pair("MacBook Pro");
    let (old_id, old_key) = hub.pair("Second Laptop");
    let mut mac = welcomed_speaking(&hub.address(), &mac_id, &mac_key, &["microvm", "microvm_network"]).await;
    let mut old = welcomed_speaking(&hub.address(), &old_id, &old_key, &["microvm"]).await;
    mac.send(&NodeFrame::Vm(report(vec![]))).await;
    old.send(&NodeFrame::Vm(report(vec![]))).await;
    wait("both VMs in places", QUICK, || {
        let places = client.get("read", json!({ "name": "places.list" }));
        (machine(&places, &mac_id)["microvm"]["available"] == true && machine(&places, &old_id)["microvm"]["available"] == true).then_some(())
    });
    // The MacBook lets its VMs into the tailnet; places says so.
    client.done("node.vm_configure", json!({ "node": mac_id, "network": { "on": true, "lan": true, "tailnet": true } }));
    let places = client.get("read", json!({ "name": "places.list" }));
    assert_eq!(machine(&places, &mac_id)["microvm"]["network"], json!({ "on": true, "lan": true, "tailnet": true }), "{places}");

    // A thread kept off the LAN: the turn carries the node's default
    // narrowed by it.
    let narrowed = client.created("thread.create", json!({ "title": "No LAN", "harness": "a-harness", "target": format!("vm:{mac_id}") }));
    client.done("thread.set_vm_network", json!({ "thread": narrowed, "network": { "lan": false } }));
    client.done("thread.send", json!({ "thread": narrowed, "text": "Fetch the release notes" }));
    let turn = a_turn(&mut mac).await;
    assert_eq!(turn.isolated.expect("isolated").network, Some(VmNetwork { on: true, lan: false, tailnet: false }));

    // A node that cannot be told: a thread at the default runs there, with
    // no network named.
    let open = client.created("thread.create", json!({ "title": "Open work", "harness": "a-harness", "target": format!("vm:{old_id}") }));
    client.done("thread.send", json!({ "thread": open, "text": "Hello" }));
    let turn = a_turn(&mut old).await;
    assert_eq!(turn.isolated.expect("isolated").network, None);

    // One kept off the network is never sent there: it fails, saying why.
    let sealed = client.created("thread.create", json!({ "title": "Sealed work", "harness": "a-harness", "target": format!("vm:{old_id}") }));
    client.done("thread.set_vm_network", json!({ "thread": sealed, "network": { "on": false } }));
    client.done("thread.send", json!({ "thread": sealed, "text": "Hello" }));
    let row = wait("the turn to fail", QUICK, || {
        let (row, _) = client.thread(&sealed);
        (row["last_turn"]["how"] == "failed").then_some(row)
    });
    let reason = row["last_turn"]["reason"].as_str().unwrap_or_default();
    assert!(reason.contains("Second Laptop cannot keep this thread's VM off the network: update it"), "{row}");
    let sent = tokio::time::timeout(Duration::from_millis(500), old.until("a turn", |frame| match frame {
        HubFrame::StartTurn(turn) if turn.thread.as_str() == sealed.as_str() => Some(turn.clone()),
        _ => None,
    }))
    .await;
    assert!(sent.is_err(), "a turn that must be kept off the network was sent to a node that cannot: {sent:?}");
}
