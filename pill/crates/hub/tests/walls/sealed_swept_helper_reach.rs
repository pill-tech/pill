//! `#12307` N3, read by the hub: a helper outside projects whose parent
//! was removed (as `check_ins::sweep` removes an aged-out hidden check-in
//! and keeps its helpers, `parent` still naming the removed row) is read
//! through the removed row. A sealed project's removed thread's helper stays
//! behind its wall: `reach::reaching` keeps it sealed in the project's
//! compartment, and what threads see (`reads::sight_from`, through
//! `Rows::read`) keeps it from open work and open work from it, while the
//! sealed project's own threads stay in its sight. An open project's
//! removed thread's helper stays that project's work.
//!
//! Run with `cargo test -p pill-hub --test walls sealed_swept_helper_reach::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, SqliteStore};
use serde_json::{json, Value};

/// Applies `command` as `by`, and the id of the row it made.
fn made(store: &mut SqliteStore, by: &Actor, n: &mut u32, command: Command, now: Millis) -> String {
    *n += 1;
    let name = command.name();
    match store.apply(&Envelope::new(format!("prep{n}"), by.clone(), command), now) {
        Ok(applied) => match applied.output {
            Output::Created { row } => row.id,
            other => panic!("`{name}` made no row: {other:?}"),
        },
        Err(rejected) => panic!("`{name}` was refused: {rejected} ({rejected:?})"),
    }
}

