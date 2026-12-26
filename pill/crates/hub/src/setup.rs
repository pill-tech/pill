//! What setup reads of a node's machine: the harnesses it has, where
//! each keeps its own sessions, and how an install goes.
//!
//! A client asks through the hub's socket (`found`). The hub asks the node
//! to look around and answers with what it found; the node's last answer,
//! and the last word of each install, are kept in memory for the next ask.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use pill_proto::wire::{ForgeCli, FoundFrame, HubFrame, InstallingFrame, LookAround};
use pill_proto::NodeId;
use serde_json::{json, Value};
use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::outbox::Outbox;

/// How long a node may take to look around.
const LOOK_WAIT: Duration = Duration::from_secs(30);

/// The product feature whose hub asks its machines for the folders of
/// sessions besides each harness's own.
pub const MORE_SESSIONS_FEATURE: &str = "onboarding_memory_import";

/// What a look is keyed by: the node, and the folders it looks in.
type LookKey = (NodeId, Vec<String>);

/// What one caller of [`Setup::look`] is told: the node's answer, or why
/// there is none.
type Answer = Result<FoundFrame, String>;

/// One look a node is on.
struct Look {
    key: LookKey,
    /// When everyone waiting on it stops: [`LOOK_WAIT`] after it was sent.
    /// No look outlives it, however many join.
    deadline: Instant,
    /// The node's connection it was sent on: a caller after a reconnect
    /// sends a look of its own rather than wait on one the old connection
    /// may never have delivered.
    conn: Option<u64>,
    /// Who waits on it, each by its own ticket.
    waiters: Vec<(u64, oneshot::Sender<Answer>)>,
}

/// The looks on now. Both maps are kept under one lock, so a caller never
/// sees one without the other.
#[derive(Default)]
struct Looks {
    /// Each look on now, by its id.
    by_id: HashMap<String, Look>,
    /// The look on now for what it looks in: a second ask for the same
    /// waits on it rather than sending the node another.
    by_key: HashMap<LookKey, String>,
}

impl Looks {
    /// Ends the look `id`, answering no one: its waiters are handed back.
    /// The key is let go only if it still names this look.
    fn end(&mut self, id: &str) -> Vec<(u64, oneshot::Sender<Answer>)> {
        let Some(look) = self.by_id.remove(id) else { return Vec::new() };
        if self.by_key.get(&look.key).is_some_and(|on| on == id) {
            self.by_key.remove(&look.key);
        }
        look.waiters
    }

    /// Ends the look `id` if it was sent to `node`, handing back its
    /// waiters: one node's answer never ends another's look.
    fn end_for_node(&mut self, node: &NodeId, id: &str) -> Vec<(u64, oneshot::Sender<Answer>)> {
        if self.by_id.get(id).is_some_and(|look| look.key.0 == *node) {
            self.end(id)
        } else {
            Vec::new()
        }
    }

    /// Ends the look `id`, telling everyone waiting on it `why`.
    fn fail(&mut self, id: &str, why: &str) {
        for (_, waiter) in self.end(id) {
            let _ = waiter.send(Err(why.to_owned()));
        }
    }
}

#[derive(Default)]
pub struct Setup {
    /// The forge tools a node is asked about.
    forges: Vec<ForgeCli>,
    /// Whether a node is asked for the harnesses' other folders of sessions
    /// too ([`MORE_SESSIONS_FEATURE`]).
    more_sessions: bool,
    looks: Mutex<Looks>,
    found: Mutex<HashMap<NodeId, FoundFrame>>,
    installing: Mutex<HashMap<(NodeId, String), InstallingFrame>>,
    next: AtomicU64,
    /// Told each time a node says what it found.
    changed: tokio::sync::Notify,
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// One caller's place among a look's waiters. However the caller's wait
/// ends (an answer, a timeout, a failed send, or its future dropped), its
/// own place goes, and the look with it once no one is left waiting on it.
/// It never touches another look, even one for the same key.
struct Waiting<'a> {
    looks: &'a Mutex<Looks>,
    id: String,
    ticket: u64,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let mut looks = locked(self.looks);
        let Some(look) = looks.by_id.get_mut(&self.id) else { return };
        look.waiters.retain(|(ticket, _)| *ticket != self.ticket);
        if look.waiters.is_empty() {
            looks.end(&self.id);
        }
    }
}

impl Setup {
    pub fn with_forges(forges: Vec<ForgeCli>) -> Setup {
        Setup { forges, ..Setup::default() }
    }

    /// Every look asks for the harnesses' other folders of sessions, and the
    /// apps that run them, where `more` (the hub offers
    /// [`MORE_SESSIONS_FEATURE`]).
    pub fn with_more_sessions(self, more: bool) -> Setup {
        Setup { more_sessions: more, ..self }
    }

    /// Asks a node which harnesses its machine has, which forge tools are
    /// signed in, and which git repositories are under `folders`. The
    /// answer is kept as the node's last, as the node sent it: what is
    /// shown of it keeps only the workspace's harnesses
    /// ([`Setup::answer_known`], [`Known`]).
    pub async fn look(&self, outbox: &Outbox, node: &NodeId, folders: Vec<String>) -> Result<FoundFrame, String> {
        match self.look_unless(outbox, node, folders, false).await {
            Some(answer) => answer,
            // Only a look that may be skipped ever is: never this one.
            None => Err(format!("node {node} was not asked what it has")),
        }
    }

