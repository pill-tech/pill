//! The runner never sends a turn to a machine that does not reach the
//! thread's work, however it comes to that machine (`node_for`): the one the
//! thread lives on, or, for a place that names no node and no machine named
//! like it, any connected one. Before, only a target's placing weighed a
//! machine's reach: a thread that lived on a machine before its project was
//! sealed, let in again at a place that reaches the sealed compartment, was
//! sent to the machine it lived on; sealed work at a name-only place went to
//! whichever machine was connected. `itm_01M9ZPQCJRCARG4253NS8FXWR8`
//! (Review 1 `#18963` Note 1).
//!
//! Run with `cargo test -p pill-hub --test nodes machine_reach_dispatch::`.

use crate::common;

use std::time::{Duration, Instant};

use common::*;
#[cfg(unix)]
use pill_proto::wire::{HelperFrame, ToolCallFrame};
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, TurnOutcome};
use pill_proto::ThreadId;
use serde_json::{json, Value};

const QUICK: Duration = Duration::from_secs(20);

fn place_of(client: &mut Client, node: &str) -> String {
    let places = client.get("rows", json!({ "kind": "place" }));
    let own: Vec<Value> = places.as_array().unwrap().iter().map(|row| row["row"].clone()).filter(|row| row["node"].as_str() == Some(node)).collect();
    assert_eq!(own.len(), 1, "a place of its own: {places}");
    own[0]["id"].as_str().unwrap().to_owned()
}

/// This compartment's projects, and no thread outside projects.
fn names(compartment: &str) -> Value {
    json!({ "projects": { "kind": "compartments", "compartments": [compartment] }, "threads": { "kind": "none" } })
}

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

/// No turn reaches the node for `quiet`; what else comes is answered.
async fn no_turn(node: &mut StandIn, quiet: Duration, what: &str) {
    let until = Instant::now() + quiet;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        match node.next(left).await {
            Ok(HubFrame::StartTurn(turn)) => panic!("{what}: a turn was sent where none may go: {}", turn.message.text),
            Ok(HubFrame::Settings(settings)) => node.applied(&settings.id).await,
            Ok(HubFrame::CreateThread(create)) => node.applied(&create.id).await,
            Ok(HubFrame::Tools(tools)) => node.applied(&tools.id).await,
            Ok(_) => {}
            Err(why) if why.contains("no frame in time") => return,
            Err(why) => panic!("{what}: the line closed: {why}"),
        }
    }
}

/// The node runs `turn` to its end.
async fn run(node: &mut StandIn, client: &mut Client, turn: &StartTurn, from: u64) {
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&turn.thread, from, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&turn.thread, from + 1, 1, false, "Done."))).await;
    node.send(&NodeFrame::Entry(mark_piece(&turn.thread, from + 2, ended(TurnOutcome::Completed)))).await;
    client.at_rest(turn.thread.as_str(), from + 1, QUICK);
}

