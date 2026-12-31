//! A record played for the feed's tests: rows put as given, so a thread
//! can be any kind of thread (a hidden check-in, a dispatched worker, a
//! pinned discussion) without the commands that make each; a hub over it;
//! and the rows. Shared by the working-set tests and the scale measure
//! (`working_set_scale.rs`, which also runs on older trees for a baseline).

#![allow(dead_code)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::common::*;
use pill_proto::*;
use pill_sync::{Commands, Config, Feed, Fut, Needs, Rows, Since, Whole};
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::watch;

// ---------------------------------------------------------------------------
// The record, played
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct Played {
    pub rev: u64,
    /// The last change to each row.
    pub last: HashMap<RowRef, Change>,
}

#[derive(Clone)]
pub struct Synth {
    pub state: Arc<Mutex<Played>>,
    pub rev: Arc<watch::Sender<Revision>>,
}

pub fn collection_of(kind: RowKind) -> Option<SyncCollection> {
    SyncCollection::ALL.into_iter().find(|c| c.kinds().contains(&kind))
}

impl Synth {
    pub fn new() -> Synth {
        Synth { state: Arc::new(Mutex::new(Played { rev: 10, last: HashMap::new() })), rev: Arc::new(watch::channel(Revision(10)).0) }
    }

    pub fn rev(&self) -> Revision {
        Revision(self.state.lock().unwrap().rev)
    }

    /// Puts rows, each at its own revision (`rev` set here), one commit.
    pub fn put_all(&self, rows: Vec<Value>) {
        let mut state = self.state.lock().unwrap();
        for (kind, mut json) in rows.into_iter().map(|row| (kind_of_json(&row), row)) {
            state.rev += 1;
            json["rev"] = json!(state.rev);
            if json.get("created_rev").is_none_or(Value::is_null) || json["created_rev"] == json!(0) {
                json["created_rev"] = json!(state.rev);
            }
            let mut json = json;
            json.as_object_mut().unwrap().remove("__kind");
            let row = AnyRow::from_json(kind, &json.to_string()).unwrap_or_else(|e| panic!("{kind:?} {json}: {e}"));
            state.last.insert(row.row_ref(), Change::Put { row });
        }
        let rev = Revision(state.rev);
        drop(state);
        self.rev.send_replace(rev);
    }

    pub fn put(&self, row: Value) {
        self.put_all(vec![row]);
    }

    /// A row leaves its collection.
    pub fn gone(&self, row: RowRef) {
        let mut state = self.state.lock().unwrap();
        state.rev += 1;
        let rev = Revision(state.rev);
        state.last.insert(row.clone(), Change::Gone { row, rev });
        drop(state);
        self.rev.send_replace(rev);
    }

    /// The revision moves on this far with nothing a client holds changed
    /// (what the record does for rows no client holds).
    pub fn idle(&self, revisions: u64) {
        let mut state = self.state.lock().unwrap();
        state.rev += revisions;
        let rev = Revision(state.rev);
        drop(state);
        self.rev.send_replace(rev);
    }

    /// Every row as it is now.
    pub fn all(&self) -> Vec<AnyRow> {
        self.state.lock().unwrap().last.values().filter_map(|c| if let Change::Put { row } = c { Some(row.clone()) } else { None }).collect()
    }
}

pub fn kind_of_json(row: &Value) -> RowKind {
    serde_json::from_value(row["__kind"].clone()).expect("a row says its kind")
}

impl Rows for Synth {
    fn whole(&self, collections: Vec<SyncCollection>) -> Fut<'_, Result<Whole, String>> {
        let state = self.state.lock().unwrap();
        let rows = state
            .last
            .values()
            .filter_map(|c| match c {
                Change::Put { row } if collection_of(row.kind()).is_some_and(|c| collections.contains(&c)) => Some(row.clone()),
                _ => None,
            })
            .collect();
        let whole = Whole { rev: Revision(state.rev), rows };
        Box::pin(async move { Ok(whole) })
    }

    fn since(&self, collections: Vec<SyncCollection>, rev: Revision) -> Fut<'_, Result<Since, String>> {
        let state = self.state.lock().unwrap();
        let mut changes: Vec<Change> = state
            .last
            .values()
            .filter(|c| c.rev() > rev && collection_of(c.row_ref().kind).is_some_and(|c| collections.contains(&c)))
            .cloned()
            .collect();
        changes.sort_by_key(|c| c.rev());
        let since = Since::Changes { rev: Revision(state.rev), changes };
        Box::pin(async move { Ok(since) })
    }

    fn follow(&self) -> watch::Receiver<Revision> {
        self.rev.subscribe()
    }

    fn closed_items(&self, _project: ProjectId, _since: Revision) -> Fut<'_, Result<Whole, String>> {
        let rev = self.rev();
        Box::pin(async move { Ok(Whole { rev, rows: Vec::new() }) })
    }
}

