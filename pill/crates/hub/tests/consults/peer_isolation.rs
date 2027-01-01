//! What a thread is held from stays held in every check the hub makes of
//! it, by one predicate: the owner's own (his assistant thread, a helper
//! of it outside any project, a run of his routine), tagged his or not yet,
//! is the owner's to the Assistant's reads (`assistant::asker`), to its
//! tools (`tools::caller_in`) and to the record's rows (its routines);
//! a peer question to a thread held from the asker reads, on the wire, as
//! one to an id that names no thread; the board's leases, schedules and
//! watches name no thread the reader may not see; and a notice is never
//! given past the thread that posted it: not past a sealed compartment's
//! work, whatever it is about, nor once its poster is gone, nor, about
//! nothing, past one of the owner's own conversations held from the reader.
//!
//! Run with `cargo test -p pill-hub --test consults peer_isolation::`.

use crate::common;


use common::*;
use pill_hub::registry::ReadWith;
use pill_hub::tools::{caller_in, AssistantCaller};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";

struct Started {
    scratch: Scratch,
    hub: Hub,
    member: Client,
    owner: MemberId,
}

async fn start(name: &str, t0: i64) -> Started {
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
    Started { scratch, hub, member, owner }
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

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The owner's iMessage line with the assistant on it, and a place for
/// threads to run at. No owner's contact is made: he has not written yet.
async fn assistant_line(hub: &Hub, owner: &MemberId) {
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..Default::default() },
    };
    apply(hub, "plugin", Actor::Hub, Command::HubPluginBuiltIn(plugin)).await;
    let me = Actor::Member { member: owner.clone() };
    let line = ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at("phone", OWNER_PHONE)), ..ChannelAdd::default() };
    apply(hub, "line", me.clone(), Command::ChannelAdd(line)).await;
    let place = PlaceAdd {
        region: None,
        reach: None,
        kind: PlaceKind::Node,
        id: None,
        keeps_idle: None,
        updates: None,
        provider: String::new(),
        name: "Here".into(),
        location: Where::Here,
        at_once: 4,
        when_full: WhenFull::Queue,
    };
    apply(hub, "place", me, Command::PlaceAdd(place)).await;
}

fn new_thread(project: Option<&ProjectId>, title: &str) -> ThreadCreate {
    ThreadCreate {
        id: None,
        project: project.cloned(),
        title: title.into(),
        ask: None,
        role: None,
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
    }
}

async fn row(hub: &Hub, thread: &ThreadId) -> Thread {
    let id = thread.clone();
    hub.record.read(move |store| Ok(store.find::<Thread>(id.as_str())?.expect("the thread"))).await.unwrap()
}

/// A client speaking as a thread, its token good.
fn as_thread(hub: &Hub, thread: &ThreadId, t0: i64) -> Client {
    connect_thread(hub, thread, t0)
}

fn ids_in(answer: &Value, key: &str, field: &str) -> Vec<String> {
    answer[key].as_array().unwrap_or_else(|| panic!("no {key}: {answer}")).iter().map(|row| row[field].as_str().unwrap_or_default().to_owned()).collect()
}

/// No id that names a thread.
fn ghost() -> ThreadId {
    ThreadId::parse("thr_01M9A5T4XQ0S44Q5BAK8ENDVZC").unwrap()
}

