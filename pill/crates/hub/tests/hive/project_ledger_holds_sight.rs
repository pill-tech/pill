//! A project's check-in ledger holds items back (`check_in_ledger.holds`),
//! and the member may hold an item the project's work cannot see: one owed
//! by a thread since moved behind a sealed wall, or by a helper of the
//! owner's assistant moved out of the project (the owner's own). A thread's
//! `record.rows` of `projects`, listed full, by `id` and through `fields`,
//! tells only the holds on items it sees as `record.rows` of `items` tells
//! them (`Seer::item`): each whole, the rest of the ledger as it is, and no
//! list at all when none is left (never `[]`). The member reads every hold;
//! the owner's assistant reads the one on its own helper's item too, which
//! the check-in digest (`project.check_in_state`, the project's work and
//! the caller's sight both) leaves out.
//!
//! What the project's micro check-ins saw close lately
//! (`micro_check_in_marks.recent_closes`) is told by the same sight, and a
//! routine whose task the work does not see is neither due nor failing in
//! its check-in state (`itm_01M9Z6J7CZAB0A6F671PRDFA4K`, `#17365` N1 and
//! `#18396` N1).
//!
//! `itm_01M9TY43TXEP5G9B3RCQ0WVQMN` (`#12878` M3).
//!
//! Run with `cargo test -p pill-hub --test hive project_ledger_holds_sight::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const HARNESS: &str = "a-harness";
const COMMITMENT: &str = "Ship the kit by Friday";

struct Desk {
    _scratch: Scratch,
    hub: Hub,
    member: Client,
    /// The owner's assistant thread.
    mine: String,
    launch: String,
    /// The launch's Hive, and a worker under it.
    hive: String,
    worker: String,
    /// The project's own item, one owed by a thread now behind a sealed
    /// wall, and one owed by the owner's own helper: each held.
    kit: String,
    walled: String,
    booked: String,
}

async fn apply(hub: &Hub, id: &str, actor: Actor, command: Command) -> Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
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

fn filed(member: &mut Client, args: Value) -> String {
    let done = member.done("item.file", args);
    done["output"]["item"].as_str().unwrap_or_else(|| panic!("no item: {done}")).to_owned()
}

fn reason(item: &str) -> String {
    format!("waits on the call about {item}")
}

fn recheck(item: &str) -> String {
    format!("once the call about {item} is had")
}

/// The member holds `items` in `project`'s ledger, a commitment beside.
fn hold(member: &mut Client, project: &str, items: &[&str]) {
    let upserts: Vec<Value> = items.iter().map(|item| json!({ "item": item, "reason": reason(item), "recheck_condition": recheck(item) })).collect();
    member.done("project.set_check_in_ledger", json!({ "project": project, "commitments": [COMMITMENT], "upsert_holds": upserts }));
}

/// A workspace with the owner's assistant, an open project with its Hive,
/// a worker under it and three held items, and a sealed project the print
/// run moved to once its item was held.
async fn desk(name: &str) -> Desk {
    desk_with(name, false).await
}

/// [`desk`]; with `release`, the kit's hold ends as the paper stock's item
/// closes (`release_item`), set by the member before that item's thread
/// moved behind the sealed wall.
async fn desk_with(name: &str, release: bool) -> Desk {
    desk_before(name, release, |_, _, _, _| {}).await
}