/// A sealed project's thread that ran on the laptop before the seal is
/// unbound from the laptop's place but still lives on the laptop. Let in
/// again at the vault box's place, which reaches the sealed compartment, its
/// turn is never sent to the laptop (nor anywhere else: its session is
/// there): it fails at once saying why, its message still queued.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_thread_is_never_sent_to_the_machine_it_lived_on_before_the_seal() {
    let scratch = Scratch::new("machine-reach-lived-on");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, laptop_key) = hub.pair("Laptop");
    let (vault_box, vault_key) = hub.pair("Vault box");
    let (at_laptop, at_vault) = (place_of(&mut client, &laptop), place_of(&mut client, &vault_box));
    let (mut on_laptop, _) = StandIn::welcomed(&hub.address(), &laptop, &laptop_key).await;
    let (mut on_vault, _) = StandIn::welcomed(&hub.address(), &vault_box, &vault_key).await;

    let vault = client.created("compartment.create", json!({ "name": "Client A", "sealed": false }));
    let project = client.created("project.create", json!({ "name": "Client A work" }));
    client.done("project.set_compartment", json!({ "project": project, "compartment": vault }));
    client.done("project.set_places", json!({ "project": project, "tasks": [{ "place": at_laptop, "on": true }] }));

    // Open still, its first turn runs on the laptop, where it then lives.
    let thread = client.created("thread.create", json!({ "title": "Contract review", "project": project, "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let turn = a_turn(&mut on_laptop).await;
    assert_eq!(turn.thread, ThreadId::parse(&thread).unwrap());
    run(&mut on_laptop, &mut client, &turn, 1).await;

    // Only the vault box reaches the compartment, and it is sealed: the
    // thread is unbound from the laptop's place, still on the laptop.
    client.done("reach.set", json!({ "target": { "kind": "place", "place": at_vault }, "reach": names(&vault) }));
    client.done("project.set_places", json!({ "project": project, "tasks": [{ "place": at_vault, "on": true }] }));
    client.done("compartment.update", json!({ "compartment": vault, "sealed": true }));
    let (row, _) = client.thread(&thread);
    assert_eq!((row["place"].clone(), row["node"].as_str()), (Value::Null, Some(laptop.as_str())), "the premise: unbound, still on the laptop: {row}");

    // Its next turn: never on the laptop, nor the vault box; refused.
    client.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    let deadline = Instant::now() + QUICK;
    let (row, view) = loop {
        no_turn(&mut on_laptop, Duration::from_millis(250), "the laptop it lived on").await;
        let (row, view) = client.thread(&thread);
        if row["last_turn"]["how"] == "failed" && row["state"] != "running" {
            break (row, view);
        }
        assert!(Instant::now() < deadline, "the turn was never refused: {row} {view}");
    };
    no_turn(&mut on_vault, Duration::from_millis(500), "the vault box").await;
    no_turn(&mut on_laptop, Duration::from_millis(500), "the laptop it lived on").await;
    assert_eq!(row["node"].as_str(), Some(laptop.as_str()), "nothing written of another machine: {row}");
    assert!(row["queued"].as_array().unwrap().iter().any(|q| q["text"] == "Second"), "its message is still queued: {row}");
    let error = view["error"].as_str().unwrap_or_default();
    assert!(
        error.contains("Laptop does not reach its work: let its place reach this compartment, move the work out, or start a new thread"),
        "it failed saying why, and what would let it run: {view}"
    );
}

/// A sealed thread at a place that names no node, with no machine named
/// like it, waits rather than run on a connected machine out of its reach
/// (its turn neither sent there nor refused for it); a machine whose place
/// reaches it, once connected, runs it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sealed_work_at_a_name_only_place_waits_for_a_machine_that_reaches_it() {
    let scratch = Scratch::new("machine-reach-name-only");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, laptop_key) = hub.pair("Laptop");
    let (vault_box, vault_key) = hub.pair("Vault box");
    let at_vault = place_of(&mut client, &vault_box);
    let (mut on_laptop, _) = StandIn::welcomed(&hub.address(), &laptop, &laptop_key).await;

    let vault = client.created("compartment.create", json!({ "name": "Client B", "sealed": true }));
    let project = client.created("project.create", json!({ "name": "Client B work" }));
    client.done("project.set_compartment", json!({ "project": project, "compartment": vault }));
    let studio = client.created("place.add", json!({ "name": "Studio", "where": "away", "at_once": 1, "when_full": { "then": "queue" }, "reach": names(&vault) }));
    client.done("reach.set", json!({ "target": { "kind": "place", "place": at_vault }, "reach": names(&vault) }));
    client.done("project.set_places", json!({ "project": project, "tasks": [{ "place": studio, "on": true }] }));

    let thread = client.created("thread.create", json!({ "title": "Ledger", "project": project, "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Reconcile" }));
    let deadline = Instant::now() + QUICK;
    loop {
        let (row, _) = client.thread(&thread);
        if row["state"] == "running" {
            assert_eq!((row["place"].as_str(), row["node"].clone()), (Some(studio.as_str()), Value::Null), "the premise: let in at Studio, on no machine: {row}");
            break;
        }
        assert!(Instant::now() < deadline, "never let in: {row}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Only the laptop is connected, and it does not reach the work: the
    // turn waits, sent nowhere and not refused.
    no_turn(&mut on_laptop, Duration::from_secs(3), "the laptop, out of reach").await;
    let (row, view) = client.thread(&thread);
    assert_eq!(row["state"], "running", "it waits: {row} {view}");
    assert_ne!(row["last_turn"]["how"], "failed", "never refused for want of a machine that reaches it: {row}");
    assert_eq!(row["node"], Value::Null, "{row}");

    // The vault box connects: it runs there.
    let (mut on_vault, _) = StandIn::welcomed(&hub.address(), &vault_box, &vault_key).await;
    let turn = a_turn(&mut on_vault).await;
    assert_eq!(turn.message.text, "Reconcile");
    no_turn(&mut on_laptop, Duration::from_millis(500), "the laptop, out of reach").await;
    let row = wait("the thread on the vault box", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["node"].as_str() == Some(vault_box.as_str())).then_some(row)
    });
    assert_eq!(row["place"].as_str(), Some(studio.as_str()), "{row}");
}

