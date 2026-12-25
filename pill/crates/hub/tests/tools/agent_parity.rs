//! What an agent can do and read through the hub, as a thread: the reads
//! the screens and the socket have (usage, the record's rows, the settings,
//! secret names, the hub's status, a thread's channel sends, what moved),
//! kept to the projects a thread may see and never past a sealed
//! compartment; and the member's settings it may send, each asked of the
//! member first when it must be, done as him once he says yes, with what
//! it answers (a one-time token) given to him alone.
//!
//! A thread speaks here through the hub's socket with its token, which is
//! the same way in its harness's tool calls take (`Tools::run` sends each
//! through `WayIn`, reads through the same read dispatcher).
//!
//! Run with `cargo test -p pill-hub --test tools agent_parity::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::usage::{ImportedUsage, Tokens};
use pill_proto::wire::UsageFrame;
use pill_proto::ThreadId;
use serde_json::{json, Value};

/// A client speaking as a thread, with the token the hub gave it.
fn as_thread(hub: &Hub, thread: &str, now: i64) -> Client {
    connect_thread(hub, &ThreadId::parse(thread).unwrap(), now)
}

fn read(client: &mut Client, name: &str, args: Value) -> Result<Value, Value> {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    if answer["ok"] == true {
        Ok(answer["result"].clone())
    } else {
        Err(answer)
    }
}

/// The ask a thread's call raised, and its one part.
fn raised(result: &Value) -> (String, String) {
    let ask = &result["output"]["ask"];
    let id = ask["id"].as_str().unwrap_or_else(|| panic!("no ask was raised: {result}")).to_owned();
    let part = ask["parts"][0]["id"].as_str().unwrap().to_owned();
    (id, part)
}

fn yes(member: &mut Client, ask: &str, part: &str) -> Value {
    member.done("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" } }))
}

fn ids(rows: &Value) -> Vec<String> {
    rows["rows"].as_array().unwrap().iter().filter_map(|row| row["id"].as_str().map(str::to_owned)).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_reads_and_changes_what_the_member_can_within_its_compartment() {
    let scratch = Scratch::new("agent-parity");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    let engineering = member.created("project.create", json!({ "name": "Engineering" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let eng = member.created("thread.create", json!({ "project": engineering, "title": "Gateway work" }));
    let audit = member.created("thread.create", json!({ "project": client_a, "title": "Client A audit" }));
    // A setting on a row is asked only about a row that is there.
    member.done("account.add", json!({ "name": "Claude", "provider": "google-antigravity", "kind": "sign_in", "format": "", "address": "", "models": { "gemini-2.5-pro": "gemini-2.5-pro" } }));
    let kept = "correct-horse-battery-staple-7731";
    assert_eq!(member.ask(json!({ "do": "secret", "name": "boat-key", "value": kept }))["ok"], true);

    // Real usage for each side of the wall, each thread linked to an
    // outcome of its own project, and a thread no one's record holds kept
    // under the open project's key: what the reads below must keep apart.
    let eng_outcome = member.created("outcome.create", json!({ "project": engineering, "title": "Ship the gateway" }));
    let audit_outcome = member.created("outcome.create", json!({ "project": client_a, "title": "Audit Client A" }));
    member.done("thread.link", json!({ "thread": eng, "outcome": eng_outcome }));
    member.done("thread.link", json!({ "thread": audit, "outcome": audit_outcome }));
    let unseen = "thr_01M9XHG3RHWWYJYD7ST07SN777";
    let used = |key: &str, at: i64, thread: &str, output: u64| ImportedUsage {
        key: key.into(),
        at,
        harness: "claude-code".into(),
        provider: Some("anthropic".into()),
        model: Some("claude-opus-5-5".into()),
        tokens: Tokens { input: 1_000, output, ..Tokens::default() },
        thread: Some(thread.to_owned()),
        ..ImportedUsage::default()
    };
    let frame = UsageFrame {
        epoch: "agent-parity".into(),
        upto: 5,
        events: vec![
            used("msg:anthropic:e1", t0 - 3 * 3_600_000, &eng, 2_000),
            used("msg:anthropic:e2", t0 - 2 * 3_600_000, &eng, 3_000),
            used("msg:anthropic:a1", t0 - 3 * 3_600_000, &audit, 5_000),
            used("msg:anthropic:a2", t0 - 3_600_000, &audit, 7_000),
            used("msg:anthropic:u1", t0 - 3_600_000, unseen, 11_000),
        ],
        progress: vec![],
    };
    let placed = |project: &str| pill_hub::usage::Placed { role: String::new(), project: project.to_owned() };
    let places = std::collections::HashMap::from([(eng.clone(), placed(&engineering)), (audit.clone(), placed(&client_a)), (unseen.to_owned(), placed(&engineering))]);
    assert_eq!(hub.usage.import_placed("a-node", &frame, t0, &places).unwrap(), 5);

    let mut worker = as_thread(&hub, &eng, t0);
    let mut auditor = as_thread(&hub, &audit, t0);

    // --- reads -------------------------------------------------------------

    let status = read(&mut worker, "hub.status", json!({})).unwrap();
    assert!(status["version"].as_str().is_some_and(|v| !v.is_empty()), "{status}");
    assert_eq!(status["state"], "running", "{status}");

    let settings = read(&mut worker, "usage.settings", json!({})).unwrap();
    assert!(settings["settings"].is_object(), "{settings}");
    // A project's thread is refused the change: it is never pointed to it.
    assert_eq!(settings["next"], json!([]), "{settings}");
    let dashboard = read(&mut worker, "usage.dashboard", json!({ "range": "7d" })).unwrap();
    assert!(dashboard["totals"].is_object(), "{dashboard}");

    // By thread and outcome: only through what the thread sees, and a
    // thread it does not see is as one not there (no oracle across the wall).
    let spent = read(&mut worker, "usage.thread", json!({ "thread": eng })).unwrap();
    assert_eq!(spent["threads"][0]["thread"], eng.as_str(), "{spent}");
    assert_eq!((spent["threads"][0]["events"].as_u64(), spent["totals"]["events"].as_u64(), spent["range"]["name"].as_str()), (Some(2), Some(2), Some("all")), "{spent}");
    let eng_usd = spent["totals"]["usd"].as_f64().unwrap();
    assert!(eng_usd > 0.0, "{spent}");
    let across = read(&mut worker, "usage.thread", json!({ "thread": audit })).unwrap_err();
    let nowhere = "thr_01M9XHG3RHWWYJYD7ST07SN000";
    let missing = read(&mut worker, "usage.thread", json!({ "threads": [eng, nowhere] })).unwrap_err();
    assert_eq!(across["error"].as_str().unwrap().replace(audit.as_str(), "X"), missing["error"].as_str().unwrap().replace(nowhere, "X"), "{across} / {missing}");
    assert!(across["error"].as_str().unwrap().contains("does not exist"), "{across}");
    assert!(read(&mut worker, "usage.thread", json!({})).unwrap_err()["error"].as_str().unwrap().contains("name a thread"));
    assert!(read(&mut worker, "usage.thread", json!({ "thread": eng, "tz": "Mars/Olympus" })).is_err());
    let audit_spent = read(&mut auditor, "usage.thread", json!({ "thread": audit })).unwrap();
    assert_eq!(audit_spent["totals"]["events"], 2, "{audit_spent}");
    let audit_usd = audit_spent["totals"]["usd"].as_f64().unwrap();
    assert!(audit_usd > 0.0 && audit_usd != eng_usd, "{audit_spent}");
    assert!(read(&mut auditor, "usage.thread", json!({ "thread": eng })).is_err());
    let through = |client: &mut Client, args: Value| read(client, "usage.dashboard", args).unwrap();
    let sealed_thread = through(&mut worker, json!({ "range": "7d", "filter": { "include": { "threads": [audit] } } }));
    assert_eq!((sealed_thread["totals"]["events"].as_u64(), sealed_thread["dims"]["threads"].as_array().map(Vec::len)), (Some(0), Some(0)), "{sealed_thread}");
    assert_eq!(sealed_thread["range"]["alignment"], "events", "{sealed_thread}");
    let by_thread = through(&mut worker, json!({ "range": "7d", "group_by": "thread" }));
    assert_eq!(by_thread["groupBy"], "thread", "{by_thread}");
    assert!(by_thread["breakdown"]["thread"].is_array() && by_thread["breakdown"]["outcome"].is_array(), "{by_thread}");
    let by_outcome = through(&mut worker, json!({ "range": "30d", "group_by": "outcome", "filter": { "exclude": { "outcomes": ["out_01M9XHG3RHWWYJYD7ST07SN000"] } } }));
    assert_eq!(by_outcome["groupBy"], "outcome", "{by_outcome}");
    // Each side counts its own thread, never the other's nor the thread no
    // record holds (kept under the open project's key though it is).
    let named = |view: &Value, list: &str| -> Vec<String> { view["dims"][list].as_array().unwrap().iter().filter_map(|row| row[1].as_str().map(str::to_owned)).collect() };
    let sealed_outcome = through(&mut worker, json!({ "range": "7d", "group_by": "outcome", "filter": { "include": { "outcomes": [audit_outcome] } } }));
    assert_eq!((sealed_outcome["totals"]["events"].as_u64(), sealed_outcome["totals"]["usd"].as_f64()), (Some(0), Some(0.0)), "{sealed_outcome}");
    for (who, client, own, own_outcome, own_usd, other, other_outcome) in [("worker", &mut worker, &eng, &eng_outcome, eng_usd, &audit, &audit_outcome), ("auditor", &mut auditor, &audit, &audit_outcome, audit_usd, &eng, &eng_outcome)] {
        for group_by in ["thread", "outcome"] {
            let view = through(&mut *client, json!({ "range": "7d", "group_by": group_by }));
            assert_eq!((view["totals"]["events"].as_u64(), view["totals"]["usd"].as_f64()), (Some(2), Some(own_usd)), "{who} by {group_by}: {view}");
            assert_eq!(named(&view, "threads"), vec![own.clone()], "{who} by {group_by}: {view}");
            assert_eq!(named(&view, "outcomes"), vec![own_outcome.clone()], "{who} by {group_by}: {view}");
            let said = view.to_string();
            assert!(!said.contains(other.as_str()) && !said.contains(other_outcome.as_str()) && !said.contains(unseen), "{who} by {group_by}: {view}");
        }
        let mine = through(&mut *client, json!({ "range": "7d", "filter": { "include": { "threads": [own], "outcomes": [own_outcome] } } }));
        assert_eq!((mine["totals"]["events"].as_u64(), mine["totals"]["usd"].as_f64()), (Some(2), Some(own_usd)), "{who}: {mine}");
        for filter in [json!({ "include": { "threads": [other] } }), json!({ "include": { "outcomes": [other_outcome] } }), json!({ "include": { "threads": [unseen] } })] {
            let view = through(&mut *client, json!({ "range": "7d", "group_by": "thread", "filter": filter }));
            assert_eq!((view["totals"]["events"].as_u64(), view["totals"]["usd"].as_f64()), (Some(0), Some(0.0)), "{who} {filter}: {view}");
            assert!(!view.to_string().contains(other.as_str()) && !view.to_string().contains(unseen), "{who} {filter}: {view}");
        }
        assert!(read(&mut *client, "usage.thread", json!({ "thread": unseen })).is_err(), "{who}");
    }
    // The member sees both sides, and the thread no record holds.
    let both = member.get("read", json!({ "name": "usage.thread", "args": { "threads": [eng, audit] } }));
    assert_eq!((both["threads"][0]["events"].as_u64(), both["threads"][1]["events"].as_u64(), both["totals"]["events"].as_u64()), (Some(2), Some(2), Some(4)), "{both}");
    assert!((both["totals"]["usd"].as_f64().unwrap() - (eng_usd + audit_usd)).abs() < 0.011, "{both}");
    for group_by in ["thread", "outcome"] {
        let view = member.get("read", json!({ "name": "usage.dashboard", "args": { "range": "7d", "group_by": group_by } }));
        assert_eq!(view["totals"]["events"], 5, "member by {group_by}: {view}");
        let threads = named(&view, "threads");
        assert!(threads.contains(&eng) && threads.contains(&audit) && threads.iter().any(|t| t == unseen), "member by {group_by}: {view}");
        let outcomes = named(&view, "outcomes");
        assert!(outcomes.contains(&eng_outcome) && outcomes.contains(&audit_outcome), "member by {group_by}: {view}");
        let both = member.get("read", json!({ "name": "usage.dashboard", "args": { "range": "7d", "group_by": group_by, "filter": { "include": { "threads": [eng, audit] } } } }));
        assert_eq!(both["totals"]["events"], 4, "member by {group_by}: {both}");
    }

    // Secret names, never a value.
    let secrets = read(&mut worker, "secrets.list", json!({})).unwrap();
    assert!(secrets["secrets"].as_array().unwrap().iter().any(|s| s["name"] == "boat-key"), "{secrets}");
    assert!(!secrets.to_string().contains(kept), "a secret's value was read: {secrets}");

    // The settings, with the values set now: its own project's alone.
    let listed = read(&mut worker, "settings.list", json!({})).unwrap();
    assert_eq!(listed["project"]["id"], engineering.as_str(), "{listed}");
    assert!(listed["settings"].as_array().unwrap().iter().any(|s| s["name"] == "Usage"), "{listed}");
    assert!(listed["workspace"].get("enrollments").is_none());
    assert!(read(&mut worker, "settings.list", json!({ "project": client_a })).is_err(), "a sealed project's settings were read");

    // The record's rows, kept apart by the sealed compartment both ways.
    let projects = ids(&read(&mut worker, "record.rows", json!({ "collection": "projects" })).unwrap());
    assert!(projects.contains(&engineering) && !projects.contains(&client_a), "{projects:?}");
    let projects = ids(&read(&mut auditor, "record.rows", json!({ "collection": "projects" })).unwrap());
    assert_eq!(projects, vec![client_a.clone()]);
    let threads = ids(&read(&mut worker, "record.rows", json!({ "collection": "threads" })).unwrap());
    assert!(threads.contains(&eng) && !threads.contains(&audit), "{threads:?}");
    let all = ids(&member.get("read", json!({ "name": "record.rows", "args": { "collection": "projects" } })));
    assert!(all.contains(&engineering) && all.contains(&client_a), "{all:?}");
    assert!(read(&mut worker, "record.rows", json!({ "collection": "items", "project": client_a })).is_err());

    // Project and thread reads, its own and never the sealed one's.
    assert!(read(&mut worker, "items.closed", json!({})).is_ok());
    assert!(read(&mut worker, "items.closed", json!({ "project": client_a })).is_err());
    assert!(read(&mut worker, "project.since_seen", json!({})).is_ok());
    assert!(read(&mut worker, "project.since_seen", json!({ "project": client_a })).is_err());
    assert!(read(&mut worker, "channel.sent", json!({})).is_ok());
    assert!(read(&mut worker, "channel.sent", json!({ "thread": audit })).is_err());
    assert!(read(&mut worker, "thread.changes", json!({ "thread": audit })).is_err());

    // --- settings sent by a thread -----------------------------------------

    // A project's thread sends only what its tools have, on the socket as in
    // its harness: the workspace's settings are not its tools, so it is
    // refused before anything is asked.
    for (name, args) in [
        ("usage.set_settings", json!({ "change": { "op": "tz", "tz": "UTC" } })),
        ("node.join_token", json!({})),
        ("workspace.turn_off_hub", json!({})),
    ] {
        let refused = worker.cmd(name, args).unwrap_err();
        assert!(refused["error"].as_str().is_some_and(|why| why.contains("is not one of this thread's tools")), "`{name}`: {refused}");
    }
    // A thread of work outside projects has them as tools, and each is
    // asked of the member.
    member.harness("a-harness");
    let setup = member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &setup, t0);

    // Usage settings: pointed to the change, which is its tool; asked of
    // the owner, made in the usage store once he says yes, the same store
    // the screen changes.
    let settings = read(&mut worker, "usage.settings", json!({})).unwrap();
    assert_eq!(settings["next"], json!(["usage_set_settings"]), "{settings}");
    let sent = worker.done("usage.set_settings", json!({ "change": { "op": "tz", "tz": "UTC" } }));
    let (ask, part) = raised(&sent);
    let before = member.get("read", json!({ "name": "usage.settings", "args": {} }));
    assert_ne!(before["settings"]["tz"], "UTC", "changed before the yes: {before}");
    assert_eq!(before["next"], json!(["usage_set_settings"]), "the owner is pointed to the change: {before}");
    yes(&mut member, &ask, &part);
    let after = member.get("read", json!({ "name": "usage.settings", "args": {} }));
    assert_eq!(after["settings"]["tz"], "UTC", "{after}");
    assert!(!member.ask_row(&ask)["parts"][0]["answer"]["used"].is_null(), "the yes was not marked used");

    // A join token: never minted for the thread; minted for the member
    // when he says yes, and given to him alone.
    let sent = worker.done("node.join_token", json!({ "digest": format!("sha256:{}", "ab".repeat(32)) }));
    assert!(sent["output"].get("token").is_none() && sent["output"].get("join").is_none(), "{sent}");
    let (ask, part) = raised(&sent);
    let asked = member.ask_row(&ask);
    assert!(!asked.to_string().contains(&"ab".repeat(32)), "the thread's digest was kept: {asked}");
    let answered = yes(&mut member, &ask, &part);
    let token = answered["output"]["token"].as_str().unwrap_or_else(|| panic!("the member got no token: {answered}")).to_owned();
    assert!(!token.is_empty());
    let thread_view = read(&mut worker, "record.rows", json!({ "collection": "asks", "id": ask })).unwrap();
    assert!(!thread_view.to_string().contains(&token), "the token reached the thread: {thread_view}");
    // Said again, nothing more is minted.
    if let Ok(again) = member.cmd("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" } })) {
        assert!(again["output"].get("token").is_none(), "a second token: {again}");
    }

    // Turning the hub off, asked: it keeps running until the member says so.
    let sent = worker.done("workspace.turn_off_hub", json!({}));
    raised(&sent);
    assert_eq!(read(&mut worker, "hub.status", json!({})).unwrap()["state"], "running");

    // A node revoked by a thread is only asked: its row and line stay.
    let node = member.created("node.pair", json!({ "name": "Office", "public_key": format!("sha256:{}", "7c".repeat(32)) }));
    let sent = worker.done("node.revoke", json!({ "node": node }));
    raised(&sent);
    let nodes = read(&mut worker, "record.rows", json!({ "collection": "nodes", "id": node })).unwrap();
    assert_eq!(nodes["rows"][0]["revoked"], false, "{nodes}");

    // Each of the rest is a tool a thread may call: asked of the member.
    for (name, args) in [
        ("account.warm_up", json!({ "account": "Claude", "on": true })),
        ("node.pause", json!({ "node": node })),
        ("node.resume", json!({ "node": node })),
        ("node.turn_off", json!({ "node": node })),
        ("sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-key" })),
        ("thread.unarchive", json!({ "thread": eng })),
        ("workspace.pause_hub", json!({})),
        ("workspace.set_connection", json!({ "tailscale": false })),
        ("board.grant_set", json!({ "project": engineering, "principal": { "kind": "threads" }, "pattern": "*", "perms": ["admin"] })),
        ("device.pair_link", json!({})),
    ] {
        let sent = worker.cmd(name, args).unwrap_or_else(|refused| panic!("`{name}` from a thread was refused: {refused}"));
        raised(&sent);
    }
    // None of them was done without the member.
    assert_eq!(read(&mut worker, "hub.status", json!({})).unwrap()["state"], "running");

    // What is a human's alone stays refused for a thread, and the member's
    // say on asks and notices for any thread but the owner's own assistant.
    for (name, args) in [
        ("ask.answer_many", json!({ "answers": [] })),
        ("notice.dismiss", json!({ "notice": "ntc_01JD0000000000000000000097" })),
        ("member.seen", json!({ "list": "changes", "rev": 1 })),
        ("device.approve_pairing", json!({ "pairing": "x" })),
    ] {
        assert!(worker.cmd(name, args).is_err(), "`{name}` was taken from a thread");
    }
}

