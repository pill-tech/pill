//! The machine reads a thread makes since 100% MCP tool parity (TP-2):
//! `git.detect`, `memory.detect`, `node.detect_local_skills` and
//! `node.telemetry` name only the machines a place the thread may see runs
//! on (a machine whose place is kept for a sealed compartment is never
//! named outside it), and
//! `git.verify` from a thread sends a kept secret only for a Git account
//! already bound to it that the thread reaches, on that account's own
//! forge, address and login: never an unbound `git:` secret, never to an
//! address the thread names, and refused before anything goes out. A
//! machine a thread is told of is told without its home folder, which names
//! its user: the member alone reads that.
//!
//! Run with `cargo test -p pill-hub --test walls thread_machine_reads::`.

use crate::common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::{IdGen, NodeId, ThreadId};
use serde_json::{json, Value};

/// An item the member files is told to a hidden worker of its project's Hive,
/// which gathers for `gather_ms` from when it is told (by the hub's clock,
/// then waited out in real time) before it takes a turn to place it. While
/// that turn runs, no other thread of the project's Hive may claim the item
/// for itself, as the threads here with no role do: one that came to claim
/// later than that was refused. Longer than any test runs, so the worker is
/// told and never runs.
const NEVER_PLACED_MS: u64 = 3_600_000;

fn read(client: &mut Client, name: &str, args: Value) -> Result<Value, Value> {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    if answer["ok"] == true {
        Ok(answer["result"].clone())
    } else {
        Err(answer)
    }
}

/// A read that may wait on the hub's own work, off the runtime's threads.
fn read_off(client: &mut Client, name: &str, args: Value) -> Result<Value, Value> {
    tokio::task::block_in_place(|| read(client, name, args))
}

