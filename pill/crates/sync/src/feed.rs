//! The feed: one object the hub starts once and hands every client's
//! connection to.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use pill_proto::client::{
    join, Behind, BoardChanged, BoardFrame, BoardGap, Bye, ByeWhy, CaughtUp, ClientFrame, CommandFrame, DeliverablesChanged, DetailReply, DetailRequest, Done, Failed, FeedFrame, FilesGot, SettingsGot,
    GetRequest, Got, Have, Health, HealthFrame, Hello, PageRead, PageRequest, PictureRead, Part, Piece, Pieces as PiecesFrame, Refused, Wanted, Warm, Welcome,
    CLIENT_FEATURES, CLIENT_MIN_VERSION, CLIENT_VERSION, CUA_FRAME_DEFERRAL_FEATURE, FEED_VERSION, LiveScreenHeld, OTHER_ITEM_COUNTS_FEATURE, SLOW_LINK_TUNING_FEATURE, WORKING_SET_FEATURE,
};
use pill_proto::vault::{guarded_command, told_once_command, wipe_bytes, wipe_json, WipedIntake};
use pill_proto::version::{intersect_features, negotiate, Range};
use pill_proto::{
    Actor, AnyRow, BoardChannelId, BoardPost, BoardPostKind, BoardScope, Caller, Change, Command, DeviceId, Envelope, MemberId, ProjectId, Rejected, Revision, RowRef, Shown, SyncCollection, ThreadId,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, watch, OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, WebSocketConfig};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

use crate::codec::{decode_wiped, encode, encode_binary, encode_wiped, holds_secrets, json_len, pack, read_client, CodecError, Packing, Unread, PACK_INLINE_MOST};
use crate::conn::{BoardSub, Conn, Counts, Cursor, DeliverablesSub, Entry, Kind, Limits, Released, ScreenPicture, ScreenWords, Slow};
use crate::gate::{Gate, Metered};
use crate::mirror::{
    change_json, collection_of, given_to, index, notice_listed, rows_json_counted, Cut, Fact, Mirror, PageKey, PageOrder, PageOut, SnapKey, Snapshot, Snapshots,
    ThreadsPageFilters, Tier, WorkingSet, WORKING_SET_NOTICES_MOST,
};
use crate::needs::{Needs, Read, Since};
use crate::screens::KeptScreens;
use crate::tails::{Keeping, Tails};
use crate::warm::{choose, Opened, Times, Warmth};

/// How the feed behaves. The defaults are what the architecture names.
#[derive(Clone, Debug)]
pub struct Config {
    /// The least time between two batches of changes to rows.
    pub batch: Duration,
    /// How long a board's changes gather before they are pushed as one
    /// frame (16 to 50 ms).
    pub board_every: Duration,
    /// How frames are written.
    pub packing: Packing,
    /// The most JSON in one frame of a catch-up.
    pub chunk_bytes: usize,
    /// The same for a client that takes its catch-up in parts (a screen
    /// that keeps its own copy): fewer, larger frames, each well within
    /// what a client inflates (16 MiB).
    pub parts_chunk_bytes: usize,
    /// For a client that says its line is on a slow link
    /// ([`SLOW_LINK_TUNING_FEATURE`]): how long live changes are gathered
    /// into one frame, the most JSON in one frame of its catch-up (never
    /// more than any other client's), and how hard its frames are deflated.
    pub slow_batch: Duration,
    pub slow_chunk_bytes: usize,
    pub slow_level: u32,
    /// A collection in which more rows than this changed or left since
    /// what a client has is sent whole instead of as changes. Each row
    /// counts once however often it changed: never how far the revision
    /// moved.
    pub whole_over: usize,
    /// How many rows that left a collection the copy remembers for each
    /// collection, one marker for each row. A client behind the oldest of
    /// them is answered from the record.
    pub markers_kept: usize,
    /// The most bytes of collections sent whole kept as the frames they
    /// were sent as, so the next client sent the same is not deflated for
    /// again.
    pub snapshot_bytes: usize,
    /// How long after the last client left those are kept: a client back
    /// within it (its line dropped) is sent them as made, and a feed no
    /// screen watches holds none.
    pub snapshots_idle: Duration,
    /// The bounds of what may wait for one client.
    pub queue_frames: usize,
    pub queue_bytes: usize,
    /// The most batches held for a client while its catch-up is sent: past
    /// it the client is behind again once the catch-up is queued. Room
    /// for minutes of batches, so a phone on a slow line finishes its
    /// catch-up on a busy hub.
    pub held_most: usize,
    /// A client whose socket takes nothing for this long is behind: what
    /// waits for it live is dropped. Longer than a phone's radio takes to
    /// change its state, an app to come back from under Notification
    /// Center, or a satellite link to pick up again, so such a pause costs no
    /// catch-up.
    pub stall: Duration,
    /// And after this much longer its connection is closed.
    pub dead: Duration,
    /// How long a connection may take to say hello: a few round trips of a
    /// satellite link, some of them lost.
    pub hello_within: Duration,
    /// How often the feed asks a quiet client whether it is there, and how
    /// long it may say nothing at all.
    pub ping_every: Duration,
    /// The least time between two words to the hub that a line's device is in
    /// use ([`crate::needs::Devices::seen`]), however much the line says.
    pub seen_every: Duration,
    pub silent_most: Duration,
    /// The largest message taken from a client once its token is a paired
    /// device's, and what it may inflate to.
    pub inbound_most: usize,
    /// The most a connection may send before that: its handshake and its
    /// hello. Its hello inflates to at most eight times this.
    pub hello_most: usize,
    /// How many of a client's commands may wait their turn.
    pub commands_waiting: usize,
    /// How many answers to commands are remembered, so a repeat of an id
    /// gets the first answer.
    pub answers_kept: usize,
    /// How long an answer that may hold what is told once (the Vault's
    /// recovery key, [`told_once_command`]) is kept for that: long enough
    /// for a client whose line dropped to ask again. It is wiped then, and
    /// a later repeat is refused, never applied again.
    pub told_once_kept: Duration,
    /// A thread's last screenful: at most this many stored pieces, and at
    /// most this many bytes of them.
    pub screen_pieces: usize,
    pub screen_bytes: usize,
    /// The most stored pieces in one page of older pieces, and the most
    /// bytes of them. A page holds one piece at least.
    pub page_most: usize,
    pub page_bytes: usize,
    /// How often a piece that is missing is asked for again, and how long
    /// between.
    pub fill_tries: u32,
    pub fill_wait: Duration,
    /// The warm set and its bounds.
    pub warmth: Warmth,
    /// How often a warm thread's new pieces are sent to a client.
    pub warm_every: Duration,
    /// How often the warm set is chosen again.
    pub choose_every: Duration,
    /// How many of the tails a client names in its hello are read.
    pub tails_named: usize,
    /// The last pieces of a thread every client let go of are kept for
    /// whoever comes back to it: of at most this many threads, and at most
    /// this many bytes. No threads: they go with the last client.
    pub idle_tails: usize,
    pub idle_bytes: usize,
    /// How many reads one client may have going at once.
    pub reads_at_once: usize,
    /// Keep how long each live piece took to leave, for [`Feed::delays`].
    pub measure: bool,
    /// The version of the app the hub serves, said in every welcome: a
    /// client that sees it change across reconnects offers a reload.
    pub app_version: Option<String>,
    /// Which hub this is (its `hpk_` key), said in every welcome: a screen
    /// keeps it, and goes down no way to a hub that says another.
    pub hub_key: Option<String>,
    /// The hub's Ed25519 key (43 characters of base64url), said in every
    /// welcome while the hub takes end-to-end streams straight to it: a
    /// screen pins it, and checks it on every direct way to the hub that
    /// is not this machine.
    pub hub_e2e_key: Option<String>,
    /// What the hub says it offers its screens, said in every welcome after
    /// the features both sides have, whether or not the hello named it: the
    /// parts of the app that are on (`feat:<id>`,
    /// [`pill_proto::features`]). One that does not begin with `feat:` is
    /// never said: a feature of the frames is only ever agreed with the
    /// client. Empty: nothing more is said.
    pub advertised_features: Vec<String>,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            batch: Duration::from_millis(100),
            board_every: Duration::from_millis(25),
            packing: Packing::default(),
            chunk_bytes: 256 * 1024,
            parts_chunk_bytes: 768 * 1024,
            slow_batch: Duration::from_millis(600),
            slow_chunk_bytes: 128 * 1024,
            slow_level: 6,
            whole_over: 20_000,
            markers_kept: 1_000_000,
            snapshot_bytes: 64 << 20,
            snapshots_idle: Duration::from_secs(5),
            queue_frames: 1_024,
            queue_bytes: 8 * 1024 * 1024,
            held_most: 4_096,
            stall: Duration::from_secs(12),
            dead: Duration::from_secs(60),
            hello_within: Duration::from_secs(20),
            ping_every: Duration::from_secs(20),
            seen_every: Duration::from_secs(60),
            silent_most: Duration::from_secs(75),
            // A dictation carries up to 25 MiB of audio, base64.
            inbound_most: 36 << 20,
            hello_most: 1 << 20,
            commands_waiting: 256,
            answers_kept: 8_192,
            told_once_kept: Duration::from_secs(5 * 60),
            screen_pieces: 400,
            screen_bytes: 64 * 1024,
            page_most: 1_000,
            page_bytes: 1024 * 1024,
            fill_tries: 25,
            fill_wait: Duration::from_millis(20),
            warmth: Warmth::default(),
            warm_every: Duration::from_secs(1),
            choose_every: Duration::from_secs(5),
            tails_named: 256,
            idle_tails: 128,
            idle_bytes: 16 << 20,
            reads_at_once: 8,
            measure: false,
            app_version: None,
            hub_key: None,
            hub_e2e_key: None,
            advertised_features: Vec::new(),
        }
    }
}

/// What the feed has done since it started, and what it holds now.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    /// The revision the feed's copy of the rows is at.
    pub rev: Revision,
    /// Clients connected now, and ever.
    pub connected: u64,
    pub clients: u64,
    /// Connections refused: no hello, a token that is no device's, one the
    /// hub could not check just now (told `stopping`, to dial again), or a
    /// device revoked while its line said hello. One revoked after its line
    /// was let in, with nothing written to it yet, is refused the same way,
    /// and so counted here and in `clients`.
    pub refused: u64,
    /// Frames from a line that said hello which did not read but named what
    /// they were for (a read with a bad id, a command, a change of what is
    /// on screen): answered `failed`, refused as invalid, or dropped, the
    /// line kept open. Counted, never logged: a client could send any number.
    pub unread_frames: u64,
    /// Batches of changes read from the record.
    pub batches: u64,
    /// Frames and bytes written to sockets: batches of rows, pieces, and
    /// everything else (catch-ups, answers, pages).
    pub rows_frames: u64,
    pub rows_bytes: u64,
    pub piece_frames: u64,
    pub piece_bytes: u64,
    pub other_frames: u64,
    pub other_bytes: u64,
    /// Catch-ups sent, how many collections went whole, and how many
    /// catch-ups had to ask the record.
    pub catch_ups: u64,
    pub wholes: u64,
    pub record_reads: u64,
    /// Collections sent whole from frames made for an earlier client, and
    /// those made afresh.
    pub snapshot_hits: u64,
    pub snapshot_misses: u64,
    /// The markers of rows that left kept, by collection.
    pub tombs: [usize; 3],
    /// The bytes of collections sent whole kept as their frames.
    pub snapshot_bytes: usize,
    /// How often a client fell behind and had its backlog dropped.
    pub lagged: u64,
    /// How often a write to a client's socket took longer than `stall`
    /// (whether or not that made it fall behind).
    pub stalls: u64,
    /// Pieces that reached the feed for threads some client holds.
    pub pieces_in: u64,
    /// How often a missing piece had to be read, and how often it could
    /// not be and a tail started anew.
    pub fills: u64,
    pub holes: u64,
    pub commands: u64,
    /// Commands answered from the first answer to the same id.
    pub repeats: u64,
    /// Rows in the feed's copy, by collection, and the bytes of their JSON.
    pub rows: [usize; 3],
    pub rows_json: usize,
    /// Thread tails kept, how many of them no client holds, and the bytes
    /// of the pieces of all.
    pub tails: usize,
    pub tails_idle: usize,
    pub tails_bytes: usize,
}

/// How long a client waits for a thread's last pieces to be read before it
/// is told they could not be.
const READ_WITHIN: Duration = Duration::from_secs(30);

/// An answer already given to a command id.
struct Answered {
    /// What the command was, so the same id with other contents is told
    /// apart. Never made from a secret ([`fingerprint`]).
    hash: u64,
    /// None once it was wiped: the command is known still, never applied
    /// again.
    bytes: Option<Bytes>,
    /// When it is wiped, for one that may hold what is told once.
    until: Option<Instant>,
}

/// Whose command, and its id.
type AnswerKey = (MemberId, String);

#[derive(Default)]
struct Answers {
    by_id: HashMap<AnswerKey, Answered>,
    order: VecDeque<AnswerKey>,
    /// Those to be wiped, the first due first, in the order of `order`.
    brief: VecDeque<(Instant, AnswerKey)>,
    /// The commands carried out once that run now ([`answer_once`]).
    running: HashMap<AnswerKey, Running>,
    /// The feed stops: nothing told once is kept any more.
    stopped: bool,
}

/// A command that runs, for a repeat of its id to wait on.
struct Running {
    hash: u64,
    /// It is a sign-in's finish ([`FINISHES_AT_ONCE`]).
    finishes: bool,
    /// Its answer, once there is one. Let go of with none, it failed.
    finished: watch::Receiver<Option<Bytes>>,
}

/// Takes a command's note off [`Answers::running`] as it goes, however its
/// run ended.
struct RunningNote {
    inner: Arc<Inner>,
    key: AnswerKey,
}

impl Drop for RunningNote {
    fn drop(&mut self) {
        locked(&self.inner.answers).running.remove(&self.key);
    }
}

impl Answers {
    /// The first answer to a command, if it was given one.
    fn first(&mut self, key: &AnswerKey, now: Instant) -> Option<&Answered> {
        self.lapse(now);
        self.by_id.get(key)
    }

    /// Keeps the first answer to a command, among the last `most`. One told
    /// once is known, and not kept, once the feed stops.
    fn keep(&mut self, key: AnswerKey, mut answered: Answered, most: usize) {
        if self.by_id.contains_key(&key) {
            return;
        }
        match answered.until {
            Some(_) if self.stopped => answered.bytes = None,
            Some(until) => self.brief.push_back((until, key.clone())),
            None => {}
        }
        self.by_id.insert(key.clone(), answered);
        self.order.push_back(key);
        while self.order.len() > most.max(1) {
            if let Some(oldest) = self.order.pop_front() {
                self.by_id.remove(&oldest);
                // Both are in the order they were kept.
                if self.brief.front().is_some_and(|(_, key)| *key == oldest) {
                    self.brief.pop_front();
                }
            }
        }
    }

    /// Lets go of the answers past their time: each is written over as its
    /// last holder (a line still sending it) goes.
    fn lapse(&mut self, now: Instant) {
        while self.brief.front().is_some_and(|(until, _)| *until <= now) {
            let Some((until, key)) = self.brief.pop_front() else { return };
            if let Some(kept) = self.by_id.get_mut(&key).filter(|kept| kept.until == Some(until)) {
                kept.bytes = None;
            }
        }
    }

    /// [`Answers::lapse`] for every one of them, whatever its time, as the
    /// feed stops.
    fn lapse_all(&mut self) {
        self.stopped = true;
        for (_, key) in std::mem::take(&mut self.brief) {
            if let Some(kept) = self.by_id.get_mut(&key) {
                kept.bytes = None;
            }
        }
    }
}

/// How often answers past their time are looked for, at most: with no
/// command asked meanwhile, one is wiped no later than this after it.
const LAPSE_EVERY: Duration = Duration::from_secs(10);

/// Wipes each answer that may hold what is told once as its time passes, and
/// all of them as the feed stops.
async fn lapse_answers(inner: Arc<Inner>, mut stopping: watch::Receiver<bool>) {
    let every = (inner.config.told_once_kept / 10).clamp(Duration::from_millis(10), LAPSE_EVERY);
    loop {
        tokio::select! {
            _ = tokio::time::sleep(every) => locked(&inner.answers).lapse(Instant::now()),
            _ = stopping.changed() => return locked(&inner.answers).lapse_all(),
        }
    }
}

/// How often live pictures kept past their time are looked for.
const LAPSE_SCREENS_EVERY: Duration = Duration::from_secs(15);

/// Lets go of each live picture kept past its time ([`KeptScreens::lapse`]),
/// and of all of them as the feed stops.
async fn lapse_screens(inner: Arc<Inner>, mut stopping: watch::Receiver<bool>) {
    loop {
        tokio::select! {
            _ = tokio::time::sleep(LAPSE_SCREENS_EVERY) => {
                let wanted: Vec<ThreadId> = inner.screens.threads().into_iter().filter(|thread| inner.open_conns(thread).iter().any(|conn| conn.defers_screens())).collect();
                inner.screens.lapse(&wanted, Instant::now());
            }
            _ = stopping.changed() => return inner.screens.clear(),
        }
    }
}

/// What a repeat of a command is told once its answer was wiped.
const ANSWER_GONE: &str = "this was answered already, and its answer is no longer kept: see how the Vault stands now, and ask anew if it is still needed";

struct Inner {
    config: Config,
    needs: Needs,
    mirror: Mutex<Mirror>,
    /// The revision of the copy, for those who wait for it to move.
    mirror_rev: watch::Sender<Revision>,
    /// The lines open now, and what a line saying hello must not miss.
    conns: Mutex<Conns>,
    /// Collections sent whole, as their frames. Locked inside the copy's
    /// lock, never the other way round.
    snapshots: Mutex<Snapshots>,
    tails: Tails,
    /// The newest live picture of each screen some line has held back, for a
    /// line that opens its thread next. Only a line's own state is locked
    /// inside it.
    screens: KeptScreens,
    answers: Mutex<Answers>,
    opened: Mutex<Opened>,
    times: Mutex<Times>,
    counts: Arc<Counts>,
    next_conn: AtomicU64,
    stopping: watch::Sender<bool>,
    /// Set when the hub stops to swap to a new release: the version.
    updating: Mutex<Option<String>>,
    /// The health row as the hub last set it, and as sent: at most once a
    /// second, each time the frame every client is sent.
    health_in: watch::Sender<Option<Health>>,
    health_out: watch::Sender<Option<Bytes>>,
    /// The `secrets.pill.link` form lines served now, at most
    /// [`SECRET_INTAKE_LINES`] at once.
    intake_lines: Arc<Semaphore>,
}

/// The lines open now, and the devices revoked while a line says hello.
///
/// Who a device is takes a read to tell ([`crate::needs::Devices::who`]),
/// and its line is among the open ones only after it. A device revoked in
/// between has no line here to cut, so the revoke is noted while any hello
/// is under way, and each hello is held against what was noted since it
/// began as its line is let in ([`Handshake::admit`]). All of it is under the
/// one lock: a revoke either finds the line open or is found by it.
///
/// Reads as the map of open lines.
#[derive(Default)]
struct Conns {
    active: HashMap<u64, Arc<Conn>>,
    /// The hellos under way, each with `revoke_seq` as it began.
    handshakes: HashMap<u64, u64>,
    next_handshake: u64,
    /// Counts the revokes noted.
    revoke_seq: u64,
    /// The devices revoked since the oldest hello under way began: which
    /// revoke was the last, and its reason. Empty while there is none.
    recent_revokes: HashMap<String, (u64, String)>,
}

impl std::ops::Deref for Conns {
    type Target = HashMap<u64, Arc<Conn>>;

    fn deref(&self) -> &Self::Target {
        &self.active
    }
}

impl Conns {
    fn begin_handshake(&mut self) -> u64 {
        self.next_handshake += 1;
        self.handshakes.insert(self.next_handshake, self.revoke_seq);
        self.next_handshake
    }

    /// Notes a revoke for the hellos under way, if there are any.
    fn note_revoke(&mut self, device: &str, reason: &str) {
        if self.handshakes.is_empty() {
            return;
        }
        self.revoke_seq += 1;
        self.recent_revokes.insert(device.to_owned(), (self.revoke_seq, reason.to_owned()));
    }

    /// The hello `id` is over: why `device` was revoked since it began, if
    /// it was. What no hello still under way could need is let go.
    fn end_handshake(&mut self, id: u64, device: Option<&str>) -> Option<String> {
        let began = self.handshakes.remove(&id)?;
        let revoked = device.and_then(|device| self.recent_revokes.get(device)).filter(|(seq, _)| *seq > began).map(|(_, reason)| reason.clone());
        match self.handshakes.values().min().copied() {
            Some(oldest) => self.recent_revokes.retain(|_, (seq, _)| *seq > oldest),
            None => self.recent_revokes.clear(),
        }
        revoked
    }
}

/// A hello under way, from before its device is looked up until its line is
/// let in or refused. Dropped, however that ends (its task aborted too), it
/// is over.
struct Handshake<'a> {
    inner: &'a Arc<Inner>,
    /// None once it is over.
    id: Option<u64>,
}

impl<'a> Handshake<'a> {
    fn begin(inner: &'a Arc<Inner>) -> Handshake<'a> {
        let id = locked(&inner.conns).begin_handshake();
        Handshake { inner, id: Some(id) }
    }

    /// Lets `conn` in among the open lines, or says why not: its device was
    /// revoked since the hello began, or the feed is stopping. One not let in
    /// is counted nowhere and was sent nothing.
    fn admit(mut self, conn: &Arc<Conn>) -> Result<ConnGuard, (ByeWhy, String)> {
        let inner = self.inner;
        let mut conns = locked(&inner.conns);
        if let Some(reason) = self.id.take().and_then(|id| conns.end_handshake(id, conn.device.as_deref())) {
            return Err((ByeWhy::Token, reason));
        }
        if inner.stopped() {
            drop(conns);
            return Err(goodbye(inner));
        }
        conns.active.insert(conn.id, conn.clone());
        Counts::add(&inner.counts.clients, 1);
        Counts::add(&inner.counts.connected, 1);
        // Made with the lock held, the last thing here: it takes that lock
        // itself as it is dropped.
        Ok(ConnGuard {
            inner: inner.clone(),
            conn: conn.clone(),
            removed: false,
            unfocused: false,
            released: false,
            line_closed: false,
            disconnected: false,
        })
    }
}

impl Drop for Handshake<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            locked(&self.inner.conns).end_handshake(id, None);
        }
    }
}

/// An open line, from being let in until everything kept for it is let go:
/// each step is taken once, by [`ConnGuard::finish`] as the line ends or,
/// whichever of them are left, as this is dropped (the line's task aborted
/// at any wait of it, or a panic in it).
struct ConnGuard {
    inner: Arc<Inner>,
    conn: Arc<Conn>,
    removed: bool,
    unfocused: bool,
    released: bool,
    line_closed: bool,
    disconnected: bool,
}

impl ConnGuard {
    /// Off the open lines: nothing is broadcast to it any more.
    fn remove(&mut self) {
        if !std::mem::replace(&mut self.removed, true) {
            locked(&self.inner.conns).active.remove(&self.conn.id);
        }
    }

    /// A line that closes is no longer a device in use: tells the hub so,
    /// if the line negotiated notifications and it was not told yet.
    fn unfocus(&self) -> Option<crate::needs::Fut<'static, ()>> {
        if self.unfocused || !self.conn.has_feature(pill_proto::notifications::NOTIFICATIONS_FEATURE) {
            return None;
        }
        let (inner, conn) = (self.inner.clone(), self.conn.clone());
        Some(Box::pin(async move {
            let unfocus = crate::needs::DeviceNotice::Focus(pill_proto::notifications::Focus { focused: false, surface: None });
            inner.needs.devices.notifications(conn.member.clone(), conn.device.clone(), conn.id, unfocus).await;
        }))
    }

    /// Lets go of the tails it holds, and ends its queue.
    fn release(&mut self) {
        if std::mem::replace(&mut self.released, true) {
            return;
        }
        let (inner, conn) = (&self.inner, &self.conn);
        let held: Vec<ThreadId> = {
            let mut state = conn.lock();
            Counts::add(&inner.counts.lagged, state.lagged);
            state.threads.drain().map(|(thread, _)| thread).collect()
        };
        for thread in held {
            if let Some(tail) = inner.tails.get(&thread) {
                tail.detach(conn);
            }
            inner.release(&thread);
        }
        conn.close();
    }

    /// The rows are told the line closed, its tasks ended, and it is no
    /// longer counted.
    fn end(&mut self) {
        if !std::mem::replace(&mut self.line_closed, true) {
            self.inner.needs.rows.line_closed(self.conn.id);
        }
        if !std::mem::replace(&mut self.disconnected, true) {
            self.inner.counts.connected.fetch_sub(1, Ordering::Relaxed);
            let_go_idle_snapshots(&self.inner);
        }
    }

    /// The line has ended: every step, in order. Aborted at a wait, the step
    /// waited on and those after it are the drop's. Borrowed, never taken: the
    /// guard stays where the line's tasks are dropped before it.
    async fn finish(&mut self, tasks: &mut JoinSet<()>) {
        self.remove();
        if let Some(unfocus) = self.unfocus() {
            unfocus.await;
        }
        self.unfocused = true;
        self.release();
        tasks.shutdown().await;
        // Every read of the line has ended: nothing kept for it alone is
        // made again after this.
        self.end();
    }
}

impl Drop for ConnGuard {
    fn drop(&mut self) {
        self.remove();
        // Best effort: with no runtime left, nobody is there to be told.
        if let (Some(unfocus), Ok(runtime)) = (self.unfocus(), tokio::runtime::Handle::try_current()) {
            runtime.spawn(unfocus);
        }
        self.unfocused = true;
        self.release();
        self.end();
    }
}

/// How a frame for one line went ([`Feed::to_lines`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinePush {
    /// Queued for it.
    Sent,
    /// Its queue had no room: nothing was queued.
    Full,
    /// The line has ended, or there is none by that number.
    Gone,
    /// Its sender no longer wanted it sent (`still` said no, looked at as
    /// it would have been queued): nothing was queued
    /// ([`Feed::to_line_wait`]).
    Withdrawn,
}

/// What a connection holds until the hub knows who it is from
/// ([`Feed::serve_held`]): dropped where it ends before that.
pub trait Held: Send {
    /// It is known: held no more. False where it was taken back meanwhile:
    /// the connection is on its way out, and is let in no further.
    fn let_in(self: Box<Self>) -> bool;
}

/// Lets go of what a connection holds, now it is known. False: it ends here.
fn let_in(held: &mut Option<Box<dyn Held>>) -> bool {
    held.take().is_none_or(|held| held.let_in())
}

/// The feed to clients. Cheap to clone.
#[derive(Clone)]
pub struct Feed {
    inner: Arc<Inner>,
}

/// A [`Feed`] held weakly, by what its own needs hold ([`Needs`]): neither
/// then keeps the other once the hub lets go of the feed.
#[derive(Clone)]
pub struct WeakFeed(std::sync::Weak<Inner>);

impl WeakFeed {
    pub fn upgrade(&self) -> Option<Feed> {
        self.0.upgrade().map(|inner| Feed { inner })
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Feed {
    pub fn downgrade(&self) -> WeakFeed {
        WeakFeed(Arc::downgrade(&self.inner))
    }

    /// Reads every row clients hold and starts following the record.
    /// Returns once the feed can serve.
    pub async fn start(config: Config, needs: Needs) -> Result<Feed, String> {
        let whole = needs.rows.whole(SyncCollection::ALL.to_vec()).await?;
        let mut mirror = Mirror::new(config.packing, config.markers_kept);
        mirror.set_rev_gaps(needs.rows.rev_gaps().await?);
        mirror.load(whole.rows, whole.rev);
        let counts = Arc::new(Counts::default());
        let keeping = Keeping {
            pieces: config.screen_pieces.max(1),
            bytes: config.screen_bytes,
            fill_tries: config.fill_tries,
            fill_wait: config.fill_wait,
            packing: config.packing,
            idle_tails: config.idle_tails,
            idle_bytes: config.idle_bytes,
        };
        let now = Instant::now();
        let mut times = Times::new(whole.rev, now);
        times.note(whole.rev, now, config.warmth.lately);
        let inner = Arc::new(Inner {
            tails: Tails::new(needs.pieces.clone(), keeping, counts.clone()),
            mirror: Mutex::new(mirror),
            snapshots: Mutex::new(Snapshots::new(config.snapshot_bytes)),
            mirror_rev: watch::channel(whole.rev).0,
            conns: Mutex::new(Conns::default()),
            screens: KeptScreens::default(),
            answers: Mutex::new(Answers::default()),
            opened: Mutex::new(Opened::default()),
            times: Mutex::new(times),
            counts,
            next_conn: AtomicU64::new(1),
            stopping: watch::channel(false).0,
            updating: Mutex::new(None),
            health_in: watch::channel(None).0,
            health_out: watch::channel(None).0,
            intake_lines: Arc::new(Semaphore::new(SECRET_INTAKE_LINES)),
            config,
            needs,
        });
        tokio::spawn(pump(inner.clone()));
        tokio::spawn(board_frames(inner.clone()));
        tokio::spawn(send_health(inner.clone()));
        tokio::spawn(lapse_answers(inner.clone(), inner.stopping.subscribe()));
        tokio::spawn(lapse_screens(inner.clone(), inner.stopping.subscribe()));
        Ok(Feed { inner })
    }

    /// Serves one client on a connection the hub accepted, until it ends.
    /// The connection is the plain byte stream, before the WebSocket
    /// handshake; behind TLS, the stream TLS gives.
    pub async fn serve<S>(&self, io: S)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        self.serve_held(io, None).await
    }

    /// As [`Feed::serve`], with what the connection holds while the hub does
    /// not know who it is from (`held`: its place among those,
    /// `pill-hub`'s `knocks`): let go once its token is a paired device's, its
    /// pairing link is found good or it is one of the secret forms served
    /// ([`SECRET_INTAKE_LINES`]), or as the connection ends.
    pub async fn serve_held<S>(&self, io: S, held: Option<Box<dyn Held>>)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let mut config = WebSocketConfig::default();
        config.max_message_size = Some(self.inner.config.inbound_most);
        config.max_frame_size = Some(self.inner.config.inbound_most);
        let hello = self.inner.config.hello_within;
        // Until its token is a paired device's, a connection is read no
        // further than its handshake and a hello: nobody unknown has the
        // hub hold a dictation's worth of bytes.
        let gate = Arc::new(Gate::new(self.inner.config.hello_most.saturating_add(HANDSHAKE_MOST)));
        let io = Metered::new(io, gate.clone());
        match tokio::time::timeout(hello, tokio_tungstenite::accept_async_with_config(io, Some(config))).await {
            Ok(Ok(socket)) => {
                let (say, hear) = socket.split();
                serve(self.inner.clone(), say, SocketHear { stream: hear, gate: Some(gate) }, held).await
            }
            _ => Counts::add(&self.inner.counts.refused, 1),
        }
    }