/// A hub started on its own, with its owner's client.
async fn started(name: &str) -> (Scratch, Hub, Client, i64) {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    (scratch, hub, member, t0)
}

fn helper_of(parent: &str) -> Value {
    json!({ "thread": parent, "as": "helper" })
}

fn rows(client: &mut Client, collection: &str) -> Value {
    read(client, "record.rows", json!({ "collection": collection })).unwrap_or_else(|refused| panic!("{collection}: {refused}"))
}

/// A sealed root's helper outside projects is the root's compartment's
/// work: an open thread outside projects reads nothing of it (its rows,
/// its sends, its changes, its pages), and it reads nothing of the open
/// projects. A thread of an open project under a sealed parent straddles,
/// and sees neither side.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_roots_helper_stays_in_and_a_straddler_sees_neither_side() {
    let (_scratch, hub, mut member, t0) = started("agent-parity-sealed").await;
    let engineering = member.created("project.create", json!({ "name": "Engineering" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let root = member.created("thread.create", json!({ "project": client_a, "title": "Client A audit" }));
    let helper = member.created("thread.create", json!({ "title": "Looks a thing up", "parent": helper_of(&root) }));
    member.harness("a-harness");
    let outside = member.created("thread.create", json!({ "title": "Open, outside projects", "harness": "a-harness" }));
    let eng = member.created("thread.create", json!({ "project": engineering, "title": "Gateway work" }));
    let straddler = member.created("thread.create", json!({ "project": engineering, "title": "Straddles", "parent": helper_of(&root) }));

    // What each side holds.
    let open_item = member.done("item.file", json!({ "project": engineering, "title": "Open work" }))["output"]["item"].as_str().unwrap().to_owned();
    let sealed_item = member.done("item.file", json!({ "project": client_a, "title": "Sealed work" }))["output"]["item"].as_str().unwrap().to_owned();
    let page = member.created("page.create", json!({ "thread": helper, "title": "What the helper found", "kind": "notes", "content": "Client A's numbers" }));
    let contact = member.created("contact.add", json!({ "name": "Client A's buyer", "projects": [client_a] }));
    let open_contact = member.created("contact.add", json!({ "name": "A supplier", "projects": [engineering] }));
    let hold = member.created("hold.set", json!({ "reason": "Waits for Client A", "releases": { "kind": "go" }, "items": [sealed_item] }));
    // A resource reaches who takes it (`#7648` P2-3): the lab is kept for
    // the sealed compartment.
    let lab = member.created(
        "resource.add",
        json!({ "name": "Client A's lab", "at_once": 1, "reach": { "projects": { "kind": "compartments", "compartments": [sealed] }, "threads": { "kind": "none" } } }),
    );
    member.done("resource.take", json!({ "resource": lab, "by": { "kind": "thread", "thread": root } }));
    let wake = member.created("wake.set", json!({ "target": { "kind": "thread", "thread": helper }, "due_at": t0 + 86_400_000 }));

    let mut open = as_thread(&hub, &outside, t0);
    let mut inside = as_thread(&hub, &helper, t0);
    let mut both = as_thread(&hub, &straddler, t0);

    // The open thread outside projects: nothing of the sealed helper.
    let threads = ids(&rows(&mut open, "threads"));
    assert!(threads.contains(&outside) && threads.contains(&eng), "{threads:?}");
    for hidden in [&helper, &root, &straddler] {
        assert!(!threads.contains(hidden), "{hidden} was seen from outside: {threads:?}");
    }
    let refused = read(&mut open, "channel.sent", json!({ "thread": helper })).unwrap_err();
    assert!(refused.to_string().contains("does not exist"), "{refused}");
    let refused = read(&mut open, "thread.changes", json!({ "thread": helper })).unwrap_err();
    assert!(refused.to_string().contains("does not exist"), "{refused}");
    assert!(read(&mut open, "page.read", json!({ "page": page })).is_err(), "the sealed helper's page was read");
    assert!(!ids(&rows(&mut open, "pages")).contains(&page));
    assert!(!ids(&rows(&mut open, "contacts")).contains(&contact), "a sealed contact leaked");
    assert!(ids(&rows(&mut open, "contacts")).contains(&open_contact));
    assert!(!ids(&rows(&mut open, "holds")).contains(&hold), "a sealed hold leaked");
    assert!(!ids(&rows(&mut open, "resources")).contains(&lab), "a resource held in the compartment leaked");
    assert!(!ids(&rows(&mut open, "wakes")).contains(&wake), "a sealed wake leaked");
    assert!(!ids(&rows(&mut open, "items")).contains(&sealed_item));
    assert!(ids(&rows(&mut open, "items")).contains(&open_item));

    // The sealed helper: its root's compartment, and nothing open.
    assert_eq!(ids(&rows(&mut inside, "projects")), vec![client_a.clone()]);
    let threads = ids(&rows(&mut inside, "threads"));
    assert!(threads.contains(&helper) && threads.contains(&root), "{threads:?}");
    for hidden in [&outside, &eng, &straddler] {
        assert!(!threads.contains(hidden), "{hidden} was seen from inside: {threads:?}");
    }
    for (name, args) in [
        ("items.closed", json!({ "project": engineering })),
        ("settings.list", json!({ "project": engineering })),
        ("project.since_seen", json!({ "project": engineering })),
        ("record.rows", json!({ "collection": "items", "project": engineering })),
        ("channel.sent", json!({ "thread": eng })),
    ] {
        assert!(read(&mut inside, name, args.clone()).is_err(), "{name} {args} read an open project from inside");
    }
    // Its own project is its root's.
    assert_eq!(read(&mut inside, "settings.list", json!({})).unwrap()["project"]["id"], client_a.as_str());
    assert!(read(&mut inside, "items.closed", json!({})).is_ok());
    assert!(read(&mut inside, "page.read", json!({ "page": page })).is_ok());
    assert!(ids(&rows(&mut inside, "items")).contains(&sealed_item) && !ids(&rows(&mut inside, "items")).contains(&open_item));
    assert!(ids(&rows(&mut inside, "contacts")).contains(&contact) && !ids(&rows(&mut inside, "contacts")).contains(&open_contact));
    assert!(ids(&rows(&mut inside, "holds")).contains(&hold));
    assert!(ids(&rows(&mut inside, "resources")).contains(&lab));
    assert!(ids(&rows(&mut inside, "wakes")).contains(&wake));
    let usage = read(&mut inside, "usage.dashboard", json!({ "range": "all" })).unwrap();
    assert!(!usage.to_string().contains(&engineering), "{usage}");
    assert!(read(&mut inside, "usage.settings", json!({})).is_ok());

    // The straddler: an open project's thread under a sealed parent.
    assert!(ids(&rows(&mut both, "projects")).is_empty());
    assert_eq!(ids(&rows(&mut both, "threads")), vec![straddler.clone()]);
    assert!(ids(&rows(&mut both, "items")).is_empty());
    assert!(ids(&rows(&mut both, "contacts")).is_empty());
    assert!(ids(&rows(&mut both, "resources")).is_empty(), "a straddler sees no compartment's resource");
    for (name, args) in [
        ("items.closed", json!({})),
        ("items.closed", json!({ "project": engineering })),
        ("items.closed", json!({ "project": client_a })),
        ("settings.list", json!({ "project": engineering })),
        ("project.since_seen", json!({ "project": engineering })),
        ("channel.sent", json!({ "thread": eng })),
        ("channel.sent", json!({ "thread": root })),
        ("page.read", json!({ "page": page })),
    ] {
        assert!(read(&mut both, name, args.clone()).is_err(), "{name} {args} was read by a straddler");
    }

    // The member still sees all of it.
    let all = ids(&member.get("read", json!({ "name": "record.rows", "args": { "collection": "threads" } })));
    for thread in [&root, &helper, &outside, &eng, &straddler] {
        assert!(all.contains(thread), "{thread}");
    }
}

/// The names `dims` gives of one kind (`models`, `providers`, ...).
fn dim_names(view: &Value, kind: &str) -> std::collections::BTreeSet<String> {
    view["dims"][kind].as_array().unwrap_or_else(|| panic!("no dims.{kind}: {view}")).iter().filter_map(|entry| entry[1].as_str().map(str::to_owned)).collect()
}

/// The id `dims` gives a name of one kind (`models`, `providers`, ...).
fn dim_id(view: &Value, kind: &str, name: &str) -> u64 {
    view["dims"][kind].as_array().unwrap_or_else(|| panic!("no dims.{kind}: {view}")).iter().find(|entry| entry[1] == name).and_then(|entry| entry[0].as_u64()).unwrap_or_else(|| panic!("no {name} in dims.{kind}: {view}"))
}

/// The provider id `dims.models` names for a model (`[3]`), or None.
fn provider_of_model(view: &Value, model: &str) -> Option<u64> {
    view["dims"]["models"].as_array().unwrap_or_else(|| panic!("no dims.models: {view}")).iter().find(|entry| entry[1] == model).unwrap_or_else(|| panic!("no {model} in dims.models: {view}"))[3].as_u64()
}

/// `#37337` M1-M2: a thread's usage dashboard names only the models,
/// providers, harnesses and roles of the usage it may see, never one used
/// only behind a sealed compartment's wall (nor the other way); the member
/// still reads every one. A worker reads usage, what threads spent and its
/// prices as its project's Hive does (`usage_thread` beside
/// `usage_dashboard` and `usage_settings`, ask_01MAA0Z0XNARZZETKACVMH992Y),
/// refused a sealed thread as one that is not there. And the usage
/// settings point a caller to `usage_set_settings` only where it may call
/// it: never a project's Hive or worker.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn usage_reads_name_only_the_dims_a_thread_sees_and_point_only_to_its_own_tools() {
    use pill_proto::usage::{ImportedUsage, Tokens};
    use pill_proto::wire::{HubFrame, NodeFrame, UsageFrame};
    let (_scratch, hub, mut member, t0) = started("agent-parity-usage-dims").await;
    member.harness("a-harness");
    let engineering = member.created("project.create", json!({ "name": "Engineering" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    // The projects' Hives (a member's thread in a project), and a worker
    // of Engineering's own role, made as the hub makes a role's thread.
    let eng = member.created("thread.create", json!({ "project": engineering, "title": "Gateway work" }));
    let audit = member.created("thread.create", json!({ "project": client_a, "title": "Client A audit" }));
    let workhorse = member.created("role.create", json!({ "scope": { "kind": "project", "project": engineering }, "name": "Workhorse", "harness": "a-harness" }));
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Implements", "project": engineering, "role": workhorse })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    let applied = hub.record.apply(pill_proto::Envelope::new("usage-dims-worker".to_owned(), pill_proto::Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.unwrap();
    let worker_thread = match applied.output {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };

    // Each side's usage, through a node that runs all three: the open
    // side's on one model, provider and harness, the sealed side's on
    // others.
    let key = "the-key-this-node-was-given";
    let node = member.created("node.pair", json!({ "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    {
        let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(5)).unwrap();
        for thread in [&eng, &audit, &worker_thread] {
            let changed = raw.execute("UPDATE r_thread SET body = json_set(body, '$.node', ?1) WHERE id = ?2", [node.as_str(), thread.as_str()]).unwrap();
            assert_eq!(changed, 1, "{thread} placed on the node");
        }
    }
    let (mut stand_in, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), &node, key).await;
    let used = |key: &str, thread: &str, harness: &str, provider: &str, model: &str| ImportedUsage {
        key: key.into(),
        at: t0 - 60_000,
        harness: harness.into(),
        provider: Some(provider.into()),
        model: Some(model.into()),
        thread: Some(thread.into()),
        tokens: Tokens { input: 10, output: 5, ..Tokens::default() },
        ..ImportedUsage::default()
    };
    let events = vec![
        used("msg:anthropic:eng", &eng, "claude-code", "anthropic", "claude-opus-5-5"),
        used("msg:anthropic:worker", &worker_thread, "claude-code", "anthropic", "claude-opus-5-5"),
        used("msg:openai:audit", &audit, "codex", "openai", "gpt-6.3-astra"),
    ];
    stand_in.send(&NodeFrame::Usage(UsageFrame { epoch: "dims-epoch".into(), upto: 3, events, progress: vec![] })).await;
    stand_in.until("the usage ack", |frame| matches!(frame, HubFrame::UsageAck(_)).then_some(())).await;

    let all = member.get("read", json!({ "name": "usage.dashboard", "args": { "range": "all" } }));
    assert_eq!(all["totals"]["events"], 3, "{all}");
    let mut hive = as_thread(&hub, &eng, t0);
    let mut worker = as_thread(&hub, &worker_thread, t0);
    let mut auditor = as_thread(&hub, &audit, t0);
    let open = read(&mut hive, "usage.dashboard", json!({ "range": "all" })).unwrap();
    // A worker reads what its project's Hive reads.
    let working = read(&mut worker, "usage.dashboard", json!({ "range": "all" })).unwrap();
    let inside = read(&mut auditor, "usage.dashboard", json!({ "range": "all" })).unwrap();
    assert_eq!(open["totals"]["events"], 2, "{open}");
    assert_eq!(inside["totals"]["events"], 1, "{inside}");
    for kind in ["models", "providers", "harnesses", "roles"] {
        let (every, open_names, inside_names) = (dim_names(&all, kind), dim_names(&open, kind), dim_names(&inside, kind));
        assert!(!open_names.is_empty() && !inside_names.is_empty(), "{kind}: {open_names:?} / {inside_names:?}");
        assert_eq!(open_names, dim_names(&working, kind), "{kind}: one project's threads read the same dims");
        assert!(open_names.is_disjoint(&inside_names), "{kind} crossed the sealed wall: open {open_names:?}, sealed {inside_names:?}");
        assert!(open_names.is_subset(&every) && inside_names.is_subset(&every), "{kind}: {every:?}");
        assert!(every.len() > open_names.len() && every.len() > inside_names.len(), "{kind}: the member reads every one: {every:?}");
    }
    assert!(!open.to_string().contains("gpt-6.3-astra"), "the sealed model was named outside: {open}");
    assert!(!working.to_string().contains("gpt-6.3-astra"), "the sealed model was named to a worker: {working}");
    assert!(!inside.to_string().contains("claude-opus-5-5"), "an open model was named inside: {inside}");
    // A model's provider is one the thread sees, or none.
    for view in [&open, &working, &inside] {
        let providers: Vec<&Value> = view["dims"]["providers"].as_array().unwrap().iter().map(|entry| &entry[0]).collect();
        for model in view["dims"]["models"].as_array().unwrap() {
            assert!(model[3].is_null() || providers.contains(&&model[3]), "{model} names a provider not shown: {view}");
        }
    }

    // What threads spent: a worker reads its project's threads, its own
    // too, and is refused the sealed one as one that is not there.
    let spent = read(&mut worker, "usage.thread", json!({ "threads": [eng, worker_thread], "range": "all", "tz": "UTC" })).unwrap();
    assert_eq!((spent["threads"][0]["thread"].as_str(), spent["threads"][0]["events"].as_u64(), spent["threads"][1]["thread"].as_str(), spent["threads"][1]["events"].as_u64()), (Some(eng.as_str()), Some(1), Some(worker_thread.as_str()), Some(1)), "{spent}");
    assert!(!spent.to_string().contains("gpt-6.3-astra"), "the sealed model was named to a worker: {spent}");
    for threads in [json!([audit]), json!([eng, audit])] {
        let refused = read(&mut worker, "usage.thread", json!({ "threads": threads, "range": "all" })).unwrap_err();
        assert!(refused["error"].as_str().is_some_and(|why| why.contains(&format!("thread {audit} does not exist"))), "{refused}");
    }

    // The usage settings: read by each, pointed to the change for the
    // owner alone here.
    for (who, client) in [("the Hive", &mut hive), ("a worker", &mut worker), ("a sealed Hive", &mut auditor)] {
        let settings = read(client, "usage.settings", json!({})).unwrap_or_else(|refused| panic!("{who}: {refused}"));
        assert!(settings["settings"].is_object(), "{who}: {settings}");
        assert_eq!(settings["next"], json!([]), "{who} was pointed to a tool it is refused: {settings}");
        let refused = client.cmd("usage.set_settings", json!({ "change": { "op": "tz", "tz": "UTC" } })).unwrap_err();
        assert!(refused["error"].as_str().is_some_and(|why| why.contains("is not one of this thread's tools")), "{who}: {refused}");
    }
    let owners = member.get("read", json!({ "name": "usage.settings", "args": {} }));
    assert_eq!(owners["next"], json!(["usage_set_settings"]), "{owners}");
}

/// `#37923` m1: a thread's usage dashboard names a model's provider from
/// the usage it sees, never the lowest the model was ever used through.
/// A model goes through more than one provider only unpriced (a priced one
/// is kept under its price book's provider, `usage::ingest`) and named
/// for no family (`pill_proto::usage::family`): `pill-shared-model` here.
/// `openrouter` is ingested first (the lower dim id) and carries it behind
/// a sealed wall; the open project runs it through `anthropic` and
/// `pill-routed-model` through `openrouter` (both shown to it). Its Hive
/// and worker read `pill-shared-model -> anthropic`, the sealed Hive
/// `-> openrouter`, and the member's whole read the lowest ever
/// (`openrouter`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_usage_names_a_models_provider_from_the_usage_it_sees() {
    use pill_proto::usage::{ImportedUsage, Tokens};
    use pill_proto::wire::{HubFrame, NodeFrame, UsageFrame};
    let (_scratch, hub, mut member, t0) = started("agent-parity-usage-provider").await;
    member.harness("a-harness");
    let engineering = member.created("project.create", json!({ "name": "Engineering" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let eng = member.created("thread.create", json!({ "project": engineering, "title": "Gateway work" }));
    let audit = member.created("thread.create", json!({ "project": client_a, "title": "Client A audit" }));
    let workhorse = member.created("role.create", json!({ "scope": { "kind": "project", "project": engineering }, "name": "Workhorse", "harness": "a-harness" }));
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Implements", "project": engineering, "role": workhorse })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    let applied = hub.record.apply(pill_proto::Envelope::new("usage-provider-worker".to_owned(), pill_proto::Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.unwrap();
    let worker_thread = match applied.output {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };

    let key = "the-key-this-node-was-given";
    let node = member.created("node.pair", json!({ "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    {
        let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(5)).unwrap();
        for thread in [&eng, &audit, &worker_thread] {
            let changed = raw.execute("UPDATE r_thread SET body = json_set(body, '$.node', ?1) WHERE id = ?2", [node.as_str(), thread.as_str()]).unwrap();
            assert_eq!(changed, 1, "{thread} placed on the node");
        }
    }
    let (mut stand_in, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), &node, key).await;
    let used = |key: &str, at: i64, thread: &str, provider: &str, model: &str| ImportedUsage {
        key: key.into(),
        at: t0 - at,
        harness: "claude-code".into(),
        provider: Some(provider.into()),
        model: Some(model.into()),
        thread: Some(thread.into()),
        tokens: Tokens { input: 10, output: 5, ..Tokens::default() },
        ..ImportedUsage::default()
    };
    // `openrouter` first, in its own frame: the lower provider dim id.
    let first = vec![used("msg:openrouter:audit", 90_000, &audit, "openrouter", "pill-shared-model"), used("msg:openrouter:eng", 80_000, &eng, "openrouter", "pill-routed-model")];
    stand_in.send(&NodeFrame::Usage(UsageFrame { epoch: "provider-epoch".into(), upto: 2, events: first, progress: vec![] })).await;
    stand_in.until("the first usage ack", |frame| matches!(frame, HubFrame::UsageAck(_)).then_some(())).await;
    let then = vec![used("msg:anthropic:eng", 60_000, &eng, "anthropic", "pill-shared-model"), used("msg:anthropic:worker", 50_000, &worker_thread, "anthropic", "pill-shared-model")];
    stand_in.send(&NodeFrame::Usage(UsageFrame { epoch: "provider-epoch".into(), upto: 4, events: then, progress: vec![] })).await;
    stand_in.until("the second usage ack", |frame| matches!(frame, HubFrame::UsageAck(_)).then_some(())).await;

    let all = member.get("read", json!({ "name": "usage.dashboard", "args": { "range": "all" } }));
    assert_eq!(all["totals"]["events"], 4, "{all}");
    let (openrouter, anthropic) = (dim_id(&all, "providers", "openrouter"), dim_id(&all, "providers", "anthropic"));
    assert!(openrouter < anthropic, "openrouter was ingested first: {all}");
    // The member's whole read: the lowest it was ever used through.
    assert_eq!(provider_of_model(&all, "pill-shared-model"), Some(openrouter), "{all}");

    let open = read(&mut as_thread(&hub, &eng, t0), "usage.dashboard", json!({ "range": "all" })).unwrap();
    let working = read(&mut as_thread(&hub, &worker_thread, t0), "usage.dashboard", json!({ "range": "all" })).unwrap();
    let inside = read(&mut as_thread(&hub, &audit, t0), "usage.dashboard", json!({ "range": "all" })).unwrap();
    assert_eq!((open["totals"]["events"].as_u64(), working["totals"]["events"].as_u64(), inside["totals"]["events"].as_u64()), (Some(3), Some(3), Some(1)), "{open} / {working} / {inside}");
    for (who, view) in [("the open Hive", &open), ("the open worker", &working)] {
        // Both providers are shown to it; the model's is the one it ran
        // the model through, not the sealed side's.
        assert!(dim_names(view, "providers").is_superset(&["anthropic".to_owned(), "openrouter".to_owned()].into_iter().collect()), "{who}: {view}");
        assert_eq!(provider_of_model(view, "pill-shared-model"), Some(anthropic), "{who} was named the sealed side's provider: {view}");
        assert_eq!(provider_of_model(view, "pill-routed-model"), Some(openrouter), "{who}: {view}");
    }
    assert_eq!(provider_of_model(&inside, "pill-shared-model"), Some(openrouter), "{inside}");
    assert!(!dim_names(&inside, "providers").contains("anthropic") && !inside.to_string().contains("pill-routed-model"), "the open side crossed the wall: {inside}");
}

/// `#39329` m1: the same, through the rhythm. In a `7d` window, a model the
/// open project ran only a month ago (through `anthropic`, in the rhythm's
/// thirteen weeks, before the window) is still named (its rates are the
/// rhythm's), and its provider is the rhythm's own: `anthropic`, not shown
/// in the window, so none, never the lowest it was ever used through
/// (`openrouter`, the sealed side's, shown here only through
/// `pill-routed-model`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_7d_usage_names_a_models_provider_from_the_rhythm_it_sees() {
    use pill_proto::usage::{ImportedUsage, Tokens};
    use pill_proto::wire::{HubFrame, NodeFrame, UsageFrame};
    const DAY: i64 = 86_400_000;
    let (_scratch, hub, mut member, t0) = started("agent-parity-usage-provider-7d").await;
    member.harness("a-harness");
    let engineering = member.created("project.create", json!({ "name": "Engineering" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let eng = member.created("thread.create", json!({ "project": engineering, "title": "Gateway work" }));
    let audit = member.created("thread.create", json!({ "project": client_a, "title": "Client A audit" }));
    let workhorse = member.created("role.create", json!({ "scope": { "kind": "project", "project": engineering }, "name": "Workhorse", "harness": "a-harness" }));
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Implements", "project": engineering, "role": workhorse })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    let applied = hub.record.apply(pill_proto::Envelope::new("usage-provider-7d-worker".to_owned(), pill_proto::Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.unwrap();
    let worker_thread = match applied.output {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };

    let key = "the-key-this-node-was-given";
    let node = member.created("node.pair", json!({ "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    {
        let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(5)).unwrap();
        for thread in [&eng, &audit, &worker_thread] {
            let changed = raw.execute("UPDATE r_thread SET body = json_set(body, '$.node', ?1) WHERE id = ?2", [node.as_str(), thread.as_str()]).unwrap();
            assert_eq!(changed, 1, "{thread} placed on the node");
        }
    }
    let (mut stand_in, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), &node, key).await;
    let used = |key: &str, at: i64, thread: &str, provider: &str, model: &str| ImportedUsage {
        key: key.into(),
        at: t0 - at,
        harness: "claude-code".into(),
        provider: Some(provider.into()),
        model: Some(model.into()),
        thread: Some(thread.into()),
        tokens: Tokens { input: 10, output: 5, ..Tokens::default() },
        ..ImportedUsage::default()
    };
    // `openrouter` first, in its own frame (the lower provider dim id), both
    // in the window: the sealed side's `pill-shared-model`, the open side's
    // `pill-routed-model`.
    let first = vec![used("msg:openrouter:audit", 90_000, &audit, "openrouter", "pill-shared-model"), used("msg:openrouter:eng", 80_000, &eng, "openrouter", "pill-routed-model")];
    stand_in.send(&NodeFrame::Usage(UsageFrame { epoch: "provider-7d-epoch".into(), upto: 2, events: first, progress: vec![] })).await;
    stand_in.until("the first usage ack", |frame| matches!(frame, HubFrame::UsageAck(_)).then_some(())).await;
    // The open side's `pill-shared-model` through `anthropic`, a month ago:
    // before the `7d` window, in the rhythm.
    let then = vec![used("msg:anthropic:eng", 30 * DAY, &eng, "anthropic", "pill-shared-model"), used("msg:anthropic:worker", 30 * DAY - 60_000, &worker_thread, "anthropic", "pill-shared-model")];
    stand_in.send(&NodeFrame::Usage(UsageFrame { epoch: "provider-7d-epoch".into(), upto: 4, events: then, progress: vec![] })).await;
    stand_in.until("the second usage ack", |frame| matches!(frame, HubFrame::UsageAck(_)).then_some(())).await;

    let all = member.get("read", json!({ "name": "usage.dashboard", "args": { "range": "all" } }));
    assert_eq!(all["totals"]["events"], 4, "{all}");
    let (openrouter, anthropic) = (dim_id(&all, "providers", "openrouter"), dim_id(&all, "providers", "anthropic"));
    assert!(openrouter < anthropic, "openrouter was ingested first: {all}");
    assert_eq!(provider_of_model(&all, "pill-shared-model"), Some(openrouter), "{all}");

    let week = json!({ "range": "7d" });
    let open = read(&mut as_thread(&hub, &eng, t0), "usage.dashboard", week.clone()).unwrap();
    let working = read(&mut as_thread(&hub, &worker_thread, t0), "usage.dashboard", week.clone()).unwrap();
    let inside = read(&mut as_thread(&hub, &audit, t0), "usage.dashboard", week).unwrap();
    assert_eq!((open["range"]["name"].as_str(), open["totals"]["events"].as_u64(), working["totals"]["events"].as_u64(), inside["totals"]["events"].as_u64()), (Some("7d"), Some(1), Some(1), Some(1)), "{open} / {working} / {inside}");
    for (who, view) in [("the open Hive", &open), ("the open worker", &working)] {
        // The window shows `openrouter` (through `pill-routed-model`) and
        // not `anthropic` (a month ago).
        let providers = dim_names(view, "providers");
        assert!(providers.contains("openrouter") && !providers.contains("anthropic"), "{who}: {view}");
        assert_eq!(provider_of_model(view, "pill-routed-model"), Some(openrouter), "{who}: {view}");
        // Named from the rhythm (`anthropic`, not shown: none), never the
        // lowest it was ever used through.
        assert_eq!(provider_of_model(view, "pill-shared-model"), None, "{who} was named the sealed side's provider: {view}");
    }
    assert_eq!(provider_of_model(&inside, "pill-shared-model"), Some(openrouter), "{inside}");
    assert!(!dim_names(&inside, "providers").contains("anthropic") && !inside.to_string().contains("pill-routed-model"), "the open side crossed the wall: {inside}");
}

/// An outside-projects thread on a turn that took the member's own
/// message applies what he directly asked as him (direct-instruction
/// authority), even what lets something in, cuts it off, stops it or
/// changes the usage store; a node's raw key is still asked of him (the
/// hard floor). Pairing a device's raw key is never a thread's, and a
/// setting about a thread across a sealed compartment is refused as one
/// about nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_own_turn_outside_projects_applies_his_word_but_asks_the_hard_floor() {
    // Two devices are paired from the command line.
    demo_seats();
    let (_scratch, hub, mut member, t0) = started("agent-parity-turn").await;
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let audit = member.created("thread.create", json!({ "project": client_a, "title": "Client A audit" }));
    member.done("thread.archive", json!({ "thread": audit }));
    member.harness("a-harness");
    let setup = member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" }));
    let node = member.created("node.pair", json!({ "name": "Office", "public_key": format!("sha256:{}", "7c".repeat(32)) }));
    let device = member.created("device.pair", json!({ "name": "A tablet", "public_key": format!("sha256:{}", "5d".repeat(32)) }));
    // Another keeps its access: the last one is never revoked on his word.
    member.created("device.pair", json!({ "name": "A phone", "public_key": format!("sha256:{}", "5e".repeat(32)) }));
    // A setting on a row is asked only about a row that is there.
    member.done("account.add", json!({ "name": "Claude", "provider": "google-antigravity", "kind": "sign_in", "format": "", "address": "", "models": { "gemini-2.5-pro": "gemini-2.5-pro" } }));

    // A turn on the member's own message.
    member.done("thread.send", json!({ "thread": setup, "text": "Set the workspace up" }));
    let thread_id = ThreadId::parse(&setup).unwrap();
    let running = |member: &mut Client| {
        let (row, _) = member.thread(&setup);
        row["state"] == "running" && row["turn_by"]["kind"] == "member"
    };
    if !running(&mut member) {
        let wanted: pill_proto::Command = serde_json::from_value(json!({ "name": "hub.turn_wanted", "args": { "thread": thread_id, "person_waiting": true } })).unwrap();
        let _ = hub.record.hub("agent-parity-turn", wanted).await;
    }
    wait("the member's turn to run", Duration::from_secs(10), || running(&mut member).then_some(()));
    let mut worker = as_thread(&hub, &setup, t0);

    // The turn is his: an ordinary workspace setting is done at once.
    let renamed = worker.done("workspace.set_timezone", json!({ "timezone": "Europe/Paris" }));
    assert!(renamed["output"].get("ask").is_none(), "an ordinary setting on his own turn was asked: {renamed}");
    assert!(running(&mut member), "the turn ended before the checks");

    // The hard floor: a node's raw key is asked, never paired.
    let sent = worker.cmd("node.pair", json!({ "name": "Another", "public_key": format!("sha256:{}", "8e".repeat(32)) })).unwrap_or_else(|refused| panic!("`node.pair` was refused: {refused}"));
    assert!(sent["output"]["ask"]["id"].is_string(), "`node.pair` on the member's own turn was done without asking: {sent}");
    // The rest he asked for is done at once, as him.
    for (name, args) in [
        ("device.revoke", json!({ "device": device })),
        ("usage.set_settings", json!({ "change": { "op": "tz", "tz": "UTC" } })),
        ("node.pause", json!({ "node": node })),
        ("node.resume", json!({ "node": node })),
        ("workspace.resume_hub", json!({})),
        ("account.warm_up", json!({ "account": "Claude", "on": true })),
        ("node.revoke", json!({ "node": node })),
    ] {
        let sent = worker.cmd(name, args).unwrap_or_else(|refused| panic!("`{name}` on the member's turn was refused: {refused}"));
        assert!(sent["output"].get("ask").is_none(), "`{name}` on the member's direct word was asked: {sent}");
    }
    // A token not there is never asked about: done, or refused as the
    // member's own would be, never silently passed over.
    let gone = json!({ "enrollment": "enr_01JD0000000000000000000000" });
    match worker.cmd("token.revoke", gone.clone()) {
        Ok(sent) => assert!(sent["output"].get("ask").is_none(), "{sent}"),
        Err(refused) => {
            let his = member.cmd("token.revoke", gone).expect_err("refused on his word, so his own is refused too");
            assert_eq!(refused["rejected"]["why"], his["rejected"]["why"], "on his word: {refused}; his own: {his}");
        }
    }
    assert!(running(&mut member), "the turn ended during the checks");
    let nodes = member.get("read", json!({ "name": "record.rows", "args": { "collection": "nodes", "id": node } }));
    assert_eq!(nodes["rows"][0]["revoked"], true, "{nodes}");
    let devices = member.get("read", json!({ "name": "record.rows", "args": { "collection": "devices", "id": device } }));
    assert_eq!(devices["rows"][0]["revoked"], true, "{devices}");
    assert_eq!(member.get("read", json!({ "name": "usage.settings", "args": {} }))["settings"]["tz"], "UTC");

    // A raw key is never a thread's to pair.
    // It is no thread's tool, so it is refused before the record is asked.
    let refused = worker.cmd("device.pair", json!({ "name": "Rogue", "public_key": format!("sha256:{}", "9f".repeat(32)) })).unwrap_err();
    assert!(refused["error"].as_str().is_some_and(|why| why.contains("`device_pair` is not one of this thread's tools")), "{refused}");

    // A thread across the sealed compartment is nothing to it.
    for (name, args) in [
        ("thread.unarchive", json!({ "thread": audit })),
        ("thread.integration_choose", json!({ "thread": audit, "kind": "inbox", "integration": { "kind": "connection", "connection": "con_01JD0000000000000000000000" } })),
        ("thread.remove", json!({ "thread": audit })),
    ] {
        let refused = worker.cmd(name, args).unwrap_err();
        assert_eq!(refused["rejected"]["why"], "not_found", "`{name}` across the compartment: {refused}");
    }
    let (row, _) = member.thread(&audit);
    assert_eq!(row["state"], "archived");
    // Its own is still its to ask about, naming a connection it is offered
    // (one that is not there is refused at its tools, as an id not there).
    let inbox = member.created("connection.make", json!({ "name": "Inbox", "kind": "inbox", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "inbox-cli" } }));
    // On his direct word it is never asked: chosen at once, or refused
    // as the member's own choice would be (nothing of the kind to choose).
    let choose = json!({ "thread": setup, "kind": "inbox", "integration": { "kind": "connection", "connection": inbox } });
    match worker.cmd("thread.integration_choose", choose.clone()) {
        Ok(own) => assert!(own["output"].get("ask").is_none(), "{own}"),
        Err(refused) => {
            let his = member.cmd("thread.integration_choose", choose).expect_err("refused on his word, so his own is refused too");
            assert_eq!(refused["rejected"]["why"], his["rejected"]["why"], "on his word: {refused}; his own: {his}");
        }
    }
}

/// A thread asks the socket only for what `THREAD_VERBS` names: its
/// commands, its reads, the lists of commands, reads and settings, and its
/// own model requests. Every other verb (the record whole, the live feed, a
/// transcript, the gateway, devices, nodes, status, clients, the tools, a
/// thread's view) is refused and it is told to read; the member still has
/// them. The feed is refused before the connection would become one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_asks_the_socket_only_for_what_is_its() {
    let (_scratch, hub, mut member, t0) = started("agent-parity-raw").await;
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Curious", "harness": "a-harness" }));
    let other = member.created("thread.create", json!({ "title": "Someone else's", "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &thread, t0);
    let members = [
        json!({ "do": "row", "kind": "thread", "id": thread }),
        json!({ "do": "rows", "kind": "thread" }),
        json!({ "do": "changes", "rev": 0 }),
        json!({ "do": "events", "rev": 0 }),
        json!({ "do": "queue" }),
        json!({ "do": "thread", "thread": thread }),
        json!({ "do": "nodes" }),
        json!({ "do": "status" }),
        json!({ "do": "devices" }),
    ];
    for verb in &members {
        let answer = worker.ask(verb.clone());
        assert_eq!(answer["ok"], false, "{verb} was answered for a thread: {answer}");
        assert!(answer.to_string().contains("`read`"), "{answer}");
        let answer = member.ask(verb.clone());
        assert_eq!(answer["ok"], true, "{verb} for the member: {answer}");
    }
    for verb in [
        json!({ "do": "follow", "rev": 0 }),
        json!({ "do": "transcript", "thread": other }),
        json!({ "do": "gateway" }),
        json!({ "do": "tools", "thread": other }),
        json!({ "do": "clients" }),
        json!({ "do": "secrets" }),
        json!({ "do": "usage" }),
        json!({ "do": "snapshot" }),
        json!({ "do": "sessions" }),
        json!({ "do": "settle" }),
        json!({ "do": "something new" }),
    ] {
        let answer = worker.ask(verb.clone());
        assert_eq!(answer["ok"], false, "{verb} was answered for a thread: {answer}");
        assert!(answer.to_string().contains("is not a thread's"), "{answer}");
    }
    // The member's `tools` for a thread counts and sizes that thread's own
    // list (its tier), not the whole catalog the bare `tools` reports.
    let whole = member.ask(json!({ "do": "tools" }));
    let scoped = member.ask(json!({ "do": "tools", "thread": thread }));
    assert_eq!((whole["ok"].clone(), scoped["ok"].clone()), (json!(true), json!(true)), "{whole} {scoped}");
    let (digest, offered) = hub.tools.list_for(&ThreadId::parse(&thread).unwrap()).await;
    let offered_bytes = serde_json::to_vec(&offered).unwrap().len();
    assert_eq!(scoped["result"]["tools"], offered.len(), "{scoped}");
    assert_eq!(scoped["result"]["bytes"], offered_bytes, "{scoped}");
    assert_eq!(scoped["result"]["list"], digest, "{scoped}");
    assert_eq!((whole["result"]["tools"].clone(), whole["result"]["bytes"].clone()), (json!(hub.tools.size().0), json!(hub.tools.size().1)), "{whole}");
    assert_eq!(whole["result"]["list"], hub.tools.digest(), "{whole}");
    let count = |answer: &Value, key: &str| answer["result"][key].as_u64().unwrap();
    assert!(count(&scoped, "tools") < count(&whole, "tools"), "a thread's tools {scoped} vs the catalog {whole}");
    assert!(count(&scoped, "bytes") < count(&whole, "bytes"), "a thread's bytes {scoped} vs the catalog {whole}");
    // A thread that is not a thread's id is refused, never answered with
    // the whole catalog's numbers.
    for bad in [json!("not-a-thread"), json!(42)] {
        let refused = member.ask(json!({ "do": "tools", "thread": bad }));
        assert_eq!(refused["ok"], false, "{refused}");
        assert!(refused.to_string().contains("is not a thread's id"), "{refused}");
    }
    // Another thread's model requests are a member's; its own are its.
    let theirs = worker.ask(json!({ "do": "requests", "thread": other }));
    assert_eq!(theirs["ok"], false, "{theirs}");
    assert!(theirs.to_string().contains("another thread's requests"), "{theirs}");
    let own = worker.ask(json!({ "do": "requests", "thread": thread }));
    assert!(!own.to_string().contains("another thread's requests") && !own.to_string().contains("is not a thread's"), "{own}");
    // What is its still works, on the same connection after the feed was refused.
    assert!(read(&mut worker, "record.rows", json!({ "collection": "threads" })).is_ok());
    for verb in ["reads", "commands", "settings"] {
        let answer = worker.ask(json!({ "do": verb }));
        assert_eq!(answer["ok"], true, "{verb}: {answer}");
    }
    let command = worker.ask(json!({ "do": "command", "name": "thread.rename", "args": { "thread": thread, "title": "Still curious" } }));
    assert!(!command.to_string().contains("is not a thread's"), "{command}");
}

/// A one-pixel PNG.
const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";

/// The member says yes to several of a thread's settings at once: every
/// token is given to him (a `several` answer), each yes is marked used and
/// written as a setting changed; and a thread of his work keeps a picture
/// for its project's icon at once, with nothing asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_members_yes_gives_him_every_token_and_a_threads_picture_is_kept_at_once() {
    let (_scratch, hub, mut member, t0) = started("agent-parity-yes").await;
    // A thread of work outside projects: join tokens and pairing links are
    // its tools (a project's thread has none of them).
    let project = member.created("project.create", json!({ "name": "Engineering" }));
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &thread, t0);

    // Two join tokens and a pairing link, said yes to together: every token
    // reaches the member, and a part the hub cannot finish (a pairing link
    // on a hub with no address for screens yet) is told beside them.
    let (first, first_part) = raised(&worker.done("node.join_token", json!({})));
    let (second, second_part) = raised(&worker.done("node.join_token", json!({ "multi": true, "max_uses": 3 })));
    let (link, link_part) = raised(&worker.done("device.pair_link", json!({})));
    let answers = json!({ "answers": [
        { "ask": first, "part": first_part, "value": { "kind": "yes" } },
        { "ask": second, "part": second_part, "value": { "kind": "yes" } },
        { "ask": link, "part": link_part, "value": { "kind": "yes" } },
    ] });
    let answered = member.done("ask.answer_many", answers);
    assert_eq!(answered["output"]["kind"], "several", "{answered}");
    let outputs = answered["output"]["outputs"].as_array().unwrap();
    let refused = answered["output"]["refused"].as_array().cloned().unwrap_or_default();
    assert_eq!(outputs.len() + refused.len(), 3, "{answered}");
    assert!(outputs.iter().all(|o| o["kind"] == "enrollment"), "{answered}");
    let nodes: Vec<&Value> = outputs.iter().filter(|o| o["what"] == "node").collect();
    assert_eq!(nodes.len(), 2, "both join tokens reach the member: {answered}");
    assert!(nodes.iter().all(|o| o["token"].as_str().is_some_and(|t| !t.is_empty())), "{answered}");
    assert_ne!(nodes[0]["token"], nodes[1]["token"]);
    // Told in plain words: the setting's name on the screen, never the
    // command's, and no marks of code.
    assert!(refused.iter().all(|why| why.as_str().is_some_and(|w| w.contains("Devices") && !w.contains("device.pair_link") && !w.contains('`'))), "{answered}");
    for ask in [&first, &second] {
        assert!(!member.ask_row(ask)["parts"][0]["answer"]["used"].is_null(), "{ask} was not marked used");
    }
    // Each is written as a setting changed, by the thread, said yes to.
    let events = member.events();
    for ask in [&first, &second] {
        assert!(
            events.iter().any(|e| e["kind"] == "setting.changed" && e["detail"]["ask"] == ask.as_str() && e["detail"]["thread"] == thread.as_str()),
            "no setting.changed for {ask}"
        );
    }
    // The thread reads neither token.
    let seen = read(&mut worker, "record.rows", json!({ "collection": "asks" })).unwrap().to_string();
    for output in outputs {
        if let Some(token) = output["token"].as_str() {
            assert!(!seen.contains(token), "a token reached the thread");
        }
    }
    // Tokens are listed for the thread by what tells them apart, never by
    // digest, so it can name one to revoke.
    let listed = read(&mut worker, "settings.list", json!({})).unwrap();
    let tokens = listed["workspace"]["tokens"].as_array().unwrap();
    assert!(tokens.len() >= 2 && tokens.iter().all(|t| t["id"].is_string() && t.get("digest").is_none()), "{listed}");

    // A thread's picture: kept at once, nothing asked, and its own
    // project's icon set with it, by the project's Hive (whose tools upload
    // a picture and set its project's icon).
    let hive = member.created("thread.create", json!({ "project": project, "title": "Engineering" }));
    let mut hive = as_thread(&hub, &hive, t0);
    let sent = hive.done("picture.upload", json!({ "data": PIXEL }));
    assert_eq!(sent["output"]["kind"], "picture", "{sent}");
    let at = sent["output"]["at"].as_str().unwrap().to_owned();
    let icon = json!({ "project": project, "icon": { "kind": "picture", "at": at } });
    let set = hive.done("project.set_icon", icon);
    assert_eq!(set["output"]["kind"], "done", "{set}");
}

/// A yes the hub was stopped in the middle of is finished as it starts:
/// what can be done again is done once and marked used; a token minted
/// once is never made with nobody to give it to, and the member is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_left_when_the_hub_stopped_is_finished_or_told() {
    let (_scratch, hub, mut member, t0) = started("agent-parity-sweep").await;
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" }));
    let owner = member.get("rows", json!({ "kind": "member" }))[0]["row"]["id"].as_str().unwrap().to_owned();
    let mut worker = as_thread(&hub, &thread, t0);
    let (usage_ask, usage_part) = raised(&worker.done("usage.set_settings", json!({ "change": { "op": "tz", "tz": "UTC" } })));
    let (token_ask, token_part) = raised(&worker.done("node.join_token", json!({})));
    // Said yes in the record, as if the hub stopped before it finished.
    for (n, (ask, part)) in [(&usage_ask, &usage_part), (&token_ask, &token_part)].into_iter().enumerate() {
        let answer: pill_proto::Command = serde_json::from_value(json!({ "name": "ask.answer", "args": { "ask": ask, "part": part, "value": { "kind": "yes" } } })).unwrap();
        let actor: pill_proto::Actor = serde_json::from_value(json!({ "kind": "member", "member": owner })).unwrap();
        hub.record.apply(pill_proto::Envelope::new(format!("left-{n}"), actor, answer)).await.unwrap();
    }
    assert_ne!(member.get("read", json!({ "name": "usage.settings", "args": {} }))["settings"]["tz"], "UTC");
    let tokens_before = member.get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }))["row"]["enrollments"].as_array().map(Vec::len).unwrap_or(0);

    hub.way.finish_interrupted().await;
    // Done once, and used.
    assert_eq!(member.get("read", json!({ "name": "usage.settings", "args": {} }))["settings"]["tz"], "UTC");
    assert!(!member.ask_row(&usage_ask)["parts"][0]["answer"]["used"].is_null());
    // Not minted, used, and told.
    let tokens_after = member.get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }))["row"]["enrollments"].as_array().map(Vec::len).unwrap_or(0);
    assert_eq!(tokens_after, tokens_before, "a token was made with nobody to give it to");
    assert!(!member.ask_row(&token_ask)["parts"][0]["answer"]["used"].is_null());
    let notices = member.get("rows", json!({ "kind": "notice" }));
    assert!(notices.to_string().contains("Make a new one from Settings"), "{notices}");
    // Only what was done is written as changed: the lost token is used,
    // and nothing says it changed.
    let events = member.events();
    let changed = |ask: &str| events.iter().any(|e| e["kind"] == "setting.changed" && e["detail"]["ask"] == ask);
    assert!(changed(&usage_ask), "no setting.changed for the usage change that was done");
    assert!(!changed(&token_ask), "the token that was never made was written as changed");
    // Told without a command's name or marks of code.
    for notice in notices.as_array().unwrap() {
        let text = notice["row"]["text"].as_str().unwrap_or_default();
        assert!(!text.contains('`') && !text.contains("node.join_token"), "{text}");
    }
    // Swept again, nothing more happens.
    hub.way.finish_interrupted().await;
    assert_eq!(member.get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }))["row"]["enrollments"].as_array().map(Vec::len).unwrap_or(0), tokens_before);
}

