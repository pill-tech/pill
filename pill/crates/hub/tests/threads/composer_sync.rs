//! The composer's prompt snippets (C12) and the member's drafts not sent
//! (C13), through a running hub.
//!
//! - A hub that does not offer `synced_snippets` (one told to leave them
//!   out) tells no thread of them: neither tool is listed nor found,
//!   `record_rows` names no `snippets`, and a call of either tool, by name
//!   or through `tool_run`, over the node or the socket, is refused, as is
//!   reading them. The member's own commands and reads work all the same.
//! - One that does, as every other, offers a thread both, within its
//!   compartment.
//! - A member's draft goes to each of his screens and no further: no tool,
//!   no read and no command of a thread's reaches one; sent from the
//!   composer of one screen, it is gone from the other, and any other
//!   message leaves it.
//! - Nor does the hub's socket give one, or say that one was kept or let go,
//!   to anyone but its own member, whatever is asked of it.
//!
//! Run with `cargo test -p pill-hub --test threads composer_sync::`.

use std::sync::Arc;

use crate::common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, ToolCallFrame, ToolSpec};
use pill_proto::{ComposerDraftRow, IdGen, Member, MemberId, MemberRole, NodeId, Revision, RowKind, SyncCollection, ThreadId};
use pill_record::RecordStore as _;
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const NOT_OFFERED: &str = "does not offer prompt snippets";

struct World {
    _scratch: Scratch,
    hub: Hub,
    owner: String,
    client: Client,
    node: StandIn,
    calls: usize,
}

impl World {
    /// A hub told `features` (`PILL_HUB_FEATURES`), its member and one node.
    async fn start(name: &str, features: Option<&str>) -> World {
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(T0));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        config.features_override = features.map(str::to_owned);
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock).await.unwrap();
        let node_id: NodeId = IdGen::new().id(1);
        let key = "the-key-this-node-was-given";
        let mut client = screen(&hub, &owner);
        client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
        client.harness("a-harness");
        let (node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
        World { _scratch: scratch, hub, owner, client, node, calls: 0 }
    }

    /// The member sends a thread a message; its turn runs, so it may call.
    async fn turn(&mut self, thread: &str) {
        let id = thread_id(thread);
        self.client.done("thread.send", json!({ "thread": thread, "text": "Go on" }));
        let turn: StartTurn = self
            .node
            .until("its turn", |frame| match frame {
                HubFrame::StartTurn(turn) if turn.thread == id => Some(turn.clone()),
                _ => None,
            })
            .await;
        self.node.applied(&turn.id).await;
        self.node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
        self.node.until("the start, acknowledged", |frame| acked(frame, &id, 1)).await;
    }

    async fn call(&mut self, thread: &str, tool: &str, arguments: Value) -> Result<Value, String> {
        self.calls += 1;
        let call = format!("c{}", self.calls);
        self.node.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.clone(), thread: thread_id(thread), tool: tool.into(), arguments, at: now_ms() })).await;
        let result = self
            .node
            .until("the tool's result", |frame| match frame {
                HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
                _ => None,
            })
            .await;
        match result.error {
            None => Ok(serde_json::from_str(&result.content).unwrap_or(Value::String(result.content))),
            Some(why) => Err(why),
        }
    }

    /// The tools a thread is listed.
    async fn held(&self, thread: &str) -> Vec<ToolSpec> {
        let id: ThreadId = thread_id(thread);
        self.hub.tools.list_for(&id).await.1
    }

    /// The drafts the record holds.
    async fn drafts(&self) -> Vec<ComposerDraftRow> {
        self.hub.record.read(|store| store.all::<ComposerDraftRow>()).await.unwrap()
    }
}

/// One of the member's screens.
fn screen(hub: &Hub, owner: &str) -> Client {
    Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }))
}

fn read_snippets(client: &mut Client) -> Value {
    client.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "snippets" } }))
}

