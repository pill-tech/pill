//! `job_start` of a sandbox job that is asked first, through the hub with a
//! stand-in node: its answer's `note` says why, and whether it went to the
//! owner's Inbox or to the thread's Hive, so the thread can start it again
//! another way. A job that runs unasked carries none. (An ask that is held or
//! not open carries none either: `tools`' own unit test.)
//!
//! Run with `cargo test -p pill-hub --test tools job_asked_why::`.
//!
//! Unix only: its stand-in sandbox provider is a `/bin/sh` script.
#![cfg(unix)]

use crate::common;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::{Command, ThreadCreate};
use pill_proto::wire::{HubFrame, NodeFrame, ToolCallFrame};
use pill_proto::{Actor, Envelope, NodeId, Output, ThreadId};
use serde_json::{json, Value};

struct World {
    _scratch: Scratch,
    hub: Hub,
    member: Client,
    node: StandIn,
    calls: usize,
}

async fn start(name: &str) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    // A provider for heavy jobs: no job here gets as far as its program.
    let plugin = scratch.dir.join("pill-sandbox-mock");
    std::fs::write(&plugin, "#!/bin/sh\ncase \"$1\" in\ndescribe) echo '{\"api\":1,\"name\":\"Mock\",\"fields\":{}}' ;;\n*) echo '{\"error\":{\"code\":\"unsupported\"}}'; exit 3 ;;\nesac\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": "Mock", "fields": {}, "use_for_heavy_jobs": true }));
    let node_id = NodeId::parse("nod_01JD0000000000000000000051").unwrap();
    let key = "the-key-of-the-node";
    member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
    let (node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    World { _scratch: scratch, hub, member, node, calls: 0 }
}

impl World {
    /// Starts `thread` with a message, its turn under way.
    async fn opened(&mut self, thread: &str) -> ThreadId {
        let id = thread_id(thread);
        self.member.done("thread.send", json!({ "thread": thread, "text": "Begin" }));
        let turn = self
            .node
            .until("the thread's turn", |frame| match frame {
                HubFrame::StartTurn(turn) if turn.thread == id => Some(turn.id.clone()),
                _ => None,
            })
            .await;
        self.node.applied(&turn).await;
        id
    }

    /// `thread`'s `job_start` of its own job in `sandbox`: its answer.
    async fn job(&mut self, thread: &ThreadId, sandbox: Value) -> Value {
        self.calls += 1;
        let call = format!("job-{}", self.calls);
        let arguments = json!({ "thread": thread, "command": "make", "sandbox": sandbox });
        self.node.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.clone(), thread: thread.clone(), tool: "job_start".into(), arguments, at: now_ms() })).await;
        let result = self
            .node
            .until("the tool's result", |frame| match frame {
                HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
                _ => None,
            })
            .await;
        assert_eq!(result.error, None, "{call}");
        serde_json::from_str(&result.content).expect("a tool's answer is JSON")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_asked_sandbox_job_is_answered_with_why_and_where_it_went() {
    let mut w = start("tools-job-asked-why").await;
    let pull = |to: &str| json!({ "upload": false, "pull": { "paths": ["out"], "to": to } });

    // Outside projects: the owner's Inbox.
    let home = w.member.created("thread.create", json!({ "title": "At home", "harness": "a-harness", "folder": "/srv/guide" }));
    let home = w.opened(&home).await;
    // One that runs unasked says nothing of it.
    let answer = w.job(&home, pull("/srv/guide/out")).await;
    assert_eq!(answer["output"]["kind"], "created", "{answer}");
    assert!(answer.get("note").is_none(), "{answer}");
    // Its turn is on the member's own word, which would start any job he may:
    // with approvals that ask first, he is asked.
    w.member.done("workspace.set_asks_first", json!({ "asks_first": "commands" }));
    let answer = w.job(&home, pull("/tmp/out")).await;
    assert_eq!(answer["output"]["kind"], "raised", "{answer}");
    assert_eq!(answer["note"], format!("Sent to Inbox for approval: pull destination `/tmp/out` is outside this thread's unasked write roots (`~/.pill/node/threads/{home}`, working folder `/srv/guide`)."), "{answer}");

    // A project's worker: its Hive, which decides jobs only while its own
    // approvals ask nothing first.
    w.member.done("workspace.set_asks_first", json!({ "asks_first": "nothing" }));
    let (project, _) = w.member.project_with("Work", json!({ "harness": "a-harness" }));
    let roles = w.member.get("rows", json!({ "kind": "role" }));
    let role = roles.as_array().unwrap().iter().map(|row| &row["row"]).find(|row| row["scope"]["project"] == project.as_str() && row["project_role"] == "workhorse").unwrap()["id"].as_str().unwrap().to_owned();
    w.member.done("role.update", json!({ "role": role, "harness": "a-harness", "asks_first": "commands" }));
    let hive = w.member.created("thread.create", json!({ "project": project, "title": "Hive", "harness": "a-harness" }));
    let create: ThreadCreate = serde_json::from_value(json!({ "project": project, "title": "Worker", "role": role })).unwrap();
    let made = w.hub.record.apply(Envelope::new("worker", Actor::Thread { thread: thread_id(&hive) }, Command::ThreadCreate(create))).await.unwrap();
    let Output::Created { row } = made.output else { panic!("{:?}", made.output) };
    let worker = w.opened(&row.id).await;
    let answer = w.job(&worker, json!({ "upload": false })).await;
    assert!(answer["output"]["ask"]["for_hive"].is_string(), "{answer}");
    assert_eq!(answer["note"], "Sent to Hive for approval: this thread's approval policy requires asking before running sandbox jobs.", "{answer}");
}