fn machines(detected: &Value) -> usize {
    detected["machines"].as_array().map_or(0, Vec::len)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_machine_reads_and_git_checks_stay_within_what_it_reaches() {
    let scratch = Scratch::new("thread-machine-reads");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node_id, "name": "the client's box", "public_key": pill_hub::keys::digest(key) }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Errands" })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a Home thread's errands".into(), hidden: false, scope: None });
    let home = match hub.record.apply(pill_proto::Envelope::new("tp2-machine-reads-home", pill_proto::Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.unwrap().output {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let mut thread = connect_thread(&hub, &ThreadId::parse(&home).unwrap(), t0);
    // Paired, not connected: its place is made as it is paired, and each
    // machine read answers from what the hub kept, never waiting on it.
    let place = tokio::task::block_in_place(|| {
        wait("the machine's place", SOON, || {
            let places = member.get("rows", json!({ "kind": "place" }));
            places.as_array()?.iter().find(|place| place["row"]["node"].as_str() == Some(node_id.as_str())).map(|place| place["row"]["id"].clone())
        })
    });

    // Open to every project: the open Home thread is told of the machine.
    assert_eq!(machines(&read_off(&mut thread, "git.detect", json!({})).expect("git.detect")), 1);
    // Kept for the sealed compartment: never named to the open thread, by
    // any machine read, and named as one not paired; the member still is.
    member.done("reach.set", json!({ "target": { "kind": "place", "place": place }, "reach": { "projects": { "kind": "only", "projects": [client_a] }, "threads": { "kind": "none" } } }));
    let detected = read_off(&mut thread, "git.detect", json!({})).expect("git.detect");
    assert_eq!(machines(&detected), 0, "{detected}");
    assert!(!detected.to_string().contains("the client's box"), "{detected}");
    let memory = read_off(&mut thread, "memory.detect", json!({})).expect("memory.detect");
    assert_eq!(machines(&memory), 0, "{memory}");
    assert!(!memory.to_string().contains("the client's box"), "{memory}");
    for name in ["node.detect_local_skills", "node.telemetry"] {
        let refused = read_off(&mut thread, name, json!({ "node": node_id })).expect_err("not told of it");
        assert!(refused.to_string().contains(&format!("no node {node_id}")), "{name}: {refused}");
    }
    assert_eq!(machines(&read_off(&mut member, "git.detect", json!({})).expect("the member's git.detect")), 1);

    // `git.verify`: a kept `git:` secret no account binds yet, asked to go
    // to an address the thread names, is refused before anything is sent;
    // so is one an account binds, asked of another address. A listener
    // stands where it would have gone, and is never reached.
    assert_eq!(member.ask(json!({ "do": "secret", "name": "git:client-gh", "value": "ghp_kept_for_the_client" }))["ok"], true);
    member.done("git_account.add", json!({ "forge": "gitlab", "base_url": "https://git.example.com", "login": "me", "sign_in": { "kind": "app", "secret_ref": "git:me@git.example.com", "how": "token" } }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let reached = Arc::new(AtomicUsize::new(0));
    let counting = reached.clone();
    let listening = tokio::spawn(async move {
        while let Ok((_stream, _)) = listener.accept().await {
            counting.fetch_add(1, Ordering::SeqCst);
        }
    });
    let elsewhere = format!("https://127.0.0.1:{port}");
    for asked in [
        json!({ "forge": "forgejo", "base_url": elsewhere, "login": "x", "sign_in": { "kind": "app", "secret_ref": "git:client-gh", "how": "token" } }),
        json!({ "forge": "gitlab", "base_url": elsewhere, "login": "me", "sign_in": { "kind": "app", "secret_ref": "git:me@git.example.com", "how": "token" } }),
        json!({ "forge": "gitlab", "base_url": "https://git.example.com", "login": "someone-else", "sign_in": { "kind": "app", "secret_ref": "git:me@git.example.com", "how": "token" } }),
    ] {
        let verified = read_off(&mut thread, "git.verify", asked.clone()).expect("git.verify answers");
        assert_eq!((verified["ok"].as_bool(), verified["checked"].as_str()), (Some(false), Some("nothing")), "{asked}: {verified}");
        assert_eq!(verified["reason"], pill_hub::git_setup::THREAD_GIT_SECRET_REFUSED, "{asked}: {verified}");
        assert!(!verified.to_string().contains("ghp_kept_for_the_client"), "{verified}");
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(reached.load(Ordering::SeqCst), 0, "nothing went out for a thread's refused check");
    listening.abort();
}

/// A machine's home folder names its user: the member reads it, on its row
/// and in `memory.detect`, and a thread that reaches the machine is told of
/// the machine by both and of its home by neither.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machines_home_is_the_members_to_read_and_no_threads() {
    const HOME: &str = "/Users/ana-the-owner";
    let scratch = Scratch::new("thread-machine-home");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node: NodeId = IdGen::new().id(1);
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node, "name": "the studio", "public_key": pill_hub::keys::digest("the-key-this-node-was-given") }));
    let as_hub = |id: &str, command: pill_proto::Command| hub.record.apply(pill_proto::Envelope::new(id, pill_proto::Actor::Hub, command));
    let said = pill_proto::command::NodeReported { node: node.clone(), os: "macOS 27".into(), sandbox: None, capacity: None, threads_dir: None, home: Some(HOME.into()) };
    as_hub("home-said", pill_proto::Command::HubNodeReported(said)).await.unwrap();
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Errands" })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a Home thread's errands".into(), hidden: false, scope: None });
    let home_thread = match as_hub("home-thread", pill_proto::Command::ThreadCreate(create)).await.unwrap().output {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let mut thread = connect_thread(&hub, &ThreadId::parse(&home_thread).unwrap(), t0);
    // Its place, by which the thread reaches it.
    tokio::task::block_in_place(|| {
        wait("the machine's place", SOON, || {
            let places = member.get("rows", json!({ "kind": "place" }));
            places.as_array()?.iter().any(|place| place["row"]["node"].as_str() == Some(node.as_str())).then_some(())
        })
    });

    let row_told = |client: &mut Client, more: Value| {
        let mut args = json!({ "collection": "nodes" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let answer = read_off(client, "record.rows", args).expect("record.rows");
        let rows = answer["rows"].as_array().unwrap_or_else(|| panic!("no rows: {answer}")).clone();
        rows.into_iter().find(|row| row["id"] == json!(node)).unwrap_or_else(|| panic!("the machine is not told of: {answer}"))
    };
    let detected = |client: &mut Client| {
        let answer = read_off(client, "memory.detect", json!({})).expect("memory.detect");
        assert_eq!(machines(&answer), 1, "{answer}");
        answer["machines"][0].clone()
    };
    assert_eq!(row_told(&mut member, json!({ "view": "full" }))["home"], HOME);
    assert_eq!(detected(&mut member)["home"], HOME);
    for more in [json!({}), json!({ "view": "full" }), json!({ "id": node }), json!({ "id": node, "view": "full" }), json!({ "fields": ["id", "home"] })] {
        let row = row_told(&mut thread, more.clone());
        assert!(row.get("home").is_none() && !row.to_string().contains("ana-the-owner"), "{more}: {row}");
    }
    let machine = detected(&mut thread);
    assert_eq!(machine["node"], json!(node), "{machine}");
    assert!(machine.get("home").is_none() && !machine.to_string().contains("ana-the-owner"), "{machine}");
}

/// A machine taken away from the work it served (renamed, then kept for a
/// sealed project) is named to no thread by the routines still pinned to it:
/// a run refused there says so in its log by no name, and so does a watcher
/// the hub can no longer place, in the routine's row and the ask that it
/// stopped. The member is told which it is on turning one on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routines_log_names_no_machine_its_readers_are_not_told_of() {
    const TAKEN: &str = "SECRET vault";
    let scratch = Scratch::new("thread-run-log-machine");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node: NodeId = IdGen::new().id(1);
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node, "name": "the studio", "public_key": pill_hub::keys::digest("the-key-this-node-was-given") }));
    let vault = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Errands" })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a Home thread's errands".into(), hidden: false, scope: None });
    let home = match hub.record.apply(pill_proto::Envelope::new("run-log-home", pill_proto::Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.unwrap().output {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let mut thread = connect_thread(&hub, &ThreadId::parse(&home).unwrap(), t0);
    let place = tokio::task::block_in_place(|| {
        wait("the machine's place", SOON, || {
            let places = member.get("rows", json!({ "kind": "place" }));
            places.as_array()?.iter().find(|place| place["row"]["node"].as_str() == Some(node.as_str())).map(|place| place["row"]["id"].clone())
        })
    });

    let on = json!({ "kind": "node", "node": node });
    let script = json!({ "kind": "argv", "program": "sweep" });
    let sweeps = json!({ "kind": "script", "script": script, "runs_on": on });
    let turns = json!({ "kind": "turn", "text": "Look." });
    let pinned = member.created("routine.create", json!({ "scope": { "kind": "workspace" }, "name": "Sweep", "when": { "kind": "manual" }, "does": sweeps }));
    let set = json!({ "ends": { "kind": "never" }, "target": format!("node:{node}") });
    let turning = member.created("routine.create", json!({ "scope": { "kind": "workspace" }, "name": "Digest", "when": { "kind": "manual" }, "does": turns, "settings": set }));
    let watching = member.created("routine.create", json!({ "scope": { "kind": "workspace" }, "name": "Watch", "when": { "kind": "watch", "script": script, "runs_on": on }, "does": turns }));

    member.done("node.rename", json!({ "node": node, "name": TAKEN }));
    member.done("place.update", json!({ "place": place, "name": TAKEN }));
    member.done("reach.set", json!({ "target": { "kind": "place", "place": place }, "reach": { "projects": { "kind": "only", "projects": [vault] }, "threads": { "kind": "none" } }, "force": true }));
    for routine in [&pinned, &turning] {
        member.created("routine.run_now", json!({ "routine": routine }));
    }

    let rows = |client: &mut Client, collection: &str| read_off(client, "record.rows", json!({ "collection": collection, "view": "full" })).expect("record.rows");
    // The hub finds the watcher can run there no more, and it is turned off.
    tokio::task::block_in_place(|| {
        wait("the watcher to stop", SOON, || {
            let routines = rows(&mut member, "routines");
            let row = routines["rows"].as_array()?.iter().find(|row| row["id"] == json!(watching))?.clone();
            (row["state"] == "off").then_some(())
        })
    });
    let runs = rows(&mut thread, "runs");
    let failed: Vec<&Value> = runs["rows"].as_array().unwrap().iter().filter(|run| run["result"] == "failed").collect();
    assert_eq!(failed.len(), 2, "the thread reads both runs: {runs}");
    assert!(failed.iter().all(|run| run["error"].as_str().is_some_and(|why| !why.is_empty()) && run["error"] == run["outcome"]["message"]), "{runs}");
    let routines = rows(&mut thread, "routines");
    let watcher = routines["rows"].as_array().unwrap().iter().find(|row| row["id"] == json!(watching)).expect("the thread sees the watcher").clone();
    assert!(watcher["watch"].to_string().contains("it cannot run where it is to run, which this thread is not told of"), "{watcher}");
    for (what, told) in [("runs", runs.clone()), ("routines", routines.clone()), ("asks", rows(&mut thread, "asks")), ("notices", rows(&mut thread, "notices"))] {
        assert!(!told.to_string().contains(TAKEN), "{what}: {told}");
    }
    // The run log is kept so, whoever reads it; the member is told as he acts.
    assert!(!rows(&mut member, "runs").to_string().contains(TAKEN));
    let why = member.cmd("routine.turn_on", json!({ "routine": watching })).expect_err("it may not run there");
    assert!(why.to_string().contains(TAKEN), "{why}");
}

/// A machine and its place kept for one open project, and serving it still,
/// are named by that project's routines to whoever is told of them: what the
/// hub says of a run that waited there, and of a watcher it cannot start
/// there, is read by the member and the project's own thread as it was said,
/// and by another open project's thread, which reads both rows, by no name.
/// So of a program pinned nowhere, whose words name the machine; of the
/// ask and notices such a failure leaves, one wording for every reader; of
/// why a thread's last turn failed; and of what the project's check-in state
/// repeats of each, in its digest and its Markdown. What a run that went well
/// says of itself is no failure's words, and is told as it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routines_log_names_its_machine_only_to_readers_told_of_it() {
    use pill_proto::command::{RoutineScriptFinished, RoutineWatchStateChanged};
    use pill_proto::{Actor, Command, Envelope, HowEnded, Thread, TurnOver};

    const KEPT: &str = "SECRET Office Mac";
    let scratch = Scratch::new("thread-run-log-readers");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.gather_ms = NEVER_PLACED_MS;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node: NodeId = IdGen::new().id(1);
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node, "name": KEPT, "public_key": pill_hub::keys::digest("the-key-this-node-was-given") }));
    let place = tokio::task::block_in_place(|| {
        wait("the machine's place", SOON, || {
            let places = member.get("rows", json!({ "kind": "place" }));
            places.as_array()?.iter().find(|place| place["row"]["node"].as_str() == Some(node.as_str())).map(|place| place["row"]["id"].clone())
        })
    });
    member.done("place.update", json!({ "place": place, "name": "SECRET Office Place" }));
    let [launch, office] = ["Launch", "Office"].map(|name| member.created("project.create", json!({ "name": name })));
    member.done("reach.set", json!({ "target": { "kind": "place", "place": place }, "reach": { "projects": { "kind": "only", "projects": [office] }, "threads": { "kind": "none" } } }));
    let [mut outside, mut inside] = [&launch, &office].map(|project| {
        let thread = member.created("thread.create", json!({ "project": project, "title": "Work" }));
        connect_thread(&hub, &ThreadId::parse(&thread).unwrap(), t0)
    });

    // Two of the project's threads at work on tasks, whose turns failed: one
    // for what names the machine, one for what names nothing. Only then is
    // the machine where the project's threads run.
    const FULL: &str = "its disk is full";
    let named = format!("{KEPT} went away");
    let mut workers = Vec::new();
    for (title, why) in [("Figures", named.as_str()), ("Letters", FULL)] {
        let worker = ThreadId::parse(&member.created("thread.create", json!({ "project": office, "title": title }))).unwrap();
        let item = member.done("item.file", json!({ "project": office, "title": title, "thread": worker }))["output"]["item"].as_str().unwrap().to_owned();
        connect_thread(&hub, &worker, t0).done("item.claim", json!({ "item": item, "lease": 3_600_000 }));
        let key = worker.to_string();
        let mut row = hub.record.read(move |store| store.find::<Thread>(&key)).await.unwrap().expect("the worker's row");
        row.last_turn = Some(TurnOver { turn: IdGen::new().id(t0), how: HowEnded::Failed, reason: Some(why.to_owned()), at: t0, tried: Vec::new() });
        let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        raw.execute("UPDATE r_thread SET body = ?2 WHERE id = ?1", rusqlite::params![worker.as_str(), serde_json::to_string(&row).unwrap()]).unwrap();
        workers.push(worker);
    }
    member.done("project.set_target", json!({ "project": office, "target": format!("node:{node}") }));

    let script = json!({ "kind": "argv", "program": "sweep" });
    let mut made = Vec::new();
    for (name, on) in [("On the machine", json!({ "kind": "node", "node": node })), ("At the place", json!({ "kind": "place", "place": place })), ("Anywhere", json!({ "kind": "project_default" }))] {
        let does = json!({ "kind": "script", "script": script, "runs_on": on });
        let routine = member.created("routine.create", json!({ "scope": { "kind": "project", "project": office }, "name": name, "when": { "kind": "manual" }, "does": does }));
        let run = member.created("routine.run_now", json!({ "routine": routine }));
        let said = if name == "At the place" { "its script had nowhere to run: SECRET Office Place is off".to_owned() } else { format!("its script had nowhere to run: {KEPT} is updating") };
        let end = RoutineScriptFinished { run: run.parse().unwrap(), exit_code: None, timed_out: false, duration_ms: 0, summary: None, error: Some(said), node: None, infra: false };
        hub.record.apply(pill_proto::Envelope::new(format!("ended-{run}"), pill_proto::Actor::Hub, pill_proto::Command::HubRoutineScriptFinished(end))).await.unwrap();
        made.push(run);
    }
    // A watcher there, its machine not connected: waiting, then given up on.
    let when = json!({ "kind": "watch", "script": script, "runs_on": { "kind": "node", "node": node } });
    let watching = member.created("routine.create", json!({ "scope": { "kind": "project", "project": office }, "name": "Watch", "when": when, "does": { "kind": "turn", "text": "Look." } }));

    let rows = |client: &mut Client, collection: &str, view: &str| read_off(client, "record.rows", json!({ "collection": collection, "view": view, "state": "all" })).expect("record.rows");
    let all = |client: &mut Client, collection: &str| rows(client, collection, "full")["rows"].as_array().unwrap().clone();
    let watch_of = |client: &mut Client| all(client, "routines").into_iter().find(|row| row["id"] == json!(watching)).expect("the routine is seen")["watch"]["status"].clone();
    tokio::task::block_in_place(|| wait("the watcher to wait", SOON, || (watch_of(&mut member)["state"] == "waiting").then_some(())));
    let told = |client: &mut Client| -> Vec<Value> {
        let runs = all(client, "runs");
        made.iter().map(|id| runs.iter().find(|run| run["id"] == json!(id)).unwrap_or_else(|| panic!("the run is not seen: {runs:?}")).clone()).collect()
    };
    let whole = told(&mut member);
    assert!(whole.iter().all(|run| run["error"].as_str().is_some_and(|why| why.contains("SECRET Office")) && run["error"] == run["outcome"]["message"]), "{whole:?}");
    assert!(watch_of(&mut member)["reason"].as_str().is_some_and(|why| why.contains(KEPT)), "{}", watch_of(&mut member));
    // The project's own thread is told of both.
    for (run, whole) in told(&mut inside).iter().zip(&whole) {
        assert_eq!((&run["error"], &run["outcome"]), (&whole["error"], &whole["outcome"]));
    }
    assert_eq!(watch_of(&mut inside)["reason"], watch_of(&mut member)["reason"]);
    // The other's reads that each failed, and that the watcher waits.
    for run in told(&mut outside) {
        assert_eq!((run["result"].as_str(), run["outcome"]["stage"].as_str()), (Some("failed"), Some("script")), "{run}");
        assert!(run["error"].as_str().is_some_and(|why| why.contains("which this thread is not told of")) && run["error"] == run["outcome"]["message"], "{run}");
    }
    assert_eq!(watch_of(&mut outside)["state"], "waiting");
    // Why each worker's last turn failed: as it was said to the member, the
    // project's own thread and the worker itself; to the other's, that it did.
    let reasons = |client: &mut Client| -> Vec<String> {
        let threads = all(client, "threads");
        let last = |worker: &ThreadId| threads.iter().find(|row| row["id"] == json!(worker)).unwrap_or_else(|| panic!("the worker is not seen: {threads:?}"))["last_turn"].clone();
        workers.iter().map(last).inspect(|last| assert_eq!(last["how"], "failed", "{last}")).map(|last| last["reason"].as_str().unwrap_or_default().to_owned()).collect()
    };
    let said = [named.as_str(), FULL];
    assert_eq!(reasons(&mut member), said);
    assert_eq!(reasons(&mut inside), said);
    assert_eq!(reasons(&mut connect_thread(&hub, &workers[0], t0)), said);
    let withheld = "it ran, or was to run, where this thread is not told of";
    assert_eq!(reasons(&mut outside), [withheld, withheld]);
    for worker in &workers {
        let one = read_off(&mut outside, "record.rows", json!({ "collection": "threads", "id": worker })).expect("the worker's row");
        assert_eq!(one["rows"][0]["last_turn"]["reason"], withheld, "{one}");
    }
    let check_in = |client: &mut Client| read_off(client, "project.check_in_state", json!({ "project": office })).expect("project.check_in_state");
    let unnamed = |client: &mut Client, at: &str| {
        for collection in ["runs", "routines", "asks", "notices", "threads"] {
            for view in ["brief", "full"] {
                let told = rows(client, collection, view);
                assert!(!told.to_string().contains("SECRET Office"), "{at}, {collection} {view}: {told}");
            }
        }
        // Its digest and its Markdown: that each failed, and where by no name.
        let state = check_in(client);
        assert!(!state.to_string().contains("SECRET Office") && !state.to_string().contains(FULL), "{at}: {state}");
        // A thread's answer is held to a page, so a list may be left out of
        // the digest: its Markdown, drawn from the same rows, says them.
        assert!(state["digest"]["failed_routines_count"].as_u64().is_some_and(|failed| failed >= 3) && state["digest"]["stalled_count"] == 2, "{at}: {state}");
        for row in state["digest"]["failed_routines"].as_array().into_iter().flatten() {
            assert!(row["last_error"].as_str().is_some_and(|why| why.contains("which this thread is not told of")), "{at}: {row}");
        }
        for claim in state["digest"]["stalled"].as_array().into_iter().flatten() {
            assert_eq!(claim["failure_reason"], withheld, "{at}: {claim}");
        }
        // Its stalled claims read alone: each, and why it failed withheld.
        let alone = read_off(client, "project.check_in_state", json!({ "project": office, "section": "stalled" })).expect("the stalled section");
        assert!(!alone.to_string().contains("SECRET Office") && !alone.to_string().contains(FULL), "{at}: {alone}");
        assert_eq!(alone["stalled"].as_array().unwrap().iter().map(|claim| claim["failure_reason"].as_str()).collect::<Vec<_>>(), [Some(withheld); 2], "{at}: {alone}");
        let text = state["digest_markdown"].as_str().unwrap();
        assert!(text.contains("which this thread is not told of") && text.contains(withheld), "{at}: {text}");
    };
    // The project's own thread, and the member, read each as it was said.
    for (client, whole) in [(&mut inside, false), (&mut member, true)] {
        let state = check_in(client);
        for why in [named.as_str(), FULL, "SECRET Office Mac is updating", "SECRET Office Place is off"] {
            assert!(!whole || state["digest"].to_string().contains(why), "{why}: {state}");
            assert!(state["digest_markdown"].as_str().unwrap().contains(why), "{why}: {state}");
        }
        let alone = read_off(client, "project.check_in_state", json!({ "project": office, "section": "stalled" })).expect("the stalled section");
        assert!([named.as_str(), FULL].iter().all(|why| alone.to_string().contains(why)), "{alone}");
    }
    unnamed(&mut outside, "waiting");

    // Backing off, then crashed: the ask that it stopped too.
    for (parked, state) in [(false, "backoff"), (true, "crashed")] {
        let report = json!({ "routine": watching, "report": { "state": "failed", "node": node, "error": format!("{KEPT} could not start it"), "parked": parked } });
        let report: RoutineWatchStateChanged = serde_json::from_value(report).unwrap();
        hub.record.apply(pill_proto::Envelope::new(format!("watch-{state}"), pill_proto::Actor::Hub, pill_proto::Command::HubRoutineWatchStateChanged(report))).await.unwrap();
        assert!(watch_of(&mut member)["last_error"].as_str().is_some_and(|why| why.contains(KEPT)), "{state}: {}", watch_of(&mut member));
        assert_eq!(watch_of(&mut inside)["last_error"], watch_of(&mut member)["last_error"], "{state}");
        assert_eq!(watch_of(&mut outside)["state"], state);
        assert!(check_in(&mut inside)["digest_markdown"].as_str().unwrap().contains(&format!("{KEPT} could not start it")), "{state}");
        unnamed(&mut outside, state);
    }
    let asks = rows(&mut member, "asks", "full").to_string();
    assert!(asks.contains("its machine could not start it"), "the member's ask says why: {asks}");

    // A run that went well, whose program names the place it ran at.
    const DONE: &str = "Synced the SECRET Office Place calendar";
    let does = json!({ "kind": "script", "script": script, "runs_on": { "kind": "place", "place": place } });
    let routine = member.created("routine.create", json!({ "scope": { "kind": "project", "project": office }, "name": "Calendar", "when": { "kind": "manual" }, "does": does }));
    let run = member.created("routine.run_now", json!({ "routine": routine }));
    let end = RoutineScriptFinished { run: run.parse().unwrap(), exit_code: Some(0), timed_out: false, duration_ms: 1, summary: Some(DONE.into()), error: None, node: None, infra: false };
    hub.record.apply(Envelope::new("ended-well", Actor::Hub, Command::HubRoutineScriptFinished(end))).await.unwrap();
    for client in [&mut member, &mut inside, &mut outside] {
        let row = all(client, "runs").into_iter().find(|row| row["id"] == json!(run)).expect("the run is seen");
        assert_eq!((row["result"].as_str(), row["summary"].as_str(), row["outcome"]["summary"].as_str()), (Some("ok"), Some(DONE), Some(DONE)), "{row}");
        assert!(row["error"].is_null(), "{row}");
    }
}

