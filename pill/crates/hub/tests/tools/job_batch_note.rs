//! `job_start` of a thread's fifth sandbox job and every one after, through
//! the hub with a stand-in node: its answer's `note` says to batch its checks
//! into one job, after what a wait for its end said. The job starts all the
//! same. Nothing is said of the first four, of a job on a machine, of a retry
//! given back, or of another thread's.
//!
//! Run with `cargo test -p pill-hub --test tools job_batch_note::`.
//!
//! Unix only: its stand-in sandbox provider is a `/bin/sh` script.
#![cfg(unix)]

use super::job_asked_why::start;
use serde_json::{json, Value};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fifth_sandbox_job_is_answered_with_how_to_batch() {
    let mut w = start("tools-job-batch-note").await;
    let mut threads = Vec::new();
    for title in ["Checks", "Beside it"] {
        let id = w.member.created("thread.create", json!({ "title": title, "harness": "a-harness", "folder": "/srv/guide" }));
        threads.push(w.opened(&id).await);
    }
    let (checks, beside) = (threads[0].clone(), threads[1].clone());
    // A sandbox job sends its thread's folder, which the stand-in node never
    // packs: it is active until the hub stops.
    let boxed = |n: usize| json!({ "command": format!("make check-{n}"), "sandbox": {} });
    let started = |answer: &Value| assert_eq!(answer["output"]["kind"], "created", "{answer}");
    let advice = |count: usize| {
        format!(
            "This thread has started {count} sandbox jobs. Batch lint, build, and tests into 1-2 compound `job_start` calls per revision (and inspect existing receipts with `job_find_verified`) instead of sequential micro-jobs that expire the 5m prompt cache."
        )
    };

    for n in 1..=4 {
        let answer = w.job_start(&checks, boxed(n)).await;
        started(&answer);
        assert!(answer.get("note").is_none(), "{n}: {answer}");
    }
    // A job on its own machine, its `sandbox` left out or null, is none.
    for (command, sandbox) in [("make lint", None), ("make fmt", Some(Value::Null))] {
        let mut args = json!({ "command": command });
        if let Some(sandbox) = sandbox {
            args["sandbox"] = sandbox;
        }
        let answer = w.job_start(&checks, args).await;
        started(&answer);
        assert!(answer.get("note").is_none(), "{answer}");
    }

    let fifth = w.job_start(&checks, boxed(5)).await;
    started(&fifth);
    assert_eq!(fifth["note"], json!(advice(5)), "{fifth}");
    // The same again, given back as a retry: no new job, no advice.
    let retried = w.job_start(&checks, boxed(5)).await;
    assert_eq!((&retried["output"], &retried["replayed"]), (&fifth["output"], &json!(true)), "{retried}");
    let note = retried["note"].as_str().unwrap();
    assert!(note.starts_with("Matched your identical job") && !note.contains("Batch lint"), "{note}");
    // Past the fifth, a job on its own machine still says nothing.
    let answer = w.job_start(&checks, json!({ "command": "make docs" })).await;
    started(&answer);
    assert!(answer.get("note").is_none(), "{answer}");
    // Waited on: after what the wait said, never in its place.
    let mut sixth = boxed(6);
    sixth["wait_ms"] = json!(5_000);
    let waited = w.job_start(&checks, sixth).await;
    started(&waited);
    assert_eq!(waited["status"], "still_running", "{waited}");
    let note = waited["note"].as_str().unwrap();
    assert!(note.starts_with("Still running in background") && note.ends_with(&advice(6)), "{note}");

    // Each thread's own count alone.
    let answer = w.job_start(&beside, boxed(1)).await;
    started(&answer);
    assert!(answer.get("note").is_none(), "{answer}");
}
