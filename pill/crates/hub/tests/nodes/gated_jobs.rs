//! A thread's `job.start` asked of the member, end to end through the hub
//! (B59): the member's yes starts the job under the id kept in the ask,
//! the thread is told that id and reads the job's output by it; a no starts
//! nothing and names no job; a yes the hub cannot start tells the thread
//! the job did not start, so it never waits on one that does not exist.
//! The member's words never hold the job's id.
//!
//! Run with `cargo test -p pill-hub --test nodes gated_jobs::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::ThreadId;
use serde_json::{json, Value};

/// A client speaking as a thread, with the token the hub gave it.
fn as_thread(hub: &Hub, thread: &str, now: i64) -> Client {
    connect_thread(hub, &ThreadId::parse(thread).unwrap(), now)
}

/// A hub started on its own, with its owner's client.
async fn started(name: &str) -> (Scratch, Hub, Client, i64) {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    (scratch, hub, member, t0)
}

/// The ask a thread's call raised, and its one part.
fn raised(result: &Value) -> (String, String) {
    let ask = &result["output"]["ask"];
    let id = ask["id"].as_str().unwrap_or_else(|| panic!("no ask was raised: {result}")).to_owned();
    let part = ask["parts"][0]["id"].as_str().unwrap().to_owned();
    (id, part)
}

fn answer(member: &mut Client, ask: &str, part: &str, value: &str) -> Result<Value, Value> {
    member.cmd("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": value } }))
}

/// The job id kept in the ask's change.
fn kept_job(member: &mut Client, ask: &str) -> String {
    let row = member.ask_row(ask);
    row["parts"][0]["spec"]["of"]["command"]["args"]["id"].as_str().unwrap_or_else(|| panic!("no job id in the ask: {row}")).to_owned()
}

/// Everything the thread has been told of its asks and not yet taken: not
/// the wake its job's end queues (`job-ended:`), which names the job too.
fn told(member: &mut Client, thread: &str) -> String {
    let (row, _) = member.thread(thread);
    row["queued"]
        .as_array()
        .map(|queued| queued.iter().filter(|m| !m["id"].as_str().unwrap_or_default().starts_with(pill_record::JOB_ENDED_MSG)).filter_map(|m| m["text"].as_str()).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}

/// The `job-ended:` messages waiting in a thread's queue.
fn ended_messages(member: &mut Client, thread: &str) -> Vec<Value> {
    let (row, _) = member.thread(thread);
    row["queued"].as_array().cloned().unwrap_or_default().into_iter().filter(|m| m["id"].as_str().unwrap_or_default().starts_with(pill_record::JOB_ENDED_MSG)).collect()
}

/// A job started on a yes wakes the thread that asked once it ends (here
/// it fails at once: its thread is on no machine), with why; the thread
/// reading the ended job's output takes that wake back, so no turn is
/// spent on what it has read already.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approved_jobs_end_wakes_its_thread_and_reading_it_takes_the_wake_back() {
    let (_scratch, hub, mut member, t0) = started("gated-jobs-end-wake").await;
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Build", "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &thread, t0);
    let (ask, part) = raised(&worker.done("job.start", json!({ "thread": thread, "command": "cargo test --locked" })));
    let job = kept_job(&mut member, &ask);
    answer(&mut member, &ask, &part, "yes").unwrap_or_else(|refused| panic!("{refused}"));
    let mut waited = 0;
    let woken = loop {
        let found = ended_messages(&mut member, &thread);
        if !found.is_empty() || waited > 200 {
            break found;
        }
        waited += 1;
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(woken.len(), 1, "woken once when it ended");
    let text = woken[0]["text"].as_str().unwrap();
    assert!(text.contains(&job) && text.contains("failed") && text.contains("reason:"), "{text}");
    let out = read_job(&mut worker, &job);
    assert_eq!(out["result"]["state"], "failed", "{out}");
    // `job.output` notes the read off the record's writer path (detached),
    // so the wake is taken back once that note is made, not before the
    // read returns.
    wait("read once it ended, its wake is taken back", Duration::from_secs(5), || ended_messages(&mut member, &thread).is_empty().then_some(()));
}

