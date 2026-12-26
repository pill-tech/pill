//! Hill-Climb Wave 22B: `page_read` takes a window (`from_line`,
//! `max_lines`) and is sent in no more bytes than before it; and through a
//! thread's own calls, a long page is cut and read on, and `record_rows`
//! asked for `providers` names `providers_list` only to a thread that has it.
//!
//! Run with `cargo test -p pill-hub --test tools hillclimb_22b -- --nocapture`.

use std::sync::Arc;

use crate::common::*;
use pill_hub::projection::AGENT_READ_BYTE_CAP;
use pill_hub::tools::{read_tools, TOOL_DESCRIPTION_CHARS};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, ToolCallFrame, ToolResult, ToolSpec};
use pill_proto::{IdGen, NodeId, ThreadId};
use serde_json::{json, Value};

const NODE_KEY: &str = "the-key-this-node-was-given";

/// `page_read` as sent before Wave 22B: its name, description and input.
const BEFORE: usize = 645;

#[test]
fn page_read_takes_a_window_in_no_more_bytes() {
    let tools: Vec<ToolSpec> = read_tools(None).into_iter().map(|(tool, _)| tool).collect();
    let tool = tools.iter().find(|tool| tool.name == "page_read").expect("`page_read` is a tool");
    let sent = serde_json::to_vec(&json!({ "name": tool.name, "description": tool.description, "input": tool.input })).unwrap().len();
    eprintln!("WAVE22B page_read: sent {sent} B, was {BEFORE} B: {}", serde_json::to_string(tool).unwrap());
    assert!(sent <= BEFORE, "`page_read` is {sent} B as sent, over the {BEFORE} B it was");
    for field in ["from_line", "max_lines"] {
        assert!(tool.input["properties"][field].is_object() && tool.input["properties"][field].get("description").is_none(), "{}", tool.input);
        assert!(tool.description.contains(&format!("`{field}`")), "{}", tool.description);
    }
    assert!(tool.description.chars().count() <= TOOL_DESCRIPTION_CHARS && !tool.description.contains('…'));
    assert_eq!(tool.input["required"], json!(["page"]));
}

/// A message to `thread`, its turn started on the node: ready to call tools.
async fn started_turn(member: &mut Client, node: &mut StandIn, thread: &str) -> ThreadId {
    let tid = thread_id(thread);
    member.done("thread.send", json!({ "thread": thread, "text": "Build it" }));
    let turn: StartTurn = node
        .until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == tid => Some(turn.clone()),
            _ => None,
        })
        .await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;
    tid
}

/// Calls a tool as a thread: its answer as sent, or why it was refused.
async fn call(node: &mut StandIn, id: &str, thread: &ThreadId, name: &str, arguments: Value) -> Result<String, String> {
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: id.into(), thread: thread.clone(), tool: name.into(), arguments, at: now_ms() })).await;
    let result: ToolResult = node
        .until("the tool's result", |frame| match frame {
            HubFrame::ToolResult(result) if result.call == id => Some(result.clone()),
            _ => None,
        })
        .await;
    match result.error {
        Some(why) => Err(why),
        None => Ok(result.content),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_own_calls_read_a_page_on_and_are_told_a_tool_they_have() {
    let scratch = Scratch::new("hillclimb-22b");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let config = Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(NODE_KEY) }));
    member.harness("a-harness");
    let (project, _) = member.project_with("Spring launch", json!({ "harness": "a-harness" }));
    let role = member.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Worker", "harness": "a-harness" }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY).await;
    // A thread the member starts naming no role is in the Hive's.
    let hive = member.created("thread.create", json!({ "title": "Hive", "project": project, "harness": "a-harness" }));
    // Only the Hive starts a thread in another role.
    let worker = connect_thread(&hub, &thread_id(&hive), now_ms()).created("thread.create", json!({ "title": "Builder", "project": project, "role": role, "harness": "a-harness" }));
    let worker = started_turn(&mut member, &mut node, &worker).await;
    let hive = started_turn(&mut member, &mut node, &hive).await;

    // A long page, read on by `next_line` to its end.
    let content = (1..=500).map(|n| format!("{n}: a line of the plan\n")).collect::<String>();
    let made: Value = serde_json::from_str(&call(&mut node, "make", &worker, "page_create", json!({ "title": "plan.md", "kind": "markdown", "content": content })).await.unwrap()).unwrap();
    let page = made["output"]["row"]["id"].as_str().unwrap_or_else(|| panic!("no page id: {made}")).to_owned();
    let (mut read, mut asked) = (String::new(), json!({ "page": page }));
    for n in 0.. {
        let sent = call(&mut node, &format!("read-{n}"), &worker, "page_read", asked).await.unwrap();
        assert!(sent.len() <= AGENT_READ_BYTE_CAP, "{} B", sent.len());
        let part: Value = serde_json::from_str(&sent).unwrap();
        read.push_str(part["content"].as_str().unwrap());
        if part["truncated"] == false {
            break;
        }
        asked = json!({ "page": page, "version": part["version"], "from_line": part["next_line"] });
    }
    assert_eq!(read, content);

    // The Hive has `providers_list` and `accounts_list`; a worker neither.
    for (collection, reads) in [("providers", "providers_list"), ("accounts", "accounts_list")] {
        let told = call(&mut node, &format!("hive-{collection}"), &hive, "record_rows", json!({ "collection": collection })).await.unwrap_err();
        assert!(told.contains(&format!("read it with `{reads}`")) && !told.contains("unknown variant"), "{told}");
        let told = call(&mut node, &format!("worker-{collection}"), &worker, "record_rows", json!({ "collection": collection })).await.unwrap_err();
        assert!(told.contains(&format!("unknown variant `{collection}`")) && !told.contains(reads), "{told}");
    }
    hub.stop().await;
}
