//! Memory Wave M4: the curated tier and how `recall.ask` uses its budget.
//!
//! - A small workspace with no curated tier still answers from its
//!   archive, its past sessions given as passages with their date and
//!   title, a table never cut from its rows.
//! - A standing rule is given whole; a long wiki page as its outline and
//!   the sections that bear on the question, a short one whole.
//! - An answered ask is one question and answer, secrets redacted, and
//!   leaves when its answer is taken back; pages and outcomes are searched
//!   first-class.
//! - Twenty verbose archive sessions never take a concise curated page's
//!   place; a question about another time gives the archive more places.
//! - None of it reaches a contact's conversation, another project, a
//!   sealed compartment, or (the owner's own, outside every project) a
//!   thread of work or a search held to a project.
//!
//! Every name, number and secret here is synthetic.
//!
//! Run with `cargo test -p pill-hub --test recall recall_m4::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::past::Past;
use pill_hub::registry::{read as registry_read, ReadWith};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::transcript::{EntryBody, MessageFrom};
use pill_proto::wire::{EntryFrame, PastEntry, SessionBody, SessionRow, SessionsFrame};
use pill_proto::{Actor, ContactId, Envelope, MemberId, NodeId, ThreadId};
use serde_json::{json, Value};

const SECOND: i64 = 1_000;
const MINUTE: i64 = 60 * SECOND;
const DAY: i64 = 24 * 60 * MINUTE;
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";

struct Started {
    scratch: Scratch,
    hub: Hub,
    member: Client,
    owner: MemberId,
}

async fn start(name: &str, t0: i64) -> Started {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    Started { scratch, hub, member, owner }
}

async fn apply(hub: &Hub, id: &str, actor: Actor, command: pill_proto::Command) -> pill_proto::Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

/// What a read is answered with: the hub's transcripts and pages, and past
/// sessions where given. No model: the evidence is the answer.
fn with<'a>(hub: &'a Hub, past: Option<&'a Arc<Past>>, now: i64) -> ReadWith<'a> {
    ReadWith { now, transcripts: Some(&hub.transcripts), past, places: None, way: Some(&hub.way), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid }
}

async fn read(hub: &Hub, past: Option<&Arc<Past>>, now: i64, actor: &Actor, name: &str, args: Value) -> Value {
    registry_read(&hub.record, &with(hub, past, now), actor, name, args).await.unwrap_or_else(|why| panic!("{name} failed: {why}"))
}

fn thread_of(thread: &str) -> Actor {
    Actor::Thread { thread: ThreadId::parse(thread).unwrap() }
}

fn evidence_of_kind<'a>(answer: &'a Value, kind: &str) -> Vec<&'a Value> {
    answer["evidence"].as_array().unwrap().iter().filter(|e| e["kind"] == kind).collect()
}

fn kinds(answer: &Value) -> Vec<String> {
    answer["evidence"].as_array().unwrap().iter().map(|e| e["kind"].as_str().unwrap_or_default().to_owned()).collect()
}

/// A past session kept whole in `past`: one entry a line said.
fn keep_said(past: &Past, node: &NodeId, source: &str, id: &str, title: &str, changed: i64, said: &[&str]) {
    let entries: Vec<PastEntry> = said.iter().map(|text| serde_json::from_value(json!({ "from": "person", "text": text })).unwrap()).collect();
    let row = SessionRow { id: id.into(), version: 1, title: title.into(), first: said.first().copied().unwrap_or_default().into(), changed, ..Default::default() };
    let body = SessionBody { id: id.into(), version: 1, from: 0, entries, done: true, ..Default::default() };
    past.take(node, &SessionsFrame { source: source.into(), rows: vec![row], bodies: Some(vec![body]) }).unwrap();
}

fn node() -> NodeId {
    NodeId::parse("nod_01JD0000000000000000000001").unwrap()
}

