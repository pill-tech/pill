//! `#8011` OOS-1: a thread row a caller may see never names, by its id, a
//! thread the caller may not see. A discussion the owner's assistant or a
//! contact's conversation started in a project, and an open project's
//! thread under a sealed parent (a straddler), are read through
//! `record.rows(threads)` (brief, full, `fields` and by `id`) by an open
//! worker, a Home thread, the project's Hive and a sealed thread: none is
//! given the hidden thread's id in `parent`, `origin`, a queued message's
//! `by`, a peer question, a folder or anywhere else. An open project's
//! thread under the assistant reads as an unparented one. The member and
//! the owner's assistant still read each whole, and an open peer's parent
//! still shows.
//!
//! Run with `cargo test -p pill-hub --test walls thread_rows_redaction::`.

use crate::common;

use std::collections::HashSet;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const MAYA_PHONE: &str = "+15550111";

async fn apply(hub: &Hub, id: &str, actor: Actor, command: Command) -> Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

fn made(applied: &Applied) -> ThreadId {
    match &applied.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The owner's iMessage line with the assistant on it, and a place for
/// conversations to run at.
async fn assistant_line(hub: &Hub, owner: &MemberId) -> PlaceId {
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
    match apply(hub, "place", me, Command::PlaceAdd(place)).await.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

/// Maya wrote on the line and was approved: her conversation's thread.
async fn mayas_conversation(hub: &Hub, owner: &MemberId, place: &PlaceId) -> ThreadId {
    apply(hub, "maya-hi", Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", MAYA_PHONE), "hi it's Maya", 1))).await;
    let request = hub.record.read(|store| Ok(store.all::<AssistantRequest>()?.into_iter().find(|r| r.from.address == MAYA_PHONE).unwrap().id)).await.unwrap();
    let approve = ContactApprove {
        request,
        access: AccessChoice::preset(Tier::Trusted),
        runs_at: Some(RunsAt::Place(place.clone())),
        name: Some("Maya".into()),
        contact: None,
        confirm_preapproval: false,
        preapproval: None,
        messages: Vec::new(),
        change_access: false,
    };
    apply(hub, "maya-approve", Actor::Member { member: owner.clone() }, Command::AssistantContactApprove(approve)).await;
    hub.record
        .read(|store| {
            let contact = store.all::<Contact>()?.into_iter().find(|c| c.name == "Maya").unwrap().id;
            Ok(store.all::<Thread>()?.into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact)).unwrap().id)
        })
        .await
        .unwrap()
}

fn discussion(project: &str, title: &str, from: &ThreadId) -> Command {
    Command::DiscussionCreate(DiscussionCreate { project: ProjectId::parse(project).unwrap(), title: title.into(), first_message: format!("{title}, please"), mentions: Vec::new(), from_thread: Some(from.clone()) })
}

fn role_of(member: &mut Client, project: &str, kind: &str) -> String {
    let rows = member.get("rows", json!({ "kind": "role" }));
    rows.as_array()
        .unwrap()
        .iter()
        .map(|r| &r["row"])
        .find(|r| r["project_role"] == kind && r["scope"]["project"] == project)
        .and_then(|r| r["id"].as_str())
        .unwrap_or_else(|| panic!("no {kind} role in {rows}"))
        .to_owned()
}

fn thread_of(id: &str) -> ThreadId {
    ThreadId::parse(id).unwrap()
}

/// Every thread id anywhere in `text`.
fn thread_ids(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut rest = text;
    while let Some(at) = rest.find("thr_") {
        let candidate: String = rest[at..].chars().take(30).collect();
        if ThreadId::parse(&candidate).is_ok() {
            out.insert(candidate);
        }
        rest = &rest[at + 4..];
    }
    out
}

fn read(client: &mut Client, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "read", "name": "record.rows", "args": args }));
    assert_eq!(answer["ok"], true, "{args}: {answer}");
    answer["result"].clone()
}

