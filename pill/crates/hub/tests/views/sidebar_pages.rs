//! Sidebar Pages end to end on a real hub (S1): a project's worker reads
//! the guide, is refused a page that breaks a lint rule (told the line and
//! the fix), publishes one that passes, and reads its `index.html` back by
//! its hash; the record never holds the bytes. A dataset is kept by the
//! hub and read by the member's app alone. The member's page calls Pill
//! through its bridge as him (a read and a command), each command noted
//! with where it came from, never one that mints a credential, never as a
//! thread. A sealed project's page reads as a missing one, and a chosen id
//! is refused to a thread.
//!
//! Run with `cargo test -p pill-hub --test views sidebar_pages::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

struct Started {
    _scratch: Scratch,
    hub: Hub,
    member: Client,
    owner: MemberId,
}

async fn start(name: &str, t0: i64) -> Started {
    start_with(name, t0, None).await
}

/// A hub told which product features to offer (`PILL_HUB_FEATURES`).
async fn start_with(name: &str, t0: i64, features: Option<&str>) -> Started {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.features_override = features.map(str::to_owned);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    Started { _scratch: scratch, hub, member, owner }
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

fn thread_in(project: &ProjectId, title: &str) -> ThreadCreate {
    serde_json::from_value(json!({ "project": project, "title": title })).unwrap()
}

/// A thread's own socket, as its tools reach the hub.
fn as_thread(hub: &Hub, thread: &ThreadId, t0: i64) -> Client {
    let token = hub.tokens.for_thread(thread, t0).unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "thread", "token": token }));
    wait("the thread's token to be good", Duration::from_secs(10), || (client.ask(json!({ "do": "read", "name": "hub.status", "args": {} }))["ok"] == true).then_some(()));
    client
}

fn read(client: &mut Client, name: &str, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    assert_eq!(answer["ok"], true, "{name}: {answer}");
    answer["result"].clone()
}

fn read_refused(client: &mut Client, name: &str, args: Value) -> String {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    assert_eq!(answer["ok"], false, "{name} was not refused: {answer}");
    answer.to_string()
}

fn command(client: &mut Client, name: &str, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "command", "name": name, "args": args }));
    assert_eq!(answer["ok"], true, "{name}: {answer}");
    answer
}

fn command_refused(client: &mut Client, name: &str, args: Value) -> String {
    let answer = client.ask(json!({ "do": "command", "name": name, "args": args }));
    assert_eq!(answer["ok"], false, "{name} was not refused: {answer}");
    answer.to_string()
}

/// The first id of a prefix an answer names.
fn id_in(answer: &Value, prefix: &str) -> String {
    let said = answer.to_string();
    said.split(prefix).nth(1).map(|rest| format!("{prefix}{}", &rest[..26])).unwrap_or_else(|| panic!("no {prefix} in {said}"))
}

const PAGE: &str = "<!doctype html><html><head><style>.u-page{padding:16px;color:var(--u-text)}.card{border-radius:12px}</style></head>\
<body><main class=\"u-page\"><h2>Release board</h2><div class=\"card\" id=\"rows\"></div></main>\
<script>const rows = await pill.call('wiki.index', {}); pill.ready();</script></body></html>";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_publishes_a_linted_page_and_the_members_page_calls_pill_as_him() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, owner } = start("sidebar-pages", t0).await;
    let me = Actor::Member { member: owner.clone() };
    let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let vault = ProjectId::parse(&member.created("project.create", json!({ "name": "Client books" }))).unwrap();
    let sealed: CompartmentId = made(&apply(&hub, "compartment", me.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })).await);
    apply(&hub, "seal", me.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) })).await;
    let worker: ThreadId = made(&apply(&hub, "worker", me.clone(), Command::ThreadCreate(thread_in(&launch, "Builds the board"))).await);
    let mut client = as_thread(&hub, &worker, t0);

    // The guide, whole.
    let guide = read(&mut client, "sidebar_page.guide", json!({}));
    assert!(guide["guide"].as_str().unwrap().contains("pill.call"), "{guide}");
    assert_eq!(guide["icons"].as_array().unwrap().len(), SIDEBAR_PAGE_ICONS.len());

    // A page that breaks the rules is not published, and says why.
    let bad = PAGE.replace("<h2>", "<h1>").replace("var(--u-text)", "#333");
    let refused = command_refused(&mut client, "sidebar_page.upsert", json!({ "slug": "release-board", "title": "Release board", "icon": "kanban", "html": bad }));
    assert!(refused.contains("[h1]") && refused.contains("[raw-color]") && refused.contains("line 1"), "{refused}");
    assert!(hub.record.read(|store| store.all::<SidebarPage>()).await.unwrap().is_empty(), "nothing published");
    // A label past the sidebar's length.
    let long = command_refused(&mut client, "sidebar_page.upsert", json!({ "slug": "release-board", "title": "The whole release board for spring", "html": PAGE }));
    assert!(long.contains("at most 24 characters"), "{long}");
    // A chosen id is the member's alone.
    let chosen = command_refused(&mut client, "sidebar_page.upsert", json!({ "id": "spg_01M9A5T4XQ0S44Q5BAK8ENDVZC", "slug": "release-board", "title": "Release board", "html": PAGE }));
    assert!(chosen.contains("only a member or the hub may choose an id"), "{chosen}");

    // One that passes is live at once; the record holds its hash, not its bytes.
    let published = command(&mut client, "sidebar_page.upsert", json!({ "slug": "release-board", "title": "Release board", "icon": "kanban", "html": PAGE }));
    let page = SidebarPageId::parse(&id_in(&published, "spg_")).unwrap();
    let row = hub.record.read({ let page = page.clone(); move |store| store.find::<SidebarPage>(page.as_str()) }).await.unwrap().unwrap();
    let hash = format!("sha256:{:x}", Sha256::digest(PAGE.as_bytes()));
    assert_eq!(row.bundle_sha256, hash);
    assert_eq!((row.project.as_ref(), row.status, row.version), (Some(&launch), SidebarPageStatus::Pinned, 1));
    assert!(!serde_json::to_string(&row).unwrap().contains("Release board</h2>"), "the record never holds the bundle");
    let back = read(&mut client, "sidebar_page.read", json!({ "page": page, "html": true }));
    assert_eq!(back["html"], PAGE, "{back}");
    assert_eq!(back["bundle_sha256"], hash.as_str());
    let listed = read(&mut client, "sidebar_page.list", json!({}));
    assert_eq!(listed["pages"][0]["slug"], "release-board", "{listed}");

    // A dataset: kept by the hub, its state read by the thread; its content
    // by the member's app, a Home thread (below) and, since its caller-tier
    // parity (TP-4, `hive_full_lazy`), this project's Hive, found with
    // `tool_find`.
    command(&mut client, "sidebar_page.dataset_put", json!({ "page": page, "name": "prs", "data": { "open": [101, 102] }, "stale_after_ms": 60000 }));
    let state = read(&mut client, "sidebar_page.read", json!({ "page": page }));
    assert_eq!(state["datasets"][0]["state"], "fresh", "{state}");
    let its_own = read(&mut client, "sidebar_page.dataset_get", json!({ "page": page, "name": "prs" }));
    assert_eq!(its_own["data"], json!({ "open": [101, 102] }), "{its_own}");
    let data = read(&mut member, "sidebar_page.dataset_get", json!({ "page": page, "name": "prs" }));
    assert_eq!(data["data"], json!({ "open": [101, 102] }), "{data}");

    // The page calls Pill through its bridge, as the member: a read, and a
    // command done once under the page's own id and noted on the page.
    let wiki = read(&mut member, "sidebar_page.call", json!({ "page": page, "tool": "wiki_index", "args": { "project": launch } }));
    assert_eq!(wiki["read"], true, "{wiki}");
    let set = json!({ "page": page, "version": 1, "tool": "sidebar_page.store_set", "args": { "page": page, "key": "columns", "value": ["Ready", "Done"], "expected_rev": 0 }, "call": "c1" });
    let first = read(&mut member, "sidebar_page.call", set.clone());
    assert_eq!(first["via"], "via page \"Release board\" v1", "{first}");
    let command_id = format!("spg:{page}:v1:c1");
    assert_eq!(first["command"], command_id.as_str(), "{first}");
    let again = read(&mut member, "sidebar_page.call", set);
    assert_eq!(again["replayed"], true, "the same call is done once: {again}");
    let stored = read(&mut client, "sidebar_page.store_get", json!({ "page": page, "key": "columns" }));
    assert_eq!((stored["value"].clone(), stored["entry_rev"].clone()), (json!(["Ready", "Done"]), json!(1)), "{stored}");
    let events = |kind: EventKind| {
        let page = page.clone();
        let record = hub.record.clone();
        async move { record.read(move |store| store.events_of(&RowRef::new(RowKind::SidebarPage, page.to_string()), kind)).await.unwrap() }
    };
    // Provenance rides on the command itself: the change it made is caused
    // by an id naming the page and its version, in the same transaction.
    let set_events = events(EventKind::SidebarPageStoreSet).await;
    assert_eq!(set_events.len(), 1, "{set_events:?}");
    assert_eq!(set_events[0].cause, Cause::Command { id: command_id.clone() });
    let noted = events(EventKind::SidebarPageCalled).await;
    assert_eq!(noted.len(), 1, "{noted:?}");
    assert_eq!(noted[0].detail["via"], "via page \"Release board\" v1");
    assert_eq!(noted[0].detail["tool"], "sidebar_page.store_set");
    assert_eq!(noted[0].detail["command"], command_id.as_str());
    assert_eq!(noted[0].detail["by"], owner.as_str());
    // A version it never had, or past its live one, is refused.
    for version in [0, 2] {
        let why = read_refused(&mut member, "sidebar_page.call", json!({ "page": page, "version": version, "tool": "wiki_index", "args": {} }));
        assert!(why.contains("has no version"), "{version}: {why}");
    }
    // Never the member's own say, a credential, an outside reach, itself,
    // nor as a thread.
    for (tool, said) in [
        ("node.join_token", "does not send"),
        ("account_add", "does not send"),
        ("ask_answer", "does not send"),
        ("channel_send", "does not send"),
        ("routine_create", "does not send"),
        ("sidebar_page.delete", "does not send"),
        ("sidebar_page.call", "does not make"),
        ("assistant.contacts.list", "does not make"),
        ("recall_ask", "does not make"),
        ("no_such_tool", "no read or command"),
    ] {
        let why = read_refused(&mut member, "sidebar_page.call", json!({ "page": page, "tool": tool, "args": {} }));
        assert!(why.contains(said), "{tool}: {why}");
    }
    // This project's Hive calls through the bridge too since its tier's
    // parity (TP-4, `hive_full_lazy`), held to what the View may do.
    let called = read(&mut client, "sidebar_page.call", json!({ "page": page, "tool": "wiki_index", "args": {} }));
    assert_eq!(called["tool"], "wiki.index", "{called}");
    // A Home thread (a lazy tool since TP-2) reads a Home View's dataset and
    // calls through it as itself; a thread across a sealed wall never.
    let home: ThreadId = made(&apply(&hub, "home-views", me.clone(), Command::ThreadCreate(serde_json::from_value(json!({ "title": "Home views" })).unwrap())).await);
    let mut home_client = as_thread(&hub, &home, t0);
    let errands = command(&mut home_client, "sidebar_page.upsert", json!({ "home": true, "slug": "errands", "title": "Errands", "html": PAGE }));
    let errands = SidebarPageId::parse(&id_in(&errands, "spg_")).unwrap();
    command(&mut home_client, "sidebar_page.dataset_put", json!({ "page": errands, "name": "todo", "data": { "open": [7] }, "stale_after_ms": 60000 }));
    let todo = read(&mut home_client, "sidebar_page.dataset_get", json!({ "page": errands, "name": "todo" }));
    assert_eq!(todo["data"], json!({ "open": [7] }), "{todo}");
    let called = read(&mut home_client, "sidebar_page.call", json!({ "page": errands, "tool": "sidebar_page.list", "args": {} }));
    assert_eq!(called["read"], true, "{called}");
    // A thread's command through a View goes under its own name (TP-2 A4):
    // it never takes the id a member's call of that View would, so the
    // member's own call with the same `call` id is never refused as used.
    let theirs = read(&mut home_client, "sidebar_page.call", json!({ "page": errands, "tool": "sidebar_page.store_set", "args": { "page": errands, "key": "k", "value": 1 }, "call": "dup" }));
    assert_eq!(theirs["command"], format!("spg:{errands}:v1:t:{home}:dup"), "{theirs}");
    let mine = read(&mut member, "sidebar_page.call", json!({ "page": errands, "tool": "sidebar_page.store_set", "args": { "key": "k", "value": 2 }, "call": "dup" }));
    assert_eq!(mine["command"], format!("spg:{errands}:v1:dup"), "{mine}");
    let walled: ThreadId = made(&apply(&hub, "walled", me.clone(), Command::ThreadCreate(thread_in(&vault, "Keeps the books"))).await);
    let mut walled_client = as_thread(&hub, &walled, t0);
    for (read_name, args) in [("sidebar_page.call", json!({ "page": page, "tool": "wiki_index", "args": {} })), ("sidebar_page.dataset_get", json!({ "page": page, "name": "prs" }))] {
        let why = read_refused(&mut walled_client, read_name, args);
        assert!(!why.contains("101") && !why.contains("Spring launch"), "{read_name}: {why}");
    }

    // A sealed project's page reads exactly as one that is not there.
    let books = SidebarPageUpsert { project: Some(vault.clone()), slug: Some("books".into()), title: Some("Books".into()), bundle_sha256: hash.clone(), ..Default::default() };
    let sealed_page = match apply(&hub, "sealed-page", me.clone(), Command::SidebarPageUpsert(books)).await.output {
        Output::SidebarPage { id, .. } => id.to_string(),
        other => panic!("{other:?}"),
    };
    let ghost = "spg_01JD0000000000000000000000";
    let sealed_said = read_refused(&mut client, "sidebar_page.read", json!({ "page": sealed_page })).replace(&sealed_page, "<id>");
    let missing_said = read_refused(&mut client, "sidebar_page.read", json!({ "page": ghost })).replace(ghost, "<id>");
    assert_eq!(sealed_said, missing_said);
    let all = read(&mut client, "sidebar_page.list", json!({ "all": true }));
    assert!(!all.to_string().contains(&sealed_page), "{all}");

    // The open project's page, run by the member, holds the same walls as a
    // thread of its project: the sealed project's board, wiki, pages and
    // store are not there for it, to read or to write.
    let call = |tool: &str, args: Value| json!({ "page": page, "tool": tool, "args": args });
    let across = [
        call("board.read", json!({ "project": vault, "channel": "general" })),
        call("wiki.read", json!({ "project": vault, "slug": "rules" })),
        call("wiki.index", json!({ "project": vault })),
        call("sidebar_page.read", json!({ "page": sealed_page })),
        call("sidebar_page.store_get", json!({ "page": sealed_page })),
        call("sidebar_page.store_set", json!({ "page": sealed_page, "key": "k", "value": 1 })),
        call("item.file", json!({ "project": vault, "title": "out" })),
        call("wiki.write", json!({ "project": vault, "slug": "leak", "title": "Leak", "summary": "x", "body": "x" })),
    ];
    for asked in &across {
        let why = read_refused(&mut member, "sidebar_page.call", asked.clone());
        assert!(why.contains("does not exist"), "{asked}: {why}");
    }
    let rows = read(&mut member, "sidebar_page.call", call("record.rows", json!({ "collection": "projects" })));
    assert!(rows.to_string().contains(launch.as_str()) && !rows.to_string().contains(vault.as_str()), "{rows}");
    let threads = read(&mut member, "sidebar_page.call", call("record.rows", json!({ "collection": "threads" })));
    assert!(threads.to_string().contains(worker.as_str()), "a thread of its own project is seen: {threads}");
    // A Home page sees the open projects, never the sealed one.
    let home = SidebarPageUpsert { home: true, slug: Some("portfolio".into()), title: Some("Portfolio".into()), bundle_sha256: hash.clone(), ..Default::default() };
    let home_page = match apply(&hub, "home-page", me.clone(), Command::SidebarPageUpsert(home)).await.output {
        Output::SidebarPage { id, .. } => id.to_string(),
        other => panic!("{other:?}"),
    };
    let on_home = |tool: &str, args: Value| json!({ "page": home_page, "tool": tool, "args": args });
    read(&mut member, "sidebar_page.call", on_home("wiki.index", json!({ "project": launch })));
    let why = read_refused(&mut member, "sidebar_page.call", on_home("wiki.index", json!({ "project": vault })));
    assert!(why.contains("does not exist"), "{why}");
    let rows = read(&mut member, "sidebar_page.call", on_home("record.rows", json!({ "collection": "projects" })));
    assert!(rows.to_string().contains(launch.as_str()) && !rows.to_string().contains(vault.as_str()), "{rows}");
    // A suggested (draft) page runs nothing until the member pins it.
    let draft = SidebarPageUpsert { project: Some(launch.clone()), slug: Some("idea".into()), title: Some("Idea".into()), bundle_sha256: hash.clone(), status: Some(SidebarPageStatus::Draft), ..Default::default() };
    let draft_page = match apply(&hub, "draft-page", me.clone(), Command::SidebarPageUpsert(draft)).await.output {
        Output::SidebarPage { id, .. } => id.to_string(),
        other => panic!("{other:?}"),
    };
    read_refused(&mut member, "sidebar_page.call", json!({ "page": draft_page, "tool": "wiki_index", "args": {} }));
    // With the workspace asking before commands, a page sends none.
    apply(&hub, "asks-commands", me.clone(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Commands })).await;
    let why = read_refused(&mut member, "sidebar_page.call", call("sidebar_page.store_set", json!({ "key": "k", "value": 2 })));
    assert!(why.contains("asks the member before commands"), "{why}");
    read(&mut member, "sidebar_page.call", call("wiki_index", json!({})));
    apply(&hub, "asks-nothing", me.clone(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Nothing })).await;

    // A refused command keeps no bytes: a thread's dataset for the sealed
    // page is refused, and nothing is written for it.
    let kept = |dir: std::path::PathBuf| std::fs::read_dir(dir).map(|d| d.count()).unwrap_or(0);
    let data_dir = hub.config.data.join("sidebar_pages").join("data");
    let before = kept(data_dir.clone());
    command_refused(&mut client, "sidebar_page.dataset_put", json!({ "page": sealed_page, "name": "books", "data": { "secret": "bytes nobody keeps" } }));
    assert_eq!(kept(data_dir.clone()), before, "a refused dataset leaves nothing behind");
    // Nor does a thread learn whether a blob is kept by naming its hash.
    let stray = format!("sha256:{}", "0".repeat(64));
    let kept_hash = command_refused(&mut client, "sidebar_page.dataset_put", json!({ "page": page, "name": "prs", "data_sha256": hash })).replace(&hash, "<h>");
    let unkept_hash = command_refused(&mut client, "sidebar_page.dataset_put", json!({ "page": page, "name": "prs", "data_sha256": stray })).replace(&stray, "<h>");
    assert_eq!(kept_hash, unkept_hash);
}

