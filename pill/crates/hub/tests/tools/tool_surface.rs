//! MCP Surface Phase 2: the tiered tool surface. A thread is listed its
//! tier's core tools and `tool_find` and `tool_run`; any tool it is allowed
//! is still called by its own name; `tool_run` runs one exactly as that
//! call would, refusing what it never runs; a refusal names only tools the
//! thread may call; and a `tool_run` of a read is stopped like the read.
//!
//! Run with `cargo test -p pill-hub --test tools tool_surface::`.

use crate::common;

use std::time::Duration;

use common::*;
use pill_hub::tools::{allowed, call_line, listed, offered, AssistantCaller, FIND_MOST, HOME_BOARD_TOOLS, OWNER_ONLY_TOOLS, READS_ONLY_CHANGE_REFUSED, READS_ONLY_HELD, READS_ONLY_REFUSED, TOOL_FIND, TOOL_RUN};
use pill_hub::{Config, Hub, ManualClock, ToolSurface, ToolSurfaces};
use pill_proto::wire::{HubFrame, NodeFrame, ToolCallFrame, ToolSpec};
use pill_proto::{NodeId, ThreadId};
use serde_json::{json, Value};

const WORKER: AssistantCaller = AssistantCaller::Worker { drafts_outward: false };

struct World {
    _scratch: Scratch,
    hub: Hub,
    member: Client,
    node: StandIn,
    project: String,
    owner: pill_proto::MemberId,
}

/// A hub, its owner, a project and a node of an older pill.dev, which
/// says none of today's features (`tool_run_shapes` among them).
async fn start(name: &str, surfaces: ToolSurfaces) -> World {
    start_saying(name, surfaces, &["harness_ask_bare"]).await
}

/// [`start`] with a node that says `features`.
async fn start_saying(name: &str, surfaces: ToolSurfaces, features: &[&str]) -> World {
    start_offering(name, surfaces, features, None).await
}

/// [`start_saying`] with the parts of the app the hub is told by name to
/// offer (`PILL_HUB_FEATURES`).
async fn start_offering(name: &str, surfaces: ToolSurfaces, features: &[&str], offered: Option<&str>) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.tool_surface = surfaces;
    config.features_override = offered.map(Into::into);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let node_id = NodeId::parse("nod_01JD0000000000000000000051").unwrap();
    let key = "the-key-of-the-tiered-node";
    member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    let (project, _) = member.project_with("Work", json!({ "harness": "a-harness" }));
    let carries = pill_proto::wire::Carries { harnesses: vec![pill_proto::wire::HarnessState { name: "a-harness".into(), installed: true, version: None }], ..Default::default() };
    let node = match StandIn::hello_carrying(&format!("ws://{}", hub.node_address()), node_id.as_str(), key, None, false, features, None, carries).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    World { _scratch: scratch, hub, member, node, project, owner }
}

/// The project's workhorse role, running on the test's harness.
fn workhorse(member: &mut Client, project: &str) -> String {
    let roles = member.get("rows", json!({ "kind": "role" }));
    let role = roles
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["row"]["scope"]["project"] == project && row["row"]["project_role"] == "workhorse"))
        .and_then(|row| row["row"]["id"].as_str())
        .expect("the project's workhorse role")
        .to_owned();
    member.done("role.update", json!({ "role": role, "harness": "a-harness" }));
    role
}

/// A thread in the project's workhorse role, made as the hub makes a
/// role's thread (a member names no role).
async fn worker_thread(w: &mut World, title: &str) -> String {
    let role = workhorse(&mut w.member, &w.project);
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": title, "project": w.project, "role": role })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    let applied = w.hub.record.apply(pill_proto::Envelope::new(format!("make-{title}"), pill_proto::Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.expect("the thread is made");
    match applied.output {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    }
}

/// Starts `thread` with a message and gives back the list its node was
/// sent, once its turn is under way.
async fn opened(w: &mut World, thread: &str) -> Vec<ToolSpec> {
    let id = thread_id(thread);
    w.member.done("thread.send", json!({ "thread": thread, "text": "Begin" }));
    let mut tools: Option<Vec<ToolSpec>> = None;
    let turn = w
        .node
        .until("the thread's turn", |frame| match frame {
            HubFrame::CreateThread(create) if create.thread == id => None,
            HubFrame::Tools(order) if order.thread == id => {
                tools = Some(order.tools.clone());
                None
            }
            HubFrame::StartTurn(turn) if turn.thread == id => Some(turn.id.clone()),
            _ => None,
        })
        .await;
    w.node.applied(&turn).await;
    tools.unwrap_or_else(|| panic!("no list was sent for {thread}"))
}

async fn call(w: &mut World, call: &str, thread: &ThreadId, tool: &str, arguments: Value) -> Result<Value, String> {
    w.node.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.into(), thread: thread.clone(), tool: tool.into(), arguments, at: now_ms() })).await;
    let result = w
        .node
        .until("the tool's result", |frame| match frame {
            HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
            _ => None,
        })
        .await;
    match result.error {
        Some(why) => Err(why),
        None => Ok(serde_json::from_str(&result.content).unwrap_or_else(|_| json!(result.content))),
    }
}