/// [`desk_with`]; `before` is run by the member, given the launch, its
/// outcome and the paper stock's item, before that item's thread moves
/// behind the sealed wall.
async fn desk_before(name: &str, release: bool, before: impl FnOnce(&mut Client, &str, &str, &str)) -> Desk {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness(HARNESS);
    let mine = owners_assistant(&hub, &owner).await;
    let launch = member.created("project.create", json!({ "name": "Spring launch" }));
    let vault = member.created("project.create", json!({ "name": "Vault" }));
    let hive = member.created("thread.create", json!({ "project": launch, "title": "Hive" }));
    let worker = member.created("thread.create", json!({ "project": launch, "title": "Worker", "parent": { "thread": hive, "as": "helper" } }));
    let print = member.created("thread.create", json!({ "project": launch, "title": "Print run" }));
    let dinner = member.created("thread.create", json!({ "project": launch, "title": "Dinner notes", "parent": { "thread": mine, "as": "helper" } }));
    let outcome = member.created("outcome.create", json!({ "project": launch, "title": "The press kit" }));
    let kit = filed(&mut member, json!({ "outcome": outcome, "title": "Print the kit" }));
    // Ready to place (held for any role, never started by the hub itself).
    let walled = filed(&mut member, json!({ "thread": print, "title": "Order the paper stock", "holder": { "kind": "agent" }, "auto_dispatch": false }));
    let booked = filed(&mut member, json!({ "thread": dinner, "title": "Book the dinner", "holder": { "kind": "agent" }, "auto_dispatch": false }));
    hold(&mut member, &launch, &[kit.as_str(), walled.as_str(), booked.as_str()]);
    if release {
        let upsert = json!({ "item": kit, "reason": reason(&kit), "recheck_condition": recheck(&kit), "release_item": walled });
        member.done("project.set_check_in_ledger", json!({ "project": launch, "upsert_holds": [upsert] }));
    }

    before(&mut member, &launch, &outcome, &walled);
    member.done("thread.move", json!({ "thread": print, "project": vault }));
    let sealed = member.created("compartment.create", json!({ "name": "Clients", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    member.done("thread.move", json!({ "thread": dinner, "project": null }));
    Desk { _scratch: scratch, hub, member, mine, launch, hive, worker, kit, walled, booked }
}

fn as_thread(hub: &Hub, thread: &str) -> Client {
    connect_thread(hub, &ThreadId::parse(thread).unwrap(), T0)
}

fn read(client: &mut Client, name: &str, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    assert_eq!(answer["ok"], true, "`{name}`: {answer}");
    answer["result"].clone()
}

/// The project's ledger as `client` is told it by each read of
/// `record.rows` that tells it: listed full, by its `id`, and through
/// `fields` (with and without `id`), each with the whole answer.
fn ledgers(client: &mut Client, project: &str) -> Vec<(&'static str, Value, String)> {
    let mut told = Vec::new();
    let row_of = |answer: &Value| -> Value {
        answer["rows"].as_array().unwrap_or_else(|| panic!("no rows: {answer}")).iter().find(|row| row["id"] == json!(project)).cloned().unwrap_or_else(|| panic!("{project} is not seen: {answer}"))
    };
    let full = read(client, "record.rows", json!({ "collection": "projects", "view": "full", "limit": 100 }));
    told.push(("listed full", row_of(&full)["check_in_ledger"].clone(), full.to_string()));
    let one = read(client, "record.rows", json!({ "collection": "projects", "id": project }));
    told.push(("by id", row_of(&one)["check_in_ledger"].clone(), one.to_string()));
    let with_id = read(client, "record.rows", json!({ "collection": "projects", "fields": ["id", "check_in_ledger"], "limit": 100 }));
    told.push(("fields with id", row_of(&with_id)["check_in_ledger"].clone(), with_id.to_string()));
    let bare = read(client, "record.rows", json!({ "collection": "projects", "fields": ["check_in_ledger"], "limit": 100 }));
    let held: Vec<&Value> = bare["rows"].as_array().unwrap_or_else(|| panic!("no rows: {bare}")).iter().filter_map(|row| row.get("check_in_ledger")).collect();
    assert_eq!(held.len(), 1, "one ledger is told: {bare}");
    told.push(("fields alone", held[0].clone(), bare.to_string()));
    told
}

fn held_ids(ledger: &Value) -> Vec<String> {
    ledger["holds"].as_array().map(|list| list.iter().filter_map(|entry| entry["item"].as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

fn stored(member: &mut Client, project: &str) -> Value {
    let answer = read(member, "record.rows", json!({ "collection": "projects", "id": project }));
    answer["rows"][0]["check_in_ledger"].clone()
}

/// The items `client` is told by `record.rows` of items, of `among`.
fn items_seen(client: &mut Client, among: &[&str]) -> Vec<String> {
    let answer = read(client, "record.rows", json!({ "collection": "items", "limit": 500 }));
    let rows = answer["rows"].as_array().unwrap_or_else(|| panic!("no rows: {answer}"));
    among.iter().filter(|item| rows.iter().any(|row| row["id"] == json!(item))).map(|item| (*item).to_owned()).collect()
}

/// `client` is told exactly `seen` of the holds, each entry whole as
/// stored, the ledger's commitment and time as they are, and nothing of
/// `hidden` (its id or words) in any read.
fn assert_told(client: &mut Client, project: &str, kept: &Value, seen: &[&str], hidden: &[&str], who: &str) {
    for (how, ledger, answer) in ledgers(client, project) {
        assert_eq!(held_ids(&ledger), seen, "{who}, {how}: {ledger}");
        for item in seen {
            let want = kept["holds"].as_array().unwrap().iter().find(|entry| entry["item"] == json!(item)).unwrap();
            let got = ledger["holds"].as_array().unwrap().iter().find(|entry| entry["item"] == json!(item)).unwrap();
            assert_eq!(got, want, "{who}, {how}: the hold is told whole");
        }
        if seen.is_empty() {
            assert!(ledger.get("holds").is_none(), "{who}, {how}: an empty list is told: {ledger}");
        }
        assert_eq!(ledger["commitments"], json!([COMMITMENT]), "{who}, {how}: {ledger}");
        assert_eq!(ledger["updated_at"], kept["updated_at"], "{who}, {how}: {ledger}");
        for item in hidden {
            assert!(!answer.contains(&reason(item)) && !answer.contains(&recheck(item)), "{who}, {how}: the hidden hold's words are told: {answer}");
            assert!(!ledger.to_string().contains(item), "{who}, {how}: the hidden hold on {item} is told: {ledger}");
        }
    }
}

/// 1. Holds on items the work does not see are told to neither the Hive
/// nor its worker in any read of the project, each told exactly the items
/// `record.rows` of items tells it. The member reads all three; the
/// owner's assistant its own helper's too. A brief row tells no ledger.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn holds_on_items_held_from_the_work_are_left_out_of_its_project() {
    let Desk { _scratch, hub, mut member, mine, launch, hive, worker, kit, walled, booked } = desk("ledger-held-holds").await;
    let kept = stored(&mut member, &launch);
    let all = [kit.as_str(), walled.as_str(), booked.as_str()];
    assert_eq!(held_ids(&kept), all, "the premise: every hold stored: {kept}");

    for (reader, who) in [(&hive, "the Hive"), (&worker, "the worker")] {
        let mut client = as_thread(&hub, reader);
        assert_eq!(items_seen(&mut client, &all), std::slice::from_ref(&kit), "{who}: the premise: the items it sees");
        assert_told(&mut client, &launch, &kept, &[kit.as_str()], &[walled.as_str(), booked.as_str()], who);
    }
    assert_told(&mut member, &launch, &kept, &all, &[], "the member");
    let mut assistant = as_thread(&hub, &mine);
    assert_eq!(items_seen(&mut assistant, &all), [kit.clone(), booked.clone()], "the owner's assistant: the premise: the items it sees");
    assert_told(&mut assistant, &launch, &kept, &[kit.as_str(), booked.as_str()], &[walled.as_str()], "the owner's assistant");

    for (client, who) in [(&mut as_thread(&hub, &hive), "the Hive"), (&mut member, "the member")] {
        let brief = read(client, "record.rows", json!({ "collection": "projects", "view": "brief", "limit": 100 }));
        let row = brief["rows"].as_array().unwrap().iter().find(|row| row["id"] == json!(launch)).cloned().unwrap_or_else(|| panic!("{who}: {brief}"));
        assert!(row.get("check_in_ledger").is_none(), "{who}: a brief row tells the ledger: {row}");
    }

    // Only the hidden ones held: no list is told to the work (never `[]`).
    member.done("project.set_check_in_ledger", json!({ "project": launch, "remove_holds": [kit] }));
    let kept = stored(&mut member, &launch);
    assert_eq!(held_ids(&kept), [walled.as_str(), booked.as_str()], "the premise: {kept}");
    for (reader, who) in [(&hive, "the Hive"), (&worker, "the worker")] {
        let mut client = as_thread(&hub, reader);
        assert_told(&mut client, &launch, &kept, &[], &[walled.as_str(), booked.as_str()], who);
    }
    assert_told(&mut member, &launch, &kept, &[walled.as_str(), booked.as_str()], &[], "the member");
    hub.stop().await;
}

/// 2. The check-in digest (`project.check_in_state`) is stricter: it names
/// only holds on items the project's work sees, so the owner's assistant
/// is told the one on its helper's item through `record.rows` but not
/// here, and the Hive neither. The member's digest weighs the work alone.
/// Nor is an item it does not see named at all, held or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_check_in_digest_names_only_the_holds_the_work_sees() {
    let Desk { _scratch, hub, mut member, mine, launch, hive, kit, walled, booked, .. } = desk("ledger-held-digest").await;
    let mut hive_client = as_thread(&hub, &hive);
    let mut assistant = as_thread(&hub, &mine);
    for (client, who) in [(&mut member, "the member"), (&mut hive_client, "the Hive"), (&mut assistant, "the owner's assistant")] {
        let state = read(client, "project.check_in_state", json!({ "project": launch }));
        assert_eq!(held_ids(&state["ledger"]), std::slice::from_ref(&kit), "{who}: {state}");
        assert_eq!(held_ids(&state["digest"]["ledger"]), std::slice::from_ref(&kit), "{who}: {state}");
        let markdown = state["digest_markdown"].as_str().unwrap_or_else(|| panic!("{who}: no markdown: {state}"));
        assert!(markdown.contains(&reason(&kit)), "{who}: the project's own hold is not told: {markdown}");
        for (item, title) in [(&walled, "Order the paper stock"), (&booked, "Book the dinner")] {
            // An item the project's work does not see is named nowhere in
            // the digest (`check_in::BehindSight`): not among the ready
            // items, held or not, nor by its id or title.
            let digest = state["digest"].to_string();
            assert!(!digest.contains(item.as_str()) && !digest.contains(title), "{who}: {item} is named in the digest: {digest}");
            assert!(!markdown.contains(item.as_str()) && !markdown.contains(title), "{who}: {item} is told: {markdown}");
            let text = state.to_string();
            assert!(!text.contains(&reason(item)) && !text.contains(&recheck(item)), "{who}: the hidden hold's words are told: {text}");
            let held = markdown.lines().find_map(|l| l.strip_prefix("  Held: ")).unwrap_or_default();
            assert!(!held.contains(item.as_str()), "{who}: the hidden hold on {item} is told: {markdown}");
        }
        // Each section read alone is held to the same sight.
        for section in ["ledger", "needs_recovery", "stalled", "ready", "roles"] {
            let alone = read(client, "project.check_in_state", json!({ "project": launch, "section": section }));
            let text = alone.to_string();
            for (item, title) in [(&walled, "Order the paper stock"), (&booked, "Book the dinner")] {
                assert!(!text.contains(item.as_str()) && !text.contains(title) && !text.contains(&reason(item)) && !text.contains(&recheck(item)), "{who}: {item} is told by `{section}`: {text}");
            }
            assert!(section != "ledger" || alone["ledger"] == state["ledger"], "{who}: {alone}");
        }
    }
    hub.stop().await;
}

/// 3. A hold kept for a reader names the item whose close ends it
/// (`release_item`) only when that reader sees that item too: the Hive and
/// its worker are told the kit's hold without the paper stock's item, now
/// behind a sealed wall, in every read of the project and in the check-in
/// digest; the member is told it whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hold_s_release_item_is_told_only_to_who_sees_it() {
    release_item_told_only_where_seen("ledger-held-release").await;
}

/// The worker stack a thread's reads must still be answered on: three
/// quarters of the 2 MiB a test's tokio worker gets. An unoptimised build
/// gives an async fn's poll a stack slot for each arm's futures and
/// temporaries, and the reads' two large dispatchers (`board::read_here`,
/// `reads::read_seen_here`) once took over 1 MiB of it between them: this
/// file's check-in reads overflowed 2 MiB on `main`. Both now make each
/// arm's future on the heap (`reads::built_on_heap`): give a new read an
/// async fn of its own rather than raise this (wiki
/// `engineering/hub-debug-stack-headroom`). The floor under this test is
/// no read but the runner's worker (`Runner::on_events` and `Runner::run`,
/// some 1.4 MiB): where the overflow is there, it is the runner that grew.
const READ_MARGIN_STACK: usize = 1536 * 1024;

#[test]
fn a_threads_reads_are_still_answered_with_a_quarter_of_the_stack_to_spare() {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).thread_stack_size(READ_MARGIN_STACK).enable_all().build().unwrap();
    runtime.block_on(release_item_told_only_where_seen("ledger-held-release-margin"));
}

/// The kit's hold, with its release item behind a sealed wall, as each
/// caller reads it (`project.check_in_state` and `record.rows`), and the
/// work's own board (`board.read`, answered by `board::read_here`).
async fn release_item_told_only_where_seen(name: &str) {
    let Desk { _scratch, hub, mut member, launch, hive, worker, kit, walled, .. } = desk_with(name, true).await;
    let kept = stored(&mut member, &launch);
    let kit_hold = |ledger: &Value| ledger["holds"].as_array().and_then(|list| list.iter().find(|entry| entry["item"] == json!(kit)).cloned());
    assert_eq!(kit_hold(&kept).unwrap()["release_item"], json!(walled), "the premise: stored with it: {kept}");
    for (reader, who) in [(&hive, "the Hive"), (&worker, "the worker")] {
        let mut client = as_thread(&hub, reader);
        for (how, ledger, _) in ledgers(&mut client, &launch) {
            let told = kit_hold(&ledger).unwrap_or_else(|| panic!("{who}, {how}: the kit's hold is told: {ledger}"));
            assert!(told.get("release_item").is_none(), "{who}, {how}: {told}");
            assert_eq!(told["reason"], json!(reason(&kit)), "{who}, {how}: the rest of it is told: {told}");
            assert!(!ledger.to_string().contains(walled.as_str()), "{who}, {how}: {ledger}");
        }
        let state = read(&mut client, "project.check_in_state", json!({ "project": launch }));
        assert!(!state.to_string().contains(walled.as_str()), "{who}: the digest names it: {state}");
        let alone = read(&mut client, "project.check_in_state", json!({ "project": launch, "section": "ledger" }));
        assert_eq!(alone, json!({ "project": launch, "ledger": state["ledger"] }), "{who}: read alone, the same");
        assert_eq!(held_ids(&state["ledger"]), std::slice::from_ref(&kit), "{who}: {state}");
        let board = read(&mut client, "board.read", json!({ "all": true }));
        assert_eq!(board["project"], json!(launch), "{who}: its own project's board: {board}");
    }
    for (how, ledger, _) in ledgers(&mut member, &launch) {
        assert_eq!(kit_hold(&ledger).unwrap()["release_item"], json!(walled), "the member, {how}: {ledger}");
    }
    hub.stop().await;
}

/// 4. The items a project's micro check-ins saw close lately are told only
/// to who sees each: one owed by the print run, closed before it moved
/// behind the sealed wall, to neither the Hive nor its worker in any read
/// of the project; the kit's own proof to both; the member reads both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn items_closed_lately_are_told_only_where_seen() {
    let mut closed = Vec::new();
    let Desk { _scratch, hub, mut member, launch, hive, worker, .. } = desk_before("ledger-recent-closes", false, |member, _, outcome, walled| {
        let print = read(member, "record.rows", json!({ "collection": "items", "id": walled }))["rows"][0]["thread"].as_str().unwrap().to_owned();
        let proof = filed(member, json!({ "outcome": outcome, "title": "Proof the kit" }));
        let stock = filed(member, json!({ "thread": print, "title": "Weigh the paper" }));
        for item in [&proof, &stock] {
            member.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "done" } }));
        }
        closed = vec![proof, stock];
    })
    .await;
    let marks = |client: &mut Client| -> Vec<(&'static str, Value, String)> {
        let whole = read(client, "record.rows", json!({ "collection": "projects", "id": launch }));
        let listed = read(client, "record.rows", json!({ "collection": "projects", "fields": ["id", "micro_check_in_marks"], "limit": 100 }));
        let row = listed["rows"].as_array().unwrap().iter().find(|row| row["id"] == json!(launch)).cloned().unwrap_or_else(|| panic!("{listed}"));
        vec![("by id", whole["rows"][0]["micro_check_in_marks"].clone(), whole.to_string()), ("fields", row["micro_check_in_marks"].clone(), listed.to_string())]
    };
    let ids = |marks: &Value| -> Vec<String> { marks["recent_closes"].as_array().map(|l| l.iter().filter_map(|c| c["item"].as_str().map(str::to_owned)).collect()).unwrap_or_default() };
    for (how, told, _) in marks(&mut member) {
        assert_eq!(ids(&told), closed, "the member, {how}: {told}");
    }
    for (reader, who) in [(&hive, "the Hive"), (&worker, "the worker")] {
        for (how, told, answer) in marks(&mut as_thread(&hub, reader)) {
            assert_eq!(ids(&told), closed[..1], "{who}, {how}: {told}");
            assert!(!answer.contains(closed[1].as_str()), "{who}, {how}: the walled close is told: {answer}");
        }
    }
    hub.stop().await;
}

