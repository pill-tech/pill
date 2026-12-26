//! Memory's shadow benchmark server (Gate 0): a hub started on a copy of a
//! workspace's folder, answering `recall.search` and `recall.ask` over a
//! socket of its own for an evaluation script, with Memory's answer written
//! by one chat model (`--synth-url`, `--synth-model`) and never a node's
//! harness. Optionally backfills the curated tier first
//! ([`pill_hub::recall_backfill`]).
//!
//! Only ever on a copy: the hub it starts writes the folder it is given.
//! It is started as a shadow ([`pill_hub::Config::shadow`]): the record,
//! keys, transcripts and the way in, and nothing else. A copy carries the
//! live hub's keys, so no channel, routine, relay, listener, sandbox sweep,
//! job sweep, pill-router sync or dispatch runs from it, and a move or a
//! demotion it holds changes none of its files.
//!
//! ```text
//! recall_bench --dir SHADOW --socket /tmp/recall-bench.sock \
//!     --synth-url http://127.0.0.1:8317/v1 [--synth-model claude-sonnet-5-5] \
//!     [--assist] [--refresh] [--enrich] [--most 500] [--at-once 2] [--gap-ms 500] \
//!     [--within-s N] [--report backfill.json] [--no-serve]
//! ```
//!
//! The socket takes one JSON line a connection,
//! `{"do": "read", "as": {"kind": "member", "member", "key"}, "name", "args"}`,
//! and answers one line: `{"ok": true, "result"}` or `{"ok": false, "error"}`.
//! `--assist` turns Memory's planner on (its deadline as
//! `PILL_RECALL_PLAN_WITHIN_MS` sets it); the planner and the enrichment
//! ask the same chat model (a router in front may send them elsewhere).
//! Prints `RECALL_BENCH_READY <socket>` once it answers.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pill_hub::decisions::{ChatFallback, Decider};
use pill_hub::recall_backfill::{backfill, BackfillOptions};
use pill_hub::registry::{read as registry_read, ReadWith};
use pill_hub::{Clock, Config, Hub, SystemClock};
use pill_proto::{Actor, MemberId};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;

struct Args {
    dir: PathBuf,
    socket: PathBuf,
    synth_url: String,
    synth_model: String,
    assist: bool,
    options: BackfillOptions,
    report: Option<PathBuf>,
    serve: bool,
}

