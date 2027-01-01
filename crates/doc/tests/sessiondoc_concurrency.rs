//! [B81] A `SessionDoc` write is several Loro ops (an entry's map, then its
//! fields, then each part; a command's map, then its payload), and Loro shows
//! each op the moment it's made. Readers on other threads must never see one
//! half-built: no part dropped in salvage (`dropped_parts`), no command
//! skipped for a missing `payload`, no parse error of any kind.
//!
//! Writers hammer every multi-op write (`push_message`,
//! `insert_message_before_last`, `queue_command`, a streaming
//! `SegmentWriter`) while readers loop over the cached and whole reads of
//! both lists, and a replica keeps importing what `export` gives it (an
//! export commits what's pending, so a write caught part-way would go to
//! disk and to peers torn). Fixed work, no clocks: each check holds at any interleaving,
//! so a pass is a pass, and a torn read anywhere fails it.
//!
//! Alone in its own test binary: it installs the process's tracing
//! subscriber, which counts every warning (each torn read warns).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};

use zeron_doc::{
    MessagePart, MessageRole, MessageStatus, SegmentWriter, SessionCommandEntry,
    SessionCommandPayload, SessionCommandStatus, SessionDoc, SessionMessageEntry,
};

const PUSHES: usize = 150;
const INSERTS: usize = 150;
const COMMANDS: usize = 300;
const SEGMENTS: usize = 30;
/// Parts per pushed or inserted entry: a long op sequence per write, the
/// wider window a reader would fall into.
const PARTS: usize = 12;
/// Parts per streamed segment, one more per sync.
const SEGMENT_PARTS: usize = 8;

/// Counts warnings and errors from every thread, keeping the first few.
struct Warnings {
    count: AtomicUsize,
    first: Mutex<Vec<String>>,
}

struct WarningCounter(Arc<Warnings>);

struct Fields(String);

impl tracing::field::Visit for Fields {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        self.0.push_str(&format!("{}={value:?} ", field.name()));
    }
}