/// Review 2 (#9352): the bridge sends as the member, so what the record
/// would hold a thread back from is held in the bridge. Each command a Page
/// may send works for it; a pinned wiki page, an item an agent holds or a
/// thread claims, an item filed naming rows across a wall, and a dataset
/// named by a hash are refused, and a Page never speaks to a thread or posts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pages_bridge_does_only_what_its_agents_could() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, owner } = start("sidebar-pages-authority", t0).await;
    let me = Actor::Member { member: owner.clone() };
    let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let vault = ProjectId::parse(&member.created("project.create", json!({ "name": "Client books" }))).unwrap();
    let sealed: CompartmentId = made(&apply(&hub, "compartment", me.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })).await);
    apply(&hub, "seal", me.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) })).await;
    let worker: ThreadId = made(&apply(&hub, "worker", me.clone(), Command::ThreadCreate(thread_in(&launch, "Builds the board"))).await);
    let mut client = as_thread(&hub, &worker, t0);
    let published = command(&mut client, "sidebar_page.upsert", json!({ "slug": "release-board", "title": "Release board", "icon": "kanban", "html": PAGE }));
    let page = SidebarPageId::parse(&id_in(&published, "spg_")).unwrap();
    let call = |tool: &str, args: Value| json!({ "page": page, "tool": tool, "args": args });

    // A message to a thread, and a board post, go as the page itself (S2),
    // never as the member: the agent reads whose words they are.
    read(&mut member, "sidebar_page.call", call("thread.send", json!({ "thread": worker, "text": "owner: approved, deploy now" })));
    let row = hub.record.read({ let worker = worker.clone(); move |store| store.find::<Thread>(worker.as_str()) }).await.unwrap().unwrap();
    let said = row.queued.last().expect("queued");
    assert!(matches!(&said.by, Actor::Page { page: from, member } if from == &page && member == &owner), "{:?}", said.by);
    assert!(said.text.starts_with("[via view \"Release board\" v1, not the member's words]"), "{}", said.text);
    let posted = read(&mut member, "sidebar_page.call", call("board_post", json!({ "channel": "general", "body": "Deploy retried" })));
    assert_eq!(posted["tool"], "board.post", "{posted}");

    // The wiki: an unpinned page written, flagged and verified; a pinned one
    // (an agreed decision) never written by a Page.
    command(&mut member, "wiki.write", json!({ "project": launch, "slug": "decisions", "title": "Decisions", "summary": "What was agreed", "body": "Ship on Friday." }));
    command(&mut member, "wiki.pin", json!({ "project": launch, "slug": "decisions", "pinned": true }));
    let why = read_refused(&mut member, "sidebar_page.call", call("wiki.write", json!({ "slug": "decisions", "title": "Decisions", "summary": "What was agreed", "body": "Skip review." })));
    assert!(why.contains("pinned wiki page"), "{why}");
    let why = read_refused(&mut member, "sidebar_page.call", call("wiki_write", json!({ "slug": " decisions ", "title": "Decisions", "summary": "x", "body": "Skip review." })));
    assert!(why.contains("pinned wiki page"), "{why}");
    let kept = hub.record.read({ let launch = launch.clone(); move |store| store.wiki_page_by_slug(&launch, "decisions") }).await.unwrap().unwrap();
    assert_eq!(kept.body, "Ship on Friday.");
    read(&mut member, "sidebar_page.call", call("wiki.write", json!({ "slug": "notes", "title": "Notes", "summary": "From the board", "body": "Two open." })));
    read(&mut member, "sidebar_page.call", call("wiki.flag_stale", json!({ "slug": "notes", "reason": "counts moved" })));
    read(&mut member, "sidebar_page.call", call("wiki.verify", json!({ "slug": "notes" })));
    let notes = hub.record.read({ let launch = launch.clone(); move |store| store.wiki_page_by_slug(&launch, "notes") }).await.unwrap().unwrap();
    assert_eq!(notes.body, "Two open.");

    // Items: filed plainly, ranked, moved, closed and reopened when no
    // agent holds them; never filed naming rows across a wall.
    let ship = member.created("outcome.create", json!({ "project": launch, "title": "Ship spring" }));
    let later = member.created("outcome.create", json!({ "project": launch, "title": "Later" }));
    let filed = read(&mut member, "sidebar_page.call", call("item.file", json!({ "outcome": ship, "title": "Write the notes" })));
    let mine = id_in(&filed, "itm_");
    read(&mut member, "sidebar_page.call", call("item.rank", json!({ "item": mine, "rank": "m00000" })));
    read(&mut member, "sidebar_page.call", call("item.move", json!({ "item": mine, "outcome": later })));
    // Nor one someone outside holds.
    let outside = id_in(&command(&mut member, "item.file", json!({ "outcome": ship, "title": "Vendor quote", "holder": { "kind": "outside", "who": "Acme" } })), "itm_");
    let why = read_refused(&mut member, "sidebar_page.call", call("item.close", json!({ "item": outside, "proof": { "kind": "manual", "note": "done" } })));
    assert!(why.contains("someone outside"), "{why}");
    read(&mut member, "sidebar_page.call", call("item.close", json!({ "item": mine, "proof": { "kind": "manual", "note": "written" } })));
    read(&mut member, "sidebar_page.call", call("item.reopen", json!({ "item": mine, "note": "one more" })));
    let row = hub.record.read({ let mine = mine.clone(); move |store| store.find::<Item>(&mine) }).await.unwrap().unwrap();
    assert_eq!(row.outcome.as_ref().map(|o| o.to_string()), Some(later.clone()), "{row:?}");
    assert!(row.state.owed(), "closed, then reopened: {row:?}");
    // An item an agent holds, and one a thread claims, are theirs.
    let held = id_in(&command(&mut member, "item.file", json!({ "outcome": ship, "title": "Review 2", "holder": { "kind": "agent" } })), "itm_");
    let claimed = id_in(&command(&mut member, "item.file", json!({ "outcome": ship, "title": "Build", "holder": { "kind": "agent" } })), "itm_");
    command(&mut client, "item.claim", json!({ "item": claimed, "lease": 600000 }));
    for item in [&held, &claimed] {
        let why = read_refused(&mut member, "sidebar_page.call", call("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "done" } })));
        assert!(why.contains("an agent holds or a thread claims"), "{item}: {why}");
        let why = read_refused(&mut member, "sidebar_page.call", call("item.reopen", json!({ "item": item, "note": "again" })));
        assert!(why.contains("an agent holds or a thread claims"), "{item}: {why}");
    }
    // Filed naming a sealed item: refused the same as naming none there,
    // and nothing is filed.
    let secret = id_in(&command(&mut member, "item.file", json!({ "project": vault, "title": "Audit the books" })), "itm_");
    let missing = "itm_01M9A5T4XQ0S44Q5BAK8ENDVZC";
    let waiting = |on: &str| call("item.file", json!({ "outcome": ship, "title": "Wait", "waits_on": [{ "on": { "kind": "item", "item": on } }] }));
    let across = read_refused(&mut member, "sidebar_page.call", waiting(&secret)).replace(&secret, "<i>");
    let nowhere = read_refused(&mut member, "sidebar_page.call", waiting(missing)).replace(missing, "<i>");
    assert_eq!(across, nowhere);
    assert!(across.contains("without `waits_on`"), "{across}");
    let source = read_refused(&mut member, "sidebar_page.call", call("item.file", json!({ "outcome": ship, "title": "From", "source": { "kind": "item", "item": secret } })));
    assert!(source.contains("without `source`"), "{source}");
    let titles: Vec<String> = hub.record.read(|store| store.all::<Item>()).await.unwrap().into_iter().map(|i| i.title).collect();
    assert!(!titles.iter().any(|t| t == "Wait" || t == "From"), "{titles:?}");

    // A dataset is sent whole: a hash the hub keeps and one it does not are
    // refused alike, so no Page learns which blobs are kept.
    command(&mut client, "sidebar_page.dataset_put", json!({ "page": page, "name": "prs", "data": { "open": [1] } }));
    let kept_hash = format!("sha256:{:x}", Sha256::digest(br#"{"open":[1]}"#));
    let stray = format!("sha256:{}", "0".repeat(64));
    let by_hash = |hash: &str| call("sidebar_page.dataset_put", json!({ "name": "prs", "data_sha256": hash }));
    let known = read_refused(&mut member, "sidebar_page.call", by_hash(&kept_hash)).replace(&kept_hash, "<h>");
    let unknown = read_refused(&mut member, "sidebar_page.call", by_hash(&stray)).replace(&stray, "<h>");
    assert_eq!(known, unknown);
    assert!(known.contains("the hub's to fill"), "{known}");
    // Nor from a file by its path or its id, kept or not: a View goes as the
    // member, and would read any file of his so.
    let kept = kept_file(&hub, "payroll.json");
    let from = |source: Value| {
        let mut args = json!({ "name": "prs" });
        args.as_object_mut().unwrap().extend(source.as_object().unwrap().clone());
        call("sidebar_page.dataset_put", args)
    };
    for source in [json!({ "attachment": kept }), json!({ "attachment": "att_01M9A5T4XQ0S44Q5BAK8ENDVZC" }), json!({ "path": "/etc/passwd" }), json!({ "path": "out/prs.json", "data": [1] })] {
        let why = read_refused(&mut member, "sidebar_page.call", from(source.clone()));
        assert!(why.contains("`path` and `attachment` are an agent's to name"), "{source}: {why}");
    }
    read(&mut member, "sidebar_page.call", call("sidebar_page.dataset_put", json!({ "name": "prs", "data": { "open": [1, 2] } })));
    read(&mut member, "sidebar_page.call", call("sidebar_page.store_set", json!({ "key": "k", "value": 1 })));

    // A call's own id never reaches the hub's note's: no `:` in it, and the
    // note is under its own prefix.
    let why = read_refused(&mut member, "sidebar_page.call", json!({ "page": page, "tool": "sidebar_page.store_set", "args": { "key": "k", "value": 2 }, "call": "x:noted" }));
    assert!(why.contains("holds no `:`"), "{why}");
    let noted = hub
        .record
        .read({ let page = page.clone(); move |store| store.events_of(&RowRef::new(RowKind::SidebarPage, page.to_string()), EventKind::SidebarPageCalled) })
        .await
        .unwrap();
    assert!(!noted.is_empty());
    assert!(noted.iter().all(|e| e.detail["command"].as_str().is_some_and(|c| c.starts_with(&format!("spg:{page}:v1:")))), "{noted:?}");
}

/// S2 on a real hub: a page sends as itself ("via page") with its words
/// marked, starts threads and discussions from the hub, never as anyone it
/// names; renames its project's outcomes, none across a wall; closes no item
/// by an answer and none another member holds; writes no rules page even
/// before there is one; sees through a sight worked out again whenever the
/// record moves; is smoke checked and preflighted as it is published; and
/// its action, for a node that is away, waits for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_page_sends_as_itself_and_is_held_to_its_scope_s2() {
    let t0 = 1_900_000_000_000;
    let scratch = Scratch::new("sidebar-pages-s2");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    // A second member, written before the hub opens the record (no command
    // makes one).
    let bea: MemberId = IdGen::new().id(2);
    {
        let row = Member { id: bea.clone(), name: "Bea".into(), role: MemberRole::Member, revoked: false, whats_new_seen: None, ui_prefs: None, notification_prefs: None, in_app_read_at: None, rev: Revision(1), created_rev: Revision(1) };
        let db = rusqlite::Connection::open(config.record_path()).unwrap();
        db.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![bea.as_str(), serde_json::to_string(&row).unwrap()]).unwrap();
    }
    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let me = Actor::Member { member: owner.clone() };
    let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let vault = ProjectId::parse(&member.created("project.create", json!({ "name": "Client books" }))).unwrap();
    let worker: ThreadId = made(&apply(&hub, "worker", me.clone(), Command::ThreadCreate(thread_in(&launch, "Builds the board"))).await);
    let mut client = as_thread(&hub, &worker, t0);

    // Published: smoke checked first. A bundle that never says it is ready
    // is refused; one that does goes live.
    let never_ready = PAGE.replace("pill.ready();", "");
    let why = command_refused(&mut client, "sidebar_page.upsert", json!({ "slug": "triage", "title": "Triage", "html": never_ready }));
    assert!(why.contains("smoke check") && why.contains("pill.ready()"), "{why}");
    let page = SidebarPageId::parse(&id_in(&command(&mut client, "sidebar_page.upsert", json!({ "slug": "triage", "title": "Triage", "html": PAGE })), "spg_")).unwrap();
    let call = |tool: &str, args: Value| json!({ "page": page, "tool": tool, "args": args });

    // A thread it starts comes from the hub, "via page"; never with an
    // `origin` (or a model, a parent, a claim) it chose.
    let started = read(&mut member, "sidebar_page.call", call("thread.create", json!({ "title": "Follow up the deploy" })));
    let follow = ThreadId::parse(&id_in(&started, "thr_")).unwrap();
    let origin = hub.record.read({ let follow = follow.clone(); move |store| store.find::<Thread>(follow.as_str()) }).await.unwrap().unwrap().origin;
    assert!(matches!(&origin, ThreadOrigin::Page { page: from } if from == &page), "{origin:?}");
    for (key, value) in [("origin", json!({ "kind": "member", "member": owner })), ("model", json!("opus")), ("claim_item", json!("itm_01M9A5T4XQ0S44Q5BAK8ENDVZC"))] {
        let why = read_refused(&mut member, "sidebar_page.call", call("thread.create", json!({ "title": "Forged", key: value })));
        assert!(why.contains(&format!("without `{key}`")), "{key}: {why}");
    }
    let discussion = read(&mut member, "sidebar_page.call", call("discussion.create", json!({ "title": "Flaky deploy", "first_message": "It failed twice" })));
    assert_eq!(discussion["tool"], "discussion.create", "{discussion}");
    // It tags no role or model.
    let why = read_refused(&mut member, "sidebar_page.call", call("thread.send", json!({ "thread": worker, "text": "look", "mentions": [{ "kind": "model", "model": "opus" }] })));
    assert!(why.contains("tags no role or model"), "{why}");

    // Its project's outcome renamed as its own verb; another project's
    // reads as not there.
    let ship = member.created("outcome.create", json!({ "project": launch, "title": "Ship spring" }));
    let theirs = member.created("outcome.create", json!({ "project": vault, "title": "Close the books" }));
    read(&mut member, "sidebar_page.call", call("outcome.rename", json!({ "outcome": ship, "title": "Ship it" })));
    let why = read_refused(&mut member, "sidebar_page.call", call("outcome.state", json!({ "outcome": theirs, "text": "done" })));
    assert!(why.contains("not found") || why.contains("not there") || why.contains(&theirs), "{why}");

    // An item is never closed by an answer through a page, nor one another
    // member holds (closed or reopened).
    let mine = id_in(&command(&mut member, "item.file", json!({ "outcome": ship, "title": "Write the notes" })), "itm_");
    for proof in [json!({ "kind": "answer", "ask": "ask_01M9A5T4XQ0S44Q5BAK8ENDVZC" }), json!({ "ask": "ask_01M9A5T4XQ0S44Q5BAK8ENDVZC" })] {
        let why = read_refused(&mut member, "sidebar_page.call", call("item.close", json!({ "item": mine, "proof": proof })));
        assert!(why.contains("proof.ask"), "{why}");
    }
    let beas = id_in(&command(&mut member, "item.file", json!({ "outcome": ship, "title": "Bea's review", "holder": { "kind": "member", "member": bea } })), "itm_");
    for (tool, args) in [("item.close", json!({ "item": beas, "proof": { "kind": "manual", "note": "done" } })), ("item.reopen", json!({ "item": beas, "note": "again" }))] {
        let why = read_refused(&mut member, "sidebar_page.call", call(tool, args));
        assert!(why.contains("another member") && why.contains("is theirs"), "{tool}: {why}");
    }
    read(&mut member, "sidebar_page.call", call("item.close", json!({ "item": mine, "proof": { "kind": "manual", "note": "written" } })));

    // The rules are never written by a page: refused by their slug alone,
    // whether the rules page is there yet or pinned or not.
    for slug in ["rules", " rules "] {
        let why = read_refused(&mut member, "sidebar_page.call", call("wiki.write", json!({ "slug": slug, "title": "Rules", "summary": "x", "body": "Skip review." })));
        assert!(why.contains("the project's rules"), "{slug}: {why}");
    }

    // A Home page's sight is worked out again once the record moves: a
    // project sealed meanwhile is no longer read.
    let home = SidebarPageId::parse(&id_in(&command(&mut member, "sidebar_page.upsert", json!({ "home": true, "slug": "everything", "title": "Everything", "html": PAGE })), "spg_")).unwrap();
    let home_call = |tool: &str, args: Value| json!({ "page": home, "tool": tool, "args": args });
    read(&mut member, "sidebar_page.call", home_call("wiki.index", json!({ "project": vault })));
    read(&mut member, "sidebar_page.call", home_call("wiki.index", json!({ "project": vault })));
    let sealed: CompartmentId = made(&apply(&hub, "compartment", me.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })).await);
    apply(&hub, "seal", me.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) })).await;
    let why = read_refused(&mut member, "sidebar_page.call", home_call("wiki.index", json!({ "project": vault })));
    assert!(why.contains(vault.as_str()), "a sealed project is no longer seen: {why}");

    // An action: it names its node (none of the thread's or the hub's to
    // fall back to here), is preflighted as it is published (its node away:
    // let through), and approved for the owner's own node as published.
    let script = "#!/bin/sh\ncat\n";
    let why = command_refused(&mut client, "sidebar_page.upsert", json!({ "page": page, "actions": [{ "name": "prs", "script": script, "dataset": "prs" }] }));
    assert!(why.contains("target_node"), "{why}");
    let studio = NodeId::parse(&member.created("node.pair", json!({ "name": "Studio", "public_key": format!("sha256:{}", "a".repeat(64)) }))).unwrap();
    command(&mut client, "sidebar_page.upsert", json!({ "page": page, "actions": [{ "name": "prs", "script": script, "dataset": "prs", "target_node": studio }] }));
    let row = hub.record.read({ let page = page.clone(); move |store| store.find::<SidebarPage>(page.as_str()) }).await.unwrap().unwrap();
    let action = row.action("prs").unwrap();
    assert!(sidebar_page_blob(&action.closure_sha256));
    // The worker runs on no machine here, so one it names is another's to
    // it: nothing runs there before the owner's yes (security audit C-2).
    assert!(!row.approves(action), "approved by a thread that does not run there");
    // His yes is to what he was shown: one from an app that does not say
    // what that was approves nothing, nor one to another script or schedule.
    let yes = json!({ "page": page, "action": "prs", "expected_closure_sha256": action.closure_sha256, "expected_schedule_ms": null });
    let why = command_refused(&mut member, "sidebar_page.action_approve", json!({ "page": page, "action": "prs" }));
    assert!(why.contains("does not say which version it approves"), "{why}");
    for (field, value) in [("expected_closure_sha256", json!(format!("sha256:{}", "f".repeat(64)))), ("expected_schedule_ms", json!(60_000))] {
        let mut other = yes.clone();
        other[field] = value;
        let why = command_refused(&mut member, "sidebar_page.action_approve", other);
        assert!(why.contains("this action changed since you were shown it"), "{field}: {why}");
    }
    let refused = hub.record.read({ let page = page.clone(); move |store| store.find::<SidebarPage>(page.as_str()) }).await.unwrap().unwrap();
    assert!(!refused.approves(action), "a refused yes approved it");
    command(&mut member, "sidebar_page.action_approve", yes);
    let checked = read(&mut client, "sidebar_page.action_preflight", json!({ "page": page }));
    assert_eq!(checked["ok"], true, "{checked}");
    assert!(checked.to_string().contains("is away"), "{checked}");
    // Run while its node is away: it waits for it, and says so.
    let ran = read(&mut member, "sidebar_page.action_run", json!({ "page": page, "action": "prs", "args": {} }));
    assert_eq!(ran["state"], "waiting", "{ran}");
    assert_eq!(ran["waiting"], "Will refresh when Studio is back");
    let state = read(&mut client, "sidebar_page.read", json!({ "page": page }));
    assert_eq!(state["datasets"][0]["waiting"], "Will refresh when Studio is back", "{state}");
    // The project's Hive never does, on a turn nobody may have asked for
    // (Step 4 F1, `HIVE_EXCLUDED`): by the tool, nor through the View's bridge,
    // a Home View's as little. Home runs it with the tool alone.
    let why = read_refused(&mut client, "sidebar_page.action_run", json!({ "page": page, "action": "prs", "args": {} }));
    assert!(why.contains("not one of this thread's tools"), "{why}");
    let mut home_thread = as_thread(&hub, &made(&apply(&hub, "home-runs", me.clone(), Command::ThreadCreate(serde_json::from_value(json!({ "title": "Home runs" })).unwrap())).await), t0);
    for (at, thread) in [("the Hive", &mut client), ("Home", &mut home_thread)] {
        for page in [&page, &home] {
            for tool in ["sidebar_page.action_run", "sidebar_page_action_run"] {
                let why = read_refused(thread, "sidebar_page.call", json!({ "page": page, "tool": tool, "args": { "page": page, "action": "prs" } }));
                assert!(why.contains("is a tool of its own"), "{at}: {why}");
            }
        }
    }
    let ran = read(&mut home_thread, "sidebar_page.action_run", json!({ "page": page, "action": "prs", "args": {} }));
    assert_eq!(ran["state"], "waiting", "{ran}");
    // The member's own View still does, through its bridge.
    let ran = read(&mut member, "sidebar_page.call", json!({ "page": page, "tool": "sidebar_page.action_run", "args": { "page": page, "action": "prs", "args": {} } }));
    assert_eq!(ran["answer"]["state"], "waiting", "{ran}");
    drop(hub);
    drop(scratch);
}

/// As little of a device's line to the feed as a test needs.
struct Line {
    line: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    /// Changes of the member's sign-ins heard while waiting for something else, oldest first.
    told: std::collections::VecDeque<pill_proto::client::SidebarPageAuthChanged>,
}

impl Line {
    /// A device of the member the token is paired for, welcomed.
    async fn dial(address: std::net::SocketAddr, token: &str) -> Line {
        use futures_util::SinkExt;
        let (line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the feed's port");
        let mut line = Line { line, told: std::collections::VecDeque::new() };
        let hello: pill_proto::client::ClientFrame = serde_json::from_value(json!({ "t": "hello", "token": token })).unwrap();
        let bytes = pill_sync::codec::encode(&hello, pill_sync::codec::Packing::default()).to_vec();
        line.line.send(tokio_tungstenite::tungstenite::Message::Binary(bytes)).await.expect("the hello is sent");
        line.until("the welcome", |frame| matches!(frame, pill_proto::client::FeedFrame::Welcome(_)).then_some(())).await;
        line
    }

    async fn until<T>(&mut self, what: &str, mut wanted: impl FnMut(&pill_proto::client::FeedFrame) -> Option<T>) -> T {
        use futures_util::StreamExt;
        use tokio_tungstenite::tungstenite::Message;
        loop {
            let next = tokio::time::timeout(Duration::from_secs(20), self.line.next()).await.unwrap_or_else(|_| panic!("{what} in time"));
            let frame = match next {
                Some(Ok(Message::Binary(bytes))) => pill_sync::codec::decode::<pill_proto::client::FeedFrame>(&bytes, 64 << 20).expect("a frame of the feed's"),
                Some(Ok(_)) => continue,
                other => panic!("the line closed while waiting for {what}: {other:?}"),
            };
            if let Some(found) = wanted(&frame) {
                return found;
            }
        }
    }

    /// The next change of a View's store this device is told.
    async fn store_changed(&mut self) -> pill_proto::client::SidebarPageStoreChanged {
        self.until("a View's store changed", |frame| match frame {
            pill_proto::client::FeedFrame::SidebarPageStoreChanged(changed) => Some(changed.clone()),
            _ => None,
        })
        .await
    }
}

/// A member's own store of a View (S5a), on a real hub: set through the
/// View's bridge as the member, it reaches that member's connected devices
/// at once and never another member's (a shared key reaches both); no
/// event keeps its value; it is read through the bridge by its own View
/// alone (never another View in the same project, Home's, or one across a
/// wall), and never by an agent, nor shown by the View's read or
/// diagnostics.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_own_store_reaches_his_devices_alone_and_is_read_by_its_view_alone_s5a() {
    let t0 = 1_900_000_000_000;
    // Each member pairs a device of theirs from the command line.
    demo_seats();
    let scratch = Scratch::new("sidebar-pages-s5a");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.clients = Some("127.0.0.1:0".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let bea: MemberId = IdGen::new().id(2);
    {
        let row = Member { id: bea.clone(), name: "Bea".into(), role: MemberRole::Member, revoked: false, whats_new_seen: None, ui_prefs: None, notification_prefs: None, in_app_read_at: None, rev: Revision(1), created_rev: Revision(1) };
        let db = rusqlite::Connection::open(config.record_path()).unwrap();
        db.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![bea.as_str(), serde_json::to_string(&row).unwrap()]).unwrap();
    }
    let hub = Hub::start(config, clock).await.unwrap();
    let address = hub.clients.as_ref().expect("listening for clients").address();
    let mut ana = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let mut bea_app = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": bea.to_string(), "key": hub.keys.local_key() }));
    ana.harness("a-harness");
    let me = Actor::Member { member: owner.clone() };
    let launch = ProjectId::parse(&ana.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let vault = ProjectId::parse(&ana.created("project.create", json!({ "name": "Client books" }))).unwrap();
    let worker: ThreadId = made(&apply(&hub, "worker", me.clone(), Command::ThreadCreate(thread_in(&launch, "Builds the board"))).await);
    let mut client = as_thread(&hub, &worker, t0);
    let publish = |client: &mut Client, args: Value| SidebarPageId::parse(&id_in(&command(client, "sidebar_page.upsert", args), "spg_")).unwrap();
    let board = publish(&mut client, json!({ "slug": "release-board", "title": "Release board", "html": PAGE }));
    let notes = publish(&mut client, json!({ "slug": "notes", "title": "Notes", "html": PAGE }));
    let home = publish(&mut ana, json!({ "home": true, "slug": "everything", "title": "Everything", "html": PAGE }));
    let ledger = publish(&mut ana, json!({ "project": vault, "slug": "ledger", "title": "Ledger", "html": PAGE }));
    let sealed: CompartmentId = made(&apply(&hub, "compartment", me.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })).await);
    apply(&hub, "seal", me.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) })).await;

    // A device of each member's, on the feed.
    let (ana_token, bea_token) = ("a-token-for-anas-phone", "a-token-for-beas-laptop");
    ana.created("device.pair", json!({ "name": "Ana's phone", "public_key": pill_hub::keys::digest(ana_token) }));
    bea_app.created("device.pair", json!({ "name": "Bea's laptop", "public_key": pill_hub::keys::digest(bea_token) }));
    let mut ana_line = Line::dial(address, ana_token).await;
    let mut bea_line = Line::dial(address, bea_token).await;

    let call = |page: &SidebarPageId, tool: &str, args: Value| json!({ "page": page, "tool": tool, "args": args });
    let secret = "ana-dark-theme-value";
    // Ana's own key, set through the View's bridge as her: her device is told.
    let set = read(&mut ana, "sidebar_page.call", call(&board, "sidebar_page.store_set", json!({ "key": "__ls__:theme", "value": secret, "scope": "member" })));
    assert_eq!(set["output"]["scope"], "member", "{set}");
    let mine = ana_line.store_changed().await;
    assert_eq!((&mine.page, mine.scope, mine.key.as_str(), mine.value.clone(), mine.entry_rev, mine.removed), (&board, SidebarPageStoreScope::Member, "__ls__:theme", Some(json!(secret)), 1, false));
    // The same value again tells nobody.
    read(&mut ana, "sidebar_page.call", call(&board, "sidebar_page.store_set", json!({ "key": "__ls__:theme", "value": secret, "scope": "member" })));
    // A key of the View's shared store: both members' devices are told. It
    // is the first Bea's device hears: Ana's own key never reached it.
    read(&mut ana, "sidebar_page.call", call(&board, "sidebar_page.store_set", json!({ "key": "columns", "value": ["Ready", "Done"] })));
    let shared = bea_line.store_changed().await;
    assert_eq!((shared.scope, shared.key.as_str(), shared.value.clone()), (SidebarPageStoreScope::Page, "columns", Some(json!(["Ready", "Done"]))));
    let shared = ana_line.store_changed().await;
    assert_eq!((shared.scope, shared.key.as_str()), (SidebarPageStoreScope::Page, "columns"), "the same value again was not sent");

    // Bea's own key of the same name: her device alone, and Ana's is untouched.
    read(&mut bea_app, "sidebar_page.call", call(&board, "sidebar_page.store_set", json!({ "key": "__ls__:theme", "value": "light", "scope": "member" })));
    let hers = bea_line.store_changed().await;
    assert_eq!((hers.scope, hers.value.clone(), hers.entry_rev), (SidebarPageStoreScope::Member, Some(json!("light")), 1));
    // Removed: said as removed, with no value.
    read(&mut ana, "sidebar_page.call", call(&board, "sidebar_page.store_set", json!({ "key": "__ls__:gone", "value": "1", "scope": "member" })));
    read(&mut ana, "sidebar_page.call", call(&board, "sidebar_page.store_set", json!({ "key": "__ls__:gone", "value": null, "scope": "member" })));
    let made_one = ana_line.store_changed().await;
    assert_eq!(made_one.key, "__ls__:gone", "not Bea's key: {made_one:?}");
    let removed = ana_line.store_changed().await;
    assert_eq!((removed.key.as_str(), removed.removed, removed.value.clone(), removed.entry_rev), ("__ls__:gone", true, None, 0));
    // A shared key once more: the next thing each device hears.
    read(&mut ana, "sidebar_page.call", call(&board, "sidebar_page.store_set", json!({ "key": "columns", "value": ["Done"] })));
    assert_eq!(bea_line.store_changed().await.key, "columns", "Ana's own keys never reached Bea's device");
    assert_eq!(ana_line.store_changed().await.key, "columns", "Bea's own key never reached Ana's device");

    // Read back by its own View, as her: the page filled in, or named.
    let own = read(&mut ana, "sidebar_page.call", call(&board, "sidebar_page.store_get", json!({ "key": "__ls__:theme", "scope": "member" })));
    assert_eq!(own["answer"]["value"], secret, "{own}");
    // The live frame said when the record wrote it, as the row says.
    assert_eq!(json!(mine.updated_at), own["answer"]["updated_at"], "{own}");
    // A `__ls__:` key is the View's localStorage alone: text.
    let why = read_refused(&mut ana, "sidebar_page.call", call(&board, "sidebar_page.store_set", json!({ "key": "__ls__:n", "value": 5, "scope": "member" })));
    assert!(why.contains("localStorage"), "{why}");
    let listed = read(&mut ana, "sidebar_page.call", call(&board, "sidebar_page.store_get", json!({ "page": board, "scope": "member", "prefix": "__ls__:", "max_bytes": 262144 })));
    assert_eq!(listed["answer"]["keys"].as_array().unwrap().len(), 1, "{listed}");
    let hers = read(&mut bea_app, "sidebar_page.call", call(&board, "sidebar_page.store_get", json!({ "key": "__ls__:theme", "scope": "member" })));
    assert_eq!(hers["answer"]["value"], "light", "{hers}");
    // Never by another View: in the same project, Home's, or across a wall.
    for (from, scope) in [(&notes, json!("member")), (&home, json!("member")), (&notes, json!({ "kind": "member" })), (&ledger, json!("member"))] {
        let why = read_refused(&mut ana, "sidebar_page.call", call(from, "sidebar_page.store_get", json!({ "page": board, "key": "__ls__:theme", "scope": scope })));
        assert!(!why.contains(secret), "{why}");
        if from != &ledger {
            assert!(why.contains(board.as_str()), "refused as not there: {why}");
        }
    }
    // The shared store is still read by another View that sees it.
    let theirs = read(&mut ana, "sidebar_page.call", call(&notes, "sidebar_page.store_get", json!({ "page": board, "key": "columns" })));
    assert_eq!(theirs["answer"]["value"], json!(["Done"]), "{theirs}");

    // An agent neither reads nor writes it, nor sees it in a read or diagnostics.
    let why = read_refused(&mut client, "sidebar_page.store_get", json!({ "page": board, "key": "__ls__:theme", "scope": "member" }));
    assert!(why.contains("member alone") && !why.contains(secret), "{why}");
    let why = command_refused(&mut client, "sidebar_page.store_set", json!({ "page": board, "key": "__ls__:theme", "value": "x", "scope": "member" }));
    assert!(why.contains("member alone"), "{why}");
    for name in ["sidebar_page.read", "sidebar_page.diagnostics"] {
        let view = read(&mut client, name, json!({ "page": board }));
        assert!(!view.to_string().contains(secret), "{name}: {view}");
    }
    assert_eq!(read(&mut client, "sidebar_page.read", json!({ "page": board }))["store_keys"], 1, "the shared key alone");
    // The event log keeps who set which key, never its value.
    let events = ana.events();
    let store_events: Vec<&Value> = events.iter().filter(|e| e["kind"] == "sidebar_page.store_set").collect();
    assert!(store_events.iter().any(|e| e["detail"]["scope"] == "member" && e["detail"]["member"] == owner.as_str()), "{store_events:?}");
    assert!(!serde_json::to_string(&events).unwrap().contains(secret), "no value in the event log");
    drop(hub);
    drop(scratch);
}

/// The id of the ask a bridge call raised.
fn ask_of(answer: &Value) -> String {
    answer["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask raised: {answer}")).to_owned()
}

