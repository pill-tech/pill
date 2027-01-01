//! A thread's automatic registration never quotes an ask it was told the
//! answer to: a helper that raised the ask may be moved behind a sealed wall
//! later, which keeps the ask from every open thread, while the registration
//! stays for all of them to read. Nor does the name of a worker started on
//! an item such an ask approved. Neither Memory (`recall.ask`,
//! `recall.search`) nor `threads.index` gives any of it then: no hit of a
//! registration, none of the ask itself, and no word of either anywhere in
//! an answer, but for the question asked, which `recall.ask` says back.
//!
//! Run with `cargo test -p pill-hub --test walls sealed_ask_auto_registration::`.

use crate::common;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::registry::{read as registry_read, ReadWith};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::wire::{HarnessAnswer, HubFrame, NodeFrame, TurnOutcome};
use pill_proto::*;
use serde_json::{json, Value};

/// A word each of the ask's title, question and answer has to itself.
const SECRETS: [&str; 3] = ["Embargoed", "pangolin", "quokka"];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answered_ask_sealed_later_is_in_no_registration_other_threads_read() {
    let t0 = 1_900_000_000_000;
    let scratch = Scratch::new("sealed-ask-auto-registration");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let vault = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "Client A's", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let watcher = member.created("thread.create", json!({ "title": "Watcher", "project": launch }));
    // No `short_desc`: the record registers it by itself.
    let lead = member.created("thread.create", json!({ "title": "Parcel desk", "project": launch }));
    let helper = member.created("thread.create", json!({ "title": "Side helper", "project": launch, "parent": { "thread": lead, "as": "helper" } }));

    // The helper's ask, on the lead; answered, so the lead is told it.
    let by = Actor::Thread { thread: helper.parse().unwrap() };
    let raise: Command = serde_json::from_value(json!({ "name": "ask.raise", "args": {
        "thread": lead, "to": owner, "title": "Embargoed parcel", "blocking": false,
        "context": "The parcel goes out once this is answered: a test fixture.",
        "parts": [{ "id": "p1", "kind": "text", "question": "Which courier carries the pangolin?", "required": true }],
    } }))
    .unwrap();
    let raised = hub.record.apply(Envelope::new("raise", by, raise)).await.unwrap();
    let Output::Raised { ask } = raised.output else { panic!("{:?}", raised.output) };
    member.done("ask.answer", json!({ "ask": ask.id, "part": "p1", "value": { "kind": "text", "text": "Only the quokka express" }, "through": "web" }));

    let row = |id: &str| {
        let (id, hub) = (id.to_owned(), &hub);
        async move { hub.record.read(move |store| store.find::<Thread>(&id)).await.unwrap().expect("live") }
    };
    let told = row(&lead).await.queued.into_iter().next().expect("told the answer, no turn of it begun").text;
    assert!(told.starts_with("What happened:") && SECRETS.iter().all(|word| told.contains(word)), "the premise: {told}");

    // Room for it: its first turn starts, and it is registered.
    member.done("place.add", json!({ "name": "The office machine", "where": "here", "at_once": 4, "when_full": { "then": "queue" } }));
    let thread: ThreadId = lead.parse().unwrap();
    let _ = hub.record.hub("first-turn", Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })).await;
    let registration = {
        let id = thread.clone();
        hub.record.read(move |store| store.registration(&id)).await.unwrap().expect("registered as its first turn started")
    };

    // The helper that raised it goes behind the wall, and the ask with it.
    member.done("thread.move", json!({ "thread": helper, "project": vault }));
    let reader = row(&watcher).await;
    let (asked, about) = (ask.id.clone(), reader.clone());
    let kept = hub.record.read(move |store| { let ask = store.find::<Ask>(asked.as_str())?.expect("there"); store.asks_kept_from(&about, [&ask]) }).await.unwrap();
    assert!(kept.contains(&ask.id), "the premise: the wall keeps the ask from the watcher");

    let (quoting, matching) = quoted_to(&hub, &reader, &lead, "parcel desk", t0 + 60_000).await;
    assert!(quoting.is_empty() && matching.is_empty(), "{quoting:#?} {matching:#?}");
    assert_eq!((registration.current_title.as_str(), registration.current_desc.as_str()), ("Parcel desk", "Parcel desk"));
    hub.stop().await;
}