/// The turn waits until the hub's no-node wait is over, then fails saying
/// why it waited: the error its view shows.
fn failed_saying(client: &mut Client, thread: &str, within: Duration) -> String {
    let deadline = Instant::now() + within;
    loop {
        let (row, view) = client.thread(thread);
        if row["last_turn"]["how"] == "failed" && row["state"] != "running" {
            return view["error"].as_str().unwrap_or_default().to_owned();
        }
        assert!(Instant::now() < deadline, "the turn never failed: {row} {view}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Decision 4: a place that names no node is matched to a machine by its
/// name alone. That machine, connected but out of reach of the work, never
/// runs it, and neither does another connected machine that does reach
/// it: the turn waits for the named one, and says why it waited.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_only_places_same_named_machine_out_of_reach_waits_saying_why() {
    let scratch = Scratch::new("machine-reach-same-name");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "3000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (studio_box, studio_key) = hub.pair("Studio");
    let (desk, desk_key) = hub.pair("Desk");
    let at_desk = place_of(&mut client, &desk);
    let (mut on_studio, _) = StandIn::welcomed(&hub.address(), &studio_box, &studio_key).await;
    let (mut on_desk, _) = StandIn::welcomed(&hub.address(), &desk, &desk_key).await;

    // Sealed work: the Desk reaches it; the machine named Studio (its own
    // place reaching everywhere not sealed) does not.
    let vault = client.created("compartment.create", json!({ "name": "Client C", "sealed": true }));
    let project = client.created("project.create", json!({ "name": "Client C work" }));
    client.done("project.set_compartment", json!({ "project": project, "compartment": vault }));
    client.done("reach.set", json!({ "target": { "kind": "place", "place": at_desk }, "reach": names(&vault) }));
    // A place named like the machine, naming no node, that reaches it.
    let studio = client.created("place.add", json!({ "name": "Studio", "where": "away", "at_once": 1, "when_full": { "then": "queue" }, "reach": names(&vault) }));
    client.done("project.set_places", json!({ "project": project, "tasks": [{ "place": studio, "on": true }] }));

    let thread = client.created("thread.create", json!({ "title": "Ledger", "project": project, "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Reconcile" }));
    let deadline = Instant::now() + QUICK;
    loop {
        let (row, _) = client.thread(&thread);
        if row["state"] == "running" {
            assert_eq!((row["place"].as_str(), row["node"].clone()), (Some(studio.as_str()), Value::Null), "the premise: let in at the name-only Studio, on no machine: {row}");
            break;
        }
        assert!(Instant::now() < deadline, "never let in: {row}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Neither the same-named machine (out of reach) nor the Desk (in
    // reach, but not the one its place names) is sent it.
    no_turn(&mut on_studio, Duration::from_millis(1500), "the machine named Studio, out of reach").await;
    no_turn(&mut on_desk, Duration::from_millis(500), "the Desk, not named by its place").await;
    let (row, _) = client.thread(&thread);
    assert_eq!(row["node"], Value::Null, "sent nowhere: {row}");

    // Its wait over, it fails saying why it waited: the named machine.
    let error = failed_saying(&mut client, &thread, QUICK);
    assert!(error.contains("Studio does not reach its work"), "it says why it waited: {error:?}");
    no_turn(&mut on_desk, Duration::from_millis(300), "the Desk, not named by its place").await;
    no_turn(&mut on_studio, Duration::from_millis(300), "the machine named Studio, out of reach").await;
}

/// A flexible place (the one the hub made for a machine, nothing keeping
/// the thread there), its machine away: the turn goes only to a fallback
/// place that reaches the work. With none of them connected, the only
/// connected machine out of reach, it waits rather than run there; once a
/// machine whose place reaches the work connects, work runs there. Its wait
/// over, it never says no connected machine reaches its work (`#28587`
/// M2): the Desk is at no place it may run at, so reaching the work would
/// not let it run there. Its machine is away, and that is all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_flexible_place_falls_back_only_to_a_machine_that_reaches_the_work() {
    let scratch = Scratch::new("machine-reach-fallback");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "3000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, _) = hub.pair("Laptop");
    let (vault_box, vault_key) = hub.pair("Vault box");
    let (desk, desk_key) = hub.pair("Desk");
    let (at_laptop, at_vault) = (place_of(&mut client, &laptop), place_of(&mut client, &vault_box));
    // Only the Desk is connected; it reaches everywhere not sealed.
    let (mut on_desk, _) = StandIn::welcomed(&hub.address(), &desk, &desk_key).await;

    let vault = client.created("compartment.create", json!({ "name": "Client D", "sealed": true }));
    let project = client.created("project.create", json!({ "name": "Client D work" }));
    client.done("project.set_compartment", json!({ "project": project, "compartment": vault }));
    client.done("reach.set", json!({ "target": { "kind": "place", "place": at_laptop }, "reach": names(&vault) }));
    client.done("reach.set", json!({ "target": { "kind": "place", "place": at_vault }, "reach": names(&vault) }));
    client.done("project.set_places", json!({ "project": project, "tasks": [{ "place": at_laptop, "on": true }] }));

    let thread = client.created("thread.create", json!({ "title": "Audit", "project": project, "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let deadline = Instant::now() + QUICK;
    loop {
        let (row, _) = client.thread(&thread);
        if row["state"] == "running" {
            assert_eq!((row["place"].as_str(), row["node"].clone()), (Some(at_laptop.as_str()), Value::Null), "the premise: let in at the laptop's own place, the laptop away: {row}");
            break;
        }
        assert!(Instant::now() < deadline, "never let in: {row}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Its only fallback is the laptop's own place (its project offers only
    // that): the Desk, connected but out of reach, is never sent it. It
    // waits, then fails saying why.
    no_turn(&mut on_desk, Duration::from_millis(1500), "the Desk, out of reach").await;
    let error = failed_saying(&mut client, &thread, QUICK);
    assert!(!error.contains("no connected machine reaches its work"), "reach kept it from no fallback: {error:?}");
    assert!(error.contains("no node was there to run it"), "it waited for its machine, away: {error:?}");
    no_turn(&mut on_desk, Duration::from_millis(300), "the Desk, out of reach").await;

    // The vault box's place offered too, and the vault box connected: a
    // new thread runs on the vault box (at its place, or falling back to
    // it from the laptop's, the laptop still away), never the Desk.
    client.done("project.set_places", json!({ "project": project, "tasks": [{ "place": at_laptop, "on": true }, { "place": at_vault, "on": true }] }));
    let (mut on_vault, _) = StandIn::welcomed(&hub.address(), &vault_box, &vault_key).await;
    let second = client.created("thread.create", json!({ "title": "Audit again", "project": project, "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": second, "text": "Second" }));
    // The first thread's message, still queued, may run there too now:
    // both go to the vault box, whichever comes first.
    let mut ran = Vec::new();
    while !ran.contains(&"Second".to_owned()) {
        let turn = a_turn(&mut on_vault).await;
        assert!(["First", "Second"].contains(&turn.message.text.as_str()), "only the two threads' messages: {}", turn.message.text);
        ran.push(turn.message.text.clone());
        assert!(ran.len() <= 2, "each runs once: {ran:?}");
    }
    no_turn(&mut on_desk, Duration::from_millis(500), "the Desk, out of reach").await;
}

/// `#18963` Note 2 (`#27321` R2): open work let in at no place while no
/// place of the workspace took threads waits for a machine. A place for
/// threads comes meanwhile: the places would now send its turn to any
/// connected machine, though `start_among` would never let it in at no
/// place again. The machine that connects is never sent it; the turn fails
/// at once saying why, its message still queued.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn untargeted_open_work_at_no_place_is_never_sent_to_a_machine_once_a_place_takes_threads() {
    let scratch = Scratch::new("machine-reach-unplaced");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_NO_NODE_MS", "30000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, laptop_key) = hub.pair("Laptop");
    // No place takes threads: the laptop's own is removed.
    let at_laptop = place_of(&mut client, &laptop);
    client.done("place.remove", json!({ "place": at_laptop }));

    let project = client.created("project.create", json!({ "name": "Launch" }));
    let thread = client.created("thread.create", json!({ "title": "Tidy", "project": project, "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": thread, "text": "Tidy up" }));
    let deadline = Instant::now() + QUICK;
    loop {
        let (row, _) = client.thread(&thread);
        if row["state"] == "running" {
            assert_eq!((row["place"].clone(), row["node"].clone()), (Value::Null, Value::Null), "the premise: let in at no place, on no machine: {row}");
            break;
        }
        assert!(Instant::now() < deadline, "never let in: {row}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // A place for threads comes (reaching only threads outside projects,
    // so the thread is never let in there either); then the laptop
    // connects.
    client.created("place.add", json!({ "name": "Studio", "where": "away", "at_once": 1, "when_full": { "then": "queue" }, "reach": { "projects": { "kind": "none" }, "threads": { "kind": "all_outside" } } }));
    let (mut on_laptop, _) = StandIn::welcomed(&hub.address(), &laptop, &laptop_key).await;
    let deadline = Instant::now() + QUICK;
    let (row, view) = loop {
        no_turn(&mut on_laptop, Duration::from_millis(250), "the laptop, no place of the thread's").await;
        let (row, view) = client.thread(&thread);
        if row["last_turn"]["how"] == "failed" && row["state"] != "running" {
            break (row, view);
        }
        assert!(Instant::now() < deadline, "the turn was never refused: {row} {view}");
    };
    no_turn(&mut on_laptop, Duration::from_millis(500), "the laptop, no place of the thread's").await;
    assert_eq!(row["node"], Value::Null, "nothing written of a machine: {row}");
    assert!(row["queued"].as_array().unwrap().iter().any(|q| q["text"] == "Tidy up"), "its message is still queued: {row}");
    let error = view["error"].as_str().unwrap_or_default();
    assert!(error.contains(pill_record::NO_PLACE_UNPLACED), "it failed saying why: {view}");
}

/// A pool sandbox's node row, once its hello has said which provider's
/// sandbox it runs in.
#[cfg(unix)]
fn wait_pool_row(client: &mut Client, node: &str, provider: &str) {
    let deadline = Instant::now() + QUICK;
    loop {
        let row = client.get("row", json!({ "kind": "node", "id": node }))["row"].clone();
        if row["sandbox"].as_str() == Some(provider) {
            return;
        }
        assert!(Instant::now() < deadline, "the node never said it is the provider's sandbox: {row}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The thread's last turn, once it ended failed and the thread is at rest.
#[cfg(unix)]
fn failed_turn(client: &mut Client, thread: &str) -> (String, String) {
    let deadline = Instant::now() + QUICK;
    loop {
        let (row, view) = client.thread(thread);
        if row["last_turn"]["how"] == "failed" && row["state"] != "running" {
            return (row["last_turn"]["turn"].as_str().unwrap_or_default().to_owned(), view["error"].as_str().unwrap_or_default().to_owned());
        }
        assert!(Instant::now() < deadline, "the turn never failed: {row} {view}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// itm_01MAD5GE9VH6BZ1K7EQ2DMTSGH (Review 1 `#46031` P2-1, Step 4 P2-1 and
/// m-2b): a thread living in a provider's pool sandbox with no target of
/// its own (the runner's no-target placing, `node_for`'s lives-on arm)
/// runs there only while the provider covers its work. Narrowed past it,
/// its next turn is never sent to the sandbox: it fails at once naming the
/// provider, and the refusal lasts, so the sandbox coming up again fails
/// nothing again; the provider widened back lets go of it and the queued
/// message runs there. Removed, it fails pointing to the thread's own
/// target, never Places.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_in_a_pool_sandbox_with_no_target_is_refused_while_its_provider_does_not_reach_it() {
    let scratch = Scratch::new("machine-reach-pool");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, _) = hub.pair("Laptop");
    let at_laptop = place_of(&mut client, &laptop);
    // A provider whose sandboxes take a thread's work as nodes of its pool
    // (no endpoint of its own: never a cloud sandbox of the thread's own).
    let plugin = scratch.dir.join("pill-sandbox-pool");
    std::fs::write(&plugin, "#!/bin/sh\necho '{\"api\":1,\"name\":\"Pool\",\"fields\":{}}'\n").unwrap();
    std::fs::set_permissions(&plugin, <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755)).unwrap();
    client.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin.display().to_string(), "name": "Pool" }));
    let providers = client.get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }))["row"]["sandbox_providers"].clone();
    let pool = providers.as_array().unwrap().iter().find(|p| p["name"] == "Pool").and_then(|p| p["id"].as_str()).expect("the provider").to_owned();
    let (sandbox, sandbox_key) = hub.pair("pool-1");
    let mut on_pool = StandIn::welcomed_in_sandbox(&hub.address(), &sandbox, &sandbox_key, &["durable_steer"], &pool).await;
    wait_pool_row(&mut client, &sandbox, &pool);

    let project = client.created("project.create", json!({ "name": "Ours" }));
    let other = client.created("project.create", json!({ "name": "Theirs" }));
    client.done("project.set_places", json!({ "project": project, "tasks": [{ "place": at_laptop, "on": true }] }));
    let thread = client.created("thread.create", json!({ "title": "Build", "project": project, "harness": "a-harness" }));

    // Its first turn, by its own target, runs in the pool sandbox; its
    // target cleared, it lives there with none.
    client.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{pool}") }));
    client.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let turn = a_turn(&mut on_pool).await;
    assert_eq!(turn.message.text, "First");
    run(&mut on_pool, &mut client, &turn, 1).await;
    client.done("thread.set_target", json!({ "thread": thread, "target": null }));
    let (row, _) = client.thread(&thread);
    assert_eq!((row["node"].as_str(), row["target"].clone()), (Some(sandbox.as_str()), Value::Null), "the premise: it lives in the pool sandbox, no target: {row}");

    // Narrowed to another project: never sent there, failed at once.
    let theirs = json!({ "projects": { "kind": "only", "projects": [other] }, "threads": { "kind": "none" } });
    client.done("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": pool }, "reach": theirs, "force": true }));
    client.done("thread.send", json!({ "thread": thread, "text": "Second" }));
    let (refused_turn, error) = failed_turn(&mut client, &thread);
    assert!(error.contains("Pool does not reach this work"), "it says the provider no longer reaches it: {error:?}");
    no_turn(&mut on_pool, Duration::from_millis(500), "the narrowed provider's sandbox").await;
    let (row, _) = client.thread(&thread);
    assert!(row["queued"].as_array().unwrap().iter().any(|q| q["text"] == "Second"), "its message is still queued: {row}");

    // Lasting: the sandbox coming up again fails nothing again.
    drop(on_pool);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut on_pool = StandIn::welcomed_in_sandbox(&hub.address(), &sandbox, &sandbox_key, &["durable_steer"], &pool).await;
    no_turn(&mut on_pool, Duration::from_millis(1500), "the narrowed provider's sandbox, up again").await;
    let (row, _) = client.thread(&thread);
    assert_eq!(row["last_turn"]["turn"].as_str(), Some(refused_turn.as_str()), "no second failed turn: {row}");

    // Widened back: the refusal is let go of and the queued message runs there.
    let everywhere = json!({ "projects": { "kind": "all" }, "threads": { "kind": "all_outside" } });
    client.done("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": pool }, "reach": everywhere, "force": true }));
    let turn = a_turn(&mut on_pool).await;
    assert_eq!(turn.message.text, "Second", "the queued head runs once the provider reaches it again");
    let from = client.list(&thread).last().map(|piece| piece.seq + 1).unwrap_or(1);
    run(&mut on_pool, &mut client, &turn, from).await;

    // Removed: failed, pointing to its own target.
    client.done("sandbox_provider.remove", json!({ "provider": pool }));
    client.done("thread.send", json!({ "thread": thread, "text": "Third" }));
    let (_, error) = failed_turn(&mut client, &thread);
    assert!(error.contains("pool-1 runs in a sandbox whose provider was removed") && error.contains("`thread_set_target`"), "it says why and what moves it: {error:?}");
    assert!(!error.contains("Places first"), "never 'add it in Places': {error:?}");
    no_turn(&mut on_pool, Duration::from_millis(500), "the removed provider's sandbox").await;
}

