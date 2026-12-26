//! Wave T5a: what an agent thread reads is compact, and what the member
//! reads is left whole. `board.read` gives a thread its messages without
//! the envelope the read already says (and a reply poll without the root
//! it has); `record.rows` gives it rows with no `null` fields; `wiki.read`
//! gives it a page with no `null` metadata.
//!
//! Hill-Climb Wave 3: a thread's list reads are `brief` by default and held
//! under 4 KB (`projection::AGENT_READ_BYTE_CAP`), with a cursor to read
//! on: `record.rows` 20 rows by default, a channel's newest threads paged
//! back with `before`. `view: "full"` and one row by `id` stay whole.
//!
//! `items.closed` pages alike for a thread (brief, under the cap, read on
//! by `next_cursor`, one whole by `id`); a member's plain read is answered
//! as it always was, and pages only when it names how.
//!
//! Run with `cargo test -p pill-hub --test views compact_reads::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::registry::ReadWith;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::{Actor, Envelope, MemberId, ThreadId};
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

async fn apply(hub: &Hub, id: &str, actor: Actor, command: pill_proto::Command) -> pill_proto::Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

/// A thread's message on its project's board; its seq.
async fn post(hub: &Hub, id: &str, thread: &ThreadId, args: Value, reply: bool) -> u64 {
    let args: pill_proto::BoardPostArgs = serde_json::from_value(args).unwrap();
    let command = if reply { pill_proto::Command::BoardReply(args) } else { pill_proto::Command::BoardPost(args) };
    let applied = apply(hub, id, Actor::Thread { thread: thread.clone() }, command).await;
    let said = serde_json::to_value(&applied).unwrap();
    said["output"]["board"]["seq"].as_u64().unwrap_or_else(|| panic!("no seq: {said}"))
}

/// Whether a `null` is anywhere in it, an object's member or not.
fn has_null(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.iter().any(has_null),
        Value::Object(map) => map.values().any(has_null),
        _ => false,
    }
}

/// The envelope a thread is not given on a message.
const ENVELOPE: [&str; 4] = ["project", "hue", "rev", "created_rev"];
/// What `pill board read` prints of a message, and what places it.
const PRINTED: [&str; 6] = ["seq", "path", "handle", "body", "at", "kind"];

