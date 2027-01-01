//! `recall_read` with `thread`, on the wire: a thread across a sealed
//! compartment, the owner's assistant thread and a contact's conversation
//! each read, to a thread that may not see them, byte for byte as an id
//! that names no thread. An open project's worker, a Home thread, an open
//! project's Hive and a thread of another sealed compartment are each
//! refused alike; what they may see they still read, and the member reads
//! every one.
//!
//! Run with `cargo test -p pill-hub --test recall recall_thread_oracle::`.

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

/// Memory switched off for a project, as the member answers its ask.
async fn memory_off(hub: &Hub, owner: &MemberId, project: &str) {
    let me = Actor::Member { member: owner.clone() };
    let set = ProjectSetMemory { project: ProjectId::parse(project).unwrap(), on: false, from_start: false };
    let asked = apply(hub, &format!("memory-off-{project}"), me.clone(), Command::ProjectSetMemory(set)).await;
    let Output::Raised { ask } = &asked.output else { panic!("{:?}", asked.output) };
    let yes = AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None };
    apply(hub, &format!("memory-off-yes-{project}"), me, Command::AskAnswer(yes)).await;
}

fn recall_read(client: &mut Client, thread: &str) -> Value {
    client.ask(json!({ "do": "read", "name": "recall.read", "args": { "thread": thread } }))
}

/// A refusal on the wire, its id written out of it.
fn without(refused: &Value, id: &str) -> String {
    refused.to_string().replace(id, "<id>")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_thread_reads_to_recall_as_a_missing_one_on_the_wire() {
    let t0 = 1_900_000_000_000;
    let (_scratch, hub, mut member, owner) = start("recall-thread-oracle", t0).await;
    let (owners, maya) = assistant_threads(&hub, &owner).await;
    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let mut sealed_project = |name: &str| -> String {
        let project = member.created("project.create", json!({ "name": name }));
        let compartment = member.created("compartment.create", json!({ "name": format!("{name}'s"), "sealed": true }));
        member.done("project.set_compartment", json!({ "project": project, "compartment": compartment }));
        project
    };
    let (client_a, client_b, client_c) = (sealed_project("Client A"), sealed_project("Client B"), sealed_project("Client C"));
    let archive = member.created("project.create", json!({ "name": "Archive" }));
    // A discussion the member starts in a project is with its Hive.
    let hive = ThreadId::parse(&member.created("thread.create", json!({ "title": "Hive", "project": launch }))).unwrap();
    let audit = ThreadId::parse(&member.created("thread.create", json!({ "title": "Audit", "project": client_a }))).unwrap();
    let vault = ThreadId::parse(&member.created("thread.create", json!({ "title": "Vault", "project": client_b }))).unwrap();
    let cellar = ThreadId::parse(&member.created("thread.create", json!({ "title": "Cellar", "project": client_c }))).unwrap();
    let shelved = ThreadId::parse(&member.created("thread.create", json!({ "title": "Shelved", "project": archive }))).unwrap();
    let home = ThreadId::parse(&member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" }))).unwrap();
    let workhorse = workhorse_of(&mut member, &launch);
    let ledger = worker(&hub, &hive, &launch, &workhorse, "ledger", "Ledger").await;
    let receipts = worker(&hub, &hive, &launch, &workhorse, "receipts", "Receipts").await;
    for (thread, title) in [(&ledger, "Ledger"), (&receipts, "Receipts"), (&audit, "Audit"), (&cellar, "Cellar"), (&shelved, "Shelved")] {
        member.done("thread.register", json!({ "thread": thread, "title": title, "short_desc": format!("Working on the {title}.") }));
    }
    // Registered while they remembered; then their memory goes off.
    memory_off(&hub, &owner, &client_c).await;
    memory_off(&hub, &owner, &archive).await;

    let targets = [
        ("a sealed thread", &audit),
        ("a sealed thread whose memory is off", &cellar),
        ("the owner's assistant thread", &owners),
        ("a contact's conversation", &maya),
    ];
    for (who, by) in [("an open worker", &ledger), ("a Home thread", &home), ("an open Hive", &hive), ("another compartment's thread", &vault)] {
        let mut client = connect_thread(&hub, by, t0);
        let gone = recall_read(&mut client, GHOST);
        assert_ne!(gone["ok"], true, "{who}: {gone}");
        assert!(gone.to_string().contains("does not exist"), "{who}: {gone}");
        for (what, kept) in targets {
            let refused = recall_read(&mut client, kept.as_str());
            assert_eq!(without(&refused, kept.as_str()), without(&gone, GHOST), "{who} told {what} from a missing id");
            assert!(!refused.to_string().contains("not allowed"), "{who}: {what}: {refused}");
        }
    }
    // A sealed thread sees no thread of another compartment either.
    let mut auditing = connect_thread(&hub, &audit, t0);
    let gone = recall_read(&mut auditing, GHOST);
    for kept in [&vault, &ledger, &owners] {
        let refused = recall_read(&mut auditing, kept.as_str());
        assert_eq!(without(&refused, kept.as_str()), without(&gone, GHOST), "a sealed thread told {kept} from a missing id");
    }

    // What it may see, it reads: itself, its peer, its project's from its
    // Hive, open work from a Home thread.
    for (who, by, thread) in [("a worker, itself", &ledger, &ledger), ("a worker, its peer", &ledger, &receipts), ("an open Hive", &hive, &receipts), ("a Home thread", &home, &ledger)] {
        let mut client = connect_thread(&hub, by, t0);
        let read = recall_read(&mut client, thread.as_str());
        assert_eq!(read["ok"], true, "{who}: {read}");
        assert_eq!(read["result"]["threads"][0]["thread"], thread.as_str(), "{who}: {read}");
    }
    // Review 1 #7127 P2-1: memory off is said only of a thread the caller
    // sees. An open project's thread whose memory is off: refused in those
    // words to each open caller and the member, never as a missing id.
    let memory_off_words = format!("memory is off for the project of {shelved}");
    for (who, by) in [("an open worker", &ledger), ("a Home thread", &home), ("an open Hive", &hive)] {
        let mut client = connect_thread(&hub, by, t0);
        let refused = recall_read(&mut client, shelved.as_str());
        assert_ne!(refused["ok"], true, "{who}: {refused}");
        assert!(refused.to_string().contains(&memory_off_words), "{who}: {refused}");
        assert!(!refused.to_string().contains("does not exist"), "{who}: {refused}");
    }
    for (thread, words) in [(&shelved, memory_off_words.clone()), (&cellar, format!("memory is off for the project of {cellar}"))] {
        let refused = member.try_get("read", json!({ "name": "recall.read", "args": { "thread": thread } })).expect_err("memory is off");
        assert!(refused.to_string().contains(&words), "the member: {refused}");
    }

    // The member reads every one of them.
    for thread in [&audit, &vault, &owners, &maya, &ledger] {
        let read = member.get("read", json!({ "name": "recall.read", "args": { "thread": thread } }));
        assert_eq!(read["threads"][0]["thread"], thread.as_str(), "the member: {read}");
    }
    hub.stop().await;
}