/// Every row a read gives, page after page.
fn read_all(client: &mut Client, args: Value) -> Value {
    let mut rows = Vec::new();
    let mut args = args;
    loop {
        let page = read(client, args.clone());
        rows.extend(page["rows"].as_array().unwrap_or_else(|| panic!("no rows: {page}")).iter().cloned());
        match page["next_cursor"].as_str() {
            Some(cursor) => args["cursor"] = json!(cursor),
            None => return json!({ "rows": rows }),
        }
    }
}

fn ids(result: &Value) -> Vec<String> {
    result["rows"].as_array().unwrap_or_else(|| panic!("no rows: {result}")).iter().filter_map(|row| row["id"].as_str().map(str::to_owned)).collect()
}

fn row_of(result: &Value, id: &ThreadId) -> Value {
    result["rows"].as_array().unwrap().iter().find(|row| row["id"] == id.as_str()).cloned().unwrap_or_else(|| panic!("no {id} in {result}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_seen_threads_row_never_names_a_thread_its_reader_may_not_see() {
    let t0 = 1_900_000_000_000;
    let scratch = Scratch::new("thread-rows-redaction");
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
    let place = assistant_line(&hub, &owner).await;
    let mine = hub.record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread"))).await.unwrap();
    let maya = mayas_conversation(&hub, &owner, &place).await;

    // An open project, and a sealed one.
    let books = member.created("project.create", json!({ "name": "Books" }));
    let vault = member.created("project.create", json!({ "name": "Vault" }));
    let sealed = member.created("compartment.create", json!({ "name": "Sealed", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    // A thread the member starts in a project with no role is a discussion
    // with its Hive; the Hive starts the project's worker.
    let hive = thread_of(&member.created("thread.create", json!({ "title": "Books Hive", "project": books, "harness": "a-harness" })));
    let workhorse = role_of(&mut member, &books, "workhorse");
    let ledger = thread_of(&connect_thread(&hub, &hive, t0).created("thread.create", json!({ "title": "Ledger", "project": books, "role": workhorse, "harness": "a-harness" })));
    let home = thread_of(&member.created("thread.create", json!({ "title": "Home plans", "harness": "a-harness" })));
    let audit = thread_of(&member.created("thread.create", json!({ "title": "Audit", "project": vault, "harness": "a-harness" })));
    // An open peer's helper: its parent shows.
    let digs = thread_of(&member.created("thread.create", json!({ "title": "Digs", "project": books, "harness": "a-harness", "parent": { "thread": ledger, "as": "helper" } })));
    // An open project's thread under the sealed one: it straddles.
    let straddler = thread_of(&member.created("thread.create", json!({ "title": "Straddles", "project": books, "harness": "a-harness", "parent": { "thread": audit, "as": "helper" } })));
    // An open project's thread under the owner's assistant, working in a
    // folder of the assistant's own: open readers see it, never which
    // thread it is under nor that folder.
    let mine_folder = format!("~/.pill/node/threads/{mine}/wt");
    let errand = thread_of(&member.created("thread.create", json!({ "title": "Errand", "project": books, "harness": "a-harness", "parent": { "thread": mine, "as": "helper" }, "folder": mine_folder })));

    // Discussions the owner's assistant and Maya's conversation started:
    // the assistant's from its own turn, in the open project; the rest
    // opened by the member from each, the sealed project's too.
    apply(&hub, "mine-turn", Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: mine.clone(), person_waiting: false, move_up_only_if_queued: false })).await;
    let shipped = made(&apply(&hub, "shipped", Actor::Thread { thread: mine.clone() }, discussion(&books, "Ship the release", &mine)).await);
    let me = Actor::Member { member: owner.clone() };
    let asked = made(&apply(&hub, "asked", me.clone(), discussion(&books, "Maya's order", &maya)).await);
    let vaulted = made(&apply(&hub, "vaulted", me.clone(), discussion(&vault, "Seal the books", &mine)).await);
    let vault_asked = made(&apply(&hub, "vault-asked", me, discussion(&vault, "Maya's sealed order", &maya)).await);
    // The assistant starts no thread in a project, so none of its own
    // folders reaches a project's thread's `paths` (a discussion it opens
    // there takes none); a thread of its own outside any project holds them.
    let mut as_mine = connect_thread(&hub, &mine, t0);
    let spec = format!("~/.pill/node/threads/{mine}/attachments/spec.pdf");
    let refused = as_mine.cmd("thread.create", json!({ "title": "Into Books", "project": books, "harness": "a-harness", "paths": [spec] })).expect_err("the assistant starts no thread in a project");
    assert_eq!(refused["ok"], false, "{refused}");
    let fetch = thread_of(&as_mine.created("thread.create", json!({ "title": "Fetch", "harness": "a-harness", "paths": [spec, "~/work/books"] })));
    // One the member starts with paths of his own naming, each let read by
    // his word (`granted_paths`): one through the assistant's folder, one
    // through an open peer's, one through no thread's.
    let (through_mine, through_ledger) = (format!("/srv/shared/{mine}/brief.md"), format!("/srv/shared/{ledger}/notes.md"));
    let reading = thread_of(&member.created("thread.create", json!({ "title": "Reading", "project": books, "harness": "a-harness", "paths": [through_mine, through_ledger, "~/work/books"] })));
    // The assistant asks the open worker something: the question names it.
    let question = "Is the ledger closed for the quarter?";
    apply(&hub, "ask-ledger", Actor::Thread { thread: mine.clone() }, Command::ThreadAskPeer(ThreadAskPeer { thread: ledger.clone(), text: question.into(), blocking: false, wait: None })).await;

    // The premise: each names the thread it came from, as the member reads it.
    let all = member.get("read", json!({ "name": "record.rows", "args": { "collection": "threads", "limit": 1000, "view": "full" } }));
    for (thread, from) in [(&shipped, &mine), (&asked, &maya), (&vaulted, &mine), (&vault_asked, &maya)] {
        assert_eq!(row_of(&all, thread)["origin"], json!({ "kind": "thread", "thread": from }), "the member reads {thread}'s origin whole");
    }
    assert_eq!(row_of(&all, &straddler)["parent"]["thread"], audit.as_str(), "the member reads the straddler's sealed parent");
    assert_eq!(row_of(&all, &digs)["parent"]["thread"], ledger.as_str());
    assert_eq!(row_of(&all, &errand)["parent"], json!({ "thread": mine, "as": "helper" }));
    assert_eq!(row_of(&all, &errand)["folder"], mine_folder.as_str());
    assert_eq!(row_of(&all, &fetch)["paths"][0], spec.as_str(), "the premise: the assistant's own thread holds its folder");
    assert_eq!(row_of(&all, &fetch)["granted_paths"], json!([spec]), "the premise: only the assistant's own folder was its to give");
    assert_eq!(row_of(&all, &reading)["granted_paths"], json!([through_mine, through_ledger, "~/work/books"]), "the premise: all the member named he gave");
    let asked_of = row_of(&all, &ledger);
    assert_eq!(asked_of["peer_questions"][0]["from"], mine.as_str(), "the premise: {asked_of}");
    assert_eq!(asked_of["peer_questions"][0]["text"], question);
    let queued_by = row_of(&all, &shipped)["queued"].to_string();
    assert!(queued_by.contains(mine.as_str()), "the premise: the assistant's first message waits on its discussion: {queued_by}");

    // Each reader, what it must be given, and what it must never be named.
    let open_hidden = vec![mine.clone(), maya.clone(), audit.clone(), vaulted.clone(), vault_asked.clone()];
    let open_given = vec![shipped.clone(), asked.clone(), digs.clone(), errand.clone(), ledger.clone(), fetch.clone(), reading.clone()];
    let readers: Vec<(&str, ThreadId, Vec<ThreadId>, Vec<ThreadId>)> = vec![
        ("an open worker", ledger.clone(), open_given.clone(), open_hidden.clone()),
        ("a Home thread", home.clone(), open_given.clone(), open_hidden.clone()),
        ("the open Hive", hive.clone(), open_given.clone(), open_hidden.clone()),
        ("a sealed thread", audit.clone(), vec![vaulted.clone(), vault_asked.clone()], vec![mine.clone(), maya.clone(), ledger.clone(), home.clone(), hive.clone(), shipped.clone(), asked.clone(), straddler.clone(), errand.clone(), reading.clone()]),
        ("the straddler", straddler.clone(), vec![straddler.clone()], vec![mine.clone(), maya.clone(), audit.clone()]),
    ];
    for (who, reader, given, hidden) in &readers {
        let mut client = connect_thread(&hub, reader, t0);
        let full = read_all(&mut client, json!({ "collection": "threads", "limit": 1000, "view": "full" }));
        let seen: HashSet<String> = ids(&full).into_iter().collect();
        for thread in given {
            assert!(seen.contains(thread.as_str()), "{who} is given {thread}: {seen:?}");
        }
        for thread in hidden {
            assert!(!seen.contains(thread.as_str()), "the premise: {who} may not see {thread}");
        }
        let mut answers = vec![
            ("full", full.clone()),
            ("brief", read_all(&mut client, json!({ "collection": "threads", "limit": 1000, "view": "brief" }))),
            ("fields", read_all(&mut client, json!({ "collection": "threads", "limit": 1000, "view": "full", "fields": ["id", "parent", "origin", "queued", "turn_by", "cut_for", "waits_on_helpers", "peer_questions", "waiting_on", "folder", "paths", "granted_paths", "node_paths"] }))),
            ("brief fields", read_all(&mut client, json!({ "collection": "threads", "limit": 1000, "view": "brief", "fields": ["id", "parent"] }))),
        ];
        for thread in given {
            answers.push(("by id", read(&mut client, json!({ "collection": "threads", "id": thread }))));
            answers.push(("by id, full", read(&mut client, json!({ "collection": "threads", "id": thread, "view": "full" }))));
            answers.push(("by id, brief", read(&mut client, json!({ "collection": "threads", "id": thread, "view": "brief" }))));
        }
        for (how, answer) in &answers {
            let text = answer.to_string();
            for thread in hidden {
                assert!(!text.contains(thread.as_str()), "{who} was named {thread} it may not see ({how}): {text}");
            }
            let named = thread_ids(&text);
            let past: Vec<&String> = named.iter().filter(|id| !seen.contains(*id)).collect();
            assert!(past.is_empty(), "{who} was named threads it may not see ({how}): {past:?} in {text}");
        }
        // What the discussions still say: started by a thread, never which.
        for thread in given.iter().filter(|t| [&shipped, &asked, &vaulted, &vault_asked].contains(t)) {
            assert_eq!(row_of(&full, thread)["origin"], json!({ "kind": "thread" }), "{who} reads {thread}'s origin");
        }
        if given.contains(&digs) {
            assert_eq!(row_of(&full, &digs)["parent"], json!({ "thread": ledger, "as": "helper" }), "{who} reads an open peer's parent");
            let brief = read(&mut client, json!({ "collection": "threads", "id": digs, "view": "brief" }));
            assert_eq!(row_of(&brief, &digs)["parent"], ledger.as_str(), "{who}'s brief row names an open peer's parent");
        }
        if given.contains(&errand) {
            // A thread under the assistant reads as an unparented one: no
            // parent, nor the assistant's folder, brief or whole.
            let row = row_of(&full, &errand);
            assert!(row.get("parent").is_none() && row.get("folder").is_none(), "{who} reads the errand: {row}");
            let brief = read_all(&mut client, json!({ "collection": "threads", "limit": 1000, "view": "brief" }));
            let keys = |row: Value| -> Vec<String> { row.as_object().unwrap().keys().filter(|k| *k != "updated_at").cloned().collect() };
            let (masked, plain) = (row_of(&brief, &errand), row_of(&brief, &ledger));
            assert!(masked.get("parent").is_none(), "{who}'s brief row of the errand names no parent: {masked}");
            assert_eq!(keys(masked), keys(plain), "{who} reads the errand's brief row as the unparented ledger's");
            let by_id = read(&mut client, json!({ "collection": "threads", "id": errand, "fields": ["id", "parent", "folder"] }));
            assert_eq!(row_of(&by_id, &errand), json!({ "id": errand }), "{who}: {by_id}");
            // The assistant's question to the ledger goes, words and all;
            // its queued copy says a thread sent it, never which.
            let row = row_of(&full, &ledger);
            assert!(row.get("peer_questions").is_none(), "{who} reads the ledger: {row}");
            let queued = row["queued"].as_array().unwrap_or_else(|| panic!("the question waits in the ledger's queue: {row}"));
            assert!(queued.iter().any(|message| message["by"] == json!({ "kind": "thread" })), "{who}: {row}");
            // The assistant's own thread outside projects: its folder goes
            // from `paths`, the rest stays.
            assert_eq!(row_of(&full, &fetch)["paths"], json!(["~/work/books"]), "{who}");
            let by_id = read(&mut client, json!({ "collection": "threads", "id": fetch, "fields": ["id", "paths"] }));
            assert_eq!(row_of(&by_id, &fetch)["paths"], json!(["~/work/books"]), "{who}: {by_id}");
            // So with those the member let it read (`granted_paths`), whole
            // or asked for by name: only the one through the assistant's
            // folder goes, and a list of nothing else goes whole.
            let named = json!({ "collection": "threads", "limit": 1000, "view": "full", "fields": ["id", "granted_paths"] });
            for (how, rows) in [("full", full.clone()), ("fields", read_all(&mut client, named))] {
                assert_eq!(row_of(&rows, &reading)["granted_paths"], json!([through_ledger, "~/work/books"]), "{who} ({how})");
                let row = row_of(&rows, &fetch);
                assert!(row.get("granted_paths").is_none(), "{who} is told no empty list ({how}): {row}");
            }
            let by_id = read(&mut client, json!({ "collection": "threads", "id": fetch, "fields": ["id", "granted_paths"] }));
            assert_eq!(row_of(&by_id, &fetch), json!({ "id": fetch }), "{who}: {by_id}");
        }
        if reader == &straddler {
            for view in ["full", "brief"] {
                let own = read(&mut client, json!({ "collection": "threads", "id": straddler, "view": view }));
                assert!(row_of(&own, &straddler).get("parent").is_none(), "the straddler is not told its sealed parent ({view}): {own}");
            }
        }
        if reader == &straddler {
            let own = read(&mut client, json!({ "collection": "threads", "id": straddler, "view": "full" }));
            assert!(row_of(&own, &straddler).get("parent").is_none(), "the straddler is not told its sealed parent: {own}");
        }
    }

    // The owner's assistant reads each whole: Maya's conversation, and
    // its own, by id.
    let mut assistant = connect_thread(&hub, &mine, t0);
    let full = read_all(&mut assistant, json!({ "collection": "threads", "limit": 1000, "view": "full" }));
    assert_eq!(row_of(&full, &shipped)["origin"], json!({ "kind": "thread", "thread": mine }), "{full}");
    assert_eq!(row_of(&full, &asked)["origin"], json!({ "kind": "thread", "thread": maya }), "{full}");
    let brief = read(&mut assistant, json!({ "collection": "threads", "id": digs, "view": "brief" }));
    assert_eq!(row_of(&brief, &digs)["parent"], ledger.as_str(), "{brief}");
    assert_eq!(row_of(&full, &errand)["parent"], json!({ "thread": mine, "as": "helper" }), "{full}");
    assert_eq!(row_of(&full, &errand)["folder"], mine_folder.as_str(), "{full}");
    assert_eq!(row_of(&full, &ledger)["peer_questions"][0]["from"], mine.as_str(), "{full}");
    let own = read(&mut assistant, json!({ "collection": "threads", "id": fetch, "fields": ["id", "paths"] }));
    assert_eq!(row_of(&own, &fetch)["paths"][0], spec.as_str(), "{own}");
    assert_eq!(row_of(&full, &fetch)["granted_paths"], json!([spec]), "{full}");
    assert_eq!(row_of(&full, &reading)["granted_paths"], json!([through_mine, through_ledger, "~/work/books"]), "{full}");
    // And the member, every row as it is, brief too.
    let brief = member.get("read", json!({ "name": "record.rows", "args": { "collection": "threads", "id": straddler, "view": "brief" } }));
    assert_eq!(row_of(&brief, &straddler)["parent"], audit.as_str(), "{brief}");
    hub.stop().await;
}