fn assert_lean(post: &Value, channel_said: bool) {
    for key in ENVELOPE {
        assert!(post.get(key).is_none(), "`{key}` was given: {post}");
    }
    assert_eq!(post.get("channel").is_none(), channel_said, "{post}");
    assert!(post.get("deleted").is_none() && post.get("revision").is_none(), "{post}");
    assert!(post.as_object().unwrap().values().all(|v| !v.is_null()), "{post}");
    for key in PRINTED {
        assert!(post.get(key).is_some(), "`{key}` is printed and was dropped: {post}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_board_read_is_lean_and_the_members_is_whole() {
    let Started { _scratch, hub, mut member, owner, t0 } = start("compact-board").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "title": "Worker", "project": project }))).unwrap();
    let me = Actor::Thread { thread: worker.clone() };
    let owner_actor = Actor::Member { member: owner.clone() };
    let now = t0 + 60_000;

    let root = post(&hub, "p-root", &worker, json!({ "channel": "dev/hub", "body": "Wave T5a starts", "labels": { "wave": "t5a" } }), false).await;
    let first = post(&hub, "p-r1", &worker, json!({ "thread": root, "body": "Step 1 done" }), true).await;
    let second = post(&hub, "p-r2", &worker, json!({ "thread": root, "body": "Step 2 done" }), true).await;
    for n in 0..30 {
        post(&hub, &format!("p-many-{n}"), &worker, json!({ "channel": "dev/many", "body": format!("thread {n}") }), false).await;
    }
    let args = json!({ "project": project, "thread": root, "after": first });

    // A reply poll (`thread` and `after`): the new replies, no root again.
    let polled = read(&hub, now, &me, "board.read", args.clone()).await;
    assert_eq!(polled["shape"], "thread", "{polled}");
    assert!(polled.get("root").is_none(), "the root came back on a poll: {polled}");
    let posts = polled["posts"].as_array().unwrap();
    assert_eq!(posts.iter().map(|p| p["seq"].as_u64().unwrap()).collect::<Vec<_>>(), [second], "{polled}");
    for key in ["cursor", "head", "posts", "more", "next", "rev", "project", "channel"] {
        assert!(polled.get(key).is_some(), "`{key}` is still said: {polled}");
    }
    posts.iter().for_each(|p| assert_lean(p, true));
    assert_eq!(posts[0]["root_seq"], root, "a reply still says its root: {polled}");
    // The member's, the same read: whole, root and envelope.
    let theirs = read(&hub, now, &owner_actor, "board.read", args).await;
    assert_eq!(theirs["root"]["seq"], root, "{theirs}");
    for key in ["project", "rev", "created_rev", "deleted", "revision", "channel"] {
        assert!(theirs["posts"][0].get(key).is_some(), "the member's `{key}` went: {theirs}");
    }
    assert_eq!((theirs["posts"][0]["deleted"].clone(), theirs["posts"][0]["revision"].clone()), (json!(false), json!(0)));
    let (lean, whole) = (polled.to_string().len(), theirs.to_string().len());
    eprintln!("board.read reply poll: {whole} bytes whole, {lean} lean ({:.0}% cut)", 100.0 * (1.0 - lean as f64 / whole as f64));

    // The first read of a thread keeps its root, lean.
    let opened = read(&hub, now, &me, "board.read", json!({ "thread": root })).await;
    assert_eq!(opened["root"]["seq"], root, "{opened}");
    assert_eq!(opened["root"]["labels"]["wave"], "t5a", "{opened}");
    assert_lean(&opened["root"], true);
    assert_eq!(opened["posts"].as_array().unwrap().len(), 2, "{opened}");

    // A channel's threads: lean roots and last replies.
    let channel = read(&hub, now, &me, "board.read", json!({ "channel": "dev/hub" })).await;
    let summary = &channel["threads"][0];
    assert_eq!(summary["replies"], 2, "{channel}");
    assert_lean(&summary["root"], true);
    assert_lean(&summary["last"], true);
    // The firehose has no channel of its own: each message keeps its own.
    let stream = read(&hub, now, &me, "board.read", json!({ "all": true, "limit": 5 })).await;
    assert_eq!(stream["shape"], "stream", "{stream}");
    stream["posts"].as_array().unwrap().iter().for_each(|p| assert_lean(p, false));
    let theirs = read(&hub, now, &owner_actor, "board.read", json!({ "project": project, "all": true, "limit": 5 })).await;
    assert!(theirs["posts"][0].get("project").is_some() && theirs["posts"][0].get("created_rev").is_some(), "{theirs}");

    // A channel overview: at most 15 threads unless it names more, for a
    // thread and the member alike; a thread's brief, under 4 KB: its newest,
    // and `before` the first kept for the older.
    let many = read(&hub, now, &me, "board.read", json!({ "channel": "dev/many" })).await;
    let shown = many["threads"].as_array().unwrap().len();
    assert!((1..=15).contains(&shown), "{many}");
    assert!(many.to_string().len() <= 4_096, "{} B: {many}", many.to_string().len());
    assert_eq!((many["more"].clone(), many["view"].clone()), (json!(true), json!("brief")), "{many}");
    assert!(many["next"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("--before")), "{many}");
    // Cut at 15 under the byte cap: `next_before` reads back (a byte-cut
    // page says so in a `note` too).
    assert!(many["next_before"].as_u64().is_some(), "{many}");
    let zero = read(&hub, now, &me, "board.read", json!({ "channel": "dev/many", "limit": 0 })).await;
    assert_eq!(zero["threads"], many["threads"], "`limit: 0` is the default: {zero}");
    // Paged back with `before`, every thread comes once, newest first.
    for limit in [json!(null), json!(40)] {
        let mut seen: Vec<u64> = Vec::new();
        let mut args = json!({ "channel": "dev/many", "limit": limit });
        for _ in 0..30 {
            let page = read(&hub, now, &me, "board.read", args.clone()).await;
            assert!(page.to_string().len() <= 4_096, "{page}");
            let mut seqs: Vec<u64> = page["threads"].as_array().unwrap().iter().map(|t| t["root"]["seq"].as_u64().unwrap()).collect();
            seqs.reverse();
            seen.extend(seqs);
            match page["next_before"].as_u64() {
                Some(before) => args["before"] = json!(before),
                None => break,
            }
        }
        let unique: std::collections::BTreeSet<u64> = seen.iter().copied().collect();
        assert_eq!((seen.len(), unique.len()), (30, 30), "limit {limit}: {seen:?}");
        assert!(seen.windows(2).all(|pair| pair[0] > pair[1]), "newest first: {seen:?}");
    }
    let theirs = read(&hub, now, &owner_actor, "board.read", json!({ "project": project, "channel": "dev/many" })).await;
    assert_eq!((theirs["threads"].as_array().unwrap().len(), theirs["more"].clone()), (15, json!(true)), "{theirs}");
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reply_poll_on_a_task_keeps_its_root_and_the_lease_schedules_and_tombstones() {
    let Started { _scratch, hub, mut member, t0, .. } = start("compact-board-root").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "title": "Worker", "project": project }))).unwrap();
    let me = Actor::Thread { thread: worker.clone() };
    let now = t0 + 60_000;
    // A message before the root, so a seq before it is not only 0.
    post(&hub, "p-before", &worker, json!({ "channel": "dev/other", "body": "Earlier" }), false).await;
    let seeded = member.done("board.task_create", json!({ "project": project, "channel": "dev/hub", "text": "Ship T5a" }));
    let root = seeded["output"]["board"]["seq"].as_u64().unwrap_or_else(|| panic!("{seeded}"));
    let claim: pill_proto::BoardTaskClaim = serde_json::from_value(json!({ "seq": root })).unwrap();
    apply(&hub, "claim", me.clone(), pill_proto::Command::BoardTaskClaim(claim)).await;
    let reply = post(&hub, "p-reply", &worker, json!({ "thread": root, "body": "On it" }), true).await;
    let gone = post(&hub, "p-gone", &worker, json!({ "thread": root, "body": "A typo" }), true).await;
    let delete: pill_proto::BoardDelete = serde_json::from_value(json!({ "seq": gone })).unwrap();
    apply(&hub, "delete", me.clone(), pill_proto::Command::BoardDelete(delete)).await;
    let schedule: pill_proto::BoardScheduleArgs = serde_json::from_value(json!({ "thread": root, "body": "Still on it?", "in": 3600 })).unwrap();
    apply(&hub, "schedule", me.clone(), pill_proto::Command::BoardSchedule(schedule)).await;
    let poll = |after: u64| read(&hub, now, &me, "board.read", json!({ "thread": root, "after": after }));

    // From before the root: the root is new to the caller, so it comes.
    for after in [0, root - 1] {
        let early = poll(after).await;
        assert_eq!(early["root"]["seq"], root, "after {after}: {early}");
        assert_lean(&early["root"], true);
    }
    // From the root on: a task's root still comes (its live state is on
    // it), and `next` still names the thread; its lease and schedules stay.
    for after in [root, reply] {
        let polled = poll(after).await;
        assert_eq!(polled["root"]["seq"], root, "after {after}: {polled}");
        assert_eq!(polled["root"]["task"]["state"], "claimed", "after {after}: {polled}");
        assert!(polled["next"][0].as_str().unwrap().starts_with(&format!("pill board read {root} --after ")), "{polled}");
        assert!(polled["lease"].is_object(), "the lease went: {polled}");
        assert_eq!(polled["schedules"].as_array().map(Vec::len), Some(1), "the schedules went: {polled}");
    }
    // A real tombstone still says it is one, and that it changed.
    let polled = poll(reply).await;
    let tomb = polled["posts"].as_array().unwrap().iter().find(|p| p["seq"] == gone).unwrap_or_else(|| panic!("no tombstone: {polled}"));
    assert_eq!(tomb["deleted"], true, "{tomb}");
    assert!(tomb["revision"].as_u64().is_some_and(|r| r > 0), "{tomb}");
    hub.stop().await;
}

