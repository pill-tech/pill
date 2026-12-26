//! A contact's conversation and the files it sends: it draws a picture
//! (`render_image`) only when it may reply, and the picture is that
//! contact's own; it reads a file by its path in its own folder alone,
//! and a failed read never names the machine's folders to it; it never
//! sends the owner's files, nor a thread of work its pictures.
//!
//! Run with `cargo test -p pill-hub --test channels contact_pictures::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::attachments::{keep_bytes, outgoing_as, Sender, Stores, UPLOAD_MOST};
use pill_hub::registry::ReadWith;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::wire::{FilePiece, HubFrame, NodeFrame, ReadFile};
use pill_proto::{Actor, ContactId, Envelope, IdGen, MemberId, NodeId, ThreadId};
use serde_json::{json, Value};

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const PLACE: &str = "Guests";

fn at(kind: &str, address: &str) -> pill_proto::ChannelAddress {
    pill_proto::ChannelAddress { kind: kind.into(), address: address.into() }
}

async fn apply(hub: &Hub, id: &str, actor: Actor, command: pill_proto::Command) -> pill_proto::Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

/// The owner's line with the assistant on it, and the place contacts'
/// conversations run at.
async fn assistant_line(hub: &Hub, owner: &MemberId) -> pill_proto::PlaceId {
    use pill_proto::command::*;
    use pill_proto::*;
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
        name: PLACE.into(),
        location: Where::Here,
        at_once: 4,
        when_full: WhenFull::Queue,
    };
    match apply(hub, "place", me, Command::PlaceAdd(place)).await.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

/// A contact who wrote on the line, approved as Trusted, and their
/// conversation's thread.
async fn contact(hub: &Hub, owner: &MemberId, place: &pill_proto::PlaceId, name: &str, phone: &str) -> (ContactId, ThreadId) {
    use pill_proto::command::*;
    use pill_proto::*;
    apply(hub, &format!("hi-{phone}"), Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", phone), format!("hi it's {name}"), 1))).await;
    let from = phone.to_owned();
    let request = hub.record.read(move |store| Ok(store.all::<AssistantRequest>()?.into_iter().find(|r| r.from.address == from).unwrap().id)).await.unwrap();
    let approve = ContactApprove {
        request,
        access: AccessChoice::preset(Tier::Trusted),
        runs_at: Some(RunsAt::Place(place.clone())),
        name: Some(name.into()),
        contact: None,
        confirm_preapproval: false,
        messages: Vec::new(),
        change_access: false,
    };
    apply(hub, &format!("approve-{phone}"), Actor::Member { member: owner.clone() }, Command::AssistantContactApprove(approve)).await;
    let who = name.to_owned();
    hub.record
        .read(move |store| {
            let contact = store.all::<Contact>()?.into_iter().find(|c| c.name == who).unwrap().id;
            let thread = store.all::<Thread>()?.into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact)).unwrap().id;
            Ok((contact, thread))
        })
        .await
        .unwrap()
}

fn read_of(frame: &HubFrame) -> Option<ReadFile> {
    match frame {
        HubFrame::ReadFile(order) => Some(order.clone()),
        _ => None,
    }
}

/// A client speaking as a thread, with the token the hub gave it.
fn as_thread(hub: &Hub, thread: &ThreadId, now: i64) -> Client {
    connect_thread(hub, thread, now)
}

fn picture() -> Value {
    json!({ "kind": "table", "title": "Your order", "columns": [{ "label": "Item" }, { "label": "Qty" }], "rows": [["Lamp", 1], ["Bulbs", 4]] })
}

