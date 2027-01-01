//! Which integrations a thread is offered (BRIEF-E9 section 7), with a
//! stand-in node: what the hub does with a call that names one, and what a
//! refusal says the thread is offered. No thread's list of tools names any
//! integration: an id's field says only how to list them, the same for
//! every thread.
//!
//! Each project's threads are offered its own inbox and no other's; a
//! thread outside projects only the ones for everywhere; of one kind, the
//! one scoped to the project wins over the one for everywhere. Two still
//! level are both offered, and nobody is asked which: the member says so
//! himself when he wants one, and his choice holds, across a restart too.
//! The asks an earlier hub raised by itself about it are withdrawn at
//! start; no other ask is touched.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, SystemClock};
use pill_proto::command::{AskRaise, IntegrationAsk};
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, ToolCallFrame, ToolResult, ToolsOrder, TurnOutcome};
use pill_proto::{Actor, Ask, AskFrom, AskId, AskState, Command, Envelope, Integration, Output, ThreadId};
use serde_json::{json, Value};

const QUICK: Duration = Duration::from_secs(10);

fn turn_of(frame: &HubFrame) -> Option<StartTurn> {
    match frame {
        HubFrame::StartTurn(turn) => Some(turn.clone()),
        _ => None,
    }
}

fn result_of(frame: &HubFrame) -> Option<ToolResult> {
    match frame {
        HubFrame::ToolResult(result) => Some(result.clone()),
        _ => None,
    }
}

/// Has the hub make its list of tools, and waits for it. Each start of a hub
/// makes it once, the first time it is asked for, seconds on a machine under
/// load: left to a thread's first turn, the wait for that turn holds it too.
fn tools_made(client: &mut Client) {
    let made = client.ask(json!({ "do": "tools" }));
    assert_eq!(made["ok"], true, "{made}");
}

/// The next turn, and the list of tools sent before it, if one was.
async fn next_turn(node: &mut StandIn) -> (Option<ToolsOrder>, StartTurn) {
    let mut tools = None;
    let turn = node
        .until("a turn", |frame| {
            if let HubFrame::Tools(order) = frame {
                tools = Some(order.clone());
            }
            turn_of(frame)
        })
        .await;
    node.applied(&turn.id).await;
    (tools, turn)
}

/// Ends the turn a node holds, at these pieces.
async fn end_turn(node: &mut StandIn, client: &mut Client, thread: &str, from: u64) {
    let id = thread_id(thread);
    node.send(&NodeFrame::Entry(mark_piece(&id, from, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(&id, from + 1, ended(TurnOutcome::Completed)))).await;
    client.at_rest(thread, from - 1, QUICK);
}

/// The schema of a connection's id in a tool's input, wherever it is.
fn connection_schema(value: &Value) -> Option<&Value> {
    match value {
        Value::Object(map) => {
            if map.get("pattern").and_then(Value::as_str).is_some_and(|pattern| pattern.starts_with("^con_")) {
                return Some(value);
            }
            map.values().find_map(connection_schema)
        }
        Value::Array(items) => items.iter().find_map(connection_schema),
        _ => None,
    }
}

/// A connection's id that is no connection's.
const MISSING: &str = "con_01M9A5T4XQ0S44Q5BAK8ENDVZC";

/// What a list of tools says of a connection's id: one line, the same for
/// every thread, with no connection named and no list of ids.
fn lists_none(tools: &ToolsOrder) {
    for name in ["connection_test", "wait_add"] {
        let tool = tools.tools.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("{name} is offered"));
        let schema = connection_schema(&tool.input).unwrap_or_else(|| panic!("{name} names a connection"));
        assert!(schema.get("enum").is_none(), "{name} lists ids: {schema}");
        assert_eq!(schema["description"], pill_hub::tools::CONNECTION_ID_SAYS, "{name}: {schema}");
    }
}

/// The connections a thread is offered, as a call naming one that is not
/// there is told them, sorted, and the line that told them.
async fn offered(node: &mut StandIn, thread: &ThreadId, call_id: &str) -> (Vec<String>, String) {
    let refused = answer(node, call(call_id, thread, "connection_test", json!({ "connection": MISSING }))).await;
    let why = refused.error.expect("a connection that is not there is refused");
    let said = why.lines().last().unwrap_or_default().to_owned();
    let mut ids: Vec<String> = said.match_indices("(con_").map(|(at, _)| said[at + 1..].chars().take_while(|c| *c != ')').collect()).collect();
    ids.sort();
    (ids, said)
}