/// The names a refusal offers as the nearest, in backticks after it.
fn nearest_in(said: &str) -> Vec<String> {
    let Some((_, after)) = said.split_once("nearest of yours:") else { return Vec::new() };
    after.lines().next().unwrap_or_default().split('`').skip(1).step_by(2).map(str::to_owned).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tiered_worker_finds_runs_and_calls_its_other_tools_as_a_direct_call_would() {
    let mut w = start("tool-surface-worker", ToolSurfaces::all(ToolSurface::Tiered)).await;
    let thread = worker_thread(&mut w, "Focused work").await;
    let tid = thread_id(&thread);
    let list = opened(&mut w, &thread).await;
    let names: Vec<&str> = list.iter().map(|tool| tool.name.as_str()).collect();

    // Listed: the two first, then its core by name, never more than allowed.
    assert_eq!(&names[..2], &[TOOL_FIND, TOOL_RUN], "{names:?}");
    assert!(names.contains(&"item_claim") && names.contains(&"ask_raise") && names.contains(&"job_start"), "{names:?}");
    assert!(!names.contains(&"wiki_history") && !names.contains(&"wiki_index"), "{names:?}");
    for name in &names[2..] {
        assert!(allowed(name, &WORKER) && listed(name, &WORKER), "{name}");
    }
    assert!(list[0].description.contains("\nwiki ("), "{}", list[0].description);

    // `tool_find` finds the unlisted tools it may call: the best with its
    // schema, each other as full as the room left holds, or how to see it
    // whole (`more`).
    let found = call(&mut w, "find-1", &tid, TOOL_FIND, json!({ "query": "wiki index of pages" })).await.unwrap();
    let matches = found["matches"].as_array().unwrap();
    assert!(matches.len() <= FIND_MOST && matches.iter().any(|one| one["name"] == "wiki_index"), "{found}");
    assert!(matches[0]["input_schema"].is_object(), "{found}");
    for one in matches {
        let name = one["name"].as_str().unwrap();
        assert!(allowed(name, &WORKER) && !listed(name, &WORKER), "{name}");
        assert!(one["input_schema"].is_object() || one["more"] == json!(format!("{TOOL_FIND} {name}")), "{one}");
    }
    let asked = call(&mut w, "find-2", &tid, TOOL_FIND, json!({ "query": "create a thread approve a contact pair a node" })).await.unwrap();
    for one in asked["matches"].as_array().unwrap() {
        assert!(allowed(one["name"].as_str().unwrap(), &WORKER), "{asked}");
    }

    // An unlisted tool it may call, by its own name and through `tool_run`:
    // the same answer.
    let direct = call(&mut w, "direct-1", &tid, "wiki_index", json!({})).await.expect("an unlisted tool called by its name");
    let through = call(&mut w, "run-1", &tid, TOOL_RUN, json!({ "name": "wiki_index", "args": {} })).await.expect("the same through tool_run");
    let without_rev = |mut answer: Value| {
        answer.as_object_mut().map(|answer| answer.remove("rev"));
        answer
    };
    assert_eq!(without_rev(direct), without_rev(through), "the same, but for the record's revision as it moves");

    // A command through `tool_run` is recorded as that command, under the
    // call's id: never as `tool_run`.
    let project = w.project.clone();
    let filed = call(&mut w, "run-2", &tid, TOOL_RUN, json!({ "name": "item_file", "args": { "project": project, "title": "Found on the way" } })).await.unwrap();
    assert_eq!(filed["output"]["kind"], "filed", "{filed}");
    assert!(filed.get("claimed").is_none() && filed.get("claim").is_none(), "it asked for no claim: {filed}");
    let item = filed["output"]["item"].as_str().unwrap().to_owned();
    // Filed and claimed in one step: the answer says so, either way it is
    // called, so it is never claimed again to be sure.
    for (id, tool, args) in [
        ("file-claim-1", "item_file", json!({ "title": "Mine at once", "claim": {} })),
        ("file-claim-2", TOOL_RUN, json!({ "name": "item_file", "args": { "title": "Mine too", "claim": { "lease": 600_000 } } })),
    ] {
        let mine = call(&mut w, id, &tid, tool, args).await.unwrap();
        assert_eq!((&mine["output"]["how"], &mine["claimed"], &mine["claim"]["thread"]), (&json!("new"), &json!(true), &json!(thread)), "{mine}");
        assert!(mine["claim"]["epoch"].as_u64().is_some_and(|epoch| epoch > 0) && mine["claim"]["lease_until"].as_i64().is_some_and(|until| until > 0), "{mine}");
        // Its blind retry, under another call's id, is the item kept: no
        // event says it is claimed, the answer still does.
        let args = if tool == TOOL_RUN { json!({ "name": "item_file", "args": { "title": "Mine too", "claim": { "lease": 600_000 } } }) } else { json!({ "title": "Mine at once", "claim": {} }) };
        let again = call(&mut w, &format!("{id}-again"), &tid, tool, args).await.unwrap();
        assert_eq!((&again["output"]["item"], &again["claimed"], &again["claim"]), (&mine["output"]["item"], &json!(true), &mine["claim"]), "{again}");
    }
    // One that joins open work on the same thing claims nothing, and says so.
    let about = |claim: Value| json!({ "title": "Print the press kit", "things": [{ "key": "press-kit" }], "claim": claim });
    let kept = call(&mut w, "file-about", &tid, "item_file", about(Value::Null)).await.unwrap();
    let joined = call(&mut w, "file-joins", &tid, "item_file", about(json!({}))).await.unwrap();
    assert_eq!((&joined["output"]["how"], &joined["output"]["item"], &joined["claimed"]), (&json!("merged"), &kept["output"]["item"], &json!(false)), "{joined}");
    assert!(joined.get("claim").is_none() && kept.get("claimed").is_none(), "{joined} {kept}");
    let events = w.member.events();
    let cause = format!("tool:{tid}:run-2");
    let made: Vec<&Value> = events.iter().filter(|event| event["cause"]["id"] == cause.as_str()).collect();
    assert!(made.iter().any(|event| event["row"]["id"] == item.as_str()), "the item's events come of the call's command: {made:?}");
    for event in &made {
        assert_eq!(event["actor"], json!({ "kind": "thread", "thread": thread }), "{event}");
    }
    assert!(!events.iter().any(|event| event.to_string().contains("tool_run")), "nothing is recorded as tool_run");

    // Never through `tool_run`: a flat-only tool, the node's own.
    for (n, name) in ["ask_raise", "job_start", "wait_on_background"].into_iter().enumerate() {
        let why = call(&mut w, &format!("never-{n}"), &tid, TOOL_RUN, json!({ "name": name, "args": {} })).await.unwrap_err();
        assert!(why.contains("never run through `tool_run`"), "{name}: {why}");
    }
    // Hill-Climb Wave 5A: `tool_find` through `tool_run` (or by a harness's
    // name for it) is a `tool_find`; `tool_run` of `tool_run` runs the tool
    // it names; one with nothing to run is told the call's shape.
    let via_run = call(&mut w, "find-via-run", &tid, TOOL_RUN, json!({ "name": TOOL_FIND, "args": { "query": "wiki index of pages" } })).await.unwrap();
    assert!(via_run["matches"].as_array().unwrap().iter().any(|one| one["name"] == "wiki_index"), "{via_run}");
    let by_alias = call(&mut w, "find-alias", &tid, TOOL_RUN, json!({ "name": "pill_search_tools", "arguments": { "query": "wiki_index" } })).await.unwrap();
    assert_eq!(by_alias["matches"].as_array().unwrap().len(), 1, "an exact name, that tool alone: {by_alias}");
    let nested = call(&mut w, "run-nested", &tid, TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "mcp__pill__wiki_index", "args": {} } })).await.expect("tool_run of tool_run runs the tool");
    assert!(nested.get("pages").is_some(), "{nested}");
    let empty = call(&mut w, "run-empty", &tid, TOOL_RUN, json!({ "name": TOOL_RUN, "args": {} })).await.unwrap_err();
    assert!(empty.contains("needs `name`") && !empty.contains("nearest"), "{empty}");
    let written = call(&mut w, "run-written", &tid, TOOL_RUN, json!({ "name": "wiki_index\", \"args\": {}}" })).await.expect("a call written into the name runs");
    assert!(written.get("pages").is_some(), "{written}");
    // For a node that does not read every shape the hub does (one from
    // before Hill-Climb Wave 5A-Node, as this one is): `tool_run` of
    // `tool_run` runs reads alone, never a command, which is told the
    // canonical shape and never done; and a call that waits long runs only
    // in the canonical shape.
    let nested_post = call(&mut w, "run-nested-post", &tid, TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "board_post", "args": { "channel": "chores/", "body": "twice?" } } })).await.unwrap_err();
    assert!(nested_post.contains("{\"name\": \"board_post\", \"args\": {...}}"), "{nested_post}");
    let cause = format!("tool:{tid}:run-nested-post");
    assert!(!w.member.events().iter().any(|event| event["cause"]["id"] == cause.as_str()), "a refused nested command does nothing");
    let long = call(&mut w, "run-long-shape", &tid, TOOL_RUN, json!({ "name": "board_read", "arguments": { "channel": "chores/", "wait": 30 } })).await.unwrap_err();
    assert!(long.contains("{\"name\": \"board_read\", \"args\": {...}}") && long.contains("may wait long"), "{long}");

    // A tool it may not call fails alike both ways, naming only its own.
    for (n, name) in ["outcome_propose", "assistant_contact_approve", "node_pair"].into_iter().enumerate() {
        let direct = call(&mut w, &format!("no-direct-{n}"), &tid, name, json!({})).await.unwrap_err();
        let through = call(&mut w, &format!("no-run-{n}"), &tid, TOOL_RUN, json!({ "name": name })).await.unwrap_err();
        assert_eq!(direct, through, "{name}");
        // Its Hive's, so it is told (Hill-Climb 24C); the owner's, never
        // more than that it is none of its tools.
        if allowed(name, &AssistantCaller::Hive) {
            assert_eq!(direct, format!("`{name}` is a Hive-only tool: finish your task and say in your report if the Hive should run it"));
        } else {
            assert!(direct.starts_with(&format!("`{name}` is not one of this thread's tools")) && !direct.contains("Hive-only"), "{direct}");
        }
        for near in nearest_in(&direct) {
            assert!(allowed(&near, &WORKER), "{name}: {near} is offered as nearest");
        }
        // Named where no tool is read from, or with a call half written into
        // `name`: told the call's shape, never that the hub has such a tool.
        for (shape, arguments) in [("case", json!({ "Name": name, "args": {} })), ("written", json!({ "name": format!("{name}\"") }))] {
            let hint = call(&mut w, &format!("no-hint-{shape}-{n}"), &tid, TOOL_RUN, arguments).await.unwrap_err();
            assert!(hint.contains("{\"name\": \"<tool>\", \"args\": {...}}") && !hint.contains(name), "{name} by {shape}: {hint}");
        }
        // Named by `tool`, a command for this older node: to name it by
        // `name`, as one there is no such tool for is told too.
        for named in [name, "no_such_tool"] {
            let held = call(&mut w, &format!("no-key-{named}-{n}"), &tid, TOOL_RUN, json!({ "tool": named })).await.unwrap_err();
            assert_eq!(held, format!("`tool_run` runs `{named}` only named by `name` (not `tool`) on this thread's machine (update Pill on that machine to run either): {{\"name\": \"{named}\", \"args\": {{...}}}}"));
        }
    }
    let typo = call(&mut w, "typo", &tid, TOOL_RUN, json!({ "name": "wiki_indx" })).await.unwrap_err();
    assert_eq!(nearest_in(&typo).first().map(String::as_str), Some("wiki_index"), "{typo}");

    // Wrong arguments to an unlisted tool: the error, and its schema.
    let wrong = call(&mut w, "wrong-1", &tid, TOOL_RUN, json!({ "name": "wiki_history", "args": { "limit": 3 } })).await.unwrap_err();
    assert!(wrong.contains("slug") && wrong.contains("The input schema of `wiki_history`: {"), "{wrong}");
    let wrong = call(&mut w, "wrong-2", &tid, "wiki_history", json!({ "limit": 3 })).await.unwrap_err();
    assert!(wrong.contains("The input schema of `wiki_history`: {"), "a direct call of an unlisted tool too: {wrong}");

    // PB-4B: arguments wrong in shape are told the tool's call line, as the
    // thread holds it, on a line of their own.
    // (c) An unlisted read through `tool_run`: the line, then its whole
    // schema last.
    let wrong = call(&mut w, "shape-read", &tid, TOOL_RUN, json!({ "name": "wiki_history", "args": { "limit": 3 } })).await.unwrap_err();
    let (said, schema) = wrong.rsplit_once("\nThe input schema of `wiki_history`: ").unwrap_or_else(|| panic!("{wrong}"));
    assert!(said.contains("\nExpected: wiki_history(") && said.contains("slug"), "{wrong}");
    assert!(serde_json::from_str::<Value>(schema).is_ok_and(|schema| schema["properties"].get("slug").is_some()), "the schema last: {wrong}");
    // (a) A listed command missing a field: its line, and no schema (it is
    // in the thread's list whole); an unlisted one called directly: both.
    assert!(listed("item_claim", &WORKER) && !listed("item_file", &WORKER));
    let missing = call(&mut w, "shape-listed", &tid, "item_claim", json!({})).await.unwrap_err();
    assert!(missing.contains("\nExpected: item_claim(") && !missing.contains("The input schema of"), "{missing}");
    let missing = call(&mut w, "shape-unlisted", &tid, "item_file", json!({})).await.unwrap_err();
    let (said, schema) = missing.rsplit_once("\nThe input schema of `item_file`: ").unwrap_or_else(|| panic!("{missing}"));
    assert!(said.contains("\nExpected: item_file(") && serde_json::from_str::<Value>(schema).is_ok(), "{missing}");
    // Hill-Climb Wave 16B: a field missing beside a key the tool does not
    // have names both, and nothing is done: a board message's number sent as
    // `message`, and a peer's question sent as `question`.
    let peer = worker_thread(&mut w, "The peer").await;
    for (at, tool, arguments, wants, sent) in [
        ("label-message", "board_label", json!({ "message": 1, "set": { "status": "ready" } }), "seq", "message"),
        ("ask-question", "thread_ask_peer", json!({ "thread": peer, "question": "Which port is it on?" }), "text", "question"),
    ] {
        let refused = call(&mut w, at, &tid, tool, arguments).await.unwrap_err();
        assert!(refused.lines().next().is_some_and(|first| first.ends_with(&format!("missing field `{wants}`"))), "{refused}");
        assert!(refused.contains(&format!("\nNot in its schema: `{sent}`\nExpected: {tool}(")), "{refused}");
        assert!(!refused.contains("Which port"), "{refused}");
        let cause = format!("tool:{tid}:{at}");
        assert!(!w.member.events().iter().any(|event| event["cause"]["id"] == cause.as_str()), "{tool}: a call refused does nothing");
    }
    // A part with no `kind`: the kinds there are.
    let refused = call(&mut w, "part-kind", &tid, "ask_raise", json!({ "title": "Which port?", "parts": [{ "question": "Which?" }] })).await.unwrap_err();
    let kinds = refused.lines().find(|line| line.starts_with("`kind` is one of: ")).unwrap_or_else(|| panic!("{refused}"));
    assert!(kinds.contains("`choice`") && kinds.contains("`text`"), "{refused}");
    // A part with its own, and none on what it changes: said of the part, so
    // the part's kinds are not told as the missing one's.
    let nested = json!({ "title": "Change a rule?", "parts": [{ "kind": "change", "of": { "rule": "rul_01JD0000000000000000000001" }, "before": "a", "after": "b" }] });
    let refused = call(&mut w, "nested-kind", &tid, "ask_raise", nested).await.unwrap_err();
    assert!(refused.lines().next().is_some_and(|first| first.ends_with("parts[0]: missing field `kind`")), "{refused}");
    assert!(!refused.contains("is one of") && refused.contains("\nExpected: ask_raise("), "{refused}");
    // (b) Read whole and refused for what it asked (an id a thread may not
    // choose): no line. `job_start`'s id alone is let go of, said so, and
    // the job run (Hill-Climb Wave 5C).
    let chosen = call(&mut w, "chosen-id", &tid, "item_file", json!({ "id": "itm_01JD0000000000000000000001", "title": "Mine" })).await.unwrap_err();
    assert!(chosen.contains(pill_record::CHOSEN_ID_REFUSED) && !chosen.contains("Expected:"), "{chosen}");
    let let_go = call(&mut w, "chosen-job-id", &tid, "job_start", json!({ "id": "job_01JD0000000000000000000001", "thread": tid, "command": "true" })).await.expect("a job's chosen id is let go of");
    assert_eq!(let_go["id_ignored"], true, "{let_go}");
    assert_ne!(let_go["op"], "job_01JD0000000000000000000001", "{let_go}");
    // (d) A deliverable tool's refusal, said as JSON, still reads as JSON
    // before the schema line.
    let typed = call(&mut w, "shape-json", &tid, TOOL_RUN, json!({ "name": "deliverable_inspect", "args": { "deliverable": 5 } })).await.unwrap_err();
    let refusal = typed.split("\nThe input schema of").next().unwrap_or_default();
    let refusal: Value = serde_json::from_str(refusal).unwrap_or_else(|why| panic!("{why}: {typed}"));
    assert!(refusal["code"] == json!("invalid_arguments") && !typed.contains("Expected:"), "{typed}");
    let bad = call(&mut w, "bad-1", &tid, TOOL_RUN, json!({ "args": {} })).await.unwrap_err();
    assert!(bad.contains("needs `name`"), "{bad}");
    // A command named by `tool`, which this older node reads as no call of
    // it: told that tool's call, and nothing is written.
    let bad = call(&mut w, "bad-tool-key", &tid, TOOL_RUN, json!({ "tool": "wiki_write", "input_file": "page.json", "args": { "slug": "never-written", "body": "b" } })).await.unwrap_err();
    assert!(bad.contains("(not `tool`)") && bad.contains("{\"name\": \"wiki_write\", \"args\": {...}}"), "{bad}");
    let unwritten = call(&mut w, "bad-tool-key-read", &tid, "wiki_read", json!({ "slug": "never-written" })).await.unwrap_err();
    assert!(unwritten.contains("never-written"), "{unwritten}");
    let cause = format!("tool:{tid}:bad-tool-key");
    assert!(!w.member.events().iter().any(|event| event["cause"]["id"] == cause.as_str()), "a call held back does nothing");

    w.node.close().await;
    w.hub.stop().await;
}