#[test]
fn a_contacts_conversation_draws_and_sends_only_its_own_files() {
    on_hub_stacks(|| async {
        let scratch = Scratch::new("contact-pictures");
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
        let place = assistant_line(&hub, &owner).await;
        let (maya, maya_thread) = contact(&hub, &owner, &place, "Maya", "+15550111").await;
        let (ali, ali_thread) = contact(&hub, &owner, &place, "Ali", "+15550112").await;
        // Ali may not reply on his own: no auto-reply.
        let mut caps = pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap();
        caps.auto_reply = false;
        let access = pill_proto::AccessChoice { tier: pill_proto::Tier::Custom, caps: Some(caps), seed: None };
        apply(&hub, "ali-quiet", Actor::Member { member: owner.clone() }, pill_proto::Command::AssistantContactSetTier(pill_proto::assistant::ContactSetTier { contact: ali.clone(), access })).await;
        let project = member.created("project.create", json!({ "name": "Shop" }));
        let work: ThreadId = member.created("thread.create", json!({ "project": project, "title": "Restock" })).parse().unwrap();
        let stores = Stores::under(&data);
        let with = ReadWith { now: t0, transcripts: Some(&hub.transcripts), past: None, places: None, way: Some(&hub.way), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        let draw = |thread: &ThreadId| {
            let actor = Actor::Thread { thread: thread.clone() };
            let with = &with;
            let hub = &hub;
            async move { Box::pin(pill_hub::board::read(&hub.record, with, &actor, "render.image", picture())).await }
        };
        let owner_of = |id: &str| std::fs::read_to_string(data.join("uploads").join(".index").join(format!("{id}.owner"))).ok();

        // Maya may reply: her conversation draws, and the picture is hers.
        let drawn = draw(&maya_thread).await.expect("Maya's conversation draws");
        let hers: pill_proto::AttachmentId = drawn["attachment_id"].as_str().unwrap().parse().unwrap();
        assert_eq!(owner_of(hers.as_str()).as_deref(), Some(maya.as_str()), "tagged as Maya's own");
        let (_, maya_tools) = hub.tools.list_for(&maya_thread).await;
        assert!(maya_tools.iter().any(|tool| tool.name == "render_image" && !tool.reads), "offered, and not as read-only");

        // Ali may not reply: no `render_image` in his list, and refused when
        // called anyway, through the tools' way or straight on the socket.
        let (_, ali_tools) = hub.tools.list_for(&ali_thread).await;
        assert!(!ali_tools.iter().any(|tool| tool.name == "render_image"), "not offered to a contact who may not reply");
        let refused = draw(&ali_thread).await.expect_err("refused");
        assert!(refused.contains("not one of this thread's tools"), "{refused}");
        let mut socket = as_thread(&hub, &ali_thread, t0);
        let said = socket.ask(json!({ "do": "read", "name": "render.image", "args": picture() }));
        assert_eq!(said["ok"], false, "{said}");
        assert!(said.to_string().contains("not one of this thread's tools"), "{said}");
        let before = std::fs::read_dir(data.join("uploads").join(".index")).map(|d| d.count()).unwrap_or(0);
        let _ = socket.ask(json!({ "do": "read", "name": "render.image", "args": picture() }));
        assert_eq!(std::fs::read_dir(data.join("uploads").join(".index")).map(|d| d.count()).unwrap_or(0), before, "nothing kept for a refused call");

        // Whose files each may send: Maya hers, never the owner's; a thread of
        // work the owner's, never Maya's.
        let png = pill_hub::visual_render::draw(&serde_json::from_value(picture()).unwrap()).unwrap().png;
        let owners = keep_bytes(&stores, &png, Some("plan.png"), &Sender::Owner, t0, UPLOAD_MOST).unwrap();
        let as_maya = hub.way.sender_of(&Actor::Thread { thread: maya_thread.clone() }).await;
        let as_work = hub.way.sender_of(&Actor::Thread { thread: work.clone() }).await;
        assert_eq!(as_maya, Sender::Contact(maya.to_string()));
        assert_eq!(as_work, Sender::Work(Some(project.parse().unwrap())), "a thread of work sends from its own project");
        let owners_id = [owners.id.to_string()];
        let hers_id = [hers.to_string()];
        assert!(outgoing_as(&owners_id, &stores, &[], t0, &as_maya).unwrap_err().contains("is not a file this hub keeps"));
        assert!(outgoing_as(&hers_id, &stores, &[], t0, &as_maya).is_ok(), "her own");
        assert!(outgoing_as(&hers_id, &stores, &[], t0, &as_work).unwrap_err().contains("is not a file this hub keeps"));
        // The owner's own, never carried to the thread's project: not one it
        // may name (M8); once a message carried it there, it is.
        assert!(outgoing_as(&owners_id, &stores, &[], t0, &as_work).unwrap_err().contains("is not a file this hub keeps"), "the owner's, never carried to Shop");
        pill_hub::attachments::carry(&stores.uploads, &owners.id, &project.parse().unwrap());
        assert!(outgoing_as(&owners_id, &stores, &[], t0, &as_work).is_ok(), "carried to Shop");

        // A file by its path: both are let read `/srv/shared`, but Maya's
        // conversation reads in its own folder alone; a failed read is told
        // her in plain words, never the machine's folders.
        for thread in [&maya_thread, &work] {
            member.done("thread.allow_paths", json!({ "thread": thread, "paths": ["/srv/shared"], "why": "Shared photos" }));
        }
        let node_id: NodeId = IdGen::new().id(1);
        let key = "the-guests-node-key";
        member.done("node.pair", json!({ "id": node_id, "name": PLACE, "public_key": pill_hub::keys::digest(key) }));
        let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
        wait("the node, connected", SOON, || (member.get("nodes", json!({}))["nodes"][0]["connected"] == true).then_some(()));
        let read = |thread: &ThreadId, sender: Sender| {
            let (way, thread) = (hub.way.clone(), thread.clone());
            tokio::spawn(async move { way.thread_file(&thread, &sender, "/srv/shared/photo.png", 2 << 20).await })
        };
        let pending = read(&maya_thread, as_maya.clone());
        let order = node.until("Maya's read", read_of).await;
        assert_eq!(order.thread.as_ref(), Some(&maya_thread));
        assert!(!order.unrestricted, "a contact's read is never a member's own: {order:?}");
        assert!(!order.within.iter().any(|path| path == "/srv/shared"), "her own folder alone: {:?}", order.within);
        let leak = "/Users/someone/.pill/node/threads/x is outside the folders this may read";
        node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), error: Some(leak.into()), ..FilePiece::default() })).await;
        let why = pending.await.unwrap().unwrap_err();
        assert_eq!(why, "/srv/shared/photo.png could not be read from this conversation's folder");
        assert!(!why.contains("/Users"), "{why}");
        let pending = read(&work, as_work.clone());
        let order = node.until("the work thread's read", read_of).await;
        assert!(order.unrestricted, "a thread of work reads any file on its machine: {order:?}");
        assert!(order.within.iter().any(|path| path == "/srv/shared"), "{:?}", order.within);
        node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), error: Some(leak.into()), ..FilePiece::default() })).await;
        let why = pending.await.unwrap().unwrap_err();
        assert!(why.contains("outside the folders this may read"), "a thread of work is told what the machine said: {why}");
        node.close().await;
        drop(socket);
        let _ = ali_thread;
        hub.stop().await;
    })
}