fn sorted(ids: &[&String]) -> Vec<String> {
    let mut ids: Vec<String> = ids.iter().map(|id| (*id).clone()).collect();
    ids.sort();
    ids
}

/// A connection of a kind it declares (`email`, `calendar`).
fn inbox(client: &mut Client, name: &str, kind: &str) -> String {
    client.created(
        "connection.make",
        json!({
            "name": name,
            "kind": kind,
            "reader": "blob:reader-1",
            "runs_on": { "on": "kind", "kind": "any" },
            "declares": { "reads": [{ "what": kind }] },
            "credential": format!("mail/{name}")
        }),
    )
}

fn scope_to(client: &mut Client, connection: &str, projects: &[&str]) {
    client.done("reach.set", json!({ "target": { "kind": "connection", "connection": connection }, "reach": { "projects": { "kind": "only", "projects": projects }, "threads": { "kind": "none" } } }));
}

fn call(call: &str, thread: &ThreadId, tool: &str, arguments: Value) -> NodeFrame {
    NodeFrame::ToolCall(ToolCallFrame { call: call.into(), thread: thread.clone(), tool: tool.into(), arguments, at: now_ms() })
}

async fn answer(node: &mut StandIn, frame: NodeFrame) -> ToolResult {
    node.send(&frame).await;
    node.until("the tool's result", result_of).await
}