/// A thread polling a board task from its root on is given the root again,
/// with the task as it is now (claimed, then completed with its result);
/// a thread that is no task drops its root on the same poll.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_poll_keeps_the_root_with_its_live_task_and_a_plain_poll_drops_it() {
    let Started { _scratch, hub, mut member, t0, .. } = start("compact-board-task").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "title": "Worker", "project": project }))).unwrap();
    let me = Actor::Thread { thread: worker.clone() };
    let now = t0 + 60_000;
    let seeded = member.done("board.task_create", json!({ "project": project, "channel": "dev/hub", "text": "Ship T5b" }));
    let task = seeded["output"]["board"]["seq"].as_u64().unwrap_or_else(|| panic!("{seeded}"));
    let plain = post(&hub, "p-plain", &worker, json!({ "channel": "dev/hub", "body": "Wave T5b starts" }), false).await;
    let reply = post(&hub, "p-plain-reply", &worker, json!({ "thread": plain, "body": "Step 1 done" }), true).await;
    let poll = |thread: u64, after: u64| read(&hub, now, &me, "board.read", json!({ "thread": thread, "after": after }));

    // Ready when first read from its root on.
    let ready = poll(task, task).await;
    assert_eq!((ready["root"]["seq"].clone(), ready["root"]["task"]["state"].clone()), (json!(task), json!("ready")), "{ready}");
    assert_lean(&ready["root"], true);
    // Claimed and answered: the next poll from the reply on says so.
    let claim: pill_proto::BoardTaskClaim = serde_json::from_value(json!({ "seq": task })).unwrap();
    let granted = serde_json::to_value(apply(&hub, "claim-t5b", me.clone(), pill_proto::Command::BoardTaskClaim(claim)).await).unwrap();
    let grant = granted["output"]["board"]["claim"].clone();
    assert!(grant["token"].is_string(), "the claim's grant: {granted}");
    let answered = post(&hub, "p-task-reply", &worker, json!({ "thread": task, "body": "On it" }), true).await;
    let claimed = poll(task, answered).await;
    assert_eq!(claimed["root"]["task"]["state"], "claimed", "{claimed}");
    assert_eq!(claimed["root"]["task"]["claim"]["holder"], json!(worker), "{claimed}");
    // Completed: its result on the root, though no reply came after.
    let done: pill_proto::BoardFence = serde_json::from_value(json!({ "seq": task, "epoch": grant["epoch"], "claim": grant["token"], "text": "Shipped." })).unwrap();
    apply(&hub, "complete-t5b", me.clone(), pill_proto::Command::BoardTaskComplete(done)).await;
    let completed = poll(task, answered).await;
    assert_eq!(completed["root"]["task"]["state"], "completed", "{completed}");
    assert_eq!(completed["root"]["task"]["result"], "Shipped.", "{completed}");
    assert_lean(&completed["root"], true);

    // No task: the same poll drops the root the caller has.
    for after in [plain, reply] {
        let polled = poll(plain, after).await;
        assert!(polled.get("root").is_none(), "after {after}: {polled}");
    }
    assert_eq!(poll(plain, plain - 1).await["root"]["seq"], plain, "from before it, the root is new");
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_reads_twenty_brief_rows_a_page_and_the_member_reads_them_all() {
    let Started { _scratch, hub, mut member, owner, t0 } = start("compact-rows").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "title": "Worker", "project": project }))).unwrap();
    let helpers: Vec<String> = (0..60).map(|n| member.created("thread.create", json!({ "title": format!("Helper {n}"), "project": project }))).collect();
    // The oldest helper changed last: it is the most recent row.
    member.done("thread.rename", json!({ "thread": helpers[0], "title": "Helper 0, renamed" }));
    let me = Actor::Thread { thread: worker.clone() };
    let owner_actor = Actor::Member { member: owner.clone() };
    let now = t0 + 60_000;
    let threads = json!({ "collection": "threads", "project": project });

    let theirs = read(&hub, now, &owner_actor, "record.rows", threads.clone()).await;
    let total = theirs["total"].as_u64().unwrap() as usize;
    assert!(total > 60, "{theirs}");
    assert_eq!((theirs["rows"].as_array().unwrap().len(), theirs["truncated"].clone()), (total, json!(false)), "the member's default is 200");
    assert!(has_null(&theirs["rows"]), "the member's rows keep their nulls: {theirs}");
    assert!(theirs.get("view").is_none() && theirs.get("next_cursor").is_none(), "the member's read is as before: {theirs}");

    let mine = read(&hub, now, &me, "record.rows", threads.clone()).await;
    let page = mine["rows"].as_array().unwrap().len();
    assert_eq!(mine["total"], total, "{mine}");
    assert!((1..=20).contains(&page), "{mine}");
    assert!(mine.to_string().len() <= 4_096, "{} B", mine.to_string().len());
    assert_eq!((mine["truncated"].clone(), mine["view"].clone()), (json!(true), json!("brief")), "{mine}");
    // A keyset cursor: after the last row kept, by its `rev` and id.
    let last = mine["rows"][page - 1]["id"].as_str().unwrap();
    assert!(mine["next_cursor"].as_str().is_some_and(|next| next.starts_with("rev:") && next.ends_with(&format!(":{last}"))), "{mine}");
    assert_eq!(mine["remaining"], total - page, "{mine}");
    for row in mine["rows"].as_array().unwrap() {
        assert!(row.as_object().unwrap().values().all(|v| !v.is_null()), "{row}");
        assert!(row["id"].is_string() && row["title"].is_string(), "{row}");
        assert!(row.get("rev").is_none() && row.get("queued").is_none(), "a brief row: {row}");
    }
    // The most recent rows: the last changed first, then the newest made.
    let kept: Vec<&str> = mine["rows"].as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap()).collect();
    assert_eq!(kept[0], helpers[0], "the row changed last comes first: {kept:?}");
    assert_eq!(mine["rows"][0]["title"], "Helper 0, renamed");
    assert!(kept.contains(&helpers[59].as_str()), "the newest are kept: {kept:?}");
    for cut in [worker.as_str(), helpers[1].as_str(), helpers[9].as_str()] {
        assert!(!kept.contains(&cut), "an old row was kept over a newer one: {cut} in {kept:?}");
    }
    // Most recent first, by `rev` (brief rows leave it out: asked for).
    let ordered = read(&hub, now, &me, "record.rows", json!({ "collection": "threads", "project": project, "fields": ["id", "rev"] })).await;
    let revs: Vec<u64> = ordered["rows"].as_array().unwrap().iter().map(|row| row["rev"].as_u64().unwrap()).collect();
    assert!(revs.len() > 1 && revs.windows(2).all(|pair| pair[0] >= pair[1]), "most recent first: {revs:?}");
    // Page by page, every row comes once.
    let mut seen: Vec<String> = Vec::new();
    let mut args = threads.clone();
    loop {
        let page = read(&hub, now, &me, "record.rows", args.clone()).await;
        assert!(page.to_string().len() <= 4_096, "{page}");
        seen.extend(page["rows"].as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap().to_owned()));
        match page["next_cursor"].as_str() {
            Some(next) => args["cursor"] = json!(next),
            None => break,
        }
    }
    let unique: std::collections::BTreeSet<&String> = seen.iter().collect();
    assert_eq!((seen.len(), unique.len()), (total, total), "every row once");
    // One row by its id: whole, less its nulls, as the member reads it.
    let id = mine["rows"][0]["id"].clone();
    let by_id = read(&hub, now, &me, "record.rows", json!({ "collection": "threads", "id": id })).await;
    assert_eq!(by_id["total"], 1, "{by_id}");
    let mut stripped = theirs["rows"].as_array().unwrap().iter().find(|row| row["id"] == id).cloned().unwrap();
    strip(&mut stripped);
    assert_eq!(stripped, by_id["rows"][0]);
    let (lean, whole) = (mine["rows"][0].to_string().len(), stripped.to_string().len());
    eprintln!("record.rows thread row: {whole} bytes whole, {lean} brief ({:.0}% cut)", 100.0 * (1.0 - lean as f64 / whole as f64));

    // `full`, and a `limit` it names, are kept; still under the cap.
    let few = read(&hub, now, &me, "record.rows", json!({ "collection": "threads", "project": project, "limit": 3, "view": "full" })).await;
    assert_eq!((few["rows"].as_array().unwrap().len(), few["truncated"].clone(), few["view"].clone()), (3, json!(true), json!("full")), "{few}");
    assert!(few["rows"][0].get("rev").is_some(), "a full row: {few}");
    let picked = read(&hub, now, &me, "record.rows", json!({ "collection": "threads", "project": project, "fields": ["id", "rev"] })).await;
    for row in picked["rows"].as_array().unwrap() {
        assert_eq!(row.as_object().unwrap().keys().collect::<Vec<_>>(), ["id", "rev"], "{row}");
    }
    hub.stop().await;
}