fn titles(rows: &Value) -> Vec<String> {
    let mut titles: Vec<String> = rows["rows"].as_array().unwrap_or_else(|| panic!("{rows}")).iter().map(|row| row["title"].as_str().unwrap().to_owned()).collect();
    titles.sort();
    titles
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_that_does_not_offer_snippets_tells_no_thread_of_them() {
    let mut w = World::start("composer-dark", Some("-synced_snippets,-synced_drafts")).await;
    assert!(!w.hub.way.offers_feature("synced_snippets") && !w.hub.way.offers_feature("synced_drafts"), "told to leave both out");
    let (project, _) = w.client.project_with("Spring launch", json!({ "harness": "a-harness" }));
    let thread = w.client.created("thread.create", json!({ "title": "Print run", "project": project }));

    // The member's own work all the same.
    let id = w.client.created("snippet.save", json!({ "project": project, "title": "Weekly", "slug": "weekly", "body": "Report" }));
    let read = read_snippets(&mut w.client);
    assert_eq!(titles(&read["result"]), ["Weekly"], "{read}");

    for tool in w.held(&thread).await {
        assert!(!tool.name.starts_with("snippet"), "{}", tool.name);
        assert!(tool.name != "record_rows" || !tool.input.to_string().contains("\"snippets\""), "{}", tool.input);
    }
    w.turn(&thread).await;
    let found = w.call(&thread, "tool_find", json!({ "query": "save a prompt snippet" })).await.unwrap();
    assert!(!found.to_string().contains("snippet_"), "{found}");
    let save = json!({ "title": "Mine", "body": "x" });
    for (tool, args) in [
        ("snippet_save", save.clone()),
        ("snippet_remove", json!({ "id": id })),
        ("record_rows", json!({ "collection": "snippets" })),
        // Its collection told by the id alone.
        ("record_rows", json!({ "id": id })),
    ] {
        for (called, args) in [(tool, args.clone()), ("tool_run", json!({ "name": tool, "args": args }))] {
            let refused = w.call(&thread, called, args).await.unwrap_err();
            assert!(refused.contains(NOT_OFFERED), "{called} {tool}: {refused}");
        }
    }
    // Nor over the socket, where a thread's own token speaks.
    let mut socket = connect_thread(&w.hub, &thread_id(&thread), T0);
    for (command, args) in [("snippet.save", save), ("snippet.remove", json!({ "id": id }))] {
        let refused = socket.cmd(command, args).unwrap_err();
        assert!(refused.to_string().contains(NOT_OFFERED), "{command}: {refused}");
    }
    let refused = read_snippets(&mut socket);
    assert!(refused["ok"] == false && refused.to_string().contains(NOT_OFFERED), "{refused}");
    let read = read_snippets(&mut w.client);
    assert_eq!(titles(&read["result"]), ["Weekly"], "nothing a thread sent was kept");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_that_offers_snippets_gives_a_thread_its_compartments_alone() {
    let mut w = World::start("composer-offered", Some("synced_snippets")).await;
    let (launch, _) = w.client.project_with("Spring launch", json!({ "harness": "a-harness" }));
    let (autumn, _) = w.client.project_with("Autumn launch", json!({ "harness": "a-harness" }));
    let (vault, _) = w.client.project_with("Vault", json!({ "harness": "a-harness" }));
    let sealed = w.client.created("compartment.create", json!({ "name": "Clients", "sealed": true }));
    w.client.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let mut ids = Vec::new();
    for (project, title) in [(None, "Home's"), (Some(&launch), "Launch's"), (Some(&autumn), "Autumn's"), (Some(&vault), "Vault's")] {
        ids.push(w.client.created("snippet.save", json!({ "project": project, "title": title, "slug": "one", "body": "Said" })));
    }
    let thread = w.client.created("thread.create", json!({ "title": "Print run", "project": launch }));
    let audit = w.client.created("thread.create", json!({ "title": "Vault audit", "project": vault }));
    let home = w.client.created("thread.create", json!({ "title": "At home", "harness": "a-harness" }));

    // Never in the list a thread opens with: found with `tool_find`, below.
    assert!(w.held(&thread).await.iter().all(|tool| !tool.name.starts_with("snippet")));
    // Read by each within its place.
    for (reader, sees) in [(&thread, vec!["Launch's"]), (&audit, vec!["Vault's"]), (&home, vec!["Autumn's", "Home's", "Launch's"])] {
        let read = read_snippets(&mut connect_thread(&w.hub, &thread_id(reader), T0));
        assert_eq!(titles(&read["result"]), sees, "{read}");
    }

    // Found by what it is for, saved and removed through `tool_run`.
    w.turn(&thread).await;
    let found = w.call(&thread, "tool_find", json!({ "query": "slash prompt template" })).await.unwrap();
    assert!(found.to_string().contains("snippet_save"), "{found}");
    let made = w.call(&thread, "tool_run", json!({ "name": "snippet_save", "args": { "title": "Press note", "slug": "press", "body": "For the press: {{cursor}}" } })).await.expect("its project's");
    assert!(made.to_string().contains("snp_"), "{made}");
    let read = w.call(&thread, "record_rows", json!({ "collection": "snippets", "view": "full" })).await.unwrap();
    assert_eq!(titles(&read), ["Launch's", "Press note"], "{read}");
    assert!(read["rows"].as_array().unwrap().iter().all(|row| row["project"] == launch.as_str()));
    for (n, id) in ids.iter().enumerate() {
        let one = w.call(&thread, "record_rows", json!({ "id": id })).await.unwrap();
        assert_eq!(one["rows"].as_array().unwrap().len(), usize::from(n == 1), "{one}");
        if n != 1 {
            assert!(w.call(&thread, "snippet_remove", json!({ "id": id })).await.is_err(), "{id}");
        }
    }
    assert!(w.call(&thread, "snippet_save", json!({ "project": autumn, "title": "T", "body": "x" })).await.is_err());
    w.call(&thread, "snippet_remove", json!({ "id": ids[1] })).await.expect("its own project's");
    let read = read_snippets(&mut w.client);
    assert_eq!(titles(&read["result"]), ["Autumn's", "Home's", "Press note", "Vault's"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_draft_is_on_each_of_the_members_screens_and_no_threads() {
    let mut w = World::start("composer-drafts", Some("synced_snippets,synced_drafts")).await;
    let thread = w.client.created("thread.create", json!({ "title": "Print run", "harness": "a-harness" }));
    let mut phone = screen(&w.hub, &w.owner);
    let draft = |words: &str, at: i64, from: &str| json!({ "target": thread, "words": words, "client_updated_at": at, "origin_device": from });
    phone.done("composer_draft.put", draft("Half a tho", 10, "phone"));
    phone.done("composer_draft.put", draft("Half a thought from the phone", 11, "phone"));
    // The laptop, behind, does not put its older words over the phone's.
    let stale = w.client.done("composer_draft.put", draft("Older", 5, "laptop"));
    assert_eq!((stale["output"]["kind"].as_str(), stale["output"]["reason"].as_str()), (Some("skipped"), Some("stale")), "{stale}");
    let kept = w.drafts().await;
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].member.as_str(), kept[0].words.as_str(), kept[0].origin_device.as_deref()), (w.owner.as_str(), "Half a thought from the phone", Some("phone")));
    // It is in the feed every screen reads.
    let fed = w.hub.record.read(|store| store.changes_since(SyncCollection::Open, Revision::ZERO)).await.unwrap();
    assert_eq!(fed.iter().filter(|change| change.row_ref().kind == RowKind::ComposerDraft).count(), 1);

    // No thread is offered it, reads it, or writes, clears or moves it.
    for tool in w.held(&thread).await {
        assert!(!tool.name.contains("composer_draft") && !tool.input.to_string().contains("composer_draft"), "{}", tool.name);
    }
    let mut socket = connect_thread(&w.hub, &thread_id(&thread), T0);
    for (command, args) in [("composer_draft.put", draft("Forged", 99, "agent")), ("composer_draft.clear", json!({ "target": thread })), ("composer_draft.transfer", json!({ "from": thread, "to": "new:home", "client_updated_at": 99 }))] {
        socket.cmd(command, args).expect_err(command);
    }
    for collection in ["composer_drafts", "composer_draft", "drafts"] {
        let refused = socket.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": collection } }));
        assert_eq!(refused["ok"], false, "{refused}");
    }
    assert_eq!(w.drafts().await[0].words, "Half a thought from the phone");

    // A message from no composer (a button's words) leaves it, and so does
    // a thread's, which is not shown it may name one and is not heard.
    w.turn(&thread).await;
    assert_eq!(w.drafts().await.len(), 1);
    let named = json!({ "target": thread, "client_updated_at": now_ms() });
    for tool in ["thread_send", "thread_send_attached", "thread_steer"] {
        let found = w.call(&thread, "tool_find", json!({ "query": tool })).await.unwrap().to_string();
        assert!(!found.contains("client_updated_at"), "{tool}: {found}");
    }
    let other = w.client.created("thread.create", json!({ "title": "Another", "harness": "a-harness" }));
    w.call(&thread, "tool_run", json!({ "name": "thread_send", "args": { "thread": other, "text": "Forged", "draft": named } })).await.ok();
    socket.cmd("thread.send", json!({ "thread": other, "text": "Forged", "draft": named })).ok();
    assert_eq!(w.drafts().await.len(), 1);

    // Sent from the laptop's composer: gone from the phone.
    let sent = w.client.done("thread.send", json!({ "thread": thread, "text": "Half a thought from the phone", "draft": { "target": thread, "client_updated_at": 12 } }));
    assert!(sent.to_string().contains("composer_draft.cleared"), "{sent}");
    assert!(w.drafts().await.is_empty());
    let late = phone.done("composer_draft.put", draft("Half a thought from the phone", 11, "phone"));
    assert_eq!(late["output"]["reason"].as_str(), Some("cleared"), "{late}");
    for tool in ["composer_draft_put", "composer_draft_clear"] {
        assert!(w.call(&thread, "tool_run", json!({ "name": tool, "args": { "target": thread, "client_updated_at": 1 } })).await.is_err(), "{tool}");
    }
}

/// Every page of one of the socket's lists, `limit` at a time: what each
/// answer said, whole (its cursors too), and what was listed.
fn pages(client: &mut Client, verb: &str, limit: usize) -> (String, Vec<Value>) {
    let mut request = json!({ "do": verb, "limit": limit });
    if verb == "rows" {
        request["kind"] = json!("composer_draft");
    }
    let (mut said, mut listed) = (String::new(), Vec::new());
    for _ in 0..5_000 {
        let page = client.ask(request.clone());
        assert_eq!(page["ok"], true, "{verb}: {page}");
        said.push_str(&page.to_string());
        let (list, more) = match verb {
            "changes" => (&page["result"]["changes"], &page["result"]["has_more"]),
            _ => (&page["result"], &page["has_more"]),
        };
        listed.extend(list.as_array().unwrap().iter().cloned());
        if *more == false {
            return (said, listed);
        }
        let was = request.clone();
        match verb {
            "rows" => request["after"] = page["next_after"].clone(),
            "changes" => request["rev"] = page["result"]["rev"].clone(),
            _ => (request["rev"], request["after_seq"]) = (page["next_rev"].clone(), page["next_seq"].clone()),
        }
        assert!(request != was && !request.to_string().contains("null"), "{verb}: the next page is no further: {page}");
    }
    panic!("{verb}: never done");
}

/// The drafts named in a list of rows, changes or events, by their keys,
/// each once.
fn drafts_named(listed: &[Value]) -> Vec<String> {
    let mut keys: Vec<String> = listed
        .iter()
        .filter_map(|one| {
            // An event's or a removed row's reference, a row, or a change
            // that puts one.
            [&one["row"], one].into_iter().find(|at| at["kind"] == "composer_draft").map(|at| at["id"].as_str().or(at["row"]["id"].as_str()).unwrap_or_else(|| panic!("{one}")).to_owned())
        })
        .collect();
    keys.sort();
    keys.dedup();
    keys
}

/// Nobody but its member is given a draft by the socket, nor told that one
/// was kept or let go: another member, an outside caller; not by a row, a
/// list, whether a list goes on, a change, an event, the live feed, a
/// refused `expect`, nor the events of a command that let it go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_socket_gives_a_draft_to_its_own_member_alone() {
    let scratch = Scratch::new("composer-socket");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.features_override = Some("synced_drafts".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    // A second member, written before the hub opens the record (no command
    // makes one).
    let ben_id: MemberId = IdGen::new().id(2);
    let row = Member { id: ben_id.clone(), name: "Ben".into(), role: MemberRole::Member, revoked: false, whats_new_seen: None, ui_prefs: None, notification_prefs: None, in_app_read_at: None, rev: Revision(1), created_rev: Revision(1) };
    rusqlite::Connection::open(config.record_path())
        .unwrap()
        .execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![ben_id.as_str(), serde_json::to_string(&row).unwrap()])
        .unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    let outsider = || Client::connect(&hub.config.socket, json!({ "kind": "outside", "name": "a script", "key": hub.keys.local_key() }));

    // Each has one draft kept and one let go.
    let (owner, ben_id) = (owner.as_str(), ben_id.as_str());
    let (mut ann, mut ben, mut outside) = (screen(&hub, owner), screen(&hub, ben_id), outsider());
    ann.harness("a-harness");
    let thread = ann.created("thread.create", json!({ "title": "Print run", "harness": "a-harness" }));
    // Followed from the start by each, before any draft: told live.
    let mut following = [(owner, screen(&hub, owner)), (ben_id, screen(&hub, ben_id)), ("", outsider())].map(|(who, mut client)| {
        let first = client.ask(json!({ "do": "follow", "events": true, "limit": 5_000 }));
        assert_eq!((&first["ok"], &first["has_more"]), (&json!(true), &json!(false)), "{first}");
        (who, client)
    });
    for (client, words) in [(&mut ann, "quokka-ann"), (&mut ben, "quokka-ben")] {
        for target in [thread.as_str(), "new:home"] {
            client.done("composer_draft.put", json!({ "target": target, "words": words, "client_updated_at": 10 }));
        }
        client.done("composer_draft.clear", json!({ "target": "new:home" }));
    }
    let keys = |who: &str| -> Vec<String> {
        let mut keys = vec![format!("{who}:{thread}"), format!("{who}:new:home")];
        keys.sort();
        keys
    };
    // What an answer may never hold for this caller: any draft's words or
    // key but the caller's own.
    let holds_no_others = |who: &str, how: &str, said: &str| {
        for (other, words) in [(owner, "quokka-ann"), (ben_id, "quokka-ben")] {
            assert!(other == who || !(said.contains(words) || said.contains(&format!("{other}:"))), "{how}: {who:?} is told of {other}'s: {said}");
        }
        assert!(!who.is_empty() || !said.contains("composer_draft"), "{how}: {said}");
    };

    for (who, client) in [(owner, &mut ann), (ben_id, &mut ben), ("", &mut outside)] {
        // By its key: another's as one that is not there.
        for whose in [owner, ben_id] {
            let found = client.ask(json!({ "do": "row", "kind": "composer_draft", "id": format!("{whose}:{thread}") }));
            assert_eq!((&found["ok"], found["result"].is_null()), (&json!(true), whose != who), "{who:?} of {whose}'s: {found}");
        }
        for limit in [1, 2, 5_000] {
            for verb in ["rows", "changes", "events"] {
                let how = format!("{verb} by {limit}");
                let (said, listed) = pages(client, verb, limit);
                holds_no_others(who, &how, &said);
                let own = match (who, verb) {
                    ("", _) => vec![],
                    (_, "rows") => vec![format!("{who}:{thread}")],
                    _ => keys(who),
                };
                assert_eq!(drafts_named(&listed), own, "{how}: {who:?}");
                assert!(verb == "rows" || listed.iter().any(|one| one.to_string().contains(&thread)), "{how}: the rest is everyone's");
            }
        }
        // Asked for from another's place in the list.
        for after in [format!("{owner}:"), format!("{ben_id}:"), "mem_".into(), "zzz".into()] {
            let page = client.ask(json!({ "do": "rows", "kind": "composer_draft", "after": after, "limit": 1 }));
            holds_no_others(who, "rows after a key", &page.to_string());
        }
    }

    // A page of a member's drafts says more follow only where more of their
    // own do: each has one now, and the other's, kept after it for the first
    // of them, is not told of by an empty page to come.
    let page = |client: &mut Client, after: Option<&str>| {
        let page = client.ask(json!({ "do": "rows", "kind": "composer_draft", "after": after, "limit": 1 }));
        assert_eq!(page["ok"], true, "{page}");
        (drafts_named(page["result"].as_array().unwrap()), page["has_more"].clone(), page.get("next_after").cloned())
    };
    let (first, first_client) = if owner < ben_id { (owner, &mut ann) } else { (ben_id, &mut ben) };
    let last = if first == owner { ben_id } else { owner };
    assert_eq!(page(first_client, None), (vec![format!("{first}:{thread}")], json!(false), None), "before {last}'s");
    // Nor does one that asks from the other's place in the list learn of it.
    assert_eq!(page(first_client, Some(&format!("{last}:"))), (vec![], json!(false), None));
    // Two of their own: a page each, and no empty one after.
    first_client.done("composer_draft.put", json!({ "target": "new:home", "words": "Another", "client_updated_at": 20 }));
    let home = format!("{first}:new:home");
    assert_eq!(page(first_client, None), (vec![home.clone()], json!(true), Some(json!(home))));
    assert_eq!(page(first_client, Some(&home)), (vec![format!("{first}:{thread}")], json!(false), None));
    first_client.done("composer_draft.clear", json!({ "target": "new:home" }));
    let last_client = if last == owner { &mut ann } else { &mut ben };
    assert_eq!(page(last_client, None), (vec![format!("{last}:{thread}")], json!(false), None), "after {first}'s");
    assert_eq!(page(&mut outside, None), (vec![], json!(false), None));

    // A failed `expect` answers with the rows it names: never another's,
    // there or not.
    let rename = |who: &str, target: &str| json!({ "do": "command", "name": "thread.rename", "args": { "thread": thread, "title": "Renamed" }, "expect": [{ "row": { "kind": "composer_draft", "id": format!("{who}:{target}") }, "rev": 1 }] });
    let refused = ann.ask(rename(ben_id, &thread));
    assert_eq!(refused["rejected"]["why"], "not_allowed", "{refused}");
    holds_no_others(owner, "expect", &refused.to_string());
    assert_eq!(refused, ann.ask(rename(ben_id, "new:none")), "the same for one never kept");
    let own = ann.ask(rename(owner, &thread));
    assert!(own["ok"] == false && own.to_string().contains("quokka-ann"), "{own}");

    // Removed by one, the thread takes the other's draft with it: whoever
    // removed it is not told, and whose draft it was is, though the event is
    // by the one who removed it.
    let removed = ann.done("thread.remove", json!({ "thread": thread })).to_string();
    holds_no_others(owner, "thread.remove", &removed);
    assert!(removed.contains(&format!("{owner}:{thread}")), "{removed}");
    let (_, told) = pages(&mut ben, "events", 5_000);
    let gone = told.iter().find(|event| event["kind"] == "composer_draft.cleared" && event["detail"]["why"] == "thread_removed").expect("told of its own");
    assert_eq!((&gone["row"]["id"], &gone["actor"]["member"]), (&json!(format!("{ben_id}:{thread}")), &json!(owner)));

    // The live feed, up to a project made last: a line asked for reads the
    // next one, whatever it says.
    let last = ann.created("project.create", json!({ "name": "Told last" }));
    for (who, client) in &mut following {
        let who = *who;
        let (mut changes, mut events) = (Vec::new(), Vec::new());
        loop {
            let line = client.ask(json!({}));
            assert_eq!(line["ok"], true, "{line}");
            holds_no_others(who, "follow", &line.to_string());
            changes.extend(line["changes"].as_array().unwrap().iter().cloned());
            events.extend(line["events"].as_array().unwrap().iter().cloned());
            if line.to_string().contains(&last) {
                break;
            }
        }
        let own = if who.is_empty() { vec![] } else { keys(who) };
        assert_eq!((drafts_named(&changes), drafts_named(&events)), (own.clone(), own), "follow: {who:?}");
    }
}