impl tracing::Subscriber for WarningCounter {
    fn enabled(&self, meta: &tracing::Metadata<'_>) -> bool {
        *meta.level() <= tracing::Level::WARN
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        if *event.metadata().level() > tracing::Level::WARN {
            return;
        }
        self.0.count.fetch_add(1, Ordering::Relaxed);
        let mut first = self.0.first.lock().unwrap();
        if first.len() < 5 {
            let mut fields = Fields(String::new());
            event.record(&mut fields);
            first.push(fields.0);
        }
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

fn text_part(entry: &str, k: usize) -> MessagePart {
    MessagePart::Text { id: format!("{entry}-part-{k}"), text: format!("{entry} body {k}") }
}

fn segment_part(entry: &str, k: usize) -> MessagePart {
    if k % 3 == 1 {
        MessagePart::Reasoning { id: format!("{entry}-part-{k}"), text: format!("{entry} thought {k}") }
    } else {
        text_part(entry, k)
    }
}

fn entry(id: &str) -> SessionMessageEntry {
    SessionMessageEntry {
        id: id.into(),
        role: MessageRole::User,
        parts: (0..PARTS).map(|k| text_part(id, k)).collect(),
        created_at: 1,
        device_id: "dev".into(),
        status: None,
        continuation_of: None,
        duration_ms: None,
        by_agent: false,
    }
}

fn command(id: &str) -> SessionCommandEntry {
    SessionCommandEntry {
        id: id.into(),
        payload: SessionCommandPayload::Steer {
            prompt: format!("prompt for {id}"),
            prompt_prefix: None,
            message_id: None,
            only_if_running: false,
            keep_if_orphaned: false,
            non_preemptive: false,
            attachments: Vec::new(),
        },
        issued_by: "dev-b".into(),
        issued_at: 1,
        based_on: None,
        expires_at: Some(10),
        status: SessionCommandStatus::Pending,
        resolution: None,
        by_agent: false,
    }
}

/// Every entry read is whole: a pushed or inserted one has every part, a
/// streaming one a prefix of its parts, each exactly as written.
fn check_entries(read: &[SessionMessageEntry], at_least: usize, how: &str) {
    assert!(
        read.len() >= at_least,
        "{how}: {} entries read, {at_least} were in the list before the read (one skipped)",
        read.len()
    );
    for e in read {
        if e.id.starts_with("sw-") {
            assert!(e.parts.len() <= SEGMENT_PARTS, "{how}: {} has extra parts", e.id);
            for (k, part) in e.parts.iter().enumerate() {
                assert_eq!(part, &segment_part(&e.id, k), "{how}: {} part {k} torn", e.id);
            }
        } else {
            assert!(e.id.starts_with("pm-") || e.id.starts_with("ib-"), "{how}: stray entry {}", e.id);
            assert_eq!(e.parts.len(), PARTS, "{how}: {} read with {} of its parts", e.id, e.parts.len());
            assert_eq!(e, &entry(&e.id), "{how}: {} torn", e.id);
        }
    }
}

/// Every command read is whole, and none skipped.
fn check_commands(read: &[SessionCommandEntry], at_least: usize, how: &str) {
    assert!(
        read.len() >= at_least,
        "{how}: {} commands read, {at_least} were in the ledger before the read (one skipped)",
        read.len()
    );
    for c in read {
        assert_eq!(c, &command(&c.id), "{how}: command {} torn", c.id);
    }
}

type Work = Box<dyn FnOnce(&SessionDoc) + Send>;

/// Runs `writers` on their own threads while six readers (cached and
/// whole, entries and commands, the last entry alone, and the entry
/// index's lookups) check every read, until the writers are done and one more round has read the doc at
/// rest. Returns the reads.
fn hammer(doc: &Arc<SessionDoc>, writers: Vec<Work>) -> usize {
    const READERS: usize = 6;
    let start = Arc::new(Barrier::new(writers.len() + READERS + 1));
    let writing = Arc::new(AtomicUsize::new(writers.len()));
    let writers: Vec<_> = writers
        .into_iter()
        .map(|work| {
            let (doc, start, writing) = (doc.clone(), start.clone(), writing.clone());
            std::thread::spawn(move || {
                start.wait();
                work(&doc);
                writing.fetch_sub(1, Ordering::Release);
            })
        })
        .collect();
    let reads = Arc::new(AtomicUsize::new(0));
    let readers: Vec<_> = (0..READERS)
        .map(|which| {
            let (doc, start, writing, reads) = (doc.clone(), start.clone(), writing.clone(), reads.clone());
            std::thread::spawn(move || {
                start.wait();
                // At least one round after the writers finish: the doc at rest.
                let mut last = false;
                loop {
                    if writing.load(Ordering::Acquire) == 0 {
                        last = true;
                    }
                    // The list's length (unlocked) before each read: the
                    // list only grows, so a read returning fewer skipped one.
                    let messages = doc.doc().get_list("messages").len();
                    let commands = doc.doc().get_list("commands").len();
                    match which {
                        0 => check_entries(&doc.read_entries().unwrap(), messages, "read_entries"),
                        1 => check_entries(&doc.read_entries_whole().unwrap(), messages, "read_entries_whole"),
                        2 => check_commands(&doc.read_commands().unwrap(), commands, "read_commands"),
                        3 => check_commands(&doc.read_commands_whole().unwrap(), commands, "read_commands_whole"),
                        4 => check_entries(
                            &doc.read_last_entry()
                                .unwrap()
                                .into_iter()
                                .collect::<Vec<_>>(),
                            messages.min(1),
                            "read_last_entry",
                        ),
                        // The entry index's lookups: an entry caught
                        // between a write's ops (no id or role yet) would
                        // be salvaged (and warn) or read as no one's.
                        _ => {
                            assert!(!doc.has_entry("never").unwrap(), "has_entry: a stray entry");
                            doc.unanswered_user_entries().unwrap();
                            if let Some(id) = doc.last_non_user_entry_id().unwrap() {
                                assert!(
                                    id.starts_with("sw-"),
                                    "last_non_user_entry_id: {id} isn't a reply"
                                );
                            }
                        }
                    }
                    reads.fetch_add(1, Ordering::Relaxed);
                    if last {
                        break;
                    }
                    std::thread::yield_now();
                }
            })
        })
        .collect();
    // A replica, as persistence and peers see the doc: each export commits
    // what's pending, so a write caught part-way would go out torn, as its
    // own update. The replica's reads must be whole and complete (only this
    // thread changes it, so its lists' lengths are exact).
    let replica = {
        let (doc, start, writing, reads) = (doc.clone(), start.clone(), writing.clone(), reads.clone());
        std::thread::spawn(move || {
            let replica = SessionDoc::from_doc(loro::LoroDoc::new());
            start.wait();
            let mut last = false;
            loop {
                if writing.load(Ordering::Acquire) == 0 {
                    last = true;
                }
                let since = replica.doc().oplog_vv();
                let update = doc.export(loro::ExportMode::updates(&since)).unwrap();
                replica.import(&update).unwrap();
                let messages = replica.doc().get_list("messages").len();
                let entries = replica.read_entries_whole().unwrap();
                check_entries(&entries, messages, "replica read_entries_whole");
                assert_eq!(entries.len(), messages, "replica: an entry skipped");
                let commands = replica.doc().get_list("commands").len();
                let read = replica.read_commands_whole().unwrap();
                check_commands(&read, commands, "replica read_commands_whole");
                assert_eq!(read.len(), commands, "replica: a command skipped");
                reads.fetch_add(1, Ordering::Relaxed);
                if last {
                    break;
                }
                std::thread::yield_now();
            }
        })
    };
    for writer in writers {
        writer.join().expect("a writer failed");
    }
    replica.join().expect("the replica saw a torn update");
    for reader in readers {
        reader.join().expect("a reader saw a torn read");
    }
    reads.load(Ordering::Relaxed)
}

fn pushes(phase: &'static str) -> Work {
    Box::new(move |doc| {
        for n in 0..PUSHES {
            doc.push_message(&entry(&format!("pm-{phase}{n}"))).unwrap();
        }
    })
}

fn commands(phase: &'static str) -> Work {
    Box::new(move |doc| {
        for n in 0..COMMANDS {
            doc.queue_command(&command(&format!("cmd-{phase}{n}"))).unwrap();
        }
    })
}

#[test]
fn multi_op_writes_never_tear_a_concurrent_read() {
    let warnings = Arc::new(Warnings { count: AtomicUsize::new(0), first: Mutex::new(Vec::new()) });
    tracing::subscriber::set_global_default(WarningCounter(warnings.clone()))
        .expect("this test binary's only subscriber");

    // A lock-order regression would hang, not fail: stop the binary instead.
    let (done, watchdog) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        // (Disconnected: the test ended, passing or failing, without hanging.)
        if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
            watchdog.recv_timeout(std::time::Duration::from_secs(300))
        {
            eprintln!("multi_op_writes_never_tear_a_concurrent_read: still running after 300 s (deadlock?)");
            std::process::abort();
        }
    });

