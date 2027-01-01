//! On the wire (`#8865` OOS-a, `itm_01M9NA8PWWBRZ0YMNGP05V79JJ`): a thread
//! row a thread reads by `record.rows` names a routine only where that
//! thread sees the routine, as `record.rows` decides a routine's own row.
//! The owner's assistant routine named on a project thread's row (its
//! `turn_routine`, `from_routine_turn`, `routine_hold`, a queued message's
//! `from_routine`, `origin.routine`) is never told to another project
//! thread, brief, full, by `fields` or by `id`; a workspace routine it sees
//! is told whole; the member and the owner's assistant read every one.
//!
//! Run with `cargo test -p pill-hub --test walls thread_routine_redaction::`.

use crate::common;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";

async fn start(name: &str, t0: i64) -> (Scratch, Hub, Client, MemberId) {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    // Made before any thread is: the runner, making the list of tools for its
    // first turn, seats no new thread (so none's token is good) until it is.
    hub.tools.digest();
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

/// The owner's iMessage line with the assistant on it, and his assistant
/// thread, opened by a message of his on it.
async fn owners_assistant(hub: &Hub, owner: &MemberId) -> ThreadId {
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
    let phone = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
    let line = ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(phone.clone()), ..ChannelAdd::default() };
    apply(hub, "line", me, Command::ChannelAdd(line)).await;
    apply(hub, "hi-owner", Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", phone, "Book the dentist", 1))).await;
    hub.record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread"))).await.unwrap()
}

/// Names `routine` on `thread`'s row in every field that names one, as the
/// record keeps it: its turn's, the run it began on, its hold, a queued
/// message's and its origin, beside a queued message of the member's. The
/// row says its thread waits in the queue for room, which the runner leaves
/// as it is: at rest with these messages, its stale sweep (every 30 s, in
/// real time) would start the member's turn, and that lets the hold go.
fn name_routine(hub: &Hub, thread: &ThreadId, routine: &str, owner: &MemberId) {
    let queued = json!([
        { "id": "q1", "text": "from the routine", "by": { "kind": "member", "member": owner }, "at": 1, "from_routine": routine },
        { "id": "q2", "text": "from the member", "by": { "kind": "member", "member": owner }, "at": 2 },
    ]);
    let origin = json!({ "kind": "routine", "routine": routine });
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
    let changed = raw
        .execute(
            "UPDATE r_thread SET state = 'queued', body = json_set(body, '$.state', 'queued', '$.turn_routine', ?1, '$.from_routine_turn', ?1, '$.routine_hold', ?1, '$.queued', json(?2), '$.origin', json(?3)) WHERE id = ?4",
            rusqlite::params![routine, queued.to_string(), origin.to_string(), thread.as_str()],
        )
        .unwrap();
    assert_eq!(changed, 1, "the premise: {thread} is there");
}

fn read(client: &mut Client, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "read", "name": "record.rows", "args": args }));
    assert_eq!(answer["ok"], true, "{answer}");
    answer["result"].clone()
}

/// The one row of `id` a read gives.
fn row_of(answer: &Value, id: &ThreadId) -> Value {
    answer["rows"].as_array().into_iter().flatten().find(|row| row["id"] == id.as_str()).cloned().unwrap_or_else(|| panic!("no row {id}: {answer}"))
}

