//! An ask merged from drafts to one person is read by a thread only where
//! every draft in it is: its project, the thread that raised it and each
//! merged draft's thread (each by its project too), the item it is on and
//! each merged draft's item, and, raised by no thread in no project, as
//! the workspace's. So `record.rows` (listed, and by `id`),
//! `entities.resolve` and the hover cards it gives (a thread's
//! `needs_you`, a project's `asks_open`) hold an ask back from a thread
//! when one merged draft came from a conversation the assistant holds from
//! it, from across a sealed compartment's wall (either way), from an item
//! it does not see, or from a thread that is gone. The member sees them
//! all.
//!
//! On projects, threads, items and the workspace's own asks the hub is as
//! strict as `setting::guard`'s `Viewer::sees_ask` or stricter: a merged
//! draft's thread or an item that is gone holds the ask here, where the
//! record may skip it. What an ask's parts name (a setting's rows, a
//! connection) the record's guard holds alone (`ask_sealed_for`).
//!
//! An ask in a project raised by no thread and on no item is the
//! project's: seen inside a sealed project, never outside it.
//!
//! A draft's item, the one its answer closes once sent (`Draft.then`),
//! holds the ask as the item it is on does: a member's draft raised by no
//! thread, in no project and on no item, that closes a sealed project's
//! item or one an assistant-held conversation owes is read by no thread of
//! open work (`#6791` N7).
//!
//! `itm_01M9NG93MT52EVCYH6EYW4MKP0` (`#9052` L3).
//!
//! Every merged ask here is made by the record itself: two drafts of work
//! to the same person raised close together, before the move, the wall or
//! the removal that turns one of them away. Drafts are never merged across
//! one of the assistant's holds as they are raised (`#9161`), so a held
//! draft is one moved under the assistant after it was merged.
//!
//! Run with `cargo test -p pill-hub --test walls sealed_merged_ask_reads::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const HARNESS: &str = "a-harness";

struct Started {
    _scratch: Scratch,
    hub: Hub,
    member: Client,
    owner: MemberId,
}

async fn start(name: &str) -> Started {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    // A Home thread names what it runs on (`HARNESS`): one naming nothing
    // is refused while nothing is set up.
    member.harness(HARNESS);
    Started { _scratch: scratch, hub, member, owner }
}

async fn apply(hub: &Hub, id: &str, actor: Actor, command: Command) {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"));
}

/// The owner's iMessage line with the assistant on it, and a place for
/// threads to run at: the owner's assistant thread.
async fn owners_assistant(hub: &Hub, owner: &MemberId) -> String {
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
    let at = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
    let line = ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at), ..ChannelAdd::default() };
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
    hub.record
        .read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread").to_string()))
        .await
        .unwrap()
}

/// A client speaking as a thread.
fn as_thread(hub: &Hub, thread: &str) -> Client {
    connect_thread(hub, &ThreadId::parse(thread).unwrap(), T0)
}

fn read(client: &mut Client, name: &str, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    assert_eq!(answer["ok"], true, "`{name}`: {answer}");
    answer["result"].clone()
}

fn ids(rows: &Value) -> Vec<String> {
    rows["rows"].as_array().unwrap_or_else(|| panic!("no rows: {rows}")).iter().filter_map(|row| row["id"].as_str().map(str::to_owned)).collect()
}

/// A draft to `to`, raised by the member for `thread` and on `item`: one
/// `To send` ask, or the one an earlier draft to the same person is in.
fn draft(member: &mut Client, thread: Option<&str>, item: Option<&str>, to: &str) -> String {
    let mut args = json!({
        "title": "To send",
        "blocking": false,
        "parts": [{ "kind": "draft", "recipient": to, "text": "The date is the 14th.", "required": true }],
    });
    if let Some(thread) = thread {
        args["thread"] = json!(thread);
    }
    if let Some(item) = item {
        args["item"] = json!(item);
    }
    let done = member.done("ask.raise", args);
    done["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {done}")).to_owned()
}

