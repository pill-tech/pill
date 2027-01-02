//! Outward actions end to end: a project's worker records one through its
//! own socket (`outward.record`), and at once, with no transcript indexed,
//! the owner's assistant thread and a run of a routine of his list it
//! (`outward.list`) and Memory finds it by its correlation ids
//! (`recall.search`, `recall.ask`). Never a sealed project's or one whose
//! memory is off, and a sealed project and a missing one read alike. A
//! project's thread sees its own project's alone.
//!
//! Run with `cargo test -p pill-hub --test assistant outward_actions::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_hub::registry::{read as registry_read, ReadWith};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;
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

/// A thread's own socket, as its tools reach the hub.
fn as_thread(hub: &Hub, thread: &ThreadId, t0: i64) -> Client {
    let token = hub.tokens.for_thread(thread, t0).unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "thread", "token": token }));
    wait("the thread's token to be good", Duration::from_secs(10), || (client.ask(json!({ "do": "read", "name": "hub.status", "args": {} }))["ok"] == true).then_some(()));
    client
}

fn read_ok(client: &mut Client, name: &str, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    assert_eq!(answer["ok"], true, "{name}: {answer}");
    answer["result"].clone()
}

fn refusal(client: &mut Client, name: &str, args: Value) -> String {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    assert_eq!(answer["ok"], false, "{name} was not refused: {answer}");
    answer.to_string()
}

fn command(client: &mut Client, name: &str, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "command", "name": name, "args": args }));
    assert_eq!(answer["ok"], true, "{name}: {answer}");
    answer
}