/// Every field of the row naming `routine`, as the record keeps it.
fn names_it_everywhere(row: &Value, routine: &str, who: &str) {
    for field in ["turn_routine", "from_routine_turn", "routine_hold"] {
        assert_eq!(row[field], routine, "{who}: {field}: {row}");
    }
    assert_eq!(row["queued"][0]["from_routine"], routine, "{who}: {row}");
    assert_eq!(row["origin"], json!({ "kind": "routine", "routine": routine }), "{who}: {row}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_row_names_only_the_routines_its_reader_sees() {
    let t0 = 1_900_000_000_000;
    let (_scratch, hub, mut member, owner) = start("thread-routine-redaction", t0).await;
    let owners = owners_assistant(&hub, &owner).await;
    let me = Actor::Member { member: owner.clone() };

    // The owner's assistant routine on his line, held from project work,
    // and a workspace routine every open thread sees.
    let his = RoutineUpsert {
        routine: None,
        name: "His morning brief".into(),
        owner: None,
        line: "imessage".into(),
        when: RoutineWhen::Manual,
        text: "Brief me".into(),
        on: true,
        model: None,
        harness: None,
        effort: None,
        target: None,
        to: None,
        speed: None,
    };
    let held: RoutineId = made(&apply(&hub, "his-routine", me.clone(), Command::AssistantRoutineUpsert(his)).await);
    let open = member.created("routine.create", json!({ "scope": { "kind": "workspace" }, "name": "Quarterly close", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Close the quarter" } }));

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let work = ThreadId::parse(&member.created("thread.create", json!({ "project": launch, "title": "Copy", "harness": "a-harness" }))).unwrap();
    let peer = ThreadId::parse(&member.created("thread.create", json!({ "project": launch, "title": "Layout", "harness": "a-harness" }))).unwrap();
    name_routine(&hub, &peer, held.as_str(), &owner);
    name_routine(&hub, &work, &open, &owner);
    name_routine(&hub, &owners, held.as_str(), &owner);

    // The premise: the member reads every row whole, his routine named.
    let whole = read(&mut member, json!({ "collection": "threads", "id": peer }));
    names_it_everywhere(&row_of(&whole, &peer), held.as_str(), "the member");
    let all = read(&mut member, json!({ "collection": "threads", "state": "all", "view": "full" }));
    assert!(all.to_string().contains(held.as_str()), "the member's list: {all}");

    // Another project thread: the routines list leaves his out, and no
    // thread row names it, however it is read.
    let mut reader = connect_thread(&hub, &work, t0);
    let routines = read(&mut reader, json!({ "collection": "routines", "state": "all", "view": "full" }));
    let listed: Vec<&str> = routines["rows"].as_array().unwrap().iter().filter_map(|row| row["id"].as_str()).collect();
    assert!(!listed.contains(&held.as_str()) && listed.contains(&open.as_str()), "the premise: his routine is held, the workspace's seen: {listed:?}");
    let fields = json!(["id", "origin", "turn_routine", "from_routine_turn", "routine_hold", "queued"]);
    let reads = [
        ("brief", json!({ "collection": "threads", "state": "all" })),
        ("full", json!({ "collection": "threads", "state": "all", "view": "full" })),
        ("fields", json!({ "collection": "threads", "state": "all", "fields": fields })),
        ("by id", json!({ "collection": "threads", "id": peer })),
        ("by id, fields", json!({ "collection": "threads", "id": peer, "fields": fields })),
        ("by id, full", json!({ "collection": "threads", "id": peer, "view": "full" })),
        ("by id alone", json!({ "id": peer })),
    ];
    for (how, args) in &reads {
        let answer = read(&mut reader, args.clone());
        assert!(!answer.to_string().contains(held.as_str()), "{how}: his routine is named: {answer}");
        let row = row_of(&answer, &peer);
        for field in ["turn_routine", "from_routine_turn", "routine_hold"] {
            assert!(row.get(field).is_none(), "{how}: {field}: {row}");
        }
    }
    // Told only that a routine started it, and the queued words whole.
    let row = row_of(&read(&mut reader, json!({ "collection": "threads", "id": peer })), &peer);
    assert_eq!(row["origin"], json!({ "kind": "routine" }), "{row}");
    assert!(row["queued"][0].get("from_routine").is_none() && row["queued"][0]["text"] == "from the routine", "{row}");
    assert_eq!(row["queued"][1]["text"], "from the member", "{row}");
    // A routine it sees is named whole, on its own row.
    let mine = row_of(&read(&mut reader, json!({ "collection": "threads", "id": work })), &work);
    names_it_everywhere(&mine, &open, "its own row");

    // The owner's assistant reads its own row whole, his routine named.
    let mut his_thread = connect_thread(&hub, &owners, t0);
    let routines = read(&mut his_thread, json!({ "collection": "routines", "state": "all" }));
    assert!(routines.to_string().contains(held.as_str()), "the premise: his assistant sees his routine: {routines}");
    let theirs = row_of(&read(&mut his_thread, json!({ "collection": "threads", "id": owners })), &owners);
    names_it_everywhere(&theirs, held.as_str(), "the owner's assistant");
    let listed = read(&mut his_thread, json!({ "collection": "threads", "state": "all", "view": "full" }));
    names_it_everywhere(&row_of(&listed, &owners), held.as_str(), "the owner's assistant's list");
    hub.stop().await;
}