/// What the open thread `reader` is given of the ask, by each reader of
/// registrations: the readers that quote it, and those that find a thread by
/// its words. `thread`, titled `title`, is one they do give.
async fn quoted_to(hub: &Hub, reader: &Thread, thread: &str, title: &str, now: Millis) -> (Vec<String>, Vec<String>) {
    let with = ReadWith { now, transcripts: None, past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: Shown::Unsaid };
    let me = Actor::Thread { thread: reader.id.clone() };
    let read = |name: &'static str, args: Value| {
        let (record, with, me) = (&hub.record, &with, &me);
        async move { registry_read(record, with, me, name, args).await.unwrap_or_else(|why| panic!("{name}: {why}")) }
    };
    let shown = read("threads.index", json!({ "include_history": true, "view": "full" })).await;
    assert!(shown.to_string().contains(thread), "the premise: it is listed: {shown}");
    assert!(read("recall.search", json!({ "query": title })).await["threads"].to_string().contains(thread), "found by its title");
    // Every reader that quotes it is named, never the first alone.
    let (mut quoting, mut matching): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let mut weigh = |reader: String, mut answer: Value| {
        if let Some(fields) = answer.as_object_mut() {
            fields.remove("question");
        }
        // Memory lists the asks it found; the index has none to list.
        if reader.starts_with("recall.") && answer["asks"] != json!([]) {
            quoting.push(format!("{reader} finds an ask: {}", answer["asks"]));
        }
        // A search marks the words it matched, `[so]`.
        let said = answer.to_string().replace(['[', ']'], "").to_lowercase();
        quoting.extend(SECRETS.iter().chain(&["courier carries"]).filter(|word| said.contains(&word.to_lowercase())).map(|word| format!("{reader} says {word}")));
    };
    weigh("threads.index".into(), shown);
    for word in SECRETS {
        let index = read("threads.index", json!({ "query": word, "include_history": true, "view": "full" })).await;
        let search = read("recall.search", json!({ "query": word })).await;
        for (reader, found) in [("threads.index", index), ("recall.search", search)] {
            assert!(found["threads"].is_array(), "{reader}: {found}");
            if found["threads"] != json!([]) {
                matching.push(format!("{reader} finds a thread by {word}"));
            }
            weigh(format!("{reader} for {word}"), found);
        }
        weigh(format!("recall.ask of {word}"), read("recall.ask", json!({ "question": format!("What of the {word}?"), "include_raw": true })).await);
    }
    weigh("recall.ask of the thread".into(), read("recall.ask", json!({ "question": format!("What is the {title} doing?"), "include_raw": true })).await);
    (quoting, matching)
}