/// A project's closed items: a member's plain read is every one, whole, in
/// the record's order, with nothing said of pages; naming `limit` or `view`
/// pages it. A thread's read is brief, each page under the cap, and reading
/// on by `next_cursor` gives every closed item once; `id` gives one whole.
/// An open item is in none of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn closed_items_are_paged_for_a_thread_and_whole_for_the_members_plain_read() {
    let Started { _scratch, hub, mut member, owner, t0 } = start("compact-closed").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let outcome = member.created("outcome.create", json!({ "project": project, "title": "Ship it" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "title": "Worker", "project": project }))).unwrap();
    let file = |member: &mut Client, n: usize| {
        let filed = member.done("item.file", json!({ "outcome": outcome, "title": format!("Task {n}"), "body": "Body text. ".repeat(80), "holder": { "kind": "member", "member": owner.to_string() }, "auto_dispatch": false }));
        filed["output"]["item"].as_str().unwrap_or_else(|| panic!("no item: {filed}")).to_owned()
    };
    let note = "Proved with a long note. ".repeat(40);
    let mut closed = Vec::new();
    for n in 0..30 {
        let item = file(&mut member, n);
        member.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": note } }));
        closed.push(item);
    }
    let open = file(&mut member, 99);
    let owner_actor = Actor::Member { member: owner.clone() };
    let me = Actor::Thread { thread: worker.clone() };
    let now = t0 + 60_000;

    // The member's plain read: exactly as before.
    let theirs = read(&hub, now, &owner_actor, "items.closed", json!({ "project": project })).await;
    let mut keys: Vec<&str> = theirs.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["items", "project", "rev"], "{keys:?}");
    let of: pill_proto::ProjectId = project.parse().unwrap();
    let mut recorded = hub.record.read(move |store| store.closed_items(&of, pill_proto::Revision::ZERO)).await.unwrap();
    // But whose word placed each, the record's own, told to no one.
    assert!(recorded.iter().all(|item| item.placed_by.is_some()));
    recorded.iter_mut().for_each(|item| item.placed_by = None);
    assert_eq!(theirs["items"], serde_json::to_value(&recorded).unwrap(), "whole, in the record's order");
    assert_eq!(theirs["items"].as_array().unwrap().len(), 30);
    assert!(theirs["items"].as_array().unwrap().iter().all(|item| item["proof"]["what"]["note"] == json!(note) && item["body"].as_str().is_some_and(|body| body.len() > 800)));

    // The member names a `limit`: one page of whole items.
    let some = read(&hub, now, &owner_actor, "items.closed", json!({ "project": project, "limit": 5 })).await;
    assert_eq!((some["items"].as_array().unwrap().len(), some["total"].clone(), some["truncated"].clone(), some["remaining"].clone()), (5, json!(30), json!(true), json!(25)), "{some}");
    assert!(some["next_cursor"].as_str().is_some_and(|next| next.starts_with("rev:")), "{some}");
    assert!(some["items"][0]["body"].is_string(), "whole items: {some}");
    // ... or `view: "brief"`: brief, under the cap.
    let brief = read(&hub, now, &owner_actor, "items.closed", json!({ "project": project, "view": "brief" })).await;
    assert_eq!((brief["view"].clone(), brief["truncated"].clone()), (json!("brief"), json!(true)), "{brief}");
    assert!(brief.to_string().len() <= 4_096, "{} B", brief.to_string().len());
    assert!(brief["items"][0].get("body").is_none() && brief["items"][0]["proof_kind"] == "manual", "{brief}");

    // A thread's read: brief pages under the cap, every closed item once.
    let mut seen: Vec<String> = Vec::new();
    let mut args = json!({});
    let mut pages = 0;
    loop {
        pages += 1;
        assert!(pages <= 30, "a cursor that never moves on: {args}");
        let page = read(&hub, now, &me, "items.closed", args.clone()).await;
        assert!(page.to_string().len() <= 4_096, "{} B: {page}", page.to_string().len());
        assert_eq!((page["view"].clone(), page["total"].clone(), page["project"].clone()), (json!("brief"), json!(30), json!(project)), "{page}");
        for item in page["items"].as_array().unwrap() {
            assert!(item.get("body").is_none() && item.get("proof").is_none(), "a brief item: {item}");
            assert!(item["title"].is_string() && item["closed_at"].is_number() && item["rev"].is_number(), "{item}");
            assert_eq!(item["proof_preview_truncated"], true, "{item}");
        }
        seen.extend(page["items"].as_array().unwrap().iter().map(|item| item["id"].as_str().unwrap().to_owned()));
        match page["next_cursor"].as_str() {
            Some(next) => args = json!({ "cursor": next }),
            None => break,
        }
    }
    assert!(pages > 1, "30 closed items take more than one page");
    let unique: std::collections::BTreeSet<&String> = seen.iter().collect();
    assert_eq!((seen.len(), unique.len()), (30, 30), "every one once");
    let mut wanted = closed.clone();
    wanted.sort();
    let mut got = seen.clone();
    got.sort();
    assert_eq!(got, wanted);
    assert!(!seen.contains(&open), "an open item is not closed");

    // One by its id: whole; an open one's id gives none.
    let one = read(&hub, now, &me, "items.closed", json!({ "id": closed[3] })).await;
    assert_eq!((one["total"].clone(), one["items"][0]["id"].clone()), (json!(1), json!(closed[3])), "{one}");
    assert_eq!(one["items"][0]["proof"]["what"]["note"], json!(note));
    let none = read(&hub, now, &me, "items.closed", json!({ "id": open })).await;
    assert_eq!((none["total"].clone(), none["items"].clone()), (json!(0), json!([])), "{none}");
    hub.stop().await;
}

/// Drops `null` members of objects, at any depth: what a thread is given.
fn strip(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.retain(|_, v| !v.is_null());
            map.values_mut().for_each(strip);
        }
        Value::Array(items) => items.iter_mut().for_each(strip),
        _ => {}
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_reads_a_wiki_page_without_null_metadata_and_the_member_reads_it_whole() {
    let Started { _scratch, hub, mut member, owner, t0 } = start("compact-wiki").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "title": "Worker", "project": project }))).unwrap();
    member.done("wiki.write", json!({ "project": project, "slug": "ranking", "title": "Ranking", "summary": "How Memory ranks", "body": "The okapi scorer decides.", "change_summary": "Written" }));
    let me = Actor::Thread { thread: worker.clone() };
    let owner_actor = Actor::Member { member: owner.clone() };
    let now = t0 + 60_000;

    let theirs = read(&hub, now, &owner_actor, "wiki.read", json!({ "project": project, "slug": "ranking" })).await;
    let mine = read(&hub, now, &me, "wiki.read", json!({ "slug": "ranking" })).await;
    // A page skips its unset fields already: the thread's read is held to
    // no `null` should one be added to a page or to the answer.
    assert!(!has_null(&mine), "{mine}");
    for key in ["project", "page", "freshness", "body_over_soft_limit", "rev"] {
        assert!(mine.get(key).is_some(), "`{key}` went: {mine}");
    }
    assert_eq!(mine["page"]["body"], "The okapi scorer decides.");
    let mut stripped = theirs.clone();
    strip(&mut stripped);
    assert_eq!(stripped, mine, "the member's page, less its nulls");
    let (lean, whole) = (mine.to_string().len(), theirs.to_string().len());
    eprintln!("wiki.read: {whole} bytes whole, {lean} lean ({:.0}% cut)", 100.0 * (1.0 - lean as f64 / whole as f64));
    hub.stop().await;
}