/// A contact's conversation sends words alone (`contact_thread_may`): its
/// `thread.send` naming a file stays a `thread.send`, never made the
/// `thread.send_attached` a thread of work's is, so the guard never
/// refuses it and no file reaches the message.
#[test]
fn a_contacts_plain_send_naming_a_file_stays_words() {
    on_hub_stacks(|| async {
        let scratch = Scratch::new("contact-plain-send");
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
        let place = assistant_line(&hub, &owner).await;
        let (maya, maya_thread) = contact(&hub, &owner, &place, "Maya", "+15550111").await;
        let stores = Stores::under(&data);
        let png = pill_hub::visual_render::draw(&serde_json::from_value(picture()).unwrap()).unwrap().png;
        let hers = keep_bytes(&stores, &png, Some("order.png"), &Sender::Contact(maya.to_string()), t0, UPLOAD_MOST).unwrap();
        let words = format!("Your order [[pill:att:{}:order.png]]", hers.id);
        // A trusted contact's conversation that runs tools is offered
        // `thread_send` (for its own helpers): its token on the socket sends,
        // and that send stays words too.
        let mut socket = as_thread(&hub, &maya_thread, t0);
        let on_socket = socket.cmd("thread.send", json!({ "thread": maya_thread, "text": words }));
        assert!(on_socket.is_ok(), "{on_socket:?}");
        // Through the hub's way in, its own send goes through as words.
        let sent = hub.way.send(Actor::Thread { thread: maya_thread.clone() }, None, "thread.send", json!({ "thread": maya_thread, "text": words }), Vec::new()).await;
        assert!(sent.is_ok(), "a Trusted contact's own send goes through: {sent:?}");
        let of = maya_thread.clone();
        let row = hub.record.read(move |store| store.find::<pill_proto::Thread>(of.as_str())).await.unwrap().unwrap();
        let message = row.queued.last().expect("queued");
        assert_eq!(message.text, words, "words as written");
        assert!(row.queued.iter().all(|message| message.attachments.is_empty()), "no file reaches a contact's message");
        drop(socket);
        hub.stop().await;
    })
}

