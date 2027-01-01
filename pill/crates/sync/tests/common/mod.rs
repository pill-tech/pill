//! What the tests share: a stand-in for the hub (the real record, filled by
//! its own commands; a small store of pieces; a table of tokens) and a fake
//! client that speaks the frames and checks every rule of them as it reads.

#![allow(dead_code)]

pub mod world;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use pill_proto::client::{
    ClientFrame, CommandFrame, FeedFrame, Have, Hello, Piece, Pieces as PiecesFrame, Rows as RowsFrame,
};
use pill_proto::command::*;
use pill_proto::transcript::EntryBody;
use pill_proto::wire::{ActionDetail, EntryFrame, TurnMark, TurnOutcome};
use pill_proto::*;
use pill_record::{RecordStore, SqliteStore};
use pill_sync::codec::{encode, unpack, CodecError, Packing};
use pill_sync::{Commands, Config, DeviceNotice, Devices, Feed, Fut, Listening, Needs, Pieces, Rows, Since, Who, Whole};
use tokio::net::{TcpSocket, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

pub const START: Millis = 1_794_873_600_000;

// ---------------------------------------------------------------------------
// The record, as the hub would hold it
// ---------------------------------------------------------------------------

struct RecordInner {
    store: Mutex<SqliteStore>,
    rev: watch::Sender<Revision>,
    now: AtomicI64,
    sent: AtomicU64,
    /// With a number, the record says it cannot tell what changed more
    /// than that many revisions ago.
    keeps: Mutex<Option<u64>>,
    wholes: AtomicU64,
    sinces: AtomicU64,
    /// How long each of the hub's reads (`ask`) takes: a Memory answer
    /// written by a harness takes minutes.
    asks_take: Mutex<Duration>,
    /// What the stand-in keeps of each member's sign-ins for Views, by
    /// member, scope key and provider: how each stands, never a value.
    page_auth: Mutex<std::collections::BTreeMap<(MemberId, String, String), pill_proto::PageAuthStatus>>,
    /// What the feed told the rows of terminals' asks, in the order told:
    /// a subscribe as it arrived and as it was answered, and each ask taken
    /// at once.
    terminal_log: Mutex<Vec<String>>,
    /// What is done as a text read aloud is told answered: its line, its
    /// ask, and whether the answer was queued.
    on_answered: Mutex<Option<OnAnswered>>,
    /// How often what changed among the deliverables was asked for.
    deliverables_reads: AtomicU64,
    /// Whether those reads fail.
    deliverables_fail: std::sync::atomic::AtomicBool,
}

type OnAnswered = Box<dyn Fn(u64, u64, bool) + Send + Sync>;

/// The real record behind the traits the feed names.
#[derive(Clone)]
pub struct Record {
    inner: Arc<RecordInner>,
    pub owner: MemberId,
}

/// What a client should hold of the record, by collection.
pub type Copy = [HashMap<RowRef, AnyRow>; 3];

pub fn place(kind: RowKind) -> Option<usize> {
    SyncCollection::ALL.iter().position(|collection| collection.kinds().contains(&kind))
}

impl Record {
    /// What the feed told the rows of terminals' asks, in order.
    pub fn terminal_log(&self) -> Vec<String> {
        self.inner.terminal_log.lock().unwrap().clone()
    }

    /// How often the feed asked what changed among the deliverables.
    pub fn deliverables_reads(&self) -> u64 {
        self.inner.deliverables_reads.load(Ordering::Relaxed)
    }

    /// Makes those reads fail, or answer again.
    pub fn deliverables_fail(&self, fail: bool) {
        self.inner.deliverables_fail.store(fail, Ordering::Relaxed);
    }

    /// Does this as a text read aloud is told answered.
    pub fn on_answered(&self, told: impl Fn(u64, u64, bool) + Send + Sync + 'static) {
        *self.inner.on_answered.lock().unwrap() = Some(Box::new(told));
    }

    /// Makes each of the hub's reads take `delay`.
    pub fn asks_take(&self, delay: Duration) {
        *self.inner.asks_take.lock().unwrap() = delay;
    }

    pub fn new(mut store: SqliteStore) -> Record {
        let owner = store.init("A workspace", "The owner", START).expect("an empty store takes a workspace");
        Record::on(store, owner, START, 0)
    }

    /// The record put back to `copy`, an earlier copy of it, by a rollback,
    /// and put right as the hub's start does it: every revision it reached
    /// since the copy is dead, and it goes on past them.
    pub fn put_back(&self, mut copy: SqliteStore) -> Record {
        let floor = Revision(self.rev().0 + 1);
        copy.record_rollback_rev_gap("r1", copy.revision(), floor, START).expect("the gap is noted");
        Record::on(copy, self.owner.clone(), self.inner.now.load(Ordering::Relaxed), self.inner.sent.load(Ordering::Relaxed))
    }

    fn on(store: SqliteStore, owner: MemberId, now: Millis, sent: u64) -> Record {
        let rev = store.revision();
        Record {
            inner: Arc::new(RecordInner {
                store: Mutex::new(store),
                rev: watch::channel(rev).0,
                now: AtomicI64::new(now),
                sent: AtomicU64::new(sent),
                keeps: Mutex::new(None),
                wholes: AtomicU64::new(0),
                sinces: AtomicU64::new(0),
                asks_take: Mutex::new(Duration::ZERO),
                page_auth: Mutex::new(std::collections::BTreeMap::new()),
                terminal_log: Mutex::new(Vec::new()),
                on_answered: Mutex::new(None),
                deliverables_reads: AtomicU64::new(0),
                deliverables_fail: std::sync::atomic::AtomicBool::new(false),
            }),
            owner,
        }
    }

    pub fn in_memory() -> Record {
        Record::new(SqliteStore::in_memory().expect("an in-memory store opens"))
    }

    pub fn owner(&self) -> Actor {
        Actor::Member { member: self.owner.clone() }
    }

    pub fn rev(&self) -> Revision {
        *self.inner.rev.borrow()
    }

    pub fn keep_only(&self, revisions: Option<u64>) {
        *self.inner.keeps.lock().unwrap() = revisions;
    }

    /// How often the record was read whole, and for changes.
    pub fn reads(&self) -> (u64, u64) {
        (self.inner.wholes.load(Ordering::Relaxed), self.inner.sinces.load(Ordering::Relaxed))
    }

    /// Sets the record's clock: the next command is applied at `at`, each
    /// after it a millisecond later, as from `START`. A test that weighs a
    /// device's clock against the hub's stamps sets it near its own.
    pub fn set_now(&self, at: Millis) {
        self.inner.now.store(at, Ordering::Relaxed);
    }

    pub fn envelope(&self, actor: Actor, command: Command) -> Envelope {
        let n = self.inner.sent.fetch_add(1, Ordering::Relaxed) + 1;
        Envelope::new(format!("t{n}"), actor, command)
    }

    pub fn apply_envelope(&self, envelope: &Envelope) -> Result<Applied, Rejected> {
        let now = self.inner.now.fetch_add(1, Ordering::Relaxed);
        let mut store = self.inner.store.lock().unwrap();
        let result = store.apply(envelope, now);
        let rev = store.revision();
        drop(store);
        self.inner.rev.send_if_modified(|at| {
            let moved = *at != rev;
            *at = rev;
            moved
        });
        result
    }

    /// Moves the record's clock on by `later` and runs the hub's tick there:
    /// what fell due (a board schedule) fires, as the hub's own tick fires it.
    pub fn tick_after(&self, later: Millis) {
        let now = self.inner.now.fetch_add(later + 1, Ordering::Relaxed) + later;
        let mut store = self.inner.store.lock().unwrap();
        store.tick(now).expect("the hub's tick runs");
        let rev = store.revision();
        drop(store);
        self.inner.rev.send_if_modified(|at| {
            let moved = *at != rev;
            *at = rev;
            moved
        });
    }

    pub fn send(&self, actor: Actor, command: Command) -> Result<Applied, Rejected> {
        let envelope = self.envelope(actor, command);
        self.apply_envelope(&envelope)
    }

    /// Many commands under one commit.
    pub fn send_all(&self, actor: Actor, commands: Vec<Command>) -> Vec<Result<Applied, Rejected>> {
        let envelopes: Vec<Envelope> = commands.into_iter().map(|c| self.envelope(actor.clone(), c)).collect();
        let now = self.inner.now.fetch_add(1, Ordering::Relaxed);
        let mut store = self.inner.store.lock().unwrap();
        let results = store.apply_all(&envelopes, now);
        let rev = store.revision();
        drop(store);
        let _ = self.inner.rev.send(rev);
        results
    }

    pub fn ok(&self, actor: Actor, command: Command) -> Applied {
        let name = command.name();
        match self.send(actor, command) {
            Ok(applied) => applied,
            Err(rejected) => panic!("`{name}` was refused: {rejected} ({rejected:?})"),
        }
    }

    /// A project, as the owner makes it. Every project opens on its Project
    /// setup discussion (pill-record's `project_setup.rs` holds that); a
    /// test's world starts with none, as projects did before, so its own
    /// threads are the only ones there.
    pub fn project(&self, name: &str) -> ProjectId {
        let applied = self.ok(
            self.owner(),
            Command::ProjectCreate(ProjectCreate { id: None, name: name.into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None }),
        );
        let setup = applied.events.iter().find(|e| e.kind == EventKind::ProjectCreated).and_then(|e| e.detail["setup_thread"].as_str()).map(|id| id.parse::<ThreadId>().expect("a thread's id"));
        if let Some(thread) = setup {
            self.ok(self.owner(), Command::ThreadRemove(ThreadRemove { thread, only_if_empty: false }));
        }
        made(&applied)
    }

    pub fn outcome(&self, project: &ProjectId, title: &str) -> OutcomeId {
        made(&self.ok(
            self.owner(),
            Command::OutcomeCreate(OutcomeCreate {
                id: None,
                project: project.clone(),
                parent: None,
                title: title.into(),
                rank: None,
            }),
        ))
    }

    pub fn thread(&self, project: Option<&ProjectId>, title: &str) -> ThreadId {
        made(&self.ok(self.owner(), Command::ThreadCreate(new_thread(project, title))))
    }

    /// A discussion with the project's Hive. Hive is every discussion the
    /// member opens in a project; the newest is warmed first.
    pub fn hive(&self, project: &ProjectId, title: &str) -> ThreadId {
        made(&self.ok(self.owner(), Command::ThreadCreate(new_thread(Some(project), title))))
    }

    /// An open item the member holds: owed, and none of Hive's to place,
    /// so filing it opens no check-in thread the counts here would see.
    pub fn item(&self, outcome: &OutcomeId, title: &str) -> ItemId {
        let mut file = item_under(outcome, title);
        if let Some(member) = self.owner().member().cloned() {
            file.holder = Some(Holder::Member { member });
        }
        match self.ok(self.owner(), Command::ItemFile(file)).output {
            Output::Filed { item, .. } => item,
            other => panic!("filing gave {other:?}"),
        }
    }

    pub fn close(&self, item: &ItemId) {
        self.ok(
            self.owner(),
            Command::ItemClose(ItemClose {
                retention_sources: Default::default(),
                item: item.clone(),
                proof: ProofOf::Manual { note: "done".into() },
                version: None,
                epoch: None,
                result: None,
                tags: Vec::new(),
            }),
        );
    }

    /// An ask with one question in words, raised by a thread.
    pub fn ask(&self, thread: &ThreadId, to: Option<&MemberId>, title: &str) -> AskId {
        made(&self.ok(Actor::Thread { thread: thread.clone() }, Command::AskRaise(text_ask(thread, to, title))))
    }

    pub fn rename(&self, thread: &ThreadId, title: &str) {
        self.ok(
            self.owner(),
            Command::ThreadRename(ThreadRename { thread: thread.clone(), title: title.into() }),
        );
    }

    pub fn seen(&self, member: &MemberId, thread: &ThreadId) {
        let rev = self.rev();
        self.ok(
            Actor::Member { member: member.clone() },
            Command::ThreadSeen(ThreadSeen { thread: thread.clone(), rev }),
        );
    }

    /// What a client should hold, and the revision it is as of. Every
    /// device is the one member's, and is sent every row.
    pub fn copy(&self) -> (Revision, Copy) {
        let store = self.inner.store.lock().unwrap();
        let mut copy: Copy = Default::default();
        for (n, collection) in SyncCollection::ALL.iter().enumerate() {
            for change in store.changes_since(*collection, Revision::ZERO).expect("the change feed reads") {
                if let Change::Put { row } = change {
                    copy[n].insert(row.row_ref(), row);
                }
            }
        }
        (store.revision(), copy)
    }

    pub fn find<T: pill_record::Stored>(&self, key: &str) -> Option<T> {
        self.inner.store.lock().unwrap().find::<T>(key).expect("the store reads")
    }
}

impl Rows for Record {
    fn whole(&self, collections: Vec<SyncCollection>) -> Fut<'_, Result<Whole, String>> {
        let inner = self.inner.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                inner.wholes.fetch_add(1, Ordering::Relaxed);
                let store = inner.store.lock().unwrap();
                let mut rows = Vec::new();
                for collection in collections {
                    for change in store.changes_since(collection, Revision::ZERO).map_err(|e| e.to_string())? {
                        if let Change::Put { row } = change {
                            rows.push(row);
                        }
                    }
                }
                Ok(Whole { rev: store.revision(), rows })
            })
            .await
            .map_err(|e| e.to_string())?
        })
    }

    fn since(&self, collections: Vec<SyncCollection>, rev: Revision) -> Fut<'_, Result<Since, String>> {
        let inner = self.inner.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                inner.sinces.fetch_add(1, Ordering::Relaxed);
                let store = inner.store.lock().unwrap();
                if let Some(keeps) = *inner.keeps.lock().unwrap() {
                    if rev.0 + keeps < store.revision().0 {
                        return Ok(Since::TooFar);
                    }
                }
                let mut changes = Vec::new();
                for collection in collections {
                    changes.extend(store.changes_since(collection, rev).map_err(|e| e.to_string())?);
                }
                Ok(Since::Changes { rev: store.revision(), changes })
            })
            .await
            .map_err(|e| e.to_string())?
        })
    }

    fn follow(&self) -> watch::Receiver<Revision> {
        self.inner.rev.subscribe()
    }

    fn rev_gaps(&self) -> Fut<'_, Result<Vec<pill_sync::needs::RevGap>, String>> {
        let gaps = self.inner.store.lock().unwrap().rollback_rev_gaps().map_err(|e| e.to_string());
        Box::pin(async move { Ok(gaps?.into_iter().map(|(restored, floor)| pill_sync::needs::RevGap { restored, floor }).collect()) })
    }

    fn closed_items(&self, project: ProjectId, since: Revision) -> Fut<'_, Result<Whole, String>> {
        let inner = self.inner.clone();
        Box::pin(async move {
            let store = inner.store.lock().unwrap();
            let items = store.closed_items(&project, since).map_err(|e| e.to_string())?;
            Ok(Whole { rev: store.revision(), rows: items.into_iter().map(AnyRow::Item).collect() })
        })
    }

    /// The board's reads, as the hub answers them, so a client's test can
    /// read a board through the feed.
    fn ask(&self, member: MemberId, req: u64, wanted: pill_proto::client::Wanted) -> Fut<'_, Result<FeedFrame, String>> {
        use pill_proto::client::{BoardGot, Got, Wanted};
        let inner = self.inner.clone();
        Box::pin(async move {
            let delay = *inner.asks_take.lock().unwrap();
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            let store = inner.store.lock().unwrap();
            match wanted {
                Wanted::BoardChannels { project } => {
                    let (channels, _) = store.board_channels(&project, None, false).map_err(|e| e.to_string())?;
                    Ok(FeedFrame::Got(Got { req, rev: store.revision(), rows: channels.into_iter().map(|v| AnyRow::BoardChannel(v.channel)).collect() }))
                }
                Wanted::BoardRead { name, args } if name == "board.read" => {
                    let asked: pill_proto::reads::BoardReadArgs = serde_json::from_value(args).map_err(|e| e.to_string())?;
                    let scope = if asked.all { pill_proto::BoardScope::All } else { pill_proto::BoardScope::parse(asked.channel.as_deref().unwrap_or("*"))? };
                    let project = asked.project.clone().ok_or("a project")?;
                    let matcher = store.board_matcher(&project, &pill_proto::Actor::Hub, scope.clone(), &asked.filter, None).map_err(|e| e.to_string())?;
                    let query = pill_record::BoardQuery {
                        project,
                        scope,
                        thread: asked.thread,
                        matcher,
                        after: asked.after,
                        before: asked.before,
                        limit: pill_record::read_limit(asked.limit),
                    };
                    let view = store.board_read(&query).map_err(|e| e.to_string())?;
                    Ok(FeedFrame::BoardGot(BoardGot { req, rev: store.revision(), name, result: serde_json::to_value(&view).unwrap() }))
                }
                Wanted::BoardRead { name, args } if name == "board.list_channels" => {
                    let project = pill_proto::ProjectId::parse(args["project"].as_str().ok_or("a project")?).map_err(|e| e.to_string())?;
                    let member = Actor::Member { member: member.clone() };
                    let (channels, seen) = store.board_channels(&project, Some(&member), false).map_err(|e| e.to_string())?;
                    let head = store.board_head(&project).map_err(|e| e.to_string())?;
                    let result = serde_json::json!({
                        "project": project,
                        "head": head,
                        "channels": channels,
                        "pinned": seen.as_ref().map(|r| r.pinned.clone()).unwrap_or_default(),
                        "muted": seen.as_ref().map(|r| r.muted.clone()).unwrap_or_default(),
                    });
                    Ok(FeedFrame::BoardGot(BoardGot { req, rev: store.revision(), name, result }))
                }
                Wanted::BoardRead { name, args } if name == "board.leases" => {
                    let project = pill_proto::ProjectId::parse(args["project"].as_str().ok_or("a project")?).map_err(|e| e.to_string())?;
                    // Every live claim: the stand-in keeps no clock of its own here.
                    let leases = store.board_leases(&project, None, 0).map_err(|e| e.to_string())?;
                    let result = serde_json::json!({ "project": project, "now": 0, "leases": leases });
                    Ok(FeedFrame::BoardGot(BoardGot { req, rev: store.revision(), name, result }))
                }
                // A project's wiki, as the member reads it, at the stand-in's own clock.
                Wanted::Read { name, args } if name.starts_with("wiki.") => {
                    let actor = Actor::Member { member: member.clone() };
                    let now = inner.now.load(Ordering::Relaxed);
                    let bad = |e: serde_json::Error| e.to_string();
                    let answer = match name.as_str() {
                        "wiki.index" => store.wiki_index(&actor, &serde_json::from_value(args).map_err(bad)?, now),
                        "wiki.read" => store.wiki_read(&actor, &serde_json::from_value(args).map_err(bad)?, now),
                        "wiki.search" => store.wiki_search(&actor, &serde_json::from_value(args).map_err(bad)?, now),
                        "wiki.history" => store.wiki_history(&actor, &serde_json::from_value(args).map_err(bad)?),
                        _ => return Err("this hub does not answer that".into()),
                    }
                    .map_err(|e| e.to_string())?;
                    Ok(FeedFrame::ReadGot(pill_proto::client::ReadGot { req, answer }))
                }
                // The member's own sign-ins for Views, as the hub answers
                // them: how each stands, never a value (the bundle is
                // checked and dropped here; the hub seals it).
                Wanted::SidebarPageAuth { page, scope, provider, action } => {
                    use pill_proto::{PageAuthClientAction, PageAuthStatus};
                    let mut kept = inner.page_auth.lock().unwrap();
                    if let PageAuthClientAction::List = action {
                        let page = page.ok_or("a View's sign-ins name the View")?;
                        let own = pill_proto::PageAuthScope::Page.key(Some(&page))?;
                        let items = kept.iter().filter(|((who, key, _), _)| *who == member && (*key == own || key == pill_proto::PAGE_AUTH_WORKSPACE_KEY)).map(|(_, status)| status.clone()).collect();
                        return Ok(FeedFrame::SidebarPageAuth(pill_proto::client::SidebarPageAuthGot { req, status: None, items }));
                    }
                    pill_proto::page_auth_provider(&provider)?;
                    let key = (member.clone(), scope.key(page.as_ref())?, provider.clone());
                    let version = kept.get(&key).and_then(|s| s.version).unwrap_or(0);
                    let status = match action {
                        PageAuthClientAction::Connect { bundle } => {
                            bundle.validate()?;
                            let status = PageAuthStatus {
                                connected: true,
                                provider: provider.clone(),
                                scope,
                                kind: Some(bundle.kind),
                                account_label: bundle.account_label.clone(),
                                updated_at: Some(inner.now.load(Ordering::Relaxed)),
                                expires_at: bundle.expires_at,
                                expired: false,
                                version: Some(version + 1),
                            };
                            kept.insert(key, status.clone());
                            status
                        }
                        PageAuthClientAction::Disconnect => {
                            kept.remove(&key);
                            PageAuthStatus::none(&provider, scope)
                        }
                        _ => kept.get(&key).cloned().unwrap_or_else(|| PageAuthStatus::none(&provider, scope)),
                    };
                    Ok(FeedFrame::SidebarPageAuth(pill_proto::client::SidebarPageAuthGot { req, status: Some(status), items: Vec::new() }))
                }
                // A terminal's subscribe, answered once the read's delay is
                // over: said in the log as it is.
                Wanted::TerminalSubscribe { node, terminal_id, .. } => {
                    inner.terminal_log.lock().unwrap().push(format!("answered subscribe {req}"));
                    let session = pill_proto::terminal::TerminalSessionInfo {
                        id: terminal_id,
                        node,
                        cwd: "/home/a".into(),
                        shell: "zsh".into(),
                        cols: 80,
                        rows: 24,
                        title: None,
                        program: None,
                        busy: false,
                        exited: false,
                        exit_code: None,
                        created_at: 1,
                        host_replies: true,
                        clipboard_read: false,
                    };
                    Ok(FeedFrame::TerminalSubscribed(pill_proto::terminal::TerminalSubscribed { req, session }))
                }
                Wanted::TtsSpeak { session_id, .. } => Ok(FeedFrame::TtsStarted(pill_proto::client::TtsStarted { req, session_id })),
                _ => Err("this hub does not answer that".into()),
            }
        })
    }

    fn answered(&self, line: u64, req: u64, sent: bool) {
        if let Some(told) = &*self.inner.on_answered.lock().unwrap() {
            told(line, req, sent);
        }
    }

    fn arrived(&self, line: u64, member: &MemberId, req: u64, wanted: &pill_proto::client::Wanted) {
        let _ = (line, member);
        if let pill_proto::client::Wanted::TerminalSubscribe { .. } = wanted {
            self.inner.terminal_log.lock().unwrap().push(format!("arrived subscribe {req}"));
        }
    }

    fn ask_now(&self, line: u64, member: &MemberId, req: u64, wanted: &pill_proto::client::Wanted) -> Option<Result<FeedFrame, String>> {
        use pill_proto::client::Wanted;
        let _ = (line, member);
        let said = match wanted {
            Wanted::TerminalInput { seq, .. } => format!("input {seq}"),
            Wanted::TerminalResize { cols, .. } => format!("resize {cols}"),
            Wanted::TerminalUnsubscribe { .. } => format!("unsubscribe {req}"),
            _ => return None,
        };
        self.inner.terminal_log.lock().unwrap().push(said);
        Some(Ok(FeedFrame::TerminalAck(pill_proto::terminal::TerminalAck { req })))
    }

    fn board_touched(&self, projects: Vec<ProjectId>, since: Revision) -> Fut<'_, Result<Vec<(ProjectId, BoardChannelId)>, String>> {
        let inner = self.inner.clone();
        Box::pin(async move { inner.store.lock().unwrap().board_touched(&projects, since).map_err(|e| e.to_string()) })
    }

    fn board_schedules_touched(&self, projects: Vec<ProjectId>, since: Revision) -> Fut<'_, Result<Vec<ProjectId>, String>> {
        let inner = self.inner.clone();
        Box::pin(async move { inner.store.lock().unwrap().board_schedules_touched(&projects, since).map_err(|e| e.to_string()) })
    }

    fn deliverables_touched(&self, since: Revision) -> Fut<'_, Result<Vec<pill_proto::deliverable::DeliverablesTouched>, String>> {
        let inner = self.inner.clone();
        Box::pin(async move {
            inner.deliverables_reads.fetch_add(1, Ordering::Relaxed);
            if inner.deliverables_fail.load(Ordering::Relaxed) {
                return Err("the record cannot be read now".into());
            }
            inner.store.lock().unwrap().deliverables_touched(since).map_err(|e| e.to_string())
        })
    }

    fn board_changed(&self, project: ProjectId, since: Revision, most: usize) -> Fut<'_, Result<pill_sync::BoardChangedRead, String>> {
        let inner = self.inner.clone();
        Box::pin(async move {
            let store = inner.store.lock().unwrap();
            let (msgs, more) = store.board_changed(&project, since, most).map_err(|e| e.to_string())?;
            let head = store.board_head(&project).map_err(|e| e.to_string())?;
            Ok(pill_sync::BoardChangedRead { rev: store.revision(), msgs, more, head })
        })
    }

    fn board_after(&self, project: ProjectId, after: u64, most: usize) -> Fut<'_, Result<pill_sync::BoardChangedRead, String>> {
        let inner = self.inner.clone();
        Box::pin(async move {
            let store = inner.store.lock().unwrap();
            let query = pill_record::BoardQuery {
                project,
                scope: pill_proto::BoardScope::All,
                thread: None,
                matcher: pill_record::Matcher::everything(),
                after: Some(after),
                before: None,
                limit: most as u32,
            };
            let view = store.board_read(&query).map_err(|e| e.to_string())?;
            Ok(pill_sync::BoardChangedRead { rev: store.revision(), more: view.more, head: view.head, msgs: view.posts })
        })
    }
}

