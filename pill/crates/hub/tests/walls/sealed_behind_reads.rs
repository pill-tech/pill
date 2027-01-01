//! How many items wait behind an item (`Item.behind`, and an ask's
//! `behind`, copied from its item's) is counted, for a thread, only over
//! the work that thread sees. The record keeps the member's count, every
//! waiter on both sides of every wall; a thread reading an item or an ask
//! (`record.rows`, `entities.resolve`) is told only the waiters it sees,
//! reached through items and holds it sees, so it never learns of work
//! behind a sealed compartment's wall or in one of the assistant's
//! conversations held from it:
//!
//! - a sealed waiter (or one the owner's assistant owes) on an open item
//!   counts for the member and not for the open thread;
//! - a hold across the wall released by an open item counts none of what
//!   it parks for the open thread, not even the open items it parks: the
//!   thread does not see the hold, so not that the item releases it;
//! - a chain through a hidden item (`open <- sealed <- open`) stops at it;
//! - an ask no longer open tells the open thread nothing it counted;
//! - `entities.resolve` leaves `behind` out when nothing the thread sees
//!   waits, and counts only what it sees when some of it does;
//! - what a thread sees whole (direct chains, a seen hold, a diamond, a
//!   sealed thread's own chain, the owner's assistant's own waiter) counts
//!   as the record counts it;
//! - an ask a thread raises itself (`ask_raise`) is answered with no
//!   `behind` at all: the record's count there is the member's.
//!
//! `itm_01M9P0HD969C6XTYAPKPYSNQVF` (`#9347` Note 2).
//!
//! Run with `cargo test -p pill-hub --test walls sealed_behind_reads::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::{Config, Hub, ManualClock, ToolSurfaces};
use pill_proto::command::*;
use pill_proto::wire::{HubFrame, NodeFrame, ToolCallFrame};
use pill_proto::*;
use serde_json::{json, Value};

const SENDBLUE: &str = "dev.pill.sendblue";

fn read(client: &mut Client, name: &str, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    assert_eq!(answer["ok"], true, "`{name}`: {answer}");
    answer["result"].clone()
}

fn filed(member: &mut Client, args: Value) -> String {
    let done = member.done("item.file", args);
    done["output"]["item"].as_str().unwrap_or_else(|| panic!("no item: {done}")).to_owned()
}

/// `waiter` waits on `on`, as the member sets it.
fn waits(member: &mut Client, waiter: &str, on: &str) {
    member.done("wait.add", json!({ "waiter": { "kind": "item", "item": waiter }, "on": { "kind": "item", "item": on } }));
}

/// A hold the member sets on `items`, released by `releasing` closing.
fn hold(member: &mut Client, releasing: &str, items: &[&String]) -> String {
    member.created("hold.set", json!({ "reason": "Waiting on the printer", "releases": { "kind": "item", "item": releasing }, "items": items }))
}

/// The one row of `collection` with this id `reader` reads, by its id.
fn row_by_id(reader: &mut Client, collection: &str, id: &str) -> Value {
    let mut args = json!({ "collection": collection, "id": id, "view": "full" });
    if collection == "asks" {
        args["state"] = json!("all");
    }
    let rows = read(reader, "record.rows", args);
    let found: Vec<&Value> = rows["rows"].as_array().unwrap().iter().filter(|row| row["id"] == id).collect();
    assert_eq!(found.len(), 1, "{collection} {id} is read once by its id: {rows}");
    found[0].clone()
}

/// The row of `collection` with this id in `reader`'s whole list, read
/// page by page.
fn row_listed(reader: &mut Client, collection: &str, id: &str) -> Value {
    let mut cursor: Option<String> = None;
    for _ in 0..100 {
        let mut args = json!({ "collection": collection, "view": "full", "limit": 1000 });
        if collection == "asks" {
            args["state"] = json!("all");
        }
        if let Some(cursor) = &cursor {
            args["cursor"] = json!(cursor);
        }
        let rows = read(reader, "record.rows", args);
        if let Some(row) = rows["rows"].as_array().unwrap().iter().find(|row| row["id"] == id) {
            return row.clone();
        }
        match rows["next_cursor"].as_str() {
            Some(next) => cursor = Some(next.to_owned()),
            None => panic!("{collection} {id} is listed: {rows}"),
        }
    }
    panic!("{collection} {id} is listed within 100 pages")
}

/// How many wait behind an item or an ask as `reader` reads it, listed and
/// by its id alike (none: left out, as at zero).
fn behind(reader: &mut Client, collection: &str, id: &str) -> u64 {
    let one = row_by_id(reader, collection, id);
    let listed = row_listed(reader, collection, id);
    assert_eq!(one["behind"], listed["behind"], "{collection} {id} reads alike listed and by its id: {one} / {listed}");
    match &one["behind"] {
        Value::Null => 0,
        Value::Number(n) => {
            let n = n.as_u64().unwrap();
            assert!(n > 0, "a zero is left out, as the record leaves it: {one}");
            n
        }
        other => panic!("behind is a count: {other}"),
    }
}