/// A contact's tools change and change back (Trusted, then no auto-reply,
/// then Trusted again): the list sent the third time is the first one, and
/// its order has an id of its own, so a node that noted the first order
/// done takes it, rather than answering it from what it noted and keeping
/// the second list. The same list asked for again is the same order, and
/// its name is what the runner keeps as what the node holds.
#[test]
fn a_contacts_tools_changed_back_go_under_an_order_of_their_own() {
    on_hub_stacks(|| async {
        let scratch = Scratch::new("tools-changed-back");
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(1_900_000_000_000));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let place = assistant_line(&hub, &owner).await;
        let (ali, thread) = contact(&hub, &owner, &place, "Ali", "+15550112").await;
        let me = Actor::Member { member: owner.clone() };
        let tools_of = |frame: HubFrame| match frame {
            HubFrame::Tools(order) => order,
            other => panic!("not a tools order: {other:?}"),
        };
        let draws = |order: &pill_proto::wire::ToolsOrder| order.tools.iter().any(|tool| tool.name == "render_image");

        // Trusted: the first list. Before any order its name is the bare
        // digest; after it, the order's own name (what the socket's `tools`
        // read gives, and the runner keeps as what the node holds).
        let (bare, _) = hub.tools.list_for(&thread).await;
        assert!(!bare.is_empty() && !bare.contains('.'), "no order yet: the bare digest, {bare}");
        let (name_a, first) = hub.tools.order_for(&thread).await;
        let first = tools_of(first);
        assert!(name_a.starts_with(&format!("{bare}.")), "{name_a} is named for {bare}");
        assert_eq!(hub.tools.list_for(&thread).await.0, name_a, "read back: the order's name");
        assert!(draws(&first), "a Trusted contact draws");
        assert_eq!(first.id, format!("tools:{thread}:{name_a}"), "the id ends with the list's name");
        let (again, same) = hub.tools.order_for(&thread).await;
        assert_eq!((again.as_str(), tools_of(same).id), (name_a.as_str(), first.id.clone()), "asked again: the same order");

        // No auto-reply: another list, another order.
        let mut caps = pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap();
        caps.auto_reply = false;
        let quiet = pill_proto::AccessChoice { tier: pill_proto::Tier::Custom, caps: Some(caps), seed: None };
        apply(&hub, "ali-quiet", me.clone(), pill_proto::Command::AssistantContactSetTier(pill_proto::assistant::ContactSetTier { contact: ali.clone(), access: quiet })).await;
        let (changed, _) = hub.tools.list_for(&thread).await;
        assert!(!changed.contains('.') && changed != bare, "changed, not ordered yet: its bare digest, {changed}");
        let (name_b, second) = hub.tools.order_for(&thread).await;
        let second = tools_of(second);
        assert_eq!(hub.tools.list_for(&thread).await.0, name_b);
        assert!(!draws(&second), "a contact who may not reply does not draw");
        assert_ne!(name_b, name_a);
        assert_ne!(second.id, first.id);

        // Trusted again: the first list, under an order of its own.
        let trusted = pill_proto::AccessChoice::preset(pill_proto::Tier::Trusted);
        apply(&hub, "ali-trusted-again", me, pill_proto::Command::AssistantContactSetTier(pill_proto::assistant::ContactSetTier { contact: ali.clone(), access: trusted })).await;
        assert_eq!(hub.tools.list_for(&thread).await.0, bare, "the first list again, not ordered yet: never the first A's name");
        let (name_a2, third) = hub.tools.order_for(&thread).await;
        let third = tools_of(third);
        assert_eq!(hub.tools.list_for(&thread).await.0, name_a2);
        assert_eq!(third.tools, first.tools, "the list changed back is the first list");
        assert_ne!(third.id, first.id, "never the first order's id, which the node answers as done");
        assert_ne!(third.id, second.id);
        assert_ne!(name_a2, name_a, "the runner does not take the node to hold it already");
        assert_eq!(third.id, format!("tools:{thread}:{name_a2}"));
        let (again, same) = hub.tools.order_for(&thread).await;
        assert_eq!((again.as_str(), tools_of(same).id), (name_a2.as_str(), third.id.clone()), "asked again: the same order");
    })
}