/// The hub reads the yeses left unfinished before anything that takes an
/// answer listens: a yes said once it is up is never among them, so the
/// sweep never makes its token with nobody to give it to. The member is
/// given it as he answers, and the sweep that follows leaves it alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_said_after_the_hub_started_is_never_swept_up() {
    let (_scratch, hub, mut member, t0) = started("agent-parity-live").await;
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" }));
    let owner = member.get("rows", json!({ "kind": "member" }))[0]["row"]["id"].as_str().unwrap().to_owned();
    let mut worker = as_thread(&hub, &thread, t0);
    let (left_ask, left_part) = raised(&worker.done("usage.set_settings", json!({ "change": { "op": "tz", "tz": "UTC" } })));
    let (live_ask, live_part) = raised(&worker.done("node.join_token", json!({})));
    // Said yes in the record before the read, as if left when the hub stopped.
    let answer: pill_proto::Command = serde_json::from_value(json!({ "name": "ask.answer", "args": { "ask": left_ask, "part": left_part, "value": { "kind": "yes" } } })).unwrap();
    let actor: pill_proto::Actor = serde_json::from_value(json!({ "kind": "member", "member": owner })).unwrap();
    hub.record.apply(pill_proto::Envelope::new("left-before".to_owned(), actor, answer)).await.unwrap();
    // What the hub reads as it starts.
    let left = hub.way.left_unfinished().await;
    let asks: Vec<String> = left.iter().map(|(ask, _, _)| ask.to_string()).collect();
    assert_eq!(asks, vec![left_ask.clone()], "{asks:?}");
    // A yes said once it is up is given to the member as he says it.
    let answered = yes(&mut member, &live_ask, &live_part);
    assert_eq!(answered["output"]["kind"], "enrollment", "{answered}");
    assert!(answered["output"]["token"].as_str().is_some_and(|t| !t.is_empty()), "{answered}");
    // The sweep that follows finishes only what was left.
    hub.way.finish_left(left).await;
    assert_eq!(member.get("read", json!({ "name": "usage.settings", "args": {} }))["settings"]["tz"], "UTC");
    let notices = member.get("rows", json!({ "kind": "notice" }));
    assert!(!notices.to_string().contains("Make a new one from Settings"), "the live yes was swept up: {notices}");
    let tokens = member.get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }))["row"]["enrollments"].as_array().cloned().unwrap_or_default();
    assert_eq!(tokens.iter().filter(|t| t["revoked"] == true).count(), 0, "the live token was revoked: {tokens:?}");
}