fn thread(project: Option<&ProjectId>, parent: Option<&ThreadId>, title: &str) -> Command {
    Command::ThreadCreate(ThreadCreate {
        id: None,
        project: project.cloned(),
        title: title.into(),
        ask: None,
        role: None,
        model: None,
        harness: None,
        place: None,
        origin: None,
        parent: parent.map(|p| ThreadParent { thread: p.clone(), parent_as: ParentAs::Helper }),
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
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_whose_parent_was_removed_stays_behind_its_wall() {
    let t0 = 1_900_000_000_000;
    let scratch = Scratch::new("sealed-swept-helper-reach");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();

    // The record as a sweep leaves it, made before the hub starts: a
    // sealed project's thread and an open one's, each with a helper outside
    // projects, then each parent removed with its row kept (`gone`).
    let (vault, compartment, audit, peer, dig, launch, print, errand, home) = {
        let mut store = SqliteStore::open(config.record_path()).unwrap();
        let me = Actor::Member { member: owner.clone() };
        let mut n = 0;
        let mut make = |store: &mut SqliteStore, command: Command| made(store, &me, &mut n, command, t0);
        let vault: ProjectId = make(&mut store, Command::ProjectCreate(ProjectCreate { id: None, name: "Vault".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None })).parse().unwrap();
        let compartment: CompartmentId = make(&mut store, Command::CompartmentCreate(CompartmentCreate { id: None, name: "Sealed".into(), sealed: true })).parse().unwrap();
        let launch: ProjectId = make(&mut store, Command::ProjectCreate(ProjectCreate { id: None, name: "Launch".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None })).parse().unwrap();
        store
            .apply(&Envelope::new("prep-seal", me.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(compartment.clone()) })), t0)
            .unwrap();
        let audit: ThreadId = make(&mut store, thread(Some(&vault), None, "Audit")).parse().unwrap();
        let peer: ThreadId = make(&mut store, thread(Some(&vault), None, "Audit notes")).parse().unwrap();
        let dig: ThreadId = make(&mut store, thread(None, Some(&audit), "Dig")).parse().unwrap();
        let print: ThreadId = make(&mut store, thread(Some(&launch), None, "Print run")).parse().unwrap();
        let errand: ThreadId = make(&mut store, thread(None, Some(&print), "Errand")).parse().unwrap();
        let home: ThreadId = make(&mut store, thread(None, None, "Home plans")).parse().unwrap();
        drop(store);
        let raw = rusqlite::Connection::open(config.record_path()).unwrap();
        for removed in [&audit, &print] {
            assert_eq!(raw.execute("UPDATE r_thread SET gone = 1 WHERE id = ?", [removed.as_str()]).unwrap(), 1);
        }
        drop(raw);
        (vault, compartment, audit, peer, dig, launch, print, errand, home)
    };

    let hub = Hub::start(config, clock).await.unwrap();
    let row = |id: &ThreadId| {
        let id = id.clone();
        let hub = &hub;
        async move { hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap() }
    };
    for (removed, helper) in [(&audit, &dig), (&print, &errand)] {
        assert!(row(removed).await.is_none(), "the parent is removed");
        let kept = row(helper).await.expect("the helper outlives it");
        assert_eq!((kept.project.as_ref(), kept.parent.as_ref().map(|p| &p.thread)), (None, Some(removed)), "the premise: its parent still names the removed row");
    }

    // `reach::reaching` reads through the removed row.
    let reach_of = |id: &ThreadId| {
        let id = id.clone();
        let hub = &hub;
        async move {
            hub.record
                .read(move |store| {
                    let row = store.find::<Thread>(id.as_str())?.expect("live");
                    pill_hub::reach::reaching(store, &row)
                })
                .await
                .unwrap()
        }
    };
    let dug = reach_of(&dig).await;
    assert_eq!(dug.own.project.as_ref(), Some(&vault), "{dug:?}");
    assert!(dug.sealed(), "{dug:?}");
    assert_eq!(wall_of(&dug), Wall::Sealed(compartment.clone()), "wholly inside its sealed compartment");
    let ran = reach_of(&errand).await;
    assert_eq!(ran.own.project.as_ref(), Some(&launch), "{ran:?}");
    assert_eq!(wall_of(&ran), Wall::Open);

    // `#12889` N-1: a device never holds a removed row, so the member's
    // screens are told the helper's `reaching` with its targets
    // (`places.targets`), read through the removed parent as the hub reads
    // it. A thread is never told it.
    let targets = |actor: Actor, args: Value| {
        let hub = &hub;
        async move { pill_hub::targets::read(&hub.record, Some(hub.places.as_ref()), &actor, args).await.unwrap() }
    };
    let member = Actor::Member { member: owner.clone() };
    let sealed = targets(member.clone(), json!({ "thread": dig })).await;
    let own = &sealed["reaching"]["own"];
    assert_eq!((own["project"].as_str(), own["compartment"].as_str(), own["sealed"].as_bool(), own["root"].as_str()), (Some(vault.as_str()), Some(compartment.as_str()), Some(true), Some(audit.as_str())), "{sealed}");
    assert_eq!(sealed["reaching"]["root"]["project"].as_str(), Some(vault.as_str()), "{sealed}");
    assert_eq!(sealed["reaching"]["root"]["sealed"].as_bool(), Some(true), "{sealed}");
    assert!(sealed["reaching"]["between"].as_array().is_some_and(|b| b.is_empty()), "{sealed}");
    // Every key of a side is said, `line` among them (null: the helper replies on no channel), as `@pill/sync` reads it.
    for side in [&sealed["reaching"]["own"], &sealed["reaching"]["root"]] {
        for key in ["project", "compartment", "sealed", "root", "line"] {
            assert!(side.get(key).is_some(), "{key} said: {sealed}");
        }
        assert!(side["line"].is_null(), "{sealed}");
    }
    let open = targets(member.clone(), json!({ "thread": errand })).await;
    let own = &open["reaching"]["own"];
    assert_eq!((own["project"].as_str(), own["compartment"].as_str(), own["sealed"].as_bool(), own["root"].as_str()), (Some(launch.as_str()), None, Some(false), Some(print.as_str())), "{open}");
    assert_eq!(open["reaching"]["root"]["sealed"].as_bool(), Some(false), "{open}");
    assert!(open["reaching"]["own"].get("line").is_some_and(Value::is_null), "{open}");
    let workspace = targets(member.clone(), json!({})).await;
    assert!(workspace.get("reaching").is_none(), "no work asked about, no reaching: {workspace}");
    assert!(workspace["groups"].is_array(), "{workspace}");
    for helper in [&dig, &errand] {
        let told = targets(Actor::Thread { thread: helper.clone() }, json!({})).await;
        assert!(told.get("reaching").is_none(), "a thread is never told its reaching: {told}");
        assert!(told["groups"].is_array(), "{told}");
    }
    // R5: a reaching names the work's root, a swept parent among them, so
    // only the member is told it. No one else asking of a helper by name
    // (a thread, a routine's run, an outside caller, a page, the hub's own
    // reads) is told it, nor any removed parent's id anywhere in the answer.
    let mut ids = IdGen::new();
    let others = [
        Actor::Thread { thread: home.clone() },
        Actor::Routine { routine: ids.id(1) },
        Actor::Outside { name: "an-outside-tool".into() },
        Actor::Page { page: ids.id(2), member: owner.clone() },
        Actor::Hub,
    ];
    for actor in others {
        for helper in [&dig, &errand] {
            let told = targets(actor.clone(), json!({ "thread": helper })).await;
            assert!(told.get("reaching").is_none(), "{actor:?} is never told the reaching: {told}");
            assert!(told["groups"].is_array(), "{actor:?}: {told}");
            let said = told.to_string();
            for removed in [&audit, &print] {
                assert!(!said.contains(removed.as_str()), "{actor:?} is told a removed parent's id ({removed}): {said}");
            }
        }
    }

    // What each thread sees (`sight_from`, through `Rows::read`).
    let threads_of = |thread: &ThreadId| {
        let token = hub.tokens.for_thread(thread, t0).unwrap();
        let mut client = Client::connect(&hub.config.socket, json!({ "kind": "thread", "token": token }));
        wait("the thread's token to be good", Duration::from_secs(10), || (client.ask(json!({ "do": "read", "name": "hub.status", "args": {} }))["ok"] == true).then_some(()));
        let answer: Value = client.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "threads", "limit": 1000 } }));
        assert_eq!(answer["ok"], true, "{answer}");
        answer["result"]["rows"].as_array().unwrap_or_else(|| panic!("no rows: {answer}")).iter().map(|row| row["id"].as_str().unwrap_or_default().to_owned()).collect::<Vec<String>>()
    };
    let seen_by_home = threads_of(&home);
    assert!(!seen_by_home.contains(&dig.to_string()), "an open thread is given the sealed helper as Home work: {seen_by_home:?}");
    assert!(!seen_by_home.contains(&peer.to_string()), "{seen_by_home:?}");
    assert!(seen_by_home.contains(&errand.to_string()), "the open project's helper is open work: {seen_by_home:?}");
    let seen_by_dig = threads_of(&dig);
    assert!(seen_by_dig.contains(&peer.to_string()), "the sealed helper sees its own project's thread: {seen_by_dig:?}");
    assert!(!seen_by_dig.contains(&home.to_string()) && !seen_by_dig.contains(&errand.to_string()), "nor anything open: {seen_by_dig:?}");
    for removed in [&audit, &print] {
        assert!(!seen_by_dig.contains(&removed.to_string()) && !seen_by_home.contains(&removed.to_string()), "a removed row is read for reach, never shown");
    }
    hub.stop().await;
}