/// A link's key in the command a thread asked to run is the member's to
/// see in the ask, never told back to a thread: not by `job.output` nor the
/// ask itself, waiting or answered, to the thread that asked or another, nor
/// by the Inbox's past, nor in the line that says it did not start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_links_key_in_an_asked_jobs_command_is_never_told_back() {
    let (_scratch, hub, mut member, t0) = started("gated-jobs-link-key").await;
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Build", "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &thread, t0);
    let command = "curl 'https://h/?_token=pv-s3cr3t-key-01&x=1'";
    let (ask, part) = raised(&worker.done("job.start", json!({ "thread": thread, "command": command })));
    let job = kept_job(&mut member, &ask);
    let peer = member.created("thread.create", json!({ "title": "Review", "harness": "a-harness" }));
    let mut peer = as_thread(&hub, &peer, t0);
    assert!(member.ask_row(&ask).to_string().contains("pv-s3cr3t-key-01"), "the member sees what runs on his yes");
    let ask_told = |client: &mut Client| {
        let out = client.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "asks", "id": ask, "state": "all", "view": "full" } }));
        assert_eq!(out["result"]["total"], 1, "the ask is seen: {out}");
        out["result"]["rows"][0].clone()
    };
    // The key itself is what is looked for: found by the member alone.
    let found_by_key = |client: &mut Client| {
        let out = client.ask(json!({ "do": "read", "name": "inbox.history", "args": { "query": "pv-s3cr3t-key-01" } }));
        out["result"]["total"].as_u64().unwrap_or_else(|| panic!("no history: {out}"))
    };
    let cut_for_threads = |member: &mut Client, worker: &mut Client, peer: &mut Client| {
        for client in [worker, peer] {
            let row = ask_told(client);
            assert_eq!(row["parts"][0]["spec"]["of"]["command"]["args"]["command"], "curl 'https://h/?_token=[redacted]&x=1'", "{row}");
            assert!(!row.to_string().contains("pv-s3cr3t-key-01"), "{row}");
            assert_eq!(found_by_key(client), 0);
        }
        assert_eq!(ask_told(member)["parts"][0]["spec"]["of"]["command"]["args"]["command"], command, "the member reads it whole");
        assert_eq!(found_by_key(member), 1);
    };
    cut_for_threads(&mut member, &mut worker, &mut peer);
    let out = read_job(&mut worker, &job);
    assert_eq!(out["result"]["command"], "curl 'https://h/?_token=[redacted]&x=1'", "{out}");
    assert!(!out.to_string().contains("pv-s3cr3t-key-01"), "{out}");
    answer(&mut member, &ask, &part, "yes").unwrap_or_else(|refused| panic!("{refused}"));
    wait("its end is told", Duration::from_secs(10), || (!ended_messages(&mut member, &thread).is_empty()).then_some(()));
    let said = format!("{} {:?}", told(&mut member, &thread), ended_messages(&mut member, &thread));
    assert!(said.contains("_token=[redacted]") && !said.contains("pv-s3cr3t-key-01"), "{said}");
    cut_for_threads(&mut member, &mut worker, &mut peer);
}

/// Wave 24A: a long command waiting on the member's yes is said back to a
/// thread by `job.output` cut, as a started job's is, and to the member whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_long_command_waiting_on_a_yes_is_told_a_thread_cut() {
    let (_scratch, hub, mut member, t0) = started("gated-jobs-long-command").await;
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Build", "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &thread, t0);
    let command = "echo \"one\" &&\n".repeat(500) + "true";
    let (ask, _) = raised(&worker.done("job.start", json!({ "thread": thread, "command": command })));
    let job = kept_job(&mut member, &ask);
    let out = read_job(&mut worker, &job)["result"].clone();
    let told = out["command"].as_str().unwrap_or_else(|| panic!("no command: {out}"));
    assert!(serde_json::to_string(told).unwrap().len() - 2 <= 256 && command.starts_with(told.strip_suffix('…').unwrap()), "{told}");
    assert_eq!((&out["state"], &out["command_truncated"]), (&json!("awaiting_approval"), &json!(true)), "{out}");
    let whole = read_job(&mut member, &job)["result"].clone();
    assert_eq!((&whole["command"], whole.get("command_truncated")), (&json!(command), None), "{whole}");
}

/// The line the thread was told that its job did not start.
fn not_started(words: &str) -> String {
    words.lines().rfind(|l| l.contains("did not start")).unwrap_or_else(|| panic!("not told it did not start: {words}")).to_owned()
}

/// A member's answer applied straight to the record, as if said just
/// before the hub stopped: the hub has not finished it.
async fn said_before_a_stop(hub: &Hub, owner: &str, ask: &str, part: &str, n: usize) {
    let answer: pill_proto::Command = serde_json::from_value(json!({ "name": "ask.answer", "args": { "ask": ask, "part": part, "value": { "kind": "yes" } } })).unwrap();
    let actor: pill_proto::Actor = serde_json::from_value(json!({ "kind": "member", "member": owner })).unwrap();
    hub.record.apply(pill_proto::Envelope::new(format!("before-stop-{n}"), actor, answer)).await.unwrap();
}