/// The item's hover card as `reader` resolves it.
fn card(reader: &mut Client, id: &str) -> Value {
    let resolved = read(reader, "entities.resolve", json!({ "ids": [id] }));
    resolved["entities"][id].clone()
}

fn raise_on(member: &mut Client, thread: &str, item: &str) -> String {
    let done = member.done(
        "ask.raise",
        json!({
            "thread": thread,
            "item": item,
            "title": "Which paper?",
            "blocking": false,
            "parts": [{ "id": "p1", "kind": "text", "question": "Which paper should it be?", "multiline": false, "required": true }]
        }),
    );
    done["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {done}")).to_owned()
}

async fn apply(hub: &Hub, id: &str, actor: Actor, command: Command) -> Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

/// The owner's iMessage line with his assistant on it: his assistant
/// thread, outside every project.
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
    let line = ChannelAdd {
        name: "imessage".into(),
        plugin: Some(SENDBLUE.into()),
        assistant: true,
        member_address: Some(ChannelAddress { kind: "phone".into(), address: "+15550100".into() }),
        ..ChannelAdd::default()
    };
    apply(hub, "line", me, Command::ChannelAdd(line)).await;
    hub.record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread"))).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn behind_counts_only_the_waiters_a_thread_sees() {
    let scratch = Scratch::new("sealed-behind-reads");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));

    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "Clients", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let open_thread = member.created("thread.create", json!({ "project": launch, "title": "Print run" }));
    let sealed_thread = member.created("thread.create", json!({ "project": client_a, "title": "Clause review" }));
    let assistant = owners_assistant(&hub, &owner).await;

    let open = |member: &mut Client, title: &str| filed(member, json!({ "project": launch, "title": title }));
    let vault = |member: &mut Client, title: &str| filed(member, json!({ "project": client_a, "title": title }));

    // 1. A sealed item waits on an open one.
    let direct = open(&mut member, "Order the paper stock");
    let direct_sealed = vault(&mut member, "Audit the client ledger");
    waits(&mut member, &direct_sealed, &direct);

    // 2. Holds across the wall released by open items: one parking a
    // sealed item, one parking a sealed item and an open one.
    let mixed_one = open(&mut member, "Book the printing press");
    let mixed_one_sealed = vault(&mut member, "Sign the retainer letter");
    hold(&mut member, &mixed_one, &[&mixed_one_sealed]);
    let mixed_two = open(&mut member, "Choose the poster ink");
    let mixed_two_sealed = vault(&mut member, "Review the indemnity clause");
    let mixed_two_open = open(&mut member, "Proof the poster colours");
    hold(&mut member, &mixed_two, &[&mixed_two_sealed, &mixed_two_open]);

    // 3. Each side's own: an open chain, an open hold, an open diamond, a
    // sealed chain.
    let chain = open(&mut member, "Draft the press release");
    let chain_mid = open(&mut member, "Edit the press release");
    let chain_end = open(&mut member, "Send the press release");
    waits(&mut member, &chain_mid, &chain);
    waits(&mut member, &chain_end, &chain_mid);
    let held_by_open = open(&mut member, "Rent the venue hall");
    let held_open = open(&mut member, "Seat the venue guests");
    hold(&mut member, &held_by_open, &[&held_open]);
    let diamond = open(&mut member, "Pick the launch date");
    let diamond_left = open(&mut member, "Invite the journalists");
    let diamond_right = open(&mut member, "Order the catering");
    let diamond_end = open(&mut member, "Run the launch evening");
    waits(&mut member, &diamond_left, &diamond);
    waits(&mut member, &diamond_right, &diamond);
    waits(&mut member, &diamond_end, &diamond_left);
    waits(&mut member, &diamond_end, &diamond_right);
    let vault_chain = vault(&mut member, "Close the client quarter");
    let vault_chain_next = vault(&mut member, "File the client return");
    waits(&mut member, &vault_chain_next, &vault_chain);

    // 4. A chain through a hidden item: open <- sealed <- open.
    let bridge = open(&mut member, "Print the brochure proofs");
    let bridge_sealed = vault(&mut member, "Check the client trademark");
    let bridge_open = open(&mut member, "Ship the brochure boxes");
    waits(&mut member, &bridge_sealed, &bridge);
    waits(&mut member, &bridge_open, &bridge_sealed);

    // 5. An item the owner's assistant owes waits on an open one.
    let errand = open(&mut member, "Confirm the courier slot");
    let errand_waiter = filed(&mut member, json!({ "thread": assistant, "title": "Book the private dinner" }));
    waits(&mut member, &errand_waiter, &errand);

    // 7. One open and one sealed waiter: the open thread counts one.
    let partial = open(&mut member, "Laminate the posters");
    let partial_open = open(&mut member, "Hang the posters");
    let partial_sealed = vault(&mut member, "Countersign the client deed");
    waits(&mut member, &partial_open, &partial);
    waits(&mut member, &partial_sealed, &partial);

    // Asks on them, raised once the waits are set; and two that are
    // answered and withdrawn while a sealed item waits (6.).
    let direct_ask = raise_on(&mut member, &open_thread, &direct);
    let mixed_ask = raise_on(&mut member, &open_thread, &mixed_two);
    let bridge_ask = raise_on(&mut member, &open_thread, &bridge);
    let errand_ask = raise_on(&mut member, &open_thread, &errand);
    let partial_ask = raise_on(&mut member, &open_thread, &partial);
    let chain_ask = raise_on(&mut member, &open_thread, &chain);
    let answered = raise_on(&mut member, &open_thread, &direct);
    let withdrawn = raise_on(&mut member, &open_thread, &mixed_one);
    member.done("ask.answer", json!({ "ask": answered, "part": "p1", "value": { "kind": "text", "text": "The heavy stock." }, "through": "web" }));
    member.done("ask.withdraw", json!({ "ask": withdrawn, "note": "Asked again." }));

    // The member reads every count whole: what the record keeps.
    let whole = [
        (&direct, 1),
        (&mixed_one, 1),
        (&mixed_two, 2),
        (&chain, 2),
        (&held_by_open, 1),
        (&diamond, 3),
        (&vault_chain, 1),
        (&bridge, 2),
        (&errand, 1),
        (&partial, 2),
    ];
    for (item, count) in whole {
        assert_eq!(behind(&mut member, "items", item), count, "the member reads {item} whole");
        assert_eq!(card(&mut member, item)["behind"], count, "the member's card of {item}");
    }
    for (ask, count) in [(&direct_ask, 1), (&mixed_ask, 2), (&bridge_ask, 2), (&errand_ask, 1), (&partial_ask, 2), (&chain_ask, 2)] {
        assert_eq!(behind(&mut member, "asks", ask), count, "the member reads ask {ask} whole");
    }
    // The ask closed while a sealed item waited keeps the count it had.
    assert_eq!(behind(&mut member, "asks", &answered), 1, "the member reads the answered ask as kept");
    assert_eq!(behind(&mut member, "asks", &withdrawn), 1, "the member reads the withdrawn ask as kept");

    // The open thread counts only what it sees.
    let mut reader = connect_thread(&hub, &ThreadId::parse(&open_thread).unwrap(), t0);
    let seen = [
        (&direct, 0),
        (&mixed_one, 0),
        (&mixed_two, 0),
        (&chain, 2),
        (&held_by_open, 1),
        (&diamond, 3),
        (&bridge, 0),
        (&errand, 0),
        (&partial, 1),
    ];
    for (item, count) in seen {
        assert_eq!(behind(&mut reader, "items", item), count, "the open thread reads {item}");
        let card = card(&mut reader, item);
        assert!(card.is_object(), "the open thread resolves {item}: {card}");
        if count == 0 {
            assert!(card.get("behind").is_none(), "the open thread's card of {item} names no count: {card}");
        } else {
            assert_eq!(card["behind"], count, "the open thread's card of {item}: {card}");
        }
    }
    for (ask, count) in [(&direct_ask, 0), (&mixed_ask, 0), (&bridge_ask, 0), (&errand_ask, 0), (&partial_ask, 1), (&chain_ask, 2), (&answered, 0), (&withdrawn, 0)] {
        assert_eq!(behind(&mut reader, "asks", ask), count, "the open thread reads ask {ask}");
    }

    // The sealed thread counts its own chain, and nothing of the open
    // side's: not the open item waiting on its sealed one.
    let mut vault_reader = connect_thread(&hub, &ThreadId::parse(&sealed_thread).unwrap(), t0);
    assert_eq!(behind(&mut vault_reader, "items", &vault_chain), 1, "the sealed thread reads its own chain");
    assert_eq!(card(&mut vault_reader, &vault_chain)["behind"], 1, "the sealed thread's card of its own chain");
    assert_eq!(behind(&mut vault_reader, "items", &bridge_sealed), 0, "the sealed thread is not told of the open item behind its own");
    let bridge_card = card(&mut vault_reader, &bridge_sealed);
    assert!(bridge_card.is_object() && bridge_card["task_status"].is_string() && bridge_card["title"].is_string(), "the sealed thread resolves its own item: {bridge_card}");
    assert!(bridge_card.get("behind").is_none(), "the sealed thread's card names no count: {bridge_card}");

    // The owner's assistant sees the item it waits on and its own waiter:
    // it counts it, listed, by its id and on the card.
    let mut assistant_reader = connect_thread(&hub, &assistant, t0);
    assert_eq!(behind(&mut assistant_reader, "items", &errand), 1, "the owner's assistant counts its own waiter");
    assert_eq!(card(&mut assistant_reader, &errand)["behind"], 1, "the owner's assistant's card counts its own waiter");
}