/// Hill-Climb Wave 5A-Node: a node that says `tool_run_shapes` reads every
/// `tool_run` shape as the hub does, so the hub runs each for it, a command
/// through `tool_run` of `tool_run` and a long poll sent with `arguments`
/// included, as the direct call would be run; back on an older Pill that no
/// longer says it, the same machine is held to the canonical shape again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_reading_every_shape_is_run_every_shape() {
    let features = ["harness_ask_bare", pill_proto::wire::TOOL_RUN_SHAPES_FEATURE, pill_proto::wire::TOOL_RUN_TEXT_ARGS_FEATURE, pill_proto::wire::TOOL_RUN_INPUT_ARGS_FEATURE, pill_proto::wire::TOOL_RUN_TOOL_KEY_FEATURE];
    let mut w = start_saying("tool-surface-shapes", ToolSurfaces::all(ToolSurface::Tiered), &features).await;
    let thread = worker_thread(&mut w, "Every shape").await;
    let tid = thread_id(&thread);
    opened(&mut w, &thread).await;

    let nested_post = call(&mut w, "shape-nested-post", &tid, TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "board_post", "args": { "channel": "chores/todo", "body": "once" } } })).await.expect("a nested command runs");
    assert!(nested_post.is_object(), "{nested_post}");
    let cause = format!("tool:{tid}:shape-nested-post");
    assert!(w.member.events().iter().any(|event| event["cause"]["id"] == cause.as_str()), "recorded as the command, under the call");
    let long = call(&mut w, "shape-long", &tid, TOOL_RUN, json!({ "name": "mcp__pill__board_read", "arguments": { "channel": "chores/todo", "wait": 1 } })).await.expect("a long poll in another shape runs");
    assert!(long.is_object(), "{long}");
    let written = call(&mut w, "shape-written", &tid, "pill_call_tool", json!({ "name": "board_read\", \"args\": {\"channel\": \"chores/todo\", \"wait\": 1}" })).await.expect("a long poll written into the name runs");
    assert!(written.is_object(), "{written}");
    // Hill-Climb Wave 9A: `input` for `args`, a long poll and a command.
    let input = call(&mut w, "shape-input", &tid, TOOL_RUN, json!({ "name": "board_read", "input": { "channel": "chores/todo", "wait": 1 } })).await.expect("a long poll with `input` runs");
    assert_eq!(input["channel"]["path"], "chores/todo", "read with the arguments it was given: {input}");
    call(&mut w, "shape-input-post", &tid, TOOL_RUN, json!({ "name": "board_post", "input": { "channel": "chores/todo", "body": "as input" } })).await.expect("a command with `input` runs");
    let cause = format!("tool:{tid}:shape-input-post");
    assert!(w.member.events().iter().any(|event| event["cause"]["id"] == cause.as_str()), "recorded as the command, under the call");
    // Hill-Climb Wave 11B: `tool` for `name`, a read, a long poll and a
    // command; a tool it may not call is refused as by its `name`.
    let by_tool = call(&mut w, "shape-tool", &tid, TOOL_RUN, json!({ "tool": "threads_index", "args": {} })).await.expect("a read named by `tool` runs");
    assert!(by_tool.is_object(), "{by_tool}");
    let long = call(&mut w, "shape-tool-long", &tid, TOOL_RUN, json!({ "name": "", "tool": "board_read", "args": { "channel": "chores/todo", "wait": 1 } })).await.expect("a long poll named by `tool` runs");
    assert_eq!(long["channel"]["path"], "chores/todo", "{long}");
    call(&mut w, "shape-tool-post", &tid, TOOL_RUN, json!({ "tool": "board_post", "args": { "channel": "chores/todo", "body": "by tool" } })).await.expect("a command named by `tool` runs");
    let cause = format!("tool:{tid}:shape-tool-post");
    assert!(w.member.events().iter().any(|event| event["cause"]["id"] == cause.as_str()), "recorded as the command, under the call");
    let named = call(&mut w, "shape-tool-no-name", &tid, TOOL_RUN, json!({ "name": "node_pair" })).await.unwrap_err();
    let by_tool = call(&mut w, "shape-tool-no-key", &tid, TOOL_RUN, json!({ "tool": "node_pair" })).await.unwrap_err();
    assert_eq!(by_tool, named);
    // Antigravity's own names for a message (Hill-Climb Wave 11B), sent
    // through `tool_run` too, reach the thread they name.
    let peer = worker_thread(&mut w, "Told by another name").await;
    let sent = call(&mut w, "shape-recipient", &tid, TOOL_RUN, json!({ "name": "thread_send", "args": { "Recipient": peer, "Message": "zephyrine" } })).await;
    sent.expect("a message by Antigravity's own names is sent");
    let cause = format!("tool:{tid}:shape-recipient");
    assert!(w.member.events().iter().any(|event| event["cause"]["id"] == cause.as_str()), "recorded as the message");
    // And `record_rows`' `kind` for its `collection`.
    let rows = call(&mut w, "shape-kind", &tid, TOOL_RUN, json!({ "tool": "record_rows", "args": { "kind": "outcomes" } })).await.expect("rows by `kind`");
    assert_eq!(rows["collection"], "outcomes", "{rows}");
    // Hill-Climb Wave 23D: `args` as the JSON text of an object, a read and
    // a command, recorded as the command.
    let text_read = call(&mut w, "shape-text-read", &tid, TOOL_RUN, json!({ "name": "board_read", "args": "{\"channel\":\"chores/todo\",\"wait\":1}" })).await.expect("a long poll with text args runs");
    assert!(text_read.is_object(), "{text_read}");
    call(&mut w, "shape-text-post", &tid, TOOL_RUN, json!({ "name": "board_post", "args": "{\"channel\":\"chores/todo\",\"body\":\"as text\"}" })).await.expect("a command with text args runs");
    let cause = format!("tool:{tid}:shape-text-post");
    assert!(w.member.events().iter().any(|event| event["cause"]["id"] == cause.as_str()), "recorded as the command, under the call");
    // Refused alike for any node: four deep, and `args` as any other text.
    let four = json!({ "name": TOOL_RUN, "args": { "name": TOOL_RUN, "args": { "name": TOOL_RUN, "args": { "name": "wiki_index" } } } });
    assert!(call(&mut w, "shape-four", &tid, TOOL_RUN, four).await.unwrap_err().contains("at most 3 deep"));
    let text = call(&mut w, "shape-text", &tid, TOOL_RUN, json!({ "name": "board_read", "arguments": "[\"zephyrine\"]" })).await.unwrap_err();
    assert!(text.contains("not a JSON string") && !text.contains("zephyrine"), "{text}");

    // The same machine back on an older Pill, which no longer says
    // `tool_run_shapes`: held to the canonical shape again.
    let World { _scratch, hub, member, node, project, owner } = w;
    node.close().await;
    let carries = pill_proto::wire::Carries { harnesses: vec![pill_proto::wire::HarnessState { name: "a-harness".into(), installed: true, version: None }], ..Default::default() };
    let node = match StandIn::hello_carrying(&format!("ws://{}", hub.node_address()), "nod_01JD0000000000000000000051", "the-key-of-the-tiered-node", None, false, &["harness_ask_bare"], None, carries).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed again: {why}"),
    };
    let mut w = World { _scratch, hub, member, node, project, owner };
    let long = call(&mut w, "old-long", &tid, TOOL_RUN, json!({ "name": "mcp__pill__board_read", "arguments": { "channel": "chores/todo", "wait": 1 } })).await.unwrap_err();
    assert!(long.contains("may wait long") && long.contains("{\"name\": \"board_read\", \"args\": {...}}"), "{long}");
    let nested = call(&mut w, "old-nested-post", &tid, TOOL_RUN, json!({ "name": TOOL_RUN, "args": { "name": "board_post", "args": { "channel": "chores/todo", "body": "twice?" } } })).await.unwrap_err();
    assert!(nested.contains("{\"name\": \"board_post\", \"args\": {...}}"), "{nested}");
    let input = call(&mut w, "old-input-long", &tid, TOOL_RUN, json!({ "name": "board_read", "input": { "channel": "chores/todo", "wait": 1 } })).await.unwrap_err();
    assert!(input.contains("may wait long"), "{input}");
    let text = call(&mut w, "old-text-post", &tid, TOOL_RUN, json!({ "name": "board_post", "args": "{\"channel\":\"chores/todo\",\"body\":\"twice?\"}" })).await.unwrap_err();
    assert!(text.contains("not a JSON string"), "{text}");
    let text = call(&mut w, "old-text-read", &tid, TOOL_RUN, json!({ "name": "board_read", "args": "{\"channel\":\"chores/todo\"}" })).await.expect("a read that does not wait runs");
    assert!(text.is_object(), "{text}");
    let cause = format!("tool:{tid}:old-nested-post");
    assert!(!w.member.events().iter().any(|event| event["cause"]["id"] == cause.as_str()), "a refused nested command does nothing");
    // The canonical shape still runs.
    let canonical = call(&mut w, "old-canonical", &tid, TOOL_RUN, json!({ "name": "board_read", "args": { "channel": "chores/todo", "wait": 1 } })).await.expect("the canonical shape runs");
    assert!(canonical.is_object(), "{canonical}");

    w.node.close().await;
    w.hub.stop().await;
}