/// Yeses said in the record to `n` changes a thread asked for, as if the
/// hub stopped before it finished them: each ask and its part.
///
/// Every change is asked before any yes is said. The member's yes to a
/// change carries his direct word to the turn it wakes on the thread that
/// asked (`ask::carries_word`, `hub::tell_ask_thread`), and on that turn
/// a usage change is done at once as him, never asked
/// (`setting::by_thread`, `directed`): asked after a yes, a change is
/// `done` whenever the hub has started that turn by then (sooner on a
/// loaded machine), and raises no ask. See
/// [`a_yes_carries_his_word_to_the_turn_it_wakes`].
async fn left_yeses(hub: &Hub, member: &mut Client, t0: i64, n: usize) -> Vec<(String, String)> {
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" }));
    let owner = member.get("rows", json!({ "kind": "member" }))[0]["row"]["id"].as_str().unwrap().to_owned();
    let mut worker = as_thread(hub, &thread, t0);
    let mut left = Vec::new();
    for i in 0..n {
        // Etc/GMT+1 to +12 and Etc/GMT-1 to -12, round and round.
        let tz = format!("Etc/GMT{}{}", if i % 2 == 0 { '+' } else { '-' }, (i / 2) % 12 + 1);
        left.push(raised(&worker.done("usage.set_settings", json!({ "change": { "op": "tz", "tz": tz } }))));
    }
    for (i, (ask, part)) in left.iter().enumerate() {
        let answer: pill_proto::Command = serde_json::from_value(json!({ "name": "ask.answer", "args": { "ask": ask, "part": part, "value": { "kind": "yes" } } })).unwrap();
        let actor: pill_proto::Actor = serde_json::from_value(json!({ "kind": "member", "member": owner })).unwrap();
        hub.record.apply(pill_proto::Envelope::new(format!("left-{i}"), actor, answer)).await.unwrap();
    }
    left
}