/// A worker the hub starts on an item an ask approved is told that ask, its
/// title and its note, in its opening. It is named by its item: the model
/// Naming runs on is never asked for another name, nor shown the ask, and
/// once the ask is sealed no open thread reads any of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_started_on_an_approved_item_is_never_named_from_the_ask() {
    let t0 = 1_900_000_000_000;
    let scratch = Scratch::new("sealed-ask-worker-name");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.naming_held_ms = 200;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    // Its list of tools made now, seconds on a machine under load: left to
    // the worker's first turn, the wait for that turn would hold it too.
    hub.tools.digest();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));

    // Naming runs on a model of a harness the one machine has.
    member.harness("claude-code");
    let names = ModelNames { harnesses: vec![HarnessName { harness: "claude-code".into(), name: "test-namer".into() }], providers: Vec::new() };
    let add = ModelAdd { name: "test-namer".into(), names, efforts: vec!["low".into()], accounts: Vec::new() };
    hub.record.apply(Envelope::new("namer-add", Actor::Member { member: owner.clone() }, Command::ModelAdd(add))).await.unwrap();
    let titles = hub.record.read(|store| Ok(store.all::<Role>()?.into_iter().find(|r| r.built_in == Some(SystemJob::Titles)).unwrap().id)).await.unwrap();
    member.done("role.update", json!({ "role": titles, "model": "test-namer", "harness": "claude-code" }));
    let (id, key) = ("nod_01JD0000000000000000000001", "the-key-of-the-naming-node");
    member.done("node.pair", json!({ "id": id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    let mut node = StandIn::welcomed_asking(&format!("ws://{}", hub.node_address()), id, key, &["claude-code"]).await;
    let of = NodeId::parse(id).unwrap();
    said_connected_when(&hub, &of, "harness_ask_bare", |nodes| nodes.says(&of, "harness_ask_bare")).await;

    let (launch, _) = member.project_with("Spring launch", json!({ "harness": "claude-code" }));
    let vault = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "Client A's", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let watcher = member.created("thread.create", json!({ "title": "Watcher", "project": launch, "harness": "claude-code" }));
    let desk = member.created("thread.create", json!({ "title": "Dispatch desk", "project": launch, "harness": "claude-code" }));
    let helper = member.created("thread.create", json!({ "title": "Side helper", "project": launch, "harness": "claude-code", "parent": { "thread": desk, "as": "helper" } }));
    let role = member.created("role.create", json!({ "scope": { "kind": "project", "project": launch }, "name": "Builder", "harness": "claude-code" }));
    let filed = member.done("item.file", json!({ "project": launch, "title": "Ship the crates", "holder": { "kind": "agent", "role": role }, "auto_dispatch": true, "gate": ["irreversible"] }));
    let item = filed["output"]["item"].as_str().unwrap_or_else(|| panic!("{filed}")).to_owned();

    // The helper's ask, on the desk; the member's yes, with a note, starts
    // the worker.
    let raise: Command = serde_json::from_value(json!({ "name": "ask.raise", "args": {
        "thread": desk, "item": item, "to": owner, "title": "Embargoed parcel", "blocking": false, "gate": "irreversible",
        "context": "The crates go out once this is approved: a test fixture.",
        "parts": [{ "id": "p1", "kind": "approve", "action": "irreversible", "does": "Sends the crates", "where": "The depot", "undo": "Call them back", "required": true }],
    } }))
    .unwrap();
    let raised = hub.record.apply(Envelope::new("raise", Actor::Thread { thread: helper.parse().unwrap() }, raise)).await.unwrap();
    let Output::Raised { ask } = raised.output else { panic!("{:?}", raised.output) };
    member.done("ask.answer", json!({ "ask": ask.id, "part": "p1", "value": { "kind": "yes" }, "note": "Only the quokka express", "through": "web" }));

    // Its first turn, through to its end; whatever name is asked for is
    // answered with the ask's own words, as a model shown them may.
    let (mut worker, mut shown): (Option<ThreadId>, Vec<String>) = (None, Vec::new());
    let mut seqs: HashMap<ThreadId, u64> = HashMap::new();
    let mut until = tokio::time::Instant::now() + Duration::from_secs(30);
    while let Ok(frame) = node.next(until.saturating_duration_since(tokio::time::Instant::now())).await {
        match frame {
            HubFrame::CreateThread(create) => node.applied(&create.id).await,
            HubFrame::Tools(tools) => node.applied(&tools.id).await,
            HubFrame::Settings(settings) => node.applied(&settings.id).await,
            HubFrame::StartTurn(turn) => {
                node.applied(&turn.id).await;
                // Every turn ends, as on a machine: Hive's, started to place
                // the item where it came before the member's yes, keeps the
                // hub from starting the item's worker for as long as it runs.
                let seq = seqs.entry(turn.thread.clone()).or_insert(0);
                for piece in [mark_piece(&turn.thread, *seq + 1, started()), text_piece(&turn.thread, *seq + 2, *seq + 2, false, "On it."), mark_piece(&turn.thread, *seq + 3, ended(TurnOutcome::Completed))] {
                    node.send(&NodeFrame::Entry(piece)).await;
                }
                *seq += 3;
                if !turn.message.id.starts_with("dispatch:") {
                    continue;
                }
                let told = &turn.message.text;
                assert!(told.contains("Ship the crates") && told.contains("Embargoed parcel") && told.contains("quokka express"), "the premise: its opening quotes the ask: {told}");
                worker = Some(turn.thread.clone());
                // Long past when a name would be asked for, and given.
                until = tokio::time::Instant::now() + Duration::from_secs(3);
            }
            HubFrame::AskHarness(ask) if ask.id.starts_with("ask:naming:") => {
                node.send(&NodeFrame::HarnessAnswer(HarnessAnswer { id: ask.id.clone(), text: Some("Embargoed parcel by quokka express".into()), error: None, node_trouble: false, ..Default::default() })).await;
                shown.push(ask.prompt.clone());
            }
            _ => {}
        }
    }
    let worker = worker.expect("the hub started a worker on the approved item");
    let row = |id: &str| {
        let (id, hub) = (id.to_owned(), &hub);
        async move { hub.record.read(move |store| store.find::<Thread>(&id)).await.unwrap().expect("live") }
    };
    let named = row(worker.as_str()).await;

    // The helper goes behind the wall, and the ask with it.
    member.done("thread.move", json!({ "thread": helper, "project": vault }));
    let reader = row(&watcher).await;
    let (asked, about) = (ask.id.clone(), reader.clone());
    let kept = hub.record.read(move |store| { let ask = store.find::<Ask>(asked.as_str())?.expect("there"); store.asks_kept_from(&about, [&ask]) }).await.unwrap();
    assert!(kept.contains(&ask.id), "the premise: the wall keeps the ask from the watcher");
    let (quoting, matching) = quoted_to(&hub, &reader, worker.as_str(), &named.title, t0 + 60_000).await;
    assert!(quoting.is_empty() && matching.is_empty(), "{quoting:#?} {matching:#?}");
    assert!(shown.is_empty(), "a name was asked for: {shown:#?}");
    assert_eq!((named.title.as_str(), named.named_by), ("Ship the crates", NamedBy::Hive));
    node.close().await;
    hub.stop().await;
}
