//! `thread_pin_place` is in every worker's tools (`tools::WORKER_TOOLS`),
//! so on the wire a thread's `thread.pin_place` pins itself alone (or, as
//! its project's Hive, a thread of its project). A thread across a sealed
//! compartment, and a place kept for one, read to it exactly as ids that
//! name nothing, in `thread.pin_place` and `thread.handoff` alike.
//!
//! Run with `cargo test -p pill-hub --test nodes pin_place_auth::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

async fn start(name: &str, t0: i64) -> (Scratch, Hub, Client, MemberId) {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    (scratch, hub, member, owner)
}

async fn apply(hub: &Hub, id: &str, actor: Actor, command: Command) -> Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

fn made<T: std::str::FromStr>(applied: &Applied) -> T
where
    T::Err: std::fmt::Debug,
{
    match &applied.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

async fn place(hub: &Hub, owner: &MemberId, id: &str, name: &str, projects: Option<ProjectReach>) -> PlaceId {
    let me = Actor::Member { member: owner.clone() };
    let add = PlaceAdd {
        region: None,
        reach: None,
        kind: PlaceKind::Node,
        id: None,
        keeps_idle: None,
        updates: None,
        provider: String::new(),
        name: name.into(),
        location: Where::Here,
        at_once: 2,
        when_full: WhenFull::Queue,
    };
    let place: PlaceId = made(&apply(hub, id, me.clone(), Command::PlaceAdd(add)).await);
    if let Some(projects) = projects {
        let set = ReachSet { inherit: false, target: ReachTarget::Place { place: place.clone() }, reach: Some(Reach { projects, ..Reach::nowhere() }), force: true };
        apply(hub, &format!("{id}-reach"), me, Command::ReachSet(set)).await;
    }
    place
}

/// The project's role of `kind` (`hive` or `workhorse`).
fn role_of(member: &mut Client, project: &str, kind: &str) -> RoleId {
    let roles = member.get("rows", json!({ "kind": "role" }));
    let id = roles
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["row"]["scope"]["project"] == project && row["row"]["project_role"] == kind))
        .and_then(|row| row["row"]["id"].as_str())
        .unwrap_or_else(|| panic!("the project's {kind} role: {roles}"));
    RoleId::parse(id).unwrap()
}

/// A workhorse thread its project's Hive starts.
async fn worker(hub: &Hub, hive: &ThreadId, project: &str, role: &RoleId, id: &str, title: &str) -> ThreadId {
    let create = ThreadCreate {
        id: None,
        project: Some(ProjectId::parse(project).unwrap()),
        title: title.into(),
        ask: None,
        role: Some(role.clone()),
        model: None,
        harness: None,
        place: None,
        origin: None,
        parent: None,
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
    made(&apply(hub, id, Actor::Thread { thread: hive.clone() }, Command::ThreadCreate(create)).await)
}

async fn pinned(hub: &Hub, thread: &ThreadId) -> Option<PlaceId> {
    let id = thread.clone();
    hub.record.read(move |store| Ok(store.find::<Thread>(id.as_str())?.expect("the thread").pinned_place)).await.unwrap()
}

/// A client speaking as a thread, its token good. A workhorse may not read
/// `hub.status` (a Hive tool): the list of reads is any caller's.
fn as_thread(hub: &Hub, thread: &ThreadId, t0: i64) -> Client {
    let token = hub.tokens.for_thread(thread, t0).unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "thread", "token": token }));
    wait("the thread's token to be good", Duration::from_secs(10), || (client.ask(json!({ "do": "reads" }))["ok"] == true).then_some(()));
    client
}