/// Why a claim was taken back from a thread whose turn failed, on the item
/// every thread that sees its project reads: that it failed, and never why,
/// open or closed, to the project's own thread too, which reads why on the
/// failed thread's row. An item a hub from before that wrote, its words with
/// the reason in them, is read so by every other thread, and one whose words
/// name the machine otherwise (a verdict that a turn hung there) is read by
/// name only by who is told of it. The member, and the thread it was taken
/// from, read the words as they are kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_item_taken_back_names_no_machine_its_reader_is_not_told_of() {
    use pill_proto::{HowEnded, Thread, TurnOver};

    const KEPT: &str = "SECRET Office Mac";
    let scratch = Scratch::new("thread-fenced-readers");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node: NodeId = IdGen::new().id(1);
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node, "name": KEPT, "public_key": pill_hub::keys::digest("the-key-this-node-was-given") }));
    let place = tokio::task::block_in_place(|| {
        wait("the machine's place", SOON, || {
            let places = member.get("rows", json!({ "kind": "place" }));
            places.as_array()?.iter().find(|place| place["row"]["node"].as_str() == Some(node.as_str())).map(|place| place["row"]["id"].clone())
        })
    });
    let [launch, office] = ["Launch", "Office"].map(|name| member.created("project.create", json!({ "name": name })));
    member.done("reach.set", json!({ "target": { "kind": "place", "place": place }, "reach": { "projects": { "kind": "only", "projects": [office] }, "threads": { "kind": "none" } } }));
    let [mut outside, mut inside] = [&launch, &office].map(|project| {
        let thread = member.created("thread.create", json!({ "project": project, "title": "Work" }));
        connect_thread(&hub, &ThreadId::parse(&thread).unwrap(), t0)
    });
    // In the project's workhorse role: one with none is a talk with its Hive,
    // whose claims the hub never takes back. One each, so that a claim taken
    // back wakes no thread that holds the other.
    let roles = member.get("rows", json!({ "kind": "role" }));
    let workhorse = roles.as_array().unwrap().iter().find(|role| role["row"]["scope"]["project"] == office.as_str() && role["row"]["project_role"] == "workhorse").expect("the workhorse role")["row"]["id"].clone();
    let [(item, worker, mut own), (done, other, mut others)] = ["Add it up", "Send it"].map(|title| {
        let worker = ThreadId::parse(&inside.created("thread.create", json!({ "project": office, "title": title, "role": workhorse }))).unwrap();
        let mut own = connect_thread(&hub, &worker, t0);
        let item = member.done("item.file", json!({ "project": office, "title": title, "auto_dispatch": false }))["output"]["item"].as_str().unwrap().to_owned();
        own.done("item.claim", json!({ "item": item, "lease": 7_200_000 }));
        (item, worker, own)
    });
    let write = |sql: &str, id: &str, value: &str| {
        let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(raw.execute(sql, rusqlite::params![id, value]).unwrap(), 1);
    };
    let named = format!("{KEPT} went away");
    for worker in [&worker, &other] {
        let key = worker.to_string();
        let mut row = hub.record.read(move |store| store.find::<Thread>(&key)).await.unwrap().expect("the worker's row");
        row.last_turn = Some(TurnOver { turn: IdGen::new().id(t0), how: HowEnded::Failed, reason: Some(named.clone()), at: t0, tried: Vec::new() });
        write("UPDATE r_thread SET body = ?2 WHERE id = ?1", worker.as_str(), &serde_json::to_string(&row).unwrap());
    }

    // The hub's own sweep takes both back.
    clock.advance(31 * 60_000);
    let every = |client: &mut Client, item: &str| -> Vec<Value> {
        let mut told = Vec::new();
        for args in [json!({ "collection": "items", "id": item, "view": "full" }), json!({ "collection": "items", "view": "full", "limit": 100 }), json!({ "collection": "items", "fields": ["id", "fenced"], "limit": 100 })] {
            let answer = read_off(client, "record.rows", args).expect("record.rows");
            told.extend(answer["rows"].as_array().unwrap().iter().filter(|row| row["id"] == json!(item)).cloned());
        }
        for args in [json!({ "project": office, "id": item, "view": "full" }), json!({ "project": office, "view": "full", "limit": 100 }), json!({ "project": office, "fields": ["id", "fenced"], "limit": 100 })] {
            let answer = read_off(client, "items.closed", args).expect("items.closed");
            told.extend(answer["items"].as_array().unwrap().iter().filter(|row| row["id"] == json!(item)).cloned());
        }
        told
    };
    tokio::task::block_in_place(|| {
        wait("both claims to be taken back", SOON, || [&item, &done].iter().all(|item| every(&mut member, item).iter().all(|row| row["fenced"]["why"].is_string())).then_some(()))
    });
    member.done("item.close", json!({ "item": done, "proof": { "kind": "manual", "note": "sent" } }));
    let whys = |client: &mut Client, item: &str| -> Vec<String> {
        let rows = every(client, item);
        assert_eq!(rows.len(), 3, "each read tells it: {rows:?}");
        rows.iter().map(|row| row["fenced"]["why"].as_str().unwrap_or_else(|| panic!("no words: {row}")).to_owned()).collect()
    };
    for (item, own) in [(&item, &mut own), (&done, &mut others)] {
        for client in [&mut outside, &mut inside, own, &mut member] {
            for why in whys(client, item) {
                assert!(why.starts_with("reclaimed by the hub: its thread failed ") && why.ends_with(" ago"), "{why}");
            }
        }
    }

    // As a hub from before wrote it, and a verdict naming the machine.
    const AGO: &str = "reclaimed by the hub: its thread failed 31m00s ago";
    let hung = format!("it waits on a command on {KEPT} that hung");
    const UNTOLD: &str = "it was taken back over something this thread is not told of";
    for (kept, to_outside, to_inside) in [(format!("{AGO}: {named}"), AGO, AGO), (format!("{AGO}: its disk is full"), AGO, AGO), (hung.clone(), UNTOLD, hung.as_str()), ("handed on by `item_hold`: no paper".to_owned(), "handed on by `item_hold`: no paper", "handed on by `item_hold`: no paper")] {
        for (item, own) in [(&item, &mut own), (&done, &mut others)] {
            write("UPDATE r_item SET body = json_set(body, '$.fenced.why', ?2) WHERE id = ?1", item, &kept);
            for (client, told) in [(&mut outside, to_outside), (&mut inside, to_inside), (&mut *own, kept.as_str()), (&mut member, kept.as_str())] {
                assert_eq!(whys(client, item), [told, told, told], "{kept}");
            }
        }
    }
}