fn ids(listed: &Value, key: &str) -> Vec<String> {
    listed[key].as_array().unwrap_or_else(|| panic!("{key}: {listed}")).iter().map(|a| a["id"].as_str().unwrap_or_default().to_owned()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_outward_action_is_listed_and_recalled_at_once_and_never_across_a_sealed_compartment() {
    let t0 = 1_900_000_000_000;
    let Started { scratch: _scratch, hub, mut member, owner } = start("outward-actions", t0).await;
    assistant_line(&hub, &owner).await;
    let me = Actor::Member { member: owner.clone() };
    let mine = hub.record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread"))).await.unwrap();
    let sweep = RoutineUpsert { routine: None, name: "Inbox triage".into(), owner: None, line: "imessage".into(), when: RoutineWhen::Manual, text: "Sort the inbox".into(), on: true, model: None, harness: None, effort: None, target: None, to: None, speed: None };
    let routine: RoutineId = made(&apply(&hub, "routine", me.clone(), Command::AssistantRoutineUpsert(sweep)).await);
    apply(&hub, "run", Actor::Hub, Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).await;
    let run: ThreadId = made(&apply(&hub, "run-thread", Actor::Routine { routine: routine.clone() }, Command::ThreadCreate(new_thread(None, "Inbox triage"))).await);
    let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let quiet = ProjectId::parse(&member.created("project.create", json!({ "name": "Quiet" }))).unwrap();
    let vault = ProjectId::parse(&member.created("project.create", json!({ "name": "Client books" }))).unwrap();
    let sealed: CompartmentId = made(&apply(&hub, "compartment", me.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })).await);
    apply(&hub, "seal", me.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) })).await;
    let off = apply(&hub, "quiet", me.clone(), Command::ProjectSetMemory(ProjectSetMemory { project: quiet.clone(), on: false, from_start: false })).await;
    if let Output::Raised { ask } = &off.output {
        apply(&hub, "quiet-yes", me.clone(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None })).await;
    }
    // Each project's worker pays with the same card, through its own socket.
    let mut workers = Vec::new();
    let mut recorded = Vec::new();
    for (n, project) in [&launch, &quiet, &vault].into_iter().enumerate() {
        let worker: ThreadId = made(&apply(&hub, &format!("worker-{n}"), me.clone(), Command::ThreadCreate(new_thread(Some(project), "Print run"))).await);
        let mut client = as_thread(&hub, &worker, t0);
        let answer = command(&mut client, "outward.record", json!({ "kind": "payment", "counterparty": format!("Example Print {n}"), "references": [format!("INV-90{n}"), "4242"], "summary": format!("Paid print deposit {n}") }));
        let id = answer.to_string().split("oac_").nth(1).map(|rest| format!("oac_{}", &rest[..26])).unwrap_or_else(|| panic!("{answer}"));
        recorded.push(id);
        workers.push(worker);
    }
    let (banner, hushed, kept) = (&recorded[0], &recorded[1], &recorded[2]);
    let ghost = ProjectId::parse("prj_01JD0000000000000000000000").unwrap();
    let with = ReadWith { now: t0 + 1_000, transcripts: Some(&hub.transcripts), past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };

    for (who, thread) in [("his assistant", &mine), ("his routine's run", &run)] {
        let mut client = as_thread(&hub, thread, t0);
        let listed = read_ok(&mut client, "outward.list", json!({}));
        assert_eq!(ids(&listed, "actions"), vec![banner.clone()], "{who}: {listed}");
        assert_eq!(listed["actions"][0]["project_name"], "Spring launch", "{who}: {listed}");
        let found = read_ok(&mut client, "outward.list", json!({ "query": "inv-900" }));
        assert_eq!(found["total"], 1, "{who}: {found}");
        // Sealed and missing read alike.
        let sealed_said = refusal(&mut client, "outward.list", json!({ "project": vault })).replace(vault.as_str(), "<id>");
        let missing_said = refusal(&mut client, "outward.list", json!({ "project": ghost })).replace(ghost.as_str(), "<id>");
        assert_eq!(sealed_said, missing_said, "{who}");
        // Memory finds it by its ids at once: no transcript was written.
        let actor = Actor::Thread { thread: thread.clone() };
        for query in ["4242", "INV-900", "Example Print"] {
            let recalled = registry_read(&hub.record, &with, &actor, "recall.search", json!({ "query": query, "project": "all" })).await.unwrap();
            assert_eq!(ids(&recalled, "outward"), vec![banner.clone()], "{who}, {query}: {recalled}");
            let said = recalled.to_string();
            assert!(!said.contains(hushed.as_str()) && !said.contains(kept.as_str()) && !said.contains("Client books"), "{who}, {query}: {recalled}");
        }
        let asked = registry_read(&hub.record, &with, &actor, "recall.ask", json!({ "question": "Which payment used the card ending 4242?", "project": "all" })).await.unwrap();
        assert_eq!(ids(&asked, "outward"), vec![banner.clone()], "{who}: {asked}");
        let evidence = asked["evidence"].as_array().unwrap();
        let piece = evidence.iter().find(|e| e["kind"] == "outward").unwrap_or_else(|| panic!("{who}: {asked}"));
        assert_eq!(piece["outward"]["id"], banner.as_str(), "{who}: {piece}");
        assert_eq!(piece["outward"]["project"], launch.as_str(), "{who}: {piece}");
        assert!(piece.get("thread").is_none(), "{who}: {piece}");
        assert!(asked["answer"].as_str().unwrap_or_default().contains("Example Print 0"), "{who}: {asked}");
        assert!(!asked.to_string().contains("Example Print 2") && !asked.to_string().contains("Example Print 1"), "{who}: {asked}");
    }
    // A project's worker: its own project's alone, in a list and in Memory.
    let mut client = as_thread(&hub, &workers[0], t0);
    assert_eq!(ids(&read_ok(&mut client, "outward.list", json!({})), "actions"), vec![banner.clone()]);
    let other = refusal(&mut client, "outward.list", json!({ "project": vault })).replace(vault.as_str(), "<id>");
    let missing = refusal(&mut client, "outward.list", json!({ "project": ghost })).replace(ghost.as_str(), "<id>");
    assert_eq!(other, missing);
    let recalled = registry_read(&hub.record, &with, &Actor::Thread { thread: workers[0].clone() }, "recall.search", json!({ "query": "4242", "project": "all" })).await.unwrap();
    assert_eq!(ids(&recalled, "outward"), vec![banner.clone()], "{recalled}");
    // The sealed project's worker sees its own, and no other.
    let recalled = registry_read(&hub.record, &with, &Actor::Thread { thread: workers[2].clone() }, "recall.search", json!({ "query": "4242" })).await.unwrap();
    assert_eq!(ids(&recalled, "outward"), vec![kept.clone()], "{recalled}");
    // The member's Memory finds every remembered one: never the quiet project's.
    let recalled = registry_read(&hub.record, &with, &me, "recall.search", json!({ "query": "4242", "project": "all" })).await.unwrap();
    let found = ids(&recalled, "outward");
    assert!(found.contains(banner) && found.contains(kept) && !found.contains(hushed), "{recalled}");
}