    /// Serves one client on a WebSocket the hub has already accepted.
    pub async fn serve_socket<S>(&self, socket: WebSocketStream<S>)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let (say, hear) = socket.split();
        serve(self.inner.clone(), say, SocketHear { stream: hear, gate: None }, None).await;
    }

    /// Serves one client whose messages reach the hub whole already, over no
    /// socket of the feed's own (a screen's end-to-end stream): `line` is the
    /// feed's end of a [`DirectLine`]. The same line as [`Feed::serve_held`]'s
    /// in everything but the WebSocket: the same bounds on what is taken
    /// before and after the client is known, the same goodbyes and close
    /// codes, and nothing copied, masked or framed on the way.
    pub async fn serve_channel(&self, line: DirectLine, held: Option<Box<dyn Held>>) {
        let DirectLine { say, mut hear } = line;
        hear.most = self.inner.config.inbound_most;
        hear.unknown = Some(self.inner.config.hello_most.saturating_add(HANDSHAKE_MOST));
        serve(self.inner.clone(), say, hear, held).await;
    }

    /// The workspace's health row, whole, as the hub works it out. Every
    /// client is sent it after `welcome`, and again when it changes, at
    /// most once a second: rows set in between are taken together, the
    /// last one sent. The same row set again sends nothing.
    pub fn health(&self, row: Health) {
        self.inner.health_in.send_if_modified(|held| {
            if held.as_ref() == Some(&row) {
                return false;
            }
            *held = Some(row);
            true
        });
    }

    /// A frame for one member's devices alone, those connected now: the
    /// address a sign-in asks to be opened, which can carry a secret. It is
    /// kept nowhere, so a device that connects later is not sent it.
    /// Returns how many lines it went to.
    pub fn to_member(&self, member: &MemberId, frame: &FeedFrame) -> usize {
        let bytes = self.inner.frame(frame);
        let conns: Vec<Arc<Conn>> = locked(&self.inner.conns).values().filter(|conn| &conn.member == member).cloned().collect();
        conns.iter().filter(|conn| conn.push_kept(bytes.clone())).count()
    }

    /// A frame for one member's devices alone, those connected now, whose
    /// client has `feature` (a notification, for clients that take them)
    /// and that `allow` lets have it, by the device the line belongs to.
    /// Kept nowhere. Returns the devices it went to, as the hub names them
    /// (a line that named none is counted, unnamed).
    pub fn to_member_with(&self, member: &MemberId, feature: &str, allow: &dyn Fn(Option<&str>) -> bool, frame: &FeedFrame) -> Vec<Option<String>> {
        let conns: Vec<Arc<Conn>> = locked(&self.inner.conns).values().filter(|conn| &conn.member == member && conn.has_feature(feature)).cloned().collect();
        let conns: Vec<Arc<Conn>> = conns.into_iter().filter(|conn| allow(conn.device.as_deref())).collect();
        if conns.is_empty() {
            return Vec::new();
        }
        let bytes = self.inner.frame(frame);
        conns.iter().filter(|conn| conn.push_kept(bytes.clone())).map(|conn| conn.device.clone()).collect()
    }

    /// Usage that landed, for every line that asked for a live usage
    /// dashboard. Returns how many lines it went to.
    pub fn usage_tick(&self, tick: &pill_proto::usage::UsageTick) -> usize {
        let conns: Vec<Arc<Conn>> =
            locked(&self.inner.conns).values().filter(|conn| conn.usage_live.load(std::sync::atomic::Ordering::Relaxed)).cloned().collect();
        if conns.is_empty() {
            return 0;
        }
        let bytes = self.inner.frame(&FeedFrame::UsageTick(tick.clone()));
        conns.iter().filter(|conn| conn.push_kept(bytes.clone())).count()
    }

    /// Whether a client has `thread` open now: a computer-use node takes
    /// live frames only of threads someone watches.
    pub fn watching(&self, thread: &ThreadId) -> bool {
        self.inner.tails.get(thread).is_some_and(|tail| !tail.open_conns().is_empty())
    }

    /// One live picture of the desktop an open thread drives with computer
    /// use, for the lines that have that thread on screen
    /// ([`ClientFrame::Open`](pill_proto::client::ClientFrame::Open)) and
    /// no other. A line that opens the thread later waits for the next. A
    /// line with no room for it is passed over. One on a slow link that
    /// asked for it ([`CUA_FRAME_DEFERRAL_FEATURE`]) is told in words what
    /// it shows, and the newest is held in memory until it asks for it, it
    /// closes the thread or the hold ends ([`Feed::cua_ended`]); and a while
    /// past the line itself, for the one its client dials next. It is kept
    /// nowhere else. Returns how many lines the picture went to.
    pub fn cua_pip(&self, frame: &pill_proto::cua::CuaPipFrameEvent) -> usize {
        self.screen("", LiveScreenHeld::from(frame), frame.data_base64.len(), || FeedFrame::CuaPip(frame.clone()))
    }

    /// A thread drives a desktop with computer use no more: what was held
    /// back of its picture goes, on every line, and a client told of it is
    /// told it is no more.
    pub fn cua_ended(&self, thread: &ThreadId) {
        self.screen_ended(Some(thread), "");
    }

    /// An integration session ended, as [`Feed::cua_ended`].
    pub fn integration_screen_ended(&self, session: &pill_proto::IntegrationSessionId) {
        self.screen_ended(None, session.as_str());
    }

    fn screen_ended(&self, thread: Option<&ThreadId>, slot: &str) {
        self.inner.screens.ended(thread, slot);
        let conns: Vec<Arc<Conn>> = match thread {
            Some(thread) => self.inner.open_conns(thread),
            None => locked(&self.inner.conns).values().cloned().collect(),
        };
        for conn in conns {
            for thread in conn.end_screen(thread, slot) {
                let session = (!slot.is_empty()).then(|| slot.parse().ok()).flatten();
                conn.push_screen_ended(&thread, slot, self.inner.frame(&FeedFrame::LiveScreenHeld(LiveScreenHeld::ended(thread.clone(), session))));
            }
        }
    }

    /// A live picture of `slot` (empty for computer use, an integration
    /// session's id) that shows what `words` say, to the lines that have
    /// its thread open and may see it ([`owners_alone`]); or the words, to
    /// one it is held back from.
    fn screen(&self, slot: &str, words: LiveScreenHeld, size: usize, frame: impl FnOnce() -> FeedFrame) -> usize {
        let thread = words.thread_id.clone();
        let open = self.screen_conns(&thread, slot);
        if open.is_empty() && !self.inner.screens.has(&thread, slot) {
            return 0;
        }
        let picture = ScreenPicture { frame: Arc::new(frame()), size, seq: words.seq };
        let words = Arc::new(ScreenWords { bytes: self.inner.frame(&FeedFrame::LiveScreenHeld(words.clone())), words });
        let wanted = open.iter().any(|conn| conn.defers_screens());
        self.inner.screens.put(&thread, slot, &words, &picture, wanted, Instant::now());
        // Looked at again once it is kept: a line that opened the thread
        // meanwhile is among these, or finds this one kept, not the last.
        let conns = self.screen_conns(&thread, slot);
        // Packed once, and only if a line takes it.
        let mut packed: Option<Bytes> = None;
        let mut went = 0;
        for conn in &conns {
            if conn.hold_screen(&thread, slot, &picture, &words) {
                continue;
            }
            let bytes = packed.get_or_insert_with(|| self.inner.frame(&picture.frame)).clone();
            if conn.push_screen(&thread, slot, &picture, &words, bytes) {
                went += 1;
            } else {
                // Held back since it was looked at, if it is now.
                conn.hold_screen(&thread, slot, &picture, &words);
            }
        }
        went
    }

    /// The members whose lines have `thread` on screen now, each once.
    pub fn viewers(&self, thread: &ThreadId) -> Vec<MemberId> {
        let mut members: Vec<MemberId> = Vec::new();
        for conn in self.inner.tails.get(thread).map(|tail| tail.open_conns()).unwrap_or_default() {
            if !members.contains(&conn.member) {
                members.push(conn.member.clone());
            }
        }
        members
    }

    /// A frame of `thread`'s for the lines of `members` that have it on
    /// screen and no other: kept nowhere, never dropped for want of room. A
    /// line that opens the thread later is told through
    /// [`crate::needs::Devices::opened`]. Returns how many lines it went to.
    pub fn to_viewers(&self, thread: &ThreadId, members: &[MemberId], frame: &FeedFrame) -> usize {
        let Some(tail) = self.inner.tails.get(thread) else {
            return 0;
        };
        let conns: Vec<Arc<Conn>> = tail.open_conns().into_iter().filter(|conn| members.contains(&conn.member)).collect();
        if conns.is_empty() {
            return 0;
        }
        let bytes = self.inner.frame(frame);
        conns.iter().filter(|conn| conn.push_open(thread, bytes.clone())).count()
    }

    /// The lines that have `thread` open and may be sent a live picture of
    /// `slot`, or told of it.
    fn screen_conns(&self, thread: &ThreadId, slot: &str) -> Vec<Arc<Conn>> {
        let conns = self.inner.open_conns(thread);
        if owners_alone(slot) {
            self.owners_of(conns)
        } else {
            conns
        }
    }

    /// Those of `conns` that are an owner's: a metered integration session
    /// is a browser or a simulator signed in as the owner, and its live view
    /// drives it, so no other member's line is sent either (as none reads
    /// them, [`Wanted::IntegrationSessionFrames`]).
    fn owners_of(&self, mut conns: Vec<Arc<Conn>>) -> Vec<Arc<Conn>> {
        if !conns.is_empty() {
            let mirror = locked(&self.inner.mirror);
            conns.retain(|conn| mirror.owners.contains(&conn.member));
        }
        conns
    }

    /// One live frame of a metered integration session (NI-P4), for the
    /// owner's lines that have its thread on screen and no other, as
    /// [`Feed::cua_pip`]: passed over by a line with no room, and held back
    /// from one that asked for that.
    /// A session of no thread goes to none. Returns how many lines it went
    /// to.
    pub fn integration_pip(&self, frame: &pill_proto::IntegrationPipFrameEvent) -> usize {
        let Some(words) = frame.held() else {
            return 0;
        };
        self.screen(frame.session_id.as_str(), words, frame.data_base64.len(), || FeedFrame::IntegrationPip(frame.clone()))
    }

    /// A running cloud browser's whole live view, as it arrives or changes
    /// (NI-P4), for the owner's lines that have its thread on screen and no other,
    /// as [`Feed::integration_pip`]: kept nowhere, the newest of a session's
    /// in place of one still waiting (its own slot, never a frame's). A line
    /// that missed it reads it with the session's frames. A session of no
    /// thread goes to none. Returns how many lines it went to.
    pub fn integration_session_live_url(&self, event: &pill_proto::IntegrationSessionLiveUrlEvent) -> usize {
        let Some(thread) = event.thread_id.as_ref() else {
            return 0;
        };
        let Some(tail) = self.inner.tails.get(thread) else {
            return 0;
        };
        let conns = self.owners_of(tail.open_conns());
        if conns.is_empty() {
            return 0;
        }
        let bytes = self.inner.frame(&FeedFrame::IntegrationSessionLiveUrl(event.clone()));
        let slot = format!("live:{}", event.session_id);
        conns.iter().filter(|conn| conn.push_pip_slot(thread, &slot, bytes.clone())).count()
    }

    /// A frame for each of `lines` alone (the feed's own numbers for them,
    /// as [`crate::needs::Rows::ask_on`] is given), kept nowhere: a
    /// terminal's events to the lines that watch it. `bounded`: a
    /// terminal's output, queued only while a line's queue has room for it
    /// and the line's terminal output stays within its own budget
    /// ([`crate::conn::TERMINAL_FRAMES_MOST`],
    /// [`crate::conn::TERMINAL_BYTES_MOST`], far below the queue's bound,
    /// so a chatty terminal is told it lagged before it starves the line's
    /// other sync; [`LinePush::Full`] when not, and nothing queued);
    /// otherwise it must arrive, and is queued whatever waits. A line that
    /// has ended is [`LinePush::Gone`].
    pub fn to_lines(&self, lines: &[u64], frame: &FeedFrame, bounded: bool) -> Vec<(u64, LinePush)> {
        let conns: Vec<(u64, Option<Arc<Conn>>)> = {
            let held = locked(&self.inner.conns);
            lines.iter().map(|line| (*line, held.get(line).cloned())).collect()
        };
        let bytes = self.inner.frame(frame);
        conns
            .into_iter()
            .map(|(line, conn)| {
                let push = match conn {
                    None => LinePush::Gone,
                    Some(conn) if bounded => {
                        if conn.try_push_terminal(bytes.clone()) {
                            LinePush::Sent
                        } else if conn.is_closed() {
                            LinePush::Gone
                        } else {
                            LinePush::Full
                        }
                    }
                    Some(conn) => {
                        if conn.push_kept(bytes.clone()) {
                            LinePush::Sent
                        } else {
                            LinePush::Gone
                        }
                    }
                };
                (line, push)
            })
            .collect()
    }

    /// Whether line `line` is among the open ones. Said no before the rows
    /// hear it closed ([`crate::needs::Rows::line_closed`]), so what is kept
    /// for a line and then finds it open is always there for that to let go.
    pub fn line_open(&self, line: u64) -> bool {
        locked(&self.inner.conns).contains_key(&line)
    }

    /// A terminal's output for line `line` alone, as [`Feed::to_lines`]
    /// bounded, waiting `wait` at most for the room it lacks: a replay
    /// pushed with backpressure, never a burst into a full queue.
    /// [`LinePush::Full`] when no room was made in time.
    ///
    /// `still` is asked under the line's own queue lock, at the moment the
    /// frame would be queued (and each time room is looked for): when it
    /// says no, nothing is queued ([`LinePush::Withdrawn`]). A frame
    /// another sender queues once `still` would say no (a `Lagged`) is
    /// thereby never overtaken. `still` may take its sender's own locks,
    /// which must never be held while pushing to a line.
    pub async fn to_line_wait(&self, line: u64, frame: &FeedFrame, wait: Duration, still: &(dyn Fn() -> bool + Send + Sync)) -> LinePush {
        let Some(conn) = locked(&self.inner.conns).get(&line).cloned() else {
            return LinePush::Gone;
        };
        let bytes = self.inner.frame(frame);
        match tokio::time::timeout(wait, conn.push_terminal_wait(bytes, still)).await {
            Ok(crate::conn::Queued::Sent) => LinePush::Sent,
            Ok(crate::conn::Queued::Withdrawn) => LinePush::Withdrawn,
            Ok(crate::conn::Queued::Ended) => LinePush::Gone,
            Err(_) if conn.is_closed() => LinePush::Gone,
            Err(_) => LinePush::Full,
        }
    }

    /// A device's access was taken away: each line it has open is sent
    /// `bye` (`token`, with `reason`) at once and closed, before anything
    /// else waiting for it, and no command of it still waiting its turn is
    /// applied. The hub calls this when it revokes a device (or its
    /// member: once for each of the member's devices). Its next dial is
    /// refused by [`Devices::who`](crate::needs::Devices::who) as before. A
    /// line of it still saying hello is not among the open ones yet: it is
    /// refused with the same `bye` instead of let in, and not counted here.
    /// Returns how many open lines were cut.
    pub fn revoke(&self, device: &str, reason: &str) -> usize {
        let conns: Vec<Arc<Conn>> = {
            let mut conns = locked(&self.inner.conns);
            conns.note_revoke(device, reason);
            conns.values().filter(|conn| conn.device.as_deref() == Some(device)).cloned().collect()
        };
        for conn in &conns {
            conn.cut(reason);
        }
        conns.len()
    }

    /// Tells every client the hub is updating to `version` and ends their
    /// connections: they keep their screens and dial again shortly.
    pub fn stop_for_update(&self, version: &str) {
        *locked(&self.inner.updating) = Some(version.to_owned());
        self.stop();
    }

    /// Tells every client the hub is stopping and ends their connections.
    pub fn stop(&self) {
        self.inner.stopping.send_replace(true);
        self.inner.tails.stop();
    }

    pub fn stats(&self) -> Stats {
        let inner = &self.inner;
        let counts = &inner.counts;
        let (rev, rows, rows_json, tombs) = {
            let mirror = locked(&inner.mirror);
            (mirror.rev, mirror.sizes(), mirror.bytes(), [mirror.tombs(0).0, mirror.tombs(1).0, mirror.tombs(2).0])
        };
        let (tails, tails_idle, tails_bytes) = inner.tails.size();
        Stats {
            rev,
            connected: Counts::get(&counts.connected),
            clients: Counts::get(&counts.clients),
            refused: Counts::get(&counts.refused),
            unread_frames: Counts::get(&counts.unread_frames),
            batches: Counts::get(&counts.batches),
            rows_frames: Counts::get(&counts.rows_frames),
            rows_bytes: Counts::get(&counts.rows_bytes),
            piece_frames: Counts::get(&counts.piece_frames),
            piece_bytes: Counts::get(&counts.piece_bytes),
            other_frames: Counts::get(&counts.other_frames),
            other_bytes: Counts::get(&counts.other_bytes),
            catch_ups: Counts::get(&counts.catch_ups),
            wholes: Counts::get(&counts.wholes),
            record_reads: Counts::get(&counts.record_reads),
            snapshot_hits: Counts::get(&counts.snapshot_hits),
            snapshot_misses: Counts::get(&counts.snapshot_misses),
            tombs,
            snapshot_bytes: locked(&inner.snapshots).size().1,
            lagged: Counts::get(&counts.lagged)
                + locked(&inner.conns).values().map(|conn| conn.lock().lagged).sum::<u64>(),
            stalls: Counts::get(&counts.stalls),
            pieces_in: Counts::get(&counts.pieces_in),
            fills: Counts::get(&counts.fills),
            holes: Counts::get(&counts.holes),
            commands: Counts::get(&counts.commands),
            repeats: Counts::get(&counts.repeats),
            rows,
            rows_json,
            tails,
            tails_idle,
            tails_bytes,
        }
    }

    /// With [`Config::measure`]: how long each live piece took from
    /// reaching the feed to its write to a client's socket returning, in
    /// microseconds. Taking them empties the list.
    pub fn delays(&self) -> Vec<u32> {
        std::mem::take(&mut *locked(&self.inner.counts.delays))
    }
}

impl Inner {
    fn stopped(&self) -> bool {
        *self.stopping.borrow()
    }

    /// A client's interest in a thread ended. The tail of one that is gone
    /// or archived is not kept for whoever comes back. Looked at after the
    /// release: a thread archived from then on is seen to by [`pump`].
    fn release(&self, thread: &ThreadId) {
        self.tails.release(thread);
        if !locked(&self.mirror).lives(thread) {
            self.tails.evict_idle(thread);
        }
    }

    fn frame(&self, frame: &FeedFrame) -> Bytes {
        encode(frame, self.config.packing)
    }

    /// The lines that have `thread` on screen now.
    fn open_conns(&self, thread: &ThreadId) -> Vec<Arc<Conn>> {
        self.tails.get(thread).map(|tail| tail.open_conns()).unwrap_or_default()
    }

    /// How a line on a slow link is paced.
    fn slow(&self) -> Slow {
        Slow { every: self.config.slow_batch, packing: Packing { level: self.config.slow_level, ..self.config.packing } }
    }

    fn limits(&self) -> Limits {
        Limits {
            frames: self.config.queue_frames.max(1),
            bytes: self.config.queue_bytes.max(1),
            held: self.config.held_most.max(1),
            low: self.config.queue_bytes / 16,
        }
    }
}

// ---------------------------------------------------------------------------
// Rows: the pump
// ---------------------------------------------------------------------------