/// Hill-Climb Wave 23D: a node that says `tool_run_shapes` and not
/// `tool_run_text_args` (one from before it) is run every other shape, and
/// `args` sent as JSON text only for a read that does not wait long; any
/// other is told to send the object, and nothing of it is done.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_not_reading_text_args_is_run_them_only_for_a_short_read() {
    let features = ["harness_ask_bare", pill_proto::wire::TOOL_RUN_SHAPES_FEATURE];
    let mut w = start_saying("tool-surface-text-args", ToolSurfaces::all(ToolSurface::Tiered), &features).await;
    let thread = worker_thread(&mut w, "Text args").await;
    let tid = thread_id(&thread);
    opened(&mut w, &thread).await;

    // The shapes it reads: run, a nested command and a long poll included.
    let nested = json!({ "name": TOOL_RUN, "args": { "name": "board_post", "args": { "channel": "chores/todo", "body": "once" } } });
    call(&mut w, "object-post", &tid, TOOL_RUN, nested).await.expect("a nested command runs");
    let long = json!({ "name": "mcp__pill__board_read", "arguments": { "channel": "chores/todo", "wait": 1 } });
    call(&mut w, "object-long", &tid, TOOL_RUN, long).await.expect("a long poll in another shape runs");

    let read = call(&mut w, "text-read", &tid, TOOL_RUN, json!({ "name": "board_read", "args": "{\"channel\":\"chores/todo\"}" })).await.expect("a short read with text args runs");
    assert!(read.is_object(), "{read}");
    for (id, name, args) in [
        ("text-long", "board_read", json!({ "channel": "chores/todo", "wait": 1 })),
        ("text-long-quoted", "board_read", json!({ "channel": "chores/todo", "wait": "1" })),
        ("text-refs", "git_remote_refs", json!({})),
        ("text-post", "board_post", json!({ "channel": "chores/todo", "body": "zephyrine" })),
    ] {
        let said = call(&mut w, id, &tid, TOOL_RUN, json!({ "name": name, "args": args.to_string() })).await.unwrap_err();
        assert!(said.contains(&format!("`args` for `{name}` must be a JSON object, not a JSON string")) && !said.contains("zephyrine"), "{id}: {said}");
    }
    let events = w.member.events();
    let done = |id: &str| events.iter().any(|event| event["cause"]["id"] == format!("tool:{tid}:{id}").as_str());
    assert!(done("object-post") && !done("text-post"), "a refused command does nothing");

    w.node.close().await;
    w.hub.stop().await;
}

/// Hill-Climb Wave 9A: a node that says every shape but
/// `tool_run_input_args` (one from before it) is run each of those, and
/// arguments sent as `input` where it waits no longer for them than it does
/// by default; a long wait, a `consult_model` and a nested command so are
/// told the canonical shape, and nothing of them is done.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_not_reading_input_as_args_is_run_it_only_where_it_does_no_harm() {
    let features = ["harness_ask_bare", pill_proto::wire::TOOL_RUN_SHAPES_FEATURE, pill_proto::wire::TOOL_RUN_TEXT_ARGS_FEATURE];
    let mut w = start_saying("tool-surface-input-args", ToolSurfaces::all(ToolSurface::Tiered), &features).await;
    let thread = worker_thread(&mut w, "Input args").await;
    let tid = thread_id(&thread);
    opened(&mut w, &thread).await;

    // The shapes it reads: run, a nested command and a long poll included.
    let post = |body: &str| json!({ "name": "board_post", "args": { "channel": "chores/todo", "body": body } });
    call(&mut w, "args-nested-post", &tid, TOOL_RUN, json!({ "name": TOOL_RUN, "args": post("nested") })).await.expect("a nested command runs");
    let long = json!({ "channel": "chores/todo", "wait": 1 });
    call(&mut w, "arguments-long", &tid, TOOL_RUN, json!({ "name": "mcp__pill__board_read", "arguments": long })).await.expect("a long poll in another shape runs");
    call(&mut w, "text-long", &tid, TOOL_RUN, json!({ "name": "board_read", "args": long.to_string() })).await.expect("a long poll with text args runs");
    // `input` for a call it waits no longer for: run with what it was given.
    let read = call(&mut w, "input-read", &tid, TOOL_RUN, json!({ "name": "board_read", "input": { "channel": "chores/todo" } })).await.expect("a short read with `input` runs");
    assert_eq!(read["threads"][0]["root"]["body"], "nested", "{read}");
    call(&mut w, "input-post", &tid, TOOL_RUN, json!({ "name": "board_post", "input": { "channel": "chores/todo", "body": "as input" } })).await.expect("a command with `input` runs");

    for (id, name, sent) in [
        ("input-long", "board_read", json!({ "name": "board_read", "input": long })),
        ("input-upload", "wiki_asset_upload", json!({ "name": "wiki_asset_upload", "input": { "path": "shots/a.png" } })),
        ("input-fetch", "git_fetch", json!({ "name": "git_fetch", "input": { "branch": "main" } })),
        ("input-consult", "consult_model", json!({ "name": "consult_model", "input": { "prompt": "zephyrine", "blocking": false } })),
        ("input-nested-post", "board_post", json!({ "name": TOOL_RUN, "input": post("zephyrine") })),
    ] {
        let said = call(&mut w, id, &tid, TOOL_RUN, sent).await.unwrap_err();
        assert!(said.contains(&format!("{{\"name\": \"{name}\", \"args\": {{...}}}}")) && said.contains("update Pill on that machine") && !said.contains("zephyrine"), "{id}: {said}");
    }
    let events = w.member.events();
    let done = |id: &str| events.iter().any(|event| event["cause"]["id"] == format!("tool:{tid}:{id}").as_str());
    assert!(done("args-nested-post") && done("input-post"), "recorded as the commands, under their calls");
    assert!(!done("input-nested-post") && !done("input-upload") && !done("input-fetch") && !done("input-consult"), "a refused call does nothing");

    w.node.close().await;
    w.hub.stop().await;
}

/// Hill-Climb Wave 11B: a node that says every shape but `tool_run_tool_key`
/// (one from before it) is run each of those, and a tool named by `tool` only
/// for a read that does not wait long; any other is told to name it by
/// `name`, and nothing of it is done.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_not_reading_tool_as_name_is_run_it_only_for_a_short_read() {
    let features = ["harness_ask_bare", pill_proto::wire::TOOL_RUN_SHAPES_FEATURE, pill_proto::wire::TOOL_RUN_TEXT_ARGS_FEATURE, pill_proto::wire::TOOL_RUN_INPUT_ARGS_FEATURE];
    let mut w = start_saying("tool-surface-tool-key", ToolSurfaces::all(ToolSurface::Tiered), &features).await;
    let thread = worker_thread(&mut w, "Tool key").await;
    let tid = thread_id(&thread);
    opened(&mut w, &thread).await;

    // The shapes it reads: run, a nested command and long polls included.
    let post = |body: &str| json!({ "channel": "chores/todo", "body": body });
    call(&mut w, "input-nested-post", &tid, TOOL_RUN, json!({ "name": TOOL_RUN, "input": { "name": "board_post", "args": post("nested") } })).await.expect("a nested command with `input` runs");
    let long = json!({ "channel": "chores/todo", "wait": 1 });
    call(&mut w, "input-long", &tid, TOOL_RUN, json!({ "name": "board_read", "input": long })).await.expect("a long poll with `input` runs");
    call(&mut w, "text-long", &tid, TOOL_RUN, json!({ "name": "board_read", "args": long.to_string() })).await.expect("a long poll with text args runs");
    // A `tool` beside the `name` it goes by says nothing.
    call(&mut w, "name-long", &tid, TOOL_RUN, json!({ "name": "board_read", "tool": "wiki_write", "args": long })).await.expect("a long poll by its `name` runs");
    // Named by `tool`, a read that does not wait long: run, at any level.
    for (id, sent) in [
        ("key-read", json!({ "tool": "board_read", "args": { "channel": "chores/todo" } })),
        ("key-read-blank", json!({ "name": " ", "tool": "board_read", "args": { "channel": "chores/todo" } })),
        ("key-read-nested", json!({ "name": TOOL_RUN, "args": { "tool": "board_read", "args": { "channel": "chores/todo" } } })),
    ] {
        let read = call(&mut w, id, &tid, TOOL_RUN, sent).await.expect("a short read named by `tool` runs");
        assert_eq!(read["threads"][0]["root"]["body"], "nested", "{id}: {read}");
    }

    for (id, name, sent) in [
        ("key-long", "board_read", json!({ "tool": "board_read", "args": long })),
        ("key-consult", "consult_model", json!({ "tool": "consult_model", "args": { "prompt": "zephyrine", "blocking": false } })),
        ("key-post", "board_post", json!({ "tool": "board_post", "args": post("zephyrine") })),
        ("key-post-blank", "board_post", json!({ "name": "", "tool": "board_post", "args": post("zephyrine") })),
        ("key-nested-post", "board_post", json!({ "name": TOOL_RUN, "args": { "tool": "board_post", "args": post("zephyrine") } })),
    ] {
        let said = call(&mut w, id, &tid, TOOL_RUN, sent).await.unwrap_err();
        assert_eq!(said, format!("`tool_run` runs `{name}` only named by `name` (not `tool`) on this thread's machine (update Pill on that machine to run either): {{\"name\": \"{name}\", \"args\": {{...}}}}"), "{id}");
    }
    let events = w.member.events();
    let done = |id: &str| events.iter().any(|event| event["cause"]["id"] == format!("tool:{tid}:{id}").as_str());
    assert!(done("input-nested-post"), "recorded as the command, under its call");
    assert!(!done("key-consult") && !done("key-post") && !done("key-post-blank") && !done("key-nested-post"), "a refused call does nothing");

    w.node.close().await;
    w.hub.stop().await;
}