    /// [`Setup::look`], only if the node has given no answer yet and is on
    /// no look now on its connection, whatever folders that look is in:
    /// `None`, and no frame sent, if it has or is. Both, and the node's
    /// connection, are read under the one lock a look is started under, so
    /// a look ending meanwhile is never taken for none, and two callers
    /// never both send one: the node is never asked twice by this look.
    ///
    /// Lock order: `looks`, then `found`, or `looks`, then the outbox's
    /// connections ([`Outbox::connection`]). [`Setup::found`] lets go of
    /// `found` before it takes `looks`, nothing takes `looks` while it
    /// holds `found`, and the outbox never takes a lock of `Setup`'s, so
    /// none of them ever wait on each other.
    pub async fn look_if_none(&self, outbox: &Outbox, node: &NodeId, folders: Vec<String>) -> Option<Result<FoundFrame, String>> {
        self.look_unless(outbox, node, folders, true).await
    }

    /// A look, or with `if_none` nothing (`None`) when the node has an
    /// answer kept or a look on now on its connection.
    async fn look_unless(&self, outbox: &Outbox, node: &NodeId, folders: Vec<String>, if_none: bool) -> Option<Result<FoundFrame, String>> {
        let (done, wait) = oneshot::channel();
        let ticket = self.next.fetch_add(1, Ordering::Relaxed);
        let key = (node.clone(), folders);
        let (waiting, deadline, order) = {
            let mut looks = locked(&self.looks);
            // The connection and the time are read under `looks`: a caller
            // that read them before a reconnect, and took the lock after
            // another started a look on the new connection, would take
            // that look for one on another connection and send a second.
            let conn = outbox.connection(node);
            let now = Instant::now();
            if if_none {
                // Under `looks`, then `found`: an answer is kept before its
                // look ends ([`Setup::found`]), so one or the other is seen.
                let answered = locked(&self.found).contains_key(node);
                let on = looks.by_id.values().any(|look| look.key.0 == *node && now < look.deadline && conn.is_some() && look.conn == conn);
                if answered || on {
                    return None;
                }
            }
            // A look on now is joined only while it can still be answered in
            // time, on the connection the node has now.
            let on = looks
                .by_key
                .get(&key)
                .and_then(|id| looks.by_id.get(id).map(|look| (id.clone(), look.deadline, look.conn)))
                .filter(|(_, deadline, sent_on)| now < *deadline && conn.is_some() && *sent_on == conn);
            match on {
                Some((id, deadline, _)) => {
                    looks.by_id.get_mut(&id).expect("the look is on").waiters.push((ticket, done));
                    (Waiting { looks: &self.looks, id, ticket }, deadline, None)
                }
                None => {
                    // Any older look for the same stays in `by_id` for its own
                    // waiters, until its answer or its deadline.
                    // This process's nonce, never its PID: a node holds a `Found` across
                    // a hub's restart, and a hub started again under the same
                    // PID would take an earlier look's answer for this one.
                    let id = format!("look:{}:{}", crate::files::process_nonce(), self.next.fetch_add(1, Ordering::Relaxed));
                    let deadline = now + LOOK_WAIT;
                    looks.by_key.insert(key.clone(), id.clone());
                    looks.by_id.insert(id.clone(), Look { key: key.clone(), deadline, conn, waiters: vec![(ticket, done)] });
                    let order = LookAround { id: id.clone(), folders: key.1.clone(), forges: self.forges.clone(), more_sessions: self.more_sessions };
                    (Waiting { looks: &self.looks, id, ticket }, deadline, Some(order))
                }
            }
        };
        // Sent outside the lock: whoever joins this look meanwhile is told
        // with the rest if it can't be sent.
        if let Some(order) = order {
            if !outbox.send(node, &HubFrame::LookAround(order)) {
                let why = format!("node {node} is not connected: it cannot look around now");
                locked(&self.looks).fail(&waiting.id, &why);
                return Some(Err(why));
            }
        }
        let answer = tokio::time::timeout_at(deadline, wait).await;
        drop(waiting);
        Some(match answer {
            Ok(Ok(answer)) => answer,
            _ => Err(format!("node {node} did not say what it has in time")),
        })
    }

    /// What a node found: an answer to a look, or after an install. It
    /// answers only a look sent to that node.
    ///
    /// The answer is kept before the look ends, and `found` let go before
    /// `looks` is taken ([`Setup::look_if_none`]'s lock order).
    pub fn found(&self, node: &NodeId, mut frame: FoundFrame) {
        // A node that looked for a hub offering more (the same hub, before
        // its feature was taken back) may still say it after an install.
        if !self.more_sessions {
            frame.apps.clear();
            for harness in frame.harnesses.iter_mut().chain(&mut frame.usage_only) {
                harness.sessions_extra.clear();
                if let Some(folder) = &mut harness.sessions {
                    (folder.via, folder.label) = (None, None);
                }
            }
        }
        locked(&self.found).insert(node.clone(), frame.clone());
        self.changed.notify_one();
        let waiters = locked(&self.looks).end_for_node(node, &frame.id);
        for (_, waiter) in waiters {
            let _ = waiter.send(Ok(frame.clone()));
        }
    }

    /// How an install goes on a node. Its lines are added to those kept.
    pub fn installing(&self, node: &NodeId, frame: InstallingFrame) {
        let mut installing = locked(&self.installing);
        let key = (node.clone(), frame.harness.clone());
        match installing.get_mut(&key) {
            Some(kept) if kept.id == frame.id => {
                let mut lines = std::mem::take(&mut kept.lines);
                lines.extend(frame.lines.iter().cloned());
                // A screenful is plenty to say how it goes.
                let over = lines.len().saturating_sub(200);
                lines.drain(..over);
                *kept = InstallingFrame { lines, ..frame };
            }
            _ => {
                installing.insert(key, frame);
            }
        }
    }

    /// Waits until a node next says what it found.
    pub async fn changed(&self) {
        self.changed.notified().await;
    }

    /// The node's last answer, if it has given one: as the node sent it,
    /// with every harness it named. What is shown of it keeps only the
    /// workspace's ([`Setup::answer_known`], [`Known`]).
    pub fn last(&self, node: &NodeId) -> Option<FoundFrame> {
        locked(&self.found).get(node).cloned()
    }

