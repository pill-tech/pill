//! A job's output read through `job.output` after the hub restarted on the
//! same data folder: a job that ended reads as it did, from any byte; one
//! that printed nothing reads empty; one that ran when the hub stopped
//! reads what it printed until then, running still while its node may come
//! back to it and failed once the node is back without it. None reads as `gone`. Where in Git a
//! sandbox job's folder was packed from (P0-B.1) is said after the restart
//! too, and once its output is let go, from its receipt. A read capped by
//! `max_bytes`, from the `tail` or filtered by `grep` answers alike from
//! memory and, after the restart, from the disk.
//!
//! Run with `cargo test -p pill-hub --test restarts job_output_restart::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::job_output::JobOutputStore;
use pill_hub::job_receipts::{Receipt, ReceiptKey};
use pill_proto::sandbox_jobs::PackGit;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::wire::{HubFrame, JobOut, JobOutKind, JobStream, NodeFrame, StartTurn};
use pill_proto::{IdGen, JobId, NodeId, ThreadId};
use serde_json::{json, Value};

const NODE_KEY: &str = "the-key-this-node-was-given";

/// A thread of the project, started on the node, so its jobs run there.
async fn worker(client: &mut Client, node: &mut StandIn, project: &str) -> ThreadId {
    let thread = client.created("thread.create", json!({ "title": "Builder", "project": project, "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Build it" }));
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

/// A job of the thread, sent to the node: its id.
async fn job_on(member: &mut Client, node: &mut StandIn, thread: &ThreadId, command: &str) -> JobId {
    let job = JobId::parse(&member.created("job.start", json!({ "thread": thread, "command": command }))).unwrap();
    node.until("the job, sent", |frame| matches!(frame, HubFrame::RunJob(run) if run.job == job).then_some(())).await;
    job
}

async fn says(node: &mut StandIn, job: &JobId, outs: Vec<JobOutKind>) {
    for out in outs {
        node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out })).await;
    }
}

fn printed(stream: JobStream, text: &str) -> JobOutKind {
    JobOutKind::Printed { stream, text: text.to_owned() }
}

/// `job.output` as the member reads it.
fn output(member: &mut Client, job: &JobId, after: u64) -> Value {
    let answer = member.ask(json!({ "do": "read", "name": "job.output", "args": { "job": job, "after": after } }));
    assert_eq!(answer["ok"], true, "{answer}");
    answer["result"].clone()
}