/// A refusal on the wire, its id written out of it.
fn without(refused: &Value, id: &str) -> String {
    refused.to_string().replace(id, "<id>")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_pins_no_peer_and_sealed_ids_read_as_missing_on_the_wire() {
    let t0 = 1_900_000_000_000;
    let (_scratch, hub, mut member, owner) = start("pin-place-auth", t0).await;
    let books = member.created("project.create", json!({ "name": "Books" }));
    let vault = member.created("project.create", json!({ "name": "Vault" }));
    let sealed = CompartmentId::parse(&member.created("compartment.create", json!({ "name": "Sealed", "sealed": true }))).unwrap();
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    // A discussion the member starts in a project is with its Hive.
    let hive = ThreadId::parse(&member.created("thread.create", json!({ "title": "Hive", "project": books }))).unwrap();
    let audit = ThreadId::parse(&member.created("thread.create", json!({ "title": "Audit", "project": vault }))).unwrap();
    let workhorse = role_of(&mut member, &books, "workhorse");
    let ledger = worker(&hub, &hive, &books, &workhorse, "ledger", "Ledger").await;
    let receipts = worker(&hub, &hive, &books, &workhorse, "receipts", "Receipts").await;
    let open = place(&hub, &owner, "open", "Open box", None).await;
    let strongroom = place(&hub, &owner, "strongroom", "Strongroom box", Some(ProjectReach::Compartments { compartments: vec![sealed] })).await;
    let (no_thread, no_place) = ("thr_01M9A5T4XQ0S44Q5BAK8ENDVZC", "plc_01M9A5T4XQ0S44Q5BAK8ENDVZC");

    let mut client = as_thread(&hub, &ledger, t0);
    let mut hive_client = as_thread(&hub, &hive, t0);
    // Another thread of its project: not its to pin, with a place or none.
    for place in [json!(open), Value::Null] {
        let refused = client.cmd("thread.pin_place", json!({ "thread": receipts, "place": place })).expect_err("a peer's thread");
        assert_eq!(refused["rejected"]["why"], "not_allowed", "{refused}");
    }
    assert_eq!(pinned(&hub, &receipts).await, None, "a worker pinned its peer");
    // `thread_handoff` is a worker's tool (itm_01M9FBT71B51DMVZ7Q2BDF7PQ3),
    // held by the record to itself and the threads it started: a peer's is
    // not its to hand off.
    let refused = client.cmd("thread.handoff", json!({ "thread": receipts, "place": open })).expect_err("a peer's thread");
    assert_eq!(refused["rejected"]["why"], "not_allowed", "{refused}");

    // A thread across the sealed compartment: as one that is not there, to
    // a worker's pin and to a Hive's pin and handoff alike.
    for (who, name) in [("worker", "thread.pin_place"), ("worker", "thread.handoff"), ("hive", "thread.pin_place"), ("hive", "thread.handoff")] {
        let caller = if who == "hive" { &mut hive_client } else { &mut client };
        // A handoff names what it goes on with; a pin may name nothing.
        let places = if name == "thread.handoff" { vec![json!(open)] } else { vec![json!(open), Value::Null] };
        for place in &places {
            let gone = caller.cmd(name, json!({ "thread": no_thread, "place": place })).expect_err("no such thread");
            assert_eq!(gone["rejected"]["why"], "not_found", "{who} {name}: {gone}");
            let kept = caller.cmd(name, json!({ "thread": audit, "place": place })).expect_err("a sealed thread");
            assert_eq!(without(&kept, audit.as_str()), without(&gone, no_thread), "{who} {name}: a sealed thread reads apart from a missing one");
        }
    }
    assert_eq!(pinned(&hub, &audit).await, None);

    // A place kept for the sealed compartment: as one that is not there,
    // its name never told.
    for (who, name, target) in [("worker", "thread.pin_place", &ledger), ("hive", "thread.pin_place", &receipts), ("hive", "thread.handoff", &receipts)] {
        let caller = if who == "hive" { &mut hive_client } else { &mut client };
        let gone = caller.cmd(name, json!({ "thread": target, "place": no_place })).expect_err("no such place");
        assert_eq!(gone["rejected"]["why"], "not_found", "{who} {name}: {gone}");
        let kept = caller.cmd(name, json!({ "thread": target, "place": strongroom })).expect_err("a sealed place");
        assert_eq!(without(&kept, strongroom.as_str()), without(&gone, no_place), "{who} {name}: a sealed place reads apart from a missing one");
        assert!(!kept.to_string().contains("Strongroom"), "{who} {name}: the sealed place's name was told: {kept}");
    }
    assert_eq!(pinned(&hub, &ledger).await, None);
    assert_eq!(pinned(&hub, &receipts).await, None);

    // Itself, it pins to a place that reaches it.
    client.done("thread.pin_place", json!({ "thread": ledger, "place": open }));
    assert_eq!(pinned(&hub, &ledger).await, Some(open.clone()));
    // And hands itself off there: taken, and nothing to change.
    let own = client.cmd("thread.handoff", json!({ "thread": ledger, "place": open })).expect("a worker hands itself off");
    assert_eq!(own["output"]["kind"], "skipped", "{own}");
    // Its project's Hive pins its peer.
    hive_client.done("thread.pin_place", json!({ "thread": receipts, "place": open }));
    assert_eq!(pinned(&hub, &receipts).await, Some(open));
    hub.stop().await;
}
