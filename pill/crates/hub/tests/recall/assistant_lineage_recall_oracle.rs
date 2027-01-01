//! Two existence oracles closed on the wire (#7127 O1, O2).
//!
//! O1: open work started under the owner's assistant thread or a contact's
//! conversation never names it to a thread the assistant holds it from: in
//! `threads.index`, `recall.search` and `recall.read` the lineage leaves it
//! out, and `threads.index` filtered by `root_thread`, `parent_thread`,
//! `descendant_of` or `ancestor_of` naming it answers byte for byte as one
//! naming no thread. The member still reads it whole.
//!
//! O2: `recall.read { recall }` naming another thread's answer (one across
//! a sealed compartment, the owner's assistant's, an open peer's) is
//! refused, to a thread, byte for byte as a `rcl_*` id that names nothing,
//! with `thread` beside it or not. Its own answers, and the member's read of
//! any, still read.
//!
//! Run with `cargo test -p pill-hub --test recall assistant_lineage_recall_oracle::`.

use crate::common;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const MAYA_PHONE: &str = "+15550111";
const GHOST: &str = "thr_01M9A5T4XQ0S44Q5BAK8ENDVZC";
const GHOST_RECALL: &str = "rcl_01M9A5T4XQ0S44Q5BAK8ENDVZC";
const WORDS: &str = "lantern";

async fn start(name: &str, t0: i64) -> (Scratch, Hub, Client, MemberId) {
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
    (scratch, hub, member, owner)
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

/// The owner's iMessage line with the assistant on it, and Maya, a contact
/// who wrote on it: the owner's assistant thread and her conversation.
async fn assistant_threads(hub: &Hub, owner: &MemberId) -> (ThreadId, ThreadId) {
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
    // The hub starts the line on its own a moment later, finds no package
    // and writes that down: waited for, so no commit but the test's own
    // lands between two answers held to be the same, revision and all.
    let began = std::time::Instant::now();
    while !hub.record.read(|store| Ok(store.all::<pill_proto::Health>()?.iter().any(|health| health.reason == "The channel's plugin could not be started."))).await.unwrap() {
        assert!(began.elapsed() < std::time::Duration::from_secs(20), "the line's start is written down");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let guests = PlaceAdd {
        region: None,
        reach: None,
        kind: PlaceKind::Node,
        id: None,
        keeps_idle: None,
        updates: None,
        provider: String::new(),
        name: "Guests".into(),
        location: Where::Here,
        at_once: 4,
        when_full: WhenFull::Queue,
    };
    let guests: PlaceId = made(&apply(hub, "place", me.clone(), Command::PlaceAdd(guests)).await);
    apply(hub, "hi-maya", Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", MAYA_PHONE), "hi it's Maya", 1))).await;
    apply(hub, "hi-owner", Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", OWNER_PHONE), "Book the dentist", 2))).await;
    let request = hub.record.read(|store| Ok(store.all::<AssistantRequest>()?.into_iter().find(|r| r.from.address == MAYA_PHONE).unwrap().id)).await.unwrap();
    let approve = ContactApprove {
        request,
        access: AccessChoice::preset(Tier::Trusted),
        runs_at: Some(RunsAt::Place(guests)),
        name: Some("Maya".into()),
        contact: None,
        confirm_preapproval: false,
        preapproval: None,
        messages: Vec::new(),
        change_access: false,
    };
    apply(hub, "approve-maya", me, Command::AssistantContactApprove(approve)).await;
    hub.record
        .read(|store| {
            let owners = store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread");
            let maya = store.all::<Contact>()?.into_iter().find(|c| c.name == "Maya").unwrap().id;
            let hers = store.all::<Thread>()?.into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == maya)).unwrap().id;
            Ok((owners, hers))
        })
        .await
        .unwrap()
}

/// The project's workhorse role.
fn workhorse_of(member: &mut Client, project: &str) -> RoleId {
    let roles = member.get("rows", json!({ "kind": "role" }));
    let id = roles
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["row"]["scope"]["project"] == project && row["row"]["project_role"] == "workhorse"))
        .and_then(|row| row["row"]["id"].as_str())
        .unwrap_or_else(|| panic!("the project's workhorse role: {roles}"));
    RoleId::parse(id).unwrap()
}

/// A workhorse thread its project's Hive starts.
async fn worker(hub: &Hub, hive: &ThreadId, project: &str, role: &RoleId, id: &str, title: &str) -> ThreadId {
    let create = ThreadCreate {
        id: None,
        project: Some(ProjectId::parse(project).unwrap()),
        title: title.into(),
        ask: None,
        role: Some(role.clone()),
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
    };
    made(&apply(hub, id, Actor::Thread { thread: hive.clone() }, Command::ThreadCreate(create)).await)
}

