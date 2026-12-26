//! The owner's call (`ask_01M9RAFCNYK2XMJW6RDE45NQXX`, `allow_home_owner`),
//! on the wire: the member attaching one of the assistant's conversations
//! to a message of his to an open Home thread lets that thread read it
//! (`recall_read`, `record_rows` of `threads`), and that conversation's row
//! alone. What it owns (its pages, asks, tasks, assistant routines) stays
//! held from the thread; another Home thread reads none of it; the owner's
//! assistant thread, not attached, reads as a missing id still.
//! `itm_01M9RAES2R3W2SF7KX5CB74S1W`.
//!
//! Run with `cargo test -p pill-hub --test assistant home_assistant_grant::`.

use crate::common;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::attach::{RefKind, Reference, SendAttached};
use pill_proto::command::*;
use pill_proto::transcript::{EntryBody, MessageFrom};
use pill_proto::wire::EntryFrame;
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

fn read(client: &mut Client, name: &str, args: Value) -> Result<Value, Value> {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    if answer["ok"] == true {
        Ok(answer["result"].clone())
    } else {
        Err(answer)
    }
}

fn ids(client: &mut Client, collection: &str) -> Vec<String> {
    let rows = read(client, "record.rows", json!({ "collection": collection, "state": "all" })).unwrap_or_else(|why| panic!("{collection}: {why}"));
    rows["rows"].as_array().unwrap_or_else(|| panic!("{collection}: {rows}")).iter().filter_map(|row| row["id"].as_str().map(str::to_owned)).collect()
}

/// A message said in a thread, as its node tells the hub.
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

async fn write(hub: &Hub, pieces: Vec<EntryFrame>) {
    let node = NodeId::parse("nod_01JD0000000000000000000009").unwrap();
    for piece in pieces {
        let _ = hub.transcripts.take(&node, &piece);
        hub.transcripts.write(&node, piece).await;
    }
    hub.transcripts.flush().await;
}

/// The threads `recall.search` finds `words` said in, for `client`.
fn found_in(client: &mut Client, words: &str) -> Vec<String> {
    let answer = read(client, "recall.search", json!({ "query": words, "project": "all" })).unwrap_or_else(|why| panic!("recall.search: {why}"));
    answer["transcripts"].as_array().unwrap_or_else(|| panic!("no transcripts: {answer}")).iter().filter_map(|hit| hit["thread"].as_str().map(str::to_owned)).collect()
}

fn recall_read(client: &mut Client, thread: &str) -> Value {
    client.ask(json!({ "do": "read", "name": "recall.read", "args": { "thread": thread } }))
}