/// `#6794` P2-9: a tiered worker finds `thread_create` (deferred, never in
/// its core list) with `tool_find`, starts its own helper through
/// `tool_run`, writes to it, and stops and settles a helper of that helper,
/// as a direct call would; the record holds each to its own line. Once
/// `#5942` guards them, it renames its helper and sets and cancels the
/// helper's wake the same way, and is refused each on a sibling it sees
/// (itm_01M9J10QD35VJF4EHBX9MZXRN1).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tiered_worker_starts_and_runs_its_own_helpers_through_tool_run() {
    let mut w = start("tool-surface-helpers", ToolSurfaces::all(ToolSurface::Tiered)).await;
    let thread = worker_thread(&mut w, "Build the gateway").await;
    let tid = thread_id(&thread);
    let list = opened(&mut w, &thread).await;
    for name in ["thread_create", "thread_send", "thread_archive"] {
        assert!(!list.iter().any(|tool| tool.name == name), "{name} is deferred, never in a worker's core list");
    }

    let found = call(&mut w, "find-helper", &tid, TOOL_FIND, json!({ "query": "start a new helper thread" })).await.unwrap();
    let matches = found["matches"].as_array().unwrap();
    let create = matches.iter().find(|one| one["name"] == "thread_create").unwrap_or_else(|| panic!("tool_find finds thread_create: {found}"));
    // Shown less than whole where the answer has no room (Hill-Climb Wave
    // 5A): its `more` looks it up by name, and that answer has its schema.
    if !create["input_schema"].is_object() {
        assert_eq!(create["more"], "tool_find thread_create", "{create}");
        let named = call(&mut w, "find-helper-more", &tid, TOOL_FIND, json!({ "query": "thread_create" })).await.unwrap();
        assert_eq!(named["matches"].as_array().map(Vec::len), Some(1), "{named}");
        assert!(named["matches"][0]["input_schema"].is_object() && named.to_string().len() <= pill_hub::tools::FIND_CAP, "{named}");
    }

    // Its helper, through `tool_run`: in its project, started by it.
    let made = call(&mut w, "run-create", &tid, TOOL_RUN, json!({ "name": "thread_create", "args": { "title": "Write the tests" } })).await.expect("a worker starts a helper");
    let helper = made["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("no thread id: {made}")).to_owned();
    let (row, _) = w.member.thread(&helper);
    assert_eq!(row["project"], json!(w.project), "{row}");
    assert!(row["origin"].to_string().contains(thread.as_str()), "it comes from the worker: {row}");
    call(&mut w, "run-send", &tid, TOOL_RUN, json!({ "name": "thread_send", "args": { "thread": helper, "text": "Start with the parser." } })).await.expect("a worker writes to its helper");
    let (row, _) = w.member.thread(&helper);
    let queued = row["queued"].as_array().map(Vec::len).unwrap_or_default();
    let started = row["turn"].is_object() || row["state"] != "idle";
    assert!(queued == 1 || started, "the message is the helper's: {row}");

    // A helper of its helper, started by the helper: the worker stops and
    // settles it, at any depth.
    let deeper: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Check one case" })).unwrap();
    let applied = w
        .hub
        .record
        .apply(pill_proto::Envelope::new("helper-makes-one", pill_proto::Actor::Thread { thread: thread_id(&helper) }, pill_proto::Command::ThreadCreate(deeper)))
        .await
        .expect("a helper starts its own");
    let grandchild = match applied.output {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    call(&mut w, "run-interrupt", &tid, TOOL_RUN, json!({ "name": "thread_interrupt", "args": { "thread": grandchild } })).await.expect("its own line, at any depth");
    call(&mut w, "run-archive", &tid, TOOL_RUN, json!({ "name": "thread_archive", "args": { "thread": grandchild } })).await.expect("its own line, at any depth");
    let (row, _) = w.member.thread(&grandchild);
    assert_eq!(row["state"], "archived", "{row}");

    // Renames, links, queue moves and wakes: deferred, found and run
    // through `tool_run` on its own line.
    for name in ["wake_set", "wake_cancel", "thread_rename", "thread_link", "thread_queued_move", "thread_queued_cancel"] {
        assert!(!list.iter().any(|tool| tool.name == name), "{name} is deferred, never in a worker's core list");
    }
    let found = call(&mut w, "find-wake", &tid, TOOL_FIND, json!({ "query": "wake a thread later", "family": "wake" })).await.unwrap();
    assert!(found["matches"].as_array().unwrap().iter().any(|one| one["name"] == "wake_set"), "tool_find finds wake_set: {found}");
    call(&mut w, "run-rename", &tid, TOOL_RUN, json!({ "name": "thread_rename", "args": { "thread": helper, "title": "Write the parser tests" } })).await.expect("a worker renames its helper");
    let (row, _) = w.member.thread(&helper);
    assert_eq!(row["title"], "Write the parser tests", "{row}");
    let woken = call(&mut w, "run-wake", &tid, TOOL_RUN, json!({ "name": "wake_set", "args": { "target": { "kind": "thread", "thread": helper }, "due_at": 4_102_444_800_000_i64 } })).await.expect("a worker wakes its helper");
    let wake = woken["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("no wake id: {woken}")).to_owned();
    call(&mut w, "run-unwake", &tid, TOOL_RUN, json!({ "name": "wake_cancel", "args": { "wake": wake } })).await.expect("a worker cancels its helper's wake");

    // A sibling it sees but did not start: refused by the record, and left
    // as it was.
    let sibling = worker_thread(&mut w, "Book the venue").await;
    let (before, _) = w.member.thread(&sibling);
    let refused = call(&mut w, "sibling-rename", &tid, TOOL_RUN, json!({ "name": "thread_rename", "args": { "thread": sibling, "title": "Mine now" } })).await.unwrap_err();
    assert!(!refused.contains("is not one of this thread's tools"), "the record refuses it, not the tool list: {refused}");
    assert!(refused.contains("itself or a thread it started"), "refused as not its own line: {refused}");
    let refused = call(&mut w, "sibling-wake", &tid, TOOL_RUN, json!({ "name": "wake_set", "args": { "target": { "kind": "thread", "thread": sibling }, "due_at": 4_102_444_800_000_i64 } })).await.unwrap_err();
    assert!(!refused.contains("is not one of this thread's tools"), "the record refuses it, not the tool list: {refused}");
    assert!(refused.contains("itself or a thread it started"), "refused as not its own line: {refused}");
    let (after, _) = w.member.thread(&sibling);
    assert_eq!(after["title"], before["title"], "{after}");
    // No wake was set on it.
    let wakes = w.member.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "wakes", "view": "full" } }));
    assert_eq!(wakes["ok"], true, "{wakes}");
    assert!(!wakes["result"].to_string().contains(sibling.as_str()), "a wake on the sibling: {wakes}");

    w.node.close().await;
    w.hub.stop().await;
}

/// A tiered worker is listed `record_rows` (core for a worker) and reads
/// the full body of the item it claimed by calling it directly, by `id`
/// with `view: "full"`: never only the brief row's cut `body_preview`, and
/// never a `tool_find` or `tool_run` away; `tool_find` for an item's body
/// points it there too (`core: true`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tiered_worker_reads_its_claimed_items_full_body_with_record_rows() {
    let mut w = start("tool-surface-rows", ToolSurfaces::all(ToolSurface::Tiered)).await;
    let thread = worker_thread(&mut w, "Implement the spec").await;
    let tid = thread_id(&thread);
    let list = opened(&mut w, &thread).await;
    assert!(listed("record_rows", &WORKER) && allowed("record_rows", &WORKER));
    assert!(list.iter().any(|tool| tool.name == "record_rows"), "a tiered worker is listed record_rows: {:?}", list.iter().map(|tool| tool.name.as_str()).collect::<Vec<_>>());

    // An item with a long body (its brief row cuts it), filed and claimed.
    let project = w.project.clone();
    let body = format!("# Spec\n\n{}\n\nThe last requirement, said only at the end.", "Each requirement in full, word for word. ".repeat(60));
    let filed = call(&mut w, "rows-file", &tid, TOOL_RUN, json!({ "name": "item_file", "args": { "project": project, "title": "A long spec", "body": body } })).await.expect("the item is filed");
    let item = filed["output"]["item"].as_str().unwrap_or_else(|| panic!("no item id: {filed}")).to_owned();
    call(&mut w, "rows-claim", &tid, "item_claim", json!({ "item": item })).await.expect("the worker claims it");

    // Its whole body, by a direct call.
    let full = call(&mut w, "rows-full", &tid, "record_rows", json!({ "collection": "items", "id": item, "view": "full" })).await.expect("record_rows, called directly");
    let row = &full["rows"][0];
    assert_eq!(row["id"], json!(item), "{full}");
    let said = row["body"].as_str().unwrap_or_else(|| panic!("no body: {full}"));
    assert_eq!(said.trim_end(), body.trim_end(), "the whole body");
    assert!(said.contains("The last requirement, said only at the end."), "{said}");
    // The brief row: its preview alone, cut.
    let brief = call(&mut w, "rows-brief", &tid, "record_rows", json!({ "collection": "items", "id": item, "view": "brief" })).await.expect("a brief row");
    let row = &brief["rows"][0];
    assert!(row.get("body").is_none() && row["body_preview_truncated"] == json!(true), "{brief}");
    assert!(!row["body_preview"].as_str().unwrap_or_default().contains("The last requirement"), "{brief}");

    // Looked for anyway: `record_rows`, first, in its list already.
    for (n, args) in [json!({ "query": "read item body" }), json!({ "query": "read item body", "family": "item" })].into_iter().enumerate() {
        let found = call(&mut w, &format!("rows-find-{n}"), &tid, TOOL_FIND, args.clone()).await.unwrap();
        let first = &found["matches"][0];
        assert!(first["name"] == "record_rows" && first["core"] == json!(true), "{args}: {found}");
    }

    w.node.close().await;
    w.hub.stop().await;
}

/// Cancelling a `tool_run` of a read stops it at once, as the read itself
/// would be; one of a command is let finish.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tool_run_of_a_read_given_up_on_is_stopped_and_of_a_command_let_finish() {
    let mut w = start("tool-surface-cancel", ToolSurfaces::all(ToolSurface::Tiered)).await;
    let thread = worker_thread(&mut w, "Waits").await;
    let tid = thread_id(&thread);
    opened(&mut w, &thread).await;
    w.member.done("board.create_channel", json!({ "project": w.project, "path": "chores/todo" }));
    let cancel = |call: &str, thread: &ThreadId| NodeFrame::CancelToolCall(pill_proto::wire::CancelToolCall { call: call.into(), thread: thread.clone() });
    let long_read = ToolCallFrame { call: "read-1".into(), thread: tid.clone(), tool: TOOL_RUN.into(), arguments: json!({ "name": "board_read", "args": { "channel": "chores/", "after": 1, "wait": 60 } }), at: now_ms() };
    w.node.send(&NodeFrame::ToolCall(long_read)).await;
    wait("the read, waiting", Duration::from_secs(10), || (w.hub.tools.in_flight_for_tests() == 1).then_some(()));
    w.node.send(&cancel("read-1", &tid)).await;
    wait("the read, stopped", Duration::from_secs(10), || (w.hub.tools.in_flight_for_tests() == 0).then_some(()));

    let claim = ToolCallFrame { call: "claim-1".into(), thread: tid.clone(), tool: TOOL_RUN.into(), arguments: json!({ "name": "board_task_claim", "args": { "ready": "chores/", "wait": 60 } }), at: now_ms() };
    w.node.send(&NodeFrame::ToolCall(claim)).await;
    // Begun (sent to the record, waiting there for a task), not merely in
    // flight: a cancel before its start would stop it, as it should.
    wait("the claim, begun and waiting", Duration::from_secs(10), || (w.hub.tools.started_for_tests(&tid, "claim-1") == Some(true)).then_some(()));
    w.node.send(&cancel("claim-1", &tid)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(w.hub.tools.in_flight_for_tests(), 1, "a command is never stopped midway");
    w.member.done("board.task_create", json!({ "project": w.project, "channel": "chores/todo", "text": "Sweep" }));
    let claimed = w
        .node
        .until("the claim's answer", |frame| match frame {
            HubFrame::ToolResult(result) if result.call == "claim-1" => Some(result.clone()),
            _ => None,
        })
        .await;
    assert_eq!(claimed.error, None, "{claimed:?}");
    w.node.close().await;
    w.hub.stop().await;
}