/// A refusal or an answer on the wire, an id written out of it.
fn without(answer: &Value, id: &str) -> String {
    answer.to_string().replace(id, "<id>")
}

fn index(client: &mut Client, args: Value) -> Value {
    let mut args = args;
    args["all_projects"] = json!(true);
    args["include_self"] = json!(true);
    args["view"] = json!("full");
    args["limit"] = json!(200);
    client.ask(json!({ "do": "read", "name": "threads.index", "args": args }))
}

fn ids(answer: &Value) -> Vec<String> {
    let mut ids: Vec<String> = answer["result"]["threads"].as_array().unwrap_or_else(|| panic!("an index: {answer}")).iter().map(|e| e["thread"].as_str().unwrap().to_owned()).collect();
    ids.sort();
    ids
}

/// A lineage read on the wire: `ancestors` the caller may see, top-most
/// first, none for a root.
fn rooted(lineage: &Value, own: &str, ancestors: &[&str], what: &str) {
    assert!(lineage.is_object() && lineage["root"].is_string(), "{what}: a lineage: {lineage}");
    // None left: the wire leaves `ancestors` (and `parent`) out.
    let got: Vec<&str> = lineage["ancestors"].as_array().map(|a| a.iter().map(|a| a.as_str().unwrap()).collect()).unwrap_or_default();
    assert_eq!(got, ancestors, "{what}: ancestors: {lineage}");
    assert_eq!(lineage["root"], *ancestors.first().unwrap_or(&own), "{what}: root: {lineage}");
    match ancestors.last() {
        Some(parent) => assert_eq!(lineage["parent"], *parent, "{what}: parent: {lineage}"),
        None => {
            assert!(lineage["parent"].is_null(), "{what}: parent: {lineage}");
            assert!(lineage["parent_as"].is_null(), "{what}: parent_as: {lineage}");
        }
    }
    assert_eq!(lineage["depth"], ancestors.len(), "{what}: depth: {lineage}");
}

fn recall_by_id(client: &mut Client, recall: &str, thread: Option<&ThreadId>) -> Value {
    let mut args = json!({ "recall": recall });
    if let Some(thread) = thread {
        args["thread"] = json!(thread);
    }
    client.ask(json!({ "do": "read", "name": "recall.read", "args": args }))
}

