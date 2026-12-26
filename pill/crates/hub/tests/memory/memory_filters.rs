//! A project's memory filters through the hub: set over the socket as a
//! setting, told to its threads in what opens their turn, and applied to
//! every kind of hit Memory gives, past sessions too, each tagged with its
//! project or none.
//!
//! Run with `cargo test -p pill-hub --test memory memory_filters::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::past::{origin_of, Past};
use pill_hub::registry::{read as registry_read, ReadWith};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::wire::{HubFrame, SessionRow, SessionsFrame, StartTurn};
use pill_proto::{Actor, IdGen, MemberId, NodeId};
use serde_json::{json, Value};

const MINUTE: i64 = 60_000;

fn turn_of(frame: &HubFrame) -> Option<StartTurn> {
    match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        _ => None,
    }
}

fn session_ids(answer: &Value) -> Vec<String> {
    let mut ids: Vec<String> = answer["sessions"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_owned()).collect();
    ids.sort();
    ids
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_opens_with_its_projects_memory_interests() {
    let scratch = Scratch::new("memory-filters-turn");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let start = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(start));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    client.harness("a-harness");
    let (launch, _) = client.project_with("Launch", json!({ "harness": "a-harness" }));
    let design = client.created("project.create", json!({ "name": "Design" }));
    // Set as a setting over the socket: at once, no ask.
    let set = client.done("project.set_memory_filters", json!({ "project": launch, "interests": { "mode": "only", "projects": [design], "projectless": true } }));
    assert_eq!(set["output"]["kind"], "done", "{set}");

    let thread = client.created("thread.create", json!({ "title": "Gateway", "project": launch }));
    client.done("thread.send", json!({ "thread": thread, "text": "Plan the launch" }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    let turn = node.until("the first turn", turn_of).await;
    node.applied(&turn.id).await;
    let rules = turn.opening.as_ref().map(|o| o.rules.clone()).unwrap_or_default();
    let note = rules.iter().find(|r| r.contains("For memory")).unwrap_or_else(|| panic!("told of its interests: {rules:?}"));
    assert!(note.contains("Launch is interested only in itself, Design and threads outside projects"), "{note}");
    assert!(note.contains("`project`") && !note.contains("prj_") && !note.contains('·'), "{note}");
    let _ = (MINUTE, &clock);
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn past_sessions_are_tagged_and_filtered_by_their_threads_project() {
    let scratch = Scratch::new("memory-filters-past");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    let past = Past::open(&scratch.dir.join("past.db")).unwrap();
    let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
    let rows = vec![
        SessionRow { id: "books".into(), version: 1, title: "Old invoice work".into(), first: "Parse the zebra invoices".into(), changed: t0, ..Default::default() },
        SessionRow { id: "loose".into(), version: 1, title: "Loose zebra notes".into(), first: "Zebra notes, nowhere in particular".into(), changed: t0, ..Default::default() },
    ];
    past.take(&node, &SessionsFrame { source: "/sessions".into(), rows, bodies: None }).unwrap();
    let books = member.created("project.create", json!({ "name": "Books" }));
    let from = origin_of(&node, "/sessions", "books");
    let went_on = member.created("thread.create", json!({ "title": "Went on", "project": books, "origin": { "kind": "import", "from": from }, "short_desc": "Carrying on the zebra invoices." }));
    member.done("project.set_memory_filters", json!({ "project": books, "default_excluded": true }));

    let me = Actor::Member { member: MemberId::parse(&owner).unwrap() };
    let with = ReadWith { now: t0 + MINUTE, transcripts: None, past: Some(&past), places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let search = |args: Value| {
        let (record, with, me) = (&hub.record, &with, &me);
        async move { registry_read(record, with, me, "recall.search", args).await.unwrap() }
    };
    // Unfiltered: Books is filtered out by default, its session with it.
    let plain = search(json!({ "query": "zebra" })).await;
    assert_eq!(session_ids(&plain), ["loose"], "{plain}");
    assert_eq!(plain["sessions"][0]["project"], Value::Null);
    assert_eq!(plain["sessions"][0]["project_name"], Value::Null);
    assert!(plain["threads"].as_array().unwrap().is_empty(), "{plain}");
    // Named: found, tagged with its thread's project.
    let named = search(json!({ "query": "zebra", "project": "books" })).await;
    assert_eq!(session_ids(&named), ["books"], "{named}");
    assert_eq!(named["sessions"][0]["project"], books);
    assert_eq!(named["sessions"][0]["project_name"], "Books");
    assert_eq!(named["threads"][0]["project_name"], "Books", "{named}");
    let all = search(json!({ "query": "zebra", "project": "all" })).await;
    assert_eq!(session_ids(&all), ["books", "loose"]);
    let projectless = search(json!({ "query": "zebra", "project": "projectless" })).await;
    assert_eq!(session_ids(&projectless), ["loose"]);
    let not_loose = search(json!({ "query": "zebra", "project": "all", "exclude_projects": ["projectless"] })).await;
    assert_eq!(session_ids(&not_loose), ["books"]);
    // recall.ask goes by the same scope.
    let asked = registry_read(&hub.record, &with, &me, "recall.ask", json!({ "question": "What about the zebra invoices?" })).await.unwrap();
    assert!(!asked.to_string().contains("Old invoice work"), "{asked}");
    let asked = registry_read(&hub.record, &with, &me, "recall.ask", json!({ "question": "What about the zebra invoices?", "project": "Books" })).await.unwrap();
    assert!(asked.to_string().contains("Old invoice work"), "{asked}");

    // Read by name: whatever the soft defaults, tagged; a filter given holds.
    let read = member.get("read", json!({ "name": "recall.read", "args": { "thread": went_on } }));
    assert_eq!(read["threads"][0]["project"], books, "{read}");
    assert_eq!(read["threads"][0]["project_name"], "Books");
    let held = member.ask(json!({ "do": "read", "name": "recall.read", "args": { "thread": went_on, "project": "projectless" } }));
    assert_eq!(held["ok"], false, "{held}");
    // The index ignores the soft defaults and says each thread's project.
    let index = member.get("read", json!({ "name": "threads.index", "args": { "all_projects": true } }));
    let entry = index["threads"].as_array().unwrap().iter().find(|e| e["thread"] == went_on).expect("in the index");
    assert_eq!(entry["project_name"], "Books");
    hub.stop().await;
}

/// A project filtered out by default whose sessions are the newest never
/// crowds out the rest: a search reads further until its limit is filled
/// or there are no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_filtered_out_project_never_crowds_out_older_past_sessions() {
    let scratch = Scratch::new("memory-filters-crowded");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    let past = Past::open(&scratch.dir.join("past.db")).unwrap();
    let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
    // Twelve of Books's sessions, newer than the two outside any project.
    let mut rows: Vec<SessionRow> = (0..12)
        .map(|n| SessionRow { id: format!("books-{n:02}"), version: 1, title: format!("Zebra invoices {n}"), first: "Parse the zebra invoices".into(), changed: t0 + 100 + n, ..Default::default() })
        .collect();
    for (n, id) in ["loose-a", "loose-b"].iter().enumerate() {
        rows.push(SessionRow { id: (*id).into(), version: 1, title: "Loose zebra notes".into(), first: "Zebra notes".into(), changed: t0 + n as i64, ..Default::default() });
    }
    past.take(&node, &SessionsFrame { source: "/sessions".into(), rows, bodies: None }).unwrap();
    let books = member.created("project.create", json!({ "name": "Books" }));
    for n in 0..12 {
        let from = origin_of(&node, "/sessions", &format!("books-{n:02}"));
        member.created("thread.create", json!({ "title": format!("Went on {n}"), "project": books, "origin": { "kind": "import", "from": from }, "short_desc": "Carrying on the zebra invoices." }));
    }
    member.done("project.set_memory_filters", json!({ "project": books, "default_excluded": true }));

    let me = Actor::Member { member: MemberId::parse(&owner).unwrap() };
    let with = ReadWith { now: t0 + MINUTE, transcripts: None, past: Some(&past), places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let found = registry_read(&hub.record, &with, &me, "recall.search", json!({ "query": "zebra", "limit": 2 })).await.unwrap();
    assert_eq!(session_ids(&found), ["loose-a", "loose-b"], "{found}");
    let named = registry_read(&hub.record, &with, &me, "recall.search", json!({ "query": "zebra", "limit": 2, "project": "Books" })).await.unwrap();
    assert_eq!(named["sessions"].as_array().unwrap().len(), 2, "{named}");
    hub.stop().await;
}

/// A past session no thread went on from is its folder's project's: a
/// folder added for a project tags its sessions with it, so the project's
/// soft defaults and a filter naming it hold for them, and they are never
/// taken as outside every project.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_no_thread_went_on_from_is_its_folders_projects() {
    let scratch = Scratch::new("memory-filters-folder");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    let past = Past::open(&scratch.dir.join("past.db")).unwrap();
    let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
    let books = member.created("project.create", json!({ "name": "Books" }));
    // Books's own folder, and a folder of no project's.
    member.done("source.add", json!({ "node": node, "path": "/books-sessions", "format": { "kind": "open" }, "project": books }));
    member.done("source.add", json!({ "node": node, "path": "/sessions", "format": { "kind": "open" } }));
    let row = |id: &str, title: &str| SessionRow { id: id.into(), version: 1, title: title.into(), first: "zebra".into(), changed: t0, ..Default::default() };
    past.take(&node, &SessionsFrame { source: "/books-sessions".into(), rows: vec![row("books", "Zebra invoices")], bodies: None }).unwrap();
    past.take(&node, &SessionsFrame { source: "/sessions".into(), rows: vec![row("loose", "Loose zebra notes")], bodies: None }).unwrap();

    let me = Actor::Member { member: MemberId::parse(&owner).unwrap() };
    let with = ReadWith { now: t0 + MINUTE, transcripts: None, past: Some(&past), places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let search = |args: Value| {
        let (record, with, me) = (&hub.record, &with, &me);
        async move { registry_read(record, with, me, "recall.search", args).await.unwrap() }
    };
    // Tagged with its folder's project.
    let all = search(json!({ "query": "zebra", "project": "all" })).await;
    assert_eq!(session_ids(&all), ["books", "loose"], "{all}");
    let tagged = all["sessions"].as_array().unwrap().iter().find(|s| s["id"] == "books").unwrap();
    assert_eq!((&tagged["project"], &tagged["project_name"]), (&json!(books), &json!("Books")), "{tagged}");
    let named = search(json!({ "query": "zebra", "project": "Books" })).await;
    assert_eq!(session_ids(&named), ["books"], "{named}");
    // Never outside every project.
    let projectless = search(json!({ "query": "zebra", "project": "projectless" })).await;
    assert_eq!(session_ids(&projectless), ["loose"], "{projectless}");
    let not_books = search(json!({ "query": "zebra", "project": "all", "exclude_projects": ["Books"] })).await;
    assert_eq!(session_ids(&not_books), ["loose"], "{not_books}");
    // Books filtered out by default: its folder's session goes with it,
    // and is found by naming it.
    assert_eq!(session_ids(&search(json!({ "query": "zebra" })).await), ["books", "loose"]);
    member.done("project.set_memory_filters", json!({ "project": books, "default_excluded": true }));
    assert_eq!(session_ids(&search(json!({ "query": "zebra" })).await), ["loose"]);
    assert_eq!(session_ids(&search(json!({ "query": "zebra", "project": "Books" })).await), ["books"]);
    hub.stop().await;
}

/// A search held to one project keeps the newest of that project's
/// matches beside its most relevant, however many newer sessions of other
/// folders match too: the newest third is chosen among what passes, not
/// before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_project_search_keeps_the_newest_of_its_own_matches() {
    let scratch = Scratch::new("memory-filters-newest");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    let past = Past::open(&scratch.dir.join("past.db")).unwrap();
    let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
    let books = member.created("project.create", json!({ "name": "Books" }));
    member.done("source.add", json!({ "node": node, "path": "/books-sessions", "format": { "kind": "open" }, "project": books }));
    member.done("source.add", json!({ "node": node, "path": "/sessions", "format": { "kind": "open" } }));
    let row = |id: String, title: &str, first: &str, changed: i64| SessionRow { id, version: 1, title: title.into(), first: first.into(), changed, ..Default::default() };
    // Twenty old Books sessions all about zebras, and the newest Books one
    // that only mentions one in passing.
    let mut own: Vec<SessionRow> = (0..20).map(|n| row(format!("books-{n:02}"), "Zebra", "zebra", t0 + n)).collect();
    own.push(row("books-new".into(), "Notes from the week on the shelves, the till, the orders and once a zebra", "", t0 + 500));
    past.take(&node, &SessionsFrame { source: "/books-sessions".into(), rows: own, bodies: None }).unwrap();
    // Ten newer still, of no project, mentioning one in passing too.
    let loose: Vec<SessionRow> =
        (0..10).map(|n| row(format!("loose-{n:02}"), "Notes from the week on the garden, the car, the post and once a zebra", "", t0 + 1_000 + n)).collect();
    past.take(&node, &SessionsFrame { source: "/sessions".into(), rows: loose, bodies: None }).unwrap();

    let me = Actor::Member { member: MemberId::parse(&owner).unwrap() };
    let with = ReadWith { now: t0 + MINUTE, transcripts: None, past: Some(&past), places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let named = registry_read(&hub.record, &with, &me, "recall.search", json!({ "query": "zebra", "limit": 6, "project": "Books" })).await.unwrap();
    let ids = session_ids(&named);
    assert_eq!(ids.len(), 6, "{named}");
    assert!(ids.iter().all(|id| id.starts_with("books-")), "{ids:?}");
    assert!(ids.contains(&"books-new".to_owned()), "the newest of the project's own is kept: {ids:?}");
    // Most relevant first, and the snippet marks the word.
    let sessions = named["sessions"].as_array().unwrap();
    assert_ne!(sessions[0]["id"], "books-new", "{named}");
    assert!(sessions.iter().all(|s| s["snippet"].as_str().is_some_and(|t| t.to_lowercase().contains("[zebra]"))), "{named}");
    // Every folder: the newest of all matches have their places.
    let all = registry_read(&hub.record, &with, &me, "recall.search", json!({ "query": "zebra", "limit": 6, "project": "all" })).await.unwrap();
    assert!(session_ids(&all).iter().any(|id| id == "loose-09"), "{all}");
    hub.stop().await;
}

/// P0-A: a past session's first message can be a multi-KB prompt (an
/// uploaded red-team session's). Memory gives it as a one-line preview of at
/// most 240 characters, in a search and in an answer's raw evidence alike
/// (the evidence a member sees, and a thread when the answer could not be
/// written), so it never fills a harness's tool-output preview.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_past_sessions_first_message_is_a_short_preview_in_search_and_ask() {
    let scratch = Scratch::new("memory-filters-preview");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();

    let past = Past::open(&scratch.dir.join("past.db")).unwrap();
    let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
    let long = format!("Parse the zebra invoices.\n\n{}", "Quoted tool output with zebra invoices, é and 🙂 in it. ".repeat(60));
    assert!(long.chars().count() > 2_000);
    let rows = vec![
        SessionRow { id: "dump".into(), version: 1, title: "Zebra invoice dump".into(), first: long.clone(), changed: t0, ..Default::default() },
        SessionRow { id: "short".into(), version: 1, title: "Zebra invoices, briefly".into(), first: "Parse the  zebra\ninvoices".into(), changed: t0 - 1, ..Default::default() },
    ];
    past.take(&node, &SessionsFrame { source: "/sessions".into(), rows, bodies: None }).unwrap();

    let me = Actor::Member { member: MemberId::parse(&owner).unwrap() };
    let with = ReadWith { now: t0 + MINUTE, transcripts: None, past: Some(&past), places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let check = |answer: &Value, what: &str| {
        let sessions = answer["sessions"].as_array().unwrap_or_else(|| panic!("{what}: {answer}"));
        let dump = sessions.iter().find(|s| s["id"] == "dump").unwrap_or_else(|| panic!("{what} found the long session: {answer}"));
        let first = dump["first"].as_str().unwrap();
        assert!(first.chars().count() <= 240, "{what}: {} chars", first.chars().count());
        assert!(first.starts_with("Parse the zebra invoices. Quoted tool output") && first.ends_with('…') && !first.contains('\n'), "{what}: {first}");
        if let Some(short) = sessions.iter().find(|s| s["id"] == "short") {
            assert_eq!(short["first"], "Parse the zebra invoices", "{what}");
        }
        let tail: String = long.chars().skip(27).take(300).collect();
        assert!(!answer.to_string().contains(&tail), "{what}: the whole first message is never given");
    };
    let searched = registry_read(&hub.record, &with, &me, "recall.search", json!({ "query": "zebra invoices" })).await.unwrap();
    check(&searched, "recall.search");
    // No model writes the answer here (no decider): its raw evidence is
    // given, sessions with it.
    let asked = registry_read(&hub.record, &with, &me, "recall.ask", json!({ "question": "What about the zebra invoices?" })).await.unwrap();
    check(&asked, "recall.ask");
    let raw = registry_read(&hub.record, &with, &me, "recall.ask", json!({ "question": "What about the zebra invoices?", "include_raw": true })).await.unwrap();
    check(&raw, "recall.ask include_raw");
    hub.stop().await;
}