/// Two drafts to `to`, merged into one ask by the record: its id.
fn merged(member: &mut Client, first: (Option<&str>, Option<&str>), second: (Option<&str>, Option<&str>), to: &str) -> String {
    let ask = draft(member, first.0, first.1, to);
    let again = draft(member, second.0, second.1, to);
    assert_eq!(again, ask, "the premise: the second draft to {to} is merged into the first");
    let row = member.ask_row(&ask);
    assert_eq!(row["merged"].as_array().map(Vec::len), Some(2), "the premise: two drafts merged: {row}");
    ask
}

/// An item the member holds, so filing it opens no hidden Hive worker to
/// place it: once that worker's turn began (`gather_ms` after the filing, in
/// real time), sealing its project would be refused, as it runs there.
fn filed(member: &mut Client, owner: &MemberId, mut args: Value) -> String {
    args["holder"] = json!({ "kind": "member", "member": owner });
    let done = member.done("item.file", args);
    let item = done["output"]["item"].as_str().unwrap_or_else(|| panic!("no item: {done}")).to_owned();
    let row = read(member, "record.rows", json!({ "collection": "items", "id": item, "view": "full" }))["rows"][0].clone();
    assert!(row["id"] == json!(item) && row["placing"].is_null(), "the premise: no worker places what the member holds: {row}");
    item
}

/// A sealed compartment `project` is moved into.
fn seal(member: &mut Client, project: &str, name: &str) {
    let sealed = member.created("compartment.create", json!({ "name": name, "sealed": true }));
    member.done("project.set_compartment", json!({ "project": project, "compartment": sealed }));
}

/// Where a caller reads an ask: in `record.rows`' list of every ask, by
/// its id there, and as a chip.
#[derive(Debug, PartialEq)]
struct Reads {
    listed: bool,
    by_id: bool,
    chip: bool,
}

impl Reads {
    const SEEN: Reads = Reads { listed: true, by_id: true, chip: true };
    const HELD: Reads = Reads { listed: false, by_id: false, chip: false };
}

fn reads(client: &mut Client, ask: &str) -> Reads {
    let listed = ids(&read(client, "record.rows", json!({ "collection": "asks", "state": "all", "limit": 500 }))).contains(&ask.to_owned());
    let one = client.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "asks", "id": ask, "state": "all" } }));
    let by_id = one["ok"] == true && ids(&one["result"]).contains(&ask.to_owned());
    let chip = read(client, "entities.resolve", json!({ "ids": [ask] }))["entities"].get(ask).is_some();
    Reads { listed, by_id, chip }
}

fn assert_held(client: &mut Client, ask: &str, who: &str) {
    assert_eq!(reads(client, ask), Reads::HELD, "{who} read the ask {ask}");
}

fn assert_seen(client: &mut Client, ask: &str, who: &str) {
    assert_eq!(reads(client, ask), Reads::SEEN, "{who} is held from the ask {ask}");
}

/// A thread's chip as `client` reads it: whether it says the thread needs
/// the member.
fn needs_you(client: &mut Client, thread: &str) -> bool {
    let resolved = read(client, "entities.resolve", json!({ "ids": [thread] }));
    let chip = resolved["entities"].get(thread).unwrap_or_else(|| panic!("the thread {thread} is seen: {resolved}"));
    chip["needs_you"] == true
}

/// A project's chip as `client` reads it: how many open asks it says wait.
fn asks_open(client: &mut Client, project: &str) -> u64 {
    let resolved = read(client, "entities.resolve", json!({ "ids": [project] }));
    let chip = resolved["entities"].get(project).unwrap_or_else(|| panic!("the project {project} is seen: {resolved}"));
    chip["counts"]["asks_open"].as_u64().unwrap_or_else(|| panic!("no count: {chip}"))
}