/// What `job.output` gives of the output itself.
fn printed_part(read: &Value) -> Value {
    json!({ "chunks": read["chunks"], "next": read["next"], "end": read["end"], "dropped": read["dropped"], "gone": read.get("gone") })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_jobs_output_is_read_after_the_hub_restarts() {
    let scratch = Scratch::new("job-output-restart");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let config = Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(NODE_KEY) }));
    member.harness("a-harness");
    let (project, _) = member.project_with("Builds", json!({ "harness": "a-harness" }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY).await;
    let me = worker(&mut member, &mut node, &project).await;

    // One that ended well, one that failed, one that printed nothing.
    let done = job_on(&mut member, &mut node, &me, "cargo build").await;
    says(&mut node, &done, vec![JobOutKind::Started, printed(JobStream::Stdout, "Compiling pill\n"), printed(JobStream::Stderr, "warning: unused\n"), printed(JobStream::Stdout, "Finished\n"), JobOutKind::Ended { exit_code: Some(0), stopped: false }]).await;
    let failed = job_on(&mut member, &mut node, &me, "cargo test").await;
    says(&mut node, &failed, vec![JobOutKind::Started, printed(JobStream::Stderr, "test failed\n"), JobOutKind::Ended { exit_code: Some(101), stopped: false }]).await;
    let quiet = job_on(&mut member, &mut node, &me, "true").await;
    says(&mut node, &quiet, vec![JobOutKind::Started, JobOutKind::Ended { exit_code: Some(0), stopped: false }]).await;
    for (job, state) in [(&done, "done"), (&failed, "failed"), (&quiet, "done")] {
        wait("the job's end", SOON, || (output(&mut member, job, 0)["state"] == state).then_some(()));
    }
    // One that runs when the hub stops, its output written as it printed.
    let running = job_on(&mut member, &mut node, &me, "cargo build --release").await;
    says(&mut node, &running, vec![JobOutKind::Started, printed(JobStream::Stdout, "half way\n")]).await;
    let store = JobOutputStore::open(&config.job_output_path()).unwrap();
    wait("the running job's output on disk", SOON, || store.stands(running.as_str()).unwrap().filter(|s| s.total_end == 9 && !s.ended));

    // Where in Git `done`'s folder was packed from, as a sandbox job's is
    // kept with its output; and `failed`'s on its receipt alone.
    const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
    const TREE: &str = "89abcdef0123456789abcdef0123456789abcdef";
    {
        let conn = rusqlite::Connection::open(config.job_output_path()).unwrap();
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        let set = conn.execute("UPDATE job_output_meta SET git_head = ?1, git_tree = ?2, git_dirty = 1 WHERE job_id = ?3", rusqlite::params![HEAD, TREE, done.as_str()]).unwrap();
        assert_eq!(set, 1);
    }
    let receipt = Receipt {
        job: failed.to_string(),
        key: ReceiptKey { scope: project.clone(), tree: "t1-x".into(), command: "cargo test".into(), env: "auto|default".into() },
        exit_code: 101,
        finished_at_ms: now_ms(),
        output_bytes: 12,
        summary_tail: "test failed\n".into(),
        reused_of: None,
        git: Some(PackGit { head: None, tree: None, dirty: true, dirty_paths: Vec::new() }),
    };
    store.put_receipt(&receipt).unwrap();

    let asked = [(&done, 0), (&done, 15), (&done, 40), (&failed, 0), (&failed, 5), (&quiet, 0)];
    let before: Vec<Value> = asked.iter().map(|(job, after)| printed_part(&output(&mut member, job, *after))).collect();
    assert_eq!(before[0]["end"], 40, "{}", before[0]);

    // The hub stops and starts again on the same folder.
    node.close().await;
    drop(member);
    hub.stop().await;
    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    let after: Vec<Value> = asked.iter().map(|(job, after)| printed_part(&output(&mut member, job, *after))).collect();
    assert_eq!(after, before, "read the same after the restart");
    let read = output(&mut member, &done, 0);
    assert_eq!(read["chunks"], json!([{ "stream": "stdout", "text": "Compiling pill\n" }, { "stream": "stderr", "text": "warning: unused\n" }, { "stream": "stdout", "text": "Finished\n" }]), "{read}");
    assert_eq!((read["state"].as_str(), read["exit_code"].as_i64(), read.get("gone")), (Some("done"), Some(0), None), "{read}");
    let read = output(&mut member, &failed, 0);
    assert_eq!((read["state"].as_str(), read["exit_code"].as_i64(), read["chunks"][0]["text"].as_str()), (Some("failed"), Some(101), Some("test failed\n")), "{read}");
    assert_eq!(read.get("gone"), None, "{read}");
    let read = output(&mut member, &quiet, 0);
    assert_eq!(printed_part(&read), json!({ "chunks": [], "next": 0, "end": 0, "dropped": false, "gone": null }), "{read}");
    assert_eq!(read["state"], "done", "{read}");
    // The one that ran: its node, not back yet, may run it still, so it
    // runs on, its output until then kept and open on disk.
    let half = json!({ "chunks": [{ "stream": "stdout", "text": "half way\n" }], "next": 9, "end": 9, "dropped": false, "gone": null });
    let read = output(&mut member, &running, 0);
    assert_eq!((read["state"].as_str(), printed_part(&read)), (Some("running"), half.clone()), "{read}");
    assert!(!store.stands(running.as_str()).unwrap().unwrap().ended, "open on disk");
    // Its node back without it: failed at once, its output kept, ended on
    // disk.
    let (node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY).await;
    let read = wait("the job its node lost, failed", Duration::from_secs(10), || Some(output(&mut member, &running, 0)).filter(|read| read["state"] == "failed"));
    assert_eq!(printed_part(&read), half, "{read}");
    let stands = store.stands(running.as_str()).unwrap().unwrap();
    assert!(stands.ended && stands.ended_at_ms.is_some() && stands.total_end == 9, "{stands:?}");
    node.close().await;

    // Where in Git it was packed from: read from the disk after the restart.
    let read = output(&mut member, &done, 0);
    assert_eq!((read["git_head"].as_str(), read["git_tree"].as_str(), read["git_dirty"].as_bool()), (Some(HEAD), Some(TREE), Some(true)), "{read}");
    // None kept: none said.
    let read = output(&mut member, &quiet, 0);
    assert!(["git_head", "git_tree", "git_dirty"].iter().all(|k| read.get(k).is_none()), "{read}");
    // Its output let go, its receipt kept: said from the receipt (an unborn
    // HEAD: whether it was dirty alone).
    let read = output(&mut member, &failed, 0);
    assert!(read.get("git_dirty").is_none(), "its output still kept says none of its own: {read}");
    let conn = rusqlite::Connection::open(config.job_output_path()).unwrap();
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(conn.execute("DELETE FROM job_output_meta WHERE job_id = ?1", [failed.as_str()]).unwrap(), 1);
    let read = output(&mut member, &failed, 0);
    assert_eq!((read["gone"].as_bool(), read["git_dirty"].as_bool(), read.get("git_head")), (Some(true), Some(true), None), "{read}");
    hub.stop().await;
}