impl Commands for Record {
    fn apply(&self, command: Envelope) -> Fut<'_, Result<Applied, Rejected>> {
        Box::pin(async move { self.apply_envelope(&command) })
    }
}

/// The id of the row a command made.
pub fn made<T: std::str::FromStr>(applied: &Applied) -> T
where
    T::Err: std::fmt::Debug,
{
    match &applied.output {
        Output::Created { row } => row.id.parse().expect("the id is of the kind asked for"),
        Output::Raised { ask } => ask.id.as_str().parse().expect("the id is of the kind asked for"),
        other => panic!("the command made no row: {other:?}"),
    }
}

pub fn new_thread(project: Option<&ProjectId>, title: &str) -> ThreadCreate {
    ThreadCreate {
        target: None,
        id: None,
        project: project.cloned(),
        title: title.into(),
        ask: None,
        role: None,
        model: None,
        harness: None,
        place: None,
        anywhere: false,
        paths: Vec::new(),
        origin: None,
        parent: None,
        outcomes: Vec::new(),
        short_desc: None,
        focus_paths: Vec::new(),
        folder: None,
        effort: None,
        claim_item: None,
        worktree: None,
        claim_lease_ms: None,
        expected_holder_role: None,
        sandbox_image: None,
        first_message: None,
        speed: None,
        source: None,
        handoff: None,
        handoff_post: None,
    }
}