/// Memory never crosses a wall for outward actions either, and keeps the
/// owner's own from work, and a digit or two finds nothing: a helper
/// outside projects under a sealed project's thread finds none of an open
/// project's actions, a straddler none at all, a Home thread none of the
/// owner's, and `2 days` or `3 invoices` nothing unrelated.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn memory_finds_no_outward_action_across_a_wall_or_held_from_work() {
    let t0 = 1_900_000_000_000;
    let Started { scratch: _scratch, hub, mut member, owner } = start("outward-walls", t0).await;
    assistant_line(&hub, &owner).await;
    let me = Actor::Member { member: owner.clone() };
    let mine = hub.record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread"))).await.unwrap();
    let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let vault = ProjectId::parse(&member.created("project.create", json!({ "name": "Client books" }))).unwrap();
    let sealed: CompartmentId = made(&apply(&hub, "compartment", me.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })).await);
    apply(&hub, "seal", me.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) })).await;
    let printer: ThreadId = made(&apply(&hub, "printer", me.clone(), Command::ThreadCreate(new_thread(Some(&launch), "Print run"))).await);
    let books: ThreadId = made(&apply(&hub, "books", me.clone(), Command::ThreadCreate(new_thread(Some(&vault), "Client ledger"))).await);
    let helper_of = |n: &str, project: Option<&ProjectId>| {
        let mut create = new_thread(project, n);
        create.parent = Some(ThreadParent { thread: books.clone(), parent_as: ParentAs::Helper });
        Command::ThreadCreate(create)
    };
    let helper: ThreadId = made(&apply(&hub, "helper", me.clone(), helper_of("Client numbers", None)).await);
    let straddler: ThreadId = made(&apply(&hub, "straddler", me.clone(), helper_of("Launch, from the client", Some(&launch))).await);
    let home: ThreadId = made(&apply(&hub, "home", me.clone(), Command::ThreadCreate(new_thread(None, "Weekend plans"))).await);
    let record = |n: &str, by: &ThreadId, args: Value| {
        let (n, by) = (n.to_owned(), by.clone());
        let hub = &hub;
        async move { apply(hub, &n, Actor::Thread { thread: by }, Command::OutwardRecord(serde_json::from_value(args).unwrap())).await }
    };
    record("banner", &printer, json!({ "kind": "payment", "counterparty": "Example Print", "references": ["INV-901", "4242"], "summary": "Paid 3 invoices for the banner" })).await;
    record("ledger", &books, json!({ "kind": "payment", "counterparty": "Ledger Vendor", "references": ["4242"], "summary": "Paid the ledger fee" })).await;
    record("dentist", &mine, json!({ "kind": "booking", "counterparty": "Example Dental", "references": ["CONF-12"], "summary": "Booked the dentist for Tuesday" })).await;
    record("seeds", &home, json!({ "kind": "order", "counterparty": "Example Garden", "references": ["ORD-77"], "summary": "Ordered seeds" })).await;
    let with = ReadWith { now: t0 + 1_000, transcripts: Some(&hub.transcripts), past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let found = |actor: Actor, query: &'static str| {
        let (hub, with) = (&hub, &with);
        async move {
            let recalled = registry_read(&hub.record, with, &actor, "recall.search", json!({ "query": query, "project": "all" })).await.unwrap();
            recalled["outward"].as_array().unwrap().iter().map(|a| a["counterparty"].as_str().unwrap_or_default().to_owned()).collect::<Vec<_>>()
        }
    };
    // The helper: its compartment's alone.
    assert_eq!(found(Actor::Thread { thread: helper.clone() }, "4242").await, vec!["Ledger Vendor".to_owned()]);
    assert!(found(Actor::Thread { thread: helper.clone() }, "Example Print").await.is_empty());
    // The straddler: none, not even its own project's.
    for query in ["4242", "Example Print", "INV-901"] {
        assert!(found(Actor::Thread { thread: straddler.clone() }, query).await.is_empty(), "{query}");
    }
    let mut client = as_thread(&hub, &straddler, t0);
    assert_eq!(read_ok(&mut client, "outward.list", json!({}))["total"], 0);
    // Home: work's, never the owner's.
    let home_actor = Actor::Thread { thread: home.clone() };
    assert!(found(home_actor.clone(), "dentist").await.is_empty());
    assert!(found(home_actor.clone(), "CONF-12").await.is_empty());
    assert_eq!(found(home_actor.clone(), "seeds").await, vec!["Example Garden".to_owned()]);
    let asked = registry_read(&hub.record, &with, &home_actor, "recall.ask", json!({ "question": "When is the dentist booked?", "project": "all" })).await.unwrap();
    assert!(!asked.to_string().contains("Example Dental"), "{asked}");
    // The owner's assistant: both.
    let mine_actor = Actor::Thread { thread: mine.clone() };
    assert_eq!(found(mine_actor.clone(), "dentist").await, vec!["Example Dental".to_owned()]);
    // A digit or two finds nothing by itself: what else the words say
    // (a payment, invoices) finds what holds it, and nothing besides.
    for query in ["2", "1", "01"] {
        let hits = found(mine_actor.clone(), query).await;
        assert!(hits.is_empty(), "{query}: {hits:?}");
    }
    for query in ["what did I pay in the last 2 days", "the 3 invoices"] {
        let hits = found(mine_actor.clone(), query).await;
        assert!(hits.iter().all(|one| one == "Example Print"), "{query}: {hits:?}");
    }
    assert_eq!(found(mine_actor.clone(), "the 3 invoices").await, vec!["Example Print".to_owned()]);
    let mut client = as_thread(&hub, &mine, t0);
    assert_eq!(read_ok(&mut client, "outward.list", json!({ "query": "1" }))["total"], 0);
}