/// The member's yes to a usage change a thread asked for carries his
/// direct word to the turn it wakes there: a usage change the thread asks
/// for on that turn is done at once as him, said as on his word, never
/// asked. Before any yes, with no turn, the same change is asked. (Why
/// [`left_yeses`] asks every change before it says any yes.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_carries_his_word_to_the_turn_it_wakes() {
    let (_scratch, hub, mut member, t0) = started("agent-parity-yes-carries").await;
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" }));
    let owner = member.get("rows", json!({ "kind": "member" }))[0]["row"]["id"].as_str().unwrap().to_owned();
    let mut worker = as_thread(&hub, &thread, t0);
    // No turn, no word: asked.
    let (ask, part) = raised(&worker.done("usage.set_settings", json!({ "change": { "op": "tz", "tz": "Etc/GMT+1" } })));
    let answered = yes(&mut member, &ask, &part);
    assert_eq!(answered["output"]["kind"], "done", "{answered}");
    // The turn his yes wakes.
    let running = |member: &mut Client| member.thread(&thread).0["state"] == "running";
    if !running(&mut member) {
        let wanted: pill_proto::Command = serde_json::from_value(json!({ "name": "hub.turn_wanted", "args": { "thread": thread, "person_waiting": true } })).unwrap();
        let _ = hub.record.hub("agent-parity-yes-carries", wanted).await;
    }
    wait("the turn the yes woke to run", Duration::from_secs(30), || running(&mut member).then_some(()));
    let row = member.thread(&thread).0;
    assert_eq!(row["directed_by"]["member"], owner.as_str(), "the turn carries his word: {row}");
    // On it, the next usage change is done at once as him.
    let sent = worker.done("usage.set_settings", json!({ "change": { "op": "tz", "tz": "Etc/GMT-2" } }));
    assert_eq!(sent["output"]["kind"], "done", "{sent}");
    assert!(sent["output"].get("ask").is_none(), "asked on a turn carrying his word: {sent}");
    let events = member.events();
    let directed = events.iter().filter(|e| e["kind"] == "setting.changed" && e["detail"]["command"] == "usage.set_settings" && e["detail"]["directed"] == true).collect::<Vec<_>>();
    assert_eq!(directed.len(), 1, "said once as done on his word: {directed:?}");
    assert_eq!(directed[0]["detail"]["asked_by"], owner.as_str(), "{directed:?}");
    assert!(directed[0]["detail"]["ask"].is_null(), "{directed:?}");
    assert_eq!(member.get("read", json!({ "name": "usage.settings", "args": {} }))["settings"]["tz"], "Etc/GMT-2");
}