pub fn item_under(outcome: &OutcomeId, title: &str) -> ItemFile {
    ItemFile {
        retention_sources: Default::default(),
        target: None,
        id: None,
        project: None,
        outcome: Some(outcome.clone()),
        thread: None,
        title: title.into(),
        body: String::new(),
        rank: None,
        holder: None,
        closes_on: ClosesOn::Manual,
        waits_on: Vec::new(),
        gate: Vec::new(),
        things: Vec::new(),
        source: None,
        claim: None,
        max_runs: None,
        place: None,
        paths: Vec::new(),
        repo: None,
        auto_dispatch: None,
        lanes: Vec::new(),
        touches: Vec::new(),
    }
}

/// An ask a thread raises, with one question answered in words.
pub fn text_ask(thread: &ThreadId, to: Option<&MemberId>, title: &str) -> AskRaise {
    AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: to.cloned(),
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![NewPart {
            id: Some("p1".into()),
            spec: PartSpec::Text { question: "What should it say?".into(), multiline: false, initial: String::new(), placeholder: String::new() },
            required: true,
            recommended: None,
            on: None,
            blocks: Vec::new(),
            when: None,
        }],
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    }
}

/// A member's answer in words to an ask's one part.
pub fn answer(ask: &AskId, words: &str) -> Command {
    Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.clone(),
        part: "p1".into(),
        value: AnswerValue::Text { text: words.into() },
        through: String::new(),
        note: String::new(),
        expect_rev: None,
    })
}