/// A hub with a laptop that runs one thread at once and `pool-1`, connected,
/// the one sandbox of a provider (`Pool`) that runs jobs alone. Its folder is
/// lent by the test, never a field here: a field left out by the `..` of
/// `let Pooled { .. } = pooled(..)` is dropped at that line, and the running
/// hub's folder was removed with it (`itm_01MAHK3YCN5FKBV3PN440TAKRA`).
#[cfg(unix)]
struct Pooled {
    hub: HubProcess,
    client: Client,
    laptop: String,
    at_laptop: String,
    pool: String,
    sandbox: String,
    sandbox_key: String,
    on_pool: StandIn,
}

#[cfg(unix)]
async fn pooled(scratch: &Scratch) -> Pooled {
    pooled_with(scratch, &[]).await
}

/// [`pooled`], its hub started with `env`.
#[cfg(unix)]
async fn pooled_with(scratch: &Scratch, env: &[(&str, &str)]) -> Pooled {
    let hub = HubProcess::start(&scratch.dir, env);
    let mut client = hub.client();
    client.harness("a-harness");
    let (laptop, _) = hub.pair("Laptop");
    let at_laptop = place_of(&mut client, &laptop);
    let plugin = scratch.dir.join("pill-sandbox-pool");
    std::fs::write(&plugin, "#!/bin/sh\necho '{\"api\":1,\"name\":\"Pool\",\"fields\":{}}'\n").unwrap();
    std::fs::set_permissions(&plugin, <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755)).unwrap();
    client.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin.display().to_string(), "name": "Pool" }));
    let providers = client.get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }))["row"]["sandbox_providers"].clone();
    let pool = providers.as_array().unwrap().iter().find(|p| p["name"] == "Pool").and_then(|p| p["id"].as_str()).expect("the provider").to_owned();
    let (sandbox, sandbox_key) = hub.pair("pool-1");
    let on_pool = StandIn::welcomed_in_sandbox(&hub.address(), &sandbox, &sandbox_key, &["durable_steer"], &pool).await;
    wait_pool_row(&mut client, &sandbox, &pool);
    Pooled { hub, client, laptop, at_laptop, pool, sandbox, sandbox_key, on_pool }
}