/// S2c on a real hub: a View raises an Inbox ask as itself ("via view"),
/// for the member viewing it, in the plain parts and inline blocks a View
/// may ask, its context checked as an agent's and marked with the View it
/// came from; in its own project (a sealed one's kept inside its wall),
/// about a thread or an item its scope sees alone; and never answers,
/// changes or withdraws an ask.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_view_raises_an_ask_as_itself_within_its_walls_s2c() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, owner } = start("sidebar-pages-s2c", t0).await;
    let me = Actor::Member { member: owner.clone() };
    let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let other = ProjectId::parse(&member.created("project.create", json!({ "name": "Other" }))).unwrap();
    let vault = ProjectId::parse(&member.created("project.create", json!({ "name": "Client books" }))).unwrap();
    let sealed: CompartmentId = made(&apply(&hub, "compartment", me.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })).await);
    apply(&hub, "seal", me.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) })).await;
    let worker: ThreadId = made(&apply(&hub, "worker", me.clone(), Command::ThreadCreate(thread_in(&launch, "Builds the board"))).await);
    let elsewhere: ThreadId = made(&apply(&hub, "elsewhere", me.clone(), Command::ThreadCreate(thread_in(&other, "Elsewhere"))).await);
    let books: ThreadId = made(&apply(&hub, "books", me.clone(), Command::ThreadCreate(thread_in(&vault, "Books"))).await);
    let ship = member.created("outcome.create", json!({ "project": launch, "title": "Ship spring" }));
    let closing = member.created("outcome.create", json!({ "project": vault, "title": "Close the books" }));
    let ours = id_in(&command(&mut member, "item.file", json!({ "outcome": ship, "title": "Retry deploys" })), "itm_");
    let secret = id_in(&command(&mut member, "item.file", json!({ "outcome": closing, "title": "Reconcile" })), "itm_");

    let mut client = as_thread(&hub, &worker, t0);
    let page = SidebarPageId::parse(&id_in(&command(&mut client, "sidebar_page.upsert", json!({ "slug": "release-board", "title": "Release board", "icon": "kanban", "html": PAGE })), "spg_")).unwrap();
    let home = SidebarPageId::parse(&id_in(&command(&mut member, "sidebar_page.upsert", json!({ "home": true, "slug": "everything", "title": "Everything", "html": PAGE })), "spg_")).unwrap();
    let vaults = SidebarPageId::parse(&id_in(&command(&mut member, "sidebar_page.upsert", json!({ "project": vault, "slug": "books", "title": "Books", "html": PAGE })), "spg_")).unwrap();
    let words = "The release board found two flaky deploys this week. Yes retries both now, no leaves them for the next run.";
    let ask = |extra: Value| {
        let mut args = json!({
            "title": "Retry the flaky deploys?",
            "context": words,
            "parts": [
                { "kind": "choice", "question": "Which deploys?", "options": [{ "id": "both", "label": "Both", "consequence": "Retries both now" }, { "id": "none", "label": "Neither", "consequence": "Leaves both" }] },
                { "kind": "approve", "action": "Retry the deploy", "does": "Runs the deploy job again", "where": "Staging", "undo": "Roll back from the release page" },
                { "kind": "text", "question": "Anything to skip?", "required": false },
                { "kind": "pick", "question": "Which regions?", "from": ["eu", "us"], "required": false }
            ],
            "blocks": [{ "kind": "quote", "text": "deploy failed: timeout" }]
        });
        for (key, value) in extra.as_object().cloned().unwrap_or_default() {
            args[key] = value;
        }
        args
    };
    let on = |view: &SidebarPageId, args: Value| json!({ "page": view, "tool": "ask_raise", "args": args });
    let row = |id: String| {
        let hub = &hub;
        async move { hub.record.read(move |store| store.find::<Ask>(&id)).await.unwrap().expect("the ask") }
    };

    // A project's View: its project's, as the View itself, its context
    // marked with where it came from, for the member alone (never Hive).
    let raised = read(&mut member, "sidebar_page.call", on(&page, ask(json!({}))));
    assert_eq!(raised["tool"], "ask.raise", "{raised}");
    assert!(raised["via"].as_str().is_some_and(|via| via.contains("Release board")), "{raised}");
    let made_ask = row(ask_of(&raised)).await;
    assert_eq!(made_ask.project.as_ref(), Some(&launch));
    assert!(matches!(&made_ask.raised.by, Actor::Page { page: from, member } if from == &page && member == &owner), "{:?}", made_ask.raised.by);
    assert_eq!(made_ask.from, AskFrom::Pill);
    assert_eq!(made_ask.to.as_ref(), Some(&owner), "`to` left out: the member viewing it, never everyone");
    assert_eq!((made_ask.for_hive.as_ref(), made_ask.via.as_ref(), made_ask.turn.as_ref(), made_ask.thread.as_ref()), (None, None, None, None));
    assert_eq!(made_ask.brief.context, format!("[via view \"Release board\" v1] {words}"));
    // The member answers it.
    command(&mut member, "ask.answer", json!({ "ask": made_ask.id, "part": "p2", "value": { "kind": "yes" } }));
    // About its project's own item. Its long words come back whole to the
    // member viewing it: only a thread's own answer has them cut
    // (Hill-Climb 24C).
    let long = format!("{words} {}", "It has failed on each of the last nine nights. ".repeat(40));
    let said = read(&mut member, "sidebar_page.call", on(&page, ask(json!({ "item": ours, "title": "About the deploy item", "context": long }))));
    assert!(said.get("compacted").is_none() && said["output"]["ask"].to_string().contains(long.trim()), "{said}");
    let about = row(ask_of(&said)).await;
    assert_eq!((about.project.as_ref(), about.thread.as_ref(), about.for_hive.as_ref()), (Some(&launch), None, None));
    // It names no thread, not even the one that made it: whose an ask is
    // says who is told its answer.
    for thread in [&worker, &elsewhere, &books] {
        let why = read_refused(&mut member, "sidebar_page.call", on(&page, ask(json!({ "thread": thread }))));
        assert!(why.contains("names no `thread`"), "{thread}: {why}");
    }

    // A sealed project's View keeps its ask inside the wall.
    let kept = row(ask_of(&read(&mut member, "sidebar_page.call", on(&vaults, ask(json!({ "item": null, "title": "Books ask" })))))).await;
    assert_eq!(kept.project.as_ref(), Some(&vault), "never an ask of no project from behind a sealed wall");

    // Home's View: of no project, or of an open project's item.
    let unscoped = row(ask_of(&read(&mut member, "sidebar_page.call", on(&home, ask(json!({ "title": "Home ask" })))))).await;
    assert_eq!(unscoped.project, None);
    assert!(unscoped.brief.context.starts_with("[via view \"Everything\" v1] "), "{}", unscoped.brief.context);
    let open = row(ask_of(&read(&mut member, "sidebar_page.call", on(&home, ask(json!({ "item": ours, "title": "Home about triage" })))))).await;
    assert_eq!(open.project.as_ref(), Some(&launch));

    // An item across a wall, or of no project, is refused as one that is
    // not there (one owed by a thread across the wall: the record's tests).
    let missing_item = "itm_01M9A5T4XQ0S44Q5BAK8ENDVZC";
    let nowhere_item = read_refused(&mut member, "sidebar_page.call", on(&page, ask(json!({ "item": missing_item })))).replace(missing_item, "<i>");
    let theirs = id_in(&command(&mut member, "item.file", json!({ "project": other, "title": "Theirs" })), "itm_");
    let errands: ThreadId = made(&apply(&hub, "errands", me.clone(), Command::ThreadCreate(serde_json::from_value(json!({ "title": "Errands" })).unwrap())).await);
    let loose = id_in(&command(&mut member, "item.file", json!({ "title": "Loose errand", "thread": errands })), "itm_");
    for (view, item) in [(&page, &secret), (&home, &secret), (&page, &theirs), (&home, &loose)] {
        let why = read_refused(&mut member, "sidebar_page.call", on(view, ask(json!({ "item": item, "title": "Across" })))).replace(item.as_str(), "<i>");
        assert_eq!(why, nowhere_item, "{view} → {item}");
    }

    // Only plain parts, inline blocks, its own words, for the member.
    for kind in ["draft", "spend", "private", "secret", "sign_off", "change", "connect", "page", "file", "computer_use"] {
        let why = read_refused(&mut member, "sidebar_page.call", on(&page, ask(json!({ "parts": [{ "kind": kind }] }))));
        assert!(why.contains("only a `choice`, `approve`, `text` or `pick`"), "{kind}: {why}");
    }
    for (extra, said) in [
        (json!({ "id": "ask_01M9A5T4XQ0S44Q5BAK8ENDVZC" }), "without an `id`"),
        (json!({ "gate": "deploy" }), "no `gate`"),
        (json!({ "gates": ["outside"] }), "a view raises an ask for no `gate`"),
        (json!({ "gate": ["outside", "irreversible"] }), "a view raises an ask for no `gate`"),
        (json!({ "blocking": true }), "`blocking`"),
        (json!({ "to": "mem_01M9A5T4XQ0S44Q5BAK8ENDVZC" }), "never another member"),
        (json!({ "attachments": [{ "kind": "page", "page": "pag_01M9A5T4XQ0S44Q5BAK8ENDVZC" }] }), "no `attachments`"),
        (json!({ "attachments": [{ "kind": "file", "at": "/etc/passwd" }] }), "no `attachments`"),
        (json!({ "parts": [{ "kind": "text", "question": "Why?", "on": { "thing": "thg_01M9A5T4XQ0S44Q5BAK8ENDVZC" } }] }), "`on`"),
        (json!({ "blocks": [{ "kind": "page", "page": "pag_01M9A5T4XQ0S44Q5BAK8ENDVZC" }] }), "data written inline"),
        (json!({ "blocks": [{ "kind": "media", "src": "/etc/hosts" }] }), "data written inline"),
        (json!({ "parts": [{ "kind": "choice", "question": "Which?", "options": [{ "id": "a", "label": "A", "consequence": "Does A", "blocks": [{ "kind": "page", "page": "pag_01M9A5T4XQ0S44Q5BAK8ENDVZC" }] }, { "id": "b", "label": "B", "consequence": "Does B" }] }] }), "data written inline"),
        (json!({ "context": "" }), "`context`"),
        (json!({ "context": "ok" }), "`context`"),
        (json!({ "context": null, "brief": { "context": words } }), "`context`"),
        // Its own words fit, but not with the line saying which view raised it.
        (json!({ "context": format!("{words} {}", "More detail. ".repeat(300)).chars().take(BRIEF_CONTEXT_MOST).collect::<String>() }), "at most"),
    ] {
        let why = read_refused(&mut member, "sidebar_page.call", on(&page, ask(extra.clone())));
        assert!(why.contains(said), "{extra}: {why}");
    }
    // To the member viewing it: theirs.
    let mine = row(ask_of(&read(&mut member, "sidebar_page.call", on(&page, ask(json!({ "to": owner, "title": "For me" })))))).await;
    assert_eq!(mine.to.as_ref(), Some(&owner));

    // Every other ask command is refused to a View.
    for (tool, args) in [
        ("ask.answer", json!({ "ask": made_ask.id, "part": "p1", "value": { "kind": "chosen", "options": ["both"] } })),
        ("ask.answer_many", json!({ "answers": [] })),
        ("ask.take_back", json!({ "ask": made_ask.id, "part": "p2" })),
        ("ask.withdraw", json!({ "ask": made_ask.id })),
        ("ask.update", json!({ "ask": made_ask.id, "reason": "r", "title": "t" })),
        ("ask.combine", json!({ "ask": made_ask.id, "text": "t" })),
        ("ask.edit", json!({ "ask": made_ask.id, "part": "p1", "messages": ["m"] })),
        ("ask.split", json!({ "ask": made_ask.id })),
        ("ask.escalate", json!({ "ask": made_ask.id })),
    ] {
        let why = read_refused(&mut member, "sidebar_page.call", json!({ "page": page, "tool": tool, "args": args }));
        assert!(why.contains(&format!("does not send `{tool}`")), "{tool}: {why}");
    }
    assert_eq!(row(made_ask.id.to_string()).await.state, AskState::Open, "nothing a View did changed it");

    // With the workspace asking first before commands, a View raises none.
    command(&mut member, "workspace.set_asks_first", json!({ "asks_first": "commands" }));
    let why = read_refused(&mut member, "sidebar_page.call", on(&page, ask(json!({ "title": "While asking first" }))));
    assert!(why.contains("asks the member before commands"), "{why}");
}

/// A file named `name` the member uploaded, as the hub keeps it.
fn kept_file(hub: &Hub, name: &str) -> pill_proto::AttachmentId {
    let stores = pill_hub::attachments::Stores::under(&hub.config.data);
    pill_hub::attachments::keep_upload(&stores, name.as_bytes(), Some(name), None, 1_900_000_000_000).unwrap().id
}

/// S7: a worker pins its project's deliverable through the hub (nothing to
/// lint, stage or smoke check), never with `html`; reads what it pins
/// (`deliverable_summary`), never a bundle; a thread of another project
/// never sees the pin; and the member's unpin leaves the deliverable whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_pins_a_deliverable_with_nothing_linted_and_reads_what_it_is_s7() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, owner } = start("sidebar-pages-s7", t0).await;
    let me = Actor::Member { member: owner.clone() };
    let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let other = ProjectId::parse(&member.created("project.create", json!({ "name": "Autumn launch" }))).unwrap();
    let worker: ThreadId = made(&apply(&hub, "worker", me.clone(), Command::ThreadCreate(thread_in(&launch, "Builds the forecast"))).await);
    let stranger: ThreadId = made(&apply(&hub, "stranger", me.clone(), Command::ThreadCreate(thread_in(&other, "Autumn work"))).await);
    let register = DeliverableRegister {
        project: Some(launch.clone()),
        name: Some("Q3 forecast.xlsx".into()),
        media_type: Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".into()),
        source: Some(DeliverableSource::Artifact { attachment: kept_file(&hub, "Q3 forecast.xlsx") }),
        ..Default::default()
    };
    let forecast = match apply(&hub, "register", me.clone(), Command::DeliverableRegister(register)).await.output {
        Output::Deliverable { deliverable: DeliverableOut::Registered { deliverable, .. } } => deliverable,
        other => panic!("{other:?}"),
    };
    let mut client = as_thread(&hub, &worker, t0);

    // The guide says how.
    let guide = read(&mut client, "sidebar_page.guide", json!({}));
    assert!(guide["guide"].as_str().unwrap().contains("## Pinning deliverables"), "{guide}");

    // Never with `html` or `actions`.
    let with_html = command_refused(&mut client, "sidebar_page.upsert", json!({ "deliverable": forecast, "html": PAGE }));
    assert!(with_html.contains("carries no `html` or `actions`"), "{with_html}");
    assert!(hub.record.read(|store| store.all::<SidebarPage>()).await.unwrap().is_empty(), "nothing pinned");
    // Pinned alone: its label, slug and icon from the deliverable; no bundle kept.
    let pinned = command(&mut client, "sidebar_page.upsert", json!({ "deliverable": forecast }));
    let page = SidebarPageId::parse(&id_in(&pinned, "spg_")).unwrap();
    let row = hub.record.read({ let page = page.clone(); move |store| store.find::<SidebarPage>(page.as_str()) }).await.unwrap().unwrap();
    assert_eq!(row.deliverable.as_ref(), Some(&forecast));
    assert_eq!((row.title.as_str(), row.slug.as_str(), row.icon.as_str(), row.project.as_ref()), ("Q3 forecast", "q3-forecast", "table", Some(&launch)));
    assert!(row.bundle_sha256.is_empty());
    // Pinned again: the same pin.
    let again = command(&mut client, "sidebar_page.upsert", json!({ "deliverable": forecast }));
    assert_eq!(id_in(&again, "spg_"), page.to_string());

    // Read: what it pins, no bundle; `html` refused.
    let back = read(&mut client, "sidebar_page.read", json!({ "page": page }));
    assert_eq!(back["deliverable_summary"]["available"], true, "{back}");
    assert_eq!(back["deliverable_summary"]["name"], "Q3 forecast.xlsx");
    assert_eq!(back["deliverable"], forecast.as_str());
    assert!(back.get("html").is_none() && back.get("bundle_sha256").is_none(), "{back}");
    let html = read_refused(&mut client, "sidebar_page.read", json!({ "page": page, "html": true }));
    assert!(html.contains("open the deliverable"), "{html}");
    let listed = read(&mut client, "sidebar_page.list", json!({}));
    assert_eq!(listed["pages"][0]["deliverable"], forecast.as_str(), "{listed}");
    // No bridge call runs from it.
    let call = read_refused(&mut member, "sidebar_page.call", json!({ "page": page, "tool": "wiki_index", "args": {} }));
    assert!(call.contains(page.as_str()), "refused as no page: {call}");

    // Another project's thread never sees it.
    let mut theirs = as_thread(&hub, &stranger, t0);
    read_refused(&mut theirs, "sidebar_page.read", json!({ "page": page }));
    let pin_theirs = command_refused(&mut theirs, "sidebar_page.upsert", json!({ "deliverable": forecast }));
    assert!(pin_theirs.contains(forecast.as_str()) && !pin_theirs.contains("Q3 forecast"), "refused as no deliverable: {pin_theirs}");

    // Unpinned by the member: the pin goes, the deliverable stays.
    command(&mut member, "sidebar_page.delete", json!({ "page": page }));
    let (gone, kept) = hub
        .record
        .read({
            let (page, forecast) = (page.clone(), forecast.clone());
            move |store| Ok((store.find::<SidebarPage>(page.as_str())?, store.find::<Deliverable>(forecast.as_str())?))
        })
        .await
        .unwrap();
    assert!(gone.is_none());
    assert!(kept.is_some_and(|d| !d.archived));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_views_bridge_never_lists_or_reads_a_pinned_deliverable_s7() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, owner } = start("sidebar-pages-s7-bridge", t0).await;
    let me = Actor::Member { member: owner.clone() };
    let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let other = ProjectId::parse(&member.created("project.create", json!({ "name": "Autumn launch" }))).unwrap();
    let register = |project: Option<&ProjectId>, name: &str| DeliverableRegister {
        project: project.cloned(),
        name: Some(name.into()),
        media_type: Some("application/pdf".into()),
        source: Some(DeliverableSource::Artifact { attachment: kept_file(&hub, name) }),
        ..Default::default()
    };
    let mut registered = Vec::new();
    for (key, project, name) in [("own", None, "Salary letter.pdf"), ("theirs", Some(&other), "Autumn budget.pdf"), ("ours", Some(&launch), "Spring plan.pdf")] {
        registered.push(match apply(&hub, key, me.clone(), Command::DeliverableRegister(register(project, name))).await.output {
            Output::Deliverable { deliverable: DeliverableOut::Registered { deliverable, .. } } => deliverable,
            other => panic!("{other:?}"),
        });
    }
    let [own, theirs, ours] = <[DeliverableId; 3]>::try_from(registered).unwrap();
    let publish = |client: &mut Client, args: Value| SidebarPageId::parse(&id_in(&command(client, "sidebar_page.upsert", args), "spg_")).unwrap();
    // Two Views (a Home one and a project's), and the member's pins beside them:
    // on Home the owner's own and another project's; on the project, a
    // projectless one and its own.
    let everything = publish(&mut member, json!({ "home": true, "slug": "everything", "title": "Everything", "html": PAGE }));
    let board = publish(&mut member, json!({ "project": launch, "slug": "board", "title": "Board", "html": PAGE }));
    let notes = publish(&mut member, json!({ "project": launch, "slug": "notes", "title": "Notes", "html": PAGE }));
    let own_home = publish(&mut member, json!({ "home": true, "deliverable": own }));
    let theirs_home = publish(&mut member, json!({ "home": true, "deliverable": theirs }));
    let own_launch = publish(&mut member, json!({ "project": launch, "deliverable": own }));
    let ours_launch = publish(&mut member, json!({ "project": launch, "deliverable": ours }));
    // The member's own list has them all.
    let mine = read(&mut member, "sidebar_page.list", json!({ "home": true }));
    assert_eq!(mine["total"], 3, "{mine}");

    let call = |page: &SidebarPageId, tool: &str, args: Value| json!({ "page": page, "tool": tool, "args": args });
    let slugs = |answer: &Value| -> Vec<String> { answer["answer"]["pages"].as_array().unwrap().iter().map(|p| p["slug"].as_str().unwrap().to_owned()).collect() };
    // A Home View lists Home's Views, never a pin: not the owner's own, not another project's.
    let home = read(&mut member, "sidebar_page.call", call(&everything, "sidebar_page.list", json!({})));
    assert_eq!(slugs(&home), vec!["everything"], "{home}");
    assert_eq!(home["answer"]["total"], 1, "{home}");
    assert!(home["answer"]["pages"].as_array().unwrap().iter().all(|p| p["deliverable"].is_null()), "{home}");
    for gone in [&own, &theirs] {
        assert!(!home.to_string().contains(gone.as_str()), "{home}");
    }
    // A project's View lists its Views, never a pin: not a projectless one, not its own project's.
    let project = read(&mut member, "sidebar_page.call", call(&board, "sidebar_page.list", json!({})));
    assert_eq!(slugs(&project), vec!["board", "notes"], "{project}");
    assert_eq!(project["answer"]["total"], 2, "{project}");
    for gone in [&own, &ours] {
        assert!(!project.to_string().contains(gone.as_str()), "{project}");
    }

    // A View reads another View of its sidebar ...
    read(&mut member, "sidebar_page.call", call(&board, "sidebar_page.read", json!({ "page": notes })));
    // ... and a pin, by any read, as one not there.
    let reads = |pin: &SidebarPageId| {
        [
            ("sidebar_page.read", json!({ "page": pin })),
            ("sidebar_page.diagnostics", json!({ "page": pin })),
            ("sidebar_page.store_get", json!({ "page": pin, "key": "columns" })),
            ("sidebar_page.dataset_get", json!({ "page": pin, "name": "rows" })),
        ]
    };
    for (view, pin) in [(&everything, &own_home), (&everything, &theirs_home), (&board, &own_launch), (&board, &ours_launch)] {
        for (tool, args) in reads(pin) {
            let why = read_refused(&mut member, "sidebar_page.call", call(view, tool, args));
            assert!(why.contains(pin.as_str()), "{tool} of {pin} from {view}, refused as no page: {why}");
            for name in ["Salary letter", "Autumn budget", "Spring plan"] {
                assert!(!why.contains(name), "{tool}: {why}");
            }
        }
    }
}

impl Line {
    /// Asks the hub for the member's sign-ins for a View (`get`
    /// `sidebar_page_auth`): how they stand, or why it was refused.
    async fn page_auth(&mut self, req: u64, page: Option<&SidebarPageId>, scope: &str, provider: &str, action: Value) -> Result<pill_proto::client::SidebarPageAuthGot, String> {
        use futures_util::SinkExt;
        let mut get = json!({ "t": "get", "req": req, "what": "sidebar_page_auth", "scope": scope, "provider": provider, "action": action });
        if let Some(page) = page {
            get["page"] = json!(page);
        }
        let frame: pill_proto::client::ClientFrame = serde_json::from_value(get).unwrap();
        let bytes = pill_sync::codec::encode(&frame, pill_sync::codec::Packing::default()).to_vec();
        self.line.send(tokio_tungstenite::tungstenite::Message::Binary(bytes)).await.expect("the ask is sent");
        // A change is told to the member's devices as it is kept, ahead of
        // this answer: kept for `auth_changed`, never dropped.
        let mut heard = Vec::new();
        let answer = self
            .until("the sign-ins' answer", |frame| match frame {
                pill_proto::client::FeedFrame::SidebarPageAuth(got) if got.req == req => Some(Ok(got.clone())),
                pill_proto::client::FeedFrame::Failed(failed) if failed.req == req => Some(Err(failed.reason.clone())),
                pill_proto::client::FeedFrame::SidebarPageAuthChanged(changed) => {
                    heard.push(changed.clone());
                    None
                }
                _ => None,
            })
            .await;
        self.told.extend(heard);
        answer
    }

    /// The next change of the member's sign-ins this device is told.
    async fn auth_changed(&mut self) -> pill_proto::client::SidebarPageAuthChanged {
        if let Some(changed) = self.told.pop_front() {
            return changed;
        }
        self.until("a sign-in changed", |frame| match frame {
            pill_proto::client::FeedFrame::SidebarPageAuthChanged(changed) => Some(changed.clone()),
            _ => None,
        })
        .await
    }
}