// ---------------------------------------------------------------------------
// Devices
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
pub struct Tokens {
    known: Arc<Mutex<HashMap<String, MemberId>>>,
    /// Set: a paired token is checked against a record that cannot be
    /// read, and the check fails with this. A token no device holds is
    /// still nobody's.
    unreadable: Arc<Mutex<Option<String>>>,
    /// What lines said of their notifications ([`Told`]).
    notices: Arc<Mutex<Vec<Told>>>,
    /// The devices said to be in use, each time one was.
    seen: Arc<Mutex<Vec<String>>>,
}

/// What one line said of its notifications, as the feed passed it on: the
/// member, the device, the line and what it said.
pub type Told = (MemberId, Option<String>, u64, DeviceNotice);

impl Tokens {
    /// What lines said of their notifications so far, in order.
    pub fn notices(&self) -> Vec<Told> {
        self.notices.lock().unwrap().clone()
    }

    /// How many times a token's device was said to be in use.
    pub fn seen(&self, token: &str) -> usize {
        let device = Tokens::device(token);
        self.seen.lock().unwrap().iter().filter(|seen| **seen == device).count()
    }

    /// Makes a paired token's check fail as a record that cannot be read
    /// just now would (a token no device holds is still nobody's), or
    /// (`None`) work again.
    pub fn unreadable(&self, why: Option<&str>) {
        *self.unreadable.lock().unwrap() = why.map(str::to_owned);
    }

    pub fn pair(&self, token: &str, member: &MemberId) {
        self.known.lock().unwrap().insert(token.into(), member.clone());
    }

    /// The device a token names, as the hub would name it.
    pub fn device(token: &str) -> String {
        format!("dev_{token}")
    }

    /// Takes a device's access away. Returns the device, to tell the feed.
    pub fn revoke(&self, token: &str) -> String {
        self.known.lock().unwrap().remove(token);
        Tokens::device(token)
    }
}

impl Devices for Tokens {
    fn who(&self, token: String) -> Fut<'_, Result<Option<Who>, String>> {
        Box::pin(async move {
            // As the hub does while the devices it holds are current: a
            // token no device holds is nobody's without the record; only
            // one that is a device's is checked against it, and that check
            // is what fails while it cannot be read.
            let Some(member) = self.known.lock().unwrap().get(&token).cloned() else { return Ok(None) };
            if let Some(why) = self.unreadable.lock().unwrap().clone() {
                return Err(why);
            }
            Ok(Some(Who { member, device: Some(Tokens::device(&token)) }))
        })
    }

    fn seen(&self, device: &str) {
        self.seen.lock().unwrap().push(device.to_owned());
    }

    fn notifications(&self, member: MemberId, device: Option<String>, line: u64, frame: DeviceNotice) -> Fut<'_, ()> {
        self.notices.lock().unwrap().push((member, device, line, frame));
        Box::pin(async {})
    }

    /// A secret form's frame, as a hub holding one good link
    /// (`sit_good`) answers it: its spec, then what was kept; any other
    /// token is refused.
    fn secret_intake(&self, frame: pill_proto::vault::SecretIntake) -> Fut<'_, pill_proto::vault::SecretIntakeReply> {
        use pill_proto::vault::{SecretIntake, SecretIntakeKept, SecretIntakeReply, SecretIntakeSpec, SecretKind};
        Box::pin(async move {
            if frame.token() != "sit_good" {
                return SecretIntakeReply::refused("this link has expired or was used");
            }
            match frame {
                SecretIntake::GetSpec { .. } => SecretIntakeReply {
                    ok: true,
                    spec: Some(SecretIntakeSpec {
                        title: "A key".into(),
                        what: "The key for a job".into(),
                        requester: "You".into(),
                        name: "A_KEY".into(),
                        secret_kind: SecretKind::ApiKey,
                        label: None,
                        fields: Vec::new(),
                        scope: None,
                        expires_at: 0,
                        mode: Default::default(),
                        action: None,
                        target: None,
                        amount: None,
                        currency: None,
                        card_save: None,
                        card_label: None,
                        attempts_remaining: None,
                        assistant_name: None,
                        assistant_picture: None,
                        card: None,
                    }),
                    kept: None,
                    error: None,
                },
                SecretIntake::Submit { .. } => SecretIntakeReply {
                    ok: true,
                    spec: None,
                    kept: Some(SecretIntakeKept { name: "A_KEY".into(), kind: SecretKind::ApiKey, label: None, meta: None, unlocked_until: None, denied: false, recovery_key: None }),
                    error: None,
                },
            }
        })
    }
}

// ---------------------------------------------------------------------------
// Pieces
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ThreadPieces {
    all: Vec<Arc<EntryFrame>>,
    arrived: Vec<Instant>,
    listeners: Vec<mpsc::Sender<Arc<EntryFrame>>>,
    rewrites: pill_sync::Rewrites,
}

struct StoreInner {
    threads: Mutex<HashMap<ThreadId, ThreadPieces>>,
    /// A piece can be read this long after it arrived, the way a store
    /// that writes in groups has it.
    written_after: Mutex<Duration>,
    /// Every nth live piece is not passed on, the way a full line drops.
    drop_every: AtomicU64,
    passed: AtomicU64,
    reads: AtomicU64,
    fail_reads: Mutex<u64>,
    /// How many pieces a listener's line holds, and how often one was
    /// asked for.
    room: AtomicU64,
    listens: AtomicU64,
}

/// A small store of pieces behind the trait the feed names.
#[derive(Clone)]
pub struct Store {
    inner: Arc<StoreInner>,
}

impl Default for Store {
    fn default() -> Store {
        Store {
            inner: Arc::new(StoreInner {
                threads: Mutex::new(HashMap::new()),
                written_after: Mutex::new(Duration::ZERO),
                drop_every: AtomicU64::new(0),
                passed: AtomicU64::new(0),
                reads: AtomicU64::new(0),
                fail_reads: Mutex::new(0),
                room: AtomicU64::new(256),
                listens: AtomicU64::new(0),
            }),
        }
    }
}

pub fn text_piece(thread: &ThreadId, seq: u64, block: u64, open: bool, words: &str) -> EntryFrame {
    EntryFrame {
        thread: thread.clone(),
        seq,
        at: START + seq as Millis,
        block,
        open,
        entry: Some(EntryBody::Text { text: words.into() }),
        detail: None,
        turn: None,
        ask: None,
        retract: false,
    }
}

impl Store {
    pub fn written_after(&self, delay: Duration) {
        *self.inner.written_after.lock().unwrap() = delay;
    }

    pub fn drop_every(&self, nth: u64) {
        self.inner.drop_every.store(nth, Ordering::Relaxed);
    }

    pub fn fail_next_reads(&self, n: u64) {
        *self.inner.fail_reads.lock().unwrap() = n;
    }

    pub fn reads(&self) -> u64 {
        self.inner.reads.load(Ordering::Relaxed)
    }

    /// How many pieces a listener's line holds before it is let go.
    pub fn room(&self, pieces: u64) {
        self.inner.room.store(pieces, Ordering::Relaxed);
    }

    pub fn listens(&self) -> u64 {
        self.inner.listens.load(Ordering::Relaxed)
    }

    /// When a piece arrived.
    pub fn arrived_at(&self, thread: &ThreadId, seq: u64) -> Option<Instant> {
        let threads = self.inner.threads.lock().unwrap();
        threads.get(thread).and_then(|thread| thread.arrived.get(seq.checked_sub(1)? as usize)).copied()
    }

    /// An action that ran, as the next piece, with what it was given and
    /// what it returned.
    pub fn act(&self, thread: &ThreadId, block: u64, label: &str, detail: ActionDetail) -> u64 {
        let seq = self.last(thread) + 1;
        self.arrive(EntryFrame {
            thread: thread.clone(),
            seq,
            at: START + seq as Millis,
            block,
            open: false,
            entry: Some(EntryBody::Action {
                label: label.into(),
                state: pill_proto::transcript::ActionState::Done,
                output: None,
                job: None,
                subagent: None,
                category: None, tool_id: None, visibility: None,
                integration: None,
                row_hint: None,
                inner_tools: Vec::new(),
                inner_calls: Vec::new(),
                created_entities: Vec::new(), inner_past: 0, images: Vec::new(),
            }),
            detail: Some(detail),
            turn: None,
            ask: None,
            retract: false,
        });
        seq
    }

    pub fn last(&self, thread: &ThreadId) -> u64 {
        self.inner.threads.lock().unwrap().get(thread).map_or(0, |t| t.all.len() as u64)
    }

    /// A piece arrives: it is kept, and passed on to whoever listens.
    pub fn arrive(&self, piece: EntryFrame) {
        let piece = Arc::new(piece);
        let mut threads = self.inner.threads.lock().unwrap();
        let thread = threads.entry(piece.thread.clone()).or_default();
        assert_eq!(piece.seq, thread.all.len() as u64 + 1, "pieces arrive in order");
        thread.all.push(piece.clone());
        thread.arrived.push(Instant::now());
        let nth = self.inner.drop_every.load(Ordering::Relaxed);
        if nth > 0 && self.inner.passed.fetch_add(1, Ordering::Relaxed) % nth == nth - 1 {
            return;
        }
        // A listener with no room is let go, as the trait says.
        thread.listeners.retain(|listener| listener.try_send(piece.clone()).is_ok());
    }