impl Commands for Synth {
    fn apply(&self, _command: Envelope) -> Fut<'_, Result<Applied, Rejected>> {
        Box::pin(async { Err(Rejected::NotAllowed { reason: "this record is played".into() }) })
    }
}

pub struct SynthHub {
    pub synth: Synth,
    pub feed: Feed,
    /// The paired devices, `owner` the first's: more may be paired.
    pub tokens: Tokens,
    pub addr: SocketAddr,
    pub accepting: tokio::task::JoinHandle<()>,
}

impl SynthHub {
    pub async fn start(synth: Synth, member: &MemberId, config: Config, send_buffer: Option<u32>) -> SynthHub {
        let tokens = Tokens::default();
        tokens.pair("owner", member);
        let needs = Needs { rows: Arc::new(synth.clone()), pieces: Arc::new(Store::default()), devices: Arc::new(tokens.clone()), commands: Arc::new(synth.clone()) };
        let feed = Feed::start(config, needs).await.expect("the feed starts");
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        if let Some(size) = send_buffer {
            socket.set_send_buffer_size(size).unwrap();
        }
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let listener: TcpListener = socket.listen(1024).unwrap();
        let addr = listener.local_addr().unwrap();
        let serving = feed.clone();
        let accepting = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let _ = stream.set_nodelay(true);
                let feed = serving.clone();
                tokio::spawn(async move { feed.serve(stream).await });
            }
        });
        SynthHub { synth, feed, tokens, addr, accepting }
    }

    pub async fn level(&self) {
        let end = Instant::now() + Duration::from_secs(30);
        while self.feed.stats().rev < self.synth.rev() {
            assert!(Instant::now() < end, "the feed's copy stayed behind the record");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    pub fn stop(&self) {
        self.feed.stop();
        self.accepting.abort();
    }
}

// ---------------------------------------------------------------------------
// Rows
// ---------------------------------------------------------------------------

pub fn ulid(n: u64) -> ulid::Ulid {
    ulid::Ulid::from_parts(1_700_000_000_000 + n, n as u128 + 1)
}
pub fn thread_id(n: u64) -> ThreadId {
    ThreadId::from_ulid(ulid(n))
}
pub fn project_id(n: u64) -> ProjectId {
    ProjectId::from_ulid(ulid(9_000_000 + n))
}
pub fn item_id(n: u64) -> ItemId {
    ItemId::from_ulid(ulid(6_000_000 + n))
}
pub fn notice_id(n: u64) -> NoticeId {
    NoticeId::from_ulid(ulid(8_000_000 + n))
}

pub fn job_id(n: u64) -> JobId {
    JobId::from_ulid(ulid(1_000_000 + n))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Opener {
    Member,
    /// A hidden check-in the hub opened for itself.
    CheckIn,
}

/// A thread row: `place` none is Home.
#[allow(clippy::too_many_arguments)]
pub fn thread(n: u64, place: Option<&ProjectId>, state: &str, origin: Opener, pinned: bool, last_at: i64, member: &MemberId) -> Value {
    json!({
        "__kind": "thread",
        "id": thread_id(n), "project": place, "title": format!("Thread {n}"), "named_by": "member", "role": null, "model": null,
        "harness": null, "chosen": false, "place": null, "node": null, "state": state, "account": null,
        "origin": match origin { Opener::Member => json!({"kind": "member", "member": member}), Opener::CheckIn => json!({"kind": "hub", "why": "Hive check-in", "hidden": true}) },
        "parent": null, "outcomes": [], "queued": [], "context": null, "pinned": pinned, "snoozed_until": null, "last_seq": 3,
        "last_line": format!("The last line of thread {n}, as a list draws it."), "last_at": last_at, "pinned_place": null,
        "rev": 0, "created_rev": 0,
    })
}

/// A job row of `thread`, whose end wakes `notify` (none: no thread).
pub fn job(n: u64, thread: &ThreadId, state: &str, notify: Option<&ThreadId>) -> Value {
    json!({"__kind": "job", "id": job_id(n), "thread": thread, "command": format!("cargo test -p crate-{n}"), "state": state, "at": START + n as i64,
        "notify_on_end": notify.is_some(), "notify_thread": notify, "rev": 0, "created_rev": 0})
}

pub fn project_row(n: u64, state: &str) -> Value {
    json!({"__kind": "project", "id": project_id(n), "name": format!("Project {n}"), "state": state, "rank": "000001", "rev": 0, "created_rev": 0})
}

pub fn seen_thread(member: &MemberId, thread: &ThreadId, seen_rev: u64) -> Value {
    json!({"__kind": "seen", "member": member, "row": {"kind": "thread", "id": thread}, "seen_rev": seen_rev, "at": START, "rev": 0, "created_rev": 0})
}

pub fn seen_list(member: &MemberId, list: &str, seen_rev: u64) -> Value {
    json!({"__kind": "seen", "member": member, "row": {"kind": "workspace", "id": format!("list:{list}")}, "seen_rev": seen_rev, "at": START, "list": list, "rev": 0, "created_rev": 0})
}

pub fn notice(n: u64, place: Option<&ProjectId>, poster: &ThreadId, at: i64) -> Value {
    json!({"__kind": "notice", "id": notice_id(n), "from": {"kind": "thread", "thread": poster}, "text": format!("Notice {n}: the draft is ready for a look."),
        "key": null, "project": place, "thread": null, "at": at, "past": false, "rev": 0, "created_rev": 0})
}

/// Templates of an ask and an item as the record writes them.
pub struct Templates {
    pub ask: Value,
    pub item: Value,
}

pub fn templates() -> Templates {
    let record = Record::in_memory();
    let project = record.project("Templates");
    let outcome = record.outcome(&project, "An outcome");
    let thread = record.thread(Some(&project), "A thread");
    record.ask(&thread, None, "Ship it?");
    record.item(&outcome, "An item");
    let (_, copy) = record.copy();
    let mut ask = None;
    let mut item = None;
    for row in copy[1].values() {
        match row {
            AnyRow::Ask(_) => ask = Some(serde_json::to_value(row).unwrap()["row"].clone()),
            AnyRow::Item(_) => item = Some(serde_json::to_value(row).unwrap()["row"].clone()),
            _ => {}
        }
    }
    Templates { ask: ask.expect("an ask"), item: item.expect("an item") }
}

impl Templates {
    pub fn ask(&self, n: u64, thread: &ThreadId) -> Value {
        let mut ask = self.ask.clone();
        ask["__kind"] = json!("ask");
        ask["id"] = json!(AskId::from_ulid(ulid(7_000_000 + n)));
        ask["thread"] = json!(thread);
        ask["rev"] = json!(0);
        ask["created_rev"] = json!(0);
        ask
    }

    pub fn item(&self, n: u64, place: &ProjectId, claim: Option<&ThreadId>) -> Value {
        let mut item = self.item.clone();
        item["__kind"] = json!("item");
        item["id"] = json!(item_id(n));
        item["project"] = json!(place);
        item["title"] = json!(format!("Item {n}: wire the sync engine's working set to the screens"));
        item["claim"] = match claim {
            Some(thread) => json!({"thread": thread, "lease_until": START + 3_600_000}),
            None => Value::Null,
        };
        // On nobody: the template was filed by a member, for themselves.
        item["holder"] = json!({"kind": "none"});
        item["rev"] = json!(0);
        item["created_rev"] = json!(0);
        item
    }
}

pub fn access_request(n: u64, thread: &ThreadId) -> Value {
    json!({"__kind": "integration_access_request", "id": format!("irq_{}", ulid(5_000_000 + n)), "thread": thread, "place": {"kind": "home"},
        "integration_id": "github", "requested_tier": "standard", "asked_tier": "standard", "reason": "to read the pull requests", "created_at": START, "rev": 0, "created_rev": 0})
}

