//! The pictures and visuals the engine stored for a thread's chats go from
//! the disk with a retention purge and with the thread's removal, through a
//! real engine and its own uploads folder: under the names they are stored
//! under now, the ones tool pictures had before, and those that never had
//! their chat, which its messages alone name. The docs and journals of all
//! its chats go with them. Another thread's stay, the very same bytes
//! included, and so does a member's upload, and what a fork copied from its
//! source. What a slot still at work holds back goes by itself as the slot's
//! drain ends. Files only a doc named go with the purge though a sweep
//! dropped that doc long before, and with its retry when they could not go
//! with the doc.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use base64::Engine as _;
use common::free_port;
use pill_node::engine::{self, Engine, Options};
use pill_node::handoff::{DrainEnd, end_drain};
use pill_node::node::{Config, Ephemeral, Node, Shared};
use pill_node::retention::{self, NodeHost, Purge, keep_threads_pictures, purge_sessions, purge_thread_sessions, remove_thread, retry_owed_images};
use pill_node::sessions::Sessions;
use pill_node::store::{HarnessSlotState, Store, ThreadRow};
use pill_proto::integrations_exec::IntegrationResult;
use pill_proto::wire::{AskBefore, Settings};
use pill_proto::{IdGen, ThreadId};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zeron_doc::{MessagePart, MessageRole, MessageStatus, SessionDoc, SessionMessageEntry};
use zeron_engine::Uploads;
use zeron_engine::uploads::{chat_image_tag, shown_image_id, tool_image_id, visual_id};

/// A PNG of one pixel.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

fn decoded(data: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(data).unwrap()
}

fn thread(node: &Node, ids: &mut IdGen, data: &Path) -> ThreadRow {
    let thread: ThreadId = ids.id(1);
    let row = ThreadRow {
        folder: data.join("threads").join(thread.as_str()).to_string_lossy().into_owned(),
        thread,
        chat: uuid::Uuid::new_v4().to_string(),
        title: "A thread".into(),
        harness: "mock".into(),
        model: None,
        parent: None,
        token: None,
        merge: "{}".into(),
        quiet_after_ms: None,
        created_at: 1,
        ask_before: AskBefore::Nothing,
        effort: None,
        run_auth: None,
    };
    node.store().add_thread(&row).unwrap();
    row
}

/// The same picture stored for `chat` each way one is: a tool result's, one
/// shown, one generated, and a tool result's as it was named before.
fn pictures(uploads: &Uploads, chat: &str, made: &Path) -> Vec<PathBuf> {
    let png = decoded(PNG);
    let source = made.join("made.png");
    std::fs::write(&source, &png).unwrap();
    let before = format!("tool-{}-{:x}", chat_image_tag(chat), Sha256::digest(&png));
    let mut paths: Vec<PathBuf> = [tool_image_id(chat, &png), shown_image_id(chat, &format!("img:{}", uuid::Uuid::new_v4())), before]
        .iter()
        .map(|id| uploads.store_shown_image(id, "1.png", &png).unwrap().path.into())
        .collect();
    paths.push(uploads.import_chat_generated_image(chat, &source, made, "a key").unwrap().path.into());
    let old = paths[2].file_name().unwrap().to_str().unwrap();
    assert!(old.starts_with(&chat_image_tag(chat)[1..]), "cut as it was stored: {old}");
    paths
}

fn readable(uploads: &Uploads, paths: &[PathBuf]) {
    for path in paths {
        let chunk = uploads.read_chunk(path.to_str().unwrap(), 0, &[]).unwrap();
        assert_eq!(decoded(&chunk.data), decoded(PNG), "{}", path.display());
    }
}

fn gone(paths: &[PathBuf]) {
    for path in paths {
        assert!(path.symlink_metadata().is_err(), "{} is still on disk", path.display());
    }
}

/// A visual of `chat`'s with a file beside it, as they are stored now.
fn visual(uploads: &Uploads, chat: &str) -> Vec<PathBuf> {
    let id = visual_id(chat, &format!("v:{}", uuid::Uuid::new_v4()));
    uploads.store_visual_assets(&id, &[("prism.glb".into(), b"glb".to_vec())]).unwrap();
    let script = uploads.store_visual(&id, "return ui.text 'hi'").unwrap();
    let stem = script.strip_suffix("-visual.luau").unwrap();
    vec![script.clone().into(), format!("{stem}-assets.json").into(), format!("{stem}-asset-prism.glb").into()]
}