/// `#2731` M2 and N3: a helper the owner's assistant starts outside any
/// project, and a run of a routine of his, are his before there is an
/// owner's contact to tag them with, and once they are tagged: the
/// Assistant's reads take them as the owner (`assistant.routines.list`),
/// their tools are the owner's (`tools::caller_in`), and they are given
/// his routines in `record.rows`. Threads of work are none of that.
/// `#2641` P2-1 on the wire: a project's thread asking one of them a
/// question is answered exactly as one asking an id that names no thread.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owners_own_untagged_or_tagged_is_his_to_every_check_and_absent_to_work() {
    let t0 = 1_900_000_000_000;
    let Started { scratch: _scratch, hub, mut member, owner } = start("peer-isolation-owners-own", t0).await;
    assistant_line(&hub, &owner).await;
    let me = Actor::Member { member: owner.clone() };
    let mine = hub.record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread"))).await.unwrap();
    let books = member.created("project.create", json!({ "name": "Books" }));
    let ledger = ThreadId::parse(&member.created("thread.create", json!({ "title": "Ledger", "project": books }))).unwrap();
    let home = ThreadId::parse(&member.created("thread.create", json!({ "title": "Home plans", "harness": "a-harness" }))).unwrap();

    apply(&hub, "mine-turn", Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: mine.clone(), person_waiting: false, move_up_only_if_queued: false })).await;
    let helper: ThreadId = made(&apply(&hub, "helper", Actor::Hub, Command::HubHelperWanted(HelperWanted { id: None, parent: mine.clone(), title: "Look it up".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None })).await);
    let bills = RoutineUpsert { routine: None, name: "Bill reminder".into(), owner: None, line: "imessage".into(), when: RoutineWhen::Manual, text: "Remind me to pay the bill".into(), on: true, model: None, harness: None, effort: None, target: None, to: None, speed: None };
    let routine: RoutineId = made(&apply(&hub, "routine", me.clone(), Command::AssistantRoutineUpsert(bills)).await);
    apply(&hub, "run", Actor::Hub, Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).await;
    let run: ThreadId = made(&apply(&hub, "run-thread", Actor::Routine { routine: routine.clone() }, Command::ThreadCreate(new_thread(None, "Bill reminder"))).await);
    for thread in [&helper, &run] {
        let row = row(&hub, thread).await;
        assert!(row.assistant.is_none() && row.project.is_none(), "the premise: {thread} is untagged, outside any project: {row:?}");
    }

    let with = ReadWith { now: t0, transcripts: Some(&hub.transcripts), past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let check = |stage: &'static str| {
        let (hub, with, routine) = (&hub, &with, routine.clone());
        let (mine, helper, run, ledger, home) = (mine.clone(), helper.clone(), run.clone(), ledger.clone(), home.clone());
        async move {
            // The Assistant's tools and reads: the owner's, for each of his.
            for his in [&mine, &helper, &run] {
                let id = his.clone();
                let caller = hub.record.read(move |store| caller_in(store, &id)).await.unwrap();
                assert_eq!(caller, AssistantCaller::Owner, "{stage}: {his}'s tools");
                let listed = pill_hub::assistant::read(&hub.record, with, &Actor::Thread { thread: his.clone() }, "assistant.routines.list", json!({})).await;
                let listed = listed.unwrap_or_else(|why| panic!("{stage}: {his} is refused the assistant's routines: {why}"));
                assert!(ids_in(&listed, "routines", "id").contains(&routine.to_string()), "{stage}: {his}: {listed}");
            }
            for work in [&ledger, &home] {
                let id = work.clone();
                let caller = hub.record.read(move |store| caller_in(store, &id)).await.unwrap();
                assert_ne!(caller, AssistantCaller::Owner, "{stage}: {work} is work");
                let refused = pill_hub::assistant::read(&hub.record, with, &Actor::Thread { thread: work.clone() }, "assistant.routines.list", json!({})).await;
                assert!(refused.is_err(), "{stage}: {work} read the assistant's routines: {refused:?}");
            }
            // The record's rows: his routines, to his own alone.
            let routines = |thread: &ThreadId| {
                let answer = as_thread(hub, thread, t0).ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "routines", "limit": 1000 } }));
                assert_eq!(answer["ok"], true, "{answer}");
                answer["result"]["rows"].as_array().unwrap_or_else(|| panic!("{answer}")).iter().map(|r| r["id"].as_str().unwrap_or_default().to_owned()).collect::<Vec<_>>()
            };
            for his in [&helper, &run] {
                assert!(routines(his).contains(&routine.to_string()), "{stage}: {his} is held from his routine");
            }
            for work in [&ledger, &home] {
                assert!(!routines(work).contains(&routine.to_string()), "{stage}: {work} is given his routine");
            }
            // A question from a thread of work: no one is there.
            let ghost = ghost();
            let mut asker = as_thread(hub, &ledger, t0);
            let unknown = asker.cmd("thread.ask_peer", json!({ "thread": ghost, "text": "What is the gate code?" })).expect_err("no such thread");
            assert_eq!(unknown["rejected"]["why"], "not_found", "{stage}: {unknown}");
            let unknown = unknown.to_string().replace(ghost.as_str(), "thr_X");
            for his in [&mine, &helper, &run] {
                let refused = asker.cmd("thread.ask_peer", json!({ "thread": his, "text": "What is the gate code?" })).expect_err("held");
                assert_eq!(refused.to_string().replace(his.as_str(), "thr_X"), unknown, "{stage}: the ledger may tell {his} is there");
            }
            // His own ask each other.
            let mut his = as_thread(hub, &helper, t0);
            his.cmd("thread.ask_peer", json!({ "thread": mine, "text": "Which bill?" })).unwrap_or_else(|why| panic!("{stage}: the helper asks his assistant: {why}"));
        }
    };

    check("before he has a contact").await;
    apply(&hub, "owner-writes", Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", OWNER_PHONE), "Book the dentist", 2))).await;
    for thread in [&mine, &helper, &run] {
        let tag = row(&hub, thread).await.assistant.unwrap_or_else(|| panic!("{thread} is tagged his"));
        assert_eq!(tag.contact_tier, Tier::Owner, "{thread}");
    }
    check("once tagged his").await;
    hub.stop().await;
}

