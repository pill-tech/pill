//! A stream of the engine's local protocol lets go of everything it held
//! the moment the node drops it: a watched transcript pins its chat's
//! document open (and the chat's checkout diff tracked) only while watched.
//!
//! The node used to drop its transcript watches without the engine ever
//! learning: a watch whose chat went quiet was never cancelled, so every
//! chat the node had looked at stayed open in the engine (gigabytes of
//! resident documents on a long-lived node).
//!
//! One test in its own binary: it starts an engine in this process, which
//! reads its environment.

use std::sync::Arc;
use std::time::{Duration, Instant};

use pill_node::engine::{self, Engine, NotStarted, Options, RunExtras, RunHook, StartAsk, StartGate};
use serde_json::{Value, json};

/// The engine's warm-document cap (`WARM_DOC_CAP` in its doc host): the most
/// documents nobody pins that it keeps open.
const WARM_DOC_CAP: u64 = 12;

struct Plain;

impl RunHook for Plain {
    fn before_run(&self, _harness: &str, _chat: Option<&str>) -> Result<RunExtras, String> {
        Ok(RunExtras::default())
    }
}

struct Open;

#[async_trait::async_trait]
impl StartGate for Open {
    async fn may_start(&self, _ask: StartAsk) -> Result<(), NotStarted> {
        Ok(())
    }
}

/// How many open documents the engine has, and how many of them a watcher pins.
async fn documents(engine: &Engine) -> (u64, u64) {
    let status = engine.call("SyncStatus", json!({})).await.expect("the engine's sync status");
    let resources = &status["resources"];
    let open = resources["openDocuments"].as_u64().expect("openDocuments");
    let viewed = resources["retainedBy"]["views"].as_u64().expect("retainedBy.views");
    (open, viewed)
}

async fn until(engine: &Engine, what: &str, limit: Duration, done: impl Fn((u64, u64)) -> bool) -> (u64, u64) {
    let began = Instant::now();
    loop {
        let now = documents(engine).await;
        if done(now) {
            return now;
        }
        assert!(began.elapsed() < limit, "{what}: still (open, viewed) = {now:?} after {limit:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A transcript watch, its first frame read.
async fn watched(engine: &Engine, chat: &str) -> zeron_rpc::RpcSubscription {
    let mut frames = engine.watch(engine::WATCH_TRANSCRIPT, json!({ "chatId": chat })).await.expect("a transcript watch");
    let first: Option<Value> = tokio::time::timeout(Duration::from_secs(10), frames.recv()).await.expect("a first frame in time");
    assert!(first.is_some(), "the transcript of {chat} ended before its first frame");
    frames
}

#[test]
fn a_dropped_transcript_watch_lets_its_chats_document_go() {
    let dir = std::env::temp_dir().join(format!("pill-watch-release-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Before any runtime or other thread: nothing else reads the environment.
    engine::prepare_process(&dir.join("engine"), None);
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let options = Options {
            data_dir: dir.join("engine"),
            port: Some(0),
            feed: "http://127.0.0.1:9".into(),
            forget: Vec::new(),
        };
        let engine = Engine::start(options, Arc::new(Plain), Arc::new(Open)).await.expect("the engine starts");

        // Watched, each chat's document is pinned open.
        let chats: Vec<String> = (0..WARM_DOC_CAP + 8).map(|i| format!("watched-{i}")).collect();
        let mut watches = Vec::new();
        for chat in &chats {
            watches.push(watched(&engine, chat).await);
        }
        let (open, viewed) = documents(&engine).await;
        assert_eq!(viewed, chats.len() as u64, "every watched chat is pinned");
        assert!(open >= chats.len() as u64, "every watched chat is open: {open}");

        // Dropped, the engine hears at once (no further frame needed): no
        // document is pinned, and the warm set falls back under its cap.
        drop(watches);
        until(&engine, "the dropped watches' pins", Duration::from_secs(10), |(_, viewed)| viewed == 0).await;
        until(&engine, "the warm set back under its cap", Duration::from_secs(60), |(open, _)| open <= WARM_DOC_CAP).await;

        // A run journal's reader lets go of the chat's event channel as it
        // drops: the reader first, then the channel, which another reader
        // still holding it keeps.
        let first = engine.journal("journaled", 0).expect("a journal");
        let second = engine.journal("journaled", 0).expect("a second journal");
        assert!(engine.has_journal_hub("journaled"), "read, the chat has a channel");
        drop(first);
        assert!(engine.has_journal_hub("journaled"), "kept while another reader holds it");
        drop(second);
        assert!(!engine.has_journal_hub("journaled"), "its last reader gone, the channel goes");

        // One frame read and dropped (`transcript_has`): nothing stays pinned.
        let peek = watched(&engine, "peeked").await;
        assert!(documents(&engine).await.1 >= 1, "pinned while read");
        drop(peek);
        until(&engine, "the peek's pin", Duration::from_secs(10), |(_, viewed)| viewed == 0).await;
    });
    drop(runtime);
    let _ = std::fs::remove_dir_all(&dir);
}