    /// Writes the text of every piece of a thread over with `words`, as the
    /// hub does when it redacts, and says so.
    pub fn write_over(&self, thread: &ThreadId, words: &str) {
        let mut threads = self.inner.threads.lock().unwrap();
        let thread = threads.entry(thread.clone()).or_default();
        for piece in &mut thread.all {
            if let Some(EntryBody::Text { text }) = &mut Arc::make_mut(piece).entry {
                *text = words.into();
            }
        }
        thread.rewrites.add();
        thread.listeners.clear();
    }

    /// The next piece of a thread: a few words of the block it is in.
    pub fn say(&self, thread: &ThreadId, block: u64, open: bool, words: &str) -> u64 {
        let seq = self.last(thread) + 1;
        self.arrive(text_piece(thread, seq, block, open, words));
        seq
    }

    /// Fills a thread with `count` pieces: blocks of text of `per_block`
    /// pieces each, every block with a turn's start before it.
    pub fn fill(&self, thread: &ThreadId, count: u64, per_block: u64) {
        for _ in 0..count {
            let seq = self.last(thread) + 1;
            let block = (seq - 1) / per_block.max(1) + 1;
            let last_of_block = seq.is_multiple_of(per_block.max(1));
            self.arrive(text_piece(thread, seq, block, !last_of_block, &format!("w{seq} ")));
        }
    }

    /// A turn mark as the next piece.
    pub fn mark(&self, thread: &ThreadId, block: u64, ended: bool) -> u64 {
        let seq = self.last(thread) + 1;
        let turn = match ended {
            false => TurnMark::Started { harness: Some("a harness".into()), model: Some("a model".into()), member: false, grant: None, turn_id: None },
            true => TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None },
        };
        self.arrive(EntryFrame {
            thread: thread.clone(),
            seq,
            at: START + seq as Millis,
            block,
            open: false,
            entry: None,
            detail: None,
            turn: Some(turn),
            ask: None,
            retract: false,
        });
        seq
    }

    /// The text of the pieces numbered above `after` up to `upto`.
    pub fn text(&self, thread: &ThreadId, after: u64, upto: u64) -> String {
        let threads = self.inner.threads.lock().unwrap();
        let Some(thread) = threads.get(thread) else {
            return String::new();
        };
        thread
            .all
            .iter()
            .filter(|piece| piece.seq > after && piece.seq <= upto)
            .filter_map(|piece| match &piece.entry {
                Some(EntryBody::Text { text }) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn readable(&self, thread: &ThreadId) -> Result<Vec<Arc<EntryFrame>>, String> {
        self.inner.reads.fetch_add(1, Ordering::Relaxed);
        {
            let mut failing = self.inner.fail_reads.lock().unwrap();
            if *failing > 0 {
                *failing -= 1;
                return Err("the store could not be read".into());
            }
        }
        let delay = *self.inner.written_after.lock().unwrap();
        let now = Instant::now();
        let threads = self.inner.threads.lock().unwrap();
        Ok(threads
            .get(thread)
            .map(|thread| {
                thread
                    .all
                    .iter()
                    .zip(&thread.arrived)
                    .take_while(|(_, arrived)| now.duration_since(**arrived) >= delay)
                    .map(|(piece, _)| piece.clone())
                    .collect()
            })
            .unwrap_or_default())
    }
}

/// A piece as a read returns it: without what an action was given.
fn bare(piece: &EntryFrame) -> EntryFrame {
    EntryFrame { detail: None, ..piece.clone() }
}

impl Pieces for Store {
    fn after(&self, thread: ThreadId, after: u64, limit: usize) -> Fut<'_, Result<Vec<EntryFrame>, String>> {
        Box::pin(async move {
            // The hub's store binds numbers as `i64`: one above it would be
            // read as negative, so the feed must never pass one.
            if i64::try_from(after).is_err() {
                return Err(format!("piece number {after} is past what a store holds"));
            }
            let written = self.readable(&thread)?;
            Ok(written.iter().filter(|piece| piece.seq > after).take(limit).map(|piece| bare(piece)).collect())
        })
    }

    fn before(&self, thread: ThreadId, before: u64, limit: usize) -> Fut<'_, Result<Vec<EntryFrame>, String>> {
        Box::pin(async move {
            let written = self.readable(&thread)?;
            let below: Vec<&Arc<EntryFrame>> = written.iter().filter(|piece| piece.seq < before).collect();
            let skip = below.len().saturating_sub(limit);
            Ok(below[skip..].iter().map(|piece| bare(piece)).collect())
        })
    }

    fn detail(&self, thread: ThreadId, seq: u64) -> Fut<'_, Result<Option<ActionDetail>, String>> {
        Box::pin(async move {
            let threads = self.inner.threads.lock().unwrap();
            Ok(threads
                .get(&thread)
                .and_then(|thread| thread.all.get(seq.checked_sub(1)? as usize))
                .and_then(|piece| piece.detail.clone()))
        })
    }

    fn live(&self, thread: &ThreadId) -> Listening {
        self.inner.listens.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel(self.inner.room.load(Ordering::Relaxed).max(1) as usize);
        let mut threads = self.inner.threads.lock().unwrap();
        let thread = threads.entry(thread.clone()).or_default();
        thread.listeners.push(tx);
        Listening { last: thread.all.len() as u64, pieces: rx, rewrites: thread.rewrites.now() }
    }
}

// ---------------------------------------------------------------------------
// The hub's side, put together
// ---------------------------------------------------------------------------

pub struct Hub {
    pub record: Record,
    pub store: Store,
    pub tokens: Tokens,
    pub feed: Feed,
    pub addr: SocketAddr,
    accepting: tokio::task::JoinHandle<()>,
}

impl Hub {
    /// A hub over an empty record in memory, with the owner's device
    /// paired under the token `owner`.
    pub async fn start(config: Config) -> Hub {
        Hub::over(Record::in_memory(), Store::default(), Tokens::default(), config, None).await
    }

    /// A hub over what is given. `send_buffer` makes the sockets it
    /// accepts hold little, so a client that does not read is noticed.
    pub async fn over(record: Record, store: Store, tokens: Tokens, config: Config, send_buffer: Option<u32>) -> Hub {
        tokens.pair("owner", &record.owner);
        let needs = Needs {
            rows: Arc::new(record.clone()),
            pieces: Arc::new(store.clone()),
            devices: Arc::new(tokens.clone()),
            commands: Arc::new(record.clone()),
        };
        let feed = Feed::start(config, needs).await.expect("the feed starts");
        let socket = TcpSocket::new_v4().expect("a socket");
        if let Some(size) = send_buffer {
            socket.set_send_buffer_size(size).expect("a send buffer of that size");
        }
        socket.bind("127.0.0.1:0".parse().unwrap()).expect("a free port");
        let listener = socket.listen(1024).expect("the socket listens");
        let addr = listener.local_addr().expect("an address");
        let serving = feed.clone();
        let accepting = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                let _ = stream.set_nodelay(true);
                let feed = serving.clone();
                tokio::spawn(async move { feed.serve(stream).await });
            }
        });
        Hub { record, store, tokens, feed, addr, accepting }
    }

    /// The same record, pieces and tokens behind a feed started afresh,
    /// as after the hub was started again.
    pub async fn again(self, config: Config) -> Hub {
        self.feed.stop();
        self.accepting.abort();
        tokio::time::sleep(Duration::from_millis(50)).await;
        Hub::over(self.record, self.store, self.tokens, config, None).await
    }

    pub fn stop(&self) {
        self.feed.stop();
        self.accepting.abort();
    }

    /// Waits until the feed's own copy is at the record's revision. It
    /// follows the record a batch behind.
    pub async fn level(&self) {
        let end = Instant::now() + Duration::from_secs(30);
        while self.feed.stats().rev < self.record.rev() {
            assert!(Instant::now() < end, "the feed's copy stayed behind the record");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }
}

/// Text with no pattern to it, which does not deflate to nothing.
pub fn noise(seed: u64, len: usize) -> String {
    const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 .";
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            LETTERS[(x >> 32) as usize % LETTERS.len()] as char
        })
        .collect()
}

/// Settings that make the tests quick: batches ten milliseconds apart.
pub fn quick() -> Config {
    Config {
        batch: Duration::from_millis(10),
        warm_every: Duration::from_millis(50),
        choose_every: Duration::from_millis(100),
        fill_wait: Duration::from_millis(5),
        ..Config::default()
    }
}

// ---------------------------------------------------------------------------
// A client
// ---------------------------------------------------------------------------

/// What a client holds of one thread: a run of pieces with no gap.
#[derive(Clone, Debug, Default)]
pub struct Tail {
    /// The number of the piece before the first held.
    pub after: u64,
    pub last: u64,
    pub pieces: Vec<Piece>,
    /// Whether live pieces follow.
    pub live: bool,
    /// How often the run started anew after a hole.
    pub holes: u64,
    /// How often pieces the client already held came again.
    pub repeats: u64,
    /// Frames that brought pieces of this thread.
    pub frames: u64,
}