/// A read the hub refuses: why.
async fn refused(hub: &Hub, now: i64, actor: &Actor, args: Value) -> String {
    Box::pin(pill_hub::board::read(&hub.record, &with(hub, now), actor, "board.read", args.clone())).await.expect_err(&format!("{args} was read"))
}

/// Hill-Climb 13A-2: `channel` beside `threads` asserts where they are. All
/// in it (or a seq of a thread the reader may not read, `missing` either
/// way): the very read of `threads` alone. Any the reader may read that is
/// elsewhere: the whole read refused, naming that seq and its real
/// channel; a hidden thread's channel is never told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn threads_with_their_channel_read_as_threads_alone_and_one_elsewhere_refuses_the_read() {
    use pill_proto::{BoardGrantSet, BoardPerm, Command, GrantPrincipal, ProjectId};
    let Started { _scratch, hub, mut member, owner, t0 } = start("threads-channel").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "title": "Worker", "project": project }))).unwrap();
    let reader = ThreadId::parse(&member.created("thread.create", json!({ "title": "Reader", "project": project }))).unwrap();
    let me = Actor::Thread { thread: reader.clone() };
    let owner_actor = Actor::Member { member: owner.clone() };
    let now = t0 + 60_000;
    let grant = BoardGrantSet { project: ProjectId::parse(&project).unwrap(), principal: GrantPrincipal::Thread { thread: reader.clone() }, pattern: "secret/".into(), perms: vec![BoardPerm::Post], remove: false };
    apply(&hub, "grant", owner_actor.clone(), Command::BoardGrantSet(grant)).await;
    let a = post(&hub, "a", &worker, json!({ "channel": "dev/hub", "body": "thread a" }), false).await;
    let a_reply = post(&hub, "a-reply", &worker, json!({ "thread": a, "body": "reply a" }), true).await;
    let b = post(&hub, "b", &worker, json!({ "channel": "dev/hub", "body": "thread b" }), false).await;
    let other = post(&hub, "other", &worker, json!({ "channel": "ops/deploys", "body": "elsewhere" }), false).await;
    let other_reply = post(&hub, "other-reply", &worker, json!({ "thread": other, "body": "reply elsewhere" }), true).await;
    let hidden = post(&hub, "hidden", &worker, json!({ "channel": "secret/plans", "body": "hidden" }), false).await;

    // All in the channel: word for word the read of `threads` alone, by
    // its path or by a subtree over it, a hidden or absent seq `missing`.
    for (threads, channel) in [
        (json!([a, b]), "dev/hub"),
        (json!([a_reply, b]), "dev/hub"),
        (json!([a, b]), "dev/"),
        (json!([a, hidden, 999_999]), "dev/hub"),
        (json!([hidden]), "dev/hub"),
        (json!([hidden]), "secret/plans"),
    ] {
        let alone = read(&hub, now, &me, "board.read", json!({ "threads": threads })).await;
        let asserted = read(&hub, now, &me, "board.read", json!({ "threads": threads, "channel": channel })).await;
        assert_eq!(asserted, alone, "{threads} in {channel}");
    }
    let alone = read(&hub, now, &me, "board.read", json!({ "threads": [a, b], "latest_only": true, "after": a })).await;
    let asserted = read(&hub, now, &me, "board.read", json!({ "threads": [a, b], "latest_only": true, "after": a, "channel": "dev/hub" })).await;
    assert_eq!(asserted, alone, "with `latest_only` and `after`");

    // One elsewhere: refused whole, naming the seq asked and its channel.
    for (threads, named) in [(json!([a, other]), other), (json!([other_reply, b]), other_reply), (json!([a, hidden, other]), other)] {
        let said = refused(&hub, now, &me, json!({ "threads": threads, "channel": "dev/hub" })).await;
        assert!(said.contains(&format!("#{named} is in `ops/deploys`")) && said.contains("`channel` `dev/hub`"), "{said}");
        assert!(said.contains("nothing was read") && said.contains("Leave out `channel`"), "{said}");
        assert!(!said.contains("secret") && !said.contains(&format!("#{hidden} is")), "a hidden thread's channel is never told: {said}");
    }
    let said = refused(&hub, now, &me, json!({ "threads": [a, other], "channel": "ops/deploys" })).await;
    assert!(said.contains(&format!("#{a} is in `dev/hub`")) && !said.contains(&format!("#{other} is")), "{said}");

    // A hidden thread asserted elsewhere is still only `missing`: its
    // channel is not told apart from any other.
    let alone = read(&hub, now, &me, "board.read", json!({ "threads": [hidden, a] })).await;
    let asserted = read(&hub, now, &me, "board.read", json!({ "threads": [hidden, a], "channel": "dev/hub" })).await;
    assert_eq!(asserted, alone);
    assert_eq!(asserted["missing"], json!([hidden]), "{asserted}");

    // The member, who reads every channel, is held to the same assertion.
    let said = refused(&hub, now, &owner_actor, json!({ "project": project, "threads": [a, hidden], "channel": "dev/hub" })).await;
    assert!(said.contains(&format!("#{hidden} is in `secret/plans`")), "{said}");
    hub.stop().await;
}