/// A thread's tool call, as its node sends it, and the hub's answer.
async fn tool_call(node: &mut StandIn, call: &str, thread: &ThreadId, tool: &str, arguments: Value) -> Value {
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.into(), thread: thread.clone(), tool: tool.into(), arguments, at: now_ms() })).await;
    let result = node
        .until("the call's answer", |frame| match frame {
            HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
            _ => None,
        })
        .await;
    assert!(result.error.is_none(), "`{tool}` was refused: {:?}", result.error);
    serde_json::from_str(&result.content).unwrap_or_else(|_| panic!("`{tool}` answered in JSON: {}", result.content))
}

/// An ask a thread raises itself is answered without the record's count
/// of what waits behind its item (the member's, across every wall): the
/// open thread raising an ask on an item a sealed one waits on is told no
/// `behind`, while the member reads the ask's count as the record keeps it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_own_raised_ask_tells_no_count_behind() {
    let scratch = Scratch::new("sealed-behind-raise");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.tool_surface = ToolSurfaces::default();
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    // Its list of tools made now, seconds on a machine under load: left to
    // the thread's first turn, the wait for that turn would hold it too.
    hub.tools.digest();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let node_id = NodeId::parse("nod_01JD0000000000000000000071").unwrap();
    let key = "the-key-of-the-launch-node";
    member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    let (launch, _) = member.project_with("Spring launch", json!({ "harness": "a-harness" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "Clients", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let mut node = StandIn::welcomed_asking(&format!("ws://{}", hub.node_address()), node_id.as_str(), key, &["a-harness"]).await;

    // The open project's worker, its turn under way.
    let roles = member.get("rows", json!({ "kind": "role" }));
    let role = roles
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["row"]["scope"]["project"] == launch && row["row"]["project_role"] == "workhorse"))
        .and_then(|row| row["row"]["id"].as_str())
        .expect("the project's workhorse role")
        .to_owned();
    member.done("role.update", json!({ "role": role, "harness": "a-harness" }));
    let mut create: ThreadCreate = serde_json::from_value(json!({ "title": "Print run", "project": launch, "role": role })).unwrap();
    create.origin = Some(ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    let applied = hub.record.apply(Envelope::new("make-worker", Actor::Hub, Command::ThreadCreate(create))).await.expect("the thread is made");
    let worker = match applied.output {
        Output::Created { row } => thread_id(&row.id),
        other => panic!("{other:?}"),
    };
    member.done("thread.send", json!({ "thread": worker, "text": "Begin" }));
    let turn = node
        .until("the thread's turn", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == worker => Some(turn.id.clone()),
            _ => None,
        })
        .await;
    node.applied(&turn).await;

    // A sealed item waits on an open one.
    let direct = filed(&mut member, json!({ "project": launch, "title": "Order the paper stock" }));
    let direct_sealed = filed(&mut member, json!({ "project": client_a, "title": "Audit the client ledger" }));
    waits(&mut member, &direct_sealed, &direct);
    assert_eq!(behind(&mut member, "items", &direct), 1, "the premise: the record counts the sealed waiter");

    let raised = tool_call(
        &mut node,
        "raise-1",
        &worker,
        "ask_raise",
        json!({
            "item": direct,
            "title": "Which paper stock?",
            "blocking": false,
            "context": "The posters are ready to print and wait on one choice: which paper stock to order. The heavy stock lasts longer outdoors; the light stock is cheaper and arrives sooner. I recommend the heavy stock.",
            "parts": [{ "id": "p1", "kind": "text", "question": "Which paper stock?" }],
        }),
    )
    .await;
    let ask = &raised["output"]["ask"];
    assert!(ask.is_object() && ask["item"] == json!(direct), "the ask is told: {raised}");
    assert!(ask.get("behind").is_none(), "the thread's own ask told it the count behind its item: {raised}");
    let ask_id = ask["id"].as_str().unwrap_or_else(|| panic!("an ask id: {raised}")).to_owned();
    assert_eq!(behind(&mut member, "asks", &ask_id), 1, "the member reads the ask's count as the record keeps it");
    let mut reader = connect_thread(&hub, &worker, t0);
    assert_eq!(behind(&mut reader, "asks", &ask_id), 0, "the thread reads its own ask with no count");
}