impl Tail {
    pub fn text(&self) -> String {
        self.pieces
            .iter()
            .filter_map(|piece| match &piece.entry {
                Some(EntryBody::Text { text }) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    /// How many stored pieces the run holds.
    pub fn stored(&self) -> u64 {
        self.last - self.after
    }

    /// Whether the run is whole: each piece follows the one before, from
    /// the piece after `after` to `last`.
    pub fn whole(&self) -> bool {
        let mut at = self.after;
        for piece in &self.pieces {
            if piece.first() != at + 1 || piece.seq < piece.first() {
                return false;
            }
            at = piece.seq;
        }
        at == self.last
    }
}

/// A fake client: it speaks the frames, keeps its own copy as a client
/// would, and notes every rule of the frames it sees broken.
pub struct Client {
    socket: WebSocketStream<TcpStream>,
    pub member: Option<MemberId>,
    pub rows: Copy,
    /// The revisions it would say it has if it dialled again now.
    pub have: Have,
    /// The revision its copy is at.
    pub rev: Revision,
    pub welcomed: Option<pill_proto::client::Welcome>,
    pub caught_up: u64,
    pub behind: u64,
    pub catching: bool,
    pub tails: HashMap<ThreadId, Tail>,
    pub warm: Vec<ThreadId>,
    /// Answers to commands, in the order they came.
    pub answers: Vec<FeedFrame>,
    pub replies: HashMap<u64, FeedFrame>,
    pub failed: Vec<pill_proto::client::Failed>,
    /// Terminals' events, as they came.
    pub terminal_events: Vec<pill_proto::terminal::TerminalEventFrame>,
    pub pongs: Vec<u64>,
    /// Each time a watched message board changed.
    pub boards: Vec<pill_proto::client::BoardChanged>,
    /// Each time the deliverables it watches changed.
    pub deliverables: Vec<pill_proto::client::DeliverablesChanged>,
    /// The board messages pushed, frame by frame, and the gaps told.
    pub board_frames: Vec<pill_proto::client::BoardFrame>,
    pub board_gaps: Vec<pill_proto::client::BoardGap>,
    pub bye: Option<pill_proto::client::Bye>,
    /// Every change to a row it was sent, with whether it came in a
    /// catch-up.
    pub changes: Vec<Change>,
    pub resets: Vec<SyncCollection>,
    /// Frames and bytes read, in all and by kind of frame.
    pub frames: u64,
    pub bytes: u64,
    pub by_kind: BTreeMap<&'static str, (u64, u64)>,
    /// The JSON of the last frame read, as the hub made it: how long.
    pub last_json: usize,
    /// Every rule of the frames it saw broken.
    pub broken: Vec<String>,
    pub keep_changes: bool,
    pub closed: bool,
    /// The WebSocket close the hub sent, if it sent one: its code and reason.
    pub close: Option<(u16, String)>,
    /// It asked for a catch-up in parts.
    pub parts: bool,
    /// The parts of a catch-up it was told were whole, in order, each with
    /// how many changes had come by then.
    pub parts_seen: Vec<(Option<pill_proto::client::Part>, usize, u64)>,
    /// Each count of items in no outcome it was sent, in order: on a
    /// `caught_up` (which part it ended) or on a batch.
    pub other_said: Vec<(OtherOn, BTreeMap<ProjectId, u32>)>,
    /// What those make: how many each project has now, none at zero.
    pub other_items: Option<BTreeMap<ProjectId, u32>>,
    /// The frame count when the first `warm` and the first `pieces` came.
    pub first_warm: Option<u64>,
    /// Each health row it was sent, with when it came.
    pub health: Vec<(Instant, pill_proto::client::Health)>,
    pub first_pieces: Option<u64>,
    /// Threads whose row it holds cut to what a list draws.
    pub slim: HashSet<RowRef>,
    pings: u64,
}

/// The frame a client was told counts of items in no outcome on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OtherOn {
    CaughtUp(Option<pill_proto::client::Part>),
    Batch,
}

/// A row as a catch-up in parts sends it: a thread cut to what a list
/// draws, anything else as it is.
pub fn cut(row: &AnyRow) -> AnyRow {
    if row.kind() != RowKind::Thread {
        return row.clone();
    }
    let mut value = serde_json::to_value(row).unwrap();
    if let Some(fields) = value.get_mut("row").and_then(|r| r.as_object_mut()) {
        fields.retain(|field, _| pill_proto::client::SLIM_THREAD.contains(&field.as_str()));
    }
    serde_json::from_value(value).expect("a cut thread row reads as a thread")
}

pub fn kind_of(frame: &FeedFrame) -> &'static str {
    match frame {
        FeedFrame::Welcome(_) => "welcome",
        FeedFrame::Rows(rows) if rows.to.is_some() => "rows",
        FeedFrame::Rows(_) => "rows (catch-up)",
        FeedFrame::CaughtUp(_) => "caught_up",
        FeedFrame::Behind(_) => "behind",
        FeedFrame::Done(_) => "done",
        FeedFrame::Refused(_) => "refused",
        FeedFrame::Pieces(_) => "pieces",
        FeedFrame::Piece(_) => "piece",
        FeedFrame::Warm(_) => "warm",
        FeedFrame::Detail(_) => "detail",
        FeedFrame::Got(_) => "got",
        FeedFrame::Files(_) => "files",
        FeedFrame::PageRead(_) => "page_read",
        FeedFrame::PictureRead(_) => "picture_read",
        FeedFrame::Settings(_) => "settings",
        FeedFrame::Failed(_) => "failed",
        FeedFrame::Pong(_) => "pong",
        FeedFrame::Bye(_) => "bye",
        FeedFrame::Health(_) => "health",
        FeedFrame::SignInLink(_) => "sign_in_link",
        FeedFrame::OauthCapture(_) => "oauth_capture",
        FeedFrame::SidebarPageStoreChanged(_) => "sidebar_page_store_changed",
        FeedFrame::ViewContractChanged(_) => "view_contract_changed",
        FeedFrame::SidebarPageAuth(_) => "sidebar_page_auth",
        FeedFrame::SidebarPageAuthChanged(_) => "sidebar_page_auth_changed",
        FeedFrame::ThreadsPage(_) => "threads_page",
        FeedFrame::NoticesPage(_) => "notices_page",
        FeedFrame::ItemsPage(_) => "items_page",
        FeedFrame::SecretIntakeReply(_) => "secret_intake_reply",
        FeedFrame::Found(_) => "found",
        FeedFrame::Changes(_) => "changes",
        FeedFrame::SinceSeen(_) => "since_seen",
        FeedFrame::ChannelSent(_) => "channel_sent",
        FeedFrame::BoardGot(_) => "board_got",
        FeedFrame::BoardFrame(_) => "board_frame",
        FeedFrame::BoardGap(_) => "board_gap",
        FeedFrame::DictationResult(_) => "dictation_result",
        FeedFrame::DictationStatus(_) => "dictation_status",
        FeedFrame::TtsStatus(_) => "tts_status",
        FeedFrame::TtsStarted(_) => "tts_started",
        FeedFrame::TtsChunk(_) => "tts_chunk",
        FeedFrame::TtsEnd(_) => "tts_end",
        FeedFrame::TtsError(_) => "tts_error",
        FeedFrame::HarnessSignIn(_) => "harness_sign_in",
        FeedFrame::HarnessUpdates(_) => "harness_updates",
        FeedFrame::Board(_) => "board",
        FeedFrame::Deliverables(_) => "deliverables",
        FeedFrame::Providers(_) => "providers",
        FeedFrame::Paired(_) => "paired",
        FeedFrame::PairWaiting(_) => "pair_waiting",
        FeedFrame::DeviceChallenge(_) => "device_challenge",
        FeedFrame::DeviceKeyKept(_) => "device_key_kept",
        FeedFrame::ReadGot(_) => "read_got",
        FeedFrame::UsageDashboard(_) => "usage_dashboard",
        FeedFrame::UsageTick(_) => "usage_tick",
        FeedFrame::UsageSettings(_) => "usage_settings",
        FeedFrame::CuaPip(_) => "cua_pip",
        FeedFrame::LiveScreenHeld(_) => "live_screen_held",
        FeedFrame::VerificationRequired(_) => "verification_required",
        FeedFrame::VerificationCleared(_) => "verification_cleared",
        FeedFrame::IntegrationPip(_) => "integration_pip",
        FeedFrame::IntegrationSessionFrames(_) => "integration_session_frames",
        FeedFrame::IntegrationSessionLiveUrl(_) => "integration_session_live_url",
        FeedFrame::Notify(_) => "notify",
        FeedFrame::NotifyDismiss(_) => "notify_dismiss",
        FeedFrame::TerminalOpened(_) => "terminal_opened",
        FeedFrame::TerminalListed(_) => "terminal_listed",
        FeedFrame::TerminalSubscribed(_) => "terminal_subscribed",
        FeedFrame::TerminalStatus(_) => "terminal_status",
        FeedFrame::TerminalAck(_) => "terminal_ack",
        FeedFrame::TerminalEvent(_) => "terminal_event",
        FeedFrame::TerminalClipboard(_) => "terminal_clipboard",
        FeedFrame::Unknown => "unknown",
    }
}

pub fn hello(token: &str) -> Hello {
    Hello { token: token.into(), ..Hello::default() }
}

impl Client {
    /// Dials and says hello. `receive_buffer` makes the socket hold
    /// little.
    pub async fn dial_with(addr: SocketAddr, hello: Hello, receive_buffer: Option<u32>) -> Client {
        let socket = TcpSocket::new_v4().expect("a socket");
        if let Some(size) = receive_buffer {
            socket.set_recv_buffer_size(size).expect("a receive buffer of that size");
        }
        let stream = socket.connect(addr).await.expect("the hub takes the connection");
        let _ = stream.set_nodelay(true);
        let (socket, _) =
            tokio_tungstenite::client_async(format!("ws://{addr}/"), stream).await.expect("the WebSocket opens");
        let have = hello.have;
        let parts = hello.parts;
        let mut client = Client {
            socket,
            member: None,
            rows: Default::default(),
            have,
            rev: have.core.min(have.open).min(have.threads),
            welcomed: None,
            caught_up: 0,
            behind: 0,
            catching: true,
            tails: HashMap::new(),
            warm: Vec::new(),
            answers: Vec::new(),
            replies: HashMap::new(),
            failed: Vec::new(),
            terminal_events: Vec::new(),
            pongs: Vec::new(),
            boards: Vec::new(),
            deliverables: Vec::new(),
            board_frames: Vec::new(),
            board_gaps: Vec::new(),
            bye: None,
            changes: Vec::new(),
            resets: Vec::new(),
            frames: 0,
            bytes: 0,
            by_kind: BTreeMap::new(),
            last_json: 0,
            broken: Vec::new(),
            keep_changes: true,
            closed: false,
            close: None,
            parts,
            parts_seen: Vec::new(),
            other_said: Vec::new(),
            other_items: None,
            first_warm: None,
            health: Vec::new(),
            first_pieces: None,
            slim: HashSet::new(),
            pings: 0,
        };
        client.send(ClientFrame::Hello(hello)).await;
        client
    }

