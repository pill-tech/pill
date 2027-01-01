//! `job_start` of a job that is asked first (in a sandbox, on another machine
//! or on the thread's own), through the hub with a stand-in node: its
//! answer's `note` says why, and whether it went to the owner's Inbox or to
//! the thread's Hive, so the thread can start it again another way. A job
//! that runs unasked carries none. (An ask that is held or not open carries
//! none either: `tools`' own unit test.)
//!
//! Run with `cargo test -p pill-hub --test tools job_asked_why::`.
//!
//! Unix only: its stand-in sandbox provider is a `/bin/sh` script.
#![cfg(unix)]

use crate::common;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::{Command, ThreadCreate};
use pill_proto::wire::{HubFrame, NodeFrame, ToolCallFrame, ToolResult};
use pill_proto::{Actor, Envelope, NodeId, Output, ThreadId};
use serde_json::{json, Value};

pub(super) struct World {
    _scratch: Scratch,
    hub: Hub,
    pub(super) member: Client,
    node: StandIn,
    calls: usize,
}

pub(super) async fn start(name: &str) -> World {
    start_offering(name, None).await
}

/// As [`start`], on a hub told by name which unfinished parts to offer.
async fn start_offering(name: &str, features: Option<&str>) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.features_override = features.map(str::to_owned);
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
    pub(super) async fn opened(&mut self, thread: &str) -> ThreadId {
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
        self.job_start(thread, json!({ "thread": thread, "command": "make", "sandbox": sandbox })).await
    }

    /// `thread`'s `job_start` with `arguments`: its answer.
    pub(super) async fn job_start(&mut self, thread: &ThreadId, arguments: Value) -> Value {
        let result = self.job_start_told(thread, arguments).await;
        assert_eq!(result.error, None, "{}", result.call);
        serde_json::from_str(&result.content).expect("a tool's answer is JSON")
    }

    /// As [`World::job_start`], refused or not.
    async fn job_start_told(&mut self, thread: &ThreadId, arguments: Value) -> ToolResult {
        self.calls += 1;
        let call = format!("job-{}", self.calls);
        self.node.send(&NodeFrame::ToolCall(ToolCallFrame { call: call.clone(), thread: thread.clone(), tool: "job_start".into(), arguments, at: now_ms() })).await;
        self.node
            .until("the tool's result", |frame| match frame {
                HubFrame::ToolResult(result) if result.call == call => Some(result.clone()),
                _ => None,
            })
            .await
    }
}

/// While Windows and Android sandboxes are unfinished, a job on either is
/// refused by a hub that does not offer them, a member's as a thread's, and
/// no word of it names a switch no screen has; one told to offer them weighs
/// it as any other. Linux and macOS are as they were on both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_windows_or_android_job_waits_for_the_hub_to_offer_them() {
    for (features, offers) in [(None, false), (Some("sandbox_screens"), true)] {
        let mut w = start_offering(&format!("tools-job-os-{offers}"), features).await;
        let home = w.member.created("thread.create", json!({ "title": "At home", "harness": "a-harness", "folder": "/srv/guide" }));
        let home = w.opened(&home).await;
        for os in ["windows", "Android"] {
            let asked = json!({ "thread": home, "command": "make", "sandbox": { "upload": false, "os": os } });
            let told = w.job_start_told(&home, asked.clone()).await;
            let told = told.error.unwrap_or_else(|| panic!("{os}: the mock has none: {}", told.content));
            let member = w.member.cmd("job.start", asked).unwrap_err().to_string();
            for why in [told, member] {
                assert_eq!(why.contains(pill_hub::way_in::JOB_OS_NOT_OFFERED), !offers, "{os}: {why}");
                assert_eq!(why.contains("no heavy-job sandbox provider"), offers, "{os}: {why}");
                assert!(!why.contains("Allow Windows"), "{os}: {why}");
            }
        }
        let mac = w.job_start_told(&home, json!({ "thread": home, "command": "make", "sandbox": { "upload": false, "os": "macos" } })).await;
        assert!(mac.error.as_ref().is_some_and(|why| why.contains("Allow macOS")), "as before: {:?}", mac.error);
        let answer = w.job(&home, json!({ "upload": false, "os": "linux" })).await;
        assert_eq!(answer["output"]["kind"], "created", "{answer}");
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

/// A job on a machine asked first says why too: on another, and on the
/// thread's own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_asked_job_on_a_machine_is_answered_with_why() {
    let mut w = start("tools-machine-job-asked-why").await;
    let studio = NodeId::parse("nod_01JD0000000000000000000052").unwrap();
    w.member.done("node.pair", json!({ "id": studio, "name": "Studio", "public_key": pill_hub::keys::digest("the-key-of-the-studio") }));
    w.member.done("workspace.set_asks_first", json!({ "asks_first": "commands" }));
    let home = w.member.created("thread.create", json!({ "title": "At home", "harness": "a-harness" }));
    let home = w.opened(&home).await;
    let answer = w.job_start(&home, json!({ "command": "ps", "node": studio })).await;
    assert_eq!(answer["output"]["kind"], "raised", "{answer}");
    assert_eq!(answer["note"], "Sent to Inbox for approval: no active standing approval covers remote commands on this machine for this scope (the member answering Always allows future commands).", "{answer}");
    let answer = w.job_start(&home, json!({ "command": "make" })).await;
    assert_eq!(answer["output"]["kind"], "raised", "{answer}");
    assert_eq!(answer["note"], "Sent to Inbox for approval: approvals for this thread ask before running commands.", "{answer}");
}