/// The hub's notice that a thread stopped being taken up after its crashes,
/// as a hub from before wrote it, with why it crashed: a thread of another
/// open project sees the notice and is never told why, however it reads it,
/// nor are the project's own; the member reads it as it is kept. Another
/// notice's words are left as they are.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_old_crash_spent_notice_never_says_why_to_a_thread() {
    const KEPT: &str = "SECRET Office Mac";
    let scratch = Scratch::new("thread-crash-spent-readers");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let config = Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let [launch, office] = ["Launch", "Office"].map(|name| member.created("project.create", json!({ "name": name })));
    let worker = member.created("thread.create", json!({ "project": office, "title": "Build it" }));
    let [mut outside, mut inside] = [&launch, &office].map(|project| {
        let thread = member.created("thread.create", json!({ "project": project, "title": "Work" }));
        connect_thread(&hub, &ThreadId::parse(&thread).unwrap(), t0)
    });
    let mut own = connect_thread(&hub, &ThreadId::parse(&worker).unwrap(), t0);

    let bare = "\"Build it\" stopped picking up by itself after 3 crashes in a row with no progress. Send it a message to try again.";
    let old = format!("{} ({KEPT} went away). Send it a message to try again.", bare.strip_suffix(". Send it a message to try again.").unwrap());
    let other = "\"Build it\" could not start (no paper). Its message is still queued.";
    let mut ids = Vec::new();
    for (key, text) in [("crash-spent", old.as_str()), ("unstarted-expired", other)] {
        let key = format!("{key}:{worker}:7");
        let post = serde_json::from_value(json!({ "name": "notice.post", "args": { "text": text, "key": key, "project": office, "thread": worker } })).unwrap();
        let applied = hub.record.hub(format!("notice:{key}"), post).await.unwrap();
        ids.push(serde_json::to_value(&applied.output).unwrap()["row"]["id"].as_str().unwrap().to_owned());
    }
    // Aged or dismissed, it is still read: `state: "all"`.
    for past in [false, true] {
        if past {
            member.done("notice.dismiss", json!({ "notice": ids[0] }));
        }
        for (client, told) in [(&mut outside, bare), (&mut inside, bare), (&mut own, bare), (&mut member, old.as_str())] {
            for args in [json!({ "id": ids[0], "view": "full" }), json!({ "id": ids[0], "fields": ["id", "text"] }), json!({ "view": "full", "state": "all", "limit": 100 }), json!({ "project": office, "view": "full", "state": "all" })] {
                let mut args = args;
                args["collection"] = json!("notices");
                let answer = read_off(client, "record.rows", args.clone()).expect("record.rows");
                let text = answer["rows"].as_array().unwrap().iter().find(|row| row["id"] == ids[0].as_str()).unwrap_or_else(|| panic!("seen by {args}: {answer}"))["text"].clone();
                assert_eq!(text, told, "{args}");
            }
            let resolved = read_off(client, "entities.resolve", json!({ "ids": ids })).expect("entities.resolve").to_string();
            assert!(resolved.contains("stopped picking up by itself after 3 crashes") && resolved.contains("no paper"), "{resolved}");
            assert_eq!(resolved.contains("SECRET"), told == old, "{resolved}");
            let answer = read_off(client, "record.rows", json!({ "collection": "notices", "id": ids[1], "view": "full" })).expect("record.rows");
            assert_eq!(answer["rows"][0]["text"], other);
        }
    }
}