    pub async fn dial(addr: SocketAddr, hello: Hello) -> Client {
        Client::dial_with(addr, hello, None).await
    }

    /// Dials again with what this client holds, as after a dropped
    /// connection: its rows, its revisions, and the last piece of each
    /// thread it holds.
    pub async fn redial(self, addr: SocketAddr, token: &str) -> Client {
        let hello = Hello {
            token: token.into(),
            have: self.have,
            project: None,
            tails: self.tails.iter().map(|(thread, tail)| (thread.clone(), tail.last)).collect(),
            parts: self.parts,
            ..Hello::default()
        };
        let mut next = Client::dial(addr, hello).await;
        next.rows = self.rows;
        next.tails = self.tails;
        for tail in next.tails.values_mut() {
            tail.live = false;
        }
        next
    }

    pub async fn send(&mut self, frame: ClientFrame) {
        let message = encode(&frame, Packing::default());
        let _ = self.socket.send(Message::Binary(message.to_vec())).await;
    }

    pub async fn send_raw(&mut self, message: Message) {
        let _ = self.socket.send(message).await;
    }

    pub async fn command(&mut self, id: &str, command: &Command) {
        let json = serde_json::to_value(command).expect("a command is data");
        self.send(ClientFrame::Cmd(CommandFrame {
            id: id.into(),
            name: json["name"].as_str().unwrap_or_default().into(),
            args: json["args"].clone(),
            expect: Vec::new(),
            raw: None,
        }))
        .await;
    }

    /// Reads one frame and takes it in. `None` when none came in time or
    /// the connection ended.
    pub async fn next(&mut self, within: Duration) -> Option<FeedFrame> {
        loop {
            let message = match tokio::time::timeout(within, self.socket.next()).await {
                Ok(Some(Ok(message))) => message,
                Ok(Some(Err(_))) | Ok(None) => {
                    self.closed = true;
                    return None;
                }
                Err(_) => return None,
            };
            let bytes = match message {
                Message::Binary(bytes) => bytes,
                Message::Close(frame) => {
                    self.close = frame.map(|frame| (u16::from(frame.code), frame.reason.to_string()));
                    self.closed = true;
                    return None;
                }
                _ => continue,
            };
            let read = unpack(&bytes, 256 << 20).and_then(|json| {
                self.last_json = json.len();
                Ok::<FeedFrame, CodecError>(serde_json::from_slice(&json)?)
            });
            let frame = match read {
                Ok(frame) => frame,
                Err(why) => {
                    self.broken.push(format!("a message did not read: {why}"));
                    continue;
                }
            };
            self.frames += 1;
            self.bytes += bytes.len() as u64;
            let by_kind = self.by_kind.entry(kind_of(&frame)).or_default();
            by_kind.0 += 1;
            by_kind.1 += bytes.len() as u64;
            self.take(&frame);
            return Some(frame);
        }
    }