/// 5. A routine due within the hour is said in the check-in state only
/// where a read of routines tells it and the project's work sees it: the
/// one whose runs go to the paper stock's item, behind a sealed wall, to
/// nobody there, and its own to all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routine_whose_task_the_work_does_not_see_is_not_due() {
    let mut made = Vec::new();
    let Desk { _scratch, hub, mut member, mine, launch, hive, .. } = desk_before("ledger-routine-due", false, |member, launch, _, walled| {
        for (name, to) in [("Morning sweep", json!({ "kind": "new_thread" })), ("Chase the paper", json!({ "kind": "task", "item": walled }))] {
            let args = json!({ "scope": { "kind": "project", "project": launch }, "name": name, "when": { "kind": "every", "interval": 1_800_000 }, "does": { "kind": "turn", "text": "Look it over", "to": to } });
            made.push(member.created("routine.create", args));
        }
    })
    .await;
    let mut hives = as_thread(&hub, &hive);
    let routines = read(&mut hives, "record.rows", json!({ "collection": "routines", "limit": 100 })).to_string();
    assert!(routines.contains(made[0].as_str()) && !routines.contains(made[1].as_str()), "the premise: what a read of routines tells the Hive: {routines}");
    for (client, who) in [(&mut member, "the member"), (&mut hives, "the Hive"), (&mut as_thread(&hub, &mine), "the owner's assistant")] {
        let state = read(client, "project.check_in_state", json!({ "project": launch }));
        let due = state["digest"]["due"].to_string();
        assert!(due.contains(made[0].as_str()), "{who}: its own is due: {state}");
        assert_eq!(state["digest"]["due_count"], json!(1), "{who}: {due}");
        let whole = state.to_string();
        assert!(!whole.contains(made[1].as_str()) && !whole.contains("Chase the paper"), "{who}: the hidden routine is told: {whole}");
    }
    hub.stop().await;
}