/// One transparent pixel, as a PNG.
const PIXEL: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89,
];

/// A contact's conversation, a project's worker and a thread the record
/// does not have send `picture.upload`: refused before the hub reads it,
/// and not one byte is kept. The project's Hive keeps it.
#[test]
fn a_contacts_conversation_or_an_unknown_thread_keeps_no_picture() {
    on_hub_stacks(|| async {
        use pill_hub::pictures::{base64_encode, Pictures};
        let scratch = Scratch::new("contact-no-picture");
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
        let place = assistant_line(&hub, &owner).await;
        let (_, maya_thread) = contact(&hub, &owner, &place, "Maya", "+15550111").await;
        let project = member.created("project.create", json!({ "name": "Shop" }));
        // The member's thread in the project is its Hive; it starts a worker.
        let work: ThreadId = member.created("thread.create", json!({ "project": project, "title": "Restock" })).parse().unwrap();
        let role = member.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Worker", "harness": "a-harness" }));
        let start: pill_proto::Command = serde_json::from_value(json!({ "name": "thread.create", "args": { "project": project, "role": role, "title": "Count the shelves" } })).unwrap();
        let worker: ThreadId = match hub.way.apply(Envelope::new("start-worker", Actor::Thread { thread: work.clone() }, start)).await.unwrap().output {
            pill_proto::Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        };
        let (hive_id, worker_id) = (work.clone(), worker.clone());
        let callers = hub.record.read(move |store| Ok((pill_hub::tools::caller_in(store, &hive_id)?, pill_hub::tools::caller_in(store, &worker_id)?))).await.unwrap();
        assert!(matches!(callers, (pill_hub::tools::AssistantCaller::Hive, pill_hub::tools::AssistantCaller::Worker { .. })), "{callers:?}");
        let unknown: ThreadId = IdGen::new().id(t0);
        let upload = || -> pill_proto::Command { serde_json::from_value(json!({ "name": "picture.upload", "args": { "data": base64_encode(PIXEL) } })).unwrap() };
        let pictures = Pictures::new(data.join("pictures"));
        let at = Pictures::at_of(PIXEL);

        for (n, thread) in [&maya_thread, &worker, &unknown].into_iter().enumerate() {
            let sent = hub.way.apply(Envelope::new(format!("upload-{n}"), Actor::Thread { thread: thread.clone() }, upload())).await;
            assert!(matches!(sent, Err(pill_proto::Rejected::NotAllowed { .. })), "{thread}: {sent:?}");
            assert!(pictures.get(&at).is_none(), "{thread}: a picture was kept");
            let kept = std::fs::read_dir(data.join("pictures")).map(|dir| dir.count()).unwrap_or(0);
            assert_eq!(kept, 0, "{thread}: bytes were written");
        }
        // The project's Hive: kept, nothing asked.
        let sent = hub.way.apply(Envelope::new("upload-work", Actor::Thread { thread: work }, upload())).await.unwrap();
        assert_eq!(sent.output, pill_proto::Output::Picture { at: at.clone() });
        assert!(pictures.get(&at).is_some());
        hub.stop().await;
    })
}