/// P0-A1: up to 12 threads in one `board_read` (`threads`), each by any seq
/// in it, once, in the order asked; a seq of no message and one of a thread
/// a grant keeps from the reader are `missing` alike; a thread's page stays
/// under 4 KB and names the threads it left off; `latest_only` says each
/// root by its header beside its newest reply, so more fit. On `after`,
/// threads with nothing new are `unchanged`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn several_threads_are_read_at_once_in_order_gated_and_under_the_cap() {
    use pill_proto::{BoardGrantSet, BoardPerm, Command, GrantPrincipal, ProjectId};
    let Started { _scratch, hub, mut member, owner, t0 } = start("batch-threads").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "title": "Worker", "project": project }))).unwrap();
    let reader = ThreadId::parse(&member.created("thread.create", json!({ "title": "Reader", "project": project }))).unwrap();
    let me = Actor::Thread { thread: reader.clone() };
    let owner_actor = Actor::Member { member: owner.clone() };
    let now = t0 + 60_000;
    let grant = BoardGrantSet { project: ProjectId::parse(&project).unwrap(), principal: GrantPrincipal::Thread { thread: reader.clone() }, pattern: "secret/".into(), perms: vec![BoardPerm::Post], remove: false };
    apply(&hub, "grant", owner_actor.clone(), Command::BoardGrantSet(grant)).await;
    let mut roots = Vec::new();
    let mut replies = Vec::new();
    for n in 0..12 {
        let root = post(&hub, &format!("root-{n}"), &worker, json!({ "channel": "dev/hub", "body": format!("thread {n} {}", "x".repeat(600)), "labels": { "wave": "p0" } }), false).await;
        replies.push(post(&hub, &format!("reply-{n}"), &worker, json!({ "thread": root, "body": format!("reply {n} {}", "y".repeat(600)) }), true).await);
        roots.push(root);
    }
    let hidden = post(&hub, "hidden", &worker, json!({ "channel": "secret/plans", "body": "hidden" }), false).await;

    // Refused: more than 12, beside `thread`/`all`/`wait`, and
    // `latest_only` with neither `thread` nor `threads`. (`channel` beside
    // them is an assertion: `threads_with_their_channel_*` below.)
    let thirteen: Vec<u64> = (1..=13).collect();
    assert!(refused(&hub, now, &me, json!({ "threads": thirteen })).await.contains("at most 12"));
    for beside in [json!({ "thread": roots[0] }), json!({ "all": true }), json!({ "wait": 5 }), json!({ "channel": "dev/hub", "wait": 5 })] {
        let mut args = beside.clone();
        args["threads"] = json!([roots[0]]);
        assert!(refused(&hub, now, &me, args).await.contains("`threads` reads those threads alone"), "{beside}");
    }
    assert!(refused(&hub, now, &me, json!({ "channel": "dev/hub", "latest_only": true })).await.contains("`latest_only`"));

    // In the order asked, once each; missing alike whether none or hidden.
    let read_a = read(&hub, now, &me, "board.read", json!({ "threads": [roots[3], replies[1], 999_999, hidden, roots[1]] })).await;
    let order: Vec<u64> = read_a["threads"].as_array().unwrap().iter().map(|t| t["root"]["seq"].as_u64().unwrap()).collect();
    assert_eq!(order, [roots[3], roots[1]], "{read_a}");
    assert_eq!(read_a["missing"], json!([999_999, hidden]), "{read_a}");
    assert!(read_a.get("unchanged").is_none() && read_a["shape"] == "threads", "{read_a}");
    assert!(read_a.to_string().len() <= 4_096, "{}", read_a.to_string().len());
    assert!(!read_a.to_string().contains("hidden"), "{read_a}");
    // One thread by its seq: a hidden one is refused as one not there, word
    // for word (P2-1), never with its channel's path.
    let hidden_said = refused(&hub, now, &me, json!({ "thread": hidden })).await;
    let none_said = refused(&hub, now, &me, json!({ "thread": 999_999 })).await;
    assert_eq!(hidden_said.replace(&hidden.to_string(), "N"), none_said.replace("999999", "N"));
    assert!(!hidden_said.contains("secret") && hidden_said.contains("is not on this board"), "{hidden_said}");

    // All twelve: the page is cut in the order asked, the rest named.
    for latest_only in [false, true] {
        let page = read(&hub, now, &me, "board.read", json!({ "threads": roots, "latest_only": latest_only })).await;
        let bytes = page.to_string().len();
        assert!(bytes <= 4_096, "latest_only {latest_only}: {bytes}");
        let kept: Vec<u64> = page["threads"].as_array().unwrap().iter().map(|t| t["root"]["seq"].as_u64().unwrap()).collect();
        let left: Vec<u64> = page["remaining_threads"].as_array().map(|r| r.iter().map(|s| s.as_u64().unwrap()).collect()).unwrap_or_default();
        assert!(!kept.is_empty() && !left.is_empty(), "{page}");
        assert_eq!([kept.clone(), left.clone()].concat(), roots, "{page}");
        assert_eq!((page["more"].clone(), page["remaining"].clone()), (json!(true), json!(left.len())), "{page}");
        assert!(page["note"].as_str().unwrap().contains("threads=") && page["next"][0].as_str().unwrap().contains("\"threads\""), "{page}");
        // Then every thread asked, on from the head this read saw: a loop
        // on `next` drops none of them.
        let all = format!("board_read {{\"threads\":{},\"after\":{}}}", json!(roots), page["head"]);
        assert_eq!(page["next"][1].as_str(), Some(all.as_str()), "{page}");
        for summary in page["threads"].as_array().unwrap() {
            let root = &summary["root"];
            assert_eq!(root.get("body").is_none(), latest_only, "{summary}");
            if latest_only {
                let mut keys: Vec<&str> = root.as_object().unwrap().keys().map(String::as_str).collect();
                keys.sort_unstable();
                assert!(keys.iter().all(|k| ["deleted", "handle", "kind", "labels", "path", "replies", "seq", "task"].contains(k)), "{keys:?}");
                assert_eq!((root["labels"]["wave"].as_str(), root["kind"].as_str()), (Some("p0"), Some("post")), "{summary}");
                assert!(summary["last"]["body"].as_str().unwrap().starts_with("reply "), "{summary}");
            }
        }
        eprintln!("threads read: latest_only {latest_only}: {} of 12 in {bytes} B", kept.len());
    }

    // On `after`: only what moved; the rest unchanged.
    let head = replies[11];
    let new_reply = post(&hub, "late", &worker, json!({ "thread": roots[5], "body": "late news" }), true).await;
    let moved = read(&hub, now, &me, "board.read", json!({ "threads": [roots[0], roots[5]], "after": head, "latest_only": true })).await;
    assert_eq!(moved["threads"].as_array().unwrap().len(), 1, "{moved}");
    assert_eq!((moved["threads"][0]["root"]["seq"].as_u64(), moved["threads"][0]["last"]["seq"].as_u64()), (Some(roots[5]), Some(new_reply)), "{moved}");
    assert_eq!(moved["unchanged"], json!([roots[0]]), "{moved}");
    assert_eq!(moved["cursor"], json!(new_reply), "{moved}");

    // The member's read is whole: every thread, roots and all.
    let theirs = read(&hub, now, &owner_actor, "board.read", json!({ "project": project, "threads": roots, "latest_only": true })).await;
    assert_eq!(theirs["threads"].as_array().unwrap().len(), 12, "the member's is never paged");
    assert!(theirs["threads"][0]["root"]["body"].is_string());

    // One thread, its newest reply alone.
    let one = read(&hub, now, &me, "board.read", json!({ "thread": roots[5], "latest_only": true })).await;
    let posts: Vec<u64> = one["posts"].as_array().unwrap().iter().map(|p| p["seq"].as_u64().unwrap()).collect();
    assert_eq!(posts, [new_reply], "{one}");
    assert_eq!((one["root"]["seq"].as_u64(), one["more"].clone()), (Some(roots[5]), json!(true)), "{one}");
    assert!(one["next"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains(&format!("--before {new_reply}"))), "{one}");
    hub.stop().await;
}