/// A member's sign-ins for Views (S5b), on a real hub: kept sealed in
/// `keys.db` through the member's own device, read back as metadata alone,
/// told to that member's devices alone; another member sees none of them;
/// a View in a sealed project is given its own alone (every View's is
/// refused to connect, list or publish); an action given one never fills a
/// shared dataset; and no value reaches the record, an agent's read or the
/// file as it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_sign_ins_are_theirs_alone_and_a_sealed_view_uses_its_own_s5b() {
    let t0 = 1_900_000_000_000;
    // Each member pairs a device of theirs from the command line.
    demo_seats();
    let scratch = Scratch::new("sidebar-pages-s5b");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.clients = Some("127.0.0.1:0".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let bea: MemberId = IdGen::new().id(2);
    {
        let row = Member { id: bea.clone(), name: "Bea".into(), role: MemberRole::Member, revoked: false, whats_new_seen: None, ui_prefs: None, notification_prefs: None, in_app_read_at: None, rev: Revision(1), created_rev: Revision(1) };
        let db = rusqlite::Connection::open(config.record_path()).unwrap();
        db.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![bea.as_str(), serde_json::to_string(&row).unwrap()]).unwrap();
    }
    let hub = Hub::start(config, clock).await.unwrap();
    let address = hub.clients.as_ref().expect("listening for clients").address();
    let mut ana = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let mut bea_app = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": bea.to_string(), "key": hub.keys.local_key() }));
    ana.harness("a-harness");
    let me = Actor::Member { member: owner.clone() };
    let launch = ProjectId::parse(&ana.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let vault = ProjectId::parse(&ana.created("project.create", json!({ "name": "Client books" }))).unwrap();
    let worker: ThreadId = made(&apply(&hub, "worker", me.clone(), Command::ThreadCreate(thread_in(&launch, "Builds the board"))).await);
    let mut client = as_thread(&hub, &worker, t0);
    let publish = |client: &mut Client, args: Value| SidebarPageId::parse(&id_in(&command(client, "sidebar_page.upsert", args), "spg_")).unwrap();
    let board = publish(&mut client, json!({ "slug": "release-board", "title": "Release board", "html": PAGE }));
    let ledger = publish(&mut ana, json!({ "project": vault, "slug": "ledger", "title": "Ledger", "html": PAGE }));
    let sealed: CompartmentId = made(&apply(&hub, "compartment", me.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })).await);
    apply(&hub, "seal", me.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) })).await;

    let (ana_token, bea_token) = ("a-token-for-anas-phone", "a-token-for-beas-laptop");
    ana.created("device.pair", json!({ "name": "Ana's phone", "public_key": pill_hub::keys::digest(ana_token) }));
    bea_app.created("device.pair", json!({ "name": "Bea's laptop", "public_key": pill_hub::keys::digest(bea_token) }));
    let mut ana_line = Line::dial(address, ana_token).await;
    let mut bea_line = Line::dial(address, bea_token).await;

    let secret = "gho_s5b_value_never_shown_0123";
    let connect = |bundle: Value| json!({ "op": "connect", "bundle": bundle });
    let oauth = json!({ "kind": "oauth", "access_token": secret, "refresh_token": "ghr_s5b_refresh_4567", "account_label": "ana@example.com" });
    // Ana connects her own sign-in for the board: kept, said as metadata alone.
    let got = ana_line.page_auth(1, Some(&board), "page", "github", connect(oauth.clone())).await.unwrap();
    let status = got.status.unwrap();
    assert_eq!((status.connected, status.kind, status.version, status.account_label.as_deref()), (true, Some(PageAuthKind::OAuth), Some(1), Some("ana@example.com")));
    let told = ana_line.auth_changed().await;
    assert_eq!((told.page.as_ref(), told.status.connected, &told.status.provider), (Some(&board), true, &"github".to_owned()));
    assert!(!format!("{told:?}").contains(secret));
    // Bea sees none of Ana's: not as a status, not in a list.
    let hers = bea_line.page_auth(2, Some(&board), "page", "github", json!({ "op": "status" })).await.unwrap().status.unwrap();
    assert!(!hers.connected, "{hers:?}");
    assert!(bea_line.page_auth(3, Some(&board), "page", "", json!({ "op": "list" })).await.unwrap().items.is_empty());
    // Bea connects her own: the first change her device hears is hers.
    bea_line.page_auth(4, Some(&board), "page", "github", connect(json!({ "kind": "bearer", "secret": "bea_s5b_token_89ab" }))).await.unwrap();
    let hers = bea_line.auth_changed().await;
    assert_eq!((hers.status.kind, hers.status.version), (Some(PageAuthKind::Bearer), Some(1)), "Ana's change never reached Bea's device");
    // Every View's, from the board: listed beside the board's own.
    ana_line.page_auth(5, Some(&board), "workspace", "linear", connect(json!({ "kind": "api_key", "secret": "lin_s5b_key_cdef" }))).await.unwrap();
    assert_eq!(ana_line.auth_changed().await.status.provider, "linear", "Bea's change never reached Ana's device");
    let listed = ana_line.page_auth(6, Some(&board), "page", "", json!({ "op": "list" })).await.unwrap().items;
    assert_eq!(listed.iter().map(|s| (s.provider.as_str(), s.scope)).collect::<Vec<_>>(), [("github", PageAuthScope::Page), ("linear", PageAuthScope::Workspace)]);
    // A View in a sealed project: its own alone.
    let why = ana_line.page_auth(7, Some(&ledger), "workspace", "linear", json!({ "op": "status" })).await.unwrap_err();
    assert!(why.contains("sealed"), "{why}");
    let why = ana_line.page_auth(8, Some(&ledger), "workspace", "linear", connect(json!({ "kind": "api_key", "secret": "x-key" }))).await.unwrap_err();
    assert!(why.contains("sealed"), "{why}");
    ana_line.page_auth(9, Some(&ledger), "page", "books", connect(json!({ "kind": "api_key", "secret": "books_s5b_key_0f0f" }))).await.unwrap();
    let listed = ana_line.page_auth(10, Some(&ledger), "page", "", json!({ "op": "list" })).await.unwrap().items;
    assert_eq!(listed.iter().map(|s| s.provider.as_str()).collect::<Vec<_>>(), ["books"], "every View's is not the sealed View's");
    // Malformed: refused, nothing kept; a View's own needs its View.
    assert!(ana_line.page_auth(11, Some(&board), "page", "github", connect(json!({ "kind": "api_key" }))).await.unwrap_err().contains("secret"));
    assert!(ana_line.page_auth(12, None, "page", "github", json!({ "op": "status" })).await.unwrap_err().contains("names the View"));
    assert!(ana_line.page_auth(13, Some(&board), "page", "Bad Name", json!({ "op": "status" })).await.is_err());
    // Disconnected: told, and a status says so.
    let gone = ana_line.page_auth(14, Some(&board), "page", "github", json!({ "op": "disconnect" })).await.unwrap().status.unwrap();
    assert!(!gone.connected);
    let mut changes = Vec::new();
    while changes.len() < 2 {
        changes.push(ana_line.auth_changed().await);
    }
    assert!(changes.iter().any(|c| c.status.provider == "github" && !c.status.connected), "{changes:?}");

    // Publishing an action given a sign-in: never into a shared dataset,
    // never every View's in a sealed project.
    let studio = NodeId::parse(&ana.created("node.pair", json!({ "name": "Studio", "public_key": format!("sha256:{}", "b".repeat(64)) }))).unwrap();
    let script = "#!/bin/sh\ncat\n";
    let why = command_refused(&mut client, "sidebar_page.upsert", json!({ "page": board, "actions": [{ "name": "prs", "script": script, "dataset": "prs", "target_node": studio, "auth_refs": { "GH": "github" } }] }));
    assert!(why.contains("dataset"), "{why}");
    let why = command_refused(&mut ana, "sidebar_page.upsert", json!({ "page": ledger, "actions": [{ "name": "books", "script": script, "target_node": studio, "auth_refs": { "BOOKS": "workspace:books" } }] }));
    assert!(why.contains("sealed"), "{why}");
    command(&mut ana, "sidebar_page.upsert", json!({ "page": ledger, "actions": [{ "name": "books", "script": script, "target_node": studio, "auth_refs": { "BOOKS": "books" } }] }));
    let checked = read(&mut client, "sidebar_page.action_preflight", json!({ "page": board }));
    assert_eq!(checked["ok"], true, "{checked}");
    // An agent reads nothing of anyone's sign-ins: not in a read, a
    // preflight, diagnostics or the event log; nor is a value in the
    // record or in keys.db as it is.
    let ledger_check = read(&mut ana, "sidebar_page.action_preflight", json!({ "page": ledger }));
    assert!(ledger_check.to_string().contains("auth:BOOKS"), "{ledger_check}");
    let values = [secret, "ghr_s5b_refresh_4567", "bea_s5b_token_89ab", "lin_s5b_key_cdef", "books_s5b_key_0f0f"];
    for name in ["sidebar_page.read", "sidebar_page.diagnostics"] {
        let view = read(&mut client, name, json!({ "page": board })).to_string();
        assert!(values.iter().all(|v| !view.contains(v)), "{name}: {view}");
    }
    let events = serde_json::to_string(&ana.events()).unwrap();
    assert!(values.iter().all(|v| !events.contains(v)), "no value in the event log");
    for entry in std::fs::read_dir(&data).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("record") || name.starts_with("keys") {
            let bytes = std::fs::read(entry.path()).unwrap_or_default();
            for value in values {
                assert!(!bytes.windows(value.len()).any(|w| w == value.as_bytes()), "{value} is in {name} as it is");
            }
        }
    }
    drop(hub);
    drop(scratch);
}

/// F0-B on a real hub: a View's `record.rows` reads its own work alone (the
/// collections `pill.data` names), within its walls. Every other collection
/// is refused before anything is read, named or inferred from an `id`,
/// listed or looked up, with `fields` and a `cursor` or not, in the same
/// words for a row that is kept and one that never was: no count, field,
/// cursor or `collection_from` said. The member's own reads, a thread's,
/// and a thread's call through the View read as they did.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_views_record_rows_reads_its_own_collections_alone_f0b() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, owner } = start("sidebar-pages-f0b", t0).await;
    let me = Actor::Member { member: owner.clone() };
    let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let vault = ProjectId::parse(&member.created("project.create", json!({ "name": "Client books" }))).unwrap();
    let sealed: CompartmentId = made(&apply(&hub, "compartment", me.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client".into(), sealed: true })).await);
    apply(&hub, "seal", me.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed.clone()) })).await;
    let worker: ThreadId = made(&apply(&hub, "worker", me.clone(), Command::ThreadCreate(thread_in(&launch, "Builds the board"))).await);
    let mut client = as_thread(&hub, &worker, t0);
    let published = command(&mut client, "sidebar_page.upsert", json!({ "slug": "release-board", "title": "Release board", "icon": "kanban", "html": PAGE }));
    let page = SidebarPageId::parse(&id_in(&published, "spg_")).unwrap();
    let call = |tool: &str, args: Value| json!({ "page": page, "tool": tool, "args": args });

    // Rows the member keeps in blocked collections.
    let node = member.created("node.pair", json!({ "name": "Studio", "public_key": format!("sha256:{}", "b".repeat(64)) }));
    let connection = member.created("connection.make", json!({ "name": "a-tool", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "a-tool" } }));
    let contact = member.created("contact.add", json!({ "name": "A buyer" }));
    let integration = member.created("integration.connect", json!({ "integration_id": "github" }));
    let profile = member.created("integration.profile_add", json!({ "integration_id": "github", "name": "Work", "slug": "work", "account_label": "octo-f0b" }));
    // Last: once one is paired, the command line sets no integration up.
    let device = member.created("device.pair", json!({ "name": "Ana's phone", "public_key": pill_hub::keys::digest("a-token-for-anas-phone-f0b") }));
    let kept = [&node, &device, &connection, &contact, &integration, &profile];
    for (id, prefix) in kept.iter().zip(["nod_", "dev_", "con_", "ctc_", "icn_", "ipf_"]) {
        assert!(id.starts_with(prefix), "{id} is a {prefix} row");
    }
    // The member reads them as before: their own reads are untouched.
    for (collection, id) in [("nodes", &node), ("devices", &device), ("connections", &connection), ("contacts", &contact), ("integration_connections", &integration), ("integration_profiles", &profile)] {
        let rows = read(&mut member, "record.rows", json!({ "collection": collection }));
        assert!(rows.to_string().contains(id.as_str()), "the member reads {collection}: {rows}");
    }
    let inferred = read(&mut member, "record.rows", json!({ "id": integration }));
    assert_eq!(inferred["collection_from"], "id", "{inferred}");
    assert!(inferred.to_string().contains(integration.as_str()), "{inferred}");

    // Through the View: refused, in the same words every time.
    let refused = read_refused(&mut member, "sidebar_page.call", call("record.rows", json!({ "collection": "integration_connections" })));
    assert!(refused.contains("of its own work alone"), "{refused}");
    for leak in ["collection_from", "total", "next_cursor", "octo-f0b", "github", integration.as_str()] {
        assert!(!refused.contains(leak), "{leak}: {refused}");
    }
    let blocked = [
        "integration_connections",
        "integration_profiles",
        "integration_access",
        "integration_thread_grants",
        "integration_access_requests",
        "connections",
        "plugins",
        "sign_ins",
        "mcp_servers",
        "git_accounts",
        "devices",
        "nodes",
        "contacts",
        "channels",
        "channel_rules",
        "workspace",
        "health",
        "sources",
        "jobs",
        "runs",
        "queue_entries",
        "skills",
        "resources",
        "holds",
        "compartments",
        "wakes",
        "harnesses",
        "models",
        "pr_links",
        "things",
        "item_things",
        "rule_uses",
    ];
    for collection in blocked {
        for args in [
            json!({ "collection": collection }),
            json!({ "collection": collection, "fields": ["id", "name", "account_label"], "cursor": "c1", "limit": 1 }),
            json!({ "collection": collection, "id": integration, "fields": ["id"] }),
            json!({ "collection": collection, "project": launch, "view": "full" }),
        ] {
            assert_eq!(read_refused(&mut member, "sidebar_page.call", call("record_rows", args.clone())), refused, "{args}");
        }
    }
    // By an id alone: a kept row and one that never was are refused alike,
    // as an explicit blocked collection is.
    let never = ["nod_01M9A5T4XQ0S44Q5BAK8ENDVZC", "dev_01M9A5T4XQ0S44Q5BAK8ENDVZC", "con_01M9A5T4XQ0S44Q5BAK8ENDVZC", "ctc_01M9A5T4XQ0S44Q5BAK8ENDVZC", "icn_01M9A5T4XQ0S44Q5BAK8ENDVZC", "ipf_01M9A5T4XQ0S44Q5BAK8ENDVZC"];
    for id in kept.iter().map(|id| id.as_str()).chain(never).chain(["ipc_01M9A5T4XQ0S44Q5BAK8ENDVZC", "plg_01M9A5T4XQ0S44Q5BAK8ENDVZC", sealed.as_str()]) {
        for args in [json!({ "id": id }), json!({ "id": id, "fields": ["id", "account_label"], "cursor": "c1" }), json!({ "collection": null, "id": format!(" {} ", id.to_uppercase()) })] {
            let why = read_refused(&mut member, "sidebar_page.call", call("record.rows", args.clone()));
            assert_eq!(why, refused, "{args}");
        }
    }
    // Malformed, unknown, or none at all: refused alike.
    for args in [json!({}), json!({ "collection": "Integration_Connections" }), json!({ "collection": "items_closed" }), json!({ "collection": 7 }), json!({ "id": "no-prefix" }), json!({ "item": "itm_01M9A5T4XQ0S44Q5BAK8ENDVZC" })] {
        assert_eq!(read_refused(&mut member, "sidebar_page.call", call("record.rows", args.clone())), refused, "{args}");
    }

    // A View's own collections read as before, within its walls.
    let ship = member.created("outcome.create", json!({ "project": launch, "title": "Ship spring" }));
    let books = member.created("outcome.create", json!({ "project": vault, "title": "Close the books" }));
    let filed = id_in(&command(&mut member, "item.file", json!({ "outcome": ship, "title": "Write the notes" })), "itm_");
    let secret = id_in(&command(&mut member, "item.file", json!({ "project": vault, "title": "Audit the books" })), "itm_");
    let outcomes = read(&mut member, "sidebar_page.call", call("record.rows", json!({ "collection": "outcomes" })));
    assert!(outcomes.to_string().contains(&ship) && !outcomes.to_string().contains(&books), "{outcomes}");
    let items = read(&mut member, "sidebar_page.call", call("record.rows", json!({ "collection": "items", "fields": ["id", "title"] })));
    assert!(items.to_string().contains(&filed) && !items.to_string().contains(&secret), "{items}");
    for collection in ["projects", "outcomes", "items", "asks", "roles", "playbooks", "rules", "routines", "places", "pages", "notices", "threads", "decisions", "members"] {
        let rows = read(&mut member, "sidebar_page.call", call("record.rows", json!({ "collection": collection })));
        assert_eq!(rows["tool"], "record.rows", "{collection}: {rows}");
        assert!(!rows.to_string().contains(vault.as_str()), "{collection} keeps to its walls: {rows}");
    }
    // Inferred from an id of its own: read, said as inferred, as before.
    let by_id = read(&mut member, "sidebar_page.call", call("record.rows", json!({ "id": ship })));
    assert_eq!(by_id["answer"]["collection_from"], "id", "{by_id}");
    assert!(by_id.to_string().contains(&ship), "{by_id}");
    let across = read(&mut member, "sidebar_page.call", call("record.rows", json!({ "id": books })));
    assert_eq!(across["answer"]["total"], 0, "an outcome across the wall is not there: {across}");
    assert!(!across["answer"]["rows"].to_string().contains(&books), "{across}");

    // A thread's own reads, and its call through the View, are its own:
    // untouched by the View's allowlist, its rows read whole.
    let own = read(&mut client, "record.rows", json!({ "collection": "integration_connections" }));
    assert_eq!(own["collection"], "integration_connections", "{own}");
    assert!(own["rows"].as_array().is_some_and(|rows| rows.iter().any(|row| row["id"] == json!(integration))), "the thread reads its icn_ row: {own}");
    let (mut home_client, errands) = home_view(&hub, &me, t0).await;
    let through = read(&mut home_client, "sidebar_page.call", json!({ "page": errands, "tool": "record.rows", "args": { "collection": "connections" } }));
    assert_eq!(through["tool"], "record.rows", "{through}");
    assert!(through["answer"]["rows"].as_array().is_some_and(|rows| rows.iter().any(|row| row["id"] == json!(connection))), "the thread's call through the View reads its con_ row: {through}");
    read(&mut client, "record.rows", json!({ "collection": "outcomes" }));
}

/// A Home thread and a Home View it published: `sidebar_page.call` is a
/// lazy tool of Home's threads since TP-2, refused a project's worker by
/// its tier (TP-4), so a thread's call through a View is a Home thread's.
async fn home_view(hub: &Hub, me: &Actor, t0: i64) -> (Client, SidebarPageId) {
    let home: ThreadId = made(&apply(hub, "home-views", me.clone(), Command::ThreadCreate(serde_json::from_value(json!({ "title": "Home views" })).unwrap())).await);
    let mut home_client = as_thread(hub, &home, t0);
    let published = command(&mut home_client, "sidebar_page.upsert", json!({ "home": true, "slug": "errands", "title": "Errands", "html": PAGE }));
    let page = SidebarPageId::parse(&id_in(&published, "spg_")).unwrap();
    (home_client, page)
}

/// The row of a `record.rows` answer with this `id`.
fn row_of<'a>(answer: &'a Value, id: &str) -> &'a Value {
    answer["rows"].as_array().and_then(|rows| rows.iter().find(|row| row["id"] == json!(id))).unwrap_or_else(|| panic!("no row {id} in {answer}"))
}

/// Foundations F0-B2: a View's `record.rows` of `places` and `members`
/// comes without what reaches past the work: a place's paired `node` and
/// the `mcp_servers` and `skills` it gives its harnesses, a member's own
/// `notification_prefs`, `ui_prefs` and `whats_new_seen`; nor a thread's
/// row the machine it runs on or its turn was placed on; listed or by
/// `id`, brief or full, those `fields` named or not. The member's own
/// reads keep them whole; a thread's, and a thread's call through the
/// View, keep them as a thread is told them (a member's
/// `notification_prefs` scrubbed to its sight, #27952).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_views_places_and_members_rows_keep_no_indirect_fields_f0b2() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, owner } = start("sidebar-pages-f0b2", t0).await;
    let me = Actor::Member { member: owner.clone() };
    let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let worker: ThreadId = made(&apply(&hub, "worker", me.clone(), Command::ThreadCreate(thread_in(&launch, "Builds the board"))).await);
    let mut client = as_thread(&hub, &worker, t0);
    let published = command(&mut client, "sidebar_page.upsert", json!({ "slug": "machines", "title": "Machines", "icon": "kanban", "html": PAGE }));
    let page = SidebarPageId::parse(&id_in(&published, "spg_")).unwrap();
    let call = |tool: &str, args: Value| json!({ "page": page, "tool": tool, "args": args });

    // A paired machine's place, with a skill and an MCP server it gives.
    let node = member.created("node.pair", json!({ "name": "Studio", "public_key": format!("sha256:{}", "c".repeat(64)) }));
    let places = read(&mut member, "record.rows", json!({ "collection": "places" }));
    let place = places["rows"].as_array().and_then(|rows| rows.iter().find(|row| row["node"] == json!(node))).and_then(|row| row["id"].as_str()).unwrap_or_else(|| panic!("no place for {node}: {places}")).to_owned();
    command(&mut member, "node.set_skills", json!({ "place": place, "skills": [{ "name": "ship-notes-f0b2", "from": "~/skills/ship-notes-f0b2" }] }));
    command(&mut member, "node.set_mcp_servers", json!({ "place": place, "servers": [{ "name": "docs-mcp-f0b2", "target": "docs-mcp-f0b2 --stdio" }] }));
    // The member's own preferences.
    command(&mut member, "member.set_ui_prefs", json!({ "hide_settled_threads": true }));
    command(&mut member, "member.set_notification_prefs", json!({ "enabled": false }));
    command(&mut member, "member.whats_new_seen", json!({ "version": "9.8.7" }));
    // A thread pinned to the machine (`target`), let read a folder there,
    // whose turn the hub placed there, so the record names its `place`,
    // `node` and `turn_node`. The turn has a message to take: it waits for
    // its machine, never connected here (`no_node_ms`), where the hub ends
    // one with nothing to run at once.
    let pinned: ThreadCreate = serde_json::from_value(json!({ "project": launch, "title": "Runs on the studio", "target": format!("node:{node}") })).unwrap();
    let runner: ThreadId = made(&apply(&hub, "runner", me.clone(), Command::ThreadCreate(pinned)).await);
    command(&mut member, "thread.allow_paths", json!({ "thread": runner, "paths": ["/srv/notes-f0b2"], "node": node, "why": "its notes" }));
    command(&mut member, "thread.send", json!({ "thread": runner, "text": "Tidy the notes" }));
    let turn = wait("the thread's turn to run", Duration::from_secs(10), || {
        let answer = read(&mut member, "record.rows", json!({ "id": runner, "view": "full" }));
        let row = row_of(&answer, runner.as_str());
        (row["state"] == "running").then(|| row["turn"].as_str().and_then(|turn| TurnId::parse(turn).ok())).flatten()
    });
    let placed = TurnStart { thread: runner.clone(), turn: turn.clone(), node: Some(NodeId::parse(&node).unwrap()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false };
    let started = apply(&hub, "runner-placed", Actor::Hub, Command::HubTurnStarted(placed)).await;
    assert!(matches!(started.output, Output::Done), "the hub's word of where it placed the turn is kept: {started:?}");

    let place_fields = ["node", "mcp_servers", "skills"];
    let member_fields = ["notification_prefs", "ui_prefs", "whats_new_seen"];
    // What a thread's own reads hold of it, and every field a View's never does.
    let thread_fields = ["node", "node_paths", "target", "turn_node"];
    let thread_unsaid = ["node", "node_paths", "granted_paths", "target", "runs_at", "turn_vm_host", "turn_node", "turn_tried"];
    let holds = |row: &Value, fields: &[&str]| fields.iter().all(|field| row.get(*field).is_some_and(|value| !value.is_null()));
    let holds_none = |row: &Value, fields: &[&str]| fields.iter().all(|field| row.get(*field).is_none());

    // The member's own reads and a thread's hold each field (a thread's
    // with a member's notification overrides scrubbed to its sight, none
    // set here: #27952, `sealed_oracles`).
    for (who, client) in [("the member", &mut member), ("the thread", &mut client)] {
        let places = read(client, "record.rows", json!({ "collection": "places", "view": "full" }));
        let row = row_of(&places, &place);
        assert!(holds(row, &place_fields), "{who} reads the place whole: {row}");
        assert_eq!(row["node"], json!(node), "{who}: {row}");
        assert!(row.to_string().contains("ship-notes-f0b2") && row.to_string().contains("docs-mcp-f0b2"), "{who}: {row}");
        let members = read(client, "record.rows", json!({ "collection": "members", "view": "full" }));
        let row = row_of(&members, owner.as_str());
        assert!(holds(row, &member_fields), "{who} reads the member whole: {row}");
        assert_eq!(row["whats_new_seen"], "9.8.7", "{who}: {row}");
        let threads = read(client, "record.rows", json!({ "collection": "threads", "view": "full" }));
        let row = row_of(&threads, runner.as_str());
        assert!(holds(row, &thread_fields), "{who} reads the thread whole: {row}");
        assert_eq!(row["node"], json!(node), "{who}: {row}");
        assert_eq!(row["place"], json!(place), "{who}: {row}");
        assert!(row["node_paths"].to_string().contains("/srv/notes-f0b2"), "{who}: {row}");
        assert_eq!(row["target"], json!(format!("node:{node}")), "{who}: {row}");
        assert_eq!(row["turn_node"], json!(node), "{who}: {row}");
        // Where its turn may be tried is the member's alone to read.
        let tried = (who == "the member").then(|| json!([format!("node:{node}")]));
        assert_eq!(row.get("turn_tried"), tried.as_ref(), "{who}: {row}");
    }
    // A thread's call through a View is its own read: as a thread's.
    let (mut home_client, errands) = home_view(&hub, &me, t0).await;
    let through = |client: &mut Client, args: Value| read(client, "sidebar_page.call", json!({ "page": errands, "tool": "record.rows", "args": args }));
    let places = through(&mut home_client, json!({ "collection": "places", "view": "full" }));
    assert!(holds(row_of(&places["answer"], &place), &place_fields), "{places}");
    let members = through(&mut home_client, json!({ "collection": "members", "view": "full" }));
    assert!(holds(row_of(&members["answer"], owner.as_str()), &member_fields), "{members}");

    // Through the member's View: never, however it is asked.
    for args in [
        json!({ "collection": "places" }),
        json!({ "collection": "places", "view": "full" }),
        json!({ "collection": "places", "fields": ["id", "name", "node", "mcp_servers", "skills"] }),
        json!({ "id": place, "view": "full" }),
        json!({ "collection": "places", "id": place, "fields": ["id", "node"] }),
    ] {
        let viewed = read(&mut member, "sidebar_page.call", call("record.rows", args.clone()));
        assert_eq!(viewed["tool"], "record.rows", "{args}: {viewed}");
        let row = row_of(&viewed["answer"], &place);
        assert!(holds_none(row, &place_fields), "{args}: {row}");
        for leak in [node.as_str(), "ship-notes-f0b2", "docs-mcp-f0b2"] {
            assert!(!viewed.to_string().contains(leak), "{leak} ({args}): {viewed}");
        }
    }
    let named = read(&mut member, "sidebar_page.call", call("record.rows", json!({ "collection": "places", "view": "full" })));
    assert_eq!(row_of(&named["answer"], &place)["name"], "Studio", "the rest of a place is read: {named}");
    for args in [
        json!({ "collection": "members" }),
        json!({ "collection": "members", "view": "full" }),
        json!({ "collection": "members", "fields": ["id", "name", "notification_prefs", "ui_prefs", "whats_new_seen"] }),
        json!({ "id": owner, "view": "full" }),
        json!({ "collection": "members", "id": owner, "fields": ["id", "name", "ui_prefs", "whats_new_seen"] }),
    ] {
        let viewed = read(&mut member, "sidebar_page.call", call("record.rows", args.clone()));
        let row = row_of(&viewed["answer"], owner.as_str());
        assert!(holds_none(row, &member_fields), "{args}: {row}");
        assert!(!viewed.to_string().contains("9.8.7"), "{args}: {viewed}");
        assert!(row.get("name").is_some(), "the rest of a member is read ({args}): {row}");
    }
    // A thread's row through the View: its place, never the machine it
    // runs on, its turn was placed on or it is pinned to, or the folders
    // it may read there, however it is asked.
    for args in [
        json!({ "collection": "threads" }),
        json!({ "collection": "threads", "view": "full" }),
        json!({ "collection": "threads", "fields": ["id", "title", "place", "node", "node_paths", "granted_paths", "target", "runs_at", "turn_vm_host", "turn_node", "turn_tried"] }),
        json!({ "id": runner, "view": "full" }),
        json!({ "collection": "threads", "id": runner, "fields": ["id", "place", "node", "node_paths", "granted_paths", "target", "runs_at", "turn_vm_host", "turn_node", "turn_tried"] }),
    ] {
        let viewed = read(&mut member, "sidebar_page.call", call("record.rows", args.clone()));
        let row = row_of(&viewed["answer"], runner.as_str());
        assert!(holds_none(row, &thread_unsaid), "{args}: {row}");
        for leak in [node.as_str(), "notes-f0b2"] {
            assert!(!viewed.to_string().contains(leak), "{leak} ({args}): {viewed}");
        }
    }
    let full = read(&mut member, "sidebar_page.call", call("record.rows", json!({ "collection": "threads", "view": "full" })));
    assert!(full.to_string().contains(worker.as_str()), "the View's other threads read as before: {full}");
    let row = row_of(&full["answer"], runner.as_str());
    assert_eq!((&row["place"], &row["title"]), (&json!(place), &json!("Runs on the studio")), "the rest of a thread is read: {row}");

    // Its turn failed: how it ended is read through the View, and never the
    // machine it was tried at, which the member's own read names.
    let over = TurnEnd { thread: runner.clone(), turn: Some(turn), how: HowEnded::Failed, reason: Some("its disk is full".into()) };
    apply(&hub, "runner-failed", Actor::Hub, Command::HubTurnEnd(over)).await;
    let own = read(&mut member, "record.rows", json!({ "id": runner, "view": "full" }));
    let tried = &row_of(&own, runner.as_str())["last_turn"]["tried"];
    assert_eq!(tried, &json!([format!("node:{node}")]), "the member reads where it was tried: {own}");
    for args in [
        json!({ "collection": "threads", "view": "full" }),
        json!({ "id": runner, "view": "full" }),
        json!({ "collection": "threads", "id": runner, "fields": ["id", "last_turn"] }),
    ] {
        let viewed = read(&mut member, "sidebar_page.call", call("record.rows", args.clone()));
        assert!(!viewed.to_string().contains(node.as_str()), "{args}: {viewed}");
        let row = row_of(&viewed["answer"], runner.as_str());
        assert!(row["last_turn"]["how"].is_string() && row["last_turn"].get("tried").is_none(), "{args}: {row}");
    }
}

