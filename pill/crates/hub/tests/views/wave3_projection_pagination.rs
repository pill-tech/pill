//! Hill-Climb Wave 3: an agent's list reads are `brief` by default, only
//! the `fields` it names, held under 4 KB (`projection::AGENT_READ_BYTE_CAP`)
//! with a cursor that skips and repeats nothing; `view: "full"` keeps whole
//! entries, still paged; the member's reads stay as they were. What agents'
//! calls answered is counted by tool (`hub.status`, the socket's
//! `tool_stats`).
//!
//! Run with `cargo test -p pill-hub --test views wave3_projection_pagination::`.

use crate::common;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::projection::AGENT_READ_BYTE_CAP;
use pill_hub::registry::ReadWith;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::transcript::EntryBody;
use pill_proto::wire::EntryFrame;
use pill_proto::{Actor, Envelope, MemberId, NodeId, ThreadId};
use serde_json::{json, Value};

struct Started {
    _scratch: Scratch,
    hub: Hub,
    member: Client,
    owner: MemberId,
    t0: i64,
}

async fn start(name: &str) -> Started {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    Started { _scratch: scratch, hub, member, owner, t0 }
}

fn with(hub: &Hub, now: i64) -> ReadWith<'_> {
    ReadWith { now, transcripts: Some(&hub.transcripts), past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid }
}

async fn read(hub: &Hub, now: i64, actor: &Actor, name: &str, args: Value) -> Value {
    Box::pin(pill_hub::board::read(&hub.record, &with(hub, now), actor, name, args.clone())).await.unwrap_or_else(|why| panic!("{name} {args}: {why}"))
}

async fn refused(hub: &Hub, now: i64, actor: &Actor, name: &str, args: Value) -> String {
    Box::pin(pill_hub::board::read(&hub.record, &with(hub, now), actor, name, args.clone())).await.expect_err(&format!("{name} {args} was read"))
}

/// What a tool answers: compact JSON.
fn bytes(answer: &Value) -> usize {
    answer.to_string().len()
}

fn assert_capped(answer: &Value, what: &str) {
    assert!(bytes(answer) <= AGENT_READ_BYTE_CAP, "{what}: {} B over the cap: {answer}", bytes(answer));
}

/// A thread's message on its project's board; its seq.
async fn post(hub: &Hub, id: &str, thread: &ThreadId, args: Value, reply: bool) -> u64 {
    let args: pill_proto::BoardPostArgs = serde_json::from_value(args).unwrap();
    let command = if reply { pill_proto::Command::BoardReply(args) } else { pill_proto::Command::BoardPost(args) };
    let applied = hub.record.apply(Envelope::new(id, Actor::Thread { thread: thread.clone() }, command)).await.unwrap_or_else(|why| panic!("{id}: {why:?}"));
    serde_json::to_value(&applied).unwrap()["output"]["board"]["seq"].as_u64().unwrap()
}

fn choice(id: &str) -> Value {
    json!({ "id": id, "kind": "choice", "question": "Which one?", "required": true, "options": [
        { "id": "a", "label": "First", "consequence": "The first." },
        { "id": "b", "label": "Second", "consequence": "The second." }
    ] })
}