/// 1. A draft merged from a conversation the assistant holds holds the ask
/// back from open work: a helper the owner's assistant started in a
/// project drafts as work, its drafts merge with a Home thread's and a
/// project thread's on the project's item, and the member then moves it
/// out of the project, where it is the assistant's (held from work). The
/// thread that raised the first draft, another Home thread and the
/// project's threads read neither ask, nor do their hover cards tell of
/// them. The member and the owner's assistant still read both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_draft_merged_from_a_held_conversation_holds_the_ask_from_open_work() {
    let Started { _scratch, hub, mut member, owner } = start("merged-ask-held").await;
    let mine = owners_assistant(&hub, &owner).await;
    let books = member.created("project.create", json!({ "name": "Books" }));
    let home = member.created("thread.create", json!({ "title": "Home plans", "harness": HARNESS }));
    let other = member.created("thread.create", json!({ "title": "Errands", "harness": HARNESS }));
    let ledger = member.created("thread.create", json!({ "project": books, "title": "Ledger" }));
    let audit = member.created("thread.create", json!({ "project": books, "title": "Audit" }));
    let shelf = member.created("outcome.create", json!({ "project": books, "title": "The books" }));
    let invoice = filed(&mut member, &owner, json!({ "outcome": shelf, "title": "Send Dana the invoice" }));
    // The assistant's helper, work while it is in the project.
    let his = member.created("thread.create", json!({ "project": books, "title": "Dentist and books", "parent": { "thread": mine, "as": "helper" } }));

    // A Home thread's draft and the helper's, and a project thread's and
    // the helper's, all on the project's item; then the helper leaves the
    // project, under the owner's assistant.
    let homeward = merged(&mut member, (Some(&home), Some(&invoice)), (Some(&his), Some(&invoice)), "Dana");
    let booked = merged(&mut member, (Some(&ledger), Some(&invoice)), (Some(&his), Some(&invoice)), "Lee");
    member.done("thread.move", json!({ "thread": his, "project": null }));
    let (moved, _) = member.thread(&his);
    assert!(moved["project"].is_null(), "the premise: the helper is out of the project: {moved}");
    for ask in [&homeward, &booked] {
        let row = member.ask_row(ask);
        assert!(row["state"] == "open" && row["project"] == json!(books), "the premise: an open ask of the project's: {row}");
        assert!(row["merged"].as_array().unwrap().iter().any(|draft| draft["thread"] == json!(his)), "the premise: the helper's draft is in it: {row}");
    }

    for (reader, who) in [(&home, "the first draft's thread"), (&other, "another Home thread"), (&ledger, "the project's draft's thread"), (&audit, "another project thread")] {
        let mut client = as_thread(&hub, reader);
        assert_held(&mut client, &homeward, who);
        assert_held(&mut client, &booked, who);
    }
    // The hover cards say nothing of them either.
    let mut auditing = as_thread(&hub, &audit);
    assert!(!needs_you(&mut auditing, &ledger), "the ledger's card tells of an ask held from the audit");
    assert_eq!(asks_open(&mut auditing, &books), 0, "the project's card counts an ask held from the audit");
    let mut errands = as_thread(&hub, &other);
    assert!(!needs_you(&mut errands, &home), "a Home thread's card tells of an ask held from another");

    // The member and the owner's assistant read them, and their cards.
    for (client, who) in [(&mut member, "the member"), (&mut as_thread(&hub, &mine), "the owner's assistant")] {
        assert_seen(client, &homeward, who);
        assert_seen(client, &booked, who);
        assert!(needs_you(client, &ledger), "{who}: the ledger's card");
        assert!(needs_you(client, &home), "{who}: the Home thread's card");
        assert_eq!(asks_open(client, &books), 2, "{who}: the project's card");
    }
    hub.stop().await;
}