fn without(refused: &Value, id: &str) -> String {
    refused.to_string().replace(id, "<id>")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_attached_conversation_is_read_by_its_open_home_thread_alone() {
    let t0 = 1_900_000_000_000;
    let (_scratch, hub, mut member, owner) = start("home-assistant-grant", t0).await;
    let (owners, maya) = assistant_threads(&hub, &owner).await;
    let me = Actor::Member { member: owner.clone() };
    let home = ThreadId::parse(&member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" }))).unwrap();
    let home_two = ThreadId::parse(&member.created("thread.create", json!({ "title": "Tidying up", "harness": "a-harness" }))).unwrap();

    // What Maya's conversation owns: a page, an ask, a task, and an
    // assistant routine of hers.
    let page = PageCreate {
        retention_sources: Default::default(),
        id: None,
        project: None,
        thread: Some(maya.clone()),
        title: "Maya's guest list".into(),
        kind: "markdown".into(),
        content: None,
        blob: format!("sha256:{}", "2".repeat(64)),
        inline: false,
    };
    let page: PageId = made(&apply(&hub, "maya-page", me.clone(), Command::PageCreate(page)).await);
    let raise = json!({
        "thread": maya,
        "title": "Maya's surprise party",
        "context": "Whether to book the table before the weekend fills up.",
        "parts": [{ "kind": "choice", "question": "Which?", "options": [
            { "id": "a", "label": "A", "consequence": "Goes with A." },
            { "id": "b", "label": "B", "consequence": "Goes with B." }
        ] }]
    });
    let raised = apply(&hub, "maya-ask", me.clone(), Command::AskRaise(serde_json::from_value(raise).unwrap())).await;
    let ask: AskId = match &raised.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("{other:?}"),
    };
    let filed = apply(&hub, "maya-item", me.clone(), Command::ItemFile(serde_json::from_value(json!({ "thread": maya, "title": "Maya's flight change" })).unwrap())).await;
    let Output::Filed { item, .. } = &filed.output else { panic!("{:?}", filed.output) };
    let item = item.clone();
    let contact = hub.record.read(|store| Ok(store.all::<Contact>()?.into_iter().find(|c| c.name == "Maya").unwrap().id)).await.unwrap();
    let routine = RoutineUpsert {
        routine: None,
        name: "Maya's weekly check-in".into(),
        owner: Some(contact),
        line: "imessage".into(),
        when: RoutineWhen::Manual,
        text: "Check in".into(),
        on: true,
        model: None,
        harness: None,
        effort: None,
        target: None,
        to: None,
        speed: None,
    };
    let routine: RoutineId = made(&apply(&hub, "maya-routine", me.clone(), Command::AssistantRoutineUpsert(routine)).await);
    let owned = [("pages", page.to_string()), ("asks", ask.to_string()), ("items", item.to_string()), ("routines", routine.to_string())];

    // What was said in her conversation, and in another Home thread's work.
    member.done("thread.register", json!({ "thread": home_two, "title": "Tidying up", "short_desc": "Tidying up the pond." }));
    let you = MessageFrom::Member { member: owner.clone() };
    write(&hub, vec![said(&maya, 1, t0 - 120_000, you.clone(), "The heron pond gate code is 5521")]).await;
    write(&hub, vec![said(&home_two, 1, t0 - 60_000, you, "The heron pond needs new reeds")]).await;

    // Before: Maya's conversation reads to the Home thread as a missing id.
    let mut reader = connect_thread(&hub, &home, t0);
    let gone = recall_read(&mut reader, GHOST);
    assert_ne!(gone["ok"], true, "{gone}");
    let refused = recall_read(&mut reader, maya.as_str());
    assert_eq!(without(&refused, maya.as_str()), without(&gone, GHOST), "before any grant");
    assert!(!ids(&mut reader, "threads").contains(&maya.to_string()), "before any grant, the rows list her conversation");

    // The member attaches it to a message of his to the Home thread.
    let send = SendAttached {
        thread: home.clone(),
        text: "Have a look at what Maya asked".into(),
        notes: Vec::new(),
        refs: vec![Reference { kind: RefKind::Thread, id: maya.to_string() }],
        events: Vec::new(),
        steer: false,
        mentions: Vec::new(),
        attachments: Vec::new(),
        files: Vec::new(),
        stored: Vec::new(),
        promoted_files: Vec::new(),
        execution_target: None,
        draft: None,
    };
    apply(&hub, "attach-maya", me.clone(), Command::ThreadSendAttached(send)).await;
    let granted = hub.record.read({ let home = home.clone(); move |store| Ok(store.find::<Thread>(home.as_str())?.unwrap().granted_threads) }).await.unwrap();
    assert_eq!(granted, vec![maya.clone()]);

    // After: the Home thread reads her conversation, by Memory and by row.
    let read_back = recall_read(&mut reader, maya.as_str());
    assert_eq!(read_back["ok"], true, "{read_back}");
    assert_eq!(read_back["result"]["threads"][0]["thread"], maya.as_str(), "{read_back}");
    let threads = ids(&mut reader, "threads");
    assert!(threads.contains(&maya.to_string()), "granted, the rows leave out her conversation: {threads:?}");
    assert!(!threads.contains(&owners.to_string()), "the owner's assistant thread, never attached, is listed: {threads:?}");
    // Told only what the conversation is: never where it answers her, what it
    // heard or sent, nor what waits in it.
    let rows = read(&mut reader, "record.rows", json!({ "collection": "threads", "state": "all", "view": "full" })).unwrap();
    let hers = rows["rows"].as_array().unwrap().iter().find(|row| row["id"] == maya.as_str()).cloned().unwrap_or_else(|| panic!("her row: {rows}"));
    for field in ["reply_on", "turn_reply_on", "heard", "sent", "wrote_to", "queued", "paths", "node_paths", "folder", "granted_threads", "runs_at", "origin"] {
        assert!(hers.get(field).is_none(), "the granted row carries `{field}`: {hers}");
    }
    assert!(!hers.to_string().contains(MAYA_PHONE), "the granted row carries her number: {hers}");
    assert!(hers["id"] == maya.as_str() && hers.get("state").is_some(), "{hers}");
    assert!(hers["assistant"]["contact_name"] == "Maya" && hers["assistant"].get("line").is_none(), "{hers}");
    // Memory's search keeps her conversation held, the grant or not; the
    // other Home thread's work it finds.
    let found = found_in(&mut reader, "heron");
    assert!(!found.contains(&maya.to_string()), "the granted Home thread's search finds her conversation: {found:?}");
    assert!(found.contains(&home_two.to_string()), "the search finds nothing at all: {found:?}");
    // Its row alone: what it owns stays held.
    for (collection, id) in &owned {
        let listed = ids(&mut reader, collection);
        assert!(!listed.contains(id), "{collection}: the granted thread is given {id}: {listed:?}");
    }
    // Not the owner's assistant thread, which was not attached.
    let refused = recall_read(&mut reader, owners.as_str());
    assert_eq!(without(&refused, owners.as_str()), without(&gone, GHOST), "the owner's assistant thread");

    // Another Home thread is granted nothing.
    let mut other = connect_thread(&hub, &home_two, t0);
    let gone_two = recall_read(&mut other, GHOST);
    let refused = recall_read(&mut other, maya.as_str());
    assert_eq!(without(&refused, maya.as_str()), without(&gone_two, GHOST), "another Home thread");
    assert!(!ids(&mut other, "threads").contains(&maya.to_string()));

    // The member still reads everything it owns.
    for (collection, id) in &owned {
        let all = member.get("read", json!({ "name": "record.rows", "args": { "collection": collection, "state": "all" } }));
        let listed: Vec<String> = all["rows"].as_array().unwrap().iter().filter_map(|row| row["id"].as_str().map(str::to_owned)).collect();
        assert!(listed.contains(id), "the member: {collection} leaves out {id}");
    }

    // Moved into a project, the thread keeps no grant.
    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    member.done("thread.move", json!({ "thread": home, "project": launch }));
    let refused = recall_read(&mut reader, maya.as_str());
    assert_ne!(refused["ok"], true, "moved into a project, it still reads her conversation: {refused}");
    assert!(!ids(&mut reader, "threads").contains(&maya.to_string()));
    hub.stop().await;
}
