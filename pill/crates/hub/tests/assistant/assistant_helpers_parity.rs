//! The owner's own threads beside his assistant thread: a helper his
//! assistant starts outside any project, a run of a routine of his, and his
//! assistant thread before he has a contact to tag it with. Each is held
//! from threads of work in every read that holds the assistant's
//! conversations (`record.rows`, `threads.index`, `recall.search`) before
//! there is an owner's contact and once each is tagged his, and each reads
//! the owner's own, its parent too. A discussion his assistant opens in a
//! project stays that project's work.
//!
//! Run with `cargo test -p pill-hub --test assistant assistant_helpers_parity::`.

use crate::common;


use common::*;
use pill_hub::registry::{read as registry_read, ReadWith};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::transcript::{EntryBody, MessageFrom};
use pill_proto::wire::EntryFrame;
use pill_proto::*;
use serde_json::{json, Value};

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const MINUTE: i64 = 60_000;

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

fn said(thread: &ThreadId, seq: u64, at: i64, from: MessageFrom, words: &str) -> EntryFrame {
    EntryFrame {
        thread: thread.clone(),
        seq,
        at,
        block: seq,
        open: false,
        entry: Some(EntryBody::Message { from, text: words.to_owned(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }),
        detail: None,
        turn: None,
        ask: None,
        retract: false,
    }
}

/// Writes pieces straight into the hub's transcripts, as a node's would
/// be, and waits until they are on disk.
async fn write(hub: &Hub, pieces: Vec<EntryFrame>) {
    let node = NodeId::parse("nod_01JD0000000000000000000009").unwrap();
    for piece in pieces {
        let _ = hub.transcripts.take(&node, &piece);
        hub.transcripts.write(&node, piece).await;
    }
    hub.transcripts.flush().await;
}

fn register(thread: &ThreadId, title: &str) -> Command {
    Command::ThreadRegister(ThreadRegister { thread: Some(thread.clone()), title: title.into(), short_desc: format!("{title}, as it goes"), focus_paths: Some(Vec::new()), lineage_note: None, reason: None, expect_revision: None })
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

fn ids(answer: &Value, key: &str) -> Vec<String> {
    answer[key].as_array().unwrap_or_else(|| panic!("no {key}: {answer}")).iter().map(|hit| hit["thread"].as_str().unwrap_or_default().to_owned()).collect()
}

async fn row(hub: &Hub, thread: &ThreadId) -> Thread {
    let id = thread.clone();
    hub.record.read(move |store| Ok(store.find::<Thread>(id.as_str())?.expect("the thread"))).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owners_helpers_routine_runs_and_untagged_thread_are_held_from_work_in_every_read() {
    let t0 = 1_900_000_000_000;
    let Started { scratch: _scratch, hub, mut member, owner } = start("assistant-helpers-parity", t0).await;
    assistant_line(&hub, &owner).await;
    let me = Actor::Member { member: owner.clone() };
    let mine = hub.record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread"))).await.unwrap();
    let no_owner = hub.record.read(|store| Ok(store.all::<Contact>()?.into_iter().all(|c| c.tier() != Tier::Owner))).await.unwrap();
    assert!(no_owner, "the premise: no owner's contact yet");
    let books = member.created("project.create", json!({ "name": "Books" }));
    let ledger = ThreadId::parse(&member.created("thread.create", json!({ "title": "Ledger", "project": books }))).unwrap();
    let home = ThreadId::parse(&member.created("thread.create", json!({ "title": "Home plans", "harness": "a-harness" }))).unwrap();

    // His assistant, at work: a helper outside any project, and a
    // discussion it opens in a project.
    apply(&hub, "mine-turn", Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: mine.clone(), person_waiting: false, move_up_only_if_queued: false })).await;
    let helper: ThreadId = made(&apply(&hub, "helper", Actor::Hub, Command::HubHelperWanted(HelperWanted { id: None, parent: mine.clone(), title: "Look it up".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None })).await);
    let opened = DiscussionCreate { project: ProjectId::parse(&books).unwrap(), title: "Ship the release".into(), first_message: "ship it".into(), mentions: Vec::new(), from_thread: Some(mine.clone()) };
    let shipped: ThreadId = made(&apply(&hub, "discussion", Actor::Thread { thread: mine.clone() }, Command::DiscussionCreate(opened)).await);
    // A routine of his on his line, and its run.
    let bills = RoutineUpsert { routine: None, name: "Bill reminder".into(), owner: None, line: "imessage".into(), when: RoutineWhen::Manual, text: "Remind me to pay the bill".into(), on: true, model: None, harness: None, effort: None, target: None, to: None, speed: None };
    let routine: RoutineId = made(&apply(&hub, "routine", me.clone(), Command::AssistantRoutineUpsert(bills)).await);
    apply(&hub, "run", Actor::Hub, Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).await;
    let run: ThreadId = made(&apply(&hub, "run-thread", Actor::Routine { routine: routine.clone() }, Command::ThreadCreate(new_thread(None, "Bill reminder"))).await);
    for (thread, title) in [(&helper, "Heron helper"), (&run, "Heron reminder"), (&ledger, "Heron ledger"), (&home, "Heron home"), (&shipped, "Heron release")] {
        apply(&hub, &format!("register-{thread}"), me.clone(), register(thread, title)).await;
    }
    for (thread, held) in [(&helper, "premise: an untagged helper"), (&run, "premise: an untagged run")] {
        let row = row(&hub, thread).await;
        assert!(row.assistant.is_none() && row.project.is_none(), "{held}: {row:?}");
    }
    let now = t0 + 10 * MINUTE;
    let you = MessageFrom::Member { member: owner.clone() };
    for (n, thread) in [&mine, &helper, &run, &ledger, &home, &shipped].into_iter().enumerate() {
        write(&hub, vec![said(thread, 1, now - (9 - n as i64) * MINUTE, you.clone(), "The heron pond gate code is 5521")]).await;
    }
    let his = [mine.to_string(), helper.to_string(), run.to_string()];
    let work = [ledger.to_string(), home.to_string()];

    let with = ReadWith { now, transcripts: Some(&hub.transcripts), past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let as_thread = |thread: &ThreadId| connect_thread(&hub, thread, t0);
    let rows = |client: &mut Client| -> Vec<String> {
        let answer = client.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "threads", "limit": 1000 } }));
        assert_eq!(answer["ok"], true, "{answer}");
        answer["result"]["rows"].as_array().unwrap_or_else(|| panic!("{answer}")).iter().map(|row| row["id"].as_str().unwrap().to_owned()).collect()
    };
    // Every read a thread of work makes: none of his, all of the work.
    let check = |stage: &'static str| {
        let (hub, with, his, work) = (&hub, &with, his.clone(), work.clone());
        let (ledger, home, shipped) = (ledger.clone(), home.clone(), shipped.clone());
        async move {
            for reader in [&ledger, &home] {
                let actor = Actor::Thread { thread: reader.clone() };
                let mut client = as_thread(reader);
                let given = rows(&mut client);
                let index = registry_read(&hub.record, with, &actor, "threads.index", json!({ "all_projects": true, "limit": 200 })).await.unwrap();
                let listed = ids(&index, "threads");
                let found = registry_read(&hub.record, with, &actor, "recall.search", json!({ "query": "heron", "project": "all" })).await.unwrap();
                let (said, registered) = (ids(&found, "transcripts"), ids(&found, "threads"));
                for theirs in &his {
                    assert!(!given.contains(theirs), "{stage}: {reader} was given his {theirs} in record.rows");
                    assert!(!listed.contains(theirs), "{stage}: {reader} was given his {theirs} by threads.index: {index}");
                    assert!(!said.contains(theirs) && !registered.contains(theirs), "{stage}: {reader} found his {theirs}: {found}");
                }
                assert!(!found.to_string().contains("[Message assistant"), "{stage}: {reader}: {found}");
                for ours in &work {
                    assert!(given.contains(ours), "{stage}: {reader} is given {ours}, work");
                    assert!(said.contains(ours), "{stage}: {reader} finds {ours}, work: {found}");
                }
                let other = if reader == &ledger { &home } else { &ledger };
                assert!(listed.contains(&other.to_string()), "{stage}: {reader}'s index lists {other}: {index}");
            }
            // The discussion his assistant opened is the project's.
            let actor = Actor::Thread { thread: ledger.clone() };
            let index = registry_read(&hub.record, with, &actor, "threads.index", json!({ "limit": 200 })).await.unwrap();
            assert!(ids(&index, "threads").contains(&shipped.to_string()), "{stage}: the project lists its discussion: {index}");
            assert!(rows(&mut as_thread(&ledger)).contains(&shipped.to_string()), "{stage}");
        }
    };
    // His own read all of his own, the helper its parent too.
    let reads_his = |stage: &'static str| {
        let (hub, with, his) = (&hub, &with, his.clone());
        let (helper, run) = (helper.clone(), run.clone());
        async move {
            for reader in [&helper, &run] {
                let given = rows(&mut as_thread(reader));
                for theirs in his.iter().filter(|t| **t != reader.to_string()) {
                    assert!(given.contains(theirs), "{stage}: {reader} is held from his {theirs}");
                }
                let found = registry_read(&hub.record, with, &Actor::Thread { thread: reader.clone() }, "recall.search", json!({ "query": "heron", "project": "all" })).await.unwrap();
                let said = ids(&found, "transcripts");
                assert!(said.iter().any(|t| his.contains(t) && *t != reader.to_string()), "{stage}: {reader} finds his own: {found}");
            }
        }
    };

    check("before he has a contact").await;
    reads_his("before he has a contact").await;

    // He writes on his line: his contact is made, and what is his tagged his.
    apply(&hub, "owner-writes", Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", OWNER_PHONE), "Book the dentist", 2))).await;
    for thread in [&mine, &helper, &run] {
        let tag = row(&hub, thread).await.assistant.unwrap_or_else(|| panic!("{thread} is tagged his"));
        assert_eq!(tag.contact_tier, Tier::Owner, "{thread}");
    }
    assert!(row(&hub, &shipped).await.assistant.is_none(), "the project's discussion is never his");
    check("once tagged his").await;
    reads_his("once tagged his").await;
    hub.stop().await;
}