fn job_ids(member: &mut Client) -> Vec<String> {
    let rows = member.get("rows", json!({ "kind": "job" }));
    rows.as_array().cloned().unwrap_or_default().iter().filter_map(|row| row["row"]["id"].as_str().map(str::to_owned)).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_starts_the_job_under_the_id_the_thread_is_told() {
    let (_scratch, hub, mut member, t0) = started("gated-jobs-yes").await;
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Build", "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &thread, t0);

    // Asked, with no id given: one is kept in the ask, and never shown in
    // the member's words.
    let (ask, part) = raised(&worker.done("job.start", json!({ "thread": thread, "command": "cargo test --locked" })));
    let job = kept_job(&mut member, &ask);
    let row = member.ask_row(&ask);
    for words in [&row["title"], &row["parts"][0]["spec"]["before"], &row["parts"][0]["spec"]["after"]] {
        assert!(!words.to_string().contains("job_"), "an id in the member's words: {words}");
    }
    assert!(job_ids(&mut member).is_empty(), "a job was made before the yes");

    // His yes starts it under that id; the thread is told the id.
    let said = answer(&mut member, &ask, &part, "yes").unwrap_or_else(|refused| panic!("{refused}"));
    assert_eq!(said["output"]["kind"], "created", "{said}");
    assert_eq!(said["output"]["row"]["id"], job.as_str(), "{said}");
    assert_eq!(job_ids(&mut member), vec![job.clone()]);
    let words = told(&mut member, &thread);
    assert!(words.contains(&job) && words.contains("job_output"), "{words}");
    assert_eq!(words.matches(job.as_str()).count(), 1, "told more than once: {words}");
    assert!(!member.ask_row(&ask)["parts"][0]["answer"]["used"].is_null(), "the yes was not marked used");

    // The thread reads the job by that id.
    let out = worker.ask(json!({ "do": "read", "name": "job.output", "args": { "job": job } }));
    assert_eq!(out["ok"], true, "{out}");
    assert_eq!(out["result"]["job"], job.as_str(), "{out}");

    // An id the thread gives is let go of, never used: a job's id is the
    // record's to mint (#7197). The call is asked as one with none, and
    // says so (Hill-Climb Wave 5C); its `thread` left out is the caller's.
    let given = "job_01JZ0000000000000000000002";
    let ignored = worker.done("job.start", json!({ "id": given, "command": "cargo check" }));
    assert_eq!(ignored["id_ignored"], true, "{ignored}");
    let (again, _) = raised(&ignored);
    assert_ne!(kept_job(&mut member, &again), given);
    assert_eq!(job_ids(&mut member), vec![job.clone()]);
    assert!(!told(&mut member, &thread).contains(given));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_no_starts_nothing_and_a_yes_that_cannot_start_says_so() {
    let (_scratch, hub, mut member, t0) = started("gated-jobs-no").await;
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Build", "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &thread, t0);

    // A no: nothing made, no job named.
    let (ask, part) = raised(&worker.done("job.start", json!({ "thread": thread, "command": "cargo test" })));
    answer(&mut member, &ask, &part, "no").unwrap_or_else(|refused| panic!("{refused}"));
    assert!(job_ids(&mut member).is_empty());
    let words = told(&mut member, &thread);
    assert!(words.contains(": no") && !words.contains("job_"), "{words}");

    // A yes the hub cannot start (the id kept in the ask was taken since,
    // by a job of the member's): the member hears why, and the thread that
    // it did not start.
    let (ask, part) = raised(&worker.done("job.start", json!({ "thread": thread, "command": "cargo build" })));
    let taken = kept_job(&mut member, &ask);
    let taken = taken.as_str();
    member.done("job.start", json!({ "id": taken, "thread": thread, "command": "echo mine" }));
    let refused = answer(&mut member, &ask, &part, "yes").expect_err("a job under a taken id was started");
    assert!(!refused.to_string().contains(taken), "the member was shown the id: {refused}");
    assert!(refused.to_string().contains("The command was not run: that job id was already taken. The thread that asked was told."), "{refused}");
    assert!(!refused.to_string().contains("was kept"), "a spent yes was called kept: {refused}");
    let words = told(&mut member, &thread);
    let line = not_started(&words);
    assert!(line.contains("that job id was already taken") && !line.contains(taken), "the taken id was named as the thread's job: {line}");
    assert!(!member.ask_row(&ask)["parts"][0]["answer"]["used"].is_null(), "the yes that could not start is tried again unseen");
    assert_eq!(job_ids(&mut member).len(), 1, "only the member's own job is there");
}

/// Several job asks answered at once: each thread is told its own job's
/// id, never another's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn answered_together_each_thread_is_told_its_own_job() {
    let (_scratch, hub, mut member, t0) = started("gated-jobs-many").await;
    member.harness("a-harness");
    let first = member.created("thread.create", json!({ "title": "Build", "harness": "a-harness" }));
    let second = member.created("thread.create", json!({ "title": "Lint", "harness": "a-harness" }));
    let (ask_a, part_a) = raised(&as_thread(&hub, &first, t0).done("job.start", json!({ "thread": first, "command": "cargo build" })));
    let (ask_b, part_b) = raised(&as_thread(&hub, &second, t0).done("job.start", json!({ "thread": second, "command": "cargo clippy" })));
    let (job_a, job_b) = (kept_job(&mut member, &ask_a), kept_job(&mut member, &ask_b));
    let said = member.done("ask.answer_many", json!({ "answers": [
        { "ask": ask_a, "part": part_a, "value": { "kind": "yes" } },
        { "ask": ask_b, "part": part_b, "value": { "kind": "yes" } },
    ] }));
    assert_eq!(said["output"]["kind"], "several", "{said}");
    let mut made = job_ids(&mut member);
    made.sort();
    let mut want = vec![job_a.clone(), job_b.clone()];
    want.sort();
    assert_eq!(made, want);
    let (told_a, told_b) = (told(&mut member, &first), told(&mut member, &second));
    assert!(told_a.contains(&job_a) && !told_a.contains(&job_b), "{told_a}");
    assert!(told_b.contains(&job_b) && !told_b.contains(&job_a), "{told_b}");
}