fn args() -> Result<Args, String> {
    let mut given = std::env::args().skip(1);
    let mut out = Args {
        dir: PathBuf::new(),
        socket: PathBuf::from("/tmp/recall-bench.sock"),
        synth_url: String::new(),
        synth_model: "claude-sonnet-5-5".into(),
        assist: false,
        options: BackfillOptions { refresh: false, enrich: false, ..BackfillOptions::default() },
        report: None,
        serve: true,
    };
    let number = |v: Option<String>, name: &str| -> Result<u64, String> { v.ok_or(format!("{name} needs a value"))?.parse().map_err(|_| format!("{name} is not a number")) };
    while let Some(arg) = given.next() {
        match arg.as_str() {
            "--dir" => out.dir = given.next().ok_or("--dir needs a value")?.into(),
            "--socket" => out.socket = given.next().ok_or("--socket needs a value")?.into(),
            "--synth-url" => out.synth_url = given.next().ok_or("--synth-url needs a value")?,
            "--synth-model" => out.synth_model = given.next().ok_or("--synth-model needs a value")?,
            "--assist" => out.assist = true,
            "--refresh" => out.options.refresh = true,
            "--enrich" => out.options.enrich = true,
            "--most" => out.options.most = number(given.next(), "--most")? as usize,
            "--at-once" => out.options.at_once = number(given.next(), "--at-once")? as usize,
            "--gap-ms" => out.options.gap = Duration::from_millis(number(given.next(), "--gap-ms")?),
            "--within-s" => out.options.within = Some(Duration::from_secs(number(given.next(), "--within-s")?)),
            "--report" => out.report = Some(given.next().ok_or("--report needs a value")?.into()),
            "--no-serve" => out.serve = false,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if out.dir.as_os_str().is_empty() || out.synth_url.is_empty() {
        return Err("--dir and --synth-url are needed".into());
    }
    Ok(out)
}

#[tokio::main]
async fn main() {
    let args = match args() {
        Ok(args) => args,
        Err(why) => {
            eprintln!("recall_bench: {why}");
            std::process::exit(2);
        }
    };
    let mut config = Config::at(&args.dir);
    // The hub's own socket beside the folder's, never the benchmark's.
    config.socket = args.dir.join("hub-bench-internal.sock");
    // Nothing beside the record runs from the copy: it holds the live
    // hub's keys, channels, routines and sandboxes.
    config.shadow = true;
    let began = Instant::now();
    eprintln!("recall_bench: starting a hub on {} (schema steps run here) ...", args.dir.display());
    let hub = match Hub::start(config, Arc::new(SystemClock)).await {
        Ok(hub) => hub,
        Err(why) => {
            eprintln!("recall_bench: the hub did not start: {why}");
            std::process::exit(1);
        }
    };
    eprintln!("OPEN_HUB_MS={}", began.elapsed().as_millis());
    let past = match pill_hub::past::Past::open_without_background_migration(&args.dir.join("sessions.db")) {
        Ok(past) => Some(past),
        Err(why) => {
            eprintln!("recall_bench: past sessions not read: {why}");
            None
        }
    };
    // Memory's answer written by one chat model, never a node's harness.
    let fallback = ChatFallback { base_url: args.synth_url.clone(), model: args.synth_model.clone(), key_ref: String::new() };
    let decider = Decider::new(hub.record.clone(), hub.keys.clone(), Vec::new(), Some(fallback));
    if args.assist || args.options.enrich {
        decider.use_memory_assist();
    }

    if args.options.refresh || args.options.enrich {
        eprintln!("recall_bench: backfilling the curated tier ({:?}) ...", args.options);
        let report = backfill(&hub.record, &decider, &args.options).await;
        let text = serde_json::to_string_pretty(&report).unwrap_or_default();
        println!("BACKFILL_REPORT {}", serde_json::to_string(&report).unwrap_or_default());
        if let Some(path) = &args.report {
            if let Err(why) = std::fs::write(path, text) {
                eprintln!("recall_bench: the report was not written: {why}");
            }
        }
    }
    if !args.serve {
        hub.stop().await;
        return;
    }

    let _ = std::fs::remove_file(&args.socket);
    let listener = match UnixListener::bind(&args.socket) {
        Ok(listener) => listener,
        Err(why) => {
            eprintln!("recall_bench: {} could not be listened on: {why}", args.socket.display());
            std::process::exit(1);
        }
    };
    println!("RECALL_BENCH_READY {} assist={}", args.socket.display(), args.assist);
    let shared = Arc::new((hub, past, decider));
    let mut stop = Box::pin(async {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("a signal handler");
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    });
    loop {
        tokio::select! {
            _ = &mut stop => break,
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { continue };
                let shared = shared.clone();
                tokio::spawn(async move {
                    let (read, mut write) = stream.into_split();
                    let mut line = String::new();
                    if BufReader::new(read).read_line(&mut line).await.is_err() {
                        return;
                    }
                    let (hub, past, decider) = &*shared;
                    let answer = match answer(hub, past.as_ref(), decider, &line).await {
                        Ok(result) => json!({ "ok": true, "result": result }),
                        Err(why) => json!({ "ok": false, "error": why }),
                    };
                    let _ = write.write_all(format!("{answer}\n").as_bytes()).await;
                    let _ = write.shutdown().await;
                });
            }
        }
    }
    let _ = std::fs::remove_file(&args.socket);
    if let Ok((hub, _, _)) = Arc::try_unwrap(shared) {
        hub.stop().await;
    }
}

/// One request: a member's read, shown the hub's local key.
async fn answer(hub: &Hub, past: Option<&Arc<pill_hub::past::Past>>, decider: &Arc<Decider>, line: &str) -> Result<Value, String> {
    let asked: Value = serde_json::from_str(line.trim()).map_err(|why| format!("not JSON: {why}"))?;
    if asked["do"] != "read" {
        return Err("only reads are answered".into());
    }
    let caller = &asked["as"];
    if caller["kind"] != "member" || caller["key"].as_str() != Some(hub.keys.local_key()) {
        return Err("a member with the local key reads here".into());
    }
    let member = MemberId::parse(caller["member"].as_str().unwrap_or_default()).map_err(|why| format!("member: {why}"))?;
    let name = asked["name"].as_str().ok_or("no name")?;
    if !matches!(name, "recall.search" | "recall.ask" | "recall.read") {
        return Err(format!("{name} is not read here"));
    }
    let with = ReadWith {
        now: SystemClock.now(),
        transcripts: Some(&hub.transcripts),
        past,
        places: None,
        way: Some(hub.way.as_ref()),
        stores: None,
        decider: Some(decider),
        outbox: None,
        shown: pill_proto::Shown::Unsaid,
    };
    registry_read(&hub.record, &with, &Actor::Member { member }, name, asked["args"].clone()).await
}