/// A routine's turn the hub refuses to place where it inherits its target
/// from (where new runs start), the sandbox provider narrowed since to work
/// the routine's is not, fails its run, for good and at once. The run's words
/// name it to nobody: the member alone is told where the turn was tried
/// (`Run.tried`, by id), and a thread the provider does not reach reads
/// neither that nor the words; the turn's own thread is told the id it was
/// sent to, never the provider's name. (A machine narrowed so takes no turn
/// at all: it waits.)
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routines_turn_refused_where_it_inherits_is_named_nowhere_on_its_run() {
    let scratch = Scratch::new("machine-reach-routine");
    let Pooled { hub, mut client, pool, on_pool: _on_pool, .. } = pooled(&scratch).await;
    let theirs = client.created("project.create", json!({ "name": "Theirs" }));
    let only = json!({ "projects": { "kind": "only", "projects": [theirs] }, "threads": { "kind": "none" } });
    client.done("workspace.set_target", json!({ "target": format!("sandbox:{pool}") }));
    let thread = client.created("thread.create", json!({ "title": "Nightly", "harness": "a-harness" }));
    let does = json!({ "kind": "turn", "text": "Look over the night.", "to": { "kind": "thread", "thread": thread } });
    let routine = client.created("routine.create", json!({ "scope": { "kind": "workspace" }, "name": "Night sweep", "when": { "kind": "manual" }, "does": does }));
    client.done("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": pool }, "reach": only, "force": true }));
    client.done("routine.run_now", json!({ "routine": routine }));
    let (_, error) = failed_turn(&mut client, &thread);
    assert!(error.contains(&pool) && error.contains("in reach of this work") && !error.contains("Pool"), "the premise: refused at placement, by its id alone: {error:?}");
    let run = wait("the run to fail", QUICK, || {
        let rows = client.get("rows", json!({ "kind": "run" }));
        let run = rows.as_array()?.iter().map(|row| row["row"].clone()).find(|row| row["routine"] == json!(routine))?;
        (run["result"] == "failed").then_some(run)
    });
    assert_eq!(run["outcome"]["stage"], "turn", "{run}");
    assert!(run["error"].as_str().is_some_and(|why| why.starts_with("its turn failed: ")) && run["error"] == run["outcome"]["message"], "{run}");
    assert_eq!(run["tried"], json!([format!("sandbox:{pool}")]), "the member is told where it was tried: {run}");
    let mut rest = run.clone();
    rest.as_object_mut().unwrap().remove("tried");
    assert!(!rest.to_string().contains("Pool") && !rest.to_string().contains(&pool), "named nowhere else: {run}");

    // The same run, read by a thread the provider does not reach, at work on
    // a machine of its own.
    let (desk, desk_key) = hub.pair("Desk");
    let (mut on_desk, _) = StandIn::welcomed(&hub.address(), &desk, &desk_key).await;
    let reader = client.created("thread.create", json!({ "title": "Reader", "harness": "a-harness" }));
    client.done("thread.set_target", json!({ "thread": reader, "target": format!("node:{desk}") }));
    client.done("thread.send", json!({ "thread": reader, "text": "How did the night go?" }));
    let turn = a_turn(&mut on_desk).await;
    assert_eq!(turn.thread.as_str(), reader);
    on_desk.applied(&turn.id).await;
    on_desk.send(&NodeFrame::Entry(mark_piece(&turn.thread, 1, started()))).await;
    on_desk.until("the start, acknowledged", |frame| acked(frame, &turn.thread, 1)).await;
    let arguments = json!({ "collection": "runs", "id": run["id"], "view": "full" });
    on_desk.send(&NodeFrame::ToolCall(ToolCallFrame { call: "the-run".into(), thread: turn.thread.clone(), tool: "record_rows".into(), arguments, at: now_ms() })).await;
    let result = on_desk
        .until("the run, read", |frame| match frame {
            HubFrame::ToolResult(result) if result.call == "the-run" => Some(result.clone()),
            _ => None,
        })
        .await;
    assert_eq!(result.error, None);
    let answer: Value = serde_json::from_str(&result.content).unwrap_or_else(|why| panic!("{why}: {}", result.content));
    let read = answer["rows"].as_array().and_then(|rows| rows.iter().find(|row| row["id"] == run["id"])).unwrap_or_else(|| panic!("the thread reads the run: {answer}"));
    assert_eq!((&read["result"], &read["outcome"]["stage"]), (&json!("failed"), &json!("turn")), "{read}");
    assert!(read.get("tried").is_none(), "no thread is told where it was tried: {read}");
    assert!(read["error"] == pill_record::UNTOLD_RUN && read["outcome"]["message"] == pill_record::UNTOLD_RUN, "nor why, of a provider it is not told of: {read}");
    assert!(!result.content.contains("Pool") && !result.content.contains(&pool), "named nowhere in what it reads: {answer}");
}