/// Yeses left when the hub stopped, finished as it starts again: a job
/// whose id the ask kept starts under it, named to the thread once; one
/// whose id was taken meanwhile is refused, the member told by a notice
/// and the thread that it did not start and why; and an ask kept by an
/// older record (its job's id null, said yes to before the upgrade) starts
/// under an id the hub's start gives, which the thread is told: the
/// record reads it from that start as the hub sent it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_yes_left_when_the_hub_stopped_is_started_or_told() {
    let (_scratch, hub, mut member, t0) = started("gated-jobs-restart").await;
    member.harness("a-harness");
    let owner = member.get("rows", json!({ "kind": "member" }))[0]["row"]["id"].as_str().unwrap().to_owned();
    let kept_thread = member.created("thread.create", json!({ "title": "Build", "harness": "a-harness" }));
    let taken_thread = member.created("thread.create", json!({ "title": "Release", "harness": "a-harness" }));
    let legacy_thread = member.created("thread.create", json!({ "title": "Docs", "harness": "a-harness" }));

    let (kept_ask, kept_part) = raised(&as_thread(&hub, &kept_thread, t0).done("job.start", json!({ "thread": kept_thread, "command": "cargo test" })));
    let kept = kept_job(&mut member, &kept_ask);
    let (taken_ask, taken_part) = raised(&as_thread(&hub, &taken_thread, t0).done("job.start", json!({ "thread": taken_thread, "command": "cargo build --release" })));
    // Its kept id is taken by a job of the member's below.
    let taken = kept_job(&mut member, &taken_ask);
    let taken = taken.as_str();
    let (legacy_ask, legacy_part) = raised(&as_thread(&hub, &legacy_thread, t0).done("job.start", json!({ "thread": legacy_thread, "command": "mdbook build" })));
    let told_legacy = kept_job(&mut member, &legacy_ask);

    said_before_a_stop(&hub, &owner, &kept_ask, &kept_part, 0).await;
    said_before_a_stop(&hub, &owner, &taken_ask, &taken_part, 1).await;
    said_before_a_stop(&hub, &owner, &legacy_ask, &legacy_part, 2).await;
    // The taken id is another job's by the time the hub starts again.
    member.done("job.start", json!({ "id": taken, "thread": taken_thread, "command": "echo mine" }));
    // As an older record kept the legacy one: its job's id null, its yes
    // said before the id was kept.
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(10)).unwrap();
    raw.execute("UPDATE r_ask SET body = json_set(body, '$.parts[0].spec.of.command.args.id', NULL) WHERE id = ?", [legacy_ask.as_str()]).unwrap();
    drop(raw);
    assert!(member.ask_row(&legacy_ask)["parts"][0]["spec"]["of"]["command"]["args"]["id"].is_null());
    assert_eq!(job_ids(&mut member), vec![taken.to_owned()]);

    let left = hub.way.left_unfinished().await;
    let mut asks: Vec<String> = left.iter().map(|(ask, _, _)| ask.to_string()).collect();
    asks.sort();
    let mut want = vec![kept_ask.clone(), taken_ask.clone(), legacy_ask.clone()];
    want.sort();
    assert_eq!(asks, want);
    hub.way.finish_left(left).await;

    // (a) Started under the kept id, named to the thread once.
    let jobs = job_ids(&mut member);
    assert!(jobs.contains(&kept), "{jobs:?}");
    let words = told(&mut member, &kept_thread);
    assert_eq!(words.matches(kept.as_str()).count(), 1, "{words}");
    assert!(!words.contains("did not start"), "{words}");
    // (b) Refused: the member's notice, the thread told why, never the id.
    let notices = member.get("rows", json!({ "kind": "notice" })).to_string();
    assert!(notices.contains("could not be done after the hub restarted: that job id was already taken"), "{notices}");
    assert!(!notices.contains(taken), "{notices}");
    let line = not_started(&told(&mut member, &taken_thread));
    assert!(line.contains("the member's yes was refused after a restart: that job id was already taken"), "{line}");
    assert!(!line.contains(taken), "{line}");
    assert!(!member.ask_row(&taken_ask)["parts"][0]["answer"]["used"].is_null());
    // (c) Started under the id the hub's start gave, and told by it.
    let started_legacy: Vec<String> = job_ids(&mut member).into_iter().filter(|id| id != &kept && id != taken).collect();
    assert_eq!(started_legacy.len(), 1, "{started_legacy:?}");
    let legacy = &started_legacy[0];
    assert_ne!(legacy, &told_legacy);
    let words = told(&mut member, &legacy_thread);
    assert!(words.contains(&format!("started as `{legacy}`")), "{words}");
    for ask in [&kept_ask, &legacy_ask] {
        assert!(!member.ask_row(ask)["parts"][0]["answer"]["used"].is_null(), "{ask} was not marked used");
    }
    // Swept again, nothing more happens.
    hub.way.finish_interrupted().await;
    assert_eq!(job_ids(&mut member).len(), 3);
}

/// `job.output` as a thread reads it: its result, or the whole refusal.
fn read_job(client: &mut Client, job: &str) -> Value {
    client.ask(json!({ "do": "read", "name": "job.output", "args": { "job": job } }))
}

