//! Memory never tells a thread of an answered ask it does not see:
//! `recall.search` and `recall.ask` hold each ask of their curated tier to
//! the record's own rule (`Viewer::sees_ask`), whoever raised it and
//! whatever it names, as every command naming it does. An ask's document
//! names its own project and thread alone, so what else it names is weighed
//! as it is found:
//!
//! - the thread that raised it on another's, one whose draft was merged into
//!   it, and the one that owes an item it is about or that a draft of it
//!   closes, each behind a sealed wall or held by the owner's assistant,
//!   still there or removed since;
//! - what a sign-in or a setting of it names.
//!
//! Neither its title, its context, its answer nor its id is told, in its own
//! hit or as what replaced another document: a chain of what replaced what
//! stops at the last the thread sees. And however many are kept from it, the
//! thread finds as many of the others as it asked for.
//!
//! An ask whose threads were never behind a wall is told as ever, one a
//! removed thread left in a project among them; one it left in no project is
//! told to no thread from then on, the owner's assistant's own included. The
//! member and the hub are told of every one.
//!
//! `itm_01MB3FXGGTVF964DE5MEC851H3` (`#92633`).
//!
//! Run with `cargo test -p pill-hub --test walls sealed_ask_memory_reads::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::recall::relevance::build_turn_relevance_block_in;
use pill_hub::recall::RelevanceTold;
use pill_hub::registry::{read as registry_read, ReadWith};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
/// A word of each ask's title, of its context, and of its answer or draft.
const TITLE: &str = "Osprey hatch day";
const CONTEXT: &str = "The osprey kelpmark is asked about before the launch.";
const SAID: &str = "osprey sablemark";
/// What a thread told an ask's answer says it does. A thread that says
/// nothing is registered by the first message its first turn starts on, the
/// answer it is told among them: words of its own, not the ask's row, which
/// is what these tests are of.
const LEADS: &str = "Leads the launch";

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
    member.harness("a-harness");
    Started { _scratch: scratch, hub, member, owner }
}

async fn apply(hub: &Hub, id: &str, actor: Actor, command: Command) -> Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

fn named(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|why| panic!("`{name}`: {why}"))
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

fn as_thread(hub: &Hub, thread: &str) -> Client {
    connect_thread(hub, &ThreadId::parse(thread).unwrap(), T0)
}

fn read(client: &mut Client, name: &str, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    assert_eq!(answer["ok"], true, "`{name}`: {answer}");
    answer["result"].clone()
}

/// The ids of the asks an answer of Memory's gives.
fn asks_in(found: &Value) -> Vec<String> {
    found["asks"].as_array().unwrap_or_else(|| panic!("no asks: {found}")).iter().filter_map(|ask| ask["id"].as_str().map(str::to_owned)).collect()
}

/// What Memory tells `client` of `words`: its search's hits, and its
/// answer's evidence.
fn told(client: &mut Client, words: &str) -> [(&'static str, Value); 2] {
    [
        ("recall.search", read(client, "recall.search", json!({ "query": words }))),
        ("recall.ask", read(client, "recall.ask", json!({ "question": format!("{words}?"), "include_raw": true }))),
    ]
}

/// `client` is told of `ask` by Memory's search and its answer alike when
/// it is `seen`; else of nothing of it (`marks`, its id among them).
fn assert_told(client: &mut Client, words: &str, ask: &str, marks: &[&str], seen: bool, who: &str) {
    for (read, found) in told(client, words) {
        if seen {
            assert!(asks_in(&found).iter().any(|id| id == ask), "{who}, {read}: not told of the ask {ask}: {found}");
            continue;
        }
        let text = found.to_string();
        for mark in marks.iter().chain([&ask]) {
            assert!(!text.contains(mark), "{who}, {read}: told `{mark}` of an ask kept from it: {found}");
        }
    }
}

fn raise(client: &mut Client, args: Value) -> String {
    let done = client.done("ask.raise", args);
    done["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {done}")).to_owned()
}