/// `project` moves into a sealed compartment the laptop's place reaches:
/// that compartment.
#[cfg(unix)]
fn seal(client: &mut Client, project: &str, at_laptop: &str) -> String {
    let vault = client.created("compartment.create", json!({ "name": "Vault", "sealed": false }));
    client.done("project.set_compartment", json!({ "project": project, "compartment": vault }));
    client.done("reach.set", json!({ "target": { "kind": "place", "place": at_laptop }, "reach": names(&vault), "force": true }));
    client.done("compartment.update", json!({ "compartment": vault, "sealed": true }));
    vault
}

/// itm_01M9W1KBCK6YJX48WYN1HDQ664 (Review 1 P2-2): sealed work never runs on
/// a provider's pool sandbox, which has no place to reach its compartment,
/// and is told so at once, though the laptop's place reaches it: a thread
/// living there, with a target of its own or none, and one only sent there,
/// which was left waiting for another sandbox to connect. Never sent there,
/// its message still queued. That lasts, whichever it is: the sandbox coming
/// up again fails nothing again, and the compartment opened lets go of it,
/// so the queued message runs there (Review 2 P2).
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sealed_work_on_a_pool_sandbox_is_refused_saying_what_would_let_it_run() {
    let scratch = Scratch::new("machine-reach-pool-sealed");
    let Pooled { hub, mut client, at_laptop, pool, sandbox, sandbox_key, mut on_pool, .. } = pooled(&scratch).await;
    let in_pool = format!("sandbox:{pool}");
    let project = client.created("project.create", json!({ "name": "Ours" }));
    client.done("project.set_places", json!({ "project": project, "tasks": [{ "place": at_laptop, "on": true }] }));
    let mut threads = Vec::new();
    for title in ["Its own target", "No target"] {
        let thread = client.created("thread.create", json!({ "title": title, "project": project, "harness": "a-harness" }));
        client.done("thread.set_target", json!({ "thread": thread, "target": in_pool }));
        client.done("thread.send", json!({ "thread": thread, "text": "First" }));
        let turn = a_turn(&mut on_pool).await;
        run(&mut on_pool, &mut client, &turn, 1).await;
        assert_eq!(client.thread(&thread).0["node"].as_str(), Some(sandbox.as_str()), "the premise: it lives there");
        threads.push(thread);
    }
    client.done("thread.set_target", json!({ "thread": threads[1], "target": null }));
    let never = client.created("thread.create", json!({ "title": "Never ran", "project": project, "harness": "a-harness" }));
    client.done("thread.set_target", json!({ "thread": never, "target": in_pool }));
    threads.push(never);

    let vault = seal(&mut client, &project, &at_laptop);
    let mut refused = Vec::new();
    for thread in &threads {
        client.done("thread.send", json!({ "thread": thread, "text": "Second" }));
        let (turn, error) = failed_turn(&mut client, thread);
        refused.push(turn);
        assert!(error.contains(pill_record::POOL_SEALED), "it says why and what would let it run: {error:?}");
        let (row, _) = client.thread(thread);
        assert!(row["queued"].as_array().unwrap().iter().any(|q| q["text"] == "Second"), "its message is still queued: {row}");
        assert!(row["place"].is_null(), "at no machine's place: {row}");
    }
    no_turn(&mut on_pool, Duration::from_millis(700), "the pool sandbox").await;

    // Lasting: the sandbox coming up again fails nothing again.
    drop(on_pool);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut on_pool = StandIn::welcomed_in_sandbox(&hub.address(), &sandbox, &sandbox_key, &["durable_steer"], &pool).await;
    no_turn(&mut on_pool, Duration::from_millis(1500), "the pool sandbox, up again").await;
    for (thread, turn) in threads.iter().zip(&refused) {
        let (row, _) = client.thread(thread);
        assert_eq!((row["last_turn"]["turn"].as_str(), row["state"] == "running"), (Some(turn.as_str()), false), "no second failed turn, nor one running: {row}");
    }

    // The compartment opened: each refusal is let go of, and each queued
    // message runs there.
    client.done("compartment.update", json!({ "compartment": vault, "sealed": false }));
    let mut ran = Vec::new();
    for _ in &threads {
        let turn = a_turn(&mut on_pool).await;
        assert_eq!(turn.message.text, "Second", "the queued head runs once its work is open");
        let from = client.list(turn.thread.as_str()).last().map(|piece| piece.seq + 1).unwrap_or(1);
        run(&mut on_pool, &mut client, &turn, from).await;
        ran.push(turn.thread.to_string());
    }
    ran.sort();
    threads.sort();
    assert_eq!(ran, threads, "each of them, once");
    drop(client);
    drop(hub);
}