/// The words of a refused read.
fn refused(out: &Value) -> String {
    assert_ne!(out["ok"], true, "the read was not refused: {out}");
    out.to_string()
}

/// A job asked for and not yet answered reads as waiting on that ask, not
/// as no job (B82); one the member said no to, or an ask withdrawn, says it
/// did not start and why, naming the ask; one said yes to reads as the job.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_waiting_on_its_ask_reads_as_waiting_and_a_refused_one_says_why() {
    let (_scratch, hub, mut member, t0) = started("gated-jobs-waiting").await;
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Build", "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &thread, t0);

    // (a) Waiting on the member.
    let (ask, part) = raised(&worker.done("job.start", json!({ "thread": thread, "command": "cargo test --locked" })));
    let job = kept_job(&mut member, &ask);
    let out = read_job(&mut worker, &job);
    assert_eq!(out["ok"], true, "{out}");
    let got = &out["result"];
    assert_eq!(got["state"], "awaiting_approval", "{out}");
    assert_eq!(got["ask"], ask.as_str(), "{out}");
    assert_eq!(got["job"], job.as_str(), "{out}");
    assert_eq!(got["thread"], thread.as_str(), "{out}");
    assert_eq!(got["command"], "cargo test --locked", "{out}");
    assert_eq!(got["chunks"], json!([]), "{out}");
    assert_eq!(got["gone"], false, "{out}");
    assert!(got["exit_code"].is_null(), "{out}");
    assert_eq!(got["reason"], format!("awaiting approval on {ask}"), "{out}");
    // Read from a byte on, it says it is still there.
    let later = worker.ask(json!({ "do": "read", "name": "job.output", "args": { "job": job, "after": 7 } }));
    assert_eq!(later["result"]["next"], 7, "{later}");
    assert!(later["result"].get("truncated").is_none(), "no `grep`, no `truncated`: {later}");
    // Read with a `grep`: nothing printed, nothing cut; asked wrong, refused.
    let grepped = worker.ask(json!({ "do": "read", "name": "job.output", "args": { "job": job, "grep": "error", "max_bytes": 64 } }));
    assert_eq!((grepped["result"]["state"].as_str(), grepped["result"]["truncated"].as_bool(), grepped["result"]["chunks"].clone()), (Some("awaiting_approval"), Some(false), json!([])), "{grepped}");
    let tail = worker.ask(json!({ "do": "read", "name": "job.output", "args": { "job": job, "from": "tail" } }));
    assert_eq!(tail["result"]["state"], "awaiting_approval", "{tail}");
    assert!(refused(&worker.ask(json!({ "do": "read", "name": "job.output", "args": { "job": job, "from": "tail", "after": 7 } }))).contains("cannot be combined with `after`"));
    // The member reads it the same.
    assert_eq!(read_job(&mut member, &job)["result"]["state"], "awaiting_approval");

    // Said yes to: the job itself.
    answer(&mut member, &ask, &part, "yes").unwrap_or_else(|refused| panic!("{refused}"));
    let out = read_job(&mut worker, &job);
    assert_eq!(out["ok"], true, "{out}");
    assert!(out["result"]["ask"].is_null(), "a started job read as an ask: {out}");
    assert_ne!(out["result"]["state"], "awaiting_approval", "{out}");

    // (b) Said no to: it did not start, and why.
    let (ask, part) = raised(&worker.done("job.start", json!({ "thread": thread, "command": "cargo build" })));
    let job = kept_job(&mut member, &ask);
    answer(&mut member, &ask, &part, "no").unwrap_or_else(|refused| panic!("{refused}"));
    let words = refused(&read_job(&mut worker, &job));
    assert!(words.contains(&format!("job {job} did not start: approval ask {ask} was declined")), "{words}");
    assert!(!words.contains("does not exist"), "{words}");

    // Withdrawn: it did not start, and why.
    let (ask, _) = raised(&worker.done("job.start", json!({ "thread": thread, "command": "cargo doc" })));
    let job = kept_job(&mut member, &ask);
    worker.done("ask.withdraw", json!({ "ask": ask }));
    let words = refused(&read_job(&mut worker, &job));
    assert!(words.contains(&format!("job {job} did not start: approval ask {ask} was withdrawn")), "{words}");
    assert!(!words.contains("does not exist"), "{words}");

    // An id nothing asked for is still no job.
    let none = "job_01JZ0000000000000000000009";
    let words = refused(&read_job(&mut worker, none));
    assert!(words.contains(&format!("job {none} does not exist")), "{words}");
}