/// Under the full surface (the default) a thread is listed every tool it
/// may call, never the two, and a call of either is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_full_surface_lists_every_tool_and_no_tool_find_or_tool_run() {
    let mut w = start("tool-surface-full", ToolSurfaces::all(ToolSurface::Full)).await;
    let thread = worker_thread(&mut w, "As before").await;
    let tid = thread_id(&thread);
    let list = opened(&mut w, &thread).await;
    let names: Vec<&str> = list.iter().map(|tool| tool.name.as_str()).collect();
    assert!(!names.contains(&TOOL_FIND) && !names.contains(&TOOL_RUN), "{names:?}");
    // Its tier's tools, and a sandbox's own (`sandbox_preview`,
    // `sandbox_destroy`), offered to every thread but a contact's.
    // A pull request card's two, the three of live subscriptions,
    // `secret_store`, the snippet tools and a View's badge are among them, on
    // this hub of the Stable track; but not the card tools, for it does not
    // say its cards are on (`WayIn::cards_enabled`), nor the one that changes
    // a View's settings, hidden on every track.
    let forge = pill_hub::integrations::git_forge::TOOLS;
    assert!(forge.iter().all(|tool| names.contains(tool)), "{names:?}");
    let cards = pill_hub::cards::TOOLS;
    assert!(cards.iter().all(|card| pill_hub::tools::WORKER_TOOLS.contains(card) && !names.contains(card)), "{names:?}");
    assert!(names.contains(&pill_hub::vault_store::TOOL), "{names:?}");
    assert!(pill_hub::tools::WORKER_TOOLS.contains(&"sidebar_page_badge_set") && names.contains(&"sidebar_page_badge_set"), "{names:?}");
    assert!(pill_hub::tools::WORKER_TOOLS.contains(&"sidebar_page_customize") && !names.contains(&"sidebar_page_customize"), "{names:?}");
    let snippets = pill_hub::tools::SNIPPET_TOOLS;
    assert!(snippets.iter().all(|snippet| pill_hub::tools::WORKER_TOOLS.contains(snippet) && names.contains(snippet)), "{names:?}");
    let live = pill_hub::integrations::subscriptions::TOOLS;
    assert!(live.iter().all(|tool| pill_hub::tools::WORKER_TOOLS.contains(tool) && names.contains(tool)), "{names:?}");
    // Nor a cloud sandbox's screen, a feature this hub does not say it has.
    let screens = pill_hub::sandbox_screens::TOOLS;
    assert!(screens.iter().all(|screen| pill_hub::tools::WORKER_TOOLS.contains(screen) && !names.contains(screen)), "{names:?}");
    // The one more left out is `sidebar_page_customize`.
    assert_eq!(names.len(), pill_hub::tools::WORKER_TOOLS.len() - cards.len() - screens.len() - 1 + pill_hub::tools::sandbox_read_tools().len(), "{names:?}");
    for (n, tool) in [TOOL_FIND, TOOL_RUN].into_iter().enumerate() {
        let why = call(&mut w, &format!("meta-{n}"), &tid, tool, json!({ "query": "wiki", "name": "wiki_index" })).await.unwrap_err();
        assert!(why.contains("is not one of this thread's tools"), "{tool}: {why}");
    }
    w.node.close().await;
    w.hub.stop().await;
}

/// The systems a screen may run are found by name: `tool_find` reads a
/// tool's name and description, never its schema's enums.
#[test]
fn a_sandboxs_screen_is_found_by_the_system_it_runs() {
    let screens = pill_hub::sandbox_screens::specs();
    for os in ["Linux", "Windows", "macOS", "Android"] {
        let found = pill_hub::tools::find(&screens, &[], os, None);
        assert_eq!(found["matches"][0]["name"], "sandbox_screen_start", "{os}: {found}");
    }
}

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";

fn at(kind: &str, address: &str) -> pill_proto::ChannelAddress {
    pill_proto::ChannelAddress { kind: kind.into(), address: address.into() }
}

async fn apply(hub: &Hub, id: &str, actor: pill_proto::Actor, command: pill_proto::Command) -> pill_proto::Applied {
    hub.record.apply(pill_proto::Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

/// A contact who wrote on the owner's assistant line, approved at `tier`,
/// and their conversation's thread.
async fn contact_thread(hub: &Hub, owner: &pill_proto::MemberId, tier: pill_proto::Tier) -> ThreadId {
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
    let place = PlaceAdd { region: None, reach: None, kind: PlaceKind::Node, id: None, keeps_idle: None, updates: None, provider: String::new(), name: "Guests".into(), location: Where::Here, at_once: 4, when_full: WhenFull::Queue };
    let place: PlaceId = match apply(hub, "place", me.clone(), Command::PlaceAdd(place)).await.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let phone = "+15550123";
    apply(hub, "hi", Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", phone), "hi it's Noor".to_owned(), 1))).await;
    let request = hub.record.read(move |store| Ok(store.all::<AssistantRequest>()?.into_iter().find(|r| r.from.address == phone).unwrap().id)).await.unwrap();
    let approve = ContactApprove { request, access: AccessChoice::preset(tier), runs_at: Some(RunsAt::Place(place)), name: Some("Noor".into()), contact: None, confirm_preapproval: false, preapproval: None, messages: Vec::new(), change_access: false };
    apply(hub, "approve", me, Command::AssistantContactApprove(approve)).await;
    hub.record
        .read(move |store| {
            let contact = store.all::<Contact>()?.into_iter().find(|c| c.name == "Noor").unwrap().id;
            Ok(store.all::<Thread>()?.into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact)).unwrap().id)
        })
        .await
        .unwrap()
}

/// The Hive and Home, end to end on a tiered hub: each is listed its own
/// core (the Hive its orchestration, Home its projects too), finds and runs
/// its other tools through `tool_run` as a direct call does, and is refused
/// alike what it may not call, never told of a tool it may not call. A
/// contact's conversation is listed its few tools whole: no `tool_find`,
/// no `tool_run`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hive_home_and_a_contact_are_each_listed_their_own_and_run_alike() {
    let mut w = start("tool-surface-tiers", ToolSurfaces::all(ToolSurface::Tiered)).await;
    let project = w.project.clone();

    // The Hive: a member's thread in the project.
    let hive = w.member.created("thread.create", json!({ "title": "Coordinates", "project": project }));
    let hid = thread_id(&hive);
    let list = opened(&mut w, &hive).await;
    let names: Vec<&str> = list.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(&names[..2], &[TOOL_FIND, TOOL_RUN], "{names:?}");
    for wanted in ["item_file", "thread_create", "outcome_propose", "record_rows", "thread_answer_peer", "ask_raise"] {
        assert!(names.contains(&wanted), "the Hive is listed {wanted}: {names:?}");
    }
    for name in &names[2..] {
        assert!(allowed(name, &AssistantCaller::Hive) && listed(name, &AssistantCaller::Hive), "{name}");
    }
    let found = call(&mut w, "hive-find", &hid, TOOL_FIND, json!({ "query": "routine test mode" })).await.unwrap();
    assert!(found["matches"].as_array().unwrap().iter().any(|one| one["name"] == "routine_test"), "{found}");
    let direct = call(&mut w, "hive-direct", &hid, "wiki_index", json!({})).await.unwrap();
    let through = call(&mut w, "hive-run", &hid, TOOL_RUN, json!({ "name": "wiki_index" })).await.unwrap();
    assert_eq!(direct["pages"], through["pages"]);
    // The owner's, never the Hive's: refused alike, naming only its own.
    let by_name = call(&mut w, "hive-no-1", &hid, "project_set_compartment", json!({})).await.unwrap_err();
    let run = call(&mut w, "hive-no-2", &hid, TOOL_RUN, json!({ "name": "project_set_compartment" })).await.unwrap_err();
    assert_eq!(by_name, run);
    assert!(by_name.starts_with("`project_set_compartment` is not one of this thread's tools"), "{by_name}");
    let refused = call(&mut w, "hive-no-3", &hid, TOOL_RUN, json!({ "name": TOOL_RUN })).await.unwrap_err();
    assert!(refused.contains("needs `name`") && !refused.contains("nearest"), "{refused}");
    // The owner's own say on asks and notices, though `ask_` is a Hive
    // prefix: never listed, found or run, refused alike both ways.
    owners_say_is_refused(&mut w, "hive", &hid, &AssistantCaller::Hive).await;

    // Home: a member's thread outside every project.
    let home = w.member.created("thread.create", json!({ "title": "At home", "harness": "a-harness" }));
    let mid = thread_id(&home);
    let list = opened(&mut w, &home).await;
    let names: Vec<&str> = list.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(&names[..2], &[TOOL_FIND, TOOL_RUN], "{names:?}");
    for wanted in ["project_create", "discussion_create", "item_file", "channel_sent", "thread_answer_peer"] {
        assert!(names.contains(&wanted), "Home is listed {wanted}: {names:?}");
    }
    // The owner's own assistant answers agent-to-agent messages; Home may not.
    assert!(!names.contains(&"assistant_a2a_reply"), "{names:?}");
    let refused = call(&mut w, "home-no", &mid, TOOL_RUN, json!({ "name": "assistant_a2a_reply", "args": {} })).await.unwrap_err();
    assert!(refused.starts_with("`assistant_a2a_reply` is not one of this thread's tools"), "{refused}");
    for near in refused.split_once("nearest of yours:").map(|(_, after)| after.split('`').skip(1).step_by(2).map(str::to_owned).collect::<Vec<_>>()).unwrap_or_default() {
        assert!(allowed(&near, &AssistantCaller::Work), "{near}");
    }
    let found = call(&mut w, "home-find", &mid, TOOL_FIND, json!({ "query": "agent to agent reply" })).await.unwrap();
    assert!(!found.to_string().contains("assistant_a2a_reply"), "{found}");
    let notice = call(&mut w, "home-run", &mid, TOOL_RUN, json!({ "name": "notice_post", "args": { "text": "Done at home." } })).await.unwrap();
    assert_eq!(notice["output"]["kind"], "created", "{notice}");
    // Home has no board (Hill-Climb 20C): of its tools only the one that
    // asks the member who may use a project's is found, and any other is
    // refused alike called or run, naming none it may not call.
    let found = call(&mut w, "home-find-board", &mid, TOOL_FIND, json!({ "query": "", "family": "board" })).await.unwrap();
    let names: Vec<&str> = found["matches"].as_array().unwrap().iter().map(|one| one["name"].as_str().unwrap()).collect();
    assert_eq!(names, HOME_BOARD_TOOLS, "{found}");
    for name in ["board_read", "board_post", "board_task_claim"] {
        let args = json!({ "project": project, "channel": "dev/hub", "body": "Peek" });
        let direct = call(&mut w, &format!("home-direct-{name}"), &mid, name, args.clone()).await.unwrap_err();
        let through = call(&mut w, &format!("home-run-{name}"), &mid, TOOL_RUN, json!({ "name": name, "args": args })).await.unwrap_err();
        assert_eq!(direct, through, "{name}");
        assert!(direct.starts_with(&format!("`{name}` is not one of this thread's tools")), "{direct}");
        assert!(nearest_in(&direct).iter().all(|near| allowed(near, &AssistantCaller::Work)), "{direct}");
    }
    // Home has every other tool, never the owner's own say on asks and
    // notices: not even its own notice is dismissed from here.
    owners_say_is_refused(&mut w, "home", &mid, &AssistantCaller::Work).await;
    let notice_id = notice["output"]["row"]["id"].as_str().expect("the notice's id").to_owned();
    let refused = call(&mut w, "home-dismiss", &mid, TOOL_RUN, json!({ "name": "notice_dismiss", "args": { "notice": notice_id } })).await.unwrap_err();
    assert!(refused.starts_with("`notice_dismiss` is not one of this thread's tools"), "{refused}");

    // A contact's conversation: its few tools whole, never the two.
    let contact = contact_thread(&w.hub, &w.owner, pill_proto::Tier::Trusted).await;
    let (_, list) = w.hub.tools.list_for(&contact).await;
    let names: Vec<&str> = list.iter().map(|tool| tool.name.as_str()).collect();
    assert!(!names.is_empty() && !names.contains(&TOOL_FIND) && !names.contains(&TOOL_RUN), "{names:?}");
    let caps = pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap();
    // As its contact reads now: trusted, so its own subagents' tools too.
    let trusted = pill_hub::tools::ContactCaller { caps, is_group: false, tier: pill_proto::Tier::Trusted, ..Default::default() };
    for name in &names {
        assert!(allowed(name, &AssistantCaller::Contact(trusted)), "{name}");
    }
    for name in pill_hub::tools::CONTACT_TRUSTED_SUBAGENT_TOOLS {
        assert!(names.contains(name), "a trusted contact is listed {name}: {names:?}");
    }
    // No card tool: this hub has cards off (`pill_link_cards`).
    for name in pill_hub::cards::TOOLS {
        assert!(!names.contains(&name), "a contact's conversation is listed {name} with cards off: {names:?}");
    }
    for name in OWNER_ONLY_TOOLS {
        assert!(!names.contains(name), "a contact is listed {name}");
    }

    // The owner's own assistant thread (the line above made it): its ask
    // and notice tools are in no core list, reached through `tool_run`, and
    // its `tool_find` index names their families.
    let assistant = w.hub.record.read(|store| Ok(store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.and_then(|w| w.assistant_thread))).await.unwrap().expect("the owner's assistant thread");
    let (_, list) = w.hub.tools.list_for(&assistant).await;
    let names: Vec<&str> = list.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(&names[..2], &[TOOL_FIND, TOOL_RUN], "{names:?}");
    for name in OWNER_ONLY_TOOLS {
        assert!(allowed(name, &AssistantCaller::Owner) && !names.contains(name), "{name}: {names:?}");
    }
    assert!(list[0].description.contains("\nask (") && list[0].description.contains("\nnotice ("), "{}", list[0].description);
    w.node.close().await;
    w.hub.stop().await;
}