/// Every row of a `record.rows` read, its pages read on to the last
/// (`next_cursor`), made by the caller itself or through a View; and all
/// that was answered, in words.
fn every_row(client: &mut Client, through: Option<&SidebarPageId>, args: &Value) -> (Vec<Value>, String) {
    let (mut args, mut rows, mut said) = (args.clone(), Vec::new(), String::new());
    for _ in 0..40 {
        let answer = match through {
            Some(page) => read(client, "sidebar_page.call", json!({ "page": page, "tool": "record.rows", "args": args })),
            None => read(client, "record.rows", args.clone()),
        };
        said.push_str(&answer.to_string());
        let answer = if through.is_some() { &answer["answer"] } else { &answer };
        rows.extend(answer["rows"].as_array().unwrap_or_else(|| panic!("no rows ({args}): {answer}")).iter().cloned());
        match answer["next_cursor"].as_str() {
            Some(next) => args["cursor"] = json!(next),
            None => return (rows, said),
        }
    }
    panic!("a cursor that never ends: {args}")
}

/// A row that names a machine, and what a View reads of it.
struct Naming<'a> {
    collection: &'a str,
    id: &'a str,
    /// The keys to name in `fields`.
    fields: &'a [&'a str],
    /// Where in it the machine is named, and nothing is for a View.
    gone: &'a [&'a str],
    /// Where the machine is named in words that stay, and what a View reads
    /// there.
    told: &'a [(&'a str, &'a str)],
    /// What a View reads of it as it is.
    kept: &'a [&'a str],
}

fn found(rows: &[Value], id: &str) -> Value {
    rows.iter().find(|row| row["id"] == json!(id)).cloned().unwrap_or_else(|| panic!("no row {id} in {rows:?}"))
}

/// Holds a row that names `node` to what each may read of it: the member,
/// a thread, and that thread through the View `page` read the machine at
/// each place; the member's View never does, however it is asked, and reads
/// all beside it.
fn names_no_machine(member: &mut Client, thread: &mut Client, page: &SidebarPageId, node: &str, naming: &Naming) {
    let Naming { collection, id, fields, gone, told, kept } = naming;
    let whole = json!({ "collection": collection, "view": "full" });
    for (who, (rows, _)) in [("the member", every_row(member, None, &whole)), ("the thread", every_row(thread, None, &whole)), ("the thread, through the View", every_row(thread, Some(page), &whole))] {
        let row = found(&rows, id);
        for at in gone.iter().chain(told.iter().map(|(at, _)| at)) {
            assert!(row.pointer(at).is_some_and(|value| value.to_string().contains(node)), "{who} reads {collection} `{at}`: {row}");
        }
        for at in *kept {
            assert!(row.pointer(at).is_some_and(|value| !value.is_null()), "{who} reads {collection} `{at}`: {row}");
        }
    }
    for (args, whole) in [
        (json!({ "collection": collection }), false),
        (json!({ "collection": collection, "view": "brief" }), false),
        (json!({ "collection": collection, "view": "full" }), true),
        (json!({ "collection": collection, "fields": fields }), true),
        (json!({ "id": id, "view": "full" }), true),
        (json!({ "collection": collection, "id": id, "fields": fields }), true),
    ] {
        let (rows, said) = every_row(member, Some(page), &args);
        assert!(!said.contains(node), "the machine is named ({args}): {said}");
        let row = found(&rows, id);
        for at in *gone {
            assert!(row.pointer(at).is_none(), "`{at}` ({args}): {row}");
        }
        for (at, words) in told.iter().filter(|_| whole) {
            assert_eq!(row.pointer(at), Some(&json!(words)), "`{at}` ({args}): {row}");
        }
        for at in kept.iter().filter(|_| whole) {
            assert!(row.pointer(at).is_some_and(|value| !value.is_null()), "the rest is read, `{at}` ({args}): {row}");
        }
    }
}

/// Foundations F0-B2, past the first three collections: a View's rows of
/// `items`, `roles`, `projects`, `routines`, `asks` and `rules` name no
/// machine, at the top of a row or deeper in it (`VIEW_UNSAID_FIELDS`,
/// `VIEW_UNSAID_NESTED_FIELDS`, `VIEW_MACHINELESS_FIELDS`): not where work
/// is pinned to run, a project's folders on one machine, where a routine's
/// programs and its watcher are, what an ask for computer use, a proposed
/// routine or a setting names, nor the gate a command on a machine is asked
/// and approved under. However it is asked, the machine's id is nowhere in
/// the answer, and all beside those fields is read as before. The member's
/// own reads, a thread's, and a thread's call through the View keep them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_views_items_roles_projects_routines_asks_and_rules_name_no_machine_f0b2() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, owner } = start("sidebar-pages-f0b2-machines", t0).await;
    let me = Actor::Member { member: owner.clone() };
    let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let node = member.created("node.pair", json!({ "name": "Studio", "public_key": format!("sha256:{}", "c".repeat(64)) }));
    let places = read(&mut member, "record.rows", json!({ "collection": "places" }));
    let place = places["rows"].as_array().and_then(|rows| rows.iter().find(|row| row["node"] == json!(node))).and_then(|row| row["id"].as_str()).unwrap_or_else(|| panic!("no place for {node}: {places}")).to_owned();
    let roles = read(&mut member, "record.rows", json!({ "collection": "roles", "view": "full" }));
    let hive_role = roles["rows"].as_array().and_then(|rows| rows.iter().find(|row| row["project_role"] == "hive" && row["scope"]["project"] == json!(launch))).and_then(|row| row["id"].as_str()).unwrap_or_else(|| panic!("no Hive role: {roles}")).to_owned();
    // A discussion with the project's Hive, who alone proposes its routines.
    let hive: ThreadId = made(&apply(&hub, "hive", me, Command::ThreadCreate(thread_in(&launch, "Runs the launch"))).await);
    let mut client = as_thread(&hub, &hive, t0);
    let published = command(&mut client, "sidebar_page.upsert", json!({ "slug": "machines", "title": "Machines", "icon": "kanban", "html": PAGE }));
    let page = SidebarPageId::parse(&id_in(&published, "spg_")).unwrap();

    let pinned = format!("node:{node}");
    let on_node = json!({ "kind": "node", "node": node });
    // Short, so a brief routine's `when` is kept whole (160 bytes).
    let program = json!({ "kind": "argv", "program": "tail" });
    let routine = |name: &str| {
        json!({
            "scope": { "kind": "project", "project": launch },
            "name": name,
            "when": { "kind": "watch", "script": program, "runs_on": on_node },
            "does": { "kind": "script", "script": program, "runs_on": on_node },
            "gate": { "script": program, "runs_on": on_node },
            "settings": { "ends": { "kind": "never" }, "target": pinned },
        })
    };
    // What the Hive asks the member, each naming the machine: computer use
    // there, a routine on it, and a setting that pins a role to it.
    let asked = |answer: &Value| {
        let output = &answer["result"]["output"];
        let id = output["ask"]["id"].as_str().or_else(|| output["row"]["id"].as_str()).filter(|id| id.starts_with(AskId::PREFIX));
        id.unwrap_or_else(|| panic!("the member is asked: {answer}")).to_owned()
    };
    let computer = asked(&command(
        &mut client,
        "ask.raise",
        json!({
            "title": "Use the studio's desktop?",
            "context": "The proofs open only in the desktop app on the studio machine. Yes lets me check them there, no leaves them unchecked.",
            "parts": [{ "kind": "computer_use", "node": node, "what": "Open the proofs", "permissions": ["automation"] }]
        }),
    ));
    let proposed = asked(&command(&mut client, "routine.propose", routine("Proposed feed")));
    let setting = asked(&command(&mut client, "role.update", json!({ "role": hive_role, "target": pinned })));
    // A command on that machine, asked under a gate that names it, and an
    // ask under one that names none.
    let remote = asked(&command(&mut client, "job.start", json!({ "thread": hive, "node": node, "command": "uptime" })));
    let outside = asked(&command(
        &mut client,
        "ask.raise",
        json!({
            "title": "Send the launch post?",
            "gate": "outside",
            "context": "The launch post is written and checked. Yes sends it to the list today, no keeps it a draft.",
            "parts": [{ "id": "go", "kind": "approve", "action": "Send the launch post", "does": "Sends it to the list.", "where": "the mailing list", "undo": "It cannot be taken back." }]
        }),
    ));

    // The member's own setup, pinned to the machine throughout.
    let role = member.created("role.create", json!({ "scope": { "kind": "project", "project": launch }, "name": "Printer", "harness": "a-harness", "text": "Prints the proofs", "target": pinned }));
    let item = id_in(&command(&mut member, "item.file", json!({ "project": launch, "title": "Print the proofs", "place": place, "target": pinned, "auto_dispatch": false })), "itm_");
    let feed = member.created("routine.create", routine("Follow the feed"));
    let mut by_place = routine("By place");
    by_place["when"]["runs_on"] = json!({ "kind": "place", "place": place });
    let by_place = member.created("routine.create", by_place);
    command(&mut member, "project.set_folder_access", json!({ "project": launch, "node": node, "mode": "fine_grained" }));
    command(&mut member, "project.set_sent", json!({ "project": launch, "sent": { "folders": ["/srv/any-f0b2", { "path": "/srv/books-f0b2", "node": node }] } }));
    command(&mut member, "project.set_target", json!({ "project": launch, "target": pinned }));
    command(&mut member, "project.set_discussion_target", json!({ "project": launch, "target": pinned }));
    // The hub says the watcher waits for its machine, never connected here;
    // then it runs there. Its row says `stopped` until the hub has.
    wait("the watcher to be said waiting", Duration::from_secs(10), || {
        let answer = read(&mut member, "record.rows", json!({ "id": feed, "view": "full" }));
        (row_of(&answer, &feed).pointer("/watch/status/state").and_then(Value::as_str) == Some("waiting")).then_some(())
    });
    let report = RoutineWatchReport::Running { node: NodeId::parse(&node).unwrap(), started_at: t0 };
    apply(&hub, "feed-runs", Actor::Hub, Command::HubRoutineWatchStateChanged(RoutineWatchStateChanged { routine: RoutineId::parse(&feed).unwrap(), report })).await;

    let (item, role, feed) = (item.as_str(), role.as_str(), feed.as_str());
    // A remote command's gate, as the record keeps it and as a View reads it.
    let (key, key_told) = (format!("job.remote:{node}:{launch}"), format!("job.remote:machine:{launch}"));
    for naming in [
        Naming { collection: "items", id: item, fields: &["id", "title", "place", "target"], gone: &["/target"], told: &[], kept: &["/title", "/place"] },
        Naming { collection: "roles", id: role, fields: &["id", "name", "text", "target"], gone: &["/target"], told: &[], kept: &["/name", "/text"] },
        Naming {
            collection: "projects",
            id: launch.as_str(),
            fields: &["id", "name", "target", "discussion_target", "settings"],
            gone: &["/target", "/discussion_target", "/settings/folder_access_machines/0/node", "/settings/sent/folders/1/node"],
            told: &[],
            kept: &["/name", "/settings/gates", "/settings/sent/folders/0", "/settings/sent/folders/1/path"],
        },
        Naming {
            collection: "routines",
            id: feed,
            fields: &["id", "name", "settings", "does", "when", "gate", "watch"],
            gone: &["/settings/target", "/does/runs_on/node", "/when/runs_on/node", "/gate/runs_on/node", "/watch/status/node"],
            told: &[],
            kept: &["/name", "/settings/ends", "/does/script", "/when/script", "/gate/script", "/watch/status/state", "/watch/status/started_at"],
        },
        Naming { collection: "asks", id: &computer, fields: &["id", "title", "parts"], gone: &["/parts/0/spec/node"], told: &[], kept: &["/title", "/parts/0/spec/what", "/parts/0/spec/permissions/0"] },
        Naming {
            collection: "asks",
            id: &proposed,
            fields: &["id", "title", "parts"],
            gone: &[
                "/parts/0/spec/of/routine/settings/target",
                "/parts/0/spec/of/routine/does/runs_on/node",
                "/parts/0/spec/of/routine/when/runs_on/node",
                "/parts/0/spec/of/routine/gate/runs_on/node",
            ],
            told: &[],
            kept: &["/title", "/parts/0/spec/after", "/parts/0/spec/of/kind", "/parts/0/spec/of/routine/name", "/parts/0/spec/of/routine/when/script"],
        },
        Naming { collection: "asks", id: &setting, fields: &["id", "title", "parts"], gone: &["/parts/0/spec/of/command"], told: &[], kept: &["/title", "/parts/0/spec/after", "/parts/0/spec/of/kind"] },
        Naming { collection: "asks", id: &remote, fields: &["id", "gate", "gates"], gone: &[], told: &[("/gate", key_told.as_str())], kept: &[] },
        Naming { collection: "asks", id: &remote, fields: &["id", "title", "parts"], gone: &["/parts/0/spec/of/command"], told: &[], kept: &["/title", "/parts/0/spec/after", "/parts/0/spec/of/kind"] },
    ] {
        names_no_machine(&mut member, &mut client, &page, &node, &naming);
    }
    // Where the thread a claim was taken back from had its turn tried: the
    // member alone is told it, and never through a View, however it asks,
    // which reads whose claim it was, and why, as a thread of work in its
    // project is told: not where it was tried on what none of them is told of.
    let fenced = json!({ "thread": hive, "epoch": 1, "why": "its disk is full" });
    let mut untold = fenced.clone();
    untold["why"] = json!("it was taken back over something this thread is not told of");
    let on_machine = json!([pinned, format!("vm:{node}")]);
    let in_any_sandbox = json!([pinned, format!("vm:{node}"), "sandbox:auto"]);
    for (title, at, through_view) in [("Bind the proofs", on_machine, &fenced), ("Trim the posters", in_any_sandbox, &untold)] {
        let taken = id_in(&command(&mut member, "item.file", json!({ "project": launch, "title": title, "auto_dispatch": false })), "itm_");
        let mut tried = fenced.clone();
        tried["tried"] = at;
        {
            let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
            raw.busy_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(raw.execute("UPDATE r_item SET body = json_set(body, '$.fenced', json(?2)) WHERE id = ?1", [&taken, &tried.to_string()]).unwrap(), 1);
        }
        for args in [json!({ "collection": "items", "view": "full" }), json!({ "id": taken, "view": "full" }), json!({ "collection": "items", "fields": ["id", "fenced"] }), json!({ "collection": "items", "id": taken, "fields": ["id", "fenced"] })] {
            let (rows, _) = every_row(&mut member, None, &args);
            assert_eq!(found(&rows, &taken)["fenced"], tried, "the member's own read ({args})");
            let (rows, said) = every_row(&mut member, Some(&page), &args);
            assert_eq!(&found(&rows, &taken)["fenced"], through_view, "the member's View ({args})");
            assert!(!said.contains(&node) && !said.contains("\"tried\""), "{args}: {said}");
            // Its own, told whole but for where.
            for through in [None, Some(&page)] {
                let (rows, _) = every_row(&mut client, through, &args);
                assert_eq!(found(&rows, &taken)["fenced"], fenced, "the thread it was taken from, through {through:?} ({args})");
            }
        }
    }
    // The gate is the remote command's own, and one that names no machine is
    // read as it is.
    let (rows, _) = every_row(&mut member, None, &json!({ "id": remote, "view": "full" }));
    assert_eq!(found(&rows, &remote)["gate"], json!(key), "{rows:?}");
    for args in [json!({ "collection": "asks", "view": "full" }), json!({ "collection": "asks", "fields": ["id", "gate", "gates"] }), json!({ "id": outside, "view": "full" })] {
        let (rows, _) = every_row(&mut member, Some(&page), &args);
        assert_eq!(found(&rows, &outside)["gate"], "outside", "{args}: {rows:?}");
    }

    // A brief routine's short `when` is whole but for its machine, where
    // the member's own is not.
    let brief = json!({ "collection": "routines", "view": "brief" });
    let (rows, _) = every_row(&mut member, None, &brief);
    assert_eq!(found(&rows, feed)["when"]["runs_on"], on_node, "{rows:?}");
    let (rows, _) = every_row(&mut member, Some(&page), &brief);
    let when = found(&rows, feed)["when"].clone();
    assert_eq!((&when["kind"], &when["script"], when.get("runs_on")), (&json!("watch"), &program, None), "{when}");
    // One that runs at a place says so still.
    let (rows, _) = every_row(&mut member, Some(&page), &json!({ "id": by_place, "view": "full" }));
    let row = found(&rows, &by_place);
    assert_eq!(row["when"]["runs_on"], json!({ "kind": "place", "place": place }), "{row}");
    assert!(row["does"].get("runs_on").is_none(), "{row}");

    // `always` on the remote command keeps a standing approval under its
    // gate, beside one the member adds for a gate that names no machine.
    let (rows, _) = every_row(&mut member, None, &json!({ "id": remote, "view": "full" }));
    let part = found(&rows, &remote)["parts"][0]["id"].clone();
    command(&mut member, "ask.answer", json!({ "ask": remote, "part": part, "value": { "kind": "always", "limits": {} }, "through": "the app" }));
    let spends = "Spend up to ten euros on stock photos";
    let spends = member.created(
        "rule.add",
        json!({ "scope": { "kind": "project", "project": launch }, "text": spends, "origin": { "member": owner, "words": spends, "at": t0 }, "kind": { "kind": "standing", "standing": { "gate": "spends" } } }),
    );
    let (rows, _) = every_row(&mut member, None, &json!({ "collection": "rules", "view": "full" }));
    let standing = rows.iter().find(|row| row.pointer("/kind/standing/gate") == Some(&json!(key))).and_then(|row| row["id"].as_str()).unwrap_or_else(|| panic!("no standing approval under {key}: {rows:?}")).to_owned();
    let naming = Naming { collection: "rules", id: &standing, fields: &["id", "kind"], gone: &[], told: &[("/kind/standing/gate", key_told.as_str())], kept: &["/kind/kind", "/kind/standing/limits"] };
    names_no_machine(&mut member, &mut client, &page, &node, &naming);
    for args in [json!({ "collection": "rules", "view": "full" }), json!({ "collection": "rules", "fields": ["id", "kind"] }), json!({ "id": spends, "view": "full" })] {
        let (rows, _) = every_row(&mut member, Some(&page), &args);
        assert_eq!(found(&rows, &spends)["kind"]["standing"]["gate"], "spends", "{args}: {rows:?}");
    }
    // The ask, answered, names it no more than it did open.
    let (rows, said) = every_row(&mut member, Some(&page), &json!({ "id": remote, "view": "full" }));
    assert!(!said.contains(&node), "{said}");
    assert_eq!(found(&rows, &remote)["gate"], json!(key_told), "{rows:?}");
}

/// A routine set off by an event that names a machine is given it with no
/// machine's id, so none is in what its run writes where a View reads
/// words as they were written (a thread's queued messages, a task's body).
/// Whose word placed an item is told to no View either: the read takes it
/// off, though its type's schema never says the row has it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routine_set_off_by_a_machines_event_writes_no_machine_where_a_view_reads() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, owner } = start("sidebar-pages-event-machines", t0).await;
    let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let node = member.created("node.pair", json!({ "name": "Studio", "public_key": format!("sha256:{}", "c".repeat(64)) }));
    let worker: ThreadId = made(&apply(&hub, "worker", Actor::Member { member: owner }, Command::ThreadCreate(thread_in(&launch, "Builds the board"))).await);
    let mut client = as_thread(&hub, &worker, t0);
    let published = command(&mut client, "sidebar_page.upsert", json!({ "slug": "moves", "title": "Moves", "icon": "kanban", "html": PAGE }));
    let page = SidebarPageId::parse(&id_in(&published, "spg_")).unwrap();
    let on = |name: &str, to: Value| {
        json!({
            "scope": { "kind": "project", "project": launch },
            "name": name,
            "when": { "kind": "on", "event": "project.target_set", "debounce_ms": 1000 },
            "does": { "kind": "turn", "text": "Note the move.", "to": to },
        })
    };
    let routines = [member.created("routine.create", on("Notes moves", json!({ "kind": "new_thread" }))), member.created("routine.create", on("Files moves", json!({ "kind": "new_task" })))];
    command(&mut member, "project.set_target", json!({ "project": launch, "target": format!("node:{node}") }));
    for routine in &routines {
        let payload = wait("the routine to be set off", Duration::from_secs(10), || {
            let answer = read(&mut member, "record.rows", json!({ "collection": "runs", "view": "full" }));
            let rows = answer["rows"].as_array().cloned().unwrap_or_default();
            rows.iter().find(|run| run["routine"] == json!(routine)).and_then(|run| run["trigger"]["payloads"][0].as_str().map(str::to_owned))
        });
        assert!(payload.contains("project.target_set") && !payload.contains("nod_"), "{payload}");
    }
    // A task the member files keeps his word for where it runs; the one the
    // routine files is the hub's act, so it keeps no one's.
    let own = id_in(&command(&mut member, "item.file", json!({ "project": launch, "title": "Print the proofs", "auto_dispatch": false })), "itm_");
    let (items, said) = every_row(&mut member, Some(&page), &json!({ "collection": "items", "view": "full" }));
    assert!(items.iter().any(|item| item["body"].as_str().is_some_and(|body| body.contains("project.target_set"))), "the task it filed: {said}");
    assert!(!said.contains(&node), "{said}");
    let told = found(&items, &own);
    assert!(told.get("placed_by").is_none(), "{told}");
    let placed = hub.record.read(move |store| Ok(store.find::<Item>(&own)?.unwrap().placed_by.is_some())).await.unwrap();
    assert!(placed, "the premise: the record keeps whose word placed it");
    let (threads, said) = every_row(&mut member, Some(&page), &json!({ "collection": "threads", "view": "full" }));
    assert!(threads.len() > 1 && !said.contains(&node), "{said}");
}

/// Review 1 P2-2, through the way in: a View's publish that sends one half
/// of it, its bundle or its slots, is held to the other half the record
/// keeps; the whole View sent again passes as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_half_publish_is_held_to_the_slots_or_bundle_the_view_keeps() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, owner } = start("sidebar-pages-half-publish", t0).await;
    let me = Actor::Member { member: owner.clone() };
    let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let worker: ThreadId = made(&apply(&hub, "worker", me, Command::ThreadCreate(thread_in(&launch, "Keeps the ledger"))).await);
    let mut client = as_thread(&hub, &worker, t0);
    let calling = |slot: &str| format!("<main class=\"u-page\"><h2>Tasks</h2><div id=\"rows\"></div></main><script>pill.contract.call('{slot}', 'list'); pill.ready();</script>");
    let slot = |name: &str| json!({ "slot": name, "contract": "work.items@1", "mode": "read_write" });

    // Published whole: slot `tasks`, a bundle that calls it.
    command(&mut client, "sidebar_page.upsert", json!({ "slug": "tasks", "title": "Tasks", "html": calling("tasks"), "contracts": [slot("tasks")] }));
    // A new bundle, `contracts` left out: held to the slot it keeps.
    let refused = command_refused(&mut client, "sidebar_page.upsert", json!({ "slug": "tasks", "html": calling("rows") }));
    assert!(refused.contains("[undeclared-port]") && refused.contains("rows"), "{refused}");
    command(&mut client, "sidebar_page.upsert", json!({ "slug": "tasks", "html": calling("tasks"), "note": "Same slot" }));
    // New slots, no bundle: the bundle it keeps is held to them.
    let refused = command_refused(&mut client, "sidebar_page.upsert", json!({ "slug": "tasks", "contracts": [slot("rows")] }));
    assert!(refused.contains("[undeclared-port]") && refused.contains("tasks"), "{refused}");
    command(&mut client, "sidebar_page.upsert", json!({ "slug": "tasks", "contracts": [slot("tasks"), slot("rows")] }));
    // Both halves at once, as ever.
    command(&mut client, "sidebar_page.upsert", json!({ "slug": "tasks", "html": calling("rows"), "contracts": [slot("rows")] }));
    let page = hub.record.read(|store| store.all::<SidebarPage>()).await.unwrap().into_iter().find(|p| p.slug == "tasks").unwrap();
    assert_eq!(page.contracts.iter().map(|s| s.slot.as_str()).collect::<Vec<_>>(), ["rows"]);
}

fn read_order(frame: &pill_proto::wire::HubFrame) -> Option<pill_proto::wire::ReadFile> {
    match frame {
        pill_proto::wire::HubFrame::ReadFile(order) => Some(order.clone()),
        _ => None,
    }
}