/// An ask the member raises on a thread, with one text part, answered.
fn answered_ask(member: &mut Client, thread: &str, title: &str, question: &str, answer: &str) -> String {
    let raised = member.done(
        "ask.raise",
        json!({ "thread": thread, "title": title, "context": format!("{title}: a synthetic ask for the recall tests."), "blocking": false, "parts": [{ "id": "p1", "kind": "text", "question": question }] }),
    );
    let ask = raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned();
    member.done("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "text", "text": answer }, "through": "web" }));
    ask
}

fn wiki_page(member: &mut Client, project: &str, slug: &str, title: &str, body: &str) {
    member.done("wiki.write", json!({ "project": project, "slug": slug, "title": title, "summary": title, "body": body, "change_summary": "Written" }));
}

fn add_rule(member: &mut Client, owner: &MemberId, scope: Value, text: &str, at: i64) {
    member.done("rule.add", json!({ "scope": scope, "text": text, "origin": { "member": owner.to_string(), "words": text, "at": at } }));
}

fn sealed_project(member: &mut Client, name: &str) -> String {
    let project = member.created("project.create", json!({ "name": name }));
    let compartment = member.created("compartment.create", json!({ "name": format!("{name}'s"), "sealed": true }));
    member.done("project.set_compartment", json!({ "project": project, "compartment": compartment }));
    project
}

fn at(kind: &str, address: &str) -> pill_proto::ChannelAddress {
    pill_proto::ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The owner's iMessage line with the assistant on it, and a place for
/// contacts' conversations to run.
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
        name: "Guests".into(),
        location: Where::Here,
        at_once: 4,
        when_full: WhenFull::Queue,
    };
    match apply(hub, "place", me, Command::PlaceAdd(place)).await.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

/// A contact who wrote on the line, approved at `tier`, and their
/// conversation's thread.
async fn contact(hub: &Hub, owner: &MemberId, place: &pill_proto::PlaceId, name: &str, phone: &str, tier: pill_proto::Tier) -> (ContactId, ThreadId) {
    use pill_proto::command::*;
    use pill_proto::*;
    apply(hub, &format!("hi-{phone}"), Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", phone), format!("hi it's {name}"), 1))).await;
    let from = phone.to_owned();
    let request = hub.record.read(move |store| Ok(store.all::<AssistantRequest>()?.into_iter().find(|r| r.from.address == from).unwrap().id)).await.unwrap();
    let approve = ContactApprove {
        request,
        access: AccessChoice::preset(tier),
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

/// Lines said in a live thread, written as a node would and on disk.
async fn said(hub: &Hub, thread: &str, lines: &[(i64, String)], owner: &MemberId) {
    let node = NodeId::parse("nod_01JD0000000000000000000009").unwrap();
    let thread = ThreadId::parse(thread).unwrap();
    for (n, (at, text)) in lines.iter().enumerate() {
        let piece = EntryFrame {
            thread: thread.clone(),
            seq: n as u64 + 1,
            at: *at,
            block: n as u64 + 1,
            open: false,
            entry: Some(EntryBody::Message { from: MessageFrom::Member { member: owner.clone() }, text: text.clone(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None }),
            detail: None,
            turn: None,
            ask: None,
            retract: false,
        };
        let _ = hub.transcripts.take(&node, &piece);
        hub.transcripts.write(&node, piece).await;
    }
    hub.transcripts.flush().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_small_workspace_with_no_curated_tier_answers_from_passages_of_its_archive() {
    let t0 = 1_900_000_000_000;
    let Started { scratch, hub, member: _member, owner } = start("recall-m4-small", t0).await;
    let past = Past::open(&scratch.dir.join("past.db")).unwrap();
    let mut lines: Vec<String> = vec!["2030-03-04 we walked the heron gates with the warden.".into(), "| gate | code |".into(), "|---|---|".into(), "| heron | 4417 |".into(), "| egret | 5521 |".into()];
    for n in 0..120 {
        lines.push(format!("an aside {n} about the weather and the tea"));
    }
    lines.push("the warden said the heron gate code changes in spring".into());
    let said: Vec<&str> = lines.iter().map(String::as_str).collect();
    keep_said(&past, &node(), "/notes", "gates", "Gate walk notes", t0 - 30 * DAY, &said);
    keep_said(&past, &node(), "/notes", "other", "Garden plan", t0 - 20 * DAY, &["compost goes in the north bed"]);

    let me = Actor::Member { member: owner.clone() };
    let answer = read(&hub, Some(&past), t0, &me, "recall.ask", json!({ "question": "what is the heron gate code?", "project": "all" })).await;
    assert_eq!(answer["as_of"], "current", "{answer}");
    let found = evidence_of_kind(&answer, "session");
    assert_eq!(found.len(), 1, "{answer}");
    let text = found[0]["text"].as_str().unwrap();
    assert!(text.lines().next().unwrap().contains("| Gate walk notes]"), "its date and title first: {text}");
    assert!(text.contains("| gate | code |\n|---|---|\n| heron | 4417 |\n| egret | 5521 |"), "the table whole, its head and rows: {text}");
    assert!(text.contains("2030-03-04 we walked"), "the date said before the table: {text}");
    assert!(text.len() <= 5 * 1024, "{}", text.len());
    assert!(answer["evidence"].as_array().unwrap().iter().all(|e| e["tier"] == "archive"), "{answer}");
    for key in ["asks", "outcomes", "pages", "rules", "wiki", "board"] {
        assert!(answer[key].as_array().unwrap().is_empty(), "{key}: {answer}");
    }
    let search = read(&hub, Some(&past), t0, &me, "recall.search", json!({ "query": "heron gate", "project": "all" })).await;
    for key in ["asks", "outcomes", "pages"] {
        assert!(search[key].as_array().unwrap().is_empty(), "{key}: {search}");
    }
    hub.stop().await;
}

/// An uploaded session that opened with a pasted login: Memory finds it by
/// everything but its password, and never says that, searched, asked or read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_password_in_a_past_sessions_title_is_never_searched_or_read() {
    let t0 = 1_900_000_000_000;
    let Started { scratch, hub, member: _member, owner } = start("recall-m4-title-secret", t0).await;
    let past = Past::open(&scratch.dir.join("past.db")).unwrap();
    let pasted = "Proxmox https://192.0.2.10:8006 user: root@pam pass: Kestrel77 heron rack";
    keep_said(&past, &node(), "/up", "sheet", pasted, t0 - DAY, &[pasted, "the root password is Kestrel77, keep the heron rack powered"]);
    let me = Actor::Member { member: owner };
    for query in ["heron rack", "Proxmox", "root password"] {
        let found = read(&hub, Some(&past), t0, &me, "recall.search", json!({ "query": query, "project": "all" })).await;
        assert_eq!(found["sessions"].as_array().unwrap().len(), 1, "{query}: {found}");
        assert_eq!(found["sessions"][0]["title"], pasted.replace("Kestrel77", "[redacted]"), "{query}");
        assert!(!found.to_string().contains("Kestrel77"), "{query}: {found}");
    }
    let by_password = read(&hub, Some(&past), t0, &me, "recall.search", json!({ "query": "Kestrel77", "project": "all" })).await;
    assert!(by_password["sessions"].as_array().unwrap().is_empty(), "{by_password}");
    let answer = read(&hub, Some(&past), t0, &me, "recall.ask", json!({ "question": "what is on the heron rack?", "project": "all" })).await;
    assert_eq!(evidence_of_kind(&answer, "session").len(), 1, "{answer}");
    assert!(!answer.to_string().contains("Kestrel77"), "{answer}");
    let whole = read(&hub, Some(&past), t0, &me, "recall.read", json!({ "session": { "node": node().to_string(), "source": "/up", "id": "sheet" } })).await;
    assert_eq!(whole["session"]["title"], pasted.replace("Kestrel77", "[redacted]"), "{whole}");
    assert_eq!(whole["entries"].as_array().unwrap().len(), 2, "{whole}");
    assert!(!whole.to_string().contains("Kestrel77") && whole.to_string().contains("keep the heron rack powered"), "{whole}");
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rules_are_whole_and_a_long_wiki_page_is_its_outline_and_the_sections_that_bear() {
    let t0 = 1_900_000_000_000;
    let Started { scratch: _scratch, hub, mut member, owner } = start("recall-m4-whole", t0).await;
    let acme = member.created("project.create", json!({ "name": "Acme" }));
    let rule = format!("Every zephyr deploy waits for the owner's yes; {} and the release notes go out first.", "it is checked against the staging hosts, the canary and the rollback plan, ".repeat(6));
    add_rule(&mut member, &owner, json!({ "kind": "workspace" }), &rule, t0);
    let mut design = String::from("# Zephyr design\nHow the zephyr app looks.\n## Palette\nThe zephyr palette is warm amber on cream, never orange.\n");
    design.push_str("## Motion\n");
    for n in 0..120 {
        design.push_str(&format!("Motion note {n}: ease slowly, nothing bounces, keep durations short.\n"));
    }
    design.push_str("## Spacing\nAn 8px grid everywhere.\n");
    assert!(design.len() > 6 * 1024);
    wiki_page(&mut member, &acme, "zephyr-design", "Zephyr design", &design);
    let glossary = "# Zephyr glossary\n## Palette\nThe palette names the zephyr colours.\n## Tokens\nTokens hold the palette.";
    wiki_page(&mut member, &acme, "zephyr-glossary", "Zephyr glossary", glossary);

    let me = Actor::Member { member: owner.clone() };
    let now = t0 + 10 * MINUTE;
    let answer = read(&hub, None, now, &me, "recall.ask", json!({ "question": "what is the zephyr palette?", "project": "all" })).await;
    let pages = evidence_of_kind(&answer, "wiki");
    let long = pages.iter().find(|e| e["wiki"]["slug"] == "zephyr-design").unwrap_or_else(|| panic!("{answer}"));
    let text = long["text"].as_str().unwrap();
    assert!(text.contains("Outline of the page:\n- Zephyr design\n  - Palette\n  - Motion\n  - Spacing"), "the whole outline: {text}");
    assert!(text.contains("## Palette\nThe zephyr palette is warm amber on cream, never orange."), "the section whole: {text}");
    assert!(!text.contains("Motion note 60"), "never the sections that do not bear: {text}");
    assert!(text.len() <= 6 * 1024 + 64, "{}", text.len());
    assert_eq!(long["tier"], "curated");
    let short = pages.iter().find(|e| e["wiki"]["slug"] == "zephyr-glossary").unwrap_or_else(|| panic!("{answer}"));
    assert!(short["text"].as_str().unwrap().contains(glossary), "a short page whole: {short}");

    let answer = read(&hub, None, now, &me, "recall.ask", json!({ "question": "what is the rule for a zephyr deploy?", "project": "all" })).await;
    let ruled = evidence_of_kind(&answer, "rule");
    assert_eq!(ruled.len(), 1, "{answer}");
    assert_eq!(ruled[0]["text"].as_str().unwrap(), rule.split_whitespace().collect::<Vec<_>>().join(" "), "whole, never cut: {answer}");
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answered_ask_is_recalled_redacted_and_leaves_when_its_answer_is_taken_back() {
    let t0 = 1_900_000_000_000;
    let Started { scratch: _scratch, hub, mut member, owner } = start("recall-m4-asks", t0).await;
    let acme = member.created("project.create", json!({ "name": "Acme" }));
    let work = member.created("thread.create", json!({ "title": "Hosting", "project": acme }));
    let answer_text = "Use the card 4111 1111 1111 1111 and api_key=abc123secretvalue for the zephyr hosting";
    let ask = answered_ask(&mut member, &work, "Which card pays for the zephyr hosting?", "Which card should pay for the zephyr hosting?", answer_text);

    let me = Actor::Member { member: owner.clone() };
    let now = t0 + 10 * MINUTE;
    let found = read(&hub, None, now, &me, "recall.search", json!({ "query": "zephyr hosting card", "project": "all" })).await;
    let asks = found["asks"].as_array().unwrap();
    assert_eq!(asks.len(), 1, "{found}");
    let text = asks[0]["text"].as_str().unwrap();
    assert!(text.contains("Which card should pay for the zephyr hosting?") && text.contains("****1111") && text.contains("api_key=[redacted]"), "{text}");
    assert!(!found.to_string().contains("4111 1111") && !found.to_string().contains("abc123secretvalue"), "{found}");
    assert_eq!(asks[0]["source"]["label"], "[Answered ask | Project: Acme]");

    let asked = read(&hub, None, now, &me, "recall.ask", json!({ "question": "which card pays for the zephyr hosting?", "project": "all" })).await;
    let given = evidence_of_kind(&asked, "ask");
    assert_eq!(given.len(), 1, "{asked}");
    assert_eq!(given[0]["tier"], "curated");
    assert!(given[0]["text"].as_str().unwrap().contains("****1111") && !asked.to_string().contains("abc123secretvalue"), "{asked}");
    // A thread of the project reads it too.
    let its = read(&hub, None, now, &thread_of(&work), "recall.search", json!({ "query": "zephyr hosting card" })).await;
    assert_eq!(its["asks"].as_array().unwrap().len(), 1, "{its}");

    // The ask itself still holds what was answered, word for word.
    let id = pill_proto::AskId::parse(&ask).unwrap();
    let row = hub.record.read(move |store| store.find::<pill_proto::Ask>(id.as_str())).await.unwrap().unwrap();
    assert_eq!(row.parts[0].answer.as_ref().unwrap().value, pill_proto::AnswerValue::Text { text: answer_text.into() });

    member.done("ask.take_back", json!({ "ask": ask, "part": "p1" }));
    let found = read(&hub, None, now, &me, "recall.search", json!({ "query": "zephyr hosting card", "project": "all" })).await;
    assert!(found["asks"].as_array().unwrap().is_empty(), "{found}");
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pages_and_outcomes_are_searched_first_class_and_kept_to_their_project() {
    let t0 = 1_900_000_000_000;
    let Started { scratch: _scratch, hub, mut member, owner } = start("recall-m4-pages", t0).await;
    let acme = member.created("project.create", json!({ "name": "Acme" }));
    let beta = member.created("project.create", json!({ "name": "Beta" }));
    let acme_t = member.created("thread.create", json!({ "title": "Survey", "project": acme }));
    let beta_t = member.created("thread.create", json!({ "title": "Other", "project": beta }));
    let report = "# Q3 survey report\nIntro.\n## Kestrel survey\nThe kestrel count was 42 birds at the north ridge; token sk-ant-api03-ZyXwVuTsRqPoNmLkJiHgFe.\n## Budget\nUnder plan.";
    member.created("page.create", json!({ "project": acme, "title": "Q3 survey report", "kind": "report", "content": report }));
    member.created("outcome.create", json!({ "project": acme, "title": "Kestrel survey published" }));

    let me = Actor::Member { member: owner.clone() };
    let now = t0 + 10 * MINUTE;
    let found = read(&hub, None, now, &me, "recall.search", json!({ "query": "kestrel survey", "project": "all" })).await;
    let pages = found["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 1, "{found}");
    let text = pages[0]["text"].as_str().unwrap();
    assert!(text.contains("## Kestrel survey\nThe kestrel count was 42 birds") && text.contains("[redacted token]") && !text.contains("sk-ant-api03"), "{text}");
    assert!(!text.contains("Under plan"), "only the chunks that say the words: {text}");
    assert_eq!(found["outcomes"].as_array().unwrap().len(), 1, "{found}");
    assert_eq!(found["outcomes"][0]["title"], "Kestrel survey published");

    let asked = read(&hub, None, now, &me, "recall.ask", json!({ "question": "how many birds did the kestrel survey count?", "project": "all" })).await;
    assert!(evidence_of_kind(&asked, "page").iter().any(|e| e["text"].as_str().unwrap().contains("42 birds") && e["tier"] == "curated"), "{asked}");

    // Acme's own thread reads them; Beta's never.
    let its = read(&hub, None, now, &thread_of(&acme_t), "recall.search", json!({ "query": "kestrel survey" })).await;
    assert_eq!((its["pages"].as_array().unwrap().len(), its["outcomes"].as_array().unwrap().len()), (1, 1), "{its}");
    let other = read(&hub, None, now, &thread_of(&beta_t), "recall.search", json!({ "query": "kestrel survey" })).await;
    assert!(other["pages"].as_array().unwrap().is_empty() && other["outcomes"].as_array().unwrap().is_empty(), "{other}");
    assert!(!other.to_string().contains("42 birds"), "{other}");
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn twenty_verbose_archive_sessions_never_take_a_concise_curated_pages_place() {
    let t0 = 1_900_000_000_000;
    let Started { scratch, hub, mut member, owner } = start("recall-m4-quota", t0).await;
    let acme = member.created("project.create", json!({ "name": "Acme" }));
    wiki_page(&mut member, &acme, "hosting", "Hosting", "# Hosting\nThe zephyr hosting provider is Northwind Cloud since 2026-11-01.");
    let past = Past::open(&scratch.dir.join("past.db")).unwrap();
    for n in 0..20 {
        let words: Vec<String> = (0..12)
            .map(|k| format!("candidate {n}-{k}: the zephyr hosting provider question again, comparing vendor{n}x{k} pricing tiers and uptime"))
            .collect();
        let said: Vec<&str> = words.iter().map(String::as_str).collect();
        keep_said(&past, &node(), &format!("/archive{n}"), &format!("old-{n}"), &format!("Hosting review {n}"), t0 - (60 + n) * DAY, &said);
    }
    let me = Actor::Member { member: owner.clone() };
    let now = t0 + 10 * MINUTE;
    let answer = read(&hub, Some(&past), now, &me, "recall.ask", json!({ "question": "which zephyr hosting provider do we use?", "project": "all" })).await;
    let curated = evidence_of_kind(&answer, "wiki");
    assert!(curated.iter().any(|e| e["text"].as_str().unwrap().contains("Northwind Cloud")), "the concise curated page keeps its place: {answer}");
    assert!(kinds(&answer).iter().filter(|k| *k == "session").count() >= 1, "{answer}");
    let total: usize = answer["evidence"].as_array().unwrap().iter().map(|e| e.to_string().len()).sum();
    assert!(total <= 48 * 1024, "within the budget: {total}");
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_about_another_time_lifts_the_archives_share() {
    let t0 = 1_900_000_000_000;
    let Started { scratch, hub, mut member, owner } = start("recall-m4-as-of", t0).await;
    let acme = member.created("project.create", json!({ "name": "Acme" }));
    let work = member.created("thread.create", json!({ "title": "Hosting talk", "project": acme }));
    let now = t0 + 10 * MINUTE;
    let lines: Vec<(i64, String)> = (1..=16).map(|n| (now - (40 - n) * SECOND, format!("zephyr hosting provider note {n}: still on Northwind {n}"))).collect();
    said(&hub, &work, &lines, &owner).await;
    let past = Past::open(&scratch.dir.join("past.db")).unwrap();
    for n in 0..16 {
        let text = format!("zephyr hosting provider was Southwind {n} then, migration plan {n} with step {n}a and {n}b");
        keep_said(&past, &node(), &format!("/hist{n}"), &format!("hist-{n}"), &format!("Hosting {n}"), t0 - (300 + n) * DAY, &[&text]);
    }
    let me = Actor::Member { member: owner.clone() };
    let now_q = read(&hub, Some(&past), now, &me, "recall.ask", json!({ "question": "which zephyr hosting provider do we use?", "project": "all", "limit": 50 })).await;
    let then_q = read(&hub, Some(&past), now, &me, "recall.ask", json!({ "question": "which zephyr hosting provider did we originally use?", "project": "all", "limit": 50 })).await;
    assert_eq!((now_q["as_of"].as_str(), then_q["as_of"].as_str()), (Some("current"), Some("historical")));
    let sessions = |answer: &Value| kinds(answer).iter().filter(|k| *k == "session").count();
    assert!(sessions(&then_q) > sessions(&now_q), "{} then, {} now", sessions(&then_q), sessions(&now_q));
    // A window that ended long ago is about then; one open to now is not.
    let bounded = read(&hub, Some(&past), now, &me, "recall.ask", json!({ "question": "which zephyr hosting provider do we use?", "project": "all", "before": now - 30 * DAY })).await;
    assert_eq!(bounded["as_of"], "historical");
    let open = read(&hub, Some(&past), now, &me, "recall.ask", json!({ "question": "which zephyr hosting provider do we use?", "project": "all", "after": now - 3 * DAY })).await;
    assert_eq!(open["as_of"], "current");
    let ahead = read(&hub, Some(&past), now, &me, "recall.ask", json!({ "question": "what approval is needed before the public release of zephyr hosting?", "project": "all" })).await;
    assert_eq!(ahead["as_of"], "current");
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_curated_tier_never_crosses_a_contact_the_assistant_a_project_or_a_sealed_compartment() {
    let t0 = 1_900_000_000_000;
    let Started { scratch: _scratch, hub, mut member, owner } = start("recall-m4-isolation", t0).await;
    let place = assistant_line(&hub, &owner).await;
    let (_maya, maya_thread) = contact(&hub, &owner, &place, "Maya", "+15550111", pill_proto::Tier::Trusted).await;
    let acme = member.created("project.create", json!({ "name": "Acme" }));
    let beta = member.created("project.create", json!({ "name": "Beta" }));
    let vault = sealed_project(&mut member, "Vault");
    let acme_t = member.created("thread.create", json!({ "title": "Acme work", "project": acme }));
    let beta_t = member.created("thread.create", json!({ "title": "Beta work", "project": beta }));
    let vault_t = member.created("thread.create", json!({ "title": "Vault work", "project": vault }));
    let home = member.created("thread.create", json!({ "title": "Home", "harness": "a-harness" }));
    answered_ask(&mut member, &acme_t, "Zephyr acme decision", "Which zephyr plan for Acme?", "Acme takes zephyr plan amber");
    answered_ask(&mut member, &vault_t, "Zephyr vault decision", "Which zephyr plan for the vault?", "Vault takes zephyr plan sealed-teal");
    answered_ask(&mut member, &home, "Zephyr holiday", "Which zephyr trip?", "Home takes zephyr trip lilac");
    member.created("outcome.create", json!({ "project": vault, "title": "Zephyr vault audit closed" }));
    member.created("page.create", json!({ "project": acme, "title": "Zephyr acme notes", "kind": "notes", "content": "# Zephyr\nAcme zephyr notes in ochre." }));

    let now = t0 + 10 * MINUTE;
    let search = json!({ "query": "zephyr plan trip audit notes", "project": "all" });
    let text_of = |found: &Value| found.to_string();
    let me = Actor::Member { member: owner.clone() };

    // The member, everything: all three asks, the vault's outcome, the page.
    let all = read(&hub, None, now, &me, "recall.search", search.clone()).await;
    assert_eq!(all["asks"].as_array().unwrap().len(), 3, "{all}");
    for marker in ["amber", "sealed-teal", "lilac", "Zephyr vault audit closed", "ochre"] {
        assert!(text_of(&all).contains(marker), "{marker}: {all}");
    }
    // Acme's thread: Acme's alone.
    let acme_found = read(&hub, None, now, &thread_of(&acme_t), "recall.search", search.clone()).await;
    assert!(text_of(&acme_found).contains("amber") && text_of(&acme_found).contains("ochre"), "{acme_found}");
    for kept_out in ["sealed-teal", "lilac", "Zephyr vault audit"] {
        assert!(!text_of(&acme_found).contains(kept_out), "{kept_out} reached Acme: {acme_found}");
    }
    // Beta's thread: nothing of Acme's, the vault's or the owner's own.
    let beta_found = read(&hub, None, now, &thread_of(&beta_t), "recall.search", search.clone()).await;
    for kept_out in ["amber", "sealed-teal", "lilac", "ochre", "Zephyr vault audit"] {
        assert!(!text_of(&beta_found).contains(kept_out), "{kept_out} reached Beta: {beta_found}");
    }
    // The sealed vault's thread: its own compartment's alone.
    let vault_found = read(&hub, None, now, &thread_of(&vault_t), "recall.search", search.clone()).await;
    assert!(text_of(&vault_found).contains("sealed-teal") && text_of(&vault_found).contains("Zephyr vault audit closed"), "{vault_found}");
    for kept_out in ["amber", "lilac", "ochre"] {
        assert!(!text_of(&vault_found).contains(kept_out), "{kept_out} reached the vault: {vault_found}");
    }
    // The member held to Acme: never the owner's own outside every project.
    let held = read(&hub, None, now, &me, "recall.search", json!({ "query": "zephyr plan trip", "project": "Acme" })).await;
    assert!(text_of(&held).contains("amber") && !text_of(&held).contains("lilac") && !text_of(&held).contains("sealed-teal"), "{held}");
    // A contact's conversation, and any search held to a contact or the
    // assistant's conversations: none of it.
    let hers = read(&hub, None, now, &Actor::Thread { thread: maya_thread.clone() }, "recall.ask", json!({ "question": "which zephyr plan or trip?", "project": "all" })).await;
    for held in [json!({ "context": "message_assistant" }), json!({ "contact": "Maya" })] {
        let mut args = held.clone();
        args["query"] = json!("zephyr plan trip");
        args["project"] = json!("all");
        let found = read(&hub, None, now, &me, "recall.search", args).await;
        for key in ["asks", "outcomes", "pages"] {
            assert!(found[key].as_array().unwrap().is_empty(), "{held} {key}: {found}");
        }
    }
    for kept_out in ["amber", "sealed-teal", "lilac", "ochre", "Zephyr vault audit"] {
        assert!(!text_of(&hers).contains(kept_out), "{kept_out} reached Maya: {hers}");
    }
    // Asked by Acme's thread: the evidence is Acme's alone.
    let asked = read(&hub, None, now, &thread_of(&acme_t), "recall.ask", json!({ "question": "which zephyr plan was decided?" })).await;
    for kept_out in ["sealed-teal", "lilac"] {
        assert!(!text_of(&asked).contains(kept_out), "{kept_out} reached Acme's answer: {asked}");
    }
    hub.stop().await;
}

/// The owner's own assistant thread, made by the owner writing on the line.
async fn owners_assistant(hub: &Hub, owner: &MemberId) -> (pill_proto::PlaceId, ThreadId) {
    use pill_proto::command::ChannelReceived;
    let place = assistant_line(hub, owner).await;
    apply(hub, "hi-owner", Actor::Hub, pill_proto::Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", OWNER_PHONE), "Book the dentist for Tuesday", 2))).await;
    let assistant = hub.record.read(|store| Ok(store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread"))).await.unwrap();
    (place, assistant)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owners_assistant_work_is_held_to_its_own_context_and_recalled_by_its_own_thread() {
    let t0 = 1_900_000_000_000;
    let Started { scratch: _scratch, hub, mut member, owner } = start("recall-m4-owner", t0).await;
    let (place, assistant) = owners_assistant(&hub, &owner).await;
    let (_maya, maya_thread) = contact(&hub, &owner, &place, "Maya", "+15550111", pill_proto::Tier::Trusted).await;
    let acme = member.created("project.create", json!({ "name": "Acme" }));
    let acme_t = member.created("thread.create", json!({ "title": "Acme work", "project": acme }));
    answered_ask(&mut member, assistant.as_str(), "Zephyr dentist day", "Which zephyr dentist day?", "Tuesday at the lilac clinic");
    member.created("page.create", json!({ "thread": assistant.as_str(), "title": "Zephyr errands", "kind": "notes", "content": "# Errands\nZephyr errands: collect the mauve parcel." }));
    let owner_contact = hub
        .record
        .read(|store| Ok(store.all::<pill_proto::Contact>()?.into_iter().find(|c| c.tier() == pill_proto::Tier::Owner).expect("the owner's contact").id))
        .await
        .unwrap();

    let now = t0 + 10 * MINUTE;
    let me = Actor::Member { member: owner.clone() };
    let search = |held: Value| {
        let mut args = held;
        args["query"] = json!("zephyr dentist errands");
        args
    };
    let has_it = |found: &Value| found.to_string().contains("lilac clinic") || found.to_string().contains("mauve parcel");
    // The member, unheld: the owner's own, attributed to the assistant.
    let all = read(&hub, None, now, &me, "recall.search", search(json!({ "project": "all" }))).await;
    assert!(all.to_string().contains("lilac clinic") && all.to_string().contains("mauve parcel"), "{all}");
    assert_eq!(all["asks"][0]["source"]["context"], "message_assistant", "{all}");
    // Held to project work: none of it; to the assistant's: all of it.
    let work = read(&hub, None, now, &me, "recall.search", search(json!({ "project": "all", "context": "project" }))).await;
    assert!(!has_it(&work), "the owner's assistant work reached project context: {work}");
    let asked = read(&hub, None, now, &me, "recall.ask", json!({ "question": "which zephyr dentist day?", "project": "all", "context": "project" })).await;
    assert!(!has_it(&asked), "{asked}");
    let theirs = read(&hub, None, now, &me, "recall.search", search(json!({ "project": "all", "context": "message_assistant" }))).await;
    assert!(theirs.to_string().contains("lilac clinic") && theirs.to_string().contains("mauve parcel"), "{theirs}");
    // The owner left out: none of it.
    let without = read(&hub, None, now, &me, "recall.search", search(json!({ "project": "all", "exclude_contacts": [owner_contact.to_string()] }))).await;
    assert!(!has_it(&without), "{without}");
    // The owner's assistant thread recalls its own; a project's thread and
    // a contact's conversation never do.
    let own = read(&hub, None, now, &Actor::Thread { thread: assistant.clone() }, "recall.search", search(json!({}))).await;
    assert!(own.to_string().contains("lilac clinic"), "{own}");
    for other in [thread_of(&acme_t), Actor::Thread { thread: maya_thread.clone() }] {
        let found = read(&hub, None, now, &other, "recall.search", search(json!({ "project": "all" }))).await;
        assert!(!has_it(&found), "{other:?}: {found}");
    }
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removed_threads_page_is_the_members_alone() {
    let t0 = 1_900_000_000_000;
    let Started { scratch: _scratch, hub, mut member, owner } = start("recall-m4-removed-page", t0).await;
    let acme = member.created("project.create", json!({ "name": "Acme" }));
    let gone = member.created("thread.create", json!({ "title": "Gone", "project": acme }));
    let sibling = member.created("thread.create", json!({ "title": "Sibling", "project": acme }));
    member.created("page.create", json!({ "thread": gone, "title": "Zephyr findings", "kind": "notes", "content": "# Findings\nZephyr findings: the ochre valve leaks." }));
    let now = t0 + 10 * MINUTE;
    let query = json!({ "query": "zephyr findings valve", "project": "all" });
    let me = Actor::Member { member: owner.clone() };
    assert!(read(&hub, None, now, &thread_of(&sibling), "recall.search", query.clone()).await.to_string().contains("ochre valve"), "a sibling sees a live thread's page");
    member.done("thread.remove", json!({ "thread": gone }));
    let theirs = read(&hub, None, now, &me, "recall.search", query.clone()).await;
    assert!(theirs.to_string().contains("ochre valve"), "the member still reads it: {theirs}");
    let its = read(&hub, None, now, &thread_of(&sibling), "recall.search", query).await;
    assert!(!its.to_string().contains("ochre valve"), "a removed thread's page reached a sibling: {its}");
    hub.stop().await;
}

/// A thread's message on its project's board.
async fn board_post(hub: &Hub, id: &str, thread: &str, channel: &str, body: &str) {
    let args: pill_proto::BoardPostArgs = serde_json::from_value(json!({ "channel": channel, "body": body })).unwrap();
    apply(hub, id, thread_of(thread), pill_proto::Command::BoardPost(args)).await;
}

/// A thread's reply in its project's board thread `root`.
async fn board_reply(hub: &Hub, id: &str, thread: &str, root: u64, body: &str) {
    let args: pill_proto::BoardPostArgs = serde_json::from_value(json!({ "thread": root, "body": body })).unwrap();
    apply(hub, id, thread_of(thread), pill_proto::Command::BoardReply(args)).await;
}

/// The newest seq on a project's board.
async fn board_head(hub: &Hub, project: &str) -> u64 {
    let project = pill_proto::ProjectId::parse(project).unwrap();
    hub.record.read(move |store| store.board_head(&project)).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_or_a_password_is_redacted_from_every_hit_before_it_is_cut_and_whatever_its_marks() {
    let t0 = 1_900_000_000_000;
    let Started { scratch, hub, mut member, owner } = start("recall-m4-redacted-hits", t0).await;
    let pill = member.created("project.create", json!({ "name": "Pill" }));
    let worker = member.created("thread.create", json!({ "title": "Worker", "project": pill }));
    let helper = member.created("thread.create", json!({ "title": "Helper", "project": pill }));
    // A 2048-bit key's 25 lines, each telling itself apart.
    let lines: Vec<String> = (0..25).map(|n| format!("K{n:02}{}", "AbCd0123EfGh4567".repeat(4))[..64].to_owned()).collect();
    let key = format!("-----BEGIN RSA PRIVATE KEY-----\n{}\n-----END RSA PRIVATE KEY-----", lines.join("\n"));
    board_post(&hub, "root", &worker, "ops/keys", &format!("ferret deploy key:\n{key}\nrotate it after")).await;
    let root = board_head(&hub, &pill).await;
    board_reply(&hub, "reply", &helper, root, &format!("ferret replacement key:\n{key}\ndone")).await;
    member.done("thread.register", json!({ "thread": worker, "title": "Ferret rollout", "short_desc": "my password: hunter22 for the ferret box" }));
    let past = Past::open(&scratch.dir.join("past.db")).unwrap();
    keep_said(&past, &node(), "/notes", "keys", "Ferret key notes", t0 - DAY, &[&format!("ferret notes:\n{key}"), "my password: hunter22 for the ferret box"]);

    let now = t0 + 10 * MINUTE;
    let me = Actor::Member { member: owner.clone() };
    let no_key = |out: &Value| {
        let text = out.to_string();
        assert!(!text.contains("AbCd0123"), "no line of the key: {text}");
    };
    // Found by its words: the board post and the session's first message.
    let found = read(&hub, Some(&past), now, &me, "recall.search", json!({ "query": "ferret", "project": "all", "limit": 50 })).await;
    no_key(&found);
    let board = found["board"].as_array().unwrap();
    assert!(!board.is_empty() && board.iter().all(|hit| hit["text"].as_str().unwrap().contains("[redacted private key]")), "{found}");
    assert!(board.iter().all(|hit| hit["snippet"].as_str().unwrap().starts_with(hit["source"]["label"].as_str().unwrap())), "{found}");
    let sessions = found["sessions"].as_array().unwrap();
    assert!(!sessions.is_empty() && sessions.iter().all(|hit| hit["first"].as_str().unwrap().contains("[redacted private key]")), "{found}");
    let asked = read(&hub, Some(&past), now, &me, "recall.ask", json!({ "question": "what is the ferret deploy key?", "project": "all" })).await;
    no_key(&asked);
    assert!(!evidence_of_kind(&asked, "board").is_empty(), "{asked}");
    // The newest board thread, its root and latest reply.
    let recent = read(&hub, None, now, &me, "recall.ask", json!({ "question": "what discussions happened today?", "project": "all" })).await;
    no_key(&recent);
    let heads: Vec<&str> = recent["board"].as_array().unwrap().iter().filter(|hit| hit["found_by"] == "recent").map(|hit| hit["text"].as_str().unwrap()).collect();
    assert!(heads.iter().any(|head| head.contains("→ latest") && head.matches("[redacted private key]").count() == 2), "{recent}");

    // A search for the secret's own name marks it: `my [password]: …`.
    let found = read(&hub, Some(&past), now, &me, "recall.search", json!({ "query": "password", "project": "all", "limit": 50 })).await;
    assert!(!found.to_string().contains("hunter22"), "{found}");
    let threads = found["threads"].as_array().unwrap();
    assert!(threads.iter().any(|hit| hit["snippet"].as_str().unwrap().contains("password: [redacted]")), "{found}");
    for hit in threads.iter().chain(found["sessions"].as_array().unwrap()) {
        let label = hit.pointer("/source/label").or_else(|| hit.pointer("/attribution/label")).and_then(Value::as_str).unwrap();
        if let Some(snippet) = hit["snippet"].as_str() {
            assert!(snippet.starts_with(label), "its label kept: {hit}");
        }
    }
    let asked = read(&hub, Some(&past), now, &me, "recall.ask", json!({ "question": "what is my password for the ferret box?", "project": "all" })).await;
    assert!(!asked.to_string().contains("hunter22"), "{asked}");
    assert!(!asked["evidence"].as_array().unwrap().is_empty(), "{asked}");
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_in_a_wiki_paragraph_or_a_message_is_redacted_before_its_excerpt_is_cut() {
    let t0 = 1_900_000_000_000;
    let Started { scratch: _scratch, hub, mut member, owner } = start("recall-m4-redacted-excerpts", t0).await;
    let pill = member.created("project.create", json!({ "name": "Pill" }));
    let work = member.created("thread.create", json!({ "title": "Kestrel ops", "project": pill }));
    // A 4096-bit key's 50 lines, each telling itself apart.
    let lines: Vec<String> = (0..50).map(|n| format!("K{n:02}{}", "AbCd0123EfGh4567".repeat(4))[..64].to_owned()).collect();
    let key = format!("-----BEGIN RSA PRIVATE KEY-----\n{}\n-----END RSA PRIVATE KEY-----", lines.join("\n"));
    // In one paragraph with the word looked for after it: its lines are
    // joined, longer than the excerpt's room, so a window cut before its
    // secrets went would open partway through the key.
    assert!(key.chars().count() > 3_000, "{}", key.chars().count());
    let body = format!("# Kestrel ops\n## Deploy key\nThe kestrel deploy key, pasted whole:\n{key}\nAfter the key the osprey rotation runs weekly.\n## Hosts\nThe kestrel hosts sit behind the gateway.");
    wiki_page(&mut member, &pill, "kestrel-ops", "Kestrel ops", &body);
    let now = t0 + 10 * MINUTE;
    said(&hub, &work, &[(now - MINUTE, format!("kestrel notes:\n{key}\nthe osprey rotation runs weekly"))], &owner).await;

    let me = Actor::Member { member: owner.clone() };
    let no_key = |out: &Value| {
        let text = out.to_string();
        assert!(!lines.iter().any(|line| text.contains(&line[..12])) && !text.contains("AbCd0123"), "no line of the key: {text}");
    };
    let found = read(&hub, None, now, &me, "recall.search", json!({ "query": "osprey", "project": "all", "limit": 50 })).await;
    no_key(&found);
    let wiki = found["wiki"].as_array().unwrap();
    assert!(!wiki.is_empty() && wiki.iter().all(|hit| hit["snippet"].as_str().unwrap().contains("osprey")), "the word after the key still found: {found}");
    // The key went before the excerpt was cut: its mark is in it.
    assert!(wiki.iter().all(|hit| hit["snippet"].as_str().unwrap().contains("[redacted private key]")), "{found}");
    let transcripts = found["transcripts"].as_array().unwrap();
    assert!(!transcripts.is_empty(), "{found}");
    for hit in transcripts {
        let (text, snippet) = (hit["text"].as_str().unwrap(), hit["snippet"].as_str().unwrap());
        assert!(text.contains("[redacted private key]") && text.contains("osprey"), "{hit}");
        assert!(snippet.contains("[osprey]"), "{hit}");
    }
    let asked = read(&hub, None, now, &me, "recall.ask", json!({ "question": "when does the osprey rotation run?", "project": "all" })).await;
    no_key(&asked);
    for kind in ["wiki", "transcript"] {
        let evidence = evidence_of_kind(&asked, kind);
        assert!(!evidence.is_empty() && evidence.iter().any(|e| e["text"].as_str().unwrap().contains("osprey")), "{kind}: {asked}");
    }
    for key in ["wiki", "transcripts"] {
        assert!(!asked[key].as_array().unwrap().is_empty(), "{key}: {asked}");
    }
    hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_longer_than_a_snippet_in_a_past_session_is_redacted_before_its_snippet_is_cut() {
    let t0 = 1_900_000_000_000;
    let Started { scratch, hub, member: _member, owner } = start("recall-m4-redacted-past-snippet", t0).await;
    // A 4096-bit key's 50 lines as base64 writes them, `+` and `/` in each:
    // hundreds of words, far more than a snippet's, so a window cut before
    // its secrets went would open partway through the key, its header gone.
    let lines: Vec<String> = (0..50).map(|n| format!("K{n:02}q{}", "Ab+Cd/Ef9".repeat(8))[..64].to_owned()).collect();
    let key = format!("-----BEGIN RSA PRIVATE KEY-----\n{}\n-----END RSA PRIVATE KEY-----", lines.join("\n"));
    let past = Past::open(&scratch.dir.join("past.db")).unwrap();
    // Newer sessions on the same words, each in its own folder, so the one
    // with the key is never among those given whole as passages: it is
    // given by its snippet.
    for (n, team) in ["harbor", "meadow", "quarry", "lantern", "orchard"].iter().enumerate() {
        let said = format!("the {team} team: the osprey rotation runs weekly, on the {team} hosts");
        keep_said(&past, &node(), &format!("/notes/{team}"), team, &format!("{team} notes"), t0 - (n as i64 + 1) * DAY, &[&said]);
    }
    keep_said(&past, &node(), "/notes/kestrel", "kestrel", "Kestrel notes", t0 - 20 * DAY, &[&format!("kestrel notes:\n{key}\nthe osprey rotation runs weekly")]);

    let now = t0 + 10 * MINUTE;
    let me = Actor::Member { member: owner.clone() };
    let no_key = |out: &Value| {
        let text = out.to_string();
        assert!(!lines.iter().any(|line| text.contains(&line[..4])) && !text.contains("Cd/Ef") && !text.contains("Ab+Cd"), "no line of the key: {text}");
    };
    let balanced = |snippet: &str| {
        let mut depth = 0i32;
        for c in snippet.chars() {
            depth += match c {
                '[' => 1,
                ']' => -1,
                _ => 0,
            };
            assert!((0..=1).contains(&depth), "{snippet}");
        }
        assert_eq!(depth, 0, "{snippet}");
    };
    let keyed = |hit: &Value| hit.pointer("/session/id").or_else(|| hit.get("id")).and_then(Value::as_str) == Some("kestrel");

    let found = read(&hub, Some(&past), now, &me, "recall.search", json!({ "query": "osprey", "project": "all", "limit": 50 })).await;
    no_key(&found);
    let sessions = found["sessions"].as_array().unwrap();
    let hit = sessions.iter().find(|hit| keyed(hit)).unwrap_or_else(|| panic!("the session with the key: {found}"));
    let snippet = hit["snippet"].as_str().unwrap();
    assert!(snippet.contains("[redacted private key]") && snippet.contains("[osprey]"), "{hit}");
    balanced(snippet);

    let asked = read(&hub, Some(&past), now, &me, "recall.ask", json!({ "question": "when does the osprey rotation run?", "project": "all" })).await;
    no_key(&asked);
    assert!(asked["sessions"].as_array().unwrap().iter().any(keyed), "{asked}");
    let evidence = evidence_of_kind(&asked, "session");
    assert!(evidence.len() >= 6, "every session: {asked}");
    let given = evidence.iter().find(|hit| keyed(hit)).unwrap_or_else(|| panic!("the session with the key: {asked}"));
    let text = given["text"].as_str().unwrap();
    // Its snippet, on one line, never a passage under its date and title.
    assert!(!text.contains('\n'), "given by its snippet, not whole: {given}");
    assert!(text.contains("[redacted private key]") && text.contains("osprey"), "{given}");

    // Looked for by what its mark says: the mark whole, never marked in it.
    let found = read(&hub, Some(&past), now, &me, "recall.search", json!({ "query": "private key", "project": "all", "limit": 50 })).await;
    no_key(&found);
    assert!(!found.to_string().contains("[redacted [private]"), "{found}");
    for hit in found["sessions"].as_array().unwrap() {
        if let Some(snippet) = hit["snippet"].as_str() {
            balanced(snippet);
        }
    }
    hub.stop().await;
}