/// The asks among `left` whose yes is not yet used, as the record holds them.
async fn unused(hub: &Hub, left: &[(String, String)]) -> Vec<String> {
    let mut unused = Vec::new();
    for (ask, _) in left {
        let id = ask.clone();
        let row = hub.record.read(move |store| store.find::<pill_proto::Ask>(&id)).await.unwrap().unwrap();
        let row = serde_json::to_value(row).unwrap();
        if row["parts"][0]["answer"]["used"].is_null() {
            unused.push(ask.clone());
        }
    }
    unused
}

/// How many of the record's asks have a yes that is used, read from its
/// file with no hub running.
fn used_on_disk(config: &Config) -> i64 {
    let raw = rusqlite::Connection::open(config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(10)).unwrap();
    raw.query_row("SELECT count(*) FROM r_ask WHERE json_extract(body, '$.parts[0].answer.used') IS NOT NULL", [], |row| row.get(0)).unwrap()
}

const LEFT: usize = 40;
const QUICK: Duration = Duration::from_secs(30);

/// [`Hub::settle`] waits for the yeses the hub was stopped in the middle
/// of, finished by its start on a task of its own: once it returns, every
/// one is done and used. A start with none left settles at once, before
/// any node or channel connects.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hubs_settle_waits_for_the_yeses_left_when_it_stopped() {
    let (_scratch, hub, mut member, t0) = started("agent-parity-settle-left").await;
    tokio::time::timeout(QUICK, hub.settle()).await.expect("a start with no yes left settled");
    let left = left_yeses(&hub, &mut member, t0, LEFT).await;
    assert_eq!(unused(&hub, &left).await.len(), LEFT);
    let config = (*hub.config).clone();
    drop(member);
    hub.stop().await;

    let hub = Hub::start(config, Arc::new(ManualClock::at(t0))).await.unwrap();
    tokio::time::timeout(QUICK, hub.settle()).await.expect("the start's sweeps settled");
    assert_eq!(unused(&hub, &left).await, Vec::<String>::new(), "settled before the yeses left were finished");
    hub.stop().await;
}