/// Hill-Climb Wave 22B, golden: the member's `outward.list` is byte for
/// byte what the record gives, however long; a thread's is held under the
/// cap, its rows whole and `total` as the member's, unless it gives a
/// `limit`: then it is every row that asks for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_outward_list_is_whole_and_a_threads_is_held_under_the_cap() {
    let t0 = 1_900_000_000_000;
    let Started { scratch: _scratch, hub, mut member, owner } = start("outward-cap", t0).await;
    let me = Actor::Member { member: owner };
    let project = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let worker: ThreadId = made(&apply(&hub, "worker", me.clone(), Command::ThreadCreate(new_thread(Some(&project), "Print run"))).await);
    let mut client = as_thread(&hub, &worker, t0);
    let mut record = |n: usize| {
        command(&mut client, "outward.record", json!({ "kind": "payment", "counterparty": format!("Example Print {n}"), "references": [format!("INV-{n}")], "summary": format!("Paid print deposit {n} {}", "for the spring banners ".repeat(8)) }));
    };
    record(0);
    let with = ReadWith { now: t0 + 1_000, transcripts: None, past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let as_worker = Actor::Thread { thread: worker.clone() };
    let read = async |actor: &Actor, args: Value| pill_hub::board::read(&hub.record, &with, actor, "outward.list", args).await.unwrap();
    let golden = async |actor: &Actor, args: Value| {
        let (who, asked) = (actor.clone(), serde_json::from_value::<OutwardListArgs>(args).unwrap());
        let (rev, listed) = hub.record.read(move |store| Ok((store.revision(), store.outward_list(&who, &asked)))).await.unwrap();
        let mut listed = listed.unwrap();
        listed["rev"] = json!(rev);
        listed
    };
    // One fits: nothing said of a cut.
    let mut few = read(&as_worker, json!({})).await;
    let mut was = golden(&as_worker, json!({})).await;
    (few["rev"], was["rev"]) = (Value::Null, Value::Null);
    assert_eq!(few.to_string(), was.to_string());
    (1..40).for_each(&mut record);
    for args in [json!({}), json!({ "limit": 40 }), json!({ "query": "example" })] {
        let mut whole = read(&me, args.clone()).await;
        let mut was = golden(&me, args.clone()).await;
        (whole["rev"], was["rev"]) = (Value::Null, Value::Null);
        assert_eq!(whole.to_string(), was.to_string(), "{args}");
        let all = whole["actions"].as_array().unwrap();
        let cut = read(&as_worker, args.clone()).await;
        if args.get("limit").is_some() {
            assert_eq!((&cut["actions"], &cut["total"]), (&whole["actions"], &json!(40)), "{args}");
            assert!(all.len() == 40 && cut.to_string().len() > pill_hub::projection::AGENT_READ_BYTE_CAP && cut.get("truncated").is_none() && cut.get("note").is_none(), "{args}");
            continue;
        }
        assert!(whole.to_string().len() > pill_hub::projection::AGENT_READ_BYTE_CAP && cut.to_string().len() <= pill_hub::projection::AGENT_READ_BYTE_CAP, "{args}: {} B", cut.to_string().len());
        let kept = cut["actions"].as_array().unwrap();
        assert!(!kept.is_empty() && kept.len() < all.len() && kept[..] == all[..kept.len()], "{args}: {cut}");
        assert_eq!((&cut["total"], &cut["truncated"]), (&json!(40), &json!(true)), "{args}");
        assert!(cut["note"].as_str().is_some_and(|note| note.contains("`project`") && !note.contains("smaller")) && whole.get("truncated").is_none() && whole.get("note").is_none(), "{args}");
    }
}