/// A schedule, a watch and a lease on `project`'s board, held by `thread`.
async fn hold(hub: &Hub, member: &mut Client, project: &str, thread: &ThreadId, n: u32) {
    let seeded = member.done("board.task_create", json!({ "project": project, "channel": format!("work/{n}"), "text": format!("Task {n}") }));
    let seq = seeded["output"]["board"]["seq"].as_u64().unwrap_or_else(|| panic!("no seq: {seeded}"));
    let by = Actor::Thread { thread: thread.clone() };
    let schedule: BoardScheduleArgs = serde_json::from_value(json!({ "body": "check the books", "wake_only": true, "in": 300 })).unwrap();
    apply(hub, &format!("schedule-{n}"), by.clone(), Command::BoardSchedule(schedule)).await;
    let watch: BoardWatchArgs = serde_json::from_value(json!({ "scope": "work/" })).unwrap();
    apply(hub, &format!("watch-{n}"), by.clone(), Command::BoardWatch(watch)).await;
    let claim: BoardTaskClaim = serde_json::from_value(json!({ "seq": seq })).unwrap();
    apply(hub, &format!("claim-{n}"), by, Command::BoardTaskClaim(claim)).await;
}

/// `#2731` N4: a project's thread reading its board's leases, schedules
/// and watches is never named one held by a thread it may not see (here an
/// open project's thread under a sealed parent, which straddles the
/// compartment). Its own project's, it is; the member is told all of them.
/// A straddler holds nothing on any project's board, its own included, so
/// the crossed thread's are from before it straddled: its parent starts
/// outside projects and is moved behind the wall after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_boards_leases_schedules_and_watches_name_no_thread_the_reader_may_not_see() {
    let t0 = 1_900_000_000_000;
    let Started { scratch: _scratch, hub, mut member, owner: _owner } = start("peer-isolation-board", t0).await;
    let books = member.created("project.create", json!({ "name": "Books" }));
    let vault = member.created("project.create", json!({ "name": "Vault" }));
    let sealed = member.created("compartment.create", json!({ "name": "Sealed", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let ledger = ThreadId::parse(&member.created("thread.create", json!({ "title": "Ledger", "project": books }))).unwrap();
    let audit = member.created("thread.create", json!({ "title": "Audit", "harness": "a-harness" }));
    let crossed = ThreadId::parse(&member.created("thread.create", json!({ "title": "Crossed", "project": books, "parent": { "thread": audit, "as": "helper" } }))).unwrap();

    // Each holds a schedule, a watch and a lease on the Books board.
    hold(&hub, &mut member, &books, &ledger, 1).await;
    hold(&hub, &mut member, &books, &crossed, 2).await;
    member.done("thread.move", json!({ "thread": audit, "project": vault }));

    let holders = |answer: &Value| -> [Vec<String>; 3] {
        [ids_in(&answer[0], "leases", "holder"), ids_in(&answer[1], "schedules", "by"), ids_in(&answer[2], "watches", "thread")]
    };
    let reads = ["board.leases", "board.schedules", "board.watches"];
    // The member: all of them.
    let all: Vec<Value> = reads.iter().map(|name| member.get("read", json!({ "name": name, "args": { "project": books } }))).collect();
    for (name, listed) in reads.iter().zip(holders(&Value::Array(all.clone()))) {
        assert!(listed.contains(&ledger.to_string()) && listed.contains(&crossed.to_string()), "the member is told both in {name}: {all:?}");
    }
    // The ledger: its own, never the crossed thread's.
    let mut client = as_thread(&hub, &ledger, t0);
    let its: Vec<Value> = reads
        .iter()
        .map(|name| {
            let answer = client.ask(json!({ "do": "read", "name": name, "args": {} }));
            assert_eq!(answer["ok"], true, "{name}: {answer}");
            answer["result"].clone()
        })
        .collect();
    for (name, listed) in reads.iter().zip(holders(&Value::Array(its.clone()))) {
        assert!(listed.contains(&ledger.to_string()), "the ledger is told its own in {name}: {its:?}");
        assert!(!listed.contains(&crossed.to_string()), "the ledger is told the crossed thread's in {name}: {its:?}");
    }
    let said = serde_json::to_string(&its).unwrap();
    assert!(!said.contains(crossed.as_str()) && !said.contains("Crossed"), "{said}");
    hub.stop().await;
}

/// The notices `thread` is given by `record.rows`, by id.
fn notices_of(hub: &Hub, thread: &ThreadId, t0: i64) -> Vec<String> {
    let answer = as_thread(hub, thread, t0).ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "notices", "limit": 1000 } }));
    assert_eq!(answer["ok"], true, "{answer}");
    ids_in(&answer["result"], "rows", "id")
}