/// A hub told to restart writes what a running job printed last before it
/// goes: the hub that comes back reads on from where a reader had read,
/// nothing missed. A last word with nothing after it is written too, and a
/// key it had half of is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_that_restarts_in_order_loses_nothing_a_running_job_printed() {
    let scratch = Scratch::new("job-output-drain");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let config = Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(NODE_KEY) }));
    member.harness("a-harness");
    let (project, _) = member.project_with("Builds", json!({ "harness": "a-harness" }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY).await;
    let me = worker(&mut member, &mut node, &project).await;
    let job = job_on(&mut member, &mut node, &me, "cargo build").await;
    // The first print is written at once; the next, small and right after
    // it, would wait two seconds for its turn.
    says(&mut node, &job, vec![JobOutKind::Started, printed(JobStream::Stdout, "one\n")]).await;
    let store = JobOutputStore::open(&config.job_output_path()).unwrap();
    wait("the first print on disk", SOON, || store.stands(job.as_str()).unwrap().filter(|s| s.total_end == 4));
    let served = job_on(&mut member, &mut node, &me, "npm run dev").await;
    // Sent, and the hub told to restart at once: taken in as it drains.
    says(&mut node, &job, vec![printed(JobStream::Stdout, "two\n")]).await;
    says(&mut node, &served, vec![JobOutKind::Started, printed(JobStream::Stdout, "Serving on http://localhost:3000"), printed(JobStream::Stderr, "env ASCII_TOKEN=opaque-")]).await;
    drop(member);
    let node_side = async {
        while node.next(Duration::from_secs(10)).await.is_ok() {}
        node.close().await;
    };
    let (flushed, ()) = tokio::join!(hub.drain_for_restart(Duration::from_secs(10)), node_side);
    assert!(flushed, "written within the drain");

    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let read = output(&mut member, &job, 4);
    assert_eq!(read["state"], "running", "{read}");
    assert_eq!(printed_part(&read), json!({ "chunks": [{ "stream": "stdout", "text": "two\n" }], "next": 8, "end": 8, "dropped": false, "gone": null }), "{read}");
    let read = output(&mut member, &served, 0);
    let mut said: Vec<(&str, String)> = Vec::new();
    for chunk in read["chunks"].as_array().unwrap() {
        let (stream, text) = (chunk["stream"].as_str().unwrap(), chunk["text"].as_str().unwrap());
        match said.iter_mut().find(|(of, _)| *of == stream) {
            Some((_, all)) => all.push_str(text),
            None => said.push((stream, text.to_owned())),
        }
    }
    said.sort();
    assert_eq!(said, [("stderr", "env ASCII_TOKEN=[redacted]".to_owned()), ("stdout", "Serving on http://localhost:3000".to_owned())], "{read}");
    drop(member);
    hub.stop().await;
}