/// An answer Memory gave `by`, drawn from its own thread.
async fn recalled(hub: &Hub, id: &str, by: &ThreadId, from: &ThreadId) -> String {
    let answer = Recalled {
        id: None,
        question: format!("What did {by} find?"),
        by: Actor::Thread { thread: by.clone() },
        answer: "A lantern.".into(),
        from: vec![RecalledFrom::Thread { thread: from.clone(), from_seq: None, to_seq: None }],
    };
    let applied = apply(hub, id, Actor::Hub, Command::HubRecalled(answer)).await;
    match applied.output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_assistants_threads_and_others_answers_read_as_missing_on_the_wire() {
    let t0 = 1_900_000_000_000;
    let (_scratch, hub, mut member, owner) = start("assistant-lineage-recall-oracle", t0).await;
    let (owners, maya) = assistant_threads(&hub, &owner).await;
    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let compartment = member.created("compartment.create", json!({ "name": "Client A's", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": compartment }));
    // A discussion the member starts in a project is with its Hive.
    let hive = ThreadId::parse(&member.created("thread.create", json!({ "title": "Hive", "project": launch }))).unwrap();
    let audit = ThreadId::parse(&member.created("thread.create", json!({ "title": "Audit", "project": client_a }))).unwrap();
    let home = ThreadId::parse(&member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" }))).unwrap();
    let workhorse = workhorse_of(&mut member, &launch);
    let ledger = worker(&hub, &hive, &launch, &workhorse, "ledger", "Ledger").await;
    let receipts = worker(&hub, &hive, &launch, &workhorse, "receipts", "Receipts").await;
    // Open work of the project under the owner's assistant, a hand-off of
    // it, and open work under Maya's conversation.
    let mut under = |title: &str, parent: &ThreadId, parent_as: &str| -> ThreadId {
        let origin = json!({ "kind": "thread", "thread": parent });
        let made = member.created("thread.create", json!({ "title": title, "project": launch, "parent": { "thread": parent, "as": parent_as }, "origin": origin }));
        ThreadId::parse(&made).unwrap()
    };
    let brief = under("Owner's brief", &owners, "helper");
    let step = under("Brief follow-up", &brief, "handoff");
    let for_maya = under("Maya's venue", &maya, "handoff");
    for (thread, title) in [(&ledger, "Ledger"), (&receipts, "Receipts"), (&audit, "Audit"), (&brief, "Owner's brief"), (&step, "Brief follow-up"), (&for_maya, "Maya's venue")] {
        member.done("thread.register", json!({ "thread": thread, "title": title, "short_desc": format!("{title}, by {WORDS} light.") }));
    }

    // A page of the owner's assistant thread, kept in the open project
    // (#8011 M3): held from its work as the thread is.
    let plan = member.created("page.create", json!({ "project": launch, "thread": owners, "title": "The owner's plan", "kind": "markdown", "content": format!("The {WORDS} plan for the launch.") }));
    let quotes = member.created("page.create", json!({ "project": launch, "thread": ledger, "title": "Ledger quotes", "kind": "markdown", "content": format!("The {WORDS} quotes for the ledger.") }));

    // ---------------------------------------------------------------- O1
    let ghost = ThreadId::parse(GHOST).unwrap();
    for (who, by) in [("an open worker", &ledger), ("a Home thread", &home), ("an open Hive", &hive)] {
        let mut client = connect_thread(&hub, by, t0);
        // The index: work under the assistant is rooted at itself.
        let listed = index(&mut client, json!({}));
        assert_eq!(listed["ok"], true, "{who}: {listed}");
        let entry = |thread: &ThreadId| listed["result"]["threads"].as_array().unwrap().iter().find(|e| e["thread"] == thread.as_str()).cloned().unwrap_or_else(|| panic!("{who}: {thread} listed: {listed}"));
        rooted(&entry(&brief)["lineage"], brief.as_str(), &[], &format!("{who}: the index: the brief"));
        rooted(&entry(&step)["lineage"], step.as_str(), &[brief.as_str()], &format!("{who}: the index: its hand-off"));
        rooted(&entry(&for_maya)["lineage"], for_maya.as_str(), &[], &format!("{who}: the index: under Maya"));
        // Memory's search and its read by name.
        let found = client.get("read", json!({ "name": "recall.search", "args": { "query": WORDS, "project": "all" } }));
        let hits = found["threads"].as_array().unwrap_or_else(|| panic!("{who}: {found}"));
        for (thread, ancestors) in [(&brief, vec![]), (&step, vec![brief.as_str()]), (&for_maya, vec![])] {
            let hit = hits.iter().find(|h| h["thread"] == thread.as_str()).unwrap_or_else(|| panic!("{who}: {thread} found: {found}"));
            assert!(hit["registration"]["lineage"].is_object(), "{who}: Memory's search gives {thread}'s lineage: {hit}");
            rooted(&hit["registration"]["lineage"], thread.as_str(), &ancestors, &format!("{who}: Memory's search: {thread}"));
            let read = client.get("read", json!({ "name": "recall.read", "args": { "thread": thread } }));
            rooted(&read["threads"][0]["work_history"]["lineage"], thread.as_str(), &ancestors, &format!("{who}: recall.read: {thread}"));
            for kept in [&owners, &maya] {
                assert!(!read.to_string().contains(kept.as_str()), "{who}: recall.read of {thread} names {kept}: {read}");
            }
        }
        // Memory's page search: the owner's assistant's page left out, a
        // page of a thread it sees still found.
        let pages: Vec<&str> = found["pages"].as_array().unwrap_or_else(|| panic!("{who}: pages: {found}")).iter().map(|p| p["id"].as_str().unwrap_or_default()).collect();
        assert!(!found.to_string().contains(&plan), "{who}: Memory's search gives the owner's assistant's page: {found}");
        assert!(!pages.contains(&plan.as_str()), "{who}: {pages:?}");
        if by != &home {
            assert!(pages.contains(&quotes.as_str()), "{who}: Memory's search finds the worker's page: {pages:?} {found}");
        }
        for kept in [&owners, &maya] {
            assert!(!listed.to_string().contains(kept.as_str()), "{who}: the index names {kept}: {listed}");
            assert!(!found.to_string().contains(kept.as_str()), "{who}: Memory's search names {kept}: {found}");
        }
        // Each lineage filter naming one: the answer to no thread at all.
        for filter in ["root_thread", "parent_thread", "descendant_of", "ancestor_of"] {
            let missing = index(&mut client, json!({ filter: ghost }));
            assert_eq!(ids(&missing), Vec::<String>::new(), "{who}: `{filter}` naming no thread");
            for (what, kept) in [("the owner's assistant thread", &owners), ("a contact's conversation", &maya)] {
                let named = index(&mut client, json!({ filter: kept }));
                assert_eq!(without(&named, kept.as_str()), without(&missing, GHOST), "{who}: `{filter}` tells {what} from no thread");
            }
        }
        // An open thread it sees still filters.
        assert_eq!(ids(&index(&mut client, json!({ "ancestor_of": step }))), vec![brief.to_string()], "{who}");
        assert_eq!(ids(&index(&mut client, json!({ "descendant_of": brief }))), vec![step.to_string()], "{who}");
    }
    // The member finds the owner's assistant's page in Memory.
    let all = member.get("read", json!({ "name": "recall.search", "args": { "query": WORDS, "project": "all" } }));
    assert!(all["pages"].to_string().contains(&plan), "the member: {all}");
    // The member reads every lineage whole and finds the work by them.
    let listed = member.get("read", json!({ "name": "threads.index", "args": { "all_projects": true, "parent_thread": owners } }));
    let found: Vec<&str> = listed["threads"].as_array().unwrap().iter().map(|e| e["thread"].as_str().unwrap()).collect();
    assert_eq!(found, vec![brief.as_str()], "the member: {listed}");
    let read = member.get("read", json!({ "name": "recall.read", "args": { "thread": step } }));
    rooted(&read["threads"][0]["work_history"]["lineage"], step.as_str(), &[owners.as_str(), brief.as_str()], "the member: the hand-off");
    let listed = member.get("read", json!({ "name": "threads.index", "args": { "all_projects": true, "parent_thread": maya } }));
    assert_eq!(listed["threads"][0]["thread"], for_maya.as_str(), "the member: {listed}");

    // ---------------------------------------------------------------- O2
    let sealed_answer = recalled(&hub, "recalled-audit", &audit, &audit).await;
    let owners_answer = recalled(&hub, "recalled-owners", &owners, &maya).await;
    let peer_answer = recalled(&hub, "recalled-peer", &receipts, &receipts).await;
    let own_answer = recalled(&hub, "recalled-own", &ledger, &ledger).await;
    let others = [("a sealed thread's", &sealed_answer), ("the owner's assistant's", &owners_answer), ("an open peer's", &peer_answer)];
    for (who, by) in [("an open worker", &ledger), ("a Home thread", &home), ("an open Hive", &hive)] {
        let mut client = connect_thread(&hub, by, t0);
        for with in [None, Some(&ledger)] {
            let gone = recall_by_id(&mut client, GHOST_RECALL, with);
            assert_ne!(gone["ok"], true, "{who}: {gone}");
            assert!(gone.to_string().contains("no question Memory answered is"), "{who}: {gone}");
            for (what, answer) in others {
                let refused = recall_by_id(&mut client, answer, with);
                assert_eq!(without(&refused, answer), without(&gone, GHOST_RECALL), "{who} told {what} answer from a missing one (thread: {with:?})");
                assert!(!refused.to_string().contains("its own questions"), "{who}: {refused}");
            }
        }
    }
    // A sealed thread is told no more of an open thread's answer.
    let mut auditing = connect_thread(&hub, &audit, t0);
    let gone = recall_by_id(&mut auditing, GHOST_RECALL, None);
    for answer in [&owners_answer, &peer_answer, &own_answer] {
        let refused = recall_by_id(&mut auditing, answer, None);
        assert_eq!(without(&refused, answer), without(&gone, GHOST_RECALL), "a sealed thread told {answer} from a missing one");
    }
    // Its own answer, a thread still reads; the member reads every one.
    let mut ledgering = connect_thread(&hub, &ledger, t0);
    let mine = recall_by_id(&mut ledgering, &own_answer, None);
    assert_eq!(mine["ok"], true, "{mine}");
    assert_eq!(mine["result"]["recall"]["id"], own_answer.as_str(), "{mine}");
    assert_eq!(mine["result"]["threads"][0]["thread"], ledger.as_str(), "{mine}");
    let mine = recall_by_id(&mut auditing, &sealed_answer, None);
    assert_eq!(mine["ok"], true, "the sealed thread's own: {mine}");
    for answer in [&sealed_answer, &owners_answer, &peer_answer, &own_answer] {
        let read = member.get("read", json!({ "name": "recall.read", "args": { "recall": answer } }));
        assert_eq!(read["recall"]["id"], answer.as_str(), "the member: {read}");
    }
    hub.stop().await;
}
