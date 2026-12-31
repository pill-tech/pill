//! A contact's conversation whose wiki goes is told so once, on its node
//! (Contact Wikis residual M6, N3): its turns open with the contact wiki
//! index the owner's matrix gives; the owner turns that contact's wiki
//! `Off`; the next `StartTurn` carries, in the index's place, the one-shot
//! tool-neutral withdrawal line (and the thread is offered no `wiki_*`
//! tool), and the turn after carries no wiki at all.
//!
//! The hub runs in this process and a stand-in node takes the turns, so the
//! opening is the one the runner's digest flow sends (`opening_to_send`),
//! never one built by hand.
//!
//! Run with `cargo test -p pill-hub --test memory contact_wiki_withdrawn::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, SystemClock};
use pill_proto::command::*;
use pill_proto::wire::{HubFrame, NodeFrame, Opening, TurnOutcome};
use pill_proto::*;
use serde_json::json;

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const MAYA_PHONE: &str = "+15550111";
const KEY: &str = "the-key-of-the-contact-wiki-node";
/// What stands in a turn's wiki index for one the node had (the runner's
/// `WIKI_WITHDRAWN`, pinned word for word in its unit test too).
const WIKI_WITHDRAWN: &str = "The wiki index given earlier no longer holds: do not rely on anything it listed.";

async fn apply(hub: &Hub, id: &str, actor: Actor, command: Command) -> Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

struct World {
    _scratch: Scratch,
    hub: Hub,
    _member: Client,
    node: StandIn,
    /// The next seq the node writes a piece of Maya's conversation at.
    seq: u64,
}