/// Follows the record: whenever its revision has moved, reads what changed
/// into the feed's copy and offers the same to every client. Batches are
/// never closer together than the set time, and a change that comes after
/// a quiet spell goes out at once.
async fn pump(inner: Arc<Inner>) {
    let mut follow = inner.needs.rows.follow();
    let mut stopping = inner.stopping.subscribe();
    let every = inner.config.batch;
    let mut last = Instant::now().checked_sub(every).unwrap_or_else(Instant::now);
    let mut unread = DeliverablesUnread::default();
    loop {
        let at = locked(&inner.mirror).rev;
        if *follow.borrow_and_update() <= at {
            let due = unread.due();
            tokio::select! {
                changed = follow.changed() => {
                    if changed.is_err() {
                        return;
                    }
                }
                // Nothing moved since: what was not told while the read
                // failed is told now.
                _ = tokio::time::sleep_until(due.unwrap_or_else(Instant::now).into()), if due.is_some() => {
                    tell_deliverables(&inner, at, &mut unread).await;
                }
                _ = stopping.changed() => return,
            }
            continue;
        }
        tokio::time::sleep_until((last + every).into()).await;
        if inner.stopped() {
            return;
        }
        // Whether the copy moved: then the boards watched are told, once the
        // copy's lock is let go.
        let mut moved = false;
        match inner.needs.rows.since(SyncCollection::ALL.to_vec(), at).await {
            Ok(Since::Changes { rev, changes }) => {
                if rev > at {
                    let ended: Vec<ThreadId> = changes.iter().filter_map(ended_thread).collect();
                    let mut mirror = locked(&inner.mirror);
                    let batch = Arc::new(mirror.apply(changes, rev));
                    // Offered with the copy still locked: a client whose
                    // catch-up is being put together at this moment gets
                    // either the copy before this batch and then the
                    // batch, or the copy after it.
                    for conn in locked(&inner.conns).values() {
                        conn.offer_rows(&batch);
                    }
                    drop(mirror);
                    for thread in &ended {
                        inner.tails.evict_idle(thread);
                    }
                    Counts::add(&inner.counts.batches, 1);
                    inner.mirror_rev.send_replace(rev);
                    locked(&inner.times).note(rev, Instant::now(), inner.config.warmth.lately);
                    moved = true;
                } else {
                    // The record says it moved and reads as it was: look
                    // again shortly.
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            }
            Ok(Since::TooFar) => match inner.needs.rows.whole(SyncCollection::ALL.to_vec()).await {
                Ok(whole) => {
                    let mut mirror = locked(&inner.mirror);
                    mirror.load(whole.rows, whole.rev);
                    for conn in locked(&inner.conns).values() {
                        conn.fall_behind();
                    }
                    let ended: Vec<ThreadId> = inner.tails.idle().into_iter().filter(|thread| !mirror.lives(thread)).collect();
                    drop(mirror);
                    for thread in &ended {
                        inner.tails.evict_idle(thread);
                    }
                    inner.mirror_rev.send_replace(whole.rev);
                    // What changed is not known one by one any more.
                    tell_deliverables_any(&inner);
                    unread.told();
                }
                Err(why) => {
                    eprintln!("pill-sync: the record could not be read whole: {why}");
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
            },
            Err(why) => {
                eprintln!("pill-sync: the record's changes could not be read: {why}");
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
        if moved {
            tell_boards(&inner, at).await;
            tell_deliverables(&inner, at, &mut unread).await;
        }
        last = Instant::now();
    }
}

/// The thread a change archives or takes away.
fn ended_thread(change: &Change) -> Option<ThreadId> {
    match change {
        Change::Put { row: AnyRow::Thread(thread) } if thread.state == pill_proto::ThreadState::Archived => Some(thread.id.clone()),
        Change::Gone { row, .. } if row.kind == pill_proto::RowKind::Thread => ThreadId::parse(&row.id).ok(),
        _ => None,
    }
}

// What `tell_boards` and `tell_deliverables` ask for (`board_touched`,
// `board_schedules_touched`, `deliverables_touched`) is asked from the
// copy's own revision before a batch, never from one a client kept: the copy
// starts past every revision a rollback left dead, so theirs never is one.

/// Tells each client watching a message board that it changed after `at`,
/// which of its channels, and whether its schedules moved: the board's rows
/// are in no collection, so no batch carries them. Nothing is read when
/// nobody watches a board.
async fn tell_boards(inner: &Inner, at: Revision) {
    let watching: Vec<(Arc<Conn>, ProjectId)> = locked(&inner.conns)
        .values()
        .filter_map(|conn| locked(&conn.board).as_ref().map(|sub| (conn.clone(), sub.project.clone())))
        .collect();
    if watching.is_empty() {
        return;
    }
    let mut projects: Vec<ProjectId> = watching.iter().map(|(_, project)| project.clone()).collect();
    projects.sort();
    projects.dedup();
    // Neither read is made again for this batch (`at` has moved on). A
    // failed channels read returns before the schedules are read, so it
    // drops their flag too; a failed schedules read drops only its flag and
    // the channels are told all the same. The Board heals either on the next
    // change it is told, when its Leases or Schedules tab is shown holding a
    // read older than a few seconds, or when its line comes back.
    let touched = match inner.needs.rows.board_touched(projects.clone(), at).await {
        Ok(touched) => touched,
        Err(why) => {
            eprintln!("pill-sync: what changed on the message boards could not be read: {why}");
            return;
        }
    };
    let scheduled = inner.needs.rows.board_schedules_touched(projects, at).await.unwrap_or_else(|why| {
        eprintln!("pill-sync: the message boards' schedules could not be read: {why}");
        Vec::new()
    });
    if touched.is_empty() && scheduled.is_empty() {
        return;
    }
    let rev = locked(&inner.mirror).rev;
    let mut by_project: HashMap<ProjectId, (Vec<BoardChannelId>, bool)> = HashMap::new();
    for (project, channel) in touched {
        by_project.entry(project).or_default().0.push(channel);
    }
    for project in scheduled {
        by_project.entry(project).or_default().1 = true;
    }
    for (project, (channels, schedules)) in by_project {
        let frame = inner.frame(&FeedFrame::Board(BoardChanged { project: project.clone(), rev, channels, schedules, tasks: false }));
        for (conn, watched) in &watching {
            if *watched == project {
                conn.push_kept(frame.clone());
            }
        }
    }
}

/// The most places (projects, and outside them) a client watching the whole
/// workspace's deliverables is told of one by one; past it, one frame says
/// that anything may have changed.
pub const DELIVERABLES_PLACES_MOST: usize = 8;

/// How long after clients are told that anything may have changed, as what
/// did could not be read, they are told so again while it still cannot: each
/// reads its whole list then. Twice as long each time, up to the most.
const DELIVERABLES_UNREAD_FIRST: Duration = Duration::from_secs(2);
const DELIVERABLES_UNREAD_MOST: Duration = Duration::from_secs(30);

/// What the pump keeps while what changed among the deliverables cannot be
/// read. The default: it can.
#[derive(Debug, Default)]
struct DeliverablesUnread {
    /// How long the wait since clients were last told is, and when it ends.
    /// None: no read failed since the last that did not.
    wait: Option<(Duration, Instant)>,
    /// The revision before the first change nobody was told of yet.
    since: Option<Revision>,
}

impl DeliverablesUnread {
    /// Where a read for what changed after `at` begins: at the first change
    /// not told yet.
    fn from(&self, at: Revision) -> Revision {
        self.since.map_or(at, |since| since.min(at))
    }

    /// The read from `from` failed. Whether clients are told now that
    /// anything may have changed: at the first failure, then as each wait
    /// ends. Until then the changes are kept as not told.
    fn failed(&mut self, from: Revision, now: Instant) -> bool {
        let wait = match self.wait {
            None => DELIVERABLES_UNREAD_FIRST,
            Some((wait, until)) if now >= until => (wait * 2).min(DELIVERABLES_UNREAD_MOST),
            Some(_) => {
                self.since = Some(from);
                return false;
            }
        };
        self.wait = Some((wait, now + wait));
        self.since = None;
        true
    }

    /// Clients were told that anything may have changed.
    fn told(&mut self) {
        self.since = None;
    }

    /// When changes not told yet are to be, if there are any.
    fn due(&self) -> Option<Instant> {
        self.since.and(self.wait).map(|(_, until)| until)
    }
}

/// Tells each client that has a list of deliverables on screen what changed
/// in it after `at`: they are in no collection, so no batch carries them.
/// Nothing is read when nobody watches one, and what one place changed is
/// told to no client watching another.
///
/// When the read fails, each is told that anything may have changed, at once
/// and then ever more rarely while it keeps failing ([`DeliverablesUnread`]).
/// The next read that does not fail begins where the last telling left off.
async fn tell_deliverables(inner: &Inner, at: Revision, unread: &mut DeliverablesUnread) {
    let watching = watching_deliverables(inner);
    if watching.is_empty() {
        // Nobody is owed anything: a list opened later is read as it opens.
        *unread = DeliverablesUnread::default();
        return;
    }
    let from = unread.from(at);
    let touched = match inner.needs.rows.deliverables_touched(from).await {
        Ok(touched) => touched,
        Err(why) => {
            if unread.failed(from, Instant::now()) {
                eprintln!("pill-sync: what changed among the deliverables could not be read: {why}");
                tell_deliverables_any(inner);
            }
            return;
        }
    };
    *unread = DeliverablesUnread::default();
    if touched.is_empty() {
        return;
    }
    let rev = locked(&inner.mirror).rev;
    let any = |project: &Option<ProjectId>| any_deliverable(inner, rev, project);
    let many = touched.len() > DELIVERABLES_PLACES_MOST;
    let frames: Vec<(Option<ProjectId>, Bytes)> = touched
        .into_iter()
        .map(|place| {
            let frame = if place.more {
                any(&place.project)
            } else {
                inner.frame(&FeedFrame::Deliverables(DeliverablesChanged { rev, project: place.project.clone(), deliverables: place.deliverables, pages: place.pages }))
            };
            (place.project, frame)
        })
        .collect();
    for (conn, sub) in &watching {
        if sub.project.is_none() && many {
            conn.push_deliverables(any(&None), || any(&None));
            continue;
        }
        for (project, frame) in &frames {
            if sub.project.is_none() || sub.project == *project {
                conn.push_deliverables(frame.clone(), || any(&sub.project));
            }
        }
    }
}

/// The clients that have a list of deliverables on screen, and of where.
fn watching_deliverables(inner: &Inner) -> Vec<(Arc<Conn>, DeliverablesSub)> {
    locked(&inner.conns).values().filter_map(|conn| locked(&conn.deliverables).clone().map(|sub| (conn.clone(), sub))).collect()
}

/// The frame that says anything there may have changed: it names nothing.
fn any_deliverable(inner: &Inner, rev: Revision, project: &Option<ProjectId>) -> Bytes {
    inner.frame(&FeedFrame::Deliverables(DeliverablesChanged { rev, project: project.clone(), deliverables: Vec::new(), pages: false }))
}

/// Tells each client that has a list of deliverables on screen that anything
/// in it may have changed: something did, and what cannot be read.
fn tell_deliverables_any(inner: &Inner) {
    let watching = watching_deliverables(inner);
    let rev = locked(&inner.mirror).rev;
    for (conn, sub) in &watching {
        let any = || any_deliverable(inner, rev, &sub.project);
        conn.push_deliverables(any(), any);
    }
}

/// The most messages one board frame carries; past it the client is told
/// of a gap and reads it.
pub const BOARD_FRAME_MOST: usize = 256;

/// Brings a client that put a board on screen up to date. With `rev` (the
/// revision its own read was at): every message changed after it, new or
/// not. With `after` alone: the messages after it. Either way past
/// [`BOARD_FRAME_MOST`] it is a gap. With neither: from now on, from the
/// board's head as it is now.
///
/// A `rev` of a record that is gone ([`rev_is_gone`]) says nothing of what
/// the client holds: messages the record no longer has, and none of what
/// their revisions were to say. It is told a gap from past the board's head,
/// and reads its newest page afresh in place of what it holds: a gap of the
/// board's own messages it may only fill, and keep the lost ones beside them.
async fn resume_board(inner: &Inner, conn: &Conn, project: ProjectId, after: Option<u64>, rev: Option<Revision>, n: u64) {
    let gone = match rev {
        Some(rev) => rev_is_gone(inner, rev).await,
        None => false,
    };
    let read = match (rev, after) {
        (Some(_), _) if gone => inner.needs.rows.board_after(project.clone(), i64::MAX as u64, 1).await.map(|mut read| {
            read.msgs.clear();
            read.more = true;
            read
        }),
        (Some(rev), _) => inner.needs.rows.board_changed(project.clone(), rev, BOARD_FRAME_MOST + 1).await,
        (None, Some(after)) => inner.needs.rows.board_after(project.clone(), after, BOARD_FRAME_MOST + 1).await,
        // Nothing past the head: the read gives the head and the revision
        // it stands at, and no message.
        (None, None) => inner.needs.rows.board_after(project.clone(), i64::MAX as u64, 1).await.map(|mut read| {
            read.msgs.clear();
            read.more = false;
            read
        }),
    };
    let read = match read {
        Ok(read) => read,
        Err(why) => {
            eprintln!("pill-sync: a board could not be resumed: {why}");
            return;
        }
    };
    let pushed = {
        let mut board = locked(&conn.board);
        let Some(sub) = board.as_mut().filter(|sub| sub.n == n) else { return };
        sub.rev = Some(read.rev);
        if gone || (after.is_none() && rev.is_none()) {
            sub.after = read.head;
        }
        let mut pushed = board_frame_for(inner, sub, &read);
        if let Some(push) = &mut pushed.push {
            push.afresh = gone;
        }
        pushed
    };
    push_board_changes(inner, conn, pushed);
}

/// A board frame on its way to one client, and the gap it becomes when the
/// client is too slow to take it.
struct BoardPush {
    bytes: Bytes,
    gap: BoardGap,
    /// What the client holds is of a record that is gone: whatever this is
    /// collapsed with, the client is to read the board afresh.
    afresh: bool,
}

impl BoardPush {
    /// Where the queue is told this starts. One to be read afresh is told as
    /// from before every message, so that it is the oldest of any.
    fn queued_from(&self) -> u64 {
        if self.afresh { 0 } else { self.gap.from }
    }

    /// The one gap for this and the queued frames it is collapsed with, the
    /// oldest of which starts at `oldest` ([`Self::queued_from`]).
    fn collapsed(&self, oldest: u64) -> BoardGap {
        let from = if oldest == 0 { self.gap.to + 1 } else { oldest.min(self.gap.from) };
        BoardGap { from, ..self.gap.clone() }
    }
}

/// Queues a board frame, within the client's bound: past it the board's
/// queued frames are dropped for one gap that spans them.
fn push_board(inner: &Inner, conn: &Conn, push: BoardPush) {
    let collapsed = |oldest: u64| inner.frame(&FeedFrame::BoardGap(push.collapsed(oldest)));
    conn.push_board(push.bytes.clone(), push.queued_from(), collapsed);
}

/// What one client is pushed of a board's changes: a frame of those in its
/// scope or a gap (or neither), and its board's change with `tasks` when a
/// task or lease may have moved where its scope does not reach.
struct BoardChanges {
    push: Option<BoardPush>,
    tasks: Option<Bytes>,
}

/// Queues what [`board_frame_for`] made for one client: the frame or gap
/// first, then the change that says a task moved outside its scope.
fn push_board_changes(inner: &Inner, conn: &Conn, changes: BoardChanges) {
    if let Some(push) = changes.push {
        push_board(inner, conn, push);
    }
    if let Some(tasks) = changes.tasks {
        conn.push_kept(tasks);
    }
}

/// What one client is pushed of a board's changes: a frame of those in its
/// scope, a gap, or nothing. Moves its sub on. A gap starts one past the
/// newest seq the client was sent: edits of older messages never pull it
/// back.
///
/// The board's leases are the whole board's, but a frame carries only the
/// scope watched: a task changed (claimed, renewed, released, done) or a
/// notice written (a lease ran out) in another channel is told as the
/// board's change with `tasks`, and so is a gap under a narrower scope,
/// whose overflow was never looked at. A client watching every channel is
/// pushed the tasks in its frames and never told `tasks`; a task in what
/// any gap skipped (a burst, a slow line's frames collapsed into one) is
/// the client's to catch: it reads its leases again on every gap.
fn board_frame_for(inner: &Inner, sub: &mut BoardSub, read: &crate::needs::BoardChangedRead) -> BoardChanges {
    let project = sub.project.clone();
    let newest = read.head.max(read.msgs.iter().map(|m| m.seq).max().unwrap_or(0));
    let tasks_at = |moved: bool| {
        moved.then(|| inner.frame(&FeedFrame::Board(BoardChanged { project: project.clone(), rev: read.rev, channels: Vec::new(), schedules: false, tasks: true })))
    };
    if read.more || read.msgs.len() > BOARD_FRAME_MOST {
        let gap = BoardGap { project: project.clone(), rev: read.rev, from: sub.after + 1, to: newest };
        sub.after = sub.after.max(newest);
        let bytes = inner.frame(&FeedFrame::BoardGap(gap.clone()));
        return BoardChanges { push: Some(BoardPush { bytes, gap, afresh: false }), tasks: tasks_at(!matches!(sub.scope, BoardScope::All)) };
    }
    let (inside, outside): (Vec<&BoardPost>, Vec<&BoardPost>) = read.msgs.iter().partition(|m| sub.scope.covers(&m.path));
    let tasks = tasks_at(outside.iter().any(|m| m.task.is_some() || matches!(m.kind, BoardPostKind::Notice)));
    let msgs: Vec<BoardPost> = inside.into_iter().cloned().collect();
    // The newest seq read moves on even when none of it is in scope.
    let was = sub.after;
    sub.after = sub.after.max(read.msgs.iter().map(|m| m.seq).max().unwrap_or(0));
    if msgs.is_empty() {
        return BoardChanges { push: None, tasks };
    }
    let (from, to) = (msgs.iter().map(|m| m.seq).min().unwrap_or(0), msgs.iter().map(|m| m.seq).max().unwrap_or(0));
    let gap = BoardGap { project: project.clone(), rev: read.rev, from: was + 1, to: sub.after };
    let bytes = inner.frame(&FeedFrame::BoardFrame(BoardFrame { project, rev: read.rev, from, to, msgs }));
    BoardChanges { push: Some(BoardPush { bytes, gap, afresh: false }), tasks }
}

/// Pushes each board on screen what changed on it, gathered for
/// `board_every` after the record moves, one read per board and
/// revision however many clients watch it.
async fn board_frames(inner: Arc<Inner>) {
    let mut follow = inner.needs.rows.follow();
    let mut stopping = inner.stopping.subscribe();
    let every = inner.config.board_every;
    loop {
        tokio::select! {
            changed = follow.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            _ = stopping.changed() => return,
        }
        tokio::time::sleep(every).await;
        follow.borrow_and_update();
        if inner.stopped() {
            return;
        }
        let watching: Vec<(Arc<Conn>, BoardSub)> = locked(&inner.conns)
            .values()
            .filter_map(|conn| locked(&conn.board).clone().filter(|sub| sub.rev.is_some()).map(|sub| (conn.clone(), sub)))
            .collect();
        if watching.is_empty() {
            continue;
        }
        let mut reads: HashMap<(ProjectId, Revision), crate::needs::BoardChangedRead> = HashMap::new();
        for (_, sub) in &watching {
            let key = (sub.project.clone(), sub.rev.unwrap_or(Revision::ZERO));
            if reads.contains_key(&key) {
                continue;
            }
            match inner.needs.rows.board_changed(key.0.clone(), key.1, BOARD_FRAME_MOST + 1).await {
                Ok(read) => {
                    reads.insert(key, read);
                }
                Err(why) => eprintln!("pill-sync: what changed on a board could not be read: {why}"),
            }
        }
        for (conn, was) in watching {
            let Some(read) = reads.get(&(was.project.clone(), was.rev.unwrap_or(Revision::ZERO))) else { continue };
            let frame = {
                let mut board = locked(&conn.board);
                // A client that changed boards meanwhile is left to its resume.
                let Some(sub) = board.as_mut().filter(|sub| sub.n == was.n && sub.rev == was.rev) else { continue };
                if read.rev <= sub.rev.unwrap_or(Revision::ZERO) {
                    continue;
                }
                sub.rev = Some(read.rev);
                board_frame_for(&inner, sub, read)
            };
            push_board_changes(&inner, &conn, frame);
        }
    }
}

/// Waits until the feed's copy is at `rev` or later. False if it is not
/// within `within`.
async fn copy_reaches(inner: &Inner, rev: Revision, within: Duration) -> bool {
    reaches(inner.mirror_rev.subscribe(), rev, within).await
}

/// Waits until what `at` follows is at `rev` or later. False if it is not
/// within `within`.
async fn reaches(mut at: watch::Receiver<Revision>, rev: Revision, within: Duration) -> bool {
    let reached = async {
        loop {
            if *at.borrow_and_update() >= rev {
                return true;
            }
            if at.changed().await.is_err() {
                return false;
            }
        }
    };
    tokio::time::timeout(within, reached).await.unwrap_or(false)
}

/// How long a client ahead of the feed's copy, or of the record as it is
/// followed, waits for it to get there: the copy may be a batch behind the
/// record.
const AHEAD_WAIT: Duration = Duration::from_secs(1);

/// Whether a revision a client kept is of a record that is gone: a rollback
/// left it dead, or the record is not there. The record is asked, never the
/// feed's copy alone: a client may have read the record itself a moment ago,
/// and the copy may be any time behind it. So may the revision followed be,
/// but by no more than a commit being told.
async fn rev_is_gone(inner: &Inner, rev: Revision) -> bool {
    let (invalid, dead) = {
        let mirror = locked(&inner.mirror);
        (mirror.rev_invalid(rev), mirror.rev_is_dead(rev))
    };
    invalid && (dead || !reaches(inner.needs.rows.follow(), rev, AHEAD_WAIT).await)
}

/// Changes as they are sent, in JSON.
#[cfg(test)]
pub(crate) fn as_json_for_tests(changes: Vec<Change>, member: &MemberId) -> Vec<String> {
    as_json_cut(changes, false, member).iter().map(|json| json.to_string()).collect()
}

/// Changes read from the record as they are sent to `member`'s screens, in
/// JSON; with `slim`, thread rows cut to what a list draws.
fn as_json_cut(changes: Vec<Change>, slim: bool, member: &MemberId) -> Vec<Arc<str>> {
    changes.into_iter().filter(|change| given_to(&change.row_ref(), member)).filter_map(|change| change_json(change, slim)).collect()
}

/// What changed in `collections` after what the client has of each, read
/// from the record at once: one read from the oldest revision among them,
/// split by collection ([`split_since`]). None for a collection the record
/// cannot answer. Also how many reads it took.
async fn record_since(inner: &Inner, collections: &[SyncCollection], have: &Have) -> ([Option<(Revision, Vec<Change>)>; 3], u64) {
    let mut out: [Option<(Revision, Vec<Change>)>; 3] = [None, None, None];
    let Some(oldest) = collections.iter().map(|collection| have.of(*collection)).min() else {
        return (out, 0);
    };
    let mut reads = 1;
    match inner.needs.rows.since(collections.to_vec(), oldest).await {
        Ok(Since::Changes { rev, changes }) => {
            let mut split = split_since(changes, collections, have);
            for collection in collections {
                let n = index(*collection);
                out[n] = Some((rev, std::mem::take(&mut split[n])));
            }
        }
        // The record no longer knows that far back for the oldest: each
        // collection that has more may still be answered from its own
        // revision. Those at the oldest would be told the same again.
        Ok(Since::TooFar) => {
            for collection in collections.iter().filter(|collection| have.of(**collection) > oldest) {
                reads += 1;
                if let Ok(Since::Changes { rev, changes }) = inner.needs.rows.since(vec![*collection], have.of(*collection)).await {
                    out[index(*collection)] = Some((rev, changes));
                }
            }
        }
        Err(_) => {}
    }
    (out, reads)
}

/// Changes read from the record for `collections` from the oldest revision
/// among them, by collection, each kept to what changed after what the
/// client has of it: as if each had been read from its own revision.
fn split_since(changes: Vec<Change>, collections: &[SyncCollection], have: &Have) -> [Vec<Change>; 3] {
    let mut after: [Option<Revision>; 3] = [None; 3];
    for collection in collections {
        after[index(*collection)] = Some(have.of(*collection));
    }
    let mut split: [Vec<Change>; 3] = Default::default();
    for change in changes {
        let kind = match &change {
            Change::Put { row } => row.kind(),
            Change::Gone { row, .. } => row.kind,
        };
        let Some(n) = collection_of(kind) else { continue };
        if after[n].is_some_and(|after| change.rev() > after) {
            split[n].push(change);
        }
    }
    split
}

/// Where each frame of a catch-up's changes ends: as many changes as fit
/// `chunk` bytes of JSON, one at least; one frame when there are none.
fn frame_ends(changes: &[Arc<str>], chunk: usize) -> Vec<usize> {
    let mut ends = Vec::new();
    let mut start = 0;
    loop {
        let mut end = start;
        let mut size = 0;
        while end < changes.len() && (end == start || size + changes[end].len() <= chunk) {
            size += changes[end].len() + 1;
            end += 1;
        }
        ends.push(end);
        start = end;
        if start >= changes.len() {
            return ends;
        }
    }
}

/// A collection sent whole, made once for every client sent the same: the
/// rows of its first frame, and every frame after it packed, all off the
/// async threads. None when that could not be done (the runtime is
/// stopping, or deflating panicked).
async fn make_snapshot(changes: Vec<Arc<str>>, slim: bool, chunk: usize, packing: Packing, stamp: u64) -> Option<Snapshot> {
    tokio::task::spawn_blocking(move || {
        let ends = frame_ends(&changes, chunk);
        let tail = ends.windows(2).map(|frame| pack(&rows_json_counted(None, None, &[], &[&changes[frame[0]..frame[1]]], slim, None, None), packing)).collect();
        Snapshot::new(stamp, changes[..ends[0]].to_vec(), tail, changes.len())
    })
    .await
    .ok()
}

/// Sends changes as they are, frame by frame; the first says `reset` and
/// the counts not yet said. False when the line has ended.
#[allow(clippy::too_many_arguments)]
async fn push_changes(
    conn: &Conn,
    changes: &[Arc<str>],
    reset: &mut Vec<SyncCollection>,
    slim: bool,
    chunk: usize,
    packing: Packing,
    catch_up_total: &mut Option<u32>,
    part_total: &mut Option<u32>,
) -> bool {
    let mut start = 0;
    for end in frame_ends(changes, chunk) {
        let json = rows_json_counted(None, None, reset, &[&changes[start..end]], slim, catch_up_total.take(), part_total.take());
        reset.clear();
        // The frame could not be made: the line is ended rather than left
        // catching for good, and the client dials again for a fresh one.
        let Some(bytes) = pack_frame(json, packing).await else {
            conn.close();
            return false;
        };
        if !conn.push_wait(bytes).await {
            return false;
        }
        start = end;
    }
    true
}

/// A frame's JSON packed, deflated off the async threads when it is large.
/// None when that could not be done (the runtime is stopping, or deflating
/// panicked).
async fn pack_frame(json: Vec<u8>, packing: Packing) -> Option<Bytes> {
    if json.len() > PACK_INLINE_MOST {
        tokio::task::spawn_blocking(move || pack(&json, packing)).await.ok()
    } else {
        Some(pack(&json, packing))
    }
}

/// Brings a client up to date from what it has: for each collection the
/// changes since its revision, or all of it; then `caught_up`. When this
/// returns, each later batch follows on the same line. `parts`: the client
/// takes it in parts, with the project on screen. `ws`: the client holds a
/// working set ([`WORKING_SET_FEATURE`]), with the project on screen.
async fn catch_up(inner: Arc<Inner>, conn: Arc<Conn>, mut have: Have, behind: bool, parts: Option<Option<ProjectId>>, ws: Option<Option<ProjectId>>) {
    let config = &inner.config;
    Counts::add(&inner.counts.catch_ups, 1);
    conn.catch_ups.fetch_add(1, Ordering::Relaxed);
    if behind {
        let from = have.core.min(have.open).min(have.threads);
        conn.push_kept(inner.frame(&FeedFrame::Behind(Behind { from })));
    }

    let (mut plan, copy_rev) = {
        let mirror = locked(&inner.mirror);
        (mirror.plan(&have), mirror.rev)
    };
    // A client ahead of the copy: the copy may be a batch behind the
    // record. If it stays behind, the client holds rows of a record that
    // is gone, and takes everything afresh; so does one at a revision a
    // rollback left dead, which nothing is waited for.
    if plan.contains(&Tier::Ahead) {
        let most = have.core.max(have.open).max(have.threads);
        if most > copy_rev {
            copy_reaches(&inner, most, AHEAD_WAIT).await;
            plan = locked(&inner.mirror).plan(&have);
        }
        for collection in SyncCollection::ALL {
            if plan[index(collection)] == Tier::Ahead {
                have.set(collection, Revision::ZERO);
                plan[index(collection)] = Tier::Whole;
            }
        }
    }

    // What the copy cannot answer, the record is asked: once, for every
    // collection it cannot.
    let slim = parts.is_some();
    let mut from_record: [Option<(Revision, Vec<Arc<str>>)>; 3] = [None, None, None];
    // For a working set, the record's changes as they were read: which to
    // send is worked out from the copy, below.
    let mut raw_record: [Option<(Revision, Vec<Change>)>; 3] = [None, None, None];
    let mut reach = Revision::ZERO;
    let stored: Vec<SyncCollection> = SyncCollection::ALL.into_iter().filter(|collection| plan[index(*collection)] == Tier::Store).collect();
    if !stored.is_empty() {
        let (mut read, reads) = record_since(&inner, &stored, &have).await;
        Counts::add(&inner.counts.record_reads, reads);
        for collection in stored {
            let n = index(collection);
            match read[n].take() {
                // The record sends each row once: as many rows changed.
                Some((rev, changes)) if changes.len() <= config.whole_over => {
                    reach = reach.max(rev);
                    if ws.is_some() {
                        raw_record[n] = Some((rev, changes));
                    } else {
                        from_record[n] = Some((rev, as_json_cut(changes, slim && collection == SyncCollection::Threads, &conn.member)));
                    }
                }
                _ => plan[n] = Tier::Whole,
            }
        }
    }
    if reach > Revision::ZERO && !copy_reaches(&inner, reach, Duration::from_secs(5)).await {
        for n in 0..3 {
            if plan[n] == Tier::Store {
                plan[n] = Tier::Whole;
                from_record[n] = None;
                raw_record[n] = None;
            }
        }
    }

    // One state of the copy for every collection. From here on the pump's
    // batches are held for this client until the catch-up is queued.
    //
    // Taken whole, a catch-up is one step: each collection, then
    // `caught_up`. Taken in parts, it is four, each ending in a `caught_up`
    // naming it: core; what a first screen draws (the asks, and the threads
    // of the project on screen); the rest of the threads; the rest.
    let chunk = if parts.is_some() { config.parts_chunk_bytes } else { config.chunk_bytes }.max(1);
    // On a slow link its frames are smaller and deflated harder.
    let (chunk, packing) = match conn.slow_packing() {
        Some(packing) => (chunk.min(config.slow_chunk_bytes.max(1)), packing),
        None => (chunk, config.packing),
    };
    let (at, steps, mut other_items) = {
        // An answer read from the copy and being packed off its lock goes
        // first: the client would take it for older than the catch-up and
        // refuse it. Looked at with the copy locked, as such an answer is
        // read with it locked: none begins between this and the catch-up.
        //
        // The wait has no bound of its own. Only a client that always has
        // one large answer being packed as it asks for the next can draw it
        // out, and it keeps no one but itself: the copy is not locked
        // meanwhile. To go ahead regardless would have it refuse the answer.
        let mirror = loop {
            {
                let mirror = locked(&inner.mirror);
                if !conn.holds_rows() {
                    break mirror;
                }
            }
            if !conn.rows_let_go().await {
                return;
            }
        };
        let mut snapshots = locked(&inner.snapshots);
        let on_screen = parts.clone().flatten();
        // What a first screen draws: the asks, and the threads of the place
        // on screen a list shows (Home's, or the project's discussions) and
        // those running there; never thousands of workers at rest. Worked
        // out only when a collection goes whole and was not made already.
        let mut first_threads: Option<HashSet<ThreadId>> = None;
        // A working set: what it is cut by, worked out from the notices
        // alone, and what of the threads, notices and items it holds,
        // worked out (reading every thread) only when it is needed: a
        // collection sent as changes, or a cut not made already.
        let mut ws_key = ws.as_ref().map(|on_screen| mirror.working_set_key(on_screen.as_ref(), &conn.member));
        let ws_cut_key = ws_key.as_ref().map(|(key, _)| key.clone());
        let mut working: Option<WorkingSet> = None;
        let as_changes = SyncCollection::ALL.into_iter().any(|collection| matches!(plan[index(collection)], Tier::Memory | Tier::Store));
        if as_changes {
            if let Some((key, notices)) = ws_key.take() {
                working = Some(mirror.working_set_of(key, notices));
            }
        }
        let mut steps: Vec<Step> = Vec::new();
        if parts.is_some() {
            steps = vec![Step::new(Some(Part::Core)), Step::new(Some(Part::First)), Step::new(Some(Part::Threads)), Step::new(None)];
        } else {
            steps.push(Step::new(None));
        }
        for collection in SyncCollection::ALL {
            let n = index(collection);
            let since = have.of(collection);
            // Thread rows go cut to what a list draws to a client that
            // takes its catch-up in parts, as changes or whole: it asks for
            // a whole row when it opens the thread.
            let cut_rows = slim && collection == SyncCollection::Threads;
            let changes = match (plan[n], from_record[n].take(), raw_record[n].take(), &working) {
                (Tier::Memory, _, _, None) if mirror.knows_since(n, since) && !mirror.too_changed(n, since, config.whole_over) => {
                    Some(mirror.delta(n, &conn.member, since, slim))
                }
                (Tier::Memory, _, _, Some(working)) if mirror.knows_since(n, since) && !mirror.too_changed(n, since, config.whole_over) => {
                    Some(ws_delta(&mirror, &conn.member, working, n, since, since, slim))
                }
                (Tier::Store, Some((rev, mut changes)), _, _) if mirror.knows_since(n, rev) => {
                    changes.extend(mirror.delta(n, &conn.member, rev, slim));
                    Some(changes)
                }
                (Tier::Store, _, Some((rev, changes)), Some(working)) if mirror.knows_since(n, rev) => {
                    let mut changes = ws_record(&mirror, &conn.member, working, n, since, changes, cut_rows);
                    changes.extend(ws_delta(&mirror, &conn.member, working, n, since, rev, slim));
                    Some(changes)
                }
                _ => None,
            };
            // Changes since a revision are sent as they are, in order, in
            // the first step that can hold them: a row may be in them twice.
            let (now, later) = match (parts.is_some(), collection) {
                (false, _) => (0, 0),
                (true, SyncCollection::Core) => (0, 0),
                (true, SyncCollection::Threads) => (1, 2),
                (true, SyncCollection::Open) => (1, 3),
            };
            if let Some(changes) = changes {
                steps[now].parts.push(Lot::of(None, changes, cut_rows));
                continue;
            }
            Counts::add(&inner.counts.wholes, 1);
            let split = parts.is_some() && collection != SyncCollection::Core;
            // A working set cuts the thread index and open; core goes whole.
            let ws_cut = ws_cut_key.as_ref().filter(|_| collection != SyncCollection::Core);
            // What the member's own screens alone are given is in open: with
            // any, theirs are sent a snapshot no other member's is.
            let own = (collection == SyncCollection::Open && mirror.keeps_for(&conn.member)).then(|| conn.member.clone());
            let key = |cut: Cut| SnapKey { n, slim: slim && split, chunk, level: packing.level, cut, member: own.clone() };
            let keys = match (ws_cut, split) {
                (Some(cut), true) => vec![key(Cut::WsFirst(cut.clone())), key(Cut::WsRest(cut.clone()))],
                (Some(cut), false) => vec![key(Cut::WsAll(cut.clone()))],
                (None, true) => vec![key(Cut::First(on_screen.clone())), key(Cut::Rest(on_screen.clone()))],
                (None, false) => vec![key(Cut::All)],
            };
            let made: Vec<Made> = keys
                .into_iter()
                .map(|key| {
                    let stamp = mirror.stamp_of(&key);
                    let made = snapshots.get(&key, stamp);
                    (key, stamp, made)
                })
                .collect();
            let mut rows: Vec<Vec<Arc<str>>> = if made.iter().all(|(_, _, made)| made.is_some()) {
                vec![Vec::new(); made.len()]
            } else if ws_cut.is_some() {
                if working.is_none() {
                    if let Some((key, notices)) = ws_key.take() {
                        working = Some(mirror.working_set_of(key, notices));
                    }
                }
                let Some(working) = working.as_ref() else { unreachable!("a working set's key is taken only to make it") };
                if split {
                    // What a first screen draws, of what the working set holds: the asks, and the
                    // threads of the place on screen a first screen draws, with their `seen`.
                    let first_threads = first_threads.get_or_insert_with(|| mirror.first_threads(on_screen.as_ref()));
                    let pick = |_: &RowRef, fact: Option<&Fact>| -> Option<usize> {
                        if !working.holds(fact) {
                            return None;
                        }
                        Some(match fact {
                            Some(Fact::Ask(_)) => 0,
                            Some(Fact::Thread(thread) | Fact::Seen(_, thread)) if first_threads.contains(thread) => 0,
                            _ => 1,
                        })
                    };
                    mirror.whole_pick(n, &conn.member, slim, 2, &pick)
                } else {
                    mirror.whole_pick(n, &conn.member, false, 1, &|_: &RowRef, fact: Option<&Fact>| working.holds(fact).then_some(0))
                }
            } else if split {
                let first_threads = first_threads.get_or_insert_with(|| mirror.first_threads(on_screen.as_ref()));
                let first = |_: &RowRef, fact: &Fact| match fact {
                    Fact::Ask(_) => true,
                    Fact::Thread(thread) | Fact::Seen(_, thread) => first_threads.contains(thread),
                    _ => false,
                };
                mirror.whole_split(n, &conn.member, slim, &first).into()
            } else {
                vec![mirror.whole(n, &conn.member)]
            };
            for (k, (key, stamp, made)) in made.into_iter().enumerate() {
                let reset = (k == 0).then_some(collection);
                let lot = match made {
                    Some(made) => {
                        Counts::add(&inner.counts.snapshot_hits, 1);
                        Lot { reset, changes: Vec::new(), slim: cut_rows, made: Some(made), keep: None }
                    }
                    None => {
                        Counts::add(&inner.counts.snapshot_misses, 1);
                        Lot { reset, changes: std::mem::take(&mut rows[k]), slim: cut_rows, made: None, keep: Some((key, stamp)) }
                    }
                };
                // The rest of a collection taken in parts follows later,
                // when there is any.
                if k == 0 {
                    steps[now].parts.push(lot);
                } else if lot.count() > 0 {
                    steps[later].parts.push(lot);
                } else if let Some((key, stamp)) = lot.keep {
                    // Nothing to send: kept as nothing, so the next client
                    // finds it made.
                    snapshots.put(key, Snapshot::new(stamp, Vec::new(), Vec::new(), 0));
                }
            }
        }
        drop(snapshots);
        conn.begin_catching(mirror.rev);
        // How many items each project has in no outcome, of the same state of the copy: the batches held from here on
        // say what changes after it.
        let other_items = conn.lock().other_item_counts.then(|| mirror.other_item_counts());
        (mirror.rev, steps, other_items)
    };

    // How many rows follow, said on the first frame of the catch-up and of
    // each part, so a screen can say how far along it is.
    let count = |lots: &[Lot]| lots.iter().map(Lot::count).sum::<usize>();
    let mut catch_up_total = Some(u32::try_from(steps.iter().map(|step| count(&step.parts)).sum::<usize>()).unwrap_or(u32::MAX));
    for step in steps {
        let mut part_total = Some(u32::try_from(count(&step.parts)).unwrap_or(u32::MAX));
        for lot in step.parts {
            if lot.reset.is_none() && lot.count() == 0 {
                continue;
            }
            let Lot { reset, changes, slim, made, keep } = lot;
            let mut reset: Vec<SyncCollection> = reset.into_iter().collect();
            // A collection sent whole not made yet: every frame after the
            // first is made at once, off the async threads, and kept before
            // any is sent, so a client that dials meanwhile finds it made.
            let made = match (made, keep) {
                (Some(made), _) => Some(made),
                (None, Some((key, stamp))) => {
                    let Some(made) = make_snapshot(changes, slim, chunk, packing, stamp).await else {
                        conn.close();
                        return;
                    };
                    Some(locked(&inner.snapshots).put(key, made))
                }
                (None, None) => {
                    if !push_changes(&conn, &changes, &mut reset, slim, chunk, packing, &mut catch_up_total, &mut part_total).await {
                        return;
                    }
                    None
                }
            };
            // Its first frame afresh (it says the reset and the counts),
            // then the same bytes for every client.
            if let Some(made) = made {
                let said = (reset.clone(), catch_up_total.take(), part_total.take(), slim);
                let bytes = match made.head_packed(&said) {
                    Some(bytes) => bytes,
                    None => {
                        let json = rows_json_counted(None, None, &said.0, &[&made.head], slim, said.1, said.2);
                        let Some(bytes) = pack_frame(json, packing).await else {
                            conn.close();
                            return;
                        };
                        made.keep_head(said, bytes.clone());
                        bytes
                    }
                };
                if !conn.push_wait(bytes).await {
                    return;
                }
                for bytes in made.tail.iter() {
                    if !conn.push_wait(bytes.clone()).await {
                        return;
                    }
                }
            }
        }
        // The counts go with the first alone, so a screen has them before any item.
        let caught_up = inner.frame(&FeedFrame::CaughtUp(CaughtUp { rev: at, part: step.part, other_items: other_items.take() }));
        let queued = if step.part.is_none() { conn.push_caught_up(caught_up).await } else { conn.push_wait(caught_up).await };
        if !queued {
            return;
        }
    }
    conn.finish_catching();
}

/// One step of a catch-up: what it sends, and the `caught_up` that ends it.
struct Step {
    part: Option<Part>,
    parts: Vec<Lot>,
}

impl Step {
    fn new(part: Option<Part>) -> Step {
        Step { part, parts: Vec::new() }
    }
}

/// A snapshot looked for: what it is of, the state of the copy now, and
/// the snapshot if one of that state is kept.
type Made = (SnapKey, u64, Option<Arc<Snapshot>>);

/// Changes of one collection, in JSON.
struct Lot {
    /// The collection is sent whole: the client empties it first.
    reset: Option<SyncCollection>,
    /// The changes; none when it is sent as `made`.
    changes: Vec<Arc<str>>,
    /// Thread rows here are cut to what a list draws.
    slim: bool,
    /// Its frames as made for an earlier client.
    made: Option<Arc<Snapshot>>,
    /// Made now: kept as the snapshot of this, of the copy at that stamp.
    keep: Option<(SnapKey, u64)>,
}

impl Lot {
    fn of(reset: Option<SyncCollection>, changes: Vec<Arc<str>>, slim: bool) -> Lot {
        Lot { reset, changes, slim, made: None, keep: None }
    }

    /// How many rows it sends.
    fn count(&self) -> usize {
        self.made.as_ref().map_or(self.changes.len(), |made| made.count)
    }
}

/// What changed in collection `n` after `after` for a client with a working
/// set that was at `since`: the copy's [`Mirror::delta`], less the threads
/// (and their `seen`) made after `since` that the working set does not hold
/// (a worker or check-in that came and went to rest while the client was
/// away: it never held them), the notices made after `since` the Inbox does
/// not list (the hub's own alerts: a working set never holds them), and,
/// when more than [`WORKING_SET_NOTICES_MOST`] listed notices came
/// meanwhile, the new ones the working set does not hold; the items made after `since` it does not
/// hold, with their links to things; and the jobs it does not hold that were
/// made after `since` or had ended by it ([`Mirror::job_ended_after`]). A row the client could hold at `since` is
/// always sent as it is now, so none it holds goes stale (a job ended by
/// then, in a thread not held, is read again as its thread is opened);
/// every marker of a row that left is sent. Of what one member's screens
/// alone are given, `member`'s only ([`given_to`]).
fn ws_delta(mirror: &Mirror, member: &MemberId, working: &WorkingSet, n: usize, since: Revision, after: Revision, slim: bool) -> Vec<Arc<str>> {
    if n == index(SyncCollection::Threads) {
        let keep = |_: &RowRef, fact: Option<&Fact>| match fact {
            Some(Fact::Thread(thread) | Fact::Seen(_, thread)) => !mirror.thread_made_after(thread, since) || working.threads.contains(thread),
            _ => true,
        };
        mirror.delta_keep(n, member, after, slim, &keep)
    } else if n == index(SyncCollection::Open) {
        let many_notices = mirror.notices_made_after(since) > WORKING_SET_NOTICES_MOST;
        let keep = |_: &RowRef, fact: Option<&Fact>| match fact {
            Some(Fact::Notice(notice)) => {
                !mirror.notice_made_after(notice, since) || (mirror.notice_listed(notice) && (!many_notices || working.notices.contains(notice)))
            }
            // An item made while away that the working set does not hold
            // (another project's, neither claimed, stuck nor on a member), and
            // its links: never held.
            Some(Fact::Item(item) | Fact::ItemThing(item)) => !mirror.item_made_after(item, since) || working.items.contains(item),
            // One under way then that has ended since is sent; one that came
            // and went, or that had ended by then, in a thread not held never.
            Some(Fact::Job(job)) => working.jobs.contains(job) || mirror.job_ended_after(job, since),
            _ => true,
        };
        mirror.delta_keep(n, member, after, slim, &keep)
    } else {
        mirror.delta(n, member, after, slim)
    }
}

/// The record's changes for collection `n` after `since`, as [`ws_delta`]
/// keeps them, in JSON; with `slim`, thread rows cut.
fn ws_record(mirror: &Mirror, member: &MemberId, working: &WorkingSet, n: usize, since: Revision, changes: Vec<Change>, slim: bool) -> Vec<Arc<str>> {
    let many_notices = n == index(SyncCollection::Open) && mirror.notices_made_after(since) > WORKING_SET_NOTICES_MOST;
    let keeps = |change: &Change| match change {
        Change::Put { row: AnyRow::Thread(thread) } => thread.created_rev <= since || working.threads.contains(&thread.id),
        Change::Put { row: AnyRow::Seen(seen) } if seen.row.kind == pill_proto::RowKind::Thread => {
            ThreadId::parse(&seen.row.id).map_or(true, |thread| !mirror.thread_made_after(&thread, since) || working.threads.contains(&thread))
        }
        Change::Put { row: AnyRow::Notice(notice) } => {
            notice.created_rev <= since || (notice_listed(notice) && (!many_notices || working.notices.contains(&notice.id)))
        }
        Change::Put { row: AnyRow::Item(item) } => item.created_rev <= since || working.items.contains(&item.id),
        Change::Put { row: AnyRow::ItemThing(link) } => !mirror.item_made_after(&link.item, since) || working.items.contains(&link.item),
        Change::Put { row: AnyRow::Job(job) } => working.jobs.contains(&job.id) || mirror.job_ended_after(&job.id, since),
        _ => true,
    };
    changes.into_iter().filter(|change| given_to(&change.row_ref(), member)).filter(keeps).filter_map(|change| change_json(change, slim)).collect()
}

/// Sends each new health row to every client, at most once a second.
async fn send_health(inner: Arc<Inner>) {
    let mut rows = inner.health_in.subscribe();
    let mut stopping = inner.stopping.subscribe();
    loop {
        tokio::select! {
            changed = rows.changed() => if changed.is_err() { return },
            _ = stopping.changed() => return,
        }
        let row = rows.borrow_and_update().clone();
        if let Some(row) = row {
            let frame = inner.frame(&FeedFrame::Health(HealthFrame { row }));
            inner.health_out.send_replace(Some(frame));
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Starts a catch-up for a client unless one is going.
fn start_catch_up(
    inner: &Arc<Inner>,
    conn: &Arc<Conn>,
    have: Have,
    behind: bool,
    parts: Option<Option<ProjectId>>,
    ws: Option<Option<ProjectId>>,
    tasks: &mut JoinSet<()>,
) {
    if conn.catching.swap(true, Ordering::AcqRel) {
        return;
    }
    let (inner, conn) = (inner.clone(), conn.clone());
    tasks.spawn(async move {
        catch_up(inner, conn.clone(), have, behind, parts, ws).await;
        conn.catching.store(false, Ordering::Release);
        conn.caught.store(true, Ordering::Release);
        // It may have fallen behind again while this one was sent.
        conn.nudge();
    });
}

// ---------------------------------------------------------------------------
// One client
// ---------------------------------------------------------------------------

/// A line that takes nothing more: its other end is gone.
struct Gone;

/// What a client's message is to the feed, whatever it came over.
enum Heard {
    /// A frame, its bytes the feed's own to write over.
    Frame(Vec<u8>),
    /// Nothing for the feed, but the client's end is there.
    Alive,
    /// A message that is no frame: every one is binary.
    Text,
    /// The line ended, or broke one of its bounds.
    Closed,
}

/// The feed's sending half of a client's line: a WebSocket's, or a
/// [`DirectLine`]'s. What is taken may wait for [`Say::flush`].
trait Say: Send + 'static {
    fn frame(&mut self, bytes: Bytes) -> impl Future<Output = Result<(), Gone>> + Send;
    /// Asks whether the client's end is there: told by [`Heard::Alive`].
    fn ping(&mut self) -> impl Future<Output = Result<(), Gone>> + Send;
    /// The last word: nothing is sent after it.
    fn close(&mut self, code: u16, reason: &str) -> impl Future<Output = Result<(), Gone>> + Send;
    fn flush(&mut self) -> impl Future<Output = Result<(), Gone>> + Send;
    /// Lets the line go once its writer is done with it.
    fn end(&mut self) -> impl Future<Output = ()> + Send;
}

/// The feed's receiving half of a client's line.
trait Hear: Send + 'static {
    /// The next message. Nothing is lost where the wait for it is given up.
    fn next(&mut self) -> impl Future<Output = Heard> + Send;
    /// Who the client is is known: what it sends in all is bounded no more.
    fn known(&mut self);
    /// The line is ending for this reason, which its writer may not get to
    /// say to a client that takes nothing.
    fn ending(&mut self, code: u16, reason: &str);
}

/// Says one frame, and sees it off.
async fn say_now(say: &mut impl Say, bytes: Bytes) -> Result<(), Gone> {
    say.frame(bytes).await?;
    say.flush().await
}

/// Closes a line, seeing the close off. One already gone needs none.
async fn close_now(say: &mut impl Say, code: u16, reason: &str) {
    if say.close(code, reason).await.is_ok() && say.flush().await.is_ok() {
        say.end().await;
    }
}

impl<S> Say for futures_util::stream::SplitSink<WebSocketStream<S>, Message>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    async fn frame(&mut self, bytes: Bytes) -> Result<(), Gone> {
        self.feed(Message::Binary(bytes.to_vec())).await.map_err(|_| Gone)
    }
    async fn ping(&mut self) -> Result<(), Gone> {
        self.feed(Message::Ping(Vec::new())).await.map_err(|_| Gone)
    }
    async fn close(&mut self, code: u16, reason: &str) -> Result<(), Gone> {
        self.feed(Message::Close(Some(CloseFrame { code: CloseCode::from(code), reason: reason.to_owned().into() }))).await.map_err(|_| Gone)
    }
    async fn flush(&mut self) -> Result<(), Gone> {
        SinkExt::flush(self).await.map_err(|_| Gone)
    }
    async fn end(&mut self) {
        let _ = SinkExt::close(self).await;
    }
}

/// A WebSocket's receiving half, and the gate its bytes are counted at.
struct SocketHear<S> {
    stream: futures_util::stream::SplitStream<WebSocketStream<S>>,
    gate: Option<Arc<Gate>>,
}

impl<S> Hear for SocketHear<S>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    async fn next(&mut self) -> Heard {
        match self.stream.next().await {
            Some(Ok(Message::Binary(message))) => Heard::Frame(message),
            Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => Heard::Alive,
            Some(Ok(Message::Text(_))) => Heard::Text,
            Some(Ok(Message::Close(_)) | Err(_)) | None => Heard::Closed,
        }
    }
    fn known(&mut self) {
        if let Some(gate) = &self.gate {
            gate.open();
        }
    }
    /// The writer says it, or nobody: a socket has no other way out.
    fn ending(&mut self, _code: u16, _reason: &str) {}
}

/// What a message waiting on a direct line counts for beside its bytes, so
/// a line holds a bounded number of small ones too.
const DIRECT_MESSAGE_COST: usize = 1024;

/// The room for what waits one way on a direct line. A message larger than
/// all of it goes alone.
struct Room {
    free: Arc<Semaphore>,
    all: u32,
}

impl Room {
    fn new(bytes: usize) -> Room {
        // No more than a semaphore holds, which on 32 bits is less.
        let all = bytes.clamp(1, Semaphore::MAX_PERMITS.min(1 << 30)) as u32;
        Room { free: Arc::new(Semaphore::new(all as usize)), all }
    }

    /// Room for a message of `len` bytes, once there is: given back as the
    /// message is taken, or as the line's other end goes with it unread.
    async fn take(&self, len: usize) -> Result<OwnedSemaphorePermit, Gone> {
        let cost = u32::try_from(len.saturating_add(DIRECT_MESSAGE_COST)).unwrap_or(u32::MAX).min(self.all);
        self.free.clone().acquire_many_owned(cost).await.map_err(|_| Gone)
    }
}

/// What waits for the feed on a direct line.
enum ToFeedMessage {
    Frame(Vec<u8>, OwnedSemaphorePermit),
    Alive,
}

/// What waits for a direct line's other end.
enum FromFeedMessage {
    Frame(Bytes, OwnedSemaphorePermit),
    Ping,
    Close(u16, String),
}

/// Why a direct line ends, where its writer could not say so in its turn.
type LastWord = Arc<Mutex<Option<(u16, String)>>>;

/// The feed's end of a line that is no socket ([`Feed::serve_channel`]):
/// whole messages handed over in memory, each way through a queue with a
/// bound. Whoever holds the other end ([`ToFeed`], [`FromFeed`]) carries
/// them to the client, and sees to it that the client is there.
pub struct DirectLine {
    say: DirectSay,
    hear: DirectHear,
}

/// A direct line's end, to say what its client is to be sent
/// ([`DirectLine::split`]).
pub struct DirectSay {
    out: mpsc::UnboundedSender<FromFeedMessage>,
    room: Room,
}

/// A direct line's end, to hear what its client says
/// ([`DirectLine::split`]).
pub struct DirectHear {
    waiting: mpsc::UnboundedReceiver<ToFeedMessage>,
    last: LastWord,
    /// The largest message taken.
    most: usize,
    /// The bytes it may still send in all; none once it is known.
    unknown: Option<usize>,
}

/// A direct line's other end, to send what the client says.
pub struct ToFeed {
    waiting: mpsc::UnboundedSender<ToFeedMessage>,
    room: Room,
}

/// A direct line's other end, to take what the client is to be sent.
pub struct FromFeed {
    out: mpsc::UnboundedReceiver<FromFeedMessage>,
    /// Weak: this half alone does not keep the line open.
    alive: mpsc::WeakUnboundedSender<ToFeedMessage>,
    last: LastWord,
    /// Its close was taken: nothing comes after it.
    closed: bool,
}

/// The feed ended the line: it takes nothing more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineEnded;

/// What the feed sends on a direct line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DirectMessage {
    /// A message for the client: the feed's own bytes, shared.
    Binary(Bytes),
    /// The feed closed the line, with a WebSocket's close code and reason.
    Close(u16, String),
}

impl DirectLine {
    /// A line that holds about `bytes` each way at most (or one message, if
    /// it is larger): whoever sends more waits. An idle one holds nothing.
    pub fn new(bytes: usize) -> (DirectLine, ToFeed, FromFeed) {
        let (waiting, heard) = mpsc::unbounded_channel();
        let (say, out) = mpsc::unbounded_channel();
        let last = LastWord::default();
        let alive = waiting.downgrade();
        (
            DirectLine { say: DirectSay { out: say, room: Room::new(bytes) }, hear: DirectHear { waiting: heard, last: last.clone(), most: usize::MAX, unknown: None } },
            ToFeed { waiting, room: Room::new(bytes) },
            FromFeed { out, alive, last, closed: false },
        )
    }

    /// Its two halves, for what is carried on it in the feed's place (a cloud
    /// sandbox screen's VNC) and says and hears at once. The line ends as both
    /// are dropped.
    pub fn split(self) -> (DirectSay, DirectHear) {
        (self.say, self.hear)
    }

    /// Takes the next message, as the feed does: for what stands in for the
    /// feed in a test.
    #[doc(hidden)]
    pub async fn recv(&mut self) -> Option<Vec<u8>> {
        self.hear.recv().await
    }

    /// Sends one message, as the feed does ([`DirectLine::recv`]).
    #[doc(hidden)]
    pub async fn send(&mut self, bytes: impl Into<Bytes>) -> Result<(), LineEnded> {
        self.say.send(bytes).await
    }

    /// Closes the line, as the feed does ([`DirectLine::recv`]).
    #[doc(hidden)]
    pub async fn close(&mut self, code: u16, reason: &str) {
        close_now(&mut self.say, code, reason).await;
    }
}

impl DirectSay {
    /// Sends one message, once there is room for it.
    pub async fn send(&mut self, bytes: impl Into<Bytes>) -> Result<(), LineEnded> {
        self.frame(bytes.into()).await.map_err(|Gone| LineEnded)
    }

    /// Says why the line ends, with a WebSocket's close code, after all that
    /// was sent before it.
    pub fn end_with(self, code: u16, reason: &str) {
        let _ = self.out.send(FromFeedMessage::Close(code, reason.to_owned()));
    }
}

impl DirectHear {
    /// The next message; none once the other end is gone.
    pub async fn recv(&mut self) -> Option<Vec<u8>> {
        loop {
            match self.next().await {
                Heard::Frame(message) => return Some(message),
                Heard::Alive | Heard::Text => {}
                Heard::Closed => return None,
            }
        }
    }
}

impl ToFeed {
    /// Hands the feed one message, once there is room for it.
    pub async fn send(&self, message: Vec<u8>) -> Result<(), LineEnded> {
        let room = self.room.take(message.len()).await.map_err(|Gone| LineEnded)?;
        self.waiting.send(ToFeedMessage::Frame(message, room)).map_err(|_| LineEnded)
    }

    /// Waits until the feed has let the line go. What it said last may still
    /// be waiting in [`FromFeed`].
    pub async fn ended(&self) {
        self.waiting.closed().await;
    }
}

impl FromFeed {
    /// The next message, in the order the feed sent them; its close last.
    /// None once the feed let the line go. Nothing is lost where the wait is
    /// given up.
    ///
    /// The feed's question whether the client is there is answered here, by
    /// this being called: a client that takes nothing for long enough holds
    /// the call up, and the feed lets it go as it does a silent socket.
    pub async fn recv(&mut self) -> Option<DirectMessage> {
        while !self.closed {
            match self.out.recv().await {
                Some(FromFeedMessage::Frame(bytes, _room)) => return Some(DirectMessage::Binary(bytes)),
                Some(FromFeedMessage::Ping) => {
                    if let Some(alive) = self.alive.upgrade() {
                        let _ = alive.send(ToFeedMessage::Alive);
                    }
                }
                Some(FromFeedMessage::Close(code, reason)) => {
                    self.closed = true;
                    return Some(DirectMessage::Close(code, reason));
                }
                None => {
                    self.closed = true;
                    return locked(&self.last).take().map(|(code, reason)| DirectMessage::Close(code, reason));
                }
            }
        }
        None
    }
}

impl Say for DirectSay {
    async fn frame(&mut self, bytes: Bytes) -> Result<(), Gone> {
        let room = self.room.take(bytes.len()).await?;
        self.out.send(FromFeedMessage::Frame(bytes, room)).map_err(|_| Gone)
    }
    /// It takes no room: one is sent every [`Config::ping_every`] at most.
    async fn ping(&mut self) -> Result<(), Gone> {
        self.out.send(FromFeedMessage::Ping).map_err(|_| Gone)
    }
    async fn close(&mut self, code: u16, reason: &str) -> Result<(), Gone> {
        self.out.send(FromFeedMessage::Close(code, reason.to_owned())).map_err(|_| Gone)
    }
    async fn flush(&mut self) -> Result<(), Gone> {
        Ok(())
    }
    /// It ends as it is dropped, what waits in it still to be taken.
    async fn end(&mut self) {}
}

impl Hear for DirectHear {
    async fn next(&mut self) -> Heard {
        match self.waiting.recv().await {
            Some(ToFeedMessage::Frame(message, _room)) => {
                if message.len() > self.most {
                    return Heard::Closed;
                }
                if let Some(left) = &mut self.unknown {
                    // An empty one counts too, or they could go on for ever.
                    match left.checked_sub(message.len().max(1)) {
                        Some(less) => *left = less,
                        None => return Heard::Closed,
                    }
                }
                Heard::Frame(message)
            }
            Some(ToFeedMessage::Alive) => Heard::Alive,
            None => Heard::Closed,
        }
    }
    fn known(&mut self) {
        self.unknown = None;
    }
    fn ending(&mut self, code: u16, reason: &str) {
        *locked(&self.last) = Some((code, reason.to_owned()));
    }
}

/// The most messages one write takes from a client's queue, and the most
/// bytes of them past the first: a catch-up's frames are up to
/// `chunk_bytes` each, and a write of many of them over a slow line (a
/// phone through the relay) would take longer than `stall` as one.
const WRITE_FRAMES_MOST: usize = 16;
const WRITE_BYTES_MOST: usize = 128 * 1024;

/// Writes what waits for a client to its socket. When the socket takes
/// nothing for the set time the client is marked as behind (live only:
/// a catch-up being sent goes on, see `State::lag`), and after the longer
/// time the connection is given up.
async fn write(inner: Arc<Inner>, conn: Arc<Conn>, mut say: impl Say) {
    let config = &inner.config;
    let counts = &inner.counts;
    while let Some(entries) = conn.next(WRITE_FRAMES_MOST, WRITE_BYTES_MOST).await {
        let mut born: Vec<Instant> = Vec::new();
        for entry in &entries {
            let size = entry.bytes.len() as u64;
            match entry.kind {
                Kind::Rows { .. } | Kind::Run { .. } => {
                    Counts::add(&counts.rows_frames, 1);
                    Counts::add(&counts.rows_bytes, size);
                }
                Kind::Pieces { .. } => {
                    Counts::add(&counts.piece_frames, 1);
                    Counts::add(&counts.piece_bytes, size);
                }
                Kind::Kept | Kind::CaughtUp | Kind::Board { .. } | Kind::Deliverables | Kind::Pip { .. } | Kind::ScreenHeld { .. } | Kind::Last { .. } | Kind::Terminal => {
                    Counts::add(&counts.other_frames, 1);
                    Counts::add(&counts.other_bytes, size);
                }
                Kind::Ping => {}
            }
            if config.measure {
                born.extend(entry.born);
            }
        }
        let ends_catch_up = entries.iter().filter(|entry| matches!(entry.kind, Kind::CaughtUp)).count() as u32;
        let sending = async {
            let mut last = false;
            for Entry { bytes, kind, .. } in entries {
                match kind {
                    Kind::Ping => say.ping().await?,
                    // The goodbye, then the line's own close with the
                    // reason: the client knows why before the line ends.
                    Kind::Last { code, reason } => {
                        say.frame(bytes).await?;
                        say.close(code, &reason).await?;
                        last = true;
                        break;
                    }
                    _ => say.frame(bytes).await?,
                }
            }
            say.flush().await.map(|()| last)
        };
        tokio::pin!(sending);
        // The write is never abandoned half way: when it is slow the
        // client is marked, and the same write is waited for.
        let sent = match tokio::time::timeout(config.stall, &mut sending).await {
            Ok(sent) => sent,
            Err(_) => {
                Counts::add(&counts.stalls, 1);
                conn.stalled();
                match tokio::time::timeout(config.dead, &mut sending).await {
                    Ok(sent) => sent,
                    Err(_) => break,
                }
            }
        };
        if !matches!(sent, Ok(false)) {
            break;
        }
        if ends_catch_up > 0 {
            conn.catch_up_written(ends_catch_up);
        }
        if !born.is_empty() {
            let now = Instant::now();
            let mut delays = locked(&counts.delays);
            if delays.len() < 4_000_000 {
                delays.extend(born.iter().map(|born| now.duration_since(*born).as_micros().min(u32::MAX as u128) as u32));
            }
        }
        if conn.wants_catch_up() {
            conn.nudge();
        }
    }
    conn.close();
    say.end().await;
    conn.writer_ended();
}

/// What the connection's own task keeps between frames.
struct Session {
    project: Option<ProjectId>,
    /// The last piece the client said it has of each thread, from its
    /// hello: used when a thread becomes warm.
    tails: HashMap<ThreadId, u64>,
    warm: Vec<ThreadId>,
    /// The client takes a catch-up in parts.
    parts: bool,
    /// The client holds a working set ([`WORKING_SET_FEATURE`]): every
    /// catch-up it is sent, the first and each after it fell behind, is
    /// cut to it.
    working_set: bool,
    /// What a slow line gathers is seen to by a task of its own, started
    /// the first time the line is said to be slow.
    gathering: bool,
    chosen_at: Option<Instant>,
    /// The reads going at once ([`Config::reads_at_once`]).
    reads: Arc<Semaphore>,
    /// The reads going or waiting their turn, at most [`READS_QUEUED_MOST`].
    queued: Arc<Semaphore>,
}

/// How many reads one client may have going or waiting at once: more are
/// refused at once, never waited on in the client's line.
pub const READS_QUEUED_MOST: usize = 256;

async fn refuse(inner: &Inner, say: &mut impl Say, why: ByeWhy, reason: &str) {
    Counts::add(&inner.counts.refused, 1);
    let bye = inner.frame(&FeedFrame::Bye(Bye { why, reason: reason.into(), to: None }));
    let _ = say_now(say, bye).await;
    close_now(say, close_code(why), &close_words(reason)).await;
}

/// What clients are told when the hub stops: that it is updating, and to
/// what, or that it is stopping.
fn goodbye(inner: &Inner) -> (ByeWhy, String) {
    match locked(&inner.updating).clone() {
        Some(version) => (ByeWhy::Updating, format!("the hub is updating to {version}")),
        None => (ByeWhy::Stopping, "the hub is stopping".into()),
    }
}

/// The WebSocket close code that goes with a goodbye: 4001 for a token
/// that is no paired device's, the standard ones otherwise.
fn close_code(why: ByeWhy) -> u16 {
    match why {
        ByeWhy::Token => 4001,
        ByeWhy::Hello => 1008,
        ByeWhy::Protocol => 1002,
        ByeWhy::Stopping => 1001,
        // Service Restart: the hub is back shortly.
        ByeWhy::Updating => 1012,
        ByeWhy::Dead | ByeWhy::Other => 1000,
    }
}

/// A close's reason holds at most 123 bytes.
fn close_words(reason: &str) -> String {
    let mut end = reason.len().min(123);
    while !reason.is_char_boundary(end) {
        end -= 1;
    }
    reason[..end].to_owned()
}

/// How often a line that waits for a pairing approval is pinged, so a
/// proxy in between does not close it as idle.
const PAIR_PING: Duration = Duration::from_secs(20);

/// A screen with a pairing link: the hub pairs it, or says why not. While a
/// member is asked to approve it, the screen is told (`pair_waiting`) and
/// the line is kept alive. A screen that goes away drops the pairing.
async fn pair_line(inner: &Inner, mut say: impl Say, mut hear: impl Hear, pair: pill_proto::client::Pair, held: Option<Box<dyn Held>>) {
    // Let in by whoever pairs it, once its link is known to be a good one and
    // before it is spent: it then waits for a member's yes, minutes maybe, and
    // is given its token, and is never cut before either.
    let (waits, mut told) = crate::needs::PairWaits::held(held);
    let answer = inner.needs.devices.pair(pair, waits);
    tokio::pin!(answer);
    let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + PAIR_PING, PAIR_PING);
    let answered = loop {
        tokio::select! {
            // What it said is heard first: a screen whose close is here
            // already is gone, never given the token an approval made at the
            // same moment.
            biased;
            heard = hear.next() => match heard {
                Heard::Closed => break None,
                Heard::Frame(_) | Heard::Alive | Heard::Text => {}
            },
            answered = &mut answer => break Some(answered),
            Some(waiting) = told.recv() => {
                let frame = inner.frame(&FeedFrame::PairWaiting(waiting));
                if say_now(&mut say, frame).await.is_err() {
                    break None;
                }
            }
            _ = ping.tick() => {
                if say.ping().await.is_err() || say.flush().await.is_err() {
                    break None;
                }
            }
        }
    };
    match answered {
        // Gone: the pairing is dropped with its future.
        None => {}
        Some(Ok(paired)) => {
            let frame = inner.frame(&FeedFrame::Paired(paired));
            let _ = say_now(&mut say, frame).await;
            close_now(&mut say, 1000, "paired").await;
        }
        Some(Err(why)) => refuse(inner, &mut say, ByeWhy::Token, &why).await,
    }
}

/// The most secret form lines served at once: one more is refused at once,
/// before its frame is read further.
pub const SECRET_INTAKE_LINES: usize = 8;
/// How long a form line waits for the secret after its spec.
pub const SECRET_INTAKE_IDLE: Duration = Duration::from_secs(120);
/// The largest frame a form line takes: a secret (64 KiB at most) and its
/// frame around it.
pub const SECRET_INTAKE_FRAME_MOST: usize = 128 << 10;

/// A client's frame from a message that may hold a secret, written over once
/// it is read.
fn read_once(message: &mut [u8], most: usize) -> Result<ClientFrame, CodecError> {
    let read = decode_wiped(message, most);
    wipe_bytes(message);
    read
}

/// A `secrets.pill.link` form's line (VC-1): at most one `get_spec`, then at
/// most one `submit`, each answered with a `secret_intake_reply`; a refusal
/// closes it at once, as a submit's answer does. It is never a device's:
/// nothing of the record, the feed or a command is reached from it, and
/// the hub ([`crate::needs::Devices::secret_intake`]) never says a value.
async fn secret_intake_line(inner: &Inner, mut say: impl Say, mut hear: impl Hear, first: pill_proto::vault::SecretIntake, inflate_most: usize, mut held: Option<Box<dyn Held>>) {
    use pill_proto::vault::SecretIntake;
    let Ok(_slot) = inner.intake_lines.clone().try_acquire_owned() else {
        drop(WipedIntake(first));
        return refuse(inner, &mut say, ByeWhy::Other, "too many secret forms at once: try again in a moment").await;
    };
    // Counted among the forms from now on, never among those not known: what
    // it does with its link (spent, and the secret kept) is never cut between.
    if !let_in(&mut held) {
        drop(WipedIntake(first));
        return;
    }
    let mut frame = first;
    let mut spec_sent = false;
    loop {
        let submit = matches!(frame, SecretIntake::Submit { .. });
        let reply = inner.needs.devices.secret_intake(frame).await;
        let ok = reply.ok;
        // A password set up on a link tells its recovery key here, once.
        let bytes = encode_wiped(&FeedFrame::SecretIntakeReply(reply));
        if say_now(&mut say, bytes).await.is_err() {
            return;
        }
        if !ok || submit || spec_sent {
            close_now(&mut say, 1000, if ok { "done" } else { "refused" }).await;
            return;
        }
        spec_sent = true;
        let next = tokio::time::timeout(SECRET_INTAKE_IDLE, async {
            loop {
                match hear.next().await {
                    Heard::Frame(message) => return Some(message),
                    Heard::Alive => continue,
                    Heard::Text | Heard::Closed => return None,
                }
            }
        })
        .await;
        let mut message = match next {
            Ok(Some(message)) if message.len() <= SECRET_INTAKE_FRAME_MOST => message,
            Ok(Some(mut message)) => {
                wipe_bytes(&mut message);
                return refuse(inner, &mut say, ByeWhy::Protocol, "a secret is at most 64 KiB").await;
            }
            _ => {
                close_now(&mut say, 1000, "no secret came in time").await;
                return;
            }
        };
        frame = match read_once(&mut message, inflate_most.min(SECRET_INTAKE_FRAME_MOST * 2)) {
            Ok(ClientFrame::SecretIntake(next @ SecretIntake::Submit { .. })) => next,
            Ok(_) => return refuse(inner, &mut say, ByeWhy::Protocol, "a form sends its secret next, once").await,
            Err(why) => return refuse(inner, &mut say, ByeWhy::Protocol, &why.to_string()).await,
        };
    }
}

/// The most bytes a [`ClientFrame::DeviceProve`] takes: anything longer is
/// read as what it is, once.
const PROVE_MOST: usize = 64;

/// The next whole message of a client not known yet. `Err`: none came by
/// `until`.
async fn first_frame(hear: &mut impl Hear, until: tokio::time::Instant) -> Result<Option<Vec<u8>>, tokio::time::error::Elapsed> {
    tokio::time::timeout_at(until, async {
        loop {
            match hear.next().await {
                Heard::Frame(message) => return Some(message),
                Heard::Alive => continue,
                Heard::Text | Heard::Closed => return None,
            }
        }
    })
    .await
}

/// Serves one client's line, over whatever carries it, until it ends.
async fn serve(inner: Arc<Inner>, mut say: impl Say, mut hear: impl Hear, mut held: Option<Box<dyn Held>>) {
    let config = inner.config.clone();
    // Deflated frames are text: allowed to grow eightfold, up to the
    // largest plain frame and no further.
    let inflate_most = config.inbound_most.saturating_mul(8).min(config.inbound_most.max(8 << 20).saturating_mul(2));
    // A hello is small: it is taken at no more than `hello_most`, and
    // inflates to eight times that at most, before anyone is known.
    let hello_inflate = config.hello_most.saturating_mul(8);

    // The first frame says who the device is and what it has. A device that
    // proves its own key asks for a challenge before it, once, and both come
    // within the time one hello has.
    let until = tokio::time::Instant::now() + config.hello_within;
    let mut first = first_frame(&mut hear, until).await;
    let mut nonce: Option<String> = None;
    if let Ok(Some(message)) = &first {
        if message.len() <= PROVE_MOST && matches!(decode_wiped::<ClientFrame>(message, PROVE_MOST), Ok(ClientFrame::DeviceProve)) {
            let Some(said) = inner.needs.devices.challenge() else {
                return refuse(&inner, &mut say, ByeWhy::Protocol, "this hub takes no device proofs").await;
            };
            let frame = inner.frame(&FeedFrame::DeviceChallenge(pill_proto::client::DeviceChallenge { nonce: said.clone() }));
            // One that reads nothing holds its place no longer than a hello may take.
            if !matches!(tokio::time::timeout_at(until, say_now(&mut say, frame)).await, Ok(Ok(()))) {
                return;
            }
            nonce = Some(said);
            first = first_frame(&mut hear, until).await;
        }
    }
    let hello: Hello = match first {
        Ok(Some(message)) if message.len() > config.hello_most => {
            return refuse(&inner, &mut say, ByeWhy::Hello, "a hello is small").await;
        }
        // It may be a secret form's, sending what was typed at once.
        Ok(Some(mut message)) => match read_once(&mut message, hello_inflate) {
            Ok(ClientFrame::Hello(hello)) => hello,
            // A line that asked for a challenge is a device's: a hello alone
            // answers it.
            Ok(other) if nonce.is_some() => {
                if let ClientFrame::SecretIntake(intake) = other {
                    drop(WipedIntake(intake));
                }
                return refuse(&inner, &mut say, ByeWhy::Hello, "a challenge is answered with a hello").await;
            }
            // A screen with a pairing link: paired, given its token, and
            // the line closes. It says hello again with the token.
            Ok(ClientFrame::Pair(pair)) => return pair_line(&inner, say, hear, pair, held).await,
            // A secret form (`secrets.pill.link`): its spec, or the secret
            // typed in, on a line of its own that is never a device's.
            Ok(ClientFrame::SecretIntake(intake)) if message.len() > SECRET_INTAKE_FRAME_MOST => {
                drop(WipedIntake(intake));
                return refuse(&inner, &mut say, ByeWhy::Protocol, "a secret is at most 64 KiB").await;
            }
            Ok(ClientFrame::SecretIntake(intake)) => return secret_intake_line(&inner, say, hear, intake, hello_inflate.min(SECRET_INTAKE_FRAME_MOST * 2), held).await,
            Ok(_) => return refuse(&inner, &mut say, ByeWhy::Hello, "the first frame is a hello").await,
            Err(why) => return refuse(&inner, &mut say, ByeWhy::Protocol, &why.to_string()).await,
        },
        Ok(None) => return,
        Err(_) => return refuse(&inner, &mut say, ByeWhy::Hello, "no hello came in time").await,
    };
    // The highest version of the frames both speak; a client from before
    // ranges speaks only the one in every message's first byte.
    let peer = Range::of_peer(hello.version.unwrap_or(FEED_VERSION as u32), hello.min_version, hello.max_version);
    let version = match negotiate(Range::new(CLIENT_MIN_VERSION, CLIENT_VERSION), peer) {
        Ok(version) => version,
        Err(why) => return refuse(&inner, &mut say, ByeWhy::Protocol, &format!("no version of the frames in common: {why}")).await,
    };
    // From before the device is looked up: revoked from here on, it is not
    // let in, whatever the look-up says.
    let handshake = Handshake::begin(&inner);
    let known = match (hello.proof.clone(), nonce) {
        (None, _) => inner.needs.devices.who(hello.token.clone()).await,
        // A challenge is this line's alone and for this hello alone.
        (Some(proof), Some(nonce)) => inner.needs.devices.who_proved(proof, nonce).await,
        (Some(_), None) => {
            drop(handshake);
            return refuse(&inner, &mut say, ByeWhy::Hello, "a proof answers a challenge").await;
        }
    };
    let who = match known {
        Ok(Some(who)) => who,
        Ok(None) => {
            drop(handshake);
            return refuse(&inner, &mut say, ByeWhy::Token, "that token is no paired device's").await;
        }
        // The hub could not tell just now: that is no word on the token, so
        // the device is not told to drop it, only to dial again in a while.
        Err(why) => {
            drop(handshake);
            eprintln!("pill-sync: a device could not be checked: {why}");
            return refuse(&inner, &mut say, ByeWhy::Stopping, &format!("the hub could not check this device just now: {why}")).await;
        }
    };
    // Nor does it take a place among those not known yet.
    if !let_in(&mut held) {
        return;
    }
    let conn = Arc::new(Conn::new(
        inner.next_conn.fetch_add(1, Ordering::Relaxed),
        who.member.clone(),
        who.device.clone(),
        inner.limits(),
    ));
    let mut features = intersect_features(CLIENT_FEATURES, &hello.features);
    let working_set = features.iter().any(|feature| feature == WORKING_SET_FEATURE);
    // Both said so: a command may carry a file's bytes after its frame, as they are.
    let binary = features.iter().any(|f| f == pill_proto::client::BINARY_BYTES_FEATURE);
    // What the hub offers is its own to say: a client need not name it. Only
    // ever a part of the app, never a feature of the frames, so nothing the
    // two did not agree on is switched on by it.
    for offered in config.advertised_features.iter().filter(|f| f.starts_with(pill_proto::features::FEATURE_PREFIX)) {
        if !features.contains(offered) {
            features.push(offered.clone());
        }
    }
    *conn.features.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = features.clone();
    conn.lock().other_item_counts = conn.has_feature(OTHER_ITEM_COUNTS_FEATURE);
    conn.push_kept(inner.frame(&FeedFrame::Welcome(Welcome {
        member: who.member.clone(),
        rev: locked(&inner.mirror).rev,
        batch_ms: config.batch.as_millis() as u64,
        screenful: config.screen_pieces as u32,
        warm_most: config.warmth.most as u32,
        version: Some(version),
        features,
        app_version: config.app_version.clone(),
        device: who.device.clone(),
        hub_key: config.hub_key.clone(),
        hub_e2e_key: config.hub_e2e_key.clone(),
        relay_early_key: inner.needs.devices.relay_early_key(),
    })));
    // Followed from before it is let in, so a stop is either seen there or
    // heard in the loop below.
    let mut stopping = inner.stopping.subscribe();
    let mut guard = match handshake.admit(&conn) {
        Ok(guard) => guard,
        Err((why, reason)) => {
            // It took a line's number, which put off letting the snapshots
            // go for a line that left before it.
            let_go_idle_snapshots(&inner);
            return refuse(&inner, &mut say, why, &reason).await;
        }
    };
    // A paired device's, and let in: its frames may now be as large as a
    // dictation. Nothing was read of it since its hello.
    hear.known();
    // After the guard, so dropped before it: this task aborted, the line's
    // own are told to end before the rows hear the line closed.
    let mut tasks: JoinSet<()> = JoinSet::new();
    let mut health = inner.health_out.subscribe();
    if !conn.is_cut() {
        if let Some(frame) = health.borrow_and_update().clone() {
            conn.push_kept(frame);
        }
        inner.needs.devices.greet(&who.member, &mut |frame| {
            conn.push_kept(inner.frame(frame));
        });
    }
    // Revoked since it was let in, with nothing written to it yet: it is
    // refused as one never let in is, no more than a second spent on a client
    // that reads nothing.
    if let Some(reason) = conn.take_cut() {
        let _ = tokio::time::timeout(BYE_WITHIN, refuse(&inner, &mut say, ByeWhy::Token, &reason)).await;
        return guard.finish(&mut tasks).await;
    }

    tasks.spawn(write(inner.clone(), conn.clone(), say));
    let (ordered, waiting) = mpsc::channel::<Waiting>(config.commands_waiting.max(1));
    tasks.spawn(answer_commands(inner.clone(), conn.clone(), waiting));
    let (held, waiting_held) = mpsc::channel::<Waiting>(config.commands_waiting.max(1));
    tasks.spawn(answer_commands(inner.clone(), conn.clone(), waiting_held));
    let commands = Lanes { ordered, held, setup: Arc::new(Semaphore::new(SETUP_AT_ONCE)), setup_queued: Arc::new(Semaphore::new(SETUP_QUEUED_MOST)) };
    let parts = hello.parts.then(|| hello.project.clone());
    let ws = working_set.then(|| hello.project.clone());
    // Said before the catch-up is cut into frames, so it is cut for the link.
    let slow = hello.low_bandwidth && conn.has_feature(SLOW_LINK_TUNING_FEATURE);
    if slow {
        conn.pace(Some(inner.slow()));
    }
    start_catch_up(&inner, &conn, hello.have, false, parts, ws, &mut tasks);

    let mut session = Session {
        project: hello.project,
        tails: hello.tails.into_iter().take(config.tails_named).collect(),
        warm: Vec::new(),
        parts: hello.parts,
        working_set,
        gathering: false,
        chosen_at: None,
        reads: Arc::new(Semaphore::new(config.reads_at_once.max(1))),
        queued: Arc::new(Semaphore::new(READS_QUEUED_MOST.max(config.reads_at_once.max(1)))),
    };
    if slow {
        pace(&inner, &conn, &mut session, &mut tasks, true);
    }
    let mut tick = tokio::time::interval(config.warm_every);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut heard = Instant::now();
    let mut asked = Instant::now();
    // Its hello said it is in use: the next word of that is a while off.
    let mut seen = Instant::now();
    let mut bye: Option<(ByeWhy, String)> = None;

    loop {
        // Looked at ahead of whatever else is ready: nothing more is read
        // from a device whose access was taken away.
        if let Some(reason) = conn.take_cut() {
            bye = Some((ByeWhy::Token, reason));
            break;
        }
        tokio::select! {
            message = hear.next() => {
                heard = Instant::now();
                match message {
                    Heard::Frame(mut message) => {
                        let read = read_client(&message, inflate_most, binary);
                        if holds_secrets(&read) {
                            wipe_bytes(&mut message);
                        }
                        match read {
                            Ok(frame) => {
                                // Only a frame that reads says its device is in use.
                                if let Some(device) = conn.device.as_deref().filter(|_| heard.duration_since(seen) >= config.seen_every) {
                                    seen = heard;
                                    inner.needs.devices.seen(device);
                                }
                                if !handle(&inner, &conn, &mut session, &commands, &mut tasks, frame).await {
                                    // A lane ends as soon as it sees the cut, maybe before this task does,
                                    // and a stop ends the wait for room on one: the client is told why all
                                    // the same.
                                    bye = match conn.take_cut() {
                                        Some(reason) => Some((ByeWhy::Token, reason)),
                                        None => inner.stopped().then(|| goodbye(&inner)),
                                    };
                                    break;
                                }
                            }
                            Err(Unread::Close(why)) => {
                                bye = Some((ByeWhy::Protocol, why.to_string()));
                                break;
                            }
                            Err(unread) => answer_unread(&inner, &conn, unread),
                        }
                    }
                    Heard::Alive => {}
                    Heard::Text => {
                        bye = Some((ByeWhy::Protocol, "every message is binary".into()));
                        break;
                    }
                    Heard::Closed => break,
                }
            }
            _ = conn.nudged() => {
                if let Some(reason) = conn.take_cut() {
                    bye = Some((ByeWhy::Token, reason));
                    break;
                }
                if conn.is_closed() {
                    break;
                }
                let from = conn.lock().behind_from();
                if let Some(from) = from {
                    if conn.wants_catch_up() {
                        let parts = session.parts.then(|| session.project.clone());
                        let ws = session.working_set.then(|| session.project.clone());
                        start_catch_up(&inner, &conn, Have::all(from), true, parts, ws, &mut tasks);
                    }
                }
                if session.chosen_at.is_none() && conn.caught.load(Ordering::Acquire) {
                    choose_warm(&inner, &conn, &mut session, Instant::now());
                }
                top_up(&inner, &conn, true);
            }
            _ = tick.tick() => {
                let now = Instant::now();
                if now.duration_since(heard) > config.silent_most {
                    bye = Some((ByeWhy::Dead, "nothing was heard from the client".into()));
                    break;
                }
                if now.duration_since(heard) > config.ping_every && now.duration_since(asked) > config.ping_every {
                    asked = now;
                    conn.push_ping();
                }
                // Warm threads come after the first catch-up: their pieces
                // would share the line with it.
                let caught = conn.caught.load(Ordering::Acquire);
                if caught && session.chosen_at.is_none_or(|at| now.duration_since(at) >= config.choose_every) {
                    choose_warm(&inner, &conn, &mut session, now);
                }
                top_up(&inner, &conn, false);
            }
            _ = stopping.changed() => {
                bye = Some(goodbye(&inner));
                break;
            }
            Ok(()) = health.changed() => {
                if let Some(frame) = health.borrow_and_update().clone() {
                    conn.push_kept(frame);
                }
            }
            // A task of this client that ended: nothing to do but take it
            // off the set.
            Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
        }
        if conn.is_closed() {
            break;
        }
    }

    if let Some((why, reason)) = bye {
        // The goodbye goes ahead of whatever waits, then the line's own
        // close with the reason; the line is cut once both have left, or
        // after a second for a client that reads nothing.
        let (code, words) = (close_code(why), close_words(&reason));
        let to = if why == ByeWhy::Updating { locked(&inner.updating).clone() } else { None };
        say_bye(&conn, &mut hear, inner.frame(&FeedFrame::Bye(Bye { why, reason, to })), code, words).await;
    }
    guard.finish(&mut tasks).await;
}

/// Queues a line's goodbye and its close, and waits for both to leave. The
/// line is told why first, whether or not its writer still takes a goodbye:
/// one that has just given up, or does so now, says nothing itself.
async fn say_bye(conn: &Conn, hear: &mut impl Hear, bye: Bytes, code: u16, words: String) {
    hear.ending(code, &words);
    if conn.push_last(bye, code, words) {
        let _ = tokio::time::timeout(BYE_WITHIN, conn.ended()).await;
    }
}

/// How long a goodbye may take to leave for a client that reads nothing.
const BYE_WITHIN: Duration = Duration::from_secs(1);

/// Where no client is left, lets the snapshots go once none has come for
/// [`Config::snapshots_idle`]: called as each leaves, its catch-up ended, so
/// none is kept behind it.
fn let_go_idle_snapshots(inner: &Arc<Inner>) {
    if !locked(&inner.conns).is_empty() {
        return;
    }
    // Called as a line's task is dropped too, maybe with the runtime.
    let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
    let (idle, last) = (inner.config.snapshots_idle, inner.next_conn.load(Ordering::Relaxed));
    let inner = Arc::downgrade(inner);
    runtime.spawn(async move {
        tokio::time::sleep(idle).await;
        let Some(inner) = inner.upgrade() else { return };
        // One that came since lets them go itself when it leaves.
        if inner.next_conn.load(Ordering::Relaxed) == last {
            locked(&inner.snapshots).clear();
        }
    });
}

/// Answers a frame that said hello's line could not read but that names
/// what it was for ([`Unread`]): a read is told it failed, a command is
/// refused as invalid, and a change of what is on screen is dropped. The
/// line stays open, so one bad id a device holds never cuts its other reads
/// and commands. Each answer is small (its reason bounded) and one per
/// message the client sent, as a `pong` is: queued as one is.
fn answer_unread(inner: &Inner, conn: &Conn, unread: Unread) {
    if !matches!(unread, Unread::Close(_)) {
        Counts::add(&inner.counts.unread_frames, 1);
    }
    let reason = unread.reason();
    let frame = match unread {
        Unread::Failed { req, .. } => FeedFrame::Failed(Failed { req, thread: None, reason }),
        Unread::Refused { id, .. } => {
            let rejected = Rejected::invalid(reason);
            FeedFrame::Refused(Refused { id, reason: rejected.to_string(), rejected })
        }
        // What is on screen changes nothing here: the frame is dropped, unanswered, and never logged (a client
        // could send any number of them), only counted.
        Unread::Ignored { .. } | Unread::Close(_) => return,
    };
    conn.push_kept(inner.frame(&frame));
}

/// Whether a live picture of `slot`, and the words of what it shows, are for
/// an owner's lines alone: an integration session's are ([`Feed::owners_of`]),
/// a desktop's (the empty slot) go to every line that has its thread open.
fn owners_alone(slot: &str) -> bool {
    !slot.is_empty()
}

/// Holds back from a line the live pictures kept of a thread it has open
/// ([`KeptScreens`]) that it may see ([`owners_alone`]), as from the lines
/// that held them back before it. Returns those its client asks for, to be
/// sent ([`send_released`]).
fn resume_screens(inner: &Inner, conn: &Conn, thread: &ThreadId) -> Vec<Released> {
    let owner = locked(&inner.mirror).owners.contains(&conn.member);
    let mut released = Vec::new();
    inner.screens.each(thread, |kept| {
        if owners_alone(&kept.slot) && !owner {
            return;
        }
        released.extend(conn.resume_screen(thread, &kept.slot, &kept.picture, &kept.words));
    });
    released.reverse();
    released
}

/// Packs the live pictures a line is owed, the first of them first, off the
/// async threads when large, and sends them.
async fn send_released(inner: &Inner, conn: &Conn, released: Vec<Released>) {
    for released in released {
        // A frame is plain data: it always has a JSON form.
        let json = serde_json::to_vec(&*released.picture.frame).unwrap_or_else(|_| b"{}".to_vec());
        if let Some(bytes) = pack_frame(json, inner.config.packing).await {
            conn.push_released(&released, bytes);
        }
    }
}

/// Paces a client's line for a slow link, or as any other again. What a
/// slow line gathers is sent from a task of its own, so it goes on time
/// whatever the client's line waits on.
fn pace(inner: &Arc<Inner>, conn: &Arc<Conn>, session: &mut Session, tasks: &mut JoinSet<()>, slow: bool) {
    if conn.pace(slow.then(|| inner.slow())) {
        top_up(inner, conn, true);
    }
    if !slow || std::mem::replace(&mut session.gathering, true) {
        return;
    }
    let (inner, conn) = (inner.clone(), conn.clone());
    tasks.spawn(async move {
        while !conn.is_closed() {
            conn.gathered().await;
            if conn.flush_gathered() {
                top_up(&inner, &conn, true);
            }
        }
    });
}

/// Acts on one frame from a client. False ends the connection.
async fn handle(
    inner: &Arc<Inner>,
    conn: &Arc<Conn>,
    session: &mut Session,
    commands: &Lanes,
    tasks: &mut JoinSet<()>,
    frame: ClientFrame,
) -> bool {
    match frame {
        // A second hello changes nothing: the first said who this is.
        // A secret form's frame is never a device's: only a line of its own
        // takes one.
        // Nor is a challenge asked for once the line is a device's.
        ClientFrame::Hello(_) | ClientFrame::Pair(_) | ClientFrame::SecretIntake(_) | ClientFrame::DeviceProve | ClientFrame::Unknown => {}
        ClientFrame::DeviceKeyAdd(key) => {
            let kept = inner.needs.devices.keep_key(conn.device.clone(), key).await;
            conn.push_kept(inner.frame(&FeedFrame::DeviceKeyKept(kept)));
        }
        // What the device says of its notifications, to the hub: never
        // answered, never kept here, and only from a line that negotiated
        // them (its unfocus on close is said the same way).
        ClientFrame::Focus(_) | ClientFrame::RegisterPush(_) | ClientFrame::UnregisterPush if !conn.has_feature(pill_proto::notifications::NOTIFICATIONS_FEATURE) => {}
        ClientFrame::Focus(focus) => {
            inner.needs.devices.notifications(conn.member.clone(), conn.device.clone(), conn.id, crate::needs::DeviceNotice::Focus(focus)).await;
        }
        ClientFrame::RegisterPush(register) => {
            inner.needs.devices.notifications(conn.member.clone(), conn.device.clone(), conn.id, crate::needs::DeviceNotice::RegisterPush(register)).await;
        }
        ClientFrame::UnregisterPush => {
            inner.needs.devices.notifications(conn.member.clone(), conn.device.clone(), conn.id, crate::needs::DeviceNotice::UnregisterPush).await;
        }
        // Only from a line that agreed it: never answered.
        ClientFrame::Pace(_) if !conn.has_feature(SLOW_LINK_TUNING_FEATURE) => {}
        ClientFrame::Pace(said) => {
            // Live pictures are held back only on a slow line whose client
            // asked for it: any other is sent them as ever.
            let deferring = said.low_bandwidth && said.defer_live_screens && conn.has_feature(CUA_FRAME_DEFERRAL_FEATURE);
            let begins = deferring && !conn.defers_screens();
            conn.screens_received(said.live_screens_received);
            let mut released = conn.set_screens(deferring, said.live_screen_threads);
            pace(inner, conn, session, tasks, said.low_bandwidth);
            // A page loaded again says it after the threads it opened.
            if begins {
                for thread in conn.open_threads() {
                    released.extend(resume_screens(inner, conn, &thread));
                }
            }
            send_released(inner, conn, released).await;
        }
        ClientFrame::Ping(ping) => {
            conn.push_kept(inner.frame(&FeedFrame::Pong(ping)));
        }
        ClientFrame::View(view) => {
            if session.project != view.project {
                session.project = view.project;
                if conn.caught.load(Ordering::Acquire) {
                    choose_warm(inner, conn, session, Instant::now());
                }
            }
        }
        ClientFrame::Open(open) => {
            // Noted at once, so a close that follows directly is not
            // overtaken by the opening.
            let (newly, opening) = {
                let mut state = conn.lock();
                let newly = !state.threads.contains_key(&open.thread);
                let sent = if newly { state.left_at(&open.thread) } else { 0 };
                let cursor = state.threads.entry(open.thread.clone()).or_default();
                if newly {
                    cursor.sent = sent;
                }
                cursor.wanted = true;
                cursor.open = false;
                cursor.opening = cursor.opening.wrapping_add(1);
                (newly, cursor.opening)
            };
            let tail = match newly {
                true => inner.tails.hold(&open.thread),
                false => match inner.tails.get(&open.thread) {
                    Some(tail) => tail,
                    None => return true,
                },
            };
            locked(&inner.opened).note(&conn.member, &open.thread, Instant::now());
            let (inner, conn) = (inner.clone(), conn.clone());
            tasks.spawn(async move {
                let put_on = loop {
                    if let Err(reason) = tail.ready(READ_WITHIN).await {
                        break Err(reason);
                    }
                    // The tail the client's interest is in now: one let go
                    // and taken up again meanwhile is another. One written
                    // over since it was ready is waited for again.
                    let mine = inner.tails.get(&open.thread).is_some_and(|now| Arc::ptr_eq(&now, &tail));
                    if !mine {
                        break Ok(());
                    }
                    if tail.attach(&conn, open.have, opening) {
                        let released = resume_screens(&inner, &conn, &open.thread);
                        send_released(&inner, &conn, released).await;
                        // After its pieces, which name the turn it is of.
                        for frame in inner.needs.devices.opened(conn.member.clone(), open.thread.clone()).await {
                            conn.push_open(&open.thread, inner.frame(&frame));
                        }
                        break Ok(());
                    }
                };
                if let Err(reason) = put_on {
                    // It could not be put on screen, and is no longer
                    // wanted there: the client asks again when it
                    // likes.
                    let let_go = {
                        let mut state = conn.lock();
                        let mine = state.threads.get(&open.thread).is_some_and(|cursor| cursor.opening == opening);
                        let mut let_go = false;
                        if mine {
                            if let Some(cursor) = state.threads.get_mut(&open.thread) {
                                cursor.wanted = false;
                                let_go = !cursor.warm;
                            }
                            if let_go {
                                state.leave(&open.thread);
                            }
                        }
                        let_go
                    };
                    if let_go {
                        inner.release(&open.thread);
                    }
                    conn.push_kept(inner.frame(&FeedFrame::Failed(Failed {
                        req: 0,
                        thread: Some(open.thread),
                        reason,
                    })));
                }
            });
        }
        ClientFrame::Close(close) => {
            let let_go = {
                let mut state = conn.lock();
                state.forget_screens(&close.thread);
                match state.threads.get_mut(&close.thread) {
                    Some(cursor) => {
                        cursor.wanted = false;
                        cursor.open = false;
                        let let_go = !cursor.warm;
                        if let_go {
                            state.leave(&close.thread);
                        }
                        Some(let_go)
                    }
                    None => None,
                }
            };
            if let Some(let_go) = let_go {
                if let Some(tail) = inner.tails.get(&close.thread) {
                    tail.detach(conn);
                }
                if let_go {
                    inner.release(&close.thread);
                }
                if inner.open_conns(&close.thread).is_empty() {
                    inner.screens.forget(&close.thread);
                }
            }
        }
        ClientFrame::Page(page) => {
            let Some(queued) = queue_read(inner, conn, session, tasks, page.req) else { return true };
            let (inner, conn, reads) = (inner.clone(), conn.clone(), session.reads.clone());
            tasks.spawn(async move {
                let Ok(leave) = reads.acquire_owned().await else { return };
                // A device whose access was taken away has nothing more read.
                if conn.is_cut() || conn.is_closed() {
                    return;
                }
                let bytes = read_page(&inner, page, conn.slow_packing()).await;
                conn.push_wait(bytes).await;
                drop(leave);
                drop(queued);
            });
        }
        ClientFrame::Detail(detail) => {
            let Some(queued) = queue_read(inner, conn, session, tasks, detail.req) else { return true };
            let (inner, conn, reads) = (inner.clone(), conn.clone(), session.reads.clone());
            tasks.spawn(async move {
                let Ok(leave) = reads.acquire_owned().await else { return };
                // A device whose access was taken away has nothing more read.
                if conn.is_cut() || conn.is_closed() {
                    return;
                }
                let bytes = read_detail(&inner, detail, conn.slow_packing()).await;
                conn.push_wait(bytes).await;
                drop(leave);
                drop(queued);
            });
        }
        ClientFrame::Board(watch) => {
            let Some(project) = watch.project else {
                *locked(&conn.board) = None;
                return true;
            };
            let scope = watch.scope.as_deref().and_then(|scope| pill_proto::BoardScope::parse(scope).ok()).unwrap_or(pill_proto::BoardScope::All);
            let n = inner.next_conn.fetch_add(1, Ordering::Relaxed);
            let after = watch.after.unwrap_or(0);
            *locked(&conn.board) = Some(BoardSub { project: project.clone(), scope, rev: None, after, n });
            let (inner, conn) = (inner.clone(), conn.clone());
            tasks.spawn(async move { resume_board(&inner, &conn, project, watch.after, watch.rev, n).await });
        }
        ClientFrame::Deliverables(watch) => {
            *locked(&conn.deliverables) = watch.watch.then_some(DeliverablesSub { project: watch.project });
        }
        ClientFrame::Get(get) => {
            // A live dashboard is sent ticks from the ask on; an ask without
            // `live` stops them.
            if let Wanted::UsageDashboard { live, .. } = &get.what {
                conn.usage_live.store(*live, std::sync::atomic::Ordering::Relaxed);
            }
            if from_copy(inner, conn, &get, tasks) {
                return true;
            }
            // A terminal's typing, resize and unsubscribe, a person's input on a
            // desktop they took over, and a text read aloud called off:
            // answered here, in the order they came, never waiting their turn
            // among the line's reads (keys typed fast would be refused, or
            // reordered).
            if matches!(get.what, Wanted::TerminalInput { .. } | Wanted::TerminalResize { .. } | Wanted::TerminalUnsubscribe { .. } | Wanted::CuaInput { .. } | Wanted::TtsCancel { .. }) {
                if let Some(answer) = inner.needs.rows.ask_now(conn.id, &conn.member, get.req, &get.what) {
                    let frame = answer.unwrap_or_else(|reason| FeedFrame::Failed(Failed { req: get.req, thread: None, reason }));
                    conn.push_kept(inner.frame(&frame));
                    return true;
                }
            }
            let Some(queued) = queue_read(inner, conn, session, tasks, get.req) else { return true };
            let (inner, conn) = (inner.clone(), conn.clone());
            // Told as it comes, in the line's order, before it waits its
            // turn among the line's reads: a terminal's subscribe is stamped
            // here, so an unsubscribe that follows it (answered at once,
            // above, as it comes) is never undone by it.
            inner.needs.rows.arrived(conn.id, &conn.member, get.req, &get.what);
            let reads = session.reads.clone();
            tasks.spawn(async move {
                let Ok(leave) = reads.acquire_owned().await else { return };
                // A device whose access was taken away has nothing more read.
                // What `arrived` kept for it goes as the line closes.
                if conn.is_cut() || conn.is_closed() {
                    return;
                }
                let binary = Binary {
                    bytes: conn.has_feature(pill_proto::client::BINARY_BYTES_FEATURE),
                    files: conn.has_feature(pill_proto::client::BINARY_BYTES_FEATURE) && conn.has_feature(pill_proto::client::BINARY_FILES_FEATURE),
                };
                // Its audio is pushed beside this answer: none before it.
                let spoken = matches!(get.what, Wanted::TtsSpeak { .. }).then_some(get.req);
                let bytes = read_rows_on(&inner, conn.id, &conn.member, get, binary, conn.slow_packing()).await;
                let sent = conn.push_wait(bytes).await;
                if let Some(req) = spoken {
                    inner.needs.rows.answered(conn.id, req, sent);
                }
                drop(leave);
                drop(queued);
            });
        }
        ClientFrame::Cmd(command) if in_its_own_task(&command.name) => {
            // An integration's setup step (an install may take a quarter of
            // an hour), or a sign-in's finish (minutes, where its provider is
            // slow), is answered in a task of its own, at most
            // [`SETUP_AT_ONCE`] at a time: none is held up behind another,
            // nor holds up this client's other commands. Too many waiting
            // already: refused at once.
            let (inner, conn) = (inner.clone(), conn.clone());
            let Ok(queued) = commands.setup_queued.clone().try_acquire_owned() else {
                let rejected = Rejected::Failed { error: format!("{SETUP_QUEUED_MOST} steps wait on this connection already: try again when some are answered") };
                let busy = FeedFrame::Refused(Refused { id: command.id.clone(), reason: rejected.to_string(), rejected });
                let bytes = inner.frame(&busy);
                tasks.spawn(async move {
                    conn.push_wait(bytes).await;
                });
                return true;
            };
            let at_once = commands.setup.clone();
            tasks.spawn(async move {
                let Ok(turn) = at_once.acquire_owned().await else { return };
                // A device whose access was taken away has nothing more done.
                if conn.is_cut() || conn.is_closed() {
                    return;
                }
                let bytes = answer(&inner, conn.id, &conn.member, conn.device.as_deref(), command).await;
                conn.push_wait(bytes).await;
                drop(turn);
                drop(queued);
            });
        }
        ClientFrame::Cmd(command) => {
            // Waits when too many wait already, which holds up only this
            // client's own line, and never its end.
            let lane = if held_lane(&command.name) { &commands.held } else { &commands.ordered };
            if !queue_command(conn, inner.stopping.subscribe(), lane, command).await {
                return false;
            }
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Threads
// ---------------------------------------------------------------------------

/// Sends a client what it lacks of the threads it holds: of those on
/// screen only, or of the warm ones too.
fn top_up(inner: &Inner, conn: &Conn, only_open: bool) {
    let threads: Vec<ThreadId> = conn
        .lock()
        .threads
        .iter()
        .filter(|(_, cursor)| cursor.open || (cursor.warm && !only_open))
        .map(|(thread, _)| thread.clone())
        .collect();
    for thread in threads {
        if let Some(tail) = inner.tails.get(&thread) {
            if tail.holds().1 > 0 {
                tail.top_up(conn);
            }
        }
    }
}

/// Chooses the warm set for a client again and tells it when it changed.
fn choose_warm(inner: &Arc<Inner>, conn: &Arc<Conn>, session: &mut Session, now: Instant) {
    session.chosen_at = Some(now);
    let warmth = inner.config.warmth;
    let chosen = {
        let mirror = locked(&inner.mirror);
        let mut opened = locked(&inner.opened);
        opened.trim(now, warmth.lately);
        let times = locked(&inner.times);
        choose(&mirror, &conn.member, session.project.as_ref(), &opened, &times, now, &warmth)
    };
    if chosen == session.warm {
        return;
    }
    let now_warm: HashSet<&ThreadId> = chosen.iter().collect();
    let mut newly = Vec::new();
    let mut let_go = Vec::new();
    {
        let mut state = conn.lock();
        if state.closed {
            return;
        }
        for thread in &chosen {
            match state.threads.get_mut(thread) {
                Some(cursor) => cursor.warm = true,
                None => {
                    // What the client said in its hello it has of the
                    // thread counts once. A thread that turns warm again
                    // later is sent whole.
                    let claim = session.tails.remove(thread).unwrap_or(0);
                    state.left_at(thread);
                    state.threads.insert(thread.clone(), Cursor { claim, warm: true, ..Cursor::default() });
                    newly.push(thread.clone());
                }
            }
        }
        for thread in &session.warm {
            if now_warm.contains(thread) {
                continue;
            }
            if let Some(cursor) = state.threads.get_mut(thread) {
                cursor.warm = false;
                if !cursor.wanted {
                    state.leave(thread);
                    let_go.push(thread.clone());
                }
            }
        }
    }
    // The client hears which threads are warm before any of their pieces:
    // a tail already read tops up at once, and must not get ahead of this.
    session.warm = chosen;
    conn.push_kept(inner.frame(&FeedFrame::Warm(Warm { threads: session.warm.clone() })));
    for thread in &newly {
        let tail = inner.tails.hold(thread);
        // Its last screenful goes as soon as it is read, not at the next
        // look.
        let conn = conn.clone();
        tokio::spawn(async move {
            if tail.ready(READ_WITHIN).await.is_ok() && !conn.is_closed() {
                tail.top_up(&conn);
            }
        });
    }
    for thread in &let_go {
        inner.release(thread);
    }
}

/// An answer to a read, for a line that may be on a slow link (`slow`: how
/// its frames are written). Deflated harder there, and off the async threads
/// when large.
async fn answer_packed(inner: &Inner, slow: Option<Packing>, frame: &FeedFrame) -> Bytes {
    if let Some(packing) = slow {
        if let Some(bytes) = pack_frame(serde_json::to_vec(frame).unwrap_or_else(|_| b"{}".to_vec()), packing).await {
            return bytes;
        }
    }
    encode(frame, inner.config.packing)
}

/// A place among the line's reads for `req`, going or waiting its turn. The
/// client's line is never held up by its own reads: a read waits for its turn
/// in a task of its own (a Memory answer may take minutes). None: too many
/// wait already, and the client is told so at once.
fn queue_read(inner: &Inner, conn: &Arc<Conn>, session: &Session, tasks: &mut JoinSet<()>, req: u64) -> Option<OwnedSemaphorePermit> {
    if let Ok(queued) = session.queued.clone().try_acquire_owned() {
        return Some(queued);
    }
    let busy = FeedFrame::Failed(Failed { req, thread: None, reason: format!("{READS_QUEUED_MOST} reads wait on this connection already: try again when some are answered") });
    let (conn, bytes) = (conn.clone(), encode(&busy, inner.config.packing));
    tasks.spawn(async move {
        conn.push_wait(bytes).await;
    });
    None
}

async fn read_page(inner: &Inner, page: PageRequest, slow: Option<Packing>) -> Bytes {
    let limit = (page.limit.unwrap_or(inner.config.screen_pieces as u32) as usize).clamp(1, inner.config.page_most.max(1));
    let read = if let Some(seq) = page.around {
        read_window(inner, &page.thread, seq, limit).await
    } else if let Some(after) = page.after {
        read_newer(inner, &page.thread, after, limit).await
    } else {
        read_older(inner, &page.thread, page.before.unwrap_or(u64::MAX), limit).await
    };
    let frame = match read {
        Ok(read) => FeedFrame::Pieces(PiecesFrame {
            thread: page.thread,
            after: read.after,
            pieces: join(read.pieces),
            req: Some(page.req),
            live: false,
            has_older: read.has_older,
            has_newer: read.has_newer,
            window: page.around.is_some(),
        }),
        Err(reason) => FeedFrame::Failed(Failed { req: page.req, thread: None, reason }),
    };
    answer_packed(inner, slow, &frame).await
}

/// The highest piece number a store can hold: numbers are kept as `i64`.
/// Asked from above it, a page reads nothing there rather than pass the
/// store a number it would read as negative.
const HIGHEST_SEQ: u64 = i64::MAX as u64;

/// A page as read: a run with no gap, numbered above `after`.
struct Paged {
    after: u64,
    pieces: Vec<Piece>,
    has_older: bool,
    has_newer: bool,
}

/// The pieces below `before` nearest to it that fit `limit` and the bound in
/// bytes, one at least. The page then starts later than was asked, which
/// its `after` says. One more than `limit` is read, to know whether older
/// pieces are left.
async fn read_older(inner: &Inner, thread: &ThreadId, before: u64, limit: usize) -> Result<Paged, String> {
    let read = inner.needs.pieces.before(thread.clone(), before, limit + 1).await?;
    let mut pieces: Vec<Piece> = Vec::new();
    let mut size = 0;
    let mut cut = false;
    for stored in read.iter().rev() {
        let piece = Piece::of(stored);
        size += json_len(&piece);
        if pieces.len() == limit || (!pieces.is_empty() && size > inner.config.page_bytes) {
            cut = true;
            break;
        }
        pieces.push(piece);
    }
    pieces.reverse();
    let after = pieces.first().map_or(before.saturating_sub(1), |first| first.seq.saturating_sub(1));
    // `u64::MAX` asks for the last page: with nothing in the thread, it starts at its start.
    let after = if pieces.is_empty() && before == u64::MAX { 0 } else { after };
    Ok(Paged { after, pieces, has_older: cut, has_newer: false })
}

/// The pieces above `after` nearest to it that fit `limit` and the bound in
/// bytes, one at least. A page never starts later than was asked: it may
/// end sooner, which `has_newer` says.
async fn read_newer(inner: &Inner, thread: &ThreadId, after: u64, limit: usize) -> Result<Paged, String> {
    if after >= HIGHEST_SEQ {
        // No piece is numbered above it.
        return Ok(Paged { after, pieces: Vec::new(), has_older: true, has_newer: false });
    }
    let read = inner.needs.pieces.after(thread.clone(), after, limit + 1).await?;
    let mut pieces: Vec<Piece> = Vec::new();
    let mut size = 0;
    let mut cut = false;
    for stored in &read {
        let piece = Piece::of(stored);
        size += json_len(&piece);
        if pieces.len() == limit || (!pieces.is_empty() && size > inner.config.page_bytes) {
            cut = true;
            break;
        }
        pieces.push(piece);
    }
    // A run starts where it was asked from, so whether pieces come before it
    // is whether the thread's pieces start before `after`.
    Ok(Paged { after, pieces, has_older: after > 0, has_newer: cut })
}

/// A window of the thread with piece `seq` (or the nearest below it) in its
/// middle: grown one piece at a time on each side in turn, newer first,
/// until `limit` pieces or the bound in bytes. A side that ends, or whose
/// next piece does not fit, lets the other side grow on alone, so a window
/// near either end of the thread is as full as one in its middle. Both
/// sides are read at once: one round trip to the store.
async fn read_window(inner: &Inner, thread: &ThreadId, seq: u64, limit: usize) -> Result<Paged, String> {
    // Past the highest number a store holds: the window around the last piece there can be.
    let seq = seq.min(HIGHEST_SEQ);
    let (older, newer) = tokio::join!(
        inner.needs.pieces.before(thread.clone(), seq.saturating_add(1), limit + 1),
        inner.needs.pieces.after(thread.clone(), seq, limit + 1),
    );
    // `older` holds `seq` itself, nearest first once reversed.
    let older: Vec<Piece> = older?.iter().rev().map(Piece::of).collect();
    let newer: Vec<Piece> = newer?.iter().map(Piece::of).collect();
    let (mut took_older, mut took_newer) = (0usize, 0usize);
    let (mut older_open, mut newer_open) = (true, true);
    let mut size = 0usize;
    let mut fits = |piece: &Piece, taken: usize| {
        let more = json_len(piece);
        if taken > 0 && size + more > inner.config.page_bytes {
            return false;
        }
        size += more;
        true
    };
    // The piece jumped to (or the nearest below it) comes first, whatever its size.
    if let Some(first) = older.first() {
        fits(first, 0);
        took_older = 1;
    } else if let Some(first) = newer.first() {
        fits(first, 0);
        took_newer = 1;
    }
    let mut newer_turn = true;
    while took_older + took_newer < limit && (older_open || newer_open) {
        let side_newer = if older_open && newer_open { newer_turn } else { newer_open };
        newer_turn = !newer_turn;
        let taken = took_older + took_newer;
        if side_newer {
            match newer.get(took_newer) {
                Some(piece) if fits(piece, taken) => took_newer += 1,
                _ => newer_open = false,
            }
        } else {
            match older.get(took_older) {
                Some(piece) if fits(piece, taken) => took_older += 1,
                _ => older_open = false,
            }
        }
    }
    let has_older = took_older < older.len();
    let has_newer = took_newer < newer.len();
    let mut pieces: Vec<Piece> = older.into_iter().take(took_older).collect();
    pieces.reverse();
    pieces.extend(newer.into_iter().take(took_newer));
    let after = pieces.first().map_or(seq, |first| first.seq.saturating_sub(1));
    Ok(Paged { after, pieces, has_older, has_newer })
}

async fn read_detail(inner: &Inner, detail: DetailRequest, slow: Option<Packing>) -> Bytes {
    let frame = match inner.needs.pieces.detail(detail.thread.clone(), detail.seq).await {
        Ok(found) => {
            FeedFrame::Detail(DetailReply { req: detail.req, thread: detail.thread, seq: detail.seq, detail: found })
        }
        Err(reason) => FeedFrame::Failed(Failed { req: detail.req, thread: None, reason }),
    };
    answer_packed(inner, slow, &frame).await
}

#[cfg(test)]
async fn read_rows(inner: &Inner, line: u64, member: &MemberId, get: GetRequest) -> Bytes {
    read_rows_on(inner, line, member, get, Binary::default(), None).await
}

/// What a line takes as bytes after a frame ([`pill_proto::client::FLAG_BINARY`]):
/// `bytes`, a read's answer in [`BINARY_READS`] (it said
/// [`pill_proto::client::BINARY_BYTES_FEATURE`]); `files`, a file's piece
/// for [`Wanted::File`] too (it said that and
/// [`pill_proto::client::BINARY_FILES_FEATURE`]: a client from before it
/// refuses a binary `files` frame).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Binary {
    bytes: bool,
    files: bool,
}

#[cfg(test)]
impl Binary {
    /// Both, as a line of today's app says.
    const ALL: Binary = Binary { bytes: true, files: true };
}

/// Read rows for a line that may take a file's bytes as they are
/// (`binary`: it said [`pill_proto::client::BINARY_BYTES_FEATURE`]): a read
/// in [`BINARY_READS`] whose answer offers its bytes ([`crate::raw::offer`])
/// is sent with them after its frame ([`encode_binary`]), never as base64.
/// `slow`: how the line's frames are written, on a slow link; what goes
/// plain (bytes already packed) goes plain there too.
async fn read_rows_on(inner: &Inner, line: u64, member: &MemberId, get: GetRequest, binary: Binary, slow: Option<Packing>) -> Bytes {
    let frame = match get.what {
        Wanted::ClosedItems { project, since } => {
            // From a revision of a record that is gone: every one of them.
            let since = if rev_is_gone(inner, since).await { Revision::ZERO } else { since };
            match inner.needs.rows.closed_items(project, since).await {
                Ok(whole) => {
                    let rows: Vec<AnyRow> = whole.rows;
                    FeedFrame::Got(Got { req: get.req, rev: whole.rev, rows })
                }
                Err(reason) => FeedFrame::Failed(Failed { req: get.req, thread: None, reason }),
            }
        }
        Wanted::Unknown => FeedFrame::Failed(Failed { req: get.req, thread: None, reason: "this hub does not know what was asked for".into() }),
        Wanted::Settings => {
            let mut list = pill_proto::settings_json();
            FeedFrame::Settings(SettingsGot { req: get.req, settings: list["settings"].take(), not_commands: list["not_commands"].take() })
        }
        wanted @ (Wanted::Folder { .. } | Wanted::File { .. }) => match files_read(inner, member, wanted, binary.files).await {
            // A piece whose bytes the read offered ([`crate::raw::offer`]: a
            // line that takes them as they are, `binary`): sent after its
            // frame as they are, its `base64` left out, never deflated.
            (Ok(Read::Piece(piece)), Some(raw)) => return encode_binary(&FeedFrame::Files(FilesGot { req: get.req, page: None, piece: Some(piece) }), &raw),
            (Ok(Read::Page(page)), _) => FeedFrame::Files(FilesGot { req: get.req, page: Some(page), piece: None }),
            // A piece in base64 is a file's bytes, already packed or not
            // text: written plain, never deflated on the feed's async task
            // (as `PLAIN_READS`). A text piece is packed as usual.
            (Ok(Read::Piece(piece)), None) if piece.base64.is_some() => return encode(&FeedFrame::Files(FilesGot { req: get.req, page: None, piece: Some(piece) }), PLAIN),
            (Ok(Read::Piece(piece)), None) => FeedFrame::Files(FilesGot { req: get.req, page: None, piece: Some(piece) }),
            (Err(reason), _) => FeedFrame::Failed(Failed { req: get.req, thread: None, reason }),
        },
        // From the copy, as the JSON it holds (`from_copy` answers these on
        // the line itself, in order with its batches).
        wanted @ (Wanted::Threads { .. } | Wanted::ThreadJobs { .. } | Wanted::Items { .. } | Wanted::ThreadsPage { .. } | Wanted::NoticesPage { .. } | Wanted::ItemsPage { .. }) => {
            let read = page_cursor(&wanted).and_then(|after| {
                let mirror = locked(&inner.mirror);
                copy_json(&mirror, member, get.req, &wanted, after.as_ref())
            });
            match read {
                // Packed off the copy's lock, and off the async threads when large.
                Ok(json) => return pack_frame(json.into_bytes(), slow.unwrap_or(inner.config.packing)).await.unwrap_or_else(|| encode(&FeedFrame::Failed(Failed { req: get.req, thread: None, reason: "the answer could not be packed".into() }), inner.config.packing)),
                Err(reason) => FeedFrame::Failed(Failed { req: get.req, thread: None, reason }),
            }
        }
        Wanted::Page { page, version } => match inner.needs.rows.page(page, version).await {
            Ok(Some(read)) => FeedFrame::PageRead(PageRead { req: get.req, rev: read.rev, page: read.page, version: read.version, content: read.content, notes: read.notes, open_notes: read.open_notes }),
            Ok(None) => FeedFrame::Failed(Failed { req: get.req, thread: None, reason: "there is no such page, or no such version of it".into() }),
            Err(reason) => FeedFrame::Failed(Failed { req: get.req, thread: None, reason }),
        },
        wanted @ (Wanted::Found { .. }
        | Wanted::Changes { .. }
        | Wanted::SinceSeen { .. }
        | Wanted::ChannelSent { .. }
        | Wanted::BoardChannels { .. }
        | Wanted::BoardRead { .. }
        | Wanted::Providers
        | Wanted::Read { .. }
        | Wanted::UsageDashboard { .. }
        | Wanted::UsageSettings { .. }
        | Wanted::DictationTranscribe { .. }
        | Wanted::DictationStatus
        | Wanted::DictationWarm { .. }
        | Wanted::DictationBegin { .. }
        | Wanted::DictationChunk { .. }
        | Wanted::DictationEnd { .. }
        | Wanted::DictationAbort { .. }
        | Wanted::TtsStatus
        | Wanted::TtsSpeak { .. }
        | Wanted::TtsCancel { .. }
        | Wanted::HarnessSignIn { .. }
        | Wanted::HarnessUpdates { .. }
        | Wanted::SidebarPageAuth { .. }
        | Wanted::IntegrationSessionFrames { .. }
        | Wanted::TerminalOpen { .. }
        | Wanted::TerminalList { .. }
        | Wanted::TerminalSubscribe { .. }
        | Wanted::TerminalUnsubscribe { .. }
        | Wanted::TerminalInput { .. }
        | Wanted::TerminalResize { .. }
        | Wanted::CuaInput { .. }
        | Wanted::TerminalClose { .. }
        | Wanted::TerminalStatus { .. }
        | Wanted::TerminalClipboardRead { .. }) => {
            // A session's frames are base64 pictures already packed: written
            // plain, never deflated on the feed's async task (as a picture).
            let plain = matches!(&wanted, Wanted::Read { name, .. } if PLAIN_READS.contains(&name.as_str())) || matches!(&wanted, Wanted::IntegrationSessionFrames { .. });
            if binary.bytes && matches!(&wanted, Wanted::Read { name, .. } if BINARY_READS.contains(&name.as_str())) {
                let (answered, raw) = crate::raw::scope(inner.needs.rows.ask_on(line, member.clone(), get.req, wanted)).await;
                return match (answered, raw) {
                    (Ok(frame), Some(raw)) => encode_binary(&frame, &raw),
                    (Ok(frame), None) => encode(&frame, PLAIN),
                    (Err(reason), _) => encode(&FeedFrame::Failed(Failed { req: get.req, thread: None, reason }), inner.config.packing),
                };
            }
            match inner.needs.rows.ask_on(line, member.clone(), get.req, wanted).await {
                Ok(frame) if plain => return encode(&frame, PLAIN),
                Ok(frame) => frame,
                Err(reason) => FeedFrame::Failed(Failed { req: get.req, thread: None, reason }),
            }
        }
        Wanted::Picture { at } => match inner.needs.rows.picture(at.clone()).await {
            Ok(Some(picture)) => return picture_frame(get.req, at, picture),
            Ok(None) => FeedFrame::Failed(Failed { req: get.req, thread: None, reason: "no picture is kept there".into() }),
            Err(reason) => FeedFrame::Failed(Failed { req: get.req, thread: None, reason }),
        },
    };
    answer_packed(inner, slow, &frame).await
}

/// A folder's page or a file's piece ([`Wanted::Folder`], [`Wanted::File`]),
/// and the piece's bytes as they are when the read offered them: only a
/// file's read on a line that takes a file's piece as its bytes (`binary`:
/// [`Binary::files`]) runs where
/// they are taken ([`crate::raw::scope`]); a piece whose bytes were offered
/// leaves its `base64` out. A failed piece offers none.
async fn files_read(inner: &Inner, member: &MemberId, wanted: Wanted, binary: bool) -> (Result<Read, String>, Option<Vec<u8>>) {
    if !(binary && matches!(wanted, Wanted::File { .. })) {
        return (inner.needs.rows.files(member.clone(), wanted).await, None);
    }
    match crate::raw::scope(inner.needs.rows.files(member.clone(), wanted)).await {
        (Ok(Read::Piece(mut piece)), Some(raw)) if piece.error.is_none() => {
            piece.base64 = None;
            (Ok(Read::Piece(piece)), Some(raw))
        }
        (read, _) => (read, None),
    }
}

/// The cursor of a page asked for, read in the page's order before the copy
/// is locked; none for a first page, or for rows asked for by id.
fn page_cursor(what: &Wanted) -> Result<Option<PageKey>, String> {
    let (after, order) = match what {
        Wanted::ThreadsPage { after, bucket, .. } => (after, if *bucket == pill_proto::client::ThreadPageBucket::Listed { PageOrder::Listed } else { PageOrder::Recent }),
        Wanted::NoticesPage { after, .. } => (after, PageOrder::Recent),
        Wanted::ItemsPage { after, .. } => (after, PageOrder::Item),
        _ => return Ok(None),
    };
    after.as_deref().map(|cursor| PageKey::read(cursor, order)).transpose()
}

/// Rows read from the copy (threads or items by id, a page of threads,
/// notices or items), as the JSON of the answer to `req`, or why not. With
/// the copy locked: rows are joined as the copy holds them, never made.
fn copy_json(mirror: &Mirror, member: &MemberId, req: u64, what: &Wanted, after: Option<&PageKey>) -> Result<String, String> {
    let most = pill_proto::client::PAGE_ROWS_MOST as usize;
    let page = match what {
        Wanted::Items { items } if items.len() > most => return Err(format!("{} items asked for at once: {most} at most", items.len())),
        Wanted::Threads { threads } => {
            return Ok(format!(r#"{{"t":"got","req":{req},"rev":{},"rows":[{}]}}"#, mirror.rev.0, mirror.thread_rows(threads).join(",")));
        }
        Wanted::ThreadJobs { thread } => {
            return Ok(format!(r#"{{"t":"got","req":{req},"rev":{},"rows":[{}]}}"#, mirror.rev.0, mirror.thread_job_rows(thread, most).join(",")));
        }
        Wanted::Items { items } => {
            return Ok(format!(r#"{{"t":"got","req":{req},"rev":{},"rows":[{}]}}"#, mirror.rev.0, mirror.item_rows(items).join(",")));
        }
        Wanted::ThreadsPage { project, home_only, bucket, limit, query, hidden_hub, contact, channel, routine, origin_thread, outcome, search_kind, .. } => {
            ThreadsPageFilters::read(query.as_deref(), *hidden_hub, contact.as_ref(), channel.as_deref(), routine.as_ref(), origin_thread.as_ref())
                .and_then(|filters| match search_kind {
                    Some(kind) => kind
                        .known()
                        .map(|kind| filters.scoped(outcome.as_ref(), Some(kind)))
                        .ok_or_else(|| "this hub does not know that kind of search".to_owned()),
                    None => Ok(filters.scoped(outcome.as_ref(), None)),
                })
                .and_then(|filters| mirror.threads_page(member, project.as_ref(), *home_only, *bucket, after, *limit, &filters))
                .map(|page| ("threads_page", page))
        }
        Wanted::NoticesPage { project, home_only, limit, .. } => mirror.notices_page(project.as_ref(), *home_only, after, *limit).map(|page| ("notices_page", page)),
        Wanted::ItemsPage { project, home_only, outcome, no_outcome, limit, .. } => {
            mirror.items_page(project.as_ref(), *home_only, outcome.as_ref(), *no_outcome, after, *limit).map(|page| ("items_page", page))
        }
        _ => Err("that is not read from the copy".into()),
    };
    page.map(|(t, page)| page_json(t, req, mirror.rev, page))
}

/// The most bytes of an answer read from the copy that are deflated while
/// the copy is locked ([`from_copy`]); a larger one goes plain.
const DEFLATE_LOCKED_MOST: usize = 64 * 1024;

/// On a slow link an answer read from the copy is always deflated, and
/// harder: past this many bytes, off the copy's lock ([`from_copy`]).
const DEFLATE_HARD_LOCKED_MOST: usize = 8 * 1024;

/// How many answers read from the copy one slow line has packed off its
/// lock at once: past it one goes as on any other line, so a client that
/// asks for many holds no more than its queue's bound and these.
///
/// They are packed side by side, so a small one may be queued before a
/// larger one asked for first. That is safe: each names the `req` it
/// answers, which is how a client knows it; each says the revision it was
/// read at, and a client takes no row older than its copy's; and nothing
/// that builds on them passes any of them, as batches and catch-ups wait
/// until the last is queued ([`Conn::hold_rows`], [`Conn::rows_let_go`]).
const PACKED_APART_MOST: u32 = 8;

/// The most threads by id answered on the line itself ([`from_copy`]): a
/// thread opened, a deep link. A larger batch (a client filling its rows
/// in) is read in its turn off the line, as any read.
const THREADS_IN_ORDER_MOST: usize = 8;

/// Answers a read of rows the copy holds on the line itself: read, packed
/// and queued with the copy locked, so it goes in order with the batches
/// (which are queued under the same lock). A page read at P is never
/// overtaken by the batch after P, which may say one of its rows went.
/// Pages, items by id and a thread's jobs go this way, and threads by id a few at a time
/// for a client with a working set; false for any other read, which waits
/// its turn off the line. The cursor is read before the lock; an answer
/// over [`DEFLATE_LOCKED_MOST`] goes plain, never deflated under the lock;
/// and a client whose queue is full is told so rather than queued past
/// its bound. On a slow link a large answer is worth deflating: it is packed
/// off the lock, and the batches after it wait for it ([`Conn::hold_rows`]).
fn from_copy(inner: &Inner, conn: &Arc<Conn>, get: &GetRequest, tasks: &mut JoinSet<()>) -> bool {
    let failed = |reason: String| encode(&FeedFrame::Failed(Failed { req: get.req, thread: None, reason }), inner.config.packing);
    // A client with a working set asks for threads by id 200 at a time at
    // most; one without is answered as it always was, whatever it asks.
    let most = pill_proto::client::PAGE_ROWS_MOST as usize;
    if let Wanted::Threads { threads } = &get.what {
        if threads.len() > most && conn.has_feature(WORKING_SET_FEATURE) {
            conn.push_kept(failed(format!("{} threads asked for at once: {most} at most", threads.len())));
            return true;
        }
    }
    let in_order = match &get.what {
        Wanted::ThreadsPage { .. } | Wanted::NoticesPage { .. } | Wanted::ItemsPage { .. } | Wanted::Items { .. } | Wanted::ThreadJobs { .. } => true,
        Wanted::Threads { threads } => conn.has_feature(WORKING_SET_FEATURE) && threads.len() <= THREADS_IN_ORDER_MOST,
        _ => false,
    };
    if !in_order {
        return false;
    }
    let after = match page_cursor(&get.what) {
        Ok(after) => after,
        Err(reason) => {
            conn.push_kept(failed(reason));
            return true;
        }
    };
    let slow = conn.slow_packing();
    let full = failed("this connection's queue is full: read what waits, then ask again".into());
    // The batches gathered are from before it, and go first: packed before
    // the copy is locked, but for any that came just then.
    let turn = conn.flush_first();
    let mirror = locked(&inner.mirror);
    let read = copy_json(&mirror, &conn.member, get.req, &get.what, after.as_ref());
    conn.flush_rest(&turn, DEFLATE_HARD_LOCKED_MOST, DEFLATE_LOCKED_MOST);
    let bytes = match (read, slow) {
        (Ok(json), Some(packing)) if json.len() <= DEFLATE_HARD_LOCKED_MOST => pack(json.as_bytes(), packing),
        (Ok(json), slow) => {
            if let Some((packing, held)) = slow.and_then(|packing| Some((packing, conn.hold_rows(PACKED_APART_MOST)?))) {
                drop(mirror);
                // `held` keeps the batches back from here on.
                drop(turn);
                let unpacked = failed("the answer could not be packed".into());
                let conn = conn.clone();
                tasks.spawn(async move {
                    match pack_frame(json.into_bytes(), packing).await {
                        Some(bytes) => {
                            if !conn.try_push_kept(bytes) {
                                conn.push_kept(full);
                            }
                        }
                        None => {
                            conn.push_kept(unpacked);
                        }
                    }
                    drop(held);
                });
                return true;
            }
            pack(json.as_bytes(), if json.len() > DEFLATE_LOCKED_MOST { PLAIN } else { inner.config.packing })
        }
        (Err(reason), _) => failed(reason),
    };
    if !conn.try_push_kept(bytes) {
        conn.push_kept(full);
    }
    drop(mirror);
    true
}

/// A page frame (`threads_page`, `notices_page`, `items_page`) in JSON,
/// from rows already in JSON.
fn page_json(t: &str, req: u64, rev: Revision, page: PageOut) -> String {
    let cursor = page.next_cursor.map(|cursor| format!(r#","next_cursor":{}"#, serde_json::Value::String(cursor))).unwrap_or_default();
    format!(r#"{{"t":"{t}","req":{req},"rev":{},"rows":[{}],"total":{},"has_more":{}{cursor}}}"#, rev.0, page.rows.join(","), page.total, page.has_more)
}

/// Reads whose answer is a file's bytes in base64 (a wiki's picture, up to
/// 8 MiB: about 11 MB of base64; a kept file whole, up to the hub's
/// `UPLOAD_MOST` of 25 MiB, about 33 MB of base64, or a piece of one, up to
/// 4 MiB; a kept picture): written plain, as [`picture_frame`] writes a
/// picture, never deflated on the feed's async task for the quarter base64
/// adds. Clients keep a wiki asset and a picture on the device once read.
const PLAIN_READS: &[&str] = &["wiki.asset_read", "attachment.file", "attachment.picture"];

/// Reads whose answer's bytes go as they are to a line that takes them
/// ([`pill_proto::client::BINARY_BYTES_FEATURE`]): a kept file's piece, read
/// by the app a piece at a time (`readKeptPieces`), its answer then without
/// `bytes_b64`, the bytes after its frame. The app's only reader of it.
const BINARY_READS: &[&str] = &["attachment.file"];

/// How a frame of already packed bytes is written: never deflated.
const PLAIN: Packing = Packing { deflate_over: usize::MAX, level: 1 };

/// A picture read, written plain: the usual `picture_read`, its deflate flag
/// unset. Its bytes are PNG, JPEG, GIF or WebP, already packed; deflating
/// their base64 saves about a quarter of the transfer (base64's own
/// overhead) but costs CPU on the feed's async task for every read of up to
/// ~1.4 MB. Clients keep each picture on the device once read
/// (`client/app/src/pictures.ts`), so a picture crosses the line about once
/// per device and the larger transfer is the cheaper side.
fn picture_frame(req: u64, at: String, picture: crate::needs::PictureData) -> Bytes {
    let frame = FeedFrame::PictureRead(PictureRead { req, at, media_type: picture.media_type, data: picture.data });
    encode(&frame, PLAIN)
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

/// A connection's two lanes of commands, each answered one at a time in
/// the order it came ([`answer_commands`]): `held` for the commands whose
/// answer may be held a while ([`held_aside`]), `ordered` for every other.
/// One held never stands in front of the commands sent after it.
struct Lanes {
    ordered: mpsc::Sender<Waiting>,
    held: mpsc::Sender<Waiting>,
    /// The steps answered in a task of their own ([`in_its_own_task`]) going
    /// at once ([`SETUP_AT_ONCE`]).
    setup: Arc<Semaphore>,
    /// Those going or waiting their turn ([`SETUP_QUEUED_MOST`]).
    setup_queued: Arc<Semaphore>,
}

/// A command waiting its turn. One of the vault's that never gets it (its
/// line ended first) has its arguments written over as it goes.
struct Waiting(CommandFrame);

impl Waiting {
    fn take(&mut self) -> CommandFrame {
        let CommandFrame { id, name, args, expect, raw } = &mut self.0;
        CommandFrame { id: std::mem::take(id), name: std::mem::take(name), args: args.take(), expect: std::mem::take(expect), raw: raw.take() }
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if guarded_command(&self.0.name) {
            wipe_json(&mut self.0.args);
            if let Some(raw) = &mut self.0.raw {
                wipe_bytes(&mut raw.0);
            }
        }
    }
}

/// How many of a connection's integration setup steps are answered at once
/// (Wave B-API Review 1 P2-3): each in a task of its own, so an install
/// never holds up a secret saved, a profile tested or a pairing step.
pub const SETUP_AT_ONCE: usize = 8;

/// How many of a connection's integration setup steps may go or wait at
/// once: more are refused at once.
pub const SETUP_QUEUED_MOST: usize = 64;

/// A command whose answer may be held a while for something to happen
/// elsewhere, and that changes nothing in the record, so where it falls
/// among the others is nothing to them: `channel.pair_finish`, held up to
/// about 20 s for a pairing claim while its client asks again and again
/// for ten minutes. On the ordered lane it held up every command of the
/// device sent behind it (Save, Enable, Remove) for as long.
///
/// It no longer waits for the commands sent before it: it sees what they
/// did only once they are answered. A client asks `channel.pair_finish`
/// only after its `channel.pair_start` has answered; sent right behind it,
/// the finish may find no wait yet and answer not paired at once.
///
/// `integration.extension_pair` is held aside too: a step of an
/// extension's setup waits on the hosting machine's helper (up to a
/// minute or two) and changes nothing in the record. So are Wave B's
/// owner's setup commands ([`UNRECORDED_SETUP`]): an install may take
/// minutes, and none is written. The setup commands are each answered in a
/// task of their own; an extension's pairing steps
/// ([`UNRECORDED_PAIRING`]) and `channel.pair_finish` on the held lane, one
/// after another in the order the screen sent them (a cancel never
/// overtakes the start before it), never behind an install.
fn held_aside(name: &str) -> bool {
    name == "channel.pair_finish" || UNRECORDED_INTEGRATION.contains(&name)
}

/// Whether a command waits on the held lane, apart from the device's
/// ordered one: every held-aside command ([`held_aside`]);
/// `mcp_server.test`, which waits on the server's host machine (up to
/// [`pill_proto::MCP_TEST_WAIT_MS`]) before the record keeps what it found;
/// and `consult.pause`, which waits (up to 10 s) for the consult's machine
/// to stop its turn, so a slow or silent machine never holds up the
/// device's messages, Stop or read marks sent behind it. These two are
/// still applied as commands (`apply`, the hub's way in), never sent as the
/// hub's own (`send_unrecorded`), as the held-aside ones are.
fn held_lane(name: &str) -> bool {
    held_aside(name) || name == MCP_SERVER_TEST || name == CONSULT_PAUSE
}

/// Whether a command waits on neither lane, but is answered in a task of its
/// own: an owner's setup step ([`UNRECORDED_SETUP`]), and a sign-in's finish.
/// That one may be minutes with its provider, while the member calls it off,
/// starts it again and finishes the new one: on either lane those would wait
/// for the one they are to replace. A client sends it only once the sign-in's
/// start has answered.
fn in_its_own_task(name: &str) -> bool {
    UNRECORDED_SETUP.contains(&name) || name == FINISH_SIGN_IN
}

/// `mcp_server.test` ([`held_lane`]).
const MCP_SERVER_TEST: &str = "mcp_server.test";
/// `consult.pause` ([`held_lane`]).
const CONSULT_PAUSE: &str = "consult.pause";

/// A step of an extension's setup: the hub's own command, never a record
/// command ([`crate::needs::Commands::send_unrecorded`]).
const UNRECORDED_PAIRING: &str = pill_proto::integrations_exec::EXTENSION_PAIR_COMMAND;

/// The owner's setup of an integration (Wave B): an install, a profile's
/// secrets kept or forgotten, its check, a manifest's own setup command.
/// The hub's own commands, never record commands; one carries a secret's
/// value, so none is kept for a replay ([`kept_for_replay`]). The same
/// list the hub takes them by.
const UNRECORDED_SETUP: &[&str] = &pill_proto::integrations_exec::UNRECORDED_SETUP_COMMANDS;

/// Every integration command that is the hub's own: the extension's
/// pairing, the owner's setup and the owner's own plugins
/// (`integration.plugin_*`, on the held lane in the order sent).
const UNRECORDED_INTEGRATION: &[&str] = &pill_proto::integrations_exec::UNRECORDED_INTEGRATION_COMMANDS;

/// Whether a held-aside command's answer is kept for the same id's replay:
/// never a one-time pairing link (`Output::SignInLink` of
/// `integration.extension_pair`, Ruling 44), and never an owner's setup
/// command's ([`UNRECORDED_SETUP`]), nor a desktop taken over, which is the
/// line's that asked; asked again, it is asked of the hub.
fn kept_for_replay(name: &str, output: &pill_proto::Output) -> bool {
    !(UNRECORDED_SETUP.contains(&name) || name == pill_proto::CUA_TAKEOVER_COMMAND || (name == UNRECORDED_PAIRING && matches!(output, pill_proto::Output::SignInLink { .. })))
}

/// Puts `command` on `lane`, once it has room: false where the line is to end
/// instead. A line cut or closed meanwhile, or whose hub is `stopping`, waits
/// no longer, however long the command under way takes, so its client is told
/// why at once. The command not put on it is let go of here, what it holds of
/// Vault's wiped ([`Waiting`]).
async fn queue_command(conn: &Conn, mut stopping: watch::Receiver<bool>, lane: &mpsc::Sender<Waiting>, command: CommandFrame) -> bool {
    let sending = lane.send(Waiting(command));
    // A stop made already counts too: the line's own loop has yet to hear it.
    let stopped = async {
        let _ = stopping.wait_for(|stopped| *stopped).await;
    };
    tokio::pin!(sending, stopped);
    let mut nudged = false;
    let queued = loop {
        tokio::select! {
            biased;
            sent = &mut sending => break sent.is_ok(),
            _ = conn.nudged() => {
                if conn.is_cut() || conn.is_closed() {
                    break false;
                }
                nudged = true;
            }
            () = &mut stopped => break false,
        }
    };
    // Nudged for something else (to catch its client up): the line's own loop
    // is still to see to that.
    if nudged {
        conn.nudge();
    }
    queued
}

/// Applies a lane's commands one at a time, in the order they came, and
/// answers each.
async fn answer_commands(inner: Arc<Inner>, conn: Arc<Conn>, mut waiting: mpsc::Receiver<Waiting>) {
    while let Some(mut next) = waiting.recv().await {
        // A device whose access was taken away has nothing more applied.
        if conn.is_cut() || conn.is_closed() {
            return;
        }
        let bytes = answer(&inner, conn.id, &conn.member, conn.device.as_deref(), next.take()).await;
        if !conn.push_wait(bytes).await {
            return;
        }
    }
}

/// A command of the vault's read from its frame, whose arguments are written
/// over whether they read or not. Read from a borrowed tree, so each secret
/// in them is copied once, into the command, which wipes it as it goes.
fn read_guarded(frame: &mut CommandFrame) -> Result<Command, serde_json::Error> {
    use serde::Deserialize;
    let mut tagged = serde_json::Map::new();
    tagged.insert("name".into(), serde_json::Value::String(frame.name.clone()));
    tagged.insert("args".into(), frame.args.take());
    let mut tagged = serde_json::Value::Object(tagged);
    let read = Command::deserialize(&tagged);
    wipe_json(&mut tagged);
    read
}

/// What a command is told apart by from another sent under its id. One of
/// the vault's (`guarded`, as it was read) is told by how the command is
/// written, which leaves out every password, recovery key, token and value:
/// this fast hash is kept, and would give them away far sooner than the
/// password's own. So the same id with another password is the same command.
/// Bytes sent with one, which none takes, are told by their being there.
fn fingerprint(frame: &CommandFrame, guarded: Option<&Result<Command, serde_json::Error>>, raw: Option<&Vec<u8>>) -> u64 {
    let mut hasher = DefaultHasher::new();
    frame.name.hash(&mut hasher);
    match guarded {
        Some(Ok(command)) => serde_json::to_string(command).unwrap_or_default().hash(&mut hasher),
        Some(Err(_)) => {}
        None => frame.args.to_string().hash(&mut hasher),
    }
    serde_json::to_string(&frame.expect).unwrap_or_default().hash(&mut hasher);
    match raw {
        Some(_) if guarded.is_some() => true.hash(&mut hasher),
        Some(raw) => raw.hash(&mut hasher),
        None => {}
    }
    hasher.finish()
}

/// A refusal of the command `id`.
fn refusal(id: &str, rejected: Rejected) -> FeedFrame {
    FeedFrame::Refused(Refused { id: id.to_owned(), reason: rejected.to_string(), rejected })
}

/// What a command sent under an id answered already is told: its first
/// answer, whatever has changed since, or that the id is another command's.
fn repeated(inner: &Inner, answers: &mut Answers, key: &AnswerKey, hash: u64) -> Option<Bytes> {
    let first = answers.first(key, Instant::now())?;
    Counts::add(&inner.counts.repeats, 1);
    if first.hash != hash {
        return Some(inner.frame(&refusal(&key.1, Rejected::IdReused { id: key.1.clone() })));
    }
    Some(first.bytes.clone().unwrap_or_else(|| inner.frame(&refusal(&key.1, Rejected::conflict(ANSWER_GONE)))))
}

/// The command that takes a sign-in's one-time code to its provider.
const FINISH_SIGN_IN: &str = "account.finish_sign_in";

/// How many sign-ins of one member may be finished at once, on every line of
/// theirs together: each goes on without its line, so lines dropped and dialled
/// again would pile them up without end. One more is refused at once, its code
/// not used.
pub const FINISHES_AT_ONCE: usize = 8;

/// Whether a command is carried out once however its line fares
/// ([`answer_once`]): one whose answer is told once, and a sign-in's finish,
/// whose code is spent by the time a page loaded again asks for its answer.
fn runs_apart(name: &str) -> bool {
    told_once_command(name) || name == FINISH_SIGN_IN
}

/// What is told of a command whose run ended with no answer.
fn not_finished(name: &str) -> String {
    let what = if name == FINISH_SIGN_IN { "sign-in" } else { "Vault" };
    format!("the hub could not finish this, and it may have been done: see how the {what} stands now")
}

/// Answers a command that is carried out once ([`runs_apart`]). It runs in a
/// task of its own, which keeps its answer: a line that ends meanwhile never
/// loses it (the password is set by then, and nothing else says its recovery
/// key). A repeat of its id sent while it runs, on whichever line, waits for
/// that same answer: it is never applied twice. An answer told once is kept
/// for a short while, any other as every command's is.
#[allow(clippy::too_many_arguments)]
async fn answer_once(inner: &Arc<Inner>, line: u64, key: AnswerKey, hash: u64, device: Option<&str>, frame: CommandFrame, guarded: Option<Result<Command, serde_json::Error>>, raw: Option<Vec<u8>>) -> Bytes {
    let (tell, mut finished) = {
        let mut answers = locked(&inner.answers);
        if let Some(bytes) = repeated(inner, &mut answers, &key, hash) {
            return bytes;
        }
        match answers.running.get(&key) {
            Some(running) => {
                Counts::add(&inner.counts.repeats, 1);
                if running.hash != hash {
                    return inner.frame(&refusal(&key.1, Rejected::IdReused { id: key.1.clone() }));
                }
                (None, running.finished.clone())
            }
            None => {
                let finishes = frame.name == FINISH_SIGN_IN;
                if finishes && answers.running.iter().filter(|((member, _), running)| *member == key.0 && running.finishes).count() >= FINISHES_AT_ONCE {
                    // Not kept: sent again under its id once one is done, it is carried out.
                    let error = format!("{FINISHES_AT_ONCE} sign-ins are being finished already: try again when one is done");
                    return inner.frame(&refusal(&key.1, Rejected::Failed { error }));
                }
                let (tell, finished) = watch::channel(None);
                answers.running.insert(key.clone(), Running { hash, finishes, finished: finished.clone() });
                (Some(tell), finished)
            }
        }
    };
    // Outside the lock, which the note takes as it goes (at once, on a
    // runtime that is stopping).
    let name = frame.name.clone();
    if let Some(tell) = tell {
        let note = RunningNote { inner: inner.clone(), key: key.clone() };
        let device = device.map(str::to_owned);
        tokio::spawn(async move {
            let (inner, key) = (&note.inner, &note.key);
            let (answer, _) = carried_out(inner, line, &key.0, device.as_deref(), &frame, guarded, raw).await;
            let told_once = told_once_command(&frame.name);
            let bytes = if told_once { encode_wiped(&answer) } else { inner.frame(&answer) };
            drop(answer);
            {
                let mut answers = locked(&inner.answers);
                let until = told_once.then(|| Instant::now() + inner.config.told_once_kept);
                answers.keep(key.clone(), Answered { hash, bytes: Some(bytes.clone()), until }, inner.config.answers_kept);
            }
            // Its answer is kept first, so a repeat always finds one or the
            // other.
            drop(note);
            tell.send_replace(Some(bytes));
        });
    }
    let told = finished.wait_for(Option::is_some).await.ok().and_then(|bytes| bytes.clone());
    told.unwrap_or_else(|| inner.frame(&refusal(&key.1, Rejected::Failed { error: not_finished(&name) })))
}

async fn answer(inner: &Arc<Inner>, line: u64, member: &MemberId, device: Option<&str>, mut frame: CommandFrame) -> Bytes {
    Counts::add(&inner.counts.commands, 1);
    // Before anything is waited for, so its arguments are never left behind.
    let guarded = guarded_command(&frame.name).then(|| read_guarded(&mut frame));
    let key = (member.clone(), frame.id.clone());
    // An upload is told by its bytes, never by how they came: a piece sent
    // as its own bytes (`raw`) and sent again in base64 after a line drop
    // (the engine resends what is unanswered with its hello, before it
    // knows the line takes bytes) is the same command.
    let mut raw = canonical_upload(&mut frame).await;
    let hash = fingerprint(&frame, guarded.as_ref(), raw.as_ref());
    if let (Some(raw), true) = (&mut raw, guarded.is_some()) {
        wipe_bytes(raw);
    }
    if runs_apart(&frame.name) {
        return answer_once(inner, line, key, hash, device, frame, guarded, raw).await;
    }
    // The same id again gets the first answer, whatever has changed since.
    if let Some(bytes) = repeated(inner, &mut locked(&inner.answers), &key, hash) {
        return bytes;
    }
    let (answer, keep) = carried_out(inner, line, member, device, &frame, guarded, raw).await;
    let bytes = inner.frame(&answer);
    if keep {
        locked(&inner.answers).keep(key, Answered { hash, bytes: Some(bytes.clone()), until: None }, inner.config.answers_kept);
    }
    bytes
}

/// A command carried out: what it is told, and whether that is kept for a
/// repeat of its id.
async fn carried_out(inner: &Inner, line: u64, member: &MemberId, device: Option<&str>, frame: &CommandFrame, guarded: Option<Result<Command, serde_json::Error>>, raw: Option<Vec<u8>>) -> (FeedFrame, bool) {
    let refused = |rejected: Rejected| refusal(&frame.id, rejected);
    let held_a_secret = guarded.is_some();
    // A command the hub takes itself, never written to the record, is
    // answered there first; anything else is read as a record command.
    // Only the held-aside commands may be one (`held_aside`): any other is
    // read as a record command at once.
    let unrecorded = if held_aside(&frame.name) {
        inner.needs.commands.send_unrecorded_on(line, member.clone(), frame.id.clone(), frame.name.clone(), frame.args.clone(), frame.expect.clone()).await
    } else {
        None
    };
    // A one-time pairing link handed back (Ruling 44) is never kept, not
    // even for the same id's replay: asked again, it is asked of the hub.
    let mut keep = true;
    let answer = match unrecorded {
        Some(Ok(applied)) => {
            keep = kept_for_replay(&frame.name, &applied.output);
            FeedFrame::Done(Done { id: frame.id.clone(), rev: applied.revision, output: applied.output, again: applied.replayed })
        }
        Some(Err(rejected)) => {
            keep = !UNRECORDED_SETUP.contains(&frame.name.as_str());
            refused(rejected)
        }
        None => match guarded.unwrap_or_else(|| serde_json::from_value(serde_json::json!({ "name": frame.name, "args": frame.args }))) {
        // A newer app's, on this hub: said so, not taken for one misread.
        Err(_) if held_a_secret && !pill_proto::command::COMMAND_NAMES.contains(&frame.name.as_str()) => {
            refused(Rejected::invalid(format!("`{}`: unknown command", frame.name)))
        }
        // Why may quote what was in them.
        Err(_) if held_a_secret => refused(Rejected::invalid(format!("`{}`: its arguments do not read (why is not shown, as they may hold a secret)", frame.name))),
        Err(why) => refused(Rejected::invalid(format!("`{}`: {why}", frame.name))),
        // What the hub records of its own doing is not a client's to send.
        Ok(command) if command.caller() == Caller::Hub => {
            refused(Rejected::HubOnly { command: frame.name.clone() })
        }
        // Bytes after the frame are a file's: an upload's alone, in place of its `data`.
        Ok(Command::AttachmentUpload(upload)) if raw.is_some() && upload.data.is_some() => {
            let _ = upload;
            refused(Rejected::invalid("a piece goes in `data` or after the command, not both"))
        }
        Ok(command) if raw.is_some() && !matches!(command, Command::AttachmentUpload(_)) => {
            refused(Rejected::invalid(format!("`{}` carries no bytes after it", frame.name)))
        }
        Ok(mut command) => {
            // The bytes move on to the hub, uncopied.
            if let (Command::AttachmentUpload(upload), Some(raw)) = (&mut command, raw) {
                upload.raw = Some(pill_proto::client::RawBytes(raw));
            }
            let mut envelope = Envelope::new(frame.id.clone(), Actor::Member { member: member.clone() }, command);
            envelope.expect = frame.expect.clone();
            if let Some(device) = device.and_then(|device| DeviceId::parse(device).ok()) {
                envelope.shown = Shown::Device(device);
            }
            match inner.needs.commands.apply(envelope).await {
                Ok(applied) => FeedFrame::Done(Done {
                    id: frame.id.clone(),
                    rev: applied.revision,
                    output: applied.output,
                    again: applied.replayed,
                }),
                Err(rejected) => refused(rejected),
            }
        }
        },
    };
    (answer, keep)
}

/// The most base64 the feed decodes to tell an upload by its bytes: past
/// it, the hub refuses the piece anyway (one piece holds at most 25 MiB).
const UPLOAD_B64_MOST: usize = (32 << 20) / 3 * 4;

/// An `attachment.upload`'s bytes, however they came, taken out of `frame`:
/// those after its frame (a binary line), else its `data` in base64,
/// decoded off the async workers and `data` dropped from its arguments, so
/// a piece is the same command either way (its answer's hash, the hub's
/// digest of it). `data` that is not base64, or past `UPLOAD_B64_MOST`, is
/// left for the hub to refuse. None for any other command (its `raw`, if
/// any, comes back as it was, for the hub to refuse).
async fn canonical_upload(frame: &mut CommandFrame) -> Option<Vec<u8>> {
    let raw = frame.raw.take().map(|raw| raw.0);
    if frame.name != "attachment.upload" || raw.is_some() {
        return raw;
    }
    let data = frame.args.get("data").and_then(serde_json::Value::as_str)?.trim().to_owned();
    if data.len() > UPLOAD_B64_MOST {
        return None;
    }
    let decoded = if data.is_empty() {
        Ok(Vec::new())
    } else {
        tokio::task::spawn_blocking(move || pill_proto::sandbox_tunnel::b64_decode(&data)).await.unwrap_or_else(|err| Err(err.to_string()))
    };
    let bytes = decoded.ok()?;
    if let Some(args) = frame.args.as_object_mut() {
        args.remove("data");
    }
    Some(bytes)
}

/// What a connection's handshake may take beside its hello.
const HANDSHAKE_MOST: usize = 64 << 10;

#[cfg(test)]
mod held_aside_tests {
    use super::*;

    /// A line nudged as it waits for room on a lane, for anything but its
    /// end: it waits on, and the nudge is there still for its own loop. One
    /// not nudged is not nudged by it, and one cut, or whose hub stops, waits
    /// no longer.
    #[tokio::test]
    async fn a_nudge_taken_as_a_command_waits_for_room_is_given_back() {
        let command = |id: &str| CommandFrame { id: id.into(), name: "thread.rename".into(), args: serde_json::Value::Null, expect: Vec::new(), raw: None };
        let a_line = || Conn::new(1, MemberId::parse("mem_01JD0000000000000000000011").unwrap(), None, Limits { frames: 16, bytes: 1 << 20, held: 16, low: 0 });
        let nudged = |conn: &Conn| futures_util::FutureExt::now_or_never(conn.nudged()).is_some();
        fn waits(queueing: impl std::future::Future<Output = bool> + Unpin) -> bool {
            futures_util::FutureExt::now_or_never(queueing).is_none()
        }
        let hub = watch::channel(false).0;
        for nudge in [false, true] {
            let conn = a_line();
            let (lane, mut waiting) = mpsc::channel(1);
            assert!(queue_command(&conn, hub.subscribe(), &lane, command("one")).await, "there is room");
            let mut queueing = Box::pin(queue_command(&conn, hub.subscribe(), &lane, command("two")));
            assert!(waits(&mut queueing));
            if nudge {
                conn.nudge();
                assert!(waits(&mut queueing), "it waits on");
                assert!(!nudged(&conn), "the premise: it took the nudge");
            }
            assert_eq!(waiting.recv().await.unwrap().0.id, "one");
            assert!(queueing.await);
            assert_eq!(waiting.recv().await.unwrap().0.id, "two");
            assert_eq!(nudged(&conn), nudge);
        }
        let conn = a_line();
        let (lane, mut waiting) = mpsc::channel(1);
        assert!(queue_command(&conn, hub.subscribe(), &lane, command("one")).await);
        let mut queueing = Box::pin(queue_command(&conn, hub.subscribe(), &lane, command("two")));
        assert!(waits(&mut queueing));
        conn.cut("signed out");
        assert!(!queueing.await, "the line is to end");
        assert_eq!(waiting.recv().await.unwrap().0.id, "one");
        assert!(waiting.try_recv().is_err(), "and the command is on no lane");

        // A stop heard as it waits, a nudge taken before it given back, and
        // one made before it began to.
        for before in [false, true] {
            let conn = a_line();
            let (hub, (lane, mut waiting)) = (watch::channel(false).0, mpsc::channel(1));
            assert!(queue_command(&conn, hub.subscribe(), &lane, command("one")).await);
            if before {
                hub.send_replace(true);
            }
            let mut queueing = Box::pin(queue_command(&conn, hub.subscribe(), &lane, command("two")));
            if !before {
                conn.nudge();
                assert!(waits(&mut queueing));
                hub.send_replace(true);
            }
            assert!(!queueing.await, "the line is to end");
            assert_eq!(nudged(&conn), !before);
            assert_eq!(waiting.recv().await.unwrap().0.id, "one");
            assert!(waiting.try_recv().is_err(), "and the command is on no lane");
            // With room, a stop the line has yet to hear takes nothing back.
            assert!(queue_command(&conn, hub.subscribe(), &lane, command("three")).await);
        }
    }

    /// Says it is dropped, as the bytes a wiped answer holds are.
    struct Dropped(Arc<std::sync::atomic::AtomicBool>);
    impl AsRef<[u8]> for Dropped {
        fn as_ref(&self) -> &[u8] {
            b"PRK1-TOLD"
        }
    }
    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    /// R3-1: an answer that may hold what is told once goes, whichever way
    /// it does: its time past, as the feed stops, among too many, or with
    /// the answers themselves. Past its time the command is known still.
    #[test]
    fn an_answer_told_once_is_let_go_of_whichever_way_it_goes() {
        let now = Instant::now();
        let minute = Duration::from_secs(60);
        let key = |id: &str| (MemberId::parse("mem_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap(), id.to_owned());
        let told = |answers: &mut Answers, id: &str, until: Option<Instant>| {
            let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
            answers.keep(key(id), Answered { hash: 7, bytes: Some(Bytes::from_owner(Dropped(gone.clone()))), until }, 2);
            move || gone.load(Ordering::SeqCst)
        };
        let mut answers = Answers::default();
        let (brief, long) = (told(&mut answers, "brief", Some(now + minute)), told(&mut answers, "long", None));
        answers.lapse(now + minute - Duration::from_millis(1));
        assert!(!brief() && answers.first(&key("brief"), now).is_some_and(|kept| kept.bytes.is_some()));
        answers.lapse(now + minute);
        assert!(brief() && !long(), "its time past");
        assert!(answers.first(&key("brief"), now).is_some_and(|kept| kept.bytes.is_none() && kept.hash == 7), "known still");
        let many = told(&mut answers, "many", Some(now + minute));
        for id in ["one", "two"] {
            let _ = told(&mut answers, id, None);
        }
        assert!(many() && long() && answers.by_id.len() == 2, "among too many");
        assert!(answers.brief.is_empty(), "nor is it listed to be wiped");
        for n in 0..10 {
            let _ = told(&mut answers, &format!("burst-{n}"), Some(now + minute));
        }
        assert_eq!((answers.brief.len(), answers.by_id.len()), (2, 2), "however many come at once");
        let stopped = told(&mut answers, "stopped", Some(now + minute));
        assert!(!stopped());
        answers.lapse_all();
        assert!(stopped(), "as the feed stops");
        let after = told(&mut answers, "after", Some(now + minute));
        assert!(after() && answers.by_id.contains_key(&key("after")), "none is kept from then on, and it is known");
        let mut answers = Answers::default();
        let last = told(&mut answers, "last", Some(now + minute));
        drop(answers);
        assert!(last(), "with the answers themselves");
    }

    /// R3-1: no secret in a vault command's arguments is in what it is told
    /// apart by, and each is written over once read; anything else in them
    /// still tells two commands apart.
    #[test]
    fn a_vault_commands_secrets_are_never_in_what_it_is_told_apart_by() {
        use serde_json::json;
        let read = |name: &str, args: serde_json::Value| {
            let mut frame = CommandFrame { id: "c".into(), name: name.into(), args, expect: Vec::new(), raw: None };
            assert!(guarded_command(name), "{name}");
            let command = read_guarded(&mut frame);
            assert!(frame.args.is_null(), "{name}: nothing of them is left");
            (fingerprint(&frame, Some(&command), None), command)
        };
        let ask = "ask_01JD0000000000000000000001";
        for (name, plain, secrets) in [
            ("vault.lock_status", json!({}), &["settings_token"][..]),
            ("vault.password_enable", json!({}), &["password"]),
            ("vault.password_change", json!({ "rotate_recovery_key": true }), &["current_password", "recovery_key", "new_password"]),
            ("vault.password_disable", json!({}), &["password", "recovery_key"]),
            ("vault.password_set_options", json!({ "channels_may_unlock": false }), &["settings_token"]),
            ("vault.settings_unlock", json!({}), &["password", "recovery_key"]),
            ("vault.settings_lock", json!({}), &["settings_token"]),
            ("vault.unlock_for_ask", json!({ "ask": ask, "part": "p1" }), &["password", "recovery_key"]),
            ("vault.replace_secret_for_ask", json!({ "ask": ask, "part": "p1" }), &["secret", "password", "recovery_key"]),
            ("vault.source_add", json!({ "provider": "onepassword", "label": "A" }), &["credential", "settings_token"]),
            ("vault.source_update", json!({ "id": "vs_a" }), &["credential", "settings_token"]),
            ("vault.source_delete", json!({ "id": "vs_a" }), &["settings_token"]),
            ("vault.source_sync", json!({ "id": "vs_a" }), &["settings_token"]),
            ("vault.conflict_resolve", json!({ "name": "1p/a", "resolution": "keep_upstream" }), &["settings_token"]),
            ("vault.item_retake", json!({ "name": "1p/a" }), &["settings_token"]),
            ("secret.save", json!({ "name": "A" }), &["value", "settings_token"]),
            ("secret.delete", json!({ "name": "A" }), &["settings_token"]),
            ("secret.set_policy", json!({ "secret": "A" }), &["settings_token"]),
        ] {
            let bare = read(name, plain.clone()).0;
            for typed in ["one password", "another password"] {
                let mut args = plain.clone();
                for field in secrets {
                    args[*field] = json!(typed);
                }
                let (hash, command) = read(name, args);
                let command = command.unwrap_or_else(|why| panic!("{name}: {why}"));
                assert_eq!(hash, bare, "{name}: told apart by what was typed");
                assert!(!serde_json::to_string(&command).unwrap().contains(typed), "{name}");
            }
        }
        let options = |on: bool| read("vault.password_set_options", json!({ "channels_may_unlock": on })).0;
        assert_ne!(options(true), options(false));
        // A secret given to an ask, one or among several.
        let given = |secret: &str| json!({ "ask": ask, "part": "k", "value": { "kind": "given", "secret": secret } });
        assert_eq!(read("ask.answer", given("one")).0, read("ask.answer", given("another")).0);
        assert_eq!(read("ask.answer_many", json!({ "answers": [given("one")] })).0, read("ask.answer_many", json!({ "answers": [given("another")] })).0);
        let said = |kind: &str| read("ask.answer", json!({ "ask": ask, "part": "k", "value": { "kind": kind } })).0;
        assert_ne!(said("yes"), said("no"));
        // Nor are bytes sent with one, which none takes.
        let mut frame = CommandFrame { id: "c".into(), name: "vault.password_enable".into(), args: json!({}), expect: Vec::new(), raw: None };
        let command = read_guarded(&mut frame);
        let with = |raw: Option<Vec<u8>>| fingerprint(&frame, Some(&command), raw.as_ref());
        assert!(with(Some(b"one".to_vec())) == with(Some(b"another".to_vec())) && with(None) != with(Some(Vec::new())));
        // One that does not read is told by its name alone.
        assert_eq!(read("vault.password_enable", json!({ "password": 1234 })).0, read("vault.password_enable", json!({ "password": [5678] })).0);
        // None goes to the hub's own lane, which is given the arguments.
        for name in pill_proto::command::COMMAND_NAMES.iter().filter(|name| guarded_command(name)) {
            assert!(!held_aside(name), "{name}");
        }
        for name in pill_proto::command::COMMAND_NAMES.iter().filter(|name| told_once_command(name)) {
            assert!(guarded_command(name), "{name}");
        }
    }

    /// A3b-1 Review 2 Minors 3 and 5: only the held-aside commands are
    /// offered to the hub's own lane, and a pairing link is never kept for
    /// a replay.
    #[test]
    fn only_held_aside_commands_go_to_the_hub_and_a_pairing_link_is_never_kept() {
        assert!(held_aside("channel.pair_finish") && held_aside("integration.extension_pair"));
        for name in ["thread.send", "integration.profile_add", "integration.extension_pair.x", "channel.pair_start", ""] {
            assert!(!held_aside(name), "{name}");
        }
        let link = pill_proto::Output::SignInLink { account: "your-browser extension".into(), link: "ws://127.0.0.1:1/#pair.x".into(), lapses_at: 1, code: None };
        assert!(!kept_for_replay("integration.extension_pair", &link), "a one-time link is never replayed");
        assert!(kept_for_replay("integration.extension_pair", &pill_proto::Output::Done), "a step's plain answer is");
        assert!(kept_for_replay("channel.pair_finish", &link), "only an extension's pairing link is held back");
        // Wave B: the owner's setup commands are held aside and never kept.
        // A live sign-in's start, polls, input and cancel (§15.3) too: each in
        // a task of its own, so a cancel never waits behind a poll; its input
        // carries a one-time code, so a replay would hand it over again.
        for name in [
            "integration.install",
            "integration.profile_secret_set",
            "integration.profile_secret_clear",
            "integration.profile_test",
            "integration.owner_step",
            "integration.owner_step_start",
            "integration.owner_step_poll",
            "integration.owner_step_input",
            "integration.owner_step_cancel",
            "integration.remote_mcp_oauth_start",
            "integration.remote_mcp_oauth_poll",
            "integration.remote_mcp_oauth_finish",
            "integration.remote_mcp_oauth_cancel",
            // Flighty's one-click sign-in: a replay would read the app's
            // sign-in again with nobody watching.
            "integration.profile_secret_import",
            // A sign-in on a machine looked for, or used: as above.
            "integration.local_signin_detect",
            "integration.profile_local_signin_adopt",
            "integration.profile_local_signin_cancel",
            // A connected profile's secrets copied to a new one, on one click.
            "integration.profile_import",
        ] {
            assert!(held_aside(name), "{name}");
            assert!(UNRECORDED_SETUP.contains(&name), "{name}: a task of its own");
            assert!(!kept_for_replay(name, &pill_proto::Output::Done), "{name}: never replayed");
            let saved = pill_proto::Output::IntegrationSecretsSaved { ok: true, saved_keys: vec!["token".into()] };
            assert!(!kept_for_replay(name, &saved), "{name}");
        }
        // The owner's own plugins: held aside, in the order the screen sent
        // them (a check before its add), and nothing secret in them, so a
        // repeat of the same id is answered as before.
        for name in ["integration.plugin_check", "integration.plugin_add", "integration.plugin_approve", "integration.plugin_remove", "integration.plugin_update"] {
            assert!(held_aside(name), "{name}");
            assert!(!UNRECORDED_SETUP.contains(&name), "{name}: on the held lane, never a task of its own");
            let added = pill_proto::Output::IntegrationPluginAdded { id: "com.example.weatherdesk".into(), state: "test".into() };
            assert!(kept_for_replay(name, &added), "{name}");
        }
        for name in ["integration.profile_add", "integration.profile_secret", "integration.install.x", "integration.plugin", "integration.plugin_check.x"] {
            assert!(!held_aside(name), "{name}: a record command, or none");
        }
    }

    /// S3: a test of an MCP server waits on its host machine, so it is held
    /// apart from the device's ordered lane; it is still applied as a
    /// record command (never sent to the hub as its own), and nothing else
    /// moves lanes with it.
    #[test]
    fn an_mcp_server_test_waits_on_the_held_lane_as_a_record_command() {
        assert!(held_lane("mcp_server.test"));
        assert!(!held_aside("mcp_server.test"), "applied as a record command, never `send_unrecorded`");
        assert!(serde_json::from_value::<Command>(serde_json::json!({ "name": "mcp_server.test", "args": { "id": "mcp_01ARZ3NDEKTSV4RRFFQ69G5F01" } })).is_ok(), "read as a record command");
        for name in ["mcp_server.add", "mcp_server.update", "thread.send", "mcp_server.test.x"] {
            assert!(!held_lane(name), "{name}");
        }
        assert!(held_lane("channel.pair_finish"), "the held-aside commands keep their lane");
    }

    /// Phase 2.5 Review 1 P2-1: a pause of a consult waits on the
    /// consult's machine to stop its turn, so it is held apart from the
    /// device's ordered lane; it is still applied as a command through the
    /// hub's way in (never `send_unrecorded`), and a cancel stays ordered.
    #[test]
    fn a_consult_pause_waits_on_the_held_lane_as_a_command() {
        assert!(held_lane("consult.pause"));
        assert!(!held_aside("consult.pause"), "applied as a command, never `send_unrecorded`");
        let pause = serde_json::from_value::<Command>(serde_json::json!({ "name": "consult.pause", "args": { "consult_id": "cst_0123456789abcdef", "turn": 2 } }));
        assert!(matches!(pause, Ok(Command::ConsultPause(_))), "read as a command: {pause:?}");
        for name in ["consult.cancel", "consult.pause.x", "consult"] {
            assert!(!held_lane(name), "{name}");
        }
    }

    /// A sign-in's finish is on neither lane: it holds up nothing the device
    /// sends after it, the finish of one started again and `consult.pause`
    /// among them. What it is started and called off with stays ordered.
    #[test]
    fn a_sign_ins_finish_is_answered_in_a_task_of_its_own_as_a_command() {
        assert!(in_its_own_task("account.finish_sign_in") && !held_lane("account.finish_sign_in"));
        assert!(serde_json::from_value::<Command>(serde_json::json!({ "name": FINISH_SIGN_IN, "args": { "account": "Claude Max" } })).is_ok(), "applied as a record command");
        for name in ["account.sign_in", "account.cancel_sign_in", "thread.send", "consult.pause", "account.finish_sign_in.x"] {
            assert!(!in_its_own_task(name), "{name}");
        }
    }
}

#[cfg(test)]
mod picture_tests {
    use super::*;
    use crate::codec::decode;
    use pill_proto::client::{split, FLAG_DEFLATE};

    #[test]
    fn a_picture_read_is_sent_plain_whatever_its_size() {
        // Large enough that the usual packing would deflate it.
        let data = "iVBORw0KGgo".repeat(4096);
        let bytes = picture_frame(42, "sha256:abc".into(), crate::needs::PictureData { media_type: "image/png".into(), data: data.clone() });
        assert_eq!(bytes[1] & FLAG_DEFLATE, 0, "never deflated");
        let (deflated, body) = split(&bytes).unwrap();
        assert!(!deflated);
        let frame: FeedFrame = serde_json::from_slice(body).unwrap();
        match frame {
            FeedFrame::PictureRead(read) => {
                assert_eq!(read.req, 42);
                assert_eq!(read.at, "sha256:abc");
                assert_eq!(read.media_type, "image/png");
                assert_eq!(read.data, data);
            }
            other => panic!("not a picture read: {other:?}"),
        }
        // What every client reads it with.
        let again: FeedFrame = decode(&bytes, usize::MAX).unwrap();
        assert!(matches!(again, FeedFrame::PictureRead(PictureRead { req: 42, .. })));
    }

    /// Rows with nothing in them but one picture.
    pub(super) struct OnePicture {
        pub(super) rev: watch::Sender<Revision>,
        pub(super) data: String,
    }

    impl crate::needs::Rows for OnePicture {
        fn whole(&self, _: Vec<SyncCollection>) -> crate::needs::Fut<'_, Result<crate::needs::Whole, String>> {
            Box::pin(async { Ok(crate::needs::Whole { rev: Revision::ZERO, rows: Vec::new() }) })
        }
        fn since(&self, _: Vec<SyncCollection>, rev: Revision) -> crate::needs::Fut<'_, Result<Since, String>> {
            Box::pin(async move { Ok(Since::Changes { rev, changes: Vec::new() }) })
        }
        fn follow(&self) -> watch::Receiver<Revision> {
            self.rev.subscribe()
        }
        fn closed_items(&self, _: ProjectId, _: Revision) -> crate::needs::Fut<'_, Result<crate::needs::Whole, String>> {
            Box::pin(async { Ok(crate::needs::Whole { rev: Revision::ZERO, rows: Vec::new() }) })
        }
        fn picture(&self, at: String) -> crate::needs::Fut<'_, Result<Option<crate::needs::PictureData>, String>> {
            let data = self.data.clone();
            Box::pin(async move { Ok((at == "sha256:kept").then(|| crate::needs::PictureData { media_type: "image/png".into(), data })) })
        }
        /// A folder's page; a file's piece, in base64 for `.bin`, as text
        /// otherwise: each holding the picture's data, large enough that the
        /// usual packing would deflate it.
        fn files(&self, _member: MemberId, wanted: Wanted) -> crate::needs::Fut<'_, Result<Read, String>> {
            let data = self.data.clone();
            Box::pin(async move {
                match wanted {
                    Wanted::Folder { path, .. } => Ok(Read::Page(pill_proto::wire::FolderPage { id: "p".into(), path, error: Some(data), ..Default::default() })),
                    Wanted::File { path, .. } if path.ends_with(".bin") => Ok(Read::Piece(pill_proto::wire::FilePiece { id: "f".into(), path, base64: Some(data), ..Default::default() })),
                    // A machine's piece of bytes, offered to a line that takes them as they are (as the hub's
                    // `Files::read` does), else in base64 (the data stands for both).
                    Wanted::File { path, .. } if path.ends_with(".raw") => {
                        let length = data.len() as u64;
                        let base64 = crate::raw::offer(data.into_bytes()).err().map(|bytes| String::from_utf8(bytes).unwrap_or_default());
                        Ok(Read::Piece(pill_proto::wire::FilePiece { id: "f".into(), path, base64, length, size: length, ..Default::default() }))
                    }
                    // A piece that failed offers nothing, even where it would be taken.
                    Wanted::File { path, .. } if path.ends_with(".gone") => Ok(Read::Piece(pill_proto::wire::FilePiece { id: "f".into(), path, error: Some("no such file".into()), ..Default::default() })),
                    Wanted::File { path, .. } => Ok(Read::Piece(pill_proto::wire::FilePiece { id: "f".into(), path, text: Some(data), ..Default::default() })),
                    _ => Err("not a file".to_owned()),
                }
            })
        }
        /// Any read: its name, and the picture's bytes as its answer.
        fn ask(&self, _: MemberId, req: u64, wanted: Wanted) -> crate::needs::Fut<'_, Result<FeedFrame, String>> {
            let data = self.data.clone();
            Box::pin(async move {
                let Wanted::Read { name, .. } = wanted else { return Err("not a read".to_owned()) };
                // A kept file's piece offers its bytes to a line that takes them, as the hub's does.
                if name == "attachment.file" && crate::raw::offer(data.as_bytes().to_vec()).is_ok() {
                    return Ok(FeedFrame::ReadGot(pill_proto::client::ReadGot { req, answer: serde_json::json!({ "name": name, "eof": true }) }));
                }
                Ok(FeedFrame::ReadGot(pill_proto::client::ReadGot { req, answer: serde_json::json!({ "name": name, "bytes_b64": data }) }))
            })
        }
    }

    pub(super) struct Nothing;
    impl crate::needs::Pieces for Nothing {
        fn after(&self, _: ThreadId, _: u64, _: usize) -> crate::needs::Fut<'_, Result<Vec<pill_proto::wire::EntryFrame>, String>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn before(&self, _: ThreadId, _: u64, _: usize) -> crate::needs::Fut<'_, Result<Vec<pill_proto::wire::EntryFrame>, String>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn detail(&self, _: ThreadId, _: u64) -> crate::needs::Fut<'_, Result<Option<pill_proto::wire::ActionDetail>, String>> {
            Box::pin(async { Ok(None) })
        }
        fn live(&self, _: &ThreadId) -> crate::needs::Listening {
            crate::needs::Listening { last: 0, pieces: mpsc::channel(1).1, rewrites: Default::default() }
        }
    }
    impl crate::needs::Devices for Nothing {
        fn who(&self, _: String) -> crate::needs::Fut<'_, Result<Option<crate::needs::Who>, String>> {
            Box::pin(async { Ok(None) })
        }
    }
    impl crate::needs::Commands for Nothing {
        fn apply(&self, _: Envelope) -> crate::needs::Fut<'_, Result<pill_proto::Applied, Rejected>> {
            Box::pin(async { Err(Rejected::invalid("nothing is applied here")) })
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_get_for_a_picture_is_answered_plain_and_a_missing_one_refused() {
        let data = "iVBORw0KGgo".repeat(4096);
        let nothing = Arc::new(Nothing);
        let needs = Needs {
            rows: Arc::new(OnePicture { rev: watch::channel(Revision::ZERO).0, data: data.clone() }),
            pieces: nothing.clone(),
            devices: nothing.clone(),
            commands: nothing,
        };
        let config = Config::default();
        assert!(config.packing.deflate_over < data.len(), "the usual packing would deflate it");
        let feed = Feed::start(config, needs).await.unwrap();
        let member = MemberId::parse("mem_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();

        let kept = read_rows(&feed.inner, 0, &member, GetRequest { req: 7, what: Wanted::Picture { at: "sha256:kept".into() } }).await;
        let (deflated, body) = split(&kept).unwrap();
        assert!(!deflated, "a picture read goes plain");
        assert_eq!(kept[1] & FLAG_DEFLATE, 0);
        match serde_json::from_slice::<FeedFrame>(body).unwrap() {
            FeedFrame::PictureRead(read) => assert_eq!((read.req, read.at.as_str(), read.media_type.as_str(), read.data == data), (7, "sha256:kept", "image/png", true)),
            other => panic!("not a picture read: {other:?}"),
        }

        let missing = read_rows(&feed.inner, 0, &member, GetRequest { req: 8, what: Wanted::Picture { at: "sha256:gone".into() } }).await;
        match decode::<FeedFrame>(&missing, usize::MAX).unwrap() {
            FeedFrame::Failed(failed) => assert_eq!((failed.req, failed.reason.as_str()), (8, "no picture is kept there")),
            other => panic!("not refused: {other:?}"),
        }

        // A wiki's picture read (`wiki.asset_read`) goes plain too; any
        // other read is packed as usual.
        let read = |req, name: &str| GetRequest { req, what: Wanted::Read { name: name.into(), args: serde_json::json!({ "asset": "was_x" }) } };
        let asset = read_rows(&feed.inner, 0, &member, read(9, "wiki.asset_read")).await;
        let (deflated, body) = split(&asset).unwrap();
        assert!(!deflated, "a wiki picture's read goes plain");
        match serde_json::from_slice::<FeedFrame>(body).unwrap() {
            FeedFrame::ReadGot(got) => assert_eq!((got.req, got.answer["name"].as_str(), got.answer["bytes_b64"] == data), (9, Some("wiki.asset_read"), true)),
            other => panic!("not a read: {other:?}"),
        }
        let other = read_rows(&feed.inner, 0, &member, read(10, "wiki.asset_list")).await;
        assert!(split(&other).unwrap().0, "another read is deflated as before");
        // A kept file or picture read (`attachment.file`,
        // `attachment.picture`) goes plain as well.
        for (req, name) in [(11, "attachment.file"), (12, "attachment.picture")] {
            let kept = read_rows(&feed.inner, 0, &member, read(req, name)).await;
            assert_eq!(kept[1] & FLAG_DEFLATE, 0, "{name} goes plain");
            match decode::<FeedFrame>(&kept, 64 << 20).unwrap() {
                FeedFrame::ReadGot(got) => assert_eq!((got.req, got.answer["name"].as_str(), got.answer["bytes_b64"] == data), (req, Some(name), true)),
                other => panic!("not a read: {other:?}"),
            }
        }
        feed.stop();
    }

    /// R3-1: a recovery key is told again to a client that asks again in
    /// time (its line dropped), whatever password that repeat holds. Past
    /// that, its answer is wiped with nothing asked meanwhile, and a repeat
    /// is refused: the command is never applied twice.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_recovery_key_is_told_again_for_a_while_and_then_no_more() {
        struct Sets(AtomicU64);
        impl crate::needs::Commands for Sets {
            fn apply(&self, envelope: Envelope) -> crate::needs::Fut<'_, Result<pill_proto::Applied, Rejected>> {
                let n = self.0.fetch_add(1, Ordering::SeqCst) + 1;
                Box::pin(async move {
                    let Command::VaultPasswordEnable(enable) = envelope.command else { return Err(Rejected::invalid("not it")) };
                    assert_eq!(enable.password.expect("given whole").into_inner(), "a long vault password");
                    let output = serde_json::json!({ "kind": "vault_password_enabled", "ok": true, "recovery_key": format!("PRK1-TOLD-{n}"), "migrated": 1, "exempt_count": 0, "settings_token": "vsu_told", "settings_expires_at": 1 });
                    Ok(pill_proto::Applied { revision: Revision(n), events: Vec::new(), output: serde_json::from_value(output).unwrap(), replayed: false })
                })
            }
        }
        let start = |kept: Duration| async move {
            let nothing = Arc::new(Nothing);
            let sets = Arc::new(Sets(AtomicU64::new(0)));
            let rows = Arc::new(OnePicture { rev: watch::channel(Revision::ZERO).0, data: String::new() });
            let needs = Needs { rows, pieces: nothing.clone(), devices: nothing, commands: sets.clone() };
            (Feed::start(Config { told_once_kept: kept, ..Config::default() }, needs).await.unwrap(), sets)
        };
        let member = MemberId::parse("mem_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let enable = |password: &str| CommandFrame { id: "c1".into(), name: "vault.password_enable".into(), args: serde_json::json!({ "password": password }), expect: Vec::new(), raw: None };
        assert_eq!(Config::default().told_once_kept, Duration::from_secs(300));

        let (feed, sets) = start(Duration::from_secs(3_600)).await;
        let first = answer(&feed.inner, 1, &member, None, enable("a long vault password")).await;
        assert!(String::from_utf8_lossy(&first).contains("PRK1-TOLD-1"));
        for password in ["a long vault password", "another"] {
            assert_eq!(answer(&feed.inner, 1, &member, None, enable(password)).await, first, "told again");
        }
        feed.stop();

        // Wiped on its own: nothing is asked while it is waited for.
        let (feed, _) = start(Duration::from_millis(20)).await;
        answer(&feed.inner, 1, &member, None, enable("a long vault password")).await;
        let kept = || locked(&feed.inner.answers).by_id.values().filter(|kept| kept.bytes.is_some()).count();
        for _ in 0..400 {
            if kept() == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!((kept(), locked(&feed.inner.answers).by_id.len()), (0, 1), "wiped, and known still");
        let late = answer(&feed.inner, 1, &member, None, enable("a long vault password")).await;
        assert!(!String::from_utf8_lossy(&late).contains("PRK1"));
        let late = decode::<FeedFrame>(&late, 1 << 20).unwrap();
        assert!(matches!(&late, FeedFrame::Refused(Refused { rejected: Rejected::Conflict { reason }, .. }) if reason == ANSWER_GONE), "{late:?}");
        assert_eq!(sets.0.load(Ordering::SeqCst), 1, "each feed's is applied once");
        feed.stop();
    }

    /// Sets a password when it is let go on, telling a key of its own each
    /// time; or fails.
    struct SetsSlowly {
        begun: Semaphore,
        go: Semaphore,
        applied: AtomicU64,
        fails: std::sync::atomic::AtomicBool,
    }
    impl crate::needs::Commands for SetsSlowly {
        fn apply(&self, _: Envelope) -> crate::needs::Fut<'_, Result<pill_proto::Applied, Rejected>> {
            Box::pin(async move {
                let n = self.applied.fetch_add(1, Ordering::SeqCst) + 1;
                self.begun.add_permits(1);
                self.go.acquire().await.unwrap().forget();
                assert!(!self.fails.load(Ordering::SeqCst), "a run that fails");
                let output = serde_json::json!({ "kind": "vault_password_changed", "ok": true, "recovery_key": format!("PRK1-TOLD-{n}") });
                Ok(pill_proto::Applied { revision: Revision(n), events: Vec::new(), output: serde_json::from_value(output).unwrap(), replayed: false })
            })
        }
    }

    impl SetsSlowly {
        async fn feed() -> (Feed, Arc<SetsSlowly>) {
            let nothing = Arc::new(Nothing);
            let sets = Arc::new(SetsSlowly { begun: Semaphore::new(0), go: Semaphore::new(0), applied: AtomicU64::new(0), fails: Default::default() });
            let rows = Arc::new(OnePicture { rev: watch::channel(Revision::ZERO).0, data: String::new() });
            let needs = Needs { rows, pieces: nothing.clone(), devices: nothing, commands: sets.clone() };
            (Feed::start(Config::default(), needs).await.unwrap(), sets)
        }

        /// The command sent on a line of its own.
        fn sent(feed: &Feed, args: serde_json::Value) -> tokio::task::JoinHandle<Bytes> {
            Self::sent_as(feed, "vault.password_change", args)
        }

        fn sent_as(feed: &Feed, name: &'static str, args: serde_json::Value) -> tokio::task::JoinHandle<Bytes> {
            Self::sent_by(feed, "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV", "c1", name, args)
        }

        fn sent_by(feed: &Feed, member: &str, id: &str, name: &'static str, args: serde_json::Value) -> tokio::task::JoinHandle<Bytes> {
            let (inner, member, id) = (feed.inner.clone(), MemberId::parse(member).unwrap(), id.to_owned());
            tokio::spawn(async move { answer(&inner, 1, &member, None, CommandFrame { id, name: name.into(), args, expect: Vec::new(), raw: None }).await })
        }

        async fn begun(&self) {
            tokio::time::timeout(Duration::from_secs(20), self.begun.acquire()).await.expect("it is applied").unwrap().forget();
        }
    }

    /// Waits for `n` repeats to have come.
    async fn repeats(feed: &Feed, n: u64) {
        for _ in 0..800 {
            if feed.stats().repeats >= n {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("{n} repeats never came");
    }

    /// P2-1: the line that asked ends while the command runs: it is finished
    /// all the same, and its answer kept for the resend. One sent on another
    /// line meanwhile waits for the same answer; it is applied once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_answer_told_once_outlives_its_line_and_is_the_same_on_every_line() {
        let (feed, sets) = SetsSlowly::feed().await;
        let args = |password: &str| serde_json::json!({ "new_password": password, "rotate_recovery_key": true });
        let first = SetsSlowly::sent(&feed, args("one"));
        sets.begun().await;
        first.abort();
        assert!(first.await.is_err_and(|err| err.is_cancelled()), "its line ended");
        let (second, third) = (SetsSlowly::sent(&feed, args("one")), SetsSlowly::sent(&feed, args("one")));
        repeats(&feed, 2).await;
        let other = SetsSlowly::sent(&feed, serde_json::json!({ "new_password": "one" })).await.unwrap();
        assert!(matches!(decode::<FeedFrame>(&other, 1 << 20).unwrap(), FeedFrame::Refused(Refused { rejected: Rejected::IdReused { .. }, .. })), "another command under its id");
        assert!(!second.is_finished() && !third.is_finished(), "they wait");
        sets.go.add_permits(5);
        let told = second.await.unwrap();
        assert!(String::from_utf8_lossy(&told).contains("PRK1-TOLD-1"));
        assert_eq!(third.await.unwrap(), told, "the same on both");
        assert_eq!(SetsSlowly::sent(&feed, args("one")).await.unwrap(), told, "and to one that asks later");
        assert_eq!(sets.applied.load(Ordering::SeqCst), 1, "applied once");
        assert!(locked(&feed.inner.answers).running.is_empty());
        feed.stop();
    }

    /// A sign-in's code is good once: the page that sent it is loaded again
    /// while it is with its provider, and the finish goes on, once, its answer
    /// there for the resend and kept as any command's is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_ins_finish_outlives_its_line_and_its_resend_is_told_how_it_went() {
        let (feed, commands) = SetsSlowly::feed().await;
        let sent = || SetsSlowly::sent_as(&feed, FINISH_SIGN_IN, serde_json::json!({ "account": "Claude Max" }));
        let first = sent();
        commands.begun().await;
        first.abort();
        assert!(first.await.is_err_and(|err| err.is_cancelled()), "its line ended");
        let again = sent();
        repeats(&feed, 1).await;
        assert!(!again.is_finished(), "it waits");
        commands.go.add_permits(5);
        let told = again.await.unwrap();
        assert!(matches!(decode::<FeedFrame>(&told, 1 << 20).unwrap(), FeedFrame::Done(done) if done.id == "c1"));
        assert_eq!(sent().await.unwrap(), told, "and to one that asks later");
        assert_eq!(commands.applied.load(Ordering::SeqCst), 1, "applied once");
        {
            let answers = locked(&feed.inner.answers);
            assert!(answers.running.is_empty() && answers.brief.is_empty(), "nothing told once: not wiped early");
        }
        feed.stop();
    }

    /// Finishes go on without their lines: however many lines are dropped and
    /// dialled again, no more than so many of a member's go at once. One more
    /// is refused, and taken under the same id once there is room.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_members_finishes_are_bounded_however_many_lines_they_drop() {
        const ME: &str = "mem_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        const OTHER: &str = "mem_01ARZ3NDEKTSV4RRFFQ69G5FAW";
        let (feed, commands) = SetsSlowly::feed().await;
        let sent = |member: &str, id: &str| SetsSlowly::sent_by(&feed, member, id, FINISH_SIGN_IN, serde_json::json!({ "account": "Claude Max" }));
        for n in 0..FINISHES_AT_ONCE {
            let line = sent(ME, &format!("f{n}"));
            commands.begun().await;
            line.abort();
            assert!(line.await.is_err_and(|err| err.is_cancelled()), "its line ended");
        }
        let refused = decode::<FeedFrame>(&sent(ME, "more").await.unwrap(), 1 << 20).unwrap();
        assert!(matches!(&refused, FeedFrame::Refused(Refused { rejected: Rejected::Failed { error }, .. }) if error.contains("being finished already")), "{refused:?}");
        assert_eq!(commands.applied.load(Ordering::SeqCst), FINISHES_AT_ONCE as u64, "never taken to the hub");
        let theirs = sent(OTHER, "f0");
        commands.begun().await;
        commands.go.add_permits(FINISHES_AT_ONCE + 2);
        theirs.await.unwrap();
        for n in 0..FINISHES_AT_ONCE {
            sent(ME, &format!("f{n}")).await.unwrap();
        }
        assert!(matches!(decode::<FeedFrame>(&sent(ME, "more").await.unwrap(), 1 << 20).unwrap(), FeedFrame::Done(_)), "there is room again");
        assert_eq!(commands.applied.load(Ordering::SeqCst), FINISHES_AT_ONCE as u64 + 2);
        feed.stop();
    }

    /// P2-1: a run that fails answers those who wait with a refusal, and is
    /// noted as running no more. One that ends after the feed stopped is told
    /// to who waits, and not kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_that_fails_or_ends_too_late_leaves_no_answer_kept() {
        let (feed, sets) = SetsSlowly::feed().await;
        sets.fails.store(true, Ordering::SeqCst);
        let (one, two) = (SetsSlowly::sent(&feed, serde_json::json!({})), SetsSlowly::sent(&feed, serde_json::json!({})));
        sets.begun().await;
        repeats(&feed, 1).await;
        sets.go.add_permits(1);
        for told in [one.await.unwrap(), two.await.unwrap()] {
            let told = decode::<FeedFrame>(&told, 1 << 20).unwrap();
            assert!(matches!(&told, FeedFrame::Refused(Refused { rejected: Rejected::Failed { error }, .. }) if error.contains("see how the Vault stands now")), "{told:?}");
        }
        let left = || {
            let answers = locked(&feed.inner.answers);
            (answers.running.len(), answers.by_id.len())
        };
        for _ in 0..800 {
            if left() == (0, 0) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(left(), (0, 0));

        sets.fails.store(false, Ordering::SeqCst);
        let late = SetsSlowly::sent(&feed, serde_json::json!({}));
        sets.begun().await;
        feed.stop();
        for _ in 0..800 {
            if locked(&feed.inner.answers).stopped {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        sets.go.add_permits(1);
        assert!(String::from_utf8_lossy(&late.await.unwrap()).contains("PRK1-TOLD-2"));
        let answers = locked(&feed.inner.answers);
        assert!(answers.by_id.len() == 1 && answers.by_id.values().all(|kept| kept.bytes.is_none()), "known, and not kept");
    }

    /// Why a command that may hold a secret does not read is not quoted.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn arguments_that_do_not_read_are_never_quoted_back() {
        let (feed, _) = SetsSlowly::feed().await;
        let member = MemberId::parse("mem_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        for (name, args) in [("vault.password_change", serde_json::json!({ "rotate_recovery_key": "typed-in-the-wrong-place" })), ("secret.save", serde_json::json!({ "name": "A", "kind": "typed-in-the-wrong-place" })), ("ask.answer", serde_json::json!({ "ask": "typed-in-the-wrong-place" }))] {
            let told = answer(&feed.inner, 1, &member, None, CommandFrame { id: name.into(), name: name.into(), args, expect: Vec::new(), raw: None }).await;
            let told = format!("{:?}", decode::<FeedFrame>(&told, 1 << 20).unwrap());
            assert!(told.contains("do not read") && !told.contains("typed-in"), "{name}: {told}");
        }
        feed.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_upload_sent_as_its_bytes_and_again_in_base64_is_the_same_command_and_gets_its_first_answer() {
        use pill_proto::client::RawBytes;
        /// Takes every upload piece (`done`), once each: a second apply would be a second answer.
        struct Takes(std::sync::atomic::AtomicU64);
        impl crate::needs::Commands for Takes {
            fn apply(&self, envelope: Envelope) -> crate::needs::Fut<'_, Result<pill_proto::Applied, Rejected>> {
                let n = self.0.fetch_add(1, Ordering::SeqCst) + 1;
                Box::pin(async move {
                    let Command::AttachmentUpload(upload) = envelope.command else { return Err(Rejected::invalid("not an upload")) };
                    assert!(upload.raw.is_some() && upload.data.is_none(), "the hub is given the bytes, decoded once");
                    Ok(pill_proto::Applied { revision: Revision(n), events: Vec::new(), output: pill_proto::Output::Done, replayed: false })
                })
            }
        }
        let nothing = Arc::new(Nothing);
        let takes = Arc::new(Takes(std::sync::atomic::AtomicU64::new(0)));
        let needs = Needs {
            rows: Arc::new(OnePicture { rev: watch::channel(Revision::ZERO).0, data: String::new() }),
            pieces: nothing.clone(),
            devices: nothing,
            commands: takes.clone(),
        };
        let feed = Feed::start(Config::default(), needs).await.unwrap();
        let member = MemberId::parse("mem_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let piece: Vec<u8> = (0..300_000u32).map(|n| (n % 251) as u8).collect();
        let cmd = |id: &str, args: serde_json::Value, raw: Option<Vec<u8>>| CommandFrame { id: id.into(), name: "attachment.upload".into(), args, expect: Vec::new(), raw: raw.map(RawBytes) };
        let place = serde_json::json!({ "upload_id": "ul_1", "offset": 0, "done": false });
        // Sent as its bytes on a binary line, and answered `done`.
        let first = answer(&feed.inner, 1, &member, None, cmd("c1", place.clone(), Some(piece.clone()))).await;
        assert!(matches!(decode::<FeedFrame>(&first, 1 << 20).unwrap(), FeedFrame::Done(Done { output: pill_proto::Output::Done, .. })));
        // The line drops; the engine sends it again with its hello, in base64: the first answer, not a reused id.
        let mut b64 = place.clone();
        b64["data"] = serde_json::Value::String(pill_proto::sandbox_tunnel::b64_encode(&piece));
        let again = answer(&feed.inner, 1, &member, None, cmd("c1", b64.clone(), None)).await;
        assert_eq!(again, first, "the cached first answer");
        assert_eq!(takes.0.load(Ordering::SeqCst), 1, "applied once");
        // Sent first in base64 and again as its bytes: the same.
        let b = answer(&feed.inner, 1, &member, None, cmd("c2", b64.clone(), None)).await;
        assert_eq!(answer(&feed.inner, 1, &member, None, cmd("c2", place.clone(), Some(piece.clone()))).await, b);
        // The empty last piece (a file put by plain HTTP), either way.
        let done = serde_json::json!({ "upload_id": "ul_1", "offset": 9, "done": true, "data": "" });
        let e = answer(&feed.inner, 1, &member, None, cmd("c3", done.clone(), None)).await;
        let mut bare = done.clone();
        bare.as_object_mut().unwrap().remove("data");
        assert_eq!(answer(&feed.inner, 1, &member, None, cmd("c3", bare, Some(Vec::new()))).await, e);
        // Other bytes under the same id are still a reused id.
        let mut other = piece.clone();
        other[0] ^= 1;
        let reused = answer(&feed.inner, 1, &member, None, cmd("c1", place.clone(), Some(other))).await;
        let reused = decode::<FeedFrame>(&reused, 1 << 20).unwrap();
        assert!(matches!(&reused, FeedFrame::Refused(Refused { rejected: Rejected::IdReused { .. }, .. })), "other bytes: {reused:?}");
        feed.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_kept_files_piece_goes_as_its_own_bytes_to_a_line_that_takes_them() {
        use pill_proto::client::{split_binary, FLAG_BINARY};
        let data = "\u{1}raw bytes, not base64 ".repeat(20_000);
        let nothing = Arc::new(Nothing);
        let needs = Needs {
            rows: Arc::new(OnePicture { rev: watch::channel(Revision::ZERO).0, data: data.clone() }),
            pieces: nothing.clone(),
            devices: nothing.clone(),
            commands: nothing,
        };
        let feed = Feed::start(Config::default(), needs).await.unwrap();
        let member = MemberId::parse("mem_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let read = |req, name: &str| GetRequest { req, what: Wanted::Read { name: name.into(), args: serde_json::json!({}) } };

        let binary = read_rows_on(&feed.inner, 0, &member, read(21, "attachment.file"), Binary::ALL, None).await;
        assert_eq!(binary[1], FLAG_BINARY, "the bytes after the frame, as they are");
        let parts = split_binary(&binary).unwrap();
        assert_eq!(parts.raw, Some(data.as_bytes()));
        assert_eq!(binary.len(), parts.json.len() + data.len() + 6, "no base64: a quarter less on the line");
        match serde_json::from_slice::<FeedFrame>(parts.json).unwrap() {
            FeedFrame::ReadGot(got) => {
                assert_eq!((got.req, got.answer["name"].as_str(), got.answer["eof"].as_bool()), (21, Some("attachment.file"), Some(true)));
                assert!(got.answer.get("bytes_b64").is_none(), "the JSON leaves them out");
            }
            other => panic!("not a read: {other:?}"),
        }
        // A line that did not say `binary_bytes` is answered in base64, plain, as before.
        let plain = read_rows_on(&feed.inner, 0, &member, read(22, "attachment.file"), Binary::default(), None).await;
        assert_eq!(plain[1], 0);
        match decode::<FeedFrame>(&plain, 64 << 20).unwrap() {
            FeedFrame::ReadGot(got) => assert_eq!(got.answer["bytes_b64"].as_str(), Some(data.as_str())),
            other => panic!("not a read: {other:?}"),
        }
        // Only a kept file's piece goes so: a wiki picture's read stays as it was, even on such a line.
        let wiki = read_rows_on(&feed.inner, 0, &member, read(23, "wiki.asset_read"), Binary::ALL, None).await;
        assert_eq!(wiki[1], 0);
        feed.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_machines_file_piece_goes_as_its_own_bytes_to_a_line_that_takes_them() {
        use pill_proto::client::{split_binary, FLAG_BINARY};
        // 510 KiB, a pill.link block's piece: the bytes alone after the frame, never a third more as base64.
        let data = "\u{1}a machine's bytes ".repeat(522_240 / 20);
        let nothing = Arc::new(Nothing);
        let needs = Needs {
            rows: Arc::new(OnePicture { rev: watch::channel(Revision::ZERO).0, data: data.clone() }),
            pieces: nothing.clone(),
            devices: nothing.clone(),
            commands: nothing,
        };
        let feed = Feed::start(Config::default(), needs).await.unwrap();
        let member = MemberId::parse("mem_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let file = |req, path: &str| GetRequest { req, what: Wanted::File { node: None, place: None, project: None, path: path.into(), offset: 0, length: Some(522_240), thread: None } };

        let binary = read_rows_on(&feed.inner, 0, &member, file(31, "~/movie.raw"), Binary::ALL, None).await;
        assert_eq!(binary[1], FLAG_BINARY, "the bytes after the frame, as they are");
        let parts = split_binary(&binary).unwrap();
        assert_eq!(parts.raw, Some(data.as_bytes()));
        assert_eq!(binary.len(), parts.json.len() + data.len() + 6, "no base64 on the line");
        match serde_json::from_slice::<FeedFrame>(parts.json).unwrap() {
            FeedFrame::Files(got) => {
                let piece = got.piece.expect("a piece");
                assert_eq!((got.req, piece.length, piece.size, piece.base64.as_deref(), piece.text.as_deref()), (31, data.len() as u64, data.len() as u64, None, None));
            }
            other => panic!("not a piece: {other:?}"),
        }
        // A line that said `binary_bytes` alone (an app from before `binary_files`, which refuses a binary `files`
        // frame) gets the piece in base64, plain, never FLAG_BINARY; an `attachment.file` read still goes binary there.
        let older = read_rows_on(&feed.inner, 0, &member, file(36, "~/movie.raw"), Binary { bytes: true, files: false }, None).await;
        assert_eq!(older[1], 0, "plain, never binary nor deflated");
        match decode::<FeedFrame>(&older, 64 << 20).unwrap() {
            FeedFrame::Files(got) => assert_eq!((got.req, got.piece.and_then(|p| p.base64)), (36, Some(data.clone()))),
            other => panic!("not a piece: {other:?}"),
        }
        let kept = read_rows_on(&feed.inner, 0, &member, GetRequest { req: 37, what: Wanted::Read { name: "attachment.file".into(), args: serde_json::json!({}) } }, Binary { bytes: true, files: false }, None).await;
        assert_eq!(kept[1], FLAG_BINARY, "a kept file's read answer is binary as before");
        // A line that did not say `binary_bytes` gets the piece in base64, plain, as before.
        let plain = read_rows_on(&feed.inner, 0, &member, file(32, "~/movie.raw"), Binary::default(), None).await;
        assert_eq!(plain[1], 0, "plain, never binary nor deflated");
        match decode::<FeedFrame>(&plain, 64 << 20).unwrap() {
            FeedFrame::Files(got) => assert_eq!((got.req, got.piece.and_then(|p| p.base64)), (32, Some(data.clone()))),
            other => panic!("not a piece: {other:?}"),
        }
        // A piece that failed, a text piece and a folder's page stay as they were on such a line.
        let gone = read_rows_on(&feed.inner, 0, &member, file(33, "~/movie.gone"), Binary::ALL, None).await;
        assert_ne!(gone[1], FLAG_BINARY);
        match decode::<FeedFrame>(&gone, 64 << 20).unwrap() {
            FeedFrame::Files(got) => assert_eq!(got.piece.and_then(|p| p.error).as_deref(), Some("no such file")),
            other => panic!("not a piece: {other:?}"),
        }
        let text = read_rows_on(&feed.inner, 0, &member, file(34, "~/notes.txt"), Binary::ALL, None).await;
        assert_ne!(text[1], FLAG_BINARY);
        match decode::<FeedFrame>(&text, 64 << 20).unwrap() {
            FeedFrame::Files(got) => assert_eq!(got.piece.and_then(|p| p.text), Some(data.clone())),
            other => panic!("not a piece: {other:?}"),
        }
        let folder = read_rows_on(&feed.inner, 0, &member, GetRequest { req: 35, what: Wanted::Folder { node: None, place: None, project: None, path: "~".into(), after: None, limit: None } }, Binary::ALL, None).await;
        assert_ne!(folder[1], FLAG_BINARY);
        feed.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_files_piece_in_base64_goes_plain_and_text_or_a_folder_is_packed_as_usual() {
        let data = "iVBORw0KGgo".repeat(4096);
        let nothing = Arc::new(Nothing);
        let needs = Needs {
            rows: Arc::new(OnePicture { rev: watch::channel(Revision::ZERO).0, data: data.clone() }),
            pieces: nothing.clone(),
            devices: nothing.clone(),
            commands: nothing,
        };
        let config = Config::default();
        assert!(config.packing.deflate_over < data.len(), "the usual packing would deflate it");
        let feed = Feed::start(config, needs).await.unwrap();
        let member = MemberId::parse("mem_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap();
        let file = |req, path: &str| GetRequest { req, what: Wanted::File { node: None, place: None, project: None, path: path.into(), offset: 0, length: None, thread: None } };

        let binary = read_rows(&feed.inner, 0, &member, file(1, "~/a.bin")).await;
        assert_eq!(binary[1] & FLAG_DEFLATE, 0, "a base64 piece goes plain");
        match decode::<FeedFrame>(&binary, 64 << 20).unwrap() {
            FeedFrame::Files(got) => {
                let piece = got.piece.expect("a piece");
                assert_eq!((got.req, piece.base64.as_deref() == Some(data.as_str()), piece.text.is_none()), (1, true, true));
            }
            other => panic!("not a files frame: {other:?}"),
        }

        let text = read_rows(&feed.inner, 0, &member, file(2, "~/a.txt")).await;
        assert_ne!(text[1] & FLAG_DEFLATE, 0, "a text piece is deflated as before");
        match decode::<FeedFrame>(&text, 64 << 20).unwrap() {
            FeedFrame::Files(got) => assert_eq!((got.req, got.piece.and_then(|p| p.text).as_deref() == Some(data.as_str())), (2, true)),
            other => panic!("not a files frame: {other:?}"),
        }

        let folder = read_rows(&feed.inner, 0, &member, GetRequest { req: 3, what: Wanted::Folder { node: None, place: None, project: None, path: "~".into(), after: None, limit: None } }).await;
        assert_ne!(folder[1] & FLAG_DEFLATE, 0, "a folder page is deflated as before");
        assert!(matches!(decode::<FeedFrame>(&folder, 64 << 20).unwrap(), FeedFrame::Files(FilesGot { req: 3, page: Some(_), .. })));
        feed.stop();
    }
}

#[cfg(test)]
mod store_split_tests {
    use super::*;
    use pill_proto::RowKind;

    fn put(kind: RowKind, json: serde_json::Value) -> Change {
        Change::Put { row: AnyRow::from_json(kind, &json.to_string()).unwrap() }
    }

    fn gone(kind: RowKind, id: &str, rev: u64) -> Change {
        Change::Gone { row: RowRef::new(kind, id), rev: Revision(rev) }
    }

    fn core(rev: u64) -> Change {
        put(RowKind::IntegrationConnection, serde_json::json!({ "id": format!("icn_01ARZ3NDEKTSV4RRFFQ69G5F{rev:02}"), "integration_id": "github", "default_node_id": "nod_01ARZ3NDEKTSV4RRFFQ69G5F01", "proxy_allowed": false, "created_at": 1, "updated_at": 1, "rev": rev, "created_rev": rev }))
    }

    fn open(rev: u64) -> Change {
        put(RowKind::IntegrationAccessRequest, serde_json::json!({ "id": format!("irq_01ARZ3NDEKTSV4RRFFQ69G5F{rev:02}"), "thread": "thr_01ARZ3NDEKTSV4RRFFQ69G5F01", "place": { "kind": "home" }, "integration_id": "github", "requested_tier": "standard", "asked_tier": "standard", "reason": "to list pull requests", "created_at": 1, "rev": rev, "created_rev": rev }))
    }

    fn thread(rev: u64) -> Change {
        put(RowKind::Thread, serde_json::json!({ "id": format!("thr_01ARZ3NDEKTSV4RRFFQ69G5F{rev:02}"), "state": "asleep", "origin": { "kind": "hub", "why": "work" }, "rev": rev, "created_rev": rev }))
    }

    /// One read of the record from the oldest revision among the
    /// collections, split so each holds only what changed after what the
    /// client has of it: puts and leavings alike, at the revision itself
    /// left out.
    #[test]
    fn a_read_from_the_oldest_revision_keeps_each_collection_to_what_changed_after_its_own() {
        let have = Have { core: Revision(30), open: Revision(20), threads: Revision(10) };
        let changes = vec![
            core(15), core(30), core(31), gone(RowKind::IntegrationConnection, "icn_01ARZ3NDEKTSV4RRFFQ69G5F99", 25), gone(RowKind::IntegrationConnection, "icn_01ARZ3NDEKTSV4RRFFQ69G5F98", 35),
            open(12), open(20), open(21), gone(RowKind::IntegrationAccessRequest, "irq_01ARZ3NDEKTSV4RRFFQ69G5F99", 18), gone(RowKind::IntegrationAccessRequest, "irq_01ARZ3NDEKTSV4RRFFQ69G5F98", 22),
            thread(10), thread(11), gone(RowKind::Thread, "thr_01ARZ3NDEKTSV4RRFFQ69G5F99", 9), gone(RowKind::Thread, "thr_01ARZ3NDEKTSV4RRFFQ69G5F98", 13),
        ];
        let all = [SyncCollection::Core, SyncCollection::Open, SyncCollection::Threads];
        let split = split_since(changes.clone(), &all, &have);
        let revs = |n: usize| split[n].iter().map(|change| (matches!(change, Change::Gone { .. }), change.rev().0)).collect::<Vec<_>>();
        assert_eq!(revs(index(SyncCollection::Core)), [(false, 31), (true, 35)]);
        assert_eq!(revs(index(SyncCollection::Open)), [(false, 21), (true, 22)]);
        assert_eq!(revs(index(SyncCollection::Threads)), [(false, 11), (true, 13)]);
        // A collection not asked for is never filled, whatever the record sent.
        let split = split_since(changes, &[SyncCollection::Open], &have);
        assert!(split[index(SyncCollection::Core)].is_empty() && split[index(SyncCollection::Threads)].is_empty());
        assert_eq!(split[index(SyncCollection::Open)].len(), 2);
    }
}

#[cfg(test)]
mod deliverables_unread_tests {
    use super::*;

    const FIRST: Duration = DELIVERABLES_UNREAD_FIRST;

    #[test]
    fn told_at_the_first_failure_then_ever_more_rarely_up_to_the_most() {
        let mut unread = DeliverablesUnread::default();
        let mut now = Instant::now();
        assert!(unread.failed(Revision(1), now), "the first at once");
        let mut waits = Vec::new();
        for n in 2..8 {
            let (wait, until) = unread.wait.unwrap();
            waits.push(wait.as_secs());
            assert!(!unread.failed(Revision(n), until - Duration::from_millis(1)), "not before the wait ends");
            now = until;
            assert!(unread.failed(Revision(n), now), "as it ends");
        }
        assert_eq!(waits, [2, 4, 8, 16, 30, 30]);
    }

    #[test]
    fn what_was_not_told_is_kept_from_its_first_change_and_due_as_the_wait_ends() {
        let mut unread = DeliverablesUnread::default();
        let now = Instant::now();
        assert!(unread.failed(Revision(4), now));
        assert_eq!((unread.from(Revision(5)), unread.due()), (Revision(5), None), "told: nothing waits");
        assert!(!unread.failed(unread.from(Revision(5)), now));
        assert!(!unread.failed(unread.from(Revision(9)), now));
        assert_eq!((unread.from(Revision(12)), unread.due()), (Revision(5), Some(now + FIRST)));
        assert!(unread.failed(unread.from(Revision(12)), now + FIRST));
        assert_eq!((unread.from(Revision(13)), unread.due()), (Revision(13), None));
        // Told another way (the record read whole): nothing waits, the wait goes on.
        assert!(!unread.failed(Revision(13), now + FIRST));
        unread.told();
        assert_eq!(unread.due(), None);
        assert!(!unread.failed(Revision(14), now + FIRST));
    }

    #[test]
    fn a_read_that_does_not_fail_starts_it_over() {
        let mut unread = DeliverablesUnread::default();
        let now = Instant::now();
        assert!(unread.failed(Revision(1), now));
        assert!(!unread.failed(Revision(2), now));
        unread = DeliverablesUnread::default();
        assert!(unread.failed(Revision(3), now), "at once again");
        assert_eq!(unread.wait, Some((FIRST, now + FIRST)));
    }
}

#[cfg(test)]
mod handshake_tests {
    use super::picture_tests::{Nothing, OnePicture};
    use super::*;

    #[test]
    fn a_revoke_is_noted_only_for_the_hellos_under_way_and_let_go_with_them() {
        let mut conns = Conns::default();
        conns.note_revoke("dev_a", "early");
        assert!(conns.recent_revokes.is_empty(), "no hello to note it for");

        let first = conns.begin_handshake();
        conns.note_revoke("dev_a", "one");
        let second = conns.begin_handshake();
        conns.note_revoke("dev_b", "two");
        let third = conns.begin_handshake();
        assert_eq!(conns.end_handshake(third, Some("dev_b")), None, "revoked before it began");
        assert_eq!(conns.recent_revokes.len(), 2, "the first may still need both");
        assert_eq!(conns.end_handshake(first, Some("dev_a")), Some("one".into()));
        assert_eq!(conns.recent_revokes.keys().collect::<Vec<_>>(), ["dev_b"], "the second began after the other");
        // The last word of several is the one told.
        conns.note_revoke("dev_b", "three");
        assert_eq!(conns.end_handshake(second, Some("dev_b")), Some("three".into()));
        assert!(conns.handshakes.is_empty() && conns.recent_revokes.is_empty());
        assert_eq!(conns.end_handshake(second, Some("dev_b")), None, "over once");
    }

    /// Read no further than a hello until it is let in: a device revoked as
    /// it is looked up, which the look-up still says is paired, never is.
    #[tokio::test]
    async fn a_line_is_read_past_its_hello_only_once_it_is_let_in() {
        struct Door(std::sync::OnceLock<Feed>);
        impl crate::needs::Devices for Door {
            fn who(&self, token: String) -> crate::needs::Fut<'_, Result<Option<crate::needs::Who>, String>> {
                Box::pin(async move {
                    if token == "revoked" {
                        self.0.get().unwrap().revoke("dev_revoked", "signed out");
                    }
                    Ok(Some(crate::needs::Who { member: MemberId::parse("mem_01JD0000000000000000000011").unwrap(), device: Some(format!("dev_{token}")) }))
                })
            }
        }
        struct Watched(DirectHear, Arc<std::sync::atomic::AtomicBool>);
        impl Hear for Watched {
            fn next(&mut self) -> impl Future<Output = Heard> + Send {
                self.0.next()
            }
            fn known(&mut self) {
                self.1.store(true, Ordering::SeqCst);
                self.0.known();
            }
            fn ending(&mut self, code: u16, reason: &str) {
                self.0.ending(code, reason);
            }
        }
        let (door, nothing) = (Arc::new(Door(std::sync::OnceLock::new())), Arc::new(Nothing));
        let rows = Arc::new(OnePicture { rev: watch::channel(Revision::ZERO).0, data: String::new() });
        let feed = Feed::start(Config::default(), Needs { rows, pieces: nothing.clone(), devices: door.clone(), commands: nothing }).await.unwrap();
        assert!(door.0.set(feed.clone()).is_ok());
        for (token, let_in) in [("revoked", false), ("paired", true)] {
            let (DirectLine { say, hear }, to, mut from) = DirectLine::new(128 << 10);
            let known = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let task = tokio::spawn(serve(feed.inner.clone(), say, Watched(hear, known.clone()), None));
            to.send(encode(&ClientFrame::Hello(Hello { token: token.into(), ..Hello::default() }), Packing::default()).to_vec()).await.unwrap();
            let first = tokio::time::timeout(Duration::from_secs(20), from.recv()).await.expect("in time");
            let Some(DirectMessage::Binary(first)) = first else { panic!("{token}: {first:?}") };
            let first: FeedFrame = crate::codec::decode(&first, 1 << 20).unwrap();
            assert_eq!(matches!(first, FeedFrame::Welcome(_)), let_in, "{token}: {first:?}");
            drop((to, from));
            tokio::time::timeout(Duration::from_secs(20), task).await.expect("in time").unwrap();
            assert_eq!(known.load(Ordering::SeqCst), let_in, "{token}");
        }
        feed.stop();
    }

    #[tokio::test]
    async fn a_hello_whose_task_is_aborted_is_over_and_one_that_is_told_no_device_too() {
        /// A look-up that never ends for one token; any other is nobody's.
        struct Slow(tokio::sync::Notify);
        impl crate::needs::Devices for Slow {
            fn who(&self, token: String) -> crate::needs::Fut<'_, Result<Option<crate::needs::Who>, String>> {
                Box::pin(async move {
                    if token == "slow" {
                        self.0.notify_one();
                        std::future::pending::<()>().await;
                    }
                    Ok(None)
                })
            }
        }
        let (slow, nothing) = (Arc::new(Slow(tokio::sync::Notify::new())), Arc::new(Nothing));
        let rows = Arc::new(OnePicture { rev: watch::channel(Revision::ZERO).0, data: String::new() });
        let feed = Feed::start(Config::default(), Needs { rows, pieces: nothing.clone(), devices: slow.clone(), commands: nothing }).await.unwrap();
        let dial = |token: &str| {
            let hello = encode(&ClientFrame::Hello(Hello { token: token.into(), ..Hello::default() }), Packing::default());
            let (near, far) = tokio::io::duplex(64 << 10);
            let serving = feed.clone();
            let task = tokio::spawn(async move { serving.serve(far).await });
            async move {
                let (mut socket, _) = tokio_tungstenite::client_async("ws://hub/", near).await.unwrap();
                socket.send(Message::Binary(hello.to_vec())).await.unwrap();
                (socket, task)
            }
        };
        let noted = || {
            let conns = locked(&feed.inner.conns);
            (conns.handshakes.len(), conns.recent_revokes.len())
        };

        let (_socket, task) = dial("slow").await;
        slow.0.notified().await;
        assert_eq!(feed.revoke("dev_slow", "signed out"), 0);
        assert_eq!(noted(), (1, 1));
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        assert_eq!(noted(), (0, 0));

        let (mut socket, task) = dial("nobody").await;
        while let Some(Ok(_)) = socket.next().await {}
        task.await.unwrap();
        assert_eq!(noted(), (0, 0));
        feed.stop();
    }
}

#[cfg(test)]
mod direct_line_tests {
    use super::picture_tests::{Nothing, OnePicture};
    use super::*;
    use crate::codec::decode;
    use std::sync::atomic::AtomicBool;

    /// As much as the hub's bridge gives a line.
    const BYTES: usize = 128 << 10;

    /// One token is a paired device's; any other is nobody's.
    struct OneDevice;
    impl crate::needs::Devices for OneDevice {
        fn who(&self, token: String) -> crate::needs::Fut<'_, Result<Option<crate::needs::Who>, String>> {
            Box::pin(async move { Ok((token == "good").then(|| crate::needs::Who { member: MemberId::parse("mem_01JD0000000000000000000011").unwrap(), device: Some("dev_one".into()) })) })
        }
    }

    async fn feed(config: Config) -> Feed {
        let nothing = Arc::new(Nothing);
        let rows = Arc::new(OnePicture { rev: watch::channel(Revision::ZERO).0, data: "x".repeat(8 << 10) });
        Feed::start(config, Needs { rows, pieces: nothing.clone(), devices: Arc::new(OneDevice), commands: nothing }).await.unwrap()
    }

    /// Says how a line's place among those not known was let go of.
    struct Place(Arc<AtomicBool>, Arc<AtomicBool>);
    impl Held for Place {
        fn let_in(self: Box<Self>) -> bool {
            self.0.store(true, Ordering::Relaxed);
            true
        }
    }
    impl Drop for Place {
        fn drop(&mut self) {
            self.1.store(true, Ordering::Relaxed);
        }
    }

    struct Dialled {
        to: ToFeed,
        from: FromFeed,
        task: tokio::task::JoinHandle<()>,
        let_in: Arc<AtomicBool>,
        let_go: Arc<AtomicBool>,
    }

    fn dial(feed: &Feed) -> Dialled {
        let (line, to, from) = DirectLine::new(BYTES);
        let (let_in, let_go) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (serving, place) = (feed.clone(), Place(let_in.clone(), let_go.clone()));
        let task = tokio::spawn(async move { serving.serve_channel(line, Some(Box::new(place))).await });
        Dialled { to, from, task, let_in, let_go }
    }

    fn message(frame: &ClientFrame) -> Vec<u8> {
        encode(frame, Packing::default()).to_vec()
    }

    fn hello(token: &str) -> Vec<u8> {
        message(&ClientFrame::Hello(Hello { token: token.into(), ..Hello::default() }))
    }

    async fn soon<T>(what: impl Future<Output = T>) -> T {
        tokio::time::timeout(Duration::from_secs(20), what).await.expect("in time")
    }

    fn read(message: DirectMessage) -> FeedFrame {
        match message {
            DirectMessage::Binary(bytes) => decode(&bytes, 64 << 20).unwrap(),
            DirectMessage::Close(code, reason) => panic!("closed: {code} {reason}"),
        }
    }

    /// Everything until the line is over: the frames, and its close.
    async fn rest(from: &mut FromFeed) -> (Vec<FeedFrame>, Option<(u16, String)>) {
        let (mut frames, mut close) = (Vec::new(), None);
        while let Some(message) = soon(from.recv()).await {
            assert_eq!(close, None, "nothing after its close");
            match message {
                DirectMessage::Close(code, reason) => close = Some((code, reason)),
                frame => frames.push(read(frame)),
            }
        }
        (frames, close)
    }

    async fn welcomed(feed: &Feed) -> Dialled {
        let mut line = dial(feed);
        line.to.send(hello("good")).await.unwrap();
        assert!(matches!(read(soon(line.from.recv()).await.unwrap()), FeedFrame::Welcome(_)));
        line
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_paired_device_is_welcomed_let_in_and_told_4001_as_it_is_signed_out() {
        let feed = feed(Config::default()).await;
        let mut line = welcomed(&feed).await;
        assert!(line.let_in.load(Ordering::Relaxed) && line.let_go.load(Ordering::Relaxed), "its place given up as it is known");
        line.to.send(message(&ClientFrame::Ping(pill_proto::client::Ping { n: 7 }))).await.unwrap();
        loop {
            if let FeedFrame::Pong(pong) = read(soon(line.from.recv()).await.unwrap()) {
                assert_eq!(pong.n, 7);
                break;
            }
        }
        assert_eq!(feed.revoke("dev_one", "signed out"), 1);
        let (frames, close) = rest(&mut line.from).await;
        assert!(matches!(frames.last(), Some(FeedFrame::Bye(Bye { why: ByeWhy::Token, .. }))), "{frames:?}");
        assert_eq!(close, Some((4001, "signed out".into())));
        soon(line.to.ended()).await;
        soon(line.task).await.unwrap();
        assert_eq!(line.to.send(vec![1]).await, Err(LineEnded));
        assert_eq!(feed.stats().connected, 0);
        feed.stop();
    }

    /// A line given its catch-up once what it was to send was decided, as an
    /// answer read from the copy before that is packed still.
    async fn caught_up_as_an_answer_is_packed(feed: &Feed) -> (Arc<Conn>, crate::conn::HeldRows, tokio::task::JoinHandle<()>) {
        let limits = Limits { frames: 64, bytes: 1 << 20, held: 16, low: 1 << 20 };
        let conn = Arc::new(Conn::new(1, MemberId::parse("mem_01JD0000000000000000000011").unwrap(), None, limits));
        let held = conn.hold_rows(1).unwrap();
        let task = tokio::spawn(catch_up(feed.inner.clone(), conn.clone(), Have::default(), false, None, None));
        let early = tokio::time::timeout(Duration::from_millis(300), conn.next(64, 1 << 20)).await;
        let early = early.map(|sent| sent.map(|sent| sent.into_iter().map(|entry| entry.kind).collect::<Vec<_>>()));
        assert!(early.is_err(), "it went ahead of the answer: {early:?}");
        // Another of the feed's tasks may have the copy for a moment.
        soon(async {
            while feed.inner.mirror.try_lock().is_err() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await;
        assert!(!task.is_finished(), "it waits, and keeps nobody from the copy meanwhile");
        (conn, held, task)
    }

    /// A catch-up never goes ahead of an answer read from the copy before
    /// it, which the client would then refuse as older than what it has.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_catch_up_waits_for_an_answer_being_packed() {
        let feed = feed(Config::default()).await;
        let (conn, held, task) = caught_up_as_an_answer_is_packed(&feed).await;
        assert!(conn.try_push_kept(Bytes::from_static(b"a page")));
        drop(held);
        soon(task).await.unwrap();
        let mut sent = Vec::new();
        while !matches!(sent.last(), Some(Entry { kind: Kind::CaughtUp, .. })) {
            sent.extend(soon(conn.next(64, 1 << 20)).await.expect("the line is open"));
        }
        assert_eq!(&sent[0].bytes[..], b"a page");
        assert!(sent.len() > 1, "then the catch-up");

        // A line that ends meanwhile is waited for no more.
        let (conn, _held, task) = caught_up_as_an_answer_is_packed(&feed).await;
        conn.close();
        soon(task).await.unwrap();
        feed.stop();
    }

    /// Takes a proof signed `good:<its challenge>`, each challenge its own.
    struct Proves(AtomicU64);
    impl crate::needs::Devices for Proves {
        fn who(&self, _: String) -> crate::needs::Fut<'_, Result<Option<crate::needs::Who>, String>> {
            Box::pin(async { Ok(None) })
        }
        fn challenge(&self) -> Option<String> {
            Some(format!("n{}", self.0.fetch_add(1, Ordering::Relaxed)))
        }
        fn who_proved(&self, proof: pill_proto::client::DeviceProof, nonce: String) -> crate::needs::Fut<'_, Result<Option<crate::needs::Who>, String>> {
            Box::pin(async move { Ok((proof.sig == format!("good:{nonce}")).then(|| crate::needs::Who { member: MemberId::parse("mem_01JD0000000000000000000011").unwrap(), device: Some(proof.device) })) })
        }
    }

    fn proof(sig: &str) -> Vec<u8> {
        message(&ClientFrame::Hello(Hello { proof: Some(pill_proto::client::DeviceProof { device: "dev_one".into(), key: "k".into(), sig: sig.into() }), ..Hello::default() }))
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_device_that_signs_its_own_lines_challenge_is_welcomed_and_no_other_proof_is() {
        let nothing = Arc::new(Nothing);
        let rows = Arc::new(OnePicture { rev: watch::channel(Revision::ZERO).0, data: String::new() });
        let feed = Feed::start(Config::default(), Needs { rows, pieces: nothing.clone(), devices: Arc::new(Proves(AtomicU64::new(0))), commands: nothing }).await.unwrap();
        let challenged = || async {
            let mut line = dial(&feed);
            line.to.send(message(&ClientFrame::DeviceProve)).await.unwrap();
            let FeedFrame::DeviceChallenge(said) = read(soon(line.from.recv()).await.unwrap()) else { panic!("a challenge") };
            (line, said.nonce)
        };
        let (mut line, nonce) = challenged().await;
        assert!(!line.let_in.load(Ordering::Relaxed), "a challenge makes nobody known");
        line.to.send(proof(&format!("good:{nonce}"))).await.unwrap();
        assert!(matches!(read(soon(line.from.recv()).await.unwrap()), FeedFrame::Welcome(Welcome { device: Some(device), .. }) if device == "dev_one"));

        // Another line's challenge, signed well, is no use on this one.
        let (mut line, _) = challenged().await;
        line.to.send(proof(&format!("good:{nonce}"))).await.unwrap();
        assert!(matches!(rest(&mut line.from).await.1, Some((4001, _))));
        // Nor is a proof with no challenge asked for, nor a second challenge.
        let mut line = dial(&feed);
        line.to.send(proof("good:n0")).await.unwrap();
        let (frames, _) = rest(&mut line.from).await;
        assert!(matches!(frames.last(), Some(FeedFrame::Bye(Bye { why: ByeWhy::Hello, .. }))), "{frames:?}");
        // Nothing but a hello answers one: no pairing, and no secret form.
        let pair = ClientFrame::Pair(pill_proto::client::Pair { token: "t".into(), name: "A browser".into(), hub_key: None, os: None, client: None });
        let form = ClientFrame::SecretIntake(pill_proto::vault::SecretIntake::GetSpec { token: "sit_0123456789abcdef".into(), hub_key: None });
        for other in [ClientFrame::DeviceProve, pair, form, ClientFrame::Ping(pill_proto::client::Ping { n: 1 })] {
            let (mut line, _) = challenged().await;
            line.to.send(message(&other)).await.unwrap();
            let (frames, _) = rest(&mut line.from).await;
            assert!(matches!(&frames[..], [FeedFrame::Bye(Bye { why: ByeWhy::Hello, .. })]), "{other:?}: {frames:?}");
            assert!(!line.let_in.load(Ordering::Relaxed));
        }
        feed.stop();
    }

    /// Tells the screen it waits, then pairs it once `approved`.
    struct Approves(tokio::sync::Notify);
    impl crate::needs::Devices for Approves {
        fn who(&self, _: String) -> crate::needs::Fut<'_, Result<Option<crate::needs::Who>, String>> {
            Box::pin(async { Ok(None) })
        }
        fn pair(&self, _: pill_proto::client::Pair, waits: crate::needs::PairWaits) -> crate::needs::Fut<'_, Result<pill_proto::client::Paired, String>> {
            Box::pin(async move {
                waits.say(pill_proto::client::PairWaiting { request: pill_proto::PairingId::parse("prq_01JD0000000000000000000012").unwrap(), expires_at: 1 });
                self.0.notified().await;
                Ok(pill_proto::client::Paired { device: pill_proto::DeviceId::parse("dev_01JD0000000000000000000013").unwrap(), member: MemberId::parse("mem_01JD0000000000000000000011").unwrap(), token: "its-token".into(), hub_key: "k".into(), hardens: false })
            })
        }
    }

    /// A screen's close that is here as its approval is: the screen is gone,
    /// and the pairing is dropped with no token given, every time. On one
    /// thread, so both are ready by the time the line looks.
    #[tokio::test]
    async fn a_screen_that_closed_as_it_was_approved_is_given_no_token() {
        let nothing = Arc::new(Nothing);
        let rows = Arc::new(OnePicture { rev: watch::channel(Revision::ZERO).0, data: String::new() });
        let devices = Arc::new(Approves(tokio::sync::Notify::new()));
        let feed = Feed::start(Config::default(), Needs { rows, pieces: nothing.clone(), devices: devices.clone(), commands: nothing }).await.unwrap();
        let pair = message(&ClientFrame::Pair(pill_proto::client::Pair { token: "t".into(), name: "A browser".into(), hub_key: None, os: None, client: None }));
        for stays in [true].into_iter().chain([false; 24]) {
            let Dialled { to, mut from, task, .. } = dial(&feed);
            to.send(pair.clone()).await.unwrap();
            assert!(matches!(read(soon(from.recv()).await.unwrap()), FeedFrame::PairWaiting(_)));
            devices.0.notify_waiters();
            let to = stays.then_some(to);
            let (frames, _) = rest(&mut from).await;
            assert_eq!(frames.iter().any(|frame| matches!(frame, FeedFrame::Paired(_))), stays, "{frames:?}");
            soon(task).await.unwrap();
            drop(to);
        }
        feed.stop();
    }

    /// What an app from before keeps no token of its own says, where the
    /// browser it runs in was moved off its token by a newer one: read as a
    /// hello, and answered as any device that is not paired.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hello_with_an_empty_token_is_told_it_is_not_paired_and_not_that_it_does_not_read() {
        let feed = feed(Config::default()).await;
        let mut line = dial(&feed);
        line.to.send(hello("")).await.unwrap();
        let (frames, close) = rest(&mut line.from).await;
        assert!(matches!(frames.last(), Some(FeedFrame::Bye(Bye { why: ByeWhy::Token, .. }))), "{frames:?}");
        assert!(matches!(close, Some((4001, _))));
        feed.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_hub_that_takes_no_proofs_says_so_and_closes() {
        let feed = feed(Config::default()).await;
        let mut line = dial(&feed);
        line.to.send(message(&ClientFrame::DeviceProve)).await.unwrap();
        let (frames, _) = rest(&mut line.from).await;
        assert!(matches!(frames.last(), Some(FeedFrame::Bye(Bye { why: ByeWhy::Protocol, .. }))), "{frames:?}");
        feed.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_token_that_is_nobodys_is_refused_with_4001_and_its_place_goes_with_it() {
        let feed = feed(Config::default()).await;
        let mut line = dial(&feed);
        line.to.send(hello("bad")).await.unwrap();
        let (frames, close) = rest(&mut line.from).await;
        assert!(matches!(frames.as_slice(), [FeedFrame::Bye(Bye { why: ByeWhy::Token, .. })]), "{frames:?}");
        assert_eq!(close.unwrap().0, 4001);
        soon(line.task).await.unwrap();
        assert!(!line.let_in.load(Ordering::Relaxed) && line.let_go.load(Ordering::Relaxed));
        feed.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_line_that_says_nothing_is_closed_at_the_hellos_time() {
        let feed = feed(Config { hello_within: Duration::from_millis(100), ..Config::default() }).await;
        let mut line = dial(&feed);
        let (_, close) = rest(&mut line.from).await;
        assert_eq!(close, Some((1008, "no hello came in time".into())));
        assert!(line.let_go.load(Ordering::Relaxed));
        feed.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_is_taken_is_bounded_before_a_line_is_known_and_after() {
        let feed = feed(Config { hello_most: 4 << 10, inbound_most: 256 << 10, ..Config::default() }).await;
        // More than a hello is: told so.
        let mut line = dial(&feed);
        line.to.send(vec![1; (4 << 10) + 1]).await.unwrap();
        assert_eq!(rest(&mut line.from).await.1, Some((1008, "a hello is small".into())));
        // More than anyone unknown may send in all: not even answered.
        let mut line = dial(&feed);
        line.to.send(vec![1; (4 << 10) + HANDSHAKE_MOST + 1]).await.unwrap();
        let (frames, close) = rest(&mut line.from).await;
        assert!(frames.is_empty() && close.is_none(), "{frames:?} {close:?}");
        // Known, it may send that much; and more than any message is ends it.
        let mut line = welcomed(&feed).await;
        let ping = |pad: usize| {
            let mut frame = message(&ClientFrame::Ping(pill_proto::client::Ping { n: 9 }));
            frame.extend(std::iter::repeat_n(b' ', pad));
            frame
        };
        line.to.send(ping(200 << 10)).await.unwrap();
        while !matches!(read(soon(line.from.recv()).await.unwrap()), FeedFrame::Pong(_)) {}
        line.to.send(ping(256 << 10)).await.unwrap();
        assert!(!rest(&mut line.from).await.0.iter().any(|frame| matches!(frame, FeedFrame::Pong(_))));
        soon(line.task).await.unwrap();
        feed.stop();
    }

    /// The bytes one end sends in all are counted over messages too, as a
    /// socket's are, until it is known.
    #[tokio::test]
    async fn an_unknown_lines_messages_are_counted_together() {
        let (mut line, to, _from) = DirectLine::new(BYTES);
        line.hear.unknown = Some(10);
        for _ in 0..3 {
            to.send(vec![0; 4]).await.unwrap();
        }
        assert!(line.recv().await.is_some() && line.recv().await.is_some());
        assert_eq!(line.recv().await, None, "the twelfth byte");
        line.hear.known();
        to.send(vec![0; 4 << 10]).await.unwrap();
        assert!(line.recv().await.is_some());
    }

    #[tokio::test]
    async fn empty_messages_of_an_unknown_line_are_counted_too() {
        let (mut line, to, _from) = DirectLine::new(BYTES);
        line.hear.unknown = Some(3);
        for _ in 0..4 {
            to.send(Vec::new()).await.unwrap();
        }
        for _ in 0..3 {
            assert_eq!(line.recv().await, Some(Vec::new()));
        }
        assert_eq!(line.recv().await, None, "the fourth");
    }

    #[tokio::test]
    async fn a_line_larger_than_a_semaphore_holds_is_held_to_what_it_does() {
        let (mut line, _to, mut from) = DirectLine::new(usize::MAX);
        line.send(vec![1u8; 10]).await.unwrap();
        assert!(from.recv().await.is_some());
    }

    /// Why a line ends is told where its writer gave up just before: no
    /// goodbye is taken then.
    #[tokio::test]
    async fn why_a_line_ends_is_told_though_its_writer_has_just_given_up() {
        let conn = Conn::new(1, MemberId::parse("mem_01JD0000000000000000000011").unwrap(), None, Limits { frames: 16, bytes: 1 << 20, held: 16, low: 0 });
        let (line, _to, mut from) = DirectLine::new(BYTES);
        let DirectLine { mut say, mut hear } = line;
        assert!(say.frame(Bytes::from_static(b"waiting")).await.is_ok());
        // As the writer ends.
        conn.close();
        drop(say);
        soon(say_bye(&conn, &mut hear, Bytes::from_static(b"bye"), 4001, "signed out".into())).await;
        assert_eq!(from.recv().await, Some(DirectMessage::Binary(Bytes::from_static(b"waiting"))));
        assert_eq!(from.recv().await, Some(DirectMessage::Close(4001, "signed out".into())));
        assert_eq!(from.recv().await, None, "once");
    }

    /// And where it gives up just after: the line is told before the goodbye
    /// is queued, so there is no moment in between with nothing said.
    #[tokio::test]
    async fn why_a_line_ends_is_told_before_its_goodbye_is_queued() {
        struct Asked(Arc<Conn>, Option<bool>);
        impl Hear for Asked {
            async fn next(&mut self) -> Heard {
                Heard::Closed
            }
            fn known(&mut self) {}
            fn ending(&mut self, _code: u16, _reason: &str) {
                self.1 = Some(self.0.lock().ending);
            }
        }
        let conn = Arc::new(Conn::new(1, MemberId::parse("mem_01JD0000000000000000000011").unwrap(), None, Limits { frames: 16, bytes: 1 << 20, held: 16, low: 0 }));
        let mut hear = Asked(conn.clone(), None);
        conn.writer_ended();
        soon(say_bye(&conn, &mut hear, Bytes::from_static(b"bye"), 4001, "signed out".into())).await;
        assert_eq!(hear.1, Some(false), "told, and nothing queued yet");
        assert!(conn.lock().ending, "then queued");
    }

    #[tokio::test]
    async fn a_messages_bytes_are_handed_over_never_copied() {
        let (mut line, to, mut from) = DirectLine::new(BYTES);
        let up = vec![1u8; 9_000];
        let at = up.as_ptr();
        to.send(up).await.unwrap();
        let got = line.recv().await.unwrap();
        assert_eq!(got.as_ptr(), at);
        let down = Bytes::from(vec![2u8; 9_000]);
        line.send(down.clone()).await.unwrap();
        match from.recv().await {
            Some(DirectMessage::Binary(got)) => assert_eq!(got.as_ptr(), down.as_ptr()),
            other => panic!("{other:?}"),
        }
    }

    /// Many lines at once whose other ends take nothing: each holds no more
    /// than its bound, either way, and one with nothing waiting holds nothing.
    /// 64 of them hold no more than one line's 8 MiB pipe did.
    #[tokio::test]
    async fn sixty_four_lines_nobody_reads_hold_no_more_than_their_bounds() {
        /// Whether `sending` goes through at once: with no room it waits.
        fn at_once(sending: impl Future<Output = Result<(), LineEnded>>) -> bool {
            // Unconstrained: a wait here is for room, never tokio's own turn-taking.
            futures_util::FutureExt::now_or_never(tokio::task::unconstrained(sending)).is_some()
        }
        const LINES: usize = 64;
        for len in [1usize, 700, 16 << 10, 100 << 10] {
            let mut held = 0;
            let mut lines = Vec::new();
            for _ in 0..LINES {
                let (mut line, to, from) = DirectLine::new(BYTES);
                assert_eq!((line.say.room.free.available_permits(), to.room.free.available_permits()), (BYTES, BYTES), "an idle line holds nothing");
                let mut down = 0;
                while at_once(line.send(vec![0u8; len])) {
                    down += len;
                }
                let mut up = 0;
                while at_once(to.send(vec![0u8; len])) {
                    up += len;
                }
                let most = BYTES / (len + DIRECT_MESSAGE_COST) * len;
                assert_eq!((down, up), (most, most), "{len}: filled to its bound, no further");
                held += down;
                lines.push((line, to, from));
            }
            assert!(held <= 8 << 20, "{len}: {held}");
        }
    }

    #[tokio::test]
    async fn a_sender_waits_for_room_and_one_larger_than_all_of_it_goes_alone() {
        let (mut line, _to, mut from) = DirectLine::new(BYTES);
        line.send(vec![1u8; 2 * BYTES]).await.unwrap();
        let sending = tokio::spawn(async move {
            line.send(vec![2u8; 10]).await.unwrap();
            line
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!sending.is_finished(), "no room beside it");
        assert!(matches!(from.recv().await, Some(DirectMessage::Binary(bytes)) if bytes.len() == 2 * BYTES));
        let mut line = soon(sending).await.unwrap();
        assert!(matches!(from.recv().await, Some(DirectMessage::Binary(bytes)) if bytes.len() == 10));
        // One waiting for room as the other end goes is told, not left.
        line.send(vec![3u8; 2 * BYTES]).await.unwrap();
        let sending = tokio::spawn(async move { line.send(vec![4u8; 10]).await });
        drop(from);
        assert_eq!(soon(sending).await.unwrap(), Err(LineEnded));
    }

    /// Quick enough to see a quiet line asked after, and let go of.
    fn quick() -> Config {
        Config { warm_every: Duration::from_millis(20), ping_every: Duration::from_millis(100), silent_most: Duration::from_millis(1_500), ..Config::default() }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_quiet_line_stays_while_its_other_end_takes_what_it_is_sent_and_no_longer() {
        let feed = feed(quick()).await;
        let mut line = welcomed(&feed).await;
        // Taken for longer than a silent line is kept: it is never let go of.
        let until = tokio::time::Instant::now() + Duration::from_secs(4);
        while let Ok(message) = tokio::time::timeout_at(until, line.from.recv()).await {
            read(message.expect("still open"));
        }
        assert_eq!(feed.stats().connected, 1);
        // Taken no more: let go of as a silent socket is.
        soon(line.to.ended()).await;
        assert_eq!(rest(&mut line.from).await.1, Some((1000, "nothing was heard from the client".into())));
        feed.stop();
    }

    /// A line whose other end takes nothing, all its room used: its writer is
    /// held up, it falls behind as a stalled socket does, and why it ends is
    /// still told, after what was waiting.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_line_held_up_is_stalled_and_its_close_is_told_behind_what_waits() {
        let feed = feed(Config { stall: Duration::from_millis(100), ..Config::default() }).await;
        let mut line = welcomed(&feed).await;
        let picture = |req| message(&ClientFrame::Get(GetRequest { req, what: Wanted::Picture { at: "sha256:kept".into() } }));
        for req in 1..=60 {
            line.to.send(picture(req)).await.unwrap();
        }
        soon(async {
            while feed.stats().stalls == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        assert_eq!(feed.revoke("dev_one", "signed out"), 1);
        // The goodbye had no room and its time ran out: the feed is done.
        soon(line.to.ended()).await;
        soon(line.task).await.unwrap();
        let (frames, close) = rest(&mut line.from).await;
        assert!(frames.iter().any(|frame| matches!(frame, FeedFrame::PictureRead(_))) && frames.len() < 60, "{} frames", frames.len());
        assert!(!frames.iter().any(|frame| matches!(frame, FeedFrame::Bye(_))), "it never left");
        assert_eq!(close, Some((4001, "signed out".into())));
        feed.stop();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_client_that_goes_ends_its_line_and_a_stop_is_told() {
        let feed = feed(Config::default()).await;
        let gone = welcomed(&feed).await;
        drop((gone.to, gone.from));
        soon(gone.task).await.unwrap();
        let mut line = welcomed(&feed).await;
        feed.stop();
        let (_, close) = rest(&mut line.from).await;
        assert_eq!(close, Some((1001, "the hub is stopping".into())));
    }
}

#[cfg(test)]
mod board_afresh {
    use super::*;

    /// A client told to read a board afresh is told so still where its queue
    /// is full and the board's frames are collapsed into one gap: those that
    /// came before, those that come after, and each time again.
    #[test]
    fn a_board_to_be_read_afresh_is_so_whatever_it_is_collapsed_with() {
        let project = ProjectId::parse("prj_01JD0000000000000000000001").unwrap();
        let push = |from: u64, to: u64, afresh: bool| BoardPush { bytes: Bytes::new(), gap: BoardGap { project: project.clone(), rev: Revision(to), from, to }, afresh };
        let told = |pushes: &[BoardPush]| {
            let conn = Conn::new(1, MemberId::parse("mem_01JD0000000000000000000011").unwrap(), None, Limits { frames: 1, bytes: 1 << 20, held: 16, low: 0 });
            let mut last = None;
            for push in pushes {
                conn.push_board(push.bytes.clone(), push.queued_from(), |oldest| {
                    let gap = push.collapsed(oldest);
                    last = Some((gap.from, gap.to));
                    Bytes::new()
                });
            }
            last
        };
        // Alone it is sent as it is, and frames of no lost record collapse
        // as ever: from the oldest.
        assert_eq!(told(&[push(6, 5, true)]), None);
        assert_eq!(told(&[push(3, 4, false), push(5, 9, false)]), Some((3, 9)));
        assert_eq!(told(&[push(6, 5, true), push(6, 8, false)]), Some((9, 8)));
        assert_eq!(told(&[push(3, 4, false), push(6, 5, true)]), Some((6, 5)));
        assert_eq!(told(&[push(6, 5, true), push(6, 8, false), push(9, 12, false)]), Some((13, 12)));
    }
}