/// Every part of `ask` answered by the member: in words, or yes.
fn answer(member: &mut Client, ask: &str) {
    let row = member.ask_row(ask);
    for part in row["parts"].as_array().unwrap() {
        let value = match part["spec"]["kind"].as_str() {
            Some("text") => json!({ "kind": "text", "text": SAID }),
            Some("connect") => json!({ "kind": "no" }),
            _ => json!({ "kind": "yes" }),
        };
        member.done("ask.answer", json!({ "ask": ask, "part": part["id"], "value": value, "through": "web" }));
    }
    assert_eq!(member.ask_row(ask)["state"], "answered", "the premise: answered");
}

fn question() -> Value {
    json!([{ "id": "p1", "kind": "text", "question": "Which osprey hatch day?" }])
}

fn draft(then: Option<&str>) -> Value {
    let mut part = json!({ "kind": "draft", "recipient": "Robin", "text": SAID, "required": true });
    if let Some(then) = then {
        part["then"] = json!(then);
    }
    json!([part])
}

fn filed(member: &mut Client, args: Value) -> String {
    let done = member.done("item.file", args);
    done["output"]["item"].as_str().unwrap_or_else(|| panic!("no item: {done}")).to_owned()
}

/// A project in a sealed compartment of its own.
fn sealed_project(member: &mut Client, name: &str) -> String {
    let project = member.created("project.create", json!({ "name": name }));
    let compartment = member.created("compartment.create", json!({ "name": format!("{name}'s"), "sealed": true }));
    member.done("project.set_compartment", json!({ "project": project, "compartment": compartment }));
    project
}

/// `older` marked superseded by `newer`, as an enrichment would.
async fn supersede(hub: &Hub, newer: &str, older: &str) {
    let (newer, older) = (newer.to_owned(), vec![older.to_owned()]);
    let read = newer.clone();
    let source = hub.record.read(move |store| store.curated_enrich_source(&read, 8)).await.unwrap().expect("it is enriched");
    let done = hub.record.maintain(move |store| store.curated_apply_enrichment(&newer, &source.stamp, &[], &older)).await.unwrap();
    assert!(!done.stale && done.refused == 0 && done.superseded == 1, "the premise: superseded: {done:?}");
}

/// How the ask names the other thread. It is on the lead's.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Named {
    Raised,
    Merged,
    OwesItem,
    OwesWhatADraftCloses,
}

/// Where the other thread goes once the ask is answered.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Behind {
    /// Nowhere: it stays in its project.
    Nothing,
    /// Into a sealed compartment's project.
    ASealedWall,
    /// Out of its project, to the owner's assistant whose helper it is.
    TheAssistant,
}

/// An ask on `lead`, answered, that names `other` as `how` says.
fn answered(hub: &Hub, member: &mut Client, project: &str, lead: &str, other: &str, how: Named) -> String {
    let on_lead = |parts: Value| json!({ "thread": lead, "title": TITLE, "context": CONTEXT, "blocking": false, "parts": parts });
    let ask = match how {
        Named::Raised => raise(&mut as_thread(hub, other), on_lead(question())),
        Named::Merged => {
            let first = raise(member, on_lead(draft(None)));
            let again = raise(member, json!({ "thread": other, "title": TITLE, "context": CONTEXT, "blocking": false, "parts": draft(None) }));
            assert_eq!(first, again, "the premise: one ask of two drafts");
            first
        }
        Named::OwesItem | Named::OwesWhatADraftCloses => {
            let owner = member_id(member);
            let item = filed(member, json!({ "project": project, "thread": other, "title": "Thank the warden", "holder": { "kind": "member", "member": owner } }));
            let mut args = on_lead(if how == Named::OwesItem { question() } else { draft(Some(&item)) });
            if how == Named::OwesItem {
                args["item"] = json!(item);
            }
            raise(member, args)
        }
    };
    let row = member.ask_row(&ask);
    assert!(row["thread"] == json!(lead) && row["project"] == json!(project), "{how:?}: the premise: on the lead: {row}");
    answer(member, &ask);
    ask
}