/// 2. A draft merged from across a sealed compartment's wall holds the ask
/// from both sides: a Home thread's draft merged with a sealed project's
/// helper outside projects (in either order), and an open project's
/// thread's merged with a sealed project's thread on the open project's
/// item. Neither open work (the open project, Home, the owner's assistant)
/// nor the sealed compartment's threads read it; the member does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_draft_merged_from_across_a_sealed_wall_holds_the_ask_from_both_sides() {
    let Started { _scratch, hub, mut member, owner } = start("merged-ask-sealed").await;
    let mine = owners_assistant(&hub, &owner).await;
    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let vault = member.created("project.create", json!({ "name": "Vault" }));
    let print = member.created("thread.create", json!({ "project": launch, "title": "Print run" }));
    let home = member.created("thread.create", json!({ "title": "Home plans", "harness": HARNESS }));
    let other = member.created("thread.create", json!({ "title": "Errands", "harness": HARNESS }));
    let clause = member.created("thread.create", json!({ "project": vault, "title": "Clause review" }));
    let helper = member.created("thread.create", json!({ "title": "Look it up", "parent": { "thread": clause, "as": "helper" } }));
    let shelf = member.created("outcome.create", json!({ "project": launch, "title": "Print" }));
    let quotes = filed(&mut member, &owner, json!({ "outcome": shelf, "title": "Print quotes" }));

    // Merged while the vault is open: Home's first, the helper's first, and
    // on the launch's item.
    let homes_first = merged(&mut member, (Some(&home), None), (Some(&helper), None), "Dana");
    let helpers_first = merged(&mut member, (Some(&helper), None), (Some(&home), None), "Lee");
    let on_launch = merged(&mut member, (Some(&print), Some(&quotes)), (Some(&clause), Some(&quotes)), "Kim");
    seal(&mut member, &vault, "Clients");
    // A straddler: the launch's thread under the sealed root, which sees
    // nothing of either side.
    let straddler = member.created("thread.create", json!({ "project": launch, "title": "Autumn notes", "parent": { "thread": clause, "as": "helper" } }));

    for (reader, who) in [
        (&home, "a Home thread"),
        (&other, "another Home thread"),
        (&print, "the open project's thread"),
        (&mine, "the owner's assistant"),
        (&clause, "the sealed project's thread"),
        (&helper, "the sealed project's helper"),
        (&straddler, "a straddler"),
    ] {
        let mut client = as_thread(&hub, reader);
        for ask in [&homes_first, &helpers_first, &on_launch] {
            assert_held(&mut client, ask, who);
        }
    }
    let mut printing = as_thread(&hub, &print);
    assert!(!needs_you(&mut printing, &print), "the print run's card tells of an ask across the wall");
    assert_eq!(asks_open(&mut printing, &launch), 0, "the launch's card counts an ask across the wall");
    let mut errands = as_thread(&hub, &other);
    assert!(!needs_you(&mut errands, &home), "a Home thread's card tells of an ask across the wall");

    for ask in [&homes_first, &helpers_first, &on_launch] {
        assert_seen(&mut member, ask, "the member");
    }
    assert!(needs_you(&mut member, &print), "the member: the print run's card");
    assert_eq!(asks_open(&mut member, &launch), 1, "the member: the launch's card");
    hub.stop().await;
}