/// A thread reads (never stops) the jobs of a peer in its own project,
/// running or still waiting on their ask (B82). A thread of another open
/// project is told it may not read them; a thread in a sealed compartment,
/// or one outside it reading its jobs, is told only that there is no such
/// job, and never which ask holds it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_project_peer_reads_a_siblings_jobs_and_nothing_sealed_leaks() {
    let (_scratch, hub, mut member, t0) = started("gated-jobs-peers").await;
    member.harness("a-harness");
    // Each project's Hive (the member's own thread there) starts its
    // threads in a Worker role, which speaks for no other.
    let in_project = |member: &mut Client, project: &str, titles: &[&str]| -> Vec<String> {
        let role = member.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Worker", "harness": "a-harness" }));
        let hive = member.created("thread.create", json!({ "title": "Hive", "project": project }));
        let mut hive = as_thread(&hub, &hive, t0);
        titles.iter().map(|title| hive.created("thread.create", json!({ "title": title, "project": project, "role": role }))).collect()
    };
    let (launch, _) = member.project_with("Launch", json!({ "harness": "a-harness" }));
    let peers = in_project(&mut member, &launch, &["Build", "Lint"]);
    let (builder, linter) = (peers[0].clone(), peers[1].clone());
    let (other, _) = member.project_with("Other", json!({ "harness": "a-harness" }));
    let outsider = in_project(&mut member, &other, &["Elsewhere"]).remove(0);
    let (vault, _) = member.project_with("Vault", json!({ "harness": "a-harness" }));
    let compartment = member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": vault, "compartment": compartment }));
    let sealed = in_project(&mut member, &vault, &["Books"]).remove(0);
    for (thread, project) in [(&builder, &launch), (&linter, &launch), (&outsider, &other), (&sealed, &vault)] {
        let (row, _) = member.thread(thread);
        assert_eq!(row["project"], project.as_str(), "{row}");
        assert!(row["role"].is_string(), "not in the Worker role: {row}");
    }

    let mut as_builder = as_thread(&hub, &builder, t0);
    let mut as_linter = as_thread(&hub, &linter, t0);
    let mut as_outsider = as_thread(&hub, &outsider, t0);
    let mut as_sealed = as_thread(&hub, &sealed, t0);

    // A job of the builder's, and one it still waits to be told yes to.
    let running = "job_01JZ0000000000000000000011";
    member.done("job.start", json!({ "id": running, "thread": builder, "command": "cargo test" }));
    let (ask, _) = raised(&as_builder.done("job.start", json!({ "thread": builder, "command": "cargo clippy" })));
    let waiting = kept_job(&mut member, &ask);

    // (c) Its project peer reads both.
    let out = read_job(&mut as_linter, running);
    assert_eq!(out["ok"], true, "{out}");
    assert_eq!(out["result"]["job"], running, "{out}");
    assert_eq!(out["result"]["thread"], builder.as_str(), "{out}");
    let out = read_job(&mut as_linter, &waiting);
    assert_eq!(out["ok"], true, "{out}");
    assert_eq!(out["result"]["state"], "awaiting_approval", "{out}");
    assert_eq!(out["result"]["ask"], ask.as_str(), "{out}");

    // (e) But never stops one.
    let stop = as_linter.cmd("job.stop", json!({ "job": running })).expect_err("a peer stopped a sibling's job");
    assert!(!stop.to_string().contains("\"done\""), "{stop}");
    let row = member.get("rows", json!({ "kind": "job" }));
    let row = row.as_array().unwrap().iter().find(|r| r["row"]["id"] == running).unwrap().clone();
    assert_ne!(row["row"]["state"], "stopped", "{row}");

    // A thread of another open project sees the thread, and is told it may
    // not read its jobs.
    for job in [running, waiting.as_str()] {
        let words = refused(&read_job(&mut as_outsider, job));
        assert!(words.contains(&format!("not allowed to read job {job}")), "{words}");
        assert!(!words.contains(&ask), "{words}");
    }

    // (d) A sealed thread: no such job, and no word of the ask.
    for job in [running, waiting.as_str()] {
        let words = refused(&read_job(&mut as_sealed, job));
        assert!(words.contains(&format!("job {job} does not exist")), "{words}");
        assert!(!words.contains(&ask) && !words.contains("awaiting") && !words.contains("not allowed"), "{words}");
    }
    // Nor, from outside, of the sealed thread's jobs, started or asked.
    let kept = "job_01JZ0000000000000000000012";
    member.done("job.start", json!({ "id": kept, "thread": sealed, "command": "ledger close" }));
    let (sealed_ask, _) = raised(&as_sealed.done("job.start", json!({ "thread": sealed, "command": "ledger export" })));
    let sealed_waiting = kept_job(&mut member, &sealed_ask);
    for reader in [&mut as_builder, &mut as_outsider] {
        for job in [kept, sealed_waiting.as_str()] {
            let words = refused(&read_job(reader, job));
            assert!(words.contains(&format!("job {job} does not exist")), "{words}");
            assert!(!words.contains(&sealed_ask) && !words.contains("not allowed"), "{words}");
        }
    }
    // The sealed thread reads its own.
    assert_eq!(read_job(&mut as_sealed, &sealed_waiting)["result"]["state"], "awaiting_approval");
}