fn asks_on(client: &mut Client, thread: &str) -> Vec<Value> {
    let rows = client.get("rows", json!({ "kind": "ask" })).as_array().cloned().unwrap_or_default();
    rows.into_iter().map(|row| row["row"].clone()).filter(|row| row["thread"] == thread).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_thread_is_offered_only_the_integrations_whose_scope_covers_it() {
    let scratch = Scratch::new("scope");
    let hub = HubProcess::start(&scratch.dir, &[FULL_SURFACE]);
    let mut client = hub.client();
    client.harness("a-harness");
    tools_made(&mut client);
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;

    let launch = client.created("project.create", json!({ "name": "Spring launch" }));
    let office = client.created("project.create", json!({ "name": "The office move" }));
    let work = inbox(&mut client, "Work email", "email");
    let home = inbox(&mut client, "Home email", "email");
    let old = inbox(&mut client, "Old email", "email");
    let calendar = inbox(&mut client, "Shared calendar", "calendar");
    scope_to(&mut client, &work, &[&launch]);
    scope_to(&mut client, &home, &[&office]);

    // A thread of the launch: its own inbox, and the calendar for
    // everywhere beside it. Not the office's, and not the old inbox for
    // everywhere, which the launch's own inbox wins over.
    let thread = client.created("thread.create", json!({ "title": "Launch mail", "project": launch, "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Read the launch mail" }));
    let (tools, _) = next_turn(&mut node).await;
    let launch_list = tools.expect("a new thread is sent its tools").tools;
    lists_none(&ToolsOrder { id: String::new(), thread: tid.clone(), tools: launch_list.clone() });
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;
    let (ids, said) = offered(&mut node, &tid, "o1").await;
    assert_eq!(ids, sorted(&[&work, &calendar]));
    assert!(said.contains("Work email") && said.contains("Shared calendar") && !said.contains("Home email"), "{said}");

    // A call that names one it is not offered is refused by the hub, with
    // the reason; it never reaches the record.
    let no = answer(&mut node, call("c1", &tid, "connection_test", json!({ "connection": home }))).await;
    let why = no.error.expect("refused");
    assert!(why.contains("`Home email` is not offered to this thread") && why.contains("does not cover this thread's project"), "{why}");
    // And says what it is offered of that kind, so the next call names one.
    assert!(why.ends_with(&said), "{why}");
    let no = answer(&mut node, call("c2", &tid, "connection_test", json!({ "connection": old }))).await;
    let why = no.error.expect("refused");
    assert!(why.contains("`Old email` is not offered") && why.contains("`Work email` names this thread's project") && why.ends_with(&said), "{why}");
    let yes = answer(&mut node, call("c3", &tid, "connection_test", json!({ "connection": work }))).await;
    assert!(yes.error.as_deref().is_none_or(|why| !why.contains("not offered")), "{yes:?}");

    // A wait on the office's inbox from the launch's work: refused when the
    // thread sets it, and when the member does (the record's own check).
    // The member holds the item, so no worker is opened to place it: a
    // thread's wait is refused while one's turn runs (`check_placing`).
    let filed = client.done("item.file", json!({ "project": launch, "title": "Answer the printer", "holder": { "kind": "member", "member": hub.owner } }));
    let item = filed["output"]["item"].as_str().unwrap().to_owned();
    let needing = |connection: &str| json!({ "waiter": { "kind": "item", "item": item }, "on": { "kind": "needs", "of": { "kind": "connection", "connection": connection } }, "why": "the replies come there" });
    let no = answer(&mut node, call("c4", &tid, "wait_add", needing(&home))).await;
    assert!(no.error.as_deref().is_some_and(|why| why.contains("`Home email` is not offered")), "{no:?}");
    assert!(client.cmd("wait.add", needing(&home)).is_err(), "a wait outside the inbox's scope is refused when it is set");
    let yes = answer(&mut node, call("c5", &tid, "wait_add", needing(&work))).await;
    assert_eq!(yes.error, None, "{yes:?}");
    node.send(&NodeFrame::Entry(mark_piece(&tid, 2, ended(TurnOutcome::Completed)))).await;
    client.at_rest(&thread, 1, QUICK);

    // The office's thread: its own inbox. One outside projects: only what
    // is for everywhere, the old inbox and the calendar.
    // Its list is the launch thread's, word for word: no list names what
    // its thread is offered.
    let moving = client.created("thread.create", json!({ "title": "Office mail", "project": office, "harness": "a-harness" }));
    let moving_id = thread_id(&moving);
    client.done("thread.send", json!({ "thread": moving, "text": "Read the office mail" }));
    let (tools, _) = next_turn(&mut node).await;
    assert_eq!(tools.expect("a new thread is sent its tools").tools, launch_list, "the same list for both projects' threads");
    assert_eq!(offered(&mut node, &moving_id, "o1").await.0, sorted(&[&home, &calendar]));
    end_turn(&mut node, &mut client, &moving, 1).await;
    let loose = client.created("thread.create", json!({ "title": "Anything", "harness": "a-harness" }));
    client.done("thread.send", json!({ "thread": loose, "text": "Anything new?" }));
    let (_, _) = next_turn(&mut node).await;
    assert_eq!(offered(&mut node, &thread_id(&loose), "o1").await.0, sorted(&[&old, &calendar]));
    end_turn(&mut node, &mut client, &loose, 1).await;

    // The launch's inbox for everywhere now: the launch's thread's list is
    // not sent again (it did not change), and the old inbox is level with
    // it outside projects: both offered, and nobody asked which.
    client.done("reach.set", json!({ "target": { "kind": "connection", "connection": work }, "reach": {} }));
    client.done("thread.send", json!({ "thread": thread, "text": "And now?" }));
    let (tools, _) = next_turn(&mut node).await;
    assert!(tools.is_none(), "a reach changed changes no list: {tools:?}");
    let (ids, said) = offered(&mut node, &tid, "o2").await;
    assert_eq!(ids, sorted(&[&work, &old, &calendar]));
    assert!(!said.contains("asked"), "{said}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(asks_on(&mut client, &thread).is_empty(), "nobody is asked which");
    node.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_level_integrations_are_both_offered_and_the_members_choice_holds() {
    let scratch = Scratch::new("scope-ask");
    let mut hub = HubProcess::start(&scratch.dir, &[FULL_SURFACE]);
    let mut client = hub.client();
    client.harness("a-harness");
    tools_made(&mut client);
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let work = inbox(&mut client, "Work email", "email");
    let home = inbox(&mut client, "Home email", "email");

    // Both for everywhere: a thread outside projects is offered both, and
    // nobody is asked which it uses.
    let thread = client.created("thread.create", json!({ "title": "Mail", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Any mail?" }));
    let (tools, _) = next_turn(&mut node).await;
    lists_none(&tools.unwrap());
    let (ids, said) = offered(&mut node, &tid, "o1").await;
    assert_eq!(ids, sorted(&[&work, &home]));
    assert!(!said.contains("asked"), "{said}");
    end_turn(&mut node, &mut client, &thread, 1).await;

    // Another turn: the same list, so not sent again, and still nobody
    // asked.
    client.done("thread.send", json!({ "thread": thread, "text": "And now?" }));
    let (tools, _) = next_turn(&mut node).await;
    assert!(tools.is_none(), "the list did not change");
    end_turn(&mut node, &mut client, &thread, 3).await;
    assert!(asks_on(&mut client, &thread).is_empty(), "nobody is asked");
    let (row, _) = client.thread(&thread);
    assert!(row["integration_choices"].as_array().is_none_or(Vec::is_empty), "nothing kept until he chooses: {row}");

    // He says himself, unasked, that it uses the home inbox: from the next
    // turn it is the only one.
    client.done("thread.integration_choose", json!({ "thread": thread, "kind": "email", "integration": { "kind": "connection", "connection": home } }));
    client.done("thread.send", json!({ "thread": thread, "text": "Which one now?" }));
    let (tools, _) = next_turn(&mut node).await;
    assert!(tools.is_none(), "a choice changes no list: {tools:?}");
    node.send(&NodeFrame::Entry(mark_piece(&tid, 5, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 5)).await;
    assert_eq!(offered(&mut node, &tid, "o2").await.0, std::slice::from_ref(&home));
    let no = answer(&mut node, call("c1", &tid, "connection_test", json!({ "connection": work }))).await;
    assert!(no.error.as_deref().is_some_and(|why| why.contains("the member chose `Home email`") && why.ends_with(&format!("`Home email` ({home})."))), "{no:?}");
    node.send(&NodeFrame::Entry(mark_piece(&tid, 6, ended(TurnOutcome::Completed)))).await;
    client.at_rest(&thread, 4, QUICK);

    // The hub restarts: his answer holds and he is not asked again.
    node.close().await;
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    tools_made(&mut client);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    client.done("thread.send", json!({ "thread": thread, "text": "Once more" }));
    let (tools, _) = next_turn(&mut node).await;
    assert!(tools.is_none(), "the node has the list as it is: {tools:?}");
    node.send(&NodeFrame::Entry(mark_piece(&tid, 7, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 7)).await;
    let no = answer(&mut node, call("c2", &tid, "connection_test", json!({ "connection": work }))).await;
    assert!(no.error.as_deref().is_some_and(|why| why.contains("the member chose `Home email`")), "{no:?}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(asks_on(&mut client, &thread).is_empty(), "nobody asked, across a restart too");
    // His choice is the thread's, in the record; nothing in the hub's folder.
    let (row, _) = client.thread(&thread);
    assert_eq!(row["integration_choices"][0]["chosen"], json!({ "kind": "connection", "connection": home }), "{row}");
    assert_eq!(row["integration_choices"][0].get("ask"), None, "chosen with no ask: {row}");
    assert!(!hub.data.join("integration-asks.json").exists());
    node.close().await;
}

/// An older hub kept the asks it raised in its folder. Upgraded, it moves a
/// member's answer into the record as the thread's choice, once, and
/// removes the file.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_hubs_asks_are_moved_into_the_record_once() {
    let scratch = Scratch::new("scope-moved");
    // The thread gathers what it is told for longer than any test runs, so no
    // turn of its own takes up the answer before it is taken off its queue.
    let mut hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_GATHER_MS", "3600000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let work = inbox(&mut client, "Work email", "email");
    let home = inbox(&mut client, "Home email", "email");
    let thread = client.created("thread.create", json!({ "title": "Mail", "harness": "a-harness" }));
    // What the older hub had asked, and he answered: the home inbox.
    let raised = client.done(
        "ask.raise",
        json!({
            "thread": thread,
            "title": "Which should this thread use: Work email or Home email?",
            "parts": [{ "id": "which", "kind": "choice", "question": "Which?", "options": [
                { "id": work, "label": "Work email", "consequence": "The thread uses Work email." },
                { "id": home, "label": "Home email", "consequence": "The thread uses Home email." }
            ] }]
        }),
    );
    let ask = raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("{raised}")).to_owned();
    client.done("ask.answer", json!({ "ask": ask, "part": "which", "value": { "kind": "chosen", "options": [home] } }));
    // The answer told to the thread is taken off its queue: with a message
    // waiting, its turn due or still gathering, a hub makes its whole list of
    // tools before its socket is up, seconds on a machine under load, and
    // none of that is looked at here.
    let (row, _) = client.thread(&thread);
    let told: Vec<Value> = row["queued"].as_array().cloned().unwrap_or_default();
    assert_eq!(told.len(), 1, "{row}");
    client.done("thread.queued_cancel", json!({ "thread": thread, "message": told[0]["id"] }));
    hub.stop();
    let old = hub.data.join("integration-asks.json");
    let gone = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
    std::fs::write(&old, json!({ format!("{thread} 0123abcd"): ask, format!("{gone} 4567ef01"): "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV" }).to_string()).unwrap();
    hub.start_again();
    let mut client = hub.client();
    wait("the old asks, moved", QUICK, || (!old.exists()).then_some(()));
    let (row, _) = client.thread(&thread);
    let choices = row["integration_choices"].as_array().cloned().unwrap_or_default();
    assert_eq!(choices.len(), 1, "{row}");
    assert_eq!(choices[0]["kind"], "email");
    assert_eq!(choices[0]["chosen"], json!({ "kind": "connection", "connection": home }), "{row}");
    // The record's own ask, raised to move it, is not left open for him.
    let open: Vec<Value> = asks_on(&mut client, &thread).into_iter().filter(|ask| ask["state"] == "open").collect();
    assert!(open.is_empty(), "{open:?}");
}

/// A connection's kind is what it says it is, when it is made and when it
/// is updated, whoever does it: two of one kind compete for a thread, two
/// that only read the same do not. A thread names one in its own call.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_connection_is_of_the_kind_it_was_made_or_updated_with() {
    let scratch = Scratch::new("scope-kind");
    let hub = HubProcess::start(&scratch.dir, &[FULL_SURFACE]);
    let mut client = hub.client();
    client.harness("a-harness");
    tools_made(&mut client);
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    // Both read email; one is an email inbox, the other the team's chat.
    let work = inbox(&mut client, "Work email", "email");
    let team = client.created(
        "connection.make",
        json!({
            "name": "Team chat",
            "kind": "Chat",
            "reader": "blob:reader-1",
            "runs_on": { "on": "kind", "kind": "any" },
            "declares": { "reads": [{ "what": "email" }] }
        }),
    );
    let row = |client: &mut Client, id: &str| client.get("row", json!({ "kind": "connection", "id": id }))["row"].clone();
    assert_eq!(row(&mut client, &team)["kind"], "chat", "kept trimmed and in lower case");

    // Of two kinds, a thread is offered both and nobody is asked.
    let thread = client.created("thread.create", json!({ "title": "Inbox", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Anything new?" }));
    let (tools, _) = next_turn(&mut node).await;
    let tools = tools.expect("a new thread is sent its tools");
    lists_none(&tools);
    assert_eq!(offered(&mut node, &tid, "o1").await.0, sorted(&[&work, &team]));
    // Its tools to make and update a connection take a kind.
    for name in ["connection_make", "connection_update"] {
        let tool = tools.tools.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("{name} is offered"));
        assert!(tool.input["properties"]["kind"].is_object(), "{name}: {}", tool.input);
    }
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;

    // The thread makes one of a kind of its own, through its tool.
    let made = answer(
        &mut node,
        call(
            "c1",
            &tid,
            "connection_make",
            json!({ "name": "Meeting notes", "kind": " Notes ", "backend": { "type": "cli", "program": "notes" }, "runs_on": { "on": "kind", "kind": "any" }, "declares": { "reads": [{ "what": "notes" }] } }),
        ),
    )
    .await;
    assert_eq!(made.error, None, "{made:?}");
    let made: Value = serde_json::from_str(&made.content).unwrap_or_else(|err| panic!("{err}: {}", made.content));
    let notes = made["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("{made}")).to_owned();
    let kept = row(&mut client, &notes);
    assert_eq!((&kept["kind"], &kept["made_by"]), (&json!("notes"), &json!(thread)), "{kept}");
    node.send(&NodeFrame::Entry(mark_piece(&tid, 2, ended(TurnOutcome::Completed)))).await;
    client.at_rest(&thread, 1, QUICK);
    assert!(asks_on(&mut client, &thread).is_empty(), "no two of one kind");

    // The team's chat is updated to say it is an email inbox: now the two
    // compete, both are offered, and nobody is asked which.
    client.done("connection.update", json!({ "connection": team, "reader": "blob:reader-3", "kind": "email" }));
    assert_eq!(row(&mut client, &team)["kind"], "email");
    client.done("thread.send", json!({ "thread": thread, "text": "And now?" }));
    let (tools, _) = next_turn(&mut node).await;
    assert!(tools.is_none(), "a connection made or updated changes no list: {tools:?}");
    let (ids, said) = offered(&mut node, &tid, "o2").await;
    assert_eq!(ids, sorted(&[&work, &team, &notes]));
    assert!(!said.contains("asked"), "{said}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(asks_on(&mut client, &thread).is_empty(), "nobody is asked which");
    // The member may choose between the two; the thread's notes are of
    // another kind, never among them.
    let notes_too = client.cmd("thread.integration_choose", json!({ "thread": thread, "kind": "email", "integration": { "kind": "connection", "connection": notes } }));
    assert!(notes_too.is_err(), "{notes_too:?}");
    client.done("thread.integration_choose", json!({ "thread": thread, "kind": "email", "integration": { "kind": "connection", "connection": team } }));
    let (kept, _) = client.thread(&thread);
    let among: Vec<String> = kept["integration_choices"][0]["among"].as_array().unwrap().iter().map(|one| one["connection"].as_str().unwrap().to_owned()).collect();
    assert_eq!(among, sorted(&[&work, &team]), "{kept}");
    node.close().await;
}

/// A sealed compartment's connection is not there for a thread outside it:
/// not listed, and a call naming it is answered as one naming an id that is
/// not there, word for word but the id, never with its name. A project's
/// Hive registers its own (`connection_make`, whose new id is no list of
/// those there) and updates and tests only those offered to it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_compartments_connection_is_not_found_and_never_named() {
    let scratch = Scratch::new("scope-sealed");
    let hub = HubProcess::start(&scratch.dir, &[FULL_SURFACE]);
    let mut client = hub.client();
    client.harness("a-harness");
    tools_made(&mut client);
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;

    let launch = client.created("project.create", json!({ "name": "Spring launch" }));
    let vault = client.created("project.create", json!({ "name": "Client books" }));
    let compartment = client.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    client.done("project.set_compartment", json!({ "project": vault, "compartment": compartment }));
    let work = inbox(&mut client, "Work email", "email");
    scope_to(&mut client, &work, &[&launch]);
    let ledger = inbox(&mut client, "Private ledger", "ledger");
    scope_to(&mut client, &ledger, &[&vault]);

    // The launch's own thread, its Hive: its inbox, and no word of the
    // ledger anywhere in its tools.
    let thread = client.created("thread.create", json!({ "title": "Launch mail", "project": launch, "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Wire the tools" }));
    let (tools, _) = next_turn(&mut node).await;
    let tools = tools.expect("a new thread is sent its tools");
    lists_none(&tools);
    let listed = serde_json::to_string(&tools.tools).unwrap();
    assert!(!listed.contains(&ledger) && !listed.contains("Private ledger"), "the ledger is in the Hive's tools");
    for name in ["connection_make", "connection_update", "connection_test"] {
        assert!(tools.tools.iter().any(|tool| tool.name == name), "the Hive is offered {name}");
    }
    // Signing a connection in and removing one are the Hive's too since
    // TP-4 (`hive_full_lazy`), each asked of the member by the record.
    for name in ["connection_sign_in", "connection_remove"] {
        assert!(tools.tools.iter().any(|tool| tool.name == name), "the Hive is not offered {name}");
    }
    let make = tools.tools.iter().find(|tool| tool.name == "connection_make").unwrap();
    // A new connection's id is the record's to mint (#7648 m7): never
    // offered, so no tool lists or names one, and its type is said nowhere.
    assert!(make.input["properties"].get("id").is_none(), "a new connection's chosen id is never offered: {}", make.input);
    assert!(!pill_hub::tools::makes_integration(&make.input), "connection_make shows the id it makes: {}", make.input);
    assert!(!make.input.to_string().contains("^con_"), "a connection's id is said nowhere in connection_make: {}", make.input);
    let update = tools.tools.iter().find(|tool| tool.name == "connection_update").unwrap();
    assert_eq!(connection_schema(&update.input).map(|schema| schema["description"].clone()), Some(json!(pill_hub::tools::CONNECTION_ID_SAYS)));
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;
    assert_eq!(offered(&mut node, &tid, "o1").await.0, sorted(&[&work]));

    // Naming the ledger reads as naming an id that is not there, byte for
    // byte but the id, what it is offered after both; never its name.
    let missing = MISSING;
    for (n, tool) in ["connection_test", "connection_update"].into_iter().enumerate() {
        let sealed = answer(&mut node, call(&format!("s{n}"), &tid, tool, json!({ "connection": ledger }))).await.error.expect("refused");
        let gone = answer(&mut node, call(&format!("m{n}"), &tid, tool, json!({ "connection": missing }))).await.error.expect("refused");
        assert!(!sealed.contains("Private ledger") && !sealed.contains("not offered") && !sealed.contains("sealed"), "{sealed}");
        assert_eq!(sealed.replace(&ledger, "ID"), gone.replace(missing, "ID"), "{tool}");
        assert!(sealed.ends_with(&format!("\nThe connections offered to this thread: `Work email` ({work}).")), "{sealed}");
    }
    // A read that names a connection is held alike.
    let preflight = |id: &str| json!({ "action": "remove", "target": { "kind": "connection", "connection": id } });
    let sealed = answer(&mut node, call("p1", &tid, "lifecycle_preflight", preflight(&ledger))).await.error.expect("refused");
    let gone = answer(&mut node, call("p2", &tid, "lifecycle_preflight", preflight(missing))).await.error.expect("refused");
    assert_eq!(sealed.replace(&ledger, "ID"), gone.replace(missing, "ID"));
    assert!(sealed.ends_with(&format!("`Work email` ({work}).")) && !sealed.contains("Private ledger"), "{sealed}");

    // The Hive registers a CLI already on a node for its project, at once,
    // and tests it; on the member's own word this turn took, one with a
    // health probe of its own is made at once too (direct-instruction
    // authority).
    let probed = answer(
        &mut node,
        call(
            "c0",
            &tid,
            "connection_make",
            json!({ "name": "Probed tracker", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "tracker-cli", "health_cmd": ["tracker-cli", "whoami"] } }),
        ),
    )
    .await;
    assert_eq!(probed.error, None, "{probed:?}");
    let probed: Value = serde_json::from_str(&probed.content).unwrap();
    assert_eq!(probed["output"]["kind"], "created", "{probed}");
    let made = answer(
        &mut node,
        call(
            "c1",
            &tid,
            "connection_make",
            json!({ "name": "Tracker", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "tracker-cli" }, "summary": "The team's tickets." }),
        ),
    )
    .await;
    assert_eq!(made.error, None, "{made:?}");
    let made: Value = serde_json::from_str(&made.content).unwrap();
    let tracker = made["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("{made}")).to_owned();
    let row = client.get("row", json!({ "kind": "connection", "id": tracker }))["row"].clone();
    assert_eq!(row["reach"]["projects"], json!({ "kind": "only", "projects": [launch] }), "{row}");
    let tested = answer(&mut node, call("c2", &tid, "connection_test", json!({ "connection": tracker }))).await;
    assert_eq!(tested.error, None, "{tested:?}");
    node.send(&NodeFrame::Entry(mark_piece(&tid, 2, ended(TurnOutcome::Completed)))).await;
    client.at_rest(&thread, 1, QUICK);
    node.close().await;
}

/// The ask it raised, from a command's output.
fn raised(applied: &pill_proto::Applied) -> AskId {
    match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("no ask was raised: {other:?}"),
    }
}

/// A one-part ask of which inbox, as anyone may raise it.
fn which_raise(thread: &ThreadId, part: &str, work: &str, home: &str) -> AskRaise {
    serde_json::from_value(json!({
        "thread": thread,
        "title": "Which inbox?",
        "parts": [{ "id": part, "kind": "choice", "question": "Which?", "options": [
            { "id": work, "label": "Work email", "consequence": "The thread uses Work email." },
            { "id": home, "label": "Home email", "consequence": "The thread uses Home email." }
        ] }],
        "context": "A test fixture asks which inbox a thread uses."
    }))
    .unwrap()
}

/// What an earlier hub asked by itself, on a thread, of which of two level
/// inboxes it uses: the ask, as the record keeps it on the thread.
async fn hub_asked(hub: &Hub, thread: &ThreadId, among: &[&str]) -> AskId {
    let among: Vec<Integration> = among.iter().map(|id| Integration::Connection { connection: id.parse().unwrap() }).collect();
    let ask = Command::HubIntegrationAsk(IntegrationAsk { thread: thread.clone(), kind: "email".into(), among });
    hub.record.hub(format!("integration-ask:{thread}"), ask).await.unwrap();
    let id = thread.clone();
    let row = hub.record.read(move |store| store.find::<pill_proto::Thread>(id.as_str())).await.unwrap().unwrap();
    row.integration_choices[0].ask.clone().expect("the hub's ask")
}

async fn ask_row(hub: &Hub, ask: &AskId) -> Ask {
    let id = ask.clone();
    hub.record.read(move |store| store.find::<Ask>(id.as_str())).await.unwrap().unwrap()
}

/// The asks a hub raised by itself about which integration a thread uses,
/// still open, are withdrawn when the hub starts, and again at every start:
/// one withdrawn already is left as it is. Not a thread's own ask, nor a
/// member's, nor one answered is touched, nor another of the hub's own
/// as one about integrations, and the member may still choose, unasked.
/// Each start is waited out ([`Hub::settle`]) before anything is looked
/// at: what it puts right runs on tasks of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hubs_own_integration_asks_are_withdrawn_at_start_and_nothing_else() {
    let scratch = Scratch::new("scope-retire");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let mut config = Config::at(&data);
    config.harness = Some("a-harness".into());
    let clock = Arc::new(SystemClock);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config.clone(), clock).await.unwrap();
    hub.settle().await;
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    client.harness("a-harness");
    let work = inbox(&mut client, "Work email", "email");
    let home = inbox(&mut client, "Home email", "email");
    let thread = |client: &mut Client, title: &str| thread_id(&client.created("thread.create", json!({ "title": title, "harness": "a-harness" })));
    let (mail, press, done, own, members, other) =
        (thread(&mut client, "Mail"), thread(&mut client, "Press"), thread(&mut client, "Done"), thread(&mut client, "Own"), thread(&mut client, "Members"), thread(&mut client, "Other"));

    // What an earlier hub asked by itself, on three threads; on one the
    // member answered.
    let spam = hub_asked(&hub, &mail, &[&work, &home]).await;
    let more = hub_asked(&hub, &press, &[&work, &home]).await;
    let answered = hub_asked(&hub, &done, &[&work, &home]).await;
    client.done("ask.answer", json!({ "ask": answered, "part": "which", "value": { "kind": "chosen", "options": [home] } }));
    // The same question asked by a thread itself, and by the member; and
    // another ask of the hub's own.
    let by_thread = hub.record.apply(Envelope::new("own-which", Actor::Thread { thread: own.clone() }, Command::AskRaise(which_raise(&own, "which", &work, &home)))).await.unwrap();
    let by_thread = raised(&by_thread);
    let by_member = hub.record.apply(Envelope::new("members-which", Actor::Member { member: owner.clone() }, Command::AskRaise(which_raise(&members, "which", &work, &home)))).await.unwrap();
    let by_member = raised(&by_member);
    let hubs_other = raised(&hub.record.hub("hubs-other", Command::AskRaise(which_raise(&other, "q1", &work, &home))).await.unwrap());
    for ask in [&spam, &more, &by_thread, &by_member, &hubs_other] {
        assert_eq!(ask_row(&hub, ask).await.state, AskState::Open, "{ask}");
    }

    // The hub's own, open, go; at once again, nothing more.
    hub.tools.withdraw_integration_asks().await;
    for ask in [&spam, &more] {
        let row = ask_row(&hub, ask).await;
        assert_eq!(row.state, AskState::Withdrawn, "{ask}");
        assert_eq!(row.withdrawn.as_ref().map(|w| w.note.as_str()), Some("automatic per-thread integration asks retired"), "{row:?}");
    }
    assert_eq!(hub.tools.withdraw_integration_asks().await, 0, "withdrawn once");
    assert_eq!(ask_row(&hub, &answered).await.state, AskState::Answered);
    for ask in [&by_thread, &by_member, &hubs_other] {
        assert_eq!(ask_row(&hub, ask).await.state, AskState::Open, "{ask} is not the hub's to withdraw");
    }
    // The member's answer still holds; on a thread whose ask went, he may
    // still choose, unasked.
    let (row, _) = client.thread(&done.to_string());
    assert_eq!(row["integration_choices"][0]["chosen"], json!({ "kind": "connection", "connection": home }), "{row}");
    client.done("thread.integration_choose", json!({ "thread": mail, "kind": "email", "integration": { "kind": "connection", "connection": work } }));
    let (row, _) = client.thread(&mail.to_string());
    assert_eq!(row["integration_choices"][0]["chosen"], json!({ "kind": "connection", "connection": work }), "{row}");

    // One asked since, and the hub started again: withdrawn at its start,
    // as retired.
    let since = thread(&mut client, "Since");
    let since_ask = hub_asked(&hub, &since, &[&work, &home]).await;
    drop(client);
    hub.stop().await;
    let hub = Hub::start(config.clone(), Arc::new(SystemClock)).await.unwrap();
    hub.settle().await;
    let row = ask_row(&hub, &since_ask).await;
    assert_eq!(row.state, AskState::Withdrawn, "the ask raised since was not withdrawn at start");
    assert_eq!(row.withdrawn.as_ref().map(|w| w.note.as_str()), Some("automatic per-thread integration asks retired"), "{row:?}");
    for ask in [&by_thread, &by_member] {
        assert_eq!(ask_row(&hub, ask).await.state, AskState::Open, "{ask} is not the hub's to withdraw, at a start either");
    }
    // The hub's other ask, raised on a thread, is to the record what that
    // thread's harness asked: with no turn running and no harness waiting
    // on it, a start withdraws it as such, never as an ask about integrations.
    let row = ask_row(&hub, &hubs_other).await;
    assert_eq!(row.from, AskFrom::Harness, "{row:?}");
    assert_eq!(row.state, AskState::Withdrawn, "{row:?}");
    assert_eq!(row.withdrawn.as_ref().map(|w| w.note.as_str()), Some("its turn ended before it was answered"), "{row:?}");
    hub.stop().await;
}