/// 6. A caller is told of a routine only where its own read of routines
/// tells it, though nothing else holds the routine: a contact's
/// conversation is held from the project's threads, one removed since
/// too, so a routine whose last run went to a removed thread of work is
/// not due to it, while the member and the Hive are told it is; one naming
/// no thread is due to all three.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routine_only_the_callers_own_read_holds_is_not_due_to_it() {
    let Desk { _scratch, hub, mut member, launch, hive, .. } = desk("ledger-routine-caller").await;
    let made: Vec<String> = ["Morning sweep", "Evening sweep"]
        .into_iter()
        .map(|name| {
            let does = json!({ "kind": "turn", "text": "Look it over" });
            member.created("routine.create", json!({ "scope": { "kind": "project", "project": launch }, "name": name, "when": { "kind": "every", "interval": 1_800_000 }, "does": does }))
        })
        .collect();
    let old = member.created("thread.create", json!({ "project": launch, "title": "Old desk" }));
    member.done("thread.remove", json!({ "thread": old }));
    {
        // As its last run left it, the thread removed since.
        let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
        raw.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(raw.execute("UPDATE r_routine SET body = json_set(body, '$.last_thread', ?1) WHERE id = ?2", [&old, &made[1]]).unwrap(), 1);
    }
    member.created("contact.add", json!({ "name": "Maya", "addresses": [{ "channel": "imessage", "address": "+15550111", "kind": "phone" }] }));
    let from = ChannelAddress { kind: "phone".into(), address: "+15550111".into() };
    apply(&hub, "maya", Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", from, "hi", 1))).await;
    let maya = hub
        .record
        .read(|store| Ok(store.all::<Thread>()?.into_iter().find(|t| t.contact_conversation()).map(|t| t.id)))
        .await
        .unwrap()
        .expect("Maya's conversation");

    let owner = hub.record.read(|store| Ok(store.all::<Member>()?.into_iter().find(|m| m.role == MemberRole::Owner).map(|m| m.id))).await.unwrap().expect("the owner");
    let with = pill_hub::registry::ReadWith { now: T0, transcripts: None, past: None, places: None, way: Some(&hub.way), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let callers = [
        (Actor::Member { member: owner }, "the member", 2),
        (Actor::Thread { thread: ThreadId::parse(&hive).unwrap() }, "the Hive", 2),
        (Actor::Thread { thread: maya }, "a contact's conversation", 1),
    ];
    for (actor, who, count) in callers {
        let state = Box::pin(pill_hub::reads::read(&hub.record, &with, &actor, "project.check_in_state", json!({ "project": launch }))).await.unwrap_or_else(|why| panic!("{who}: {why}"));
        let due = state["digest"]["due"].to_string();
        assert!(due.contains(made[0].as_str()), "{who}: {state}");
        assert_eq!(due.contains(made[1].as_str()), count == 2, "{who}: {due}");
        assert_eq!(state["digest"]["due_count"], json!(count), "{who}: {due}");
        assert_eq!(state.to_string().contains("Evening sweep"), count == 2, "{who}: {state}");
    }
    hub.stop().await;
}