/// `#5127` Minor 7, `#5221`: a notice is never given past the thread that
/// posted it. One a sealed compartment's work posts (its project's thread,
/// or a helper outside projects under it) is that compartment's whatever
/// it is about; naming an open thread or project, it is not posted at all
/// (strict two-way walls, `#7457` Lead 3 / `#7504` m4); and it stays so
/// once the member removes that work, a gone poster's notices being the
/// member's alone. One the owner's assistant thread posts about nothing is
/// the owner's own, held from work threads, while one it posts naming a
/// work thread or an open project reaches it. An open thread's notice
/// about nothing is still the workspace's, though never a sealed
/// thread's; a sealed thread sees the notice about itself from its own
/// helper. The member is given them all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_helpers_notice_about_nothing_is_not_the_workspaces() {
    let t0 = 1_900_000_000_000;
    let Started { scratch: _scratch, hub, mut member, owner } = start("peer-isolation-notices", t0).await;
    assistant_line(&hub, &owner).await;
    let mine = hub.record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread"))).await.unwrap();
    let books = ProjectId::parse(&member.created("project.create", json!({ "name": "Books" }))).unwrap();
    let ledger = ThreadId::parse(&member.created("thread.create", json!({ "title": "Ledger", "project": books, "harness": "a-harness" }))).unwrap();
    let vault = member.created("project.create", json!({ "name": "Vault" }));
    let sealed = member.created("compartment.create", json!({ "name": "Sealed", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let audit = ThreadId::parse(&member.created("thread.create", json!({ "title": "Audit", "project": vault, "harness": "a-harness" }))).unwrap();
    let digger = ThreadId::parse(&member.created("thread.create", json!({ "title": "Dig", "harness": "a-harness", "parent": { "thread": audit, "as": "helper" } }))).unwrap();
    let home = ThreadId::parse(&member.created("thread.create", json!({ "title": "Home plans", "harness": "a-harness" }))).unwrap();
    assert!(row(&hub, &digger).await.project.is_none(), "the premise: the helper is outside projects");

    let post = |n: &'static str, by: &ThreadId, thread: Option<&ThreadId>, project: Option<&ProjectId>| {
        let (hub, by, thread, project) = (&hub, by.clone(), thread.cloned(), project.cloned());
        async move {
            let notice = NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: format!("Notice {n}"), key: None, project, thread, supersedes: Vec::new() };
            made::<NoticeId>(&apply(hub, n, Actor::Thread { thread: by }, Command::NoticePost(notice)).await).to_string()
        }
    };
    // The sealed compartment's work: about nothing; its project's thread
    // about nothing; and about itself.
    let leaked = post("sealed-note", &digger, None, None).await;
    let audits = post("audit-note", &audit, None, None).await;
    let inside = post("inside-note", &digger, Some(&audit), None).await;
    let sealed_notices = [&leaked, &audits, &inside];
    // Naming an open thread or an open project, it is refused as no such
    // row, and nothing is posted.
    for (n, thread, project, kind, id) in [
        ("sealed-at-home", Some(home.clone()), None, RowKind::Thread, home.to_string()),
        ("sealed-at-books", None, Some(books.clone()), RowKind::Project, books.to_string()),
    ] {
        let notice = NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: format!("Notice {n}"), key: None, project, thread, supersedes: Vec::new() };
        let refused = hub.record.apply(Envelope::new(n, Actor::Thread { thread: digger.clone() }, Command::NoticePost(notice))).await;
        assert!(matches!(&refused, Err(Rejected::NotFound { row }) if row.kind == kind && row.id == id), "{n}: {refused:?}");
    }
    // An open thread's, about nothing.
    let open = post("open-note", &home, None, None).await;
    // The owner's assistant's: about nothing, and to Home and to Books.
    let owners = post("owners-note", &mine, None, None).await;
    let owners_home = post("owners-at-home", &mine, Some(&home), None).await;
    let owners_books = post("owners-at-books", &mine, None, Some(&books)).await;

    let check = |stage: &'static str| {
        let (hub, mine, home, ledger) = (&hub, mine.clone(), home.clone(), ledger.clone());
        let sealed_notices: Vec<String> = sealed_notices.iter().map(|n| (*n).clone()).collect();
        let (open, owners, owners_home, owners_books) = (open.clone(), owners.clone(), owners_home.clone(), owners_books.clone());
        async move {
            for thread in [&mine, &home, &ledger] {
                let seen = notices_of(hub, thread, t0);
                for notice in &sealed_notices {
                    assert!(!seen.contains(notice), "{stage}: {thread} is given the sealed compartment's {notice}: {seen:?}");
                }
                assert!(seen.contains(&open), "{stage}: {thread} is held from an open notice about nothing: {seen:?}");
            }
            let seen = notices_of(hub, &mine, t0);
            assert!(seen.contains(&owners), "{stage}: the owner's assistant is held from its own notice: {seen:?}");
            let seen = notices_of(hub, &home, t0);
            assert!(!seen.contains(&owners), "{stage}: Home is given the owner's notice about nothing: {seen:?}");
            assert!(seen.contains(&owners_home), "{stage}: Home is held from the owner's notice to it: {seen:?}");
            let seen = notices_of(hub, &ledger, t0);
            assert!(!seen.contains(&owners), "{stage}: the ledger is given the owner's notice about nothing: {seen:?}");
            assert!(seen.contains(&owners_books), "{stage}: the ledger is held from the owner's notice to Books: {seen:?}");
        }
    };
    let member_sees_all = |member: &mut Client, stage: &str| {
        let all = member.get("read", json!({ "name": "record.rows", "args": { "collection": "notices", "limit": 1000 } }));
        let all = ids_in(&all, "rows", "id");
        for notice in sealed_notices.iter().copied().chain([&open, &owners, &owners_home, &owners_books]) {
            assert!(all.contains(notice), "{stage}: the member is held from {notice}: {all:?}");
        }
    };

    check("while the sealed work is there").await;
    member_sees_all(&mut member, "while the sealed work is there");
    // The sealed thread: the notice about it, from its own helper; never
    // an open thread's about nothing.
    let seen = notices_of(&hub, &audit, t0);
    assert!(seen.contains(&inside), "the sealed thread is held from the notice about it: {seen:?}");
    assert!(!seen.contains(&open), "the sealed thread is given an open notice about nothing: {seen:?}");

    // The member removes the sealed thread, and its helper with it: what
    // they posted stays held.
    member.done("thread.remove", json!({ "thread": audit }));
    for gone in [&audit, &digger] {
        let id = gone.clone();
        let there = hub.record.read(move |store| Ok(store.find::<Thread>(id.as_str())?.is_some())).await.unwrap();
        assert!(!there, "the premise: {gone} is removed");
    }
    check("once the sealed work is removed").await;
    member_sees_all(&mut member, "once the sealed work is removed");
    hub.stop().await;
}