/// The member's own id, as the record holds him.
fn member_id(member: &mut Client) -> String {
    let rows = read(member, "record.rows", json!({ "collection": "members" }));
    rows["rows"][0]["id"].as_str().unwrap_or_else(|| panic!("no member: {rows}")).to_owned()
}

/// An answered ask that names a thread is told to another of the project
/// before that thread goes anywhere, and after only where it went behind
/// nothing; removed from there, the same.
async fn names_a_thread(how: Named, name: &str) {
    for behind in [Behind::Nothing, Behind::ASealedWall, Behind::TheAssistant] {
        // Who raised it is weighed for a sealed wall alone, as ever.
        if (how, behind) == (Named::Raised, Behind::TheAssistant) {
            continue;
        }
        let what = format!("{how:?}, behind {behind:?}");
        let Started { _scratch, hub, mut member, owner } = start(&format!("ask-memory-{name}-{behind:?}")).await;
        let launch = member.created("project.create", json!({ "name": "Launch" }));
        let vault = sealed_project(&mut member, "Vault");
        let lead = member.created("thread.create", json!({ "project": launch, "title": "Lead", "short_desc": LEADS }));
        let watcher = member.created("thread.create", json!({ "project": launch, "title": "Watcher" }));
        let parent = if behind == Behind::TheAssistant { owners_assistant(&hub, &owner).await } else { lead.clone() };
        let other = member.created("thread.create", json!({ "project": launch, "title": "Side helper", "parent": { "thread": parent, "as": "helper" } }));
        let ask = answered(&hub, &mut member, &launch, &lead, &other, how);
        let marks = [TITLE, "kelpmark", "sablemark"];
        let mut watching = as_thread(&hub, &watcher);
        assert_told(&mut watching, "osprey hatch", &ask, &marks, true, &format!("{what}: the premise: before"));

        match behind {
            Behind::Nothing => {}
            Behind::ASealedWall => drop(member.done("thread.move", json!({ "thread": other, "project": vault }))),
            Behind::TheAssistant => drop(member.done("thread.move", json!({ "thread": other, "project": null }))),
        }
        let seen = behind == Behind::Nothing;
        assert_told(&mut watching, "osprey hatch", &ask, &marks, seen, &format!("{what}: with it there"));
        assert_told(&mut member, "osprey hatch", &ask, &marks, true, &format!("{what}: the member"));

        member.done("thread.remove", json!({ "thread": other }));
        assert_told(&mut watching, "osprey hatch", &ask, &marks, seen, &format!("{what}: with it removed"));
        assert_told(&mut member, "osprey hatch", &ask, &marks, true, &format!("{what}: the member, with it removed"));
        hub.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ask_a_thread_behind_a_wall_raised_is_not_told() {
    names_a_thread(Named::Raised, "raised").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ask_a_draft_from_behind_a_wall_joined_is_not_told() {
    names_a_thread(Named::Merged, "merged").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ask_about_an_item_owed_behind_a_wall_is_not_told() {
    names_a_thread(Named::OwesItem, "owes").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_draft_that_closes_an_item_owed_behind_a_wall_is_not_told() {
    names_a_thread(Named::OwesWhatADraftCloses, "closes").await;
}

/// An answered sign-in to an account, and an answered change of a setting,
/// of a project sealed since: neither is told from then on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ask_whose_parts_name_what_was_sealed_since_is_not_told() {
    let Started { _scratch, hub, mut member, owner } = start("ask-memory-parts").await;
    let me = Actor::Member { member: owner.clone() };
    let launch = member.created("project.create", json!({ "name": "Launch" }));
    let vault = member.created("project.create", json!({ "name": "Vault" }));
    let worker = member.created("thread.create", json!({ "project": launch, "title": "Print run", "short_desc": LEADS }));
    let watcher = member.created("thread.create", json!({ "project": launch, "title": "Watcher" }));
    let key = named("account.add", json!({ "name": "Osprey key", "provider": "a provider", "kind": "key", "plan": "", "format": "messages", "address": "https://models.example", "credential": "the key of the vault" }));
    apply(&hub, "key", me.clone(), key).await;
    let vault_only = Reach { projects: ProjectReach::Only { projects: vec![ProjectId::parse(&vault).unwrap()] }, ..Reach::nowhere() };
    apply(&hub, "reach", me.clone(), Command::ReachSet(ReachSet { target: ReachTarget::Account { account: "Osprey key".into() }, reach: Some(vault_only), force: true, inherit: false })).await;

    let sign_in = raise(&mut member, json!({ "thread": worker, "title": TITLE, "context": CONTEXT, "blocking": false, "parts": [{ "kind": "connect", "account": "Osprey key", "required": true }] }));
    answer(&mut member, &sign_in);
    let filters = Command::ProjectSetMemoryFilters(ProjectSetMemoryFilters { project: ProjectId::parse(&vault).unwrap(), default_excluded: Some(true), interests: None });
    let asked = apply(&hub, "filters", Actor::Thread { thread: ThreadId::parse(&worker).unwrap() }, filters).await;
    let Output::Raised { ask } = &asked.output else { panic!("the premise: the member is asked: {:?}", asked.output) };
    assert!(ask.parts.iter().any(|p| matches!(&p.spec, PartSpec::Change { of: Some(ChangeOf::Setting { .. }), .. })), "the premise: a setting's change: {ask:?}");
    let (setting, setting_title) = (ask.id.to_string(), ask.title.clone());
    answer(&mut member, &setting);

    let mut watching = as_thread(&hub, &watcher);
    assert_told(&mut watching, "osprey hatch", &sign_in, &[], true, "the premise: the sign-in, before");
    assert_told(&mut watching, &setting_title, &setting, &[], true, "the premise: the setting, before");
    let compartment = member.created("compartment.create", json!({ "name": "Clients", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": compartment }));
    assert_told(&mut watching, "osprey hatch", &sign_in, &[TITLE, "kelpmark", "Osprey key"], false, "the sign-in");
    // Its title is what is asked here, so its id alone tells it apart.
    assert_told(&mut watching, &setting_title, &setting, &[], false, "the setting");
    assert_told(&mut member, "osprey hatch", &sign_in, &[], true, "the member, the sign-in");
    assert_told(&mut member, &setting_title, &setting, &[], true, "the member, the setting");
    hub.stop().await;
}

/// What replaced a document is named only where the thread sees that ask: a
/// chain stops at the last it sees, never past one it does not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_replaced_a_document_is_never_an_ask_kept_from_the_thread() {
    let Started { _scratch, hub, mut member, .. } = start("ask-memory-superseded").await;
    let launch = member.created("project.create", json!({ "name": "Launch" }));
    let vault = sealed_project(&mut member, "Vault");
    let lead = member.created("thread.create", json!({ "project": launch, "title": "Lead", "short_desc": LEADS }));
    let watcher = member.created("thread.create", json!({ "project": launch, "title": "Watcher" }));
    let other = member.created("thread.create", json!({ "project": launch, "title": "Side helper", "parent": { "thread": lead, "as": "helper" } }));
    let written = member.done("wiki.write", json!({ "project": launch, "slug": "plover-count", "title": "Plover count", "summary": "Plover count", "body": "# Plover\nThe plover count is on paper.", "change_summary": "Written" }));
    let page = format!("wiki:{}", written["output"]["page"].as_str().unwrap_or_else(|| panic!("no page: {written}")));
    let mut plain = |title: &str| {
        let ask = raise(&mut member, json!({ "thread": lead, "title": title, "context": "A plover count is asked for.", "blocking": false, "parts": [{ "id": "p1", "kind": "text", "question": format!("{title}?") }] }));
        answer(&mut member, &ask);
        ask
    };
    // first -> second -> hidden; alone -> its -> last; the page -> paged.
    let (first, second, alone) = (plain("Plover first"), plain("Plover second"), plain("Plover alone"));
    let kept: Vec<String> = ["Heron ledger", "Curlew ledger", "Dunlin ledger"]
        .iter()
        .map(|title| {
            let ask = raise(&mut as_thread(&hub, &other), json!({ "thread": lead, "title": title, "context": "It is kept elsewhere.", "blocking": false, "parts": [{ "id": "p1", "kind": "text", "question": "Where is it kept?" }] }));
            answer(&mut member, &ask);
            ask
        })
        .collect();
    let last = raise(&mut member, json!({ "thread": lead, "title": "Plover last", "context": "A plover count is asked for.", "blocking": false, "parts": question() }));
    answer(&mut member, &last);
    let doc = |ask: &str| format!("ask:{ask}");
    supersede(&hub, &doc(&second), &doc(&first)).await;
    supersede(&hub, &doc(&kept[0]), &doc(&second)).await;
    supersede(&hub, &doc(&kept[1]), &doc(&alone)).await;
    supersede(&hub, &doc(&last), &doc(&kept[1])).await;
    supersede(&hub, &doc(&kept[2]), &page).await;

    // Each document by what Memory's search says replaced it.
    let replaced = |client: &mut Client| -> Vec<Option<String>> {
        let found = read(client, "recall.search", json!({ "query": "plover" }));
        let of = |list: &str, key: &str, id: &str| {
            let hit = found[list].as_array().unwrap().iter().find(|hit| hit[key] == id).unwrap_or_else(|| panic!("no {id}: {found}"));
            hit["superseded_by"].as_str().map(str::to_owned)
        };
        vec![of("asks", "id", &first), of("asks", "id", &second), of("asks", "id", &alone), of("wiki", "slug", "plover-count")]
    };
    let whole = vec![Some(doc(&kept[0])), Some(doc(&kept[0])), Some(doc(&last)), Some(doc(&kept[2]))];
    let mut watching = as_thread(&hub, &watcher);
    assert_eq!(replaced(&mut watching), whole, "the premise: before the wall");
    member.done("thread.move", json!({ "thread": other, "project": vault }));
    for gone in [false, true] {
        if gone {
            member.done("thread.remove", json!({ "thread": other }));
        }
        assert_eq!(replaced(&mut watching), vec![Some(doc(&second)), None, None, None], "a chain past what it sees (removed: {gone})");
        for (read, found) in told(&mut watching, "plover count") {
            let text = found.to_string();
            for mark in ["Heron ledger", "Curlew ledger", "Dunlin ledger"].into_iter().chain(kept.iter().map(String::as_str)) {
                assert!(!text.contains(mark), "{read}: told of `{mark}` (removed: {gone}): {found}");
            }
        }
        assert_eq!(replaced(&mut member), whole, "the member (removed: {gone})");
    }
    hub.stop().await;
}

/// However many asks are kept from it, a thread finds as many of the others
/// as it asked for, and what else its words find beside them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn asks_kept_from_a_thread_never_take_the_places_of_those_it_sees() {
    let Started { _scratch, hub, mut member, .. } = start("ask-memory-limit").await;
    let launch = member.created("project.create", json!({ "name": "Launch" }));
    let vault = sealed_project(&mut member, "Vault");
    let lead = member.created("thread.create", json!({ "project": launch, "title": "Lead", "short_desc": LEADS }));
    let watcher = member.created("thread.create", json!({ "project": launch, "title": "Watcher" }));
    let other = member.created("thread.create", json!({ "project": launch, "title": "Side helper", "parent": { "thread": lead, "as": "helper" } }));
    let me = member_id(&mut member);
    let item = filed(&mut member, json!({ "project": launch, "thread": other, "title": "Thank the warden", "holder": { "kind": "member", "member": me } }));
    // Those kept from it say the word most, so they are found first.
    for n in 0..45 {
        let ask = raise(&mut member, json!({ "thread": lead, "item": item, "title": format!("Osprey osprey {n}"), "blocking": false, "parts": question() }));
        answer(&mut member, &ask);
    }
    let long = "the ringing station keeps its notes in the long shed by the north ridge ".repeat(12);
    let open: Vec<String> = (0..3)
        .map(|n| {
            let ask = raise(&mut member, json!({ "thread": lead, "title": format!("Ringing station note {n}"), "context": format!("{long} beside an osprey."), "blocking": false, "parts": [{ "id": "p1", "kind": "text", "question": "Which shed?" }] }));
            answer(&mut member, &ask);
            ask
        })
        .collect();
    let outcome = member.created("outcome.create", json!({ "project": launch, "title": format!("The station and its shed, {} with an osprey", "well kept through every season ".repeat(2)) }));
    member.done("thread.move", json!({ "thread": other, "project": vault }));

    let mut watching = as_thread(&hub, &watcher);
    let found = read(&mut watching, "recall.search", json!({ "query": "osprey", "limit": 3 }));
    let (mut got, mut want) = (asks_in(&found), open.clone());
    got.sort();
    want.sort();
    assert_eq!(got, want, "the three it sees, and no fewer: {found}");
    assert!(found["outcomes"].as_array().unwrap().iter().any(|hit| hit["id"] == json!(outcome)), "and the outcome: {found}");
    let answered = read(&mut watching, "recall.ask", json!({ "question": "osprey?", "limit": 3, "include_raw": true }));
    assert!(asks_in(&answered).iter().any(|id| open.contains(id)), "the answer has one it sees: {answered}");
    assert!(!answered.to_string().contains("Osprey osprey"), "and none it does not: {answered}");
    hub.stop().await;
}

/// An answered ask in no project, on a thread of none: the owner's assistant
/// is told of it while that thread is there, and is not once the thread is
/// removed (`Viewer::sees_ask` fails closed: no project says whose it was).
/// The member is told of it either way.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ask_in_no_project_is_told_to_no_thread_once_its_own_is_removed() {
    let Started { _scratch, hub, mut member, owner } = start("ask-memory-no-project").await;
    let assistant = owners_assistant(&hub, &owner).await;
    let errands = member.created("thread.create", json!({ "title": "Errands", "short_desc": LEADS, "harness": "a-harness" }));
    let ask = raise(&mut member, json!({ "thread": errands, "title": TITLE, "context": CONTEXT, "blocking": false, "parts": question() }));
    let row = member.ask_row(&ask);
    assert!(row["project"].is_null() && row["thread"] == json!(errands), "the premise: in no project: {row}");
    answer(&mut member, &ask);
    let marks = [TITLE, "kelpmark", "sablemark"];
    let mut assisting = as_thread(&hub, &assistant);
    assert_told(&mut assisting, "osprey hatch", &ask, &marks, true, "the owner's assistant, with its thread there");
    member.done("thread.remove", json!({ "thread": errands }));
    assert_told(&mut assisting, "osprey hatch", &ask, &marks, false, "the owner's assistant, with its thread removed");
    assert_told(&mut member, "osprey hatch", &ask, &marks, true, "the member, with its thread removed");
    hub.stop().await;
}

/// The hub, which reads for no thread, is told of every ask, as the member
/// is: one kept from the project's own threads, and what it replaced.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hub_is_told_of_an_ask_kept_from_every_thread_of_its_project() {
    let Started { _scratch, hub, mut member, .. } = start("ask-memory-hub").await;
    let launch = member.created("project.create", json!({ "name": "Launch" }));
    let vault = sealed_project(&mut member, "Vault");
    let lead = member.created("thread.create", json!({ "project": launch, "title": "Lead", "short_desc": LEADS }));
    let watcher = member.created("thread.create", json!({ "project": launch, "title": "Watcher" }));
    let other = member.created("thread.create", json!({ "project": launch, "title": "Side helper", "parent": { "thread": lead, "as": "helper" } }));
    let plain = raise(&mut member, json!({ "thread": lead, "title": "Osprey hatch week", "blocking": false, "parts": question() }));
    answer(&mut member, &plain);
    let kept = answered(&hub, &mut member, &launch, &lead, &other, Named::Raised);
    supersede(&hub, &format!("ask:{kept}"), &format!("ask:{plain}")).await;
    member.done("thread.move", json!({ "thread": other, "project": vault }));
    assert_told(&mut as_thread(&hub, &watcher), "osprey hatch", &kept, &[TITLE, "kelpmark"], false, "the premise: a thread of its project");

    let with = ReadWith { now: T0, transcripts: Some(&hub.transcripts), past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: Shown::Unsaid };
    for (name, args) in [("recall.search", json!({ "query": "osprey hatch", "project": "all" })), ("recall.ask", json!({ "question": "osprey hatch?", "project": "all", "include_raw": true }))] {
        let found = Box::pin(registry_read(&hub.record, &with, &Actor::Hub, name, args)).await.unwrap_or_else(|why| panic!("`{name}`: {why}"));
        assert!(asks_in(&found).contains(&kept), "{name}: the hub is told of it: {found}");
        let replaced = found["asks"].as_array().unwrap().iter().find(|hit| hit["id"] == json!(plain)).unwrap_or_else(|| panic!("{name}: no {plain}: {found}"));
        assert_eq!(replaced["superseded_by"], json!(format!("ask:{kept}")), "{name}: and that it replaced another: {found}");
    }
    hub.stop().await;
}

/// However many asks are kept from a thread, its turn is told of one it sees
/// that bears on it: those kept from it never take its place among what a
/// turn weighs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn asks_kept_from_a_thread_never_crowd_one_it_sees_out_of_its_turn() {
    let Started { _scratch, hub, mut member, .. } = start("ask-memory-turn").await;
    let launch = member.created("project.create", json!({ "name": "Launch" }));
    let vault = sealed_project(&mut member, "Vault");
    let lead = member.created("thread.create", json!({ "project": launch, "title": "Lead", "short_desc": LEADS }));
    let watcher = member.created("thread.create", json!({ "project": launch, "title": "Watcher" }));
    let other = member.created("thread.create", json!({ "project": launch, "title": "Side helper", "parent": { "thread": lead, "as": "helper" } }));
    let me = member_id(&mut member);
    let item = filed(&mut member, json!({ "project": launch, "thread": other, "title": "Thank the warden", "holder": { "kind": "member", "member": me } }));
    // Better matches than the one it sees, and more than a turn weighs.
    let mut kept = Vec::new();
    for n in 0..24 {
        let ask = raise(&mut member, json!({ "thread": lead, "item": item, "title": format!("Osprey lantern supplier {n}"), "blocking": false, "parts": question() }));
        answer(&mut member, &ask);
        kept.push(format!("ask:{ask}"));
    }
    let long = "the ringing station keeps its notes in the long shed by the north ridge ".repeat(3);
    let seen = raise(&mut member, json!({ "thread": lead, "title": "Osprey lantern supplier for the ringing station", "context": long, "blocking": false, "parts": [{ "id": "p1", "kind": "text", "question": "Which shed?" }] }));
    answer(&mut member, &seen);
    let seen = format!("ask:{seen}");
    let watcher = ThreadId::parse(&watcher).unwrap();
    let turn = || {
        let (hub, id) = (&hub, watcher.clone());
        async move {
            hub.record
                .read(move |store| {
                    let row = store.find::<Thread>(id.as_str())?.expect("the thread is there");
                    Ok(build_turn_relevance_block_in(&[], store, &row, "Order from the osprey lantern supplier", None, &RelevanceTold::default(), T0))
                })
                .await
                .unwrap()
        }
    };
    let before = turn().await;
    assert!(!before.injected.is_empty() && before.injected.iter().all(|id| kept.contains(id)), "the premise: the others match better: {before:?}");
    member.done("thread.move", json!({ "thread": other, "project": vault }));
    let after = turn().await;
    assert_eq!(after.injected, [seen].into(), "the one it sees, and no other: {after:?}");
    hub.stop().await;
}
