//! `inbox.history`: the Inbox's past and present in one list (the app's
//! Inbox History page, and a lazy tool). The member reads every ask raised
//! to him (open, answered, withdrawn), every notice the Inbox lists or
//! listed (active, dismissed), newest first, searched and filtered, paged
//! by a cursor; never an ask only a Hive thread answers, nor one of the
//! hub's own operational alerts. A thread reads only what it may see:
//! nothing of a sealed compartment it is outside. A secret's value is
//! never searched nor said.
//!
//! Run with `cargo test -p pill-hub --test asks inbox_history::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::NoticePost;
use pill_proto::{Actor, Command, Envelope, ThreadId};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const CONTEXT: &str = "The spring launch needs a venue and a name before Friday, when the events team closes bookings.";
const SECRET: &str = "demo-zebra-quartz-71";

fn read(client: &mut Client, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "read", "name": "inbox.history", "args": args }));
    assert_eq!(answer["ok"], true, "{args}: {answer}");
    answer["result"].clone()
}

fn refused(client: &mut Client, args: Value) -> String {
    let answer = client.ask(json!({ "do": "read", "name": "inbox.history", "args": args }));
    assert_ne!(answer["ok"], true, "{args} was answered: {answer}");
    answer.to_string()
}

fn ids(page: &Value) -> Vec<String> {
    page["entries"].as_array().unwrap_or_else(|| panic!("no entries: {page}")).iter().filter_map(|e| e["id"].as_str().map(str::to_owned)).collect()
}

fn entry<'a>(page: &'a Value, id: &str) -> &'a Value {
    page["entries"].as_array().unwrap().iter().find(|e| e["id"] == id).unwrap_or_else(|| panic!("{id} is not listed: {page}"))
}

fn ask(member: &mut Client, thread: &str, title: &str, parts: Value) -> String {
    let done = member.done("ask.raise", json!({ "thread": thread, "title": title, "context": CONTEXT, "blocking": false, "parts": parts }));
    done["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {done}")).to_owned()
}

fn choice() -> Value {
    json!([{ "id": "day", "kind": "choice", "question": "Which day do we ship?", "options": [{ "id": "fri", "label": "Friday", "consequence": "Before the weekend." }, { "id": "mon", "label": "Monday", "consequence": "A quieter start." }] }])
}