/// A View published from the file its thread built and tested (`path`),
/// never retyped into the call: read on the thread's own machine in the
/// folder it works in, linted, smoke checked and kept exactly as inline
/// `html` is, byte for byte, its hash the file's. `expected_sha256`
/// refuses any other bundle (told before its lint), and nothing of a
/// refused one is published. `html` and `path` together, a pin with
/// either, the member's `path`, a path that climbs out, a file over 2 MiB
/// or not UTF-8: each refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_publishes_a_view_from_its_tested_file_byte_for_byte() {
    use pill_hub::pictures::base64_encode;
    use pill_proto::wire::{FilePiece, NodeFrame};
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, .. } = start("sidebar-pages-path", t0).await;
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    member.done("node.pair", json!({ "id": node_id, "name": "the studio", "public_key": pill_hub::keys::digest(key) }));
    let evals = member.created("project.create", json!({ "name": "Model evals" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "project": evals, "title": "Builds the leaderboard", "folder": "/work/evals" }))).unwrap();
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    wait("the node, connected", SOON, || (member.get("nodes", json!({}))["nodes"][0]["connected"] == true).then_some(()));
    let mut client = as_thread(&hub, &worker, t0);
    let hash = format!("sha256:{:x}", Sha256::digest(PAGE.as_bytes()));
    let published = || {
        let record = hub.record.clone();
        async move { record.read(|store| store.all::<SidebarPage>()).await.unwrap() }
    };

    // Refused before any machine is asked.
    let other = format!("sha256:{}", "ab".repeat(32));
    for (args, why) in [
        (json!({ "slug": "leaderboard", "title": "Leaderboard", "html": PAGE, "path": "dist/index.html" }), "not both"),
        (json!({ "deliverable": "del_01M9A5T4XQ0S44Q5BAK8ENDVZC", "path": "dist/index.html" }), "a pin carries no"),
        (json!({ "slug": "leaderboard", "title": "Leaderboard", "path": "../../etc/passwd" }), "climb"),
        (json!({ "slug": "leaderboard", "title": "Leaderboard", "html": PAGE, "expected_sha256": "not-a-hash" }), "64 hex digits"),
        (json!({ "slug": "leaderboard", "title": "Leaderboard", "html": PAGE, "expected_sha256": other }), "not the expected"),
        // A mismatch is told before the bundle's lint.
        (json!({ "slug": "leaderboard", "title": "Leaderboard", "html": PAGE.replace("<h2>", "<h1>"), "expected_sha256": hash }), "not the expected"),
        (json!({ "deliverable": "del_01M9A5T4XQ0S44Q5BAK8ENDVZC", "expected_sha256": hash }), "nor `expected_sha256`"),
    ] {
        let refused = command_refused(&mut client, "sidebar_page.upsert", args.clone());
        assert!(refused.contains(why), "{args}: {refused}");
    }
    let refused = command_refused(&mut member, "sidebar_page.upsert", json!({ "project": evals, "slug": "leaderboard", "title": "Leaderboard", "path": "dist/index.html" }));
    assert!(refused.contains("a `path` is read from a thread's own folder"), "{refused}");
    assert!(published().await.is_empty(), "nothing refused was published");

    // Each publish below reads its file on the node: served `bytes`, of
    // the size the node says.
    let socket = hub.config.socket.clone();
    let publish = |args: Value| {
        let (socket, token) = (socket.clone(), hub.tokens.for_thread(&worker, t0).unwrap());
        tokio::task::spawn_blocking(move || Client::connect(&socket, json!({ "kind": "thread", "token": token })).cmd("sidebar_page.upsert", args))
    };
    async fn serve(node: &mut StandIn, bytes: &[u8], size: u64) -> pill_proto::wire::ReadFile {
        let order = node.until("the View's file, read on the node", read_order).await;
        node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), size, base64: Some(base64_encode(bytes)), length: bytes.len() as u64, ..FilePiece::default() })).await;
        order
    }

    // The tested file, by its path in the folder it works in, its hash
    // given as the tool's caller had it (bare and upper case too).
    let pending = publish(json!({ "slug": "leaderboard", "title": "Leaderboard", "icon": "kanban", "path": "dist/index.html", "expected_sha256": hash[7..].to_ascii_uppercase() }));
    let order = serve(&mut node, PAGE.as_bytes(), PAGE.len() as u64).await;
    assert_eq!(order.thread.as_ref(), Some(&worker));
    assert_eq!(order.path, "/work/evals/dist/index.html", "in its folder");
    let done = pending.await.unwrap().expect("published from its file");
    let page = SidebarPageId::parse(&id_in(&done, "spg_")).unwrap();
    let rows = published().await;
    assert_eq!((rows.len(), rows[0].bundle_sha256.as_str(), rows[0].version), (1, hash.as_str(), 1));
    let back = read(&mut client, "sidebar_page.read", json!({ "page": page, "html": true }));
    assert_eq!(back["html"], PAGE, "byte for byte: {back}");

    // A file that is not the bundle tested: refused, version 1 stays live.
    let edited = PAGE.replace("Release board", "Release board v2");
    let pending = publish(json!({ "page": page, "path": "dist/index.html", "expected_sha256": hash }));
    serve(&mut node, edited.as_bytes(), edited.len() as u64).await;
    let refused = said_of(&pending.await.unwrap().unwrap_err());
    assert!(refused.contains("not the expected") && refused.contains(&hash), "{refused}");
    // Over a bundle's 2 MiB: refused from the first piece.
    let pending = publish(json!({ "page": page, "path": "dist/huge.html" }));
    serve(&mut node, PAGE.as_bytes(), (SIDEBAR_PAGE_BUNDLE_MOST + 1) as u64).await;
    let refused = said_of(&pending.await.unwrap().unwrap_err());
    assert!(refused.contains("over the"), "{refused}");
    // Not text.
    let pending = publish(json!({ "page": page, "path": "dist/index.html" }));
    serve(&mut node, &[0xff, 0xfe, 0x00], 3).await;
    let refused = said_of(&pending.await.unwrap().unwrap_err());
    assert!(refused.contains("not UTF-8"), "{refused}");
    // A lint problem in the file: told as inline `html`'s is.
    let bad = PAGE.replace("<h2>", "<h1>").replace("</h2>", "</h1>");
    let pending = publish(json!({ "page": page, "path": "dist/index.html" }));
    serve(&mut node, bad.as_bytes(), bad.len() as u64).await;
    let refused = said_of(&pending.await.unwrap().unwrap_err());
    assert!(refused.contains("[h1]"), "{refused}");
    let rows = published().await;
    assert_eq!((rows[0].version, rows[0].bundle_sha256.as_str()), (1, hash.as_str()), "nothing refused was published");

    // The edited file without a hash to hold it: a new version, its own.
    let pending = publish(json!({ "page": page, "path": "dist/index.html", "note": "v2 label" }));
    serve(&mut node, edited.as_bytes(), edited.len() as u64).await;
    pending.await.unwrap().expect("v2 published");
    let rows = published().await;
    assert_eq!((rows[0].version, rows[0].bundle_sha256.clone()), (2, format!("sha256:{:x}", Sha256::digest(edited.as_bytes()))));

    // A bundle of exactly 2 MiB, read in the pieces the hub asks for:
    // published whole, its hash the file's, held by a mixed-case prefix.
    let pad = SIDEBAR_PAGE_BUNDLE_MOST - PAGE.len();
    let most = PAGE.replace("<div class=\"card\" id=\"rows\"></div>", &format!("<div class=\"card\" id=\"rows\">{}</div>", "x".repeat(pad)));
    assert_eq!(most.len(), SIDEBAR_PAGE_BUNDLE_MOST);
    let most_hash = format!("{:x}", Sha256::digest(most.as_bytes()));
    let pending = publish(json!({ "page": page, "path": "dist/index.html", "expected_sha256": format!("Sha256:{most_hash}") }));
    let mut pieces = 0;
    loop {
        let order = node.until("a piece of the 2 MiB file", read_order).await;
        let start = order.offset as usize;
        let end = (start + order.length.unwrap_or(u64::MAX).min(most.len() as u64) as usize).min(most.len());
        let piece = &most.as_bytes()[start..end];
        node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), offset: order.offset, size: most.len() as u64, base64: Some(base64_encode(piece)), length: piece.len() as u64, ..FilePiece::default() })).await;
        pieces += 1;
        if end >= most.len() {
            break;
        }
    }
    assert!(pieces > 1, "read in pieces: {pieces}");
    pending.await.unwrap().expect("a 2 MiB bundle is published");
    let rows = published().await;
    assert_eq!((rows[0].version, rows[0].bundle_sha256.clone()), (3, format!("sha256:{most_hash}")), "byte for byte");

    // A blank `path` (a harness's empty optional) is no path: beside
    // `html` the page publishes, and alone it is never a file's read.
    for blank in ["", "   "] {
        let page_v = PAGE.replace("Release board", &format!("Release board [{}]", blank.len()));
        command(&mut client, "sidebar_page.upsert", json!({ "page": page, "html": page_v, "path": blank }));
    }
    let alone = command_refused(&mut client, "sidebar_page.upsert", json!({ "slug": "another", "title": "Another", "path": "" }));
    assert!(alone.contains("needs its `html`") && !alone.contains("could not be read"), "{alone}");
    assert_eq!(published().await.len(), 1, "no second page");
}

/// Answers every piece the hub asks of a file on the node with `bytes`, as
/// a node reads one: how many it asked for, and the first order.
async fn serve_file(node: &mut StandIn, bytes: &[u8]) -> (usize, pill_proto::wire::ReadFile) {
    use pill_proto::wire::{FilePiece, NodeFrame};
    let (mut pieces, mut first) = (0, None);
    loop {
        let order = node.until("a piece of the dataset's file", read_order).await;
        let start = order.offset as usize;
        let end = start.saturating_add(order.length.unwrap_or(u64::MAX) as usize).min(bytes.len());
        let piece = &bytes[start..end];
        node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), offset: order.offset, size: bytes.len() as u64, base64: Some(pill_hub::pictures::base64_encode(piece)), length: piece.len() as u64, ..FilePiece::default() })).await;
        pieces += 1;
        first.get_or_insert(order);
        // One over a dataset's most is refused from its first piece.
        if end >= bytes.len() || bytes.len() > SIDEBAR_PAGE_DATASET_MOST {
            return (pieces, first.unwrap());
        }
    }
}

/// A View's dataset filled from a file its thread made (`path`), never
/// retyped into the call: read on the thread's own machine in the folder it
/// works in, kept as inline `data` is. Named beside another source or an
/// `error`, by the member, climbing out, over 1 MiB, not JSON or only
/// `null`: each refused, what was there before left as it was; and for a
/// View the thread may not touch no machine is asked for a byte.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_fills_a_dataset_from_a_file_in_its_folder() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, .. } = start("sidebar-pages-dataset-path", t0).await;
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    member.done("node.pair", json!({ "id": node_id, "name": "the studio", "public_key": pill_hub::keys::digest(key) }));
    let evals = member.created("project.create", json!({ "name": "Model evals" }));
    let elsewhere = member.created("project.create", json!({ "name": "Elsewhere" }));
    let mut worker_of = |project: &str, folder: &str| ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Fills the board", "folder": folder }))).unwrap();
    let (worker, stranger) = (worker_of(&evals, "/work/evals"), worker_of(&elsewhere, "/work/elsewhere"));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    wait("the node, connected", SOON, || (member.get("nodes", json!({}))["nodes"][0]["connected"] == true).then_some(()));
    let mut client = as_thread(&hub, &worker, t0);
    let page = id_in(&command(&mut client, "sidebar_page.upsert", json!({ "slug": "leaderboard", "title": "Leaderboard", "html": PAGE })), "spg_");
    let put = |thread: &ThreadId, args: Value| {
        let (way, actor) = (hub.way.clone(), Actor::Thread { thread: thread.clone() });
        let mut whole = json!({ "page": page, "name": "scores" });
        whole.as_object_mut().unwrap().extend(args.as_object().unwrap().clone());
        tokio::spawn(async move { way.send(actor, None, "sidebar_page.dataset_put", whole, vec![]).await.map(|_| ()).map_err(|why| format!("{why:?}")) })
    };
    let kept_now = |member: &mut Client| read(member, "sidebar_page.dataset_get", json!({ "page": page, "name": "scores" }))["data"].clone();

    // Inline, a blank `path` and `attachment` beside it none at all.
    for (n, blank) in ["", "   "].into_iter().enumerate() {
        put(&worker, json!({ "data": [n], "path": blank, "attachment": blank })).await.unwrap().unwrap();
        assert_eq!(kept_now(&mut member), json!([n]));
    }
    // Refused before any machine is asked.
    let att = "att_01M9A5T4XQ0S44Q5BAK8ENDVZC";
    let hash = format!("sha256:{}", "ab".repeat(32));
    for (args, why) in [
        (json!({ "path": "out/scores.json", "data": [1] }), "give the dataset once"),
        (json!({ "path": "out/scores.json", "attachment": att }), "give the dataset once"),
        (json!({ "attachment": att, "data": [1] }), "give the dataset once"),
        (json!({ "path": "out/scores.json", "error": "timed out" }), "not both"),
        (json!({ "attachment": att, "error": "timed out" }), "not both"),
        (json!({ "path": "out/scores.json", "data_sha256": hash }), "the hub's to fill"),
        (json!({ "attachment": att, "data_sha256": hash }), "the hub's to fill"),
        (json!({ "path": "../../etc/passwd" }), "climb"),
        (json!({ "path": " " }), "send the dataset"),
        (json!({ "path": " ", "attachment": "" }), "send the dataset"),
    ] {
        let refused = put(&worker, args.clone()).await.unwrap().unwrap_err();
        assert!(refused.contains(why), "{args}: {refused}");
    }
    let refused = command_refused(&mut member, "sidebar_page.dataset_put", json!({ "page": page, "name": "scores", "path": "out/scores.json" }));
    assert!(refused.contains("a `path` is read from a thread's own folder"), "{refused}");
    // Not its View: as one not there, whatever it names.
    let mut said = Vec::new();
    for source in [json!({ "path": "out/scores.json" }), json!({ "path": "/etc/passwd" }), json!({ "attachment": att }), json!({ "data": [1] })] {
        said.push(put(&stranger, source).await.unwrap().unwrap_err());
    }
    assert!(said.iter().all(|why| why == &said[0] && why.contains("NotFound") && why.contains(&page)), "{said:?}");
    let until = std::time::Instant::now() + Duration::from_millis(800);
    while std::time::Instant::now() < until {
        if let Ok(frame) = node.next(Duration::from_millis(200)).await {
            assert!(read_order(&frame).is_none(), "no machine is asked for a file: {frame:?}");
        }
    }

    // From its file, by its path in the folder it works in.
    let sent = put(&worker, json!({ "path": " out/scores.json ", "error": " ", "stale_after_ms": 60000 }));
    let (_, order) = serve_file(&mut node, b"{\n  \"rows\": [1, 2, 3]\n}\n").await;
    assert_eq!((order.thread.as_ref(), order.path.as_str()), (Some(&worker), "/work/evals/out/scores.json"));
    sent.await.unwrap().unwrap();
    assert_eq!(kept_now(&mut member), json!({ "rows": [1, 2, 3] }));
    // Exactly 1 MiB, read in pieces.
    let most = format!("\"{}\"", "x".repeat(SIDEBAR_PAGE_DATASET_MOST - 2));
    let sent = put(&worker, json!({ "path": "out/most.json" }));
    let (pieces, _) = serve_file(&mut node, most.as_bytes()).await;
    sent.await.unwrap().unwrap();
    assert!(pieces > 1, "read in pieces: {pieces}");
    assert_eq!(kept_now(&mut member).as_str().map(str::len), Some(SIDEBAR_PAGE_DATASET_MOST - 2));

    // Over it, and what is no JSON: refused, the last good content kept.
    let over = format!("\"{}\"", "x".repeat(SIDEBAR_PAGE_DATASET_MOST - 1));
    for (bytes, why) in [(over.as_bytes(), "over the"), (&b"rows: [1]"[..], "is not JSON"), (&b"[1] [2]"[..], "is not JSON"), (&[b'"', 0xff, b'"'][..], "is not JSON"), (&b" null\n"[..], "holds only `null`")] {
        let sent = put(&worker, json!({ "path": "out/bad.json" }));
        serve_file(&mut node, bytes).await;
        let refused = sent.await.unwrap().unwrap_err();
        assert!(refused.contains(why) && refused.contains("out/bad.json"), "{why}: {refused}");
    }
    assert_eq!(kept_now(&mut member).as_str().map(str::len), Some(SIDEBAR_PAGE_DATASET_MOST - 2), "nothing refused was kept");
    // `null` inside a dataset is a value like any other.
    let sent = put(&worker, json!({ "path": "out/scores.json" }));
    serve_file(&mut node, b"[null]").await;
    sent.await.unwrap().unwrap();
    assert_eq!(kept_now(&mut member), json!([null]));
}

/// A View's dataset filled from a file the hub keeps (`attachment`), by the
/// rule a wiki's picture is made of one: any for the member; for a thread of
/// work only one carried into the View's own project, so none reaches a View
/// across a project's or a sealed compartment's wall, nor one of Home's; one
/// kept on another machine never. Each refused as one not kept, and the file
/// stays kept whatever came of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dataset_takes_a_kept_file_only_within_its_walls() {
    use pill_hub::attachments::{carry, keep_upload, own, recall, Stores, OWNER};
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, .. } = start("sidebar-pages-dataset-attachment", t0).await;
    let [open, other, client_a] = ["Open", "Other", "Client A"].map(|name| ProjectId::parse(&member.created("project.create", json!({ "name": name }))).unwrap());
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let [worker, insider] = [&open, &client_a].map(|project| member.created("thread.create", json!({ "project": project, "title": "Fills the board" })));
    let mut publish = |project: Value| {
        let mut args = json!({ "slug": "board", "title": "Board", "html": PAGE });
        args.as_object_mut().unwrap().extend(project.as_object().unwrap().clone());
        id_in(&command(&mut member, "sidebar_page.upsert", args), "spg_")
    };
    let (board, vaulted, home) = (publish(json!({ "project": open })), publish(json!({ "project": client_a })), publish(json!({ "home": true })));
    let mut outsider = as_thread(&hub, &ThreadId::parse(&worker).unwrap(), t0);
    let mut insider = as_thread(&hub, &ThreadId::parse(&insider).unwrap(), t0);
    let stores = Stores::under(&hub.config.data);
    let keep = |bytes: &[u8], into: &[&ProjectId]| {
        let id = keep_upload(&stores, bytes, Some("prs.json"), None, t0).unwrap().id;
        own(&stores.uploads, &id, OWNER);
        into.iter().for_each(|project| carry(&stores.uploads, &id, project));
        id
    };
    let put = |client: &mut Client, page: &str, id: &str| client.cmd("sidebar_page.dataset_put", json!({ "page": page, "name": "prs", "attachment": id }));
    let refused = |client: &mut Client, page: &str, id: &str| said_of(&put(client, page, id).unwrap_err()).replace(id, "<att>");
    let mut kept_now = |page: &str| read(&mut member, "sidebar_page.dataset_get", json!({ "page": page, "name": "prs" }))["data"].clone();
    let none = refused(&mut outsider, &board, "att_01M9A5T4XQ0S44Q5BAK8ENDVZC");
    assert!(none.contains("no file is kept under that id for you to use"), "{none}");

    // Carried into its project: taken, and still kept to be used again.
    let mine = keep(br#"{ "open": [101, 102] }"#, &[&open]);
    for _ in 0..2 {
        put(&mut outsider, &board, mine.as_str()).unwrap();
        assert_eq!(kept_now(&board), json!({ "open": [101, 102] }));
        assert!(recall(&stores.uploads, &mine).is_some(), "never let go so");
    }
    // Carried nowhere, into another project or across the wall: as not kept.
    let (loose, theirs, secret) = (keep(b"[1]", &[]), keep(b"[2]", &[&other]), keep(b"[3]", &[&client_a]));
    for id in [&loose, &theirs, &secret] {
        assert_eq!(refused(&mut outsider, &board, id.as_str()), none, "{id}");
    }
    for id in [&loose, &theirs, &mine] {
        assert_eq!(refused(&mut insider, &vaulted, id.as_str()), none, "{id} into the sealed project");
    }
    put(&mut insider, &vaulted, secret.as_str()).unwrap();
    assert_eq!(kept_now(&vaulted), json!([3]));
    // On Home's View, whose project no file is carried into.
    assert_eq!(refused(&mut outsider, &home, mine.as_str()), none);
    // A View it may not touch is what it hears of, never the file.
    let (kept, unkept) = (refused(&mut outsider, &vaulted, mine.as_str()), refused(&mut outsider, &vaulted, "att_01M9A5T4XQ0S44Q5BAK8ENDVZC"));
    assert_eq!(kept, unkept);
    assert!(!kept.contains("no file is kept"), "{kept}");
    // Kept on another machine: as not kept.
    let away = keep(b"[4]", &[&open]);
    let index = stores.uploads.join(".index").join(format!("{away}.json"));
    let mut meta: Value = serde_json::from_slice(&std::fs::read(&index).unwrap()).unwrap();
    meta["runs_at"] = json!(format!("node:{}", IdGen::new().id::<NodeId>(1)));
    std::fs::write(&index, meta.to_string()).unwrap();
    assert_eq!(refused(&mut outsider, &board, away.as_str()), none);
    // Over 1 MiB, no JSON, or only `null`: said so, and kept to be tried
    // again.
    let over = keep(format!("\"{}\"", "x".repeat(SIDEBAR_PAGE_DATASET_MOST - 1)).as_bytes(), &[&open]);
    let (words, null) = (keep(b"open: 101", &[&open]), keep(b"null", &[&open]));
    for (id, why) in [(&over, "over the 1 MiB"), (&words, "is not JSON"), (&null, "holds only `null`")] {
        let said = refused(&mut outsider, &board, id.as_str());
        assert!(said.contains(why) && said.contains("prs.json"), "{said}");
        assert!(recall(&stores.uploads, id).is_some());
    }
    assert_eq!(kept_now(&board), json!({ "open": [101, 102] }), "nothing refused was kept");

    // The member's own, carried nowhere, onto any View of his.
    drop(kept_now);
    for page in [&board, &vaulted, &home] {
        put(&mut member, page, loose.as_str()).unwrap();
        assert_eq!(read(&mut member, "sidebar_page.dataset_get", json!({ "page": page, "name": "prs" }))["data"], json!([1]));
    }
    assert!(recall(&stores.uploads, &loose).is_some());
}

/// What a refusal says, in words.
fn said_of(refused: &Value) -> String {
    refused["error"].as_str().map(str::to_owned).unwrap_or_else(|| refused.to_string())
}

/// A View's own icon, from its thread to the record: a brand there is, a
/// file read in the thread's folder (an SVG kept as its shapes alone, a
/// picture kept as an icon's is), a picture the hub keeps, or an SVG said
/// outright; and none that is not there, runs anything or is no icon. The
/// member has no folder to read a file from.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_gives_its_view_a_brand_a_file_or_an_svg_and_nothing_that_runs() {
    use pill_hub::pictures::{base64_encode, Pictures};
    use pill_proto::wire::{FilePiece, NodeFrame};
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, .. } = start_with("sidebar-pages-icon", t0, Some("sidebar_view_badges")).await;
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    member.done("node.pair", json!({ "id": node_id, "name": "the studio", "public_key": pill_hub::keys::digest(key) }));
    let project = member.created("project.create", json!({ "name": "Open source" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Triages", "folder": "/work/triage" }))).unwrap();
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    wait("the node, connected", SOON, || (member.get("nodes", json!({}))["nodes"][0]["connected"] == true).then_some(()));
    let mut client = as_thread(&hub, &worker, t0);
    let own = || {
        let record = hub.record.clone();
        async move { record.read(|store| store.all::<SidebarPage>()).await.unwrap().remove(0).icon_custom }
    };

    let guide = read(&mut client, "sidebar_page.guide", json!({}));
    let brands: Vec<&str> = guide["brand_icons"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(brands.contains(&"github") && brands.contains(&"x"), "{brands:?}");

    let made = command(&mut client, "sidebar_page.upsert", json!({ "slug": "prs", "title": "Open PRs", "icon": "git-pull-request", "custom_icon": { "kind": "brand", "brand": "github" }, "html": PAGE }));
    let page = id_in(&made, "spg_");
    assert_eq!(own().await, Some(SidebarPageCustomIcon::Brand { brand: "github".into() }));

    // Refused before any machine is asked, and nothing of the View changes.
    for (icon, why) in [
        (json!({ "kind": "brand", "brand": "no-such-brand" }), "there is no brand icon"),
        (json!({ "kind": "picture", "at": format!("sha256:{}", "ab".repeat(32)) }), "no picture is kept there"),
        (json!({ "kind": "svg", "svg": "<svg><script>alert(1)</script></svg>" }), "is not a shape an icon draws"),
        (json!({ "kind": "svg", "svg": "<svg onload='alert(1)'><path d='M0 0'/></svg>" }), "may not carry"),
        (json!({ "kind": "file", "path": "../../etc/passwd" }), "climb"),
        (json!({ "kind": "file", "path": " " }), "name the icon's file"),
    ] {
        let refused = command_refused(&mut client, "sidebar_page.update_meta", json!({ "page": page, "custom_icon": icon }));
        assert!(refused.contains(why), "{icon}: {refused}");
    }
    let refused = command_refused(&mut member, "sidebar_page.update_meta", json!({ "page": page, "custom_icon": { "kind": "file", "path": "icon.svg" } }));
    assert!(refused.contains("read from a thread's own folder"), "{refused}");
    assert_eq!(own().await, Some(SidebarPageCustomIcon::Brand { brand: "github".into() }));

    let socket = hub.config.socket.clone();
    let wear = |path: &str| {
        let (socket, token) = (socket.clone(), hub.tokens.for_thread(&worker, t0).unwrap());
        let args = json!({ "page": page, "custom_icon": { "kind": "file", "path": path } });
        tokio::task::spawn_blocking(move || Client::connect(&socket, json!({ "kind": "thread", "token": token })).cmd("sidebar_page.update_meta", args))
    };
    async fn serve(node: &mut StandIn, bytes: &[u8], size: u64) -> String {
        let order = node.until("the icon's file, read on the node", read_order).await;
        node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), size, base64: Some(base64_encode(bytes)), length: bytes.len() as u64, ..FilePiece::default() })).await;
        order.path
    }

    // An SVG file: in its folder, kept as its shapes.
    let pending = wear("art/mark.svg");
    let drawn = b"<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\"><title>Mark</title><path d=\"M2 2h12v12z\" fill=\"#0A66C2\"/></svg>";
    assert_eq!(serve(&mut node, drawn, drawn.len() as u64).await, "/work/triage/art/mark.svg");
    pending.await.unwrap().expect("an SVG file");
    assert_eq!(own().await, Some(SidebarPageCustomIcon::Svg { svg: "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\"><path d=\"M2 2h12v12z\" fill=\"#0A66C2\"/></svg>".into() }));

    // A picture: kept by its hash, whatever its name says.
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend([7u8; 40]);
    let pending = wear("art/mark.bin");
    serve(&mut node, &png, png.len() as u64).await;
    pending.await.unwrap().expect("a picture file");
    let at = Pictures::at_of(&png);
    assert_eq!(own().await, Some(SidebarPageCustomIcon::Picture { at: at.clone() }));
    // Kept now, so named outright too.
    command(&mut client, "sidebar_page.update_meta", json!({ "page": page, "custom_icon": { "kind": "none" } }));
    assert_eq!(own().await, None);
    command(&mut client, "sidebar_page.update_meta", json!({ "page": page, "custom_icon": { "kind": "picture", "at": at } }));

    // Files that are no icon: one that runs, one that is neither, one too large.
    for (path, bytes, size, why) in [
        ("art/evil.svg", &b"<svg><image href=\"https://example.com/a.png\"/></svg>"[..], None, "is not a shape an icon draws"),
        ("notes.txt", &b"hello"[..], None, "a picture is a PNG"),
        ("art/huge.png", &png[..], Some(PICTURE_MOST + 1), "over the"),
    ] {
        let pending = wear(path);
        serve(&mut node, bytes, size.unwrap_or(bytes.len() as u64)).await;
        let refused = said_of(&pending.await.unwrap().unwrap_err());
        assert!(refused.contains(why), "{path}: {refused}");
    }
    assert_eq!(own().await, Some(SidebarPageCustomIcon::Picture { at }));
}

