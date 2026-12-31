//! How long a whole transcript read holds up the writers and readers of the
//! same chat (B81). Builds a synthetic chat about the size of a long real
//! one, then streams a reply (one `SegmentWriter::sync` and commit every
//! few ms) and queues commands while another thread reads the transcript
//! whole in a loop, as `read_entries_shared` does for a chat nobody watches.
//! Prints how long each write and each cached command read waited.
//!
//! With `stream` 0 no reply streams: only the drain runs beside the whole
//! reads (a background chat between turns, a send landing on it).
//!
//! With `read` `last` the reader reads only the last entry
//! (`read_last_entry`), as a send stamping its `based_on` does now; `whole`
//! (the default) reads the transcript whole, as it did before.
//!
//! cargo run -p zeron-doc --release --example whole_read_stall -- [entries] [bytes per entry] [seconds] [stream] [read]
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use zeron_doc::*;

fn percentiles(name: &str, mut samples: Vec<Duration>) {
    if samples.is_empty() {
        println!("{name}: no samples");
        return;
    }
    samples.sort();
    let at = |p: f64| samples[((samples.len() - 1) as f64 * p) as usize];
    println!(
        "{name}: n={} p50={:?} p99={:?} max={:?}",
        samples.len(),
        at(0.50),
        at(0.99),
        samples[samples.len() - 1]
    );
}

fn main() {
    let mut args = std::env::args().skip(1);
    let entries: usize = args.next().map_or(7_890, |a| a.parse().unwrap());
    let bytes: usize = args.next().map_or(6_200, |a| a.parse().unwrap());
    let seconds: u64 = args.next().map_or(6, |a| a.parse().unwrap());
    let stream = args.next().is_none_or(|a| a != "0");
    let last_only = match args.next().as_deref() {
        None | Some("whole") => false,
        Some("last") => true,
        Some(other) => panic!("read: whole or last, not {other}"),
    };

    let doc = Arc::new(SessionDoc::init("stall").unwrap());
    let t = Instant::now();
    let body = "lorem ipsum dolor sit amet ".repeat(bytes / 27 + 1);
    for i in 0..entries {
        let id = format!("e{i}");
        doc.push_message(&SessionMessageEntry {
            id: id.clone(),
            role: if i % 2 == 0 { MessageRole::User } else { MessageRole::Assistant },
            parts: vec![
                MessagePart::Text { id: format!("{id}-a"), text: body[..bytes / 2].to_string() },
                MessagePart::Text { id: format!("{id}-b"), text: body[..bytes / 2].to_string() },
            ],
            created_at: i as i64,
            device_id: "dev".into(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        })
        .unwrap();
    }
    println!("built {entries} entries x {bytes} B in {:?}", t.elapsed());
    for _ in 0..3 {
        let t = Instant::now();
        let n = doc.read_entries_whole().unwrap().len();
        println!("whole read alone: {:?} ({n} entries)", t.elapsed());
    }
    // A chat nobody watches: every read_entries is whole.
    doc.set_keep_read_cache(false);

    let stop = Arc::new(AtomicBool::new(false));
    let reader = {
        let (doc, stop) = (doc.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut reads = Vec::new();
            while !stop.load(Ordering::Relaxed) {
                let t = Instant::now();
                if last_only {
                    doc.read_last_entry().unwrap();
                } else {
                    doc.read_entries().unwrap();
                }
                reads.push(t.elapsed());
            }
            reads
        })
    };
    let drain = {
        let (doc, stop) = (doc.clone(), stop.clone());
        std::thread::spawn(move || {
            let (mut reads, mut queued) = (Vec::new(), Vec::new());
            let mut n = 0;
            while !stop.load(Ordering::Relaxed) {
                let t = Instant::now();
                doc.read_commands().unwrap();
                reads.push(t.elapsed());
                n += 1;
                if n % 20 == 0 {
                    let t = Instant::now();
                    doc.queue_command(&SessionCommandEntry {
                        id: format!("c{n}"),
                        payload: SessionCommandPayload::Steer {
                            prompt: "go".into(),
                            prompt_prefix: None,
                            message_id: None,
                            only_if_running: false,
                            keep_if_orphaned: false,
                            non_preemptive: false,
                            attachments: Vec::new(),
                        },
                        issued_by: "dev".into(),
                        issued_at: 1,
                        based_on: None,
                        expires_at: None,
                        status: SessionCommandStatus::Pending,
                        resolution: None,
                        by_agent: false,
                    })
                    .unwrap();
                    queued.push(t.elapsed());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            (reads, queued)
        })
    };
    // The streaming reply: a sync and commit every 5 ms.
    let mut commits = Vec::new();
    let mut writer = SegmentWriter::begin(&doc, "reply", "dev", 1).unwrap();
    let mut text = String::new();
    let end = Instant::now() + Duration::from_secs(seconds);
    if !stream {
        std::thread::sleep(Duration::from_secs(seconds));
    }
    while stream && Instant::now() < end {
        text.push_str("word ");
        let t = Instant::now();
        writer.sync(&[MessagePart::Text { id: "reply-t".into(), text: text.clone() }]).unwrap();
        commits.push(t.elapsed());
        std::thread::sleep(Duration::from_millis(5));
    }
    stop.store(true, Ordering::Relaxed);
    let name = if last_only {
        "last-entry read (concurrent)"
    } else {
        "whole read (concurrent)"
    };
    percentiles(name, reader.join().unwrap());
    let (reads, queued) = drain.join().unwrap();
    percentiles("drain read_commands", reads);
    percentiles("drain queue_command", queued);
    percentiles("streaming sync+commit", commits);
}
