//! What a hidden Hive check-in left (an answered ask, a page, notices, a
//! decision) once the hub's own sweep has removed it (`check_ins::sweep`,
//! run by the hub's tick), on the wire: read by its project's threads and
//! open work every way they read such rows, and `recall.read` of it says
//! what became of it. Across a sealed wall, either way, nothing of it is
//! told, and its id reads word for word as one that names no thread; so does
//! what a member's removed thread left, and its id. No list tells it as a
//! thread.
//!
//! And a turn of its project's threads is told of the ask and the decision
//! where they bear on it (`recall::relevance`), as the Inbox's and the
//! project's decisions, never naming the check-in; nor what replaced a
//! decision, nor an ask, where that names what the thread does not see.
//!
//! Run with `cargo test -p pill-hub --test walls swept_check_in_artifacts::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::recall::relevance::build_turn_relevance_block_in;
use pill_hub::recall::{RelevanceTold, TurnRelevance};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const GHOST: &str = "thr_01M9A5T4XQ0S44Q5BAK8ENDVZC";
const AGED_OUT: &str = "was an archived hidden check-in worker whose transcript was removed after aging out; its asks, pages, notices, and decisions can still be read directly";

/// A hidden hub worker in `project`, made as the hub makes a check-in.
async fn check_in(hub: &Hub, project: &str, title: &str) -> ThreadId {
    check_in_under(hub, project, title, None).await
}