/// `job.output` with `args` (the job added), as the member reads it.
fn read_with(member: &mut Client, job: &JobId, mut args: Value) -> Value {
    args["job"] = json!(job);
    let answer = member.ask(json!({ "do": "read", "name": "job.output", "args": args }));
    assert_eq!(answer["ok"], true, "{args}: {answer}");
    answer["result"].clone()
}

/// The whole refusal of a read asked with `args`.
fn refused_with(member: &mut Client, args: Value) -> String {
    let answer = member.ask(json!({ "do": "read", "name": "job.output", "args": args }));
    assert_ne!(answer["ok"], true, "{args} was not refused: {answer}");
    answer.to_string()
}

/// What a read gives of the output, with `truncated` when it has one.
fn part_with_truncated(read: &Value) -> Value {
    let mut part = printed_part(read);
    part["truncated"] = read.get("truncated").cloned().unwrap_or(Value::Null);
    part
}

/// Every page of a `grep` read from the head, reading on from `next`
/// while one says `truncated`.
fn grep_pages(member: &mut Client, job: &JobId, grep: &str, max_bytes: u32) -> Vec<Value> {
    let mut pages = Vec::new();
    let mut after = 0;
    for _ in 0..20 {
        let page = part_with_truncated(&read_with(member, job, json!({ "grep": grep, "max_bytes": max_bytes, "after": after })));
        let more = page["truncated"] == true;
        after = page["next"].as_u64().unwrap();
        pages.push(page);
        if !more {
            return pages;
        }
    }
    panic!("{grep}: never read to its end: {pages:?}");
}