/// The local socket's `settle` waits for what the start puts right too, as
/// [`Hub::settle`] does: the yeses left when it stopped are done once it
/// answers.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sockets_settle_waits_for_the_yeses_left_when_it_stopped() {
    let (_scratch, hub, mut member, t0) = started("agent-parity-socket-settle-left").await;
    member.get("settle", json!({}));
    let left = left_yeses(&hub, &mut member, t0, LEFT).await;
    let config = (*hub.config).clone();
    drop(member);
    hub.stop().await;

    let hub = Hub::start(config, Arc::new(ManualClock::at(t0))).await.unwrap();
    let owner = hub.record.read(|store| store.all::<pill_proto::Member>()).await.unwrap()[0].id.to_string();
    let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    // A settle that never answers fails here, not at the run's limit.
    let settling = tokio::task::spawn_blocking(move || {
        let mut member = member;
        member.get("settle", json!({}));
        member
    });
    let member = tokio::time::timeout(QUICK, settling).await.expect("the socket's settle answered").unwrap();
    assert_eq!(unused(&hub, &left).await, Vec::<String>::new(), "the socket settled before the yeses left were finished");
    drop(member);
    hub.stop().await;
}

/// A stop aborts the start's finishing of the yeses left, and waits for it:
/// nothing is finished after the stop returns. What it had not finished is
/// found again at the next start and finished there, each done once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_ends_the_finishing_of_the_yeses_left_and_the_next_start_ends_it() {
    let (_scratch, hub, mut member, t0) = started("agent-parity-stop-left").await;
    let left = left_yeses(&hub, &mut member, t0, LEFT).await;
    let config = (*hub.config).clone();
    drop(member);
    hub.stop().await;
    assert_eq!(used_on_disk(&config), 0);

    // Stopped as soon as it started, the sweep likely still running (how
    // far it got is said, not held to: a fast machine may finish it). What
    // it handed the record is committed before the stop returns.
    let hub = Hub::start(config.clone(), Arc::new(ManualClock::at(t0))).await.unwrap();
    hub.stop().await;
    let at_stop = used_on_disk(&config);
    eprintln!("{at_stop} of {LEFT} yeses were finished when the stop returned");
    tokio::time::sleep(Duration::from_millis(750)).await;
    assert_eq!(used_on_disk(&config), at_stop, "a yes was finished after the hub stopped");

    // The next start finishes the rest, each once.
    let hub = Hub::start(config, Arc::new(ManualClock::at(t0))).await.unwrap();
    tokio::time::timeout(QUICK, hub.settle()).await.expect("the start's sweeps settled");
    assert_eq!(unused(&hub, &left).await, Vec::<String>::new());
    let owner = hub.record.read(|store| store.all::<pill_proto::Member>()).await.unwrap()[0].id.to_string();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let events = member.events();
    for (ask, _) in &left {
        let changed = events.iter().filter(|e| e["kind"] == "setting.changed" && e["detail"]["ask"] == ask.as_str()).count();
        assert_eq!(changed, 1, "{ask} was changed {changed} times");
    }
    drop(member);
    hub.stop().await;
}

/// A drain ends the start's finishing of the yeses left where it is, so a
/// slow one never eats its budget, and writes everything taken in: it says
/// it wrote it all, nothing is finished after it, and the next start
/// finishes the rest.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drain_ends_the_finishing_of_the_yeses_left_and_writes_what_it_took() {
    let (_scratch, hub, mut member, t0) = started("agent-parity-drain-left").await;
    let left = left_yeses(&hub, &mut member, t0, LEFT).await;
    let config = (*hub.config).clone();
    drop(member);
    hub.stop().await;

    let hub = Hub::start(config.clone(), Arc::new(ManualClock::at(t0))).await.unwrap();
    let flushed = tokio::time::timeout(QUICK, hub.drain(Duration::from_secs(10))).await.expect("the drain ended");
    assert!(flushed, "the drain did not write everything within its budget");
    let at_drain = used_on_disk(&config);
    eprintln!("{at_drain} of {LEFT} yeses were finished when the drain returned");
    tokio::time::sleep(Duration::from_millis(750)).await;
    assert_eq!(used_on_disk(&config), at_drain, "a yes was finished after the hub drained");

    let hub = Hub::start(config, Arc::new(ManualClock::at(t0))).await.unwrap();
    tokio::time::timeout(QUICK, hub.settle()).await.expect("the start's sweeps settled");
    assert_eq!(unused(&hub, &left).await, Vec::<String>::new());
    hub.stop().await;
}