/// [`check_in`], a helper of `parent` where one is given.
async fn check_in_under(hub: &Hub, project: &str, title: &str, parent: Option<&ThreadId>) -> ThreadId {
    let mut create: ThreadCreate = serde_json::from_value(json!({ "title": title, "project": project, "harness": "a-harness" })).unwrap();
    create.origin = Some(ThreadOrigin::Hub { why: HIVE_CHECK_IN.into(), hidden: true, scope: None });
    create.parent = parent.map(|parent| ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    let applied = hub.record.apply(Envelope::new(format!("make-{title}"), Actor::Hub, Command::ThreadCreate(create))).await.expect("the worker is made");
    match applied.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

/// What a thread left behind, by id.
struct Left {
    ask: String,
    page: String,
    notice: String,
    about: String,
    decision: String,
}

impl Left {
    fn rows(&self) -> [(&'static str, &str); 5] {
        [("asks", &self.ask), ("pages", &self.page), ("notices", &self.notice), ("notices", &self.about), ("decisions", &self.decision)]
    }
}

/// `thread` asks, writes a page, posts two notices (one about itself) and
/// records a decision, each through its own connection; the member answers.
fn leaves(hub: &Hub, member: &mut Client, thread: &ThreadId) -> Left {
    let mut client = connect_thread(hub, thread, T0);
    let raised = client.done(
        "ask.raise",
        json!({
            "title": "Book the bigger venue?",
            "blocking": false,
            "context": "A thread asks so its work can go on: this ask is a test fixture.",
            "parts": [{ "id": "p1", "kind": "text", "question": "Which one should it be?", "multiline": false, "required": true }],
        }),
    );
    let ask = raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned();
    let page = client.created("page.create", json!({ "title": "What it found", "kind": "markdown", "content": "Forty chairs." }));
    let notice = client.created("notice.post", json!({ "text": "The venue is booked" }));
    let about = client.created("notice.post", json!({ "text": "Look at this one", "thread": thread }));
    let decided = client.done("decision.record", json!({ "title": "The venue", "statement": "The launch is at the bigger venue" }));
    let decision = decided["output"]["id"].as_str().unwrap_or_else(|| panic!("no decision: {decided}")).to_owned();
    member.done("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "text", "text": "The hall" }, "through": "the app" }));
    Left { ask, page, notice, about, decision }
}

fn read(client: &mut Client, name: &str, args: Value) -> Value {
    client.ask(json!({ "do": "read", "name": name, "args": args }))
}

/// The ids `record.rows` answers `args` with.
fn rows(client: &mut Client, args: Value) -> Vec<String> {
    let answer = read(client, "record.rows", args.clone());
    assert_eq!(answer["ok"], true, "{args}: {answer}");
    answer["result"]["rows"].as_array().unwrap().iter().filter_map(|row| row["id"].as_str().map(str::to_owned)).collect()
}

/// Every read tells `client` what was `left`, or none does.
fn told(client: &mut Client, who: &str, left: &Left, project: Option<&str>, seen: bool) {
    for (collection, id) in left.rows() {
        let listed = rows(client, json!({ "collection": collection, "state": "all", "limit": 1000 }));
        assert_eq!(listed.iter().any(|row| row == id), seen, "{who}, every one of {collection}");
        let one = rows(client, json!({ "collection": collection, "id": id }));
        assert_eq!(one, if seen { vec![id.to_owned()] } else { Vec::new() }, "{who}, one of {collection} by its id");
        if let Some(project) = project {
            let of = rows(client, json!({ "collection": collection, "project": project, "state": "all", "limit": 1000 }));
            assert_eq!(of.iter().any(|row| row == id), seen, "{who}, the project's {collection}");
        }
    }
    let resolved = read(client, "entities.resolve", json!({ "ids": [left.ask, left.page, left.notice, left.about] }));
    assert_eq!(resolved["ok"], true, "{who}: {resolved}");
    assert_eq!(resolved["result"]["entities"].as_object().unwrap().len(), if seen { 4 } else { 0 }, "{who}: {resolved}");
    let page = read(client, "page.read", json!({ "page": left.page }));
    if seen {
        assert_eq!(page["result"]["content"], "Forty chairs.", "{who}: {page}");
    } else {
        assert!(page["ok"] != true && page.to_string().contains("there is no such page"), "{who}: {page}");
    }
}

fn recall_read(client: &mut Client, thread: &str) -> String {
    let answer = read(client, "recall.read", json!({ "thread": thread }));
    assert_ne!(answer["ok"], true, "{answer}");
    answer.to_string().replace(thread, "<id>")
}

/// Waits for the hub's own tick to sweep `id`, its row kept.
async fn swept(hub: &Hub, id: &ThreadId) {
    for _ in 0..500 {
        let of = id.clone();
        let (live, kept) = hub.record.read(move |store| Ok((store.find::<Thread>(of.as_str())?, store.find_any_thread(of.as_str())?))).await.unwrap();
        assert!(kept.is_some_and(|row| row.origin.is_hidden_hub()), "its row is kept");
        if live.is_none() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the hub's tick never swept {id}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_check_in_left_outlives_the_hubs_sweep_of_it_on_its_side_of_the_wall() {
    let scratch = Scratch::new("swept-check-in-artifacts");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let mut project = |name: &str, sealed: bool| {
        let project = member.created("project.create", json!({ "name": name }));
        // No check-in of the hub's own: only the ones made here.
        member.done("project.set_hive_heartbeat", json!({ "project": project, "minutes": 0 }));
        if sealed {
            let wall = member.created("compartment.create", json!({ "name": name, "sealed": true }));
            member.done("project.set_compartment", json!({ "project": project, "compartment": wall }));
        }
        project
    };
    let (launch, vault, cellar) = (project("Spring launch", false), project("Vault", true), project("Cellar", true));
    let mut thread = |project: Option<&str>, title: &str| -> ThreadId {
        let mut args = json!({ "title": title, "harness": "a-harness" });
        if let Some(project) = project {
            args["project"] = json!(project);
        }
        member.created("thread.create", args).parse().unwrap()
    };
    let (hive, plain, home) = (thread(Some(&launch), "Hive"), thread(Some(&launch), "Old notes"), thread(None, "Errands"));
    let (inside, other) = (thread(Some(&vault), "Audit"), thread(Some(&cellar), "Wine list"));
    let (worker, walled) = (check_in(&hub, &launch, "check-in").await, check_in(&hub, &vault, "sealed-check-in").await);
    let left = leaves(&hub, &mut member, &worker);
    let behind = leaves(&hub, &mut member, &walled);
    let removed = leaves(&hub, &mut member, &plain);
    // The premise: read while each is there.
    let mut hives = connect_thread(&hub, &hive, T0);
    told(&mut hives, "the Hive, while it is there", &left, Some(&launch), true);
    told(&mut hives, "the Hive, of a thread still there", &removed, Some(&launch), true);
    drop(hives);
    // The notice about itself names no project, as one from before notices
    // took their poster's.
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(raw.execute("UPDATE r_notice SET body = json_remove(body, '$.project') WHERE id = ?", [left.about.as_str()]).unwrap(), 1);
    drop(raw);

    // Archived, and swept by the hub once past its retention.
    for id in [&worker, &walled] {
        member.done("thread.archive", json!({ "thread": id }));
    }
    member.done("thread.remove", json!({ "thread": plain }));
    let later = clock.advance(pill_record::CHECK_INS_KEPT_FOR + 60 * 60 * 1000);
    for id in [&worker, &walled] {
        swept(&hub, id).await;
    }

    // The member too is told it as the project's, not Home's.
    let of = |member: &mut Client, args: Value| rows(member, args).contains(&left.about);
    assert!(of(&mut member, json!({ "collection": "notices", "project": launch, "state": "all", "limit": 1000 })));
    assert!(!of(&mut member, json!({ "collection": "notices", "project": vault, "state": "all", "limit": 1000 })));
    let past = |member: &mut Client, args: Value| {
        let answer = read(member, "inbox.history", args);
        assert_eq!(answer["ok"], true, "{answer}");
        answer["result"]["entries"].as_array().unwrap().iter().any(|entry| entry["id"] == left.about.as_str())
    };
    assert!(past(&mut member, json!({ "project": launch, "limit": 100 })));
    assert!(!past(&mut member, json!({ "home_only": true, "limit": 100 })));

    let ghost = |client: &mut Client| recall_read(client, GHOST);
    for (who, by, sees_open, sees_walled) in [("the Hive", &hive, true, false), ("a Home thread", &home, true, false), ("a sealed thread", &inside, false, true), ("another compartment's thread", &other, false, false)] {
        let mut client = connect_thread(&hub, by, later);
        told(&mut client, who, &left, sees_open.then_some(launch.as_str()), sees_open);
        told(&mut client, who, &behind, sees_walled.then_some(vault.as_str()), sees_walled);
        told(&mut client, who, &removed, sees_open.then_some(launch.as_str()), false);
        let missing = ghost(&mut client);
        assert!(missing.contains("does not exist"), "{who}: {missing}");
        for (thread, seen) in [(&worker, sees_open), (&walled, sees_walled), (&plain, false)] {
            let said = recall_read(&mut client, thread.as_str());
            if seen {
                assert!(said.contains(AGED_OUT) && !said.contains("does not exist"), "{who}: {said}");
            } else {
                assert_eq!(said, missing, "{who} told {thread} from an id that names nothing");
            }
        }
        // It is a thread to no one.
        let threads = rows(&mut client, json!({ "collection": "threads", "limit": 1000 }));
        assert!([&worker, &walled, &plain].iter().all(|gone| !threads.contains(&gone.to_string())), "{who}: {threads:?}");
        let chips = read(&mut client, "entities.resolve", json!({ "ids": [worker, walled, plain] }));
        assert_eq!(chips["result"]["entities"], json!({}), "{who}: {chips}");
    }

    // Its page is worked on still, by its project alone; and the project's
    // tracked ask is told where the ask is seen.
    let mut hives = connect_thread(&hub, &hive, later);
    let note = hives.created("note.add", json!({ "page": left.page, "kind": "text", "body": "Count the tables too." }));
    hives.done("page.add_version", json!({ "page": left.page, "content": "Forty chairs, ten tables." }));
    hives.done("note.address", json!({ "note": note, "how": "Counted." }));
    let page = read(&mut hives, "page.read", json!({ "page": left.page }));
    assert_eq!((&page["result"]["content"], &page["result"]["open_notes"]), (&json!("Forty chairs, ten tables."), &json!(0)), "{page}");
    hives.done("project.set_check_in_ledger", json!({ "pending_asks": [{ "ask": left.ask, "note": "the venue" }] }));
    for (name, args) in [("record.rows", json!({ "collection": "projects", "id": launch, "view": "full" })), ("project.check_in_state", json!({ "project": launch }))] {
        let answer = read(&mut hives, name, args);
        assert_eq!(answer["ok"], true, "{answer}");
        assert!(answer.to_string().contains(&left.ask), "{name}: {answer}");
    }
    let mut homes = connect_thread(&hub, &home, later);
    assert!(homes.cmd("note.add", json!({ "page": left.page, "kind": "text", "body": "From Home" })).is_err(), "read by open work, written by its project alone");
    hub.stop().await;
}

/// An answered ask and a decision, by id.
struct Settled {
    ask: String,
    decision: String,
}

/// `thread` asks about `topic`, which the member answers, and records a
/// decision on it.
fn settles(hub: &Hub, member: &mut Client, thread: &ThreadId, topic: &str) -> Settled {
    let mut client = connect_thread(hub, thread, T0);
    let raised = client.done(
        "ask.raise",
        json!({
            "title": format!("Which {topic} supplier?"),
            "blocking": false,
            "context": "A thread asks so its work can go on: this ask is a test fixture.",
            "parts": [{ "id": "p1", "kind": "text", "question": format!("Which {topic} supplier should it be?"), "multiline": false, "required": true }],
        }),
    );
    let ask = raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned();
    let decided = client.done("decision.record", json!({ "title": format!("The {topic} budget"), "statement": format!("The {topic} budget is four thousand") }));
    let decision = decided["output"]["id"].as_str().unwrap_or_else(|| panic!("no decision: {decided}")).to_owned();
    member.done("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "text", "text": "Northwind" }, "through": "the app" }));
    Settled { ask, decision }
}

/// What a turn of `thread` about `topic` is told of its project.
async fn turn(hub: &Hub, thread: &ThreadId, topic: &str, now: i64) -> TurnRelevance {
    turn_saying(hub, thread, format!("Order from the {topic} supplier within the {topic} budget"), now).await
}

/// As [`turn`], in no word but the topic's own: what is on another is never
/// found beside what is on this one, to be held to the sight with it.
async fn turn_on_it_alone(hub: &Hub, thread: &ThreadId, topic: &str, now: i64) -> TurnRelevance {
    turn_saying(hub, thread, format!("The {topic}?"), now).await
}

async fn turn_saying(hub: &Hub, thread: &ThreadId, query: String, now: i64) -> TurnRelevance {
    let id = thread.clone();
    hub.record
        .read(move |store| {
            let row = store.find::<Thread>(id.as_str())?.expect("the thread is there");
            Ok(build_turn_relevance_block_in(&[], store, &row, &query, None, &RelevanceTold::default(), now))
        })
        .await
        .unwrap()
}

/// `turn` is told both of `settled`, and nothing else.
fn told_both(turn: &TurnRelevance, settled: &Settled, who: &str) {
    let want = [format!("ask:{}", settled.ask), format!("decision:{}", settled.decision)].into();
    assert_eq!(turn.injected, want, "{who}: {turn:?}");
}

/// `turn` is told nothing at all.
fn told_nothing(turn: &TurnRelevance, who: &str) {
    assert!(turn.text.is_none() && turn.injected.is_empty() && turn.told.is_empty(), "{who}: {turn:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_is_told_what_a_swept_check_in_settled_on_its_side_of_the_wall() {
    let scratch = Scratch::new("swept-check-in-relevance");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let seal = |member: &mut Client, project: &str, name: &str| {
        let wall = member.created("compartment.create", json!({ "name": name, "sealed": true }));
        member.done("project.set_compartment", json!({ "project": project, "compartment": wall }));
    };
    let mut project = |name: &str| {
        let project = member.created("project.create", json!({ "name": name }));
        // No check-in of the hub's own: only the ones made here.
        member.done("project.set_hive_heartbeat", json!({ "project": project, "minutes": 0 }));
        project
    };
    // The annex is open for now, and sealed below.
    let (launch, vault, cellar, annex) = (project("Spring launch"), project("Vault"), project("Cellar"), project("Annex"));
    seal(&mut member, &vault, "Vault");
    seal(&mut member, &cellar, "Cellar");
    let mut thread = |project: &str, title: &str| -> ThreadId { member.created("thread.create", json!({ "title": title, "harness": "a-harness", "project": project })).parse().unwrap() };
    let (sibling, plain) = (thread(&launch, "Planning"), thread(&launch, "Old notes"));
    let (inside, other, annexed) = (thread(&vault, "Audit"), thread(&cellar, "Wine list"), thread(&annex, "Extension"));

    // One topic each, so a turn about one is told of no other's.
    const OPEN: &str = "greenhouse irrigation";
    const WALLED: &str = "harbour lantern";
    const REMOVED: &str = "orchard fencing";
    const ACROSS: &str = "library shelving";
    const SIGN_IN: &str = "rooftop turbine";
    const TITLES: [&str; 4] = ["Kestrel rounds", "Heron rounds", "Plover rounds", "Curlew rounds"];
    let worker = check_in(&hub, &launch, TITLES[0]).await;
    let walled = check_in(&hub, &vault, TITLES[1]).await;
    // The launch's own, started from the annex.
    let across = check_in_under(&hub, &launch, TITLES[2], Some(&annexed)).await;
    let signing = check_in(&hub, &launch, TITLES[3]).await;
    let open = settles(&hub, &mut member, &worker, OPEN);
    let behind = settles(&hub, &mut member, &walled, WALLED);
    let removed = settles(&hub, &mut member, &plain, REMOVED);
    let straddled = settles(&hub, &mut member, &across, ACROSS);
    // An ask of the launch's that also asks to sign in to an account kept
    // for the annex alone.
    let key: Command = serde_json::from_value(json!({ "name": "account.add", "args": { "name": "Annex key", "provider": "a provider", "kind": "key", "plan": "", "format": "messages", "address": "https://models.example", "credential": "the key of the annex" } })).unwrap();
    let annex_only = Reach { projects: ProjectReach::Only { projects: vec![annex.parse().unwrap()] }, ..Reach::nowhere() };
    let kept = Command::ReachSet(ReachSet { target: ReachTarget::Account { account: "Annex key".into() }, reach: Some(annex_only), force: true, inherit: false });
    for (id, command) in [("key", key), ("reach", kept)] {
        hub.record.apply(Envelope::new(id, Actor::Member { member: owner.clone() }, command)).await.unwrap_or_else(|why| panic!("{id}: {why:?}"));
    }
    let raised = member.done(
        "ask.raise",
        json!({
            "thread": signing,
            "title": format!("Which {SIGN_IN} supplier?"),
            "blocking": false,
            "context": "A thread asks so its work can go on: this ask is a test fixture.",
            "parts": [
                { "id": "p1", "kind": "text", "question": format!("Which {SIGN_IN} supplier should it be?"), "multiline": false, "required": true },
                { "id": "p2", "kind": "connect", "account": "Annex key", "required": true },
            ],
        }),
    );
    let sign_in = raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned();
    member.done("ask.answer", json!({ "ask": sign_in, "part": "p1", "value": { "kind": "text", "text": "Northwind" }, "through": "the app" }));
    member.done("ask.answer", json!({ "ask": sign_in, "part": "p2", "value": { "kind": "no" }, "through": "the app" }));

    // The premise: told while each thread is there, as that thread's.
    let first = turn(&hub, &sibling, OPEN, T0).await;
    told_both(&first, &open, "a sibling, while the check-in is there");
    assert!(first.text.as_ref().is_some_and(|text| text.contains(TITLES[0])), "{first:?}");
    told_both(&turn(&hub, &inside, WALLED, T0).await, &behind, "a sealed sibling, while the check-in is there");
    told_both(&turn(&hub, &sibling, REMOVED, T0).await, &removed, "a sibling, of a thread still there");

    for id in [&worker, &walled, &across, &signing] {
        member.done("thread.archive", json!({ "thread": id }));
    }
    member.done("thread.remove", json!({ "thread": plain }));
    let later = clock.advance(pill_record::CHECK_INS_KEPT_FOR + 60 * 60 * 1000);
    for id in [&worker, &walled, &across, &signing] {
        swept(&hub, id).await;
    }

    // Told still, of the Inbox and the project's decisions: the check-in
    // is named by neither its id nor its title.
    for (who, viewer, topic, settled) in [("an open sibling", &sibling, OPEN, &open), ("a sealed sibling", &inside, WALLED, &behind)] {
        let told = turn(&hub, viewer, topic, later).await;
        told_both(&told, settled, who);
        let text = told.text.as_deref().unwrap();
        for (lead, source) in [("Owner answer", "the Inbox"), ("Agent decision", "the project’s decisions")] {
            let line = text.lines().find(|line| line.starts_with(&format!("- {lead}: "))).unwrap_or_else(|| panic!("{who}, no {lead}: {text}"));
            assert!(line.contains(&format!("(from '{source}'")), "{who}: {line}");
        }
        let whole = format!("{told:?}");
        assert!(!whole.contains("thr_") && TITLES.iter().all(|title| !whole.contains(title)), "{who} told of the check-in itself: {whole}");
    }

    // Never across a wall, either way, nor what a removed thread left.
    for (who, viewer, topic) in [
        ("an open thread, of the vault's", &sibling, WALLED),
        ("a sealed thread, of the launch's", &inside, OPEN),
        ("another compartment's thread, of the vault's", &other, WALLED),
        ("another compartment's thread, of the launch's", &other, OPEN),
        ("a sibling, of a removed thread's", &sibling, REMOVED),
    ] {
        told_nothing(&turn(&hub, viewer, topic, later).await, who);
    }

    // What the launch's own check-in under the annex left, and its ask
    // naming the annex's account, are told while the annex is open...
    told_both(&turn(&hub, &sibling, ACROSS, later).await, &straddled, "a sibling, while the annex is open");
    let asked = turn(&hub, &sibling, SIGN_IN, later).await;
    assert_eq!(asked.injected, [format!("ask:{sign_in}")].into(), "{asked:?}");
    // ...and not once it is sealed, though each is still the launch's.
    seal(&mut member, &annex, "Annex");
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(10)).unwrap();
    for doc in [format!("ask:{}", straddled.ask), format!("decision:{}", straddled.decision), format!("ask:{sign_in}")] {
        let of: Option<String> = raw.query_row("SELECT project_id FROM curated_doc WHERE doc_id = ?", [&doc], |row| row.get(0)).unwrap();
        assert_eq!(of.as_deref(), Some(launch.as_str()), "the premise: {doc} is found as the launch's");
    }
    drop(raw);
    told_nothing(&turn(&hub, &sibling, ACROSS, later).await, "a sibling, of a check-in under a sealed thread");
    told_nothing(&turn(&hub, &sibling, SIGN_IN, later).await, "a sibling, of an ask naming a sealed account");
    told_both(&turn(&hub, &sibling, OPEN, later).await, &open, "a sibling, of its own side still");
    hub.stop().await;
}

/// A hub of its own, its clock at [`T0`], and its member.
async fn started(name: &str) -> (Scratch, Arc<ManualClock>, MemberId, Hub, Client) {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    (scratch, clock, owner, hub, member)
}

/// An open project with no check-in of the hub's own.
fn open_project(member: &mut Client, name: &str) -> String {
    let project = member.created("project.create", json!({ "name": name }));
    member.done("project.set_hive_heartbeat", json!({ "project": project, "minutes": 0 }));
    project
}

fn thread_in(member: &mut Client, project: Option<&str>, title: &str) -> ThreadId {
    let mut args = json!({ "title": title, "harness": "a-harness" });
    if let Some(project) = project {
        args["project"] = json!(project);
    }
    member.created("thread.create", args).parse().unwrap()
}

/// `project` moved into a sealed compartment of its own.
fn seal_in(member: &mut Client, project: &str, name: &str) {
    let wall = member.created("compartment.create", json!({ "name": name, "sealed": true }));
    member.done("project.set_compartment", json!({ "project": project, "compartment": wall }));
}

/// A decision `thread` records in `project`, in place of `old` if given.
fn decides(hub: &Hub, thread: &ThreadId, project: &str, title: &str, statement: &str, old: Option<&str>) -> String {
    let mut args = json!({ "project": project, "title": title, "statement": statement });
    if let Some(old) = old {
        args["supersedes"] = json!(old);
    }
    let decided = connect_thread(hub, thread, T0).done("decision.record", args);
    decided["output"]["id"].as_str().unwrap_or_else(|| panic!("no decision: {decided}")).to_owned()
}

/// A decision that was replaced is told as replaced by another only where
/// the turn's thread would be told of that one: never by the title of one a
/// removed thread left, nor one of a check-in under a parent sealed since,
/// whoever left the one it replaced.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replaced_decision_never_names_a_replacement_across_the_wall() {
    let (_scratch, clock, _owner, hub, mut member) = started("swept-check-in-replaced").await;
    let (launch, annex) = (open_project(&mut member, "Spring launch"), open_project(&mut member, "Annex"));
    let (sibling, plain) = (thread_in(&mut member, Some(&launch), "Planning"), thread_in(&mut member, Some(&launch), "Old notes"));
    let (annexed, home) = (thread_in(&mut member, Some(&annex), "Extension"), thread_in(&mut member, None, "Errands"));
    let first = check_in(&hub, &launch, "Kestrel rounds").await;
    let second = check_in(&hub, &launch, "Heron rounds").await;
    let third = check_in(&hub, &launch, "Plover rounds").await;
    let across = check_in_under(&hub, &launch, "Curlew rounds", Some(&annexed)).await;
    let newer = check_in(&hub, &launch, "Avocet rounds").await;
    // Who left each, on what; and who replaced it, by what title: no word
    // of it one the turn asks with, so it is never found beside the old one.
    let cases = [
        ("a check-in's, by one under a parent sealed since", &first, "greenhouse irrigation", &across, "Copper everywhere", false),
        ("a check-in's, by a removed thread", &second, "harbour lantern", &plain, "Paraffin forever", false),
        ("no thread's, by a removed thread", &home, "library shelving", &plain, "Walnut throughout", false),
        ("a live thread's, by one under a parent sealed since", &sibling, "orchard fencing", &across, "Chestnut paling", false),
        ("a check-in's, by another check-in", &third, "rooftop turbine", &newer, "Vertical blades", true),
    ];
    let mut old = Vec::new();
    for (_, by, topic, next_by, title, _) in cases {
        let was = decides(&hub, by, &launch, &format!("The {topic} budget"), &format!("The {topic} budget is four thousand"), None);
        decides(&hub, next_by, &launch, title, "Settled at the review", Some(&was));
        old.push(was);
    }
    // Another live thread: a turn is never told what its own settled.
    let reader = thread_in(&mut member, Some(&launch), "Buying");
    let told = |told: &TurnRelevance, was: &str, title: Option<&str>, who: &str| {
        assert_eq!(told.injected, [format!("decision:{was}")].into(), "{who}: {told:?}");
        let lead = title.map_or_else(|| "- Earlier decision, since replaced: ".to_owned(), |title| format!("- Earlier decision, since replaced by '{title}': "));
        assert!(told.text.as_ref().unwrap().contains(&lead), "{who}: {told:?}");
    };
    // The premise: each names its replacement while that one is seen.
    for ((who, _, topic, _, title, _), was) in cases.iter().zip(&old) {
        told(&turn(&hub, &reader, topic, T0).await, was, Some(*title), &format!("while all are there, {who}"));
    }

    let workers = [&first, &second, &third, &across, &newer];
    for id in workers {
        member.done("thread.archive", json!({ "thread": id }));
    }
    member.done("thread.remove", json!({ "thread": plain }));
    let later = clock.advance(pill_record::CHECK_INS_KEPT_FOR + 60 * 60 * 1000);
    for id in workers {
        swept(&hub, id).await;
    }
    seal_in(&mut member, &annex, "Annex");
    // The premise: the index still joins every replacement, seen or not.
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(10)).unwrap();
    for ((who, _, _, _, title, _), was) in cases.iter().zip(&old) {
        let joined: String = raw
            .query_row("SELECT r.title FROM curated_doc d JOIN curated_doc r ON r.doc_id = d.superseded_by WHERE d.doc_id = ? AND r.project_id = d.project_id", [format!("decision:{was}")], |row| row.get(0))
            .unwrap();
        assert_eq!(&joined, title, "the premise: {who}");
    }
    drop(raw);
    for ((who, _, topic, _, title, named), was) in cases.iter().zip(&old) {
        for now in [turn(&hub, &reader, topic, later).await, turn_on_it_alone(&hub, &reader, topic, later).await] {
            told(&now, was, named.then_some(*title), who);
            assert_eq!(format!("{now:?}").contains(*title), *named, "{who}: {now:?}");
        }
    }
    hub.stop().await;
}

/// An ask is told a turn by all it names, whoever raised it: a thread still
/// there, none, or a check-in swept since.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_is_told_an_ask_only_where_all_it_names_is_seen() {
    let (_scratch, clock, owner, hub, mut member) = started("swept-check-in-asks-named").await;
    let (launch, annex) = (open_project(&mut member, "Spring launch"), open_project(&mut member, "Annex"));
    let (reader, desk, helper) = (thread_in(&mut member, Some(&launch), "Planning"), thread_in(&mut member, Some(&launch), "Front desk"), thread_in(&mut member, Some(&launch), "Letters"));
    let worker = check_in(&hub, &launch, "Kestrel rounds").await;
    let key: Command = serde_json::from_value(json!({ "name": "account.add", "args": { "name": "Annex key", "provider": "a provider", "kind": "key", "plan": "", "format": "messages", "address": "https://models.example", "credential": "the key of the annex" } })).unwrap();
    let annex_only = Reach { projects: ProjectReach::Only { projects: vec![annex.parse().unwrap()] }, ..Reach::nowhere() };
    let kept = Command::ReachSet(ReachSet { target: ReachTarget::Account { account: "Annex key".into() }, reach: Some(annex_only), force: true, inherit: false });
    for (id, command) in [("key", key), ("reach", kept)] {
        hub.record.apply(Envelope::new(id, Actor::Member { member: owner.clone() }, command)).await.unwrap_or_else(|why| panic!("{id}: {why:?}"));
    }
    // The member holds both, so filing them opens no Hive worker to place
    // them (`auto_dispatch` off alone still does): once the annex's started
    // its turn (`gather_ms` after the filing, in real time), sealing the
    // annex below would be refused, as it runs there.
    let mut filed = |project: &str, title: &str| -> String {
        let done = member.done("item.file", json!({ "project": project, "title": title, "holder": { "kind": "member", "member": owner.to_string() }, "auto_dispatch": false }));
        let item = done["output"]["item"].as_str().unwrap_or_else(|| panic!("no item: {done}")).to_owned();
        let row = read(&mut member, "record.rows", json!({ "collection": "items", "id": item, "view": "full" }));
        assert!(row["result"]["rows"][0]["id"] == json!(item) && row["result"]["rows"][0]["placing"].is_null(), "the premise: no worker places what the member holds: {row}");
        item
    };
    let (ours, theirs) = (filed(&launch, "Fit the kitchen"), filed(&annex, "Close the books"));

    const LIVE: &str = "greenhouse irrigation";
    const THREADLESS: &str = "harbour lantern";
    const MERGED: &str = "library shelving";
    const ITEM: &str = "orchard fencing";
    let raise = |member: &mut Client, args: Value| -> String {
        let raised = member.done("ask.raise", args);
        raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned()
    };
    let answer = |member: &mut Client, ask: &str| {
        let parts: Vec<String> = member.ask_row(ask)["parts"].as_array().unwrap().iter().map(|part| part["id"].as_str().unwrap().to_owned()).collect();
        for part in parts {
            member.done("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "no" }, "through": "the app" }));
        }
        assert_eq!(member.ask_row(ask)["state"], "answered", "the premise: {ask} is answered");
    };
    // The topic is in each one's title and context: a draft's own words are
    // not in what the index keeps of its ask, and a turn of two words finds
    // only what has one of them in its title.
    //
    // Two that ask to sign in to the annex's account: a live thread's, and
    // one of no thread, on an item of the launch's.
    let context = |topic: &str| format!("This ask is a test fixture, on the {topic} supplier and the {topic} budget.");
    let sign_in = |topic: &str| json!({ "title": format!("Which {topic} supplier?"), "blocking": false, "context": context(topic), "parts": [{ "id": "p1", "kind": "connect", "account": "Annex key", "required": true }] });
    let mut args = sign_in(LIVE);
    args["thread"] = json!(desk);
    let live = raise(&mut member, args);
    let mut args = sign_in(THREADLESS);
    args["item"] = json!(ours);
    let threadless = raise(&mut member, args);
    assert!(member.ask_row(&threadless)["thread"].is_null(), "the premise: no thread's");
    // Two drafts of the check-in's: one a live thread's was merged into, one
    // that closes an item of the annex's.
    let draft = |thread: &ThreadId, topic: &str, then: Option<&str>| {
        let mut part = json!({ "kind": "draft", "recipient": format!("the {topic} supplier"), "text": "The date is the 14th.", "required": true });
        if let Some(then) = then {
            part["then"] = json!(then);
        }
        json!({ "title": format!("To send on the {topic}"), "blocking": false, "context": context(topic), "thread": thread, "parts": [part] })
    };
    let merged = raise(&mut member, draft(&worker, MERGED, None));
    assert_eq!(raise(&mut member, draft(&helper, MERGED, None)), merged, "the premise: the second draft is merged into the first");
    let row = member.ask_row(&merged);
    assert!(row["thread"] == json!(worker) && row["merged"][1]["thread"] == json!(helper), "the premise: the check-in's, with a live thread's in it: {row}");
    let closing = raise(&mut member, draft(&worker, ITEM, Some(&theirs)));
    let asks = [("a live thread's, naming an account", LIVE, &live), ("no thread's, naming an account", THREADLESS, &threadless), ("a check-in's, with a live thread's draft", MERGED, &merged), ("a check-in's, closing an item", ITEM, &closing)];
    for (_, _, ask) in asks {
        answer(&mut member, ask);
    }

    member.done("thread.archive", json!({ "thread": worker }));
    let later = clock.advance(pill_record::CHECK_INS_KEPT_FOR + 60 * 60 * 1000);
    swept(&hub, &worker).await;
    // Each is told while all it names is open...
    for (who, topic, ask) in asks {
        for told in [turn(&hub, &reader, topic, later).await, turn_on_it_alone(&hub, &reader, topic, later).await] {
            assert_eq!(told.injected, [format!("ask:{ask}")].into(), "{who}, while the annex is open: {told:?}");
        }
    }
    // ...and once the annex is sealed, only the one that names nothing of
    // it, though each is still found as the launch's.
    seal_in(&mut member, &annex, "Annex");
    for (who, topic, ask) in asks {
        assert_eq!(member.ask_row(ask)["project"], json!(launch), "the premise: {who} is the launch's still");
        for told in [turn(&hub, &reader, topic, later).await, turn_on_it_alone(&hub, &reader, topic, later).await] {
            if ask == &merged {
                assert_eq!(told.injected, [format!("ask:{ask}")].into(), "{who}: {told:?}");
            } else {
                told_nothing(&told, who);
            }
        }
    }
    // The merged one too goes with the live thread whose draft it holds.
    member.done("thread.remove", json!({ "thread": helper }));
    told_nothing(&turn(&hub, &reader, MERGED, later).await, "a check-in's, with a removed thread's draft");
    hub.stop().await;
}