    /// What a client is answered: the harnesses found that the workspace
    /// offers ([`Known`], read now), and each install's last word.
    pub async fn answer_known(&self, record: &crate::record::Record, node: &NodeId, found: FoundFrame) -> Value {
        self.answer(node, &Known::read(record).await.keep(found))
    }

    /// [`Setup::answer_known`] of what is already kept to the workspace's
    /// harnesses.
    fn answer(&self, node: &NodeId, found: &FoundFrame) -> Value {
        let installing: Vec<InstallingFrame> =
            locked(&self.installing).iter().filter(|((of, _), _)| of == node).map(|(_, frame)| frame.clone()).collect();
        json!({ "node": node, "at": found.at, "harnesses": found.harnesses, "git": found.git, "repos": found.repos, "installing": installing })
    }
}

/// The engine's test harness: never offered to a person.
const TEST_HARNESS: &str = "mock";

/// Which of the harnesses a node found the workspace offers: those of its
/// harness rows, available or added, by their ids as written anywhere
/// ([`pill_proto::api::harness_id`]). A node from before setup looked only at
/// the workspace's harnesses sends every one its engine knows (ones pill does
/// not ship, as `devin`, `hermes` or `cursor`): never offered. Every reader
/// that shows a node's harnesses keeps only these: a client's `found`
/// through [`Setup::answer_known`], and Memory's `memory.detect`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Known {
    /// By id: the workspace's harness rows, or the harnesses that ship
    /// inside the hub's program when the rows cannot be read (an older
    /// node's others are still never offered).
    Ids(std::collections::HashSet<String>),
    /// A workspace with no harness rows at all (a hub run without the
    /// defaults that ship, `PILL_HUB_HARNESSES=off`): every one found but
    /// the engine's test harness.
    AllButTest,
}

impl Known {
    /// What the workspace offers now, read from its harness rows.
    pub async fn read(record: &crate::record::Record) -> Known {
        let rows = record.read(|store| store.all::<pill_proto::Harness>()).await.map_err(|err| err.to_string());
        if let Err(err) = &rows {
            eprintln!("pill-hub: setup could not read the workspace's harnesses, so offers those that ship: {err}");
        }
        Known::of(rows)
    }

    /// What the workspace offers, by its harness rows or why they could
    /// not be read.
    pub(crate) fn of(rows: Result<Vec<pill_proto::Harness>, String>) -> Known {
        match rows {
            Ok(rows) if rows.is_empty() => Known::AllButTest,
            Ok(rows) => Known::Ids(rows.iter().map(|row| pill_proto::api::harness_id(&row.name)).collect()),
            Err(_) => Known::Ids(shipped_harness_ids()),
        }
    }

    /// What a node found, with only the harnesses the workspace offers.
    /// Tools read for their usage alone (`usage_only`) are Memory's, and
    /// kept as they are.
    pub fn keep(&self, mut found: FoundFrame) -> FoundFrame {
        match self {
            Known::AllButTest => found.harnesses.retain(|harness| pill_proto::api::harness_id(&harness.harness) != TEST_HARNESS),
            Known::Ids(ids) => found.harnesses.retain(|harness| ids.contains(&pill_proto::api::harness_id(&harness.harness))),
        }
        found
    }
}

