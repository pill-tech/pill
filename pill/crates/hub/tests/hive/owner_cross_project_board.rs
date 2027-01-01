//! The owner's own threads outside projects (his assistant thread and a
//! run of a routine of his) read and post on any project's board they may
//! see, named by `project`, through the hub's board reads and commands;
//! Memory's search finds those boards' posts for them. A sealed project and
//! a missing one read alike to them, and Home's other threads keep having
//! no board.
//!
//! Run with `cargo test -p pill-hub --test hive owner_cross_project_board::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_hub::registry::{read as registry_read, ReadWith};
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owners_own_threads_read_post_and_recall_on_boards_they_may_see() {
    let t0 = 1_900_000_000_000;
    let Started { scratch: _scratch, hub, mut member, owner } = start("owner-cross-project-board", t0).await;
    assistant_line(&hub, &owner).await;
    let me = Actor::Member { member: owner.clone() };
    let mine = hub.record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread"))).await.unwrap();
    // A run of a routine of his.
    let sweep = RoutineUpsert { routine: None, name: "Inbox triage".into(), owner: None, line: "imessage".into(), when: RoutineWhen::Manual, text: "Sort the inbox".into(), on: true, model: None, harness: None, effort: None, target: None, to: None, speed: None };
    let routine: RoutineId = made(&apply(&hub, "routine", me.clone(), Command::AssistantRoutineUpsert(sweep)).await);
    apply(&hub, "run", Actor::Hub, Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).await;
    let run: ThreadId = made(&apply(&hub, "run-thread", Actor::Routine { routine: routine.clone() }, Command::ThreadCreate(new_thread(None, "Inbox triage"))).await);
    let home = ThreadId::parse(&member.created("thread.create", json!({ "title": "Weekend plans", "harness": "a-harness" }))).unwrap();
    // An open project, one whose memory is off, and a sealed one; each
    // with a worker's post about the same invoice.
    let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let quiet = ProjectId::parse(&member.created("project.create", json!({ "name": "Quiet" }))).unwrap();
    let vault = ProjectId::parse(&member.created("project.create", json!({ "name": "Client books" }))).unwrap();
    let sealed: CompartmentId = made(&apply(&hub, "compartment", me.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })).await);
    apply(&hub, "seal", me.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) })).await;
    let off = apply(&hub, "quiet", me.clone(), Command::ProjectSetMemory(ProjectSetMemory { project: quiet.clone(), on: false, from_start: false })).await;
    if let Output::Raised { ask } = &off.output {
        apply(&hub, "quiet-yes", me.clone(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None })).await;
    }
    for (n, project) in [&launch, &quiet, &vault].into_iter().enumerate() {
        let worker: ThreadId = made(&apply(&hub, &format!("worker-{n}"), me.clone(), Command::ThreadCreate(new_thread(Some(project), "Print run"))).await);
        let post: BoardPostArgs = serde_json::from_value(json!({ "channel": "orders", "body": format!("Heron invoice {n} sent to the printer") })).unwrap();
        apply(&hub, &format!("post-{n}"), Actor::Thread { thread: worker }, Command::BoardPost(post)).await;
    }
    let ghost = ProjectId::parse("prj_01JD0000000000000000000000").unwrap();
    let with = ReadWith { now: t0 + 60_000, transcripts: Some(&hub.transcripts), past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };

    for (who, thread) in [("his assistant", &mine), ("his routine's run", &run)] {
        let mut client = as_thread(&hub, thread, t0);
        let listed = read_ok(&mut client, "board.list_channels", json!({ "project": launch }));
        assert_eq!(listed["project"], launch.as_str(), "{who}: {listed}");
        let read = read_ok(&mut client, "board.read", json!({ "project": launch, "channel": "orders" }));
        assert!(read.to_string().contains("Heron invoice 0"), "{who}: {read}");
        let found = read_ok(&mut client, "board.search", json!({ "project": launch, "query": "heron" }));
        assert!(found.to_string().contains("Heron invoice 0"), "{who}: {found}");
        let posted = client.ask(json!({ "do": "command", "name": "board.post", "args": { "project": launch, "channel": "inbox", "body": format!("{who}: the heron invoice is the launch's") } }));
        assert_eq!(posted["ok"], true, "{who}: {posted}");
        // It may ask what it may do there, of itself.
        let explained = read_ok(&mut client, "board.grants_explain", json!({ "project": launch, "channel": "inbox", "who": "me" }));
        assert!(explained["default"].as_str().is_some_and(|said| said.contains("from outside its project")), "{who}: {explained}");
        // A board is named: none is the thread's own.
        assert!(refusal(&mut client, "board.read", json!({ "channel": "orders" })).contains("name the project whose board to read"), "{who}");
        // Sealed and missing read alike.
        for name in ["board.read", "board.list_channels", "board.search", "board.grants_explain"] {
            let args = |p: &ProjectId| match name {
                "board.search" => json!({ "project": p, "query": "heron" }),
                "board.grants_explain" => json!({ "project": p, "channel": "inbox", "who": "me" }),
                _ => json!({ "project": p }),
            };
            let kept = refusal(&mut client, name, args(&vault)).replace(vault.as_str(), "<id>");
            let gone = refusal(&mut client, name, args(&ghost)).replace(ghost.as_str(), "<id>");
            assert_eq!(kept, gone, "{who}, {name}: a sealed board and a missing one read apart");
        }
        // Memory's search reaches the launch's board, never a sealed one
        // or one whose memory is off.
        let actor = Actor::Thread { thread: thread.clone() };
        let recalled = registry_read(&hub.record, &with, &actor, "recall.search", json!({ "query": "heron invoice", "project": "all" })).await.unwrap();
        let board = recalled["board"].to_string();
        assert!(board.contains("Heron invoice 0"), "{who}: {recalled}");
        assert!(!board.contains("Heron invoice 1") && !board.contains("Heron invoice 2"), "{who}: {recalled}");
    }
    // Home's other threads have no board, so none of its tools...
    let mut client = as_thread(&hub, &home, t0);
    assert!(refusal(&mut client, "board.read", json!({ "project": launch })).contains("`board_read` is not one of this thread's tools"));
    let peek = json!({ "project": launch, "channel": "inbox", "body": "Peek" });
    let posted = client.ask(json!({ "do": "command", "name": "board.post", "args": peek.clone() }));
    assert_eq!(posted["ok"], false, "{posted}");
    assert!(posted.to_string().contains("`board_post` is not one of this thread's tools"), "{posted}");
    // ...and, were one to reach them, the hub's reads and the record refuse
    // it themselves.
    let actor = Actor::Thread { thread: home.clone() };
    for (name, args) in [("board.read", json!({ "project": launch })), ("board.list_channels", json!({ "project": launch })), ("board.tasks", json!({ "project": launch }))] {
        let why = Box::pin(pill_hub::board::read(&hub.record, &with, &actor, name, args)).await.unwrap_err();
        assert!(why.contains("a thread outside any project has no board"), "{name}: {why}");
    }
    let peek: BoardPostArgs = serde_json::from_value(peek).unwrap();
    let refused = hub.record.apply(Envelope::new("home-peek", actor, Command::BoardPost(peek))).await.unwrap_err();
    assert!(refused.to_string().contains("a thread works on its own project's board"), "{refused}");
}