/// The owner's own say on asks and notices (`OWNER_ONLY_TOOLS`) is never
/// listed to `thread`, never found by its `tool_find`, and refused alike
/// called by name and through `tool_run`, naming only its own tools.
async fn owners_say_is_refused(w: &mut World, kind: &str, thread: &ThreadId, caller: &AssistantCaller) {
    let found = call(w, &format!("{kind}-find-owners"), thread, TOOL_FIND, json!({ "query": "answer many asks take back edit split dismiss notice" })).await.unwrap();
    for name in OWNER_ONLY_TOOLS {
        assert!(!allowed(name, caller) && !listed(name, caller), "{kind}: {name}");
        assert!(!found.to_string().contains(&format!("\"{name}\"")), "{kind} found {name}: {found}");
        let direct = call(w, &format!("{kind}-direct-{name}"), thread, name, json!({})).await.unwrap_err();
        let through = call(w, &format!("{kind}-run-{name}"), thread, TOOL_RUN, json!({ "name": name, "args": {} })).await.unwrap_err();
        assert_eq!(direct, through, "{kind}: {name}");
        assert!(direct.starts_with(&format!("`{name}` is not one of this thread's tools")), "{kind}: {direct}");
        for near in nearest_in(&direct) {
            assert!(allowed(&near, caller), "{kind}: {name}: {near} is offered as nearest");
        }
    }
}

/// A client speaking as `thread`, with the token the hub gave it: its
/// commands run as the same tool calls from its harness
/// (`Tools::run_for_socket`), held to its caller as a node's are.
fn as_thread(hub: &Hub, thread: &ThreadId) -> Client {
    let token = hub.tokens.for_thread(thread, 1_900_000_000_000).unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "thread", "token": token }));
    wait("the thread's token to be good", Duration::from_secs(10), || (client.ask(json!({ "do": "read", "name": "hub.status", "args": {} }))["ok"] == true).then_some(()));
    client
}

/// The owner's own assistant thread, end to end through the hub: it
/// dismisses a notice (`notice_dismiss`, done, the row past) and answers a
/// batch of asks with no `through` (`ask_answer_many`, answered as the
/// owner, through `assistant`). Its helper outside projects is the owner's
/// family to the hub (`AssistantCaller::Owner`, offered both tools), yet
/// the record takes neither from it: `NotAllowed`, the notice left as it
/// was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owners_assistant_dismisses_and_answers_many_and_its_helper_is_refused_by_the_record() {
    use pill_proto::command::{HelperWanted, TurnWanted};
    let mut w = start("tool-surface-owners-say", ToolSurfaces::all(ToolSurface::Tiered)).await;
    w.member.done("channel.add", json!({ "name": "Line", "kind": "example", "assistant": true }));
    let assistant = w.hub.record.read(|store| Ok(store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.and_then(|w| w.assistant_thread))).await.unwrap().expect("the owner's assistant thread");
    let caller = w.hub.record.read({ let id = assistant.clone(); move |store| pill_hub::tools::caller_in(store, &id) }).await.unwrap();
    assert_eq!(caller, AssistantCaller::Owner);
    let mut mine = as_thread(&w.hub, &assistant);

    // A notice, dismissed: done, and past.
    let notice = w.member.created("notice.post", json!({ "text": "The parcel came." }));
    let done = mine.done("notice.dismiss", json!({ "notice": notice }));
    assert_eq!(done["output"]["kind"], "done", "{done}");
    let row = w.member.get("row", json!({ "kind": "notice", "id": notice }));
    assert_eq!(row["row"]["past"], true, "{row}");

    // A Home thread's ask for a member's setting, answered in a batch with
    // no `through`: by the owner, through `assistant`.
    let home = w.member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" }));
    let mut worker = as_thread(&w.hub, &thread_id(&home));
    let sent = worker.done("usage.set_settings", json!({ "change": { "op": "tz", "tz": "Etc/GMT+3" } }));
    let ask = sent["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask was raised: {sent}")).to_owned();
    let part = sent["output"]["ask"]["parts"][0]["id"].as_str().expect("its part").to_owned();
    let answers = json!({ "answers": [{ "ask": ask, "part": part, "value": { "kind": "yes" } }] });
    assert!(worker.cmd("ask.answer_many", answers.clone()).is_err(), "a Home thread answers nothing for the owner");
    let many = mine.done("ask.answer_many", answers);
    assert_eq!(many["output"]["kind"], "batch", "{many}");
    assert_eq!(many["output"]["answered"], 1, "{many}");
    let answer = w.member.ask_row(&ask)["parts"][0]["answer"].clone();
    assert_eq!(answer["by"], json!(w.owner.to_string()), "{answer}");
    assert_eq!(answer["through"], "assistant", "{answer}");

    // Its helper outside projects: offered the owner's tools, refused by
    // the record.
    w.hub.record.apply(pill_proto::Envelope::new("assistant-turn", pill_proto::Actor::Hub, pill_proto::Command::HubTurnWanted(TurnWanted { thread: assistant.clone(), person_waiting: false, move_up_only_if_queued: false }))).await.expect("a turn of the assistant's");
    let wanted = HelperWanted { id: None, parent: assistant.clone(), title: "Look it up".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
    let helper: ThreadId = match w.hub.record.apply(pill_proto::Envelope::new("assistant-helper", pill_proto::Actor::Hub, pill_proto::Command::HubHelperWanted(wanted))).await.expect("its helper").output {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let row = w.hub.record.read({ let id = helper.clone(); move |store| Ok(store.find::<pill_proto::Thread>(id.as_str())?.expect("the helper")) }).await.unwrap();
    assert!(row.project.is_none(), "the premise: a helper outside projects");
    let caller = w.hub.record.read({ let id = helper.clone(); move |store| pill_hub::tools::caller_in(store, &id) }).await.unwrap();
    assert_eq!(caller, AssistantCaller::Owner, "the owner's family to the hub");
    let other = w.member.created("notice.post", json!({ "text": "The bill is due." }));
    let mut helping = as_thread(&w.hub, &helper);
    for name in OWNER_ONLY_TOOLS {
        assert!(allowed(name, &caller), "{name} is offered to the family");
    }
    let refused = helping.cmd("notice.dismiss", json!({ "notice": other })).expect_err("the record takes it from the assistant thread alone");
    assert!(refused.to_string().contains("`notice.dismiss` is the member's, or the owner's own assistant thread's acting for them"), "{refused}");
    let refused = helping.cmd("ask.answer_many", json!({ "answers": [] })).expect_err("nor a batch");
    assert!(refused.to_string().contains("`ask.answer_many` is the member's, or the owner's own assistant thread's"), "{refused}");
    let row = w.member.get("row", json!({ "kind": "notice", "id": other }));
    assert_eq!(row["row"]["past"], false, "{row}");
    w.node.close().await;
    w.hub.stop().await;
}

/// The world again on a hub started anew on the same record with other
/// surfaces, as an operator flips `PILL_HUB_TOOL_SURFACE` and restarts it:
/// the same node dials it again.
async fn restarted(w: World, surfaces: ToolSurfaces) -> World {
    let World { _scratch, hub, member, node, project, owner } = w;
    drop(member);
    node.close().await;
    let data = hub.config.data.clone();
    hub.stop().await;
    let clock = std::sync::Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.tool_surface = surfaces;
    let hub = Hub::start(config, clock).await.unwrap();
    let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let node = StandIn::welcomed_asking(&format!("ws://{}", hub.node_address()), "nod_01JD0000000000000000000051", "the-key-of-the-tiered-node", &["a-harness"]).await;
    World { _scratch, hub, member, node, project, owner }
}

/// MCP Surface Phase 4 (N4), the hub's side of a thread moved between
/// surfaces under a resumed session (the node's side, its retired stubs,
/// is `node::tools`' tests). Full to tiered: the thread is listed its core
/// and the two, and a tool its session was listed before and is listed no
/// longer is still answered by its own name, as `tool_run` answers it.
/// Tiered to full: listed whole again, and a stale `tool_find` or
/// `tool_run` that reaches the hub is refused cleanly as no tool of its.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_moved_between_surfaces_is_listed_and_answered_as_its_new_surface_says() {
    let mut w = start("tool-surface-n4", ToolSurfaces::all(ToolSurface::Full)).await;
    let thread = worker_thread(&mut w, "Moved between surfaces").await;
    let tid = thread_id(&thread);
    let list = opened(&mut w, &thread).await;
    let names: Vec<&str> = list.iter().map(|tool| tool.name.as_str()).collect();
    assert!(names.contains(&"wiki_index") && !names.contains(&TOOL_FIND) && !names.contains(&TOOL_RUN), "{names:?}");
    let before = call(&mut w, "n4-full-1", &tid, "wiki_index", json!({})).await.expect("listed, called by name");
    let refused = call(&mut w, "n4-full-2", &tid, TOOL_RUN, json!({ "name": "wiki_index" })).await.unwrap_err();
    assert!(refused.starts_with("`tool_run` is not one of this thread's tools"), "{refused}");

    // Full to tiered: the session it resumes was listed `wiki_index`.
    let mut w = restarted(w, ToolSurfaces::all(ToolSurface::Tiered)).await;
    let (_, list) = w.hub.tools.list_for(&tid).await;
    let names: Vec<&str> = list.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(&names[..2], &[TOOL_FIND, TOOL_RUN], "{names:?}");
    assert!(!names.contains(&"wiki_index"), "{names:?}");
    let direct = call(&mut w, "n4-tiered-1", &tid, "wiki_index", json!({})).await.expect("no longer listed, still answered by its own name");
    let through = call(&mut w, "n4-tiered-2", &tid, TOOL_RUN, json!({ "name": "wiki_index" })).await.expect("and through tool_run");
    assert_eq!(direct["pages"], before["pages"]);
    assert_eq!(direct["pages"], through["pages"]);
    let found = call(&mut w, "n4-tiered-3", &tid, TOOL_FIND, json!({ "query": "wiki index" })).await.unwrap();
    assert!(found["matches"].as_array().unwrap().iter().any(|one| one["name"] == "wiki_index"), "{found}");

    // Tiered to full: a stale `tool_find` or `tool_run` is no tool of its.
    let mut w = restarted(w, ToolSurfaces::all(ToolSurface::Full)).await;
    let (_, list) = w.hub.tools.list_for(&tid).await;
    let names: Vec<&str> = list.iter().map(|tool| tool.name.as_str()).collect();
    assert!(names.contains(&"wiki_index") && !names.contains(&TOOL_FIND) && !names.contains(&TOOL_RUN), "{names:?}");
    for (n, (tool, args)) in [(TOOL_FIND, json!({ "query": "wiki index" })), (TOOL_RUN, json!({ "name": "wiki_index", "args": {} }))].into_iter().enumerate() {
        let why = call(&mut w, &format!("n4-full-again-{n}"), &tid, tool, args).await.unwrap_err();
        assert!(why.starts_with(&format!("`{tool}` is not one of this thread's tools")), "{tool}: {why}");
        assert!(!why.contains("nearest"), "{tool}: no other tool stands in for it: {why}");
    }
    let again = call(&mut w, "n4-full-again-3", &tid, "wiki_index", json!({})).await.expect("listed again");
    assert_eq!(again["pages"], before["pages"]);
    w.node.close().await;
    w.hub.stop().await;
}