/// Secret names are told to a thread only as far as the rows naming them
/// reach it: a sealed project's credentials sent with its work, and a
/// model account kept for its compartment, are never named to an open
/// thread; the workspace's own (a decisions provider's key) never to a
/// sealed one. Never a value either way.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn secret_names_are_kept_to_the_compartment_whose_rows_name_them() {
    let scratch = Scratch::new("agent-parity-secrets");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    let engineering = member.created("project.create", json!({ "name": "Engineering" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    for name in ["client-a-deploy", "decide-key", "shared-key"] {
        assert_eq!(member.ask(json!({ "do": "secret", "name": name, "value": format!("value of {name}") }))["ok"], true);
    }
    member.done("project.set_sent", json!({ "project": client_a, "sent": { "credentials": ["client-a-deploy"] } }));
    member.done("project.set_sent", json!({ "project": engineering, "sent": { "credentials": ["shared-key"] } }));
    member.done("provider.add", json!({ "kind": "decisions", "name": "Decisions", "base_url": "https://decide.example/api", "key_ref": "decide-key" }));
    let eng = member.created("thread.create", json!({ "project": engineering, "title": "Gateway work" }));
    let audit = member.created("thread.create", json!({ "project": client_a, "title": "Client A audit" }));
    let mut worker = as_thread(&hub, &eng, t0);
    let mut auditor = as_thread(&hub, &audit, t0);
    let names = |client: &mut Client| -> Vec<String> {
        let listed = read(client, "secrets.list", json!({})).unwrap();
        assert!(!listed.to_string().contains("value of"), "a secret's value was read: {listed}");
        listed["secrets"].as_array().unwrap().iter().filter_map(|s| s["name"].as_str().map(str::to_owned)).collect()
    };
    let open = names(&mut worker);
    assert!(!open.contains(&"client-a-deploy".to_owned()), "a sealed project's credential was named to an open thread: {open:?}");
    assert!(open.contains(&"shared-key".to_owned()) && open.contains(&"decide-key".to_owned()), "{open:?}");
    let theirs = names(&mut auditor);
    assert!(theirs.contains(&"client-a-deploy".to_owned()), "{theirs:?}");
    assert!(!theirs.contains(&"decide-key".to_owned()) && !theirs.contains(&"shared-key".to_owned()), "{theirs:?}");
}

/// What removing a connection would stop is read by a member alone: an
/// open thread asking about a connection a sealed project's routine reads
/// through is told it is not there, and never learns that routine's id or
/// name. A member is told of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_open_thread_never_reads_what_removing_a_connection_would_stop() {
    let (_scratch, hub, mut member, t0) = started("agent-parity-preflight").await;
    let open = member.created("project.create", json!({ "name": "Engineering" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let connection = member.created(
        "connection.make",
        json!({
            "name": "Shared inbox",
            "kind": "email",
            "reader": "blob:reader-1",
            "runs_on": { "on": "kind", "kind": "any" },
            "declares": { "reads": [{ "what": "email" }] },
            "credential": "mail/shared"
        }),
    );
    let secret_name = "Client A escalations sweep";
    let routine = member.created(
        "routine.create",
        json!({
            "scope": { "kind": "project", "project": client_a },
            "name": secret_name,
            "reads": { "connection": connection, "what": "email" },
            "when": { "kind": "manual" },
            "does": { "kind": "check", "name": "inbox" }
        }),
    );
    let eng = member.created("thread.create", json!({ "project": open, "title": "Gateway work" }));
    // A Home thread that names nothing is refused until a harness and an
    // account are set up (R1): this one names its harness.
    member.harness("a-harness");
    let outside = member.created("thread.create", json!({ "title": "Outside projects", "harness": "a-harness" }));

    let asked = json!({ "action": "remove", "target": { "kind": "connection", "connection": connection } });
    for thread in [&eng, &outside] {
        let mut caller = as_thread(&hub, thread, t0);
        let refused = read(&mut caller, "lifecycle.preflight", asked.clone()).expect_err("an open thread read what removing a connection stops");
        let said = refused.to_string();
        assert!(said.contains("that is not there"), "{said}");
        assert!(!said.contains(&routine) && !said.contains(secret_name), "the sealed routine leaked: {said}");
    }

    // The member, who alone removes a connection, is told of it.
    let stops = member.get("read", json!({ "name": "lifecycle.preflight", "args": asked }));
    assert!(stops.to_string().contains(secret_name), "{stops}");
}

/// What pausing a project or removing a thread would stop names only the
/// routines the caller sees, and counts only those: a thread of a sealed
/// project, asking about its own project and itself, is told of its
/// project's routine but never of the workspace's own routine that turns
/// in it. A member is told of both, and an open thread is told nothing of
/// the sealed project or its thread.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_project_or_thread_stops_names_only_the_routines_the_caller_sees() {
    let (_scratch, hub, mut member, t0) = started("agent-parity-preflight-targets").await;
    let open = member.created("project.create", json!({ "name": "Engineering" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let audit = member.created("thread.create", json!({ "project": client_a, "title": "Client A audit" }));
    let eng = member.created("thread.create", json!({ "project": open, "title": "Gateway work" }));
    let theirs_name = "Client A morning audit";
    let theirs = member.created(
        "routine.create",
        json!({
            "scope": { "kind": "project", "project": client_a },
            "name": theirs_name,
            "when": { "kind": "manual" },
            "does": { "kind": "turn", "text": "Audit the night's changes", "thread": audit }
        }),
    );
    let workspace_name = "Workspace-wide nudge";
    let workspace = member.created(
        "routine.create",
        json!({
            "scope": { "kind": "workspace" },
            "name": workspace_name,
            "when": { "kind": "manual" },
            "does": { "kind": "turn", "text": "Anything stuck?", "thread": audit }
        }),
    );
    let on_project = json!({ "action": "pause", "target": { "kind": "project", "project": client_a } });
    let on_thread = json!({ "action": "remove", "target": { "kind": "thread", "thread": audit } });
    let routines = |stops: &Value| -> Vec<String> {
        stops["routines"].as_array().unwrap_or_else(|| panic!("no routines: {stops}")).iter().map(|r| r["id"].as_str().unwrap().to_owned()).collect()
    };

    // The sealed project's own thread: its project's routine, never the
    // workspace's, named or counted.
    let mut auditor = as_thread(&hub, &audit, t0);
    for asked in [&on_project, &on_thread] {
        let stops = read(&mut auditor, "lifecycle.preflight", asked.clone()).unwrap();
        assert_eq!(routines(&stops), vec![theirs.clone()], "{stops}");
        let said = stops.to_string();
        assert!(said.contains(theirs_name), "{said}");
        assert!(!said.contains(&workspace) && !said.contains(workspace_name), "a routine it does not see leaked: {said}");
    }

    // An open thread is told nothing of either.
    let mut worker = as_thread(&hub, &eng, t0);
    for asked in [&on_project, &on_thread] {
        let refused = read(&mut worker, "lifecycle.preflight", asked.clone()).expect_err("an open thread read a sealed project's preflight");
        let said = refused.to_string();
        assert!(said.contains("that is not there"), "{said}");
        assert!(!said.contains(theirs_name) && !said.contains(workspace_name), "{said}");
    }

    // The member is told of both.
    for asked in [&on_project, &on_thread] {
        let stops = member.get("read", json!({ "name": "lifecycle.preflight", "args": asked }));
        let mut named = routines(&stops);
        named.sort();
        let mut both = vec![theirs.clone(), workspace.clone()];
        both.sort();
        assert_eq!(named, both, "{stops}");
    }
}

/// A thread lists and searches one subwiki by its prefix and moves pages
/// through the socket as the member can: an unpinned page at once, with
/// links to it rewritten; a pinned one asked of the member, moved only on
/// his yes; and never a page of another project's wiki.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_reads_a_subwiki_and_moves_pages_as_the_member_can() {
    let (_scratch, hub, mut member, t0) = started("agent-parity-wiki-move").await;
    let engineering = member.created("project.create", json!({ "name": "Engineering" }));
    let other = member.created("project.create", json!({ "name": "Other" }));
    let eng = member.created("thread.create", json!({ "project": engineering, "title": "Spec work" }));
    for (project, slug, body) in [
        (&engineering, "spec/relay", "The relay handshake."),
        (&engineering, "spec/framing", "Handshake framing. Up: [[spec/relay]]."),
        (&engineering, "spec-old", "The old handshake."),
        (&engineering, "decisions", "What we agreed on the handshake."),
        (&other, "notes", "Theirs."),
    ] {
        member.done("wiki.write", json!({ "project": project, "slug": slug, "title": slug, "summary": format!("About {slug}"), "body": body }));
    }
    member.done("wiki.pin", json!({ "project": engineering, "slug": "decisions", "pinned": true }));
    let mut worker = as_thread(&hub, &eng, t0);

    let slugs = |listed: &Value| -> Vec<String> {
        let mut out: Vec<String> = listed["pages"].as_array().unwrap().iter().map(|p| p["slug"].as_str().unwrap().to_owned()).collect();
        out.sort();
        out
    };
    // `full`: a thread's index is brief by default, with no folders.
    let listed = read(&mut worker, "wiki.index", json!({ "prefix": "spec", "view": "full" })).unwrap();
    assert_eq!(slugs(&listed), ["spec/framing", "spec/relay"], "{listed}");
    assert_eq!(listed["folders"][0]["folder"], "spec", "{listed}");
    let found = read(&mut worker, "wiki.search", json!({ "query": "handshake", "prefix": "spec" })).unwrap();
    assert_eq!(slugs(&found), ["spec/framing", "spec/relay"], "{found}");

    // An unpinned folder: moved at once, links following.
    let moved = worker.done("wiki.move", json!({ "from": "spec", "to": "pill.link/spec", "recursive": true }));
    assert_eq!(moved["output"]["kind"], "wiki_moved", "{moved}");
    assert_eq!(moved["output"]["moved"].as_array().unwrap().len(), 2, "{moved}");
    let framing = read(&mut worker, "wiki.read", json!({ "slug": "pill.link/spec/framing" })).unwrap();
    assert_eq!(framing["page"]["body"], "Handshake framing. Up: [[pill.link/spec/relay]].", "{framing}");
    assert!(read(&mut worker, "wiki.read", json!({ "slug": "spec/relay" })).is_err());

    // A pinned page: asked, moved on the member's yes alone.
    let sent = worker.done("wiki.move", json!({ "from": "decisions", "to": "agreed/decisions" }));
    let (ask, part) = raised(&sent);
    assert!(read(&mut worker, "wiki.read", json!({ "slug": "decisions" })).is_ok(), "moved before the yes");
    yes(&mut member, &ask, &part);
    let after = read(&mut worker, "wiki.read", json!({ "slug": "agreed/decisions" })).unwrap();
    assert_eq!(after["page"]["pinned"], true, "{after}");

    // Another project's wiki is never its to move.
    assert!(worker.cmd("wiki.move", json!({ "project": other, "from": "notes", "to": "elsewhere" })).is_err());
    let theirs = member.get("read", json!({ "name": "wiki.index", "args": { "project": other } }));
    assert!(slugs(&theirs).contains(&"notes".to_owned()), "{theirs}");
}

/// Hill-Climb Wave 4, through the same tool call a harness makes: the names
/// a model reaches for (`board_post`'s `text`, `thread_send`'s `message`)
/// are read as the fields they stand for, and refused when they disagree;
/// `record_rows` with a bare prefixed `id` reads its collection and says
/// so, and with `thread` alone is told both forms; an item another thread
/// holds is refused as a structured `claim_conflict`, and the holder's own
/// claim again is done.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_other_names_and_bare_ids_are_read_as_meant() {
    let (_scratch, hub, mut member, t0) = started("agent-parity-wave4").await;
    member.harness("a-harness");
    let project = member.created("project.create", json!({ "name": "Pill" }));
    let thread = member.created("thread.create", json!({ "title": "Worker", "project": project, "harness": "a-harness" }));
    let other = member.created("thread.create", json!({ "title": "Other", "project": project, "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &thread, t0);
    let mut holder = as_thread(&hub, &other, t0);
    let command = |client: &mut Client, name: &str, args: Value| client.ask(json!({ "do": "command", "name": name, "args": args }));

    let posted = command(&mut worker, "board.post", json!({ "channel": "dev/hub", "text": "Wave 4 starts" }));
    assert_eq!(posted["ok"], true, "{posted}");
    let seq = posted["result"]["output"]["board"]["seq"].as_u64().unwrap_or_else(|| panic!("{posted}"));
    let said = read(&mut worker, "board.read", json!({ "thread": seq })).unwrap_or_else(|refused| panic!("{refused}"));
    assert!(said.to_string().contains("Wave 4 starts"), "{said}");
    let replied = command(&mut worker, "board.post", json!({ "reply_to": seq, "text": "Step 1 done" }));
    assert_eq!(replied["ok"], true, "a reply by `reply_to` alone: {replied}");
    let differ = command(&mut worker, "board.post", json!({ "channel": "dev/hub", "text": "a", "body": "b" }));
    assert_eq!(differ["ok"], false, "{differ}");
    assert!(differ["error"].as_str().unwrap_or_default().contains("`body` is the field"), "{differ}");

    let sent = command(&mut worker, "thread.send", json!({ "thread": other, "message": "Over to you" }));
    assert_eq!(sent["ok"], true, "{sent}");

    let rows = read(&mut worker, "record.rows", json!({ "id": other })).unwrap_or_else(|refused| panic!("{refused}"));
    assert_eq!((&rows["collection"], &rows["collection_from"]), (&json!("threads"), &json!("id")), "{rows}");
    assert_eq!(ids(&rows), vec![other.clone()], "{rows}");
    let refused = read(&mut worker, "record.rows", json!({ "thread": other })).unwrap_err();
    let why = refused["error"].as_str().unwrap_or_default();
    assert!(why.contains(&format!("collection: \"threads\", id: \"{other}\"")) && why.contains("name the `collection`"), "{refused}");

    let filed = member.done("item.file", json!({ "project": project, "title": "Write it", "claim": { "thread": other, "lease": 3_600_000 } }));
    let item = filed["output"]["item"].as_str().expect("the item's id").to_owned();
    let conflict = command(&mut worker, "item.claim", json!({ "item": item }));
    assert_eq!(conflict["ok"], false, "{conflict}");
    let whole = &conflict["rejected"];
    assert_eq!(
        (&whole["why"], &whole["code"], &whole["item"], &whole["holder"], &whole["dispatched"], &whole["retry"]),
        (&json!("claim_conflict"), &json!("claim_conflict"), &json!(item), &json!(other), &json!("manual"), &json!(false)),
        "{conflict}"
    );
    assert!(["running", "idle", "parked"].contains(&whole["holder_state"].as_str().unwrap_or_default()), "{conflict}");
    assert!(conflict["error"].as_str().unwrap_or_default().contains("Do not retry"), "{conflict}");
    let again = command(&mut holder, "item.claim", json!({ "item": item }));
    assert_eq!(again["ok"], true, "the holder's own claim again: {again}");
}