/// The engine's docs store, as a second reader and writer of its file.
fn docs(node: &Node) -> rusqlite::Connection {
    let docs = rusqlite::Connection::open(node.engine.journals_dir().parent().unwrap().join("docs.sqlite3")).unwrap();
    docs.busy_timeout(Duration::from_secs(10)).unwrap();
    docs
}

/// Files stored before their names had a chat, and a doc saved as `doc`
/// whose messages name them: one shown, one generated, a visual with a file
/// beside it. After `copied`, a fork's history of another chat, if any.
fn before_names_had_a_chat(node: &Node, uploads: &Uploads, doc: &str, copied: Option<&[MessagePart]>) -> (Vec<PathBuf>, Vec<MessagePart>) {
    let png = decoded(PNG);
    let shown = uploads.store_shown_image(&format!("img:{}", uuid::Uuid::new_v4()), "1.png", &png).unwrap().path;
    let real = uploads.dir().canonicalize().unwrap();
    let made = real.join(format!("{:x}-generated.png", Sha256::digest(doc.as_bytes()))).to_str().unwrap().to_owned();
    std::fs::write(&made, &png).unwrap();
    let id = format!("v:{}", uuid::Uuid::new_v4());
    uploads.store_visual_assets(&id, &[("prism.glb".into(), b"glb".to_vec())]).unwrap();
    let script = uploads.store_visual(&id, "return ui.text 'hi'").unwrap();
    let stem = script.strip_suffix("-visual.luau").unwrap();
    let files = [shown.clone(), made.clone(), script.clone(), format!("{stem}-assets.json"), format!("{stem}-asset-prism.glb")].map(PathBuf::from).into();
    let image = |path: &str| MessagePart::Image { id: format!("{path}:image"), path: path.into(), name: "1.png".into(), mime_type: "image/png".into() };
    let parts = vec![image(&shown), image(&made), MessagePart::Visual { id, path: script, title: "V".into() }];

    let saved = SessionDoc::init(doc).unwrap();
    let say = |id: &str, parts: &[MessagePart]| {
        let entry = SessionMessageEntry {
            id: id.into(),
            role: MessageRole::Assistant,
            parts: parts.to_vec(),
            created_at: 1,
            device_id: "here".into(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        };
        saved.push_message(&entry).unwrap();
    };
    if let Some(copied) = copied {
        say("copied", copied);
        say("seam", &[MessagePart::Fork { id: "seam".into(), source_chat_id: "source".into(), source_title: "Source".into() }]);
    }
    say("own", &parts);
    docs(node)
        .execute("INSERT INTO snapshots (doc_id, bytes, saved_at, cursor, epoch) VALUES (?1, ?2, 1, 0, 2)", rusqlite::params![doc, saved.export_snapshot().unwrap()])
        .unwrap();
    (files, parts)
}

fn there(paths: &[PathBuf]) {
    for path in paths {
        assert!(path.exists(), "{} is gone", path.display());
    }
}

/// The docs saved for `chat`, its sub-agents' included.
fn docs_of(node: &Node, chat: &str) -> i64 {
    docs(node).query_row("SELECT count(*) FROM snapshots WHERE doc_id = ?1 OR doc_id LIKE ?1 || '--sub--%'", [chat], |row| row.get(0)).unwrap()
}

fn journal(node: &Node, chat: &str) -> PathBuf {
    node.engine.journals_dir().join(format!("{chat}.jsonl"))
}

/// A thread that ran in a first chat, then in one its slot still names and
/// drains, holding work, then in a third: its row as it is now, the second
/// chat and the first.
async fn left_draining(node: &Arc<Node>, ids: &mut IdGen, data: &Path, made: &Path) -> (ThreadRow, String, String) {
    let row = thread(node, ids, data);
    let (c1, before) = (row.chat.clone(), uuid::Uuid::new_v4().to_string());
    let store = node.store();
    store.note_slot_turn(&row.thread, "fg:mock", "mock", &before, &row.folder, "f", "i", 1).unwrap();
    store.note_slot_turn(&row.thread, "fg:mock", "mock", &c1, &row.folder, "f", "i", 2).unwrap();
    works(node, &c1, made).await;
    let mut slot = store.harness_session(&row.thread, "fg:mock").unwrap().unwrap();
    slot.state = HarnessSlotState::Draining;
    store.set_harness_session(&row.thread, &slot).unwrap();
    assert!(store.set_thread_chat_at(&row.thread, &uuid::Uuid::new_v4().to_string(), 0).unwrap());
    (store.thread(&row.thread).unwrap().unwrap(), c1, before)
}

/// A turn of the stand-in in `chat`, ended with its process still there and
/// holding background work.
async fn works(node: &Arc<Node>, chat: &str, folder: &Path) {
    node.shared.set_ephemeral(chat, Ephemeral { harness: "mock".into(), system: "Work in the background.".into(), ..Ephemeral::default() });
    let run = json!({
        "kind": "run",
        "messageId": "work",
        "request": {
            "prompt": "Work in the background",
            "harness": "mock",
            "model": Value::Null,
            "reasoning": Value::Null,
            "cwd": folder.to_string_lossy(),
            "sandbox": "workspace-write",
            "autoApprove": true,
            "access": "full-access",
            "resume": Value::Null,
        },
    });
    node.engine.call(engine::CALL_COMMAND, json!({ "chatId": chat, "command": run })).await.expect("the run is queued");
    for _ in 0..600 {
        if node.engine.holds_work(chat) && !node.engine.turn_running(chat) {
            assert!(node.engine.has_process(chat));
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the stand-in never came to hold background work");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_threads_pictures_leave_the_disk_with_its_purge_and_its_removal() {
    let root = std::env::temp_dir().join(format!("pill-node-retention-images-{}", uuid::Uuid::new_v4()));
    let (data, home, made) = (root.join("data"), root.join("home"), root.join("made"));
    for dir in [&data, &home, &made] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let made = made.canonicalize().unwrap();
    // SAFETY: this test binary runs this one test, before anything reads them.
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var(pill_node::harness_tools::REAL_HOME, &home);
        // The stand-in's process stays after its turn, holding work.
        std::env::set_var("ZERON_MOCK_BACKGROUND", "1");
    }
    let port = free_port();
    let config = Config {
        data: data.clone(),
        hub: "ws://127.0.0.1:9".into(),
        key: "a-key".into(),
        node: None,
        engine_port: Some(port),
        engine_feed: "http://127.0.0.1:9".into(),
        heartbeat_ms: 15_000,
        key_file: None,
        stop_grace: Duration::from_secs(1),
        run_taken: Duration::from_secs(5),
        join: None,
    };
    let store = Store::open(&data.join("node.sqlite3")).unwrap();
    let shared = Arc::new(Shared::open(config, store, Settings::default()).unwrap());
    let options = Options { data_dir: data.join("engine"), port: Some(port), feed: "http://127.0.0.1:9".into(), forget: Vec::new() };
    let engine = Engine::start(options, shared.clone(), shared.clone()).await.unwrap();
    let node = Arc::new(Node::new(shared, engine, Sessions::open(&data).unwrap()));
    let host = NodeHost(node.clone());
    keep_threads_pictures(&node);
    // The engine's own uploads folder, beside its journals. What the purges
    // below take from it, they take through the engine.
    let uploads = Uploads::from_root(&node.engine.journals_dir().parent().unwrap().join("uploads"));

    let mut ids = IdGen::new();
    let (purged, removed, other) = (thread(&node, &mut ids, &data), thread(&node, &mut ids, &data), thread(&node, &mut ids, &data));
    let of_purged = pictures(&uploads, &purged.chat, &made);
    let of_removed = pictures(&uploads, &removed.chat, &made);
    let of_other = pictures(&uploads, &other.chat, &made);
    let upload = uploads.dir().join("2fbd2b3b-image.png");
    std::fs::write(&upload, decoded(PNG)).unwrap();
    readable(&uploads, &of_purged);

    assert_eq!(purge_sessions(&host, &purged.thread, &purged), Purge::Done);
    gone(&of_purged);
    assert!(node.store().thread(&purged.thread).unwrap().is_some(), "the thread itself stays");
    readable(&uploads, &of_removed);
    readable(&uploads, &of_other);

    let swept = remove_thread(&host, &removed.thread, Some(&removed), true);
    assert_eq!((swept.images, swept.errors), (4, 0));
    assert_eq!(swept.bytes, 4 * decoded(PNG).len() as u64);
    gone(&of_removed);
    readable(&uploads, &of_other);
    readable(&uploads, std::slice::from_ref(&upload));

    let again = node.engine.purge_chats_images(&[&purged.chat, &removed.chat]);
    assert!(again.len() == 2 && again.values().all(|purged| *purged == Default::default()), "again: nothing left, nothing fails: {again:?}");

    // Files whose names have no chat, and visuals, which do now. A fork's
    // purge takes its own alone, its source's with its source's, and a
    // sub-agent's with the chat it worked for.
    let (source, forked, gone_too) = (thread(&node, &mut ids, &data), thread(&node, &mut ids, &data), thread(&node, &mut ids, &data));
    let (mut of_source, copied) = before_names_had_a_chat(&node, &uploads, &source.chat, None);
    of_source.extend(before_names_had_a_chat(&node, &uploads, &format!("{}--sub--one", source.chat), None).0);
    of_source.extend(visual(&uploads, &source.chat));
    let (mut of_fork, _) = before_names_had_a_chat(&node, &uploads, &forked.chat, Some(&copied));
    of_fork.extend(visual(&uploads, &forked.chat));
    let (of_gone_too, _) = before_names_had_a_chat(&node, &uploads, &gone_too.chat, None);
    assert_eq!((of_source.len(), of_fork.len(), docs_of(&node, &source.chat)), (13, 8, 2));
    assert_eq!(purge_sessions(&host, &forked.thread, &forked), Purge::Done);
    gone(&of_fork);
    there(&of_source);
    assert_eq!(purge_sessions(&host, &source.thread, &source), Purge::Done);
    gone(&of_source);
    assert_eq!((docs_of(&node, &source.chat), docs_of(&node, &forked.chat)), (0, 0));
    there(&of_gone_too);
    let swept = remove_thread(&host, &gone_too.thread, Some(&gone_too), true);
    assert_eq!((swept.images, swept.errors), (5, 0));
    gone(&of_gone_too);
    assert_eq!(docs_of(&node, &gone_too.chat), 0);
    readable(&uploads, std::slice::from_ref(&upload));

    // A sweep drops the docs of threads idle for long, and a sub-agent's of
    // one idle for hours: what they alone named goes with each thread's purge
    // all the same, a fork's own alone.
    let (idle, idle_fork, recent) = (thread(&node, &mut ids, &data), thread(&node, &mut ids, &data), thread(&node, &mut ids, &data));
    let hours_ago = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as i64 - 2 * 3_600_000;
    node.store().touch_active(&recent.thread, hours_ago).unwrap();
    let (mut of_idle, copied) = before_names_had_a_chat(&node, &uploads, &idle.chat, None);
    of_idle.extend(before_names_had_a_chat(&node, &uploads, &format!("{}--sub--one", idle.chat), None).0);
    let (of_idle_fork, _) = before_names_had_a_chat(&node, &uploads, &idle_fork.chat, Some(&copied));
    let (mut of_recent, _) = before_names_had_a_chat(&node, &uploads, &recent.chat, None);
    of_recent.extend(before_names_had_a_chat(&node, &uploads, &format!("{}--sub--one", recent.chat), None).0);
    let swept = retention::sweep(&host, &retention::Config::default(), SystemTime::now());
    assert_eq!((swept.docs_pruned, swept.images, swept.errors), (4, 0, 0), "{swept:?}");
    assert_eq!([&idle, &idle_fork, &recent].map(|row| docs_of(&node, &row.chat)), [0, 0, 1]);
    for files in [&of_idle, &of_idle_fork, &of_recent] {
        there(files);
    }
    // Their list cannot be read: owed, and no less once it can.
    let list = rusqlite::Connection::open(data.join("node.sqlite3")).unwrap();
    list.busy_timeout(Duration::from_secs(10)).unwrap();
    list.execute_batch("ALTER TABLE chat_untagged_media RENAME TO away").unwrap();
    assert_eq!(purge_sessions(&host, &idle_fork.thread, &idle_fork), Purge::Done);
    list.execute_batch("ALTER TABLE away RENAME TO chat_untagged_media").unwrap();
    there(&of_idle_fork);
    assert_eq!(node.store().images_owed(None).unwrap(), [(idle_fork.thread.clone(), idle_fork.chat.clone())]);
    let mut swept = retention::Swept::default();
    assert_eq!(retry_owed_images(&host, None, &mut swept), 1);
    assert_eq!((swept.images, swept.images_owed, swept.errors), (5, 0, 0));
    gone(&of_idle_fork);
    there(&of_idle);
    assert_eq!(purge_sessions(&host, &recent.thread, &recent), Purge::Done);
    gone(&of_recent);
    there(&of_idle);
    assert_eq!(purge_sessions(&host, &idle.thread, &idle), Purge::Done);
    gone(&of_idle);
    let kept = || list.query_row("SELECT count(*) FROM chat_untagged_media", [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(kept(), 0, "nothing more is kept of them");

    // The uploads folder cannot be read as one thread is purged and another
    // removed: their docs go all the same, and what those alone named with
    // the retry once it can, a fork's own alone.
    let (source, forked) = (thread(&node, &mut ids, &data), thread(&node, &mut ids, &data));
    let (mut of_source, copied) = before_names_had_a_chat(&node, &uploads, &source.chat, None);
    of_source.extend(before_names_had_a_chat(&node, &uploads, &format!("{}--sub--one", source.chat), None).0);
    let (of_fork, _) = before_names_had_a_chat(&node, &uploads, &forked.chat, Some(&copied));
    let aside = root.join("uploads-aside");
    std::fs::rename(uploads.dir(), &aside).unwrap();
    std::fs::write(uploads.dir(), "no folder").unwrap();
    assert_eq!(purge_sessions(&host, &forked.thread, &forked), Purge::Done);
    let swept = remove_thread(&host, &source.thread, Some(&source), true);
    assert_eq!((swept.images, swept.images_owed, swept.errors), (0, 1, 1));
    std::fs::remove_file(uploads.dir()).unwrap();
    std::fs::rename(&aside, uploads.dir()).unwrap();
    assert_eq!([&source, &forked].map(|row| docs_of(&node, &row.chat)), [0, 0]);
    there(&of_source);
    there(&of_fork);
    for (row, files) in [(&forked, &of_fork), (&source, &of_source)] {
        there(&of_source);
        let mut swept = retention::Swept::default();
        assert_eq!(retry_owed_images(&host, Some(&row.thread), &mut swept), 1);
        assert_eq!((swept.images, swept.images_owed, swept.errors), (files.len(), 0, 0));
        gone(files);
    }
    assert!(kept() == 0 && node.store().images_owed(None).unwrap().is_empty());
    drop(list);
    readable(&uploads, std::slice::from_ref(&upload));

    // A thread goes on in another chat, the one before left draining with its
    // process at work, and one it had left before that.
    let (drains, c1, before) = left_draining(&node, &mut ids, &data, &made).await;
    let store = node.store();
    let (mut of_c1, of_c2, mut of_before) = (pictures(&uploads, &c1, &made), pictures(&uploads, &drains.chat, &made), pictures(&uploads, &before, &made));
    let of_c1s = before_names_had_a_chat(&node, &uploads, &format!("{c1}--sub--one"), None).0;
    of_before.extend(before_names_had_a_chat(&node, &uploads, &before, None).0);
    // The stand-in's runs are journaled in memory alone: files as any other
    // run leaves them.
    for chat in [&before, &c1] {
        std::fs::write(journal(&node, chat), "{}\n").unwrap();
    }
    assert_eq!(purge_sessions(&host, &drains.thread, &drains), Purge::Done, "a draining slot never holds the thread's purge back");
    gone(&of_c2);
    gone(&of_before);
    assert!(docs_of(&node, &before) == 0 && !journal(&node, &before).exists());
    readable(&uploads, &of_c1);
    there(&of_c1s);
    assert!(docs_of(&node, &c1) > 0 && journal(&node, &c1).exists(), "a slot at work keeps its doc and journal");
    assert_eq!(store.images_owed(None).unwrap(), [(drains.thread.clone(), c1.clone())]);
    of_c1.extend(of_c1s);
    end_drain(&node, &drains.thread, "fg:mock", &c1, "mock", &[], &[], DrainEnd::Finished).await;
    gone(&of_c1);
    assert!(docs_of(&node, &c1) == 0 && !journal(&node, &c1).exists(), "they go with its drain's end");
    assert!(store.images_owed(None).unwrap().is_empty());

    // The same purged as the hub asks for it, and the process gone with no
    // word of its drain's end: tried again by itself.
    let (drains, c1, _) = left_draining(&node, &mut ids, &data, &made).await;
    let (of_c1, of_c2) = (pictures(&uploads, &c1, &made), pictures(&uploads, &drains.chat, &made));
    let answer = purge_thread_sessions(&node, vec![drains.thread.clone()]).await;
    assert!(matches!(&answer, IntegrationResult::ThreadSessionsPurged { purged, deferred } if *purged == [drains.thread.clone()] && deferred.is_empty()), "{answer:?}");
    gone(&of_c2);
    readable(&uploads, &of_c1);
    node.engine.end_processes(&c1).await.unwrap();
    for _ in 0..900 {
        if store.images_owed(None).unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    gone(&of_c1);
    readable(&uploads, &of_other);
    readable(&uploads, std::slice::from_ref(&upload));
    let _ = std::fs::remove_dir_all(&root);
}
