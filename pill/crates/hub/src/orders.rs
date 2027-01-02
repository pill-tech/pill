//! Steers and stops on their way to a node, kept on disk.
//!
//! The record accepts a steer or a stop at once; the node that runs the
//! turn may be away, or the hub may stop before the node says it carried it
//! out. Each such order is written here (in `transcripts.db`, with
//! `synchronous = FULL`) before it is kept or sent, so a hub that restarts
//! still has it: it is loaded at start and sent when the node is back.
//!
//! A row is keyed by the frame id the node sees (`steer:<thread>:<id>`,
//! `interrupt:<thread>:<id>`). Writing it twice is one row, and the node does
//! a frame id once however often it arrives, so sending it again after a
//! restart is safe. A row goes ([`PendingOrders::done`]) when the node
//! answers it; when the order is folded into the thread's next message or
//! dropped (a stop with nothing left to stop, a steer only for its turn);
//! or, for a stop or a steer only for its turn that went out, when the turn
//! it was for ends. A durable steer that went out stays until its node
//! answers it, whoever sent it: the node may hand it back after its turn
//! ended, or be sent it again when it is back.
//!
//! Beside them, the ends of harnesses owed to machines
//! ([`PendingOrders::owe_host_end`]): each stays until its machine says it
//! carried that very end out.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use pill_proto::{Actor, NodeId, ThreadId};
use rusqlite::{params, Connection, OptionalExtension};

use crate::runner::{ChannelSteer, Order, SentSteer};

/// The id of the frame that carries `order` to a node.
pub fn frame_id(order: &Order) -> String {
    match order {
        Order::Steer { id, thread, .. } => format!("steer:{thread}:{id}"),
        Order::Interrupt { id, thread } => format!("interrupt:{thread}:{id}"),
    }
}

/// Every durable steer that went out and is not answered, by its frame
/// id, as it was sent: what a hub that starts again folds when the node
/// answers that one missed its turn or could not be given. Whoever sent
/// it: the hub's own, and a member's too (a line's message on his own line
/// among them), whose node may still answer that it could not give it.
pub fn unanswered_steers(kept: &Kept) -> HashMap<String, SentSteer> {
    kept.values()
        .flatten()
        .filter(|kept| kept.sent)
        .filter_map(|kept| match &kept.order {
            Order::Steer { id, thread, by, text, mentions, ephemeral: false, channel, .. } => Some((
                frame_id(&kept.order),
                SentSteer {
                    id: id.clone(),
                    thread: thread.clone(),
                    text: text.clone(),
                    mentions: mentions.clone(),
                    by: by.clone(),
                    ephemeral: false,
                    // Where it came from and its files: one handed back
                    // after a restart is folded with them still.
                    channel: channel.clone(),
                },
            )),
            _ => None,
        })
        .collect()
}

/// The files each thread's unanswered steers ([`unanswered_steers`]) named,
/// in the order they came: what a hub that starts again grants anew to the
/// node the thread runs on ([`crate::attachments::Granted`]), as sending
/// them did. A node still copying a steer's file as the hub went down asks
/// again for its pieces, and is answered, before the steer is sent again
/// (which grants it anew) or whether it ever is. Never a file no steer of
/// the thread named.
pub fn unanswered_steer_files(steers: &HashMap<String, SentSteer>) -> HashMap<ThreadId, Vec<pill_proto::AttachmentId>> {
    let mut files: HashMap<ThreadId, Vec<pill_proto::AttachmentId>> = HashMap::new();
    for steer in steers.values() {
        if steer.channel.attachments.is_empty() {
            continue;
        }
        let named = files.entry(steer.thread.clone()).or_default();
        for file in &steer.channel.attachments {
            if !named.contains(&file.id) {
                named.push(file.id.clone());
            }
        }
    }
    files
}

/// The turn the last stop kept for each thread was asked for, of those
/// that name one: what a hub that starts again knows was stopped
/// ([`crate::runner::Runner::stop_asked`]), so a turn stopped while its
/// node was away is never cut and run again, nor run again for a refused
/// sign-in or a passing fault, after a restart either (B47 follow-up 2,
/// #5178 P2-1). A stop for a turn over by now matches no turn, and stops
/// nothing.
pub fn kept_stops(kept: &Kept) -> HashMap<ThreadId, String> {
    kept.iter()
        .filter_map(|(thread, orders)| {
            orders.iter().rev().find_map(|kept| match (&kept.order, &kept.turn) {
                (Order::Interrupt { .. }, Some(turn)) => Some((thread.clone(), turn.clone())),
                _ => None,
            })
        })
        .collect()
}