/// PB-4B P2-1: a `channel_send` whose arguments are wrong in shape is told
/// its call line as the thread holds it (`held_to_channels`), never the
/// hub's whole: on a hub whose lines show no choices and thread no
/// replies, the line names neither `choices?` nor `reply_to?`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_channel_send_wrong_in_shape_is_told_the_line_its_thread_holds() {
    let mut w = start("tool-surface-channel-shape", ToolSurfaces::all(ToolSurface::Tiered)).await;
    let project = w.project.clone();
    let hive = w.member.created("thread.create", json!({ "title": "Coordinates", "project": project }));
    let hid = thread_id(&hive);
    opened(&mut w, &hive).await;
    assert!(allowed("channel_send", &AssistantCaller::Hive), "the premise: the Hive may send on a channel");
    // The premise: the hub's whole tool takes both.
    let (whole, _) = offered(None).into_iter().find(|(tool, _)| tool.name == "channel_send").expect("channel_send is offered");
    let line = call_line(&whole);
    assert!(line.contains("choices?") && line.contains("reply_to?"), "{line}");

    let wrong = call(&mut w, "send-shape", &hid, "channel_send", json!({ "messages": 5 })).await.unwrap_err();
    let expected = wrong.lines().find(|said| said.starts_with("Expected: channel_send(")).unwrap_or_else(|| panic!("no call line: {wrong}"));
    assert!(!expected.contains("choices?") && !expected.contains("reply_to?"), "the line as its thread holds it: {wrong}");
    assert!(expected.contains("messages?"), "{expected}");
    // Where its schema follows (unlisted), it is the held one too.
    if let Some((_, schema)) = wrong.rsplit_once("\nThe input schema of `channel_send`: ") {
        let schema: Value = serde_json::from_str(schema).unwrap_or_else(|why| panic!("{why}: {wrong}"));
        assert!(schema["properties"].get("choices").is_none() && schema["properties"].get("reply_to").is_none(), "{schema}");
    }
    w.node.close().await;
    w.hub.stop().await;
}

/// The record's commands a project's worker gained in Wave PB-4D.
const PB4D_WORKER: &[&str] = &[
    "resource_take",
    "resource_give_back",
    "board_leases",
    "board_channel_pref",
    "attachment_file",
    "attachment_picture",
    "deliverable_commit_revision",
    "deliverable_resolve_proposal",
    "deliverable_note_add",
    "deliverable_note_discard",
    "deliverable_archive",
];

/// Of those, the ones that change something: held from a thread that only reads.
const PB4D_WRITES: &[&str] = &[
    "resource_take",
    "resource_give_back",
    "board_channel_pref",
    "deliverable_commit_revision",
    "deliverable_resolve_proposal",
    "deliverable_note_add",
    "deliverable_note_discard",
    "deliverable_archive",
];

/// Wave PB-4D end to end: a project's worker is listed its resources taken
/// and given back, a board task's leases and its own channel pin or mute,
/// a kept file or picture read, and the record's deliverable revision,
/// proposal, note and archive commands; never `deliverable_answer_review`,
/// which the record takes from the member or the Hive alone. A thread that
/// only reads keeps the three reads, is listed none of the eight writes and
/// is refused each by name, said as the hub says it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_is_listed_its_record_aligned_tools_and_a_reader_is_held_from_their_writes() {
    let mut w = start("tool-surface-pb4d", ToolSurfaces::all(ToolSurface::Full)).await;
    for name in PB4D_WRITES {
        assert!(PB4D_WORKER.contains(name) && READS_ONLY_HELD.contains(name), "{name}");
    }

    // A worker: listed each, whole.
    let thread = worker_thread(&mut w, "Focused work").await;
    let tid = thread_id(&thread);
    let list = opened(&mut w, &thread).await;
    let names: Vec<&str> = list.iter().map(|tool| tool.name.as_str()).collect();
    for name in PB4D_WORKER {
        assert!(names.contains(name), "a worker is listed {name}: {names:?}");
    }
    assert!(!names.contains(&"deliverable_answer_review") && !names.contains(&"resource_add"), "{names:?}");
    let leases = call(&mut w, "pb4d-leases", &tid, "board_leases", json!({})).await.expect("a worker reads the board's leases");
    assert!(leases["leases"].is_array(), "{leases}");
    let refused = call(&mut w, "pb4d-answer", &tid, "deliverable_answer_review", json!({})).await.unwrap_err();
    assert!(refused.starts_with("`deliverable_answer_review` is a Hive-only tool: "), "{refused}");

    // The Hive: its resources whole, and a review's answer.
    let project = w.project.clone();
    let hive = w.member.created("thread.create", json!({ "title": "Coordinates", "project": project }));
    let list = opened(&mut w, &hive).await;
    let names: Vec<&str> = list.iter().map(|tool| tool.name.as_str()).collect();
    for name in PB4D_WORKER.iter().chain(&["deliverable_answer_review", "resource_add", "resource_update", "resource_remove"]) {
        assert!(names.contains(name), "the Hive is listed {name}: {names:?}");
    }

    // A thread that only reads: the reads, never the writes.
    let role = w.member.created("role.create", json!({ "scope": { "kind": "project", "project": w.project }, "name": "Reader", "reads_only": true, "harness": "a-harness" }));
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Look it over", "project": w.project, "role": role })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    let reader = match w.hub.record.apply(pill_proto::Envelope::new("pb4d-reader", pill_proto::Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.expect("the reader is made").output {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let rid = thread_id(&reader);
    let list = opened(&mut w, &reader).await;
    let names: Vec<&str> = list.iter().map(|tool| tool.name.as_str()).collect();
    for name in PB4D_WORKER {
        assert_eq!(names.contains(name), !PB4D_WRITES.contains(name), "a reader is listed {name} only if it reads: {names:?}");
    }
    for name in PB4D_WRITES {
        let why = call(&mut w, &format!("pb4d-reader-{name}"), &rid, name, json!({})).await.unwrap_err();
        let said = if name.starts_with("deliverable_") { READS_ONLY_REFUSED } else { READS_ONLY_CHANGE_REFUSED };
        assert_eq!(why, said, "{name}");
        assert!(serde_json::from_str::<Value>(&why).is_ok_and(|why| why["code"] == "read_only"), "{name}: {why}");
    }
    let leases = call(&mut w, "pb4d-reader-leases", &rid, "board_leases", json!({})).await.expect("a reader reads the board's leases");
    assert!(leases["leases"].is_array(), "{leases}");
    w.node.close().await;
    w.hub.stop().await;
}

/// Hill-Climb Wave 24C: a Hive that has a routine asked of the member is
/// not read its own prompt back: the answer is under 2 KB, with the ask's
/// id, its state and that it waits, while the ask the member reads keeps
/// every word.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routine_asked_of_the_member_is_answered_short_and_kept_whole() {
    let mut w = start("tool-surface-raised", ToolSurfaces::all(ToolSurface::Tiered)).await;
    let project = w.project.clone();
    // Idle, so none of it is done on the member's direct word: each is asked.
    let hive = w.member.created("thread.create", json!({ "title": "Coordinates", "project": project }));
    let mut client = as_thread(&w.hub, &thread_id(&hive));
    let prompt: String = "Read the \"news\" of today,\nthen sum it up for the team: 日本語.\n".chars().cycle().take(24 * 1024).collect::<String>().trim().to_owned();
    let does = json!({ "kind": "turn", "text": prompt });
    let gate = json!({ "script": { "kind": "argv", "program": "/usr/local/bin/has-news" } });
    let routine = json!({ "scope": { "kind": "project", "project": project }, "name": "Morning news", "when": { "kind": "manual" }, "does": does });
    let mut gated = routine.clone();
    gated["name"] = json!("Gated news");
    gated["gate"] = gate.clone();
    let mut plain = routine.clone();
    plain["name"] = json!("Evening news");
    let made = w.member.created("routine.create", plain);
    for (tool, args) in [("routine.propose", routine), ("routine.create", gated), ("routine.update", json!({ "routine": made, "does": does, "gate": gate }))] {
        let answer = client.done(tool, args);
        assert_eq!(answer["output"]["kind"], "raised", "{tool}: {answer}");
        let said = answer.to_string();
        assert!(said.len() < 2_048, "{tool}: {} B: {said}", said.len());
        assert_eq!((&answer["compacted"], &answer["output"]["ask"]["state"]), (&json!(true), &json!("open")), "{said}");
        assert!(answer["original_bytes"].as_u64().is_some_and(|bytes| bytes > 24 * 1024), "{said}");
        let id = answer["output"]["ask"]["id"].as_str().expect("the ask's id").to_owned();
        let kept = w.hub.record.read(move |store| store.find::<pill_proto::Ask>(&id)).await.unwrap().expect("the ask");
        assert_eq!(answer["output"]["ask"]["title"], json!(kept.title), "{said}");
        let kept = serde_json::to_string(&kept).unwrap();
        assert!(kept.contains(serde_json::to_string(&prompt).unwrap().trim_matches('"')), "{tool}: the member reads it whole");
        eprintln!("{tool}: {} B kept, {} B told", kept.len(), said.len());
    }
    w.node.close().await;
    w.hub.stop().await;
}

/// In-app notifications and pushes are an agent's to tune apart only where
/// the hub weighs them apart: elsewhere its tool names neither way, the
/// member's own nor a device's, for a choice of one would change nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_agent_is_told_of_notification_channels_on_a_hub_that_does_not_offer_them() {
    for (told, apart) in [("none", false), ("notification_channels", true)] {
        let mut w = start_offering(&format!("tool-surface-channels-{apart}"), ToolSurfaces::all(ToolSurface::Full), &["harness_ask_bare"], Some(told)).await;
        assert_eq!(w.hub.way.offers_feature("notification_channels"), apart, "the premise");
        let home = w.member.created("thread.create", json!({ "title": "At home", "harness": "a-harness" }));
        let list = opened(&mut w, &home).await;
        let input = &list.iter().find(|tool| tool.name == "member_set_notification_prefs").expect("Home sets the member's notifications").input;
        assert!(input["properties"]["device_overrides"].is_object() && input["properties"]["categories"].is_object(), "{input}");
        let said = input.to_string();
        for way in ["\"in_app\":", "\"push\":"] {
            assert_eq!(said.matches(way).count(), if apart { 2 } else { 0 }, "{told}: {way} in {said}");
        }
    }
}