/// A job said yes to that the hub has not started yet reads as approved,
/// with its ask; one whose yes was used and started nothing (its thread
/// archived before the hub got to it) says it could not be started (B82).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_said_yes_to_reads_as_approved_until_the_hub_starts_it_or_cannot() {
    let (_scratch, hub, mut member, t0) = started("gated-jobs-approved").await;
    member.harness("a-harness");
    let owner = member.get("rows", json!({ "kind": "member" }))[0]["row"]["id"].as_str().unwrap().to_owned();
    let thread = member.created("thread.create", json!({ "title": "Build", "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &thread, t0);

    let (ask, part) = raised(&worker.done("job.start", json!({ "thread": thread, "command": "cargo test" })));
    let job = kept_job(&mut member, &ask);
    said_before_a_stop(&hub, &owner, &ask, &part, 0).await;
    assert!(member.ask_row(&ask)["parts"][0]["answer"]["used"].is_null());
    let out = read_job(&mut worker, &job);
    assert_eq!(out["ok"], true, "{out}");
    assert_eq!(out["result"]["state"], "approved", "{out}");
    assert_eq!(out["result"]["ask"], ask.as_str(), "{out}");
    assert_eq!(out["result"]["reason"], format!("approved on {ask}; the hub is starting it"), "{out}");

    // Its thread archived before the hub finished the yes: nothing starts.
    member.done("thread.archive", json!({ "thread": thread }));
    let left = hub.way.left_unfinished().await;
    hub.way.finish_left(left).await;
    assert!(job_ids(&mut member).is_empty(), "a job started for an archived thread");
    assert!(!member.ask_row(&ask)["parts"][0]["answer"]["used"].is_null(), "the yes was not marked used");
    let words = refused(&read_job(&mut member, &job));
    assert!(words.contains(&format!("job {job} did not start: approval ask {ask} was approved, but the job could not be started")), "{words}");
    assert!(!words.contains("does not exist"), "{words}");
}

/// A declined job's id is never asked again by its thread: the thread
/// names no job's id (#7197), so one it gives is let go of (Wave 5C) and
/// the new ask keeps an id of its own; the id still reads as the declined
/// ask.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_declined_jobs_id_is_never_asked_again_by_its_thread() {
    let (_scratch, hub, mut member, t0) = started("gated-jobs-again").await;
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Build", "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &thread, t0);
    let (first, part) = raised(&worker.done("job.start", json!({ "thread": thread, "command": "cargo build" })));
    let given = kept_job(&mut member, &first);
    answer(&mut member, &first, &part, "no").unwrap_or_else(|refused| panic!("{refused}"));
    assert!(refused(&read_job(&mut worker, &given)).contains("was declined"));
    let again = worker.done("job.start", json!({ "id": given, "thread": thread, "command": "cargo build -q" }));
    assert_eq!(again["id_ignored"], true, "{again}");
    let (again, _) = raised(&again);
    assert_ne!(again, first);
    assert_ne!(kept_job(&mut member, &again), given, "a declined id is never asked again");
    assert!(refused(&read_job(&mut worker, &given)).contains("was declined"));
    let (anew, _) = raised(&worker.done("job.start", json!({ "thread": thread, "command": "cargo build" })));
    assert_ne!(first, anew);
    assert_ne!(kept_job(&mut member, &anew), given);
}

/// Threads outside every project are no project's peers: one is refused
/// another's job as not allowed, never shown it (B82).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn threads_outside_projects_never_read_each_others_jobs() {
    let (_scratch, hub, mut member, t0) = started("gated-jobs-no-project").await;
    member.harness("a-harness");
    let mine = member.created("thread.create", json!({ "title": "Build", "harness": "a-harness" }));
    let theirs = member.created("thread.create", json!({ "title": "Notes", "harness": "a-harness" }));
    let mut as_mine = as_thread(&hub, &mine, t0);
    let mut as_theirs = as_thread(&hub, &theirs, t0);
    let running = "job_01JZ0000000000000000000031";
    member.done("job.start", json!({ "id": running, "thread": mine, "command": "cargo test" }));
    let (ask, _) = raised(&as_mine.done("job.start", json!({ "thread": mine, "command": "cargo doc" })));
    let waiting = kept_job(&mut member, &ask);
    for job in [running, waiting.as_str()] {
        let words = refused(&read_job(&mut as_theirs, job));
        assert!(words.contains(&format!("not allowed to read job {job}")), "{words}");
        assert!(!words.contains(&ask), "{words}");
        assert_eq!(read_job(&mut as_mine, job)["ok"], true, "its own thread is refused {job}");
    }
}

/// A sandbox provider's plugin that keeps each sandbox as a folder beside
/// itself, noting the order it made them in.
#[cfg(target_os = "linux")]
const MOCK_SANDBOX: &str = r#"#!/bin/sh
here=$(dirname "$0"); root="$here/boxes"; mkdir -p "$root"
c="$1"; shift
case "$c" in
describe) echo '{"api":1,"name":"Mock","fields":{}}' ;;
create) n="sb-$$"; mkdir "$root/$n"; echo "$n" >> "$here/made"; echo "{\"id\":\"$n\",\"state\":\"starting\"}" ;;
status) shift; if [ -d "$root/$1" ]; then echo "{\"id\":\"$1\",\"state\":\"running\"}"; else echo '{"error":{"code":"not_found"}}'; exit 1; fi ;;
exec) shift; id="$1"; shift; cd "$root/$id" || exit 1; exec "$@" ;;
destroy) shift; rm -rf "$root/$1"; echo "$1" >> "$here/destroyed"; echo "{\"id\":\"$1\",\"state\":\"destroyed\"}" ;;
*) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;