/// P0-A1 Step 4: `latest_only` leaves bookkeeping notices out unless asked
/// (`notices: true`), one thread or several; `fields` pick each message's
/// keys of a header-only root and its last reply; a reply poll with
/// `latest_only` comes without the root it has.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn latest_only_leaves_notices_out_unless_asked_and_keeps_fields_and_drop_root() {
    let scratch = Scratch::new("latest-notices");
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
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "title": "Worker", "project": project }))).unwrap();
    let other = ThreadId::parse(&member.created("thread.create", json!({ "title": "Other", "project": project }))).unwrap();
    let me = Actor::Thread { thread: worker.clone() };
    // A task whose lease lapses: its thread gets the hub's notice after the
    // worker's reply.
    let seeded = member.done("board.task_create", json!({ "project": project, "channel": "dev/hub", "text": "Ship it", "lease": 60 }));
    let task = seeded["output"]["board"]["seq"].as_u64().unwrap_or_else(|| panic!("{seeded}"));
    let claim: pill_proto::BoardTaskClaim = serde_json::from_value(json!({ "seq": task })).unwrap();
    apply(&hub, "claim", me.clone(), pill_proto::Command::BoardTaskClaim(claim.clone())).await;
    let reply = post(&hub, "progress", &worker, json!({ "thread": task, "body": "Halfway there" }), true).await;
    clock.advance(120_000);
    apply(&hub, "reclaim", Actor::Thread { thread: other.clone() }, pill_proto::Command::BoardTaskClaim(claim)).await;
    let now = clock.advance(1_000);
    let whole = read(&hub, now, &me, "board.read", json!({ "thread": task, "view": "full" })).await;
    let notice = whole["posts"].as_array().unwrap().iter().find(|p| p["kind"] == "notice").unwrap_or_else(|| panic!("no notice: {whole}"))["seq"].as_u64().unwrap();
    assert!(notice > reply);

    // One thread: the worker's reply, the notice only when asked.
    let seqs = |v: &Value| v["posts"].as_array().unwrap().iter().map(|p| p["seq"].as_u64().unwrap()).collect::<Vec<_>>();
    let latest = read(&hub, now, &me, "board.read", json!({ "thread": task, "latest_only": true })).await;
    assert_eq!(seqs(&latest), [reply], "{latest}");
    assert_eq!(latest["root"]["seq"].as_u64(), Some(task), "a task's root always comes: {latest}");
    let with_notices = read(&hub, now, &me, "board.read", json!({ "thread": task, "latest_only": true, "notices": true })).await;
    assert_eq!(seqs(&with_notices), [notice], "{with_notices}");

    // Several: the same, each thread's root its header, `fields` held.
    let batch = read(&hub, now, &me, "board.read", json!({ "threads": [task], "latest_only": true, "fields": ["seq", "body"] })).await;
    let summary = &batch["threads"][0];
    assert_eq!((summary["last"]["seq"].as_u64(), summary["last"]["body"].as_str()), (Some(reply), Some("Halfway there")), "{batch}");
    let root_keys: Vec<&str> = summary["root"].as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(root_keys, ["seq"], "a header, then `fields`: {batch}");
    let batch = read(&hub, now, &me, "board.read", json!({ "threads": [task], "latest_only": true, "notices": true })).await;
    assert_eq!(batch["threads"][0]["last"]["seq"].as_u64(), Some(notice), "{batch}");
    assert_eq!(batch["threads"][0]["root"]["kind"], "task", "the root header says its kind: {batch}");

    // A plain thread polled with `latest_only` from its root on: no root again.
    let plain = post(&hub, "plain", &worker, json!({ "channel": "dev/notes", "body": "Notes" }), false).await;
    let first = post(&hub, "n1", &worker, json!({ "thread": plain, "body": "one" }), true).await;
    let second = post(&hub, "n2", &worker, json!({ "thread": plain, "body": "two" }), true).await;
    let polled = read(&hub, now, &me, "board.read", json!({ "thread": plain, "after": plain, "latest_only": true })).await;
    assert!(polled.get("root").is_none(), "{polled}");
    assert_eq!((seqs(&polled), polled["more"].clone()), (vec![second], json!(true)), "{polled}");
    assert!(first < second);
    hub.stop().await;
}

/// A thread read in pages (Pill Issue itm_01MABA9CWZG3JA2M8Z5H7RHQZA): a
/// page the `limit` filled says how many replies are past it and reads on
/// `--after` at once, replies sent with `reply_to` among them; one read for
/// its newest reply alone (`latest_only`) still waits on from it, and reads
/// the older ones back `--before` it, with no `after=` note.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_read_pages_on_through_its_replies_and_latest_only_reads_back() {
    let Started { _scratch, hub, mut member, t0, .. } = start("compact-board-pages").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "title": "Reviewer", "project": project }))).unwrap();
    let me = Actor::Thread { thread: worker.clone() };
    let now = t0 + 60_000;
    let root = post(&hub, "p-root", &worker, json!({ "channel": "gate/mm", "body": "Wave 2" }), false).await;
    let mut replies: Vec<u64> = Vec::new();
    for n in 0..4 {
        let mut args = json!({ "thread": root, "body": format!("reply {n}") });
        if let Some(last) = replies.last().filter(|_| n >= 2) {
            args["reply_to"] = json!(last);
        }
        replies.push(post(&hub, &format!("p-{n}"), &worker, args, true).await);
    }
    let last = *replies.last().unwrap();

    // Paged by `limit`: how many are left, and on at once; the end waits.
    let mut got = Vec::new();
    let mut after = None;
    loop {
        let mut args = json!({ "thread": root, "limit": 1 });
        if let Some(after) = after {
            args["after"] = json!(after);
        }
        let page = read(&hub, now, &me, "board.read", args).await;
        let seqs: Vec<u64> = page["posts"].as_array().unwrap().iter().map(|p| p["seq"].as_u64().unwrap()).collect();
        got.extend(seqs);
        let cursor = page["cursor"].as_u64().unwrap();
        if got.len() == replies.len() {
            assert_eq!(page["next"], json!([format!("pill board read {root} --after {last} --wait 10m")]), "{page}");
            assert!(page.get("note").is_none() && page.get("remaining").is_none(), "{page}");
            break;
        }
        let left = replies.len() - got.len();
        assert_eq!((page["more"].clone(), page["remaining"].clone()), (json!(true), json!(left)), "{page}");
        assert_eq!(page["next"], json!([format!("pill board read {root} --after {cursor}")]), "{page}");
        assert_eq!(page["note"], json!(format!("{left} more in this thread past this page: pass after={cursor} for them")), "{page}");
        after = Some(cursor);
    }
    assert_eq!(got, replies);

    // Its newest reply alone: older ones read back, no `after=` way on.
    for view in [None, Some("full")] {
        let mut args = json!({ "thread": root, "latest_only": true });
        if let Some(view) = view {
            args["view"] = json!(view);
        }
        let latest = read(&hub, now, &me, "board.read", args).await;
        assert_eq!(latest["posts"][0]["seq"], json!(last), "{latest}");
        assert_eq!(latest["more"], json!(true), "{latest}");
        assert_eq!(latest["next"], json!([format!("pill board read {root} --after {last} --wait 10m"), format!("pill board read {root} --before {last}")]), "{view:?}: {latest}");
        assert!(!latest["note"].as_str().unwrap_or_default().contains("after="), "{view:?}: {latest}");
        assert!(latest.get("remaining").is_none(), "{view:?}: {latest}");
    }
    hub.stop().await;
}