/// A message for a provider's pool with none of its sandboxes connected
/// waits, then fails saying so. That is no sandbox that failed to start: the
/// one that comes up is what it waited for, and runs it at once, with
/// nobody acting on its thread (`waves/active` #65017 P1-1).
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_refused_with_no_pool_sandbox_connected_runs_as_one_comes_up() {
    let scratch = Scratch::new("machine-reach-pool-away");
    let Pooled { hub, mut client, pool, sandbox, sandbox_key, on_pool, .. } = pooled_with(&scratch, &[("PILL_HUB_NO_NODE_MS", "300")]).await;
    on_pool.close().await;
    let thread = client.created("thread.create", json!({ "title": "Never ran", "harness": "a-harness" }));
    client.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{pool}") }));
    client.done("thread.send", json!({ "thread": thread, "text": "First" }));
    let (_, error) = failed_turn(&mut client, &thread);
    assert!(error.contains("no Pool sandbox is connected yet"), "it says what it waited for: {error:?}");

    let mut on_pool = StandIn::welcomed_in_sandbox(&hub.address(), &sandbox, &sandbox_key, &["durable_steer"], &pool).await;
    let turn = a_turn(&mut on_pool).await;
    assert_eq!((turn.thread.as_str(), turn.message.text.as_str()), (thread.as_str(), "First"), "the queued message runs there");
    drop(client);
    drop(hub);
}

/// A thread a pool sandbox runs asks for a run in one whose sealed work may
/// not run there, noted on no machine: refused before the record is asked, so
/// one at rest is queued no turn, and one whose turn waits for its own machine
/// keeps it. A helper not made yet is made and runs there.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_sandbox_asks_for_no_run_in_a_thread_of_sealed_work() {
    let scratch = Scratch::new("machine-reach-pool-asks");
    let Pooled { hub, mut client, laptop, at_laptop, pool, mut on_pool, .. } = pooled(&scratch).await;
    let parent = client.created("thread.create", json!({ "title": "Parent", "harness": "a-harness" }));
    client.done("thread.set_target", json!({ "thread": parent, "target": format!("sandbox:{pool}") }));
    client.done("thread.send", json!({ "thread": parent, "text": "First" }));
    let turn = a_turn(&mut on_pool).await;
    let pid = turn.thread.clone();
    on_pool.applied(&turn.id).await;
    on_pool.send(&NodeFrame::Entry(mark_piece(&pid, 1, started()))).await;
    on_pool.until("the start, acknowledged", |frame| acked(frame, &pid, 1)).await;

    // The laptop its project runs on is away.
    let project = client.created("project.create", json!({ "name": "Ours" }));
    client.done("project.set_places", json!({ "project": project, "tasks": [{ "place": at_laptop, "on": true }] }));
    seal(&mut client, &project, &at_laptop);
    let idle = client.created("thread.create", json!({ "title": "At rest", "project": project, "harness": "a-harness" }));
    let waiting = client.created("thread.create", json!({ "title": "Waits for the laptop", "project": project, "harness": "a-harness", "target": format!("node:{laptop}") }));
    client.done("thread.send", json!({ "thread": waiting, "text": "Go on" }));
    wait("its turn, waiting for the laptop", QUICK, || (client.thread(&waiting).0["state"] == "running").then_some(()));

    let ask = |thread: &pill_proto::ThreadId, at: i64| {
        NodeFrame::Helper(HelperFrame { thread: thread.clone(), parent: pid.clone(), title: "Looks it up".into(), harness: "a-harness".into(), model: None, at, role: None, in_vm: None })
    };
    for (at, thread) in [(1, &idle), (2, &waiting)] {
        let before = client.thread(thread).0;
        let id = pill_proto::ThreadId::parse(thread).unwrap();
        on_pool.send(&ask(&id, at)).await;
        let why = tokio::time::timeout(QUICK, on_pool.until("its refusal", |frame| match frame {
            HubFrame::HelperRefused(refusal) if refusal.helper == id => Some(refusal.reason.clone()),
            HubFrame::HelperGranted(grant) if grant.thread == id => panic!("sealed work let go on the pool sandbox"),
            _ => None,
        }))
        .await
        .expect("its refusal in time");
        assert!(why.contains(pill_record::POOL_SEALED), "{why}");
        // Whatever the asking would have written is written by now.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let after = client.thread(thread).0;
        for field in ["rev", "state", "turn", "last_turn", "node"] {
            assert_eq!(after[field], before[field], "{field} of {after}");
        }
    }

    let new: pill_proto::ThreadId = pill_proto::IdGen::new().id(now_ms());
    on_pool.send(&ask(&new, 3)).await;
    tokio::time::timeout(QUICK, on_pool.until("the hub's leave", |frame| match frame {
        HubFrame::HelperGranted(grant) if grant.helper == new || grant.thread == new => Some(()),
        HubFrame::HelperRefused(no) if no.helper == new => panic!("refused: {}", no.reason),
        _ => None,
    }))
    .await
    .expect("its leave in time");
    drop(client);
    drop(hub);
}