/// `max_bytes`, `from: "tail"` and `grep` read the same from memory and,
/// after the hub restarted, from the disk; a line printed across chunks
/// is matched as one; arguments that cannot be read together are refused
/// before any job is looked up; a job asked for and not yet started, and
/// one whose output was let go, say nothing was cut.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn job_output_options_read_alike_from_memory_and_after_a_restart() {
    let scratch = Scratch::new("job-output-options");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let config = Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(NODE_KEY) }));
    member.harness("a-harness");
    let (project, _) = member.project_with("Builds", json!({ "harness": "a-harness" }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY).await;
    let me = worker(&mut member, &mut node, &project).await;

    // "FAILED" is printed across two chunks of stdout.
    let job = job_on(&mut member, &mut node, &me, "cargo test").await;
    says(
        &mut node,
        &job,
        vec![
            JobOutKind::Started,
            printed(JobStream::Stdout, "running 3 tests\ntest a ... ok\ntest b ... FAI"),
            printed(JobStream::Stdout, "LED\n"),
            printed(JobStream::Stderr, "error: b failed\n"),
            printed(JobStream::Stdout, "test c ... ok\n"),
            printed(JobStream::Stdout, "test result: FAILED. 2 passed; 1 failed\n"),
            JobOutKind::Ended { exit_code: Some(101), stopped: false },
        ],
    )
    .await;
    wait("the job's end", SOON, || (output(&mut member, &job, 0)["state"] == "failed").then_some(()));
    let store = JobOutputStore::open(&config.job_output_path()).unwrap();
    wait("the job's output on disk", SOON, || store.stands(job.as_str()).unwrap().filter(|s| s.total_end == 118 && s.ended));

    let asked = [
        json!({ "max_bytes": 10 }),
        json!({ "after": 10, "max_bytes": 10 }),
        json!({ "after": 40, "max_bytes": 1 }),
        json!({ "from": "tail", "max_bytes": 9 }),
        json!({ "from": "tail", "max_bytes": 60 }),
        json!({ "grep": "FAILED" }),
        json!({ "grep": "failed" }),
        json!({ "grep": "^test [a-c] \\.\\.\\. ok$", "regex": true }),
        json!({ "grep": "test", "from": "tail", "max_bytes": 20 }),
        json!({ "grep": "nothing like it" }),
    ];
    let before: Vec<Value> = asked.iter().map(|args| part_with_truncated(&read_with(&mut member, &job, args.clone()))).collect();
    let pages_before = grep_pages(&mut member, &job, "test", 20);

    // From memory, as asked.
    assert_eq!(before[0]["chunks"], json!([{ "stream": "stdout", "text": "running 3 " }]), "{}", before[0]);
    assert_eq!((before[0]["next"].as_u64(), before[0]["end"].as_u64(), before[0]["truncated"].is_null()), (Some(10), Some(118), true), "{}", before[0]);
    assert_eq!(before[3], json!({ "chunks": [{ "stream": "stdout", "text": "1 failed\n" }], "next": 118, "end": 118, "dropped": false, "gone": null, "truncated": null }));
    assert_eq!(before[5]["chunks"], json!([{ "stream": "stdout", "text": "test b ... FAILED\ntest result: FAILED. 2 passed; 1 failed\n" }]), "{}", before[5]);
    assert_eq!(before[5]["truncated"], false);
    assert_eq!(
        before[6]["chunks"],
        json!([{ "stream": "stdout", "text": "test b ... FAILED\n" }, { "stream": "stderr", "text": "error: b failed\n" }, { "stream": "stdout", "text": "test result: FAILED. 2 passed; 1 failed\n" }]),
        "{}",
        before[6]
    );
    assert_eq!(before[7]["chunks"], json!([{ "stream": "stdout", "text": "test a ... ok\ntest c ... ok\n" }]), "{}", before[7]);
    assert_eq!(before[9], json!({ "chunks": [], "next": 118, "end": 118, "dropped": false, "gone": null, "truncated": false }));
    let paged: String = pages_before.iter().flat_map(|page| page["chunks"].as_array().unwrap().iter().map(|c| c["text"].as_str().unwrap().to_owned()).collect::<Vec<_>>()).collect();
    assert_eq!(paged, "running 3 tests\ntest a ... ok\ntest b ... FAILED\ntest c ... ok\ntest result: FAILED. 2 passed; 1 failed\n", "{pages_before:?}");
    assert!(pages_before.len() > 2, "{pages_before:?}");

    // Asked wrong: refused, whether the job is there or not.
    let ghost: JobId = IdGen::new().id(7);
    for (args, why) in [
        (json!({ "job": job, "max_bytes": 0 }), "`max_bytes` must be at least 1"),
        (json!({ "job": ghost, "max_bytes": 0 }), "`max_bytes` must be at least 1"),
        (json!({ "job": job, "from": "tail", "after": 3 }), "cannot be combined with `after`"),
        (json!({ "job": job, "grep": "" }), "`grep` must not be empty"),
        (json!({ "job": job, "grep": "x".repeat(1_025) }), "`grep` is too long"),
        (json!({ "job": job, "regex": true }), "`regex` requires `grep`"),
        (json!({ "job": job, "case_sensitive": true }), "`case_sensitive` requires `grep`"),
        (json!({ "job": ghost, "grep": "(", "regex": true }), "invalid `grep` regex"),
    ] {
        let said = refused_with(&mut member, args.clone());
        assert!(said.contains(why), "{args}: {said}");
        assert!(!said.contains("does not exist"), "{args}: checked before the job is looked up: {said}");
    }

    // The hub stops and starts again on the same folder.
    node.close().await;
    drop(member);
    hub.stop().await;
    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));

    let after: Vec<Value> = asked.iter().map(|args| part_with_truncated(&read_with(&mut member, &job, args.clone()))).collect();
    for ((args, from_memory), from_disk) in asked.iter().zip(&before).zip(&after) {
        assert_eq!(from_disk, from_memory, "{args}: read the same after the restart");
    }
    assert_eq!(grep_pages(&mut member, &job, "test", 20), pages_before);

    // Its output let go: `gone`, and with a `grep`, nothing cut.
    let conn = rusqlite::Connection::open(config.job_output_path()).unwrap();
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(conn.execute("DELETE FROM job_output_meta WHERE job_id = ?1", [job.as_str()]).unwrap(), 1);
    let read = read_with(&mut member, &job, json!({ "grep": "test" }));
    assert_eq!((read["gone"].as_bool(), read["truncated"].as_bool(), read["chunks"].clone()), (Some(true), Some(false), json!([])), "{read}");
    let read = read_with(&mut member, &job, json!({ "from": "tail" }));
    assert_eq!((read["gone"].as_bool(), read.get("truncated")), (Some(true), None), "{read}");
    hub.stop().await;
}
