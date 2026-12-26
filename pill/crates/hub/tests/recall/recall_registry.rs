//! Memory over the work registry, through the hub's socket: a thread is
//! found by words only an earlier revision of its registration held, with
//! its whole (title, short description) timeline; a project whose memory is
//! off is not searched or read; sealed compartments stay apart in Memory as
//! in the index; and reading a thread, or a question Memory answered, gives
//! each thread's timeline before its transcript.
//!
//! Run with `cargo test -p pill-hub --test recall recall_registry::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::Recalled;
use pill_hub::past::{origin_of, Past};
use pill_hub::registry::{read as registry_read, ReadWith};
use pill_proto::wire::{EntryFrame, SessionRow, SessionsFrame};
use pill_proto::transcript::EntryBody;
use pill_proto::{Actor, Command, MemberId, NodeId, RecalledFrom, ThreadId};
use serde_json::{json, Value};

const MINUTE: i64 = 60_000;

fn search(client: &mut Client, words: &str) -> Value {
    client.get("read", json!({ "name": "recall.search", "args": { "query": words } }))
}

fn found(answer: &Value) -> Vec<String> {
    answer["threads"].as_array().unwrap().iter().map(|hit| hit["thread"].as_str().unwrap().to_owned()).collect()
}

fn as_thread(hub: &Hub, thread: &str, now: i64) -> Client {
    connect_thread(hub, &ThreadId::parse(thread).unwrap(), now)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn memory_finds_a_thread_by_what_it_did_before_and_keeps_its_switches() {
    let scratch = Scratch::new("recall-registry");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    let books = member.created("project.create", json!({ "name": "Books" }));
    let payroll = member.created("project.create", json!({ "name": "Payroll" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));

    let parser = member.created("thread.create", json!({ "title": "Invoice parser", "project": books, "short_desc": "Parsing PDF invoices with pdfminer." }));
    let peer = member.created("thread.create", json!({ "title": "Peer", "project": books, "short_desc": "Watching the books." }));
    clock.set(t0 + 30 * MINUTE);
    member.done("thread.register", json!({ "thread": parser, "title": "CSV exporter", "short_desc": "Exporting ledgers to CSV." }));
    let sync = member.created("thread.create", json!({ "title": "Payroll sync", "project": payroll, "short_desc": "Syncing payroll with the pdfminer banks." }));
    let secret = member.created("thread.create", json!({ "title": "Client A invoices", "project": client_a, "short_desc": "Sealed invoices, read with pdfminer." }));

    // Words only the first revision held still find the thread, with the
    // revision they were in and the whole timeline, oldest first.
    let hits = search(&mut member, "pdfminer");
    let mut all = found(&hits);
    all.sort();
    let mut want = vec![parser.clone(), sync.clone(), secret.clone()];
    want.sort();
    assert_eq!(all, want, "the member's Memory finds every remembered thread");
    let hit = hits["threads"].as_array().unwrap().iter().find(|hit| hit["thread"] == parser).expect("found by its first revision");
    assert_eq!(hit["matched"]["seq"], 1);
    assert_eq!(hit["matched"]["title"], "Invoice parser");
    assert!(hit["snippet"].as_str().unwrap().contains("[pdfminer]"), "{hit}");
    let timeline: Vec<(&str, &str)> = hit["timeline"].as_array().unwrap().iter().map(|r| (r["title"].as_str().unwrap(), r["short_desc"].as_str().unwrap())).collect();
    assert_eq!(timeline, [("Invoice parser", "Parsing PDF invoices with pdfminer."), ("CSV exporter", "Exporting ledgers to CSV.")]);
    assert_eq!(hit["registration"]["current"]["title"], "CSV exporter");
    assert_eq!(hit["registration"]["lineage"]["root"], parser);
    assert_eq!(hits["sessions"], json!([]), "no past sessions on this hub");

    // A thread in an open project sees no sealed thread in Memory either;
    // a sealed one only its own compartment's.
    let now = t0 + 30 * MINUTE;
    let mut open = as_thread(&hub, &peer, now);
    let seen = found(&search(&mut open, "pdfminer"));
    assert!(seen.contains(&parser) && !seen.contains(&secret), "{seen:?}");
    let mut inside = as_thread(&hub, &secret, now);
    assert_eq!(found(&search(&mut inside, "pdfminer")), std::slice::from_ref(&secret));
    let refused = inside.ask(json!({ "do": "read", "name": "recall.read", "args": { "thread": parser } }));
    assert_eq!(refused["ok"], false, "{refused}");
    // A thread of an open project under a sealed parent sees neither side
    // in Memory: no sealed thread, and no open one it could carry across.
    let crossed = member.created("thread.create", json!({ "title": "Crossed", "project": books, "short_desc": "Crossing over.", "parent": { "thread": secret, "as": "helper" } }));
    let mut crossing = as_thread(&hub, &crossed, now);
    for words in ["pdfminer", "invoices", "exporting", "watching"] {
        let answer = search(&mut crossing, words);
        assert!(found(&answer).is_empty(), "{words}: {answer}");
    }
    for thread in [&secret, &parser, &peer] {
        let read = crossing.ask(json!({ "do": "read", "name": "recall.read", "args": { "thread": thread } }));
        assert_eq!(read["ok"], false, "{read}");
    }

    // Memory off for Payroll: its registrations are not found or read.
    let asked = member.done("project.set_memory", json!({ "project": payroll, "on": false }));
    let ask = asked["output"]["ask"]["id"].as_str().expect("turning memory off is asked").to_owned();
    member.done("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "through": "the app" }));
    let after = found(&search(&mut member, "pdfminer"));
    assert!(!after.contains(&sync) && after.contains(&parser), "{after:?}");
    assert!(found(&search(&mut member, "payroll")).is_empty());
    let off = member.ask(json!({ "do": "read", "name": "recall.read", "args": { "thread": sync } }));
    assert_eq!(off["ok"], false, "{off}");
    assert!(off["error"].as_str().unwrap_or_default().contains("memory is off"), "{off}");
    // The index is not Memory: the registry still lists it.
    let listed = member.get("read", json!({ "name": "threads.index", "args": { "project": payroll } }));
    assert_eq!(listed["threads"][0]["thread"], sync);

    // Reading a thread: its timeline first, then its transcript.
    let read = member.get("read", json!({ "name": "recall.read", "args": { "thread": parser } }));
    let one = &read["threads"][0];
    assert_eq!(one["thread"], parser);
    assert_eq!(one["timeline"].as_array().unwrap().len(), 2);
    assert_eq!(one["timeline"][0]["title"], "Invoice parser");
    assert_eq!(one["work_history"]["history"][1]["title"], "CSV exporter");
    assert!(one["transcript"].is_array());
    let keys: Vec<&String> = one.as_object().unwrap().keys().collect();
    let at = |k: &str| keys.iter().position(|key| key.as_str() == k).unwrap();
    assert!(at("timeline") < at("transcript"), "the timeline comes before the transcript: {keys:?}");

    // A question Memory answered: each thread it came from, timeline first;
    // one of a project whose memory is off is withheld, not read.
    let by = Actor::Member { member: MemberId::parse(&owner).unwrap() };
    let from = |thread: &str| RecalledFrom::Thread { thread: ThreadId::parse(thread).unwrap(), from_seq: None, to_seq: None };
    let recalled = Command::HubRecalled(Recalled {
        id: None,
        question: "Which thread worked on invoices?".into(),
        by,
        answer: "The invoice parser, now the CSV exporter.".into(),
        from: vec![from(&parser), from(&sync)],
    });
    let applied = hub.record.hub("recalled-1", recalled).await;
    let recall = match applied {
        Ok(applied) => match applied.output {
            pill_proto::Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        },
        // Memory refuses an answer from a project whose memory is off.
        Err(why) => {
            assert!(why.to_string().contains("memory is off"), "{why}");
            let only = Command::HubRecalled(Recalled {
                id: None,
                question: "Which thread worked on invoices?".into(),
                by: Actor::Member { member: MemberId::parse(&owner).unwrap() },
                answer: "The invoice parser, now the CSV exporter.".into(),
                from: vec![from(&parser)],
            });
            match hub.record.hub("recalled-2", only).await.unwrap().output {
                pill_proto::Output::Created { row } => row.id,
                other => panic!("{other:?}"),
            }
        }
    };
    let answered = member.get("read", json!({ "name": "recall.read", "args": { "recall": recall } }));
    assert_eq!(answered["recall"]["question"], "Which thread worked on invoices?");
    assert_eq!(answered["threads"][0]["thread"], parser);
    assert_eq!(answered["threads"][0]["timeline"][0]["short_desc"], "Parsing PDF invoices with pdfminer.");
    // A thread reads only the answers to its own questions.
    let theirs = open.ask(json!({ "do": "read", "name": "recall.read", "args": { "recall": recall } }));
    assert_eq!(theirs["ok"], false, "{theirs}");
    hub.stop().await;
}

struct Started {
    _scratch: Scratch,
    clock: Arc<ManualClock>,
    hub: Hub,
    member: Client,
    owner: String,
}

async fn start(name: &str, t0: i64) -> Started {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    Started { _scratch: scratch, clock, hub, member, owner }
}

/// Turns a project's memory off, through the ask it raises.
fn memory_off(member: &mut Client, project: &str) {
    let asked = member.done("project.set_memory", json!({ "project": project, "on": false }));
    let ask = asked["output"]["ask"]["id"].as_str().expect("turning memory off is asked").to_owned();
    member.done("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "through": "the app" }));
}

fn said(thread: &ThreadId, seq: u64, at: i64, words: &str) -> EntryFrame {
    EntryFrame {
        thread: thread.clone(),
        seq,
        at,
        block: seq,
        open: false,
        entry: Some(EntryBody::Text { text: words.to_owned() }),
        detail: None,
        turn: None,
        ask: None,
        retract: false,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn memory_switched_back_on_reads_only_what_came_after() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, clock, hub, mut member, .. } = start("recall-since", t0).await;
    let books = member.created("project.create", json!({ "name": "Books" }));
    let ledger = member.created("thread.create", json!({ "title": "Old ledger", "project": books, "short_desc": "Reconciling the zebu accounts." }));
    let id = ThreadId::parse(&ledger).unwrap();
    let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
    let write = |pieces: Vec<EntryFrame>| {
        let transcripts = hub.transcripts.clone();
        let node = node.clone();
        async move {
            for piece in pieces {
                let _ = transcripts.take(&node, &piece);
                transcripts.write(&node, piece).await;
            }
            transcripts.flush().await;
        }
    };
    // Said before memory went off: three pieces.
    write((1..=3).map(|seq| said(&id, seq, t0 + MINUTE + seq as i64, "before the switch")).collect()).await;

    clock.set(t0 + 10 * MINUTE);
    memory_off(&mut member, &books);
    clock.set(t0 + 20 * MINUTE);
    member.done("project.set_memory", json!({ "project": books, "on": true }));
    let project = member.get("read", json!({ "name": "threads.index", "args": { "project": books } }));
    assert_eq!(project["threads"][0]["thread"], ledger);

    // After it came on again: a new revision and two pieces.
    clock.set(t0 + 30 * MINUTE);
    member.done("thread.register", json!({ "thread": ledger, "title": "New ledger", "short_desc": "Closing the quarter's books." }));
    write((4..=5).map(|seq| said(&id, seq, t0 + 30 * MINUTE + seq as i64, "after the switch")).collect()).await;

    // Only what came after is read: a page of two is the two after, not
    // two from before.
    let read = member.get("read", json!({ "name": "recall.read", "args": { "thread": ledger, "limit": 2 } }));
    let one = &read["threads"][0];
    let seqs: Vec<u64> = one["transcript"].as_array().unwrap().iter().map(|p| p["seq"].as_u64().unwrap()).collect();
    assert_eq!(seqs, [4, 5], "{one}");
    let timeline: Vec<&str> = one["timeline"].as_array().unwrap().iter().map(|r| r["title"].as_str().unwrap()).collect();
    assert_eq!(timeline, ["New ledger"], "{one}");
    assert_eq!(one["work_history"]["history"].as_array().unwrap().len(), 1);
    // A page from the start reads only those after, too.
    let all = member.get("read", json!({ "name": "recall.read", "args": { "thread": ledger, "from_seq": 1 } }));
    let seqs: Vec<u64> = all["threads"][0]["transcript"].as_array().unwrap().iter().map(|p| p["seq"].as_u64().unwrap()).collect();
    assert_eq!(seqs, [4, 5]);
    let text = all.to_string();
    assert!(!text.contains("before the switch") && !text.contains("zebu"), "{text}");
    // Words only the withheld revision held find nothing; the new ones do.
    assert!(found(&search(&mut member, "zebu")).is_empty());
    let hits = search(&mut member, "quarter");
    assert_eq!(found(&hits), std::slice::from_ref(&ledger));
    assert_eq!(hits["threads"][0]["timeline"].as_array().unwrap().len(), 1);
    // The registry itself still holds every revision.
    let index = member.get("read", json!({ "name": "threads.index", "args": { "project": books } }));
    assert_eq!(index["threads"][0]["history_total"], 2);
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_past_session_found_brings_the_thread_that_went_on_from_it() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, clock, hub, mut member, owner } = start("recall-past", t0).await;
    let past = Past::open(&_scratch.dir.join("past.db")).unwrap();
    let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
    let row = SessionRow { id: "abc".into(), version: 1, title: "Old invoice work".into(), first: "Parse the zebra invoices".into(), changed: t0, ..Default::default() };
    past.take(&node, &SessionsFrame { source: "/sessions".into(), rows: vec![row], bodies: None }).unwrap();
    let books = member.created("project.create", json!({ "name": "Books" }));
    let from = origin_of(&node, "/sessions", "abc");
    let thread = member.created("thread.create", json!({ "title": "Went on", "project": books, "origin": { "kind": "import", "from": from }, "short_desc": "Carrying on the zebra invoices." }));
    clock.set(t0 + 30 * MINUTE);
    member.done("thread.register", json!({ "thread": thread, "title": "Went further", "short_desc": "Now on the exporter." }));

    let me = Actor::Member { member: MemberId::parse(&owner).unwrap() };
    let with = ReadWith { now: t0 + 30 * MINUTE, transcripts: None, past: Some(&past), places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let answer = registry_read(&hub.record, &with, &me, "recall.search", json!({ "query": "zebra" })).await.unwrap();
    let sessions = answer["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 1, "{answer}");
    assert_eq!(sessions[0]["id"], "abc");
    let went_on = &sessions[0]["thread"];
    assert_eq!(went_on["thread"], thread, "{answer}");
    let timeline: Vec<&str> = went_on["work_history"]["history"].as_array().unwrap().iter().map(|r| r["title"].as_str().unwrap()).collect();
    assert_eq!(timeline, ["Went on", "Went further"]);
    assert_eq!(went_on["work_history"]["current"]["short_desc"], "Now on the exporter.");
    // A thread of work (not a contact's conversation) is shown imported
    // past sessions too: here its own project's, with the thread that went
    // on from it, and a pointer `recall.read` opens it by.
    let asker = Actor::Thread { thread: ThreadId::parse(&thread).unwrap() };
    let theirs = registry_read(&hub.record, &with, &asker, "recall.search", json!({ "query": "zebra" })).await.unwrap();
    let sessions = theirs["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 1, "{theirs}");
    assert_eq!(sessions[0]["thread"]["thread"], thread, "{theirs}");
    assert_eq!(sessions[0]["session"], json!({ "node": node, "source": "/sessions", "id": "abc" }), "{theirs}");

    // Memory off for its project: neither searched nor read, by the
    // member or by a thread, as its live threads are not.
    memory_off(&mut member, &books);
    let answer = registry_read(&hub.record, &with, &me, "recall.search", json!({ "query": "zebra" })).await.unwrap();
    assert_eq!(answer["sessions"], json!([]), "{answer}");
    assert!(found(&answer).is_empty(), "{answer}");
    let pointer = json!({ "node": node, "source": "/sessions", "id": "abc" });
    assert!(registry_read(&hub.record, &with, &me, "recall.read", json!({ "session": pointer })).await.is_err(), "nor read by the member");
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_outsider_moves_a_sealed_discussion_out_to_read_it() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, clock: _clock, hub, mut member, .. } = start("recall-sealed-move", t0).await;
    let books = member.created("project.create", json!({ "name": "Books" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let secret = member.created("thread.create", json!({ "title": "Client A ledger", "project": client_a, "short_desc": "Reconciling the okapi accounts." }));
    member.done("thread.register", json!({ "thread": secret, "title": "Client A close", "short_desc": "Closing the okapi quarter." }));
    let outsider = member.created("thread.create", json!({ "title": "Outsider", "project": books, "short_desc": "Watching the books." }));
    let id = ThreadId::parse(&secret).unwrap();
    let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
    for seq in 1..=3 {
        let piece = said(&id, seq, t0 + MINUTE + seq as i64, "the sealed okapi figures");
        let _ = hub.transcripts.take(&node, &piece);
        hub.transcripts.write(&node, piece).await;
    }
    hub.transcripts.flush().await;

    let now = t0 + 2 * MINUTE;
    let mut open = as_thread(&hub, &outsider, now);
    // The outsider does not see the sealed discussion: it cannot move it
    // out of its project, nor into its own, and is told it is not there
    // (`#5942 N3`).
    for to in [json!(null), json!(books)] {
        let mut args = json!({ "thread": secret });
        if !to.is_null() {
            args["project"] = to;
        }
        let refused = open.cmd("thread.move", args).unwrap_err();
        assert_eq!(refused["rejected"]["why"], "not_found", "{refused}");
        assert_eq!(refused["rejected"]["row"]["id"], secret, "{refused}");
    }
    // Even the discussion itself does not take its history out of the
    // sealed compartment: only the member does.
    let mut inside = as_thread(&hub, &secret, now);
    let refused = inside.cmd("thread.move", json!({ "thread": secret })).unwrap_err();
    assert_eq!(refused["rejected"]["why"], "members_only", "{refused}");
    let (row, _) = member.thread(&secret);
    assert_eq!(row["project"], client_a, "it stayed sealed: {row}");

    // So nothing of it reaches the outsider: not its work history in the
    // index, not its transcript in Memory.
    let seen = open.get("read", json!({ "name": "threads.index", "args": { "all_projects": true } }));
    assert!(!seen.to_string().contains("okapi") && !seen.to_string().contains(&secret), "{seen}");
    let read = open.ask(json!({ "do": "read", "name": "recall.read", "args": { "thread": secret, "from_seq": 0 } }));
    assert_eq!(read["ok"], false, "{read}");
    assert!(!read.to_string().contains("okapi"), "{read}");
    assert!(found(&search(&mut open, "okapi")).is_empty());
    hub.stop().await;
}

/// `recall.read` gives 15 transcript pieces when it names no `limit`, and
/// says where the next page starts (`next_from_seq`) while there is more;
/// a `limit` named, or `to_seq`, is kept, and the last page says nothing
/// more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recall_read_gives_a_short_page_and_says_where_the_next_starts() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, .. } = start("recall-read-pages", t0).await;
    let books = member.created("project.create", json!({ "name": "Books" }));
    let ledger = member.created("thread.create", json!({ "title": "Ledger", "project": books, "short_desc": "Reconciling the accounts." }));
    let id = ThreadId::parse(&ledger).unwrap();
    let node = NodeId::parse("nod_01JD0000000000000000000001").unwrap();
    for seq in 1..=20 {
        let piece = said(&id, seq, t0 + MINUTE + seq as i64, &format!("piece {seq}"));
        let _ = hub.transcripts.take(&node, &piece);
        hub.transcripts.write(&node, piece).await;
    }
    hub.transcripts.flush().await;
    let seqs = |read: &Value| -> Vec<u64> { read["threads"][0]["transcript"].as_array().unwrap().iter().map(|p| p["seq"].as_u64().unwrap()).collect() };

    let first = member.get("read", json!({ "name": "recall.read", "args": { "thread": ledger } }));
    assert_eq!(seqs(&first), (1..=15).collect::<Vec<u64>>(), "{first}");
    assert_eq!(first["threads"][0]["next_from_seq"], 16, "{first}");
    // A one-thread read cut by its count says where to read on at the top
    // too, as one cut by the byte cap does; a thread's brief page alike.
    assert_eq!(first["next_from_seq"], 16, "{first}");
    assert!(first["note"].as_str().is_some_and(|note| note.contains("from_seq=16")), "{first}");
    let reader = member.created("thread.create", json!({ "title": "Reader", "project": books }));
    let mut agent = as_thread(&hub, &reader, t0 + 10 * MINUTE);
    let brief = agent.get("read", json!({ "name": "recall.read", "args": { "thread": ledger } }));
    assert_eq!(seqs(&brief), (1..=15).collect::<Vec<u64>>(), "{brief}");
    assert!(brief.to_string().len() <= 4_096 && brief.get("truncated").is_none(), "under the byte cap: {brief}");
    assert_eq!((brief["view"].clone(), brief["threads"][0]["next_from_seq"].clone(), brief["next_from_seq"].clone()), (json!("brief"), json!(16), json!(16)), "{brief}");
    assert!(brief["note"].as_str().is_some_and(|note| note.contains("from_seq=16")), "{brief}");
    let rest = member.get("read", json!({ "name": "recall.read", "args": { "thread": ledger, "from_seq": 16 } }));
    assert_eq!(seqs(&rest), (16..=20).collect::<Vec<u64>>());
    assert!(rest["threads"][0].get("next_from_seq").is_none(), "{rest}");
    assert!(rest.get("next_from_seq").is_none() && rest.get("note").is_none(), "{rest}");

    let named = member.get("read", json!({ "name": "recall.read", "args": { "thread": ledger, "limit": 40 } }));
    assert_eq!(seqs(&named).len(), 20);
    assert!(named["threads"][0].get("next_from_seq").is_none(), "{named}");
    let ranged = member.get("read", json!({ "name": "recall.read", "args": { "thread": ledger, "from_seq": 3, "to_seq": 6, "limit": 4 } }));
    assert_eq!(seqs(&ranged), [3, 4, 5, 6]);
    assert!(ranged["threads"][0].get("next_from_seq").is_none(), "the range asked for ends there: {ranged}");
    hub.stop().await;
}