/// An answer with the id it names put aside. A refusal carries no
/// revision anywhere in it: one there would differ between answers and
/// could tell them apart, so it is asserted absent, never stripped.
fn as_words(answer: &Value, id: &str) -> String {
    fn unrevised(value: &Value) {
        match value {
            Value::Object(map) => {
                for key in ["rev", "revision"] {
                    assert!(!map.contains_key(key), "a refusal carries `{key}`: {value}");
                }
                map.values().for_each(unrevised);
            }
            Value::Array(items) => items.iter().for_each(unrevised),
            _ => {}
        }
    }
    unrevised(answer);
    answer.to_string().replace(id, "thr_X")
}

/// `#5967` S1 on the wire: `thread_register` is no oracle. An open
/// project's worker, a Home thread and an open project's Hive, each
/// through its own token (the path its tools take), registering a sealed
/// compartment's thread or the owner's assistant thread is answered word
/// for word as registering an id that names no thread, with fields good or
/// bad. What each may register, it still does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn registering_a_sealed_or_assistant_thread_reads_as_one_not_there() {
    let t0 = 1_900_000_000_000;
    let Started { scratch: _scratch, hub, mut member, owner } = start("peer-isolation-register", t0).await;
    assistant_line(&hub, &owner).await;
    let mine = hub.record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread"))).await.unwrap();
    let books = member.created("project.create", json!({ "name": "Books" }));
    // A thread made in a project with no role is a discussion with its Hive.
    let hive = ThreadId::parse(&member.created("thread.create", json!({ "title": "Hive", "project": books, "harness": "a-harness" }))).unwrap();
    let roles = member.get("rows", json!({ "kind": "role" }));
    let workhorse = roles
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["row"]["scope"]["project"] == books.as_str() && r["row"]["project_role"] == "workhorse"))
        .and_then(|r| r["row"]["id"].as_str())
        .expect("the project's Workhorse role")
        .to_owned();
    // The member picks no role: Hive starts the project's worker.
    let worker = ThreadId::parse(&as_thread(&hub, &hive, t0).created("thread.create", json!({ "title": "Ledger", "project": books, "role": workhorse, "harness": "a-harness" }))).unwrap();
    let home = ThreadId::parse(&member.created("thread.create", json!({ "title": "Home plans", "harness": "a-harness" }))).unwrap();
    let vault = member.created("project.create", json!({ "name": "Vault" }));
    let sealed = member.created("compartment.create", json!({ "name": "Sealed", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let secret = ThreadId::parse(&member.created("thread.create", json!({ "title": "Audit", "project": vault, "harness": "a-harness" }))).unwrap();

    let over = "d".repeat(MAX_REG_DESC_CHARS + 1);
    let shapes = |id: &ThreadId| {
        [
            ("well formed", json!({ "thread": id, "title": "Probe", "short_desc": "Is it there?" })),
            ("an empty title", json!({ "thread": id, "title": " ", "short_desc": "Is it there?" })),
            ("a description too long", json!({ "thread": id, "title": "Probe", "short_desc": over })),
        ]
    };
    let ghost = ghost();
    for (who, caller) in [("an open project's worker", &worker), ("a Home thread", &home), ("an open project's Hive", &hive)] {
        let mut client = as_thread(&hub, caller, t0);
        for (shape, gone) in shapes(&ghost) {
            let gone = client.cmd("thread.register", gone).expect_err("no such thread");
            assert_eq!(gone["rejected"]["why"], "not_found", "{who}, {shape}: {gone}");
            for (whose, kept) in [("a sealed thread", &secret), ("the owner's assistant", &mine)] {
                let (_, probe) = shapes(kept).into_iter().find(|(s, _)| *s == shape).unwrap();
                let refused = client.cmd("thread.register", probe).expect_err("not there to it");
                assert_eq!(as_words(&refused, kept.as_str()), as_words(&gone, ghost.as_str()), "{who} registering {whose}, {shape}");
                assert!(!refused.to_string().contains("Audit") && !refused.to_string().contains("not_allowed"), "{refused}");
            }
        }
    }
    // What each may register, it still does.
    let mut as_worker = as_thread(&hub, &worker, t0);
    as_worker.cmd("thread.register", json!({ "title": "Ledger", "short_desc": "Itself." })).unwrap_or_else(|why| panic!("the worker registers itself: {why}"));
    let mut as_hive = as_thread(&hub, &hive, t0);
    as_hive.cmd("thread.register", json!({ "thread": worker, "title": "Ledger", "short_desc": "By its Hive." })).unwrap_or_else(|why| panic!("Hive registers its project's thread: {why}"));
    let mut as_home = as_thread(&hub, &home, t0);
    as_home.cmd("thread.register", json!({ "title": "Home plans", "short_desc": "Itself." })).unwrap_or_else(|why| panic!("Home registers itself: {why}"));
    // A thread it sees but does not answer for: not allowed, as before.
    let refused = as_home.cmd("thread.register", json!({ "thread": worker, "title": "Ledger", "short_desc": "Not mine." })).expect_err("not its own");
    assert_eq!(refused["rejected"]["why"], "not_allowed", "{refused}");
    member.done("thread.register", json!({ "thread": secret, "title": "Audit", "short_desc": "By the member." }));
    hub.stop().await;
}