/// A thread of the socket's, by its token.
fn as_thread(hub: &Hub, thread: &str, now: i64) -> Client {
    let id = ThreadId::parse(thread).unwrap();
    let token = hub.tokens.for_thread(&id, now).unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "thread", "token": token }));
    wait("the thread's token to be good", Duration::from_secs(10), || (client.ask(json!({ "do": "read", "name": "threads.index", "args": {} }))["ok"] == true).then_some(()));
    client
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn record_rows_pages_brief_rows_with_open_asks_by_default() {
    let Started { _scratch, hub, mut member, owner, t0 } = start("w3-rows").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = member.created("thread.create", json!({ "title": "Worker", "project": project }));
    let me = Actor::Thread { thread: ThreadId::parse(&worker).unwrap() };
    let owner_actor = Actor::Member { member: owner.clone() };
    let now = t0 + 60_000;
    // 30 asks with long titles, a third withdrawn.
    let mut asks = Vec::new();
    for n in 0..30 {
        let raised = member.done("ask.raise", json!({ "thread": worker, "title": format!("Ask {n}: {}", "a long question ".repeat(20)), "blocking": false, "parts": [choice("p1")] }));
        asks.push(raised["output"]["ask"]["id"].as_str().unwrap().to_owned());
    }
    for ask in asks.iter().step_by(3) {
        member.done("ask.withdraw", json!({ "ask": ask }));
    }
    let open = asks.len() - asks.iter().step_by(3).count();

    // A thread's asks: the open ones, brief, under the cap, paged.
    let first = read(&hub, now, &me, "record.rows", json!({ "collection": "asks" })).await;
    assert_capped(&first, "asks");
    assert_eq!((first["state_filter"].clone(), first["view"].clone(), first["total"].clone()), (json!("open"), json!("brief"), json!(open)), "{first}");
    for row in first["rows"].as_array().unwrap() {
        assert_eq!(row["state"], "open", "{row}");
        assert_eq!(row["title_truncated"], true, "{row}");
        assert!(row["title"].as_str().unwrap().chars().count() <= 163, "{row}");
        assert!(row.get("parts").is_some_and(Value::is_number) && row.get("brief").is_none(), "{row}");
        assert_eq!(row["kind"], "choice", "{row}");
    }
    let mut seen = Vec::new();
    let mut args = json!({ "collection": "asks" });
    loop {
        let page = read(&hub, now, &me, "record.rows", args.clone()).await;
        assert_capped(&page, "an asks page");
        seen.extend(page["rows"].as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap().to_owned()));
        match page["next_cursor"].as_str() {
            Some(next) => {
                assert!(page["note"].as_str().unwrap().contains(next), "{page}");
                args["cursor"] = json!(next);
            }
            None => break,
        }
    }
    let unique: BTreeSet<&String> = seen.iter().collect();
    assert_eq!((seen.len(), unique.len()), (open, open), "every open ask once");
    assert!(first["next_cursor"].as_str().unwrap().starts_with("rev:"), "a keyset cursor: {first}");

    // Rows that change between pages move no other: one ask seen on the
    // first page and one not yet seen are withdrawn before the second.
    let page_one = read(&hub, now, &me, "record.rows", json!({ "collection": "asks", "limit": 5 })).await;
    let shown: Vec<String> = page_one["rows"].as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap().to_owned()).collect();
    let open_now: Vec<String> = asks.iter().enumerate().filter(|(n, _)| n % 3 != 0).map(|(_, id)| id.clone()).collect();
    let unseen_gone = open_now.iter().find(|id| !shown.contains(id)).unwrap().clone();
    member.done("ask.withdraw", json!({ "ask": shown[0] }));
    member.done("ask.withdraw", json!({ "ask": unseen_gone }));
    let mut rest: Vec<String> = Vec::new();
    let mut args = json!({ "collection": "asks", "limit": 5, "cursor": page_one["next_cursor"] });
    loop {
        let page = read(&hub, now, &me, "record.rows", args.clone()).await;
        rest.extend(page["rows"].as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap().to_owned()));
        match page["next_cursor"].as_str() {
            Some(next) => args["cursor"] = json!(next),
            None => break,
        }
    }
    let expected: BTreeSet<String> = open_now.iter().filter(|id| !shown.contains(id) && **id != unseen_gone).cloned().collect();
    let got: BTreeSet<String> = rest.iter().cloned().collect();
    assert_eq!(rest.len(), got.len(), "no row twice: {rest:?}");
    assert_eq!(got, expected, "every unseen open ask, none skipped");
    // An offset cursor is still taken.
    let by_offset = read(&hub, now, &me, "record.rows", json!({ "collection": "asks", "state": "all", "cursor": "offset:28", "limit": 1000 })).await;
    assert_eq!(by_offset["rows"].as_array().unwrap().len(), 2, "{by_offset}");

    // `all`, and a state named, as asked.
    let every = read(&hub, now, &me, "record.rows", json!({ "collection": "asks", "state": "all", "limit": 1000 })).await;
    assert_eq!(every["total"], 30, "{every}");
    assert!(every.get("state_filter").is_none(), "{every}");
    let gone = read(&hub, now, &me, "record.rows", json!({ "collection": "asks", "state": "Withdrawn" })).await;
    // Ten withdrawn at the start, two more by the keyset check above.
    assert_eq!(gone["total"], 12, "{gone}");
    // Fields from whole rows; a malformed cursor is refused cleanly.
    let picked = read(&hub, now, &me, "record.rows", json!({ "collection": "asks", "fields": ["id", "raised"] })).await;
    assert_eq!(picked["view"], "full");
    for row in picked["rows"].as_array().unwrap() {
        assert!(row["raised"]["at"].is_number() && row.as_object().unwrap().len() == 2, "{row}");
    }
    // MCP Surface follow-up: `fields` are held to a row's keys. None a key:
    // refused, naming the collection's keys, an empty page, one row by its
    // id and the member's reading alike; some: said, the page still under
    // the cap; a key of the other view only: said to want it.
    let why = refused(&hub, now, &me, "record.rows", json!({ "collection": "asks", "fields": ["headline", "reply_text"] })).await;
    assert!(why.contains("`headline`, `reply_text` are no key of a row of `asks`") && why.contains("`raised`"), "{why}");
    let why = refused(&hub, now, &me, "record.rows", json!({ "collection": "asks", "state": "no-such-state", "fields": ["headline"] })).await;
    assert!(why.contains("`headline` is no key"), "an empty page is checked too: {why}");
    let why = refused(&hub, now, &me, "record.rows", json!({ "collection": "asks", "id": asks[0], "fields": ["headline"] })).await;
    assert!(why.contains("`headline` is no key"), "{why}");
    let why = refused(&hub, now, &owner_actor, "record.rows", json!({ "collection": "asks", "fields": ["headline"] })).await;
    assert!(why.contains("`headline` is no key"), "{why}");
    let partly = read(&hub, now, &me, "record.rows", json!({ "collection": "asks", "limit": 5, "fields": ["id", "headline"] })).await;
    assert_eq!(partly["unknown_fields"], json!(["headline"]), "{partly}");
    assert!(partly["note"].as_str().unwrap().starts_with("`headline` is no key") && partly["note"].as_str().unwrap().contains("pass cursor="), "{partly}");
    assert!(partly["rows"].as_array().unwrap().iter().all(|row| row.as_object().unwrap().keys().map(String::as_str).eq(["id"])), "{partly}");
    assert_capped(&partly, "a rows page with a fields note");
    let cut = read(&hub, now, &me, "record.rows", json!({ "collection": "asks", "fields": ["id", "title_truncated"] })).await;
    assert!(cut["note"].as_str().unwrap().starts_with("`title_truncated` is in a brief entry only: ask `view: \"brief\"`"), "{cut}");
    assert!(cut.get("unknown_fields").is_none(), "{cut}");
    let whole = read(&hub, now, &me, "record.rows", json!({ "collection": "asks", "view": "brief", "fields": ["id", "raised"] })).await;
    assert!(whole["note"].as_str().unwrap().starts_with("`raised` is in a full entry only: ask `view: \"full\"`"), "{whole}");
    assert!(refused(&hub, now, &me, "record.rows", json!({ "collection": "asks", "cursor": "page-two" })).await.contains("offset:<N>"));
    assert!(refused(&hub, now, &me, "record.rows", json!({ "collection": "asks", "cursor": "rev:x:y" })).await.contains("rev:<rev>:<id>"));
    // `full` rows are whole and still paged under the cap.
    let full = read(&hub, now, &me, "record.rows", json!({ "collection": "asks", "view": "full" })).await;
    assert_capped(&full, "full asks");
    assert!(full["rows"][0]["parts"].is_array(), "{full}");
    assert_eq!(full["truncated"], true, "{full}");
    // One by its id: whole, whatever its state.
    let withdrawn = read(&hub, now, &me, "record.rows", json!({ "collection": "asks", "id": asks[0] })).await;
    assert_eq!((withdrawn["total"].clone(), withdrawn["rows"][0]["state"].clone()), (json!(1), json!("withdrawn")), "{withdrawn}");
    assert!(withdrawn["rows"][0]["parts"].is_array());

    // The member's: every ask, whole, as before.
    let theirs = read(&hub, now, &owner_actor, "record.rows", json!({ "collection": "asks" })).await;
    assert_eq!(theirs["rows"].as_array().unwrap().len(), 30, "{theirs}");
    assert!(theirs.get("view").is_none() && theirs.get("state_filter").is_none() && theirs.get("next_cursor").is_none());
    assert!(theirs["rows"][0]["parts"].is_array());
    // The keys `fields` is held to are a row's own: every key a whole row
    // holds is one of them.
    for (collection, rows) in [
        (pill_proto::reads::RowCollection::Asks, theirs.clone()),
        (pill_proto::reads::RowCollection::Threads, read(&hub, now, &owner_actor, "record.rows", json!({ "collection": "threads" })).await),
        (pill_proto::reads::RowCollection::Projects, read(&hub, now, &owner_actor, "record.rows", json!({ "collection": "projects" })).await),
        (pill_proto::reads::RowCollection::Workspace, read(&hub, now, &owner_actor, "record.rows", json!({ "collection": "workspace" })).await),
    ] {
        let (keys, _) = collection.row_keys();
        let rows = rows["rows"].as_array().unwrap().clone();
        assert!(!rows.is_empty(), "{collection:?}");
        for row in rows {
            for key in row.as_object().unwrap().keys() {
                assert!(keys.contains(key), "{collection:?}: `{key}` is not among {keys:?}");
            }
        }
    }
    let brief = read(&hub, now, &owner_actor, "record.rows", json!({ "collection": "asks", "view": "brief" })).await;
    assert_capped(&brief, "the member's brief asks");
    // TP-2: a thread reads the workspace's own row, told only what its work
    // is run by: never its tokens, routing or connection.
    let workspace = read(&hub, now, &me, "record.rows", json!({ "collection": "workspace" })).await;
    assert_eq!(workspace["total"], json!(1), "{workspace}");
    let row = workspace["rows"][0].as_object().unwrap_or_else(|| panic!("{workspace}"));
    for hidden in ["enrollments", "pairing_requests", "routing", "connection", "sandbox_providers", "assistant", "hub_move", "pill_router"] {
        assert!(!row.contains_key(hidden), "`{hidden}` is told a thread: {workspace}");
    }
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn board_read_pages_long_messages_with_no_gap_and_no_repeat() {
    let Started { _scratch, hub, mut member, owner, t0 } = start("w3-board").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "title": "Worker", "project": project }))).unwrap();
    let me = Actor::Thread { thread: worker.clone() };
    let owner_actor = Actor::Member { member: owner.clone() };
    let now = t0 + 60_000;
    let long = "A long status report line. ".repeat(40);
    let root = post(&hub, "root", &worker, json!({ "channel": "dev/hub", "body": format!("Root: {long}"), "data": { "blob": "z".repeat(600) } }), false).await;
    let mut replies = Vec::new();
    for n in 0..40 {
        replies.push(post(&hub, &format!("r{n}"), &worker, json!({ "thread": root, "body": format!("Reply {n}: {long}") }), true).await);
    }

    // One thread too large to give whole: brief, capped, read on `after`.
    let opened = read(&hub, now, &me, "board.read", json!({ "thread": root })).await;
    assert_capped(&opened, "a thread");
    assert_eq!((opened["view"].clone(), opened["more"].clone()), (json!("brief"), json!(true)), "{opened}");
    assert_eq!(opened["root"]["body_truncated"], true, "{opened}");
    assert!(opened["root"].get("data").is_none() && opened["root"]["data_bytes"].as_u64().unwrap() > 256, "{opened}");
    let mut seen: Vec<u64> = Vec::new();
    let mut args = json!({ "thread": root });
    for _ in 0..60 {
        let page = read(&hub, now, &me, "board.read", args.clone()).await;
        assert_capped(&page, "a thread page");
        let seqs: Vec<u64> = page["posts"].as_array().unwrap().iter().map(|p| p["seq"].as_u64().unwrap()).collect();
        if seqs.is_empty() {
            break;
        }
        seen.extend(&seqs);
        if page["more"] != true {
            break;
        }
        assert_eq!(page["cursor"], json!(seqs.last().unwrap()), "{page}");
        args["after"] = page["cursor"].clone();
    }
    assert_eq!(seen, replies, "every reply once, in order");

    // `full` keeps whole bodies, still paged under the cap (one at least).
    let full = read(&hub, now, &me, "board.read", json!({ "thread": root, "view": "full" })).await;
    assert_eq!(full["view"], "full");
    assert!(full["posts"][0]["body"].as_str().unwrap().len() > 1_000, "{full}");
    assert!(!full["posts"].as_array().unwrap().is_empty() && full["more"] == true, "{full}");
    // Fields pick from whole messages.
    let picked = read(&hub, now, &me, "board.read", json!({ "thread": root, "fields": ["seq", "at"] })).await;
    for post in picked["posts"].as_array().unwrap() {
        assert_eq!(post.as_object().unwrap().len(), 2, "{post}");
    }
    assert!(picked.get("unknown_fields").is_none() && picked["note"].as_str().is_none_or(|note| !note.contains("no key")), "{picked}");
    // MCP Surface follow-up: `fields` are held to a message's keys. None a
    // key: refused, an empty page too; some: said, the page under the cap;
    // a brief message's own in a full read: said to want `view: "brief"`.
    let why = refused(&hub, now, &me, "board.read", json!({ "thread": root, "fields": ["text", "author"] })).await;
    assert!(why.contains("`text`, `author` are no key of a board message") && why.contains("`body`") && why.contains("`root` and `last`"), "{why}");
    let last = *replies.last().unwrap();
    let why = refused(&hub, now, &me, "board.read", json!({ "thread": root, "after": last, "fields": ["text"] })).await;
    assert!(why.contains("`text` is no key"), "an empty page is checked too: {why}");
    let partly = read(&hub, now, &me, "board.read", json!({ "thread": root, "fields": ["seq", "body", "text", "project"] })).await;
    assert_eq!(partly["unknown_fields"], json!(["text", "project"]), "a key a thread's read never gives is none: {partly}");
    let note = partly["note"].as_str().unwrap();
    assert!(note.starts_with("`text`, `project` are no key") && note.contains("pass after="), "{partly}");
    assert_capped(&partly, "a board page with a fields note");
    let cut = read(&hub, now, &me, "board.read", json!({ "thread": root, "view": "full", "fields": ["seq", "body_truncated"] })).await;
    assert!(cut["note"].as_str().unwrap().starts_with("`body_truncated` is in a brief entry only: ask `view: \"brief\"`"), "{cut}");
    let brief = read(&hub, now, &me, "board.read", json!({ "thread": root, "view": "brief", "fields": ["seq", "by"] })).await;
    assert!(brief["note"].as_str().unwrap().starts_with("`by` is in a full entry only"), "{brief}");
    // A thread's read says its channel once, at the top: `channel` is no
    // message's key there, and is said so; the firehose, whose messages
    // each say their channel, keeps it.
    let why = refused(&hub, now, &me, "board.read", json!({ "thread": root, "fields": ["channel"] })).await;
    assert!(why.contains("`channel` is no key of a board message") && why.contains("its channel once, at the top (`channel`)"), "{why}");
    let partly_channel = read(&hub, now, &me, "board.read", json!({ "thread": root, "fields": ["seq", "channel"] })).await;
    assert_eq!(partly_channel["unknown_fields"], json!(["channel"]), "{partly_channel}");
    assert!(partly_channel["channel"].is_object(), "said once, at the top: {partly_channel}");
    let firehose = read(&hub, now, &me, "board.read", json!({ "all": true, "fields": ["seq", "channel"] })).await;
    assert!(firehose.get("unknown_fields").is_none(), "{firehose}");
    assert!(firehose["posts"].as_array().unwrap().iter().all(|post| post["channel"].is_string()), "{firehose}");
    // `fields` no message could hold are refused at once, never after the
    // wait asked for.
    let started = std::time::Instant::now();
    let why = refused(&hub, now, &me, "board.read", json!({ "thread": root, "after": last, "wait": 300, "fields": ["headline"] })).await;
    assert!(why.contains("`headline` is no key") && started.elapsed() < Duration::from_secs(20), "{why} after {:?}", started.elapsed());

    // The firehose read on `after` 0: oldest first, every message once.
    let mut seen: Vec<u64> = Vec::new();
    let mut args = json!({ "all": true, "after": 0, "limit": 100 });
    for _ in 0..60 {
        let page = read(&hub, now, &me, "board.read", args.clone()).await;
        assert_capped(&page, "a firehose page");
        let seqs: Vec<u64> = page["posts"].as_array().unwrap().iter().map(|p| p["seq"].as_u64().unwrap()).collect();
        seen.extend(&seqs);
        if page["more"] != true || seqs.is_empty() {
            break;
        }
        args["after"] = page["cursor"].clone();
    }
    let mut all = vec![root];
    all.extend(&replies);
    assert_eq!(seen, all, "every message once, in seq order");
    // The newest of the firehose read back with `before`.
    let mut back: Vec<u64> = Vec::new();
    let mut args = json!({ "all": true });
    for _ in 0..60 {
        let page = read(&hub, now, &me, "board.read", args.clone()).await;
        assert_capped(&page, "a firehose page read back");
        let mut seqs: Vec<u64> = page["posts"].as_array().unwrap().iter().map(|p| p["seq"].as_u64().unwrap()).collect();
        seqs.reverse();
        back.extend(seqs);
        match page["next_before"].as_u64() {
            Some(before) => args["before"] = json!(before),
            None => break,
        }
    }
    all.reverse();
    assert_eq!(back, all, "read back, every message once, newest first");

    // `fields` that leave out `seq` still read on exactly: forward by the
    // page's `cursor`, back by `next_before`.
    let mut count = 0;
    let mut args = json!({ "thread": root, "fields": ["body"] });
    let mut last_cursor = 0;
    for _ in 0..60 {
        let page = read(&hub, now, &me, "board.read", args.clone()).await;
        assert_capped(&page, "a thread page by its fields");
        let posts = page["posts"].as_array().unwrap();
        assert!(posts.iter().all(|p| p.get("seq").is_none()), "{page}");
        count += posts.len();
        if page["more"] != true {
            break;
        }
        let cursor = page["cursor"].as_u64().unwrap();
        assert!(cursor > last_cursor, "the cursor moves on: {page}");
        last_cursor = cursor;
        args["after"] = json!(cursor);
    }
    assert_eq!(count, 40, "every reply once, by fields alone");
    let mut count = 0;
    let mut args = json!({ "all": true, "fields": ["at"] });
    let mut last_before = u64::MAX;
    for _ in 0..60 {
        let page = read(&hub, now, &me, "board.read", args.clone()).await;
        count += page["posts"].as_array().unwrap().len();
        match page["next_before"].as_u64() {
            Some(before) => {
                assert!(before < last_before, "read back moves on: {page}");
                last_before = before;
                args["before"] = json!(before);
            }
            None => break,
        }
    }
    assert_eq!(count, 41, "every message once, read back by fields alone");
    // One thread read back from below its newest reply, under the cap.
    let mut back: Vec<u64> = Vec::new();
    let mut args = json!({ "thread": root, "before": replies.last().unwrap() + 1 });
    for _ in 0..60 {
        let page = read(&hub, now, &me, "board.read", args.clone()).await;
        assert_capped(&page, "a thread read back");
        let mut seqs: Vec<u64> = page["posts"].as_array().unwrap().iter().map(|p| p["seq"].as_u64().unwrap()).collect();
        seqs.reverse();
        back.extend(seqs);
        match page["next_before"].as_u64() {
            Some(before) => args["before"] = json!(before),
            None => break,
        }
    }
    let mut newest_first = replies.clone();
    newest_first.reverse();
    assert_eq!(back, newest_first, "every reply once, read back");
    // A channel read on `after` a seq: its threads in the order they moved,
    // read on from the message that brought the last one kept.
    let mut roots = Vec::new();
    for n in 0..30 {
        roots.push(post(&hub, &format!("c{n}"), &worker, json!({ "channel": "dev/many", "body": format!("Thread {n}: {long}") }), false).await);
    }
    let mut moved: Vec<u64> = Vec::new();
    let mut args = json!({ "channel": "dev/many", "after": 0 });
    for _ in 0..60 {
        let page = read(&hub, now, &me, "board.read", args.clone()).await;
        assert_capped(&page, "a channel read on");
        moved.extend(page["threads"].as_array().unwrap().iter().map(|t| t["root"]["seq"].as_u64().unwrap()));
        if page["more"] != true {
            break;
        }
        args["after"] = page["cursor"].clone();
    }
    assert_eq!(moved, roots, "every thread once, in the order they moved");
    // A channel's threads: `fields` picks their messages' keys, held alike.
    let channel = read(&hub, now, &me, "board.read", json!({ "channel": "dev/many", "fields": ["seq", "headline"] })).await;
    assert_eq!(channel["unknown_fields"], json!(["headline"]), "{channel}");
    assert!(channel["threads"].as_array().unwrap().iter().all(|t| t["root"].as_object().unwrap().keys().map(String::as_str).eq(["seq"])), "{channel}");
    assert_capped(&channel, "a channel page with a fields note");
    let why = refused(&hub, now, &me, "board.read", json!({ "channel": "dev/many", "fields": ["headline"] })).await;
    assert!(why.contains("`headline` is no key of a board message"), "{why}");
    let why = refused(&hub, now, &me, "board.read", json!({ "channel": "dev/many", "after": roots.last().unwrap(), "fields": ["headline"] })).await;
    assert!(why.contains("`headline` is no key"), "an empty channel is checked too: {why}");

    // The member's thread read: whole bodies, uncapped by bytes (its count
    // default is every reader's, so the 40 replies are asked for).
    let theirs = read(&hub, now, &owner_actor, "board.read", json!({ "project": project, "thread": root, "limit": 100 })).await;
    assert_eq!(theirs["posts"].as_array().unwrap().len(), 40);
    assert!(theirs.get("view").is_none() && bytes(&theirs) > AGENT_READ_BYTE_CAP);
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn threads_index_pages_brief_entries_by_the_records_own_cursor() {
    let Started { _scratch, hub, mut member, owner, t0 } = start("w3-index").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = member.created("thread.create", json!({ "title": "Worker", "project": project, "short_desc": "Reading the index.", "focus_paths": ["docs/index.md"] }));
    let paths: Vec<String> = (0..10).map(|n| format!("pill/crates/hub/src/area_{n}.rs")).collect();
    for n in 0..40 {
        let made = member.created("thread.create", json!({ "title": format!("Helper {n}"), "project": project }));
        member.done("thread.register", json!({ "thread": made, "title": format!("Helper {n} at work"), "short_desc": format!("{n}: {}", "Working through the long list of things. ".repeat(4)).chars().take(180).collect::<String>(), "focus_paths": paths }));
        member.done("thread.register", json!({ "thread": made, "title": format!("Helper {n} still at work"), "short_desc": "Still going.", "focus_paths": paths }));
    }
    let me = Actor::Thread { thread: ThreadId::parse(&worker).unwrap() };
    let owner_actor = Actor::Member { member: owner.clone() };
    let now = t0 + 60_000;

    let first = read(&hub, now, &me, "threads.index", json!({})).await;
    assert_capped(&first, "the index");
    assert_eq!((first["view"].clone(), first["has_more"].clone()), (json!("brief"), json!(true)), "{first}");
    let entry = &first["threads"][0];
    assert!(entry.get("history").is_none() && entry.get("source").is_none() && entry.get("lineage").is_none(), "{entry}");
    assert_eq!(entry["current"]["focus_paths"].as_array().unwrap().len(), 6, "{entry}");
    assert_eq!(entry["current"]["focus_paths_more"], 4, "{entry}");
    let mut seen: Vec<String> = Vec::new();
    let mut args = json!({});
    for _ in 0..60 {
        let page = read(&hub, now, &me, "threads.index", args.clone()).await;
        assert_capped(&page, "an index page");
        seen.extend(page["threads"].as_array().unwrap().iter().map(|t| t["thread"].as_str().unwrap().to_owned()));
        match page["next_cursor"].as_str() {
            Some(next) => args["cursor"] = json!(next),
            None => break,
        }
    }
    // The member's: whole, as before; the thread's pages hold the same
    // threads, its own aside, each once.
    let theirs = read(&hub, now, &owner_actor, "threads.index", json!({ "project": project, "limit": 200 })).await;
    assert!(theirs.get("view").is_none() && theirs["threads"][0]["history"].is_array());
    let expected: BTreeSet<String> = theirs["threads"].as_array().unwrap().iter().map(|t| t["thread"].as_str().unwrap().to_owned()).filter(|t| *t != worker).collect();
    assert!(expected.len() >= 40, "{theirs}");
    let unique: BTreeSet<String> = seen.iter().cloned().collect();
    assert_eq!(seen.len(), unique.len(), "no thread twice: {seen:?}");
    assert_eq!(unique, expected, "every thread but the caller");
    // `full`: history and lineage, still paged.
    let full = read(&hub, now, &me, "threads.index", json!({ "view": "full" })).await;
    assert!(full["threads"][0]["history"].is_array() && full["threads"][0]["lineage"].is_object(), "{full}");
    let picked = read(&hub, now, &me, "threads.index", json!({ "fields": ["thread", "state"] })).await;
    assert_eq!(picked["threads"][0].as_object().unwrap().len(), 2, "{picked}");
    assert!(picked.get("unknown_fields").is_none(), "{picked}");
    // MCP Surface Phase 4: a name that is no key of an entry is never
    // dropped unsaid. None of them a key: refused, naming the keys there
    // are and where a thread's title is.
    let why = refused(&hub, now, &me, "threads.index", json!({ "fields": ["title", "description"] })).await;
    assert!(why.contains("`title`, `description` are no key") && why.contains("ask for `current`") && why.contains("`thread`") && why.contains("`parent`"), "{why}");
    // A full read's keys never list a brief entry's `parent` as its own.
    assert!(why.contains("`source` (and, in a brief entry only, `parent`)"), "{why}");
    // MCP Surface follow-up: `parent` is a brief entry's alone. Named in a
    // full read (`fields` alone make it full) it is said to want the brief
    // view or `lineage`, never answered `{}` unsaid.
    let parent = read(&hub, now, &me, "threads.index", json!({ "fields": ["parent"] })).await;
    assert_eq!(parent["view"], "full", "{parent}");
    assert!(parent["note"].as_str().unwrap().starts_with("`parent` is in a brief entry only: ask `view: \"brief\"`, or `lineage` on a full entry"), "{parent}");
    assert!(parent.get("unknown_fields").is_none(), "{parent}");
    assert_capped(&parent, "a page of a brief key in a full read");
    let both = read(&hub, now, &me, "threads.index", json!({ "fields": ["parent", "thread"] })).await;
    assert!(both["note"].as_str().unwrap().starts_with("`parent` is in a brief entry only"), "{both}");
    assert!(both["threads"].as_array().unwrap().iter().all(|t| t.as_object().unwrap().keys().map(String::as_str).eq(["thread"])), "{both}");
    let briefly_parent = read(&hub, now, &me, "threads.index", json!({ "view": "brief", "fields": ["parent"] })).await;
    assert_eq!(briefly_parent["view"], "brief", "{briefly_parent}");
    assert!(briefly_parent.get("unknown_fields").is_none() && briefly_parent["note"].as_str().is_none_or(|note| !note.contains("entry only") && !note.contains("no key")), "{briefly_parent}");
    // Some of them keys: those kept, the rest named.
    let partly = read(&hub, now, &me, "threads.index", json!({ "fields": ["thread", "title"] })).await;
    assert_eq!(partly["unknown_fields"], json!(["title"]), "{partly}");
    assert_eq!(partly["threads"][0].as_object().unwrap().keys().map(String::as_str).collect::<Vec<_>>(), ["thread"], "{partly}");
    assert!(partly["note"].as_str().unwrap().contains("`title` is no key") && partly["note"].as_str().unwrap().contains("`short_desc`"), "{partly}");
    assert_capped(&partly, "a page with a fields note");
    // The member's own reading is held to the same.
    let why = refused(&hub, now, &owner_actor, "threads.index", json!({ "fields": ["title"] })).await;
    assert!(why.contains("`title` is no key"), "{why}");
    // Judged by the entry's own keys, never the page's: an empty page is
    // refused alike, and a key no entry on the page holds (`project_name`
    // of threads with no project, `finished_at` of none finished) is kept.
    let none = refused(&hub, now, &me, "threads.index", json!({ "fields": ["title"], "status": "finished" })).await;
    assert!(none.contains("`title` is no key"), "{none}");
    let kept = read(&hub, now, &me, "threads.index", json!({ "fields": ["thread", "finished_at", "project_name"] })).await;
    assert!(kept.get("unknown_fields").is_none() && kept.get("note").is_none_or(|note| !note.as_str().unwrap_or_default().contains("no key")), "{kept}");
    // A key a brief entry leaves out is said to want the full view.
    let briefly = read(&hub, now, &me, "threads.index", json!({ "fields": ["thread", "history"], "view": "brief" })).await;
    assert!(briefly["note"].as_str().unwrap().contains("`history` is in a full entry only"), "{briefly}");
    // The keys `fields` is checked against are a full entry's own.
    // `hidden_check_in` alone is left out where false (Hill-Climb #5a).
    let entry = theirs["threads"][0].as_object().unwrap();
    let mut keys: Vec<&str> = entry.keys().map(String::as_str).collect();
    assert!(!keys.contains(&"hidden_check_in"), "0 B on a thread that is none: {entry:?}");
    keys.push("hidden_check_in");
    keys.sort_unstable();
    let mut declared = pill_hub::registry::INDEX_ENTRY_KEYS.to_vec();
    declared.sort_unstable();
    assert_eq!(keys, declared, "INDEX_ENTRY_KEYS is a full entry's keys: {entry:?}");
    hub.stop().await;
}