/// Why a thread's last turn failed is told by where it was tried, as its row
/// keeps it, whatever it is set to run on since: over the socket, a thread
/// not told of that machine, or of a provider that is gone, reads that it is
/// not told; and no thread reads where it was tried, the failed one neither.
/// The member reads both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_turn_is_told_by_where_it_was_tried_and_where_is_told_to_no_thread() {
    use pill_proto::targets::ExecTarget;
    use pill_proto::{HowEnded, SandboxProviderId, Thread, TurnOver};

    const FULL: &str = "its disk is full";
    const UNTOLD: &str = "it ran, or was to run, where this thread is not told of";
    let scratch = Scratch::new("thread-tried-readers");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node: NodeId = IdGen::new().id(1);
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node, "name": "SECRET Office Mac", "public_key": pill_hub::keys::digest("the-key-this-node-was-given") }));
    let place = tokio::task::block_in_place(|| {
        wait("the machine's place", SOON, || {
            let places = member.get("rows", json!({ "kind": "place" }));
            places.as_array()?.iter().find(|place| place["row"]["node"].as_str() == Some(node.as_str())).map(|place| place["row"]["id"].clone())
        })
    });
    let [launch, office] = ["Launch", "Office"].map(|name| member.created("project.create", json!({ "name": name })));
    member.done("reach.set", json!({ "target": { "kind": "place", "place": place }, "reach": { "projects": { "kind": "only", "projects": [office] }, "threads": { "kind": "none" } } }));
    let [mut outside, mut inside] = [&launch, &office].map(|project| {
        let thread = member.created("thread.create", json!({ "project": project, "title": "Work" }));
        connect_thread(&hub, &ThreadId::parse(&thread).unwrap(), t0)
    });

    // Its project runs nowhere in particular now.
    let gone: SandboxProviderId = IdGen::new().id(2);
    for (title, tried, to_outside, to_inside) in [
        ("Nowhere kept", vec![], FULL, FULL),
        ("The machine", vec![ExecTarget::Node { node: node.clone() }], UNTOLD, FULL),
        ("A provider gone", vec![ExecTarget::Sandbox { provider: gone }], UNTOLD, UNTOLD),
    ] {
        let worker = ThreadId::parse(&member.created("thread.create", json!({ "project": office, "title": title }))).unwrap();
        let key = worker.to_string();
        let mut row = hub.record.read(move |store| store.find::<Thread>(&key)).await.unwrap().expect("the worker's row");
        row.last_turn = Some(TurnOver { turn: IdGen::new().id(t0), how: HowEnded::Failed, reason: Some(FULL.to_owned()), at: t0, tried: tried.clone() });
        let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        raw.execute("UPDATE r_thread SET body = ?2 WHERE id = ?1", rusqlite::params![worker.as_str(), serde_json::to_string(&row).unwrap()]).unwrap();
        drop(raw);
        let mut own = connect_thread(&hub, &worker, t0);
        for (who, client, told) in [("outside", &mut outside, to_outside), ("inside", &mut inside, to_inside), ("itself", &mut own, FULL), ("the member", &mut member, FULL)] {
            for args in [
                json!({ "collection": "threads", "id": worker, "view": "full" }),
                json!({ "collection": "threads", "id": worker }),
                json!({ "collection": "threads", "view": "full", "state": "all" }),
                json!({ "collection": "threads", "id": worker, "fields": ["id", "last_turn"] }),
            ] {
                let answer = read_off(client, "record.rows", args.clone()).expect("record.rows");
                let last = answer["rows"].as_array().unwrap().iter().find(|row| row["id"] == json!(worker)).unwrap_or_else(|| panic!("{title}, {who}, {args}: {answer}"))["last_turn"].clone();
                assert_eq!(last["reason"], told, "{title}, {who}, {args}: {last}");
                let kept = (who == "the member" && !tried.is_empty()).then(|| json!(tried));
                assert_eq!(last.get("tried"), kept.as_ref(), "{title}, {who}, {args}: {last}");
            }
        }
    }
}