/// Review 1 P2-1: a helper a harness on a pool sandbox starts runs there,
/// whatever its role's target says, and its row says so. The hub sends no
/// such run, so it is judged as its node is given leave: a later task that
/// waited while its project was sealed is refused then, never let go on the
/// pool sandbox.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_sandboxs_helper_runs_there_and_one_that_waited_is_judged_again_before_it_may() {
    let scratch = Scratch::new("machine-reach-pool-helper");
    let Pooled { hub, mut client, laptop, at_laptop, pool, sandbox, mut on_pool, .. } = pooled(&scratch).await;
    let project = client.created("project.create", json!({ "name": "Ours" }));
    client.done("project.set_places", json!({ "project": project, "tasks": [{ "place": at_laptop, "on": true }] }));
    let roles = client.get("rows", json!({ "kind": "role" }));
    let workhorse = roles.as_array().unwrap().iter().find(|row| row["row"]["scope"]["project"] == project.as_str() && row["row"]["project_role"] == "workhorse").expect("its workhorse role")["row"]["id"].as_str().unwrap().to_owned();
    client.done("role.update", json!({ "role": workhorse, "harness": "a-harness", "target": format!("node:{laptop}") }));
    let parent = client.created("thread.create", json!({ "title": "Parent", "project": project, "harness": "a-harness" }));
    client.done("thread.set_target", json!({ "thread": parent, "target": format!("sandbox:{pool}") }));
    client.done("thread.send", json!({ "thread": parent, "text": "First" }));
    let turn = a_turn(&mut on_pool).await;
    let pid = turn.thread.clone();
    on_pool.applied(&turn.id).await;
    on_pool.send(&NodeFrame::Entry(mark_piece(&pid, 1, started()))).await;
    on_pool.until("the start, acknowledged", |frame| acked(frame, &pid, 1)).await;

    // Its role sends its threads to the laptop: started here, it runs here.
    let first = HelperFrame { thread: pill_proto::IdGen::new().id(now_ms()), parent: pid.clone(), title: "Looks it up".into(), harness: "a-harness".into(), model: None, at: 1, role: Some("workhorse".into()), in_vm: None };
    on_pool.send(&NodeFrame::Helper(first.clone())).await;
    let grant = tokio::time::timeout(QUICK, on_pool.until("the hub's leave", |frame| match frame {
        HubFrame::HelperGranted(grant) => Some(grant.clone()),
        HubFrame::HelperRefused(no) => panic!("refused: {}", no.reason),
        _ => None,
    }))
    .await
    .expect("its leave in time");
    let helper = grant.thread.clone();
    on_pool.applied(&grant.id).await;
    let (row, _) = client.thread(helper.as_str());
    assert_eq!((row["state"].as_str(), row["node"].as_str(), row["place"].clone()), (Some("running"), Some(sandbox.as_str()), Value::Null), "{row}");
    on_pool.send(&NodeFrame::Entry(mark_piece(&helper, 1, started()))).await;
    on_pool.send(&NodeFrame::Entry(mark_piece(&helper, 2, ended(TurnOutcome::Completed)))).await;
    client.at_rest(helper.as_str(), 0, QUICK);

    // A later task for it waits while its project is paused; its parent's
    // turn ends, and the project is sealed meanwhile.
    client.done("project.pause", json!({ "project": project, "reason": "On hold" }));
    on_pool.send(&NodeFrame::Helper(HelperFrame { at: 2, ..first })).await;
    let waits = tokio::time::timeout(QUICK, on_pool.until("word that it waits", |frame| match frame {
        HubFrame::HelperQueued(queued) => Some(queued.helper.clone()),
        HubFrame::HelperGranted(_) => panic!("let go while its project is paused"),
        _ => None,
    }))
    .await
    .expect("word in time");
    assert_eq!(waits, helper);
    on_pool.send(&NodeFrame::Entry(mark_piece(&pid, 2, ended(TurnOutcome::Completed)))).await;
    client.at_rest(&parent, 1, QUICK);
    seal(&mut client, &project, &at_laptop);

    client.done("project.resume", json!({ "project": project }));
    let why = tokio::time::timeout(QUICK, on_pool.until("its refusal", |frame| match frame {
        HubFrame::HelperRefused(refusal) if refusal.helper == helper => Some(refusal.reason.clone()),
        HubFrame::HelperGranted(grant) if grant.thread == helper => panic!("sealed work let go on the pool sandbox"),
        _ => None,
    }))
    .await
    .expect("its refusal in time");
    assert!(why.contains(pill_record::POOL_SEALED), "{why}");
    let row = wait("the helper, at rest", QUICK, || Some(client.thread(helper.as_str()).0).filter(|row| row["state"] != "running"));
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    drop(client);
    drop(hub);
}