/// Hill-Climb Wave 19A: a thread's `board.search` is brief, under 4 KB and
/// read on by `next_before`, counting only what the thread may read; the
/// member's is whole and says nothing of a cut.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_board_search_pages_back_under_the_cap_and_the_members_is_whole() {
    use pill_proto::{BoardGrantSet, BoardPerm, Command, GrantPrincipal, ProjectId};
    let Started { _scratch, hub, mut member, owner, t0 } = start("compact-board-search").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "title": "Worker", "project": project }))).unwrap();
    let reader = ThreadId::parse(&member.created("thread.create", json!({ "title": "Reader", "project": project }))).unwrap();
    let me = Actor::Thread { thread: reader.clone() };
    let owner_actor = Actor::Member { member: owner.clone() };
    let now = t0 + 60_000;
    let grant = BoardGrantSet { project: ProjectId::parse(&project).unwrap(), principal: GrantPrincipal::Thread { thread: reader.clone() }, pattern: "secret/".into(), perms: vec![BoardPerm::Post], remove: false };
    apply(&hub, "grant", owner_actor.clone(), Command::BoardGrantSet(grant)).await;
    let body = |n: usize| format!("heron {n} {}", "x".repeat(6_000));
    let mut seen = Vec::new();
    let mut every = Vec::new();
    for n in 0..16 {
        // One in four where the reader may not look, the newest of them too.
        let hidden = n % 4 == 3;
        let channel = if hidden { "secret/plans" } else { "dev/hub" };
        let seq = post(&hub, &format!("post-{n}"), &worker, json!({ "channel": channel, "body": body(n) }), false).await;
        every.push(seq);
        if !hidden {
            seen.push(seq);
        }
    }
    seen.reverse();
    every.reverse();
    let seqs = |page: &Value| -> Vec<u64> { page["posts"].as_array().unwrap().iter().map(|p| p["seq"].as_u64().unwrap()).collect() };

    let mut got: Vec<u64> = Vec::new();
    let mut before = None;
    loop {
        let mut args = json!({ "query": "heron", "limit": 50 });
        if let Some(before) = before {
            args["before"] = json!(before);
        }
        let page = read(&hub, now, &me, "board.search", args).await;
        let bytes = page.to_string().len();
        assert!(bytes <= pill_hub::projection::AGENT_READ_BYTE_CAP, "{bytes} B");
        assert!(!page.to_string().contains("secret"), "{page}");
        page["posts"].as_array().unwrap().iter().for_each(|p| assert_lean(p, false));
        assert!(page["posts"].as_array().unwrap().iter().all(|p| p["body_truncated"] == true && p["body_bytes"].as_u64() > Some(6_000)), "{page}");
        let kept = seqs(&page);
        assert!(!kept.is_empty(), "{page}");
        got.extend(&kept);
        let left = seen.len() - got.len();
        if left == 0 {
            assert!(["more", "remaining", "next_before"].iter().all(|key| page.get(*key).is_none()), "{page}");
            break;
        }
        // Only what it may read is counted.
        assert_eq!((page["more"].clone(), page["remaining"].clone(), page["next_before"].clone()), (json!(true), json!(left), json!(kept.last())), "{page}");
        assert!(page["note"].as_str().unwrap().contains(&format!("pass before={}", kept.last().unwrap())), "{page}");
        before = kept.last().copied();
    }
    assert_eq!(got, seen, "each once, newest first");
    assert!(before.is_some(), "it was cut at least once");

    // The way to a cut body whole that the note gives.
    let one = read(&hub, now, &me, "board.read", json!({ "thread": seen[3], "after": seen[3] - 1, "view": "full" })).await;
    assert!(one["root"]["body"].as_str().unwrap().len() > 6_000, "{one}");

    // The member's: every post whole, none of the cut's words.
    let theirs = read(&hub, now, &owner_actor, "board.search", json!({ "project": project, "query": "heron", "limit": 50 })).await;
    assert_eq!(seqs(&theirs), every);
    let mut keys: Vec<&str> = theirs.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["next", "posts", "project", "query", "rev"], "{theirs}");
    for (post, n) in theirs["posts"].as_array().unwrap().iter().zip((0..16).rev()) {
        assert_eq!(post["body"], json!(body(n)));
        assert!(ENVELOPE.iter().filter(|key| **key != "hue").all(|key| post.get(*key).is_some()) && post["id"].is_string(), "{post}");
    }
    hub.stop().await;
}

/// Hill-Climb Wave 19A: a thread's `recall.search` over 8 KB is cut to its
/// best hits under it; one that fits, and any of the member's, is as it
/// was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_memory_search_is_held_under_its_cap_and_the_members_is_whole() {
    let Started { _scratch, hub, mut member, owner, t0 } = start("compact-recall-search").await;
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "title": "Worker", "project": project }))).unwrap();
    let reader = ThreadId::parse(&member.created("thread.create", json!({ "title": "Reader", "project": project }))).unwrap();
    let me = Actor::Thread { thread: reader.clone() };
    let owner_actor = Actor::Member { member: owner.clone() };
    let now = t0 + 60_000;
    for n in 0..30 {
        post(&hub, &format!("post-{n}"), &worker, json!({ "channel": "dev/hub", "body": format!("heron {n} {}", "said \"so\" ".repeat(100)) }), false).await;
    }
    post(&hub, "lone", &worker, json!({ "channel": "dev/hub", "body": "one lone bittern" }), false).await;
    let cap = pill_hub::registry::RECALL_SEARCH_BYTE_CAP;
    for limit in [None, Some(30)] {
        let mut args = json!({ "query": "heron", "project": "all" });
        if let Some(limit) = limit {
            args["limit"] = json!(limit);
        }
        let whole = read(&hub, now, &owner_actor, "recall.search", args.clone()).await;
        assert!(whole.to_string().len() > cap && whole.get("truncated").is_none() && whole.get("omitted").is_none(), "{} B", whole.to_string().len());
        assert!(whole["board"][0]["text"].is_string() && whole["board"][0]["source"].is_object(), "{whole}");
        let cut = read(&hub, now, &me, "recall.search", args).await;
        assert!(cut.to_string().len() <= cap, "{} B: `limit` never lifts it", cut.to_string().len());
        let (kept, all) = (cut["board"].as_array().unwrap(), whole["board"].as_array().unwrap());
        assert!(!kept.is_empty() && kept.len() < all.len(), "{cut}");
        assert!(kept.iter().zip(all).all(|(a, b)| a["seq"] == b["seq"]), "its best, in their order: {cut}");
        assert_eq!(cut["omitted"]["board"], json!(all.len() - kept.len()), "{cut}");
    }
    let args = json!({ "query": "bittern", "project": "all" });
    let its = read(&hub, now, &me, "recall.search", args.clone()).await;
    let theirs = read(&hub, now, &owner_actor, "recall.search", args).await;
    assert_eq!(its["board"], theirs["board"], "under the cap, a hit is whole");
    assert!(its.get("truncated").is_none() && its["board"][0]["text"].is_string(), "{its}");
    hub.stop().await;
}