pub struct PendingOrders {
    conn: Mutex<Connection>,
}

/// An order not yet answered by its node: the turn it was for, whether it
/// has gone out to a node at least once, and the node it last went out to.
#[derive(Clone, Debug)]
pub struct KeptOrder {
    pub turn: Option<String>,
    pub order: Order,
    pub sent: bool,
    /// The node it last went out to, kept on disk: a hub that starts again
    /// knows a steer sent to a node its thread has since left holds nothing
    /// back behind it ([`crate::runner::Runner::awaits_resend`]). None for
    /// one never sent, or one a hub from before this wrote down.
    pub node: Option<NodeId>,
}

/// Orders kept for each thread, in the order they came.
pub type Kept = HashMap<ThreadId, Vec<KeptOrder>>;

/// The end owed of what each thread left up on a machine, by the two: the id
/// of its frame, or nothing where the machine could not carry the last one out
/// and a new one is to be made.
pub type HostEnds = HashMap<(ThreadId, NodeId), String>;

impl PendingOrders {
    pub fn open(path: &Path) -> Result<PendingOrders, String> {
        let conn = Connection::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;\
             PRAGMA synchronous = FULL;\
             PRAGMA busy_timeout = 5000;\
             CREATE TABLE IF NOT EXISTS pending_node_order (\
                 seq INTEGER PRIMARY KEY AUTOINCREMENT,\
                 frame_id TEXT NOT NULL UNIQUE,\
                 thread TEXT NOT NULL,\
                 turn TEXT,\
                 kind TEXT NOT NULL,\
                 order_id TEXT NOT NULL,\
                 by_json TEXT,\
                 text TEXT,\
                 sent INTEGER NOT NULL DEFAULT 0\
             );\
             CREATE INDEX IF NOT EXISTS pending_node_order_thread ON pending_node_order (thread, seq);\
             CREATE TABLE IF NOT EXISTS owed_host_end (\
                 thread TEXT NOT NULL,\
                 node TEXT NOT NULL,\
                 frame_id TEXT NOT NULL,\
                 PRIMARY KEY (thread, node)\
             ) WITHOUT ROWID;",
        )
        .map_err(|err| format!("{}: {err}", path.display()))?;
        // A steer's tags and what its agent is told of them, in JSON: kept
        // in a column of its own, added to a table from before tags.
        let has_extra = conn
            .prepare("SELECT 1 FROM pragma_table_info('pending_node_order') WHERE name = 'extra'")
            .and_then(|mut statement| statement.exists([]))
            .map_err(|err| format!("{}: {err}", path.display()))?;
        if !has_extra {
            conn.execute_batch("ALTER TABLE pending_node_order ADD COLUMN extra TEXT")
                .map_err(|err| format!("{}: {err}", path.display()))?;
        }
        // The node an order last went out to: added to a table from before.
        let has_sent_node = conn
            .prepare("SELECT 1 FROM pragma_table_info('pending_node_order') WHERE name = 'sent_node'")
            .and_then(|mut statement| statement.exists([]))
            .map_err(|err| format!("{}: {err}", path.display()))?;
        if !has_sent_node {
            conn.execute_batch("ALTER TABLE pending_node_order ADD COLUMN sent_node TEXT")
                .map_err(|err| format!("{}: {err}", path.display()))?;
        }
        // How far the record's `thread.steered` events were taken: one row,
        // its event's number ([`PendingOrders::steers_through`]).
        conn.execute_batch("CREATE TABLE IF NOT EXISTS steer_cursor (id INTEGER PRIMARY KEY CHECK (id = 1), seq INTEGER NOT NULL);")
            .map_err(|err| format!("{}: {err}", path.display()))?;
        Ok(PendingOrders { conn: Mutex::new(conn) })
    }

    /// The number of the last `thread.steered` event of the record's taken
    /// by the runner (kept, sent, folded or dropped, as [`crate::runner`]
    /// does each): a hub that starts again takes those after it, which the
    /// one before accepted in the record but never got to. `None` for a
    /// hub from before it was kept. An error is said as one: taken for
    /// "none kept", it would skip what is to be taken.
    pub fn steers_through(&self) -> Result<Option<u64>, String> {
        self.conn()
            .query_row("SELECT seq FROM steer_cursor WHERE id = 1", [], |row| row.get::<_, i64>(0))
            .optional()
            .map(|seq| seq.map(|seq| seq.max(0) as u64))
            .map_err(|err| err.to_string())
    }

    /// The steers through the event numbered `seq` were taken. Never moves
    /// back: a later number kept already stays.
    pub fn steered_through(&self, seq: u64) {
        let result = self.conn().execute(
            "INSERT INTO steer_cursor (id, seq) VALUES (1, ?1) ON CONFLICT (id) DO UPDATE SET seq = MAX(seq, excluded.seq)",
            [seq as i64],
        );
        Self::log("noted as taken", result);
    }

    /// Sets how far steers were taken to `seq`, back as well: a record put
    /// back from before (or made new) whose history ends before it.
    pub fn reset_steers_through(&self, seq: u64) {
        let result = self.conn().execute(
            "INSERT INTO steer_cursor (id, seq) VALUES (1, ?1) ON CONFLICT (id) DO UPDATE SET seq = excluded.seq",
            [seq as i64],
        );
        Self::log("noted as taken", result);
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn log(what: &str, result: rusqlite::Result<usize>) {
        if let Err(err) = result {
            eprintln!("pill-hub: a pending order could not be {what}: {err}");
        }
    }

    /// Writes an order down before it is kept or sent. The same order again
    /// is the same row.
    pub fn keep(&self, turn: Option<&str>, order: &Order) {
        let (thread, kind, id, by, text, extra) = match order {
            Order::Steer { id, thread, by, text, mentions, context, ephemeral, channel, signal } => {
                let mut extra = serde_json::json!({ "mentions": mentions, "context": context, "ephemeral": ephemeral });
                // A steer a line brought in: its channel and files, and what
                // its channel is still to be shown, beside its words.
                if channel != &ChannelSteer::default() {
                    extra["channel"] = serde_json::json!(channel);
                }
                if let Some(signal) = signal {
                    extra["signal"] = serde_json::json!(signal);
                }
                let extra = Some(extra.to_string());
                (thread, "steer", id, serde_json::to_string(by).ok(), Some(text.as_str()), extra)
            }
            Order::Interrupt { id, thread } => (thread, "interrupt", id, None, None, None),
        };
        let result = self.conn().execute(
            "INSERT OR IGNORE INTO pending_node_order (frame_id, thread, turn, kind, order_id, by_json, text, extra) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![frame_id(order), thread.to_string(), turn, kind, id, by, text, extra],
        );
        Self::log("written", result);
    }

    /// The order went out to `node`; it stays until the node answers. The
    /// node is the last it went out to: sent again elsewhere, it is that one.
    pub fn sent(&self, frame: &str, node: &NodeId) {
        let result = self.conn().execute("UPDATE pending_node_order SET sent = 1, sent_node = ?2 WHERE frame_id = ?1", params![frame, node.to_string()]);
        Self::log("marked sent", result);
    }

    /// An order marked sent to a node its thread has since left, kept again
    /// as one never sent: it goes in its place behind what is sent again
    /// ahead of it ([`crate::runner::Runner::send_kept`]), and a hub that
    /// starts again reads it so.
    pub fn unsent(&self, frame: &str) {
        let result = self.conn().execute("UPDATE pending_node_order SET sent = 0, sent_node = NULL WHERE frame_id = ?1", [frame]);
        Self::log("marked unsent", result);
    }

    /// The node answered the frame: the order is done with.
    pub fn done(&self, frame: &str) {
        let result = self.conn().execute("DELETE FROM pending_node_order WHERE frame_id = ?1", [frame]);
        Self::log("removed", result);
    }

    /// Writes down that `node` is owed the end of what `thread` left up on
    /// it, as the frame `frame`, before that is sent. The last is the one owed:
    /// an earlier one's answer says nothing of what came up since.
    pub fn owe_host_end(&self, thread: &ThreadId, node: &NodeId, frame: &str) {
        let result = self.conn().execute("INSERT OR REPLACE INTO owed_host_end (thread, node, frame_id) VALUES (?1, ?2, ?3)", params![thread.to_string(), node.to_string(), frame]);
        Self::log("written", result);
    }

    /// `node` carried out the end it was owed of `thread`'s.
    pub fn host_ended(&self, thread: &ThreadId, node: &NodeId) {
        let result = self.conn().execute("DELETE FROM owed_host_end WHERE thread = ?1 AND node = ?2", params![thread.to_string(), node.to_string()]);
        Self::log("removed", result);
    }

    /// Every end still owed: what a hub that starts sends each machine as it
    /// is back.
    pub fn host_ends(&self) -> Result<HostEnds, String> {
        let conn = self.conn();
        let mut statement = conn.prepare("SELECT thread, node, frame_id FROM owed_host_end").map_err(|err| err.to_string())?;
        let rows = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))).map_err(|err| err.to_string())?;
        let mut owed = HostEnds::new();
        for row in rows {
            let (thread, node, frame) = row.map_err(|err| err.to_string())?;
            match (ThreadId::parse(&thread), NodeId::parse(&node)) {
                (Ok(thread), Ok(node)) => {
                    owed.insert((thread, node), frame);
                }
                _ => eprintln!("pill-hub: an end owed to a machine names no thread or machine ({thread}, {node}); it is left out"),
            }
        }
        Ok(owed)
    }

    /// How many orders are written down, for tests and reports.
    pub fn count(&self) -> usize {
        self.conn()
            .query_row("SELECT COUNT(*) FROM pending_node_order", [], |row| row.get::<_, i64>(0))
            .optional()
            .ok()
            .flatten()
            .unwrap_or(0) as usize
    }

    /// Everything written down, by thread, in the order it came: what a hub
    /// that starts keeps for its nodes.
    pub fn load(&self) -> Result<Kept, String> {
        let conn = self.conn();
        let mut statement = conn
            .prepare("SELECT thread, turn, kind, order_id, by_json, text, sent, extra, sent_node FROM pending_node_order ORDER BY seq")
            .map_err(|err| err.to_string())?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, i64>(6)? != 0,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, Option<String>>(8)?,
                ))
            })
            .map_err(|err| err.to_string())?;
        let mut kept = Kept::new();
        for row in rows {
            let (thread, turn, kind, id, by, text, sent, extra, node) = row.map_err(|err| err.to_string())?;
            // A node id that does not read is as good as none: the order is
            // sent again when the thread's node is back, as before.
            let node = node.as_deref().and_then(|node| NodeId::parse(node).ok()).filter(|_| sent);
            let Ok(thread) = ThreadId::parse(&thread) else {
                eprintln!("pill-hub: a pending order names no thread ({thread}); it is left out");
                continue;
            };
            let order = match kind.as_str() {
                "steer" => {
                    let by: Option<Actor> = by.as_deref().and_then(|by| serde_json::from_str(by).ok());
                    match (by, text) {
                        (Some(by), Some(text)) => {
                            let extra: serde_json::Value = extra.as_deref().and_then(|e| serde_json::from_str(e).ok()).unwrap_or_default();
                            let mentions = serde_json::from_value(extra["mentions"].clone()).unwrap_or_default();
                            let context = extra["context"].as_str().map(str::to_owned);
                            // A row from before steers said: only the hub's
                            // own was for its turn alone (the registry's
                            // reminder), as every other was the member's
                            // or a thread's.
                            let ephemeral = extra["ephemeral"].as_bool().unwrap_or(matches!(by, Actor::Hub));
                            // A row from before channels steered: none.
                            let channel = serde_json::from_value(extra["channel"].clone()).unwrap_or_default();
                            // Shown with its first frame alone: one that went
                            // out shows nothing more.
                            let signal = if sent { None } else { serde_json::from_value(extra["signal"].clone()).ok() };
                            Order::Steer { id, thread: thread.clone(), by, text, mentions, context, ephemeral, channel, signal }
                        }
                        _ => {
                            eprintln!("pill-hub: a pending steer for {thread} could not be read; it is left out");
                            continue;
                        }
                    }
                }
                "interrupt" => Order::Interrupt { id, thread: thread.clone() },
                other => {
                    eprintln!("pill-hub: a pending order of kind {other} is not one this hub knows; it is left out");
                    continue;
                }
            };
            kept.entry(thread).or_default().push(KeptOrder { turn, order, sent, node });
        }
        Ok(kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::IdGen;

    /// A folder of its own for each test: tests run side by side in one
    /// process, and a clock may give two of them the same time.
    fn scratch() -> std::path::PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("pill-orders-{}-{nanos}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn orders_outlive_the_hub_and_go_when_answered() {
        let dir = scratch();
        let path = dir.join("transcripts.db");
        let mut ids = IdGen::new();
        let (a, b): (ThreadId, ThreadId) = (ids.id(1), ids.id(2));
        let node: NodeId = ids.id(3);
        let member = Actor::Hub;
        let steer = Order::Steer { id: "m1".into(), thread: a.clone(), by: member, text: "Use March".into(), mentions: Vec::new(), context: None, ephemeral: false, channel: ChannelSteer::default(), signal: None };
        let stop = Order::Interrupt { id: "i1".into(), thread: a.clone() };
        let other = Order::Interrupt { id: "i2".into(), thread: b.clone() };
        {
            let orders = PendingOrders::open(&path).unwrap();
            orders.keep(Some("turn-1"), &steer);
            orders.keep(Some("turn-1"), &steer); // the same order again
            orders.keep(Some("turn-1"), &stop);
            orders.keep(None, &other);
            assert_eq!(orders.count(), 3);
        }
        // A new hub: the same orders, in the order they came.
        let orders = PendingOrders::open(&path).unwrap();
        let kept = orders.load().unwrap();
        let of_a: Vec<String> = kept[&a].iter().map(|kept| frame_id(&kept.order)).collect();
        assert_eq!(of_a, [format!("steer:{a}:m1"), format!("interrupt:{a}:i1")]);
        assert_eq!(kept[&a][0].turn.as_deref(), Some("turn-1"));
        assert!(matches!(&kept[&a][0].order, Order::Steer { text, .. } if text == "Use March"));
        assert!(kept[&a].iter().all(|kept| !kept.sent && kept.node.is_none()));
        assert_eq!(kept[&b].len(), 1);
        // Sent: a hub that starts again knows the steer went out, and to
        // which node.
        orders.sent(&frame_id(&steer), &node);
        let again = PendingOrders::open(&path).unwrap().load().unwrap();
        assert!(again[&a][0].sent);
        assert_eq!(again[&a][0].node.as_ref(), Some(&node));
        assert!(!again[&a][1].sent);
        assert_eq!(again[&a][1].node, None, "never sent: no node");
        // Sent again to another node: that one is kept.
        let moved: NodeId = ids.id(4);
        orders.sent(&frame_id(&steer), &moved);
        assert_eq!(orders.load().unwrap()[&a][0].node.as_ref(), Some(&moved));
        // Each goes once it is done with, and only that one.
        orders.done(&frame_id(&steer));
        assert_eq!(orders.count(), 2);
        assert_eq!(orders.load().unwrap()[&a].len(), 1, "the stop stays");
        orders.done(&frame_id(&stop));
        orders.done(&frame_id(&other));
        assert_eq!(orders.count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The end of what a thread left on a machine is owed across a restart,
    /// each machine its own, the last one made for it alone, until that
    /// machine carried it out.
    #[test]
    fn an_end_owed_to_a_machine_outlives_the_hub() {
        let dir = scratch();
        let path = dir.join("transcripts.db");
        let mut ids = IdGen::new();
        let thread: ThreadId = ids.id(1);
        let (one, other): (NodeId, NodeId) = (ids.id(2), ids.id(3));
        {
            let orders = PendingOrders::open(&path).unwrap();
            orders.owe_host_end(&thread, &one, "end-1");
            orders.owe_host_end(&thread, &one, "end-2");
            orders.owe_host_end(&thread, &other, "end-3");
        }
        let owed = |orders: &PendingOrders| orders.host_ends().unwrap();
        let orders = PendingOrders::open(&path).unwrap();
        let both = HostEnds::from([((thread.clone(), one.clone()), "end-2".to_owned()), ((thread.clone(), other.clone()), "end-3".to_owned())]);
        assert_eq!(owed(&orders), both);
        assert_eq!(orders.count(), 0, "no steer or stop of its thread");
        orders.host_ended(&thread, &one);
        drop(orders);
        assert_eq!(owed(&PendingOrders::open(&path).unwrap()), HostEnds::from([((thread, other), "end-3".to_owned())]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_steers_tags_outlive_the_hub() {
        let dir = scratch();
        let path = dir.join("transcripts.db");
        // A table from before tags: the column is added when it opens.
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch("CREATE TABLE pending_node_order (seq INTEGER PRIMARY KEY AUTOINCREMENT, frame_id TEXT NOT NULL UNIQUE, thread TEXT NOT NULL, turn TEXT, kind TEXT NOT NULL, order_id TEXT NOT NULL, by_json TEXT, text TEXT, sent INTEGER NOT NULL DEFAULT 0);").unwrap();
        }
        let mut ids = IdGen::new();
        let a: ThreadId = ids.id(1);
        let tag = pill_proto::TurnMention::Model { model: "opus".into(), harness: Some("claude".into()), effort: None, label: None };
        let steer = Order::Steer { id: "m1".into(), thread: a.clone(), by: Actor::Hub, text: "Ask @opus".into(), mentions: vec![tag.clone()], context: Some("[Tagged in this message]".into()), ephemeral: false, channel: ChannelSteer::default(), signal: None };
        let plain = Order::Steer { id: "m2".into(), thread: a.clone(), by: Actor::Hub, text: "And this".into(), mentions: Vec::new(), context: None, ephemeral: false, channel: ChannelSteer::default(), signal: None };
        {
            let orders = PendingOrders::open(&path).unwrap();
            orders.keep(Some("turn-1"), &steer);
            orders.keep(Some("turn-1"), &plain);
        }
        let kept = PendingOrders::open(&path).unwrap().load().unwrap();
        match &kept[&a][0].order {
            Order::Steer { mentions, context, .. } => {
                assert_eq!(mentions, &vec![tag]);
                assert_eq!(context.as_deref(), Some("[Tagged in this message]"));
            }
            other => panic!("not a steer: {other:?}"),
        }
        assert!(matches!(&kept[&a][1].order, Order::Steer { mentions, context: None, .. } if mentions.is_empty()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A steer a line brought in keeps its channel, sender and files across
    /// a restart, and what its channel is still to be shown until it goes
    /// out: once sent, a hub that starts again shows nothing more.
    #[test]
    fn a_channel_steers_provenance_files_and_signal_outlive_the_hub() {
        let dir = scratch();
        let path = dir.join("transcripts.db");
        let mut ids = IdGen::new();
        let a: ThreadId = ids.id(1);
        let from = pill_proto::ChannelAddress { kind: "user_id".into(), address: "ana".into() };
        let file = pill_proto::AttachmentMeta { pages: None, encrypted: false,
            id: "att_01ARZ3NDEKTSV4RRFFQ69G5FB1".parse().unwrap(),
            sha256: "ab".repeat(32),
            size: 3,
            mime: "image/png".into(),
            declared_mime: None,
            name: "photo.png".into(),
            class: pill_proto::AttachmentClass::Image,
            dims: None,
            runs_at: None,
            path: "/p/photo.png".into(),
            derivatives: Vec::new(),
        };
        let channel = ChannelSteer {
            via: Some("Custom chat".into()),
            via_id: Some("c-2".into()),
            via_from: Some(from.clone()),
            via_group: Some("g-1".into()),
            via_event: pill_proto::InboundEvent::Message,
            attachments: vec![file],
            keeps_reply: true,
            via_reply_to: None,
            via_reply_to_text: None,
            via_parts: Vec::new(),
            // The name the line showed for its sender outlives the hub too.
            via_unproven: false,
            via_from_name: Some("Ana B".into()),
            // So does whose routine's run it is (invariant 9).
            routine: Some(ids.id(2)),
            // And the routine that held its sender as it was sent.
            sender_hold: Some(ids.id(3)),
            local_key: false,
            attached: Some(true),
            // And that it only tells a file was opened.
            opened_file: true,
            // And when it was sent.
            sent_at: Some(1_798_298_325_000),
        };
        let signal = crate::channels::TurnSignal { channel: "Custom chat".into(), to: from, message_id: Some("c-2".into()), read: true, typing: false };
        let outside = Actor::Outside { name: "Ana".into() };
        let unsent = Order::Steer { id: "s1".into(), thread: a.clone(), by: outside.clone(), text: String::new(), mentions: Vec::new(), context: Some("[Incoming]".into()), ephemeral: false, channel: channel.clone(), signal: Some(signal.clone()) };
        let went = Order::Steer { id: "s2".into(), thread: a.clone(), by: outside.clone(), text: "And this".into(), mentions: Vec::new(), context: None, ephemeral: false, channel: channel.clone(), signal: Some(signal.clone()) };
        {
            let orders = PendingOrders::open(&path).unwrap();
            orders.keep(Some("turn-1"), &unsent);
            orders.keep(Some("turn-1"), &went);
            orders.sent(&frame_id(&went), &ids.id(9));
        }
        let kept = PendingOrders::open(&path).unwrap().load().unwrap();
        match (&kept[&a][0].order, &kept[&a][1].order) {
            (Order::Steer { by: b0, channel: c0, signal: s0, text: t0, .. }, Order::Steer { channel: c1, signal: s1, .. }) => {
                assert_eq!((b0, c0, s0.as_ref(), t0.as_str()), (&outside, &channel, Some(&signal), ""));
                assert_eq!((c1, s1), (&channel, &None), "sent once: shown once");
            }
            other => panic!("not steers: {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hub that starts again folds any durable steer it sent and the node
    /// never answered, when the node says it missed its turn or could not
    /// be given: the member's own (a message on his own line among them)
    /// as well as the hub's, with its channel and files. Never one only for
    /// its turn, one never sent, or a stop.
    #[test]
    fn a_hub_that_starts_again_folds_any_unanswered_durable_steer_with_its_channel() {
        let dir = scratch();
        let path = dir.join("transcripts.db");
        let mut ids = IdGen::new();
        let a: ThreadId = ids.id(1);
        let member = Actor::Member { member: ids.id(2) };
        let channel = ChannelSteer { via: Some("Custom chat".into()), via_id: Some("c-7".into()), via_from: Some(pill_proto::ChannelAddress { kind: "username".into(), address: "@owner".into() }), ..ChannelSteer::default() };
        let steer = |id: &str, by: &Actor, ephemeral: bool, channel: &ChannelSteer| Order::Steer { id: id.into(), thread: a.clone(), by: by.clone(), text: format!("words of {id}"), mentions: Vec::new(), context: None, ephemeral, channel: channel.clone(), signal: None };
        let line = steer("line", &member, false, &channel);
        let app = steer("app", &member, false, &ChannelSteer::default());
        let hubs = steer("hubs", &Actor::Hub, false, &ChannelSteer::default());
        let nudge = steer("nudge", &Actor::Hub, true, &ChannelSteer::default());
        let unsent = steer("unsent", &member, false, &channel);
        let stop = Order::Interrupt { id: "i".into(), thread: a.clone() };
        {
            let orders = PendingOrders::open(&path).unwrap();
            for order in [&line, &app, &hubs, &nudge, &unsent, &stop] {
                orders.keep(Some("turn-1"), order);
            }
            for order in [&line, &app, &hubs, &nudge, &stop] {
                orders.sent(&frame_id(order), &ids.id(9));
            }
        }
        let steers = unanswered_steers(&PendingOrders::open(&path).unwrap().load().unwrap());
        let mut kept: Vec<&str> = steers.values().map(|sent| sent.id.as_str()).collect();
        kept.sort_unstable();
        assert_eq!(kept, ["app", "hubs", "line"]);
        let sent = &steers[&frame_id(&line)];
        assert_eq!((&sent.by, &sent.channel, sent.text.as_str(), sent.ephemeral), (&member, &channel, "words of line", false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The files a hub that starts again grants anew: those its unanswered
    /// steers named, by thread, each once; never an unsent steer's (sending
    /// it grants them) nor one of a steer that named none.
    #[test]
    fn a_hub_that_starts_again_grants_the_files_its_unanswered_steers_named() {
        let dir = scratch();
        let path = dir.join("transcripts.db");
        let mut ids = IdGen::new();
        let (a, b): (ThreadId, ThreadId) = (ids.id(1), ids.id(2));
        let member = Actor::Member { member: ids.id(3) };
        let mut file = |n: i64| pill_proto::AttachmentMeta { pages: None, encrypted: false, id: ids.id(100 + n), sha256: "ab".repeat(32), size: 10, mime: "image/png".into(), declared_mime: None, name: format!("{n}.png"), class: pill_proto::AttachmentClass::Image, dims: None, runs_at: None, path: format!("uploads/{n}.png"), derivatives: Vec::new() };
        let (one, two, three, unsent_file) = (file(1), file(2), file(3), file(4));
        let with = |files: Vec<pill_proto::AttachmentMeta>| ChannelSteer { via: Some("Custom chat".into()), via_id: Some("c-1".into()), attachments: files, ..ChannelSteer::default() };
        let steer = |id: &str, thread: &ThreadId, channel: ChannelSteer| Order::Steer { id: id.into(), thread: thread.clone(), by: member.clone(), text: String::new(), mentions: Vec::new(), context: None, ephemeral: false, channel, signal: None };
        let photos = steer("photos", &a, with(vec![one.clone(), two.clone()]));
        let again = steer("again", &a, with(vec![two.clone()]));
        let words = steer("words", &a, with(Vec::new()));
        let other = steer("other", &b, with(vec![three.clone()]));
        let unsent = steer("unsent", &a, with(vec![unsent_file]));
        {
            let orders = PendingOrders::open(&path).unwrap();
            for order in [&photos, &again, &words, &other, &unsent] {
                orders.keep(Some("turn-1"), order);
            }
            for order in [&photos, &again, &words, &other] {
                orders.sent(&frame_id(order), &ids.id(9));
            }
        }
        let files = unanswered_steer_files(&unanswered_steers(&PendingOrders::open(&path).unwrap().load().unwrap()));
        let mut of_a = files[&a].clone();
        of_a.sort();
        let mut want = vec![one.id, two.id];
        want.sort();
        assert_eq!(of_a, want, "each once, never the unsent one's");
        assert_eq!(files[&b], [three.id]);
        assert_eq!(files.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whether a steer is only for its turn outlives the hub; a row written
    /// before steers said reads the hub's own as only for its turn (the
    /// registry's reminder was the only one), and any other as durable.
    #[test]
    fn whether_a_steer_outlives_its_turn_outlives_the_hub() {
        let dir = scratch();
        let path = dir.join("transcripts.db");
        let mut ids = IdGen::new();
        let a: ThreadId = ids.id(1);
        let member = Actor::Member { member: ids.id(2) };
        {
            let orders = PendingOrders::open(&path).unwrap();
            let durable = Order::Steer { id: "d".into(), thread: a.clone(), by: Actor::Hub, text: "Answered".into(), mentions: Vec::new(), context: None, ephemeral: false, channel: ChannelSteer::default(), signal: None };
            let nudge = Order::Steer { id: "n".into(), thread: a.clone(), by: Actor::Hub, text: "Register".into(), mentions: Vec::new(), context: None, ephemeral: true, channel: ChannelSteer::default(), signal: None };
            orders.keep(Some("turn-1"), &durable);
            orders.keep(Some("turn-1"), &nudge);
            // Rows as a hub from before wrote them: no word on it.
            let conn = orders.conn();
            for (id, by) in [("old-hub", serde_json::to_string(&Actor::Hub).unwrap()), ("old-member", serde_json::to_string(&member).unwrap())] {
                conn.execute(
                    "INSERT INTO pending_node_order (frame_id, thread, turn, kind, order_id, by_json, text) VALUES (?1, ?2, 'turn-1', 'steer', ?3, ?4, 'x')",
                    params![format!("steer:{a}:{id}"), a.to_string(), id, by],
                )
                .unwrap();
            }
        }
        let kept = PendingOrders::open(&path).unwrap().load().unwrap();
        let said: Vec<(String, bool)> = kept[&a]
            .iter()
            .map(|kept| match &kept.order {
                Order::Steer { id, ephemeral, .. } => (id.clone(), *ephemeral),
                other => panic!("not a steer: {other:?}"),
            })
            .collect();
        assert_eq!(said, [("d".into(), false), ("n".into(), true), ("old-hub".into(), true), ("old-member".into(), false)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// How far the record's steers were taken outlives the hub, never
    /// moves back but when reset, and says none for a hub from before.
    #[test]
    fn how_far_steers_were_taken_outlives_the_hub_and_only_goes_forward() {
        let dir = scratch();
        let path = dir.join("transcripts.db");
        {
            let orders = PendingOrders::open(&path).unwrap();
            assert_eq!(orders.steers_through().unwrap(), None, "none kept yet");
            orders.steered_through(7);
            orders.steered_through(3);
            assert_eq!(orders.steers_through().unwrap(), Some(7), "never back");
        }
        let orders = PendingOrders::open(&path).unwrap();
        assert_eq!(orders.steers_through().unwrap(), Some(7), "outlives the hub");
        orders.steered_through(12);
        assert_eq!(orders.steers_through().unwrap(), Some(12));
        orders.reset_steers_through(4);
        assert_eq!(orders.steers_through().unwrap(), Some(4), "a reset goes back");
        assert_eq!(orders.count(), 0, "no order is written for it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #5178 P2-1: a hub that starts again knows the turn each thread's
    /// last kept stop was for; a stop that names no turn, and a thread with
    /// only steers, say nothing.
    #[test]
    fn the_last_stop_kept_for_a_turn_outlives_the_hub() {
        let dir = scratch();
        let path = dir.join("transcripts.db");
        let mut ids = IdGen::new();
        let (a, b, c): (ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(2), ids.id(3));
        let steer = |thread: &ThreadId| Order::Steer { id: "m1".into(), thread: thread.clone(), by: Actor::Hub, text: "Use March".into(), mentions: Vec::new(), context: None, ephemeral: false, channel: ChannelSteer::default(), signal: None };
        {
            let orders = PendingOrders::open(&path).unwrap();
            orders.keep(Some("turn-1"), &Order::Interrupt { id: "i1".into(), thread: a.clone() });
            orders.keep(Some("turn-1"), &steer(&a));
            orders.keep(Some("turn-2"), &Order::Interrupt { id: "i2".into(), thread: a.clone() });
            orders.keep(None, &Order::Interrupt { id: "i3".into(), thread: b.clone() });
            orders.keep(Some("turn-9"), &steer(&c));
        }
        let stops = kept_stops(&PendingOrders::open(&path).unwrap().load().unwrap());
        assert_eq!(stops.get(&a).map(String::as_str), Some("turn-2"), "the last stop kept");
        assert!(!stops.contains_key(&b), "a stop that names no turn");
        assert!(!stops.contains_key(&c), "steers alone");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