/// 3. A merged draft's item alone (drafts raised on items, by no thread)
/// holds the ask: an item a Home thread owes merged with one a sealed
/// project's helper owes, in either order, is held from Home and from the
/// sealed compartment alike; and one the sealed helper raised on its own
/// item, merged with a draft on the Home thread's item, is held from the
/// sealed compartment by the merged draft's item alone (the ask has a
/// thread its side sees). The member reads them all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_draft_merged_on_an_item_behind_a_wall_holds_the_ask() {
    let Started { _scratch, hub, mut member, owner } = start("merged-ask-item").await;
    let vault = member.created("project.create", json!({ "name": "Vault" }));
    let home = member.created("thread.create", json!({ "title": "Home plans", "harness": HARNESS }));
    let other = member.created("thread.create", json!({ "title": "Errands", "harness": HARNESS }));
    let clause = member.created("thread.create", json!({ "project": vault, "title": "Clause review" }));
    let helper = member.created("thread.create", json!({ "title": "Look it up", "parent": { "thread": clause, "as": "helper" } }));
    let ours = filed(&mut member, &owner, json!({ "thread": home, "title": "Book the dentist" }));
    let theirs = filed(&mut member, &owner, json!({ "thread": helper, "title": "Find clause 9" }));

    let ours_first = merged(&mut member, (None, Some(&ours)), (None, Some(&theirs)), "Dana");
    let theirs_first = merged(&mut member, (None, Some(&theirs)), (None, Some(&ours)), "Lee");
    for ask in [&ours_first, &theirs_first] {
        let row = member.ask_row(ask);
        assert!(row["thread"].is_null() && row["project"].is_null(), "the premise: raised by no thread, in no project: {row}");
    }
    let helpers = merged(&mut member, (Some(&helper), Some(&theirs)), (None, Some(&ours)), "Kim");
    let row = member.ask_row(&helpers);
    assert!(row["thread"] == json!(helper) && row["merged"][1]["thread"].is_null() && row["merged"][1]["item"] == json!(ours), "the premise: the helper's, with a draft on the Home item alone: {row}");
    seal(&mut member, &vault, "Clients");

    for (reader, who) in [(&home, "the Home thread that owes an item"), (&other, "another Home thread"), (&clause, "the sealed project's thread"), (&helper, "the sealed helper that owes an item")] {
        let mut client = as_thread(&hub, reader);
        for ask in [&ours_first, &theirs_first, &helpers] {
            assert_held(&mut client, ask, who);
        }
    }
    for ask in [&ours_first, &theirs_first, &helpers] {
        assert_seen(&mut member, ask, "the member");
    }
    hub.stop().await;
}

/// 4. A merged draft's thread that is gone holds the ask from every thread
/// (what it was cannot be told): in no project, and in an open project.
/// The member reads both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_draft_merged_from_a_thread_since_removed_holds_the_ask_from_threads() {
    let Started { _scratch, hub, mut member, .. } = start("merged-ask-gone").await;
    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let home = member.created("thread.create", json!({ "title": "Home plans", "harness": HARNESS }));
    let scratch = member.created("thread.create", json!({ "title": "Scratch", "harness": HARNESS }));
    let other = member.created("thread.create", json!({ "title": "Errands", "harness": HARNESS }));
    let print = member.created("thread.create", json!({ "project": launch, "title": "Print run" }));
    let notes = member.created("thread.create", json!({ "project": launch, "title": "Notes" }));
    let proofs = member.created("thread.create", json!({ "project": launch, "title": "Proofs" }));

    let homeward = merged(&mut member, (Some(&home), None), (Some(&scratch), None), "Dana");
    let launched = merged(&mut member, (Some(&print), None), (Some(&notes), None), "Lee");
    member.done("thread.remove", json!({ "thread": scratch }));
    member.done("thread.remove", json!({ "thread": notes }));
    assert_eq!(member.ask_row(&launched)["project"], json!(launch), "the premise: still the launch's");

    for (reader, who) in [(&home, "the first draft's Home thread"), (&other, "another Home thread"), (&print, "the first draft's project thread"), (&proofs, "another project thread")] {
        let mut client = as_thread(&hub, reader);
        assert_held(&mut client, &homeward, who);
        assert_held(&mut client, &launched, who);
    }
    assert_seen(&mut member, &homeward, "the member");
    assert_seen(&mut member, &launched, "the member");
    hub.stop().await;
}