/// Maya writes on the owner's line again: her conversation's next turn.
async fn maya_says(w: &World, id: &str, text: &str) {
    apply(&w.hub, id, Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", MAYA_PHONE), text, now_ms()))).await;
}

/// The opening `thread`'s node is sent as its next turn starts, the turn
/// taken: none when the node has it already. A turn that never comes says
/// where the thread stands.
async fn next_opening(w: &mut World, thread: &ThreadId) -> Option<Opening> {
    let wanted = w.node.until("the conversation's turn", |frame| match frame {
        HubFrame::StartTurn(turn) if &turn.thread == thread => Some((turn.id.clone(), turn.opening.clone())),
        _ => None,
    });
    let Ok((turn, opening)) = tokio::time::timeout(Duration::from_secs(25), wanted).await else {
        let id = thread.clone();
        let row = w.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap();
        panic!("no turn of {thread} came; its row: {row:#?}");
    };
    w.node.applied(&turn).await;
    opening
}

/// The turn of `thread` under way on the node ends; waits until the hub
/// has the thread at rest.
async fn turn_over(w: &mut World, thread: &ThreadId) {
    let seq = w.seq;
    w.seq += 2;
    w.node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    w.node.send(&NodeFrame::Entry(mark_piece(thread, seq + 1, ended(TurnOutcome::Completed)))).await;
    for _ in 0..200 {
        let state = w.hub.record.read({
            let thread = thread.clone();
            move |store| Ok(store.find::<Thread>(thread.as_str())?.map(|row| row.state))
        });
        if state.await.unwrap() != Some(ThreadState::Running) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{thread}'s turn never ended");
}

async fn wiki_tools(w: &World, thread: &ThreadId) -> Vec<String> {
    let (_, list) = w.hub.tools.list_for(thread).await;
    list.into_iter().map(|tool| tool.name).filter(|name| name.starts_with("wiki_")).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_wiki_turned_off_is_withdrawn_once_on_the_next_start_turn() {
    let scratch = Scratch::new("contact-wiki-withdrawn");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(SystemClock);
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    // A contact's conversation names no role: it runs on the hub's harness.
    config.harness = Some("a-harness".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let node_id = NodeId::parse("nod_01JD0000000000000000000093").unwrap();
    member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(KEY) }));
    // Her access is cut down below, so she runs in the node's Isolated VM
    // throughout: a contact held back from anything runs nowhere else.
    let node = StandIn::welcomed_asking_with_vm(&format!("ws://{}", hub.node_address()), node_id.as_str(), KEY, &["a-harness"]).await;
    apply(&hub, "vm", Actor::Hub, has_a_vm(&node_id)).await;
    let me = Actor::Member { member: owner.clone() };
    let mut w = World { _scratch: scratch, hub, _member: member, node, seq: 1 };

    // The owner's iMessage line with the assistant on it; Maya writes on
    // it and is approved Trusted, her conversation run on the node.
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
    apply(&w.hub, "plugin", Actor::Hub, Command::HubPluginBuiltIn(plugin)).await;
    let line = ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at("phone", OWNER_PHONE)), ..ChannelAdd::default() };
    apply(&w.hub, "line", me.clone(), Command::ChannelAdd(line)).await;
    maya_says(&w, "maya-hi", "hi it's Maya").await;
    let request = w.hub.record.read(|store| Ok(store.all::<AssistantRequest>()?.into_iter().find(|r| r.from.address == MAYA_PHONE).expect("held").id)).await.unwrap();
    let approve = ContactApprove {
        request,
        access: AccessChoice::preset(Tier::Trusted),
        runs_at: Some(RunsAt::Vm(node_id.clone())),
        name: Some("Maya".into()),
        contact: None,
        confirm_preapproval: false,
        preapproval: None,
        messages: Vec::new(),
        change_access: false,
    };
    apply(&w.hub, "approve", me.clone(), Command::AssistantContactApprove(approve)).await;
    let (maya, hers) = w
        .hub
        .record
        .read(|store| {
            let maya = store.all::<Contact>()?.into_iter().find(|c| c.name == "Maya").expect("Maya").id;
            let hers = store.all::<Thread>()?.into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == maya)).expect("her conversation").id;
            Ok((maya, hers))
        })
        .await
        .unwrap();

    // Her held message's turn, if approving started one: taken and ended.
    let held = w.node.until("her held message's turn", |frame| match frame {
        HubFrame::StartTurn(turn) if turn.thread == hers => Some(turn.clone()),
        _ => None,
    });
    let first = match tokio::time::timeout(Duration::from_secs(10), held).await {
        Ok(turn) => {
            w.node.applied(&turn.id).await;
            turn_over(&mut w, &hers).await;
            Some(turn.opening)
        }
        Err(_) => None,
    };

    // The owner keeps a page in her wiki; her next turn opens with an
    // index naming it.
    let page = WikiWrite {
        contact: Some(maya.clone()),
        slug: "garden".into(),
        title: Some("Garden".into()),
        summary: Some("The lantern garden she likes".into()),
        body: "Maya likes the lantern garden on Fridays.".into(),
        ..Default::default()
    };
    apply(&w.hub, "page", me.clone(), Command::WikiWrite(page)).await;
    maya_says(&w, "maya-2", "what do you remember about me?").await;
    let opening = next_opening(&mut w, &hers).await;
    let index = opening.as_ref().and_then(|o| o.wiki.clone()).unwrap_or_else(|| panic!("her index, given: {opening:?} (first: {first:?})"));
    assert!(index.contains("garden") && index.contains(maya.as_str()), "{index}");
    assert_ne!(index, WIKI_WITHDRAWN);
    assert!(!wiki_tools(&w, &hers).await.is_empty(), "the premise: her conversation reaches her wiki");
    turn_over(&mut w, &hers).await;

    // The owner turns her contact wiki off.
    let caps = Capabilities { wiki: Some(ContactWikiMode::Off), ..Capabilities::preset(Tier::Trusted).unwrap() };
    let off = ContactSetTier { contact: maya.clone(), access: AccessChoice { tier: Tier::Custom, caps: Some(caps), seed: None } };
    apply(&w.hub, "wiki-off", me.clone(), Command::AssistantContactSetTier(off)).await;

    // Her next turn: the index withdrawn once, in its place, by words that
    // name no tool; and she is offered no wiki tool.
    maya_says(&w, "maya-3", "and now?").await;
    let opening = next_opening(&mut w, &hers).await.expect("an opening withdrawing the index");
    assert_eq!(opening.wiki.as_deref(), Some(WIKI_WITHDRAWN), "{opening:?}");
    assert!(!opening.wiki.as_deref().unwrap().contains("wiki_"), "names no tool");
    let rules = opening.rules.join("\n");
    assert!(!rules.contains("garden") && !rules.contains("wiki_write"), "{rules}");
    assert_eq!(wiki_tools(&w, &hers).await, Vec::<String>::new());
    turn_over(&mut w, &hers).await;

    // The turn after: nothing of a wiki, withdrawn or given.
    maya_says(&w, "maya-4", "thanks").await;
    let opening = next_opening(&mut w, &hers).await;
    assert_eq!(opening.as_ref().and_then(|o| o.wiki.clone()), None, "withdrawn once: {opening:?}");
    turn_over(&mut w, &hers).await;

    w.node.close().await;
    w.hub.stop().await;
}