/// The ids of the harnesses that ship inside the hub's program
/// ([`crate::config::SHIPPED_HARNESSES`]): each file's `harness`, or its
/// name without `.json` when it says none.
fn shipped_harness_ids() -> std::collections::HashSet<String> {
    crate::config::SHIPPED_HARNESSES
        .iter()
        .map(|(file, text)| {
            serde_json::from_str::<Value>(text)
                .ok()
                .and_then(|value| value.get("harness")?.as_str().map(str::to_owned))
                .unwrap_or_else(|| file.trim_end_matches(".json").to_owned())
        })
        .map(|name| pill_proto::api::harness_id(&name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outbox::Out;
    use pill_proto::IdGen;
    use std::sync::Arc;
    use tokio::sync::mpsc::Receiver;

    fn node() -> NodeId {
        IdGen::new().id(1)
    }

    /// An outbox with the node connected, and what the node is sent.
    fn connected(node: &NodeId) -> (Outbox, Receiver<Out>) {
        let outbox = Outbox::with_bound(16);
        let (line, rx) = outbox.line();
        outbox.put(node, 1, line);
        (outbox, rx)
    }

    /// The looks the node has been sent so far, by id.
    fn sent(rx: &mut Receiver<Out>) -> Vec<String> {
        let mut ids = Vec::new();
        while let Ok(out) = rx.try_recv() {
            if let Out::Frame(text) = out {
                if let Ok(HubFrame::LookAround(order)) = serde_json::from_str::<HubFrame>(&text) {
                    ids.push(order.id);
                }
            }
        }
        ids
    }

    /// How many wait on each look on now, and the look on for each key.
    fn state(setup: &Setup) -> (HashMap<String, usize>, HashMap<LookKey, String>) {
        let looks = locked(&setup.looks);
        (looks.by_id.iter().map(|(id, look)| (id.clone(), look.waiters.len())).collect(), looks.by_key.clone())
    }

    /// Lets spawned looks run until `ready` holds (time is paused: only
    /// the tasks move, never the clock).
    async fn until(setup: &Setup, ready: impl Fn(&HashMap<String, usize>) -> bool) {
        for _ in 0..1_000 {
            if ready(&state(setup).0) {
                return;
            }
            tokio::task::yield_now().await;
        }
        panic!("the looks never got there: {:?}", state(setup));
    }

    fn answer(id: &str, at: i64) -> FoundFrame {
        FoundFrame { id: id.to_owned(), at, ..FoundFrame::default() }
    }

    /// A node is asked for more folders only by a hub that offers them, and
    /// what one says of them unasked is dropped.
    #[tokio::test(start_paused = true)]
    async fn more_sessions_are_asked_for_only_where_they_are_offered() {
        use pill_proto::wire::{FolderFound, HarnessFound};
        for more in [false, true] {
            let setup = Arc::new(Setup::with_forges(Vec::new()).with_more_sessions(more));
            let node = node();
            let (outbox, mut rx) = connected(&node);
            let look = tokio::spawn({
                let (setup, outbox, node) = (setup.clone(), outbox.clone(), node.clone());
                async move { setup.look(&outbox, &node, Vec::new()).await }
            });
            let Some(Out::Frame(text)) = rx.recv().await else { panic!("the node is asked") };
            assert_eq!(text.contains("more_sessions"), more, "{text}");
            let Ok(HubFrame::LookAround(order)) = serde_json::from_str::<HubFrame>(&text) else { panic!("{text}") };
            assert_eq!(order.more_sessions, more);
            let harness = |name: &str| HarnessFound {
                harness: name.into(),
                sessions: Some(FolderFound { folder: "~/own".into(), count: 3, via: Some("Orca".into()), label: Some("archive".into()), ..FolderFound::default() }),
                sessions_extra: vec![FolderFound::default()],
                ..HarnessFound::default()
            };
            setup.found(&node, FoundFrame { harnesses: vec![harness("codex")], usage_only: vec![harness("hermes")], apps: vec!["Orca".into()], ..answer(&order.id, 1) });
            let found = look.await.unwrap().unwrap();
            assert_eq!(found.apps.len(), usize::from(more));
            for of in [&found.harnesses[0], &found.usage_only[0]] {
                assert_eq!(of.sessions_extra.len(), usize::from(more), "{}", of.harness);
                let own = of.sessions.as_ref().unwrap();
                assert_eq!((own.via.is_some(), own.label.is_some()), (more, more), "{}", of.harness);
                assert_eq!((own.folder.as_str(), own.count), ("~/own", 3), "its own folder is said as ever");
            }
            assert_eq!(setup.last(&node), Some(found));
        }
    }

    fn empty(setup: &Setup) -> bool {
        let (by_id, by_key) = state(setup);
        by_id.is_empty() && by_key.is_empty()
    }

    #[tokio::test(start_paused = true)]
    async fn identical_looks_share_one_frame_and_both_hear_the_answer() {
        let setup = Arc::new(Setup::default());
        let node = node();
        let (outbox, mut rx) = connected(&node);
        let folders = vec!["/work".to_owned()];
        let first = tokio::spawn({
            let (setup, outbox, node, folders) = (setup.clone(), outbox.clone(), node.clone(), folders.clone());
            async move { setup.look(&outbox, &node, folders).await }
        });
        let second = tokio::spawn({
            let (setup, outbox, node, folders) = (setup.clone(), outbox.clone(), node.clone(), folders.clone());
            async move { setup.look(&outbox, &node, folders).await }
        });
        until(&setup, |by_id| by_id.values().sum::<usize>() == 2).await;
        let ids = sent(&mut rx);
        assert_eq!(ids.len(), 1, "one frame for both: {ids:?}");
        assert_eq!(state(&setup).0, HashMap::from([(ids[0].clone(), 2)]));
        setup.found(&node, answer(&ids[0], 7));
        assert_eq!(first.await.unwrap(), Ok(answer(&ids[0], 7)));
        assert_eq!(second.await.unwrap(), Ok(answer(&ids[0], 7)));
        assert!(empty(&setup), "{:?}", state(&setup));
        // Other folders are another look, with a frame of their own.
        let third = tokio::spawn({
            let (setup, outbox, node) = (setup.clone(), outbox.clone(), node.clone());
            async move { setup.look(&outbox, &node, vec!["/other".to_owned()]).await }
        });
        until(&setup, |by_id| by_id.len() == 1).await;
        let more = sent(&mut rx);
        assert_eq!(more.len(), 1);
        assert_ne!(more[0], ids[0]);
        setup.found(&node, answer(&more[0], 8));
        assert_eq!(third.await.unwrap(), Ok(answer(&more[0], 8)));
        assert!(empty(&setup));
    }

    /// A look goes out with this process's nonce in its id, never the
    /// process id: a `Found` a node held across a hub's restart, answering
    /// an earlier hub's look of the same count, ends nothing, and only the
    /// answer to this look does.
    #[tokio::test(start_paused = true)]
    async fn a_look_carries_the_nonce_and_a_stale_answer_ends_nothing() {
        let setup = Arc::new(Setup::default());
        let node = node();
        let (outbox, mut rx) = connected(&node);
        let look = tokio::spawn({
            let (setup, outbox, node) = (setup.clone(), outbox.clone(), node.clone());
            async move { setup.look(&outbox, &node, vec!["/new".to_owned()]).await }
        });
        until(&setup, |by_id| by_id.len() == 1).await;
        let ids = sent(&mut rx);
        assert_eq!(ids.len(), 1, "{ids:?}");
        let count = ids[0].strip_prefix(&format!("look:{}:", crate::files::process_nonce())).expect("the nonce, then the count");
        assert!(!ids[0].contains(&format!(":{}:", std::process::id())), "{}", ids[0]);
        // What an earlier hub's look of the same count (by PID) was
        // answered, held by the node across the restart: nobody waits for
        // it.
        setup.found(&node, answer(&format!("look:{}:{count}", std::process::id()), 3));
        assert_eq!(state(&setup).0, HashMap::from([(ids[0].clone(), 1)]), "the look still waits");
        setup.found(&node, answer(&ids[0], 9));
        assert_eq!(look.await.unwrap(), Ok(answer(&ids[0], 9)));
        assert!(empty(&setup));
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_send_leaves_nothing_behind() {
        let setup = Setup::default();
        let node = node();
        let outbox = Outbox::with_bound(16);
        let err = setup.look(&outbox, &node, Vec::new()).await.unwrap_err();
        assert!(err.contains("not connected"), "{err}");
        assert!(empty(&setup), "{:?}", state(&setup));
        // Once connected, the same look goes out afresh and is answered.
        let (line, mut rx) = outbox.line();
        outbox.put(&node, 1, line);
        let setup = Arc::new(setup);
        let look = tokio::spawn({
            let (setup, outbox, node) = (setup.clone(), outbox.clone(), node.clone());
            async move { setup.look(&outbox, &node, Vec::new()).await }
        });
        until(&setup, |by_id| by_id.len() == 1).await;
        let ids = sent(&mut rx);
        assert_eq!(ids.len(), 1);
        setup.found(&node, answer(&ids[0], 1));
        assert_eq!(look.await.unwrap(), Ok(answer(&ids[0], 1)));
        assert!(empty(&setup));
    }

    #[tokio::test(start_paused = true)]
    async fn a_dropped_look_neither_leaks_nor_spoils_the_next() {
        let setup = Arc::new(Setup::default());
        let node = node();
        let (outbox, mut rx) = connected(&node);
        // The only caller goes away: its look goes with it.
        let gone = tokio::spawn({
            let (setup, outbox, node) = (setup.clone(), outbox.clone(), node.clone());
            async move { setup.look(&outbox, &node, Vec::new()).await }
        });
        until(&setup, |by_id| by_id.len() == 1).await;
        let old = sent(&mut rx);
        gone.abort();
        assert!(gone.await.unwrap_err().is_cancelled());
        assert!(empty(&setup), "{:?}", state(&setup));
        // A new look for the same goes out afresh; the old answer, late,
        // leaves it alone; a third ask joins it.
        let next = tokio::spawn({
            let (setup, outbox, node) = (setup.clone(), outbox.clone(), node.clone());
            async move { setup.look(&outbox, &node, Vec::new()).await }
        });
        until(&setup, |by_id| by_id.len() == 1).await;
        let new = sent(&mut rx);
        assert_eq!(new.len(), 1);
        assert_ne!(new, old);
        setup.found(&node, answer(&old[0], 1));
        let joined = tokio::spawn({
            let (setup, outbox, node) = (setup.clone(), outbox.clone(), node.clone());
            async move { setup.look(&outbox, &node, Vec::new()).await }
        });
        until(&setup, |by_id| by_id.get(&new[0]) == Some(&2)).await;
        assert!(sent(&mut rx).is_empty(), "the third ask joins the look on");
        // The joiner going away leaves the first waiting.
        joined.abort();
        assert!(joined.await.unwrap_err().is_cancelled());
        assert_eq!(state(&setup).0, HashMap::from([(new[0].clone(), 1)]));
        setup.found(&node, answer(&new[0], 2));
        assert_eq!(next.await.unwrap(), Ok(answer(&new[0], 2)));
        assert!(empty(&setup));
    }

    /// Starts a look by `node` in a task of its own.
    fn spawn_look(setup: &Arc<Setup>, outbox: &Outbox, node: &NodeId) -> tokio::task::JoinHandle<Result<FoundFrame, String>> {
        let (setup, outbox, node) = (setup.clone(), outbox.clone(), node.clone());
        tokio::spawn(async move { setup.look(&outbox, &node, Vec::new()).await })
    }

    #[tokio::test(start_paused = true)]
    async fn every_waiter_on_a_look_stops_at_its_deadline_and_the_next_sends_afresh() {
        let setup = Arc::new(Setup::default());
        let node = node();
        let (outbox, mut rx) = connected(&node);
        // The first starts the look; the second joins it 25 s on.
        let first = spawn_look(&setup, &outbox, &node);
        until(&setup, |by_id| by_id.len() == 1).await;
        let ids = sent(&mut rx);
        assert_eq!(ids.len(), 1);
        tokio::time::advance(Duration::from_secs(25)).await;
        let second = spawn_look(&setup, &outbox, &node);
        until(&setup, |by_id| by_id.get(&ids[0]) == Some(&2)).await;
        assert!(sent(&mut rx).is_empty(), "the second joins");
        // Both stop at the look's deadline, 30 s after it was sent: no
        // joiner keeps it going.
        tokio::time::advance(Duration::from_secs(5)).await;
        assert!(first.await.unwrap().unwrap_err().contains("in time"));
        assert!(second.await.unwrap().unwrap_err().contains("in time"));
        assert!(empty(&setup), "{:?}", state(&setup));
        // A caller after it sends a look of its own, which the late answer
        // to the old one leaves alone.
        tokio::time::advance(Duration::from_secs(1)).await;
        let third = spawn_look(&setup, &outbox, &node);
        until(&setup, |by_id| by_id.len() == 1).await;
        let next = sent(&mut rx);
        assert_eq!(next.len(), 1);
        assert_ne!(next, ids);
        setup.found(&node, answer(&ids[0], 1));
        assert_eq!(state(&setup).0, HashMap::from([(next[0].clone(), 1)]));
        setup.found(&node, answer(&next[0], 2));
        assert_eq!(third.await.unwrap(), Ok(answer(&next[0], 2)));
        assert!(empty(&setup));
    }

    #[tokio::test(start_paused = true)]
    async fn a_look_past_its_deadline_is_never_joined() {
        // Its waiters are still there (nothing has polled their timers),
        // yet a caller after the deadline sends afresh.
        let setup = Setup::default();
        let node = node();
        let (outbox, mut rx) = connected(&node);
        let key = (node.clone(), Vec::new());
        let (tx, _rx) = oneshot::channel();
        {
            let mut looks = locked(&setup.looks);
            looks.by_key.insert(key.clone(), "look:old".into());
            looks.by_id.insert(
                "look:old".into(),
                Look { key, deadline: Instant::now(), conn: outbox.connection(&node), waiters: vec![(99, tx)] },
            );
        }
        let setup = Arc::new(setup);
        let look = spawn_look(&setup, &outbox, &node);
        until(&setup, |by_id| by_id.len() == 2).await;
        let ids = sent(&mut rx);
        assert_eq!(ids.len(), 1);
        assert_ne!(ids[0], "look:old");
        assert_eq!(state(&setup).1.values().cloned().collect::<Vec<_>>(), ids);
        setup.found(&node, answer(&ids[0], 1));
        assert_eq!(look.await.unwrap(), Ok(answer(&ids[0], 1)));
        assert_eq!(state(&setup).0, HashMap::from([("look:old".to_owned(), 1)]), "the old look is its waiter's");
        assert!(state(&setup).1.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn after_a_reconnect_the_next_caller_sends_on_the_new_connection() {
        let setup = Arc::new(Setup::default());
        let node = node();
        let (outbox, mut old_rx) = connected(&node);
        let old = spawn_look(&setup, &outbox, &node);
        until(&setup, |by_id| by_id.len() == 1).await;
        let old_id = sent(&mut old_rx);
        assert_eq!(old_id.len(), 1);
        // The node dials again 5 s on: the look on the old connection is
        // never joined.
        tokio::time::advance(Duration::from_secs(5)).await;
        let (line, mut new_rx) = outbox.line();
        outbox.put(&node, 2, line);
        let new = spawn_look(&setup, &outbox, &node);
        until(&setup, |by_id| by_id.len() == 2).await;
        let new_id = sent(&mut new_rx);
        assert_eq!(new_id.len(), 1, "a frame of its own on the new connection");
        assert_ne!(new_id, old_id);
        let joined = spawn_look(&setup, &outbox, &node);
        until(&setup, |by_id| by_id.get(&new_id[0]) == Some(&2)).await;
        assert!(sent(&mut new_rx).is_empty(), "a third joins the new look");
        // The old look runs out at 30 s, and its late answer then, without
        // touching the new one (sent at 5 s, on until 35 s).
        tokio::time::advance(Duration::from_secs(25)).await;
        assert!(old.await.unwrap().is_err());
        assert_eq!(state(&setup).0, HashMap::from([(new_id[0].clone(), 2)]));
        assert_eq!(state(&setup).1.values().cloned().collect::<Vec<_>>(), new_id);
        setup.found(&node, answer(&old_id[0], 1));
        assert_eq!(state(&setup).0, HashMap::from([(new_id[0].clone(), 2)]));
        setup.found(&node, answer(&new_id[0], 2));
        assert_eq!(new.await.unwrap(), Ok(answer(&new_id[0], 2)));
        assert_eq!(joined.await.unwrap(), Ok(answer(&new_id[0], 2)));
        assert!(empty(&setup));
    }

    #[tokio::test(start_paused = true)]
    async fn a_joiner_outlives_its_aborted_initiator() {
        let setup = Arc::new(Setup::default());
        let node = node();
        let (outbox, mut rx) = connected(&node);
        let first = spawn_look(&setup, &outbox, &node);
        until(&setup, |by_id| by_id.len() == 1).await;
        let ids = sent(&mut rx);
        tokio::time::advance(Duration::from_secs(1)).await;
        let joiner = spawn_look(&setup, &outbox, &node);
        until(&setup, |by_id| by_id.get(&ids[0]) == Some(&2)).await;
        tokio::time::advance(Duration::from_secs(4)).await;
        first.abort();
        assert!(first.await.unwrap_err().is_cancelled());
        assert_eq!(state(&setup).0, HashMap::from([(ids[0].clone(), 1)]));
        tokio::time::advance(Duration::from_secs(15)).await;
        setup.found(&node, answer(&ids[0], 3));
        assert_eq!(joiner.await.unwrap(), Ok(answer(&ids[0], 3)));
        assert!(empty(&setup));
    }

    #[tokio::test(start_paused = true)]
    async fn one_nodes_answer_never_ends_anothers_look() {
        let mut ids = IdGen::new();
        let (node, other): (NodeId, NodeId) = (ids.id(1), ids.id(2));
        let setup = Arc::new(Setup::default());
        let (outbox, mut rx) = connected(&node);
        let look = spawn_look(&setup, &outbox, &node);
        until(&setup, |by_id| by_id.len() == 1).await;
        let sent_ids = sent(&mut rx);
        setup.found(&other, answer(&sent_ids[0], 1));
        assert_eq!(state(&setup).0, HashMap::from([(sent_ids[0].clone(), 1)]), "still waiting");
        setup.found(&node, answer(&sent_ids[0], 2));
        assert_eq!(look.await.unwrap(), Ok(answer(&sent_ids[0], 2)));
        assert!(empty(&setup));
    }

    /// A node that has answered is never asked again by a look only if
    /// none: nothing is sent, and nothing is left on.
    #[tokio::test(start_paused = true)]
    async fn a_look_if_none_sends_nothing_once_the_node_has_answered() {
        let setup = Setup::default();
        let node = node();
        let (outbox, mut rx) = connected(&node);
        setup.found(&node, answer("look:before", 4));
        assert_eq!(setup.look_if_none(&outbox, &node, Vec::new()).await, None);
        assert_eq!(setup.look_if_none(&outbox, &node, vec!["/work".to_owned()]).await, None);
        assert!(sent(&mut rx).is_empty());
        assert!(empty(&setup), "{:?}", state(&setup));
    }

    /// A look on now for the node, in the same folders or others, is not
    /// joined nor sent again by a look only if none; the look on is still
    /// its caller's, and answered as ever.
    #[tokio::test(start_paused = true)]
    async fn a_look_if_none_sends_nothing_while_a_look_is_on() {
        let setup = Arc::new(Setup::default());
        let node = node();
        let (outbox, mut rx) = connected(&node);
        let first = spawn_look(&setup, &outbox, &node);
        until(&setup, |by_id| by_id.len() == 1).await;
        let ids = sent(&mut rx);
        assert_eq!(ids.len(), 1);
        assert_eq!(setup.look_if_none(&outbox, &node, Vec::new()).await, None, "the same folders");
        assert_eq!(setup.look_if_none(&outbox, &node, vec!["/other".to_owned()]).await, None, "other folders");
        assert!(sent(&mut rx).is_empty(), "no second frame");
        assert_eq!(state(&setup).0, HashMap::from([(ids[0].clone(), 1)]), "nobody joined");
        setup.found(&node, answer(&ids[0], 5));
        assert_eq!(first.await.unwrap(), Ok(answer(&ids[0], 5)));
        assert!(empty(&setup));
    }

    /// A look on the node's old connection is not one on now: after a
    /// reconnect, a look only if none goes out on the new one.
    #[tokio::test(start_paused = true)]
    async fn a_look_if_none_after_a_reconnect_sends_on_the_new_connection() {
        let setup = Arc::new(Setup::default());
        let node = node();
        let (outbox, mut old_rx) = connected(&node);
        let old = spawn_look(&setup, &outbox, &node);
        until(&setup, |by_id| by_id.len() == 1).await;
        assert_eq!(sent(&mut old_rx).len(), 1);
        let (line, mut new_rx) = outbox.line();
        outbox.put(&node, 2, line);
        let new = tokio::spawn({
            let (setup, outbox, node) = (setup.clone(), outbox.clone(), node.clone());
            async move { setup.look_if_none(&outbox, &node, Vec::new()).await }
        });
        until(&setup, |by_id| by_id.len() == 2).await;
        let new_id = sent(&mut new_rx);
        assert_eq!(new_id.len(), 1);
        setup.found(&node, answer(&new_id[0], 6));
        assert_eq!(new.await.unwrap(), Some(Ok(answer(&new_id[0], 6))));
        old.abort();
        let _ = old.await;
        assert!(empty(&setup), "{:?}", state(&setup));
    }

    /// A look past its deadline is not one on now: a look only if none
    /// sends afresh, though the old look's waiter is still there (nothing
    /// has polled its timer).
    #[tokio::test(start_paused = true)]
    async fn a_look_if_none_is_not_held_back_by_a_look_past_its_deadline() {
        let setup = Setup::default();
        let node = node();
        let (outbox, mut rx) = connected(&node);
        let key = (node.clone(), Vec::new());
        let (tx, _rx) = oneshot::channel();
        {
            let mut looks = locked(&setup.looks);
            looks.by_key.insert(key.clone(), "look:old".into());
            looks.by_id.insert(
                "look:old".into(),
                Look { key, deadline: Instant::now(), conn: outbox.connection(&node), waiters: vec![(99, tx)] },
            );
        }
        let setup = Arc::new(setup);
        let look = tokio::spawn({
            let (setup, outbox, node) = (setup.clone(), outbox.clone(), node.clone());
            async move { setup.look_if_none(&outbox, &node, Vec::new()).await }
        });
        until(&setup, |by_id| by_id.len() == 2).await;
        let ids = sent(&mut rx);
        assert_eq!(ids.len(), 1, "{ids:?}");
        assert_ne!(ids[0], "look:old");
        setup.found(&node, answer(&ids[0], 1));
        assert_eq!(look.await.unwrap(), Some(Ok(answer(&ids[0], 1))));
        assert_eq!(state(&setup).0, HashMap::from([("look:old".to_owned(), 1)]), "the old look is its waiter's");
    }

    /// Another node's look on now, on a connection of the same number, is
    /// not this node's: a look only if none still sends one.
    #[tokio::test(start_paused = true)]
    async fn a_look_if_none_is_not_held_back_by_another_nodes_look() {
        let mut idgen = IdGen::new();
        let (node, other): (NodeId, NodeId) = (idgen.id(1), idgen.id(2));
        let setup = Arc::new(Setup::default());
        let (outbox, mut rx) = connected(&node);
        let (line, mut other_rx) = outbox.line();
        outbox.put(&other, 1, line);
        let theirs = spawn_look(&setup, &outbox, &other);
        until(&setup, |by_id| by_id.len() == 1).await;
        let other_ids = sent(&mut other_rx);
        assert_eq!(other_ids.len(), 1);
        let mine = tokio::spawn({
            let (setup, outbox, node) = (setup.clone(), outbox.clone(), node.clone());
            async move { setup.look_if_none(&outbox, &node, Vec::new()).await }
        });
        until(&setup, |by_id| by_id.len() == 2).await;
        let ids = sent(&mut rx);
        assert_eq!(ids.len(), 1, "a frame of its own: {ids:?}");
        assert_ne!(ids, other_ids);
        setup.found(&node, answer(&ids[0], 1));
        assert_eq!(mine.await.unwrap(), Some(Ok(answer(&ids[0], 1))));
        assert_eq!(state(&setup).0, HashMap::from([(other_ids[0].clone(), 1)]), "the other node's look is still on");
        setup.found(&other, answer(&other_ids[0], 2));
        assert_eq!(theirs.await.unwrap(), Ok(answer(&other_ids[0], 2)));
        assert!(empty(&setup));
    }

    /// With no answer kept and no look on, a look only if none sends one
    /// frame and hears its answer.
    #[tokio::test(start_paused = true)]
    async fn a_look_if_none_with_nothing_on_sends_one_look() {
        let setup = Arc::new(Setup::default());
        let node = node();
        let (outbox, mut rx) = connected(&node);
        let look = tokio::spawn({
            let (setup, outbox, node) = (setup.clone(), outbox.clone(), node.clone());
            async move { setup.look_if_none(&outbox, &node, Vec::new()).await }
        });
        until(&setup, |by_id| by_id.len() == 1).await;
        let ids = sent(&mut rx);
        assert_eq!(ids.len(), 1, "{ids:?}");
        setup.found(&node, answer(&ids[0], 7));
        assert_eq!(look.await.unwrap(), Some(Ok(answer(&ids[0], 7))));
        assert!(empty(&setup));
        assert_eq!(setup.last(&node), Some(answer(&ids[0], 7)));
        // Its answer kept, the next sends nothing.
        assert_eq!(setup.look_if_none(&outbox, &node, Vec::new()).await, None);
        assert!(sent(&mut rx).is_empty());
    }

    #[tokio::test]
    async fn failing_a_look_tells_each_waiter_and_spares_a_newer_key() {
        let node = node();
        let key = (node.clone(), Vec::new());
        let mut looks = Looks::default();
        let (a, a_rx) = oneshot::channel();
        let (b, b_rx) = oneshot::channel();
        looks.by_key.insert(key.clone(), "look:new".into());
        looks.by_id.insert(
            "look:old".into(),
            Look { key: key.clone(), deadline: Instant::now() + LOOK_WAIT, conn: Some(1), waiters: vec![(1, a), (2, b)] },
        );
        looks.fail("look:old", "gone");
        assert!(looks.by_id.is_empty());
        assert_eq!(looks.by_key.get(&key).map(String::as_str), Some("look:new"));
        assert_eq!(a_rx.await.unwrap(), Err("gone".to_owned()));
        assert_eq!(b_rx.await.unwrap(), Err("gone".to_owned()));
        // Failing what isn't on is nothing; failing the look its key names
        // lets the key go.
        looks.fail("look:none", "gone");
        let (c, c_rx) = oneshot::channel();
        looks.by_id.insert(
            "look:new".into(),
            Look { key: key.clone(), deadline: Instant::now() + LOOK_WAIT, conn: Some(1), waiters: vec![(3, c)] },
        );
        looks.fail("look:new", "cut");
        assert!(looks.by_id.is_empty() && looks.by_key.is_empty());
        assert_eq!(c_rx.await.unwrap(), Err("cut".to_owned()));
    }

    fn harness_row(name: &str, state: &str) -> pill_proto::Harness {
        serde_json::from_value(json!({ "name": name, "version": "1", "state": state, "rev": 1, "created_rev": 1 })).unwrap()
    }

    fn found_of(names: &[&str]) -> FoundFrame {
        use pill_proto::wire::HarnessFound;
        let hermes = HarnessFound { harness: "hermes".into(), ..HarnessFound::default() };
        FoundFrame {
            id: "look:1".into(),
            harnesses: names.iter().map(|name| HarnessFound { harness: (*name).into(), installed: true, ..HarnessFound::default() }).collect(),
            usage_only: vec![hermes],
            at: 1,
            ..FoundFrame::default()
        }
    }

    fn names(found: &FoundFrame) -> Vec<&str> {
        found.harnesses.iter().map(|harness| harness.harness.as_str()).collect()
    }

    /// An older node sends every harness its engine knows: only the
    /// workspace's, available or added, are offered, matched by id as
    /// written anywhere; the tools read for their usage alone stay Memory's.
    #[test]
    fn an_older_nodes_harnesses_pill_does_not_ship_are_never_offered() {
        let sent = ["claude-code", "codex", "devin", "hermes", "cursor", "grok", "fx", "mock", "antigravity", "a-harness"];
        let rows = vec![harness_row("Claude Code", "available"), harness_row("codex", "added"), harness_row("agy", "available"), harness_row("a-harness", "added")];
        let found = Known::of(Ok(rows)).keep(found_of(&sent));
        assert_eq!(names(&found), ["claude-code", "codex", "antigravity", "a-harness"]);
        assert_eq!(found.usage_only.len(), 1, "Memory still offers hermes, read for its usage alone");
        assert_eq!(found.usage_only[0].harness, "hermes");
        let answered = Setup::default().answer(&node(), &found);
        let offered: Vec<&str> = answered["harnesses"].as_array().unwrap().iter().filter_map(|harness| harness["harness"].as_str()).collect();
        assert_eq!(offered, ["claude-code", "codex", "antigravity", "a-harness"]);
    }

    /// A workspace with no harness rows (a hub run without the defaults
    /// that ship) keeps what was found but the engine's test harness.
    #[test]
    fn with_no_harness_rows_all_but_the_test_harness_is_kept() {
        let found = Known::of(Ok(Vec::new())).keep(found_of(&["a-harness", "mock", "b-harness"]));
        assert_eq!(names(&found), ["a-harness", "b-harness"]);
        assert_eq!(found.usage_only.len(), 1);
    }

    /// Harness rows that cannot be read are not taken for none: only the
    /// harnesses that ship are offered, never an older node's others, nor
    /// one only the workspace's rows would have named.
    #[test]
    fn when_the_harness_rows_cannot_be_read_only_those_that_ship_are_offered() {
        let known = Known::of(Err("the record is closed".into()));
        let shipped = shipped_harness_ids();
        for id in ["claude-code", "codex", "antigravity", "opencode", "pi", "muse"] {
            assert!(shipped.contains(id), "{id} ships: {shipped:?}");
        }
        assert!(!shipped.contains(TEST_HARNESS));
        let sent = ["Claude Code", "codex", "devin", "hermes", "cursor", "grok", "fx", "mock", "agy", "a-harness", "opencode", "pi", "muse"];
        let found = known.keep(found_of(&sent));
        assert_eq!(names(&found), ["Claude Code", "codex", "agy", "opencode", "pi", "muse"]);
        assert_eq!(found.usage_only.len(), 1, "Memory's are kept as they are");
    }
}