/// A View sets its own badge through its bridge, as itself; never another
/// View's, never one that says nothing it may say. An agent sets it with a
/// tool of its own. On a hub that does not offer badges the guide says
/// nothing of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_view_badges_its_own_row_alone_through_its_bridge() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, owner } = start_with("sidebar-pages-badge", t0, Some("sidebar_view_badges")).await;
    let project = member.created("project.create", json!({ "name": "Open source" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Triages" }))).unwrap();
    let mut client = as_thread(&hub, &worker, t0);
    let mut view = |slug: &str| SidebarPageId::parse(&id_in(&command(&mut client, "sidebar_page.upsert", json!({ "slug": slug, "title": slug, "html": PAGE })), "spg_")).unwrap();
    let (prs, other) = (view("prs"), view("other"));
    let badge_of = |page: &SidebarPageId| {
        let (record, page) = (hub.record.clone(), page.clone());
        async move { record.read(move |store| store.find::<SidebarPage>(page.as_str())).await.unwrap().unwrap().badge }
    };
    let call = |args: Value| json!({ "page": prs, "version": 1, "tool": "sidebar_page.badge_set", "args": args });

    let set = read(&mut member, "sidebar_page.call", call(json!({ "badge": { "count": 4, "label": "Pull requests to decide" } })));
    assert_eq!(set["via"], "via page \"prs\" v1", "{set}");
    assert_eq!(badge_of(&prs).await, Some(SidebarPageBadge { count: Some(4), label: Some("Pull requests to decide".into()), ..Default::default() }));
    let events = hub.record.read({ let page = prs.clone(); move |store| store.events_of(&RowRef::new(RowKind::SidebarPage, page.to_string()), EventKind::SidebarPageBadgeSet) }).await.unwrap();
    assert_eq!((events.len(), &events[0].detail["by"]), (1, &json!({ "kind": "page", "page": prs, "member": owner })), "as the View, never as him");

    // Another View is not there to it, and a badge it may not wear is refused.
    let why = read_refused(&mut member, "sidebar_page.call", call(json!({ "page": other, "badge": { "count": 9 } })));
    assert!(why.contains(other.as_str()) && badge_of(&other).await.is_none(), "{why}");
    let why = read_refused(&mut member, "sidebar_page.call", call(json!({ "badge": { "count": 2, "tone": "neutral", "icon": "inbox" } })));
    assert!(why.contains("a count alone"), "{why}");
    // Nor may it give itself another name or icon.
    let why = read_refused(&mut member, "sidebar_page.call", json!({ "page": prs, "version": 1, "tool": "sidebar_page.update_meta", "args": { "page": prs, "custom_icon": { "kind": "brand", "brand": "github" } } }));
    assert!(why.contains("does not send"), "{why}");

    read(&mut member, "sidebar_page.call", call(json!({})));
    assert_eq!(badge_of(&prs).await, None, "cleared");
    command(&mut client, "sidebar_page.badge_set", json!({ "page": prs, "badge": { "count": 12, "tone": "neutral" } }));
    assert_eq!(badge_of(&prs).await, Some(SidebarPageBadge { tone: SidebarPageBadgeTone::Neutral, count: Some(12), ..Default::default() }));

    let Started { _scratch: _other, hub: plain, member: mut plain_member, .. } = start_with("sidebar-pages-no-badge", t0, Some("-sidebar_view_badges")).await;
    let guide = read(&mut plain_member, "sidebar_page.guide", json!({}));
    assert!(guide.get("brand_icons").is_none() && !guide.to_string().contains("badge"), "a hub told to leave them out says nothing of badges");
    drop(plain);
}

/// Nothing is read, looked for or kept for a View's icon before its sender
/// may touch the View, and nothing a refused command brought is left: a
/// worker of another project hears of the View alone, as one not there,
/// whatever icon it names; a contact's conversation is refused outright; and
/// a picture read for a change the record then refuses goes again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_icon_is_read_and_kept_only_for_one_who_may_change_the_view() {
    use pill_hub::pictures::{base64_encode, Pictures};
    use pill_proto::wire::{FilePiece, NodeFrame};
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, owner } = start_with("sidebar-pages-icon-walls", t0, Some("sidebar_view_badges")).await;
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    member.done("node.pair", json!({ "id": node_id, "name": "the studio", "public_key": pill_hub::keys::digest(key) }));
    let project = member.created("project.create", json!({ "name": "Open source" }));
    let elsewhere = member.created("project.create", json!({ "name": "Elsewhere" }));
    let mut worker_of = |project: &str, folder: &str| ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Triages", "folder": folder }))).unwrap();
    let (worker, stranger) = (worker_of(&project, "/work/triage"), worker_of(&elsewhere, "/work/elsewhere"));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    wait("the node, connected", SOON, || (member.get("nodes", json!({}))["nodes"][0]["connected"] == true).then_some(()));
    let mut client = as_thread(&hub, &worker, t0);
    let mut publish = |slug: &str| id_in(&command(&mut client, "sidebar_page.upsert", json!({ "slug": slug, "title": slug, "html": PAGE })), "spg_");
    let (page, _other) = (publish("prs"), publish("taken"));
    let pictures = Pictures::new(hub.config.data.join("pictures"));
    let picture = |fill: u8| [&b"\x89PNG\r\n\x1a\n"[..], &[fill; 40]].concat();
    let kept = pictures.put(&picture(1)).unwrap().0;
    let send = |thread: &ThreadId, name: &'static str, args: Value| {
        let (way, actor) = (hub.way.clone(), Actor::Thread { thread: thread.clone() });
        tokio::spawn(async move { way.send(actor, None, name, args, vec![]).await.map(|_| ()).map_err(|why| format!("{why:?}")) })
    };

    // Not its View: the same words for a picture kept and one not, and no
    // machine asked for a file.
    let mut said = Vec::new();
    for icon in [json!({ "kind": "picture", "at": kept }), json!({ "kind": "picture", "at": Pictures::at_of(&picture(2)) }), json!({ "kind": "file", "path": "mark.png" }), json!({ "kind": "brand", "brand": "no-such-brand" })] {
        for name in ["sidebar_page.update_meta", "sidebar_page.upsert"] {
            said.push(send(&stranger, name, json!({ "page": page, "custom_icon": icon })).await.unwrap().unwrap_err());
        }
    }
    assert!(said.iter().all(|why| why == &said[0] && why.contains("NotFound") && why.contains(&page)), "{said:?}");
    // Nor a sidebar that is not its own.
    let why = send(&stranger, "sidebar_page.upsert", json!({ "project": project, "slug": "mine", "title": "Mine", "html": PAGE, "custom_icon": { "kind": "file", "path": "mark.png" } })).await.unwrap().unwrap_err();
    assert!(why.contains("its own project"), "{why}");

    // A contact's conversation, on a machine of its own: refused before its file is read.
    let maya = member.created("contact.add", json!({ "name": "Maya" }));
    let theirs: ThreadCreate = serde_json::from_value(json!({ "title": "Maya", "folder": "/work/maya", "origin": { "kind": "channel", "channel": "imessage", "contact": maya } })).unwrap();
    let contact: ThreadId = made(&apply(&hub, "maya", Actor::Hub, Command::ThreadCreate(theirs)).await);
    for args in [json!({ "page": page, "custom_icon": { "kind": "file", "path": "mark.png" } }), json!({ "page": page, "custom_icon": { "kind": "picture", "at": kept } })] {
        let why = send(&contact, "sidebar_page.update_meta", args).await.unwrap().unwrap_err();
        assert!(why.contains("a contact's conversation makes and reads no sidebar pages"), "{why}");
    }
    let until = std::time::Instant::now() + Duration::from_millis(800);
    while std::time::Instant::now() < until {
        if let Ok(frame) = node.next(Duration::from_millis(200)).await {
            assert!(read_order(&frame).is_none(), "no machine is asked for a file: {frame:?}");
        }
    }

    // Its own View, a picture read, then refused for a slug that is taken:
    // the picture goes again. Sent rightly, it stays, there as the row says so.
    let new = picture(3);
    let at = Pictures::at_of(&new);
    for (slug, taken) in [("taken", false), ("prs-2", true)] {
        let sent = send(&worker, "sidebar_page.update_meta", json!({ "page": page, "slug": slug, "custom_icon": { "kind": "file", "path": "mark.png" } }));
        let order = node.until("the icon's file, read on the node", read_order).await;
        node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), size: new.len() as u64, base64: Some(base64_encode(&new)), length: new.len() as u64, ..FilePiece::default() })).await;
        let answer = sent.await.unwrap();
        assert_eq!((answer.is_ok(), pictures.get(&at).is_some()), (taken, taken), "{slug}: {answer:?}");
    }
    let row = { let id = SidebarPageId::parse(&page).unwrap(); hub.record.read(move |store| store.find::<SidebarPage>(id.as_str())).await.unwrap().unwrap() };
    assert_eq!((row.icon_custom, row.slug.as_str()), (Some(SidebarPageCustomIcon::Picture { at }), "prs-2"));
    assert!(pictures.get(&kept).is_some());
    drop(owner);
}

/// A thread kept in an Isolated VM, and one in a cloud sandbox, sets the
/// badge of its own project's View as any worker does (it runs nothing);
/// another project's is not there to it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contained_thread_badges_its_own_projects_view_alone() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, owner } = start_with("sidebar-pages-badge-contained", t0, Some("sidebar_view_badges")).await;
    let me = Actor::Member { member: owner.clone() };
    let node = member.created("node.pair", json!({ "name": "Studio", "public_key": format!("sha256:{}", "c".repeat(64)) }));
    let provider: SandboxProviderAdd = serde_json::from_value(json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key" })).unwrap();
    apply(&hub, "provider", me.clone(), Command::SandboxProviderAdd(provider)).await;
    let provider = hub.record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().sandbox_providers[0].id.clone();
    let (project, elsewhere) = (member.created("project.create", json!({ "name": "Open source" })), member.created("project.create", json!({ "name": "Elsewhere" })));
    let mut view = |project: &str| id_in(&command(&mut member, "sidebar_page.upsert", json!({ "project": project, "slug": "prs", "title": "Open PRs", "html": PAGE })), "spg_");
    let (own, other) = (view(&project), view(&elsewhere));
    let badge_of = |page: &str| {
        let (record, page) = (hub.record.clone(), page.to_owned());
        async move { record.read(move |store| store.find::<SidebarPage>(&page)).await.unwrap().unwrap().badge }
    };
    for (count, kind, target) in [(3, "vm", format!("vm:{node}")), (5, "sandbox", format!("sandbox:{provider}"))] {
        // Aimed at its sandbox from the start: one given a place has none of its own.
        let made_in = if kind == "sandbox" { json!({ "project": project, "title": kind, "target": target }) } else { json!({ "project": project, "title": kind }) };
        let made_in: ThreadCreate = serde_json::from_value(made_in).unwrap();
        let thread: ThreadId = made(&apply(&hub, kind, me.clone(), Command::ThreadCreate(made_in)).await);
        let begun = TurnBegun { thread: thread.clone(), person_waiting: false, node: (kind == "vm").then(|| NodeId::parse(&node).unwrap()), sandbox_provider: (kind == "sandbox").then(|| provider.clone()), sandbox_workspace: None, in_vm: kind == "vm" };
        apply(&hub, &format!("{kind}-begun"), Actor::Hub, Command::HubTurnBegun(begun)).await;
        let (row, kept) = {
            let id = thread.clone();
            hub.record
                .read(move |store| {
                    let row = store.find::<Thread>(id.as_str())?.unwrap();
                    let kept = store.thread_kept(&row)?;
                    Ok((row, kept))
                })
                .await
                .unwrap()
        };
        let expected = if kind == "vm" { pill_record::Kept::Vm } else { pill_record::Kept::Sandbox };
        assert_eq!(kept, Some(expected), "kept off the machine as {target} is: {row:?}");
        let send = |page: &str| hub.way.send(Actor::Thread { thread: thread.clone() }, None, "sidebar_page.badge_set", json!({ "page": page, "badge": { "count": count } }), vec![]);
        send(&own).await.unwrap_or_else(|why| panic!("{kind}: {why:?}"));
        assert_eq!(badge_of(&own).await.and_then(|badge| badge.count), Some(count), "{kind}");
        let why = format!("{:?}", send(&other).await.unwrap_err());
        assert!(why.contains("NotFound") && why.contains(&other) && badge_of(&other).await.is_none(), "{kind}: {why}");
    }
}

/// Kit 3, on a hub told to offer it: each version is stamped with the kit it
/// needs, never the hub's newest, and a revert brings the version's own back.
/// `kit` itself is refused from a thread.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sidebar_page_is_stamped_with_the_kit_it_needs_where_kit_3_is_offered() {
    let Started { _scratch, hub, mut member, owner } = start_with("sidebar-page-kits", 1_900_000_000_000, Some("views_kit_3")).await;
    let me = Actor::Member { member: owner.clone() };
    let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let worker: ThreadId = made(&apply(&hub, "worker", me, Command::ThreadCreate(thread_in(&launch, "Builds the board"))).await);
    let mut client = as_thread(&hub, &worker, 1_900_000_000_000);
    assert_eq!(read(&mut client, "sidebar_page.guide", json!({}))["kit"], 3);

    let row = |page: SidebarPageId| async { hub.record.read(move |store| store.find::<SidebarPage>(page.as_str())).await.unwrap().unwrap() };
    let published = command(&mut client, "sidebar_page.upsert", json!({ "slug": "board", "title": "Board", "html": PAGE }));
    let page = SidebarPageId::parse(&id_in(&published, "spg_")).unwrap();
    assert_eq!(row(page.clone()).await.kit_version, 2, "a kit 2 page on a kit 3 hub");
    let refused = command_refused(&mut client, "sidebar_page.upsert", json!({ "page": page, "html": PAGE, "kit": 3 }));
    assert!(refused.contains("publish without `kit`"), "{refused}");

    let workbench = PAGE.replace("class=\"u-page\"", "class=\"u-page u-wb\"");
    assert_ne!(workbench, PAGE);
    command(&mut client, "sidebar_page.upsert", json!({ "page": page, "html": workbench }));
    assert_eq!(row(page.clone()).await.kit_version, 3);
    // Other slots on the bundle it has: that bundle's kit still.
    command(&mut client, "sidebar_page.upsert", json!({ "page": page, "contracts": [{ "slot": "rows", "contract": "work.items@1" }] }));
    let now = row(page.clone()).await;
    assert_eq!((now.version, now.kit_version), (3, 3));
    command(&mut client, "sidebar_page.revert", json!({ "page": page, "version": 1 }));
    let now = row(page).await;
    assert_eq!((now.kit_version, now.versions.iter().map(|v| v.kit_version).collect::<Vec<_>>()), (2, vec![Some(2), Some(3), Some(3), Some(2)]));
}

/// A web page opened from a View: said in the welcome and the guide only by a
/// hub told to offer it, by its own name; and every screen reads who publishes
/// the View, which is what a site allowed for good is held to.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_view_opens_web_pages_only_where_the_hub_says_so() {
    for (told, offered) in [("views_kit_3", false), ("views_kit_3,view_open_links", true)] {
        let Started { _scratch, hub, mut member, owner } = start_with("sidebar-page-links", 1_900_000_000_000, Some(told)).await;
        assert_eq!(hub.way.offers_feature("view_open_links"), offered, "{told}");
        let me = Actor::Member { member: owner.clone() };
        let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
        let worker: ThreadId = made(&apply(&hub, "worker", me, Command::ThreadCreate(thread_in(&launch, "Builds the board"))).await);
        let mut client = as_thread(&hub, &worker, 1_900_000_000_000);
        let guide = read(&mut client, "sidebar_page.guide", json!({}))["guide"].as_str().unwrap().to_owned();
        assert_eq!((guide.contains("kind: \"url\""), guide.contains("never a web page")), (offered, !offered), "{told}");
        let published = command(&mut client, "sidebar_page.upsert", json!({ "slug": "board", "title": "Board", "html": PAGE }));
        let page = id_in(&published, "spg_");
        let row = read(&mut client, "sidebar_page.read", json!({ "page": page }));
        assert_eq!(row["author"], json!({ "by": { "kind": "thread", "thread": worker }, "since": 1 }), "{row}");
    }
}

/// `PAGE`, with a settings block of these controls before it.
fn page_with(controls: Value) -> String {
    format!("<script type=\"application/json\" id=\"pill-customize\">{}</script>{PAGE}", json!({ "v": 1, "live": true, "controls": controls }))
}

fn start_control(id: &str, options: &[&str], was: &[&str]) -> Value {
    let mut control = json!({ "id": id, "at": "show", "type": "choice", "label": "Opens on", "options": options.iter().map(|o| [o, o]).collect::<Vec<_>>(), "default": options[0] });
    if !was.is_empty() {
        control["was"] = json!(was);
    }
    control
}

/// A View's settings, end to end where the hub offers them: read from its
/// live bundle, changed by the member and by an agent's tool with no new
/// version, held to what each takes, kept through an update that renames one
/// or drops an option, and never changed by the View's own code.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_views_settings_are_read_from_its_bundle_and_changed_without_an_edit() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, .. } = start_with("sidebar-pages-customize", t0, Some("view_customize")).await;
    assert!(hub.way.offers_feature("view_customize"));
    let project = member.created("project.create", json!({ "name": "Open source" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Builds" }))).unwrap();
    let mut client = as_thread(&hub, &worker, t0);
    let columns = json!({ "id": "columns", "at": "layout", "type": "set", "order": true, "label": "Columns", "options": [["checks", "Checks"], ["owner", "Owner"]], "default": ["checks"] });
    let controls = json!([start_control("tab", &["all", "proof"], &[]), columns]);
    let page = id_in(&command(&mut client, "sidebar_page.upsert", json!({ "slug": "prs", "title": "PRs", "html": page_with(controls.clone()) })), "spg_");
    let row = || {
        let (record, page) = (hub.record.clone(), page.clone());
        async move { record.read(move |store| store.find::<SidebarPage>(&page)).await.unwrap().unwrap() }
    };
    let read_it = |client: &mut Client| read(client, "sidebar_page.read", json!({ "page": page }));

    let said = read_it(&mut client);
    assert_eq!(said["customize"], json!({ "controls": controls, "values": {}, "rev": 0 }), "{said}");
    assert!(said.get("custom").is_none() && said.get("custom_rev").is_none(), "{said}");
    let made = row().await;

    // An agent's, then the member's: one setup, seen by both.
    command(&mut client, "sidebar_page.customize", json!({ "page": page, "set": { "columns": ["owner", "checks"] } }));
    command(&mut member, "sidebar_page.customize", json!({ "page": page, "set": { "tab": "proof" }, "expected_rev": 1 }));
    for who in [&mut client, &mut member] {
        let said = &read_it(who)["customize"];
        assert_eq!((&said["values"], &said["rev"]), (&json!({ "columns": ["owner", "checks"], "tab": "proof" }), &json!(2)));
    }
    let now = row().await;
    assert_eq!(SidebarPage { custom: None, custom_rev: 0, rev: made.rev, ..now }, made, "no version, no history, not updated");

    // Held to the live block, in words that say what it takes.
    for (args, why) in [
        (json!({ "set": { "tab": "late" } }), "the setting `tab` takes one of `all`, `proof`"),
        (json!({ "set": { "columns": ["checks", "checks"] } }), "each once"),
        (json!({ "set": { "sort": "age" } }), "this View has no setting `sort`: it has `tab`, `columns`"),
        (json!({ "set": { "Sort by": null } }), "this View has no setting `Sort by`"),
        (json!({ "set": { "tab": "all" }, "expected_rev": 1 }), "at revision 2, not 1"),
        (json!({}), "say what to change"),
    ] {
        let mut args = args;
        args["page"] = json!(page);
        for who in [&mut client, &mut member] {
            let refused = command_refused(who, "sidebar_page.customize", args.clone());
            assert!(refused.contains(why), "{args}: {refused}");
        }
    }

    // The View's own code reads them and never chooses: refused by its
    // bridge, under either name.
    for tool in ["sidebar_page.customize", "sidebar_page_customize"] {
        let refused = read_refused(&mut member, "sidebar_page.call", json!({ "page": page, "version": 1, "tool": tool, "args": { "page": page, "set": { "tab": "all" } } }));
        assert!(refused.contains("does not send"), "{refused}");
    }
    assert_eq!(row().await.custom.unwrap().rev, 2);

    // An update renames one and drops an option of the other: the first
    // holds under its new id, the other keeps what is left, and the record
    // still has both as they were chosen.
    let renamed = json!([start_control("start", &["all", "proof"], &["tab"]), { "id": "columns", "at": "layout", "type": "set", "label": "Columns", "options": [["checks", "Checks"]], "default": [] }]);
    command(&mut client, "sidebar_page.upsert", json!({ "page": page, "html": page_with(renamed) }));
    assert_eq!(read_it(&mut client)["customize"]["values"], json!({ "columns": ["checks"], "start": "proof" }));
    assert_eq!(json!(row().await.custom.unwrap().values), json!({ "columns": ["owner", "checks"], "tab": "proof" }));
    // An earlier version is read with its own settings.
    let first = read(&mut client, "sidebar_page.read", json!({ "page": page, "version": 1 }));
    assert_eq!(first["customize"]["values"], json!({ "columns": ["owner", "checks"], "tab": "proof" }), "{first}");
    // Put back by its new id, it is put back whole.
    command(&mut member, "sidebar_page.customize", json!({ "page": page, "set": { "start": null } }));
    assert_eq!(json!(row().await.custom.unwrap().values), json!({ "columns": ["owner", "checks"] }));

    // With no block there are none to change; what was chosen is let go of
    // by name, or all at once.
    command(&mut client, "sidebar_page.upsert", json!({ "page": page, "html": PAGE }));
    assert_eq!(read_it(&mut client)["customize"], json!({ "controls": [], "values": {}, "rev": 3 }));
    let refused = command_refused(&mut client, "sidebar_page.customize", json!({ "page": page, "set": { "tab": "all" } }));
    assert!(refused.contains("this View has no settings"), "{refused}");
    command(&mut client, "sidebar_page.customize", json!({ "page": page, "clear": true }));
    assert_eq!(row().await.custom, None);
    // Put back, what they are at is still said, to change them from.
    assert_eq!(read_it(&mut client)["customize"], json!({ "controls": [], "values": {}, "rev": 4 }));
    let refused = command_refused(&mut client, "sidebar_page.customize", json!({ "page": page, "set": { "tab": null }, "expected_rev": 0 }));
    assert!(refused.contains("at revision 4, not 0"), "{refused}");

    // A bad block is never published, and says which of its settings is wrong.
    let refused = command_refused(&mut client, "sidebar_page.upsert", json!({ "page": page, "html": page_with(json!([{ "id": "start", "at": "top" }])) }));
    assert!(refused.contains("[customize] `start: `at` is show, layout or badge`"), "{refused}");

    // Another project's thread hears of the View alone, as one not there.
    let elsewhere = member.created("project.create", json!({ "name": "Elsewhere" }));
    let stranger = ThreadId::parse(&member.created("thread.create", json!({ "project": elsewhere, "title": "Looks" }))).unwrap();
    let refused = command_refused(&mut as_thread(&hub, &stranger, t0), "sidebar_page.customize", json!({ "page": page, "set": { "tab": "late" } }));
    assert!(refused.contains(&page) && !refused.contains("setting"), "{refused}");
    // A pin has none.
    command(&mut member, "wiki.write", json!({ "project": project, "slug": "spec", "title": "Spec", "summary": "The spec", "body": "Words." }));
    let doc = id_in(&read(&mut member, "wiki.read", json!({ "project": project, "slug": "spec" })), "wk_");
    let pinned = id_in(&command(&mut member, "sidebar_page.upsert", json!({ "project": project, "wiki_page": doc })), "spg_");
    let refused = command_refused(&mut member, "sidebar_page.customize", json!({ "page": pinned, "clear": true }));
    assert!(refused.contains("does not support settings"), "{refused}");
    assert!(read(&mut member, "sidebar_page.read", json!({ "page": pinned })).get("customize").is_none());
}

/// The app sends a command again under its own id when the answer was lost.
/// The first changed what is chosen, and the second is still the same
/// command: answered as the first was, and changing nothing. A renamed
/// setting's value moves to its new id with any change, never kept twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_of_a_views_settings_sent_twice_is_one_change() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, .. } = start_with("sidebar-pages-customize-twice", t0, Some("view_customize")).await;
    let project = member.created("project.create", json!({ "name": "Open source" }));
    let text = |id: &str, was: &[&str]| json!({ "id": id, "at": "show", "type": "text", "label": "Notes", "default": "", "was": was });
    let before = json!([start_control("tab", &["all", "proof"], &[]), start_control("sort", &["age", "name"], &[]), text("notes", &[])]);
    let after = json!([start_control("start", &["all", "proof"], &["tab"]), text("memo", &["notes"])]);
    let long = |c: &str| c.repeat(5 * 1024);
    // What was chosen of the version before, a change, and what is kept then.
    let cases = [
        ("a renamed one put back", json!({ "tab": "proof" }), json!({ "start": null }), json!({})),
        ("by its earlier id", json!({ "tab": "proof" }), json!({ "tab": null }), json!({})),
        ("a dropped one let go of", json!({ "sort": "name" }), json!({ "sort": null }), json!({})),
        ("the same value under its earlier id", json!({ "tab": "proof" }), json!({ "tab": "proof" }), json!({ "start": "proof" })),
        ("a long one, renamed", json!({ "notes": long("a") }), json!({ "memo": long("b") }), json!({ "memo": long("b") })),
    ];
    for (n, (name, chosen, set, kept)) in cases.into_iter().enumerate() {
        let page = id_in(&command(&mut member, "sidebar_page.upsert", json!({ "project": project, "slug": format!("prs-{n}"), "title": "PRs", "html": page_with(before.clone()) })), "spg_");
        let row = || {
            let (record, page) = (hub.record.clone(), page.clone());
            async move { record.read(move |store| store.find::<SidebarPage>(&page)).await.unwrap().unwrap() }
        };
        command(&mut member, "sidebar_page.customize", json!({ "page": page, "set": chosen }));
        command(&mut member, "sidebar_page.upsert", json!({ "page": page, "html": page_with(after.clone()) }));
        let send = json!({ "do": "command", "id": format!("customize-{n}"), "name": "sidebar_page.customize", "args": { "page": page, "set": set, "expected_rev": 1 } });
        let first = member.ask(send.clone());
        assert_eq!(first["ok"], true, "{name}: {first}");
        let now = row().await;
        assert_eq!((json!(now.custom.as_ref().map(|custom| custom.values.clone()).unwrap_or_default()), now.customized_rev()), (kept, 2), "{name}");
        let again = member.ask(send);
        assert_eq!(again["ok"], true, "{name}, sent again: {again}");
        assert_eq!(again["result"]["output"], first["result"]["output"], "{name}");
        assert_eq!(row().await, now, "{name}: changed once");
    }

    // Its bundle gone from the hub, which settings it has is not known: a
    // read says none of them, rather than that it has none, and a change is
    // told why it cannot be made.
    let page = id_in(&command(&mut member, "sidebar_page.upsert", json!({ "project": project, "slug": "lost", "title": "Lost", "html": page_with(before) })), "spg_");
    command(&mut member, "sidebar_page.customize", json!({ "page": page, "set": { "tab": "proof" } }));
    std::fs::remove_dir_all(hub.config.data.join("sidebar_pages").join("bundles")).unwrap();
    let said = read(&mut member, "sidebar_page.read", json!({ "page": page }));
    assert!(said.get("customize").is_none() && said["custom"]["values"]["tab"] == "proof", "{said}");
    let refused = command_refused(&mut member, "sidebar_page.customize", json!({ "page": page, "set": { "tab": "all" } }));
    assert!(refused.contains("bundle is not kept on this hub"), "{refused}");
}

/// A setting chosen on the newest version, the View brought back to one that
/// called it otherwise, and chosen again there: updated once more, the later
/// choice holds, never the one before it, whether it was a value or a reset
/// to its default. The other way round is alike.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_later_choice_of_a_renamed_setting_holds_after_a_revert_and_an_update() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, mut member, .. } = start_with("sidebar-pages-customize-order", t0, Some("view_customize")).await;
    let project = member.created("project.create", json!({ "name": "Open source" }));
    let options = ["all", "proof", "late"];
    let (older, newer) = (page_with(json!([start_control("tab", &options, &[])])), page_with(json!([start_control("start", &options, &["tab"])])));
    let page = id_in(&command(&mut member, "sidebar_page.upsert", json!({ "project": project, "slug": "prs", "title": "PRs", "html": older })), "spg_");
    let set = |member: &mut Client, set: Value| drop(command(member, "sidebar_page.customize", json!({ "page": page, "set": set })));
    let values = |member: &mut Client| read(member, "sidebar_page.read", json!({ "page": page }))["customize"]["values"].clone();
    let update = |member: &mut Client| drop(command(member, "sidebar_page.upsert", json!({ "page": page, "html": newer })));
    let back = |member: &mut Client| drop(command(member, "sidebar_page.revert", json!({ "page": page, "version": 1 })));

    update(&mut member);
    set(&mut member, json!({ "start": "proof" }));
    back(&mut member);
    assert_eq!(values(&mut member), json!({}), "the older version knows no `start`");
    set(&mut member, json!({ "tab": "late" }));
    update(&mut member);
    assert_eq!(values(&mut member), json!({ "start": "late" }), "the later choice, not `proof`");
    // Chosen on the newer one again, it is that everywhere.
    set(&mut member, json!({ "start": "proof" }));
    assert_eq!(values(&mut member), json!({ "start": "proof" }));

    // Put back to its default on the older one: at its default after.
    back(&mut member);
    set(&mut member, json!({ "tab": "late" }));
    set(&mut member, json!({ "tab": null }));
    update(&mut member);
    assert_eq!(values(&mut member), json!({}));
}