/// What a job printed, as one text.
#[cfg(target_os = "linux")]
fn job_text(client: &mut Client, job: &str) -> String {
    let out = read_job(client, job);
    out["result"]["chunks"].as_array().map(|c| c.iter().filter_map(|c| c["text"].as_str()).collect::<String>()).unwrap_or_default()
}

/// A thread's sandbox job the member said yes to while every slot was
/// taken waits its turn and runs once a slot is free, before a job that
/// came after it: the line is first come, first served, asks or not.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_approved_sandbox_job_waiting_for_a_slot_runs_before_later_ones() {
    use std::os::unix::fs::PermissionsExt;
    let (scratch, hub, mut member, t0) = started("gated-jobs-sandbox-slot").await;
    let plugin_dir = scratch.dir.join("plugin");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    let plugin = plugin_dir.join("pill-sandbox-mock");
    std::fs::write(&plugin, MOCK_SANDBOX).unwrap();
    std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": "Mock", "fields": {}, "use_for_heavy_jobs": true }));
    member.harness("a-harness");
    let thread = member.created("thread.create", json!({ "title": "Build", "harness": "a-harness" }));
    let mut worker = as_thread(&hub, &thread, t0);
    let job_state = |member: &mut Client, job: &str| -> String {
        let rows = member.get("rows", json!({ "kind": "job" }));
        rows.as_array().cloned().unwrap_or_default().iter().find(|r| r["row"]["id"] == job).map(|r| r["row"]["state"].as_str().unwrap_or_default().to_owned()).unwrap_or_default()
    };

    // Every slot taken, each job held open until the test lets it go (a
    // file it waits on), so one slot at a time comes free when the test says.
    // One provider runs its own cap at most, under the workspace's. Each is
    // another thread's, as one thread runs only its share of them at once.
    let slots = pill_hub::jobs::SANDBOX_JOBS_AT_ONCE.min(pill_proto::places::PROVIDER_JOBS_DEFAULT as usize);
    let gates: Vec<std::path::PathBuf> = (0..slots).map(|n| scratch.dir.join(format!("gate-{n}"))).collect();
    let busy: Vec<String> = gates
        .iter()
        .enumerate()
        .map(|(n, gate)| {
            std::fs::write(gate, "").unwrap();
            let command = format!("while [ -e '{}' ]; do sleep 0.05; done; echo busy {n}", gate.display());
            let other = member.created("thread.create", json!({ "title": format!("Busy {n}"), "harness": "a-harness" }));
            member.created("job.start", json!({ "thread": other, "command": command, "sandbox": { "upload": false } }))
        })
        .collect();
    for job in &busy {
        wait("a busy job to run", Duration::from_secs(60), || (job_state(&mut member, job) == "running").then_some(()));
    }
    // The thread's job, kept afterwards, is asked; the member says yes.
    let (ask, part) = raised(&worker.done("job.start", json!({ "thread": thread, "command": "echo approved", "sandbox": { "upload": false, "keep": true } })));
    let approved = answer(&mut member, &ask, &part, "yes").unwrap_or_else(|refused| panic!("{refused}"))["output"]["row"]["id"].as_str().unwrap().to_owned();
    wait("the approved job to wait for a slot", Duration::from_secs(20), || job_text(&mut member, &approved).contains("waiting for a free slot").then_some(()));
    // One that comes later, while it waits.
    let later = member.created("job.start", json!({ "thread": thread, "command": "echo later", "sandbox": { "upload": false } }));
    wait("the later job to wait behind it", Duration::from_secs(20), || job_text(&mut member, &later).contains("waiting for a free slot").then_some(()));
    // One slot comes free: the approved job takes it, and runs to its end
    // while every other slot stays taken (its slot then goes to the later).
    std::fs::remove_file(&gates[0]).unwrap();
    wait("the approved job to end", Duration::from_secs(60), || (job_state(&mut member, &approved) == "done").then_some(()));
    for gate in &gates[1..] {
        std::fs::remove_file(gate).unwrap();
    }
    for job in busy.iter().chain([&approved, &later]) {
        wait("every job to end", Duration::from_secs(120), || (job_state(&mut member, job) == "done").then_some(()));
    }
    let text = job_text(&mut member, &approved);
    assert!(text.contains("approved\n") && text.contains("0 waiting ahead of it") && text.contains("a slot is free after"), "{text}");
    let made_of = |text: &str| text.lines().find_map(|l| l.strip_prefix("sandbox: made ")).and_then(|l| l.split(' ').next()).unwrap_or_else(|| panic!("nothing made: {text}")).to_owned();
    let made: Vec<String> = std::fs::read_to_string(plugin_dir.join("made")).unwrap().lines().map(str::to_owned).collect();
    let at = |sandbox: &str| made.iter().position(|m| m == sandbox).unwrap();
    let later_text = job_text(&mut member, &later);
    assert!(later_text.contains("1 waiting ahead of it"), "{later_text}");
    assert!(at(&made_of(&text)) < at(&made_of(&later_text)), "the approved job ran first: {made:?}\n{text}\n{later_text}");
}