    /// Reads until `done` says so. False if it did not within `within`.
    pub async fn until(&mut self, within: Duration, mut done: impl FnMut(&Client) -> bool) -> bool {
        let end = Instant::now() + within;
        loop {
            if done(self) {
                return true;
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || self.closed {
                return false;
            }
            self.next(left).await;
        }
    }

    /// Reads until the next `caught_up`.
    pub async fn catch_up(&mut self) -> Revision {
        let before = self.caught_up;
        assert!(
            self.until(Duration::from_secs(60), |client| client.caught_up > before).await,
            "no caught_up came (bye: {:?}, broken: {:?})",
            self.bye,
            self.broken
        );
        self.rev
    }

    /// Reads until the copy is at `rev` or later.
    pub async fn reach(&mut self, rev: Revision) {
        assert!(
            self.until(Duration::from_secs(30), |client| !client.catching && client.rev >= rev).await,
            "the copy stayed at {} and did not reach {rev} (broken: {:?})",
            self.rev,
            self.broken
        );
    }

    /// Reads whatever comes for `time`.
    pub async fn read_for(&mut self, time: Duration) {
        self.until(time, |_| false).await;
    }

    fn take(&mut self, frame: &FeedFrame) {
        match frame {
            FeedFrame::Welcome(welcome) => {
                self.member = Some(welcome.member.clone());
                self.welcomed = Some(welcome.clone());
            }
            FeedFrame::Rows(rows) => {
                if let Some(counts) = &rows.other_items {
                    self.other_said.push((OtherOn::Batch, counts.clone()));
                    match &mut self.other_items {
                        Some(held) => {
                            held.extend(counts.clone());
                            held.retain(|_, count| *count > 0);
                        }
                        None => self.broken.push("counts came on a batch before any catch-up said them all".into()),
                    }
                    if rows.to.is_none() {
                        self.broken.push("counts came on a catch-up's rows".into());
                    }
                }
                self.take_rows(rows)
            }
            FeedFrame::CaughtUp(caught_up) => {
                // A collection taken afresh counts as held from nothing: a
                // client that had rows of another record goes back.
                let had = self.have.core.min(self.have.open).min(self.have.threads);
                if caught_up.rev < had {
                    self.broken.push(format!("caught up at {} with the copy at {had}", caught_up.rev));
                }
                self.parts_seen.push((caught_up.part, self.changes.len(), self.frames));
                if let Some(counts) = &caught_up.other_items {
                    self.other_said.push((OtherOn::CaughtUp(caught_up.part), counts.clone()));
                    self.other_items = Some(counts.clone());
                }
                if !self.parts && caught_up.part.is_some() {
                    self.broken.push("a part of a catch-up came to a client that asked for it whole".into());
                }
                use pill_proto::client::Part;
                match caught_up.part {
                    Some(Part::Core) => self.have.core = caught_up.rev,
                    Some(Part::Threads) => self.have.threads = caught_up.rev,
                    Some(Part::First) => {}
                    None => {
                        self.rev = caught_up.rev;
                        self.have = Have::all(caught_up.rev);
                        self.caught_up += 1;
                        self.catching = false;
                    }
                }
            }
            FeedFrame::Behind(_) => {
                self.behind += 1;
                self.catching = true;
            }
            FeedFrame::Done(_) | FeedFrame::Refused(_) => self.answers.push(frame.clone()),
            FeedFrame::Pieces(pieces) => match pieces.req {
                Some(req) => {
                    self.check_run(pieces);
                    self.replies.insert(req, frame.clone());
                }
                None => {
                    self.first_pieces.get_or_insert(self.frames);
                    self.take_pieces(pieces)
                }
            },
            FeedFrame::Piece(one) => {
                let tail = self.tails.entry(one.thread.clone()).or_default();
                tail.frames += 1;
                if !tail.live {
                    self.broken.push(format!("{}: piece {} came for a thread that is not open", one.thread, one.p.seq));
                }
                if one.p.first() != tail.last + 1 || one.p.seq != tail.last + 1 {
                    self.broken.push(format!(
                        "{}: piece {} came after piece {}",
                        one.thread, one.p.seq, tail.last
                    ));
                }
                tail.last = one.p.seq;
                tail.pieces.push(one.p.clone());
            }
            FeedFrame::Health(health) => self.health.push((Instant::now(), health.row.clone())),
            FeedFrame::Warm(warm) => {
                self.first_warm.get_or_insert(self.frames);
                self.warm = warm.threads.clone();
            }
            FeedFrame::Detail(detail) => {
                self.replies.insert(detail.req, frame.clone());
            }
            FeedFrame::Got(got) => {
                self.replies.insert(got.req, frame.clone());
            }
            FeedFrame::Files(files) => {
                self.replies.insert(files.req, frame.clone());
            }
            FeedFrame::PageRead(read) => {
                self.replies.insert(read.req, frame.clone());
            }
            FeedFrame::PictureRead(read) => {
                self.replies.insert(read.req, frame.clone());
            }
            FeedFrame::Settings(got) => {
                self.replies.insert(got.req, frame.clone());
            }
            FeedFrame::Found(pill_proto::client::FoundGot { req, .. })
            | FeedFrame::Changes(pill_proto::client::ChangesGot { req, .. })
            | FeedFrame::SinceSeen(pill_proto::client::SinceSeenGot { req, .. })
            | FeedFrame::ChannelSent(pill_proto::client::ChannelSentGot { req, .. })
            | FeedFrame::BoardGot(pill_proto::client::BoardGot { req, .. })
            | FeedFrame::Providers(pill_proto::client::ProvidersGot { req, .. })
            | FeedFrame::ReadGot(pill_proto::client::ReadGot { req, .. })
            | FeedFrame::UsageDashboard(pill_proto::usage::UsageDashboardGot { req, .. })
            | FeedFrame::UsageSettings(pill_proto::usage::UsageSettingsGot { req, .. })
            | FeedFrame::DictationResult(pill_proto::client::DictationResultGot { req, .. })
            | FeedFrame::DictationStatus(pill_proto::client::DictationStatusGot { req, .. })
            | FeedFrame::TtsStatus(pill_proto::client::TtsStatusGot { req, .. })
            | FeedFrame::TtsStarted(pill_proto::client::TtsStarted { req, .. })
            | FeedFrame::HarnessSignIn(pill_proto::client::HarnessSignInGot { req, .. })
            | FeedFrame::HarnessUpdates(pill_proto::client::HarnessUpdatesGot { req, .. })
            | FeedFrame::SidebarPageAuth(pill_proto::client::SidebarPageAuthGot { req, .. })
            | FeedFrame::IntegrationSessionFrames(pill_proto::IntegrationSessionFramesGot { req, .. })
            | FeedFrame::TerminalOpened(pill_proto::terminal::TerminalOpened { req, .. })
            | FeedFrame::TerminalListed(pill_proto::terminal::TerminalListed { req, .. })
            | FeedFrame::TerminalSubscribed(pill_proto::terminal::TerminalSubscribed { req, .. })
            | FeedFrame::TerminalStatus(pill_proto::terminal::TerminalStatusGot { req, .. })
            | FeedFrame::TerminalClipboard(pill_proto::terminal::TerminalClipboardGot { req, .. })
            | FeedFrame::TerminalAck(pill_proto::terminal::TerminalAck { req }) => {
                self.replies.insert(*req, frame.clone());
            }
            FeedFrame::TerminalEvent(event) => self.terminal_events.push(event.clone()),
            // A spoken session that never began answers its request.
            FeedFrame::TtsError(pill_proto::client::TtsError { req: Some(req), .. }) => {
                self.replies.insert(*req, frame.clone());
            }
            FeedFrame::UsageTick(_) | FeedFrame::CuaPip(_) | FeedFrame::LiveScreenHeld(_) | FeedFrame::IntegrationPip(_) | FeedFrame::IntegrationSessionLiveUrl(_) | FeedFrame::VerificationRequired(_) | FeedFrame::VerificationCleared(_) | FeedFrame::TtsChunk(_) | FeedFrame::TtsEnd(_) | FeedFrame::TtsError(_) => {}
            FeedFrame::Board(changed) => self.boards.push(changed.clone()),
            FeedFrame::Deliverables(changed) => self.deliverables.push(changed.clone()),
            FeedFrame::BoardFrame(pushed) => self.board_frames.push(pushed.clone()),
            FeedFrame::BoardGap(gap) => self.board_gaps.push(gap.clone()),
            FeedFrame::Failed(failed) => {
                self.failed.push(failed.clone());
                if failed.req != 0 {
                    self.replies.insert(failed.req, frame.clone());
                }
            }
            FeedFrame::ThreadsPage(page) | FeedFrame::NoticesPage(page) | FeedFrame::ItemsPage(page) => {
                self.replies.insert(page.req, frame.clone());
            }
            FeedFrame::Pong(pong) => self.pongs.push(pong.n),
            FeedFrame::Bye(bye) => self.bye = Some(bye.clone()),
            FeedFrame::SignInLink(_) | FeedFrame::OauthCapture(_) | FeedFrame::Paired(_) | FeedFrame::PairWaiting(_) | FeedFrame::DeviceChallenge(_) | FeedFrame::DeviceKeyKept(_) | FeedFrame::Notify(_) | FeedFrame::NotifyDismiss(_) | FeedFrame::SidebarPageStoreChanged(_) | FeedFrame::ViewContractChanged(_) | FeedFrame::SidebarPageAuthChanged(_) | FeedFrame::SecretIntakeReply(_) | FeedFrame::Unknown => {}
        }
    }

    fn take_rows(&mut self, rows: &RowsFrame) {
        match (rows.from, rows.to) {
            (Some(from), Some(to)) => {
                if self.catching {
                    self.broken.push(format!("a batch to {to} came in the middle of a catch-up"));
                }
                // Each batch starts where the one before, or the catch-up,
                // ended.
                if from != self.rev {
                    self.broken.push(format!("a batch from {from} came with the copy at {}", self.rev));
                }
                if to < from {
                    self.broken.push(format!("a batch from {from} to {to}"));
                }
                if !rows.reset.is_empty() {
                    self.broken.push("a batch empties a collection".into());
                }
                self.apply(rows);
                self.rev = to;
                self.have = Have::all(to);
            }
            (None, None) => {
                if !self.catching {
                    self.broken.push("part of a catch-up came outside one".into());
                }
                // A collection being taken afresh counts as not held until
                // the catch-up ends.
                for collection in &rows.reset {
                    self.have.set(*collection, Revision::ZERO);
                }
                self.apply(rows);
            }
            other => self.broken.push(format!("a rows frame with {other:?}")),
        }
    }

    fn apply(&mut self, rows: &RowsFrame) {
        for collection in &rows.reset {
            let n = SyncCollection::ALL.iter().position(|c| c == collection).unwrap_or(0);
            self.rows[n].clear();
            if *collection == SyncCollection::Threads {
                self.slim.clear();
            }
            self.resets.push(*collection);
        }
        for change in &rows.changes {
            let key = change.row_ref();
            let Some(n) = place(key.kind) else {
                self.broken.push(format!("{key} is of no collection"));
                continue;
            };
            if rows.slim && !self.parts {
                self.broken.push("slim rows came to a client that asked for whole ones".into());
            }
            match change {
                Change::Put { row } => {
                    if rows.slim && key.kind == RowKind::Thread {
                        self.slim.insert(key.clone());
                    } else {
                        self.slim.remove(&key);
                    }
                    self.rows[n].insert(key, row.clone());
                }
                Change::Gone { .. } => {
                    self.slim.remove(&key);
                    self.rows[n].remove(&key);
                }
            }
            if self.keep_changes {
                self.changes.push(change.clone());
            }
        }
    }

    /// Whether a run of pieces holds every stored piece it says it does.
    fn check_run(&mut self, run: &PiecesFrame) {
        let mut last = run.after;
        for piece in &run.pieces {
            if piece.first() != last + 1 || piece.seq < piece.first() {
                self.broken.push(format!(
                    "{}: a run after {} has piece {}..{} after {last}",
                    run.thread,
                    run.after,
                    piece.first(),
                    piece.seq
                ));
            }
            last = piece.seq;
        }
    }

    fn take_pieces(&mut self, run: &PiecesFrame) {
        self.check_run(run);
        let last = run.pieces.last().map_or(run.after, |piece| piece.seq);
        let tail = self.tails.entry(run.thread.clone()).or_default();
        tail.frames += 1;
        if run.after != tail.last {
            // What the client held does not join what came: the run starts
            // anew. Either pieces are missing between the two, or some
            // came again.
            if tail.last != 0 && run.after > tail.last {
                tail.holes += 1;
            }
            if run.after < tail.last {
                tail.repeats += 1;
            }
            tail.after = run.after;
            tail.pieces.clear();
        }
        tail.pieces.extend(run.pieces.iter().cloned());
        tail.last = last;
        tail.live = run.live;
    }

    /// Asserts the copy is exactly what the record holds.
    pub fn assert_holds(&self, record: &Record) {
        assert!(self.member.is_some(), "the client was welcomed");
        let (rev, expected) = record.copy();
        assert_eq!(self.rev, rev, "the copy is at {} and the record at {rev}", self.rev);
        for (n, collection) in SyncCollection::ALL.iter().enumerate() {
            for (key, row) in &expected[n] {
                match self.rows[n].get(key) {
                    None => panic!("the client lacks {key} in {collection:?} at revision {rev}"),
                    Some(mine) if self.slim.contains(key) => {
                        assert_eq!(mine, &cut(row), "the client has an old {key} in {collection:?} at {rev} (cut)")
                    }
                    Some(mine) => assert_eq!(mine, row, "the client has an old {key} in {collection:?} at {rev}"),
                }
            }
            for key in self.rows[n].keys() {
                assert!(
                    expected[n].contains_key(key),
                    "the client still has {key} in {collection:?} at revision {rev}; the record does not"
                );
            }
        }
        assert!(self.broken.is_empty(), "rules of the frames were broken: {:?}", self.broken);
    }

    pub fn held(&self) -> usize {
        self.rows.iter().map(|rows| rows.len()).sum()
    }

    /// The last piece held of a thread.
    pub fn last_of(&self, thread: &ThreadId) -> u64 {
        self.tails.get(thread).map_or(0, |tail| tail.last)
    }

    /// Waits until the feed has acted on everything sent so far: a ping,
    /// and its answer.
    pub async fn settle(&mut self) {
        self.pings += 1;
        let n = 1_000_000 + self.pings;
        self.send(ClientFrame::Ping(pill_proto::client::Ping { n })).await;
        assert!(self.until(Duration::from_secs(20), |client| client.pongs.contains(&n)).await, "no pong came");
    }

    pub async fn open(&mut self, thread: &ThreadId, have: u64) {
        self.send(ClientFrame::Open(pill_proto::client::OpenThread { thread: thread.clone(), have })).await;
    }

    pub async fn close(&mut self, thread: &ThreadId) {
        self.send(ClientFrame::Close(pill_proto::client::CloseThread { thread: thread.clone() })).await;
    }

    /// Reads until the last piece held of a thread is `seq` or later.
    pub async fn reach_piece(&mut self, thread: &ThreadId, seq: u64) {
        assert!(
            self.until(Duration::from_secs(30), |client| client.last_of(thread) >= seq).await,
            "{thread} stayed at piece {} and did not reach {seq} (broken: {:?}, failed: {:?})",
            self.last_of(thread),
            self.broken,
            self.failed
        );
    }

    pub fn tail(&self, thread: &ThreadId) -> Tail {
        self.tails.get(thread).cloned().unwrap_or_default()
    }
}