    let doc = Arc::new(SessionDoc::init("b81").unwrap());
    // Something to insert before from the first write on.
    doc.push_message(&entry("pm-seed")).unwrap();

    // Two phases, every write racing every read in each. The second also
    // races inserts against a streaming segment: an insert before the last
    // entry often lands ahead of the segment's, moving it down the list
    // under its writer, which must still write only into its own entry
    // (`check_entries` holds every inserted entry to exactly its parts).
    let mut reads = hammer(&doc, vec![pushes("a"), commands("a")]);
    reads += hammer(
        &doc,
        vec![
            pushes("b"),
            commands("b"),
            Box::new(|doc| {
                for n in 0..INSERTS {
                    doc.insert_message_before_last(1, &entry(&format!("ib-{n}"))).unwrap();
                }
            }),
            Box::new(|doc| {
                for n in 0..SEGMENTS {
                    let id = format!("sw-{n}");
                    let mut writer = SegmentWriter::begin(doc, &id, "dev", 1).unwrap();
                    let parts: Vec<MessagePart> = (0..SEGMENT_PARTS).map(|k| segment_part(&id, k)).collect();
                    for upto in 1..SEGMENT_PARTS {
                        writer.sync(&parts[..upto]).unwrap();
                    }
                    writer.finish(&parts, MessageStatus::Complete).unwrap();
                }
            }),
        ],
    );

    // At rest: everything there, whole.
    let entries = doc.read_entries_whole().unwrap();
    assert_eq!(entries.len(), 1 + 2 * PUSHES + INSERTS + SEGMENTS);
    check_entries(&entries, entries.len(), "at rest");
    assert_eq!(doc.read_entries().unwrap(), entries);
    let commands = doc.read_commands_whole().unwrap();
    assert_eq!(commands.len(), 2 * COMMANDS);
    assert_eq!(doc.read_commands().unwrap(), commands);
    for e in entries.iter().filter(|e| e.id.starts_with("sw-")) {
        assert_eq!(e.parts.len(), SEGMENT_PARTS, "{} finished whole", e.id);
    }

    let _ = done.send(());
    eprintln!("{reads} concurrent reads checked");
    assert!(reads >= 8, "the readers ran");
    assert_eq!(
        warnings.count.load(Ordering::Relaxed),
        0,
        "torn reads warned (salvaged entries, dropped parts, skipped commands): {:?}",
        warnings.first.lock().unwrap()
    );
}