fn said(thread: &ThreadId, seq: u64, at: i64, words: &str) -> EntryFrame {
    EntryFrame { thread: thread.clone(), seq, at, block: seq, open: false, entry: Some(EntryBody::Text { text: words.to_owned() }), detail: None, turn: None, ask: None, retract: false }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recall_read_pages_brief_pieces_from_the_next_seq() {
    let Started { _scratch, hub, mut member, t0, .. } = start("w3-recall").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let reader = member.created("thread.create", json!({ "title": "Reader", "project": project }));
    let ledger = member.created("thread.create", json!({ "title": "Ledger", "project": project, "short_desc": "Reconciling accounts." }));
    let id = ThreadId::parse(&ledger).unwrap();
    let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
    for seq in 1..=30u64 {
        let piece = said(&id, seq, t0 + 1_000 + seq as i64, &format!("Piece {seq}: {}", "what was said at length ".repeat(30)));
        let _ = hub.transcripts.take(&node, &piece);
        hub.transcripts.write(&node, piece).await;
    }
    hub.transcripts.flush().await;
    let me = Actor::Thread { thread: ThreadId::parse(&reader).unwrap() };
    let now = t0 + 60_000;

    let first = read(&hub, now, &me, "recall.read", json!({ "thread": ledger })).await;
    assert_capped(&first, "a thread read");
    assert_eq!((first["view"].clone(), first["truncated"].clone()), (json!("brief"), json!(true)), "{first}");
    let one = &first["threads"][0];
    // Brief keeps the lineage and what it says now; only the history the
    // timeline says is left out.
    assert!(one["timeline"].is_array() && one["work_history"]["current"].is_object() && one["work_history"]["lineage"].is_object(), "{one}");
    assert!(one["work_history"].get("history").is_none(), "{one}");
    let piece = &one["transcript"][0];
    assert!(piece.get("thread").is_none() && piece.get("source").is_none() && piece["text_truncated"] == true, "{piece}");
    let mut seen: Vec<u64> = Vec::new();
    let mut args = json!({ "thread": ledger });
    for _ in 0..40 {
        let page = read(&hub, now, &me, "recall.read", args.clone()).await;
        assert_capped(&page, "a transcript page");
        seen.extend(page["threads"][0]["transcript"].as_array().unwrap().iter().map(|p| p["seq"].as_u64().unwrap()));
        match page["next_from_seq"].as_u64() {
            Some(next) => {
                assert!(page["note"].as_str().unwrap().contains(&format!("from_seq={next}")), "{page}");
                args["from_seq"] = json!(next);
            }
            None => break,
        }
    }
    assert_eq!(seen, (1..=30).collect::<Vec<u64>>(), "every piece once, in order");
    // Read on from a piece: pieces alone, no timeline or work history again.
    let on = read(&hub, now, &me, "recall.read", json!({ "thread": ledger, "from_seq": 5 })).await;
    assert!(on["threads"][0].get("timeline").is_none() && on["threads"][0].get("work_history").is_none(), "{on}");
    assert_eq!(on["threads"][0]["transcript"][0]["seq"], 5, "{on}");
    // `fields` that leave out `seq` still read on from the right piece.
    let mut count = 0;
    let mut args = json!({ "thread": ledger, "fields": ["entry"] });
    let mut last_next = 0;
    for _ in 0..40 {
        let page = read(&hub, now, &me, "recall.read", args.clone()).await;
        let pieces = page["threads"][0]["transcript"].as_array().unwrap();
        assert!(pieces.iter().all(|p| p.get("seq").is_none()), "{page}");
        count += pieces.len();
        match page["next_from_seq"].as_u64() {
            Some(next) => {
                assert!(next > last_next, "reads on, never back to the start: {page}");
                last_next = next;
                args["from_seq"] = json!(next);
            }
            None => break,
        }
    }
    assert_eq!(count, 30, "every piece once, by fields alone");
    // A page cut by its count says both: the fields' note first, then
    // where to read on.
    let both = read(&hub, now, &me, "recall.read", json!({ "thread": ledger, "limit": 5, "fields": ["seq", "text"] })).await;
    assert_eq!((both["unknown_fields"].clone(), both["next_from_seq"].clone()), (json!(["text"]), json!(6)), "{both}");
    let note = both["note"].as_str().unwrap();
    assert!(note.starts_with("`text` is no key of a transcript piece") && note.ends_with("more pieces follow; pass from_seq=6"), "{both}");
    // `full`: whole pieces, still paged.
    let full = read(&hub, now, &me, "recall.read", json!({ "thread": ledger, "view": "full" })).await;
    assert!(full["threads"][0]["transcript"][0]["entry"].to_string().len() > 600, "{full}");
    assert!(full["threads"][0].get("work_history").is_some());
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wiki_index_pages_brief_entries_and_wiki_read_stays_whole() {
    let Started { _scratch, hub, mut member, owner, t0 } = start("w3-wiki").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = member.created("thread.create", json!({ "title": "Worker", "project": project }));
    let body = format!("# Overview\n\n{}\n\n## Details\n\n{}", "The okapi scorer decides. ".repeat(60), "More words. ".repeat(200));
    for n in 0..40 {
        member.done("wiki.write", json!({ "project": project, "slug": format!("area/page-{n:02}"), "title": format!("Page {n}"), "summary": format!("What page {n} is about, said in one line."), "body": body, "change_summary": "Written", "watch_paths": ["pill/crates/hub/src/a.rs", "pill/crates/hub/src/b.rs"] }));
    }
    let me = Actor::Thread { thread: ThreadId::parse(&worker).unwrap() };
    let owner_actor = Actor::Member { member: owner.clone() };
    let now = t0 + 60_000;

    let first = read(&hub, now, &me, "wiki.index", json!({})).await;
    assert_capped(&first, "the wiki index");
    assert_eq!((first["view"].clone(), first["truncated"].clone()), (json!("brief"), json!(true)), "{first}");
    assert!(first.get("folders").is_none() && first.get("schedule").is_none(), "{first}");
    assert!(first["pages"][0].get("watch_paths").is_none() && first["pages"][0].get("updated_by").is_none(), "{first}");
    let mut seen: Vec<String> = Vec::new();
    let mut args = json!({});
    for _ in 0..60 {
        let page = read(&hub, now, &me, "wiki.index", args.clone()).await;
        assert_capped(&page, "a wiki index page");
        seen.extend(page["pages"].as_array().unwrap().iter().map(|p| p["slug"].as_str().unwrap().to_owned()));
        match page["next_cursor"].as_str() {
            Some(next) => args["cursor"] = json!(next),
            None => break,
        }
    }
    assert!(refused(&hub, now, &me, "wiki.index", json!({ "cursor": "x" })).await.contains("offset:<N>"));
    // The member's index: whole, as before; the thread's pages hold the
    // same pages, each once.
    let theirs = read(&hub, now, &owner_actor, "wiki.index", json!({ "project": project })).await;
    let expected: Vec<String> = theirs["pages"].as_array().unwrap().iter().map(|p| p["slug"].as_str().unwrap().to_owned()).collect();
    assert!(expected.len() >= 40, "{theirs}");
    assert!(theirs.get("view").is_none() && theirs.get("folders").is_some());
    assert_eq!(seen, expected, "every page once, in the index's order");

    // A page is read whole by default, even past the cap; `brief` is its
    // headings and a preview.
    let whole = read(&hub, now, &me, "wiki.read", json!({ "slug": "area/page-00" })).await;
    assert_eq!(whole["page"]["body"].as_str(), Some(body.trim_end()), "a page's body is kept trimmed");
    let brief = read(&hub, now, &me, "wiki.read", json!({ "slug": "area/page-00", "view": "brief" })).await;
    assert_capped(&brief, "a brief page");
    assert!(brief["page"].get("body").is_none(), "{brief}");
    assert_eq!(brief["page"]["headings"], json!(["# Overview", "## Details"]));
    assert_eq!(brief["page"]["preview_truncated"], true);
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn agents_tool_payloads_are_counted_and_default_reads_never_spill() {
    let Started { _scratch, hub, mut member, t0, .. } = start("w3-stats").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = member.created("thread.create", json!({ "title": "Worker", "project": project }));
    let long = "A long line of words in a message. ".repeat(30);
    for n in 0..30 {
        member.created("thread.create", json!({ "title": format!("Helper {n} with a long title to fill the rows"), "project": project }));
        member.done("ask.raise", json!({ "thread": worker, "title": format!("Ask {n}: {long}"), "blocking": false, "parts": [choice("p1")] }));
        member.done("item.file", json!({ "project": project, "title": format!("Item {n}"), "body": long }));
        member.done("wiki.write", json!({ "project": project, "slug": format!("p-{n:02}"), "title": format!("Page {n}"), "summary": long.chars().take(110).collect::<String>(), "body": long, "change_summary": "Written" }));
    }
    let id = ThreadId::parse(&worker).unwrap();
    for n in 0..30 {
        post(&hub, &format!("m{n}"), &id, json!({ "channel": "dev/hub", "body": format!("Message {n}: {long}") }), false).await;
    }
    let now = t0 + 60_000;
    let mut client = as_thread(&hub, &worker, now);
    let before = hub.tool_payloads().snapshot();
    let calls = [
        ("record.rows", json!({ "collection": "threads" })),
        ("record.rows", json!({ "collection": "asks" })),
        ("record.rows", json!({ "collection": "items" })),
        ("board.read", json!({ "channel": "dev/hub" })),
        ("board.read", json!({ "all": true })),
        ("threads.index", json!({})),
        ("wiki.index", json!({})),
    ];
    for (name, args) in &calls {
        let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
        assert_eq!(answer["ok"], true, "{name}: {answer}");
        assert_capped(&answer["result"], name);
    }
    let after = hub.tool_payloads().snapshot();
    let calls_of = |key: &str, snap: &std::collections::HashMap<String, pill_hub::projection::ToolPayloadBucket>| snap.get(key).map_or(0, |b| b.calls);
    assert_eq!(calls_of("record_rows", &after) - calls_of("record_rows", &before), 3);
    assert_eq!(calls_of("record_rows:asks", &after) - calls_of("record_rows:asks", &before), 1);
    for key in ["record_rows", "board_read", "threads_index", "wiki_index"] {
        let bucket = after[key];
        assert_eq!(bucket.oversized_calls, 0, "{key}: {bucket:?}");
        assert!(bucket.max_bytes <= AGENT_READ_BYTE_CAP as u64, "{key}: {bucket:?}");
    }
    // `hub.status` says it to the member alone, and the member's socket
    // gives it whole.
    let theirs = client.ask(json!({ "do": "read", "name": "hub.status", "args": {} }));
    assert!(theirs["result"].get("tool_payloads").is_none(), "a thread is not told every project's: {theirs}");
    let status = json!({ "result": member.get("read", json!({ "name": "hub.status", "args": {} })) });
    let payloads = &status["result"]["tool_payloads"];
    assert_eq!(payloads["threshold_bytes"], AGENT_READ_BYTE_CAP, "{status}");
    assert!(payloads["total_calls"].as_u64().unwrap() >= calls.len() as u64, "{payloads}");
    assert_eq!(payloads["spill_rate_pct"], 0.0, "{payloads}");
    assert!(payloads["top_tools"].as_array().unwrap().len() <= 15);
    let stats = member.get("tool_stats", json!({}));
    assert!(stats["tools"].as_array().unwrap().iter().any(|t| t["tool"] == "record_rows:threads"), "{stats}");
    let thread_asked = client.ask(json!({ "do": "tool_stats" }));
    assert_eq!(thread_asked["ok"], false, "{thread_asked}");
    hub.stop().await;
}

fn created_for(frame: &pill_proto::wire::HubFrame, thread: &ThreadId) -> Option<String> {
    match frame {
        pill_proto::wire::HubFrame::CreateThread(create) if &create.thread == thread => Some(create.id.clone()),
        _ => None,
    }
}

/// A call through `tool_run` is counted under the tool it runs; a name the
/// hub has no tool of, called directly or through `tool_run`, goes to the
/// one `(unknown)` bucket, never one of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tool_run_is_counted_under_its_inner_tool_and_made_up_names_share_one_bucket() {
    use pill_proto::wire::{HubFrame, NodeFrame, ToolCallFrame, ToolResult};
    let scratch = Scratch::new("w3-stats-node");
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (id, key) = hub.pair("the machine");
    let (project, _) = client.project_with("Pill", json!({ "harness": "a-harness" }));
    let thread = client.created("thread.create", json!({ "title": "Worker", "project": project }));
    let thread_id = ThreadId::parse(&thread).unwrap();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &id, &key).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Start" }));
    let made = node.until("the thread, made", |f| created_for(f, &thread_id)).await;
    node.applied(&made).await;
    let turn = node
        .until("its turn", |f| match f {
            HubFrame::StartTurn(turn) if turn.thread == thread_id => Some(turn.id.clone()),
            _ => None,
        })
        .await;
    node.applied(&turn).await;
    let call = |n: usize, tool: &str, arguments: Value| {
        let frame = NodeFrame::ToolCall(ToolCallFrame { call: format!("c{n}"), thread: thread_id.clone(), tool: tool.into(), arguments, at: now_ms() });
        (format!("c{n}"), frame)
    };
    let calls = [
        call(1, "tool_run", json!({ "name": "record_rows", "args": { "collection": "asks" } })),
        call(2, "tool_run", json!({ "name": "a_tool_nobody_has", "args": {} })),
        call(3, "another_made_up_name", json!({})),
        call(4, "record_rows", json!({ "collection": "not-a-collection" })),
    ];
    for (name, frame) in calls {
        node.send(&frame).await;
        let _: ToolResult = node
            .until("the tool's result", |frame| match frame {
                HubFrame::ToolResult(result) if result.call == name => Some(result.clone()),
                _ => None,
            })
            .await;
    }
    let stats = client.get("tool_stats", json!({}));
    let keys: BTreeSet<String> = stats["tools"].as_array().unwrap().iter().map(|t| t["tool"].as_str().unwrap().to_owned()).collect();
    assert!(!keys.contains("tool_run"), "counted under the tool it ran: {stats}");
    assert!(keys.contains("record_rows") && keys.contains("record_rows:asks"), "{stats}");
    assert!(keys.contains("(unknown)"), "{stats}");
    for made_up in ["a_tool_nobody_has", "another_made_up_name", "record_rows:not-a-collection"] {
        assert!(!keys.contains(made_up), "{made_up} became a bucket: {stats}");
    }
    let unknown = stats["tools"].as_array().unwrap().iter().find(|t| t["tool"] == "(unknown)").unwrap();
    assert_eq!(unknown["calls"], 2, "{stats}");
}

/// A thread's notices are the open (active) ones unless it names a
/// `state`: `open` and `active` alike read those not past, `past` those
/// dismissed, aged or withdrawn, `all` every one. The member's read is
/// whole, as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_notices_are_the_open_ones_unless_it_names_a_state() {
    let Started { _scratch, hub, mut member, owner, t0 } = start("w3-notices").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = member.created("thread.create", json!({ "title": "Worker", "project": project }));
    let me = Actor::Thread { thread: ThreadId::parse(&worker).unwrap() };
    let owner_actor = Actor::Member { member: owner.clone() };
    let now = t0 + 60_000;
    let mut notices = Vec::new();
    for n in 0..6 {
        notices.push(member.created("notice.post", json!({ "text": format!("Notice {n}"), "project": project })));
    }
    member.done("notice.dismiss", json!({ "notice": notices[0] }));
    member.done("notice.withdraw", json!({ "notice": notices[1], "note": "Stale." }));
    member.created("notice.post", json!({ "text": "Notice 6", "project": project, "supersedes": [notices[2]] }));
    let ids = |answer: &Value| -> BTreeSet<String> { answer["rows"].as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap().to_owned()).collect() };
    let open: BTreeSet<String> = notices[3..].iter().cloned().collect();
    let past: BTreeSet<String> = notices[..3].iter().cloned().collect();

    let default = read(&hub, now, &me, "record.rows", json!({ "collection": "notices" })).await;
    assert_eq!(default["state_filter"], json!("open"), "{default}");
    let listed = ids(&default);
    assert!(open.is_subset(&listed) && listed.is_disjoint(&past) && listed.len() == open.len() + 1, "{default}");
    for state in ["open", "active", "Active"] {
        let answer = read(&hub, now, &me, "record.rows", json!({ "collection": "notices", "state": state })).await;
        assert_eq!(ids(&answer), listed, "{state}: {answer}");
    }
    let gone = read(&hub, now, &me, "record.rows", json!({ "collection": "notices", "state": "past" })).await;
    assert_eq!(ids(&gone), past, "{gone}");
    let every = read(&hub, now, &me, "record.rows", json!({ "collection": "notices", "state": "all", "limit": 100 })).await;
    assert_eq!(ids(&every).len(), 7, "{every}");
    // The member's read is cut by nothing it did not name.
    let whole = read(&hub, now, &owner_actor, "record.rows", json!({ "collection": "notices" })).await;
    assert_eq!(ids(&whole).len(), 7, "{whole}");
}
