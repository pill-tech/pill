use super::*;
use pill_proto::IdGen;
use pill_proto::wire::AskBefore;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

const DAY: Duration = Duration::from_secs(24 * 3600);
const S1: &str = "11111111-1111-4111-8111-111111111111";
const S2: &str = "22222222-2222-4222-8222-222222222222";
const S3: &str = "33333333-3333-4333-8333-333333333333";

/// A node's folder, its store, and what the engine and the threads would
/// say, with every call the sweep makes written down.
struct Fake {
    data: PathBuf,
    store: Store,
    followed: HashSet<ThreadId>,
    busy: HashSet<String>,
    placed: HashSet<PathBuf>,
    flush_ok: bool,
    /// The session each chat's next run would resume.
    resumes: HashMap<String, String>,
    /// Paths that must still be there when usage is read.
    must_exist_at_flush: Vec<PathBuf>,
    /// Usage read only under the gate ([`super::gate`]).
    gate_held_at_flush: bool,
    calls: Mutex<Vec<String>>,
    /// Run as a removal deletes a chat, from whichever thread removes it.
    on_delete: Option<DeleteHook>,
    /// The engine's docs store: each doc's bytes and when it was saved (ms).
    docs: Mutex<BTreeMap<String, (u64, i64)>>,
    /// Docs with sync work kept on disk.
    doc_pending: HashSet<String>,
    /// Docs open in the engine and pinned there: the engine refuses them.
    doc_pinned: HashSet<String>,
    /// Every purge of a doc the sweep asked for, and each upkeep.
    doc_calls: Mutex<Vec<String>>,
    /// What each upkeep of the docs store gives back.
    doc_pages: u64,
    /// Chats warm consult sessions keep.
    warm: HashSet<String>,
    /// No turn runs in the engine.
    engine_idle: bool,
    /// Run as the sweep reads a doc's last save, before the gate.
    on_doc_look: Option<DeleteHook>,
    /// Run as usage is read, before a harness's sessions go.
    on_flush: Option<DeleteHook>,
    /// The pictures the engine stored for each chat.
    images: Mutex<BTreeMap<String, PurgedImages>>,
    /// Every purge of a chat's pictures, in order.
    image_calls: Mutex<Vec<String>>,
    /// Looks through the engine's folder of pictures.
    image_looks: AtomicUsize,
    /// Chats whose pictures cannot be removed.
    images_stuck: Mutex<HashSet<String>>,
    /// The threads that have an Isolated VM now.
    live_vms: HashSet<String>,
    /// Who says which have one, and which one that is still here, in their place.
    vms: Option<std::sync::Arc<crate::vm::VmManager>>,
    /// The files with no chat in their names each doc names.
    doc_files: Mutex<BTreeMap<String, zeron_doc::ChatMediaPaths>>,
    /// Those of them on disk.
    untagged: Mutex<BTreeSet<String>>,
    /// The chats whose row in the engine says the start of a last message.
    previews: Mutex<BTreeSet<String>>,
    /// Run once chats' pictures were purged.
    on_images: Option<Box<dyn Fn() + Send + Sync>>,
    /// Run as the sweep asks whether a chat is busy.
    on_busy: Option<DeleteHook>,
}

/// What [`Fake::on_delete`] runs.
type DeleteHook = Box<dyn Fn(&str) + Send + Sync>;

impl Fake {
    fn new(name: &str) -> Fake {
        let data = std::env::temp_dir().join(format!("pill-retention-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(data.join("threads")).unwrap();
        std::fs::create_dir_all(data.join("journals")).unwrap();
        let store = Store::open(&data.join("node.sqlite3")).unwrap();
        Fake {
            data,
            store,
            followed: HashSet::new(),
            busy: HashSet::new(),
            placed: HashSet::new(),
            flush_ok: true,
            resumes: HashMap::new(),
            must_exist_at_flush: Vec::new(),
            gate_held_at_flush: false,
            calls: Mutex::new(Vec::new()),
            on_delete: None,
            docs: Mutex::new(BTreeMap::new()),
            doc_pending: HashSet::new(),
            doc_pinned: HashSet::new(),
            doc_calls: Mutex::new(Vec::new()),
            doc_pages: 0,
            warm: HashSet::new(),
            engine_idle: true,
            on_doc_look: None,
            on_flush: None,
            images: Mutex::new(BTreeMap::new()),
            image_calls: Mutex::new(Vec::new()),
            image_looks: AtomicUsize::new(0),
            images_stuck: Mutex::new(HashSet::new()),
            live_vms: HashSet::new(),
            vms: None,
            doc_files: Mutex::new(BTreeMap::new()),
            untagged: Mutex::new(BTreeSet::new()),
            previews: Mutex::new(BTreeSet::new()),
            on_images: None,
            on_busy: None,
        }
    }

    /// The rows of `chats` say the start of their last message.
    fn say(&self, chats: &[&String]) {
        self.previews.lock().unwrap().extend(chats.iter().map(|chat| (*chat).clone()));
    }

    /// The chats whose rows say it still.
    fn previews(&self) -> Vec<String> {
        self.previews.lock().unwrap().iter().cloned().collect()
    }

    /// `doc` names a picture and a visual stored with no chat in their names.
    fn names_files(&self, doc: &str) -> zeron_doc::ChatMediaPaths {
        let media = zeron_doc::ChatMediaPaths { images: vec![format!("/u/{doc}.png")], visuals: vec![format!("/u/{doc}.luau")] };
        self.untagged.lock().unwrap().extend(media.images.iter().chain(&media.visuals).cloned());
        self.doc_files.lock().unwrap().insert(doc.to_owned(), media.clone());
        media
    }

    /// The files with no chat in their names still on disk.
    fn untagged(&self) -> Vec<String> {
        self.untagged.lock().unwrap().iter().cloned().collect()
    }

    /// The docs of `doc`'s tree are gone, and with them what they name.
    fn forget_names(&self, doc: &str) {
        self.doc_files.lock().unwrap().retain(|id, _| id != doc && !id.starts_with(&format!("{doc}--sub--")));
    }

    /// What the docs of `doc`'s tree still here name.
    fn named_by(&self, doc: &str) -> zeron_doc::ChatMediaPaths {
        let mut media = zeron_doc::ChatMediaPaths::default();
        for (_, files) in self.doc_files.lock().unwrap().iter().filter(|(id, _)| *id == doc || id.starts_with(&format!("{doc}--sub--"))) {
            media.images.extend(files.images.iter().cloned());
            media.visuals.extend(files.visuals.iter().cloned());
        }
        media
    }

    /// The store's file, as a second writer of it.
    fn db(&self) -> rusqlite::Connection {
        let db = rusqlite::Connection::open(self.data.join("node.sqlite3")).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        db
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn doc_calls(&self) -> Vec<String> {
        self.doc_calls.lock().unwrap().clone()
    }

    /// `files` pictures stored for `chat`, `bytes` in all.
    fn pictures(&self, chat: &str, files: usize, bytes: u64) {
        self.images.lock().unwrap().insert(chat.to_owned(), PurgedImages { files, bytes, errors: 0 });
    }

    fn has_pictures(&self, chat: &str) -> bool {
        self.images.lock().unwrap().contains_key(chat)
    }

    /// The chats whose pictures were purged since last asked, sorted.
    fn image_calls(&self) -> Vec<String> {
        let mut calls = std::mem::take(&mut *self.image_calls.lock().unwrap());
        calls.sort();
        calls
    }

    /// A doc in the engine's store, `bytes` large, saved `ago` before now.
    fn doc(&self, id: &str, bytes: u64, ago: Duration) {
        let at = SystemTime::now() - ago;
        let at_ms = at.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as i64;
        self.docs.lock().unwrap().insert(id.to_owned(), (bytes, at_ms));
    }

    fn has_doc(&self, id: &str) -> bool {
        self.docs.lock().unwrap().contains_key(id)
    }

    fn thread(&self, ids: &mut IdGen, harness: &str) -> ThreadRow {
        let thread: ThreadId = ids.id(1);
        let row = ThreadRow {
            folder: self.data.join("threads").join(thread.as_str()).to_string_lossy().into_owned(),
            thread,
            chat: uuid::Uuid::new_v4().to_string(),
            title: "A thread".into(),
            harness: harness.into(),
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
        self.store.add_thread(&row).unwrap();
        row
    }
}

impl Fake {
    /// The thread's row as a busy node's are: a list of tools of ~256 KB and
    /// an effort, stored after it. `thread_chats` and `thread_folders` read
    /// only columns before the list; `lifecycle_dirs` reads `archived_at`,
    /// added later and stored after the list, so an archived row is walked
    /// past its list (on the store's walks' own connection).
    fn bloat(&self, thread: &ThreadId) {
        let db = rusqlite::Connection::open(self.data.join("node.sqlite3")).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        let tools = format!(r#"[{{"name":"big","description":"{}","input_schema":{{}}}}]"#, "d".repeat(256 * 1024));
        let changed = db.execute("UPDATE threads SET tools = ?2, effort = 'high' WHERE thread = ?1", rusqlite::params![thread.as_str(), tools]).unwrap();
        assert_eq!(changed, 1);
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.data);
    }
}

impl Host for Fake {
    fn data(&self) -> &Path {
        &self.data
    }
    fn journals(&self) -> Option<PathBuf> {
        Some(self.data.join("journals"))
    }
    fn store(&self) -> &Store {
        &self.store
    }
    fn placed(&self) -> HashSet<PathBuf> {
        self.placed.clone()
    }
    fn followed(&self, thread: &ThreadId) -> bool {
        self.followed.contains(thread)
    }
    fn busy(&self, chat: &str) -> bool {
        if let Some(hook) = &self.on_busy {
            hook(chat);
        }
        self.busy.contains(chat)
    }
    fn discard_journal(&self, chat: &str) {
        for ext in JOURNAL_EXTS {
            let _ = std::fs::remove_file(self.data.join("journals").join(format!("{chat}.{ext}")));
        }
        self.calls.lock().unwrap().push(format!("discard {chat}"));
    }
    fn purge_chat_doc(&self, chat: &str) {
        self.forget_names(chat);
        self.calls.lock().unwrap().push(format!("purge doc {chat}"));
    }
    fn forget_message_preview(&self, chat: &str) {
        assert!(super::GATE.try_lock().is_err(), "a row is blanked under the gate its doc goes under");
        self.previews.lock().unwrap().remove(chat);
    }
    fn purge_chats_images(&self, chats: &[&str]) -> BTreeMap<String, PurgedImages> {
        assert!(super::GATE.try_lock().is_err(), "chats' pictures are purged under the gate");
        self.image_looks.fetch_add(1, Ordering::Relaxed);
        let purge = |chat: &&str| {
            self.image_calls.lock().unwrap().push((*chat).to_owned());
            let purged = if self.images_stuck.lock().unwrap().contains(*chat) {
                PurgedImages { errors: 1, ..PurgedImages::default() }
            } else {
                let mut purged = self.images.lock().unwrap().remove(*chat).unwrap_or_default();
                for media in [self.named_by(chat), self.store.untagged_media(chat).unwrap()] {
                    let mut disk = self.untagged.lock().unwrap();
                    purged.files += media.images.iter().chain(&media.visuals).filter(|path| disk.remove(*path)).count();
                }
                purged
            };
            ((*chat).to_owned(), purged)
        };
        let purged = chats.iter().map(purge).collect();
        if let Some(hook) = &self.on_images {
            hook();
        }
        purged
    }
    fn doc_untagged_media(&self, doc: &str) -> zeron_doc::ChatMediaPaths {
        assert!(super::GATE.try_lock().is_err(), "a doc is read under the gate it goes under");
        self.named_by(doc)
    }
    fn delete_chat(&self, chat: &str) {
        if let Some(hook) = &self.on_delete {
            hook(chat);
        }
        self.discard_journal(chat);
        self.forget_names(chat);
        self.previews.lock().unwrap().remove(chat);
        self.calls.lock().unwrap().push(format!("delete {chat}"));
    }
    fn resume_session(&self, chat: &str) -> Option<String> {
        self.resumes.get(chat).cloned()
    }
    fn journal_tail(&self, chat: &str) -> Option<Option<u64>> {
        crate::engine::journal_tail_in(&self.data.join("journals"), chat)
    }
    fn doc_sizes(&self) -> anyhow::Result<Vec<(String, u64)>> {
        Ok(self.docs.lock().unwrap().iter().map(|(id, (bytes, _))| (id.clone(), *bytes)).collect())
    }
    fn doc_saved_at(&self, doc: &str) -> Option<i64> {
        if let Some(hook) = &self.on_doc_look {
            hook(doc);
        }
        self.docs.lock().unwrap().get(doc).map(|(_, at)| *at)
    }
    fn doc_pending_sync(&self, doc: &str, include_subagents: bool) -> bool {
        self.doc_pending.iter().any(|id| id == doc || (include_subagents && id.starts_with(&format!("{doc}--sub--"))))
    }
    fn purge_chat_doc_if_idle(&self, doc: &str, include_subagents: bool) -> bool {
        assert!(super::GATE.try_lock().is_err(), "a doc is purged under the sweep's gate");
        assert!(!crate::engine::is_system_doc(doc), "the engine's own docs are never asked for");
        let tree = |id: &str| id == doc || (include_subagents && id.starts_with(&format!("{doc}--sub--")));
        if self.doc_pinned.iter().any(|id| tree(id)) {
            return false;
        }
        self.docs.lock().unwrap().retain(|id, _| !tree(id));
        self.doc_files.lock().unwrap().retain(|id, _| !tree(id));
        self.doc_calls.lock().unwrap().push(format!("purge {doc}{}", if include_subagents { " +subs" } else { "" }));
        true
    }
    fn maintain_docs_store(&self, allow_conversion: bool) -> anyhow::Result<u64> {
        self.doc_calls.lock().unwrap().push(if allow_conversion { "maintain, may convert" } else { "maintain" }.into());
        Ok(self.doc_pages)
    }
    fn is_warm_chat(&self, chat: &str) -> bool {
        self.warm.contains(chat)
    }
    fn engine_idle(&self) -> bool {
        self.engine_idle
    }
    fn live_vm_keys(&self) -> HashSet<String> {
        self.vms.as_ref().map_or_else(|| self.live_vms.clone(), |vms| vms.live_keys())
    }
    fn left_vm_keys(&self) -> Result<HashSet<String>, HashSet<String>> {
        self.vms.as_ref().map_or_else(|| Ok(HashSet::new()), |vms| vms.left_keys_told())
    }
    fn flush_usage(&self, harness: &str) -> bool {
        for path in &self.must_exist_at_flush {
            assert!(path.exists(), "usage is read before {} goes", path.display());
        }
        if self.gate_held_at_flush {
            assert!(super::GATE.try_lock().is_err(), "the sweep's gate is held while it takes a thread's files");
        }
        if let Some(hook) = &self.on_flush {
            hook(harness);
        }
        self.calls.lock().unwrap().push(format!("flush {harness}"));
        self.flush_ok
    }
}

/// A journal of `last` events, as the engine writes one.
fn journal(fake: &Fake, chat: &str, last: u64) -> PathBuf {
    let path = fake.data.join("journals").join(format!("{chat}.jsonl"));
    let text: String = (1..=last).map(|seq| format!("{}\n", serde_json::json!({ "seq": seq, "event": { "type": "done", "status": "completed" } }))).collect();
    std::fs::write(&path, text).unwrap();
    path
}

/// The thread's list as the store keeps it.
fn merge_of(fake: &Fake, thread: &ThreadId) -> serde_json::Value {
    serde_json::from_str(&fake.store.thread(thread).unwrap().unwrap().merge).unwrap()
}

fn write(path: &Path, bytes: usize) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, vec![b'x'; bytes]).unwrap();
}

/// Sets the time of a file or folder, and of everything in a folder.
fn age_tree(path: &Path, at: SystemTime) {
    let meta = path.symlink_metadata().unwrap();
    if meta.file_type().is_symlink() {
        return;
    }
    if meta.is_dir() {
        for entry in std::fs::read_dir(path).unwrap().flatten() {
            age_tree(&entry.path(), at);
        }
        crate::test_files::set_dir_modified(path, at);
    } else {
        crate::test_files::set_file_modified(path, at);
    }
}

fn config() -> Config {
    Config::default()
}

/// The time a sweep runs at: everything written now is `by` old then.
fn later(by: Duration) -> SystemTime {
    SystemTime::now() + by
}

fn claude_session(fake: &Fake, project: &str, session: &str) -> (PathBuf, PathBuf) {
    let base = fake.data.join("homes/claude-code/.claude/projects").join(project);
    let file = base.join(format!("{session}.jsonl"));
    let dir = base.join(session);
    write(&file, 1000);
    write(&dir.join("subagents/a.jsonl"), 500);
    (file, dir)
}

fn antigravity_session(fake: &Fake, session: &str, bytes: usize) -> Vec<PathBuf> {
    let base = fake.data.join("homes/antigravity/.gemini/antigravity-acp");
    let files = vec![base.join(format!("conversations/{session}.db")), base.join(format!("conversations/{session}.db-wal")), base.join(format!("brain/{session}/notes.md"))];
    for file in &files {
        write(file, bytes);
    }
    files
}

// --- settings ----------------------------------------------------------------

fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    move |name| pairs.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string())
}

#[test]
fn settings_come_from_the_environment_with_floors_and_a_kill_switch() {
    assert_eq!(Config::from_lookup(|_| None), Config::default());
    let set = Config::from_lookup(env(&[
        (INTERVAL_VAR, "600"),
        (ACTIVE_GRACE_VAR, "7200"),
        (JOURNAL_KEEP_VAR, "1"),
        (HARNESS_KEEP_VAR, "48"),
        (HARNESS_MAX_VAR, "10"),
        (THREAD_DIR_KEEP_VAR, "12"),
    ]));
    assert!(set.enabled);
    assert_eq!(set.every, Duration::from_secs(600));
    assert_eq!(set.active_grace, Duration::from_secs(7200));
    // Nothing is kept for less than the grace.
    assert_eq!(set.journal_keep, Duration::from_secs(7200));
    assert_eq!(set.harness_keep, Duration::from_secs(48 * 3600));
    assert_eq!(set.harness_max_bytes, 10 * MIB);
    assert_eq!(set.thread_dir_keep, Duration::from_secs(12 * 3600));
    // Floors, and what cannot be read keeps its default.
    let low = Config::from_lookup(env(&[(INTERVAL_VAR, "1"), (ACTIVE_GRACE_VAR, "0"), (HARNESS_KEEP_VAR, "soon")]));
    assert_eq!((low.every, low.active_grace), (EVERY_FLOOR, GRACE_FLOOR));
    assert_eq!(low.harness_keep, Config::default().harness_keep);
    for off in ["1", "true", "YES", " on "] {
        let off = off.to_owned();
        assert!(!Config::from_lookup(move |name| (name == DISABLED_VAR).then(|| off.clone())).enabled);
    }
    assert!(Config::from_lookup(|name| (name == DISABLED_VAR).then(|| "0".to_owned())).enabled);
    // No cap at all: age alone.
    assert_eq!(Config::from_lookup(env(&[(HARNESS_MAX_VAR, "0")])).harness_max_bytes, 0);
    // An archived thread's folder with files in it is kept for good by
    // default; `0` in the environment is the soonest, not off.
    assert_eq!(Config::default().thread_dir_keep, NEVER);
    assert_eq!(Config::from_lookup(env(&[(THREAD_DIR_KEEP_VAR, "0")])).thread_dir_keep, Config::default().active_grace);
    // An archived thread's worktree: four hours, at most 64 a sweep; never
    // within the grace, and no limit at all with zero.
    assert_eq!((Config::default().worktree_keep, Config::default().worktree_reap_limit), (Duration::from_secs(4 * 3600), 64));
    let worktrees = Config::from_lookup(env(&[(WORKTREE_KEEP_VAR, "12"), (WORKTREE_REAP_LIMIT_VAR, "0")]));
    assert_eq!((worktrees.worktree_keep, worktrees.worktree_reap_limit), (Duration::from_secs(12 * 3600), 0));
    let graced = Config::from_lookup(env(&[(WORKTREE_KEEP_VAR, "0"), (ACTIVE_GRACE_VAR, "7200"), (WORKTREE_REAP_LIMIT_VAR, "many")]));
    assert_eq!((graced.worktree_keep, graced.worktree_reap_limit), (Duration::from_secs(7200), 64));
    // What an archived thread resumes: two weeks by default, never within
    // the grace.
    assert_eq!(Config::default().archived_session_keep, 14 * DAY);
    assert_eq!(Config::from_lookup(env(&[(ARCHIVED_SESSION_KEEP_VAR, "48")])).archived_session_keep, 2 * DAY);
    assert_eq!(Config::from_lookup(env(&[(ARCHIVED_SESSION_KEEP_VAR, "0")])).archived_session_keep, Config::default().active_grace);
}

// --- the store ---------------------------------------------------------------

#[test]
fn the_store_keeps_when_a_thread_was_archived_and_what_is_open() {
    let fake = Fake::new("store");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    assert_eq!(fake.store.archived_at(&row.thread).unwrap(), None);
    fake.store.set_live(&row.thread, true).unwrap();
    assert!(fake.store.has_unacked_or_open(&row.thread).unwrap(), "followed");
    fake.store.mark_archived(&row.thread, 42).unwrap();
    assert_eq!(fake.store.archived_at(&row.thread).unwrap(), Some(42));
    // Whether it is followed is its follower's alone to say.
    assert!(fake.store.has_unacked_or_open(&row.thread).unwrap(), "archiving leaves it followed");
    fake.store.set_live(&row.thread, false).unwrap();
    assert!(!fake.store.has_unacked_or_open(&row.thread).unwrap());
    fake.store.touch_active(&row.thread, 50).unwrap();
    assert_eq!(fake.store.archived_at(&row.thread).unwrap(), None, "a turn opens it again");
    // A piece not acknowledged keeps it open; acknowledged, it is not.
    fake.store.append(&row.thread, &[(1, 1, "{}".into())], &[], &[], &[], r#"{"seq":1,"journal":9,"other":"kept"}"#).unwrap();
    assert!(fake.store.has_unacked_or_open(&row.thread).unwrap());
    fake.store.ack(&row.thread, 1).unwrap();
    assert!(!fake.store.has_unacked_or_open(&row.thread).unwrap());
    // A removal marked, then undone: the mark goes and nothing else moves.
    assert!(fake.store.begin_journal_restart(&row.thread).unwrap());
    assert_eq!(merge_of(&fake, &row.thread)["journal_restarting"].as_bool(), Some(true));
    assert!(serde_json::from_value::<crate::entries::MergeState>(merge_of(&fake, &row.thread)).unwrap().journal_restarting);
    fake.store.cancel_journal_restart(&row.thread).unwrap();
    assert_eq!((merge_of(&fake, &row.thread)["journal_restarting"].as_bool(), merge_of(&fake, &row.thread)["journal"].as_u64()), (None, Some(9)));
    // The journal begun again: read from its start, in a new era, in place,
    // its mark gone.
    assert!(fake.store.begin_journal_restart(&row.thread).unwrap());
    assert!(fake.store.restart_journal(&row.thread).unwrap());
    assert_eq!(merge_of(&fake, &row.thread)["journal_restarting"].as_bool(), None);
    let merge = merge_of(&fake, &row.thread);
    assert_eq!((merge["journal"].as_u64(), merge["journal_era"].as_u64(), merge["seq"].as_u64(), merge["other"].as_str()), (Some(0), Some(1), Some(1), Some("kept")));
    assert!(fake.store.restart_journal(&row.thread).unwrap());
    assert_eq!(merge_of(&fake, &row.thread)["journal_era"].as_u64(), Some(2));
    let state: crate::entries::MergeState = serde_json::from_value(merge_of(&fake, &row.thread)).unwrap();
    assert_eq!((state.journal, state.journal_era), (0, 2));
    // A list never begun again says no era at all.
    assert!(!serde_json::to_string(&crate::entries::MergeState::default()).unwrap().contains("journal_era"));
    // Each thread's last session of each harness, of threads still here.
    let other = fake.thread(&mut ids, "claude-code");
    fake.store.note_run_session("claude-code", S1, row.thread.as_str(), 1).unwrap();
    fake.store.note_run_session("claude-code", S2, row.thread.as_str(), 2).unwrap();
    fake.store.note_run_session("antigravity", S3, row.thread.as_str(), 1).unwrap();
    assert_eq!(fake.store.sessions_of_thread(&row.thread).unwrap(), [("claude-code".to_owned(), S1.to_owned()), ("antigravity".to_owned(), S3.to_owned()), ("claude-code".to_owned(), S2.to_owned())]);
    let current = fake.store.current_sessions().unwrap();
    assert_eq!(current, HashSet::from([("claude-code".to_owned(), S2.to_owned()), ("antigravity".to_owned(), S3.to_owned())]));
    fake.store.forget_thread(&row.thread).unwrap();
    assert!(fake.store.thread(&row.thread).unwrap().is_none());
    assert!(fake.store.sessions_of_thread(&row.thread).unwrap().is_empty());
    assert!(fake.store.current_sessions().unwrap().is_empty());
    assert!(fake.store.thread(&other.thread).unwrap().is_some());
}

/// Each thread's last session of each harness, read from a store of many
/// thousands at once in one pass: exactly the newest of each, none of a
/// thread no longer here, and quickly (a look per row was quadratic).
#[test]
fn current_sessions_are_read_in_one_pass_over_many() {
    let fake = Fake::new("current-scale");
    let mut ids = IdGen::new();
    let mut expected = HashSet::new();
    let (threads, per) = (1_000, 10);
    for t in 0..threads {
        // Every tenth thread is no longer here: none of its sessions count.
        let here = t % 10 != 0;
        let thread: ThreadId = if here { fake.thread(&mut ids, "claude-code").thread } else { ids.id(1) };
        for harness in ["claude-code", "antigravity"] {
            for k in 0..per {
                let session = format!("{t}-{harness}-{k}");
                // Noted out of order: the newest is the one with the latest
                // time, not the last written.
                let at = ((k * 7) % per) as i64;
                fake.store.note_run_session(harness, &session, thread.as_str(), at).unwrap();
                if here && at == (per - 1) as i64 {
                    expected.insert((harness.to_owned(), session));
                }
            }
        }
    }
    let started = std::time::Instant::now();
    let current = fake.store.current_sessions().unwrap();
    let took = started.elapsed();
    assert_eq!(current.len(), expected.len());
    assert_eq!(current, expected);
    assert!(took < Duration::from_secs(2), "{took:?} for {} sessions", threads * per * 2);
}

#[test]
fn a_store_from_before_gains_the_columns() {
    let dir = std::env::temp_dir().join(format!("pill-retention-old-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("node.sqlite3");
    drop(Store::open(&path).unwrap());
    {
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch("ALTER TABLE threads DROP COLUMN archived_at; ALTER TABLE threads DROP COLUMN last_active_at;").unwrap();
    }
    let store = Store::open(&path).unwrap();
    assert!(store.lifecycle().unwrap().is_empty());
    drop(Store::open(&path).unwrap());
    let _ = std::fs::remove_dir_all(dir);
}

// --- journals ----------------------------------------------------------------

#[test]
fn journals_of_no_thread_go_after_the_grace_and_recent_ones_stay() {
    let mut fake = Fake::new("orphan-journals");
    let journals = fake.data.join("journals");
    write(&journals.join("old-chat.jsonl"), 100);
    write(&journals.join("old-chat.stopped"), 0);
    write(&journals.join("busy-chat.jsonl"), 100);
    write(&journals.join("not a chat!.jsonl"), 100);
    write(&journals.join("old-chat.other"), 1);
    fake.busy.insert("busy-chat".into());
    // Within the grace: nothing.
    assert_eq!(sweep(&fake, &config(), later(Duration::from_secs(60))).journals, 0);
    let swept = sweep(&fake, &config(), later(2 * Duration::from_secs(3600)));
    assert_eq!(swept.journals, 1);
    assert_eq!(swept.bytes, 100);
    assert!(!journals.join("old-chat.jsonl").exists() && !journals.join("old-chat.stopped").exists());
    assert!(journals.join("busy-chat.jsonl").exists(), "a chat with a process keeps its journal");
    assert!(journals.join("not a chat!.jsonl").exists() && journals.join("old-chat.other").exists(), "only the engine's own files");
}

#[test]
fn a_settled_threads_journal_goes_after_its_keep_and_its_list_reads_from_the_start() {
    let mut fake = Fake::new("thread-journals");
    let mut ids = IdGen::new();
    let archived = fake.thread(&mut ids, "claude-code");
    let open = fake.thread(&mut ids, "claude-code");
    let followed = fake.thread(&mut ids, "claude-code");
    let busy = fake.thread(&mut ids, "claude-code");
    let unacked = fake.thread(&mut ids, "claude-code");
    let unread = fake.thread(&mut ids, "claude-code");
    for row in [&archived, &open, &followed, &busy, &unacked, &unread] {
        fake.store.append(&row.thread, &[], &[], &[], &[], r#"{"seq":0,"journal":7}"#).unwrap();
        journal(&fake, &row.chat, 7);
    }
    fake.store.mark_archived(&archived.thread, now_ms()).unwrap();
    fake.followed.insert(followed.thread.clone());
    fake.busy.insert(busy.chat.clone());
    fake.store.append(&unacked.thread, &[(1, 1, "{}".into())], &[], &[], &[], r#"{"seq":1,"journal":7}"#).unwrap();
    // Events the list has not read yet.
    journal(&fake, &unread.chat, 9);
    let exists = |row: &ThreadRow| fake.data.join("journals").join(format!("{}.jsonl", row.chat)).exists();
    // Past the grace, within every keep: kept.
    assert_eq!(sweep(&fake, &config(), later(Duration::from_secs(2 * 3600))).journals, 0);
    // Past the archived keep, within the open floor: the archived one alone.
    let swept = sweep(&fake, &config(), later(2 * DAY));
    assert_eq!(swept.journals, 1);
    assert!(!exists(&archived) && exists(&open));
    let merge = merge_of(&fake, &archived.thread);
    assert_eq!((merge["journal"].as_u64(), merge["journal_era"].as_u64(), merge["journal_restarting"].as_bool()), (Some(0), Some(1), None));
    // Past the open floor: the open, settled one too.
    let swept = sweep(&fake, &config(), later(4 * DAY));
    assert_eq!(swept.journals, 1);
    assert!(!exists(&open));
    assert_eq!(merge_of(&fake, &open.thread)["journal_era"].as_u64(), Some(1));
    for row in [&followed, &busy, &unacked, &unread] {
        assert!(exists(row), "{}", row.thread);
        let merge = merge_of(&fake, &row.thread);
        assert_eq!((merge["journal"].as_u64(), merge["journal_era"].as_u64()), (Some(7), None), "{}", row.thread);
    }
}

// --- harnesses' stores -------------------------------------------------------

#[test]
fn a_session_a_thread_would_resume_is_never_taken_however_old_or_full_the_store() {
    let mut fake = Fake::new("claude-current");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    // Archived lately: within the keep of what an archived thread resumes.
    fake.store.mark_archived(&row.thread, now_ms()).unwrap();
    // Its earlier session, superseded by its last one; and a session the
    // engine would resume, though a later one was noted after it.
    fake.store.note_run_session("claude-code", S2, row.thread.as_str(), 1).unwrap();
    fake.store.note_run_session("claude-code", S1, row.thread.as_str(), 2).unwrap();
    let resumed_row = fake.thread(&mut ids, "claude-code");
    // Open, with a turn lately: what it resumes is kept however idle the
    // rest of the store.
    fake.store.touch_active(&resumed_row.thread, now_ms()).unwrap();
    const S4: &str = "44444444-4444-4444-8444-444444444444";
    fake.store.note_run_session("claude-code", S4, resumed_row.thread.as_str(), 1).unwrap();
    fake.store.note_run_session("claude-code", S3, resumed_row.thread.as_str(), 2).unwrap();
    fake.resumes.insert(resumed_row.chat.clone(), S4.into());
    let (current, current_dir) = claude_session(&fake, "-work-a", S1);
    let (superseded, superseded_dir) = claude_session(&fake, "-work-a", S2);
    let (resumed, _) = claude_session(&fake, "-work-b", S4);
    let (newest_of_resumed, _) = claude_session(&fake, "-work-b", S3);
    // A session of no thread here.
    const S5: &str = "55555555-5555-4555-8555-555555555555";
    let (orphan, _) = claude_session(&fake, "-work-c", S5);
    let keep_beside = fake.data.join("homes/claude-code/.claude/projects/-work-a/memory/notes.md");
    write(&keep_beside, 5);
    fake.must_exist_at_flush = vec![superseded.clone(), orphan.clone()];
    // Every session 4 days old, under a 1-byte cap.
    let swept = sweep(&fake, &Config { harness_max_bytes: 1, ..config() }, later(4 * DAY));
    assert_eq!(swept.sessions, 2, "{swept:?}");
    assert_eq!(swept.bytes, 3000);
    assert!(!superseded.exists() && !superseded_dir.exists() && !orphan.exists());
    assert!(current.exists() && current_dir.exists(), "its last session");
    assert!(resumed.exists(), "the session the engine would resume");
    assert!(newest_of_resumed.exists(), "and the thread's last session as well");
    assert!(keep_beside.exists(), "what is not a session stays");
    assert!(!fake.data.join("homes/claude-code/.claude/projects/-work-c").exists(), "an emptied project's folder goes");
    // The rest stays over the cap, and says so, and why: every byte left
    // is a session a thread here would resume.
    assert_eq!(swept.over_cap_bytes, 3 * 1500 - 1);
    assert_eq!(
        swept.over_cap,
        [OverCap { harness: "claude-code", total_bytes: 3 * 1500, over_bytes: 3 * 1500 - 1, resumable_bytes: 3 * 1500, resumable_sessions: 3, ..OverCap::default() }]
    );
    assert_eq!(fake.calls(), ["flush claude-code".to_owned()]);
    // No cap: age alone, and nothing left to lose.
    let swept = sweep(&fake, &Config { harness_max_bytes: 0, ..config() }, later(4 * DAY));
    assert_eq!((swept.sessions, swept.over_cap_bytes), (0, 0));
}

/// A thread archived past the keep of what it resumes keeps no session
/// of its own from the store's age and cap: they go as any other. One it
/// shares with a thread still open, and one of a long-archived thread that
/// is followed, stay; and what stays past the cap is said by why.
#[test]
fn a_long_archived_threads_sessions_go_and_what_stays_past_the_cap_says_why() {
    let mut fake = Fake::new("claude-long-archived");
    let mut ids = IdGen::new();
    let sweep_at = later(4 * DAY);
    let at_ms = |when: SystemTime| when.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as i64;
    let long_ago = at_ms(sweep_at - 30 * DAY);
    // Archived a month before the sweep: its last session and the one the
    // engine would resume go.
    let old = fake.thread(&mut ids, "claude-code");
    fake.store.mark_archived(&old.thread, long_ago).unwrap();
    fake.store.note_run_session("claude-code", S1, old.thread.as_str(), 1).unwrap();
    fake.resumes.insert(old.chat.clone(), S2.into());
    // Archived as long, but followed: kept.
    let followed = fake.thread(&mut ids, "claude-code");
    fake.store.mark_archived(&followed.thread, long_ago).unwrap();
    fake.store.note_run_session("claude-code", S3, followed.thread.as_str(), 1).unwrap();
    fake.followed.insert(followed.thread.clone());
    // An open thread that would resume a session the old one ran too: kept.
    const S4: &str = "44444444-4444-4444-8444-444444444444";
    fake.store.note_run_session("claude-code", S4, old.thread.as_str(), 0).unwrap();
    let open = fake.thread(&mut ids, "claude-code");
    fake.store.touch_active(&open.thread, at_ms(sweep_at - DAY)).unwrap();
    fake.store.note_run_session("claude-code", S4, open.thread.as_str(), 1).unwrap();
    let (s1, _) = claude_session(&fake, "-work-a", S1);
    let (s2, _) = claude_session(&fake, "-work-a", S2);
    let (s3, _) = claude_session(&fake, "-work-b", S3);
    let (s4, _) = claude_session(&fake, "-work-c", S4);
    // Within age (a week's keep), under a cap of one session.
    let config = Config { harness_keep: 7 * DAY, harness_max_bytes: 1500, ..config() };
    let swept = sweep(&fake, &config, sweep_at);
    assert_eq!((swept.sessions, swept.bytes), (2, 3000), "{swept:?}");
    assert!(!s1.exists() && !s2.exists(), "the long-archived thread's sessions go");
    assert!(s3.exists(), "a followed thread's stay, archived or not");
    assert!(s4.exists(), "one an open thread would resume stays");
    assert_eq!(
        swept.over_cap,
        [OverCap { harness: "claude-code", total_bytes: 3000, over_bytes: 1500, resumable_bytes: 3000, resumable_sessions: 2, ..OverCap::default() }]
    );
    // Archived lately: kept.
    let mut fake = Fake::new("claude-lately-archived");
    let mut ids = IdGen::new();
    let lately = fake.thread(&mut ids, "claude-code");
    fake.store.mark_archived(&lately.thread, at_ms(sweep_at - DAY)).unwrap();
    fake.store.note_run_session("claude-code", S1, lately.thread.as_str(), 1).unwrap();
    fake.resumes.insert(lately.chat.clone(), S2.into());
    let (s1, _) = claude_session(&fake, "-work-a", S1);
    let (s2, _) = claude_session(&fake, "-work-a", S2);
    let swept = sweep(&fake, &config, sweep_at);
    assert_eq!(swept.sessions, 0, "{swept:?}");
    assert!(s1.exists() && s2.exists());
    assert_eq!(swept.over_cap_bytes, 1500);
}

/// What stays past the cap that is neither resumed nor old enough to go
/// is said as such: placed copies, recent writes.
#[test]
fn placed_and_recent_sessions_past_the_cap_are_said_apart() {
    let mut fake = Fake::new("claude-over-cap-why");
    let (_, placed_dir) = claude_session(&fake, "-work-a", S1);
    fake.placed.insert(placed_dir.join("subagents"));
    let now = SystemTime::now();
    let (s2, s2_dir) = claude_session(&fake, "-work-a", S2);
    age_tree(&s2, now - 2 * DAY);
    age_tree(&s2_dir, now - 2 * DAY);
    let (s3, _) = claude_session(&fake, "-work-a", S3);
    // S1 placed, S3 written just now: only S2 may go.
    let swept = sweep(&fake, &Config { harness_max_bytes: 1, ..config() }, now);
    assert_eq!(swept.sessions, 1, "{swept:?}");
    assert!(!s2.exists() && s3.exists());
    assert_eq!(
        swept.over_cap,
        [OverCap { harness: "claude-code", total_bytes: 3000, over_bytes: 2999, placed_bytes: 1500, recent_bytes: 1500, ..OverCap::default() }]
    );
}

/// A thread's own Antigravity home (a thread in a folder it shares) keeps
/// its sessions' brains in the thread's folder: those of sessions no thread
/// would resume go once past the harness's keep, as the shared home's do;
/// the one it would resume, one written lately, and anything not a session
/// stay; a brain folder that is a link is never looked in.
#[cfg(unix)]
#[test]
fn a_threads_own_antigravity_brains_are_kept_bounded_as_the_shared_ones() {
    let mut fake = Fake::new("overlay-brains");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "antigravity");
    fake.store.touch_active(&row.thread, now_ms()).unwrap();
    fake.store.note_run_session("antigravity", S2, row.thread.as_str(), 1).unwrap();
    fake.store.note_run_session("antigravity", S1, row.thread.as_str(), 2).unwrap();
    let brains = fake.data.join("threads").join(row.thread.as_str()).join(crate::harness_tools::overlay_brains());
    let current = brains.join(S1).join("artifacts/plan.md");
    let superseded = brains.join(S2).join(".system_generated/logs/transcript.jsonl");
    let orphan = brains.join(S3).join("notes.md");
    let beside = brains.join("notes").join("keep.md");
    for file in [&current, &superseded, &orphan, &beside] {
        write(file, 100);
    }
    // Another thread's own home, its brains a link out of it.
    let other = fake.thread(&mut ids, "antigravity");
    let away = fake.data.join("away-brains");
    write(&away.join(S3).join("notes.md"), 100);
    let other_brains = fake.data.join("threads").join(other.thread.as_str()).join(crate::harness_tools::overlay_brains());
    std::fs::create_dir_all(other_brains.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&away, &other_brains).unwrap();
    fake.must_exist_at_flush = vec![superseded.clone(), orphan.clone()];
    // The node's notes of the homes it made: one of a thread here, one of a
    // thread whose folder is gone.
    let made = fake.data.join(crate::harness_tools::OVERLAYS_MADE);
    write(&made.join(row.thread.as_str()), 0);
    write(&made.join("thr_01JD00000000000000000000ZZ"), 0);
    assert_eq!(crate::harness_tools::overlay_brains(), Path::new(".pill-overlays/gemini-home/antigravity-acp/brain"), "where a thread's own home keeps its brains");

    // Within the keep: all stay.
    let swept = sweep(&fake, &config(), later(DAY));
    assert_eq!(swept.sessions, 0, "{swept:?}");
    assert!(superseded.exists() && orphan.exists());

    // Past it: the ones no thread would resume go.
    let swept = sweep(&fake, &config(), later(config().harness_keep + DAY));
    assert_eq!(swept.sessions, 2, "{swept:?}");
    assert!(!brains.join(S2).exists() && !brains.join(S3).exists());
    assert!(current.exists(), "the session the thread would resume");
    assert!(beside.exists(), "what is not a session stays");
    assert!(away.join(S3).join("notes.md").exists(), "never through a link");
    assert!(fake.calls().contains(&"flush antigravity".to_owned()));
    assert!(made.join(row.thread.as_str()).exists(), "the note of a thread here stays");
    assert!(!made.join("thr_01JD00000000000000000000ZZ").exists(), "the note of a thread gone goes");
}

/// Muse's configuration folders apart the node made for threads
/// (`muse-overlays/<thread>`) go once the thread's folder is gone; one of a
/// thread here stays; a link among them is taken away itself, never
/// followed.
#[cfg(unix)]
#[test]
fn muse_folders_apart_of_threads_gone_are_swept() {
    let mut ids = IdGen::new();
    let fake = Fake::new("muse-overlays");
    let here = fake.thread(&mut ids, "muse");
    std::fs::create_dir_all(fake.data.join("threads").join(here.thread.as_str())).unwrap();
    let root = fake.data.join(crate::harness_tools::MUSE_OVERLAYS);
    let gone = "thr_01JD00000000000000000000ZZ";
    for thread in [here.thread.as_str(), gone] {
        write(&root.join(thread).join("muse/settings.json"), 10);
        std::os::unix::fs::symlink(fake.data.join("away/auth.json"), root.join(thread).join("muse/auth.json")).unwrap();
    }
    write(&fake.data.join("away/auth.json"), 10);
    let away = fake.data.join("away-config");
    write(&away.join("muse/settings.json"), 10);
    std::os::unix::fs::symlink(&away, root.join("thr_01JD00000000000000000000YY")).unwrap();

    sweep(&fake, &config(), later(DAY));
    assert!(root.join(here.thread.as_str()).join("muse/settings.json").is_file(), "a thread here keeps its own");
    assert!(root.join(gone).symlink_metadata().is_err(), "a thread gone: its folder apart goes");
    assert!(root.join("thr_01JD00000000000000000000YY").symlink_metadata().is_err(), "a link taken away itself");
    assert!(away.join("muse/settings.json").is_file(), "never followed");
    assert!(fake.data.join("away/auth.json").is_file(), "nor what a link inside led to");
}

/// What is in a folder that could not be listed may be in use: neither a
/// session's brain nor a folder apart with such a one in it is taken for
/// unused. Listed again, both go.
#[cfg(unix)]
#[test]
fn what_could_not_be_listed_whole_is_not_taken_for_unused() {
    use crate::harness_tools::at;
    let mut ids = IdGen::new();
    let fake = Fake::new("unlisted-kept");
    let row = fake.thread(&mut ids, "antigravity");
    let brain = fake.data.join("threads").join(row.thread.as_str()).join(crate::harness_tools::overlay_brains()).join(S3);
    let apart = fake.data.join(crate::harness_tools::MUSE_OVERLAYS).join("thr_01JD00000000000000000000ZZ");
    let inside = [brain.join("artifacts"), apart.join("muse")];
    for dir in &inside {
        std::fs::create_dir_all(dir).unwrap();
        (0..=at::MAX_NAMES).for_each(|n| drop(std::fs::File::create(dir.join(n.to_string())).unwrap()));
    }
    let past = later(config().harness_keep + DAY);
    let swept = sweep(&fake, &config(), past);
    assert_eq!((swept.sessions, swept.errors), (0, 0), "{swept:?}");
    assert!(inside.iter().all(|dir| dir.join("0").exists()), "left where they are");

    for dir in &inside {
        std::fs::remove_file(dir.join("0")).unwrap();
    }
    let swept = sweep(&fake, &config(), past);
    assert_eq!((swept.sessions, swept.errors), (1, 0), "{swept:?}");
    assert!(!brain.exists() && !apart.exists());
}

/// Codex's homes apart the node made for threads (`codex-overlays/<thread>`)
/// go once the thread's folder is gone, the links to their mode home's
/// sessions taken away themselves, never followed; one of a thread here
/// stays.
#[cfg(unix)]
#[test]
fn codex_homes_apart_of_threads_gone_are_swept_never_through_their_links() {
    let mut ids = IdGen::new();
    let fake = Fake::new("codex-overlays");
    let here = fake.thread(&mut ids, "codex");
    std::fs::create_dir_all(fake.data.join("threads").join(here.thread.as_str())).unwrap();
    let root = fake.data.join(crate::harness_tools::CODEX_OVERLAYS);
    let sessions = fake.data.join("away-sessions");
    write(&sessions.join("2026/12/18/rollout.jsonl"), 10);
    let gone = "thr_01JD00000000000000000000ZZ";
    // An older node's `<thread>` layout, and `<thread>/<slot>` (one home
    // apart for each harness and mode) beside it.
    for thread in [here.thread.as_str(), gone] {
        write(&root.join(thread).join("config.toml"), 10);
        std::os::unix::fs::symlink(&sessions, root.join(thread).join("sessions")).unwrap();
        for slot in ["codex-account", "codex-security-api"] {
            write(&root.join(thread).join(slot).join("config.toml"), 10);
            std::os::unix::fs::symlink(&sessions, root.join(thread).join(slot).join("sessions")).unwrap();
        }
    }

    sweep(&fake, &config(), later(DAY));
    assert!(root.join(here.thread.as_str()).join("config.toml").is_file(), "a thread here keeps its own");
    assert!(root.join(here.thread.as_str()).join("codex-account/config.toml").is_file(), "and each home apart in it");
    assert!(root.join(here.thread.as_str()).join("codex-security-api/sessions").symlink_metadata().is_ok_and(|meta| meta.file_type().is_symlink()));
    assert!(root.join(gone).symlink_metadata().is_err(), "a thread gone: its home apart goes");
    assert!(sessions.join("2026/12/18/rollout.jsonl").is_file(), "never followed into the sessions");
}

/// A sign-in renewed just now in a home apart of a thread gone, a hard link
/// as Windows has it, and the node's note of it, keep nothing.
#[test]
fn a_renewed_sign_in_keeps_no_home_apart_of_a_thread_gone() {
    let mut ids = IdGen::new();
    let fake = Fake::new("codex-overlays-linked");
    fake.thread(&mut ids, "codex");
    let shared = fake.data.join("homes/codex/auth.json");
    write(&shared, 10);
    let root = fake.data.join(crate::harness_tools::CODEX_OVERLAYS);
    let now = SystemTime::now();
    let (idle, used) = ("thr_01JD00000000000000000000ZY", "thr_01JD00000000000000000000ZZ");
    for thread in [idle, used] {
        let slot = root.join(thread).join("codex-account");
        write(&slot.join("config.toml"), 10);
        age_tree(&root.join(thread), now - 3 * DAY);
        std::fs::hard_link(&shared, slot.join("auth.json")).unwrap();
        write(&slot.join(crate::settings::LINK_NOTES), 10);
    }
    write(&root.join(used).join("codex-account/history.jsonl"), 10);
    sweep(&fake, &config(), now);
    assert!(root.join(idle).symlink_metadata().is_err(), "nothing of the thread's own is new");
    assert!(root.join(used).join("codex-account/history.jsonl").is_file(), "Codex wrote in it just now");
    assert!(shared.is_file());
}

/// A thread gone keeps its folder of Codex homes apart while anything in a
/// `<thread>/<slot>` home was written within the grace, however old the
/// folders above it; past the grace it goes, the link to its mode home's
/// sessions in `<slot>` taken away itself, never followed.
#[cfg(unix)]
#[test]
fn codex_homes_apart_nested_by_slot_honor_a_nested_write_and_never_follow_their_links() {
    let fake = Fake::new("codex-overlays-nested");
    let root = fake.data.join(crate::harness_tools::CODEX_OVERLAYS);
    let sessions = fake.data.join("away-sessions");
    let rollout = sessions.join("2026/12/18/rollout.jsonl");
    write(&rollout, 10);
    let gone = root.join("thr_01JD00000000000000000000ZZ");
    let slot = gone.join("codex-account");
    write(&slot.join("config.toml"), 10);
    std::os::unix::fs::symlink(&sessions, slot.join("sessions")).unwrap();
    let old = SystemTime::now() - (config().active_grace + DAY);
    age_tree(&gone, old);

    // Written over in `<slot>` just now: `<thread>` and `<slot>` keep their
    // old times, the file alone is new.
    std::fs::write(slot.join("config.toml"), vec![b'y'; 10]).unwrap();
    assert!(std::fs::metadata(&gone).unwrap().modified().unwrap() <= old + Duration::from_secs(1));
    sweep(&fake, &config(), later(Duration::from_secs(60)));
    assert!(slot.join("config.toml").is_file(), "a write within the grace in <thread>/<slot> keeps it");

    sweep(&fake, &config(), later(config().active_grace + DAY));
    assert!(gone.symlink_metadata().is_err(), "past the grace: taken away");
    assert!(rollout.is_file(), "never followed through <slot>/sessions");
    assert!(sessions.is_dir());
}

/// A sandbox server's root thread works outside the node's folder of
/// threads, so no `threads/<thread>` says it is here: its Muse folder apart
/// is kept while the store knows it open, however old what is in it
/// (P2-1), and while it was written lately even once its thread is gone.
#[test]
fn a_live_sandbox_root_threads_muse_folder_apart_is_kept() {
    let mut ids = IdGen::new();
    let fake = Fake::new("muse-overlays-sandbox-root");
    let root_thread = fake.thread(&mut ids, "muse");
    assert!(!fake.data.join("threads").join(root_thread.thread.as_str()).exists(), "no folder of its own in the node's");
    // A helper's folder: the node's folder of threads is there.
    let helper = fake.thread(&mut ids, "muse");
    std::fs::create_dir_all(fake.data.join("threads").join(helper.thread.as_str())).unwrap();
    let root = fake.data.join(crate::harness_tools::MUSE_OVERLAYS);
    let settings = root.join(root_thread.thread.as_str()).join("muse/settings.json");
    write(&settings, 10);
    // Within the grace and well past it: kept, the thread open.
    for by in [Duration::from_secs(60), config().active_grace + DAY, APART_KEEP + config().active_grace + DAY] {
        sweep(&fake, &config(), later(by));
        assert!(settings.is_file(), "kept {by:?} on: its thread is open");
    }
    // Archived, within its keep: kept too.
    fake.store.mark_archived(&root_thread.thread, now_ms()).unwrap();
    sweep(&fake, &config(), later(config().active_grace + DAY));
    assert!(settings.is_file(), "archived within its keep");
    // Its thread forgotten: kept while written lately, then taken.
    fake.store.forget_thread(&root_thread.thread).unwrap();
    sweep(&fake, &config(), later(Duration::from_secs(60)));
    assert!(settings.is_file(), "written within the grace");
    sweep(&fake, &config(), later(config().active_grace + DAY));
    assert!(root.join(root_thread.thread.as_str()).symlink_metadata().is_err(), "past the grace, its thread gone: taken");
}

/// With no folder of threads at all (a sandbox server's root threads
/// alone), a thread archived past [`APART_KEEP`] (its own folder's keep off,
/// as by default, or longer) and one the node no longer
/// knows lose their Muse folders apart once past the grace; an open one
/// keeps its own.
#[test]
fn muse_folders_apart_go_with_no_folder_of_threads() {
    let mut ids = IdGen::new();
    let fake = Fake::new("muse-overlays-no-threads");
    std::fs::remove_dir_all(fake.data.join("threads")).unwrap();
    let archived = fake.thread(&mut ids, "muse");
    let open = fake.thread(&mut ids, "muse");
    fake.store.mark_archived(&archived.thread, now_ms()).unwrap();
    let root = fake.data.join(crate::harness_tools::MUSE_OVERLAYS);
    let gone = "thr_01JD00000000000000000000XX";
    for thread in [archived.thread.as_str(), open.thread.as_str(), gone] {
        write(&root.join(thread).join("muse/settings.json"), 10);
    }
    // Past the grace, within the archived one's keep.
    sweep(&fake, &config(), later(config().active_grace + DAY));
    assert!(root.join(archived.thread.as_str()).is_dir(), "archived within its keep");
    assert!(root.join(open.thread.as_str()).is_dir());
    assert!(root.join(gone).symlink_metadata().is_err(), "of no thread here, past the grace: taken");
    // Past the archived one's keep.
    sweep(&fake, &config(), later(APART_KEEP + config().active_grace + DAY));
    assert!(root.join(archived.thread.as_str()).symlink_metadata().is_err(), "archived past its keep: taken");
    assert!(root.join(open.thread.as_str()).is_dir(), "an open thread's stays");
}

/// An archived thread's own folder, kept for the files in it as by default,
/// keeps neither Muse's folder apart nor Codex's past [`APART_KEEP`]: they
/// go, the folder stays whole. Within it, and of a thread open, followed or
/// not settled, they stay; so does one of no thread here whose folder is
/// still there.
#[test]
fn folders_apart_of_an_archived_thread_go_while_its_own_folder_is_kept() {
    let mut ids = IdGen::new();
    let mut fake = Fake::new("overlays-folder-kept");
    let roots = [crate::harness_tools::MUSE_OVERLAYS, crate::harness_tools::CODEX_OVERLAYS].map(|name| fake.data.join(name));
    let [archived, open, live, busy] = [(); 4].map(|()| fake.thread(&mut ids, "muse"));
    fake.store.set_live(&live.thread, true).unwrap();
    fake.busy.insert(busy.chat.clone());
    for row in [&archived, &live, &busy] {
        fake.store.mark_archived(&row.thread, now_ms()).unwrap();
    }
    let unknown: ThreadId = ids.id(1);
    let own = |thread: &ThreadId| fake.data.join("threads").join(thread.as_str());
    let apart = |thread: &ThreadId| roots.each_ref().map(|root| root.join(thread.as_str()));
    let all = [&archived.thread, &open.thread, &live.thread, &busy.thread, &unknown];
    for thread in all {
        // (A repository in the one of no thread here keeps it.)
        write(&own(thread).join(if *thread == unknown { "app/.git/HEAD" } else { "report.md" }), 10);
        for apart in apart(thread) {
            write(&apart.join("muse/settings.json"), 10);
        }
    }
    let there = |thread: &ThreadId| apart(thread).iter().all(|apart| apart.join("muse/settings.json").is_file());

    assert_eq!(config().thread_dir_keep, NEVER);
    sweep(&fake, &config(), later(APART_KEEP - AN_HOUR));
    assert!(all.iter().all(|thread| there(thread)), "within its keep");
    let past = later(APART_KEEP + AN_HOUR);
    let would = sweep_with_mode(&fake, &config(), past, SweepMode::DryRun);
    assert!(all.iter().all(|thread| there(thread)), "a dry run takes nothing");
    let swept = sweep(&fake, &config(), past);
    assert_eq!((swept.errors, swept.bytes, would.bytes), (0, 20, 20), "{swept:?} / {would:?}");
    assert!(apart(&archived.thread).iter().all(|apart| apart.symlink_metadata().is_err()), "past its keep");
    for thread in [&open.thread, &live.thread, &busy.thread, &unknown] {
        assert!(there(thread), "{thread} keeps its own");
    }
    for thread in &all[..4] {
        assert!(own(thread).join("report.md").is_file(), "{thread}: its folder stays whole");
    }
    // One set aside and not all removed goes with a later sweep.
    let left = roots[1].join(format!("{TRASH_PREFIX}{}-1", archived.thread));
    write(&left.join("codex-account/config.toml"), 10);
    sweep(&fake, &config(), later(DAY));
    assert!(left.symlink_metadata().is_err());
    for root in &roots {
        assert_eq!(std::fs::read_dir(root).unwrap().count(), 4, "nothing left set aside");
    }
}

#[test]
fn sessions_recent_ones_and_placed_copies_are_never_taken() {
    let mut fake = Fake::new("claude-guards");
    // Of no thread here, all three: a placed copy (a hard link to a file
    // kept elsewhere), a placed path, and a recent one.
    let (a, _) = claude_session(&fake, "-p", S1);
    let copy = fake.data.join("sessions/copy.jsonl");
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    std::fs::hard_link(&a, &copy).unwrap();
    let (b, _) = claude_session(&fake, "-p", S2);
    fake.placed.insert(b.clone());
    let swept = sweep(&fake, &config(), later(4 * DAY));
    assert_eq!(swept.sessions, 0, "{swept:?}");
    assert!(a.exists() && b.exists());
    // Nothing within the grace, however old the setting says.
    let (c, _) = claude_session(&fake, "-q", S3);
    fake.placed.clear();
    std::fs::remove_file(&copy).unwrap();
    let swept = sweep(&fake, &Config { harness_keep: GRACE_FLOOR, active_grace: GRACE_FLOOR, ..config() }, later(Duration::from_secs(60)));
    assert_eq!(swept.sessions, 0);
    assert!(c.exists());
}

/// A file with another name elsewhere is told as one on every system,
/// one another program has open included; one gone has no other name.
#[test]
fn a_file_with_another_name_is_told() {
    let fake = Fake::new("hard-links");
    let (alone, twice) = (fake.data.join("alone"), fake.data.join("twice"));
    write(&alone, 10);
    write(&twice, 10);
    let other = fake.data.join("other");
    std::fs::hard_link(&twice, &other).unwrap();
    let linked = |at: &Path| hard_linked(at, &at.symlink_metadata().unwrap());
    assert!(!linked(&alone) && linked(&twice) && linked(&other));
    assert!(!measure_session(&alone).linked && measure_session(&fake.data).linked);
    // Shared with no one (Windows): still told.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let _held = [&alone, &twice].map(|at| std::fs::File::options().read(true).share_mode(0).open(at).unwrap());
        assert!(!linked(&alone) && linked(&twice));
    }
    // Past Windows' MAX_PATH (260).
    let mut deep = fake.data.join("deep");
    while deep.as_os_str().len() < 300 {
        deep.push("a-folder-name-of-some-length");
    }
    let (far_alone, far_twice) = (deep.join("alone"), deep.join("twice"));
    write(&far_alone, 10);
    write(&far_twice, 10);
    std::fs::hard_link(&far_twice, deep.join("other")).unwrap();
    assert!(!linked(&far_alone) && linked(&far_twice));
    assert!(!measure_session(&far_alone).linked && measure_session(&far_twice).linked);
    let meta = far_alone.symlink_metadata().unwrap();
    assert!(!hard_linked(&deep.join("gone"), &meta));
    // Named without its drive it is left as it is, and past the limit it
    // cannot be told: kept, though it has no other name. (Where the tests run
    // on another drive the name leads nowhere, and this is not asked.)
    #[cfg(windows)]
    {
        let bare = Path::new(&far_alone.to_str().unwrap()[2..]);
        assert!(bare.symlink_metadata().is_err() || hard_linked(bare, &meta));
    }
    std::fs::remove_file(&other).unwrap();
    assert!(!linked(&twice));
    let meta = twice.symlink_metadata().unwrap();
    std::fs::remove_file(&twice).unwrap();
    assert!(!hard_linked(&twice, &meta));
}

/// A lock is held only while a process holds it: a lock file left behind
/// (Codex leaves its own) is no lock.
#[test]
fn a_lock_file_left_behind_is_not_a_held_lock() {
    let fake = Fake::new("lock-held");
    let at = fake.data.join(".lock");
    assert!(!lock_held(&at), "none there");
    write(&at, 0);
    assert!(!lock_held(&at), "left behind");
    let file = std::fs::File::open(&at).unwrap();
    file.try_lock().unwrap();
    assert!(lock_held(&at));
    // Let go of outright: a program started meanwhile may hold a copy.
    file.unlock().unwrap();
    drop(file);
    assert!(!lock_held(&at), "let go of");
    std::fs::File::open(&at).unwrap().try_lock().expect("the look kept no lock of its own");
}

#[test]
fn a_store_past_its_size_loses_its_oldest_sessions_first() {
    let fake = Fake::new("antigravity-size");
    let now = SystemTime::now();
    let mut paths = Vec::new();
    for (n, session) in [S1, S2, S3].into_iter().enumerate() {
        let files = antigravity_session(&fake, session, 1000);
        for file in &files {
            age_tree(file, now - DAY * (5 - n as u32));
        }
        age_tree(&fake.data.join(format!("homes/antigravity/.gemini/antigravity-acp/brain/{session}")), now - DAY * (5 - n as u32));
        paths.push(files);
    }
    // 9000 bytes kept under a cap of 5000, none old enough by age.
    let config = Config { harness_keep: 30 * DAY, harness_max_bytes: 5000, ..config() };
    let swept = sweep(&fake, &config, now);
    assert_eq!(swept.sessions, 2, "{swept:?}");
    assert!(paths[0].iter().chain(&paths[1]).all(|path| !path.exists()), "the two oldest");
    assert!(paths[2].iter().all(|path| path.exists()), "the newest stays");
    assert!(fake.data.join("homes/antigravity/.gemini/antigravity-acp/conversations").is_dir(), "the store's own folders stay");
}

/// google's CLI (an API turn's Antigravity) keeps a conversation in
/// `antigravity-cli/conversations/<id>.db` and its folder, with the images
/// a prompt carried, in `antigravity-cli/brain/<id>/`: both go together
/// once past the keep, and the store's own folders stay.
#[test]
fn an_antigravity_cli_session_goes_with_its_brain_and_uploads() {
    let fake = Fake::new("antigravity-cli");
    let base = fake.data.join("homes/antigravity/.gemini/antigravity-cli");
    let files = [
        base.join(format!("conversations/{S1}.db")),
        base.join(format!("brain/{S1}/.user_uploaded/uploaded_media_1797516185115.png")),
        base.join(format!("brain/{S1}/.system_generated/logs/transcript.jsonl")),
        // Its note (the title the CLI gave it), beside its conversation.
        base.join(format!("annotations/{S1}.pbtxt")),
    ];
    for file in &files {
        write(file, 100);
    }
    let shared = base.join("conversation_summaries.db");
    write(&shared, 100);

    let swept = sweep(&fake, &config(), later(DAY));
    assert_eq!(swept.sessions, 0, "within the keep: {swept:?}");
    assert!(files.iter().all(|file| file.exists()));
    // A thread removed takes the same files, its note too, as one session.
    let units = session_units(&fake.data, "antigravity", S1);
    assert_eq!(units.len(), 1, "{units:?}");
    assert!(units[0].paths.contains(&base.join(format!("annotations/{S1}.pbtxt"))), "{units:?}");

    let swept = sweep(&fake, &config(), later(config().harness_keep + DAY));
    assert_eq!(swept.sessions, 1, "{swept:?}");
    assert!(files.iter().all(|file| !file.exists()), "the conversation and its brain, uploads too");
    assert!(!base.join(format!("brain/{S1}")).exists());
    assert!(base.join("brain").is_dir() && base.join("conversations").is_dir() && base.join("annotations").is_dir(), "the store's own folders stay");
    assert!(shared.exists(), "what is not a session stays");
}

/// A note of a session a thread here would resume stays with it, whatever
/// its age.
#[test]
fn an_antigravity_cli_note_of_a_resumable_session_stays() {
    let mut fake = Fake::new("antigravity-cli-note");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "antigravity");
    fake.store.touch_active(&row.thread, now_ms()).unwrap();
    fake.resumes.insert(row.chat.clone(), S1.to_owned());
    let base = fake.data.join("homes/antigravity/.gemini/antigravity-cli");
    let kept = base.join(format!("annotations/{S1}.pbtxt"));
    let gone = base.join(format!("annotations/{S2}.pbtxt"));
    write(&kept, 10);
    write(&gone, 10);
    let swept = sweep(&fake, &config(), later(config().harness_keep + DAY));
    assert!(kept.exists(), "the note of a session a thread would resume: {swept:?}");
    assert!(!gone.exists(), "the note of no thread's session: {swept:?}");
}

// --- harnesses' own logs -----------------------------------------------------

/// google's CLI writes one log per process in `antigravity-cli/log`, named
/// for no session: each goes once untouched past the keep, and the oldest
/// first while the folder is past its cap; never one written within the
/// grace, nor a folder in it, nor anything through a link.
#[test]
fn an_antigravity_cli_log_goes_by_age_and_by_size() {
    let fake = Fake::new("antigravity-cli-logs");
    let logs = fake.data.join("homes/antigravity/.gemini/antigravity-cli/log");
    let now = SystemTime::now();
    let log = |name: &str, bytes: usize, old: Duration| {
        let path = logs.join(name);
        write(&path, bytes);
        age_tree(&path, now - old);
        path
    };
    let hours = |n: u64| Duration::from_secs(n * 3600);
    let ancient = log("acp-server-1-100.log", 100, 2 * DAY);
    let older = log("acp-server-2-200.log", 100, hours(20));
    let old = log("acp-server-3-300.log", 100, hours(10));
    let live = log("acp-server-4-400.log", 100, Duration::from_secs(60));
    let inside = logs.join("nested/acp-server-0-1.log");
    write(&inside, 100);
    age_tree(&logs.join("nested"), now - 10 * DAY);

    // Past the keep alone: the oldest goes, the rest stay.
    let mut swept = Swept::default();
    sweep_harness_logs(&fake.data, &config(), now, SweepMode::Apply, &mut swept);
    assert_eq!((swept.logs, swept.bytes, swept.errors), (1, 100, 0), "{swept:?}");
    assert_eq!(swept.log_folders, vec![logs.join("nested")], "a folder in it is said");
    assert!(swept.logs_over_cap.is_empty(), "{swept:?}");
    assert!(!ancient.exists());
    assert!(older.exists() && old.exists() && live.exists() && inside.exists());

    // Past the cap: the oldest go until it fits, never the live one.
    let capped = Config { harness_log_max_bytes: 250, ..config() };
    let mut swept = Swept::default();
    sweep_harness_logs(&fake.data, &capped, now, SweepMode::Apply, &mut swept);
    assert_eq!((swept.logs, swept.bytes), (1, 100), "{swept:?}");
    assert!(!older.exists() && old.exists() && live.exists());
    let tight = Config { harness_log_max_bytes: 1, ..config() };
    let mut swept = Swept::default();
    sweep_harness_logs(&fake.data, &tight, now, SweepMode::Apply, &mut swept);
    assert_eq!(swept.logs, 1, "{swept:?}");
    assert!(!old.exists());
    assert!(live.exists(), "written within the grace, whatever the cap");
    assert_eq!(
        swept.logs_over_cap,
        vec![LogsOverCap { folder: HARNESS_LOGS[0], total_bytes: 100, over_bytes: 99, recent_bytes: 100, left_bytes: 0 }],
        "held past its cap by the live one alone"
    );
    assert!(inside.exists(), "a folder in it is not walked");

    // No cap: by age alone.
    let uncapped = Config { harness_log_max_bytes: 0, ..config() };
    let mut swept = Swept::default();
    sweep_harness_logs(&fake.data, &uncapped, now + hours(12), SweepMode::Apply, &mut swept);
    assert_eq!((swept.logs, swept.bytes, swept.errors), (0, 0, 0), "{swept:?}");
    assert!(swept.logs_over_cap.is_empty(), "{swept:?}");
    assert!(live.exists());

    // The full sweep takes them too, the live one at last once past the keep.
    let swept = sweep(&fake, &config(), now + config().harness_log_keep + DAY);
    assert_eq!(swept.logs, 1, "{swept:?}");
    assert!(!live.exists() && inside.exists());
    assert!(logs.is_dir(), "the folder itself stays");
}

#[cfg(unix)]
#[test]
fn harness_logs_are_never_reached_through_a_link() {
    let fake = Fake::new("antigravity-cli-log-links");
    let outside = fake.data.join("outside");
    let precious = outside.join("acp-server-1-1.log");
    write(&precious, 10);
    age_tree(&precious, SystemTime::now() - 10 * DAY);
    let cli = fake.data.join("homes/antigravity/.gemini/antigravity-cli");
    std::fs::create_dir_all(&cli).unwrap();
    // The folder itself a link: not looked in.
    std::os::unix::fs::symlink(&outside, cli.join("log")).unwrap();
    let mut swept = Swept::default();
    sweep_harness_logs(&fake.data, &config(), later(10 * DAY), SweepMode::Apply, &mut swept);
    assert_eq!(swept, Swept::default());
    assert!(precious.exists());
    // A link in it: goes as a link, what it leads to stays.
    std::fs::remove_file(cli.join("log")).unwrap();
    std::fs::create_dir_all(cli.join("log")).unwrap();
    std::os::unix::fs::symlink(&precious, cli.join("log/acp-server-2-2.log")).unwrap();
    let mut swept = Swept::default();
    sweep_harness_logs(&fake.data, &config(), later(10 * DAY), SweepMode::Apply, &mut swept);
    assert_eq!(swept.logs, 1, "{swept:?}");
    assert!(cli.join("log/acp-server-2-2.log").symlink_metadata().is_err());
    assert!(precious.exists());
}

#[test]
fn harness_log_settings_come_from_the_environment() {
    let vars: HashMap<&str, &str> = [(HARNESS_LOG_KEEP_VAR, "12"), (HARNESS_LOG_MAX_VAR, "64")].into_iter().collect();
    let config = Config::from_lookup(|name| vars.get(name).map(|value| (*value).to_owned()));
    assert_eq!(config.harness_log_keep, Duration::from_secs(12 * 3600));
    assert_eq!(config.harness_log_max_bytes, 64 * 1024 * 1024);
    // Never shorter than the grace.
    let vars: HashMap<&str, &str> = [(HARNESS_LOG_KEEP_VAR, "0")].into_iter().collect();
    let config = Config::from_lookup(|name| vars.get(name).map(|value| (*value).to_owned()));
    assert_eq!(config.harness_log_keep, config.active_grace);
    // No cap: `0`, the keep its default.
    let vars: HashMap<&str, &str> = [(HARNESS_LOG_MAX_VAR, "0")].into_iter().collect();
    let config = Config::from_lookup(|name| vars.get(name).map(|value| (*value).to_owned()));
    assert_eq!(config.harness_log_max_bytes, 0);
    assert_eq!(config.harness_log_keep, Config::default().harness_log_keep);
    // A log holds the prompts' text: kept no longer than a settled thread's
    // journal, which holds them too, and not as long as the sessions.
    assert_eq!(Config::default().harness_log_keep, Config::default().journal_keep);
    assert!(Config::default().harness_log_keep < Config::default().harness_keep);
}

/// The folder of google's CLI's logs, made.
fn cli_logs(fake: &Fake) -> PathBuf {
    let logs = fake.data.join("homes/antigravity/.gemini/antigravity-cli/log");
    std::fs::create_dir_all(&logs).unwrap();
    logs
}

/// Only files (and links, as links) are logs: a pipe, a socket or a device
/// in the folder is never removed, whatever its name, age or the cap.
#[cfg(unix)]
#[test]
fn only_files_and_links_in_a_log_folder_are_logs() {
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::FileTypeExt as _;
    let fake = Fake::new("antigravity-cli-log-kinds");
    let logs = cli_logs(&fake);
    let pipe = logs.join("acp-server-1-1.log");
    let name = std::ffi::CString::new(pipe.as_os_str().as_bytes()).unwrap();
    // SAFETY: a valid, NUL-ended path.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0, "{}", std::io::Error::last_os_error());
    let file = logs.join("acp-server-2-2.log");
    write(&file, 10);
    let tight = Config { harness_log_max_bytes: 1, ..config() };
    let mut swept = Swept::default();
    sweep_harness_logs(&fake.data, &tight, later(10 * DAY), SweepMode::Apply, &mut swept);
    assert_eq!((swept.logs, swept.errors), (1, 0), "{swept:?}");
    assert!(!file.exists());
    assert!(pipe.symlink_metadata().is_ok_and(|meta| meta.file_type().is_fifo()), "the pipe stays");
    let mut swept = Swept::default();
    purge_harness_logs(&fake.data, config().active_grace, later(10 * DAY), &mut swept, &|_| false);
    assert_eq!(swept.logs, 0, "a purge leaves it too: {swept:?}");
    assert!(pipe.symlink_metadata().is_ok());
}

/// A log written after the sweep listed the folder, and before it would be
/// removed, is kept (a process wrote it again), and holds the folder past
/// its cap: said as recent.
#[test]
fn a_log_written_between_the_look_and_its_removal_is_kept() {
    let fake = Fake::new("antigravity-cli-log-written");
    let logs = cli_logs(&fake);
    let log = logs.join("acp-server-1-1.log");
    write(&log, 100);
    let now = SystemTime::now();
    age_tree(&log, now - 2 * DAY);
    let tight = Config { harness_log_max_bytes: 1, ..config() };
    let mut swept = Swept::default();
    let mut seen = Vec::new();
    sweep_harness_logs_with(&fake.data, &tight, now, SweepMode::Apply, &mut swept, &mut |path| {
        seen.push(path.to_owned());
        std::fs::File::options().append(true).open(path).unwrap().set_modified(now).unwrap();
    });
    assert_eq!(seen, vec![log.clone()], "looked at again before its removal");
    assert!(log.exists(), "written meanwhile: kept");
    assert_eq!((swept.logs, swept.bytes, swept.errors), (0, 0, 0), "{swept:?}");
    assert_eq!(swept.logs_over_cap, vec![LogsOverCap { folder: HARNESS_LOGS[0], total_bytes: 100, over_bytes: 99, recent_bytes: 100, left_bytes: 0 }]);
}

/// A log gone after the sweep listed the folder (another removed it) is no
/// error, is not counted as taken, and no longer counts against the cap:
/// no other log goes in its stead.
#[test]
fn a_log_gone_between_the_look_and_its_removal_counts_no_more() {
    let fake = Fake::new("antigravity-cli-log-gone");
    let logs = cli_logs(&fake);
    let now = SystemTime::now();
    let log = |name: &str, hours: u64| {
        let path = logs.join(name);
        write(&path, 100);
        age_tree(&path, now - Duration::from_secs(hours * 3600));
        path
    };
    let oldest = log("acp-server-1-1.log", 4);
    let middle = log("acp-server-2-2.log", 3);
    let newest = log("acp-server-3-3.log", 2);
    let capped = Config { harness_log_max_bytes: 150, ..config() };
    let mut swept = Swept::default();
    sweep_harness_logs_with(&fake.data, &capped, now, SweepMode::Apply, &mut swept, &mut |path| {
        if path == oldest {
            std::fs::remove_file(path).unwrap();
        }
    });
    assert_eq!((swept.logs, swept.bytes, swept.errors), (1, 100, 0), "the one gone is not counted: {swept:?}");
    assert!(!oldest.exists() && !middle.exists());
    assert!(newest.exists(), "the folder fits once the one gone counts no more");
    assert!(swept.logs_over_cap.is_empty(), "{swept:?}");
}

/// A log folder past its cap is said when it first is, again only when how
/// far past moves by a tenth or a day on, and at once after falling under.
#[test]
fn a_log_folder_past_its_cap_is_said_rarely() {
    let over = |bytes: u64| LogsOverCap { folder: HARNESS_LOGS[0], total_bytes: bytes + 1, over_bytes: bytes, ..LogsOverCap::default() };
    let mut warnings = OverCapWarnings::default();
    let now = SystemTime::now();
    assert_eq!(warnings.due_logs(&[over(1000)], now).len(), 1);
    assert!(warnings.due_logs(&[over(1050)], now + Duration::from_secs(60)).is_empty(), "about as far past");
    assert_eq!(warnings.due_logs(&[over(1200)], now + Duration::from_secs(120)).len(), 1, "a tenth further");
    assert_eq!(warnings.due_logs(&[over(1200)], now + 2 * DAY).len(), 1, "a day on");
    assert!(warnings.due_logs(&[], now + 2 * DAY).is_empty());
    assert_eq!(warnings.due_logs(&[over(1200)], now + 2 * DAY).len(), 1, "past it again after falling under");
}

/// A purge takes every log no process can still be writing: one unwritten
/// for the grace, whatever its age, and one within it of a process that no
/// longer runs (the purged thread's, its processes ended). One within it of
/// a process that may still run, or named for none, is never touched then
/// (another thread's process writing it is not disturbed): the sweep takes
/// it as soon as it is unwritten for the grace, whatever the keep and the
/// cap. A folder in it is not looked in.
#[test]
fn a_purge_takes_the_logs_no_process_writes() {
    let fake = Fake::new("antigravity-cli-log-purge");
    let logs = cli_logs(&fake);
    let now = SystemTime::now();
    let grace = config().active_grace;
    let quiet = logs.join("acp-server-1-101.log");
    write(&quiet, 10);
    age_tree(&quiet, now - 2 * grace);
    let ended = logs.join("acp-server-2-102.log");
    let running = logs.join("acp-server-3-103.log");
    let unnamed = logs.join("other.log");
    for path in [&ended, &running, &unnamed] {
        write(path, 10);
    }
    let nested = logs.join("nested/acp-server-0-1.log");
    write(&nested, 10);
    age_tree(&logs.join("nested"), now - 10 * DAY);
    let mut swept = Swept::default();
    purge_harness_logs(&fake.data, grace, now, &mut swept, &|pid| pid == 103);
    assert_eq!((swept.logs, swept.bytes, swept.errors), (2, 20, 0), "{swept:?}");
    assert!(!quiet.exists(), "unwritten for the grace, though well within the keep");
    assert!(!ended.exists(), "of a process that no longer runs");
    assert!(running.exists() && unnamed.exists(), "may still be written: kept now");
    assert!(nested.exists());

    // Written after the purge: kept by the sweep as any log within the keep.
    let after = logs.join("acp-server-4-104.log");
    write(&after, 10);
    // Still within the grace: the sweep leaves them too.
    let mut swept = Swept::default();
    sweep_harness_logs(&fake.data, &config(), now, SweepMode::Apply, &mut swept);
    assert_eq!(swept.logs, 0, "{swept:?}");
    assert!(running.exists() && unnamed.exists());
    // Unwritten for the grace: the purge's notes go, well within the keep
    // and with no cap; the log written after it stays.
    let uncapped = Config { harness_log_max_bytes: 0, ..config() };
    let mut swept = Swept::default();
    sweep_harness_logs(&fake.data, &uncapped, now + 2 * grace, SweepMode::Apply, &mut swept);
    assert_eq!((swept.logs, swept.bytes, swept.errors), (2, 20, 0), "{swept:?}");
    assert!(!running.exists() && !unnamed.exists());
    assert!(after.exists(), "never noted by a purge");
    assert!(nested.exists());
}

#[test]
fn a_logs_process_is_read_from_its_name() {
    assert_eq!(log_pid(Path::new("/x/acp-server-20261222T001122-4242.log")), Some(4242));
    assert_eq!(log_pid(Path::new("acp-server-1-2-3.log")), Some(3));
    for name in ["other.log", "acp-server-1-.log", "acp-server--5.log", "acp-server-1-0.log", "acp-server-1-+5.log", "acp-server-1-5.txt", "acp-server-5.log"] {
        assert_eq!(log_pid(Path::new(name)), None, "{name}");
    }
}

/// A thread's retention purge takes the harnesses' logs that may hold its
/// prompts, as [`purge_harness_logs`] says, with its sessions.
#[test]
fn a_retention_purge_takes_the_harnesses_quiet_logs() {
    let fake = Fake::new("purge-logs");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "antigravity");
    let logs = cli_logs(&fake);
    let quiet = logs.join("acp-server-1-101.log");
    write(&quiet, 10);
    age_tree(&quiet, SystemTime::now() - 3 * Config::from_env().active_grace);
    let unnamed = logs.join("other.log");
    write(&unnamed, 10);
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done);
    assert!(!quiet.exists(), "unwritten for the grace: gone with its sessions");
    assert!(unnamed.exists(), "within the grace, named for no process: left for the sweep");
}

#[test]
fn nothing_goes_when_usage_cannot_be_read() {
    let mut fake = Fake::new("flush-fails");
    fake.flush_ok = false;
    let (file, _) = claude_session(&fake, "-p", S1);
    let swept = sweep(&fake, &config(), later(4 * DAY));
    assert_eq!((swept.sessions, swept.errors), (0, 1));
    assert!(file.exists());
}

#[cfg(unix)]
#[test]
fn links_are_never_followed_out_of_the_store() {
    let fake = Fake::new("links");
    let outside = fake.data.join("outside");
    write(&outside.join("precious.txt"), 10);
    // A session's folder that is a link to elsewhere: the link goes, not
    // what it leads to.
    let brain = fake.data.join("homes/antigravity/.gemini/antigravity-acp/brain");
    std::fs::create_dir_all(&brain).unwrap();
    std::os::unix::fs::symlink(&outside, brain.join(S1)).unwrap();
    // And a link inside a session's folder.
    write(&brain.join(S2).join("notes.md"), 10);
    std::os::unix::fs::symlink(&outside, brain.join(S2).join("out")).unwrap();
    let swept = sweep(&fake, &config(), later(4 * DAY));
    assert_eq!(swept.sessions, 2);
    assert!(outside.join("precious.txt").exists());
    assert!(brain.join(S1).symlink_metadata().is_err() && !brain.join(S2).exists());
    // A harness's home reached through a link is not looked in at all.
    let elsewhere = fake.data.join("elsewhere-claude");
    write(&elsewhere.join(".claude/projects/-p").join(format!("{S3}.jsonl")), 10);
    std::fs::create_dir_all(fake.data.join("homes")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, fake.data.join("homes/claude-code")).unwrap();
    assert_eq!(sweep(&fake, &config(), later(4 * DAY)).sessions, 0);
    assert!(elsewhere.join(".claude/projects/-p").join(format!("{S3}.jsonl")).exists());
}

// --- threads' own folders ----------------------------------------------------

/// A copy of a file of the hub's, where staging puts one in a thread's own folder.
const STAGED: &str = ".pill/attachments/att_01ARZ3NDEKTSV4RRFFQ69G5FAV/photo.png";

/// Archived threads' own folders with files in them taken after a week.
fn weekly() -> Config {
    Config { thread_dir_keep: 7 * DAY, ..config() }
}

/// By default an archived thread's folder with any file of its own in it
/// stays, however long ago it was archived, and one with nothing but what
/// the node makes again goes after a day; where a keep is set, by the
/// member or the environment, the files go once past it and not before.
#[test]
fn archived_folders_with_files_are_kept_unless_a_keep_is_set() {
    let fake = Fake::new("archived-default");
    let mut ids = IdGen::new();
    let archived = |fake: &Fake, ids: &mut IdGen, days: u32, file: &str| {
        let row = fake.thread(ids, "claude-code");
        write(&Path::new(&row.folder).join(file), 100);
        age_tree(Path::new(&row.folder), SystemTime::now() - 400 * DAY);
        fake.store.mark_archived(&row.thread, ms_ago(days * DAY)).unwrap();
        PathBuf::from(row.folder)
    };
    let (old, month, ten, week) = (archived(&fake, &mut ids, 390, "report.pdf"), archived(&fake, &mut ids, 31, "out.txt"), archived(&fake, &mut ids, 10, "out.txt"), archived(&fake, &mut ids, 5, "out.txt"));
    let (empty, lately) = (archived(&fake, &mut ids, 2, STAGED), archived(&fake, &mut ids, 0, STAGED));
    let now = SystemTime::now();
    let dry = sweep_with_mode(&fake, &Config::default(), now, SweepMode::DryRun);
    let swept = sweep(&fake, &Config::default(), now);
    assert_eq!((dry.thread_dirs, swept.thread_dirs, swept.errors), (1, 1, 0), "{swept:?}");
    assert_eq!(dry.bytes, swept.bytes);
    assert!(!empty.exists() && lately.exists(), "nothing but what the node makes again: gone after a day");
    assert!([&old, &month, &ten, &week].iter().all(|dir| dir.exists()), "files are kept");
    // Set by the member: a month, then a week.
    let set = |hours: u64| Config::default().with_overrides(&Overrides { thread_dir_keep_hours: Some(hours), ..Overrides::default() });
    assert_eq!(sweep(&fake, &set(30 * 24), now).thread_dirs, 2);
    assert!(!old.exists() && !month.exists() && ten.exists() && week.exists());
    assert_eq!(sweep(&fake, &set(7 * 24), now).thread_dirs, 1);
    assert!(!ten.exists() && week.exists());
    // Or by the environment.
    assert_eq!(sweep(&fake, &Config::from_lookup(env(&[(THREAD_DIR_KEEP_VAR, "72")])), now).thread_dirs, 1);
    assert!(!week.exists());
}

/// An archived thread's folder that held nothing but what the node makes
/// again when the sweep looked, and is given a file before it is taken, is
/// kept: what is in it is looked at again under the gate. So is one whose
/// thread was opened and archived again meanwhile. Past a keep set for
/// folders with files, it goes all the same.
#[test]
fn a_file_put_in_an_archived_folder_before_it_is_taken_keeps_it() {
    let now = SystemTime::now();
    for (config, mode, file, goes) in [
        (Config::default(), SweepMode::Apply, None, true),
        (Config::default(), SweepMode::Apply, Some("report.pdf"), false),
        (Config::default(), SweepMode::DryRun, Some("report.pdf"), false),
        (Config::default(), SweepMode::Apply, Some(".pill/notes.md"), false),
        (Config::default(), SweepMode::Apply, Some(".pill/sandbox-job_A.tgz.bak"), false),
        // What the node makes again, put there again.
        (Config::default(), SweepMode::Apply, Some(".pill-skills/kit/SKILL.md"), true),
        (weekly(), SweepMode::Apply, Some("report.pdf"), true),
    ] {
        let mut fake = Fake::new("archived-race");
        let row = fake.thread(&mut IdGen::new(), "claude-code");
        let dir = PathBuf::from(&row.folder);
        write(&dir.join(STAGED), 100);
        age_tree(&dir, now - 400 * DAY);
        fake.store.mark_archived(&row.thread, ms_ago(8 * DAY)).unwrap();
        let (chat, put) = (row.chat.clone(), file.map(|file| dir.join(file)));
        let asked = std::sync::Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        fake.on_busy = Some(Box::new(move |busy| {
            assert!(super::GATE.try_lock().is_err() && busy == chat, "asked as the folder is about to go");
            count.fetch_add(1, Ordering::Relaxed);
            if let Some(put) = &put {
                write(put, 10);
            }
        }));
        let mut swept = Swept::default();
        super::sweep_thread_dirs(&fake, &config, now, mode, &mut swept);
        assert_eq!(asked.load(Ordering::Relaxed), 1, "{file:?}: it was due at the first look");
        assert_eq!((swept.thread_dirs, swept.errors, dir.exists()), (usize::from(goes), 0, !goes), "{file:?} {mode:?}: {swept:?}");
        if let Some(file) = file.filter(|_| !goes) {
            assert!(dir.join(file).exists() && dir.join(STAGED).exists(), "{file}");
        }
    }

    // Under the gate the thread is as it is now, not as the sweep listed it.
    let mut fake = Fake::new("archived-again");
    let row = fake.thread(&mut IdGen::new(), "claude-code");
    let dir = PathBuf::from(&row.folder);
    write(&dir.join(STAGED), 100);
    let archived = |at: Option<i64>| {
        fake.db().execute("UPDATE threads SET archived_at = ?2 WHERE thread = ?1", rusqlite::params![row.thread.as_str(), at]).unwrap();
        super::archived_still_due(&fake, &Config::default(), &row, &dir, now)
    };
    assert!(archived(Some(ms_ago(8 * DAY))));
    assert!(!archived(Some(ms_ago(HOUR_D))), "archived again since");
    assert!(!archived(None), "opened since");
    assert!(archived(Some(ms_ago(8 * DAY))));
    fake.busy.insert(row.chat.clone());
    assert!(!super::archived_still_due(&fake, &Config::default(), &row, &dir, now), "a turn runs");
}

/// A thread's own `.pill` is what the node makes again only while it holds
/// what the node put there: the session it placed, the hub's files it
/// copied, a pack from before. Anything else in it keeps the folder, of an
/// archived thread and of an idle open one; a keep the member set still
/// takes it.
#[cfg(unix)]
#[test]
fn a_note_in_a_threads_own_pill_folder_keeps_it() {
    let fake = Fake::new("own-pill");
    let mut ids = IdGen::new();
    let put = |row: &ThreadRow, files: &[&str]| {
        for file in files {
            write(&Path::new(&row.folder).join(file), 10);
        }
    };
    let session = |row: &ThreadRow| {
        let copy = fake.data.join("sessions").join(row.thread.as_str()).join("session.jsonl");
        write(&copy, 10);
        std::fs::create_dir_all(Path::new(&row.folder).join(".pill")).unwrap();
        std::fs::hard_link(&copy, Path::new(&row.folder).join(".pill/session.jsonl")).unwrap();
        copy
    };
    let beside = STAGED.replace("photo.png", "notes.md");
    let list = STAGED.replace("photo.png", crate::staging::STAGED_LIST);
    let mut rows = Vec::new();
    let mut thread = |files: &[&str]| {
        let row = fake.thread(&mut ids, "claude-code");
        std::fs::create_dir_all(Path::new(&row.folder).join(".pill")).unwrap();
        put(&row, files);
        rows.push(row.clone());
        row
    };
    let nodes = [thread(&[]), thread(&[]), thread(&[STAGED]), thread(&[STAGED, ".pill/sandbox-job_A.tgz", ".pill/sandbox-job_A.tgz.list"])];
    let copies = [session(&nodes[1]), session(&nodes[3])];
    let members = [
        thread(&[".pill/notes.md"]),
        thread(&[".pill/notes.md"]),
        thread(&[".pill/x/y"]),
        // Only named as the session placed is.
        thread(&[".pill/session.jsonl"]),
        thread(&[".pill/attachments/notes.md"]),
        thread(&[".pill/attachments/drafts/notes.md"]),
        thread(&[STAGED, &beside]),
        thread(&[".pill/sandbox-job_A.tgz/notes.md"]),
        thread(&[]),
        thread(&[&beside]),
    ];
    session(&members[1]);
    std::fs::write(Path::new(&members[6].folder).join(&list), "photo.png\n").unwrap();
    // A list of copies that can't be read: a lone file beside it is no copy.
    std::fs::write(Path::new(&members[9].folder).join(&list), b"\xff\xfe\n").unwrap();
    assert!(!nodes_pill(Path::new(&members[9].folder)));
    let linked = Path::new(&members[8].folder).join(".pill");
    std::fs::remove_dir(&linked).unwrap();
    write(&fake.data.join("elsewhere").join(STAGED), 10);
    std::os::unix::fs::symlink(fake.data.join("elsewhere/.pill"), &linked).unwrap();
    for row in &nodes {
        assert!(recreatable_only(Path::new(&row.folder)), "{}", row.folder);
    }
    for (at, row) in members.iter().enumerate() {
        assert!(!recreatable_only(Path::new(&row.folder)), "{at}: {}", row.folder);
    }

    // Each open and idle for two months, then archived for as long.
    for row in &rows {
        age_tree(Path::new(&row.folder), SystemTime::now() - 60 * DAY);
        fake.store.touch_active(&row.thread, ms_ago(60 * DAY)).unwrap();
    }
    // (The link keeps the time it was made, so the sweeps run past the longest
    // wait from then: what keeps its folder is what it is, not its age.)
    let now = later(15 * DAY);
    let dry = sweep_with_mode(&fake, &config(), now, SweepMode::DryRun);
    assert_eq!((dry.thread_dirs, dry.errors), (4, 0), "{dry:?}");
    for row in rows.iter().filter(|row| nodes[..2].iter().chain(&members).any(|one| one.thread == row.thread)) {
        fake.store.mark_archived(&row.thread, ms_ago(60 * DAY)).unwrap();
    }
    let swept = sweep(&fake, &config(), now);
    assert_eq!((swept.thread_dirs, swept.errors), (4, 0), "{swept:?}");
    assert!(nodes.iter().all(|row| !Path::new(&row.folder).exists()) && copies.iter().all(|copy| copy.is_file()), "the node's own copy of a session stays");
    assert!(members.iter().all(|row| Path::new(&row.folder).exists()));
    assert!(Path::new(&members[0].folder).join(".pill/notes.md").is_file() && Path::new(&members[6].folder).join(&beside).is_file());
    // The keep the member set goes by is theirs to set.
    assert_eq!(sweep(&fake, &weekly(), now).thread_dirs, members.len());
    assert!(fake.data.join("elsewhere").join(STAGED).is_file(), "a link is never followed");
}

#[test]
fn archived_and_orphaned_thread_folders_go_and_others_stay() {
    let mut fake = Fake::new("thread-dirs");
    let mut ids = IdGen::new();
    let threads = fake.data.join("threads");
    let now = SystemTime::now();
    let at = |days: u64| now_ms() - (days * 24 * 3600 * 1000) as i64;
    // Archived for over a week, its keep here, with files: goes.
    let archived = fake.thread(&mut ids, "claude-code");
    write(&Path::new(&archived.folder).join("out.txt"), 100);
    fake.store.mark_archived(&archived.thread, at(8)).unwrap();
    // Archived for days, with files: stays (it may have been restored);
    // with only `.pill`: goes.
    let lately = fake.thread(&mut ids, "claude-code");
    write(&Path::new(&lately.folder).join("out.txt"), 100);
    fake.store.mark_archived(&lately.thread, at(5)).unwrap();
    let dots = fake.thread(&mut ids, "claude-code");
    write(&Path::new(&dots.folder).join(STAGED), 7);
    fake.store.mark_archived(&dots.thread, at(2)).unwrap();
    // Archived with a repository at any depth, or followed: stays.
    let repo = fake.thread(&mut ids, "claude-code");
    write(&Path::new(&repo.folder).join("tree/.git"), 10);
    fake.store.mark_archived(&repo.thread, at(8)).unwrap();
    let deep = fake.thread(&mut ids, "claude-code");
    write(&Path::new(&deep.folder).join("work/clones/repo/.git/HEAD"), 10);
    write(&Path::new(&deep.folder).join("work/notes.txt"), 10);
    fake.store.mark_archived(&deep.thread, at(8)).unwrap();
    let bare = fake.thread(&mut ids, "claude-code");
    write(&Path::new(&bare.folder).join("mirrors/site.git/HEAD"), 10);
    fake.store.mark_archived(&bare.thread, at(8)).unwrap();
    let followed = fake.thread(&mut ids, "claude-code");
    write(&Path::new(&followed.folder).join("out.txt"), 100);
    fake.store.mark_archived(&followed.thread, at(8)).unwrap();
    fake.followed.insert(followed.thread.clone());
    // Open: stays, however old.
    let open = fake.thread(&mut ids, "claude-code");
    write(&Path::new(&open.folder).join("out.txt"), 100);
    // No thread here, untouched long: goes; touched lately: stays.
    let orphan: ThreadId = ids.id(1);
    write(&threads.join(orphan.as_str()).join("x"), 10);
    let fresh_orphan: ThreadId = ids.id(1);
    write(&threads.join(fresh_orphan.as_str()).join("x"), 10);
    // No thread here, but another thread works in it: stays.
    let shared: ThreadId = ids.id(1);
    write(&threads.join(shared.as_str()).join("x"), 10);
    let user = ThreadRow { thread: ids.id(1), chat: uuid::Uuid::new_v4().to_string(), folder: threads.join(shared.as_str()).join("tree").to_string_lossy().into_owned(), ..open.clone() };
    fake.store.add_thread(&user).unwrap();
    // Not a thread's name: never looked at.
    write(&threads.join("scripts/run.sh"), 10);
    for entry in std::fs::read_dir(&threads).unwrap().flatten() {
        if entry.file_name().to_string_lossy() != fresh_orphan.as_str() {
            age_tree(&entry.path(), now - 10 * DAY);
        }
    }
    let swept = sweep(&fake, &weekly(), now);
    assert_eq!(swept.thread_dirs, 3, "{swept:?}");
    let exists = |thread: &ThreadId| threads.join(thread.as_str()).exists();
    assert!(!exists(&archived.thread) && !exists(&dots.thread) && !exists(&orphan));
    for kept in [&lately.thread, &repo.thread, &deep.thread, &bare.thread, &followed.thread, &open.thread, &fresh_orphan, &shared] {
        assert!(exists(kept), "{kept}");
    }
    assert!(threads.join("scripts/run.sh").exists());
    assert!(!std::fs::read_dir(&threads).unwrap().flatten().any(|entry| entry.file_name().to_string_lossy().starts_with(TRASH_PREFIX)));
}

#[test]
fn folders_set_aside_are_emptied_once_they_settle() {
    let fake = Fake::new("trash");
    let threads = fake.data.join("threads");
    let old = threads.join(format!("{TRASH_PREFIX}thr_x-{}", now_ms() - 10 * TRASH_SETTLE_MS));
    let young = threads.join(format!("{TRASH_PREFIX}thr_y-{}", now_ms()));
    write(&old.join("a"), 5);
    write(&young.join("a"), 5);
    let swept = sweep(&fake, &config(), SystemTime::now());
    assert_eq!(swept.bytes, 5);
    assert!(!old.exists(), "settled: emptied");
    assert!(young.exists(), "a removal may be under way");
}

#[cfg(unix)]
#[test]
fn a_thread_folder_that_is_a_link_is_never_followed() {
    let fake = Fake::new("thread-link");
    let mut ids = IdGen::new();
    let outside = fake.data.join("outside");
    write(&outside.join("precious.txt"), 10);
    let orphan: ThreadId = ids.id(1);
    std::os::unix::fs::symlink(&outside, fake.data.join("threads").join(orphan.as_str())).unwrap();
    // And a link inside an orphan's folder that goes.
    let other: ThreadId = ids.id(1);
    let dir = fake.data.join("threads").join(other.as_str());
    std::fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("out")).unwrap();
    let swept = sweep(&fake, &config(), later(3 * DAY));
    assert_eq!(swept.thread_dirs, 1);
    assert!(outside.join("precious.txt").exists());
    assert!(fake.data.join("threads").join(orphan.as_str()).symlink_metadata().is_ok());
}

// --- a removed thread --------------------------------------------------------

#[test]
fn a_removed_thread_leaves_nothing_of_its_own() {
    let mut fake = Fake::new("removed");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    let other = fake.thread(&mut ids, "claude-code");
    fake.store.note_run_session("claude-code", S1, row.thread.as_str(), 1).unwrap();
    // A session of its that another thread went on from: kept.
    fake.store.note_run_session("antigravity", S2, row.thread.as_str(), 1).unwrap();
    fake.resumes.insert(other.chat.clone(), S2.into());
    let (file, dir) = claude_session(&fake, "-p", S1);
    let shared = antigravity_session(&fake, S2, 10);
    // Another session's files beside it are never touched.
    let (unrelated, _) = claude_session(&fake, "-p", S3);
    write(&Path::new(&row.folder).join(STAGED), 10);
    journal(&fake, &row.chat, 3);
    fake.must_exist_at_flush = vec![file.clone()];
    let swept = remove_thread(&fake, &row.thread, Some(&row), true);
    assert_eq!((swept.sessions, swept.thread_dirs, swept.journals, swept.errors), (1, 1, 1, 0));
    assert!(!file.exists() && !dir.exists());
    assert!(shared.iter().all(|path| path.exists()));
    assert!(unrelated.exists());
    assert!(!Path::new(&row.folder).exists());
    assert!(!fake.data.join("journals").join(format!("{}.jsonl", row.chat)).exists());
    assert_eq!(fake.calls(), ["flush claude-code".to_owned(), format!("discard {}", row.chat), format!("delete {}", row.chat)]);
    assert!(fake.store.thread(&row.thread).unwrap().is_none() && fake.store.thread(&other.thread).unwrap().is_some());
    // Again, with nothing left: nothing fails, and no journal is counted.
    let again = remove_thread(&fake, &row.thread, Some(&row), true);
    assert_eq!(again, Swept::default());
}

// --- a retention purge -------------------------------------------------------

/// Pieces of `thread` in the node's spool: `acked` ones the hub holds.
fn spool(fake: &Fake, thread: &ThreadId, seqs: &[(i64, bool)]) {
    let db = rusqlite::Connection::open(fake.data.join("node.sqlite3")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    for (seq, acked) in seqs {
        let frame = format!(r#"{{"entry":{{"kind":"action","output":"zephyrine {seq}"}}}}"#);
        db.execute("INSERT INTO spool (thread, seq, at, frame, acked_at) VALUES (?1, ?2, 1, ?3, ?4)", rusqlite::params![thread.as_str(), seq, frame, acked.then_some(2_i64)]).unwrap();
    }
}

/// The seqs of `thread`'s pieces in the spool.
fn spooled(fake: &Fake, thread: &ThreadId) -> Vec<i64> {
    let db = rusqlite::Connection::open(fake.data.join("node.sqlite3")).unwrap();
    let mut stmt = db.prepare("SELECT seq FROM spool WHERE thread = ?1 ORDER BY seq").unwrap();
    stmt.query_map([thread.as_str()], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
}

/// An idle thread's purge for an integration's retention policy takes its
/// harness sessions (usage read first, under the gate a follower takes as
/// it starts), its journal, the engine's copy of its conversation, the
/// pieces the hub holds that the node keeps to send again (never one the
/// hub still waits for), the sessions its slots name and the notes of ended
/// background work its next turn and the next start were to tell, and keeps
/// its row, its folder and its chat's row; a session another thread went on
/// from stays, and so do another thread's spool and notes. Again, it takes nothing
/// more and fails nothing.
#[test]
fn an_idle_threads_retention_purge_takes_its_sessions_and_journal_and_keeps_the_thread() {
    let mut fake = Fake::new("purge-idle");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    let other = fake.thread(&mut ids, "claude-code");
    fake.store.note_run_session("claude-code", S1, row.thread.as_str(), 1).unwrap();
    fake.store.note_run_session("antigravity", S2, row.thread.as_str(), 1).unwrap();
    fake.resumes.insert(other.chat.clone(), S2.into());
    let (file, dir) = claude_session(&fake, "-p", S1);
    let shared = antigravity_session(&fake, S2, 10);
    let (unrelated, _) = claude_session(&fake, "-p", S3);
    let work = Path::new(&row.folder).join("notes.md");
    write(&work, 10);
    let journal = journal(&fake, &row.chat, 3);
    spool(&fake, &row.thread, &[(1, true), (2, true), (3, false)]);
    spool(&fake, &other.thread, &[(1, true)]);
    let slot = crate::store::HarnessSlot {
        slot_id: "fg:claude-code".into(),
        harness: "claude-code".into(),
        chat_id: row.chat.clone(),
        session_id: Some(S1.into()),
        cwd: Some(row.folder.clone()),
        last_seen_seq: 3,
        used_tokens: 0,
        generation: 1,
        state: crate::store::HarnessSlotState::Foreground,
        updated_at: 1,
        checkpoint: crate::store::SlotCheckpoint::default(),
    };
    fake.store.set_harness_session(&row.thread, &slot).unwrap();
    for thread in [&row.thread, &other.thread] {
        fake.store.note_ended_work(thread, "> - b1 · ./deploy.sh dev").unwrap();
    }
    let cut = |thread: &ThreadId| crate::store::InterruptedBackground {
        thread: thread.clone(),
        tasks: vec![pill_proto::wire::DrainedTask { id: "b1".into(), label: "./deploy.sh dev".into() }],
        why: String::new(),
        at: 0,
    };
    fake.store.keep_interrupted_background(&[cut(&row.thread), cut(&other.thread)]).unwrap();
    fake.must_exist_at_flush = vec![file.clone()];
    fake.gate_held_at_flush = true;
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done);
    assert_eq!(fake.store.ended_work(&row.thread).unwrap(), None, "the command lines its next turn was owed go");
    assert!(fake.store.ended_work(&other.thread).unwrap().is_some(), "another thread's stay");
    assert_eq!(fake.store.interrupted_background(1).unwrap(), [cut(&other.thread)], "nor does the next start tell them, but for another thread's");
    assert!(!file.exists() && !dir.exists(), "its session is gone");
    assert!(!journal.exists(), "and its journal");
    assert!(shared.iter().all(|path| path.exists()), "a session another thread resumes stays");
    assert!(unrelated.exists());
    assert!(work.exists(), "its folder and worktree stay");
    assert!(fake.store.thread(&row.thread).unwrap().is_some(), "and its row");
    assert_eq!(fake.calls(), ["flush claude-code".to_owned(), format!("purge doc {}", row.chat), format!("discard {}", row.chat)], "never its chat deleted");
    assert_eq!(spooled(&fake, &row.thread), vec![3], "what the hub holds goes; what it waits for stays");
    assert_eq!(spooled(&fake, &other.thread), vec![1], "another thread's stays");
    let slots = fake.store.harness_sessions(&row.thread).unwrap();
    assert_eq!(slots.len(), 1, "its slot stays");
    assert_eq!(slots[0].session_id, None, "naming no purged session");
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done, "again: nothing left, nothing fails");
    assert_eq!(spooled(&fake, &row.thread), vec![3]);
}

/// A thread with a turn or live work running is never purged under it: its
/// sessions, journal, conversation and spool stay until it is idle.
#[test]
fn a_busy_threads_retention_purge_waits_and_takes_nothing() {
    let mut fake = Fake::new("purge-busy");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    fake.store.note_run_session("claude-code", S1, row.thread.as_str(), 1).unwrap();
    let (file, _) = claude_session(&fake, "-p", S1);
    let journal = journal(&fake, &row.chat, 3);
    spool(&fake, &row.thread, &[(1, true)]);
    fake.busy.insert(row.chat.clone());
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Busy);
    assert!(file.exists() && journal.exists(), "nothing is taken from a running turn");
    assert!(fake.calls().is_empty());
    assert_eq!(spooled(&fake, &row.thread), vec![1]);
    fake.busy.clear();
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done, "once idle, it goes");
    assert!(!file.exists() && !journal.exists());
    assert!(spooled(&fake, &row.thread).is_empty());
}

/// A deferred purge is done by the hub's fresh session instead: the
/// rotation purges the old sessions, the engine's copy and the pieces kept
/// to send again before the fresh one starts, and supersedes the deferral,
/// so its watcher (of that generation) never takes the new session. A
/// follower still reading the journal of the turn just ended never holds
/// the rotation back: the journal alone is left to it. Only live work does
/// (nothing taken, still deferred). A thread with no purge deferred rotates
/// with nothing taken.
#[test]
fn a_rotation_does_a_deferred_purge_first_and_supersedes_its_watcher() {
    let mut fake = Fake::new("purge-rotation");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    let other = fake.thread(&mut ids, "claude-code");
    fake.store.note_run_session("claude-code", S1, row.thread.as_str(), 1).unwrap();
    let (file, _) = claude_session(&fake, "-p", S1);
    let journal = journal(&fake, &row.chat, 3);
    spool(&fake, &row.thread, &[(1, true)]);
    assert_eq!(purge_before_rotation(&fake, &other.thread, &other), None, "no purge deferred: nothing taken");
    assert!(file.exists());
    let generation = defer_entry(&row.thread).expect("deferred");
    assert_eq!(defer_entry(&row.thread), None, "one watcher a thread");
    // Live work: nothing taken, the rotation waits.
    fake.busy.insert(row.chat.clone());
    assert_eq!(purge_before_rotation(&fake, &row.thread, &row), Some(RotationPurge::Busy));
    assert!(file.exists() && journal.exists() && deferred_stands(&row.thread, generation), "still deferred, nothing taken");
    fake.busy.clear();
    // Followed: rotated all the same, its journal left to the follower.
    fake.followed.insert(row.thread.clone());
    assert_eq!(purge_before_rotation(&fake, &row.thread, &row), Some(RotationPurge::Done { journal_owed: true }), "a follower never holds the rotation back");
    assert!(!file.exists(), "the old session goes before the fresh one starts");
    assert!(spooled(&fake, &row.thread).is_empty(), "and the pieces kept to send again");
    assert!(fake.calls().contains(&format!("purge doc {}", row.chat)), "and the engine's copy");
    assert!(journal.exists() && !fake.calls().contains(&format!("discard {}", row.chat)), "the journal is left to its follower");
    assert!(!deferred_stands(&row.thread, generation) && !is_deferred(&row.thread), "its watcher is superseded: it never takes the fresh session");
    // A session made after it is never taken by the superseded watcher.
    fake.store.note_run_session("claude-code", S2, row.thread.as_str(), 2).unwrap();
    let (fresh, _) = claude_session(&fake, "-p", S2);
    assert_eq!(purge_before_rotation(&fake, &row.thread, &row), None, "no purge deferred any more");
    assert!(fresh.exists());
    // Unfollowed, a later deferred purge's rotation takes the journal too.
    let again = defer_entry(&row.thread).expect("a later purge defers anew");
    assert_ne!(again, generation);
    assert!(!deferred_stands(&row.thread, generation) && deferred_stands(&row.thread, again), "the old watcher's generation never stands again");
    fake.followed.clear();
    assert_eq!(purge_before_rotation(&fake, &row.thread, &row), Some(RotationPurge::Done { journal_owed: false }));
    assert!(!journal.exists());
}

/// A turn that starts between the purge's first look and its taking (its
/// process came back, or a follower began reading its journal for the hub
/// as the turn opened) leaves the purge busy, with nothing taken: the
/// purge looks again under the gate a follower's start takes, and is
/// deferred.
#[test]
fn a_turn_started_before_the_purge_takes_anything_leaves_it_busy() {
    let mut fake = Fake::new("purge-race");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    fake.store.note_run_session("claude-code", S1, row.thread.as_str(), 1).unwrap();
    let (file, _) = claude_session(&fake, "-p", S1);
    let journal = journal(&fake, &row.chat, 3);
    // Its follower started: a turn opened after the purge's first look.
    fake.followed.insert(row.thread.clone());
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Busy);
    assert!(file.exists() && journal.exists() && fake.calls().is_empty(), "nothing is taken from under its follower");
    fake.followed.clear();
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done, "its follower gone, it goes");
}

fn sorted(mut chats: Vec<String>) -> Vec<String> {
    chats.sort();
    chats
}

/// What a purge takes of a thread, under the gate its callers hold.
fn taken(fake: &Fake, row: &ThreadRow) -> Swept {
    let _gate = gate();
    take_sessions(fake, &row.thread, row).0
}

/// A purge takes the pictures stored for the thread's chat and for each of
/// its slots' chats, once each and in one look, counted with their bytes;
/// not another thread's. Those of a slot still at work are owed, and holding
/// the purge back is not its to do: they go by themselves once it is idle.
#[test]
fn a_purge_takes_the_pictures_of_the_threads_chats_but_a_busy_slots() {
    let mut fake = Fake::new("purge-pictures");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    let other = fake.thread(&mut ids, "claude-code");
    let (idle, draining) = (uuid::Uuid::new_v4().to_string(), uuid::Uuid::new_v4().to_string());
    slot(&fake, &row.thread, "claude-code", &row.chat, "foreground");
    slot(&fake, &row.thread, "codex", &idle, "idle");
    slot(&fake, &row.thread, "codex-2", &idle, "idle");
    slot(&fake, &row.thread, "unnamed", "", "idle");
    slot(&fake, &row.thread, "drain-1", &draining, "draining");
    for (chat, files, bytes) in [(&row.chat, 2, 20), (&idle, 1, 5), (&draining, 3, 300), (&other.chat, 4, 4000)] {
        fake.pictures(chat, files, bytes);
    }
    fake.busy.insert(draining.clone());
    let swept = taken(&fake, &row);
    assert_eq!((swept.images, swept.bytes, swept.errors, swept.images_owed), (3, 25, 0, 1));
    assert!(swept.took_anything());
    assert_eq!(fake.image_looks.load(Ordering::Relaxed), 1);
    assert_eq!(fake.image_calls(), sorted(vec![row.chat.clone(), idle.clone()]), "each once, never an unnamed chat's");
    assert!(fake.has_pictures(&draining), "a slot at work keeps its pictures");

    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done, "the thread itself is idle");
    let mut swept = Swept::default();
    retry_owed_images(&fake, Some(&row.thread), &mut swept);
    assert_eq!((swept.images, swept.errors, swept.images_owed), (0, 0, 1), "at work still");
    assert!(fake.has_pictures(&draining));
    fake.busy.clear();
    let mut swept = Swept::default();
    retry_owed_images(&fake, Some(&other.thread), &mut swept);
    assert_eq!(swept, Swept::default(), "another thread owes nothing");
    retry_owed_images(&fake, Some(&row.thread), &mut swept);
    assert_eq!((swept.images, swept.bytes, swept.images_owed), (3, 300, 0));
    assert!(!fake.has_pictures(&draining), "idle, they go");
    assert!(fake.store.images_owed(None).unwrap().is_empty());
    assert!(fake.has_pictures(&other.chat), "another thread's stay");
}

/// A chat another thread here runs in, as its own or as a slot's, keeps its
/// pictures through a purge and a removal.
#[test]
fn a_chat_another_thread_runs_in_keeps_its_pictures() {
    let fake = Fake::new("shared-pictures");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    let other = fake.thread(&mut ids, "claude-code");
    let (slotted, own) = (uuid::Uuid::new_v4().to_string(), uuid::Uuid::new_v4().to_string());
    // The other's own chat, and one of its slots', are slots' of this one too.
    slot(&fake, &row.thread, "a", &other.chat, "idle");
    slot(&fake, &row.thread, "b", &slotted, "idle");
    slot(&fake, &row.thread, "c", &own, "idle");
    slot(&fake, &other.thread, "b", &slotted, "idle");
    let all = [&row.chat, &other.chat, &slotted, &own];
    for chat in all {
        fake.pictures(chat, 1, 1);
    }
    assert!(fake.store.other_thread_uses_chat(&row.thread, &other.chat).unwrap() && fake.store.other_thread_uses_chat(&row.thread, &slotted).unwrap());
    assert!(!fake.store.other_thread_uses_chat(&row.thread, &own).unwrap() && !fake.store.other_thread_uses_chat(&row.thread, &row.chat).unwrap());
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done);
    assert_eq!(fake.image_calls(), sorted(vec![row.chat.clone(), own.clone()]));
    for chat in all {
        fake.pictures(chat, 1, 1);
    }
    let swept = remove_thread(&fake, &row.thread, Some(&row), true);
    assert_eq!((swept.images, swept.errors), (2, 0));
    assert_eq!(fake.image_calls(), sorted(vec![row.chat.clone(), own.clone()]));
    assert!(fake.has_pictures(&other.chat) && fake.has_pictures(&slotted));
    // The other gone too, nothing holds them.
    assert_eq!(remove_thread(&fake, &other.thread, Some(&other), true).images, 2);
    assert!(!fake.has_pictures(&other.chat) && !fake.has_pictures(&slotted));
}

/// A chat another thread is at work in is that thread's: one purged beside it
/// owes nothing of it, and one that owed it before (it was its alone then)
/// owes it no longer once tried again. They go as the last of them does.
#[test]
fn a_chat_another_thread_is_at_work_in_is_not_owed() {
    let mut fake = Fake::new("shared-at-work");
    let mut ids = IdGen::new();
    let (row, other) = (fake.thread(&mut ids, "claude-code"), fake.thread(&mut ids, "claude-code"));
    let chat = uuid::Uuid::new_v4().to_string();
    slot(&fake, &row.thread, "a", &chat, "draining");
    fake.pictures(&chat, 1, 1);
    fake.busy.insert(chat.clone());
    assert_eq!(taken(&fake, &row).images_owed, 1, "its alone, and at work");
    assert_eq!(fake.store.images_owed(None).unwrap(), [(row.thread.clone(), chat.clone())]);

    slot(&fake, &other.thread, "a", &chat, "foreground");
    let mut swept = Swept::default();
    retry_owed_images(&fake, None, &mut swept);
    assert_eq!(swept, Swept::default());
    assert!(fake.store.images_owed(None).unwrap().is_empty(), "the other thread's now");
    let swept = taken(&fake, &row);
    assert_eq!((swept.images, swept.images_owed, swept.errors), (0, 0, 0), "purged again with the other at work in it");
    assert!(fake.store.images_owed(None).unwrap().is_empty() && fake.has_pictures(&chat));

    let swept = remove_thread(&fake, &row.thread, Some(&row), true);
    assert_eq!((swept.images, swept.images_owed), (0, 0));
    assert!(fake.store.images_owed(None).unwrap().is_empty() && fake.has_pictures(&chat));
    fake.busy.clear();
    assert_eq!(remove_thread(&fake, &other.thread, Some(&other), true).images, 1);
    assert!(!fake.has_pictures(&chat));
}

/// A thread purged once it has left a chat has no claim to it any more: one
/// that runs there after that has its own pictures taken by its own purge,
/// not left for the first, which is never purged again.
#[test]
fn a_chat_left_and_purged_is_the_next_threads_alone() {
    let fake = Fake::new("left-and-purged");
    let mut ids = IdGen::new();
    let (first, next) = (fake.thread(&mut ids, "claude-code"), fake.thread(&mut ids, "claude-code"));
    let chat = uuid::Uuid::new_v4().to_string();
    for runs_in in [&chat, &uuid::Uuid::new_v4().to_string()] {
        assert!(fake.store.set_thread_chat_at(&first.thread, runs_in, 0).unwrap());
    }
    assert!(fake.store.chats_of_thread(&first.thread).unwrap().contains(&chat) && !fake.store.has_thread_or_slot_chat(&chat).unwrap(), "left");
    fake.pictures(&chat, 1, 1);
    assert_eq!(taken(&fake, &first).images, 1);

    slot(&fake, &next.thread, "a", &chat, "idle");
    fake.pictures(&chat, 2, 20);
    let swept = taken(&fake, &next);
    assert_eq!((swept.images, swept.images_owed, swept.errors), (2, 0, 0));
    assert!(!fake.has_pictures(&chat));
}

/// Two threads owe a chat one of them still runs in: the other's debt, let go
/// in the same look, does not keep the pictures from going.
#[test]
fn a_debt_let_go_does_not_hold_anothers_back() {
    let fake = Fake::new("owed-by-both");
    let mut ids = IdGen::new();
    let (a, b) = (fake.thread(&mut ids, "claude-code"), fake.thread(&mut ids, "claude-code"));
    fake.pictures(&b.chat, 1, 1);
    for thread in [&a.thread, &b.thread] {
        fake.store.owe_images(thread, &b.chat).unwrap();
    }
    let mut swept = Swept::default();
    retry_owed_images(&fake, None, &mut swept);
    assert_eq!((swept.images, swept.images_owed, swept.errors), (1, 0, 0));
    assert!(fake.store.images_owed(None).unwrap().is_empty());
}

/// Two living threads owe a chat only one of them still runs in, and each is
/// tried by itself, as its own watcher does: the one that has left it lets go
/// for good, and the pictures go with the other's try, at once or once the
/// chat is no longer at work.
#[test]
fn two_threads_that_owe_a_chat_are_each_tried_alone() {
    let mut fake = Fake::new("owed-tried-alone");
    let mut ids = IdGen::new();
    for at_work in [false, true] {
        let (left, other) = (fake.thread(&mut ids, "claude-code"), fake.thread(&mut ids, "claude-code"));
        let chat = other.chat.clone();
        fake.pictures(&chat, 2, 20);
        for thread in [&left.thread, &other.thread] {
            fake.store.owe_images(thread, &chat).unwrap();
        }
        if at_work {
            fake.busy.insert(chat.clone());
        }
        let retry = |fake: &Fake, thread: &ThreadId| {
            let mut swept = Swept::default();
            retry_owed_images(fake, Some(thread), &mut swept);
            (swept.images, swept.images_owed, swept.errors)
        };
        assert_eq!(retry(&fake, &left.thread), (0, 0, 0), "the other's, which runs there");
        assert_eq!(fake.store.chats_of_thread(&left.thread).unwrap(), std::slice::from_ref(&left.chat), "left, and no claim to it kept");
        if at_work {
            assert_eq!(retry(&fake, &other.thread), (0, 1, 0), "at work still");
            fake.busy.clear();
        }
        assert_eq!(retry(&fake, &other.thread), (2, 0, 0), "at work: {at_work}");
        assert!(!fake.has_pictures(&chat) && fake.store.images_owed(None).unwrap().is_empty());
    }
}

/// All of a chat owed by two threads, one of which has left it: that one's
/// try takes neither its doc, its journal nor the files kept of a doc of its
/// that went before, and the other's then takes them all.
#[test]
fn a_shared_chats_doc_and_kept_files_are_the_others_to_take() {
    let fake = Fake::new("owed-all-by-both");
    let mut ids = IdGen::new();
    let (left, other) = (fake.thread(&mut ids, "claude-code"), fake.thread(&mut ids, "claude-code"));
    let chat = &other.chat;
    let run = journal(&fake, chat, 1);
    let swept_doc = fake.names_files("swept");
    fake.store.remember_untagged_media(chat, &swept_doc).unwrap();
    fake.forget_names("swept");
    fake.names_files(chat);
    for thread in [&left.thread, &other.thread] {
        fake.store.owe_chat_purge(thread, chat).unwrap();
    }
    let retry = |thread: &ThreadId| {
        let mut swept = Swept::default();
        retry_owed_images(&fake, Some(thread), &mut swept);
        swept
    };
    assert_eq!(retry(&left.thread), Swept::default());
    assert!(fake.calls().is_empty() && run.exists() && fake.doc_files.lock().unwrap().contains_key(chat));
    assert_eq!((fake.untagged().len(), fake.store.untagged_media(chat).unwrap()), (4, swept_doc));
    assert_eq!(fake.store.chats_of_thread(&left.thread).unwrap(), std::slice::from_ref(&left.chat), "no claim to it kept");
    assert_eq!(fake.store.owed_chats(None).unwrap(), [(other.thread.clone(), chat.clone(), Store::OWED_ALL)]);

    let swept = retry(&other.thread);
    assert_eq!((swept.images, swept.journals, swept.images_owed, swept.errors), (4, 1, 0, 0));
    assert!(fake.untagged().is_empty() && !run.exists() && fake.doc_files.lock().unwrap().is_empty());
    assert!(fake.store.untagged_media(chat).unwrap().is_empty() && fake.store.owed_chats(None).unwrap().is_empty());
}

/// A thread that still runs in a chat another runs in too stays noted there,
/// owing nothing: as its own chat, or as one of its slots'.
#[test]
fn a_thread_still_in_a_shared_chat_keeps_its_place_there() {
    let fake = Fake::new("shared-still-there");
    let mut ids = IdGen::new();
    let (row, other) = (fake.thread(&mut ids, "claude-code"), fake.thread(&mut ids, "claude-code"));
    let slotted = uuid::Uuid::new_v4().to_string();
    slot(&fake, &row.thread, "a", &slotted, "idle");
    for chat in [&row.chat, &slotted] {
        slot(&fake, &other.thread, chat, chat, "idle");
        fake.store.owe_images(&row.thread, chat).unwrap();
        fake.pictures(chat, 1, 1);
    }
    let mut swept = Swept::default();
    retry_owed_images(&fake, Some(&row.thread), &mut swept);
    assert_eq!(swept, Swept::default());
    assert!(fake.store.images_owed(None).unwrap().is_empty());
    assert_eq!(fake.store.chats_of_thread(&row.thread).unwrap(), sorted(vec![row.chat.clone(), slotted.clone()]));
    assert!(fake.has_pictures(&row.chat) && fake.has_pictures(&slotted));
}

/// Whether another thread runs in a chat cannot be read: its pictures stay,
/// and the purge says it failed at them.
#[test]
fn pictures_stay_when_whose_chat_it_is_cannot_be_read() {
    let fake = Fake::new("unread-pictures");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    fake.pictures(&row.chat, 1, 1);
    let db = rusqlite::Connection::open(fake.data.join("node.sqlite3")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.execute_batch("ALTER TABLE thread_harness_sessions RENAME TO away").unwrap();
    let mut swept = Swept::default();
    {
        let _gate = gate();
        purge_thread_images(&fake, &row.thread, Some(&row), BusyChat::Leave, &mut swept);
    }
    assert_eq!((swept.images, swept.errors, swept.images_owed), (0, 2, 1), "neither its slots nor its chat's other threads");
    assert!(fake.image_calls().is_empty() && fake.has_pictures(&row.chat));
    // Owed, so gone by the next sweep once it can be read.
    db.execute_batch("ALTER TABLE away RENAME TO thread_harness_sessions").unwrap();
    let swept = sweep(&fake, &config(), SystemTime::now());
    assert_eq!((swept.images, swept.images_owed), (1, 0));
    assert!(!fake.has_pictures(&row.chat));
}

/// A purged thread's own chat is another's too: its doc goes, the files it
/// alone names stay and are kept for the other, whose removal takes them.
#[test]
fn files_a_shared_own_chats_doc_named_go_with_the_other_thread() {
    let fake = Fake::new("shared-own-names");
    let mut ids = IdGen::new();
    let (row, other) = (fake.thread(&mut ids, "claude-code"), fake.thread(&mut ids, "claude-code"));
    slot(&fake, &other.thread, "a", &row.chat, "idle");
    let named = fake.names_files(&row.chat);

    let swept = taken(&fake, &row);
    assert_eq!((swept.images, swept.images_owed, swept.errors), (0, 0, 0), "the other's to take");
    assert!(fake.calls().contains(&format!("purge doc {}", row.chat)) && fake.doc_files.lock().unwrap().is_empty(), "the doc goes all the same");
    assert_eq!((fake.untagged().len(), fake.store.untagged_media(&row.chat).unwrap()), (2, named));

    assert_eq!(remove_thread(&fake, &row.thread, Some(&row), true).images, 0, "the other still runs there");
    assert_eq!(fake.untagged().len(), 2);
    let swept = remove_thread(&fake, &other.thread, Some(&other), true);
    assert_eq!((swept.images, swept.errors), (2, 0));
    assert!(fake.untagged().is_empty() && fake.store.untagged_media(&row.chat).unwrap().is_empty());
}

/// Whether another thread runs in a purged thread's own chat cannot be read:
/// its doc goes, and the files it alone names are kept for the retry.
#[test]
fn files_a_docs_unread_chat_named_go_with_the_retry() {
    let fake = Fake::new("unread-own-names");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    let named = fake.names_files(&row.chat);
    fake.say(&[&row.chat]);
    fake.db().execute_batch("ALTER TABLE thread_harness_sessions RENAME TO away").unwrap();
    assert!(fake.store.other_thread_uses_chat(&row.thread, &row.chat).is_err());

    let swept = taken(&fake, &row);
    assert_eq!((swept.images, swept.images_owed), (0, 1));
    assert!(fake.calls().contains(&format!("purge doc {}", row.chat)) && fake.doc_files.lock().unwrap().is_empty(), "the doc goes all the same");
    assert!(fake.previews().is_empty(), "nor does its row quote it: the retry owes pictures alone");
    assert_eq!((fake.untagged().len(), fake.store.untagged_media(&row.chat).unwrap()), (2, named));

    fake.db().execute_batch("ALTER TABLE away RENAME TO thread_harness_sessions").unwrap();
    assert_eq!(owed_of(&fake), [(row.chat.clone(), Store::OWED_IMAGES)]);
    let mut swept = Swept::default();
    assert_eq!(retry_owed_images(&fake, None, &mut swept), 1);
    assert_eq!((swept.images, swept.images_owed, swept.errors), (2, 0, 0));
    assert!(fake.untagged().is_empty() && owed_of(&fake).is_empty() && fake.store.untagged_media(&row.chat).unwrap().is_empty());
}

/// A purged thread's own chat is at work again once its caller has looked:
/// its doc goes, and the files it alone names are kept for the retry, which
/// takes them once it is done.
#[test]
fn files_a_busy_own_chats_doc_named_go_once_it_is_idle() {
    let mut fake = Fake::new("busy-own-names");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    let named = fake.names_files(&row.chat);
    fake.say(&[&row.chat]);
    fake.busy.insert(row.chat.clone());

    let swept = taken(&fake, &row);
    assert_eq!((swept.images, swept.images_owed, swept.errors), (0, 1, 0));
    assert!(fake.image_calls().is_empty(), "at work: none of its files are taken");
    assert!(fake.calls().contains(&format!("purge doc {}", row.chat)) && fake.doc_files.lock().unwrap().is_empty(), "the doc goes all the same");
    assert!(fake.previews().is_empty(), "nor does its row quote it: the retry owes pictures alone");
    assert_eq!((fake.untagged().len(), fake.store.untagged_media(&row.chat).unwrap()), (2, named.clone()));
    assert_eq!(owed_of(&fake), [(row.chat.clone(), Store::OWED_IMAGES)]);

    // At work still: what is kept stays.
    assert_eq!(retry_owed_images(&fake, None, &mut Swept::default()), 0);
    assert_eq!((fake.untagged().len(), fake.store.untagged_media(&row.chat).unwrap()), (2, named));

    fake.busy.clear();
    let mut swept = Swept::default();
    assert_eq!(retry_owed_images(&fake, None, &mut swept), 1);
    assert_eq!((swept.images, swept.images_owed, swept.errors), (2, 0, 0));
    assert!(fake.untagged().is_empty() && owed_of(&fake).is_empty() && fake.store.untagged_media(&row.chat).unwrap().is_empty());
}

/// What the doc of a purged thread's own chat alone names cannot be kept for
/// the other thread there: an error of its own, and the doc goes all the
/// same.
#[test]
fn names_a_shared_own_chat_cannot_keep_are_an_error() {
    let fake = Fake::new("unkept-own-names");
    let mut ids = IdGen::new();
    let (row, other) = (fake.thread(&mut ids, "claude-code"), fake.thread(&mut ids, "claude-code"));
    slot(&fake, &other.thread, "a", &row.chat, "idle");
    fake.names_files(&row.chat);

    fake.db().execute_batch("ALTER TABLE chat_untagged_media RENAME TO away").unwrap();
    let swept = taken(&fake, &row);
    fake.db().execute_batch("ALTER TABLE away RENAME TO chat_untagged_media").unwrap();
    assert_eq!((swept.images, swept.images_owed, swept.errors), (0, 0, 1), "the names alone failed");
    assert!(fake.store.untagged_media(&row.chat).unwrap().is_empty());
    assert!(fake.calls().contains(&format!("purge doc {}", row.chat)) && fake.doc_files.lock().unwrap().is_empty(), "the doc goes all the same");
}

/// Which chats it has run in cannot be read: all of them are owed.
#[test]
fn pictures_are_owed_when_the_threads_chats_cannot_be_read() {
    let fake = Fake::new("unread-chats");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    fake.store.owe_thread_purge(&row.thread, None).unwrap();
    assert_eq!(fake.store.images_owed(None).unwrap(), [(row.thread.clone(), row.chat.clone())]);
    let db = rusqlite::Connection::open(fake.data.join("node.sqlite3")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.execute_batch("ALTER TABLE thread_chats RENAME TO away").unwrap();
    let mut swept = Swept::default();
    retry_owed_images(&fake, None, &mut swept);
    assert_eq!((swept.errors, swept.images), (1, 0), "said, and nothing taken");
    db.execute_batch("ALTER TABLE away RENAME TO thread_chats").unwrap();
    fake.pictures(&row.chat, 1, 1);
    retry_owed_images(&fake, None, &mut swept);
    assert_eq!(swept.images, 1);
}

/// NH-3: the thread leaves chat C1 draining for C2, C1's drain ends, and the
/// thread goes back to the first harness in C2, whose slot names C1 no
/// longer. `row` as it is then, and C1.
fn drained_and_switched_back(fake: &Fake, ids: &mut IdGen) -> (ThreadRow, String) {
    let row = fake.thread(ids, "claude-code");
    drains_and_switches_back(fake, &row)
}

/// [`drained_and_switched_back`], of a thread there already.
fn drains_and_switches_back(fake: &Fake, row: &ThreadRow) -> (ThreadRow, String) {
    let c1 = row.chat.clone();
    let c2 = uuid::Uuid::new_v4().to_string();
    let store = &fake.store;
    let turn = |harness: &str, chat: &str, at| store.note_slot_turn(&row.thread, &format!("fg:{harness}"), harness, chat, &row.folder, "f", "i", at).unwrap();
    turn("claude-code", &c1, 1);
    let left = store.harness_session(&row.thread, "fg:claude-code").unwrap().unwrap();
    store.set_harness_session(&row.thread, &crate::store::HarnessSlot { state: crate::store::HarnessSlotState::Draining, ..left }).unwrap();
    assert!(store.set_thread_chat_at(&row.thread, &c2, 0).unwrap());
    turn("codex", &c2, 2);
    assert!(store.finish_drain(&row.thread, "fg:claude-code", None, 3).unwrap());
    turn("claude-code", &c2, 4);
    assert!(!store.has_thread_or_slot_chat(&c1).unwrap(), "no row of the thread or its slots names it");
    (store.thread(&row.thread).unwrap().unwrap(), c1)
}

/// The pictures of a chat the thread has left go with its purge, and with
/// its removal.
#[test]
fn a_chat_the_thread_has_left_loses_its_pictures_too() {
    let fake = Fake::new("left-pictures");
    let mut ids = IdGen::new();
    let (purged, first) = drained_and_switched_back(&fake, &mut ids);
    let (removed, second) = drained_and_switched_back(&fake, &mut ids);
    for chat in [&first, &purged.chat, &second, &removed.chat] {
        fake.pictures(chat, 1, 1);
    }
    assert_eq!(purge_sessions(&fake, &purged.thread, &purged), Purge::Done);
    assert!(!fake.has_pictures(&first) && !fake.has_pictures(&purged.chat));
    assert!(fake.has_pictures(&second) && fake.has_pictures(&removed.chat));
    let swept = remove_thread(&fake, &removed.thread, Some(&removed), true);
    assert_eq!((swept.images, swept.images_owed, swept.errors), (2, 0, 0));
    assert!(!fake.has_pictures(&second) && !fake.has_pictures(&removed.chat));
    assert!(fake.store.chats_of_thread(&removed.thread).unwrap().is_empty());
}

/// Pictures that could not be removed are owed past the thread's own
/// removal, tried by every sweep (never a dry run), and kept no record of
/// once gone; the chats beside them go at once.
#[test]
fn pictures_that_could_not_be_removed_are_owed_until_they_go() {
    let fake = Fake::new("stuck-pictures");
    let mut ids = IdGen::new();
    let (row, left) = drained_and_switched_back(&fake, &mut ids);
    fake.pictures(&row.chat, 1, 1);
    fake.pictures(&left, 2, 2);
    fake.images_stuck.lock().unwrap().insert(left.clone());
    let owed = || fake.store.images_owed(None).unwrap();
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done);
    assert_eq!(owed(), [(row.thread.clone(), left.clone())]);
    assert!(!fake.has_pictures(&row.chat));
    let swept = remove_thread(&fake, &row.thread, Some(&row), true);
    assert_eq!((swept.images, swept.errors, swept.images_owed), (0, 1, 1));
    assert!(fake.store.thread(&row.thread).unwrap().is_none());
    assert_eq!(owed(), [(row.thread.clone(), left.clone())], "it outlives the thread");
    let swept = sweep(&fake, &config(), SystemTime::now());
    assert_eq!((swept.images, swept.images_owed), (0, 1));
    fake.images_stuck.lock().unwrap().clear();
    fake.image_calls();
    sweep_with_mode(&fake, &config(), SystemTime::now(), SweepMode::DryRun);
    assert!(fake.image_calls().is_empty() && fake.has_pictures(&left), "a dry run takes none");
    let swept = sweep(&fake, &config(), SystemTime::now());
    assert_eq!((swept.images, swept.bytes, swept.images_owed), (2, 2, 0));
    assert!(owed().is_empty() && fake.store.chats_of_thread(&row.thread).unwrap().is_empty());
}

/// Two threads that ran in one chat, each purged with it at work: neither
/// holds the other's back, and its pictures are counted once.
#[test]
fn a_chat_two_threads_owe_is_taken_once() {
    let fake = Fake::new("both-owe");
    let mut ids = IdGen::new();
    let (a, b) = (fake.thread(&mut ids, "claude-code"), fake.thread(&mut ids, "claude-code"));
    let chat = uuid::Uuid::new_v4().to_string();
    fake.pictures(&chat, 2, 20);
    for thread in [&a.thread, &b.thread] {
        fake.store.owe_images(thread, &chat).unwrap();
    }
    let mut swept = Swept::default();
    retry_owed_images(&fake, None, &mut swept);
    assert_eq!((swept.images, swept.bytes, swept.images_owed), (2, 20, 0));
    assert!(fake.store.images_owed(None).unwrap().is_empty());
}

/// Nothing is taken of a thread that is busy or followed; a rotation takes
/// the pictures though a follower still reads the journal.
#[test]
fn a_held_purge_leaves_pictures_and_a_rotation_takes_them() {
    let mut fake = Fake::new("held-pictures");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    let idle = uuid::Uuid::new_v4().to_string();
    slot(&fake, &row.thread, "codex", &idle, "idle");
    fake.pictures(&row.chat, 1, 1);
    fake.pictures(&idle, 1, 1);
    fake.busy.insert(row.chat.clone());
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Busy);
    defer_entry(&row.thread).expect("deferred");
    assert_eq!(purge_before_rotation(&fake, &row.thread, &row), Some(RotationPurge::Busy));
    fake.busy.clear();
    fake.followed.insert(row.thread.clone());
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Busy);
    assert!(fake.image_calls().is_empty());
    assert_eq!(purge_before_rotation(&fake, &row.thread, &row), Some(RotationPurge::Done { journal_owed: true }));
    assert_eq!(fake.image_calls(), sorted(vec![row.chat.clone(), idle.clone()]));
    assert!(!fake.has_pictures(&row.chat) && !fake.has_pictures(&idle));
}

/// A removed thread's pictures go with it, its slots' with no row too. A
/// slot's process still at work (its stop failed) holds none back, and what
/// it stores yet is owed past the removal until it is done.
#[test]
fn a_removed_threads_pictures_go_with_it() {
    let mut fake = Fake::new("remove-pictures");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    let drained = uuid::Uuid::new_v4().to_string();
    slot(&fake, &row.thread, "drain-1", &drained, "draining");
    fake.busy.insert(drained.clone());
    fake.pictures(&row.chat, 2, 7);
    fake.pictures(&drained, 1, 3);
    let swept = remove_thread(&fake, &row.thread, Some(&row), true);
    assert_eq!((swept.images, swept.bytes, swept.errors, swept.images_owed), (3, 10, 0, 1));
    assert_eq!(fake.store.images_owed(None).unwrap(), [(row.thread.clone(), drained.clone())], "at work still, its own chat done");
    fake.pictures(&drained, 1, 5);
    let swept = sweep(&fake, &config(), SystemTime::now());
    assert_eq!((swept.images, swept.images_owed), (0, 1));
    fake.busy.clear();
    let swept = sweep(&fake, &config(), SystemTime::now());
    assert_eq!((swept.images, swept.bytes, swept.images_owed), (1, 5, 0), "stored since the removal, gone with its end");
    assert!(fake.store.images_owed(None).unwrap().is_empty() && fake.store.chats_of_thread(&row.thread).unwrap().is_empty());
    assert_eq!(remove_thread(&fake, &row.thread, Some(&row), true), Swept::default(), "again: nothing left");

    let rowless: ThreadId = ids.id(1);
    slot(&fake, &rowless, "drain-1", &drained, "idle");
    fake.pictures(&drained, 1, 3);
    assert_eq!(remove_thread(&fake, &rowless, None, true).images, 1);
}

/// What is owed of each chat, sorted.
fn owed_of(fake: &Fake) -> Vec<(String, u8)> {
    let mut owed: Vec<_> = fake.store.owed_chats(None).unwrap().into_iter().map(|(_, chat, what)| (chat, what)).collect();
    owed.sort();
    owed
}

/// The engine calls since last asked, sorted.
fn new_calls(fake: &Fake) -> Vec<String> {
    sorted(std::mem::take(&mut *fake.calls.lock().unwrap()))
}

fn doc_and_journal(chats: &[&String]) -> Vec<String> {
    sorted(chats.iter().flat_map(|chat| [format!("purge doc {chat}"), format!("discard {chat}")]).collect())
}

/// The engine calls that delete `chats` whole, as [`Fake`] says them.
fn deleted(chats: &[&String]) -> Vec<String> {
    sorted(chats.iter().flat_map(|chat| [format!("discard {chat}"), format!("delete {chat}")]).collect())
}

/// A purge takes the doc and journal of every chat the thread ran in, but
/// one another thread runs in: a slot's keeps its row in the engine, and one
/// it has left is deleted whole. Those of a slot at work are owed with its
/// pictures, and go once with them.
#[test]
fn a_purge_takes_the_docs_and_journals_of_all_the_threads_chats() {
    let mut fake = Fake::new("purge-docs");
    let mut ids = IdGen::new();
    let (row, left) = drained_and_switched_back(&fake, &mut ids);
    let other = fake.thread(&mut ids, "claude-code");
    let (idle, draining) = (uuid::Uuid::new_v4().to_string(), uuid::Uuid::new_v4().to_string());
    slot(&fake, &row.thread, "codex-2", &idle, "idle");
    slot(&fake, &row.thread, "drain-1", &draining, "draining");
    slot(&fake, &row.thread, "shared", &other.chat, "idle");
    let journals: Vec<PathBuf> = [&row.chat, &left, &idle, &draining, &other.chat].map(|chat| journal(&fake, chat, 2)).into();
    fake.pictures(&draining, 1, 1);
    fake.busy.insert(draining.clone());
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done);
    assert_eq!(new_calls(&fake), sorted([doc_and_journal(&[&row.chat, &idle]), deleted(&[&left])].concat()));
    assert_eq!(journals.iter().map(|path| path.exists()).collect::<Vec<_>>(), [false, false, false, true, true]);
    assert_eq!(owed_of(&fake), [(draining.clone(), Store::OWED_ALL)]);

    let mut swept = Swept::default();
    retry_owed_images(&fake, None, &mut swept);
    assert_eq!((swept.images_owed, new_calls(&fake)), (1, vec![]), "at work still");
    fake.busy.clear();
    let mut swept = Swept::default();
    retry_owed_images(&fake, None, &mut swept);
    assert_eq!((swept.images, swept.images_owed, swept.errors), (1, 0, 0));
    assert_eq!(new_calls(&fake), doc_and_journal(&[&draining]));
    assert!(!journals[3].exists() && journals[4].exists());
    retry_owed_images(&fake, None, &mut swept);
    assert!(new_calls(&fake).is_empty() && owed_of(&fake).is_empty(), "once");
}

/// Pictures that cannot be removed never hold a chat's doc and journal
/// back, and trying them again never takes the doc again: not the thread's
/// own, which a fresh session writes in by then, nor another of its chats'.
#[test]
fn stuck_pictures_never_hold_a_doc_back_nor_take_it_twice() {
    let fake = Fake::new("stuck-docs");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    let idle = uuid::Uuid::new_v4().to_string();
    slot(&fake, &row.thread, "codex", &idle, "idle");
    // All of its own chat was owed before: a slot it took up again.
    fake.store.owe_chat_purge(&row.thread, &row.chat).unwrap();
    fake.images_stuck.lock().unwrap().extend([row.chat.clone(), idle.clone()]);
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done);
    assert_eq!(new_calls(&fake), doc_and_journal(&[&row.chat, &idle]));
    let pictures = |chats: [&String; 2]| {
        let mut owed: Vec<_> = chats.map(|chat| (chat.clone(), Store::OWED_IMAGES)).into();
        owed.sort();
        owed
    };
    assert_eq!(owed_of(&fake), pictures([&row.chat, &idle]));
    let mut swept = Swept::default();
    retry_owed_images(&fake, None, &mut swept);
    assert_eq!((swept.errors, swept.images_owed), (2, 2));
    fake.images_stuck.lock().unwrap().clear();
    retry_owed_images(&fake, None, &mut swept);
    assert!(new_calls(&fake).is_empty() && owed_of(&fake).is_empty());

    // The same of what was owed whole: its doc goes, its pictures stay owed.
    fake.store.owe_chat_purge(&row.thread, &idle).unwrap();
    fake.images_stuck.lock().unwrap().insert(idle.clone());
    retry_owed_images(&fake, None, &mut swept);
    assert_eq!(new_calls(&fake), doc_and_journal(&[&idle]));
    assert_eq!(owed_of(&fake), [(idle.clone(), Store::OWED_IMAGES)]);
}

/// The row the engine keeps of a chat loses the start of its last message
/// with the chat's doc: the thread's own, another's slot in it or not, and a
/// slot's once it is idle. Not a slot's that another thread runs in, whose
/// doc stays, nor one written since by a retry for its pictures alone.
#[test]
fn a_purge_blanks_the_last_message_on_the_rows_it_keeps() {
    let mut fake = Fake::new("blanked-rows");
    let mut ids = IdGen::new();
    let (row, other) = (fake.thread(&mut ids, "claude-code"), fake.thread(&mut ids, "claude-code"));
    let (idle, busy) = (uuid::Uuid::new_v4().to_string(), uuid::Uuid::new_v4().to_string());
    slot(&fake, &row.thread, "codex", &idle, "idle");
    slot(&fake, &row.thread, "drain-1", &busy, "draining");
    slot(&fake, &row.thread, "shared", &other.chat, "idle");
    fake.say(&[&row.chat, &idle, &busy, &other.chat]);
    fake.busy.insert(row.chat.clone());
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Busy);
    assert_eq!(fake.previews().len(), 4, "at work: nothing is taken");

    fake.busy = HashSet::from([busy.clone()]);
    fake.images_stuck.lock().unwrap().insert(row.chat.clone());
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done);
    assert_eq!(fake.previews(), sorted(vec![busy.clone(), other.chat.clone()]));

    // A message since, in its own chat, whose pictures alone are owed.
    fake.say(&[&row.chat]);
    fake.busy.clear();
    fake.images_stuck.lock().unwrap().clear();
    let mut swept = Swept::default();
    retry_owed_images(&fake, None, &mut swept);
    assert_eq!((swept.images_owed, swept.errors), (0, 0));
    assert_eq!(fake.previews(), sorted(vec![row.chat.clone(), other.chat.clone()]));

    // Its own chat, a slot's of another thread: its doc goes, so this too.
    assert_eq!(purge_sessions(&fake, &other.thread, &other), Purge::Done);
    assert!(fake.calls().contains(&format!("purge doc {}", other.chat)));
    assert_eq!(fake.previews(), std::slice::from_ref(&row.chat));
}

/// What is owed of a chat a follower reads again keeps its row as it is,
/// until the follower is done.
#[test]
fn a_followed_chats_row_is_blanked_once_its_doc_goes() {
    let mut fake = Fake::new("blanked-followed");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    fake.store.owe_chat_purge(&row.thread, &row.chat).unwrap();
    fake.say(&[&row.chat]);
    fake.followed.insert(row.thread.clone());
    retry_owed_images(&fake, None, &mut Swept::default());
    assert_eq!(fake.previews(), std::slice::from_ref(&row.chat));
    fake.followed.clear();
    retry_owed_images(&fake, None, &mut Swept::default());
    assert!(fake.previews().is_empty() && owed_of(&fake).is_empty());
}

/// Whose a chat is cannot be read: its doc and journal stay with its
/// pictures, all owed; the thread's own chat's doc goes all the same.
#[test]
fn docs_stay_when_whose_chat_it_is_cannot_be_read() {
    let fake = Fake::new("unread-docs");
    let mut ids = IdGen::new();
    let (row, left) = drained_and_switched_back(&fake, &mut ids);
    let db = rusqlite::Connection::open(fake.data.join("node.sqlite3")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.execute_batch("ALTER TABLE thread_harness_sessions RENAME TO away").unwrap();
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done);
    assert_eq!(new_calls(&fake), doc_and_journal(&[&row.chat]));
    let mut owed = vec![(row.chat.clone(), Store::OWED_IMAGES), (left.clone(), Store::OWED_ALL)];
    owed.sort();
    assert_eq!(owed_of(&fake), owed);
    // A removal deletes none it cannot tell is the thread's alone. Known to
    // be, with the thread gone, it goes from the engine whole.
    remove_thread(&fake, &row.thread, Some(&row), true);
    assert!(new_calls(&fake).is_empty());
    db.execute_batch("ALTER TABLE away RENAME TO thread_harness_sessions").unwrap();
    db.execute("DELETE FROM thread_harness_sessions", []).unwrap();
    db.execute("DELETE FROM threads WHERE thread = ?1", [row.thread.as_str()]).unwrap();
    let mut swept = Swept::default();
    retry_owed_images(&fake, None, &mut swept);
    assert_eq!((swept.images_owed, swept.errors), (0, 0));
    assert_eq!(new_calls(&fake), deleted(&[&row.chat, &left]));
    assert!(owed_of(&fake).is_empty() && fake.store.chats_of_thread(&row.thread).unwrap().is_empty());
}

/// A chat owed whole that the thread runs in again keeps its pictures, its
/// doc and its journal while a follower reads it, however often it is tried,
/// and loses them once none does.
#[test]
fn a_followed_chat_taken_up_again_keeps_its_doc_until_it_is_not() {
    let mut fake = Fake::new("followed-doc");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    let elsewhere = uuid::Uuid::new_v4().to_string();
    for chat in [&row.chat, &elsewhere] {
        fake.store.owe_chat_purge(&row.thread, chat).unwrap();
        fake.pictures(chat, 1, 1);
    }
    let journals = [&row.chat, &elsewhere].map(|chat| journal(&fake, chat, 1));
    fake.followed.insert(row.thread.clone());
    let mut swept = Swept::default();
    assert_eq!(retry_owed_images(&fake, None, &mut swept), 1);
    assert_eq!((swept.images, swept.journals, swept.images_owed, swept.errors), (1, 1, 1, 0));
    assert_eq!(fake.image_calls(), std::slice::from_ref(&elsewhere));
    assert_eq!(new_calls(&fake), deleted(&[&elsewhere]), "its follower reads its own chat alone");
    assert_eq!(owed_of(&fake), [(row.chat.clone(), Store::OWED_ALL)]);
    fake.pictures(&row.chat, 2, 2);
    assert_eq!(retry_owed_images(&fake, None, &mut Swept::default()), 0);
    assert!(fake.image_calls().is_empty() && fake.has_pictures(&row.chat) && new_calls(&fake).is_empty(), "held whole, what came since too");
    assert!(journals[0].exists() && !journals[1].exists());
    fake.followed.clear();
    let mut swept = Swept::default();
    assert_eq!(retry_owed_images(&fake, None, &mut swept), 1);
    assert_eq!((swept.images, swept.journals, swept.images_owed), (2, 1, 0));
    assert_eq!(new_calls(&fake), doc_and_journal(&[&row.chat]));
    assert!(owed_of(&fake).is_empty());
}

/// The files a doc alone names are kept as a sweep drops it, and go with the
/// thread's purge or removal after: an archived thread's, a sub-agent's of
/// an open one (under its chat), and those of a chat the thread has left. Of
/// a chat no thread here ran in, nothing is kept.
#[test]
fn files_a_swept_doc_named_go_with_the_purge_after() {
    let fake = Fake::new("swept-names");
    let mut ids = IdGen::new();
    let archived = fake.thread(&mut ids, "claude-code");
    fake.store.mark_archived(&archived.thread, ms_ago(4 * DAY)).unwrap();
    let open = fake.thread(&mut ids, "claude-code");
    fake.store.touch_active(&open.thread, ms_ago(2 * HOUR_D)).unwrap();
    let sub = format!("{}--sub--one", open.chat);
    let (gone_on, left) = drained_and_switched_back(&fake, &mut ids);
    let orphan = uuid::Uuid::new_v4().to_string();
    let named: Vec<_> = [&archived.chat, &open.chat, &sub, &left, &orphan]
        .map(|doc| {
            fake.doc(doc, 10, 4 * DAY);
            fake.names_files(doc)
        })
        .into();
    fake.store.touch_active(&gone_on.thread, ms_ago(2 * HOUR_D)).unwrap();
    let kept = |chat: &str| fake.store.untagged_media(chat).unwrap();

    sweep_with_mode(&fake, &doc_config(), SystemTime::now(), SweepMode::DryRun);
    assert!(kept(&archived.chat).is_empty(), "a dry run keeps nothing");
    let swept = sweep(&fake, &doc_config(), SystemTime::now());
    assert_eq!((swept.docs_pruned, swept.images, swept.errors), (4, 0, 0));
    assert!(fake.has_doc(&open.chat) && ![&archived.chat, &sub, &left, &orphan].iter().any(|doc| fake.has_doc(doc)));
    assert_eq!(fake.untagged().len(), 10, "a sweep takes no thread's files");
    assert_eq!((kept(&archived.chat), kept(&open.chat), kept(&left)), (named[0].clone(), named[2].clone(), named[3].clone()));
    assert!(kept(&orphan).is_empty() && kept(&sub).is_empty());

    assert_eq!(purge_sessions(&fake, &archived.thread, &archived), Purge::Done);
    assert_eq!(purge_sessions(&fake, &open.thread, &open), Purge::Done);
    let swept = remove_thread(&fake, &gone_on.thread, Some(&gone_on), true);
    assert_eq!((swept.images, swept.errors), (2, 0));
    assert_eq!(fake.untagged(), sorted(named[4].images.iter().chain(&named[4].visuals).cloned().collect()), "the orphan's alone are left");
    for chat in [&archived.chat, &open.chat, &left] {
        assert!(kept(chat).is_empty(), "nothing more is kept of it");
    }
}

/// What a dropped doc named is kept while its files cannot be removed, or
/// their chat is still at work.
#[test]
fn a_swept_docs_files_are_kept_until_they_are_gone() {
    let mut fake = Fake::new("kept-names");
    let mut ids = IdGen::new();
    let (row, stuck) = drained_and_switched_back(&fake, &mut ids);
    let named = fake.names_files(&stuck);
    fake.store.remember_untagged_media(&stuck, &named).unwrap();
    fake.doc_files.lock().unwrap().clear();
    fake.images_stuck.lock().unwrap().insert(stuck.clone());
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done);
    assert_eq!((fake.store.untagged_media(&stuck).unwrap(), fake.untagged().len()), (named.clone(), 2));
    fake.images_stuck.lock().unwrap().clear();
    fake.busy.insert(stuck.clone());
    remove_thread(&fake, &row.thread, Some(&row), true);
    assert_eq!(fake.store.untagged_media(&stuck).unwrap(), named, "at work still");
    fake.busy.clear();
    retry_owed_images(&fake, None, &mut Swept::default());
    assert!(fake.untagged().is_empty() && fake.store.untagged_media(&stuck).unwrap().is_empty());
}

/// The files a doc alone names go with the retry though the first try at
/// them failed and the doc went with it: after a purge, and after a removal.
#[test]
fn files_a_doc_named_go_with_the_retry_of_a_try_that_failed() {
    for removed in [false, true] {
        let fake = Fake::new("failed-names");
        let mut ids = IdGen::new();
        let (row, left) = drained_and_switched_back(&fake, &mut ids);
        let sub = format!("{left}--sub--one");
        for doc in [&row.chat, &left, &sub] {
            fake.names_files(doc);
        }
        let chats = [&row.chat, &left];
        fake.images_stuck.lock().unwrap().extend(chats.map(String::clone));
        if removed {
            let swept = remove_thread(&fake, &row.thread, Some(&row), true);
            assert_eq!((swept.images, swept.images_owed, swept.errors), (0, 2, 2));
        } else {
            assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done);
        }
        assert!(fake.doc_files.lock().unwrap().is_empty(), "the docs go all the same");
        assert_eq!(fake.untagged().len(), 6);
        let mut owed = chats.map(|chat| (chat.clone(), Store::OWED_IMAGES));
        owed.sort();
        assert_eq!(owed_of(&fake), owed);

        // Again while it still fails: what is kept stays.
        retry_owed_images(&fake, None, &mut Swept::default());
        fake.images_stuck.lock().unwrap().clear();
        let mut swept = Swept::default();
        assert_eq!(retry_owed_images(&fake, None, &mut swept), 2);
        assert_eq!((swept.images, swept.images_owed, swept.errors), (6, 0, 0), "removed: {removed}");
        assert!(fake.untagged().is_empty() && owed_of(&fake).is_empty());
        let kept: i64 = fake.db().query_row("SELECT count(*) FROM chat_untagged_media", [], |row| row.get(0)).unwrap();
        assert_eq!(kept, 0, "nothing more is kept of them");
    }
}

/// That they could not be kept for the retry is an error of its own, and
/// holds no doc back.
#[test]
fn names_that_cannot_be_kept_for_a_retry_are_an_error() {
    let fake = Fake::new("unkept-retry");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    fake.names_files(&row.chat);
    fake.images_stuck.lock().unwrap().insert(row.chat.clone());
    fake.db().execute_batch("ALTER TABLE chat_untagged_media RENAME TO away").unwrap();
    let swept = remove_thread(&fake, &row.thread, Some(&row), true);
    fake.db().execute_batch("ALTER TABLE away RENAME TO chat_untagged_media").unwrap();
    assert_eq!((swept.images_owed, swept.errors), (1, 2));
    assert!(fake.calls().contains(&format!("delete {}", row.chat)));
    assert_eq!(owed_of(&fake), [(row.chat.clone(), Store::OWED_IMAGES)]);
}

/// Its pictures failed, and whether a thread runs in it could not be read
/// after: what the doc of the thread's own chat alone names is kept all the
/// same, as the purge drops that doc.
#[test]
fn files_a_doc_named_are_kept_when_who_runs_in_its_chat_cannot_be_read() {
    let mut fake = Fake::new("unread-after");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    let named = fake.names_files(&row.chat);
    fake.images_stuck.lock().unwrap().insert(row.chat.clone());
    let db = Mutex::new(fake.db());
    fake.on_images = Some(Box::new(move || db.lock().unwrap().execute_batch("ALTER TABLE thread_harness_sessions RENAME TO away").unwrap()));
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done);
    fake.on_images = None;
    fake.db().execute_batch("ALTER TABLE away RENAME TO thread_harness_sessions").unwrap();
    assert!(fake.doc_files.lock().unwrap().is_empty(), "its doc went");
    assert_eq!(fake.store.untagged_media(&row.chat).unwrap(), named);
    assert_eq!(owed_of(&fake), [(row.chat.clone(), Store::OWED_IMAGES)]);

    fake.images_stuck.lock().unwrap().clear();
    let mut swept = Swept::default();
    retry_owed_images(&fake, None, &mut swept);
    assert_eq!((swept.images, swept.images_owed, swept.errors), (2, 0, 0));
    assert!(fake.untagged().is_empty() && fake.store.untagged_media(&row.chat).unwrap().is_empty());
}

/// A sweep takes what is owed of a chat before it looks at the docs, and
/// drops none of a chat still owed: neither its own nor a sub-agent's.
#[test]
fn a_sweep_never_drops_the_doc_of_a_chat_still_owed() {
    let fake = Fake::new("owed-doc");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    fake.store.mark_archived(&row.thread, ms_ago(4 * DAY)).unwrap();
    let sub = format!("{}--sub--one", row.chat);
    for doc in [&row.chat, &sub] {
        fake.doc(doc, 10, 4 * DAY);
        fake.names_files(doc);
    }
    fake.store.owe_images(&row.thread, &row.chat).unwrap();
    fake.images_stuck.lock().unwrap().insert(row.chat.clone());
    for mode in [SweepMode::DryRun, SweepMode::Apply] {
        let swept = sweep_with_mode(&fake, &doc_config(), SystemTime::now(), mode);
        assert_eq!(swept.docs_pruned, 0, "{mode:?}");
    }
    assert!(fake.has_doc(&row.chat) && fake.has_doc(&sub) && fake.untagged().len() == 4);

    // It can go: in one sweep, the files its docs name and then the docs.
    fake.images_stuck.lock().unwrap().clear();
    let swept = sweep(&fake, &doc_config(), SystemTime::now());
    assert_eq!((swept.images, swept.docs_pruned, swept.errors), (4, 2, 0));
    assert!(fake.untagged().is_empty() && !fake.has_doc(&row.chat) && owed_of(&fake).is_empty());
}

/// A doc stays when what it alone names cannot be kept, or when whether its
/// chat is owed or a thread's cannot be read.
#[test]
fn a_doc_stays_when_what_it_names_cannot_be_kept() {
    let fake = Fake::new("unkept-names");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    fake.store.mark_archived(&row.thread, ms_ago(4 * DAY)).unwrap();
    let (gone_on, left) = drained_and_switched_back(&fake, &mut ids);
    for doc in [&row.chat, &left] {
        fake.doc(doc, 10, 4 * DAY);
        fake.names_files(doc);
    }
    fake.store.touch_active(&gone_on.thread, ms_ago(2 * HOUR_D)).unwrap();
    for table in ["chat_untagged_media", "thread_chats"] {
        fake.db().execute_batch(&format!("ALTER TABLE {table} RENAME TO away")).unwrap();
        let swept = sweep(&fake, &doc_config(), SystemTime::now());
        fake.db().execute_batch(&format!("ALTER TABLE away RENAME TO {table}")).unwrap();
        assert_eq!(swept.docs_pruned, 0, "{table}");
        assert!(fake.has_doc(&row.chat) && fake.has_doc(&left), "{table}");
    }
    assert_eq!(sweep(&fake, &doc_config(), SystemTime::now()).docs_pruned, 2);
    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done);
    assert_eq!(purge_sessions(&fake, &gone_on.thread, &gone_on), Purge::Done);
    assert!(fake.untagged().is_empty());
}

/// A removal deletes every chat the thread ran in, one it has left too, each
/// journal counted, but one another thread runs in, its own included; what a
/// slot whose stop failed writes after it goes once it is done.
#[test]
fn a_removal_deletes_every_chat_that_was_the_threads_alone() {
    let mut fake = Fake::new("remove-chats");
    let mut ids = IdGen::new();
    let (row, left) = drained_and_switched_back(&fake, &mut ids);
    let (other, sharer) = (fake.thread(&mut ids, "claude-code"), fake.thread(&mut ids, "claude-code"));
    let stuck = uuid::Uuid::new_v4().to_string();
    slot(&fake, &row.thread, "drain-1", &stuck, "draining");
    slot(&fake, &row.thread, "shared", &other.chat, "idle");
    fake.busy.insert(stuck.clone());
    for chat in [&row.chat, &left, &stuck, &other.chat] {
        journal(&fake, chat, 2);
    }
    let swept = remove_thread(&fake, &row.thread, Some(&row), true);
    assert_eq!((swept.journals, swept.errors, swept.images_owed), (3, 0, 1));
    assert_eq!(new_calls(&fake), deleted(&[&row.chat, &left, &stuck]));
    assert!(fake.data.join("journals").join(format!("{}.jsonl", other.chat)).exists());
    assert_eq!(owed_of(&fake), [(stuck.clone(), Store::OWED_ALL)]);
    let late = journal(&fake, &stuck, 1);
    let mut swept = Swept::default();
    retry_owed_images(&fake, None, &mut swept);
    assert!(late.exists() && swept.images_owed == 1, "at work still");
    fake.busy.clear();
    retry_owed_images(&fake, None, &mut swept);
    assert!(!late.exists() && owed_of(&fake).is_empty());
    assert_eq!(new_calls(&fake), deleted(&[&stuck]));

    // Its own chat, a slot's of another thread: that one's to take.
    slot(&fake, &sharer.thread, "shared", &other.chat, "idle");
    remove_thread(&fake, &other.thread, Some(&other), true);
    assert!(new_calls(&fake).is_empty());
    remove_thread(&fake, &sharer.thread, Some(&sharer), true);
    assert_eq!(new_calls(&fake), deleted(&[&sharer.chat, &other.chat]));
}

/// A chat the thread has left is deleted from the engine by the purge that
/// lets go of it, as no removal after finds it: not while another thread runs
/// in it, whose own purge or removal takes it.
#[test]
fn a_purge_deletes_a_chat_left_before_its_removal_cannot_find_it() {
    let fake = Fake::new("purged-then-removed");
    let mut ids = IdGen::new();
    let (row, left) = drained_and_switched_back(&fake, &mut ids);
    let (sharer, shared) = drained_and_switched_back(&fake, &mut ids);
    let other = fake.thread(&mut ids, "claude-code");
    slot(&fake, &other.thread, "shared", &shared, "idle");

    assert_eq!(purge_sessions(&fake, &row.thread, &row), Purge::Done);
    assert_eq!(new_calls(&fake), sorted([doc_and_journal(&[&row.chat]), deleted(&[&left])].concat()));
    assert_eq!(fake.store.chats_of_thread(&row.thread).unwrap(), std::slice::from_ref(&row.chat));
    remove_thread(&fake, &row.thread, Some(&row), true);
    assert_eq!(new_calls(&fake), deleted(&[&row.chat]));

    assert_eq!(purge_sessions(&fake, &sharer.thread, &sharer), Purge::Done);
    assert_eq!(new_calls(&fake), doc_and_journal(&[&sharer.chat]), "another thread runs in the one it left");
    remove_thread(&fake, &sharer.thread, Some(&sharer), true);
    assert_eq!(new_calls(&fake), deleted(&[&sharer.chat]));
    remove_thread(&fake, &other.thread, Some(&other), true);
    assert_eq!(new_calls(&fake), deleted(&[&other.chat, &shared]));
}

/// Only its pictures are owed of a chat the thread talked in again and then
/// left: the try that takes them deletes it whole, with the doc and journal
/// written since. One that fails leaves it, and one the thread runs in still
/// loses its pictures alone.
#[test]
fn a_chat_left_since_its_pictures_failed_is_deleted_with_them() {
    let fake = Fake::new("left-since");
    let mut ids = IdGen::new();
    let (row, stays) = (fake.thread(&mut ids, "claude-code"), fake.thread(&mut ids, "claude-code"));
    fake.images_stuck.lock().unwrap().extend([row.chat.clone(), stays.chat.clone()]);
    for row in [&row, &stays] {
        assert_eq!(purge_sessions(&fake, &row.thread, row), Purge::Done);
    }
    let (row, left) = drains_and_switches_back(&fake, &row);
    let runs = [&left, &stays.chat].map(|chat| journal(&fake, chat, 1));
    fake.names_files(&left);
    new_calls(&fake);

    let mut swept = Swept::default();
    retry_owed_images(&fake, None, &mut swept);
    assert_eq!((swept.images_owed, swept.journals), (2, 0));
    assert!(new_calls(&fake).is_empty() && runs.iter().all(|run| run.exists()), "its pictures are there yet");
    fake.images_stuck.lock().unwrap().clear();
    let mut swept = Swept::default();
    retry_owed_images(&fake, None, &mut swept);
    assert_eq!((swept.images, swept.images_owed, swept.journals, swept.errors), (2, 0, 1, 0));
    assert_eq!(new_calls(&fake), deleted(&[&left]));
    assert!(!runs[0].exists() && runs[1].exists() && owed_of(&fake).is_empty());
    assert!(!fake.store.names_chat(&left).unwrap() && fake.store.names_chat(&stays.chat).unwrap());
    remove_thread(&fake, &row.thread, Some(&row), true);
    assert_eq!(new_calls(&fake), deleted(&[&row.chat]));
}

/// A node of its own at `data`, with no hub to dial.
async fn node_at(data: &Path) -> Arc<Node> {
    let config = crate::node::Config {
        data: data.to_path_buf(),
        hub: "ws://127.0.0.1:9".into(),
        key: "a-key".into(),
        node: None,
        engine_port: Some(0),
        engine_feed: "http://127.0.0.1:9".into(),
        heartbeat_ms: 15_000,
        key_file: None,
        stop_grace: Duration::from_secs(1),
        run_taken: Duration::from_secs(5),
        join: None,
    };
    let store = Store::open(&data.join("node.sqlite3")).unwrap();
    let shared = Arc::new(crate::node::Shared::open(config, store, pill_proto::wire::Settings::default()).unwrap());
    let options = crate::engine::Options { data_dir: data.join("engine"), port: Some(0), feed: "http://127.0.0.1:9".into(), forget: Vec::new() };
    let engine = crate::engine::Engine::start(options, shared.clone(), shared.clone()).await.unwrap();
    Arc::new(Node::new(shared, engine, crate::sessions::Sessions::open(data).unwrap()))
}

/// Pictures a session's rotation, or a thread's removal, could not take are
/// tried again by a watcher it starts; none is started when all went.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rotation_and_a_removal_that_leave_pictures_start_a_watcher() {
    use pill_proto::wire::{ArchiveThread, HubFrame};
    let fake = Fake::new("watched-pictures");
    let data = fake.data.join("node");
    std::fs::create_dir_all(&data).unwrap();
    let node = node_at(&data).await;
    let mut ids = IdGen::new();
    let mut thread = || {
        let row = fake.thread(&mut ids, "mock");
        node.store().add_thread(&row).unwrap();
        row
    };
    let (rotated, removed, rotated_whole, removed_whole) = (thread(), thread(), thread(), thread());
    let watched = |row: &ThreadRow| images_deferred().contains_key(&row.thread);
    let rotate = |row: &ThreadRow| {
        defer_entry(&row.thread).expect("a purge is deferred");
        assert_eq!(purge_before_rotation_on(&node, row), Some(RotationPurge::Done { journal_owed: false }));
    };
    let remove = async |row: &ThreadRow| {
        let frame = HubFrame::ArchiveThread(ArchiveThread { id: format!("remove-{}", row.thread), thread: row.thread.clone(), remove: true });
        let raw = serde_json::to_string(&frame).unwrap();
        crate::drive::apply(&node, frame, raw).await;
        assert!(node.store().thread(&row.thread).unwrap().is_none(), "removed");
    };

    rotate(&rotated_whole);
    remove(&removed_whole).await;
    assert!(!watched(&rotated_whole) && !watched(&removed_whole), "nothing owed: nothing to watch");

    // The engine's folder of pictures is no folder: none can be looked for.
    let uploads = node.engine.journals_dir().parent().unwrap().join("uploads");
    let _ = std::fs::remove_dir_all(&uploads);
    std::fs::write(&uploads, "no folder").unwrap();
    rotate(&rotated);
    remove(&removed).await;
    let owed = node.store().images_owed(None).unwrap();
    for row in [&rotated, &removed] {
        assert!(owed.contains(&(row.thread.clone(), row.chat.clone())), "{owed:?}");
        assert!(watched(row));
    }
}

/// A picture of one pixel, stored for `chat` as one its agent showed.
fn shown_picture(node: &Node, chat: &str, id: &str) -> PathBuf {
    use base64::Engine as _;
    let png = base64::engine::general_purpose::STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==").unwrap();
    let uploads = zeron_engine::Uploads::from_root(&node.engine.journals_dir().parent().unwrap().join("uploads"));
    let path = PathBuf::from(uploads.store_shown_image(&zeron_engine::uploads::shown_image_id(chat, id), "1.png", &png).unwrap().path);
    assert!(path.exists());
    path
}

/// Waits for `thread`'s watcher ([`defer_images`]) to end by itself.
async fn unwatched(thread: &ThreadId) {
    tokio::time::timeout(DEFER_LOOK_EVERY, async {
        while images_deferred().contains_key(thread) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("its watcher ends once nothing is owed");
}

/// A thread is removed as the hub asks for it while a chat it has left is
/// still at work: the pictures there are go at once, and one stored after
/// that goes by the watcher the removal started, once the chat is idle (its
/// run is ended by the engine, as the chat is deleted).
///
/// On one thread: the watcher begins, and the engine goes on, only as the
/// test waits.
#[tokio::test]
async fn a_removal_with_a_chat_at_work_ends_with_its_watcher_taking_the_rest() {
    use crate::node::test_node::{Place, run_up};
    use pill_proto::wire::{ArchiveThread, HubFrame};
    let place = Place::new("removed-at-work");
    let node = place.node().await;
    // As a node that is up: the engine takes no picture of a thread's chat.
    keep_threads_pictures(&node);
    let row = place.thread(node.store(), "removed", None);
    let chat = &row.chat;
    run_up(&node, &row).await;
    assert!(node.store().set_thread_chat_at(&row.thread, &uuid::Uuid::new_v4().to_string(), 0).unwrap(), "it goes on in another chat");
    let before = shown_picture(&node, chat, "before");
    assert!(node.engine.has_process(chat), "the chat it left is at work still");

    let frame = HubFrame::ArchiveThread(ArchiveThread { id: "remove".into(), thread: row.thread.clone(), remove: true });
    let raw = serde_json::to_string(&frame).unwrap();
    crate::drive::apply(&node, frame, raw).await;
    // Nothing is waited for from here until `after` is stored.
    assert!(node.store().thread(&row.thread).unwrap().is_none(), "removed");
    assert!(!before.exists(), "taken all the same");
    assert_eq!(node.store().images_owed(None).unwrap(), [(row.thread.clone(), chat.clone())], "it was at work");
    assert!(images_deferred().contains_key(&row.thread));
    let after = shown_picture(&node, chat, "after");

    // Nothing but the watcher is left to take it.
    unwatched(&row.thread).await;
    assert!(!node.engine.has_process(chat), "its run ended with the chat");
    assert!(!after.exists(), "stored since the removal, gone with the chat's end");
    assert!(node.store().images_owed(None).unwrap().is_empty() && !node.store().names_chat(chat).unwrap());
    node.engine.shutdown().await;
}

/// The watcher of a thread that goes on leaves its owed pictures for as long
/// as their chat is at work, however often it looks, and takes them after.
#[tokio::test]
async fn a_watcher_leaves_a_chat_at_work_until_it_is_done() {
    use crate::node::test_node::{Place, run_up};
    let place = Place::new("watched-at-work");
    let node = place.node().await;
    keep_threads_pictures(&node);
    let row = place.thread(node.store(), "watched", None);
    run_up(&node, &row).await;
    let picture = shown_picture(&node, &row.chat, "owed");
    node.store().owe_images(&row.thread, &row.chat).unwrap();
    defer_owed_images(&node, &row.thread);
    tokio::time::sleep(5 * IMAGES_LOOK_EVERY).await;
    assert!(node.engine.has_process(&row.chat));
    assert!(picture.exists(), "left");
    assert_eq!(images_deferred().get(&row.thread), Some(&false), "it has looked, and watches still");

    node.engine.end_processes(&row.chat).await.unwrap();
    unwatched(&row.thread).await;
    assert!(!picture.exists() && node.store().images_owed(None).unwrap().is_empty());
    node.engine.shutdown().await;
}

/// The engine keeps no row of a chat its thread left, once the thread has
/// been purged and then removed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_engine_forgets_a_chat_left_then_purged_then_removed() {
    use crate::node::test_node::{Place, run_up};
    let place = Place::new("left-purged-removed");
    let node = place.node().await;
    keep_threads_pictures(&node);
    let row = place.thread(node.store(), "left", None);
    let left = row.chat.clone();
    run_up(&node, &row).await;
    node.engine.end_processes(&left).await.unwrap();
    assert!(node.store().set_thread_chat_at(&row.thread, &uuid::Uuid::new_v4().to_string(), 0).unwrap(), "it goes on in another chat");
    let row = node.store().thread(&row.thread).unwrap().unwrap();
    assert!(!node.engine.has_process(&left) && node.engine.chat_access(&left).is_some(), "idle, and the engine's still");

    let host = NodeHost(node.clone());
    assert_eq!(purge_sessions(&host, &row.thread, &row), Purge::Done);
    let swept = remove_thread(&host, &row.thread, Some(&row), true);
    assert_eq!((swept.images_owed, swept.errors), (0, 0));
    assert!(node.engine.chat_access(&left).is_none(), "its row, with the start of its last message, is gone");
    node.engine.shutdown().await;
}

/// A removed thread's chat is off the engine's disk as the removal ends, not
/// at the engine's next save. No purge comes first: that saves every row
/// once more, for the preview of the chat the thread runs in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removed_threads_chat_is_off_the_engines_disk_at_once() {
    use crate::node::test_node::{Place, run_up};
    let place = Place::new("removed-on-disk");
    let node = place.node().await;
    keep_threads_pictures(&node);
    let row = place.thread(node.store(), "removed", None);
    run_up(&node, &row).await;
    node.engine.end_processes(&row.chat).await.unwrap();
    node.engine.save_rows(&row.chat);
    assert!(node.engine.saved_chat_row(&row.chat).is_some(), "on disk before");

    let swept = remove_thread(&NodeHost(node.clone()), &row.thread, Some(&row), true);
    assert_eq!((swept.images_owed, swept.errors), (0, 0));
    assert!(node.engine.chat_access(&row.chat).is_none(), "the engine's no more");
    assert!(node.engine.saved_chat_row(&row.chat).is_none(), "a crash now does not bring it back");
    node.engine.shutdown().await;
}

/// The engine keeps the rows of the chats a purged thread runs in still, its
/// own and a slot's, with their titles and when each last heard a message,
/// and nothing of what it said: after the purge, and the fresh start that
/// follows it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_engines_rows_of_chats_in_use_say_nothing_of_a_message_after_a_purge() {
    use crate::node::test_node::{Place, run_up};
    let place = Place::new("in-use-purged");
    let node = place.node().await;
    keep_threads_pictures(&node);
    let row = place.thread(node.store(), "in-use", None);
    // A slot's chat, run in while it was the thread's own, as every run is:
    // the thread has gone on in another since, and its slot keeps this one.
    node.store().note_slot_turn(&row.thread, "fg:codex", "codex", &row.chat, &row.folder, "f", "i", 1).unwrap();
    let own = ThreadRow { chat: uuid::Uuid::new_v4().to_string(), ..row.clone() };
    let mut before = Vec::new();
    for row in [&row, &own] {
        // Already in the first of them.
        node.store().set_thread_chat_at(&row.thread, &row.chat, 0).unwrap();
        run_up(&node, row).await;
        node.engine.end_processes(&row.chat).await.unwrap();
        let kept = node.engine.chat_row(&row.chat).unwrap();
        // The start of its reply, as far as it got.
        assert!(kept.last_message_preview.as_deref().is_some_and(|said| !said.is_empty()));
        assert!(kept.last_message_at.is_some());
        node.engine.save_rows(&row.chat);
        assert_eq!(node.engine.saved_chat_row(&row.chat).unwrap().last_message_preview, kept.last_message_preview);
        before.push(kept);
    }

    assert_eq!(purge_one(&node, &row.thread).await.unwrap(), Purge::Done);
    assert!(node.store().images_owed(None).unwrap().is_empty(), "nothing is left for later");
    for before in before {
        let after = node.engine.chat_row(&before.id).expect("its row stays");
        assert_eq!(after.last_message_preview, None);
        assert_eq!((after.title, after.last_message_at), (before.title, before.last_message_at));
        let saved = node.engine.saved_chat_row(&before.id).expect("on disk too");
        assert_eq!(saved.last_message_preview, None, "a crash now does not bring it back");
    }
    node.engine.shutdown().await;
}

/// A deferred purge's tries that failed wait longer each time, up to five
/// minutes, and from the first again once a try gets through.
#[test]
fn a_deferred_purges_retries_back_off_and_reset() {
    let mut backoff = Backoff::default();
    let waits: Vec<u64> = (0..9).map(|_| backoff.wait().as_secs()).collect();
    assert_eq!(waits, vec![5, 10, 20, 40, 80, 160, 300, 300, 300]);
    backoff.reset();
    assert_eq!(backoff.wait(), Backoff::FIRST);
    assert!(DEFER_LOOK_EVERY <= Duration::from_secs(30) && LINE_WAIT < Duration::from_secs(60), "it looks again within half a minute, and answers within the hub's wait");
}

#[test]
fn a_removed_threads_folder_stays_while_it_holds_a_repository_or_its_worktree_stayed() {
    let fake = Fake::new("removed-repo");
    let mut ids = IdGen::new();
    let repo = fake.thread(&mut ids, "claude-code");
    write(&Path::new(&repo.folder).join("clone/.git/HEAD"), 10);
    let tree = fake.thread(&mut ids, "claude-code");
    write(&Path::new(&tree.folder).join("out.txt"), 10);
    assert_eq!(remove_thread(&fake, &repo.thread, Some(&repo), true).thread_dirs, 0);
    assert_eq!(remove_thread(&fake, &tree.thread, Some(&tree), false).thread_dirs, 0);
    assert!(Path::new(&repo.folder).join("clone/.git/HEAD").exists());
    assert!(Path::new(&tree.folder).join("out.txt").exists());
    // Their rows go all the same.
    assert!(fake.store.thread(&repo.thread).unwrap().is_none() && fake.store.thread(&tree.thread).unwrap().is_none());
}

#[test]
fn session_ids_are_uuids_only() {
    assert!(session_id(S1));
    for bad in ["", "..", "11111111-1111-4111-8111-11111111111", "1111111111111-4111-8111-111111111111", "../1111-1111-4111-8111-111111111111", "zzzzzzzz-1111-4111-8111-111111111111"] {
        assert!(!session_id(bad), "{bad}");
    }
    assert_eq!(session_of(&format!("{S1}.db-wal")), Some(S1));
    assert_eq!(session_of("settings.json"), None);
}

// --- removals under load -----------------------------------------------------

/// How long a step that must not wait may take before the test says it did.
const PROMPT: Duration = Duration::from_secs(10);

/// Rows as large as a busy node's (lists of tools, an effort) change
/// nothing of what a removal or a sweep keeps or takes: sessions another
/// thread would resume, a folder another thread works in, a repository, a
/// link, and a removal done again.
#[cfg(unix)]
#[test]
fn rows_with_large_lists_and_an_effort_keep_every_rule_of_removal_and_the_sweep() {
    let mut fake = Fake::new("bloated");
    let mut ids = IdGen::new();
    let threads = fake.data.join("threads");
    let now = SystemTime::now();
    let at = |days: u64| now_ms() - (days * 24 * 3600 * 1000) as i64;
    let row = fake.thread(&mut ids, "claude-code");
    let other = fake.thread(&mut ids, "claude-code");
    let shared = fake.thread(&mut ids, "claude-code");
    let user = ThreadRow { thread: ids.id(1), chat: uuid::Uuid::new_v4().to_string(), folder: threads.join(shared.thread.as_str()).join("tree").to_string_lossy().into_owned(), ..other.clone() };
    fake.store.add_thread(&user).unwrap();
    let repo = fake.thread(&mut ids, "claude-code");
    let archived = fake.thread(&mut ids, "claude-code");
    let open = fake.thread(&mut ids, "claude-code");
    for thread in [&row, &other, &shared, &user, &repo, &archived, &open] {
        fake.bloat(&thread.thread);
        // Open, with a turn lately: what it would resume is kept.
        fake.store.touch_active(&thread.thread, now_ms()).unwrap();
    }
    assert!(fake.store.threads().unwrap().iter().all(|row| row.effort.as_deref() == Some("high")));
    // Sessions: one its own, and one another thread went on from that a
    // later session of its own harness superseded: no longer its current
    // one, so only the other thread's resume mark (read through every
    // thread's chat) keeps it.
    const S4: &str = "44444444-4444-4444-8444-444444444444";
    fake.store.note_run_session("claude-code", S1, row.thread.as_str(), 1).unwrap();
    fake.store.note_run_session("antigravity", S2, row.thread.as_str(), 1).unwrap();
    fake.store.note_run_session("antigravity", S4, row.thread.as_str(), 2).unwrap();
    fake.resumes.insert(other.chat.clone(), S2.into());
    let current = fake.store.current_sessions().unwrap();
    assert!(!current.iter().any(|(_, session)| session == S2), "superseded: not a current session");
    let kept = resumable(&fake, &config(), SystemTime::now()).unwrap();
    assert!(kept.contains(S2), "another thread would resume it: kept by its chat's resume mark alone");
    assert!(kept.contains(S1) && kept.contains(S4), "its own last session of each harness");
    let (file, dir) = claude_session(&fake, "-p", S1);
    let resumed = antigravity_session(&fake, S2, 10);
    write(&Path::new(&row.folder).join(STAGED), 10);
    journal(&fake, &row.chat, 3);
    let swept = remove_thread(&fake, &row.thread, Some(&row), true);
    assert_eq!((swept.sessions, swept.thread_dirs, swept.journals, swept.errors), (1, 1, 1, 0));
    assert!(!file.exists() && !dir.exists() && !Path::new(&row.folder).exists());
    assert!(resumed.iter().all(|path| path.exists()));
    assert_eq!(remove_thread(&fake, &row.thread, Some(&row), true), Swept::default(), "done again: nothing left, nothing fails");
    // A folder another thread works in, and one holding a repository, stay.
    write(&Path::new(&shared.folder).join("tree/out.txt"), 10);
    write(&Path::new(&repo.folder).join("clone/.git/HEAD"), 10);
    assert_eq!(remove_thread(&fake, &shared.thread, Some(&shared), true).thread_dirs, 0);
    assert_eq!(remove_thread(&fake, &repo.thread, Some(&repo), true).thread_dirs, 0);
    assert!(Path::new(&shared.folder).join("tree/out.txt").exists());
    assert!(Path::new(&repo.folder).join("clone/.git/HEAD").exists());
    assert!(fake.store.thread(&shared.thread).unwrap().is_none() && fake.store.thread(&repo.thread).unwrap().is_none());
    // The sweep: archived for longer than its keep goes; open stays; a folder of no thread
    // that another works in stays; a link is never followed.
    write(&Path::new(&archived.folder).join("out.txt"), 100);
    fake.store.mark_archived(&archived.thread, at(8)).unwrap();
    write(&Path::new(&open.folder).join("out.txt"), 100);
    let outside = fake.data.join("outside");
    write(&outside.join("precious.txt"), 10);
    let link: ThreadId = ids.id(1);
    std::os::unix::fs::symlink(&outside, threads.join(link.as_str())).unwrap();
    for entry in std::fs::read_dir(&threads).unwrap().flatten() {
        age_tree(&entry.path(), now - 10 * DAY);
    }
    let swept = sweep(&fake, &weekly(), now);
    assert_eq!((swept.thread_dirs, swept.errors), (1, 0), "{swept:?}");
    assert!(!Path::new(&archived.folder).exists());
    assert!(Path::new(&open.folder).join("out.txt").exists());
    assert!(Path::new(&shared.folder).join("tree/out.txt").exists(), "another thread works in it");
    assert!(Path::new(&repo.folder).join("clone/.git/HEAD").exists());
    assert!(outside.join("precious.txt").exists() && threads.join(link.as_str()).symlink_metadata().is_ok());
}

/// A wave of removals goes one at a time: no two are ever under way at
/// once, and every one of them is done.
#[test]
fn removals_at_once_go_one_at_a_time() {
    let inside = std::sync::Arc::new(AtomicUsize::new(0));
    let most = std::sync::Arc::new(AtomicUsize::new(0));
    let mut fake = Fake::new("remove-serial");
    let (in_hook, most_hook) = (inside.clone(), most.clone());
    fake.on_delete = Some(Box::new(move |_| {
        let now = in_hook.fetch_add(1, Ordering::SeqCst) + 1;
        most_hook.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(50));
        in_hook.fetch_sub(1, Ordering::SeqCst);
    }));
    let mut ids = IdGen::new();
    let rows: Vec<ThreadRow> = (0..6).map(|_| fake.thread(&mut ids, "claude-code")).collect();
    for row in &rows {
        fake.bloat(&row.thread);
        write(&Path::new(&row.folder).join("out.txt"), 10);
    }
    let fake = &fake;
    std::thread::scope(|scope| {
        for row in &rows {
            scope.spawn(move || remove_thread(fake, &row.thread, Some(row), true));
        }
    });
    assert_eq!(most.load(Ordering::SeqCst), 1, "two removals were under way at once");
    for row in &rows {
        assert!(fake.store.thread(&row.thread).unwrap().is_none());
        assert!(!Path::new(&row.folder).exists());
    }
}

/// A removal takes its lock before the gate, and holds the gate only for a
/// moment within: while a removal is under way the gate is free to whatever
/// starts a follower or opens a thread; and a removal that meets the gate
/// held waits for it and then finishes, never the other way round.
#[test]
fn a_removal_takes_its_lock_before_the_gate_and_never_holds_the_gate_while_under_way() {
    // Under way (paused as it deletes its chat): the removal lock is held,
    // the gate is not.
    let mut fake = Fake::new("remove-order");
    let (entered_tx, entered_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (entered_tx, release_rx) = (Mutex::new(entered_tx), Mutex::new(release_rx));
    fake.on_delete = Some(Box::new(move |_| {
        entered_tx.lock().unwrap().send(()).unwrap();
        let _ = release_rx.lock().unwrap().recv_timeout(PROMPT);
    }));
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    write(&Path::new(&row.folder).join("out.txt"), 10);
    let fake_ref = &fake;
    let row_ref = &row;
    let (removal_held, gate_free) = std::thread::scope(|scope| {
        let removal = scope.spawn(move || remove_thread(fake_ref, &row_ref.thread, Some(row_ref), true));
        entered_rx.recv_timeout(PROMPT).expect("the removal began");
        let removal_held = matches!(REMOVE_LOCK.try_lock(), Err(std::sync::TryLockError::WouldBlock));
        let (gate_tx, gate_rx) = mpsc::channel();
        scope.spawn(move || {
            let _gate = gate();
            let _ = gate_tx.send(());
        });
        let gate_free = gate_rx.recv_timeout(PROMPT).is_ok();
        release_tx.send(()).unwrap();
        assert_eq!(removal.join().unwrap().thread_dirs, 1);
        (removal_held, gate_free)
    });
    assert!(removal_held, "the removal holds its lock for the whole of it");
    assert!(gate_free, "a removal under way kept the gate");
    // The gate held elsewhere: the removal waits for it (its lock taken
    // first), and finishes once it is let go.
    let fake = Fake::new("remove-order-gate");
    let row = fake.thread(&mut ids, "claude-code");
    write(&Path::new(&row.folder).join("out.txt"), 10);
    let (fake_ref, row_ref) = (&fake, &row);
    let (early, done) = std::thread::scope(|scope| {
        let gate = gate();
        let (done_tx, done_rx) = mpsc::channel();
        scope.spawn(move || {
            let swept = remove_thread(fake_ref, &row_ref.thread, Some(row_ref), true);
            let _ = done_tx.send(swept);
        });
        let early = done_rx.recv_timeout(Duration::from_millis(300)).is_ok();
        drop(gate);
        (early, done_rx.recv_timeout(PROMPT))
    });
    assert!(!early, "a removal took a thread's folder while the gate was held");
    assert_eq!(done.expect("the removal finished once the gate was let go").thread_dirs, 1);
    assert!(!Path::new(&row.folder).exists());
    assert!(fake.store.thread(&row.thread).unwrap().is_none());
}

// --- the node's own file -----------------------------------------------------

fn file_pragma(fake: &Fake, name: &str) -> i64 {
    let db = rusqlite::Connection::open(fake.data.join("node.sqlite3")).unwrap();
    db.pragma_query_value(None, name, |row| row.get(0)).unwrap()
}

/// A sweep lets go of the orders done long ago, never one done since nor
/// one not done, gives the pages freed back to the disk, and says both; a
/// sweep with nothing due takes nothing.
#[test]
fn a_sweep_lets_old_orders_go_and_gives_back_the_files_freed_pages() {
    let fake = Fake::new("store-file");
    let now = SystemTime::now();
    let now_ms = now.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as i64;
    for n in 0..30 {
        fake.store.take(&format!("old{n}"), "{}", 1).unwrap();
        fake.store.finish(&format!("old{n}"), true, None).unwrap();
    }
    // Taken and done long ago (`finish` dates a row from when it is done).
    rusqlite::Connection::open(fake.data.join("node.sqlite3")).unwrap().execute("UPDATE inbox SET at = 1 WHERE id LIKE 'old%'", []).unwrap();
    fake.store.take("open", "{\"frame\":\"x\"}", 1).unwrap();
    // Orders done just now, their large frames blanked as they finish:
    // the pages they held are freed.
    let pad = format!("{{\"frame\":\"x\",\"pad\":\"{}\"}}", "p".repeat(8 * 1024));
    // All taken first, then all done: each frame blanked as it is done
    // frees its pages, and no later frame takes them back.
    for n in 0..400 {
        fake.store.take(&format!("recent{n}"), &pad, now_ms).unwrap();
    }
    for n in 0..400 {
        fake.store.finish(&format!("recent{n}"), true, None).unwrap();
    }
    let free = file_pragma(&fake, "freelist_count");
    assert!(free > 600, "{free} pages free");
    let pages = file_pragma(&fake, "page_count");

    let swept = sweep(&fake, &config(), now);
    assert_eq!(swept.inbox_pruned, 30, "{swept:?}");
    assert!(swept.pages_reclaimed as i64 >= free, "{swept:?} of {free} free");
    assert_eq!(swept.errors, 0, "{swept:?}");
    assert!(swept.took_anything());
    assert_eq!(file_pragma(&fake, "freelist_count"), 0);
    assert!(file_pragma(&fake, "page_count") <= pages - free);
    assert_eq!(fake.store.unfinished().unwrap(), ["{\"frame\":\"x\"}"]);
    // Taken again, one let go is new (and not yet done); one kept is done.
    assert!(matches!(fake.store.take("old0", "{}", now_ms).unwrap(), crate::store::Inbox::New), "let go");
    assert!(matches!(fake.store.take("recent7", "{}", now_ms).unwrap(), crate::store::Inbox::Done { ok: true, .. }), "kept");

    // Nothing due: nothing taken.
    fake.store.finish("old0", true, None).unwrap();
    let again = sweep(&fake, &config(), now);
    assert_eq!(again, Swept::default());
    assert!(!again.took_anything());
}

/// A sweep changes a file from before over only once the start's own
/// tidying is through, never while it may still write.
#[test]
fn a_sweep_changes_the_file_over_only_once_the_starts_tidying_is_through() {
    let mut fake = Fake::new("store-file-legacy");
    let path = fake.data.join("node.sqlite3");
    rusqlite::Connection::open(&path).unwrap().execute_batch("PRAGMA auto_vacuum = NONE; VACUUM;").unwrap();
    fake.store = Store::open(&path).unwrap();
    fake.store.allow_contract();
    assert_eq!(file_pragma(&fake, "auto_vacuum"), 0);
    let swept = sweep(&fake, &config(), SystemTime::now());
    assert_eq!(swept.errors, 0, "{swept:?}");
    assert_eq!(file_pragma(&fake, "auto_vacuum"), 0, "the start's tidying is not through");
    fake.store.mark_tidy_done();
    let swept = sweep(&fake, &config(), SystemTime::now());
    assert_eq!(swept.errors, 0, "{swept:?}");
    assert_eq!(file_pragma(&fake, "auto_vacuum"), 2, "changed over");
}

// --- archived threads' worktrees ---------------------------------------------

/// Git, run as the tests run it: someone, with no signing; it must succeed.
fn git(dir: &Path, args: &[&str]) -> String {
    let (ok, said) = git_try(dir, args);
    assert!(ok, "git {args:?} in {}: {said}", dir.display());
    said.trim().to_owned()
}

fn git_try(dir: &Path, args: &[&str]) -> (bool, String) {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=Someone", "-c", "user.email=someone@forge.invalid", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .expect("git");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

/// Whether git is here, and can be run in a repository from this process.
fn has_git() -> bool {
    std::process::Command::new("git").arg("--version").output().is_ok_and(|out| out.status.success()) && !crate::test_files::guarded()
}

/// A repository with one commit on `main`, outside the threads' folders:
/// `target/` ignored, a file at its top and one in `src/`.
fn repository(fake: &Fake, name: &str) -> PathBuf {
    let repo = fake.data.join("repos").join(name);
    std::fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    // Its files read back as written, where git is set to end lines in CRLF
    // too (as Git for Windows is).
    git(&repo, &["config", "core.autocrlf", "false"]);
    std::fs::write(repo.join("page.ts"), "old\n").unwrap();
    std::fs::write(repo.join("src/lib.rs"), "\n").unwrap();
    std::fs::write(repo.join(".gitignore"), "target/\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    repo
}

fn branch_there(repo: &Path, branch: &str) -> bool {
    git_try(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).0
}

impl Fake {
    /// A thread here working in `folder`.
    fn thread_in(&self, thread: ThreadId, folder: &Path) -> ThreadRow {
        let row = ThreadRow {
            thread,
            chat: uuid::Uuid::new_v4().to_string(),
            title: "A thread".into(),
            harness: "claude-code".into(),
            model: None,
            folder: folder.to_string_lossy().into_owned(),
            parent: None,
            token: None,
            merge: "{}".into(),
            quiet_after_ms: None,
            created_at: 1,
            ask_before: AskBefore::Nothing,
            effort: None,
            run_auth: None,
        };
        self.store.add_thread(&row).unwrap();
        row
    }

    /// A thread's own folder, and its worktree in it (`tree`) of `repo`, on
    /// its own branch, as the node makes one; the thread here (working in
    /// `inside` its worktree) archived `ago`, unless it is `None`.
    fn worktree_thread(&self, ids: &mut IdGen, repo: &Path, inside: &str, ago: Option<Duration>) -> (ThreadId, PathBuf) {
        let thread: ThreadId = ids.id(1);
        let tree = self.data.join("threads").join(thread.as_str()).join("tree");
        git(repo, &["worktree", "add", "-q", "-b", &crate::drive::worktree_branch(&thread), tree.to_str().unwrap()]);
        if let Some(ago) = ago {
            self.thread_in(thread.clone(), &if inside.is_empty() { tree.clone() } else { tree.join(inside) });
            self.store.mark_archived(&thread, now_ms() - ago.as_millis() as i64).unwrap();
        }
        (thread, tree)
    }
}

const AN_HOUR: Duration = Duration::from_secs(3600);

/// A sweep two hours on: what was written now is past the grace.
fn two_hours_on() -> SystemTime {
    later(2 * AN_HOUR)
}

/// An archived thread's worktree goes once archived for its keep, with
/// nothing in it lost: on its own branch with no commit of its own, the
/// branch goes with it; with commits no other branch holds, the branch
/// stays. Files git ignores that a build makes again (`target/`), and the
/// node's own link to a skill (named in `info/exclude`), go with it, a link
/// never followed. Where to make it again from is noted
/// first, for a thread from before too; one already noted keeps its source.
/// Its own folder stays for its own keep.
#[test]
fn an_archived_threads_worktree_goes_with_nothing_lost_and_where_it_came_from_noted() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("worktrees-clean");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let root = pill_files::canonical(&repo).unwrap();
    // A thread from before (nothing noted), working in `src` of its worktree.
    let (legacy, legacy_tree) = fake.worktree_thread(&mut ids, &repo, "src", Some(5 * AN_HOUR));
    // With a commit of its own: the branch holds it.
    let (ahead, ahead_tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    std::fs::write(ahead_tree.join("page.ts"), "new\n").unwrap();
    git(&ahead_tree, &["commit", "-q", "-am", "the thread's own"]);
    // Ignored files, and the node's link to a skill of its own.
    let (_, ignored_tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    write(&ignored_tree.join("target/debug/app"), 1000);
    let outside = fake.data.join("skills/review-kit");
    write(&outside.join("precious.txt"), 10);
    std::fs::create_dir_all(repo.join(".git/info")).unwrap();
    std::fs::write(repo.join(".git/info/exclude"), "/.agents/skills/review-kit\n").unwrap();
    std::fs::create_dir_all(ignored_tree.join(".agents/skills")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, ignored_tree.join(".agents/skills/review-kit")).unwrap();
    // Noted when it was made: its source stays as noted.
    let (noted, _) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    let made = ThreadWorktree { source: "/somewhere/it/was/given".into(), repo_root: "/old/root".into(), branch: None };
    fake.store.set_worktree(&noted, &made).unwrap();

    let swept = sweep(&fake, &config(), two_hours_on());
    assert_eq!((swept.worktrees, swept.errors), (4, 0), "{swept:?}");
    assert!(swept.bytes >= 1000, "{swept:?}");
    for tree in [&legacy_tree, &ahead_tree, &ignored_tree] {
        assert!(tree.symlink_metadata().is_err(), "{} went", tree.display());
        assert!(tree.parent().unwrap().is_dir(), "its own folder stays for its own keep");
    }
    assert!(outside.join("precious.txt").exists(), "a link in it is never followed");
    assert!(!git(&repo, &["worktree", "list", "--porcelain"]).contains("/threads/"), "git keeps no record of them");
    // Branches: one with nothing of its own goes; one ahead stays.
    assert!(!branch_there(&repo, &crate::drive::worktree_branch(&legacy)));
    assert!(branch_there(&repo, &crate::drive::worktree_branch(&ahead)));
    // Noted: a thread from before, from the same folder in the repository.
    let legacy_noted = fake.store.worktree(&legacy).unwrap().unwrap();
    assert_eq!(legacy_noted, ThreadWorktree { source: root.join("src").to_string_lossy().into_owned(), repo_root: root.to_string_lossy().into_owned(), branch: None });
    assert_eq!(fake.store.worktree(&ahead).unwrap().unwrap().source, root.to_string_lossy());
    let noted_now = fake.store.worktree(&noted).unwrap().unwrap();
    assert_eq!((noted_now.source.as_str(), noted_now.repo_root.as_str()), ("/somewhere/it/was/given", root.to_str().unwrap()));
    // Again: nothing more.
    assert_eq!(sweep(&fake, &config(), two_hours_on()).worktrees, 0);
}

/// A worktree on another branch goes, the branch always stays, and which
/// it was is noted for the thread to go on on. One on no branch goes only
/// when a branch holds its commit.
#[test]
fn a_worktree_on_another_branch_or_none_goes_only_with_its_commits_held() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("worktrees-branches");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let (other, other_tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    git(&other_tree, &["checkout", "-q", "-b", "feature/other"]);
    let (_, held_tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    git(&held_tree, &["checkout", "-q", "--detach"]);
    let (_, lone_tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    git(&lone_tree, &["checkout", "-q", "--detach"]);
    git(&lone_tree, &["commit", "-q", "--allow-empty", "-m", "on no branch"]);

    let swept = sweep(&fake, &config(), two_hours_on());
    assert_eq!((swept.worktrees, swept.errors), (2, 0), "{swept:?}");
    assert!(other_tree.symlink_metadata().is_err() && held_tree.symlink_metadata().is_err());
    assert!(branch_there(&repo, "feature/other"), "another branch always stays");
    assert_eq!(fake.store.worktree(&other).unwrap().unwrap().branch.as_deref(), Some("feature/other"));
    assert!(lone_tree.join(".git").is_file(), "a commit on no branch keeps its worktree");
}

/// What is never taken: a worktree with work not committed or files git
/// does not ignore, one holding another repository (ignored or not), a
/// repository of its own at `tree`, a link, one the member locked, one
/// whose git folder is not there (a volume not mounted), and one a thread
/// here works beside but that is not its own (on another branch, its
/// folder not in it, nothing noted).
#[test]
fn worktrees_with_work_or_of_no_threads_own_are_kept() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("worktrees-kept");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let five = Some(5 * AN_HOUR);
    let (_, dirty) = fake.worktree_thread(&mut ids, &repo, "", five);
    std::fs::write(dirty.join("page.ts"), "changed\n").unwrap();
    let (_, untracked) = fake.worktree_thread(&mut ids, &repo, "", five);
    write(&untracked.join("notes.md"), 10);
    let (_, nested) = fake.worktree_thread(&mut ids, &repo, "", five);
    write(&nested.join("target/vendor/dep/.git/HEAD"), 10);
    let (_, bare_named) = fake.worktree_thread(&mut ids, &repo, "", five);
    write(&bare_named.join("target/mirror.git/HEAD"), 10);
    // A bare clone by any name, in an ignored folder.
    let (_, bare_any) = fake.worktree_thread(&mut ids, &repo, "", five);
    write(&bare_any.join("target/cache/HEAD"), 10);
    std::fs::create_dir_all(bare_any.join("target/cache/objects")).unwrap();
    std::fs::create_dir_all(bare_any.join("target/cache/refs")).unwrap();
    let (_, locked) = fake.worktree_thread(&mut ids, &repo, "", five);
    git(&repo, &["worktree", "lock", locked.to_str().unwrap()]);
    // A repository of its own at `tree`.
    let standalone: ThreadId = ids.id(1);
    let standalone_tree = fake.data.join("threads").join(standalone.as_str()).join("tree");
    std::fs::create_dir_all(&standalone_tree).unwrap();
    git(&standalone_tree, &["init", "-q", "-b", &crate::drive::worktree_branch(&standalone)]);
    git(&standalone_tree, &["commit", "-q", "--allow-empty", "-m", "mine"]);
    fake.thread_in(standalone.clone(), &standalone_tree);
    fake.store.mark_archived(&standalone, now_ms() - (5 * AN_HOUR).as_millis() as i64).unwrap();
    // A `.git` naming a git folder that is not there.
    let dangling: ThreadId = ids.id(1);
    let dangling_tree = fake.data.join("threads").join(dangling.as_str()).join("tree");
    std::fs::create_dir_all(&dangling_tree).unwrap();
    std::fs::write(dangling_tree.join(".git"), "gitdir: /Volumes/not-mounted/repo/.git/worktrees/tree\n").unwrap();
    write(&dangling_tree.join("page.ts"), 10);
    fake.thread_in(dangling.clone(), &dangling_tree);
    fake.store.mark_archived(&dangling, now_ms() - (5 * AN_HOUR).as_millis() as i64).unwrap();
    // Not its own: on another branch, its folder its own folder, not the
    // worktree, and nothing noted.
    let beside: ThreadId = ids.id(1);
    let beside_own = fake.data.join("threads").join(beside.as_str());
    git(&repo, &["worktree", "add", "-q", "-b", "member/beside", beside_own.join("tree").to_str().unwrap()]);
    fake.thread_in(beside.clone(), &beside_own);
    fake.store.mark_archived(&beside, now_ms() - (5 * AN_HOUR).as_millis() as i64).unwrap();
    // A link at `tree` to a worktree elsewhere.
    #[cfg(unix)]
    let linked = {
        let elsewhere = fake.data.join("elsewhere-tree");
        git(&repo, &["worktree", "add", "-q", "-b", "member/elsewhere", elsewhere.to_str().unwrap()]);
        let thread: ThreadId = ids.id(1);
        let own = fake.data.join("threads").join(thread.as_str());
        std::fs::create_dir_all(&own).unwrap();
        std::os::unix::fs::symlink(&elsewhere, own.join("tree")).unwrap();
        fake.thread_in(thread.clone(), &own.join("tree"));
        fake.store.mark_archived(&thread, now_ms() - (5 * AN_HOUR).as_millis() as i64).unwrap();
        elsewhere
    };

    let swept = sweep(&fake, &config(), two_hours_on());
    assert_eq!((swept.worktrees, swept.errors), (0, 0), "{swept:?}");
    for tree in [&dirty, &untracked, &nested, &bare_named, &bare_any, &locked, &standalone_tree, &dangling_tree, &beside_own.join("tree")] {
        assert!(tree.join(".git").symlink_metadata().is_ok(), "{} stays", tree.display());
    }
    assert_eq!(std::fs::read_to_string(dirty.join("page.ts")).unwrap(), "changed\n");
    assert!(nested.join("target/vendor/dep/.git/HEAD").exists());
    #[cfg(unix)]
    assert!(linked.join(".git").is_file(), "a link is never followed");
    assert!(branch_there(&repo, "member/beside"));
}

/// An archived thread's worktree holding a file git ignores that nothing
/// makes again (a `.env`, a local database, a harness's settings, a `.env`
/// linked from elsewhere) is kept with it, as an open one's is; so is one
/// of no thread here. One whose ignored files are a build's, or the node's
/// own by its records (a skill of the hub's laid out, a project's copied, a
/// past session placed in `.pill`), goes; one with something that only
/// looks like the node's (a skill of its copied by hand with a `.env` in
/// it, a note or a database in `.pill`, a `.pill` further in, a copy
/// changed or added to since) stays. A dry run says the same, and what is
/// kept is not said to be reclaimable.
#[cfg(unix)]
#[test]
fn archived_worktrees_with_ignored_files_nothing_makes_again_are_kept_and_not_reclaimable() {
    if !has_git() {
        return;
    }
    use crate::harness_tools::tests::{lay_hub_skill, put_project_skill};
    let fake = Fake::new("worktrees-ignored");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    std::fs::write(repo.join(".gitignore"), "target/\nnode_modules/\n.env*\n*.sqlite\n.claude/\n.pill/\n").unwrap();
    git(&repo, &["commit", "-q", "-am", "what git ignores"]);
    let five = Some(5 * AN_HOUR);
    let tree_with = |ids: &mut IdGen, ago: Option<Duration>, files: &[&str]| {
        let (_, tree) = fake.worktree_thread(ids, &repo, "", ago);
        for file in files {
            write(&tree.join(file), 1000);
        }
        tree
    };
    // The same, with what a turn of the node's puts in one.
    let id = |tree: &Path| tree.parent().unwrap().file_name().unwrap().to_str().unwrap().to_owned();
    let hub_skill = |tree: &Path, dir: &str| lay_hub_skill(&fake.data, &id(tree), tree, dir, "wiki");
    let copied = |tree: &Path| put_project_skill(&fake.data, &id(tree), tree, "review-kit", true);
    let session = |tree: &Path| {
        let copy = fake.data.join("sessions").join(id(tree)).join("session.jsonl");
        write(&copy, 1000);
        std::fs::create_dir_all(tree.join(".pill")).unwrap();
        std::fs::hard_link(&copy, tree.join(".pill/session.jsonl")).unwrap();
    };
    let gone = [
        tree_with(&mut ids, five, &["target/debug/app", "web/node_modules/x/index.js"]),
        tree_with(&mut ids, five, &["target/debug/app"]),
        // The harness's folder ignored whole, nothing in it but the node's.
        tree_with(&mut ids, five, &[]),
        tree_with(&mut ids, five, &[]),
    ];
    session(&gone[1]);
    hub_skill(&gone[1], ".agents/skills");
    hub_skill(&gone[2], ".claude/skills");
    copied(&gone[3]);
    let mut kept = vec![
        tree_with(&mut ids, five, &["target/debug/app", ".env"]),
        tree_with(&mut ids, five, &["services/api/.env.local"]),
        tree_with(&mut ids, five, &["data/local.sqlite"]),
        tree_with(&mut ids, five, &[".claude/settings.local.json"]),
        tree_with(&mut ids, None, &[".env"]),
        // Only named as the node's folder is.
        tree_with(&mut ids, five, &[".pill/notes.md"]),
        tree_with(&mut ids, five, &[".pill/.env"]),
        tree_with(&mut ids, five, &[".pill/local.sqlite"]),
        tree_with(&mut ids, five, &["sub/.pill/session.jsonl"]),
    ];
    hub_skill(&kept[3], ".claude/skills");
    session(&kept[5]);
    // The member's own skill, begun as a copy of one of the hub's.
    let mine = tree_with(&mut ids, five, &[]);
    let from = hub_skill(&mine, ".claude/skills");
    let own_skill = mine.join(".claude/skills/mine");
    assert!(std::process::Command::new("cp").arg("-R").arg(&from).arg(&own_skill).status().unwrap().success());
    write(&own_skill.join(".env"), 10);
    kept.push(mine);
    // A project's skill copied, then changed there, or added to.
    for file in ["SKILL.md", ".env"] {
        let tree = tree_with(&mut ids, five, &[]);
        let copy = copied(&tree);
        std::thread::sleep(Duration::from_millis(20));
        write(&copy.join(file), 10);
        kept.push(tree);
    }
    let linked = tree_with(&mut ids, five, &[]);
    write(&fake.data.join("elsewhere/.env"), 10);
    std::os::unix::fs::symlink(fake.data.join("elsewhere/.env"), linked.join(".env")).unwrap();
    kept.push(linked);
    // Work not committed is not said to be reclaimable either.
    let dirty = tree_with(&mut ids, five, &[]);
    std::fs::write(dirty.join("page.ts"), "mine\n").unwrap();
    kept.push(dirty);

    // Past the keep of one of no thread here too.
    let now = later(5 * AN_HOUR);
    let dry = sweep_with_mode(&fake, &config(), now, SweepMode::DryRun);
    let measured = measure_storage(&fake, &config(), now);
    assert!(gone.iter().chain(&kept).all(|tree| tree.join(".git").is_file()), "a dry run takes nothing");
    let swept = sweep(&fake, &config(), now);
    assert_eq!((swept.worktrees, swept.errors), (4, 0), "{swept:?}");
    assert_eq!((dry.worktrees, dry.bytes, dry.errors), (4, swept.bytes, 0), "the dry run said what the sweep took: {dry:?} / {swept:?}");
    assert_eq!(measured.reclaimable_bytes, swept.bytes + swept.docs_bytes, "and so does the measure");
    for tree in &gone {
        assert!(tree.symlink_metadata().is_err(), "{} went", tree.display());
    }
    for tree in &kept {
        assert!(tree.join(".git").is_file(), "{} stays", tree.display());
    }
    assert!(kept[0].join(".env").is_file() && kept[0].join("target/debug/app").is_file(), "whole");
    assert!(kept[1].join("services/api/.env.local").is_file() && kept[2].join("data/local.sqlite").is_file());
    assert!(own_skill.join(".env").is_file() && kept[7].join(".pill/local.sqlite").is_file());
    // However long after.
    assert_eq!(sweep(&fake, &config(), later(400 * DAY)).worktrees, 0);
    assert!(kept.iter().all(|tree| tree.join(".git").is_file()));
}

/// An open thread's worktree, a followed or busy one's, one archived
/// lately, one changed within the grace, and one another thread works in
/// all stay.
#[test]
fn open_busy_young_or_shared_worktrees_are_kept() {
    if !has_git() {
        return;
    }
    let mut fake = Fake::new("worktrees-open");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let open: ThreadId = ids.id(1);
    let open_tree = fake.data.join("threads").join(open.as_str()).join("tree");
    git(&repo, &["worktree", "add", "-q", "-b", &crate::drive::worktree_branch(&open), open_tree.to_str().unwrap()]);
    fake.thread_in(open.clone(), &open_tree);
    let (live, live_tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    fake.store.set_live(&live, true).unwrap();
    let (followed, followed_tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    fake.followed.insert(followed);
    let (busy, busy_tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    fake.busy.insert(fake.store.thread(&busy).unwrap().unwrap().chat);
    let (_, young_tree) = fake.worktree_thread(&mut ids, &repo, "", Some(AN_HOUR));
    let (_, fresh_tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    write(&fresh_tree.join("target/fresh"), 10);
    crate::test_files::set_file_modified(&fresh_tree.join("target/fresh"), two_hours_on() - Duration::from_secs(600));
    let (_, shared_tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    fake.thread_in(ids.id(1), &shared_tree);

    let swept = sweep(&fake, &config(), two_hours_on());
    assert_eq!((swept.worktrees, swept.errors), (0, 0), "{swept:?}");
    for tree in [&open_tree, &live_tree, &followed_tree, &busy_tree, &young_tree, &fresh_tree, &shared_tree] {
        assert!(tree.join(".git").is_file(), "{} stays", tree.display());
    }
}

/// A worktree of no thread here goes once untouched for the keep, only on
/// its own branch (by its folder's name); on another, it is no thread's to
/// take.
#[test]
fn a_worktree_of_no_thread_here_goes_only_on_its_own_branch() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("worktrees-orphan");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let (orphan, orphan_tree) = fake.worktree_thread(&mut ids, &repo, "", None);
    let other: ThreadId = ids.id(1);
    let other_tree = fake.data.join("threads").join(other.as_str()).join("tree");
    git(&repo, &["worktree", "add", "-q", "-b", "member/mine", other_tree.to_str().unwrap()]);
    // Untouched for less than the keep: both stay.
    assert_eq!(sweep(&fake, &config(), two_hours_on()).worktrees, 0);
    let swept = sweep(&fake, &config(), later(5 * AN_HOUR));
    assert_eq!((swept.worktrees, swept.errors), (1, 0), "{swept:?}");
    assert!(orphan_tree.symlink_metadata().is_err());
    assert!(!branch_there(&repo, &crate::drive::worktree_branch(&orphan)));
    assert!(other_tree.join(".git").is_file() && branch_there(&repo, "member/mine"));
    assert_eq!(fake.store.worktree(&orphan).unwrap(), None, "nothing is noted for no thread");
}

/// One sweep takes at most its limit of worktrees, counting only those it
/// took: worktrees it keeps (with work in them) never hold up the rest.
#[test]
fn the_limit_counts_only_worktrees_taken() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("worktrees-limit");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let mut dirty = Vec::new();
    for _ in 0..3 {
        let (_, tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
        write(&tree.join("notes.md"), 10);
        dirty.push(tree);
    }
    let clean: Vec<PathBuf> = (0..3).map(|_| fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR)).1).collect();
    let limited = Config { worktree_reap_limit: 2, ..config() };
    assert_eq!(sweep(&fake, &limited, two_hours_on()).worktrees, 2);
    assert_eq!(sweep(&fake, &limited, two_hours_on()).worktrees, 1);
    assert!(clean.iter().all(|tree| tree.symlink_metadata().is_err()));
    assert!(dirty.iter().all(|tree| tree.join(".git").is_file()));
    // No limit: all that can go, at once.
    let (_, a) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    let (_, b) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    let (_, c) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    assert_eq!(sweep(&fake, &Config { worktree_reap_limit: 0, ..config() }, two_hours_on()).worktrees, 3);
    assert!([a, b, c].iter().all(|tree| tree.symlink_metadata().is_err()));
}

/// The member's worktree of the same repository on a volume not mounted
/// now (its folder gone, git's record of it left) is never pruned while a
/// thread's worktree is taken.
#[test]
fn a_members_worktree_not_there_now_is_never_pruned() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("worktrees-unmounted");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let members = fake.data.join("volume/feature");
    git(&repo, &["worktree", "add", "-q", "-b", "member/feature", members.to_str().unwrap()]);
    let record: Vec<PathBuf> = std::fs::read_dir(repo.join(".git/worktrees")).unwrap().flatten().map(|entry| entry.path()).collect();
    std::fs::rename(fake.data.join("volume"), fake.data.join("unmounted")).unwrap();
    let (_, tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    assert_eq!(sweep(&fake, &config(), two_hours_on()).worktrees, 1);
    assert!(tree.symlink_metadata().is_err());
    for admin in record {
        assert!(admin.is_dir(), "git's record of {} stays", admin.display());
    }
    assert!(branch_there(&repo, "member/feature"));
}

/// A thread's own folder goes by its own keep once its worktree is taken:
/// not in the sweep that took the worktree (the folder changed then), in a
/// later one.
#[test]
fn an_archived_threads_folder_goes_in_a_later_sweep_than_its_worktree() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("worktrees-two-sweeps");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let (thread, tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    let own = tree.parent().unwrap().to_path_buf();
    let first = sweep(&fake, &config(), two_hours_on());
    assert_eq!((first.worktrees, first.thread_dirs), (1, 0), "{first:?}");
    assert!(own.is_dir());
    let second = sweep(&fake, &config(), later(2 * DAY));
    assert_eq!((second.worktrees, second.thread_dirs), (0, 1), "{second:?}");
    assert!(!own.exists());
    // Where to make it again from stays with its thread.
    assert!(fake.store.worktree(&thread).unwrap().is_some());
}

/// A thread's worktree lock is one for every holder while any holds it,
/// its own to each thread, and let go when none does. Held, it keeps the
/// sweep from that thread's worktree, and the sweep waiting on it holds
/// the gate for no one to wait on.
#[test]
fn a_worktree_lock_is_the_threads_own_and_the_sweep_waits_on_it_without_the_gate() {
    let mut ids = IdGen::new();
    let (a, b): (ThreadId, ThreadId) = (ids.id(1), ids.id(2));
    let held = worktree_lock(&a);
    assert!(Arc::ptr_eq(&held, &worktree_lock(&a)), "one lock while it is held");
    assert!(!Arc::ptr_eq(&held, &worktree_lock(&b)));
    let guard = held.try_lock().unwrap();
    assert!(worktree_lock(&b).try_lock().is_ok(), "another thread's is free");
    assert!(worktree_lock(&a).try_lock().is_err());
    drop(guard);
    let weak = Arc::downgrade(&held);
    drop(held);
    assert!(weak.upgrade().is_none(), "let go once no one holds it");
    if !has_git() {
        return;
    }
    let fake = Fake::new("worktrees-lock");
    let repo = repository(&fake, "app");
    let (thread, tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    let lock = worktree_lock(&thread);
    let guard = lock.try_lock().unwrap();
    let fake = &fake;
    std::thread::scope(|scope| {
        let sweeping = scope.spawn(move || sweep(fake, &config(), two_hours_on()));
        // The sweep reaches the worktree and waits for its lock.
        let waited = std::time::Instant::now();
        while Arc::strong_count(&lock) < 2 && waited.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(Arc::strong_count(&lock) >= 2, "the sweep never reached the worktree");
        std::thread::sleep(Duration::from_millis(100));
        assert!(!sweeping.is_finished(), "the sweep waits for the worktree's lock");
        drop(gate());
        assert!(tree.join(".git").is_file(), "nothing taken while it is held");
        drop(guard);
        assert_eq!(sweeping.join().unwrap().worktrees, 1);
    });
    assert!(tree.symlink_metadata().is_err());
}

fn head_of(dir: &Path, rev: &str) -> String {
    git(dir, &["rev-parse", rev])
}

/// A thread here's own branch goes with its worktree only when a turn that
/// opens the thread again loses nothing: its commit in the `HEAD` that turn
/// branches from. Pushed and not merged (a pull request open), or held by
/// another thread's branch alone, it stays, and the thread opened again
/// goes on from its own commit; merged, it goes.
#[test]
fn a_threads_branch_goes_only_when_its_commit_is_in_what_it_would_go_on_from() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("worktrees-pushed");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let origin = fake.data.join("repos/origin.git");
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare", "-b", "main"]);
    git(&repo, &["remote", "add", "origin", origin.to_str().unwrap()]);
    git(&repo, &["push", "-q", "origin", "main"]);
    let commit_in = |tree: &Path, what: &str| {
        std::fs::write(tree.join("page.ts"), format!("{what}\n")).unwrap();
        git(tree, &["commit", "-q", "-am", what]);
        head_of(tree, "HEAD")
    };
    let (pushed, pushed_tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    let pushed_tip = commit_in(&pushed_tree, "pushed");
    git(&pushed_tree, &["push", "-q", "-u", "origin", &crate::drive::worktree_branch(&pushed)]);
    let (child, child_tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    commit_in(&child_tree, "branched");
    git(&repo, &["branch", "pill/a-child", &crate::drive::worktree_branch(&child)]);
    let (merged, merged_tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    commit_in(&merged_tree, "merged");
    git(&repo, &["merge", "-q", "--ff-only", &crate::drive::worktree_branch(&merged)]);

    let swept = sweep(&fake, &config(), two_hours_on());
    assert_eq!((swept.worktrees, swept.errors), (3, 0), "{swept:?}");
    assert!(branch_there(&repo, &crate::drive::worktree_branch(&pushed)), "pushed, not merged: stays");
    assert!(branch_there(&repo, &crate::drive::worktree_branch(&child)), "held by another branch alone: stays");
    assert!(!branch_there(&repo, &crate::drive::worktree_branch(&merged)), "merged: goes");

    // Opened again: on its own commit, not `main`'s.
    let row = fake.store.thread(&pushed).unwrap().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(crate::drive::reopen_in(&fake.store, &fake.data, &row)).unwrap();
    assert_eq!(head_of(&pushed_tree, "HEAD"), pushed_tip);
    assert_eq!(std::fs::read_to_string(pushed_tree.join("page.ts")).unwrap(), "pushed\n");
}

/// A worktree with a folder in it the node cannot remove what is in (left
/// by a container's build, say) is never handed to git, whose removal
/// would stop part way with its record of the worktree gone.
#[cfg(unix)]
#[test]
fn a_worktree_with_a_folder_the_node_cannot_empty_is_kept_whole() {
    use std::os::unix::fs::PermissionsExt;
    // SAFETY: geteuid reads the process's user and touches no memory.
    if !has_git() || unsafe { libc::geteuid() } == 0 {
        return;
    }
    let fake = Fake::new("worktrees-unremovable");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let (_, tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    let stuck = tree.join("target/owned-by-root");
    write(&stuck.join("artifact"), 10);
    std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o555)).unwrap();
    let swept = sweep(&fake, &config(), two_hours_on());
    std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!((swept.worktrees, swept.errors), (0, 0), "{swept:?}");
    assert!(tree.join(".git").is_file() && stuck.join("artifact").is_file());
    let admin = PathBuf::from(std::fs::read_to_string(tree.join(".git")).unwrap().trim().strip_prefix("gitdir:").unwrap().trim());
    assert!(admin.join("gitdir").is_file(), "git's record of it stays");
    // Once it can be emptied (and the time it was kept for is out), it goes.
    assert_eq!(sweep(&fake, &config(), two_hours_on() + KEPT_WORKTREE_BACKOFF).worktrees, 1);
}

/// A worktree kept for what is in it is not walked, nor git asked of it,
/// again for a while: a change git would see only by asking goes unseen
/// until the time is out, or its index or folder changes.
#[test]
fn a_worktree_kept_for_its_work_is_not_looked_at_again_until_it_changes_or_time_is_out() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("worktrees-backoff");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let (_, waited) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    let (_, touched) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    for tree in [&waited, &touched] {
        std::fs::write(tree.join("page.ts"), "changed\n").unwrap();
    }
    let at = two_hours_on();
    assert_eq!(sweep(&fake, &config(), at).worktrees, 0, "work not committed");
    // Put back as committed: only git would see it, and it is not asked.
    for tree in [&waited, &touched] {
        std::fs::write(tree.join("page.ts"), "old\n").unwrap();
    }
    assert_eq!(sweep(&fake, &config(), at + Duration::from_secs(1800)).worktrees, 0, "not looked at again so soon");
    assert!(waited.join(".git").is_file() && touched.join(".git").is_file());
    // Its index changed: looked at again, and taken.
    let admin = PathBuf::from(std::fs::read_to_string(touched.join(".git")).unwrap().trim().strip_prefix("gitdir:").unwrap().trim());
    crate::test_files::set_file_modified(&admin.join("index"), SystemTime::now() - Duration::from_secs(60));
    assert_eq!(sweep(&fake, &config(), at + Duration::from_secs(1800)).worktrees, 1);
    assert!(touched.symlink_metadata().is_err() && waited.join(".git").is_file());
    // Its time out: looked at again, and taken.
    assert_eq!(sweep(&fake, &config(), at + 7 * AN_HOUR).worktrees, 1);
    assert!(waited.symlink_metadata().is_err());
}

/// A worktree a dry run finds kept is not asked of again by the next, until
/// it changes or the time is out; a sweep the member asks for meanwhile
/// goes by its own look, never by a dry run's.
#[test]
fn a_dry_run_keeps_in_mind_what_it_found_kept_and_a_sweep_still_looks() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("worktrees-dry-backoff");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    std::fs::write(repo.join(".gitignore"), "target/\n.env\n").unwrap();
    std::fs::create_dir_all(repo.join("api")).unwrap();
    std::fs::write(repo.join("api/main.ts"), "old\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "what git ignores"]);
    let trees: Vec<PathBuf> = (0..3).map(|_| fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR)).1).collect();
    let [touched, waited, swept] = &trees[..] else { unreachable!() };
    for tree in &trees {
        write(&tree.join("api/.env"), 10);
    }
    let at = two_hours_on();
    let would = |at: SystemTime| {
        let would = sweep_with_mode(&fake, &config(), at, SweepMode::DryRun);
        assert_eq!(would.errors, 0, "{would:?}");
        would.worktrees
    };
    assert_eq!(would(at), 0, "each holds a `.env`");
    assert!(trees.iter().all(|tree| kept_worktrees().get(tree).is_some_and(|mark| !mark.by_sweep)));
    // The `.env` gone, which neither the worktree's folder nor its index
    // shows: only git would see it, and it is not asked.
    for tree in &trees {
        std::fs::remove_file(tree.join("api/.env")).unwrap();
    }
    assert_eq!(would(at), 0, "not asked again so soon");
    assert_eq!(measure_storage(&fake, &config(), at).reclaimable_bytes, 0);
    // Its index changed: asked again.
    let admin = PathBuf::from(std::fs::read_to_string(touched.join(".git")).unwrap().trim().strip_prefix("gitdir:").unwrap().trim());
    crate::test_files::set_file_modified(&admin.join("index"), SystemTime::now() - Duration::from_secs(60));
    assert_eq!(would(at), 1);
    // The time out: each is.
    assert_eq!(would(at + KEPT_WORKTREE_BACKOFF), 3);
    // Kept again by a dry run, then swept: the sweep looks for itself.
    write(&swept.join("api/.env"), 10);
    let on = at + 2 * KEPT_WORKTREE_BACKOFF;
    assert_eq!(would(on), 2);
    std::fs::remove_file(swept.join("api/.env")).unwrap();
    assert_eq!(would(on), 2);
    assert_eq!(sweep(&fake, &config(), on).worktrees, 3);
    assert!([touched, waited, swept].iter().all(|tree| tree.symlink_metadata().is_err()));
}

/// One dry run asks git of no more worktrees than a sweep may take, kept
/// ones counted too, and says no more than would go; the next goes on past
/// those found kept, until all that would go is said. A sweep is not held
/// to it.
#[test]
fn a_dry_run_asks_git_of_only_so_many_worktrees_at_a_time() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("worktrees-dry-limit");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let trees: Vec<PathBuf> = (0..5).map(|_| fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR)).1).collect();
    let (dirty, clean) = trees.split_at(3);
    for tree in dirty {
        write(&tree.join("notes.md"), 10);
    }
    let limited = Config { worktree_reap_limit: 2, ..config() };
    let at = two_hours_on();
    let in_mind = || dirty.iter().filter(|tree| kept_worktrees().contains_key(*tree)).count();
    let mut said = 0;
    for _ in 0..4 {
        let before = in_mind();
        said = sweep_with_mode(&fake, &limited, at, SweepMode::DryRun).worktrees;
        assert_eq!(said + in_mind() - before, 2, "two asked of, each kept or to go");
        if said == 2 {
            break;
        }
    }
    assert_eq!(said, 2, "past the kept ones, all that would go is said");
    assert!(trees.iter().all(|tree| tree.join(".git").is_file()));
    assert_eq!(sweep(&fake, &limited, at).worktrees, 2);
    assert!(clean.iter().all(|tree| tree.symlink_metadata().is_err()));

    // No limit on what a sweep takes: a dry run has its own.
    let unlimited = Config { worktree_reap_limit: 0, ..config() };
    let asked = |asked: usize, config: &Config, mode: SweepMode| TreeTally { asked, ..TreeTally::default() }.may_ask(&fake, config, mode);
    assert!(asked(DRY_RUN_ASKS - 1, &unlimited, SweepMode::DryRun) && !asked(DRY_RUN_ASKS, &unlimited, SweepMode::DryRun));
    assert!(asked(DRY_RUN_ASKS, &unlimited, SweepMode::Apply) && asked(2, &limited, SweepMode::Apply) && !asked(2, &limited, SweepMode::DryRun));
}

/// A store that stays past its cap by about as much is said once, not at
/// every sweep: again when it moves by a tenth or more, a day on, or when
/// it goes past its cap again after falling under it.
#[test]
fn a_store_past_its_cap_is_said_again_only_when_that_changes_by_much() {
    let over = |harness: &'static str, over_bytes: u64| OverCap { harness, over_bytes, total_bytes: over_bytes + 100, ..OverCap::default() };
    let names = |due: Vec<&OverCap>| due.into_iter().map(|over| (over.harness, over.over_bytes)).collect::<Vec<_>>();
    let mut warnings = OverCapWarnings::default();
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    let minute = Duration::from_secs(60);
    // First past its cap: said.
    assert_eq!(names(warnings.due(&[over("claude", 1_000)], at)), [("claude", 1_000)]);
    // A few bytes more or less each sweep: not said again.
    assert!(warnings.due(&[over("claude", 1_050)], at + minute).is_empty());
    assert!(warnings.due(&[over("claude", 950)], at + 2 * minute).is_empty());
    assert!(warnings.due(&[over("claude", 1_099)], at + 3 * minute).is_empty());
    // A tenth or more of what was last said: said, and measured from there.
    assert_eq!(names(warnings.due(&[over("claude", 1_100)], at + 4 * minute)), [("claude", 1_100)]);
    assert!(warnings.due(&[over("claude", 1_150)], at + 5 * minute).is_empty());
    assert_eq!(names(warnings.due(&[over("claude", 900)], at + 6 * minute)), [("claude", 900)]);
    // Another store past its cap: it alone is said.
    assert_eq!(names(warnings.due(&[over("claude", 900), over("codex", 10)], at + 7 * minute)), [("codex", 10)]);
    // A day after it was last said: said again, as it is.
    let day = Duration::from_secs(24 * 3600);
    assert_eq!(names(warnings.due(&[over("claude", 900), over("codex", 10)], at + 6 * minute + day)), [("claude", 900)]);
    // A clock put back: said, rather than never again.
    assert_eq!(names(warnings.due(&[over("codex", 10)], at)), [("codex", 10)]);
    // Under its cap, then past it again: said at once.
    assert!(warnings.due(&[], at + minute).is_empty());
    assert_eq!(names(warnings.due(&[over("codex", 10)], at + 2 * minute)), [("codex", 10)]);
}

/// DUR-3d N1: how a sweep ended goes to the node's next look at itself
/// with each store left past its cap and what holds it there, and counts
/// what it took, the engine's docs included, as the storage report does.
#[test]
fn a_sweeps_summary_carries_each_store_past_its_cap() {
    let swept = Swept {
        bytes: 10,
        docs_bytes: 5,
        over_cap_bytes: 1500,
        pages_reclaimed: 4,
        errors: 2,
        over_cap: vec![OverCap { harness: "claude-code", total_bytes: 3000, over_bytes: 1500, resumable_bytes: 2000, resumable_sessions: 2, placed_bytes: 600, recent_bytes: 393, left_bytes: 7 }],
        ..Swept::default()
    };
    let summary = swept.summary(99);
    assert_eq!((summary.at, summary.bytes_taken, summary.over_cap_bytes, summary.pages_reclaimed, summary.errors), (99, 15, 1500, 4, 2));
    assert_eq!(summary.bytes_taken, summary_of(&swept, false).bytes_freed, "one count for both");
    assert_eq!(
        summary.over_cap,
        [pill_proto::node_diag::OverCapStore { harness: "claude-code".into(), total_bytes: 3000, over_bytes: 1500, resumable_bytes: 2000, resumable_sessions: 2, placed_bytes: 600, recent_bytes: 393, left_bytes: 7 }]
    );
}

// --- the engine's docs ------------------------------------------------------

/// A slot of `thread` (NH-3) running in `chat`, in `state`.
fn slot(fake: &Fake, thread: &ThreadId, slot_id: &str, chat: &str, state: &str) {
    let db = rusqlite::Connection::open(fake.data.join("node.sqlite3")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.execute(
        "INSERT INTO thread_harness_sessions (thread_id, slot_id, harness, chat_id, state, updated_at) VALUES (?1, ?2, 'claude-code', ?3, ?4, 1)",
        rusqlite::params![thread.as_str(), slot_id, chat, state],
    )
    .unwrap();
}

fn ms_ago(ago: Duration) -> i64 {
    (SystemTime::now() - ago).duration_since(SystemTime::UNIX_EPOCH).unwrap().as_millis() as i64
}

const HOUR_D: Duration = Duration::from_secs(3600);

/// No cap: the passes by kind and age alone.
fn doc_config() -> Config {
    Config { doc_max_bytes: 0, ..config() }
}

#[test]
fn doc_settings_come_from_the_environment_with_floors() {
    let config = Config::default();
    assert_eq!((config.doc_archived_keep, config.doc_open_keep, config.doc_max_bytes, config.doc_reap_limit), (DAY, 3 * DAY, 1024 * MIB, 4096));
    assert!(!config.doc_sweep_disabled);
    let set = Config::from_lookup(env(&[(DOC_ARCHIVED_KEEP_VAR, "0"), (DOC_OPEN_KEEP_VAR, "12"), (DOC_MAX_VAR, "64"), (DOC_REAP_LIMIT_VAR, "0"), (DOC_SWEEP_DISABLED_VAR, "yes")]));
    assert!(set.doc_sweep_disabled);
    assert!(set.enabled, "the docs pass alone is off");
    assert_eq!(set.doc_archived_keep, set.active_grace, "0: once past the active grace");
    assert_eq!(set.doc_open_keep, 12 * HOUR_D);
    assert_eq!(set.doc_max_bytes, 64 * MIB);
    assert_eq!(set.doc_reap_limit, 0);
}

/// What each pass takes, and what none ever does.
#[test]
fn the_docs_sweep_takes_settled_docs_and_never_those_in_use() {
    let mut ids = IdGen::new();
    let mut fake = Fake::new("docs-sweep");
    fake.doc_pages = 7;
    let old = 4 * DAY;
    let archived = |fake: &Fake, ids: &mut IdGen, ago: Duration| {
        let row = fake.thread(ids, "claude-code");
        fake.store.mark_archived(&row.thread, ms_ago(ago)).unwrap();
        fake.doc(&row.chat, 100, ago);
        row
    };
    // Taken: archived past its keep, with a sub-agent's doc; open and idle
    // past its keep; a sub-agent's doc of an open idle thread; a chat of no
    // thread here (a UUID) with its sub-agents'.
    let archived_old = archived(&fake, &mut ids, 2 * DAY);
    fake.doc(&format!("{}--sub--a", archived_old.chat), 10, 2 * DAY);
    let open_idle = fake.thread(&mut ids, "claude-code");
    fake.doc(&open_idle.chat, 100, old);
    let open_recent = fake.thread(&mut ids, "claude-code");
    fake.store.touch_active(&open_recent.thread, ms_ago(2 * HOUR_D)).unwrap();
    fake.doc(&open_recent.chat, 100, 2 * HOUR_D);
    fake.doc(&format!("{}--sub--done", open_recent.chat), 10, 2 * HOUR_D);
    let orphan = uuid::Uuid::new_v4().to_string();
    fake.doc(&orphan, 100, 2 * HOUR_D);
    fake.doc(&format!("{orphan}--sub--x"), 10, 2 * HOUR_D);

    // Kept: archived within its keep; a followed thread's sub-agent; a
    // fresh orphan; docs that are no chat's; the engine's own; sync work
    // kept; pinned in the engine; a chat running; a thread followed; a slot
    // draining (and its slot's own chat); an open thread saved lately.
    let archived_new = archived(&fake, &mut ids, 2 * HOUR_D);
    let live = fake.thread(&mut ids, "claude-code");
    fake.store.set_live(&live.thread, true).unwrap();
    fake.doc(&live.chat, 100, old);
    fake.doc(&format!("{}--sub--b", live.chat), 10, old);
    let fresh_orphan = uuid::Uuid::new_v4().to_string();
    fake.doc(&fresh_orphan, 100, Duration::from_secs(600));
    for other in ["notes-doc", "registry1", "workspace2", "workspace", "registry1--sub--x"] {
        fake.doc(other, 1000, old);
    }
    let pending = archived(&fake, &mut ids, old);
    fake.doc_pending.insert(format!("{}--sub--p", pending.chat));
    let pinned = archived(&fake, &mut ids, old);
    fake.doc_pinned.insert(pinned.chat.clone());
    let busy = archived(&fake, &mut ids, old);
    fake.busy.insert(busy.chat.clone());
    let followed = archived(&fake, &mut ids, old);
    fake.followed.insert(followed.thread.clone());
    let draining = archived(&fake, &mut ids, old);
    let draining_chat = uuid::Uuid::new_v4().to_string();
    slot(&fake, &draining.thread, "drain-1", &draining_chat, "draining");
    fake.doc(&draining_chat, 100, old);
    let saved_lately = fake.thread(&mut ids, "claude-code");
    fake.doc(&saved_lately.chat, 100, 2 * HOUR_D);

    let swept = sweep(&fake, &doc_config(), SystemTime::now());
    for gone in [&archived_old.chat, &format!("{}--sub--a", archived_old.chat), &open_idle.chat, &format!("{}--sub--done", open_recent.chat), &orphan, &format!("{orphan}--sub--x")] {
        assert!(!fake.has_doc(gone), "{gone} taken");
    }
    for kept in [&open_recent.chat, &archived_new.chat, &live.chat, &format!("{}--sub--b", live.chat), &fresh_orphan, &pending.chat, &pinned.chat, &busy.chat, &followed.chat, &draining.chat, &draining_chat, &saved_lately.chat] {
        assert!(fake.has_doc(kept), "{kept} kept");
    }
    for other in ["notes-doc", "registry1", "workspace2", "workspace", "registry1--sub--x"] {
        assert!(fake.has_doc(other), "{other} is no chat's: kept");
    }
    assert_eq!(swept.docs_pruned, 6, "{swept:?}");
    assert_eq!(swept.docs_bytes, 100 + 10 + 100 + 10 + 100 + 10);
    assert_eq!(swept.docs_pages_reclaimed, 7);
    let calls = fake.doc_calls();
    assert_eq!(calls.last().map(String::as_str), Some("maintain, may convert"), "an idle engine may convert: {calls:?}");
    assert!(calls.contains(&format!("purge {}--sub--done", open_recent.chat)), "a sub-agent's doc alone: {calls:?}");
    assert!(calls.contains(&format!("purge {} +subs", archived_old.chat)), "{calls:?}");
    assert!(calls.contains(&format!("purge {orphan} +subs")), "{calls:?}");
    // The protected thread rows were not touched.
    assert!(fake.store.thread(&draining.thread).unwrap().is_some());

    // Nothing left to take: the store's upkeep still runs.
    let swept = sweep(&fake, &doc_config(), SystemTime::now());
    assert_eq!(swept.docs_pruned, 0);
    assert_eq!(swept.docs_pages_reclaimed, 7);
}

/// Past the cap, archived threads' docs go first, then open threads' idle
/// past the floor, the longest idle first in each, only until the docs left
/// are under it, at most the reap limit; an open thread active within the
/// floor, and a followed thread, never.
#[test]
fn the_docs_cap_takes_archived_then_long_idle_open_threads() {
    let mut ids = IdGen::new();
    let fake = Fake::new("docs-cap");
    let mib = MIB;
    // Its last turn `active` ago, archived (or not), its doc saved `saved` ago.
    let thread = |ids: &mut IdGen, active: Duration, archived: bool, saved: Duration| {
        let row = fake.thread(ids, "claude-code");
        fake.store.touch_active(&row.thread, ms_ago(active)).unwrap();
        if archived {
            fake.store.mark_archived(&row.thread, ms_ago(2 * HOUR_D)).unwrap();
        }
        fake.doc(&row.chat, 2 * mib, saved);
        row
    };
    let archived_recent = thread(&mut ids, 5 * HOUR_D, true, 2 * HOUR_D);
    let archived_older = thread(&mut ids, 10 * HOUR_D, true, 2 * HOUR_D);
    let open_long_idle = thread(&mut ids, 48 * HOUR_D, false, 48 * HOUR_D);
    let open_idle_a_day = thread(&mut ids, 30 * HOUR_D, false, 30 * HOUR_D);
    let open_today = thread(&mut ids, 2 * HOUR_D, false, 2 * HOUR_D);
    let live = thread(&mut ids, 100 * HOUR_D, false, 100 * HOUR_D);
    fake.store.set_live(&live.thread, true).unwrap();
    fake.doc("registry1", 64 * mib, 4 * DAY);
    // Every keep long: the cap alone takes.
    let config = Config { doc_max_bytes: 9 * mib, doc_open_keep: 1000 * HOUR_D, doc_archived_keep: 1000 * HOUR_D, ..config() };

    let limited = Config { doc_reap_limit: 1, ..config.clone() };
    let swept = sweep(&fake, &limited, SystemTime::now());
    assert_eq!(swept.docs_pruned, 1);
    assert!(!fake.has_doc(&archived_older.chat), "archived, the longest idle first");

    let swept = sweep(&fake, &config, SystemTime::now());
    assert_eq!(swept.docs_pruned, 1, "10 MiB left, 8 once one more goes: under the cap");
    assert!(!fake.has_doc(&archived_recent.chat), "archived before any open thread");
    assert!(fake.has_doc(&open_long_idle.chat) && fake.has_doc(&open_idle_a_day.chat));

    let tight = Config { doc_max_bytes: 1, ..config };
    sweep(&fake, &tight, SystemTime::now());
    assert!(!fake.has_doc(&open_long_idle.chat) && !fake.has_doc(&open_idle_a_day.chat), "open, idle past the floor");
    assert!(fake.has_doc(&open_today.chat), "open and active within {OPEN_DOC_CAP_FLOOR:?}: never, whatever the cap");
    assert!(fake.has_doc(&live.chat), "followed: never, whatever the cap");
    assert!(fake.has_doc("registry1"), "the engine's own docs count for nothing and go never");
}

/// An archived thread whose doc (and sub-agent's doc) was saved long ago,
/// its journal written just now (a turn saving the doc by deltas keeps its
/// old save time): kept until the journal is past the grace.
#[test]
fn a_journal_written_lately_keeps_its_chats_doc() {
    let mut ids = IdGen::new();
    let fake = Fake::new("docs-journal");
    let row = fake.thread(&mut ids, "claude-code");
    fake.store.mark_archived(&row.thread, ms_ago(4 * DAY)).unwrap();
    fake.doc(&row.chat, 100, 4 * DAY);
    fake.doc(&format!("{}--sub--a", row.chat), 10, 4 * DAY);
    let path = journal(&fake, &row.chat, 3);
    sweep(&fake, &doc_config(), SystemTime::now());
    assert!(fake.has_doc(&row.chat), "its journal was written within the grace");
    assert!(fake.has_doc(&format!("{}--sub--a", row.chat)), "a sub-agent's doc goes by its root's journal");

    age_tree(&path, SystemTime::now() - 2 * HOUR_D);
    let swept = sweep(&fake, &doc_config(), SystemTime::now());
    assert!(!fake.has_doc(&row.chat), "{swept:?}");
}

/// A turn begun lately keeps its chat's docs whatever their saves: a
/// sub-agent's doc of an open thread (pass 1), and an archived thread's
/// past the cap (pass 4), saved long ago and with no journal.
#[test]
fn a_turn_begun_lately_keeps_its_chats_docs() {
    let mut ids = IdGen::new();
    let fake = Fake::new("docs-turn");
    let open = fake.thread(&mut ids, "claude-code");
    fake.store.touch_active(&open.thread, ms_ago(Duration::from_secs(10 * 60))).unwrap();
    fake.doc(&open.chat, 100, 4 * DAY);
    let open_sub = format!("{}--sub--a", open.chat);
    fake.doc(&open_sub, 10, 4 * DAY);
    let archived = fake.thread(&mut ids, "claude-code");
    fake.store.touch_active(&archived.thread, ms_ago(Duration::from_secs(10 * 60))).unwrap();
    fake.store.mark_archived(&archived.thread, ms_ago(Duration::from_secs(10 * 60))).unwrap();
    fake.doc(&archived.chat, 100, 4 * DAY);

    let tight = Config { doc_max_bytes: 1, ..doc_config() };
    let swept = sweep(&fake, &tight, SystemTime::now());
    assert!(fake.has_doc(&open_sub), "its root's turn began within the grace: {swept:?}");
    assert!(fake.has_doc(&open.chat));
    assert!(fake.has_doc(&archived.chat), "archived, past the cap, its last turn within the grace: {swept:?}");
    assert_eq!(swept.docs_pruned, 0);

    // An hour and more later, the turns are past the grace.
    let swept = sweep(&fake, &tight, later(2 * HOUR_D));
    assert!(!fake.has_doc(&open_sub) && !fake.has_doc(&archived.chat), "{swept:?}");
}

/// A turn that begins after the sweep read its threads (its `reopen`
/// noting it under the gate, before the engine (or `settled`) sees the turn)
/// keeps its chat's doc: the last turn is read again under the gate.
#[test]
fn a_turn_begun_as_the_sweep_looks_keeps_its_chats_doc() {
    let mut ids = IdGen::new();
    let mut fake = Fake::new("docs-reopen");
    let row = fake.thread(&mut ids, "claude-code");
    fake.store.touch_active(&row.thread, ms_ago(4 * DAY)).unwrap();
    fake.doc(&row.chat, 100, 4 * DAY);
    // Noted as the sweep reads the doc's save time: after its scan of the
    // threads, before its gate.
    let db = fake.data.join("node.sqlite3");
    let (thread, chat) = (row.thread.clone(), row.chat.clone());
    fake.on_doc_look = Some(Box::new(move |doc: &str| {
        if doc == chat {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.busy_timeout(Duration::from_secs(10)).unwrap();
            conn.execute("UPDATE threads SET last_active_at = ?2 WHERE thread = ?1", rusqlite::params![thread.as_str(), ms_ago(Duration::ZERO)]).unwrap();
        }
    }));

    let swept = sweep(&fake, &doc_config(), SystemTime::now());
    assert!(fake.has_doc(&row.chat), "its turn began as the sweep looked: {swept:?}");
    assert_eq!(swept.docs_pruned, 0);
    assert_eq!(fake.store.last_active_at(&row.thread).unwrap().map(|at| at >= ms_ago(HOUR_D)), Some(true));

    fake.on_doc_look = None;
    let swept = sweep(&fake, &doc_config(), later(4 * DAY));
    assert!(!fake.has_doc(&row.chat), "idle past its keep again: {swept:?}");
}

/// A warm consult session's chat is no thread's, and keeps its doc; a chat
/// a slot of a thread takes while the sweep looks keeps its doc too.
#[test]
fn warm_consult_and_slot_chats_are_not_orphans() {
    let mut ids = IdGen::new();
    let mut fake = Fake::new("docs-warm");
    let warm = uuid::Uuid::new_v4().to_string();
    fake.doc(&warm, 100, 4 * DAY);
    fake.warm.insert(warm.clone());
    let slotted = uuid::Uuid::new_v4().to_string();
    fake.doc(&slotted, 100, 4 * DAY);
    let owner = fake.thread(&mut ids, "claude-code");
    // Active just now: its chats are within every keep.
    fake.store.touch_active(&owner.thread, ms_ago(Duration::ZERO)).unwrap();
    // Written to the store as the sweep reads the doc's save time: after
    // the sweep read which chats are threads', before its gate.
    let db = fake.data.join("node.sqlite3");
    let (thread, chat) = (owner.thread.clone(), slotted.clone());
    fake.on_doc_look = Some(Box::new(move |doc: &str| {
        if doc == chat {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.busy_timeout(Duration::from_secs(10)).unwrap();
            conn.execute(
                "INSERT OR IGNORE INTO thread_harness_sessions (thread_id, slot_id, harness, chat_id, state, updated_at) VALUES (?1, 'codex', 'codex', ?2, 'idle', 1)",
                rusqlite::params![thread.as_str(), chat],
            )
            .unwrap();
        }
    }));

    let swept = sweep(&fake, &doc_config(), SystemTime::now());
    assert!(fake.has_doc(&warm), "a warm consult session's: {swept:?}");
    assert!(fake.has_doc(&slotted), "a slot's, looked at again under the gate: {swept:?}");
    assert_eq!(swept.docs_pruned, 0);

    fake.warm.clear();
    fake.on_doc_look = None;
    sweep(&fake, &doc_config(), SystemTime::now());
    assert!(!fake.has_doc(&warm), "its session ended: an orphan like any other");
    assert!(fake.has_doc(&slotted), "the slot's chat is its thread's now");
}

/// With a turn running the store is tidied, never converted; the docs pass
/// off, no doc goes and the store is still tidied.
#[test]
fn the_docs_store_converts_only_while_idle_and_the_pass_can_be_turned_off() {
    let mut fake = Fake::new("docs-idle");
    let orphan = uuid::Uuid::new_v4().to_string();
    fake.doc(&orphan, 100, 4 * DAY);
    fake.engine_idle = false;
    let off = Config { doc_sweep_disabled: true, ..doc_config() };
    let swept = sweep(&fake, &off, SystemTime::now());
    assert_eq!(swept.docs_pruned, 0);
    assert!(fake.has_doc(&orphan));
    assert_eq!(fake.doc_calls(), vec!["maintain".to_string()], "tidied, not converted, with a turn running");

    fake.engine_idle = true;
    let swept = sweep(&fake, &doc_config(), SystemTime::now());
    assert_eq!(swept.docs_pruned, 1);
    assert_eq!(fake.doc_calls()[1..], [format!("purge {orphan} +subs"), "maintain, may convert".to_string()]);
}

/// A removed thread's slots' chats go with it, each once, before its rows.
#[test]
fn a_removed_thread_takes_its_slots_chats() {
    let mut ids = IdGen::new();
    let fake = Fake::new("remove-slots");
    let row = fake.thread(&mut ids, "claude-code");
    let other = uuid::Uuid::new_v4().to_string();
    let drained = uuid::Uuid::new_v4().to_string();
    slot(&fake, &row.thread, "claude-code", &row.chat, "foreground");
    slot(&fake, &row.thread, "codex", &other, "idle");
    slot(&fake, &row.thread, "drain-1", &drained, "draining");
    slot(&fake, &row.thread, "drain-2", &drained, "idle");

    remove_thread(&fake, &row.thread, Some(&row), true);
    let calls = fake.calls();
    for chat in [&row.chat, &other, &drained] {
        assert_eq!(calls.iter().filter(|call| **call == format!("delete {chat}")).count(), 1, "{chat}: {calls:?}");
    }
    assert!(fake.store.harness_sessions(&row.thread).unwrap().is_empty());
}

// --- open idle threads, Pi and Codex, dry runs and `pill-node gc` -------------

const S6: &str = "66666666-6666-4666-8666-666666666666";
const S7: &str = "77777777-7777-4777-8777-777777777777";

/// Every file and link under `dir`, with its length: what a dry run must
/// leave exactly as it was.
fn every_file(dir: &Path) -> BTreeMap<PathBuf, u64> {
    let mut found = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let meta = path.symlink_metadata().unwrap();
            if meta.is_dir() {
                found.insert(path.clone(), 0);
                stack.push(path);
            } else {
                found.insert(path, meta.len());
            }
        }
    }
    found
}

fn pi_session(fake: &Fake, project: &str, session: &str, bytes: usize) -> PathBuf {
    let file = fake.data.join("homes/pi/agent/sessions").join(project).join(format!("2026-12-01T10-00-00-000Z_{session}.jsonl"));
    write(&file, bytes);
    file
}

fn codex_session(fake: &Fake, home: &str, session: &str, bytes: usize) -> PathBuf {
    let file = fake.data.join("homes").join(home).join(format!("sessions/2026/12/01/rollout-2026-12-01T10-00-00-{session}.jsonl"));
    write(&file, bytes);
    file
}

#[test]
fn open_thread_keeps_come_from_the_environment_with_a_floor_and_overrides() {
    let default = Config::default();
    assert_eq!((default.open_worktree_keep, default.open_empty_dir_keep, default.open_session_keep), (7 * DAY, 14 * DAY, 30 * DAY));
    let set = Config::from_lookup(env(&[(OPEN_WORKTREE_KEEP_VAR, "48"), (OPEN_EMPTY_DIR_KEEP_VAR, "0"), (OPEN_SESSION_KEEP_VAR, "1")]));
    assert_eq!(set.open_worktree_keep, 2 * DAY);
    assert_eq!(set.open_empty_dir_keep, Duration::ZERO, "zero: off");
    assert_eq!(set.open_session_keep, OPEN_KEEP_FLOOR, "never sooner than a day after its last turn");
    let over = Config::default().with_overrides(&Overrides {
        enabled: Some(false),
        harness_max_mb: Some(10),
        open_worktree_keep_hours: Some(0),
        open_session_keep_hours: Some(2),
        archived_session_keep_hours: Some(48),
        thread_dir_keep_hours: Some(72),
        ..Overrides::default()
    });
    assert!(!over.enabled);
    assert_eq!(over.harness_max_bytes, 10 * MIB);
    assert_eq!((over.open_worktree_keep, over.open_session_keep, over.open_empty_dir_keep), (Duration::ZERO, OPEN_KEEP_FLOOR, 14 * DAY));
    assert_eq!((over.archived_session_keep, over.thread_dir_keep), (2 * DAY, 3 * DAY));
    assert_eq!(Config::default().with_overrides(&Overrides::default()), Config::default());
    let parsed: Overrides = serde_json::from_str(r#"{"open_session_keep_hours": 5}"#).unwrap();
    assert_eq!(parsed, Overrides { open_session_keep_hours: Some(5), ..Overrides::default() });
}

/// The store says when each thread last had a turn, which open threads
/// are idle past a time (never a followed or archived one), and opens its
/// file to be looked at alone beside a writer, every write refused.
#[test]
fn the_store_says_which_open_threads_are_idle_and_opens_read_only() {
    let fake = Fake::new("store-idle");
    let mut ids = IdGen::new();
    let idle = fake.thread(&mut ids, "claude-code");
    fake.store.touch_active(&idle.thread, 1_000).unwrap();
    let never = fake.thread(&mut ids, "claude-code");
    let recent = fake.thread(&mut ids, "claude-code");
    fake.store.touch_active(&recent.thread, 9_000).unwrap();
    let live = fake.thread(&mut ids, "claude-code");
    fake.store.set_live(&live.thread, true).unwrap();
    let archived = fake.thread(&mut ids, "claude-code");
    fake.store.mark_archived(&archived.thread, 2).unwrap();
    let mut idle_now = fake.store.open_idle_before(5_000).unwrap();
    idle_now.sort();
    let mut expected = vec![idle.thread.clone(), never.thread.clone()];
    expected.sort();
    assert_eq!(idle_now, expected);
    let rows = fake.store.lifecycle_dirs().unwrap();
    let of = |thread: &ThreadId| rows.iter().find(|row| &row.thread == thread).unwrap().last_active_at;
    assert_eq!((of(&idle.thread), of(&never.thread), of(&recent.thread)), (Some(1_000), Some(1), Some(9_000)));

    let looked = Store::open_read_only(&fake.data.join("node.sqlite3")).unwrap();
    assert_eq!(looked.lifecycle_dirs().unwrap().len(), 5);
    assert!(looked.thread(&idle.thread).unwrap().is_some());
    assert!(looked.mark_archived(&idle.thread, 3).is_err(), "a read-only look writes nothing");
    assert_eq!(fake.store.archived_at(&idle.thread).unwrap(), None);
    // The writer goes on beside it.
    fake.store.touch_active(&idle.thread, 2_000).unwrap();
    assert_eq!(looked.last_active_at(&idle.thread).unwrap(), Some(2_000));
}

/// A Pi or Codex file is named for its session at its end; nothing else is.
#[test]
fn pi_and_codex_files_are_read_for_their_session() {
    assert_eq!(suffixed_session(&format!("2026-12-01T10-00-00-000Z_{S1}.jsonl")), Some(S1));
    assert_eq!(suffixed_session(&format!("rollout-2026-12-01T10-00-00-{S2}.jsonl")), Some(S2));
    assert_eq!(suffixed_session(&format!("{S3}.jsonl")), Some(S3));
    for not in [format!("x{S1}.jsonl"), format!("rollout-{S1}.json"), "rollout-abc.jsonl".to_owned(), format!("rollout-{S1}.jsonl.bak"), ".jsonl".to_owned()] {
        assert_eq!(suffixed_session(&not), None, "{not}");
    }
}

/// Pi's and Codex's stores are kept bounded as the others: past the cap,
/// the sessions no thread here would resume go (usage read first), their
/// files alone; a Codex session goes from its days' folder and its
/// archived folder together; one a thread would resume, and one written
/// lately, stay; a link is never followed; Codex Security's store is its
/// own. A removed thread's Pi or Codex session goes with it.
#[test]
fn pi_and_codex_sessions_are_kept_bounded_as_the_others() {
    let fake = Fake::new("pi-codex");
    let mut ids = IdGen::new();
    let pi_row = fake.thread(&mut ids, "pi");
    fake.store.touch_active(&pi_row.thread, now_ms()).unwrap();
    fake.store.note_run_session("pi", S1, pi_row.thread.as_str(), 1).unwrap();
    let kept_pi = pi_session(&fake, "--work-a--", S1, 1000);
    let gone_pi = pi_session(&fake, "--work-a--", S2, 1000);
    let lone_pi = pi_session(&fake, "--work-b--", S3, 1000);
    let not_a_session = fake.data.join("homes/pi/agent/sessions/--work-a--/notes.jsonl");
    write(&not_a_session, 10);
    let codex_row = fake.thread(&mut ids, "codex");
    fake.store.touch_active(&codex_row.thread, now_ms()).unwrap();
    fake.store.note_run_session("codex", S4_CODEX, codex_row.thread.as_str(), 1).unwrap();
    let kept_codex = codex_session(&fake, "codex", S4_CODEX, 1000);
    let gone_codex = codex_session(&fake, "codex", S6, 1000);
    let gone_archived = fake.data.join(format!("homes/codex/archived_sessions/rollout-2026-11-01T10-00-00-{S6}.jsonl"));
    write(&gone_archived, 500);
    let security = codex_session(&fake, "codex-security", S7, 1000);
    // A link to a folder outside, in place of a day's folder.
    let outside = fake.data.join("outside");
    write(&outside.join(format!("rollout-2026-12-02T10-00-00-{S7}.jsonl")), 1000);
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, fake.data.join("homes/codex/sessions/2026/12/02")).unwrap();
    // Written lately: past the cap, still kept.
    let fresh = codex_session(&fake, "codex", S5_CODEX, 1000);

    let at = later(4 * DAY);
    crate::test_files::set_file_modified(&fresh, at - Duration::from_secs(60));
    let swept = sweep(&fake, &Config { harness_max_bytes: 1, ..config() }, at);
    assert!(kept_pi.exists() && kept_codex.exists(), "what threads would resume stays");
    assert!(!gone_pi.exists() && !lone_pi.exists() && !gone_codex.exists() && !gone_archived.exists());
    assert!(!fake.data.join("homes/pi/agent/sessions/--work-b--").exists(), "an emptied project's folder goes");
    assert!(not_a_session.exists() && fresh.exists());
    assert!(!security.exists(), "Codex Security's store is swept on its own");
    assert!(outside.join(format!("rollout-2026-12-02T10-00-00-{S7}.jsonl")).exists(), "a link is never followed");
    assert_eq!(swept.sessions, 4, "{swept:?}");
    for harness in ["pi", "codex", "codex-security"] {
        assert!(fake.calls().contains(&format!("flush {harness}")), "{harness}: {:?}", fake.calls());
    }

    // A removed thread's own session goes with it.
    let removed = fake.thread(&mut ids, "codex");
    fake.store.note_run_session("codex", S2, removed.thread.as_str(), 1).unwrap();
    let its = codex_session(&fake, "codex", S2, 10);
    let its_pi = pi_session(&fake, "--work-c--", S2, 10);
    fake.store.note_run_session("pi", S2, removed.thread.as_str(), 2).unwrap();
    let swept = remove_thread(&fake, &removed.thread, Some(&removed), true);
    assert!(!its.exists() && !its_pi.exists(), "{swept:?}");
}

const S4_CODEX: &str = "44444444-4444-4444-8444-444444444444";
const S5_CODEX: &str = "55555555-5555-4555-8555-555555555555";

/// Codex's scratch: shell snapshots go by a session's keep, never one of a
/// session a thread would resume; a mode's `tmp` entries (each process's
/// `arg0` folder one by one) go once quiet for a day, never one whose
/// lock a process holds, and a link in it as a link; its logs go as the
/// harnesses' logs do.
#[test]
fn codex_scratch_goes_once_quiet_and_never_a_held_lock_or_through_a_link() {
    let fake = Fake::new("codex-scratch");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "codex");
    fake.store.touch_active(&row.thread, now_ms()).unwrap();
    fake.store.note_run_session("codex", S1, row.thread.as_str(), 1).unwrap();
    let home = fake.data.join("homes/codex");
    let resumed = home.join(format!("shell_snapshots/{S1}.sh"));
    let old = home.join(format!("shell_snapshots/{S2}.sh"));
    write(&resumed, 100);
    write(&old, 100);
    let quiet = home.join(".modes/api/tmp/arg0/codex-arg0-quiet");
    write(&quiet.join(".lock"), 0);
    write(&quiet.join("apply_patch"), 50);
    let held = home.join(".modes/account/tmp/arg0/codex-arg0-held");
    write(&held.join(".lock"), 0);
    let other_tmp = home.join(".modes/api/tmp/scratch.txt");
    write(&other_tmp, 30);
    let outside = fake.data.join("outside/keep.txt");
    write(&outside, 10);
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.parent().unwrap(), home.join(".modes/api/tmp/linked")).unwrap();
    let log = home.join("log/codex-tui.log");
    write(&log, 70);
    let settings = home.join("config.toml");
    write(&settings, 5);
    let lock = std::fs::File::open(held.join(".lock")).unwrap();
    lock.try_lock().unwrap();
    // Within a day: all stay.
    let swept = sweep(&fake, &config(), later(2 * AN_HOUR));
    assert!(resumed.exists() && old.exists() && quiet.exists() && other_tmp.exists() && log.exists(), "{swept:?}");
    // Four days on: what is quiet goes.
    let swept = sweep(&fake, &config(), later(4 * DAY));
    assert!(resumed.exists(), "a resumed session's snapshot stays");
    assert!(!old.exists() && !quiet.exists() && !other_tmp.exists() && !log.exists(), "{swept:?}");
    assert!(held.join(".lock").exists(), "a lock a process holds keeps its folder");
    #[cfg(unix)]
    {
        assert!(home.join(".modes/api/tmp/linked").symlink_metadata().is_err(), "a link goes as a link");
    }
    assert!(outside.exists() && settings.exists());
    assert!(swept.logs >= 4, "{swept:?}");
    assert_eq!(swept.errors, 0, "{swept:?}");
}

/// An idle open thread's clean worktree goes, where to make it again from
/// noted first, and its next turn makes it again; one with work in it, or
/// whose thread is followed, busy, waiting for the hub, idle too briefly,
/// or whose worktree was written lately, stays; and none goes with the
/// keep off.
#[test]
fn an_idle_open_threads_clean_worktree_goes_and_its_next_turn_makes_it_again() {
    if !has_git() {
        return;
    }
    let mut fake = Fake::new("open-worktrees");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let root = pill_files::canonical(&repo).unwrap();
    let now = SystemTime::now();
    let open_tree = |fake: &Fake, ids: &mut IdGen, idle: Duration| {
        let thread: ThreadId = ids.id(1);
        let tree = fake.data.join("threads").join(thread.as_str()).join("tree");
        git(&repo, &["worktree", "add", "-q", "-b", &crate::drive::worktree_branch(&thread), tree.to_str().unwrap()]);
        let row = fake.thread_in(thread.clone(), &tree);
        fake.store.touch_active(&thread, ms_ago(idle)).unwrap();
        age_tree(&tree, now - idle);
        (row, tree)
    };
    let (idle, idle_tree) = open_tree(&fake, &mut ids, 8 * DAY);
    let (_, dirty_tree) = open_tree(&fake, &mut ids, 8 * DAY);
    std::fs::write(dirty_tree.join("page.ts"), "mine\n").unwrap();
    age_tree(&dirty_tree, now - 8 * DAY);
    let (followed, followed_tree) = open_tree(&fake, &mut ids, 8 * DAY);
    fake.followed.insert(followed.thread.clone());
    let (live, live_tree) = open_tree(&fake, &mut ids, 8 * DAY);
    fake.store.set_live(&live.thread, true).unwrap();
    let (busy, busy_tree) = open_tree(&fake, &mut ids, 8 * DAY);
    fake.busy.insert(busy.chat.clone());
    let (waiting, waiting_tree) = open_tree(&fake, &mut ids, 8 * DAY);
    spool(&fake, &waiting.thread, &[(1, false)]);
    let (_, lately_tree) = open_tree(&fake, &mut ids, 2 * DAY);
    let (_, written_tree) = open_tree(&fake, &mut ids, 8 * DAY);
    write(&written_tree.join("target/build.log"), 10);

    let off = Config { open_worktree_keep: Duration::ZERO, ..config() };
    assert_eq!(sweep(&fake, &off, now).worktrees, 0, "the keep off takes none");
    let swept = sweep(&fake, &config(), now);
    assert_eq!((swept.worktrees, swept.errors), (1, 0), "{swept:?}");
    assert!(idle_tree.symlink_metadata().is_err(), "the idle open thread's clean worktree went");
    for kept in [&dirty_tree, &followed_tree, &live_tree, &busy_tree, &waiting_tree, &lately_tree, &written_tree] {
        assert!(kept.join(".git").is_file(), "{} stays", kept.display());
    }
    assert_eq!(std::fs::read_to_string(dirty_tree.join("page.ts")).unwrap(), "mine\n");
    let noted = fake.store.worktree(&idle.thread).unwrap().expect("where to make it again from is noted");
    assert_eq!(noted.repo_root, root.to_string_lossy());
    assert_eq!(fake.store.archived_at(&idle.thread).unwrap(), None, "the thread stays open");

    // Its next turn makes it again, from what was noted.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(crate::drive::reopen_in(&fake.store, &fake.data, &idle)).unwrap();
    assert!(idle_tree.join(".git").is_file() && idle_tree.join("page.ts").is_file(), "made again");
    assert!(fake.store.last_active_at(&idle.thread).unwrap().is_some_and(|at| millis_age(SystemTime::now(), at) < AN_HOUR));
}

/// An idle open thread's own folder goes only when it holds nothing but
/// dot entries (and no repository), the thread and the folder idle for its
/// keep; a folder with any of the member's files never goes while the
/// thread is open, however idle; nor a followed or busy one's.
#[test]
fn an_idle_open_threads_folder_goes_only_with_nothing_but_what_the_node_makes_again() {
    let mut fake = Fake::new("open-dirs");
    let mut ids = IdGen::new();
    let now = SystemTime::now();
    let open = |fake: &Fake, ids: &mut IdGen, idle: Duration, files: &[&str]| {
        let row = fake.thread(ids, "claude-code");
        fake.store.touch_active(&row.thread, ms_ago(idle)).unwrap();
        for file in files {
            write(&Path::new(&row.folder).join(file), 10);
        }
        age_tree(Path::new(&row.folder), now - idle);
        row
    };
    let dots = open(&fake, &mut ids, 20 * DAY, &[STAGED, ".pill-skills/.claude/skills/a/SKILL.md", ".pill-hub-skills.json", ".pill-overlays/gemini-home/settings.json"]);
    // Dot entries the node never makes: the member's.
    let env_file = open(&fake, &mut ids, 60 * DAY, &[".env"]);
    let github = open(&fake, &mut ids, 60 * DAY, &[STAGED, ".github/workflows/ci.yml"]);
    let cache = open(&fake, &mut ids, 60 * DAY, &[".cache/x"]);
    let mine = open(&fake, &mut ids, 60 * DAY, &[STAGED, "notes.md"]);
    let deep = open(&fake, &mut ids, 60 * DAY, &[STAGED, "work/report.pdf"]);
    let repo = open(&fake, &mut ids, 60 * DAY, &[".clone/.git/HEAD"]);
    let lately = open(&fake, &mut ids, 10 * DAY, &[STAGED]);
    let followed = open(&fake, &mut ids, 20 * DAY, &[STAGED]);
    fake.followed.insert(followed.thread.clone());
    let busy = open(&fake, &mut ids, 20 * DAY, &[STAGED]);
    fake.busy.insert(busy.chat.clone());
    let draining = open(&fake, &mut ids, 20 * DAY, &[STAGED]);
    slot(&fake, &draining.thread, "drain-1", &uuid::Uuid::new_v4().to_string(), "draining");
    // Idle in the store, but written in lately.
    let written = open(&fake, &mut ids, 20 * DAY, &[STAGED]);
    write(&Path::new(&written.folder).join(".pill-skills/new"), 10);
    // A sign-in renewed just now, linked into a harness's home of an idle
    // thread's as Windows links it, and noted: no use of the thread's. What
    // its harness wrote there itself is.
    let shared = fake.data.join("homes/shared-sign-in");
    write(&shared, 10);
    let linked = open(&fake, &mut ids, 20 * DAY, &[".pill-overlays/xdg-config/muse/settings.json"]);
    let harness_wrote = open(&fake, &mut ids, 20 * DAY, &[".pill-overlays/xdg-config/muse/settings.json"]);
    for row in [&linked, &harness_wrote] {
        let muse = Path::new(&row.folder).join(".pill-overlays/xdg-config/muse");
        std::fs::hard_link(&shared, muse.join("auth.json")).unwrap();
        write(&muse.join(crate::settings::LINK_NOTES), 10);
    }
    write(&Path::new(&harness_wrote.folder).join(".pill-overlays/xdg-config/muse/state.json"), 10);

    let off = Config { open_empty_dir_keep: Duration::ZERO, ..config() };
    assert_eq!(sweep(&fake, &off, now).thread_dirs, 0);
    let swept = sweep(&fake, &config(), now);
    assert_eq!((swept.thread_dirs, swept.errors), (2, 0), "{swept:?}");
    assert!(!Path::new(&dots.folder).exists(), "nothing but dot entries: taken");
    assert!(!Path::new(&linked.folder).exists() && shared.is_file(), "a sign-in renewed in it is no use of it, and stays itself");
    for kept in [&mine, &deep, &repo, &lately, &followed, &busy, &draining, &written, &harness_wrote, &env_file, &github, &cache] {
        assert!(Path::new(&kept.folder).exists(), "{} stays", kept.folder);
    }
    assert!(Path::new(&env_file.folder).join(".env").exists() && Path::new(&github.folder).join(".github/workflows/ci.yml").exists());
    assert!(Path::new(&mine.folder).join("notes.md").exists() && Path::new(&deep.folder).join("work/report.pdf").exists());
    // However long it stays idle, a folder with the member's files stays.
    sweep(&fake, &config(), later(365 * DAY));
    assert!(Path::new(&mine.folder).join("notes.md").exists() && Path::new(&deep.folder).join("work/report.pdf").exists());
    assert!(Path::new(&followed.folder).exists() && Path::new(&busy.folder).exists());
    assert!(Path::new(&env_file.folder).join(".env").exists() && Path::new(&cache.folder).join(".cache/x").exists());
}

/// An open thread idle past its keep no longer keeps the sessions it would
/// resume: they go by the store's cap as any other. One followed, busy,
/// waiting for the hub, draining a slot, or idle for less, keeps them.
#[test]
fn an_idle_open_threads_sessions_go_unless_it_is_followed_busy_or_waiting() {
    let mut fake = Fake::new("open-sessions");
    let mut ids = IdGen::new();
    let open = |fake: &Fake, ids: &mut IdGen, idle: Duration, session: &str, project: &str| {
        let row = fake.thread(ids, "claude-code");
        fake.store.touch_active(&row.thread, ms_ago(idle)).unwrap();
        fake.store.note_run_session("claude-code", session, row.thread.as_str(), 1).unwrap();
        (row, claude_session(fake, project, session).0)
    };
    let (_, idle) = open(&fake, &mut ids, 40 * DAY, S1, "-a");
    let (followed, followed_s) = open(&fake, &mut ids, 40 * DAY, S2, "-b");
    fake.followed.insert(followed.thread.clone());
    let (busy, busy_s) = open(&fake, &mut ids, 40 * DAY, S3, "-c");
    fake.busy.insert(busy.chat.clone());
    let (waiting, waiting_s) = open(&fake, &mut ids, 40 * DAY, S4_CODEX, "-d");
    spool(&fake, &waiting.thread, &[(1, false)]);
    let (draining, draining_s) = open(&fake, &mut ids, 40 * DAY, S5_CODEX, "-e");
    slot(&fake, &draining.thread, "drain-1", &uuid::Uuid::new_v4().to_string(), "draining");
    let (_, recent_s) = open(&fake, &mut ids, 10 * DAY, S6, "-f");
    // The engine's own mark of what an idle one resumes goes too.
    let (marked, _) = open(&fake, &mut ids, 40 * DAY, S7, "-g");
    const S8: &str = "88888888-8888-4888-8888-888888888888";
    fake.resumes.insert(marked.chat.clone(), S8.into());
    let marked_s = claude_session(&fake, "-g", S8).0;

    let capped = Config { harness_max_bytes: 1, ..config() };
    let off = Config { open_session_keep: Duration::ZERO, ..capped.clone() };
    assert_eq!(sweep(&fake, &off, two_hours_on()).sessions, 0, "the keep off: all kept");
    let swept = sweep(&fake, &capped, two_hours_on());
    assert!(!idle.exists() && !marked_s.exists(), "{swept:?}");
    for kept in [&followed_s, &busy_s, &waiting_s, &draining_s, &recent_s] {
        assert!(kept.exists(), "{} stays", kept.display());
    }
    assert_eq!(swept.sessions, 3, "{swept:?}");
}

/// A dry run makes every check a sweep makes and takes nothing: no file,
/// folder or link moves, the engine is asked to take nothing and no usage
/// is read; and what it says would go is what the sweep then takes. The
/// node's folder is measured by kind, its parts adding up to the whole.
#[test]
fn a_dry_run_takes_nothing_and_says_what_the_sweep_takes() {
    let mut fake = Fake::new("dry-run");
    let mut ids = IdGen::new();
    let now = SystemTime::now();
    let at = |days: u64| now_ms() - (days * 24 * 3600 * 1000) as i64;
    // A journal of no thread here.
    journal(&fake, &uuid::Uuid::new_v4().to_string(), 3);
    // A session of no thread here, and one a thread resumes.
    let resumer = fake.thread(&mut ids, "claude-code");
    fake.store.touch_active(&resumer.thread, now_ms()).unwrap();
    fake.store.note_run_session("claude-code", S1, resumer.thread.as_str(), 1).unwrap();
    claude_session(&fake, "-a", S1);
    claude_session(&fake, "-a", S2);
    pi_session(&fake, "--p--", S3, 300);
    // An archived thread's folder with files, and an idle open one's of dots.
    let archived = fake.thread(&mut ids, "claude-code");
    write(&Path::new(&archived.folder).join("out.txt"), 100);
    fake.store.mark_archived(&archived.thread, at(9)).unwrap();
    let dots = fake.thread(&mut ids, "claude-code");
    fake.store.touch_active(&dots.thread, at(20)).unwrap();
    write(&Path::new(&dots.folder).join(STAGED), 7);
    // A pack left behind, and a harness's log.
    write(&fake.data.join(format!("sandbox-packs/{}/sandbox-job_A.tgz", resumer.thread)), 40);
    write(&fake.data.join("homes/antigravity/.gemini/antigravity-cli/log/acp-server-1-2.log"), 60);
    write(&fake.data.join("engine/adapters/antigravity-acp/1.0.0/agy"), 500);
    for entry in std::fs::read_dir(&fake.data).unwrap().flatten() {
        if entry.file_name() != "node.sqlite3" && !entry.file_name().to_string_lossy().starts_with("node.sqlite3") {
            age_tree(&entry.path(), now - 20 * DAY);
        }
    }
    fake.flush_ok = true;
    let before = every_file(&fake.data);
    let dry = sweep_with_mode(&fake, &weekly(), now, SweepMode::DryRun);
    let measured = measure_storage(&fake, &weekly(), now);
    let mut after = every_file(&fake.data);
    // The node's own file may grow its write-ahead log as it is read.
    after.retain(|path, _| !path.to_string_lossy().contains("node.sqlite3"));
    let mut before_files = before.clone();
    before_files.retain(|path, _| !path.to_string_lossy().contains("node.sqlite3"));
    assert_eq!(after, before_files, "a dry run moves nothing");
    assert!(fake.calls().is_empty(), "nothing asked of the engine, no usage read: {:?}", fake.calls());
    assert!(dry.journals >= 1 && dry.sessions == 2 && dry.thread_dirs == 2 && dry.packs == 1 && dry.logs == 1, "{dry:?}");

    // The parts add up, and what would go is said.
    let parts = measured.threads_bytes + measured.worktrees_bytes + measured.engine_bytes + measured.database_bytes + measured.other_bytes + measured.harnesses.iter().map(|h| h.bytes).sum::<u64>();
    assert_eq!(parts, measured.total_bytes, "{measured:?}");
    assert_eq!(measured.reclaimable_bytes, dry.bytes + dry.docs_bytes);
    assert!(measured.engine_bytes >= 500, "adapters are the engine's, never taken");
    assert!(measured.database_bytes > 0 && measured.thread_dirs == 2, "{measured:?}");
    let claude = measured.harnesses.iter().find(|h| h.harness == "claude-code").unwrap();
    assert_eq!((claude.sessions, claude.bytes, claude.cap_bytes), (2, 3000, weekly().harness_max_bytes));
    assert!(measured.harnesses.iter().any(|h| h.harness == "pi" && h.sessions == 1));
    #[cfg(unix)]
    assert!(measured.disk_total_bytes > 0 && measured.disk_free_bytes <= measured.disk_total_bytes);

    let applied = sweep(&fake, &weekly(), now);
    assert_eq!(
        (applied.journals, applied.sessions, applied.thread_dirs, applied.worktrees, applied.packs, applied.logs, applied.bytes),
        (dry.journals, dry.sessions, dry.thread_dirs, dry.worktrees, dry.packs, dry.logs, dry.bytes),
        "the dry run said what the sweep took: {dry:?} / {applied:?}"
    );
    assert!(fake.data.join("engine/adapters/antigravity-acp/1.0.0/agy").exists());
    let again = sweep_with_mode(&fake, &weekly(), now, SweepMode::DryRun);
    assert_eq!((again.sessions, again.thread_dirs, again.packs, again.logs), (0, 0, 0, 0), "{again:?}");
}

/// A dry run's worktree is counted once its files, its thread and git say
/// it can go, and it is left exactly as it is.
#[test]
fn a_dry_run_counts_a_worktree_and_leaves_it() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("dry-worktree");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let (thread, tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    let dry = sweep_with_mode(&fake, &config(), two_hours_on(), SweepMode::DryRun);
    assert_eq!(dry.worktrees, 1, "{dry:?}");
    assert!(tree.join(".git").is_file());
    assert_eq!(fake.store.worktree(&thread).unwrap(), None, "nothing noted in a dry run");
    assert_eq!(sweep(&fake, &config(), two_hours_on()).worktrees, 1);
}

/// `pill-node gc`: a stopped node's folder is held and swept here, its
/// journals, sessions and docs left to it (a dry run first, taking
/// nothing); a running node is asked through its socket, and one that
/// cannot be asked is looked at read-only for a dry run and refused a
/// sweep.
#[cfg(unix)]
#[test]
fn pill_node_gc_sweeps_a_stopped_nodes_folder_and_asks_a_running_one() {
    let fake = Fake::new("gc-cli");
    let mut ids = IdGen::new();
    let at = |days: u64| now_ms() - (days * 24 * 3600 * 1000) as i64;
    let archived = |fake: &Fake, ids: &mut IdGen| {
        // Nothing but what the node makes again: goes by default.
        let row = fake.thread(ids, "claude-code");
        write(&Path::new(&row.folder).join(STAGED), 100);
        fake.store.mark_archived(&row.thread, at(9)).unwrap();
        age_tree(Path::new(&row.folder), SystemTime::now() - 9 * DAY);
        row
    };
    let first = archived(&fake, &mut ids);
    // A followed one's stays, offline too.
    let live = archived(&fake, &mut ids);
    fake.store.set_live(&live.thread, true).unwrap();
    // A session no thread resumes stays: offline, no session goes.
    let (session, _) = claude_session(&fake, "-a", S2);
    age_tree(&fake.data.join("homes"), SystemTime::now() - 9 * DAY);

    // Stopped: a dry run takes nothing, then the sweep.
    let dry = gc_at(&fake.data, true).unwrap();
    assert!(dry.dry_run && dry.note.is_some());
    // What the session is to a thread is the engine's to say: not said,
    // never as nothing.
    let claude = dry.breakdown.harnesses.iter().find(|held| held.harness == "claude-code").unwrap();
    assert_eq!((claude.bytes, claude.pinned_bytes, claude.reclaimable_bytes), (1500, None, None));
    assert_eq!(dry.swept.thread_dirs, 1, "{dry:?}");
    assert!(Path::new(&first.folder).exists());
    assert!(gc_summary(&dry).contains("would free"));
    let done = gc_at(&fake.data, false).unwrap();
    assert_eq!((done.swept.thread_dirs, done.swept.sessions), (1, 0), "{done:?}");
    assert!(!Path::new(&first.folder).exists() && Path::new(&live.folder).exists() && session.exists());
    // Let go of once the sweep is done. Looked at for a moment: a child
    // process another test forks at that instant holds a copy of the lock's
    // descriptor until it runs its program.
    let let_go = (0..50).any(|_| crate::process::hold_folder(&fake.data).is_ok() || {
        std::thread::sleep(Duration::from_millis(50));
        false
    });
    assert!(let_go, "the folder is let go of");

    // Running (the folder held), with no socket.
    let second = archived(&fake, &mut ids);
    let held = crate::process::hold_folder(&fake.data).unwrap();
    let looked = gc_at(&fake.data, true).unwrap();
    assert!(looked.note.as_deref().is_some_and(|note| note.contains("could not be asked")), "{looked:?}");
    assert_eq!(looked.swept.thread_dirs, 1);
    let refused = gc_at(&fake.data, false).unwrap_err().to_string();
    assert!(refused.contains("stop pill-node"), "{refused}");
    assert!(Path::new(&second.folder).exists());

    // Running, answering on its socket.
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let socket = fake.data.join(GC_SOCKET);
    let served = Arc::new(OfflineHost::new(&fake.data, Store::open(&fake.data.join("node.sqlite3")).unwrap()).unwrap());
    runtime.block_on(async {
        let listener = bind_gc_socket(&socket).unwrap();
        tokio::spawn(serve_gc(listener, served, Arc::new(Config::default)));
    });
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(socket.symlink_metadata().unwrap().permissions().mode() & 0o777, 0o600, "the socket is its user's alone");
    }
    let asked = gc_at(&fake.data, true).unwrap();
    assert!(asked.note.is_none() && asked.dry_run, "{asked:?}");
    assert_eq!(asked.swept.thread_dirs, 1);
    assert!(Path::new(&second.folder).exists());
    let swept = gc_at(&fake.data, false).unwrap();
    assert_eq!(swept.swept.thread_dirs, 1, "{swept:?}");
    assert!(!Path::new(&second.folder).exists());
    let json = serde_json::to_value(&swept).unwrap();
    assert!(json["breakdown"]["total_bytes"].as_u64().is_some() && json["swept"]["thread_dirs"] == 1);
    // A line that is not a request is answered with why.
    {
        use std::io::{Read, Write};
        let mut stream = std::os::unix::net::UnixStream::connect(&socket).unwrap();
        stream.write_all(b"{\"remove\": \"everything\"}\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        assert!(answer.contains("\"error\""), "{answer}");
    }
    drop(runtime);
    drop(held);
}

// --- Step 4: what the node makes again, ignored files, a turn mid-sweep ------

/// A thread's own Antigravity brains keep its folder, open or archived,
/// however long it is idle: the brains go only by themselves, as their
/// session may (usage read first, never one a thread would resume); the
/// folder after, once nothing but what the node makes again is left.
#[test]
fn a_threads_own_brains_keep_its_folder_until_they_go_by_themselves() {
    let fake = Fake::new("brains-keep-folder");
    let mut ids = IdGen::new();
    let now = SystemTime::now();
    let brain_thread = |fake: &Fake, ids: &mut IdGen| {
        let row = fake.thread(ids, "antigravity");
        fake.store.touch_active(&row.thread, ms_ago(20 * DAY)).unwrap();
        fake.store.note_run_session("antigravity", S1, row.thread.as_str(), 1).unwrap();
        let own = PathBuf::from(&row.folder);
        let brain = own.join(crate::harness_tools::overlay_brains()).join(S1).join("artifacts/plan.md");
        write(&brain, 10);
        write(&own.join(".pill-skills/.gemini/skills/a/SKILL.md"), 10);
        write(&own.join(".pill-hub-skills.json"), 10);
        age_tree(&own, now - 20 * DAY);
        (row, brain)
    };
    // Open, idle 20 days: its session is still resumed (30 days).
    let (open, open_brain) = brain_thread(&fake, &mut ids);
    // Archived 2 days ago: past the 24-hour keep of a folder of what the
    // node makes again, within the 14 days its sessions are kept.
    let (archived, archived_brain) = brain_thread(&fake, &mut ids);
    fake.store.mark_archived(&archived.thread, ms_ago(2 * DAY)).unwrap();
    let swept = sweep(&fake, &config(), now);
    assert_eq!((swept.thread_dirs, swept.sessions, swept.errors), (0, 0, 0), "{swept:?}");
    assert!(open_brain.exists() && archived_brain.exists(), "a session's brain is never taken with its folder");
    assert!(fake.calls().is_empty(), "nothing read, nothing taken: {:?}", fake.calls());
    assert!(!recreatable_only(Path::new(&open.folder)) && has_overlay_brains(Path::new(&open.folder)));

    // Its session no longer resumed and old enough: the brain goes by
    // itself (usage read first), then the folder.
    let brains = Path::new(&open.folder).join(crate::harness_tools::overlay_brains());
    let swept = sweep(&fake, &Config { open_session_keep: OPEN_KEEP_FLOOR, archived_session_keep: DAY, ..config() }, now);
    assert!(fake.calls().contains(&"flush antigravity".to_owned()), "{swept:?}");
    assert!(!open_brain.exists(), "{swept:?}");
    assert!(brains.is_dir(), "the brains' folder itself stays: {swept:?}");
    assert!(recreatable_only(Path::new(&open.folder)), "nothing but what the node makes again is left");
    assert!(Path::new(&open.folder).exists(), "written just now (its brain taken): it waits its keep");
    age_tree(Path::new(&open.folder), now - 20 * DAY);
    let swept = sweep(&fake, &config(), now);
    assert!(!Path::new(&open.folder).exists(), "then the folder goes: {swept:?}");
}

/// An idle open thread's worktree whose ignored files are a build's goes;
/// one holding an ignored file of the member's (`.env`) stays, as an
/// archived thread's does.
#[test]
fn an_open_worktree_keeps_ignored_files_no_build_makes_again() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("open-ignored");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    std::fs::create_dir_all(repo.join(".git/info")).unwrap();
    std::fs::write(repo.join(".git/info/exclude"), ".env\nnode_modules/\n").unwrap();
    let now = SystemTime::now();
    let open_tree = |fake: &Fake, ids: &mut IdGen, files: &[&str]| {
        let thread: ThreadId = ids.id(1);
        let tree = fake.data.join("threads").join(thread.as_str()).join("tree");
        git(&repo, &["worktree", "add", "-q", "-b", &crate::drive::worktree_branch(&thread), tree.to_str().unwrap()]);
        fake.thread_in(thread.clone(), &tree);
        fake.store.touch_active(&thread, ms_ago(8 * DAY)).unwrap();
        for file in files {
            write(&tree.join(file), 10);
        }
        age_tree(&tree, now - 8 * DAY);
        tree
    };
    let built = open_tree(&fake, &mut ids, &["target/debug/app", "web/node_modules/x/index.js"]);
    let secret = open_tree(&fake, &mut ids, &["target/debug/app", ".env"]);
    let (_, archived) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * DAY));
    write(&archived.join(".env"), 10);
    age_tree(&archived, now - 5 * DAY);
    let swept = sweep(&fake, &config(), now);
    assert_eq!((swept.worktrees, swept.errors), (1, 0), "{swept:?}");
    assert!(built.symlink_metadata().is_err(), "a build's files go with it");
    assert!(secret.join(".env").exists() && secret.join(".git").is_file(), "the member's .env keeps it");
    assert!(archived.join(".env").exists() && archived.join(".git").is_file(), "an archived thread's too");
}

/// A turn that starts on an idle open thread while the sweep runs keeps
/// the session it resumes: looked at again under the gate before it goes.
#[test]
fn a_turn_started_mid_sweep_keeps_the_session_it_resumes() {
    let mut fake = Fake::new("open-session-race");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    fake.store.touch_active(&row.thread, ms_ago(40 * DAY)).unwrap();
    fake.store.note_run_session("claude-code", S1, row.thread.as_str(), 1).unwrap();
    let (session, _) = claude_session(&fake, "-a", S1);
    // As usage is read, a turn starts on it (its `touch_active`).
    let db = fake.data.join("node.sqlite3");
    let thread = row.thread.clone();
    fake.on_flush = Some(Box::new(move |_| {
        let db = rusqlite::Connection::open(&db).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        db.execute("UPDATE threads SET last_active_at = ?2 WHERE thread = ?1", rusqlite::params![thread.as_str(), now_ms()]).unwrap();
    }));
    let capped = Config { harness_max_bytes: 1, ..config() };
    let swept = sweep(&fake, &capped, two_hours_on());
    assert!(session.exists(), "{swept:?}");
    assert_eq!(swept.sessions, 0, "{swept:?}");
    assert_eq!(swept.over_cap[0].resumable_sessions, 1, "said as one a thread would resume: {swept:?}");
    // With no turn, the same sweep takes it.
    fake.on_flush = None;
    let db = rusqlite::Connection::open(fake.data.join("node.sqlite3")).unwrap();
    db.execute("UPDATE threads SET last_active_at = ?2 WHERE thread = ?1", rusqlite::params![row.thread.as_str(), ms_ago(40 * DAY)]).unwrap();
    let swept = sweep(&fake, &capped, two_hours_on());
    assert!(!session.exists(), "{swept:?}");
}

/// A dry run never writes the node's file: one it cannot open read-only
/// (not in write-ahead mode) is refused, the file left byte for byte.
#[cfg(unix)]
#[test]
fn a_dry_run_refuses_a_file_it_cannot_open_read_only_and_writes_nothing() {
    let data = std::env::temp_dir().join(format!("pill-retention-dry-file-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&data).unwrap();
    let file = data.join("node.sqlite3");
    {
        let db = rusqlite::Connection::open(&file).unwrap();
        db.pragma_update(None, "journal_mode", "DELETE").unwrap();
        db.execute_batch("CREATE TABLE threads (thread TEXT PRIMARY KEY)").unwrap();
    }
    let before = (std::fs::read(&file).unwrap(), std::fs::metadata(&file).unwrap().modified().unwrap());
    let refused = gc_at(&data, true).unwrap_err().to_string();
    assert!(refused.contains("read-only") && refused.contains("never writes"), "{refused}");
    assert_eq!((std::fs::read(&file).unwrap(), std::fs::metadata(&file).unwrap().modified().unwrap()), before, "the file is as it was");
    assert!(!data.join("node.sqlite3-wal").exists() && !data.join("node.lock").exists(), "nothing made beside it");
    let _ = std::fs::remove_dir_all(&data);
}

/// A stopped node is swept by the settings it last ran with, kept in its
/// file; where none were kept, the open-thread cleanup is off. What it
/// went by is said.
#[cfg(unix)]
#[test]
fn a_stopped_node_is_swept_by_the_settings_it_last_ran_with() {
    let fake = Fake::new("gc-saved-settings");
    let mut ids = IdGen::new();
    let now = SystemTime::now();
    let archived = fake.thread(&mut ids, "claude-code");
    write(&Path::new(&archived.folder).join("out.txt"), 10);
    fake.store.mark_archived(&archived.thread, ms_ago(9 * DAY)).unwrap();
    let idle_open = fake.thread(&mut ids, "claude-code");
    fake.store.touch_active(&idle_open.thread, ms_ago(60 * DAY)).unwrap();
    write(&Path::new(&idle_open.folder).join(STAGED), 10);
    for dir in [&archived.folder, &idle_open.folder] {
        age_tree(Path::new(dir), now - 60 * DAY);
    }
    // Nothing kept: defaults, the open-thread cleanup off.
    let none = gc_at(&fake.data, true).unwrap();
    assert!(none.policy.source.contains("open-thread cleanup off"), "{none:?}");
    assert_eq!((none.policy.open_worktree_keep_hours, none.policy.open_empty_dir_keep_hours, none.policy.open_session_keep_hours), (0, 0, 0));
    assert_eq!((none.swept.thread_dirs, none.policy.thread_dir_keep_hours), (0, 0), "the archived one's files are kept: {none:?}");
    // Kept by the node: a month's keep of archived folders, open ones' on.
    let saved = Config { thread_dir_keep: 30 * DAY, enabled: false, ..config() };
    fake.store.set_meta(RETENTION_CONFIG_KEY, &serde_json::to_string(&saved).unwrap()).unwrap();
    let done = gc_at(&fake.data, false).unwrap();
    assert!(done.policy.source.contains("last settings") && !done.policy.automatic && done.policy.thread_dir_keep_hours == 30 * 24, "{done:?}");
    assert_eq!(done.swept.thread_dirs, 1, "the idle open one's folder alone: {done:?}");
    assert!(Path::new(&archived.folder).join("out.txt").exists() && !Path::new(&idle_open.folder).exists());
    let said = gc_summary(&done);
    assert!(said.contains("policy") && said.contains("automatic off") && said.contains("folders 720h"), "{said}");
    // The settings read back as written; a field a later binary adds reads
    // as its default, and a variable set here goes over them.
    assert_eq!(serde_json::from_str::<Config>(&serde_json::to_string(&saved).unwrap()).unwrap(), saved);
    assert_eq!(serde_json::from_str::<Config>("{}").unwrap(), Config::default());
    let over = Config::over(saved.clone(), env(&[(OPEN_WORKTREE_KEEP_VAR, "0"), (DISABLED_VAR, "0")]));
    assert_eq!((over.open_worktree_keep, over.enabled, over.thread_dir_keep), (Duration::ZERO, true, 30 * DAY));
}

/// While the socket's sweep runs, another asked for is answered at once.
#[cfg(unix)]
#[test]
fn a_second_request_while_a_sweep_runs_is_answered_at_once() {
    let fake = Fake::new("gc-busy");
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let socket = fake.data.join(GC_SOCKET);
    let served = Arc::new(OfflineHost::new(&fake.data, Store::open(&fake.data.join("node.sqlite3")).unwrap()).unwrap());
    runtime.block_on(async {
        let listener = bind_gc_socket(&socket).unwrap();
        tokio::spawn(serve_gc(listener, served, Arc::new(Config::default)));
    });
    // The sweep held up: the single flight is taken here.
    let flight = single_flight();
    let first = {
        let socket = socket.clone();
        std::thread::spawn(move || ask_running_node(&socket, true))
    };
    std::thread::sleep(Duration::from_millis(500));
    let second = ask_running_node(&socket, true).unwrap_err().to_string();
    assert!(second.contains("already running"), "{second}");
    drop(flight);
    assert!(first.join().unwrap().is_ok());
    drop(runtime);
}

/// Whoever has read a sweep's answer may ask for another at once: the last
/// one is never said to be running still.
#[cfg(unix)]
#[test]
fn a_request_right_after_an_answer_is_never_told_a_sweep_still_runs() {
    let fake = Fake::new("gc-back-to-back");
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let socket = fake.data.join(GC_SOCKET);
    let served = Arc::new(OfflineHost::new(&fake.data, Store::open(&fake.data.join("node.sqlite3")).unwrap()).unwrap());
    runtime.block_on(async {
        let listener = bind_gc_socket(&socket).unwrap();
        tokio::spawn(serve_gc(listener, served, Arc::new(Config::default)));
    });
    for round in 0..50 {
        let dry_run = round % 2 == 0;
        let answered = ask_running_node(&socket, dry_run);
        assert!(answered.as_ref().is_ok_and(|report| report.dry_run == dry_run), "round {round}: {answered:?}");
    }
    drop(runtime);
}

/// The socket takes another sweep once one is done, before its answer is
/// written: here nothing can be, until the asker reads.
#[cfg(unix)]
#[test]
fn a_sweep_whose_answer_is_not_yet_written_holds_up_no_other() {
    use std::io::{ErrorKind, Read, Write};
    let fake = Fake::new("gc-unread-answer");
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let host = Arc::new(OfflineHost::new(&fake.data, Store::open(&fake.data.join("node.sqlite3")).unwrap()).unwrap());
    let (mut asker, mut answerer) = std::os::unix::net::UnixStream::pair().unwrap();
    asker.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    answerer.set_nonblocking(true).unwrap();
    // Not a byte more fits on the node's side: blank lines, to be trimmed.
    for chunk in [&[b'\n'; 4096][..], b"\n"] {
        let full = loop {
            match answerer.write(chunk) {
                Ok(sent) => assert!(sent > 0),
                Err(err) => break err,
            }
        };
        assert_eq!(full.kind(), ErrorKind::WouldBlock, "{full}");
    }
    asker.write_all(b"{\"dry_run\":true}\n").unwrap();
    let busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let becomes = |want: bool| {
        let until = std::time::Instant::now() + Duration::from_secs(60);
        while busy.load(Ordering::Acquire) != want && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        busy.load(Ordering::Acquire) == want
    };
    // The sweep held up until it is seen to be under way.
    let flight = single_flight();
    let answering = {
        let _on = runtime.enter();
        let stream = tokio::net::UnixStream::from_std(answerer).unwrap();
        tokio::spawn(answer_gc(stream, host, Config::default(), busy.clone()))
    };
    assert!(becomes(true), "the sweep never began");
    drop(flight);
    assert!(becomes(false), "still busy with an answer nobody has read");
    assert!(!answering.is_finished(), "the answer was written before it could be");
    let mut answer = String::new();
    asker.read_to_string(&mut answer).unwrap();
    let report: GcReport = serde_json::from_str(answer.trim()).unwrap();
    assert!(report.dry_run, "{report:?}");
    runtime.block_on(answering).unwrap().unwrap();
}

/// GC-1 R1: an idle open thread's session is set aside (renamed into the
/// node's trash) while the gate is held, and removed after it is let go:
/// nothing is left in the trash. One an earlier sweep left there goes once
/// settled, a fresh one stays for its removal under way.
#[test]
fn a_released_session_is_set_aside_under_the_gate_and_removed_after() {
    let fake = Fake::new("released-trash");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    fake.store.touch_active(&row.thread, ms_ago(40 * DAY)).unwrap();
    fake.store.note_run_session("claude-code", S1, row.thread.as_str(), 1).unwrap();
    let (file, dir) = claude_session(&fake, "-a", S1);
    let swept = sweep(&fake, &Config { harness_max_bytes: 1, ..config() }, two_hours_on());
    assert!(!file.exists() && !dir.exists(), "{swept:?}");
    assert_eq!(swept.sessions, 1, "{swept:?}");
    let trash = fake.data.join(SESSION_TRASH_DIR);
    assert_eq!(std::fs::read_dir(&trash).map(|entries| entries.count()).unwrap_or(0), 0, "nothing left set aside");

    let old = trash.join(format!("{}-0-left.jsonl", now_ms() - 2 * TRASH_SETTLE_MS));
    let fresh = trash.join(format!("{}-1-new.jsonl", now_ms()));
    write(&old, 10);
    write(&fresh, 10);
    assert!(sweep_with_mode(&fake, &config(), SystemTime::now(), SweepMode::DryRun).bytes >= 10);
    assert!(old.exists(), "a dry run takes nothing");
    sweep(&fake, &config(), SystemTime::now());
    assert!(!old.exists() && fresh.exists());
}

/// GC-2: the member's settings map one to one onto the overrides, `0` turns
/// an archived thread's keeps off (said as `0` again), and what is kept
/// for `pill-node gc` reads back the same.
#[test]
fn the_members_settings_map_one_to_one_and_zero_turns_an_archived_keep_off() {
    let set = pill_proto::storage::NodeRetentionSettings {
        enabled: Some(false),
        harness_max_mb: Some(512),
        open_worktree_keep_hours: Some(0),
        open_empty_dir_keep_hours: Some(48),
        open_session_keep_hours: Some(72),
        archived_session_keep_hours: Some(0),
        thread_dir_keep_hours: Some(0),
    };
    let over = overrides_of(&set);
    assert_eq!(
        over,
        Overrides {
            enabled: Some(false),
            harness_max_mb: Some(512),
            open_worktree_keep_hours: Some(0),
            open_empty_dir_keep_hours: Some(48),
            open_session_keep_hours: Some(72),
            archived_session_keep_hours: Some(0),
            thread_dir_keep_hours: Some(0),
        }
    );
    let config = Config::default().with_overrides(&over);
    assert!(!config.enabled);
    assert_eq!((config.archived_session_keep, config.thread_dir_keep), (NEVER, NEVER));
    assert_eq!((config.open_worktree_keep, config.open_empty_dir_keep, config.open_session_keep), (Duration::ZERO, 2 * DAY, 3 * DAY));
    let policy = GcPolicy::of(&config, "the running node's");
    assert_eq!((policy.archived_session_keep_hours, policy.thread_dir_keep_hours, policy.open_worktree_keep_hours, policy.harness_max_mb, policy.automatic), (0, 0, 0, 512, false));
    let text = serde_json::to_string(&config).unwrap();
    assert_eq!(serde_json::from_str::<Config>(&text).unwrap(), config);
    assert_eq!(Config::default().with_overrides(&overrides_of(&Default::default())), Config::default());
}

/// What the hub is told each setting comes to where the member sets none:
/// the environment's, floored, or the built-in one, every one said; `0`
/// only where a keep is off or there is no cap, never for one under an
/// hour or a MiB.
#[test]
fn the_defaults_said_are_the_environments_and_a_short_keep_is_never_said_as_off() {
    use pill_proto::storage::NodeRetentionSettings;
    let built_in = NodeRetentionSettings {
        enabled: Some(true),
        harness_max_mb: Some(4096),
        open_worktree_keep_hours: Some(168),
        open_empty_dir_keep_hours: Some(336),
        open_session_keep_hours: Some(720),
        archived_session_keep_hours: Some(336),
        // Kept for good.
        thread_dir_keep_hours: Some(0),
    };
    assert_eq!(defaults_of(&Config::from_lookup(|_| None)), built_in);
    // The environment's, an open thread's keep up to its floor of a day.
    let set = Config::from_lookup(env(&[(DISABLED_VAR, "1"), (HARNESS_MAX_VAR, "0"), (OPEN_WORKTREE_KEEP_VAR, "2"), (OPEN_SESSION_KEEP_VAR, "0"), (THREAD_DIR_KEEP_VAR, "12")]));
    let said = NodeRetentionSettings { enabled: Some(false), harness_max_mb: Some(0), open_worktree_keep_hours: Some(24), open_session_keep_hours: Some(0), thread_dir_keep_hours: Some(12), ..built_in };
    assert_eq!(defaults_of(&set), said);
    // The member's own are over it in what the node sweeps by, and not in it.
    let live = set.clone().with_overrides(&Overrides { enabled: Some(true), harness_max_mb: Some(512), thread_dir_keep_hours: Some(48), ..Overrides::default() });
    assert_ne!(defaults_of(&live), said);
    assert_eq!(defaults_of(&set), said);

    // An archived keep of `0` comes to the grace: half an hour, said as one
    // hour; an hour and a half, as two.
    let short = Config::from_lookup(env(&[(THREAD_DIR_KEEP_VAR, "0"), (ACTIVE_GRACE_VAR, "1800")]));
    assert_eq!(short.thread_dir_keep, Duration::from_secs(1800));
    assert_eq!(defaults_of(&short).thread_dir_keep_hours, Some(1));
    assert_eq!(GcPolicy::of(&short, "").thread_dir_keep_hours, 1, "`pill-node gc` says the same");
    let odd = Config::from_lookup(env(&[(ARCHIVED_SESSION_KEEP_VAR, "0"), (ACTIVE_GRACE_VAR, "5400")]));
    assert_eq!(defaults_of(&odd).archived_session_keep_hours, Some(2));
    // Off is `0`: a keep for good, and one past any clock.
    assert_eq!(defaults_of(&Config { thread_dir_keep: NEVER, ..config() }).thread_dir_keep_hours, Some(0));
    assert_eq!(defaults_of(&Config::from_lookup(env(&[(THREAD_DIR_KEEP_VAR, "18446744073709551615")]))).thread_dir_keep_hours, Some(0));
    // Under a second is still a keep.
    assert_eq!(defaults_of(&Config { thread_dir_keep: Duration::from_millis(1), ..config() }).thread_dir_keep_hours, Some(1));
    assert_eq!(defaults_of(&Config { open_session_keep: Duration::ZERO, ..config() }).open_session_keep_hours, Some(0));
    // A cap under a MiB is still a cap.
    assert_eq!(defaults_of(&Config { harness_max_bytes: 1, ..config() }).harness_max_mb, Some(1));
}

/// Of each harness's store, what is pinned (sessions a thread would
/// resume, and placed ones) and what a sweep now would take are said past
/// its cap or under it; what was written lately, or is within its keep and
/// the cap, is neither.
#[test]
fn what_holds_a_store_and_what_would_go_are_said_past_its_cap_or_under_it() {
    const S4: &str = "44444444-4444-4444-8444-444444444444";
    const S5: &str = "55555555-5555-4555-8555-555555555555";
    let mut fake = Fake::new("store-shares");
    let mut ids = IdGen::new();
    let now = SystemTime::now();
    let row = fake.thread(&mut ids, "claude-code");
    fake.store.touch_active(&row.thread, now_ms()).unwrap();
    fake.store.note_run_session("claude-code", S1, row.thread.as_str(), 1).unwrap();
    let (_, placed) = claude_session(&fake, "-a", S2);
    fake.placed.insert(placed.join("subagents"));
    for (session, days) in [(S1, 9), (S3, 9), (S4, 2)] {
        let (file, dir) = claude_session(&fake, "-a", session);
        age_tree(&file, now - DAY * days);
        age_tree(&dir, now - DAY * days);
    }
    claude_session(&fake, "-a", S5);
    let claude = |config: &Config| measure_storage(&fake, config, now).harnesses.into_iter().find(|held| held.harness == "claude-code").unwrap();
    // Under its cap: the one past its age would go; the one of two days,
    // and the one written just now, are neither.
    let held = claude(&config());
    assert_eq!((held.bytes, held.over_cap_bytes, held.pinned_bytes, held.reclaimable_bytes), (7500, 0, Some(3000), Some(1500)));
    // Past it: the one of two days would go too.
    let held = claude(&Config { harness_max_bytes: 1, ..config() });
    assert_eq!((held.bytes, held.over_cap_bytes, held.pinned_bytes, held.reclaimable_bytes), (7500, 7499, Some(3000), Some(3000)));
    // Once they went, what is left past the cap is held there, and nothing
    // would go: said as nothing, not left unsaid.
    let capped = Config { harness_max_bytes: 1, ..config() };
    let swept = sweep(&fake, &capped, now);
    assert_eq!((swept.sessions, swept.shares.len()), (2, 0), "a sweep that takes says no share: {swept:?}");
    let held = claude(&capped);
    assert_eq!((held.bytes, held.over_cap_bytes, held.pinned_bytes, held.reclaimable_bytes), (4500, 4499, Some(3000), Some(0)));
}

/// Where the sessions threads here would resume cannot be read, neither is
/// said: nothing pinned would read as all of it free to go.
#[test]
fn what_holds_a_store_is_left_unsaid_where_the_sessions_cannot_be_read() {
    let fake = Fake::new("store-shares-unread");
    claude_session(&fake, "-a", S1);
    let of = || measure_storage(&fake, &config(), later(9 * DAY)).harnesses.into_iter().map(|held| (held.bytes, held.pinned_bytes, held.reclaimable_bytes)).collect::<Vec<_>>();
    assert_eq!(of(), [(1500, Some(0), Some(1500))]);
    rusqlite::Connection::open(fake.data.join("node.sqlite3")).unwrap().execute("ALTER TABLE run_sessions RENAME TO run_sessions_away", []).unwrap();
    assert_eq!(of(), [(1500, None, None)]);

    // A `pill-node gc` answered by a node from before they were said.
    let older: HarnessStorage = serde_json::from_value(serde_json::json!({ "harness": "pi", "bytes": 3, "sessions": 1, "cap_bytes": 4, "over_cap_bytes": 0 })).unwrap();
    assert_eq!((older.pinned_bytes, older.reclaimable_bytes), (None, None));
}

/// A session let go of for its thread's idleness, whose thread had a turn
/// since, is pinned again: not among what would go.
#[test]
fn a_session_held_back_as_the_dry_run_looks_again_is_pinned() {
    let fake = Fake::new("store-shares-held-back");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    claude_session(&fake, "-a", S1);
    let store = STORES.iter().find(|store| store.harness == "claude-code").unwrap();
    let released = Released::from([(S1.to_owned(), vec![row.thread.clone()])]);
    let share = |last_turn: i64| {
        fake.store.touch_active(&row.thread, last_turn).unwrap();
        let mut swept = Swept::default();
        sweep_store(&fake, &config(), later(9 * DAY), SweepMode::DryRun, store, &HashSet::new(), &released, &mut swept);
        swept.shares
    };
    let share_of = |pinned_bytes, reclaimable_bytes| [StoreShare { harness: "claude-code", pinned_bytes, reclaimable_bytes }];
    assert_eq!(share(ms_ago(60 * DAY)), share_of(0, 1500));
    assert_eq!(share(now_ms()), share_of(1500, 0));
}

/// An archived thread's folder whose keep its member turned off stays
/// however long ago it was archived.
#[test]
fn an_archived_folder_whose_keep_is_off_stays() {
    let fake = Fake::new("archived-never");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "claude-code");
    let folder = fake.data.join("threads").join(row.thread.as_str());
    write(&folder.join("notes.md"), 10);
    fake.store.mark_archived(&row.thread, ms_ago(400 * DAY)).unwrap();
    let off = Config::default().with_overrides(&Overrides { thread_dir_keep_hours: Some(0), ..Overrides::default() });
    sweep(&fake, &off, later(400 * DAY));
    assert!(folder.join("notes.md").exists());
}

/// What the hub is told: the breakdown as measured, the last sweep (its
/// bytes and the engine's docs'), and its errors as the last error.
#[test]
fn what_the_hub_is_told_is_the_breakdown_with_the_last_sweep() {
    let breakdown = StorageBreakdown {
        measured_at: 5,
        total_bytes: 100,
        reclaimable_bytes: 7,
        disk_free_bytes: 9,
        disk_total_bytes: 90,
        threads_bytes: 11,
        thread_dirs: 2,
        worktrees_bytes: 12,
        worktrees: 1,
        engine_bytes: 13,
        database_bytes: 14,
        other_bytes: 15,
        harnesses: vec![HarnessStorage { harness: "pi".into(), bytes: 3, sessions: 2, cap_bytes: 4, over_cap_bytes: 0, pinned_bytes: Some(2), reclaimable_bytes: Some(1) }],
    };
    let sweep = summary_of(&Swept { sessions: 2, worktrees: 1, bytes: 10, docs_bytes: 5, errors: 1, ..Swept::default() }, false);
    assert_eq!((sweep.bytes_freed, sweep.sessions, sweep.worktrees, sweep.errors, sweep.dry_run), (15, 2, 1, 1, false));
    let report = report_of(&breakdown, true, Some(sweep.clone()), Some("x".into()));
    assert_eq!((report.measured_at, report.total_bytes, report.reclaimable_bytes, report.disk_free_bytes, report.disk_total_bytes), (5, 100, 7, 9, 90));
    assert_eq!((report.threads_bytes, report.thread_dirs, report.worktrees_bytes, report.worktrees, report.engine_bytes, report.database_bytes, report.other_bytes), (11, 2, 12, 1, 13, 14, 15));
    assert!(report.automatic_enabled);
    assert_eq!(report.harnesses, vec![pill_proto::storage::HarnessStorageUsage { harness: "pi".into(), bytes: 3, sessions: 2, cap_bytes: 4, over_cap_bytes: 0, pinned_bytes: Some(2), reclaimable_bytes: Some(1) }]);
    assert_eq!((report.last_sweep, report.last_error.as_deref()), (Some(sweep.clone()), Some("x")));
    assert_eq!(report.defaults, defaults_of(&Config::from_env()));

    let live = Live::default();
    live.note_sweep(sweep);
    assert!(live.last.lock().unwrap().1.as_deref().is_some_and(|why| why.contains("tried again")));
    live.note_sweep(summary_of(&Swept::default(), false));
    assert!(live.last.lock().unwrap().1.is_none(), "a clean sweep clears the last error");
    assert!(Flag::take(&live.cleaning).is_some_and(|held| Flag::take(&live.cleaning).is_none() && { drop(held); Flag::take(&live.cleaning).is_some() }));
}

fn breakdown_at(measured_at: i64, total: u64) -> StorageBreakdown {
    StorageBreakdown { measured_at, total_bytes: total, ..StorageBreakdown::default() }
}

/// GC-2 P2-1 / M3 (a), (f): what was last told is said again with the
/// sweep's on/off as it is now (its settings changed, or the node welcomed
/// again), never re-measured: when it was measured stays. Nothing is said
/// before anything was measured. A change of settings wakes the schedule.
#[tokio::test]
async fn a_settings_change_or_a_welcome_says_the_last_measure_again_with_the_sweeps_on_off() {
    let live = Live::default();
    assert!(live.kept_with(true).is_none(), "nothing measured yet: a welcome measures, a settings change says nothing");
    let said = live.measured(&breakdown_at(1_000, 50), true, None);
    assert!(said.automatic_enabled);
    for (automatic, why) in [(false, "turned off"), (true, "turned on again"), (false, "off again"), (true, "reset to the node's own")] {
        let again = live.kept_with(automatic).expect("said again");
        assert_eq!((again.automatic_enabled, again.measured_at, again.total_bytes), (automatic, 1_000, 50), "{why}");
    }
    assert!(live.last_report.lock().unwrap().as_ref().is_some_and(|kept| kept.automatic_enabled), "what is kept follows");
    // A sweep since the measure: said again with it, never a stale error.
    live.note_error("the retention sweep stopped".into());
    assert_eq!(live.kept_with(true).unwrap().last_error.as_deref(), Some("the retention sweep stopped"));
    let clean = summary_of(&Swept { sessions: 1, ..Swept::default() }, false);
    live.note_sweep(clean.clone());
    let again = live.kept_with(false).unwrap();
    assert_eq!((again.last_sweep.as_ref(), again.last_error.as_deref(), again.measured_at), (Some(&clean), None, 1_000));

    // And with the node's defaults, whatever the report kept said of them.
    live.last_report.lock().unwrap().as_mut().unwrap().defaults = Default::default();
    assert_eq!(live.kept_with(true).unwrap().defaults, defaults_of(&Config::from_env()));

    live.changed.notify_one();
    tokio::time::timeout(Duration::from_secs(5), live.changed.notified()).await.expect("the schedule is woken");
}

/// GC-2 P2-2 / M3 (b), R2-P2-1: after a scheduled sweep, the folder is
/// measured and told the hub only when the sweep changed it materially (a
/// worktree or thread's folder taken, or [`MATERIAL_SWEEP`] freed), its
/// error is not the one last told (it came, changed or cleared), nothing
/// was measured yet, or the last measure is [`STORAGE_REPORT_EVERY`] old.
/// Routine tidying alone (journals, logs, the node's file) is none.
#[test]
fn a_quiet_scheduled_sweep_is_measured_again_only_every_six_hours() {
    let live = Live::default();
    let quiet = Swept::default();
    let now = now_ms();
    assert!(live.report_due(&quiet, now), "nothing measured yet");
    live.measured(&breakdown_at(now, 10), true, None);
    assert!(!live.report_due(&quiet, now + 60_000), "a quiet sweep a minute on");
    let every = i64::try_from(STORAGE_REPORT_EVERY.as_millis()).unwrap();
    assert!(!live.report_due(&quiet, now + every - 1));
    assert!(live.report_due(&quiet, now + every), "six hours on");

    let tidying = Swept { journals: 4, logs: 2, inbox_pruned: 50, pages_reclaimed: 900, sessions: 1, bytes: 10 * MIB, ..Swept::default() };
    assert!(!live.report_due(&tidying, now + 1), "routine tidying within six hours");
    assert!(live.report_due(&Swept { worktrees: 1, ..Swept::default() }, now + 1), "a worktree taken");
    assert!(live.report_due(&Swept { thread_dirs: 1, ..Swept::default() }, now + 1), "a thread's folder taken");
    assert!(live.report_due(&Swept { bytes: MATERIAL_SWEEP - MIB, docs_bytes: MIB, ..Swept::default() }, now + 1), "256 MiB freed");

    // An error that comes is told; the same one again is not; one that
    // changes or clears is.
    let failing = Swept { errors: 2, ..Swept::default() };
    assert!(live.report_due(&failing, now + 1), "an error came");
    live.note_sweep(summary_of(&failing, false));
    live.measured(&breakdown_at(now + 1, 10), true, None);
    assert!(!live.report_due(&failing, now + 2), "the same error again");
    assert!(live.report_due(&Swept { errors: 3, ..Swept::default() }, now + 2), "the error changed");
    assert!(live.report_due(&quiet, now + 2), "the error cleared");
}

/// GC-2 M3 (e): a second cleanup asked for meanwhile is refused (one at a
/// time); a dry run's summary goes to the hub with that report alone, and
/// never becomes the last sweep kept nor said again.
#[test]
fn a_dry_run_cleanup_never_becomes_the_last_sweep_and_one_cleanup_runs_at_a_time() {
    let live = Live::default();
    let held = Flag::take(&live.cleaning).expect("the first");
    assert!(Flag::take(&live.cleaning).is_none(), "a second is refused");
    drop(held);
    assert!(Flag::take(&live.cleaning).is_some(), "free once the first is done");

    let real = summary_of(&Swept { sessions: 3, bytes: 30, ..Swept::default() }, false);
    let said = live.cleaned(&breakdown_at(1, 100), true, real.clone(), false);
    assert_eq!(said.last_sweep.as_ref(), Some(&real));
    let dry = summary_of(&Swept { sessions: 9, bytes: 90, ..Swept::default() }, true);
    let said = live.cleaned(&breakdown_at(2, 100), true, dry.clone(), true);
    assert_eq!(said.last_sweep.as_ref(), Some(&dry), "the dry run's report says what it would free");
    assert_eq!(live.last.lock().unwrap().0.as_ref(), Some(&real), "the last sweep is still the real one");
    let kept = live.kept_with(true).unwrap();
    assert_eq!((kept.last_sweep.as_ref(), kept.measured_at), (Some(&real), 2), "said again: the real sweep, the newer measure");
}

/// GC-1 R1 / GC-2 M2, M3 (c): a session's paths are set aside whole or not
/// at all: a rename that fails puts back what was moved. One on another
/// disk than the trash is removed where it is. The trash is never reached
/// through a link.
#[test]
fn a_session_is_set_aside_whole_or_not_at_all_and_never_through_a_linked_trash() {
    let fake = Fake::new("set-aside");
    let (file, dir) = claude_session(&fake, "-a", S1);
    let trash = session_trash(&fake.data).unwrap();
    let paths = vec![file.clone(), dir.clone()];
    let mut calls = 0;
    let failed = set_aside_paths(&paths, &trash, |from, to| {
        calls += 1;
        if calls == 2 { Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "refused")) } else { std::fs::rename(from, to) }
    });
    assert_eq!(failed.unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
    assert!(file.exists() && dir.join("subagents/a.jsonl").exists(), "the one moved is put back");
    assert_eq!(std::fs::read_dir(&trash).unwrap().count(), 0, "nothing left set aside");

    let other_disk = set_aside_paths(&paths, &trash, |from, to| if from == file.as_path() { Err(std::io::Error::from(std::io::ErrorKind::CrossesDevices)) } else { std::fs::rename(from, to) }).unwrap();
    assert_eq!((other_disk.removed_in_place, other_disk.moved.len()), (1, 1));
    assert!(!file.exists() && !dir.exists() && other_disk.moved[0].1.exists());

    #[cfg(unix)]
    {
        let linked = Fake::new("set-aside-linked");
        let away = linked.data.join("away");
        std::fs::create_dir_all(&away).unwrap();
        std::os::unix::fs::symlink(&away, linked.data.join(SESSION_TRASH_DIR)).unwrap();
        assert!(session_trash(&linked.data).is_err(), "a link where the trash goes is refused");
        write(&away.join("x"), 1);
        let mut swept = Swept::default();
        empty_session_trash(&linked.data, SweepMode::Apply, &mut swept);
        assert!(away.join("x").exists(), "never emptied through the link");
    }
}

/// GC-2 M3 (d): a thread's own Antigravity session an earlier sweep set
/// aside ([`set_aside_at`]) and could not finish removing goes with the
/// next sweep; a dry run leaves it.
#[test]
fn a_set_aside_overlay_session_left_by_an_earlier_sweep_goes_with_the_next() {
    let fake = Fake::new("overlay-trash");
    let mut ids = IdGen::new();
    let row = fake.thread(&mut ids, "antigravity");
    fake.store.touch_active(&row.thread, now_ms()).unwrap();
    let brains = fake.data.join("threads").join(row.thread.as_str()).join(crate::harness_tools::overlay_brains());
    let left = brains.join(format!("{TRASH_PREFIX}1-0-{S2}"));
    let current = brains.join(S1).join("notes.md");
    write(&left.join("transcript.jsonl"), 100);
    write(&current, 100);
    sweep_with_mode(&fake, &config(), later(DAY), SweepMode::DryRun);
    assert!(left.exists(), "a dry run takes nothing");
    sweep(&fake, &config(), later(DAY));
    assert!(!left.exists(), "what was set aside goes");
    assert!(current.exists(), "a session in the keep stays");
}

// --- isolated threads' sessions ----------------------------------------------

/// The sessions kept of a thread whose VM was stopped stay as long as it may go
/// on with them, and go by age once it may not; a dry run takes none; and what a
/// guest linked to is neither followed nor taken.
#[test]
fn sessions_kept_of_an_isolated_thread_go_once_it_would_not_resume_them() {
    let mut fake = Fake::new("vm-sessions");
    let mut ids = IdGen::new();
    let kept = fake.data.join("vm").join("sessions");
    let at = |days: u64| now_ms() - (days * 24 * 3600 * 1000) as i64;
    let outside = fake.data.join("outside.txt");
    write(&outside, 10);
    let keep = |thread: &ThreadId| {
        let dir = kept.join(thread.as_str());
        write(&dir.join("pill-claude-projects/-w/s.jsonl"), 100);
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, dir.join("pill-claude-projects/out")).unwrap();
        dir
    };
    let mut thread = |archived: Option<u64>| {
        let row = fake.thread(&mut ids, "claude-code");
        if let Some(days) = archived {
            fake.store.mark_archived(&row.thread, at(days)).unwrap();
        }
        row.thread
    };
    let (open, lately, long, followed) = (thread(None), thread(Some(3)), thread(Some(20)), thread(Some(20)));
    let gone: ThreadId = IdGen::new().id(7);
    fake.followed.insert(followed.clone());
    let dirs: Vec<PathBuf> = [&open, &lately, &long, &followed, &gone].into_iter().map(keep).collect();
    let there = || dirs.iter().map(|dir| dir.exists()).collect::<Vec<_>>();
    // (An open thread's are kept for ever here: its own keep is off.)
    let config = Config { open_session_keep: Duration::ZERO, ..config() };
    sweep(&fake, &config, SystemTime::now());
    assert_eq!(there(), [true; 5], "written lately");
    // What a guest says of a file's time keeps none.
    crate::test_files::set_file_modified(&kept.join(gone.as_str()).join("pill-claude-projects/-w/s.jsonl"), later(400 * DAY));
    let now = later(4 * DAY);
    let mut dry = Swept::default();
    sweep_vm_sessions(&fake, &config, now, SweepMode::DryRun, &mut dry);
    assert_eq!((dry.sessions, there()), (2, vec![true; 5]));
    let mut swept = Swept::default();
    sweep_vm_sessions(&fake, &config, now, SweepMode::Apply, &mut swept);
    assert_eq!(there(), [true, true, false, true, false]);
    assert_eq!((swept.sessions, swept.errors), (2, 0), "{swept:?}");
    assert!(outside.exists(), "never followed");
}

// --- worktrees where an Isolated VM writes -----------------------------------

impl Fake {
    /// Where the node keeps that `thread` runs in an Isolated VM.
    fn kept_in_vm(&self, thread: &ThreadId) -> PathBuf {
        self.data.join("vm").join("isolated").join(thread.as_str())
    }

    fn keep_in_vm(&self, thread: &ThreadId) {
        let at = self.kept_in_vm(thread);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, "").unwrap();
    }

    fn let_out(&self, thread: &ThreadId) {
        std::fs::remove_file(self.kept_in_vm(thread)).unwrap();
    }

    /// An archived thread's, no thread's and an idle open thread's worktree of
    /// `repo`, each clean and long untouched: a sweep five hours on takes all.
    fn worktrees_to_take(&self, ids: &mut IdGen, repo: &Path) -> [(ThreadId, PathBuf); 3] {
        let archived = self.worktree_thread(ids, repo, "", Some(5 * AN_HOUR));
        let gone = self.worktree_thread(ids, repo, "", None);
        let open = self.worktree_thread(ids, repo, "", None);
        self.thread_in(open.0.clone(), &open.1);
        self.store.touch_active(&open.0, ms_ago(8 * DAY)).unwrap();
        age_tree(&open.1, SystemTime::now() - 8 * DAY);
        // As the node notes it beside the worktree it makes.
        std::fs::write(crate::git::worktree_common_pin(&archived.1), pill_files::canonical(&repo.join(".git")).unwrap().to_str().unwrap()).unwrap();
        [archived, gone, open]
    }
}

impl Fake {
    /// A thread here archived five hours ago, that worked in `folder`.
    fn archived_in(&self, ids: &mut IdGen, folder: &Path) -> ThreadRow {
        let row = self.thread_in(ids.id(1), folder);
        self.store.mark_archived(&row.thread, ms_ago(5 * AN_HOUR)).unwrap();
        row
    }

    /// The worktrees a dry run counts and a sweep takes, `at`; neither with an
    /// error.
    fn worktrees_taken(&self, at: SystemTime) -> [usize; 2] {
        [SweepMode::DryRun, SweepMode::Apply].map(|mode| {
            let swept = sweep_with_mode(self, &config(), at, mode);
            assert_eq!(swept.errors, 0, "{mode:?}: {swept:?}");
            swept.worktrees
        })
    }
}

/// Whether git was asked of the worktree and it was kept for what is in it.
fn is_kept_in_mind(tree: &Path) -> bool {
    kept_worktrees().contains_key(tree)
}

/// No worktree goes, nor is counted by a dry run, nor git asked of it, where its
/// thread is in an Isolated VM or under one, a VM writes the repository it is
/// of, or which threads are in one does not read: an archived thread's, no
/// thread's and an idle open one's. It is not kept in mind for that: the first
/// sweep after the VM is gone takes it, a VM elsewhere or not.
#[test]
fn no_git_runs_for_a_worktree_where_a_vm_writes() {
    if !has_git() {
        return;
    }
    let mut fake = Fake::new("worktrees-vm");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let trees = fake.worktrees_to_take(&mut ids, &repo);
    let [archived, gone, open] = trees.each_ref().map(|(thread, _)| thread.clone());
    let apart = fake.data.join("apart");
    std::fs::create_dir(&apart).unwrap();
    let [above, in_repo, elsewhere] = [&apart, &repo, &apart].map(|folder| fake.thread_in(ids.id(1), folder).thread);
    for under in [&archived, &open] {
        assert_eq!(fake.store.hold_db_for_test().execute("UPDATE threads SET parent = ?2 WHERE thread = ?1", [under.as_str(), above.as_str()]).unwrap(), 1);
    }
    let now = later(5 * AN_HOUR);
    // What both a dry run and a sweep take, and which of the three are there.
    let looked = |fake: &Fake| {
        let taken = [SweepMode::DryRun, SweepMode::Apply].map(|mode| {
            let swept = sweep_with_mode(fake, &config(), now, mode);
            assert_eq!(swept.errors, 0, "{mode:?}: {swept:?}");
            swept.worktrees
        });
        assert!(trees.iter().all(|(_, tree)| !is_kept_in_mind(tree)), "one was kept in mind");
        (taken, trees.each_ref().map(|(_, tree)| tree.join("page.ts").is_file()))
    };

    for thread in [&archived, &gone, &open] {
        fake.keep_in_vm(thread);
    }
    fake.live_vms.insert(archived.as_str().to_owned());
    assert_eq!(looked(&fake), ([0, 0], [true; 3]), "each in a VM itself, the archived one's there still");
    for thread in [&archived, &gone, &open] {
        fake.let_out(thread);
    }
    fake.live_vms = [&archived, &gone, &open].map(|thread| thread.as_str().to_owned()).into();
    assert_eq!(looked(&fake), ([0, 0], [true; 3]), "each with a VM now");
    fake.live_vms.clear();
    fake.keep_in_vm(&in_repo);
    assert_eq!(looked(&fake), ([0, 0], [true; 3]), "a VM writes their repository");
    fake.let_out(&in_repo);
    let kept = fake.data.join("vm").join("isolated");
    std::fs::remove_dir_all(&kept).unwrap();
    std::fs::write(&kept, "").unwrap();
    assert_eq!(looked(&fake), ([0, 0], [true; 3]), "which are in one does not read");
    std::fs::remove_file(&kept).unwrap();
    // The one no thread has is under none, and goes.
    fake.keep_in_vm(&above);
    assert_eq!(looked(&fake), ([1, 1], [true, false, true]), "under one in a VM");
    fake.let_out(&above);
    fake.keep_in_vm(&elsewhere);
    assert_eq!(looked(&fake), ([2, 2], [false; 3]), "a VM elsewhere, and the first sweep after");
}

/// A worktree made from a repository a VM writes, by what is noted of its
/// thread, stays though its own files lead to another.
#[test]
fn no_git_runs_for_a_worktree_noted_of_a_repository_a_vm_writes() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("worktrees-vm-noted");
    let mut ids = IdGen::new();
    let [repo, noted] = ["app", "noted"].map(|name| repository(&fake, name));
    let (thread, tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    let in_noted = fake.thread_in(ids.id(1), &noted).thread;
    let worktree = ThreadWorktree { source: noted.to_string_lossy().into_owned(), repo_root: noted.to_string_lossy().into_owned(), branch: None };
    fake.store.set_worktree(&thread, &worktree).unwrap();
    fake.keep_in_vm(&in_noted);
    for mode in [SweepMode::DryRun, SweepMode::Apply] {
        assert_eq!(sweep_with_mode(&fake, &config(), two_hours_on(), mode).worktrees, 0, "{mode:?}");
    }
    assert!(tree.join("page.ts").is_file() && !is_kept_in_mind(&tree));
    fake.let_out(&in_noted);
    assert_eq!(sweep(&fake, &config(), two_hours_on()).worktrees, 1);
}

/// With no node running (`pill-node gc`), the threads kept in an Isolated VM are
/// told from the node's folder all the same.
#[test]
fn a_stopped_nodes_worktrees_stay_where_its_vms_wrote() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("worktrees-vm-offline");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let trees = fake.worktrees_to_take(&mut ids, &repo);
    // Archived, which a running node takes for having ended its VM: with none to
    // ask it is not told.
    let in_repo = fake.archived_in(&mut ids, &repo).thread;
    let host = OfflineHost::new(&fake.data, Store::open(&fake.data.join("node.sqlite3")).unwrap()).unwrap();
    assert!(host.live_vm_keys().is_empty());
    let taken = |mode: SweepMode| sweep_with_mode(&host, &config(), later(5 * AN_HOUR), mode).worktrees;
    fake.keep_in_vm(&in_repo);
    assert_eq!([taken(SweepMode::DryRun), taken(SweepMode::Apply)], [0, 0]);
    assert!(trees.iter().all(|(_, tree)| tree.join("page.ts").is_file()));
    fake.let_out(&in_repo);
    assert_eq!([taken(SweepMode::DryRun), taken(SweepMode::Apply)], [3, 3]);
}

/// The worktree of a thread its member removed, which could not go with it, goes
/// with the work in it once no VM writes in it, and with no git: its branch and
/// its repository's record of it stay. Till then it waits, as it does for its own
/// VM. One of a thread gone that no member removed stays for its work.
#[cfg(unix)]
#[test]
fn a_removed_threads_worktree_goes_without_git_once_no_vm_writes_in_it() {
    if !has_git() {
        return;
    }
    let mut fake = Fake::new("worktrees-removed");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let (removed, tree) = fake.worktree_thread(&mut ids, &repo, "", None);
    let (unasked, unasked_tree) = fake.worktree_thread(&mut ids, &repo, "", None);
    for tree in [&tree, &unasked_tree] {
        std::fs::write(tree.join("page.ts"), "not committed\n").unwrap();
        // A repository of its own in it too: git takes no such worktree.
        write(&tree.join("vendored/.git/HEAD"), 10);
    }
    fake.store.defer_worktree_removal(&removed).unwrap();
    // A VM's folder that leads into it by another name.
    let link = fake.data.join("link");
    std::os::unix::fs::symlink(tree.join("src"), &link).unwrap();
    let in_tree = fake.thread_in(ids.id(1), &link).thread;
    let now = later(5 * AN_HOUR);
    let waits = |fake: &Fake, what: &str| {
        for mode in [SweepMode::DryRun, SweepMode::Apply] {
            let swept = sweep_with_mode(fake, &config(), now, mode);
            assert_eq!((swept.worktrees, swept.errors), (0, 0), "{what}, {mode:?}: {swept:?}");
        }
        assert!(tree.join("page.ts").is_file(), "{what}: it went");
        assert_eq!(fake.store.deferred_worktree_removals().unwrap(), std::slice::from_ref(&removed), "{what}");
    };
    fake.keep_in_vm(&in_tree);
    waits(&fake, "a VM writes in it");
    fake.let_out(&in_tree);
    fake.keep_in_vm(&removed);
    waits(&fake, "kept in a VM itself");
    fake.let_out(&removed);
    fake.live_vms.insert(removed.as_str().to_owned());
    waits(&fake, "with a VM of its own still");
    fake.live_vms.clear();
    let beside = fake.thread_in(ids.id(1), &tree.parent().unwrap().join("notes")).thread;
    waits(&fake, "another thread works in its folder");
    fake.store.forget_thread(&beside).unwrap();

    // Where the repository is written it is no matter: no git runs in it.
    let in_repo = fake.thread_in(ids.id(1), &repo).thread;
    fake.keep_in_vm(&in_repo);
    let dry = sweep_with_mode(&fake, &config(), now, SweepMode::DryRun);
    assert_eq!((dry.worktrees, dry.errors), (1, 0), "{dry:?}");
    assert!(dry.bytes >= 10 && tree.join("page.ts").is_file(), "{dry:?}");
    assert_eq!(fake.store.deferred_worktree_removals().unwrap(), std::slice::from_ref(&removed));
    let swept = sweep(&fake, &config(), now);
    assert_eq!((swept.worktrees, swept.errors), (1, 0), "{swept:?}");
    assert!(tree.symlink_metadata().is_err());
    assert!(fake.store.deferred_worktree_removals().unwrap().is_empty(), "gone, it waits no more");
    assert!(branch_there(&repo, &crate::drive::worktree_branch(&removed)));
    assert!(git(&repo, &["worktree", "list", "--porcelain"]).contains(removed.as_str()), "git ran in its repository");
    assert_eq!(std::fs::read_to_string(unasked_tree.join("page.ts")).unwrap(), "not committed\n", "{unasked}: no member removed it");
}

/// The copy a removed thread went on from that could not be taken out of its
/// worktree (something else is at its name) keeps the node's line in the
/// repository while the worktree waits for a VM. Once the sweep took that with no
/// git run, its record still there, the copy is not taken for one on a disk that
/// is away: the line goes with the next copy taken away in the repository, or as
/// the node is uninstalled.
#[test]
fn a_removed_threads_worktree_the_sweep_took_keeps_no_line_in_its_repository() {
    use crate::sessions::tests::{goes_on_in, gone_on_in};
    if !has_git() {
        return;
    }
    for uninstalled in [false, true] {
        let fake = Fake::new(&format!("worktrees-removed-line-{uninstalled}"));
        let mut ids = IdGen::new();
        let repo = repository(&fake, "app");
        let (removed, tree) = fake.worktree_thread(&mut ids, &repo, "", None);
        std::fs::write(tree.join("page.ts"), "not committed\n").unwrap();
        // A repository of its own in it too: git takes no such worktree.
        write(&tree.join("vendored/.git/HEAD"), 10);
        let has_line = || std::fs::read_to_string(repo.join(".git/info/exclude")).unwrap_or_default().lines().any(|line| line == ".pill/");
        let (sessions, done) = gone_on_in(&fake.data, &tree);
        sessions.place_again("thr_open").unwrap();
        assert!(done.placed.is_file() && has_line(), "the premise");
        std::fs::remove_file(&done.placed).unwrap();
        std::fs::write(&done.placed, "not the node's\n").unwrap();

        // As a thread is removed while a VM may write in its worktree.
        fake.keep_in_vm(&removed);
        assert!(!sessions.unplace("thr_open", true).unwrap(), "left there");
        fake.store.defer_worktree_removal(&removed).unwrap();
        let now = later(5 * AN_HOUR);
        assert_eq!(sweep(&fake, &config(), now).worktrees, 0);
        goes_on_in(&sessions, &fake.data, "thr_beside", &repo);
        assert!(sessions.unplace("thr_beside", true).unwrap());
        assert!(done.placed.is_file() && has_line(), "it may be there still: its line stays");

        fake.let_out(&removed);
        let swept = sweep(&fake, &config(), now);
        assert_eq!((swept.worktrees, swept.errors), (1, 0), "{swept:?}");
        assert!(tree.symlink_metadata().is_err());
        assert!(git(&repo, &["worktree", "list", "--porcelain"]).contains(removed.as_str()), "git ran in its repository");
        if uninstalled {
            assert_eq!(crate::sessions::unplace_all(&fake.data).unwrap(), 0);
        } else {
            goes_on_in(&sessions, &fake.data, "thr_beside", &repo);
            assert!(sessions.unplace("thr_beside", true).unwrap());
        }
        assert!(!has_line(), "uninstalled: {uninstalled}");
    }
}

/// The worktree of a removed thread that git can take is git's, its branch with
/// it, and a dry run counts it once. One gone already waits no more; one whose
/// thread is here again is that thread's.
#[test]
fn a_removed_threads_clean_worktree_is_gits_and_one_gone_or_here_again_is_let_be() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("worktrees-removed-clean");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let (clean, clean_tree) = fake.worktree_thread(&mut ids, &repo, "", None);
    let (again, again_tree) = fake.worktree_thread(&mut ids, &repo, "", None);
    std::fs::write(again_tree.join("page.ts"), "not committed\n").unwrap();
    fake.thread_in(again.clone(), &again_tree);
    let nowhere: ThreadId = ids.id(1);
    for thread in [&clean, &again, &nowhere] {
        fake.store.defer_worktree_removal(thread).unwrap();
    }
    let now = later(5 * AN_HOUR);
    assert_eq!(sweep_with_mode(&fake, &config(), now, SweepMode::DryRun).worktrees, 1);
    assert_eq!(fake.store.deferred_worktree_removals().unwrap().len(), 3, "a dry run settles none");
    assert_eq!(sweep(&fake, &config(), now).worktrees, 1);
    assert!(clean_tree.symlink_metadata().is_err() && !branch_there(&repo, &crate::drive::worktree_branch(&clean)));
    assert_eq!(std::fs::read_to_string(again_tree.join("page.ts")).unwrap(), "not committed\n");
    assert_eq!(fake.store.deferred_worktree_removals().unwrap(), [again]);
}

/// No git runs in the folder a worktree was made from where a VM writes that
/// alone: a folder in the repository, or another checkout of it. One not there
/// holds nothing back, though a VM is elsewhere.
#[test]
fn no_git_runs_in_the_folder_a_worktree_was_made_from_where_a_vm_writes() {
    if !has_git() {
        return;
    }
    for what in ["a folder in it", "another checkout"] {
        let fake = Fake::new("worktrees-vm-source");
        let mut ids = IdGen::new();
        let repo = repository(&fake, "app");
        let source = if what == "another checkout" {
            let beside = fake.data.join("beside");
            git(&repo, &["worktree", "add", "-q", "-b", "member/beside", beside.to_str().unwrap()]);
            beside
        } else {
            repo.join("src")
        };
        let made_from = |thread: &ThreadId, source: &Path| {
            let worktree = ThreadWorktree { source: source.to_string_lossy().into_owned(), repo_root: repo.to_string_lossy().into_owned(), branch: None };
            fake.store.set_worktree(thread, &worktree).unwrap();
        };
        let (thread, tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
        made_from(&thread, &source);
        let (other, other_tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
        made_from(&other, &fake.data.join("not-there"));
        let in_source = fake.thread_in(ids.id(1), &source).thread;
        fake.keep_in_vm(&in_source);
        assert_eq!(fake.worktrees_taken(two_hours_on()), [1, 1], "{what}: the one made from a folder not there");
        assert!(other_tree.symlink_metadata().is_err(), "{what}");
        assert!(tree.join("page.ts").is_file() && !is_kept_in_mind(&tree), "{what}: git ran where a VM writes");
        fake.let_out(&in_source);
        assert_eq!(fake.worktrees_taken(two_hours_on()), [1, 1], "{what}: once none does");
    }
}

/// On a running node an archived thread kept in an Isolated VM holds back no
/// worktree of the repository it worked in, once it is settled: not while it has
/// a VM, is open, followed, busy, drains a slot or waits for the hub.
#[test]
fn an_archived_threads_vm_holds_back_no_worktree_once_it_is_settled() {
    if !has_git() {
        return;
    }
    let mut fake = Fake::new("worktrees-vm-over");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let (own, tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
    let whats = ["has a VM", "is open", "is followed", "is busy", "drains a slot", "waits for the hub", "settled"];
    for what in whats {
        let row = fake.archived_in(&mut ids, &repo);
        match what {
            "has a VM" => drop(fake.live_vms.insert(row.thread.as_str().to_owned())),
            "is open" => fake.store.touch_active(&row.thread, now_ms()).unwrap(),
            "is followed" => drop(fake.followed.insert(row.thread.clone())),
            "is busy" => drop(fake.busy.insert(row.chat.clone())),
            "drains a slot" => slot(&fake, &row.thread, "slot-1", "chat-draining", "draining"),
            "waits for the hub" => spool(&fake, &row.thread, &[(1, false)]),
            _ => {}
        }
        fake.keep_in_vm(&row.thread);
        if what != "settled" {
            assert_eq!(fake.worktrees_taken(two_hours_on()), [0, 0], "{what}");
            assert!(tree.join("page.ts").is_file() && !is_kept_in_mind(&tree), "{what}: git ran");
            fake.let_out(&row.thread);
            fake.live_vms.clear();
        }
    }
    // The worktree's own thread too.
    fake.keep_in_vm(&own);
    assert_eq!(fake.worktrees_taken(two_hours_on()), [1, 1]);
    assert!(tree.symlink_metadata().is_err() && fake.kept_in_vm(&own).is_file());
}

/// Nor while a process of its VM outlived the stop that archived it: the VM is none
/// of the node's any more, and git runs in no repository it worked in until that has
/// ended, as the node starts again too.
#[cfg(target_os = "linux")]
#[test]
fn an_archived_threads_vm_holds_back_a_worktree_until_all_of_it_has_ended() {
    use crate::vm::{VmManager, config::SystemClock, image, linux, mock::MockDriver};
    let Some(python) = linux::tests::python().filter(|_| has_git()) else {
        eprintln!("SKIPPED: python3 or git is not here");
        return;
    };
    for restarted in [false, true] {
        let mut fake = Fake::new("worktrees-vm-left");
        let mut ids = IdGen::new();
        let repo = repository(&fake, "app");
        let (_, tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
        let row = fake.archived_in(&mut ids, &repo);
        let key = row.thread.as_str();
        let dir = image::instances_dir(&fake.data).join("vm-a");
        std::fs::create_dir_all(dir.join("tmp")).unwrap();
        fake.keep_in_vm(&row.thread);
        let meta = serde_json::json!({ "id": "vm-a", "key": key, "compartment": null, "label": "a", "folder": &repo, "started_at": 1, "driver": null });
        image::write_meta(&fake.data, "vm-a", meta.to_string().as_bytes()).unwrap();
        let node = || VmManager::new(&fake.data, std::sync::Arc::new(MockDriver::new()), std::sync::Arc::new(SystemClock), "pill-node".into());
        let mut vms = node();
        assert_eq!(vms.live_keys(), HashSet::from([key.to_owned()]), "the premise");
        let mut left = linux::tests::one_that_is_ending(&python, &dir);
        std::fs::write(dir.join(linux::VMM_PID), format!("{}\n", left.id())).unwrap();
        let stopped = tokio::runtime::Runtime::new().unwrap().block_on(vms.stop_for(key));
        if restarted {
            vms = node();
        }
        let live = vms.live_keys();
        fake.vms = Some(vms.clone());
        let held = (fake.worktrees_taken(two_hours_on()), tree.join("page.ts").is_file(), is_kept_in_mind(&tree));
        let runs = left.try_wait().unwrap().is_none();
        let _ = (left.kill(), left.wait());
        assert!(stopped.unwrap() && live.is_empty() && runs, "{restarted}: the premise");
        assert_eq!(held, ([0, 0], true, false), "{restarted}: git ran where a VM may write");
        vms.remove_leftovers();
        assert!(!dir.exists() && fake.kept_in_vm(&row.thread).is_file(), "{restarted}");
        assert_eq!(fake.worktrees_taken(two_hours_on()), [1, 1], "{restarted}");
    }
}

/// So does the VM of one that was let out of it, stopped or never loaded, while what
/// another VM is does not read: whose that one is cannot be told, but whose this is can.
#[cfg(target_os = "linux")]
#[test]
fn a_let_out_threads_vm_holds_back_a_worktree_though_another_vm_does_not_read() {
    use crate::vm::{VmManager, config::SystemClock, image, linux, mock::MockDriver};
    let Some(python) = linux::tests::python().filter(|_| has_git()) else {
        eprintln!("SKIPPED: python3 or git is not here");
        return;
    };
    for loaded in [true, false] {
        let mut fake = Fake::new("worktrees-vm-let-out");
        let mut ids = IdGen::new();
        let repo = repository(&fake, "app");
        let (_, tree) = fake.worktree_thread(&mut ids, &repo, "", Some(5 * AN_HOUR));
        let row = fake.archived_in(&mut ids, &repo);
        let key = row.thread.as_str();
        let dir = image::instances_dir(&fake.data).join("vm-a");
        let keep = |id: &str, key: &str| {
            std::fs::create_dir_all(image::instances_dir(&fake.data).join(id).join("tmp")).unwrap();
            let meta = serde_json::json!({ "id": id, "key": key, "compartment": null, "label": "a", "folder": &repo, "started_at": 1, "driver": null });
            image::write_meta(&fake.data, id, meta.to_string().as_bytes()).unwrap();
        };
        fake.keep_in_vm(&row.thread);
        if loaded {
            keep("vm-a", key);
        }
        let vms = VmManager::new(&fake.data, std::sync::Arc::new(MockDriver::new()), std::sync::Arc::new(SystemClock), "pill-node".into());
        if !loaded {
            keep("vm-a", key);
        }
        keep("vm-b", "thr_elsewhere");
        let mut left = linux::tests::one_that_is_ending(&python, &dir);
        std::fs::write(dir.join(linux::VMM_PID), format!("{}\n", left.id())).unwrap();
        let stopped = tokio::runtime::Runtime::new().unwrap().block_on(vms.stop_for(key));
        let out = vms.let_out(key);
        let unread = linux::tests::unreadable(&image::meta_path(&fake.data, "vm-b"));
        let says = (vms.owes_vm_of(key), vms.is_kept_in(key), vms.live_keys(), vms.left_keys());
        fake.vms = Some(vms.clone());
        let held = (fake.worktrees_taken(two_hours_on()), tree.join("page.ts").is_file(), is_kept_in_mind(&tree));
        let runs = left.try_wait().unwrap().is_none();
        let _ = (left.kill(), left.wait());
        let Some(unread) = unread else { return };
        assert_eq!((stopped.unwrap(), runs), (loaded, true), "{loaded}: the premise");
        out.unwrap();
        assert_eq!(says, (loaded, false, HashSet::new(), None), "{loaded}: the premise");
        assert_eq!(held, ([0, 0], true, false), "{loaded}: git ran where a VM may write");
        // Once it is gone, that the other does not read holds back no one else's. (One never
        // loaded is none of the leftovers: it stays until the node starts again.)
        vms.remove_leftovers();
        assert_eq!(dir.exists(), !loaded);
        if !loaded {
            image::remove_instance(&fake.data, "vm-a").unwrap();
        }
        assert!(!dir.exists() && vms.left_keys().is_none(), "{loaded}");
        assert_eq!(fake.worktrees_taken(two_hours_on()), [1, 1], "{loaded}");
        drop(unread);
    }
}

/// A removed thread's folder does not go from around its worktree while a VM
/// writes in that, whatever a guest made of it: without its `.git`, closed, or no
/// folder at all. Once none does both go, and a dry run counts it once.
#[cfg(unix)]
#[test]
fn a_removed_threads_folder_stays_around_a_worktree_a_vm_writes_in() {
    use std::os::unix::fs::PermissionsExt;
    if !has_git() {
        return;
    }
    for what in ["without its .git", "closed", "a file"] {
        let fake = Fake::new("worktrees-removed-odd");
        let mut ids = IdGen::new();
        let repo = repository(&fake, "app");
        let (removed, tree) = fake.worktree_thread(&mut ids, &repo, "", None);
        let link = fake.data.join("link");
        std::os::unix::fs::symlink(tree.join("src"), &link).unwrap();
        let in_tree = fake.thread_in(ids.id(1), &link).thread;
        std::fs::remove_file(tree.join(".git")).unwrap();
        match what {
            "closed" => std::fs::set_permissions(&tree, std::fs::Permissions::from_mode(0o000)).unwrap(),
            "a file" => {
                std::fs::remove_dir_all(&tree).unwrap();
                std::fs::write(&tree, "a guest's\n").unwrap();
            }
            _ => {}
        }
        fake.store.defer_worktree_removal(&removed).unwrap();
        fake.keep_in_vm(&in_tree);
        // Well past the keep of a folder of no thread's.
        let now = later(3 * DAY);
        for mode in [SweepMode::DryRun, SweepMode::Apply] {
            let swept = sweep_with_mode(&fake, &config(), now, mode);
            assert_eq!((swept.worktrees, swept.thread_dirs, swept.bytes, swept.errors), (0, 0, 0, 0), "{what}, {mode:?}: {swept:?}");
            assert!(tree.symlink_metadata().is_ok(), "{what}, {mode:?}: it went where a VM writes");
        }
        fake.let_out(&in_tree);
        let dry = sweep_with_mode(&fake, &config(), now, SweepMode::DryRun);
        assert_eq!((dry.worktrees, dry.thread_dirs, dry.errors), (1, 0, 0), "{what}: {dry:?}");
        let swept = sweep(&fake, &config(), now);
        assert_eq!((swept.worktrees, swept.errors), (1, 0), "{what}: {swept:?}");
        assert!(tree.parent().unwrap().symlink_metadata().is_err(), "{what}: its folder stays");
        assert!(fake.store.deferred_worktree_removals().unwrap().is_empty(), "{what}");
    }
}

/// A thread's folder with one in it that cannot be read is never taken for one
/// with no repository in it.
#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_read_may_hold_a_repository() {
    use std::os::unix::fs::PermissionsExt;
    // SAFETY: geteuid reads the process's user and touches no memory.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let fake = Fake::new("closed-folder");
    let gone: ThreadId = IdGen::new().id(1);
    let dir = fake.data.join("threads").join(gone.as_str());
    let shut = dir.join("shut");
    write(&shut.join("repo/.git/HEAD"), 10);
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).unwrap();
    let swept = sweep(&fake, &config(), later(3 * DAY));
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(swept.thread_dirs, 0, "{swept:?}");
    assert!(shut.join("repo/.git/HEAD").is_file());
}

/// A removed thread's worktree passed over because the round took as many as it
/// may is left for git, which takes its branch too; one git takes none of goes
/// all the same.
#[test]
fn a_removed_threads_worktree_past_the_limit_is_left_for_git() {
    if !has_git() {
        return;
    }
    let fake = Fake::new("worktrees-removed-limit");
    let mut ids = IdGen::new();
    let repo = repository(&fake, "app");
    let trees = [(); 3].map(|()| fake.worktree_thread(&mut ids, &repo, "", None));
    let (bare, bare_tree) = fake.worktree_thread(&mut ids, &repo, "", None);
    std::fs::remove_file(bare_tree.join(".git")).unwrap();
    for thread in trees.iter().map(|(thread, _)| thread).chain([&bare]) {
        fake.store.defer_worktree_removal(thread).unwrap();
    }
    let one = Config { worktree_reap_limit: 1, ..config() };
    let now = later(5 * AN_HOUR);
    for (round, taken) in [2, 1, 1].into_iter().enumerate() {
        for mode in [SweepMode::DryRun, SweepMode::Apply] {
            let swept = sweep_with_mode(&fake, &one, now, mode);
            assert_eq!((swept.worktrees, swept.errors), (taken, 0), "round {round}, {mode:?}: {swept:?}");
        }
        let left = trees.iter().filter(|(_, tree)| tree.symlink_metadata().is_ok()).count();
        let branches = trees.iter().filter(|(thread, _)| branch_there(&repo, &crate::drive::worktree_branch(thread))).count();
        assert_eq!((left, branches), (2 - round, 2 - round), "one went without its branch");
        assert!(bare_tree.symlink_metadata().is_err());
    }
    assert!(fake.store.deferred_worktree_removals().unwrap().is_empty());
}