/// The id of the row a command made.
fn made(applied: &pill_proto::Applied) -> String {
    let said = serde_json::to_value(applied).unwrap();
    said["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("no row was made: {said}")).to_owned()
}

/// A notice a thread posts, about its project as an agent's is.
async fn notice(hub: &Hub, id: &str, project: &str, thread: &str, text: &str) -> String {
    let post = NoticePost { deliverables: Vec::new(), id: None, text: text.into(), key: None, project: Some(project.parse().unwrap()), thread: None, supersedes: Vec::new(), links: Vec::new() };
    let by = Actor::Thread { thread: ThreadId::parse(thread).unwrap() };
    made(&hub.record.apply(Envelope::new(id, by, Command::NoticePost(post))).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}")))
}

struct World {
    _scratch: Scratch,
    hub: Hub,
    clock: Arc<ManualClock>,
    member: Client,
    launch: String,
    sealed: String,
    launch_thread: String,
    sealed_thread: String,
    answered: String,
    withdrawn: String,
    open: String,
    secret: String,
    sealed_ask: String,
    notice_active: String,
    notice_dismissed: String,
    sealed_notice: String,
    alert: String,
}

impl World {
    fn clock_at(&self, at: i64) {
        self.clock.set(at);
    }
}

async fn world(name: &str) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let sealed = member.created("project.create", json!({ "name": "Client A" }));
    let compartment = member.created("compartment.create", json!({ "name": "Clients", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": sealed, "compartment": compartment }));
    let launch_thread = member.created("thread.create", json!({ "project": launch, "title": "Venue planning" }));
    let sealed_thread = member.created("thread.create", json!({ "project": sealed, "title": "Clause review" }));

    // Asks: one answered, one withdrawn, one open, one with a secret answered.
    clock.set(T0 + 1_000);
    let answered = ask(&mut member, &launch_thread, "Pick the release day", choice());
    member.done("ask.answer", json!({ "ask": answered, "part": "day", "value": { "kind": "chosen", "options": ["fri"] }, "note": "Harbor parking confirmed", "through": "web" }));
    clock.set(T0 + 2_000);
    let withdrawn = ask(&mut member, &launch_thread, "Approve the poster budget", choice());
    member.done("ask.withdraw", json!({ "ask": withdrawn, "note": "Budget moved to the next quarter" }));
    clock.set(T0 + 3_000);
    let open = ask(&mut member, &launch_thread, "Name the launch event", json!([{ "id": "name", "kind": "text", "question": "What do we call it?" }]));
    clock.set(T0 + 4_000);
    let secret = ask(&mut member, &launch_thread, "Paste the venue API key", json!([{ "id": "s", "kind": "secret", "name": "VENUE_API_KEY", "what": "The venue's booking API key" }]));
    let given = member.cmd("ask.answer", json!({ "ask": secret, "part": "s", "value": { "kind": "given", "secret": SECRET }, "through": "web" }));
    assert!(given.is_ok(), "the premise: a secret is answered over the member's line: {given:?}");
    clock.set(T0 + 5_000);
    let sealed_ask = ask(&mut member, &sealed_thread, "Sign the clause", choice());

    // Notices: one active, one dismissed (both posted by a thread), one in
    // the sealed project, and one of the hub's own operational alerts.
    clock.set(T0 + 6_000);
    let notice_active = notice(&hub, "n-active", &launch, &launch_thread, "# Venue shortlist ready\n\nThree halls fit the **launch** crowd.").await;
    clock.set(T0 + 7_000);
    let notice_dismissed = notice(&hub, "n-dismissed", &launch, &launch_thread, "Poster drafts are in\nTwo layouts to compare.").await;
    member.done("notice.dismiss", json!({ "notice": notice_dismissed }));
    clock.set(T0 + 8_000);
    let sealed_notice = notice(&hub, "n-sealed", &sealed, &sealed_thread, "Clause redlines are back").await;
    let post = NoticePost { deliverables: Vec::new(), id: None, text: "The node went quiet".into(), key: Some("node-quiet:1".into()), project: None, thread: None, supersedes: Vec::new(), links: Vec::new() };
    let applied = hub.record.apply(Envelope::new("alert-1", Actor::Hub, Command::NoticePost(post))).await.expect("the hub posts its alert");
    let alert = made(&applied);
    World { _scratch: scratch, hub, clock, member, launch, sealed, launch_thread, sealed_thread, answered, withdrawn, open, secret, sealed_ask, notice_active, notice_dismissed, sealed_notice, alert }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_member_reads_every_ask_and_notice_newest_first_but_the_hubs_alerts() {
    let mut w = world("inbox-history-member").await;
    let all = read(&mut w.member, json!({}));
    let listed = ids(&all);
    assert_eq!(
        listed,
        [&w.sealed_notice, &w.notice_dismissed, &w.notice_active, &w.sealed_ask, &w.secret, &w.open, &w.withdrawn, &w.answered].map(String::to_owned),
        "newest first: {all}"
    );
    assert_eq!(all["total"], 8, "{all}");
    assert_eq!(all["has_more"], false, "{all}");
    assert!(!w.alert.is_empty() && !listed.contains(&w.alert), "the hub's own alert is never listed: {all}");

    let answered = entry(&all, &w.answered);
    assert_eq!((answered["kind"].as_str(), answered["status"].as_str()), (Some("ask"), Some("answered")), "{answered}");
    assert_eq!(answered["preview"], "Friday", "the answer in plain words: {answered}");
    assert_eq!(answered["project_name"], "Spring launch", "{answered}");
    assert_eq!(answered["thread_title"], "Venue planning", "{answered}");
    assert_eq!(answered["parts_count"], 1, "{answered}");
    let withdrawn = entry(&all, &w.withdrawn);
    assert_eq!((withdrawn["status"].as_str(), withdrawn["preview"].as_str()), (Some("withdrawn"), Some("Budget moved to the next quarter")), "{withdrawn}");
    assert_eq!(entry(&all, &w.open)["status"], "open");
    let active = entry(&all, &w.notice_active);
    assert_eq!((active["kind"].as_str(), active["status"].as_str(), active["title"].as_str(), active["preview"].as_str()), (Some("notice"), Some("active"), Some("Venue shortlist ready"), Some("Three halls fit the launch crowd.")), "{active}");
    assert_eq!(entry(&all, &w.notice_dismissed)["status"], "dismissed");
    assert_eq!(entry(&all, &w.notice_active)["project"], json!(w.launch), "a notice takes its poster's project");

    // A secret's value is never said, nor found by a search.
    assert!(!all.to_string().contains(SECRET), "a secret's value was said: {all}");
    assert_eq!(entry(&all, &w.secret)["preview"], "Secret saved");
    assert_eq!(read(&mut w.member, json!({ "query": SECRET }))["total"], 0);
    assert_eq!(ids(&read(&mut w.member, json!({ "query": "venue_api_key" }))), [w.secret.clone()], "its name is searched");
}

/// A notice no thread posted (a member's, one of the hub's for the member)
/// that names no project is that of the thread it is about, as the Inbox
/// files it, with that thread's title.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_notice_no_thread_posted_is_its_threads_projects() {
    let mut w = world("inbox-history-about").await;
    w.clock_at(T0 + 9_000);
    let about = |thread: &str, key: Option<&str>, text: &str| NoticePost { deliverables: Vec::new(), id: None, text: text.into(), key: key.map(str::to_owned), project: None, thread: Some(ThreadId::parse(thread).unwrap()), supersedes: Vec::new(), links: Vec::new() };
    let post = about(&w.launch_thread, Some("setting-lost:ask:p1"), "The venue setting was not saved");
    let hubs = made(&w.hub.record.apply(Envelope::new("about-hub", Actor::Hub, Command::NoticePost(post))).await.expect("the hub posts its notice"));
    let done = w.member.done("notice.post", json!({ "text": "Ring the venue back", "thread": w.launch_thread }));
    let members = done["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("no notice: {done}")).to_owned();
    let home_thread = w.member.created("thread.create", json!({ "title": "Errands", "harness": "a-harness" }));
    let post = about(&home_thread, Some("setting-lost:ask:p2"), "The errand setting was not saved");
    let homes = made(&w.hub.record.apply(Envelope::new("about-home", Actor::Hub, Command::NoticePost(post))).await.expect("the hub posts its notice"));

    let all = read(&mut w.member, json!({ "kind": "notices" }));
    for id in [&hubs, &members] {
        let row = entry(&all, id);
        assert_eq!((row["project"].as_str(), row["project_name"].as_str()), (Some(w.launch.as_str()), Some("Spring launch")), "{row}");
        assert_eq!(row["thread_title"], "Venue planning", "{row}");
    }
    assert!(entry(&all, &homes)["project"].is_null(), "about a Home thread: Home's");
    let launch = ids(&read(&mut w.member, json!({ "kind": "notices", "project": w.launch })));
    assert!(launch.contains(&hubs) && launch.contains(&members), "{launch:?}");
    assert_eq!(ids(&read(&mut w.member, json!({ "kind": "notices", "home_only": true }))), [homes]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn filters_search_and_the_cursor_read_as_the_page_asks() {
    let mut w = world("inbox-history-filters").await;
    let asks = ids(&read(&mut w.member, json!({ "kind": "asks" })));
    assert_eq!(asks, [&w.sealed_ask, &w.secret, &w.open, &w.withdrawn, &w.answered].map(String::to_owned));
    let notices = ids(&read(&mut w.member, json!({ "kind": "notices" })));
    assert_eq!(notices, [&w.sealed_notice, &w.notice_dismissed, &w.notice_active].map(String::to_owned));
    let dismissed = ids(&read(&mut w.member, json!({ "status": "dismissed" })));
    assert_eq!(dismissed, [w.notice_dismissed.clone()]);
    let open = ids(&read(&mut w.member, json!({ "status": "open" })));
    assert_eq!(open, [&w.sealed_notice, &w.notice_active, &w.sealed_ask, &w.open].map(String::to_owned), "open asks and active notices");
    assert_eq!(ids(&read(&mut w.member, json!({ "status": "withdrawn" }))), [w.withdrawn.clone()]);
    assert_eq!(ids(&read(&mut w.member, json!({ "kind": "notices", "status": "answered" }))), Vec::<String>::new());

    // By project, and Home's alone.
    let sealed = ids(&read(&mut w.member, json!({ "project": w.sealed })));
    assert_eq!(sealed, [&w.sealed_notice, &w.sealed_ask].map(String::to_owned));
    assert_eq!(read(&mut w.member, json!({ "home_only": true }))["total"], 0);
    assert!(refused(&mut w.member, json!({ "home_only": true, "project": w.launch })).contains("not both"));

    // Words, case aside, every one held, across title, answer and names.
    assert_eq!(ids(&read(&mut w.member, json!({ "query": "FRIDAY release" }))), [w.answered.clone()]);
    assert_eq!(ids(&read(&mut w.member, json!({ "query": "shortlist halls" }))), [w.notice_active.clone()]);
    assert_eq!(ids(&read(&mut w.member, json!({ "query": "client a clause", "kind": "asks" }))), [w.sealed_ask.clone()]);
    assert_eq!(ids(&read(&mut w.member, json!({ "query": "harbor parking" }))), [w.answered.clone()], "an answer's note is searched");

    // Time: inclusive bounds on when each last moved.
    let window = ids(&read(&mut w.member, json!({ "since": T0 + 3_000, "until": T0 + 6_000 })));
    assert_eq!(window, [&w.notice_active, &w.sealed_ask, &w.secret, &w.open].map(String::to_owned), "each by when it last moved: answered at 1s, withdrawn at 2s");
    assert!(refused(&mut w.member, json!({ "since": T0 + 9_000, "until": T0 })).contains("after"));

    // Paged by the cursor, nothing twice and nothing missed.
    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut args = json!({ "limit": 3 });
        if let Some(c) = &cursor {
            args["cursor"] = json!(c);
        }
        let page = read(&mut w.member, args);
        assert_eq!(page["total"], 8, "{page}");
        seen.extend(ids(&page));
        match page["next_cursor"].as_str() {
            Some(next) => {
                assert_eq!(page["has_more"], true);
                cursor = Some(next.to_owned());
            }
            None => break,
        }
    }
    assert_eq!(seen, ids(&read(&mut w.member, json!({}))), "the pages read the whole list once");
    assert!(refused(&mut w.member, json!({ "cursor": "not-a-cursor" })).contains("cursor"));
}

/// The read as the hub answers it for `actor`, past the tool lists: a
/// thread's sight is the handler's to hold (`inbox_history` is a lazy tool
/// of the member's own threads, the Home and owner tiers).
async fn read_as(hub: &Hub, actor: &Actor, args: Value) -> Result<Value, String> {
    let with = pill_hub::registry::ReadWith { now: T0 + 60_000, transcripts: Some(&hub.transcripts), past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    pill_hub::board::read(&hub.record, &with, actor, "inbox.history", args).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_reads_nothing_across_a_sealed_wall() {
    let w = world("inbox-history-sealed").await;
    let open_side = Actor::Thread { thread: ThreadId::parse(&w.launch_thread).unwrap() };
    let seen = ids(&read_as(&w.hub, &open_side, json!({})).await.expect("the open side reads"));
    for held in [&w.sealed_ask, &w.sealed_notice] {
        assert!(!seen.contains(held), "{held} is the sealed compartment's: {seen:?}");
    }
    for listed in [&w.answered, &w.notice_active] {
        assert!(seen.contains(listed), "{listed}: {seen:?}");
    }
    let refused = read_as(&w.hub, &open_side, json!({ "project": w.sealed })).await.expect_err("a sealed project is refused");
    assert!(refused.contains("no such thing"), "{refused}");

    let sealed_side = Actor::Thread { thread: ThreadId::parse(&w.sealed_thread).unwrap() };
    let inside = ids(&read_as(&w.hub, &sealed_side, json!({})).await.expect("the sealed side reads"));
    assert!(inside.contains(&w.sealed_ask) && inside.contains(&w.sealed_notice), "{inside:?}");
    for held in [&w.answered, &w.withdrawn, &w.open, &w.notice_active, &w.notice_dismissed] {
        assert!(!inside.contains(held), "{held} is across the wall: {inside:?}");
    }
}

// ------------------------------------------------------------------ the Inbox's parity

/// The record's own file, for a row only the hub's work makes (a thread a
/// channel opened, a contact's conversation, an access request a thread's
/// turn raised): written as the record keeps it.
fn raw(hub: &Hub) -> rusqlite::Connection {
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
    raw
}

async fn change_thread(hub: &Hub, thread: &str, change: impl FnOnce(&mut pill_proto::Thread) + Send + 'static) {
    let key = thread.to_owned();
    let mut row = hub.record.read(move |store| store.find::<pill_proto::Thread>(&key)).await.unwrap().expect("the thread's row");
    change(&mut row);
    raw(hub).execute("UPDATE r_thread SET body = ?2 WHERE id = ?1", rusqlite::params![thread, serde_json::to_string(&row).unwrap()]).unwrap();
}

/// An integration access request a thread raised, open or answered.
fn access_request(hub: &Hub, id: &str, thread: &str, project: &str, at: i64, answered: Option<&str>) {
    let mut row = json!({
        "id": id, "thread": thread, "place": { "kind": "project", "project": project }, "integration_id": "github",
        "all_profiles": false, "requested_tier": "read_only", "asked_tier": "standard", "reason": "Open a pull request with the fix",
        "blocking": false, "state": "open", "created_at": at, "rev": 1, "created_rev": 1,
    });
    if let Some(decision) = answered {
        row["state"] = json!("answered");
        row["decision"] = json!(decision);
        row["answered_at"] = json!(at + 500);
    }
    let parsed: pill_proto::IntegrationAccessRequestRow = serde_json::from_value(row.clone()).expect("an access request row");
    let state = if answered.is_some() { "answered" } else { "open" };
    raw(hub)
        .execute(
            "INSERT OR REPLACE INTO r_integration_access_request (id, rev, created_rev, gone, body, thread, integration_id, state) VALUES (?1, 1, 1, 0, ?2, ?3, 'github', ?4)",
            rusqlite::params![id, serde_json::to_string(&parsed).unwrap(), thread, state],
        )
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn eligibility_is_the_inboxs_own_and_access_requests_are_asks() {
    let mut w = world("inbox-history-parity").await;
    let hub = &w.hub;
    // A worker's ask raised to the open project's Hive: the Hive's to answer, never the member's Inbox.
    let worker = w.member.created("thread.create", json!({ "project": w.launch, "title": "Worker" }));
    let hives = ask(&mut w.member, &worker, "Which venue should I hold?", choice());
    // Raised to the Hive (`for_hive`), as a worker's ask under a Hive thread is: written as the record keeps it.
    let key = hives.clone();
    let mut row = hub.record.read(move |store| store.find::<pill_proto::Ask>(&key)).await.unwrap().expect("the ask's row");
    row.for_hive = Some(ThreadId::parse(&w.launch_thread).unwrap());
    raw(hub).execute("UPDATE r_ask SET body = ?2 WHERE id = ?1", rusqlite::params![hives, serde_json::to_string(&row).unwrap()]).unwrap();
    let key = hives.clone();
    let kept = hub.record.read(move |store| store.find::<pill_proto::Ask>(&key)).await.unwrap().expect("the ask's row");
    assert!(kept.for_hive.is_some(), "the premise: asked of the Hive");
    // A thread a channel opened: its asks are never listed.
    let chat = w.member.created("thread.create", json!({ "project": w.launch, "title": "Texts with Dana" }));
    let texted = ask(&mut w.member, &chat, "Reply to Dana about the venue", choice());
    let contact: pill_proto::ContactId = "ctc_01ARZ3NDEKTSV4RRFFQ69G5F01".parse().unwrap();
    change_thread(hub, &chat, move |row| row.origin = pill_proto::ThreadOrigin::Channel { channel: "WhatsApp".into(), contact }).await;
    // One of the hub's own notices for the member (a standing approval used): listed, unlike its alerts.
    let post = NoticePost { deliverables: Vec::new(), id: None, text: "A standing approval was used: Order posters".into(), key: Some("rule-use:rul_01ARZ3NDEKTSV4RRFFQ69G5F01:1".into()), project: None, thread: None, supersedes: Vec::new(), links: Vec::new() };
    let for_member = made(&hub.record.apply(Envelope::new("for-member-1", Actor::Hub, Command::NoticePost(post))).await.expect("the hub posts it"));
    // A private part: what was handed over is never in the record, and the answer says only that it was given.
    let private = ask(&mut w.member, &w.launch_thread, "Share the venue's door code", json!([{ "id": "p", "kind": "private", "what": "The loading dock's door code" }]));
    let given = w.member.cmd("ask.answer", json!({ "ask": private, "part": "p", "value": { "kind": "given" }, "through": "web" }));
    assert!(given.is_ok(), "the premise: a private part is answered: {given:?}");
    // Two access requests by the worker: one open, one allowed once.
    access_request(hub, "irq_01ARZ3NDEKTSV4RRFFQ69G5F01", &worker, &w.launch, T0 + 9_000, None);
    access_request(hub, "irq_01ARZ3NDEKTSV4RRFFQ69G5F02", &worker, &w.launch, T0 + 9_100, Some("allow_once"));

    let all = read(&mut w.member, json!({ "limit": 100 }));
    let listed = ids(&all);
    assert!(!listed.contains(&hives), "an ask the Hive answers is not the Inbox's: {listed:?}");
    assert!(!listed.contains(&texted), "an ask from a channel's thread is not the Inbox's: {listed:?}");
    assert!(listed.contains(&for_member), "the hub's notice for the member is the Inbox's: {listed:?}");
    assert!(!listed.contains(&w.alert), "its operational alert never is");
    let open = entry(&all, "irq_01ARZ3NDEKTSV4RRFFQ69G5F01");
    assert_eq!((open["kind"].as_str(), open["status"].as_str(), open["integration"].as_str()), (Some("access_request"), Some("open"), Some("github")), "{open}");
    let answered = entry(&all, "irq_01ARZ3NDEKTSV4RRFFQ69G5F02");
    assert_eq!((answered["status"].as_str(), answered["preview"].as_str()), (Some("answered"), Some("Allowed once: Open a pull request with the fix")), "{answered}");
    let asks = ids(&read(&mut w.member, json!({ "kind": "asks", "limit": 100 })));
    assert!(asks.contains(&"irq_01ARZ3NDEKTSV4RRFFQ69G5F02".to_owned()), "requests are asks: {asks:?}");
    assert!(!ids(&read(&mut w.member, json!({ "kind": "notices", "limit": 100 }))).iter().any(|id| id.starts_with("irq_")));
    assert_eq!(ids(&read(&mut w.member, json!({ "query": "allowed once", "status": "answered" }))), ["irq_01ARZ3NDEKTSV4RRFFQ69G5F02".to_owned()]);
    // The private part: said as given; what it asks for is searched, never anything handed over.
    assert_eq!(entry(&all, &private)["preview"], "Given");
    assert_eq!(ids(&read(&mut w.member, json!({ "query": "loading dock" }))), std::slice::from_ref(&private));

    // A thread reads a request only where it sees its thread and place: never across the sealed wall.
    let inside = ids(&read_as(hub, &Actor::Thread { thread: ThreadId::parse(&w.sealed_thread).unwrap() }, json!({ "kind": "asks", "limit": 100 })).await.unwrap());
    assert!(!inside.iter().any(|id| id.starts_with("irq_")), "{inside:?}");
    let open_side = ids(&read_as(hub, &Actor::Thread { thread: ThreadId::parse(&worker).unwrap() }, json!({ "kind": "asks", "limit": 100 })).await.unwrap());
    assert!(open_side.contains(&"irq_01ARZ3NDEKTSV4RRFFQ69G5F01".to_owned()), "its own: {open_side:?}");

    // A contact's conversation reads no Inbox at all.
    let dana = w.member.created("thread.create", json!({ "project": w.launch, "title": "Dana" }));
    let contact: pill_proto::ContactId = "ctc_01ARZ3NDEKTSV4RRFFQ69G5F02".parse().unwrap();
    change_thread(hub, &dana, move |row| {
        row.assistant = Some(pill_proto::AssistantSession {
            session_context: pill_proto::SessionContext::MessageAssistant,
            contact_id: contact,
            contact_name: "Dana".into(),
            contact_tier: pill_proto::Tier::ReadOnly,
            line: "WhatsApp".into(),
            agent: false,
            stored: false,
            reads: false,
        })
    })
    .await;
    let refused = read_as(hub, &Actor::Thread { thread: ThreadId::parse(&dana).unwrap() }, json!({})).await.expect_err("a contact's conversation is refused");
    assert!(refused.contains("contact"), "{refused}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pages_delivered_files_are_named_past_one_batch_of_pins() {
    let mut w = world("inbox-history-pins").await;
    let stores = pill_hub::attachments::Stores::under(&w.hub.config.data);
    // 60 notices (past one batch of 50 pins): the oldest and the newest each deliver a file.
    let mut posted = Vec::new();
    for n in 0..60 {
        w.clock_at(T0 + 20_000 + n * 10);
        posted.push(notice(&w.hub, &format!("n-many-{n}"), &w.launch, &w.launch_thread, &format!("Report {n} is in")).await);
    }
    for (notice, name) in [(&posted[0], "Oldest report.txt"), (&posted[59], "Newest report.txt")] {
        let kept = pill_hub::attachments::keep_upload(&stores, name.as_bytes(), Some(name), Some("text/plain"), T0).unwrap();
        let made = w.member.done("deliverable.register", json!({ "project": w.launch, "name": name, "media_type": "text/plain", "source": { "kind": "artifact", "attachment": kept.id } }));
        let deliverable = made["output"]["deliverable"]["deliverable"].as_str().unwrap_or_else(|| panic!("not registered: {made}")).to_owned();
        let pinned = w.member.cmd("deliverable.pin", json!({ "notice": notice, "deliverables": [{ "deliverable": deliverable }] }));
        assert!(pinned.is_ok(), "the premise: the file is pinned on its notice: {pinned:?}");
    }
    let page = read(&mut w.member, json!({ "kind": "notices", "limit": 100 }));
    assert!(page["entries"].as_array().unwrap().len() > pill_proto::PINS_READ_MOST, "the premise: more notices than one batch reads");
    assert_eq!(entry(&page, &posted[59])["deliverable_name"], "Newest report.txt", "the first batch");
    assert_eq!(entry(&page, &posted[0])["deliverable_name"], "Oldest report.txt", "the second batch");
    assert!(entry(&page, &posted[30]).get("deliverable_name").is_none(), "a notice that delivers nothing names nothing");
}