/// `itm_01MA9CEQ2942NBFV1D2X0SEEN9` (Step 4): a file a contact's
/// conversation names in an ask it raises is read in its own folder alone
/// (never as the owner's own read), and kept as that contact's: a thread of
/// work never sends it. One it may not read is refused in plain words,
/// never the machine's folders, with nothing kept.
#[test]
fn a_contacts_ask_keeps_only_its_own_folders_files_as_its_own() {
    on_hub_stacks(|| async {
        let scratch = Scratch::new("contact-ask-media");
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
        let place = assistant_line(&hub, &owner).await;
        let (maya, maya_thread) = contact(&hub, &owner, &place, "Maya", "+15550111").await;
        let node_id: NodeId = IdGen::new().id(1);
        let key = "the-guests-node-key";
        member.done("node.pair", json!({ "id": node_id, "name": PLACE, "public_key": pill_hub::keys::digest(key) }));
        let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
        wait("the node, connected", SOON, || (member.get("nodes", json!({}))["nodes"][0]["connected"] == true).then_some(()));
        let index = || std::fs::read_dir(data.join("uploads").join(".index")).map(|d| d.flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".json")).count()).unwrap_or(0);
        let ask = |title: &str, src: &str| {
            let args = json!({
                "title": title,
                "context": "Maya asked which lamp to order; each answer tells her which one ships.",
                "blocks": [{ "kind": "media", "src": src }],
                "parts": [{ "kind": "choice", "question": "Which lamp?", "options": [{ "id": "a", "label": "Brass", "consequence": "Ships Friday." }, { "id": "b", "label": "Steel", "consequence": "Ships Monday." }] }],
            });
            let (way, thread) = (hub.way.clone(), maya_thread.clone());
            tokio::spawn(async move { way.send(Actor::Thread { thread }, None, "ask.raise", args, Vec::new()).await })
        };
        let png = pill_hub::visual_render::draw(&serde_json::from_value(picture()).unwrap()).unwrap().png;

        // Read in her own folder alone, as her conversation's read is.
        let before = index();
        let raising = ask("Which lamp", "lamp.png");
        let order = node.until("her ask's file", read_of).await;
        assert_eq!(order.thread.as_ref(), Some(&maya_thread));
        assert!(!order.unrestricted, "a contact's read is never the owner's own: {order:?}");
        node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), size: png.len() as u64, base64: Some(pill_hub::pictures::base64_encode(&png)), length: png.len() as u64, ..FilePiece::default() })).await;
        match raising.await.unwrap() {
            // Raised: kept as hers, never the owner's to send.
            Ok(_) => {
                let rows = member.get("rows", json!({ "kind": "ask" }));
                let src = rows.as_array().cloned().unwrap_or_default().into_iter().map(|r| r["row"].clone()).find(|a| a["title"] == "Which lamp").expect("the ask")["blocks"][0]["src"].as_str().unwrap().to_owned();
                let id: pill_proto::AttachmentId = src.strip_prefix("pill-att://").expect("kept").parse().unwrap();
                let stores = Stores::under(&data);
                assert!(pill_hub::attachments::may_send(&stores.uploads, &id, &Sender::Contact(maya.to_string())), "hers");
                assert!(!pill_hub::attachments::may_send(&stores.uploads, &id, &Sender::Work(None)), "never a thread of work's");
                assert!(!pill_hub::attachments::may_send(&stores.uploads, &id, &Sender::Contact("con_someone_else".into())));
            }
            // Not an ask her conversation may raise: nothing of it kept.
            Err(_) => assert_eq!(index(), before, "nothing kept for a refused ask"),
        }

        // One she may not read: refused in plain words, nothing kept.
        let before = index();
        let raising = ask("Their photo", "/srv/shared/photo.png");
        let order = node.until("the read outside her folder", read_of).await;
        let leak = "/Users/someone/.pill/node/threads/x is outside the folders this may read";
        node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), error: Some(leak.into()), ..FilePiece::default() })).await;
        let why = format!("{:?}", raising.await.unwrap().expect_err("refused"));
        assert!(!why.contains("/Users"), "never the machine's folders: {why}");
        assert_eq!(index(), before);
        node.close().await;
        hub.stop().await;
    })
}

/// [`on_hub_stacks`] gives the thread it blocks on, its workers and its
/// blocking threads more than 2 MiB of stack, whatever `RUST_MIN_STACK`
/// says.
#[test]
fn a_hub_test_runs_on_threads_with_room_for_the_hubs_futures() {
    let touched = on_hub_stacks(|| async {
        let worker = tokio::spawn(async { touch_deep_stack() }).await.expect("the task ends");
        let blocking = tokio::task::spawn_blocking(touch_deep_stack).await.expect("the blocking task ends");
        [touch_deep_stack(), worker, blocking]
    });
    assert_eq!(touched, [0, 0, 0]);
}