/// 5. An ask in a sealed project raised by no thread and on no item (as an
/// older record kept one) is the project's: read inside it, never from
/// open work or the owner's assistant. One in no project raised by no
/// thread is the workspace's: read from open work, never from the sealed
/// compartment.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ask_of_a_project_alone_or_of_the_workspace_is_read_by_its_side() {
    let Started { _scratch, hub, mut member, owner } = start("merged-ask-project").await;
    let mine = owners_assistant(&hub, &owner).await;
    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let vault = member.created("project.create", json!({ "name": "Vault" }));
    let print = member.created("thread.create", json!({ "project": launch, "title": "Print run" }));
    let home = member.created("thread.create", json!({ "title": "Home plans", "harness": HARNESS }));
    let clause = member.created("thread.create", json!({ "project": vault, "title": "Clause review" }));
    seal(&mut member, &vault, "Clients");

    let workspaces = draft(&mut member, None, None, "Dana");
    let vaults = draft(&mut member, None, None, "Lee");
    assert_ne!(vaults, workspaces, "the premise: two asks");
    // The vault's, as an older record kept it: withdrawn, so the hub never
    // places it again, and in the vault with no thread or item.
    member.done("ask.withdraw", json!({ "ask": vaults }));
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(10)).unwrap();
    raw.execute("UPDATE r_ask SET body = json_set(body, '$.project', ?1) WHERE id = ?2", [vault.as_str(), vaults.as_str()]).unwrap();
    drop(raw);
    let row = member.ask_row(&vaults);
    assert!(row["project"] == json!(vault) && row["thread"].is_null() && row["item"].is_null(), "the premise: the vault's alone: {row}");

    for (reader, who) in [(&print, "the open project's thread"), (&home, "a Home thread"), (&mine, "the owner's assistant")] {
        let mut client = as_thread(&hub, reader);
        assert_held(&mut client, &vaults, who);
        assert_seen(&mut client, &workspaces, who);
    }
    let mut sealed = as_thread(&hub, &clause);
    assert_seen(&mut sealed, &vaults, "the sealed project's thread");
    assert_held(&mut sealed, &workspaces, "the sealed project's thread");
    let chip = read(&mut sealed, "entities.resolve", json!({ "ids": [vaults] }));
    assert_eq!(chip["entities"][&vaults]["project"], json!(vault), "the chip shows the vault: {chip}");

    assert_seen(&mut member, &vaults, "the member");
    assert_seen(&mut member, &workspaces, "the member");
    hub.stop().await;
}

/// 6. Drafts merged from open threads of one project, or of Home, are read
/// by open work, the owner's assistant and the member, in every read and
/// on the hover cards.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn drafts_merged_from_open_work_are_read_by_open_work() {
    let Started { _scratch, hub, mut member, owner } = start("merged-ask-open").await;
    let mine = owners_assistant(&hub, &owner).await;
    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let print = member.created("thread.create", json!({ "project": launch, "title": "Print run" }));
    let notes = member.created("thread.create", json!({ "project": launch, "title": "Notes" }));
    let proofs = member.created("thread.create", json!({ "project": launch, "title": "Proofs" }));
    let home = member.created("thread.create", json!({ "title": "Home plans", "harness": HARNESS }));
    let other = member.created("thread.create", json!({ "title": "Errands", "harness": HARNESS }));

    let launched = merged(&mut member, (Some(&print), None), (Some(&notes), None), "Dana");
    let homeward = merged(&mut member, (Some(&home), None), (Some(&other), None), "Lee");

    for (reader, who) in [(&print, "the first draft's thread"), (&notes, "the merged draft's thread"), (&proofs, "another project thread"), (&home, "a Home thread"), (&mine, "the owner's assistant")] {
        let mut client = as_thread(&hub, reader);
        assert_seen(&mut client, &launched, who);
        assert_seen(&mut client, &homeward, who);
    }
    for (client, who) in [(&mut as_thread(&hub, &proofs), "another project thread"), (&mut as_thread(&hub, &mine), "the owner's assistant"), (&mut member, "the member")] {
        assert!(needs_you(client, &print), "{who}: the print run's card");
        assert!(needs_you(client, &home), "{who}: the Home thread's card");
        assert_eq!(asks_open(client, &launch), 1, "{who}: the launch's card");
    }
    assert_seen(&mut member, &launched, "the member");
    assert_seen(&mut member, &homeward, "the member");
    hub.stop().await;
}