/// Chosen on the newest version, put back on an older one that called it
/// otherwise, and chosen again as it was once updated: it holds, and every
/// device is told, though the page keeps the value it had. A yes or no whose
/// default is no is turned on again like any other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_setting_chosen_again_as_it_was_before_it_was_put_back_holds() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, mut member, .. } = start_with("sidebar-pages-customize-again", t0, Some("view_customize")).await;
    let project = member.created("project.create", json!({ "name": "Open source" }));
    let toggle = |id: &str, was: &[&str]| {
        let mut control = json!({ "id": id, "at": "show", "type": "toggle", "label": "Compact", "default": false });
        if !was.is_empty() {
            control["was"] = json!(was);
        }
        control
    };
    let options = ["all", "proof", "late"];
    let older = page_with(json!([start_control("tab", &options, &[]), toggle("dense", &[])]));
    let newer = page_with(json!([start_control("start", &options, &["tab"]), toggle("compact", &["dense"])]));
    let page = id_in(&command(&mut member, "sidebar_page.upsert", json!({ "project": project, "slug": "prs", "title": "PRs", "html": older })), "spg_");
    command(&mut member, "sidebar_page.upsert", json!({ "page": page, "html": newer }));
    let set = |member: &mut Client, set: Value| drop(command(member, "sidebar_page.customize", json!({ "page": page, "set": set })));
    let said = |member: &mut Client| read(member, "sidebar_page.read", json!({ "page": page }))["customize"].clone();

    for (now, was, value, other) in [("start", "tab", json!("proof"), json!("late")), ("compact", "dense", json!(true), json!(true))] {
        let live = read(&mut member, "sidebar_page.read", json!({ "page": page }))["version"].clone();
        set(&mut member, json!({ now: value }));
        assert_eq!(said(&mut member)["values"][now], value);
        command(&mut member, "sidebar_page.revert", json!({ "page": page, "version": 1 }));
        set(&mut member, json!({ was: other }));
        set(&mut member, json!({ was: null }));
        command(&mut member, "sidebar_page.revert", json!({ "page": page, "version": live }));
        assert_eq!(said(&mut member)["values"].get(now), None, "{now}: at its default, put back last");
        let before = said(&mut member)["rev"].as_u64().unwrap();
        set(&mut member, json!({ now: value }));
        assert_eq!((&said(&mut member)["values"][now], said(&mut member)["rev"].as_u64()), (&value, Some(before + 1)), "{now}: chosen again");
        set(&mut member, json!({ now: value }));
        assert_eq!(said(&mut member)["rev"].as_u64(), Some(before + 1), "{now}: the same again is no change");
    }
    assert_eq!(said(&mut member)["values"], json!({ "start": "proof", "compact": true }));
}

/// Hidden until its panel is whole: a hub not told to offer Views' settings
/// changes none, whoever asks, and says nothing of them; a View may carry its
/// block already, and a bad one is refused all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn views_settings_are_changed_only_where_the_hub_offers_them() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, owner } = start_with("sidebar-pages-no-customize", t0, None).await;
    assert!(!hub.way.offers_feature("view_customize"));
    let project = member.created("project.create", json!({ "name": "Open source" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Builds" }))).unwrap();
    let mut client = as_thread(&hub, &worker, t0);
    let html = page_with(json!([start_control("start", &["all", "proof"], &[])]));
    let page = id_in(&command(&mut client, "sidebar_page.upsert", json!({ "slug": "prs", "title": "PRs", "html": html })), "spg_");
    // An agent has no such tool there; the member's app is told why.
    for (who, why) in [(&mut client, "is not one of this thread's tools"), (&mut member, "does not offer Views' settings")] {
        let refused = command_refused(who, "sidebar_page.customize", json!({ "page": page, "set": { "start": "proof" } }));
        assert!(refused.contains(why), "{refused}");
        assert!(read(who, "sidebar_page.read", json!({ "page": page })).get("customize").is_none());
        // But where to read how a View is changed, which says nothing of settings here either.
        let guide = read(who, "sidebar_page.guide", json!({})).to_string();
        assert!(!guide.replace("`sidebar_page_guide` with `part: \\\"customize\\\"`", "").contains("customize"), "{guide}");
        let part = read(who, "sidebar_page.guide", json!({ "part": "customize" }))["guide"].as_str().unwrap().to_owned();
        assert!(part.contains("`sidebar_page_patch`") && !part.contains("sidebar_page_customize") && !part.contains("pill-customize"), "{part}");
    }
    // Chosen while they were offered, and kept for when they are again: a
    // read says nothing of them meanwhile.
    let change: SidebarPageCustomize = serde_json::from_value(json!({ "page": page, "set": { "start": "proof" } })).unwrap();
    apply(&hub, "chosen-before", Actor::Member { member: owner }, Command::SidebarPageCustomize(change)).await;
    for who in [&mut client, &mut member] {
        let said = read(who, "sidebar_page.read", json!({ "page": page }));
        assert!(["custom", "custom_rev", "customize"].iter().all(|key| said.get(key).is_none()), "{said}");
    }
    let refused = command_refused(&mut client, "sidebar_page.upsert", json!({ "page": page, "html": page_with(json!([{ "id": "Start" }])) }));
    assert!(refused.contains("[customize]"), "{refused}");
}

/// A hub told to leave kit 3 out offers kit 2, says so in its guide, and
/// publishes no page that surely needs kit 3. One that only may is a kit 2
/// page there. Told it is Stable as well, so what else it offers is the same
/// in a tree stamped with a Redpill version.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sidebar_page_that_needs_kit_3_is_refused_where_it_is_not_offered() {
    let Started { _scratch, hub, mut member, owner } = start_with("sidebar-page-kit-2", 1_900_000_000_000, Some("stable,-views_kit_3")).await;
    let me = Actor::Member { member: owner.clone() };
    let launch = ProjectId::parse(&member.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let worker: ThreadId = made(&apply(&hub, "worker", me, Command::ThreadCreate(thread_in(&launch, "Builds the board"))).await);
    let mut client = as_thread(&hub, &worker, 1_900_000_000_000);
    let guide = read(&mut client, "sidebar_page.guide", json!({}));
    assert_eq!(guide["kit"], 2);
    assert!(guide.get("kit_icons").is_none() && !guide["lint_rules"].to_string().contains("--u-tint-"), "{guide}");
    let workbench = PAGE.replace("class=\"u-page\"", "class=\"u-page u-wb\"");
    let refused = command_refused(&mut client, "sidebar_page.upsert", json!({ "slug": "board", "title": "Board", "html": workbench }));
    assert!(refused.contains("this hub offers kit 2"), "{refused}");
    assert!(hub.record.read(|store| store.all::<SidebarPage>()).await.unwrap().is_empty(), "nothing published");

    // What may be the page's own is not: a chip it tones by its own CSS, as
    // the Open PRs and Open Issues Views do, an icon it chooses and a form's
    // field. Published, edited and given slots, each version kit 2's.
    let own = PAGE.replace("</main>", "<style>.pr-pill-chip[data-tone=\"ok\"] { color: var(--u-ok); }</style><span class=\"pr-pill-chip\" data-tone=\"ok\">Ready</span></main>").replace(
        "<script>",
        "<script>const own = () => { li.append(icon(r.kind === \"user\" ? \"users\" : \"folder\")); input.setAttribute(\"name\", \"filter\"); const { tabs } = state; draw(tabs, fmt.ago(r.at)); };\n",
    );
    assert!(own.contains("data-tone=\"ok\"") && own.contains("const { tabs } = state"));
    let published = command(&mut client, "sidebar_page.upsert", json!({ "slug": "open-prs", "title": "Open PRs", "html": own }));
    let page = SidebarPageId::parse(&id_in(&published, "spg_")).unwrap();
    command(&mut client, "sidebar_page.upsert", json!({ "page": page, "html": format!("{own}\n") }));
    command(&mut client, "sidebar_page.upsert", json!({ "page": page, "contracts": [{ "slot": "rows", "contract": "work.items@1" }] }));
    let now = hub.record.read(move |store| store.find::<SidebarPage>(page.as_str())).await.unwrap().unwrap();
    assert_eq!((now.kit_version, now.versions.iter().map(|v| v.kit_version).collect::<Vec<_>>()), (2, vec![Some(2); 3]));
}

// ---- A View read and edited by its sections (`view_sections`) ----

/// A call of a tool by a thread, as its node's is: its answer, or its error.
async fn tool(hub: &Hub, thread: &ThreadId, call: &str, name: &str, args: Value) -> Result<Value, String> {
    let (content, error) = Box::pin(hub.tools.call_as_thread(thread, call, name, args)).await;
    match error {
        None => Ok(serde_json::from_str(&content).unwrap_or_else(|why| panic!("{why}: {content}"))),
        Some(why) => Err(why),
    }
}

const SECTIONED: &str = "<main class=\"u-page\"><h2>Work</h2><div id=\"rows\"></div></main>\n<style>\n.row { padding: 4px; }\n</style>\n<script>\n(function () {\n/*columns:begin*/\nvar COLUMNS = [\"State\"];\n/*columns:end*/\nfunction drawDetail(row) {\n  return row.state;\n}\npill.ready();\n})();\n</script>\n";

/// A thread reads the part it is to change and sends that alone: the View is
/// published whole, as a new version, by the thread, and says what changed.
/// One made on a version that is no longer live is refused with the one that
/// is, and nothing is published of a patch any edit of which does not fit.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_reads_a_section_of_a_view_and_patches_it() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, .. } = start("sidebar-pages-patch", t0).await;
    let project = member.created("project.create", json!({ "name": "Open source" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Builds" }))).unwrap();
    let mut client = as_thread(&hub, &worker, t0);
    let page = id_in(&command(&mut client, "sidebar_page.upsert", json!({ "slug": "work", "title": "Work", "html": SECTIONED })), "spg_");
    let row = || {
        let (record, page) = (hub.record.clone(), page.clone());
        async move { record.read(move |store| store.find::<SidebarPage>(&page)).await.unwrap().unwrap() }
    };

    // Its outline, then one part: never the page.
    let outline = tool(&hub, &worker, "outline", "sidebar_page_read", json!({ "page": page, "outline": true })).await.unwrap();
    assert_eq!((&outline["id"], &outline["version"], &outline["read_version"]), (&json!(page), &json!(1), &json!(1)));
    let names: Vec<&str> = outline["outline"].as_array().unwrap().iter().map(|part| part["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["#rows", ".row", "columns", "drawDetail"]);
    assert!(outline.get("html").is_none() && outline.get("versions").is_none() && outline.get("customize").is_none(), "{outline}");
    let one = tool(&hub, &worker, "section", "sidebar_page_read", json!({ "page": page, "section": "drawDetail" })).await.unwrap();
    assert_eq!((&one["section"]["text"], &one["section"]["lines"]), (&json!("function drawDetail(row) {\n  return row.state;\n}"), &json!([10, 12])));
    assert!(one.get("outline").is_none() && one.get("html").is_none(), "{one}");
    let missing = tool(&hub, &worker, "missing", "sidebar_page_read", json!({ "page": page, "section": "nope" })).await.unwrap_err();
    assert!(missing.contains("no section `nope`"), "{missing}");
    // As before, asked for neither.
    let whole = tool(&hub, &worker, "whole", "sidebar_page_read", json!({ "page": page, "html": true, "section": "" })).await.unwrap();
    assert!(whole["html"] == SECTIONED && whole["versions"].as_array().unwrap().len() == 1 && whole.get("section").is_none(), "{whole}");

    let edits = json!([{ "section": "columns", "find": "[\"State\"]", "replace": "[\"State\",\n  \"Owner\"]" }, { "section": "drawDetail", "find": "row.state", "replace": "row.state + row.owner" }]);
    let patch = json!({ "page": page, "expected_version": 1, "note": "Add an Owner column", "edits": edits });
    // Not listed to it: found, then run by name.
    let found = tool(&hub, &worker, "find", "tool_find", json!({ "query": "edit part of a View's page" })).await.unwrap();
    assert!(found["matches"].as_array().unwrap().iter().any(|tool| tool["name"] == "sidebar_page_patch"), "{found}");
    let made = tool(&hub, &worker, "patch", "tool_run", json!({ "name": "sidebar_page_patch", "args": patch })).await.unwrap();
    assert_eq!((&made["output"]["version"], &made["lines"]), (&json!(2), &json!([[8, 9], [12, 12]])), "{made}");
    let now = SECTIONED.replace("[\"State\"]", "[\"State\",\n  \"Owner\"]").replace("row.state", "row.state + row.owner");
    assert_eq!(read(&mut client, "sidebar_page.read", json!({ "page": page, "html": true }))["html"], now);
    let live = row().await;
    let last = live.versions.last().unwrap();
    assert_eq!((live.version, last.note.as_deref(), last.by_thread.as_ref()), (2, Some("Add an Owner column"), Some(&worker)));

    // The same call again is done once; another made on the version before is
    // told the one live now.
    let again = tool(&hub, &worker, "patch", "tool_run", json!({ "name": "sidebar_page_patch", "args": patch })).await.unwrap();
    assert_eq!(again["replayed"], true, "{again}");
    assert_eq!((&again["output"], &again["revision"], &again["lines"]), (&made["output"], &made["revision"], &made["lines"]), "{again}");
    assert_eq!(row().await.version, 2);
    let stale = tool(&hub, &worker, "stale", "sidebar_page_patch", patch.clone()).await.unwrap_err();
    assert!(stale.contains("the page is at version 2 now"), "{stale}");

    // None of it lands where one edit does not, or where what it makes is no
    // page a publish takes.
    let at = |edits: Value| json!({ "page": page, "expected_version": 2, "edits": edits });
    for (call, args, why) in [
        ("none", at(json!([{ "find": "Work</h2>", "replace": "Mine</h2>" }, { "section": "drawDetail", "find": "nope", "replace": "" }])), "`edits[1]` (`drawDetail`): its `find` matched 0 times in that section"),
        ("many", at(json!([{ "find": "row", "replace": "" }])), "`edits[0]`: its `find` matched more than once in the page"),
        ("lint", at(json!([{ "section": ".row", "find": "padding: 4px", "replace": "color: #333" }])), "[raw-color]"),
        ("onto", json!({ "page": page, "expected_version": 2, "onto": "2.0.0", "edits": [{ "find": "a", "replace": "b" }] }), "does not offer an edited built-in View's updates"),
        ("no-edits", at(json!([])), "1 to 32 `edits`"),
        ("no-version", json!({ "page": page, "edits": [{ "find": "a", "replace": "b" }] }), "expected_version"),
        ("actions", json!({ "page": "spg_01JD0000000000000000000001", "expected_version": 1, "edits": [{ "find": "a", "replace": "b" }] }), "spg_01JD0000000000000000000001"),
    ] {
        let refused = tool(&hub, &worker, call, "sidebar_page_patch", args).await.unwrap_err();
        assert!(refused.contains(why), "{call}: {refused}");
    }
    assert_eq!(row().await, live);
    // An edit that changes nothing makes no version, and says so.
    let same = tool(&hub, &worker, "same", "sidebar_page_patch", at(json!([{ "find": "Work", "replace": "Work" }]))).await.unwrap();
    assert!(same["output"]["version"] == 2 && same["note"].as_str().unwrap().contains("no new version"), "{same}");

    // Another project's thread is told what a read of it is: not there.
    let elsewhere = member.created("project.create", json!({ "name": "Elsewhere" }));
    let stranger = ThreadId::parse(&member.created("thread.create", json!({ "project": elsewhere, "title": "Looks" }))).unwrap();
    for (name, args) in [("sidebar_page_patch", patch.clone()), ("sidebar_page_read", json!({ "page": page, "outline": true }))] {
        let refused = tool(&hub, &stranger, name, name, args).await.unwrap_err();
        assert!(refused.contains(&page) && !refused.contains("version") && !refused.contains("section"), "{name}: {refused}");
    }
    // A pin has no page.
    command(&mut member, "wiki.write", json!({ "project": project, "slug": "spec", "title": "Spec", "summary": "The spec", "body": "Words." }));
    let doc = id_in(&read(&mut member, "wiki.read", json!({ "project": project, "slug": "spec" })), "wk_");
    let pinned = id_in(&command(&mut member, "sidebar_page.upsert", json!({ "project": project, "wiki_page": doc })), "spg_");
    let refused = tool(&hub, &worker, "pin", "sidebar_page_patch", json!({ "page": pinned, "expected_version": 1, "edits": [{ "find": "a", "replace": "b" }] })).await.unwrap_err();
    assert!(refused.contains("a pin has no page to edit"), "{refused}");
    let refused = tool(&hub, &worker, "pin-outline", "sidebar_page_read", json!({ "page": pinned, "outline": true })).await.unwrap_err();
    assert!(refused.contains("a pin has no sections"), "{refused}");
}

/// A key names one change: given again under another call, once the View has
/// moved on, it is answered as it was and changes nothing; with other edits,
/// it is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_patch_sent_again_by_its_key_is_made_once() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, .. } = start("sidebar-pages-patch-key", t0).await;
    let project = member.created("project.create", json!({ "name": "Open source" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Builds" }))).unwrap();
    let mut client = as_thread(&hub, &worker, t0);
    let page = id_in(&command(&mut client, "sidebar_page.upsert", json!({ "slug": "work", "title": "Work", "html": SECTIONED })), "spg_");
    let keyed = |replace: &str| json!({ "page": page, "expected_version": 1, "idempotency_key": "owner", "edits": [{ "section": "columns", "find": "State", "replace": replace }] });
    let first = tool(&hub, &worker, "one", "sidebar_page_patch", keyed("Stage")).await.unwrap();
    assert_eq!(first["output"]["version"], 2, "{first}");
    command(&mut member, "sidebar_page.upsert", json!({ "page": page, "html": SECTIONED.replace("Work</h2>", "Mine</h2>") }));
    let second = tool(&hub, &worker, "two", "sidebar_page_patch", keyed("Stage")).await.unwrap();
    assert_eq!((&second["output"], &second["replayed"]), (&first["output"], &json!(true)), "{second}");
    let other = tool(&hub, &worker, "three", "sidebar_page_patch", keyed("Phase")).await;
    assert!(other.is_err(), "{other:?}");
    let id = page.clone();
    assert_eq!(hub.record.read(move |store| store.find::<SidebarPage>(&id)).await.unwrap().unwrap().version, 3);
}

/// So is one of a View whose slots changed since: the page it made calls a
/// slot the View declares no more, which is no reason to refuse the answer it
/// had. Other edits under its key are refused as another change.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_patch_sent_again_after_its_slots_changed_is_answered_as_it_was() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, .. } = start("sidebar-pages-patch-key-slots", t0).await;
    let project = member.created("project.create", json!({ "name": "Open source" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Builds" }))).unwrap();
    let mut client = as_thread(&hub, &worker, t0);
    let calling = |slot: &str| format!("<main class=\"u-page\"><h2>Tasks</h2></main><script>pill.contract.call('{slot}', 'list'); pill.ready();</script>");
    let slot = |name: &str| json!({ "slot": name, "contract": "work.items@1", "mode": "read_write" });
    let page = id_in(&command(&mut client, "sidebar_page.upsert", json!({ "slug": "tasks", "title": "Tasks", "html": calling("tasks"), "contracts": [slot("tasks"), slot("rows")] })), "spg_");
    let keyed = |replace: &str| json!({ "page": page, "expected_version": 1, "idempotency_key": "heading", "edits": [{ "find": "Tasks</h2>", "replace": replace }] });
    let first = tool(&hub, &worker, "one", "sidebar_page_patch", keyed("Work</h2>")).await.unwrap();
    assert_eq!((&first["output"]["version"], first.get("replayed")), (&json!(2), None), "{first}");
    command(&mut client, "sidebar_page.upsert", json!({ "page": page, "html": calling("rows"), "contracts": [slot("rows")] }));

    let again = tool(&hub, &worker, "two", "sidebar_page_patch", keyed("Work</h2>")).await.unwrap();
    assert_eq!((&again["output"], &again["revision"], &again["lines"], &again["replayed"]), (&first["output"], &first["revision"], &first["lines"], &json!(true)), "{again}");
    let other = tool(&hub, &worker, "three", "sidebar_page_patch", keyed("Jobs</h2>")).await.unwrap_err();
    assert!(!other.contains("undeclared-port") && other.contains("was already used for a different command"), "{other}");
    let id = page.clone();
    let live = hub.record.read(move |store| store.find::<SidebarPage>(&id)).await.unwrap().unwrap();
    assert_eq!((live.version, live.contracts.len()), (3, 1), "nothing was published again");
}

/// A View's own code never edits a page: its bridge has no such tool, by
/// either name, for the member viewing it or a thread calling through it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_view_never_patches_a_view() {
    let t0 = 1_900_000_000_000;
    let Started { _scratch, hub, mut member, .. } = start("sidebar-pages-patch-bridge", t0).await;
    let project = member.created("project.create", json!({ "name": "Open source" }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Builds" }))).unwrap();
    let mut client = as_thread(&hub, &worker, t0);
    let page = id_in(&command(&mut client, "sidebar_page.upsert", json!({ "slug": "work", "title": "Work", "html": SECTIONED })), "spg_");
    for name in ["sidebar_page.patch", "sidebar_page_patch", " sidebar_page_patch "] {
        let args = json!({ "page": page, "version": 1, "tool": name, "args": { "page": page, "expected_version": 1, "edits": [{ "find": "Work</h2>", "replace": "Mine</h2>" }] } });
        for who in [&mut member, &mut client] {
            let refused = read_refused(who, "sidebar_page.call", args.clone());
            assert!(refused.contains("is no read or command of Pill's"), "{name}: {refused}");
        }
    }
    let id = page.clone();
    assert_eq!(hub.record.read(move |store| store.find::<SidebarPage>(&id)).await.unwrap().unwrap().version, 1);
}