/// A routine's run, and a claim taken back, keep where the turn they speak of
/// was tried: over the socket, each is told by that, however the routine's
/// thread and the one the claim was taken from run since. No thread reads
/// where that was, whether listed, by id or by `fields`, nor does the thread
/// it was taken from; one whose own cannot be read is told to none. The
/// member reads it all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_and_a_claim_taken_back_are_told_by_where_they_were_tried_and_where_is_told_to_no_thread() {
    use pill_proto::{HowEnded, SandboxProviderId, Thread, TurnOver};

    const FULL: &str = "its disk is full";
    const UNTOLD_FENCED: &str = "it was taken back over something this thread is not told of";
    let scratch = Scratch::new("thread-kept-tried-readers");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let config = Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node: NodeId = IdGen::new().id(1);
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node, "name": "SECRET Office Mac", "public_key": pill_hub::keys::digest("the-key-this-node-was-given") }));
    let place = tokio::task::block_in_place(|| {
        wait("the machine's place", SOON, || {
            let places = member.get("rows", json!({ "kind": "place" }));
            places.as_array()?.iter().find(|place| place["row"]["node"].as_str() == Some(node.as_str())).map(|place| place["row"]["id"].clone())
        })
    });
    let [launch, office] = ["Launch", "Office"].map(|name| member.created("project.create", json!({ "name": name })));
    member.done("reach.set", json!({ "target": { "kind": "place", "place": place }, "reach": { "projects": { "kind": "only", "projects": [office] }, "threads": { "kind": "none" } } }));
    let [mut outside, mut inside] = [&launch, &office].map(|project| {
        let thread = member.created("thread.create", json!({ "project": project, "title": "Work" }));
        connect_thread(&hub, &ThreadId::parse(&thread).unwrap(), t0)
    });
    let write = |sql: &str, id: &str, value: &str| {
        let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(raw.execute(sql, rusqlite::params![id, value]).unwrap(), 1);
    };

    // A thread of the office whose last turn went well, nowhere in particular.
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "project": office, "title": "Worker" }))).unwrap();
    let key = worker.to_string();
    let mut row = hub.record.read(move |store| store.find::<Thread>(&key)).await.unwrap().expect("the worker's row");
    row.last_turn = Some(TurnOver { turn: IdGen::new().id(t0), how: HowEnded::Completed, reason: None, at: t0, tried: Vec::new() });
    write("UPDATE r_thread SET body = ?2 WHERE id = ?1", worker.as_str(), &serde_json::to_string(&row).unwrap());
    let mut own = connect_thread(&hub, &worker, t0);
    let item = member.done("item.file", json!({ "project": office, "title": "Add it up", "auto_dispatch": false }))["output"]["item"].as_str().unwrap().to_owned();
    // A routine whose turns run in it, and its run, which never starts here.
    let routine = member.created("routine.create", json!({ "scope": { "kind": "project", "project": office }, "name": "Digest", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Look.", "thread": worker } }));
    let run = member.created("routine.run_now", json!({ "routine": routine }));

    let gone: SandboxProviderId = IdGen::new().id(2);
    for (title, tried, [to_outside, to_inside]) in [
        ("nowhere kept", None, [true, true]),
        ("the machine", Some(json!([format!("node:{node}")])), [false, true]),
        ("a provider gone", Some(json!([format!("sandbox:{gone}")])), [false, false]),
    ] {
        let mut fenced = json!({ "thread": worker, "epoch": 1, "why": FULL });
        let mut failed = json!({ "result": "failed", "error": FULL, "outcome": { "kind": "error", "stage": "turn", "message": FULL }, "ended": t0 });
        if let Some(tried) = &tried {
            fenced["tried"] = tried.clone();
            failed["tried"] = tried.clone();
        }
        write("UPDATE r_item SET body = json_set(body, '$.fenced', json(?2)) WHERE id = ?1", &item, &fenced.to_string());
        write("UPDATE r_run SET body = json_patch(body, ?2) WHERE id = ?1", &run, &failed.to_string());
        // Its own claim's words are told to a thread whole; a run's, by where
        // they are from, as to any other of its project.
        for (who, client, claim, ran) in [("outside", &mut outside, to_outside, to_outside), ("inside", &mut inside, to_inside, to_inside), ("itself", &mut own, true, to_inside), ("the member", &mut member, true, true)] {
            let kept = tried.as_ref().filter(|_| who == "the member");
            for args in [json!({ "collection": "items", "id": item, "view": "full" }), json!({ "collection": "items", "view": "full", "limit": 100 }), json!({ "collection": "items", "fields": ["id", "fenced"], "limit": 100 })] {
                let answer = read_off(client, "record.rows", args.clone()).expect("record.rows");
                let row = answer["rows"].as_array().unwrap().iter().find(|row| row["id"] == json!(item)).unwrap_or_else(|| panic!("{title}, {who}, {args}: {answer}"));
                assert_eq!(row["fenced"]["why"], if claim { FULL } else { UNTOLD_FENCED }, "{title}, {who}, {args}: {row}");
                assert_eq!(row["fenced"].get("tried"), kept, "{title}, {who}, {args}: {row}");
            }
            for args in [json!({ "collection": "runs", "id": run, "view": "full" }), json!({ "collection": "runs", "view": "full", "limit": 100 }), json!({ "collection": "runs", "fields": ["id", "error", "outcome", "tried"], "limit": 100 })] {
                let answer = read_off(client, "record.rows", args.clone()).expect("record.rows");
                let row = answer["rows"].as_array().unwrap().iter().find(|row| row["id"] == json!(run)).unwrap_or_else(|| panic!("{title}, {who}, {args}: {answer}"));
                for said in [&row["error"], &row["outcome"]["message"]] {
                    assert_eq!(said == FULL, ran, "{title}, {who}, {args}: {row}");
                    assert!(said.is_string(), "{title}, {who}, {args}: {row}");
                }
                assert_eq!(row.get("tried").filter(|tried| !tried.is_null()), kept, "{title}, {who}, {args}: {row}");
            }
        }
    }
}