/// A draft the member raises himself, by no thread, in no project and on
/// no item, to `to`, closing `then` once it is sent.
fn closing(member: &mut Client, then: &str, to: &str) -> String {
    let args = json!({
        "title": "To send",
        "blocking": false,
        "parts": [{ "kind": "draft", "recipient": to, "text": "It is done.", "then": then, "required": true }],
    });
    let done = member.done("ask.raise", args);
    let ask = done["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {done}")).to_owned();
    let row = member.ask_row(&ask);
    assert!(row["project"].is_null() && row["thread"].is_null() && row["item"].is_null(), "the premise: the member's own, by no thread, in no project, on no item: {row}");
    assert!(row["merged"].as_array().is_none_or(Vec::is_empty), "the premise: its own ask: {row}");
    assert_eq!(row["parts"][0]["spec"]["then"], json!(then), "the premise: its draft closes the item: {row}");
    ask
}

/// 7. A member's draft, by no thread, in no project and on no item, is held
/// by the item its draft closes once sent (`Draft.then`): one closing a
/// sealed project's item is read by no thread of open work (an open
/// project's worker, its Hive, a Home thread, the owner's assistant), and
/// one closing an item the owner's assistant owes by none of open work but
/// the assistant. The member reads both, and open work still reads the
/// member's draft closing an open item (`#6791` N7).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_draft_is_held_by_the_item_it_closes() {
    let Started { _scratch, hub, mut member, owner } = start("draft-then-held").await;
    let mine = owners_assistant(&hub, &owner).await;
    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let vault = member.created("project.create", json!({ "name": "Vault" }));
    let hive = member.created("thread.create", json!({ "project": launch, "title": "Coordinate the launch" }));
    let worker = member.created("thread.create", json!({ "project": launch, "title": "Print run", "parent": { "thread": hive, "as": "helper" } }));
    let home = member.created("thread.create", json!({ "title": "Home plans", "harness": HARNESS }));
    let shelf = member.created("outcome.create", json!({ "project": launch, "title": "Print" }));
    let quotes = filed(&mut member, &owner, json!({ "outcome": shelf, "title": "Send the printer the quotes" }));
    let contracts = member.created("outcome.create", json!({ "project": vault, "title": "Contracts" }));
    let clause = filed(&mut member, &owner, json!({ "outcome": contracts, "title": "Send Client A clause 9" }));
    let dentist = filed(&mut member, &owner, json!({ "thread": mine, "title": "Book the dentist" }));
    seal(&mut member, &vault, "Clients");

    let sealed = closing(&mut member, &clause, "Alex Moreno");
    let held = closing(&mut member, &dentist, "Dr. Bea");
    let open = closing(&mut member, &quotes, "Sam Okafor");

    for (reader, who) in [(&worker, "an open project's worker"), (&hive, "the open project's Hive"), (&home, "a Home thread")] {
        let mut client = as_thread(&hub, reader);
        assert_held(&mut client, &sealed, who);
        assert_held(&mut client, &held, who);
        assert_seen(&mut client, &open, who);
    }
    let mut assistant = as_thread(&hub, &mine);
    assert_held(&mut assistant, &sealed, "the owner's assistant");
    assert_seen(&mut assistant, &held, "the owner's assistant");
    assert_seen(&mut assistant, &open, "the owner's assistant");
    for ask in [&sealed, &held, &open] {
        assert_seen(&mut member, ask, "the member");
    }
    hub.stop().await;
}
