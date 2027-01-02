//! One client's line: what waits to be written to it, and what it has.
//!
//! Everything a client is sent goes through a queue with a bound. An
//! answer, a catch-up or a page a client asked for waits for room, which
//! holds up only whoever is answering that client. A batch of live changes
//! or a live piece never waits: when there is no room, or the socket has
//! taken nothing for a while, everything live that was waiting is dropped
//! and the client is marked as behind. Once it reads again it is sent one
//! catch-up from what it has, not the backlog.
//!
//! The queue and what the client has are under one lock, so "this was
//! queued" and "the client has it" can never disagree.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bytes::Bytes;
use pill_proto::client::{FeedFrame, LiveScreenHeld, LiveScreenReceived, LIVE_SCREENS_RECEIVED_MOST, LIVE_SCREEN_THREADS_MOST};
use pill_proto::{MemberId, Revision, ThreadId};
use tokio::sync::Notify;

use crate::codec::{Packing, PACK_INLINE_MOST};
use crate::mirror::Batch;

/// What a queued message is, which decides whether it may be dropped.
#[derive(Clone, Debug)]
pub(crate) enum Kind {
    /// It must arrive: an answer, a catch-up, a page.
    Kept,
    /// A board frame or gap from seq `from` on: bounded, collapsed into
    /// one gap when the client falls behind.
    Board { from: u64 },
    /// What changed among the deliverables watched: bounded, collapsed into
    /// one frame that says anything may have when there is no room.
    Deliverables,
    /// A batch of live changes to rows.
    Rows { from: Revision },
    /// Batches held behind a slow line's catch-up, to go as one frame: not
    /// packed yet. The writer packs them as it takes them, off the queue's
    /// lock ([`Conn::next`]), and they are [`Kind::Rows`] from then on.
    /// `size`: the JSON of their changes, which they count for meanwhile.
    /// The frame they become is smaller, but this is what they keep in
    /// memory. So a queue of them is full ([`Limits::bytes`]) sooner, and low
    /// enough for a catch-up ([`Limits::low`]) later, than their frames would
    /// make it: what finds no room stays held meanwhile.
    Run { from: Revision, batches: Run, size: usize },
    /// Live pieces of a thread. `after`: the last piece the client had
    /// before these.
    Pieces { thread: ThreadId, after: u64 },
    /// A live picture of the desktop a thread drives: only the last of a
    /// thread's waits, and it is dropped, never waited for, when there is
    /// no room.
    /// `slot`: the picture's source within the thread (empty for computer
    /// use, an integration session's id): only one of the same source is
    /// replaced. `picture`: the number of the picture it is; none for the
    /// address of a live view, which is small and never held back.
    Pip { thread: ThreadId, slot: String, picture: Option<u64> },
    /// What a live picture held back from the line shows, in words
    /// ([`Conn::hold_screen`]): only the last of a source waits, and one
    /// dropped is said again once there is room ([`State::settle_screens`]).
    ScreenHeld { thread: ThreadId, slot: String },
    /// The `caught_up` that ends a catch-up: kept as [`Kind::Kept`] is.
    /// Once it is written, the catch-up has left (`State::catch_up_unsent`).
    CaughtUp,
    /// A WebSocket ping, to learn whether the client is still there.
    Ping,
    /// The goodbye: the last frame on the line, then a WebSocket close
    /// with `code` and `reason`.
    Last { code: u16, reason: String },
    /// A standalone terminal's output to a line that watches it: kept as
    /// [`Kind::Kept`] is once queued, but queued only within the line's
    /// terminal budget ([`TERMINAL_FRAMES_MOST`], [`TERMINAL_BYTES_MOST`]),
    /// so a chatty terminal is told it lagged long before it fills the
    /// queue the line's other sync shares.
    Terminal,
}

/// Batches that follow on from one another ([`Kind::Run`]), kept whole: also
/// the rows only other members are given, which [`Batch::size_for`] leaves
/// out. Those are drafts alone, every line shares the one batch, and a run
/// has no more batches than were held ([`Limits::held`]).
#[derive(Clone)]
pub(crate) struct Run(Vec<Arc<Batch>>);

impl std::fmt::Debug for Run {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} batches", self.0.len())
    }
}

/// How a push that waits for room went ([`Conn::push_terminal_wait`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Queued {
    Sent,
    /// Its sender no longer wanted it: nothing queued.
    Withdrawn,
    /// The line ended first: nothing queued.
    Ended,
}

/// The most terminal output frames one line holds queued
/// ([`Kind::Terminal`]): well below its whole queue's bound.
pub const TERMINAL_FRAMES_MOST: usize = 256;
/// The most terminal output bytes one line holds queued.
pub const TERMINAL_BYTES_MOST: usize = 2 * 1024 * 1024;

pub(crate) struct Entry {
    pub bytes: Bytes,
    pub kind: Kind,
    /// When the piece in it reached the feed.
    pub born: Option<Instant>,
}

impl Entry {
    /// What it counts for in the queue's bytes.
    fn size(&self) -> usize {
        match &self.kind {
            Kind::Run { size, .. } => *size,
            _ => self.bytes.len(),
        }
    }

    /// Packs batches queued unpacked ([`Kind::Run`]); any other is left as
    /// it is. Never called with the queue locked.
    fn pack(&mut self, member: &MemberId, with_counts: bool, packing: Option<Packing>) {
        let Kind::Run { from, batches, .. } = &self.kind else { return };
        // None only of no batch, and a run has one at least.
        if let Some(bytes) = Batch::merged(&batches.0, member, with_counts, packing, MERGED_HARD_MOST, usize::MAX) {
            self.bytes = bytes;
            self.kind = Kind::Rows { from: *from };
        }
    }
}

/// Where a client is with rows.
pub(crate) enum RowsState {
    /// No catch-up has begun.
    Idle,
    /// A catch-up to `at` is being sent. Batches after it are held until
    /// it is. `lost`: too many came, and the client is behind again.
    Catching { at: Revision, held: Vec<Arc<Batch>>, lost: bool },
    /// The catch-up is queued and the batches held behind it go into the
    /// queue as it makes room, never past its bound; batches that come
    /// meanwhile join them. `at`: what the client has, or has queued. Live
    /// once none is held.
    Draining { at: Revision, held: VecDeque<Arc<Batch>> },
    /// The client has, or has waiting, everything up to `at`.
    Live { at: Revision },
    /// Batches were dropped. The client has everything up to `from`.
    Behind { from: Revision },
}

/// What a client has of one thread, and why the feed keeps it current.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cursor {
    /// The last piece the client has, or has waiting.
    pub sent: u64,
    /// The client wants it on screen.
    pub wanted: bool,
    /// Its tail has been sent and live pieces follow.
    pub open: bool,
    /// It is kept warm.
    pub warm: bool,
    /// Counts the times the client put it on screen, so an opening that
    /// was overtaken by a later one does nothing.
    pub opening: u32,
    /// The last piece the client said in its hello it has. Counts once,
    /// when the thread is first sent warm.
    pub claim: u64,
    /// Live pieces of it were gathered for a slow line, and it was not sent
    /// them yet: they go before the tail lets them go ([`Conn::waits_for`]).
    pub waits: bool,
}

/// How a line on a slow link is paced
/// ([`pill_proto::client::SLOW_LINK_TUNING_FEATURE`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Slow {
    /// What is live is gathered this long into one frame. What comes after
    /// a quiet spell goes at once, and begins such a spell of gathering.
    pub every: Duration,
    /// How its frames are written.
    pub packing: Packing,
}

/// The most live screens a line's held pictures and words are kept of, and
/// the most whose pictures it is owed.
const HELD_SCREENS_MOST: usize = 32;

/// The live screens of a line that asked for their pictures to be held back
/// ([`pill_proto::client::CUA_FRAME_DEFERRAL_FEATURE`]).
#[derive(Default)]
struct Screens {
    /// Pictures are held back, but those of `shown`.
    deferring: bool,
    /// The threads whose pictures the client asked for all the same: at most
    /// [`LIVE_SCREEN_THREADS_MOST`], each let go as the client closes it.
    shown: Vec<ThreadId>,
    /// The pictures of those the client said it has
    /// ([`Conn::screens_received`]).
    received: Vec<LiveScreenReceived>,
    /// Of threads the client has open alone, the source heard of longest ago
    /// first. Those whose pictures are held back ([`Screens::holds`]), and
    /// those *owed*: held back until the client asked, and not written to it
    /// yet. Each kind is bounded on its own ([`Screens::bound`]), so what is
    /// held back never takes the place of what was asked for.
    held: VecDeque<HeldScreen>,
}

struct HeldScreen {
    thread: ThreadId,
    slot: String,
    /// What the newest picture shows.
    words: Arc<ScreenWords>,
    /// The words last queued for the client; none once they were dropped, or
    /// the picture was asked for.
    told: Option<Arc<ScreenWords>>,
    /// The newest picture, sent at once when the client asks for the
    /// thread's: a screen at rest makes no other. Kept as it came, never
    /// packed unless it is owed.
    picture: Option<ScreenPicture>,
    /// The picture as it is sent, once it is owed and packed: queued as there
    /// is room, and again if it was dropped, until it is written.
    packed: Option<Bytes>,
}

/// One live picture, as every line it goes to shares it.
#[derive(Clone)]
pub(crate) struct ScreenPicture {
    pub frame: Arc<FeedFrame>,
    /// Its bytes, near enough: those of its base64.
    pub size: usize,
    /// Its number, of its source's.
    pub seq: u64,
}

/// What a live picture shows, in words, and those packed as they are sent.
pub(crate) struct ScreenWords {
    pub words: LiveScreenHeld,
    pub bytes: Bytes,
}

/// A picture held back that its client may have now ([`Conn::set_screens`]).
pub(crate) struct Released {
    thread: ThreadId,
    slot: String,
    pub picture: ScreenPicture,
}

impl Screens {
    fn holds(&self, thread: &ThreadId) -> bool {
        self.deferring && !self.shown.contains(thread)
    }

    fn take(&mut self, thread: &ThreadId, slot: &str) -> Option<HeldScreen> {
        let at = self.held.iter().position(|held| &held.thread == thread && held.slot == slot)?;
        self.held.remove(at)
    }

    /// Keeps `held` as the newest held back, with `picture` in place of its
    /// last one, the oldest pictures held back of others let go for the room
    /// (`most` bytes). One that is owed neither counts nor goes.
    fn keep(&mut self, mut held: HeldScreen, picture: &ScreenPicture, most: usize) {
        (held.picture, held.packed) = (None, None);
        if picture.size <= most {
            let (deferring, shown) = (self.deferring, &self.shown);
            let holds = |other: &HeldScreen| deferring && !shown.contains(&other.thread);
            let mut kept: usize = self.held.iter().filter(|other| holds(other)).filter_map(|other| other.picture.as_ref()).map(|picture| picture.size).sum();
            for other in self.held.iter_mut().filter(|other| holds(other)) {
                if kept + picture.size <= most {
                    break;
                }
                kept -= other.picture.take().map_or(0, |picture| picture.size);
            }
            held.picture = Some(picture.clone());
        }
        self.held.push_back(held);
        self.bound(most);
    }

    /// Lets go of the oldest past the bounds: [`HELD_SCREENS_MOST`] held
    /// back, and as many owed, the pictures of those within `most` bytes.
    fn bound(&mut self, most: usize) {
        let (mut held, mut owed, mut bytes) = (0usize, 0usize, 0usize);
        let mut within: VecDeque<bool> = VecDeque::with_capacity(self.held.len());
        for screen in self.held.iter().rev() {
            within.push_front(if self.holds(&screen.thread) {
                held += 1;
                held <= HELD_SCREENS_MOST
            } else {
                owed += 1;
                bytes += screen.picture.as_ref().map_or(0, |picture| picture.size);
                owed <= HELD_SCREENS_MOST && bytes <= most
            });
        }
        self.held.retain(|_| within.pop_front().unwrap_or(true));
    }

    /// The writer took picture `seq` of a source: it is owed no more.
    fn written(&mut self, thread: &ThreadId, slot: &str, seq: u64) {
        if !self.holds(thread) {
            self.held.retain(|held| !(&held.thread == thread && held.slot == slot && held.picture.as_ref().is_some_and(|picture| picture.seq == seq)));
        }
    }
}

/// The most JSON of batches sent as one that is deflated as a slow line's
/// frames are ([`Batch::merged`]).
const MERGED_HARD_MOST: usize = 32 * 1024;
/// Live pieces a slow line gathers are sent before their time once there
/// are this many, or this many bytes of them in JSON, as a tail counts them:
/// well within what one keeps (`Config::screen_pieces`,
/// `Config::screen_bytes`).
const GATHERED_PIECES_MOST: usize = 100;
const GATHERED_PIECE_BYTES_MOST: usize = 32 * 1024;

/// The bounds of one client's queue.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub frames: usize,
    pub bytes: usize,
    /// The most batches held while a catch-up is being sent
    /// (`Config::held_most`). Past it the held batches are let go, and the
    /// client is behind from the catch-up's revision once it is queued.
    pub held: usize,
    /// Below this many waiting bytes a client that was behind is caught
    /// up again.
    pub low: usize,
}

pub(crate) struct State {
    queue: VecDeque<Entry>,
    bytes: usize,
    /// The terminal output queued ([`Kind::Terminal`]): frames and bytes.
    terminal_frames: usize,
    terminal_bytes: usize,
    pub closed: bool,
    /// The goodbye is queued: nothing more is.
    pub ending: bool,
    pub rows: RowsState,
    pub threads: HashMap<ThreadId, Cursor>,
    /// The last piece sent of the threads let go most lately, so one put
    /// on screen again at once is not sent what is still on its way.
    left: VecDeque<(ThreadId, u64)>,
    /// How often this client fell behind.
    pub lagged: u64,
    /// How many `caught_up`s ending a catch-up are queued or being
    /// written. A catch-up's frames are queued long before a slow line
    /// takes them, and the client is live from when the last is queued: a
    /// write that takes long until it has left is still the catch-up's
    /// (see `stalled`). Counted, so one catch-up's end leaving does not
    /// clear it for a later one still queued behind it.
    pub catch_up_unsent: u32,
    /// It takes the counts of items in no outcome
    /// ([`pill_proto::client::OTHER_ITEM_COUNTS_FEATURE`]), as its welcome
    /// said: here, under the one lock its batches are queued with.
    pub other_item_counts: bool,
    /// The line is on a slow link: what is live is gathered.
    slow: Option<Slow>,
    /// Until when what is live is gathered rather than sent (`slow`).
    gather_until: Option<Instant>,
    /// Batches gathered, not queued yet. Only while the client is live, and
    /// counted in what it has (`RowsState::Live`), as what is queued is.
    gathered: Vec<Arc<Batch>>,
    /// Batches that were gathered are being packed off this lock, the first
    /// from here ([`Conn::flush`]): not queued yet, and counted in what the
    /// client has as those gathered are. None again once they are queued, or
    /// were let go meanwhile.
    flushing: Option<Revision>,
    /// Live pieces came that the client was not sent, and how many and how
    /// many bytes since it was last seen to: read from the tails when sent.
    pieces_wait: bool,
    pieces_waiting: usize,
    piece_bytes_waiting: usize,
    /// Answers read from the copy that are being packed off its lock: no
    /// batch goes ahead of them ([`Conn::hold_rows`]).
    holds: u32,
    /// The writer writes what it last took. Once that is out it looks
    /// whether the client is to be caught up ([`Conn::wants_catch_up`]), and
    /// again before it waits for more ([`Conn::next`]).
    writing: bool,
    /// The live screens whose pictures are held back from it.
    screens: Screens,
}

/// How many threads let go are remembered.
const LEFT_MOST: usize = 64;

impl State {
    fn push(&mut self, entry: Entry) {
        self.bytes += entry.size();
        if matches!(entry.kind, Kind::Terminal) {
            self.terminal_frames += 1;
            self.terminal_bytes += entry.bytes.len();
        }
        self.queue.push_back(entry);
    }

    /// An entry left the queue (written, or let go).
    fn left_queue(&mut self, entry: &Entry) {
        self.bytes -= entry.size();
        if matches!(entry.kind, Kind::Terminal) {
            self.terminal_frames -= 1;
            self.terminal_bytes -= entry.bytes.len();
        }
    }

    /// Everything queued is let go.
    fn empty(&mut self) {
        self.queue.clear();
        self.bytes = 0;
        self.terminal_frames = 0;
        self.terminal_bytes = 0;
        self.gathered.clear();
        self.flushing = None;
        self.pieces_wait = false;
        self.screens.held.clear();
    }

    /// The client closed a thread: what was held back of its live screens
    /// goes, what waits of them in the queue too, and its asking for them.
    pub(crate) fn forget_screens(&mut self, thread: &ThreadId) {
        self.screens.shown.retain(|shown| shown != thread);
        self.screens.received.retain(|received| &received.thread_id != thread);
        self.screens.held.retain(|held| &held.thread != thread);
        self.unqueue(|kind| matches!(kind, Kind::ScreenHeld { thread: of, .. } | Kind::Pip { thread: of, picture: Some(_), .. } if of == thread));
    }

    /// Queues what the client lacks of the screens held back, the newest
    /// first and as there is room: the words of one it was not told, and the
    /// picture of one it asked for. Looked at as either changes, and before
    /// each write, so what found no room or was dropped goes once the line
    /// takes it. Returns whether any was queued.
    fn settle_screens(&mut self, limits: &Limits) -> bool {
        if self.closed || self.ending || self.screens.held.is_empty() {
            return false;
        }
        let mut screens = std::mem::take(&mut self.screens);
        let mut queued = false;
        for at in (0..screens.held.len()).rev() {
            let holds = screens.holds(&screens.held[at].thread);
            let HeldScreen { thread, slot, words, told, picture, packed } = &mut screens.held[at];
            if holds {
                if told.as_ref().is_some_and(|told| told.words.says_as(&words.words)) || !self.has_room(limits) {
                    continue;
                }
                self.unqueue(|kind| matches!(kind, Kind::ScreenHeld { thread: of, slot: at } if of == thread && at == slot));
                self.push(Entry { bytes: words.bytes.clone(), kind: Kind::ScreenHeld { thread: thread.clone(), slot: slot.clone() }, born: None });
                *told = Some(words.clone());
                queued = true;
            } else if let (Some(picture), Some(packed)) = (picture, packed) {
                let waits = |entry: &Entry| matches!(&entry.kind, Kind::Pip { thread: of, slot: at, picture: Some(seq) } if of == thread && at == slot && *seq == picture.seq);
                if self.queue.iter().any(waits) {
                    continue;
                }
                self.unqueue(|kind| matches!(kind, Kind::Pip { thread: of, slot: at, .. } if of == thread && at == slot));
                // Into an empty queue whatever its size, as a batch goes:
                // it was within the bound before it was packed.
                let anyway = self.queue.is_empty();
                queued |= self.push_pip(limits, thread, slot, packed.clone(), Some(picture.seq), anyway);
            }
        }
        self.screens = screens;
        queued
    }

    /// Lets go of what waits in the queue and `gone` says.
    fn unqueue(&mut self, gone: impl Fn(&Kind) -> bool) {
        let mut freed = 0usize;
        self.queue.retain(|entry| {
            let gone = gone(&entry.kind);
            if gone {
                freed += entry.size();
            }
            !gone
        });
        self.bytes -= freed;
    }

    /// Queues a live picture in place of the source's last ([`Conn::push_pip`]).
    /// `anyway`: whatever its size.
    fn push_pip(&mut self, limits: &Limits, thread: &ThreadId, slot: &str, bytes: Bytes, picture: Option<u64>, anyway: bool) -> bool {
        if self.closed || self.ending || !self.threads.get(thread).is_some_and(|cursor| cursor.open) {
            return false;
        }
        self.unqueue(|kind| matches!(kind, Kind::Pip { thread: of, slot: at, .. } if of == thread && at == slot));
        // Half the queue at most, so a picture never takes the room
        // live rows and pieces need.
        if !anyway && (!self.has_room(limits) || self.bytes + bytes.len() > limits.bytes / 2) {
            return false;
        }
        self.push(Entry { bytes, kind: Kind::Pip { thread: thread.clone(), slot: slot.to_owned(), picture }, born: None });
        true
    }

    /// Whether what is live is gathered now, not sent.
    fn gathers(&self, now: Instant) -> bool {
        self.slow.is_some() && self.gather_until.is_some_and(|until| now < until)
    }

    /// Something live was sent: on a slow line, what follows is gathered.
    fn sent_live(&mut self, now: Instant) {
        self.gather_until = self.slow.map(|slow| now + slow.every);
    }

    /// Whether terminal output of `len` bytes fits: the line's queue has
    /// room, and its terminal budget too.
    fn terminal_room(&self, limits: &Limits, len: usize) -> bool {
        self.has_room(limits)
            && self.bytes + len <= limits.bytes
            && self.terminal_frames < TERMINAL_FRAMES_MOST
            && (self.terminal_frames == 0 || self.terminal_bytes + len <= TERMINAL_BYTES_MOST)
    }

    fn has_room(&self, limits: &Limits) -> bool {
        self.queue.len() < limits.frames && self.bytes < limits.bytes
    }

    /// Drops everything live that waits and marks the client as behind.
    ///
    /// A client behind already keeps the batches still queued: it is behind
    /// from after them, and the catch-up that follows (planned from that
    /// revision, maybe at this moment) starts there.
    ///
    /// While a catch-up is being sent, or the batches held behind it still
    /// go out, the client is not marked: its rows are the catch-up's
    /// frames, which must arrive, and the batches held behind it, which are
    /// bounded on their own (`Limits::held`). A slow line (a phone over the
    /// relay) then finishes its catch-up in one pass instead of starting it
    /// again every time a write takes long; only its live pieces and
    /// pictures are dropped.
    /// Returns whether batches held behind a catch-up took the room made.
    fn lag(&mut self, member: &MemberId, limits: &Limits) -> bool {
        let soft = matches!(self.rows, RowsState::Catching { .. } | RowsState::Draining { .. } | RowsState::Behind { .. });
        self.drop_live(soft, member, limits)
    }

    /// [`State::lag`], and whether the line's own task is to be nudged to
    /// catch the client up: with no write under way, none ends that would
    /// see to it, and nothing may be left queued for another. A client that
    /// takes nothing yet is caught up once it does, as ever.
    fn lag_now(&mut self, member: &MemberId, limits: &Limits) -> (bool, bool) {
        let wake = self.lag(member, limits);
        (wake, !self.writing && self.wants_catch_up(limits))
    }

    /// Whether the client is behind and little enough waits that it should
    /// be caught up. An answer still being packed was read before the
    /// catch-up would be.
    fn wants_catch_up(&self, limits: &Limits) -> bool {
        matches!(self.rows, RowsState::Behind { .. }) && self.bytes <= limits.low && self.holds == 0
    }

    /// Moves batches held behind a catch-up into the queue, oldest first,
    /// up to three quarters of its bound in frames and in bytes: the last
    /// quarter is kept for what the client asks meanwhile (answers, pages,
    /// the rows of threads it opens) and its live pieces. One goes into an
    /// empty queue whatever its size. Once none is held the client is
    /// live. Returns whether any was queued.
    fn drain(&mut self, member: &MemberId, limits: &Limits) -> bool {
        let (frames_most, bytes_most) = (limits.frames / 4 * 3 + limits.frames % 4 * 3 / 4, limits.bytes / 4 * 3);
        let mut queued = false;
        // An answer read from the copy goes before any batch after it.
        if self.holds > 0 {
            return false;
        }
        loop {
            let RowsState::Draining { at, held } = &mut self.rows else {
                return queued;
            };
            let Some(batch) = held.front() else {
                self.rows = RowsState::Live { at: *at };
                return queued;
            };
            if batch.to <= *at {
                held.pop_front();
                continue;
            }
            // A slow line is sent those that wait as few frames, not one each.
            if self.slow.is_some() {
                if !self.queue.is_empty() && (self.queue.len() + 1 > frames_most || self.bytes >= bytes_most) {
                    return queued;
                }
                let (from, mut run, mut size) = (batch.from, 0, 0);
                for batch in held.iter() {
                    let more = batch.size_for(member).max(1);
                    if run > 0 && size + more > MERGED_HARD_MOST {
                        break;
                    }
                    *at = batch.to;
                    run += 1;
                    size += more;
                }
                // Not packed here: the pump, which holds the copy's lock,
                // waits for this one.
                let batches = Run(held.drain(..run).collect());
                self.push(Entry { bytes: Bytes::new(), kind: Kind::Run { from, batches, size }, born: None });
                queued = true;
                continue;
            }
            let bytes = batch.frame(member, self.other_item_counts);
            if !self.queue.is_empty() && (self.queue.len() + 1 > frames_most || self.bytes + bytes.len() > bytes_most) {
                return queued;
            }
            let from = batch.from;
            *at = batch.to;
            held.pop_front();
            self.push(Entry { bytes, kind: Kind::Rows { from }, born: None });
            queued = true;
        }
    }

    /// Drops the live pieces and pictures that wait; `soft`: nothing more,
    /// else the live rows too, and a live client is marked as behind (one
    /// behind already is behind from the first batch dropped, if earlier).
    /// Returns whether batches held behind a catch-up took the room made.
    fn drop_live(&mut self, soft: bool, member: &MemberId, limits: &Limits) -> bool {
        let mut first_from = None;
        let mut kept = VecDeque::with_capacity(self.queue.len());
        for entry in self.queue.drain(..) {
            match &entry.kind {
                Kind::Kept | Kind::CaughtUp | Kind::Board { .. } | Kind::Deliverables | Kind::Ping | Kind::Last { .. } | Kind::Terminal => {
                    kept.push_back(entry);
                    continue;
                }
                Kind::Rows { .. } | Kind::Run { .. } if soft => {
                    kept.push_back(entry);
                    continue;
                }
                // A live picture is worth nothing late: dropped. One the
                // client asked for is queued again ([`State::settle_screens`]).
                Kind::Pip { .. } => {}
                // Said again once the line takes it.
                Kind::ScreenHeld { thread, slot } => {
                    if let Some(held) = self.screens.held.iter_mut().find(|held| &held.thread == thread && &held.slot == slot) {
                        held.told = None;
                    }
                }
                Kind::Rows { from } | Kind::Run { from, .. } => {
                    first_from.get_or_insert(*from);
                }
                Kind::Pieces { thread, after } => {
                    if let Some(cursor) = self.threads.get_mut(thread) {
                        cursor.sent = cursor.sent.min(*after);
                    } else if let Some(left) = self.left.iter_mut().find(|left| &left.0 == thread) {
                        left.1 = left.1.min(*after);
                    }
                }
            }
            self.bytes -= entry.size();
        }
        self.queue = kept;
        if !soft {
            // Gathered after all that was queued, those being packed first.
            if let Some(first) = self.flushing.take().or(self.gathered.first().map(|first| first.from)) {
                first_from.get_or_insert(first);
            }
            self.gathered.clear();
        }
        if soft {
            return self.drain(member, limits);
        }
        match &mut self.rows {
            RowsState::Live { at } => {
                let from = first_from.unwrap_or(*at);
                self.rows = RowsState::Behind { from };
                self.lagged += 1;
            }
            // Never reached by `lag` or `stalled`, which keep a behind
            // client's batches; should a batch be dropped, from it.
            RowsState::Behind { from } => {
                if let Some(first) = first_from {
                    *from = (*from).min(first);
                }
            }
            RowsState::Catching { .. } | RowsState::Draining { .. } | RowsState::Idle => {}
        }
        false
    }

    /// Lets a thread go and remembers the last piece sent of it.
    pub(crate) fn leave(&mut self, thread: &ThreadId) {
        let Some(cursor) = self.threads.remove(thread) else {
            return;
        };
        self.left.retain(|left| &left.0 != thread);
        if cursor.sent > 0 {
            self.left.push_back((thread.clone(), cursor.sent));
            while self.left.len() > LEFT_MOST {
                self.left.pop_front();
            }
        }
    }

    /// The last piece sent of a thread let go lately. Asking forgets it.
    pub(crate) fn left_at(&mut self, thread: &ThreadId) -> u64 {
        let found = self.left.iter().position(|left| &left.0 == thread);
        found.and_then(|n| self.left.remove(n)).map_or(0, |left| left.1)
    }

    /// The revision a client that is behind has everything up to.
    pub(crate) fn behind_from(&self) -> Option<Revision> {
        match self.rows {
            RowsState::Behind { from } => Some(from),
            _ => None,
        }
    }
}

/// Whether a line's device still has its access ([`Conn::cut`]).
enum Cut {
    Live,
    /// Taken away, and why: the line's own task is yet to take it up.
    Pending(String),
    /// Taken away, and the line's own task is ending the line: it is never
    /// live again.
    Taken,
}

pub(crate) struct Conn {
    pub id: u64,
    pub member: MemberId,
    /// The device, as the hub names it, if it named one.
    pub device: Option<String>,
    pub limits: Limits,
    /// Whether the device's access was taken away: the line is to end.
    cut: Mutex<Cut>,
    state: Mutex<State>,
    /// Held while batches gathered are packed and queued ([`Conn::flush`]),
    /// so two runs of them never pass each other. Taken before the copy's
    /// lock and before `state`, never with either held.
    flush: Mutex<()>,
    /// Something waits to be written.
    readable: Notify,
    /// Something live is gathered, to be sent when its time comes.
    gathering: Notify,
    /// Room appeared in the queue, or the last answer being packed off the
    /// copy's lock was queued ([`Conn::rows_let_go`]).
    room: Notify,
    /// The connection's own task has something to do: catch the client up
    /// again, or send what it lacks of its open threads.
    nudge: Notify,
    /// The writer has ended.
    ended: Notify,
    /// A catch-up is being planned or sent.
    pub catching: AtomicBool,
    /// Its first catch-up has been queued: warm threads may follow.
    pub caught: AtomicBool,
    /// How many catch-ups this client was sent.
    pub catch_ups: AtomicU64,
    /// The board the client has on screen: it is told when that board
    /// changes, and pushed the messages that change in its scope.
    pub board: Mutex<Option<BoardSub>>,
    /// The list of deliverables the client has on screen: it is told when
    /// what that lists changes.
    pub deliverables: Mutex<Option<DeliverablesSub>>,
    /// The line asked for a live usage dashboard: it is sent each
    /// `usage_tick`.
    pub usage_live: std::sync::atomic::AtomicBool,
    /// What its welcome said: the features both the client and the hub have (a
    /// frame of a feature it does not have is never sent to it), then the
    /// parts of the app the hub offers (`feat:<id>`), which gate no frame.
    pub features: Mutex<Vec<String>>,
}

/// A list of deliverables on a client's screen
/// ([`pill_proto::client::DeliverablesWatch`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliverablesSub {
    /// The project whose it is; none for the whole workspace's.
    pub project: Option<pill_proto::ProjectId>,
}

/// A board on a client's screen (`board.sub`).
#[derive(Clone, Debug, PartialEq)]
pub struct BoardSub {
    pub project: pill_proto::ProjectId,
    pub scope: pill_proto::BoardScope,
    /// The revision the client was last brought to: frames carry what
    /// changed after it. None until its resume is read.
    pub rev: Option<pill_proto::Revision>,
    /// The newest seq it was sent.
    pub after: u64,
    /// Which sub this is: a resume read for an older one is dropped.
    pub n: u64,
}

impl Conn {
    pub(crate) fn new(id: u64, member: MemberId, device: Option<String>, limits: Limits) -> Conn {
        Conn {
            id,
            member,
            device,
            limits,
            cut: Mutex::new(Cut::Live),
            state: Mutex::new(State {
                queue: VecDeque::new(),
                bytes: 0,
                terminal_frames: 0,
                terminal_bytes: 0,
                closed: false,
                ending: false,
                rows: RowsState::Idle,
                threads: HashMap::new(),
                left: VecDeque::new(),
                lagged: 0,
                catch_up_unsent: 0,
                other_item_counts: false,
                slow: None,
                gather_until: None,
                gathered: Vec::new(),
                flushing: None,
                pieces_wait: false,
                pieces_waiting: 0,
                piece_bytes_waiting: 0,
                holds: 0,
                writing: false,
                screens: Screens::default(),
            }),
            flush: Mutex::new(()),
            readable: Notify::new(),
            gathering: Notify::new(),
            room: Notify::new(),
            nudge: Notify::new(),
            ended: Notify::new(),
            catching: AtomicBool::new(false),
            caught: AtomicBool::new(false),
            catch_ups: AtomicU64::new(0),
            board: Mutex::new(None),
            deliverables: Mutex::new(None),
            usage_live: std::sync::atomic::AtomicBool::new(false),
            features: Mutex::new(Vec::new()),
        }
    }

    /// Whether the client and the hub both have `feature`.
    pub(crate) fn has_feature(&self, feature: &str) -> bool {
        self.features.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|f| f == feature)
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.lock().closed
    }

    /// Ends the line: nothing more is queued, and everyone waiting on it
    /// is let go.
    pub(crate) fn close(&self) {
        {
            let mut state = self.lock();
            state.closed = true;
            state.empty();
            state.rows = RowsState::Idle;
            state.catch_up_unsent = 0;
        }
        self.readable.notify_one();
        self.room.notify_waiters();
        self.nudge.notify_one();
    }

    /// The device's access was taken away: the connection's own task ends
    /// the line, and no command of it waiting its turn is applied.
    pub(crate) fn cut(&self, reason: &str) {
        {
            let mut cut = self.cut_state();
            if !matches!(*cut, Cut::Taken) {
                *cut = Cut::Pending(reason.to_owned());
            }
        }
        self.nudge.notify_one();
    }

    /// Whether the device's access was taken away. Once it was, always: the
    /// line goes on a while after its reason is taken ([`Conn::take_cut`]),
    /// as its goodbye leaves, and applies nothing more meanwhile.
    pub(crate) fn is_cut(&self) -> bool {
        !matches!(*self.cut_state(), Cut::Live)
    }

    /// Why the line is to end, once. It stays cut ([`Conn::is_cut`]).
    pub(crate) fn take_cut(&self) -> Option<String> {
        let mut cut = self.cut_state();
        if !matches!(*cut, Cut::Pending(_)) {
            return None;
        }
        match std::mem::replace(&mut *cut, Cut::Taken) {
            Cut::Pending(reason) => Some(reason),
            Cut::Live | Cut::Taken => None,
        }
    }

    fn cut_state(&self) -> MutexGuard<'_, Cut> {
        self.cut.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Queues the goodbye in place of everything waiting, so it is the
    /// next thing the client reads; the writer then closes the WebSocket
    /// with `code` and `reason` and ends. Nothing is queued after it.
    pub(crate) fn push_last(&self, bytes: Bytes, code: u16, reason: String) -> bool {
        {
            let mut state = self.lock();
            if state.closed || state.ending {
                return false;
            }
            state.empty();
            state.rows = RowsState::Idle;
            state.catch_up_unsent = 0;
            state.ending = true;
            state.push(Entry { bytes, kind: Kind::Last { code, reason }, born: None });
        }
        self.readable.notify_one();
        true
    }

    /// The writer has ended: the goodbye, if any, is on its way.
    pub(crate) fn writer_ended(&self) {
        self.ended.notify_one();
    }

    pub(crate) async fn ended(&self) {
        self.ended.notified().await;
    }

    /// Paces the line for a slow link, or (`None`) as any other from now on.
    /// Returns whether live pieces were waiting, which its caller then
    /// sends: nothing gathered is left waiting on a line paced as any other.
    pub(crate) fn pace(&self, slow: Option<Slow>) -> bool {
        let pieces = {
            let mut state = self.lock();
            if state.closed || state.ending {
                return false;
            }
            state.slow = slow;
            if slow.is_some() {
                return false;
            }
            state.gather_until = None;
            std::mem::take(&mut state.pieces_wait)
        };
        self.flush(&self.flush_turn(), MERGED_HARD_MOST, usize::MAX);
        pieces
    }

    /// How a slow line's frames are written; none on any other.
    pub(crate) fn slow_packing(&self) -> Option<Packing> {
        self.lock().slow.map(|slow| slow.packing)
    }

    /// Waits until something live is gathered, and then for its time.
    pub(crate) async fn gathered(&self) {
        loop {
            self.gathering.notified().await;
            let until = {
                let state = self.lock();
                if state.gathered.is_empty() && !state.pieces_wait {
                    continue;
                }
                state.gather_until
            };
            if let Some(until) = until {
                tokio::time::sleep_until(until.into()).await;
            }
            return;
        }
    }

    /// Sends the batches gathered. Returns whether live pieces wait too,
    /// which its caller then sends from their tails.
    pub(crate) fn flush_gathered(&self) -> bool {
        let turn = self.flush_turn();
        let pieces = {
            let mut state = self.lock();
            state.pieces_waiting = 0;
            state.piece_bytes_waiting = 0;
            std::mem::take(&mut state.pieces_wait)
        };
        if self.flush(&turn, MERGED_HARD_MOST, usize::MAX) || pieces {
            self.lock().sent_live(Instant::now());
        }
        pieces
    }

    /// Sends the batches gathered now, ahead of an answer about to be read
    /// from the copy. Called before the copy is locked, so they are packed
    /// off its lock; none is sent but by the caller ([`Conn::flush_rest`])
    /// while what is given back is kept.
    pub(crate) fn flush_first(&self) -> MutexGuard<'_, ()> {
        let turn = self.flush_turn();
        self.flush(&turn, MERGED_HARD_MOST, usize::MAX);
        turn
    }

    /// Sends the batches that came since [`Conn::flush_first`], a moment ago.
    /// Called with the copy locked, so past `deflate_most` bytes they go
    /// plain, and past `hard_most` they are deflated as on any other line.
    pub(crate) fn flush_rest(&self, turn: &MutexGuard<'_, ()>, hard_most: usize, deflate_most: usize) {
        self.flush(turn, hard_most, deflate_most);
    }

    fn flush_turn(&self) -> MutexGuard<'_, ()> {
        self.flush.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Queues the batches gathered as one, unless an answer from the copy
    /// must go first ([`State::holds`]). They are packed with the queue not
    /// locked, as the pump, which holds the copy's lock, waits for that one.
    /// Returns whether they were queued.
    fn flush(&self, _turn: &MutexGuard<'_, ()>, hard_most: usize, deflate_most: usize) -> bool {
        let Some((batches, packing)) = self.begin_flush() else { return false };
        let with_counts = self.lock().other_item_counts;
        let bytes = Batch::merged(&batches, &self.member, with_counts, packing, hard_most, deflate_most);
        bytes.is_some_and(|bytes| self.end_flush(bytes))
    }

    /// Takes the batches gathered, to be packed: those that come meanwhile
    /// are gathered behind them. With no room the client falls behind from
    /// the first of them, as with any batch. None when there is none to pack.
    fn begin_flush(&self) -> Option<(Vec<Arc<Batch>>, Option<Packing>)> {
        let mut state = self.lock();
        if state.holds > 0 {
            return None;
        }
        let first = state.gathered.first()?.from;
        if !state.has_room(&self.limits) {
            self.lagged(state);
            return None;
        }
        state.flushing = Some(first);
        Some((std::mem::take(&mut state.gathered), state.slow.map(|slow| slow.packing)))
    }

    /// Queues what [`Conn::begin_flush`] gave, packed: nothing when the
    /// client fell behind or the line ended meanwhile.
    fn end_flush(&self, bytes: Bytes) -> bool {
        let mut state = self.lock();
        let Some(from) = state.flushing else { return false };
        if !state.has_room(&self.limits) {
            self.lagged(state);
            return false;
        }
        state.flushing = None;
        state.push(Entry { bytes, kind: Kind::Rows { from }, born: None });
        drop(state);
        self.readable.notify_one();
        true
    }

    /// There was no room: the client lags, and whoever is to act on it is
    /// told once the lock is let go.
    fn lagged(&self, mut state: MutexGuard<'_, State>) {
        let (wake, nudge) = state.lag_now(&self.member, &self.limits);
        drop(state);
        if wake {
            self.readable.notify_one();
        }
        if nudge {
            self.nudge.notify_one();
        }
    }

    /// An answer was read from the copy, and is packed off its lock: until
    /// what is given back is let go, no batch after it is queued, so none
    /// goes ahead of the answer. Called with the copy locked. None when
    /// `most` are being packed already.
    pub(crate) fn hold_rows(self: &Arc<Conn>, most: u32) -> Option<HeldRows> {
        let mut state = self.lock();
        if state.holds >= most {
            return None;
        }
        state.holds += 1;
        drop(state);
        Some(HeldRows(self.clone()))
    }

    /// Whether an answer read from the copy is being packed off its lock
    /// ([`Conn::hold_rows`]). With the copy locked, a no stands until that
    /// lock is let go.
    pub(crate) fn holds_rows(&self) -> bool {
        self.lock().holds > 0
    }

    /// Waits until no answer is being packed off the copy's lock: false when
    /// the line ended first. Never called with the copy locked.
    pub(crate) async fn rows_let_go(&self) -> bool {
        loop {
            let waiting = self.room.notified();
            tokio::pin!(waiting);
            // Listed before the look, as in [`Conn::push_terminal_wait`].
            waiting.as_mut().enable();
            {
                let state = self.lock();
                if state.closed || state.ending {
                    return false;
                }
                if state.holds == 0 {
                    return true;
                }
            }
            waiting.await;
        }
    }

    /// Asks the connection's own task to look at what the client lacks.
    pub(crate) fn nudge(&self) {
        self.nudge.notify_one();
    }

    pub(crate) async fn nudged(&self) {
        self.nudge.notified().await;
    }

    /// Queues an answer that must arrive, while the client's queue has room
    /// for it (its bound in frames and bytes): false, and nothing queued,
    /// when it has none or the line has ended. A client that asks for
    /// pages faster than it reads them is told so, and its queue never
    /// grows past its bound.
    pub(crate) fn try_push_kept(&self, bytes: Bytes) -> bool {
        {
            let mut state = self.lock();
            if state.closed || state.ending || !state.has_room(&self.limits) || state.bytes + bytes.len() > self.limits.bytes {
                return false;
            }
            state.push(Entry { bytes, kind: Kind::Kept, born: None });
        }
        self.readable.notify_one();
        true
    }

    /// Queues a terminal's output while the line's queue and its terminal
    /// budget have room for it: false, and nothing queued, when they have
    /// none or the line has ended ([`Kind::Terminal`]).
    pub(crate) fn try_push_terminal(&self, bytes: Bytes) -> bool {
        {
            let mut state = self.lock();
            if state.closed || state.ending || !state.terminal_room(&self.limits, bytes.len()) {
                return false;
            }
            state.push(Entry { bytes, kind: Kind::Terminal, born: None });
        }
        self.readable.notify_one();
        true
    }

    /// Queues a terminal's output once the line's queue and its terminal
    /// budget have room for it, waiting for that room; `still` is asked
    /// under this line's lock, as it would be queued, and nothing is queued
    /// once it says no ([`Queued::Withdrawn`]) or the line ends.
    pub(crate) async fn push_terminal_wait(&self, bytes: Bytes, still: &(dyn Fn() -> bool + Send + Sync)) -> Queued {
        loop {
            let waiting = self.room.notified();
            tokio::pin!(waiting);
            // Listed before the look, so room made between the look and
            // the wait is not missed.
            waiting.as_mut().enable();
            {
                let mut state = self.lock();
                if state.closed || state.ending {
                    return Queued::Ended;
                }
                if !still() {
                    return Queued::Withdrawn;
                }
                // An empty queue takes one whatever its size.
                if state.terminal_room(&self.limits, bytes.len()) || state.queue.is_empty() {
                    state.push(Entry { bytes, kind: Kind::Terminal, born: None });
                    drop(state);
                    self.readable.notify_one();
                    return Queued::Sent;
                }
            }
            waiting.await;
        }
    }

    /// The terminal output queued, in frames and bytes: for tests.
    #[cfg(test)]
    pub(crate) fn terminal_queued(&self) -> (usize, usize) {
        let state = self.lock();
        (state.terminal_frames, state.terminal_bytes)
    }

    /// Queues something that must arrive, whatever is waiting already.
    /// For what is small and bounded by what the client itself sent.
    pub(crate) fn push_kept(&self, bytes: Bytes) -> bool {
        {
            let mut state = self.lock();
            if state.closed || state.ending {
                return false;
            }
            state.push(Entry { bytes, kind: Kind::Kept, born: None });
        }
        self.readable.notify_one();
        true
    }

    /// [`Conn::push_kept`] while the client has `thread` on screen: nothing
    /// is queued for one that closed it meanwhile.
    pub(crate) fn push_open(&self, thread: &ThreadId, bytes: Bytes) -> bool {
        {
            let mut state = self.lock();
            if state.closed || state.ending || !state.threads.get(thread).is_some_and(|cursor| cursor.open) {
                return false;
            }
            state.push(Entry { bytes, kind: Kind::Kept, born: None });
        }
        self.readable.notify_one();
        true
    }

    /// Queues a board frame. Past the client's bound (frames or bytes),
    /// every board frame still queued and this one are dropped for one gap
    /// from the oldest seq among them, made by `gap`, so a slow client's
    /// queue never grows without end and it reads the gap when it can.
    pub(crate) fn push_board(&self, bytes: Bytes, from: u64, gap: impl FnOnce(u64) -> Bytes) -> bool {
        {
            let mut state = self.lock();
            if state.closed || state.ending {
                return false;
            }
            if state.has_room(&self.limits) {
                state.push(Entry { bytes, kind: Kind::Board { from }, born: None });
            } else {
                let mut oldest = from;
                let mut kept = VecDeque::with_capacity(state.queue.len());
                let mut freed = 0usize;
                for entry in state.queue.drain(..) {
                    if let Kind::Board { from } = entry.kind {
                        oldest = oldest.min(from);
                        freed += entry.bytes.len();
                        continue;
                    }
                    kept.push_back(entry);
                }
                state.queue = kept;
                state.bytes -= freed;
                state.push(Entry { bytes: gap(oldest), kind: Kind::Board { from: oldest }, born: None });
            }
        }
        self.readable.notify_one();
        true
    }

    /// Queues what changed among the deliverables the client watches. Past
    /// the client's bound (frames or bytes), every such frame still queued
    /// and this one are dropped for `any`, the one that says anything it
    /// watches may have changed, so a slow client's queue never grows
    /// without end and it reads its list again when it can.
    pub(crate) fn push_deliverables(&self, bytes: Bytes, any: impl FnOnce() -> Bytes) -> bool {
        {
            let mut state = self.lock();
            if state.closed || state.ending {
                return false;
            }
            if state.has_room(&self.limits) {
                state.push(Entry { bytes, kind: Kind::Deliverables, born: None });
            } else {
                let mut freed = 0usize;
                state.queue.retain(|entry| {
                    let dropped = matches!(entry.kind, Kind::Deliverables);
                    if dropped {
                        freed += entry.bytes.len();
                    }
                    !dropped
                });
                state.bytes -= freed;
                state.push(Entry { bytes: any(), kind: Kind::Deliverables, born: None });
            }
        }
        self.readable.notify_one();
        true
    }

    /// Queues a live picture of the desktop `thread` drives, in place of
    /// one of the same thread's still waiting. Dropped when the client has
    /// the thread on screen no longer, or it would fill more than half the
    /// queue: a picture is
    /// never waited for, never makes the client fall behind, and the next
    /// one is sent whole. Returns whether it was queued.
    #[cfg(test)]
    pub(crate) fn push_pip(&self, thread: &ThreadId, bytes: Bytes) -> bool {
        self.push_pip_slot(thread, "", bytes)
    }

    /// [`Conn::push_pip`] for one source of the thread's pictures (an
    /// integration session's id): only a waiting picture of the same
    /// source is replaced, so two live sources of one thread never drop
    /// each other's frames.
    pub(crate) fn push_pip_slot(&self, thread: &ThreadId, slot: &str, bytes: Bytes) -> bool {
        let queued = self.lock().push_pip(&self.limits, thread, slot, bytes, None, false);
        if queued {
            self.readable.notify_one();
        }
        queued
    }

    /// Queues a live picture of a screen as [`Conn::push_pip_slot`] does,
    /// unless the line's are held back ([`Conn::hold_screen`]), as they may
    /// be since it was packed: false, and nothing queued. In place of one
    /// owed to the client, it is owed in its stead.
    pub(crate) fn push_screen(&self, thread: &ThreadId, slot: &str, picture: &ScreenPicture, words: &Arc<ScreenWords>, bytes: Bytes) -> bool {
        let queued = {
            let mut state = self.lock();
            if state.screens.holds(thread) {
                return false;
            }
            let owed = state.screens.take(thread, slot);
            let queued = state.push_pip(&self.limits, thread, slot, bytes.clone(), Some(picture.seq), false);
            let most = self.limits.bytes / 2;
            if let Some(owed) = owed.filter(|_| picture.size <= most) {
                state.screens.held.push_back(HeldScreen { words: words.clone(), told: None, picture: Some(picture.clone()), packed: Some(bytes), ..owed });
                state.screens.bound(most);
            }
            queued
        };
        if queued {
            self.readable.notify_one();
        }
        queued
    }

    /// Holds a live picture back when the client asked for that: kept in
    /// place of the source's last one, and its words queued if the client was
    /// not told the same. Returns whether it was held; false: the picture is
    /// the client's to have, or not open there.
    pub(crate) fn hold_screen(&self, thread: &ThreadId, slot: &str, picture: &ScreenPicture, words: &Arc<ScreenWords>) -> bool {
        let says = {
            let mut state = self.lock();
            if state.closed || state.ending || !state.screens.holds(thread) || !state.threads.get(thread).is_some_and(|cursor| cursor.open) {
                return false;
            }
            let told = state.screens.take(thread, slot).and_then(|held| held.told);
            let held = HeldScreen { thread: thread.clone(), slot: slot.to_owned(), words: words.clone(), told, picture: None, packed: None };
            state.screens.keep(held, picture, self.limits.bytes / 2);
            state.settle_screens(&self.limits)
        };
        if says {
            self.readable.notify_one();
        }
        true
    }

    /// The newest picture of a screen from before this line had its thread
    /// open ([`crate::screens::KeptScreens`]), for a line that has them held
    /// back: held back from it too, or, when the client asks for the thread's
    /// (it did on the line before), given back to be packed and sent
    /// ([`Conn::push_released`]), unless it said it has it
    /// ([`Conn::screens_received`]). Nothing when the line has one of that
    /// screen already.
    pub(crate) fn resume_screen(&self, thread: &ThreadId, slot: &str, picture: &ScreenPicture, words: &Arc<ScreenWords>) -> Option<Released> {
        let mut state = self.lock();
        let open = state.threads.get(thread).is_some_and(|cursor| cursor.open);
        if state.closed || state.ending || !state.screens.deferring || !open || state.screens.held.iter().any(|held| &held.thread == thread && held.slot == slot) {
            return None;
        }
        let most = self.limits.bytes / 2;
        let mut held = HeldScreen { thread: thread.clone(), slot: slot.to_owned(), words: words.clone(), told: None, picture: None, packed: None };
        if state.screens.holds(thread) {
            state.screens.keep(held, picture, most);
            if state.settle_screens(&self.limits) {
                self.readable.notify_one();
            }
            return None;
        }
        if picture.size > most || state.screens.received.iter().any(|received| received.is_of(&words.words)) {
            return None;
        }
        held.picture = Some(picture.clone());
        state.screens.held.push_back(held);
        state.screens.bound(most);
        Some(Released { thread: thread.clone(), slot: slot.to_owned(), picture: picture.clone() })
    }

    /// The live pictures the client says it has, in place of what it said
    /// before: those are not sent again as it opens their threads
    /// ([`Conn::resume_screen`]).
    pub(crate) fn screens_received(&self, mut received: Vec<LiveScreenReceived>) {
        received.truncate(LIVE_SCREENS_RECEIVED_MOST);
        self.lock().screens.received = received;
    }

    /// Whether the line has live pictures held back.
    pub(crate) fn defers_screens(&self) -> bool {
        self.lock().screens.deferring
    }

    /// The threads the client has on screen now.
    pub(crate) fn open_threads(&self) -> Vec<ThreadId> {
        self.lock().threads.iter().filter(|(_, cursor)| cursor.open).map(|(thread, _)| thread.clone()).collect()
    }

    /// Whether the line's live pictures are held back from now on, and the
    /// threads whose are not. Pictures that wait in the queue and are now
    /// held back go, and so do words of those that no longer are. Returns
    /// those held back that the client may have now, the newest first, for
    /// its caller to pack off this lock and send ([`Conn::push_released`]):
    /// owed from here on, until written or a newer one takes their place.
    pub(crate) fn set_screens(&self, deferring: bool, shown: Vec<ThreadId>) -> Vec<Released> {
        let mut released = Vec::new();
        let says = {
            let mut state = self.lock();
            if state.closed || state.ending {
                return Vec::new();
            }
            let mut screens = std::mem::take(&mut state.screens);
            screens.deferring = deferring;
            screens.shown.clear();
            if deferring {
                for thread in shown.into_iter().take(LIVE_SCREEN_THREADS_MOST) {
                    if !screens.shown.contains(&thread) {
                        screens.shown.push(thread);
                    }
                }
            }
            state.unqueue(|kind| match kind {
                Kind::Pip { thread, picture: Some(_), .. } => screens.holds(thread),
                Kind::ScreenHeld { thread, .. } => !screens.holds(thread),
                _ => false,
            });
            let all = std::mem::take(&mut screens.held);
            for mut held in all {
                if screens.holds(&held.thread) {
                    held.packed = None;
                } else if held.picture.is_some() {
                    held.told = None;
                } else {
                    // Asked for, with no picture kept to send.
                    continue;
                }
                screens.held.push_back(held);
            }
            screens.bound(self.limits.bytes / 2);
            for held in screens.held.iter().rev().filter(|held| held.packed.is_none() && !screens.holds(&held.thread)) {
                if let Some(picture) = held.picture.clone() {
                    released.push(Released { thread: held.thread.clone(), slot: held.slot.clone(), picture });
                }
            }
            state.screens = screens;
            state.settle_screens(&self.limits)
        };
        if says {
            self.readable.notify_one();
        }
        released
    }

    /// A picture that was held back, packed: sent as there is room, and again
    /// if it is dropped before it is written. Nothing when a newer one took
    /// its place, the thread was closed, the screen ended, or it is held back
    /// again meanwhile. Returns whether it is to be sent.
    pub(crate) fn push_released(&self, released: &Released, bytes: Bytes) -> bool {
        let queued = {
            let mut state = self.lock();
            if state.screens.holds(&released.thread) {
                return false;
            }
            let owed = state.screens.held.iter_mut().find(|held| {
                held.thread == released.thread
                    && held.slot == released.slot
                    && held.packed.is_none()
                    && held.picture.as_ref().is_some_and(|picture| Arc::ptr_eq(&picture.frame, &released.picture.frame))
            });
            let Some(owed) = owed else { return false };
            owed.packed = Some(bytes);
            state.settle_screens(&self.limits)
        };
        if queued {
            self.readable.notify_one();
        }
        true
    }

    /// The screen `slot` (of `thread`, or of whichever it is) is no more:
    /// what was held back of it goes, and what waits of it in the queue of a
    /// line that has any held back. Returns the threads whose client may
    /// still list it as held back, to be told ([`Conn::push_screen_ended`]).
    pub(crate) fn end_screen(&self, thread: Option<&ThreadId>, slot: &str) -> Vec<ThreadId> {
        let mut state = self.lock();
        let mut ended = Vec::new();
        state.screens.held.retain(|held| {
            let gone = held.slot == slot && thread.is_none_or(|thread| &held.thread == thread);
            if gone {
                ended.push(held.thread.clone());
            }
            !gone
        });
        let deferring = state.screens.deferring;
        state.unqueue(|kind| match kind {
            Kind::Pip { thread: of, slot: at, picture: Some(_) } | Kind::ScreenHeld { thread: of, slot: at } => {
                at == slot && (ended.contains(of) || deferring && thread.is_none_or(|thread| of == thread))
            }
            _ => false,
        });
        if deferring { ended } else { Vec::new() }
    }

    /// Tells the client a screen it was told of is no more, unless one took
    /// its place meanwhile.
    pub(crate) fn push_screen_ended(&self, thread: &ThreadId, slot: &str, bytes: Bytes) {
        {
            let mut state = self.lock();
            let open = state.threads.get(thread).is_some_and(|cursor| cursor.open);
            if state.closed || state.ending || !open || state.screens.held.iter().any(|held| &held.thread == thread && held.slot == slot) {
                return;
            }
            state.push(Entry { bytes, kind: Kind::Kept, born: None });
        }
        self.readable.notify_one();
    }

    /// The live pictures held back, by thread and source, with their bytes:
    /// for tests.
    #[cfg(test)]
    pub(crate) fn screens_held(&self) -> Vec<(ThreadId, String, usize)> {
        self.lock().screens.held.iter().filter_map(|held| held.picture.as_ref().map(|picture| (held.thread.clone(), held.slot.clone(), picture.size))).collect()
    }

    /// The live pictures queued, by thread: for tests.
    #[cfg(test)]
    pub(crate) fn pips_queued(&self) -> Vec<ThreadId> {
        self.lock().queue.iter().filter_map(|e| match &e.kind { Kind::Pip { thread, .. } => Some(thread.clone()), _ => None }).collect()
    }

    /// The board frames queued, and the seq each starts at: for tests.
    #[cfg(test)]
    pub(crate) fn board_queued(&self) -> Vec<u64> {
        self.lock().queue.iter().filter_map(|e| match e.kind { Kind::Board { from } => Some(from), _ => None }).collect()
    }

    pub(crate) fn push_ping(&self) {
        {
            let mut state = self.lock();
            if state.closed || state.ending {
                return;
            }
            state.push(Entry { bytes: Bytes::new(), kind: Kind::Ping, born: None });
        }
        self.readable.notify_one();
    }

    /// Queues something that must arrive, once there is room. Returns
    /// false when the line has ended.
    pub(crate) async fn push_wait(&self, bytes: Bytes) -> bool {
        self.push_wait_as(bytes, Kind::Kept).await
    }

    /// Queues the `caught_up` that ends a catch-up, once there is room.
    pub(crate) async fn push_caught_up(&self, bytes: Bytes) -> bool {
        self.push_wait_as(bytes, Kind::CaughtUp).await
    }

    async fn push_wait_as(&self, bytes: Bytes, kind: Kind) -> bool {
        loop {
            let waiting = self.room.notified();
            tokio::pin!(waiting);
            // Listed before the look, so room that appears between the
            // look and the wait is not missed.
            waiting.as_mut().enable();
            {
                let mut state = self.lock();
                if state.closed || state.ending {
                    return false;
                }
                if state.has_room(&self.limits) || state.queue.is_empty() {
                    if matches!(kind, Kind::CaughtUp) {
                        state.catch_up_unsent += 1;
                    }
                    state.push(Entry { bytes, kind: kind.clone(), born: None });
                    drop(state);
                    self.readable.notify_one();
                    return true;
                }
            }
            waiting.await;
        }
    }

    /// A batch of live changes, from the pump. Never waits.
    pub(crate) fn offer_rows(&self, batch: &Arc<Batch>) {
        enum Do {
            Nothing,
            Send,
            Lag,
            Gather,
            Hold,
            Lose,
        }
        let mut wake = false;
        let mut nudge = false;
        let mut gathers = false;
        {
            let mut state = self.lock();
            if state.closed || state.ending {
                return;
            }
            let now = Instant::now();
            let room = state.has_room(&self.limits);
            let what = match &state.rows {
                RowsState::Live { at } if batch.to <= *at => Do::Nothing,
                RowsState::Live { .. } if state.gathered.len() >= self.limits.held => Do::Lag,
                RowsState::Live { .. } if state.holds > 0 || state.flushing.is_some() || state.gathers(now) || !state.gathered.is_empty() => Do::Gather,
                RowsState::Live { .. } if room => Do::Send,
                RowsState::Live { .. } => Do::Lag,
                RowsState::Catching { at, lost, .. } if batch.to <= *at || *lost => Do::Nothing,
                RowsState::Catching { held, .. } if held.len() >= self.limits.held => Do::Lose,
                RowsState::Catching { .. } => Do::Hold,
                RowsState::Draining { at, held } if batch.to <= held.back().map_or(*at, |last| last.to) => Do::Nothing,
                RowsState::Draining { held, .. } if held.len() >= self.limits.held => Do::Lose,
                RowsState::Draining { .. } => Do::Hold,
                RowsState::Behind { .. } | RowsState::Idle => Do::Nothing,
            };
            match what {
                Do::Nothing => {}
                Do::Send => {
                    state.rows = RowsState::Live { at: batch.to };
                    let bytes = batch.frame(&self.member, state.other_item_counts);
                    state.push(Entry { bytes, kind: Kind::Rows { from: batch.from }, born: None });
                    state.sent_live(now);
                    wake = true;
                }
                Do::Gather => {
                    state.rows = RowsState::Live { at: batch.to };
                    state.gathered.push(batch.clone());
                    gathers = true;
                }
                Do::Lag => {
                    (wake, nudge) = state.lag_now(&self.member, &self.limits);
                }
                Do::Hold => match &mut state.rows {
                    RowsState::Catching { held, .. } => held.push(batch.clone()),
                    RowsState::Draining { held, .. } => {
                        held.push_back(batch.clone());
                        wake = state.drain(&self.member, &self.limits);
                    }
                    _ => {}
                },
                Do::Lose => {
                    match &mut state.rows {
                        RowsState::Catching { held, lost, .. } => {
                            held.clear();
                            *lost = true;
                        }
                        // What is queued stays: the client is behind from
                        // the last batch queued, and is caught up from there
                        // once the queue has gone out.
                        RowsState::Draining { at, .. } => {
                            let from = *at;
                            state.rows = RowsState::Behind { from };
                            nudge = true;
                        }
                        _ => {}
                    }
                    state.lagged += 1;
                }
            }
        }
        if gathers {
            self.gathering.notify_one();
        }
        if wake {
            self.readable.notify_one();
        }
        if nudge {
            self.nudge.notify_one();
        }
    }

    /// From here on the pump's batches are held for this client: a
    /// catch-up to `at` is about to be sent. Called with the copy locked,
    /// so no batch falls between the catch-up and what is held, and with no
    /// answer being packed ([`Conn::holds_rows`]), which the catch-up would
    /// go ahead of.
    pub(crate) fn begin_catching(&self, at: Revision) {
        let mut state = self.lock();
        if !state.closed && !state.ending {
            // None is gathered but while live, and the catch-up holds them.
            state.gathered.clear();
            state.flushing = None;
            state.rows = RowsState::Catching { at, held: Vec::new(), lost: false };
        }
    }

    /// The catch-up has been queued: what was held follows it, as the
    /// queue makes room for it ([`RowsState::Draining`]).
    pub(crate) fn finish_catching(&self) {
        let mut again = false;
        {
            let mut state = self.lock();
            if !matches!(state.rows, RowsState::Catching { .. }) {
                return;
            }
            let RowsState::Catching { at, held, lost } = std::mem::replace(&mut state.rows, RowsState::Idle) else {
                return;
            };
            if lost {
                state.rows = RowsState::Behind { from: at };
                again = true;
            } else {
                state.rows = RowsState::Draining { at, held: held.into() };
                state.drain(&self.member, &self.limits);
            }
        }
        self.readable.notify_one();
        if again {
            self.nudge.notify_one();
        }
    }

    /// The copy was made afresh: whatever this client has must be checked
    /// against the record again.
    pub(crate) fn fall_behind(&self) {
        {
            let mut state = self.lock();
            // Batches still held are of the copy as it was: let go.
            if let RowsState::Draining { at, .. } = state.rows {
                state.rows = RowsState::Live { at };
            }
            if let RowsState::Live { .. } = state.rows {
                state.lag(&self.member, &self.limits);
            }
        }
        self.nudge.notify_one();
    }

    /// The socket has taken nothing for too long. While a catch-up is
    /// being sent, or has been queued and not yet all written, the client
    /// is not marked as behind: a slow line (a phone through the relay)
    /// takes the catch-up in one pass. Only its live pieces and pictures
    /// are dropped. A line that takes nothing at all is still closed after
    /// `dead`.
    pub(crate) fn stalled(&self) {
        let queued = {
            let mut state = self.lock();
            // Behind: the batches still queued are those it was behind
            // after (`Draining` that held too many), and the next catch-up
            // starts after them; kept, never dropped.
            let soft = state.catch_up_unsent > 0 || matches!(state.rows, RowsState::Catching { .. } | RowsState::Draining { .. } | RowsState::Behind { .. });
            state.drop_live(soft, &self.member, &self.limits)
        };
        if queued {
            self.readable.notify_one();
        }
    }

    /// A write that held `count` `caught_up`s ending catch-ups went out.
    pub(crate) fn catch_up_written(&self, count: u32) {
        let mut state = self.lock();
        state.catch_up_unsent = state.catch_up_unsent.saturating_sub(count);
    }

    /// Whether live pieces of a thread up to `upto` are gathered for this
    /// line, which was not sent them yet: its tail is about to let them go.
    pub(crate) fn waits_for(&self, thread: &ThreadId, upto: u64) -> bool {
        self.lock().threads.get(thread).is_some_and(|cursor| cursor.open && cursor.waits && cursor.sent < upto)
    }

    /// One live piece of an open thread: `frame` as it is sent, `size` its
    /// bytes in JSON, as its tail counts them. Called with the thread's tail
    /// locked. Never waits.
    pub(crate) fn offer_piece(&self, thread: &ThreadId, seq: u64, frame: &Bytes, size: usize, born: Instant) {
        let mut wake = false;
        let mut nudge = false;
        let mut gathers = false;
        {
            let mut state = self.lock();
            if state.closed || state.ending {
                return;
            }
            let now = Instant::now();
            let room = state.has_room(&self.limits);
            let Some(cursor) = state.threads.get(thread).copied() else {
                return;
            };
            if !cursor.open || cursor.sent >= seq {
                return;
            }
            if state.gathers(now) {
                // Sent with those that follow, from the tail, joined.
                if let Some(cursor) = state.threads.get_mut(thread) {
                    cursor.waits = true;
                }
                state.pieces_wait = true;
                state.pieces_waiting += 1;
                state.piece_bytes_waiting += size;
                if state.pieces_waiting >= GATHERED_PIECES_MOST || state.piece_bytes_waiting >= GATHERED_PIECE_BYTES_MOST {
                    state.pieces_waiting = 0;
                    state.piece_bytes_waiting = 0;
                    nudge = true;
                }
                gathers = true;
            } else if cursor.sent + 1 == seq && room {
                if let Some(cursor) = state.threads.get_mut(thread) {
                    cursor.sent = seq;
                }
                state.push(Entry {
                    bytes: frame.clone(),
                    kind: Kind::Pieces { thread: thread.clone(), after: seq - 1 },
                    born: Some(born),
                });
                state.sent_live(now);
                wake = true;
            } else if !room {
                (wake, nudge) = state.lag_now(&self.member, &self.limits);
            } else {
                // It lacks earlier pieces: its own task sends them from
                // the tail, this one among them.
                nudge = true;
            }
        }
        if gathers {
            self.gathering.notify_one();
        }
        if wake {
            self.readable.notify_one();
        }
        if nudge {
            self.nudge.notify_one();
        }
    }

    /// Sends what the client lacks of a thread's tail, if it lacks any
    /// and there is room. Called with the tail locked. `after` and `last`
    /// say what the tail holds; `make` builds the message from the piece
    /// to start after, and is told whether live pieces follow.
    pub(crate) fn top_up(&self, thread: &ThreadId, after: u64, last: u64, make: impl FnOnce(u64, bool) -> Bytes) {
        {
            let mut state = self.lock();
            if state.closed || state.ending || !state.has_room(&self.limits) {
                return;
            }
            let Some(cursor) = state.threads.get(thread).copied() else {
                return;
            };
            if !(cursor.open || cursor.warm) {
                return;
            }
            // What the client said in its hello it has of the thread
            // counts the first time, if there is that much.
            let had = if cursor.sent == 0 && cursor.claim <= last { cursor.claim } else { cursor.sent };
            if let Some(cursor) = state.threads.get_mut(thread) {
                cursor.claim = 0;
                cursor.waits = false;
                cursor.sent = had.max(last);
            }
            if last <= had {
                return;
            }
            let bytes = make(had.max(after), cursor.open);
            state.push(Entry { bytes, kind: Kind::Pieces { thread: thread.clone(), after: had }, born: None });
        }
        self.readable.notify_one();
    }

    /// What waits next, for the writer: up to `most` messages and, past
    /// the first, up to `bytes` of them, so one write never holds more
    /// than a slow line takes in a moment. `None` when the line has ended.
    /// Once it has taken any it is not to be dropped before it is done, or
    /// they are lost.
    pub(crate) async fn next(&self, most: usize, bytes: usize) -> Option<Vec<Entry>> {
        loop {
            let waiting = self.readable.notified();
            tokio::pin!(waiting);
            waiting.as_mut().enable();
            let taken = {
                let mut state = self.lock();
                if state.closed {
                    return None;
                }
                let limits = self.limits;
                state.settle_screens(&limits);
                state.writing = !state.queue.is_empty();
                if state.queue.is_empty() {
                    // It fell behind since the last write was looked at.
                    if state.wants_catch_up(&self.limits) {
                        self.nudge.notify_one();
                    }
                    None
                } else {
                    let mut out = Vec::new();
                    let mut taken = 0usize;
                    while out.len() < most {
                        let Some(next) = state.queue.front() else {
                            break;
                        };
                        if !out.is_empty() && taken + next.size() > bytes {
                            break;
                        }
                        let Some(entry) = state.queue.pop_front() else {
                            break;
                        };
                        taken += entry.size();
                        state.left_queue(&entry);
                        if let Kind::Pip { thread, slot, picture: Some(seq) } = &entry.kind {
                            state.screens.written(thread, slot, *seq);
                        }
                        out.push(entry);
                    }
                    // Room was made: batches held behind a catch-up take it.
                    state.drain(&self.member, &limits);
                    Some((out, state.other_item_counts, state.slow.map(|slow| slow.packing)))
                }
            };
            if let Some((out, with_counts, packing)) = taken {
                self.room.notify_waiters();
                return self.packed(out, with_counts, packing).await;
            }
            waiting.await;
        }
    }

    /// What the writer took, with the batches queued unpacked packed
    /// ([`Kind::Run`]): off the async threads when they are large together,
    /// as one batch alone may be. None when that could not be done (the
    /// runtime is stopping, or deflating panicked): the line is ended, as
    /// what was taken is lost, and the client dials again.
    async fn packed(&self, mut entries: Vec<Entry>, with_counts: bool, packing: Option<Packing>) -> Option<Vec<Entry>> {
        let unpacked: usize = entries.iter().filter(|entry| matches!(entry.kind, Kind::Run { .. })).map(Entry::size).sum();
        if unpacked <= PACK_INLINE_MOST {
            for entry in &mut entries {
                entry.pack(&self.member, with_counts, packing);
            }
            return Some(entries);
        }
        let member = self.member.clone();
        let packed = tokio::task::spawn_blocking(move || {
            for entry in &mut entries {
                entry.pack(&member, with_counts, packing);
            }
            entries
        })
        .await;
        if packed.is_err() {
            self.close();
        }
        packed.ok()
    }

    /// After a write went out: whether the client, having been behind, is
    /// reading again and should be caught up.
    pub(crate) fn wants_catch_up(&self) -> bool {
        self.lock().wants_catch_up(&self.limits)
    }
}

/// While kept, no batch is queued for the line ([`Conn::hold_rows`]). Let
/// go, those that waited go: gathered still, when it is not yet their time.
/// Never let go with the line's `flush` held, which it takes.
pub(crate) struct HeldRows(Arc<Conn>);

impl Drop for HeldRows {
    fn drop(&mut self) {
        let conn = &self.0;
        let (wake, behind, waits, later) = {
            let mut state = conn.lock();
            state.holds = state.holds.saturating_sub(1);
            if state.holds > 0 || state.closed || state.ending {
                return;
            }
            let wake = state.drain(&conn.member, &conn.limits);
            (wake, matches!(state.rows, RowsState::Behind { .. }), !state.gathered.is_empty(), state.gathers(Instant::now()))
        };
        conn.room.notify_waiters();
        if wake {
            conn.readable.notify_one();
        }
        if behind {
            conn.nudge.notify_one();
        }
        if waits && later {
            // Their time may have come while they were held, and what woke
            // for it found nothing it could send: it is to look again.
            conn.gathering.notify_one();
        } else if waits && conn.flush(&conn.flush_turn(), MERGED_HARD_MOST, usize::MAX) {
            conn.lock().sent_live(Instant::now());
        }
    }
}

/// Counts of what the feed has done since it started.
#[derive(Default)]
pub(crate) struct Counts {
    pub clients: AtomicU64,
    pub connected: AtomicU64,
    pub refused: AtomicU64,
    /// Frames a line that said hello could not read but that named what
    /// they were for: answered or dropped, the line kept open.
    pub unread_frames: AtomicU64,
    pub batches: AtomicU64,
    pub rows_frames: AtomicU64,
    pub rows_bytes: AtomicU64,
    pub piece_frames: AtomicU64,
    pub piece_bytes: AtomicU64,
    pub other_frames: AtomicU64,
    pub other_bytes: AtomicU64,
    pub catch_ups: AtomicU64,
    pub wholes: AtomicU64,
    pub record_reads: AtomicU64,
    pub snapshot_hits: AtomicU64,
    pub snapshot_misses: AtomicU64,
    pub lagged: AtomicU64,
    pub stalls: AtomicU64,
    pub pieces_in: AtomicU64,
    pub fills: AtomicU64,
    pub holes: AtomicU64,
    pub commands: AtomicU64,
    pub repeats: AtomicU64,
    /// From a piece reaching the feed to its write to a client's socket
    /// returning, in microseconds. Kept only when the feed is told to
    /// measure.
    pub delays: Mutex<Vec<u32>>,
}

impl Counts {
    pub(crate) fn add(counter: &AtomicU64, by: u64) {
        counter.fetch_add(by, Ordering::Relaxed);
    }

    pub(crate) fn get(counter: &AtomicU64) -> u64 {
        counter.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod cut_once {
    use super::*;

    #[test]
    fn a_line_cut_stays_cut_and_says_why_once() {
        let conn = Conn::new(1, MemberId::parse("mem_01JD0000000000000000000011").unwrap(), None, Limits { frames: 8, bytes: 1 << 10, held: 16, low: 2 });
        assert!(!conn.is_cut());
        assert_eq!(conn.take_cut(), None);
        assert!(!conn.is_cut(), "asked, and not cut");

        // Cut twice before it is taken up: the last word is the one told.
        conn.cut("signed out");
        conn.cut("removed");
        assert!(conn.is_cut());
        assert_eq!(conn.take_cut().as_deref(), Some("removed"));
        assert!(conn.is_cut() && !conn.is_closed(), "its goodbye still to leave");

        assert_eq!(conn.take_cut(), None);
        conn.cut("signed out again");
        assert_eq!(conn.take_cut(), None, "the line is ending already");
        assert!(conn.is_cut());
    }
}

#[cfg(test)]
mod deliverables_bound {
    use super::*;

    #[test]
    fn a_slow_clients_deliverables_frames_collapse_into_one_that_says_anything_may_have_changed() {
        let limits = Limits { frames: 4, bytes: 1 << 20, held: 16, low: 2 };
        let conn = Conn::new(1, MemberId::parse("mem_01JD0000000000000000000011").unwrap(), None, limits);
        let queued = |conn: &Conn| conn.lock().queue.iter().filter(|e| matches!(e.kind, Kind::Deliverables)).map(|e| e.bytes.clone()).collect::<Vec<_>>();
        assert!(conn.push_kept(Bytes::from_static(b"answer")));
        for _ in 0..3 {
            assert!(conn.push_deliverables(Bytes::from_static(b"frame"), || panic!("room is left")));
        }
        assert_eq!(queued(&conn).len(), 3);
        // Full: however many more arrive, one frame stands for them all, and
        // what must arrive stays.
        for _ in 0..1_000 {
            assert!(conn.push_deliverables(Bytes::from_static(b"frame"), || Bytes::from_static(b"any")));
            let state = conn.lock();
            assert!(state.queue.len() <= limits.frames, "{}", state.queue.len());
            assert_eq!(state.bytes, state.queue.iter().map(|e| e.bytes.len()).sum::<usize>(), "the bytes counted are those queued");
        }
        assert_eq!(queued(&conn)[0], Bytes::from_static(b"any"));
        assert_eq!(conn.lock().queue.front().map(|e| e.bytes.clone()), Some(Bytes::from_static(b"answer")));
        conn.close();
        assert!(!conn.push_deliverables(Bytes::from_static(b"frame"), || Bytes::from_static(b"any")), "a closed line takes nothing");
    }
}

#[cfg(test)]
mod board_bound {
    use super::*;

    #[test]
    fn a_slow_clients_board_frames_collapse_into_one_gap_at_its_bound() {
        let limits = Limits { frames: 4, bytes: 1 << 20, held: 16, low: 2 };
        let conn = Conn::new(1, MemberId::parse("mem_01JD0000000000000000000011").unwrap(), None, limits);
        for from in [10u64, 20, 30, 40] {
            assert!(conn.push_board(Bytes::from_static(b"frame"), from, |_| panic!("room is left")));
        }
        assert_eq!(conn.board_queued(), [10, 20, 30, 40]);
        // Full: the next collapses every queued board frame into one gap
        // from the oldest of them.
        let mut asked = None;
        conn.push_board(Bytes::from_static(b"frame"), 50, |from| {
            asked = Some(from);
            Bytes::from_static(b"gap")
        });
        assert_eq!(asked, Some(10));
        assert_eq!(conn.board_queued(), [10]);
        // However many more arrive, the queue stays bounded.
        for n in 0..1_000u64 {
            conn.push_board(Bytes::from_static(b"frame"), 60 + n, |from| Bytes::from(format!("gap {from}")));
        }
        assert!(conn.board_queued().len() <= limits.frames, "{:?}", conn.board_queued().len());
        assert_eq!(conn.board_queued()[0], 10, "the gap still starts at the oldest seq not sent");
    }
}

#[cfg(test)]
mod pip_bound {
    use super::*;

    fn thread(n: u8) -> ThreadId {
        ThreadId::parse(&format!("thr_01JD00000000000000000000{n:02}")).unwrap()
    }

    fn opened(conn: &Conn, thread: &ThreadId) {
        conn.lock().threads.insert(thread.clone(), Cursor { open: true, wanted: true, ..Cursor::default() });
    }

    #[test]
    fn a_live_picture_goes_only_to_a_line_with_its_thread_open_and_the_last_one_wins() {
        let limits = Limits { frames: 8, bytes: 1 << 10, held: 16, low: 2 };
        let conn = Conn::new(1, MemberId::parse("mem_01JD0000000000000000000011").unwrap(), None, limits);
        let (a, b) = (thread(1), thread(2));
        // Not open here: passed over.
        assert!(!conn.push_pip(&a, Bytes::from_static(b"a1")));
        opened(&conn, &a);
        assert!(conn.push_pip(&a, Bytes::from_static(b"a1")));
        assert!(conn.push_pip(&a, Bytes::from_static(b"a2")));
        assert_eq!(conn.pips_queued(), std::slice::from_ref(&a), "only the last of a thread's waits");
        assert!(!conn.push_pip(&b, Bytes::from_static(b"b1")), "thread B is not open on this line");
        // Over half the queue: dropped, and the line does not fall behind.
        assert!(!conn.push_pip(&a, Bytes::from(vec![0u8; 600])));
        assert!(conn.pips_queued().is_empty(), "the stale one went with it");
        assert_eq!(conn.lock().lagged, 0);
        // Falling behind drops a waiting picture.
        assert!(conn.push_pip(&a, Bytes::from_static(b"a3")));
        conn.lock().lag(&conn.member, &limits);
        assert!(conn.pips_queued().is_empty());
    }

    #[test]
    fn integration_session_pictures_of_one_thread_keep_one_slot_each() {
        let limits = Limits { frames: 8, bytes: 1 << 10, held: 16, low: 2 };
        let conn = Conn::new(1, MemberId::parse("mem_01JD0000000000000000000011").unwrap(), None, limits);
        let a = thread(1);
        opened(&conn, &a);
        // Computer use and two sessions of one thread: each keeps its last.
        assert!(conn.push_pip(&a, Bytes::from_static(b"cua")));
        assert!(conn.push_pip_slot(&a, "ise_1", Bytes::from_static(b"sim1")));
        assert!(conn.push_pip_slot(&a, "ise_2", Bytes::from_static(b"sim2")));
        assert!(conn.push_pip_slot(&a, "ise_1", Bytes::from_static(b"sim1b")));
        assert_eq!(conn.pips_queued().len(), 3, "one waiting picture per source");
    }

    fn words(thread: &ThreadId, app: &str) -> Arc<ScreenWords> {
        let words = LiveScreenHeld { thread_id: thread.clone(), session_id: None, seq: 1, timestamp_ms: 0, active_app: Some(app.into()), last_action_label: None, url: None, ended: false };
        Arc::new(ScreenWords { words, bytes: Bytes::from_static(b"words") })
    }

    fn screen(size: usize) -> ScreenPicture {
        numbered(1, size)
    }

    fn numbered(seq: u64, size: usize) -> ScreenPicture {
        ScreenPicture { frame: Arc::new(FeedFrame::Unknown), size, seq }
    }

    fn line(limits: Limits, open: &[&ThreadId]) -> Conn {
        let conn = Conn::new(1, MemberId::parse("mem_01JD0000000000000000000011").unwrap(), None, limits);
        for thread in open {
            opened(&conn, thread);
        }
        conn
    }

    fn words_queued(conn: &Conn) -> usize {
        conn.lock().queue.iter().filter(|e| matches!(e.kind, Kind::ScreenHeld { .. })).count()
    }

    /// What the writer takes next: each picture's source and number, and
    /// `words` for what one shows.
    async fn written(conn: &Conn) -> Vec<String> {
        let taken = tokio::time::timeout(Duration::from_secs(5), conn.next(64, 1 << 20)).await.expect("something waits").expect("the line is open");
        taken.iter().map(|e| match &e.kind { Kind::Pip { slot, picture, .. } => format!("{slot}#{}", picture.unwrap_or(0)), Kind::ScreenHeld { .. } => "words".into(), _ => "other".into() }).collect()
    }

    #[test]
    fn pictures_held_back_stay_within_their_bounds_and_leave_the_queue() {
        let limits = Limits { frames: 64, bytes: 1 << 10, held: 16, low: 2 };
        let (a, b) = (thread(1), thread(2));
        let conn = line(limits, &[&a, &b]);
        assert!(!conn.hold_screen(&a, "", &screen(10), &words(&a, "Safari")), "nothing is held back unless asked");
        // One waits as the line turns slow: it goes, a live view's address does not.
        assert!(conn.push_screen(&a, "", &screen(10), &words(&a, "Safari"), Bytes::from_static(b"a1")));
        assert!(conn.push_pip_slot(&a, "live:ise_1", Bytes::from_static(b"url")));
        assert!(conn.set_screens(true, vec![b.clone(), b.clone()]).is_empty());
        assert_eq!(conn.pips_queued().len(), 1);
        assert_eq!(conn.lock().bytes, 3, "and its bytes with it");
        assert_eq!(conn.lock().screens.shown, std::slice::from_ref(&b));
        // Packed before the line turned slow: refused.
        assert!(!conn.push_screen(&a, "", &screen(10), &words(&a, "Safari"), Bytes::from_static(b"a2")));
        assert!(!conn.hold_screen(&b, "", &screen(10), &words(&b, "Safari")), "asked for");

        // Half the queue's bytes at most, the oldest let go; the words stay said.
        for (slot, size) in [("one", 200), ("two", 200), ("three", 200), ("huge", 600)] {
            assert!(conn.hold_screen(&a, slot, &screen(size), &words(&a, "Safari")));
        }
        let kept = |conn: &Conn| conn.screens_held().into_iter().map(|(_, slot, _)| slot).collect::<Vec<_>>();
        assert_eq!(kept(&conn), ["two", "three"], "one too large is not kept, and lets none go");
        assert_eq!(words_queued(&conn), 4);
        for slot in ["one", "two", "three"] {
            assert!(conn.hold_screen(&a, slot, &screen(200), &words(&a, "Safari")));
        }
        assert_eq!(kept(&conn), ["two", "three"]);
        assert_eq!(words_queued(&conn), 4, "said already");
        for n in 0..100 {
            assert!(conn.hold_screen(&a, &format!("slot {n}"), &screen(1), &words(&a, "Safari")));
        }
        assert_eq!(conn.lock().screens.held.len(), HELD_SCREENS_MOST);
        // A longer list than may be asked for is cut.
        conn.set_screens(true, (10..60).map(thread).collect());
        assert_eq!(conn.lock().screens.shown.len(), LIVE_SCREEN_THREADS_MOST);
        // Closed, nothing of the thread is kept or waits; ended, nothing at all.
        assert!(words_queued(&conn) > 0);
        conn.lock().forget_screens(&a);
        assert!(conn.lock().screens.held.is_empty());
        assert_eq!(words_queued(&conn), 0);
        assert_eq!(conn.pips_queued().len(), 1, "a live view's address is no picture");
        assert_eq!(conn.lock().bytes, 3);
        assert!(conn.hold_screen(&a, "", &screen(10), &words(&a, "Safari")));
        conn.close();
        assert!(conn.lock().screens.held.is_empty());
        assert!(!conn.hold_screen(&a, "", &screen(10), &words(&a, "Safari")));
    }

    #[test]
    fn a_released_picture_never_takes_a_newer_ones_place() {
        let limits = Limits { frames: 8, bytes: 1 << 10, held: 16, low: 2 };
        let a = thread(1);
        let conn = line(limits, &[&a]);
        let release = |conn: &Conn| {
            conn.set_screens(true, Vec::new());
            assert!(conn.hold_screen(&a, "", &screen(10), &words(&a, "Safari")));
            let mut released = conn.set_screens(true, vec![a.clone()]);
            assert_eq!(released.len(), 1);
            released.remove(0)
        };
        let first = release(&conn);
        assert!(conn.push_released(&first, Bytes::from_static(b"held")));
        assert!(!conn.push_released(&first, Bytes::from_static(b"held")), "once");
        assert_eq!(conn.pips_queued().len(), 1);
        // A newer one went while it was packed.
        let second = release(&conn);
        assert!(conn.push_screen(&a, "", &numbered(2, 10), &words(&a, "Safari"), Bytes::from_static(b"newer")));
        assert!(!conn.push_released(&second, Bytes::from_static(b"held")));
        assert_eq!(conn.lock().queue.back().map(|e| e.bytes.clone()), Some(Bytes::from_static(b"newer")));
        // Closed, held back again, or its screen gone, meanwhile.
        let third = release(&conn);
        conn.lock().forget_screens(&a);
        assert!(!conn.push_released(&third, Bytes::from_static(b"held")));
        let fourth = release(&conn);
        conn.set_screens(true, Vec::new());
        assert!(!conn.push_released(&fourth, Bytes::from_static(b"held")));
        let fifth = release(&conn);
        assert_eq!(conn.end_screen(None, ""), std::slice::from_ref(&a));
        assert!(!conn.push_released(&fifth, Bytes::from_static(b"held")));
        assert!(conn.pips_queued().is_empty());
    }

    #[tokio::test]
    async fn words_dropped_with_a_backlog_are_said_again() {
        let limits = Limits { frames: 8, bytes: 1 << 10, held: 16, low: 2 };
        let a = thread(1);
        let conn = line(limits, &[&a]);
        conn.set_screens(true, Vec::new());
        assert!(conn.hold_screen(&a, "", &screen(10), &words(&a, "Safari")));
        assert!(conn.hold_screen(&a, "", &screen(10), &words(&a, "Mail")));
        assert_eq!(words_queued(&conn), 1, "the last of a screen's");
        conn.lock().lag(&conn.member, &limits);
        assert_eq!(words_queued(&conn), 0);
        // With no other picture: a screen at rest makes none.
        assert_eq!(written(&conn).await, ["words"]);
        assert!(conn.hold_screen(&a, "", &screen(10), &words(&a, "Mail")));
        assert_eq!(words_queued(&conn), 0, "told of it");
        assert_eq!(conn.lock().lagged, 0, "nor does it make the client fall behind");
    }

    /// Asked for once, a screen at rest makes no other picture: the one held
    /// is owed until the writer takes it, through a stall and a full queue.
    #[tokio::test]
    async fn a_picture_asked_for_is_owed_until_it_is_written() {
        let limits = Limits { frames: 8, bytes: 1 << 10, held: 16, low: 2 };
        let (a, b) = (thread(1), thread(2));
        let conn = line(limits, &[&a, &b]);
        conn.set_screens(true, Vec::new());
        assert!(conn.hold_screen(&a, "one", &numbered(1, 300), &words(&a, "Safari")));
        assert!(conn.hold_screen(&a, "two", &numbered(2, 200), &words(&a, "Mail")));
        let released = conn.set_screens(true, vec![a.clone()]);
        assert_eq!(released.iter().map(|r| r.slot.as_str()).collect::<Vec<_>>(), ["two", "one"], "the newest first");
        assert_eq!(words_queued(&conn), 0, "what was said of them goes: they come");

        // Others held back meanwhile count without them, and let none go.
        for (slot, seq) in [("x", 3), ("y", 4)] {
            assert!(conn.hold_screen(&b, slot, &numbered(seq, 250), &words(&b, "Notes")));
        }
        for n in 0..100 {
            assert!(conn.hold_screen(&b, &format!("slot {n}"), &screen(1), &words(&b, "Notes")));
        }
        assert_eq!(conn.screens_held().iter().filter(|(thread, ..)| thread == &a).count(), 2);

        conn.lock().unqueue(|kind| matches!(kind, Kind::ScreenHeld { .. }));
        conn.lock().screens.held.retain(|held| held.thread == a);
        // Queued, then dropped as the socket takes nothing: queued again.
        for released in &released {
            assert!(conn.push_released(released, Bytes::from(vec![0u8; released.picture.size])));
        }
        assert_eq!(conn.pips_queued().len(), 2);
        conn.stalled();
        assert!(conn.pips_queued().is_empty());
        // No room for them: they wait for it.
        assert!(conn.push_kept(Bytes::from(vec![0u8; 900])));
        assert_eq!(written(&conn).await, ["other"]);
        assert_eq!(written(&conn).await, ["two#2", "one#1"]);
        // Written: owed no more, and nothing is left of them.
        assert!(conn.lock().screens.held.is_empty());
        conn.stalled();
        assert!(conn.pips_queued().is_empty());

        // Held back again, it is told of anew.
        conn.set_screens(true, Vec::new());
        assert!(conn.hold_screen(&a, "one", &numbered(5, 10), &words(&a, "Safari")));
        assert_eq!(words_queued(&conn), 1);
    }

    /// A newer picture is owed in place of the one asked for.
    #[tokio::test]
    async fn a_newer_picture_is_owed_in_its_stead() {
        let limits = Limits { frames: 8, bytes: 1 << 10, held: 16, low: 2 };
        let a = thread(1);
        let conn = line(limits, &[&a]);
        conn.set_screens(true, Vec::new());
        assert!(conn.hold_screen(&a, "", &numbered(1, 10), &words(&a, "Safari")));
        let released = conn.set_screens(false, Vec::new());
        assert!(conn.push_released(&released[0], Bytes::from_static(b"held")));
        assert!(conn.push_kept(Bytes::from(vec![0u8; 900])));
        assert!(!conn.push_screen(&a, "", &numbered(2, 20), &words(&a, "Safari"), Bytes::from_static(b"newer")), "no room now");
        conn.stalled();
        assert_eq!(written(&conn).await, ["other"]);
        assert_eq!(written(&conn).await, ["#2"]);
        // Any other live picture is dropped as ever.
        assert!(conn.push_screen(&a, "", &numbered(3, 20), &words(&a, "Safari"), Bytes::from_static(b"third")));
        conn.stalled();
        assert!(conn.push_kept(Bytes::from_static(b"kept")));
        assert_eq!(written(&conn).await, ["other"]);
        assert!(conn.pips_queued().is_empty());
    }

    /// Words that wait of a picture that is held back no more would list it
    /// as held after it came.
    #[test]
    fn words_that_wait_go_as_the_picture_is_held_back_no_more() {
        let limits = Limits { frames: 64, bytes: 1 << 10, held: 16, low: 2 };
        let (a, b) = (thread(1), thread(2));
        let conn = line(limits, &[&a, &b]);
        let hold = || {
            conn.set_screens(true, Vec::new());
            for thread in [&a, &b] {
                // Too large to keep: there are its words alone.
                assert!(conn.hold_screen(thread, "", &screen(600), &words(thread, "Safari")));
            }
            assert_eq!(words_queued(&conn), 2);
        };
        hold();
        assert!(conn.set_screens(true, vec![a.clone()]).is_empty());
        assert_eq!(words_queued(&conn), 1, "asked for: the other's stay");
        hold();
        assert!(conn.set_screens(false, Vec::new()).is_empty());
        assert_eq!((words_queued(&conn), conn.lock().bytes), (0, 0));
        assert!(conn.lock().screens.held.is_empty());
        hold();
        conn.lock().forget_screens(&b);
        assert_eq!(words_queued(&conn), 1, "closed");
    }

    /// What the client says it has is what it said last, bounded, and of the
    /// threads it has open.
    #[test]
    fn what_a_client_says_it_has_is_not_given_back() {
        let limits = Limits { frames: 64, bytes: 1 << 10, held: 16, low: 2 };
        let (a, b) = (thread(1), thread(2));
        let conn = line(limits, &[&a, &b]);
        let has = |thread: &ThreadId, seq: u64| LiveScreenReceived { thread_id: thread.clone(), session_id: None, seq, timestamp_ms: 0 };
        // The picture its words are said of is numbered 1.
        let back = |thread: &ThreadId| {
            let back = conn.resume_screen(thread, "", &screen(10), &words(thread, "Safari")).is_some();
            conn.lock().screens.held.clear();
            back
        };
        conn.set_screens(true, vec![a.clone(), b.clone()]);
        assert!(back(&a), "it said nothing");
        conn.screens_received(vec![has(&a, 1), has(&b, 2)]);
        assert!(!back(&a) && back(&b), "it has one, and another picture of the other");
        conn.lock().forget_screens(&a);
        assert_eq!(conn.lock().screens.received, [has(&b, 2)], "closed");
        conn.set_screens(true, vec![a.clone(), b.clone()]);
        assert!(back(&a));
        conn.screens_received((0..100).map(|_| has(&b, 2)).chain([has(&a, 1)]).collect());
        assert_eq!(conn.lock().screens.received.len(), LIVE_SCREENS_RECEIVED_MOST);
        assert!(back(&a), "past the most it may say");
        conn.screens_received(Vec::new());
        assert!(conn.lock().screens.received.is_empty());
        // Held back, it is told in words all the same: it may ask for it.
        conn.screens_received(vec![has(&a, 1)]);
        conn.set_screens(true, Vec::new());
        assert!(!back(&a));
        assert_eq!(words_queued(&conn), 1);
    }

    #[test]
    fn a_screen_that_ends_is_held_back_no_more() {
        let limits = Limits { frames: 64, bytes: 1 << 10, held: 16, low: 2 };
        let (a, b) = (thread(1), thread(2));
        let conn = line(limits, &[&a, &b]);
        // A line that holds none back keeps what waits: it is sent each.
        assert!(conn.push_screen(&a, "ise_1", &screen(10), &words(&a, "Safari"), Bytes::from_static(b"a")));
        assert!(conn.end_screen(None, "ise_1").is_empty());
        assert_eq!(conn.pips_queued().len(), 1);

        conn.set_screens(true, vec![b.clone()]);
        for (thread, slot) in [(&a, ""), (&a, "ise_1")] {
            assert!(conn.hold_screen(thread, slot, &screen(10), &words(thread, "Safari")));
        }
        assert!(conn.push_screen(&b, "", &screen(10), &words(&b, "Safari"), Bytes::from_static(b"b")));
        assert_eq!(conn.end_screen(None, "ise_1"), std::slice::from_ref(&a));
        assert!(conn.end_screen(Some(&b), "").is_empty(), "never told of");
        assert!(conn.pips_queued().is_empty(), "what waited of it goes");
        assert_eq!(conn.screens_held(), [(a.clone(), String::new(), 10)], "the desktop's of another thread stays");
        assert_eq!(words_queued(&conn), 1);
        // One that began again meanwhile is not said to be no more.
        conn.push_screen_ended(&a, "", Bytes::from_static(b"ended"));
        assert_eq!(conn.lock().queue.len(), 1);
        conn.push_screen_ended(&a, "ise_1", Bytes::from_static(b"ended"));
        assert_eq!(conn.lock().queue.len(), 2);
    }
}

#[cfg(test)]
mod slow_lines {
    use super::*;
    use std::time::Duration;

    fn member() -> MemberId {
        MemberId::parse("mem_01JD0000000000000000000011").unwrap()
    }

    fn thread(n: u8) -> ThreadId {
        ThreadId::parse(&format!("thr_01JD00000000000000000000{n:02}")).unwrap()
    }

    fn rows_state(conn: &Conn) -> &'static str {
        match conn.lock().rows {
            RowsState::Idle => "idle",
            RowsState::Catching { lost: false, .. } => "catching",
            RowsState::Catching { lost: true, .. } => "lost",
            RowsState::Draining { .. } => "draining",
            RowsState::Live { .. } => "live",
            RowsState::Behind { .. } => "behind",
        }
    }

    #[tokio::test]
    async fn one_write_takes_a_bounded_number_of_bytes_and_always_one_message() {
        let limits = Limits { frames: 1_024, bytes: 64 << 20, held: 16, low: 2 };
        let conn = Conn::new(1, member(), None, limits);
        for _ in 0..10 {
            assert!(conn.push_kept(Bytes::from(vec![0u8; 100 * 1024])));
        }
        // 100 KiB each: two fit 256 KiB, a third does not.
        let taken = conn.next(16, 256 * 1024).await.unwrap();
        assert_eq!(taken.len(), 2);
        // A message larger than the bound still goes, alone.
        let conn = Conn::new(2, member(), None, limits);
        conn.push_kept(Bytes::from(vec![0u8; 1 << 20]));
        conn.push_kept(Bytes::from_static(b"small"));
        assert_eq!(conn.next(16, 256 * 1024).await.unwrap().len(), 1);
        assert_eq!(conn.next(16, 256 * 1024).await.unwrap().len(), 1);
        // Small ones: the count bounds it.
        for _ in 0..40 {
            conn.push_kept(Bytes::from_static(b"small"));
        }
        assert_eq!(conn.next(16, 256 * 1024).await.unwrap().len(), 16);
    }

    #[test]
    fn a_slow_write_while_a_catch_up_is_sent_keeps_the_catch_up_and_what_is_held_behind_it() {
        let limits = Limits { frames: 64, bytes: 1 << 20, held: 16, low: 2 };
        let conn = Conn::new(1, member(), None, limits);
        let open = thread(1);
        conn.lock().threads.insert(open.clone(), Cursor { open: true, wanted: true, sent: 7, ..Cursor::default() });
        conn.begin_catching(Revision(10));
        assert!(conn.push_kept(Bytes::from_static(b"catch-up rows")));
        conn.offer_rows(&Arc::new(Batch::empty(Revision(10), Revision(11))));
        conn.offer_rows(&Arc::new(Batch::empty(Revision(11), Revision(12))));
        conn.offer_piece(&open, 8, &Bytes::from_static(b"piece 8"), 8, Instant::now());
        assert!(conn.push_pip(&open, Bytes::from_static(b"picture")));

        // The socket took nothing for `stall`.
        conn.stalled();
        assert_eq!(rows_state(&conn), "catching", "a slow line still finishes its catch-up");
        assert_eq!(conn.lock().lagged, 0);
        {
            let state = conn.lock();
            let kinds: Vec<&'static str> = state.queue.iter().map(|e| match e.kind { Kind::Kept => "kept", Kind::Pieces { .. } => "pieces", Kind::Pip { .. } => "pip", _ => "other" }).collect();
            assert_eq!(kinds, ["kept"], "live pieces and pictures go; the catch-up stays");
            assert_eq!(state.threads[&open].sent, 7, "the piece dropped is sent again from the tail");
            let RowsState::Catching { held, .. } = &state.rows else { unreachable!() };
            assert_eq!(held.len(), 2);
        }
        // The catch-up ends: what was held follows it, and the line is live.
        conn.finish_catching();
        assert_eq!(rows_state(&conn), "live");
        let rows = conn.lock().queue.iter().filter(|e| matches!(e.kind, Kind::Rows { .. } | Kind::Run { .. })).count();
        assert_eq!(rows, 2);
    }

    #[test]
    fn a_slow_write_on_a_live_line_still_marks_it_behind_once_its_catch_up_has_left() {
        let limits = Limits { frames: 64, bytes: 1 << 20, held: 16, low: 2 };
        let conn = Conn::new(1, member(), None, limits);
        conn.begin_catching(Revision(10));
        conn.lock().push(Entry { bytes: Bytes::from_static(b"caught_up"), kind: Kind::CaughtUp, born: None });
        conn.lock().catch_up_unsent += 1;
        conn.finish_catching();
        conn.offer_rows(&Arc::new(Batch::empty(Revision(10), Revision(11))));
        assert_eq!(rows_state(&conn), "live");
        // Live, but the catch-up's last frame is not written yet: a slow
        // write is still the catch-up's, and the batch after it is kept.
        conn.stalled();
        assert_eq!(rows_state(&conn), "live");
        assert_eq!(conn.lock().lagged, 0);
        assert_eq!(conn.lock().queue.len(), 2);
        // Once it has left, a slow write marks the line as behind.
        conn.catch_up_written(1);
        conn.stalled();
        assert_eq!(rows_state(&conn), "behind");
        assert_eq!(conn.lock().behind_from(), Some(Revision(10)));
        assert_eq!(conn.lock().lagged, 1);
        assert!(!conn.lock().queue.iter().any(|e| matches!(e.kind, Kind::Rows { .. } | Kind::Run { .. })), "the live batch waiting was dropped");
    }

    #[tokio::test]
    async fn a_catch_up_ending_does_not_end_a_later_one_still_queued_behind_it() {
        let limits = Limits { frames: 64, bytes: 1 << 20, held: 16, low: 2 };
        let conn = Conn::new(1, member(), None, limits);
        // Catch-up 1 is queued and its end waits on a slow line; the client
        // goes behind, and catch-up 2 is queued behind it.
        conn.begin_catching(Revision(10));
        assert!(conn.push_caught_up(Bytes::from_static(b"caught_up 1")).await);
        conn.finish_catching();
        conn.fall_behind();
        assert_eq!(rows_state(&conn), "behind");
        conn.begin_catching(Revision(12));
        assert!(conn.push_caught_up(Bytes::from_static(b"caught_up 2")).await);
        conn.finish_catching();
        assert_eq!(rows_state(&conn), "live");
        assert_eq!(conn.lock().catch_up_unsent, 2);
        // Catch-up 1's end is written: catch-up 2's is not, so a slow write is still soft.
        conn.catch_up_written(1);
        conn.stalled();
        assert_eq!(rows_state(&conn), "live");
        assert_eq!(conn.lock().lagged, 1, "only the fall behind counted");
        // Once catch-up 2's end has left too, a slow write sends it behind.
        conn.catch_up_written(1);
        conn.stalled();
        assert_eq!(rows_state(&conn), "behind");
        // Ending the line forgets what was queued.
        conn.close();
        assert_eq!(conn.lock().catch_up_unsent, 0);
    }

    #[tokio::test]
    async fn a_live_piece_with_no_room_while_catching_up_is_sent_again_from_the_tail() {
        let limits = Limits { frames: 2, bytes: 1 << 20, held: 16, low: 0 };
        let conn = Conn::new(1, member(), None, limits);
        let open = thread(1);
        conn.lock().threads.insert(open.clone(), Cursor { open: true, wanted: true, sent: 5, ..Cursor::default() });
        conn.begin_catching(Revision(10));
        // The catch-up fills the queue.
        assert!(conn.push_wait(Bytes::from_static(b"rows 1")).await);
        assert!(conn.push_wait(Bytes::from_static(b"rows 2")).await);
        conn.offer_piece(&open, 6, &Bytes::from_static(b"piece 6"), 8, Instant::now());
        assert_eq!(rows_state(&conn), "catching", "the catch-up goes on: nothing lost");
        assert_eq!(conn.lock().lagged, 0);
        assert_eq!(conn.lock().threads[&open].sent, 5, "the piece is not counted as sent");
        // The writer takes the queue; the tail tops the thread up from what the client has.
        assert_eq!(conn.next(16, 1 << 20).await.unwrap().len(), 2);
        conn.top_up(&open, 0, 6, |after, live| {
            assert_eq!((after, live), (5, true));
            Bytes::from_static(b"pieces 6")
        });
        let queued: Vec<u64> = conn.lock().queue.iter().filter_map(|e| match e.kind { Kind::Pieces { after, .. } => Some(after), _ => None }).collect();
        assert_eq!(queued, [5]);
        assert_eq!(conn.lock().threads[&open].sent, 6);
    }

    /// What the writer takes until the line is live, or `most` writes.
    async fn write_until_live(conn: &Conn, most: usize) -> Vec<Revision> {
        let mut froms = Vec::new();
        for _ in 0..most {
            if rows_state(conn) == "live" && conn.lock().queue.is_empty() {
                break;
            }
            for entry in conn.next(16, 128 * 1024).await.unwrap() {
                if let Kind::Rows { from } = entry.kind {
                    froms.push(from);
                }
            }
        }
        froms
    }

    /// A phone on a slow line takes minutes over its catch-up while a busy
    /// hub batches every 100 ms: the batches held behind it are room for
    /// that (`Config::held_most`), and they go into the queue only as it
    /// makes room (frames here), so batches that come once it is queued
    /// never find the queue full. It goes live once, never behind.
    #[tokio::test]
    async fn a_slow_catch_up_on_a_busy_hub_goes_live_once_and_never_behind() {
        let held = crate::Config::default().held_most;
        assert!(held >= 4_096, "room for minutes of 100 ms batches: {held}");
        let limits = Limits { frames: 1_024, bytes: 8 << 20, held, low: 512 << 10 };
        let conn = Conn::new(1, member(), None, limits);
        conn.begin_catching(Revision(1_000));
        // The catch-up's frames fill most of the queue's frames.
        for _ in 0..1_000 {
            assert!(conn.push_kept(Bytes::from_static(b"catch-up rows")));
        }
        // Five minutes of batches at 100 ms while it is written slowly: the
        // line stalls now and then, softly.
        for n in 0..3_000u64 {
            conn.offer_rows(&Arc::new(Batch::empty(Revision(1_000 + n), Revision(1_001 + n))));
            if n % 100 == 0 {
                conn.stalled();
            }
        }
        assert_eq!(rows_state(&conn), "catching");
        conn.finish_catching();
        assert_eq!(rows_state(&conn), "draining");
        assert_eq!(conn.lock().queue.len(), 1_000, "past three quarters of the bound: none queued yet");
        // Batches keep coming with the queue full, and the line stalls.
        for n in 3_000..3_100u64 {
            conn.offer_rows(&Arc::new(Batch::empty(Revision(1_000 + n), Revision(1_001 + n))));
        }
        conn.stalled();
        assert_eq!(rows_state(&conn), "draining");
        assert_eq!(conn.lock().lagged, 0);
        let froms = write_until_live(&conn, 10_000).await;
        assert_eq!(rows_state(&conn), "live");
        assert_eq!(conn.lock().lagged, 0);
        assert!(!conn.wants_catch_up(), "no second catch-up");
        let expected: Vec<Revision> = (1_000..4_100).map(Revision).collect();
        assert_eq!(froms, expected, "every batch, once, in order");
        // Live: the next batch goes straight out.
        conn.offer_rows(&Arc::new(Batch::empty(Revision(4_100), Revision(4_101))));
        assert_eq!(rows_state(&conn), "live");
        assert_eq!(conn.lock().lagged, 0);
    }

    /// The same at the queue's bound in bytes: the catch-up's last frames
    /// leave it just under, batches wait their turn behind them, and later
    /// ones join them.
    #[tokio::test]
    async fn batches_held_behind_a_catch_up_at_the_bytes_bound_go_out_as_room_comes() {
        let limits = Limits { frames: 1_024, bytes: 1 << 20, held: 64, low: 1 << 16 };
        let conn = Conn::new(1, member(), None, limits);
        conn.begin_catching(Revision(10));
        for _ in 0..4 {
            assert!(conn.push_wait(Bytes::from(vec![0u8; (1 << 18) - 64])).await);
        }
        for n in 0..20u64 {
            conn.offer_rows(&Arc::new(Batch::empty(Revision(10 + n), Revision(11 + n))));
        }
        conn.finish_catching();
        assert_eq!(rows_state(&conn), "draining");
        assert!(conn.lock().bytes < limits.bytes + 64);
        for n in 20..40u64 {
            conn.offer_rows(&Arc::new(Batch::empty(Revision(10 + n), Revision(11 + n))));
        }
        // A live piece meanwhile leaves the rows as they are.
        conn.lock().threads.insert(thread(1), Cursor { open: true, wanted: true, sent: 1, ..Cursor::default() });
        conn.offer_piece(&thread(1), 2, &Bytes::from(vec![0u8; 1 << 10]), 1 << 10, Instant::now());
        assert_eq!(rows_state(&conn), "draining");
        let froms = write_until_live(&conn, 100).await;
        assert_eq!(rows_state(&conn), "live");
        assert_eq!(conn.lock().lagged, 0);
        assert_eq!(froms, (10..50).map(Revision).collect::<Vec<_>>());
    }

    /// A line that lost what it held while draining: three catch-up frames
    /// and three batches queued (10..13, to three quarters of 8 frames),
    /// eight more held, then one too many.
    fn lost_while_draining() -> Conn {
        let limits = Limits { frames: 8, bytes: 1 << 20, held: 8, low: 1 << 20 };
        let conn = Conn::new(1, member(), None, limits);
        conn.begin_catching(Revision(10));
        for _ in 0..3 {
            assert!(conn.push_kept(Bytes::from_static(b"catch-up rows")));
        }
        for n in 0..5u64 {
            conn.offer_rows(&Arc::new(Batch::empty(Revision(10 + n), Revision(11 + n))));
        }
        conn.finish_catching();
        assert_eq!(rows_state(&conn), "draining");
        assert_eq!(conn.lock().queue.len(), 6, "to three quarters of the bound");
        for n in 5..11u64 {
            conn.offer_rows(&Arc::new(Batch::empty(Revision(10 + n), Revision(11 + n))));
        }
        assert_eq!(rows_state(&conn), "draining", "eight held: at the bound");
        conn.offer_rows(&Arc::new(Batch::empty(Revision(21), Revision(22))));
        conn
    }

    /// Past the bound of what is held while it drains, the client is behind
    /// from the last batch queued: what is queued still goes, and the next
    /// catch-up starts after it (a delta from the copy).
    #[test]
    fn too_many_batches_while_draining_send_the_client_behind_from_the_last_queued() {
        let conn = lost_while_draining();
        assert_eq!(rows_state(&conn), "behind");
        assert_eq!(conn.lock().behind_from(), Some(Revision(13)));
        assert_eq!(conn.lock().lagged, 1);
        assert_eq!(conn.lock().queue.len(), 6, "what was queued still goes");
        assert!(conn.wants_catch_up());
    }

    /// Behind, then a slow write: the batches still queued are those the
    /// client is behind after, and stay; only live pieces go.
    #[test]
    fn a_slow_write_after_losing_while_draining_keeps_the_batches_it_is_behind_after() {
        let conn = lost_while_draining();
        let open = thread(1);
        conn.lock().threads.insert(open.clone(), Cursor { open: true, wanted: true, sent: 1, ..Cursor::default() });
        conn.lock().push(Entry { bytes: Bytes::from_static(b"piece 2"), kind: Kind::Pieces { thread: open.clone(), after: 1 }, born: None });
        conn.stalled();
        assert_eq!(rows_state(&conn), "behind");
        assert_eq!(conn.lock().behind_from(), Some(Revision(13)));
        assert_eq!(queued_froms(&conn), [Revision(10), Revision(11), Revision(12)], "the batches waiting stay");
        assert!(!conn.lock().queue.iter().any(|e| matches!(e.kind, Kind::Pieces { .. })), "the live piece went");
        assert_eq!(conn.lock().lagged, 1, "behind once");
    }

    /// The same when a live piece finds no room.
    #[test]
    fn a_piece_with_no_room_after_losing_while_draining_keeps_the_batches_it_is_behind_after() {
        let conn = lost_while_draining();
        let open = thread(1);
        conn.lock().threads.insert(open.clone(), Cursor { open: true, wanted: true, sent: 1, ..Cursor::default() });
        for _ in 0..2 {
            assert!(conn.push_kept(Bytes::from_static(b"an answer")));
        }
        assert!(!conn.lock().has_room(&conn.limits));
        conn.offer_piece(&open, 2, &Bytes::from_static(b"piece 2"), 8, Instant::now());
        assert_eq!(rows_state(&conn), "behind");
        assert_eq!(conn.lock().behind_from(), Some(Revision(13)));
        assert_eq!(queued_froms(&conn), [Revision(10), Revision(11), Revision(12)]);
        assert_eq!(conn.lock().threads[&open].sent, 1, "the piece is sent again from the tail");
    }

    /// The window the feed works in: it reads where the client is behind
    /// from, plans a catch-up from there, and only then holds batches for
    /// it. A slow write in between leaves what is queued, so the catch-up
    /// follows exactly after the batches still on their way.
    #[test]
    fn a_slow_write_between_reading_behind_and_catching_up_leaves_no_gap() {
        let conn = lost_while_draining();
        let from = conn.lock().behind_from().unwrap();
        assert_eq!(from, Revision(13));
        conn.stalled();
        conn.begin_catching(from);
        assert!(conn.push_kept(Bytes::from_static(b"the next catch-up")));
        let order: Vec<String> = conn
            .lock()
            .queue
            .iter()
            .map(|e| match e.kind {
                Kind::Rows { from } => format!("rows {}", from.0),
                _ => String::from_utf8_lossy(&e.bytes).into_owned(),
            })
            .collect();
        assert_eq!(order, ["catch-up rows", "catch-up rows", "catch-up rows", "rows 10", "rows 11", "rows 12", "the next catch-up"]);
    }

    /// The `from` of each batch queued, in order.
    fn queued_froms(conn: &Conn) -> Vec<Revision> {
        conn.lock().queue.iter().filter_map(|e| match e.kind { Kind::Rows { from } => Some(from), _ => None }).collect()
    }

    /// While a long backlog of held batches drains, what the client asks
    /// (an answer, a page, the rows of a thread it opens) and its live
    /// pieces still find room at once: held batches take three quarters of
    /// the queue at most, and take it again as the writer makes room.
    #[tokio::test]
    async fn an_answer_is_queued_at_once_while_a_long_backlog_drains() {
        let limits = Limits { frames: 64, bytes: 1 << 20, held: 4_096, low: 1 << 16 };
        let conn = Conn::new(1, member(), None, limits);
        let open = thread(1);
        conn.lock().threads.insert(open.clone(), Cursor { open: true, wanted: true, sent: 1, ..Cursor::default() });
        conn.begin_catching(Revision(10));
        for _ in 0..10 {
            assert!(conn.push_kept(Bytes::from_static(b"catch-up rows")));
        }
        for n in 0..1_000u64 {
            conn.offer_rows(&Arc::new(Batch::empty(Revision(10 + n), Revision(11 + n))));
        }
        conn.finish_catching();
        assert_eq!(rows_state(&conn), "draining");
        assert_eq!(conn.lock().queue.len(), 48, "three quarters of 64");
        let answered = tokio::time::timeout(Duration::from_millis(50), conn.push_wait(Bytes::from_static(b"an answer"))).await;
        assert_eq!(answered.ok(), Some(true), "queued at once, not after the backlog");
        conn.offer_piece(&open, 2, &Bytes::from_static(b"piece 2"), 8, Instant::now());
        assert_eq!(conn.lock().threads[&open].sent, 2, "a live piece is queued too");
        // The writer takes some: held batches take the room again, to three
        // quarters, and an answer still goes in at once.
        conn.next(16, 1 << 20).await.unwrap();
        assert_eq!(conn.lock().queue.len(), 48);
        let answered = tokio::time::timeout(Duration::from_millis(50), conn.push_wait(Bytes::from_static(b"another"))).await;
        assert_eq!(answered.ok(), Some(true));
        // A writer waiting on a full queue is let go when room is made.
        for _ in 0..15 {
            conn.push_kept(Bytes::from_static(b"filler"));
        }
        assert!(!conn.lock().has_room(&conn.limits));
        let waiting = conn.push_wait(Bytes::from_static(b"waits for room"));
        tokio::pin!(waiting);
        assert!(tokio::time::timeout(Duration::from_millis(20), &mut waiting).await.is_err(), "no room yet");
        let (taken, waited) = tokio::join!(conn.next(16, 1 << 20), tokio::time::timeout(Duration::from_secs(1), &mut waiting));
        assert!(taken.is_some());
        assert_eq!(waited.ok(), Some(true), "room made below the bound lets it in");
        assert_eq!(conn.lock().lagged, 0);
        let froms = write_until_live(&conn, 1_000).await;
        assert_eq!(rows_state(&conn), "live");
        // The first batches went out with the writes above; the rest follow
        // each once, in order, to the last.
        assert_eq!(froms.last(), Some(&Revision(1_009)));
        assert!(froms.windows(2).all(|pair| pair[1].0 == pair[0].0 + 1), "every batch once, in order");
        assert_eq!(conn.lock().lagged, 0);
    }

    /// A slow write while draining drops the live pieces waiting, and the
    /// held batches take the room made.
    #[test]
    fn a_slow_write_while_draining_lets_held_batches_take_the_room_it_made() {
        let limits = Limits { frames: 8, bytes: 1 << 20, held: 64, low: 1 << 20 };
        let conn = Conn::new(1, member(), None, limits);
        let open = thread(1);
        conn.lock().threads.insert(open.clone(), Cursor { open: true, wanted: true, sent: 1, ..Cursor::default() });
        conn.begin_catching(Revision(10));
        conn.lock().push(Entry { bytes: Bytes::from_static(b"piece 2"), kind: Kind::Pieces { thread: open.clone(), after: 1 }, born: None });
        for _ in 0..5 {
            assert!(conn.push_kept(Bytes::from_static(b"catch-up rows")));
        }
        for n in 0..5u64 {
            conn.offer_rows(&Arc::new(Batch::empty(Revision(10 + n), Revision(11 + n))));
        }
        conn.finish_catching();
        assert_eq!(conn.lock().queue.len(), 6, "three quarters of 8");
        conn.stalled();
        assert_eq!(rows_state(&conn), "draining");
        let rows = conn.lock().queue.iter().filter(|e| matches!(e.kind, Kind::Rows { .. } | Kind::Run { .. })).count();
        assert_eq!(rows, 1, "the piece's room went to a held batch");
        assert!(!conn.lock().queue.iter().any(|e| matches!(e.kind, Kind::Pieces { .. })));
    }

    #[test]
    fn too_many_batches_held_behind_a_catch_up_still_send_the_client_behind() {
        let limits = Limits { frames: 64, bytes: 1 << 20, held: 4, low: 2 };
        let conn = Conn::new(1, member(), None, limits);
        conn.begin_catching(Revision(10));
        for n in 0..6u64 {
            conn.offer_rows(&Arc::new(Batch::empty(Revision(10 + n), Revision(11 + n))));
        }
        assert_eq!(rows_state(&conn), "lost");
        conn.finish_catching();
        assert_eq!(rows_state(&conn), "behind");
        // From the catch-up's own revision: what comes next is a delta
        // from the copy, never everything again.
        assert_eq!(conn.lock().behind_from(), Some(Revision(10)));
    }
}

/// Review 1 P2-5: a terminal's output on a line keeps within the line's own
/// terminal budget, far below its whole queue, so a chatty terminal is told
/// it lagged before it starves the line's other sync; what is written frees
/// the budget again; a push that waits for room is let in once room is made.
#[cfg(test)]
mod terminal_budget {
    use super::*;

    fn line(limits: Limits) -> Arc<Conn> {
        Arc::new(Conn::new(1, MemberId::parse("mem_01JD0000000000000000000011").unwrap(), None, limits))
    }

    #[test]
    fn terminal_output_keeps_within_its_frames_and_bytes() {
        let conn = line(Limits { frames: 1_024, bytes: 8 * 1024 * 1024, held: 16, low: 2 });
        let mut pushed = 0;
        while conn.try_push_terminal(Bytes::from_static(b"echo")) {
            pushed += 1;
            assert!(pushed <= TERMINAL_FRAMES_MOST, "past its frames");
        }
        assert_eq!(pushed, TERMINAL_FRAMES_MOST);
        // The line's other sync still has the rest of the queue.
        assert!(conn.try_push_kept(Bytes::from_static(b"an answer")));

        let conn = line(Limits { frames: 1_024, bytes: 8 * 1024 * 1024, held: 16, low: 2 });
        let piece = Bytes::from(vec![b'x'; 64 * 1024]);
        let mut pushed = 0;
        while conn.try_push_terminal(piece.clone()) {
            pushed += 1;
        }
        assert_eq!(pushed, TERMINAL_BYTES_MOST / piece.len());
        assert_eq!(conn.terminal_queued(), (pushed, pushed * piece.len()));
        // What is written frees the budget.
        let written = conn.lock().queue.pop_front().unwrap();
        conn.lock().left_queue(&written);
        assert!(conn.try_push_terminal(piece.clone()));
        // What ends the line frees it all.
        conn.close();
        assert_eq!(conn.terminal_queued(), (0, 0));
    }

    #[tokio::test]
    async fn a_waiting_push_is_let_in_once_room_is_made() {
        let conn = line(Limits { frames: 1_024, bytes: 8 * 1024 * 1024, held: 16, low: 2 });
        while conn.try_push_terminal(Bytes::from_static(b"k")) {}
        let waiting = {
            let conn = conn.clone();
            tokio::spawn(async move { conn.push_terminal_wait(Bytes::from_static(b"replay"), &|| true).await })
        };
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!waiting.is_finished(), "let in with no room");
        // The writer takes some: room is made.
        let taken = conn.next(16, 1 << 20).await.unwrap();
        assert_eq!(taken.len(), 16);
        assert_eq!(tokio::time::timeout(std::time::Duration::from_secs(5), waiting).await.unwrap().unwrap(), Queued::Sent);
        // Its sender no longer wants it once room is made: nothing queued.
        while conn.try_push_terminal(Bytes::from_static(b"k")) {}
        let wanted = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let waiting = {
            let (conn, wanted) = (conn.clone(), wanted.clone());
            tokio::spawn(async move { conn.push_terminal_wait(Bytes::from_static(b"stale"), &move || wanted.load(std::sync::atomic::Ordering::SeqCst)).await })
        };
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        wanted.store(false, std::sync::atomic::Ordering::SeqCst);
        let queued_before = conn.terminal_queued();
        conn.next(16, 1 << 20).await.unwrap();
        assert_eq!(tokio::time::timeout(std::time::Duration::from_secs(5), waiting).await.unwrap().unwrap(), Queued::Withdrawn);
        assert_eq!(conn.terminal_queued().0, queued_before.0 - 16, "a withdrawn frame was queued");
        // A line that ends lets a waiting push go.
        while conn.try_push_terminal(Bytes::from_static(b"k")) {}
        let waiting = {
            let conn = conn.clone();
            tokio::spawn(async move { conn.push_terminal_wait(Bytes::from_static(b"replay"), &|| true).await })
        };
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        conn.close();
        assert_eq!(tokio::time::timeout(std::time::Duration::from_secs(5), waiting).await.unwrap().unwrap(), Queued::Ended);
    }
}

#[cfg(test)]
mod gathering {
    use super::*;
    use futures_util::FutureExt;

    const LIMITS: Limits = Limits { frames: 4, bytes: 1 << 20, held: 16, low: 1 << 20 };

    /// A line on a slow link, caught up at 1, its live changes gathered for good once one went.
    fn slow() -> Arc<Conn> {
        let conn = Arc::new(Conn::new(1, MemberId::parse("mem_01JD0000000000000000000011").unwrap(), None, LIMITS));
        conn.begin_catching(Revision(1));
        conn.finish_catching();
        conn.pace(Some(Slow { every: Duration::from_secs(3_600), packing: Packing { level: 6, ..Packing::default() } }));
        conn
    }

    fn batch(from: u64) -> Arc<Batch> {
        Arc::new(Batch::empty(Revision(from), Revision(from + 1)))
    }

    /// Where each batch queued starts.
    fn queued(conn: &Conn) -> Vec<u64> {
        conn.lock().queue.iter().filter_map(|e| match e.kind { Kind::Rows { from } | Kind::Run { from, .. } => Some(from.0), _ => None }).collect()
    }

    #[test]
    fn the_first_batch_goes_at_once_and_those_after_it_as_one() {
        let conn = slow();
        for from in 1..5 {
            conn.offer_rows(&batch(from));
        }
        assert_eq!(queued(&conn), [1]);
        conn.flush_gathered();
        assert_eq!(queued(&conn), [1, 2], "2 to 5 as one");
        conn.offer_rows(&batch(5));
        assert_eq!(queued(&conn), [1, 2], "gathered again");
        conn.pace(None);
        assert_eq!(queued(&conn), [1, 2, 5]);
        conn.offer_rows(&batch(6));
        assert_eq!(queued(&conn), [1, 2, 5, 6]);
    }

    /// With no room for them the client is behind from the first gathered,
    /// though it counts as having them.
    #[test]
    fn batches_gathered_with_no_room_for_them_are_what_it_is_behind_from() {
        let conn = slow();
        conn.offer_rows(&batch(1));
        for from in 2..4 {
            conn.offer_rows(&batch(from));
        }
        for _ in 0..3 {
            conn.push_kept(Bytes::from_static(b"an answer"));
        }
        // Its first batch went out.
        {
            let mut state = conn.lock();
            let entry = state.queue.pop_front().unwrap();
            state.left_queue(&entry);
        }
        conn.push_kept(Bytes::from_static(b"an answer"));
        conn.flush_gathered();
        assert_eq!(conn.lock().behind_from(), Some(Revision(2)));
        assert!(conn.lock().gathered.is_empty());
        assert!(nudged(&conn));
    }

    /// While an answer read from the copy is packed, no batch goes, on a
    /// line slow or no longer; and one that fell behind is not caught up.
    #[test]
    fn no_batch_goes_ahead_of_an_answer_being_packed() {
        let conn = slow();
        conn.offer_rows(&batch(1));
        conn.offer_rows(&batch(2));
        let held = conn.hold_rows(2).unwrap();
        let second = conn.hold_rows(2).unwrap();
        assert!(conn.hold_rows(2).is_none(), "as many as may be");
        conn.flush_gathered();
        conn.pace(None);
        conn.offer_rows(&batch(3));
        assert_eq!(queued(&conn), [1]);
        drop(held);
        assert_eq!(queued(&conn), [1], "one is packed still");
        drop(second);
        assert_eq!(queued(&conn), [1, 2], "2 and 3 as one");

        let held = conn.hold_rows(1).unwrap();
        conn.fall_behind();
        assert!(!conn.wants_catch_up(), "a catch-up would go ahead of it");
        drop(held);
        assert!(conn.wants_catch_up());
    }

    fn nudged(conn: &Conn) -> bool {
        conn.nudged().now_or_never().is_some()
    }

    /// The batches gathered while an answer was packed go though their time
    /// came meanwhile, and a live piece began another spell of gathering.
    #[tokio::test]
    async fn batches_whose_time_came_while_an_answer_was_packed_are_not_left() {
        let conn = slow();
        conn.pace(Some(Slow { every: Duration::from_millis(100), packing: Packing::default() }));
        let open = ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
        conn.lock().threads.insert(open.clone(), Cursor { open: true, wanted: true, sent: 1, ..Cursor::default() });
        let task = tokio::spawn({
            let conn = conn.clone();
            async move {
                loop {
                    conn.gathered().await;
                    conn.flush_gathered();
                }
            }
        });
        conn.offer_rows(&batch(1));
        let held = conn.hold_rows(1).unwrap();
        conn.offer_rows(&batch(2));
        // Its time comes, and nothing may go yet.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(queued(&conn), [1]);
        conn.offer_piece(&open, 2, &Bytes::from_static(b"piece 2"), 8, Instant::now());
        assert!(conn.lock().gathers(Instant::now()), "another spell began");
        drop(held);
        let sent = async {
            while queued(&conn) != [1, 2] {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(5), sent).await.expect("they go once the spell ends");
        task.abort();
    }

    /// Too many gathered, with nothing queued: no write follows that would
    /// see that the client is behind, so its own task is told at once.
    #[test]
    fn a_line_that_gathers_too_many_is_caught_up_though_nothing_is_queued() {
        let conn = slow();
        conn.offer_rows(&batch(1));
        conn.lock().empty();
        for from in 2..2 + LIMITS.held as u64 {
            conn.offer_rows(&batch(from));
        }
        assert!(!nudged(&conn));
        assert_eq!(conn.lock().behind_from(), None);
        conn.offer_rows(&batch(2 + LIMITS.held as u64));
        assert_eq!(conn.lock().behind_from(), Some(Revision(2)));
        assert!(conn.lock().queue.is_empty());
        assert!(conn.wants_catch_up() && nudged(&conn));
    }

    /// While a write is under way its end sees to a client that fell behind,
    /// and one that falls behind just after that is seen to before the
    /// writer waits.
    #[test]
    fn a_client_that_falls_behind_during_a_write_is_caught_up_after_it() {
        let conn = slow();
        conn.offer_rows(&batch(1));
        assert_eq!(conn.next(16, 1 << 20).now_or_never().flatten().map(|taken| taken.len()), Some(1));
        for from in 2..3 + LIMITS.held as u64 {
            conn.offer_rows(&batch(from));
        }
        assert!(conn.wants_catch_up() && !nudged(&conn), "it takes nothing yet");
        assert!(conn.next(16, 1 << 20).now_or_never().is_none(), "nothing to write");
        assert!(nudged(&conn));
    }

    /// Batches are packed with the queue not locked: those that come
    /// meanwhile go after them, and what is let go meanwhile is not queued.
    #[test]
    fn batches_being_packed_keep_their_place_or_are_let_go() {
        let conn = slow();
        for from in 1..4 {
            conn.offer_rows(&batch(from));
        }
        let packed = |(batches, packing): (Vec<Arc<Batch>>, Option<Packing>)| Batch::merged(&batches, &conn.member, false, packing, MERGED_HARD_MOST, usize::MAX).unwrap();
        let bytes = packed(conn.begin_flush().unwrap());
        conn.pace(Some(Slow { every: Duration::ZERO, packing: Packing::default() }));
        conn.lock().gather_until = None;
        conn.offer_rows(&batch(4));
        assert_eq!(queued(&conn), [1], "the one that came does not pass them");
        assert!(conn.end_flush(bytes));
        assert_eq!(queued(&conn), [1, 2]);
        conn.flush_gathered();
        assert_eq!(queued(&conn), [1, 2, 4]);

        conn.lock().empty();
        conn.offer_rows(&batch(5));
        conn.lock().empty();
        conn.lock().gather_until = Some(Instant::now() + Duration::from_secs(3_600));
        conn.offer_rows(&batch(6));
        let bytes = packed(conn.begin_flush().unwrap());
        conn.offer_rows(&batch(7));
        conn.fall_behind();
        assert_eq!(conn.lock().behind_from(), Some(Revision(6)), "those being packed were not sent");
        assert!(!conn.end_flush(bytes));
        assert!(queued(&conn).is_empty());
    }

    /// Batches held behind a catch-up wait for an answer being packed too.
    #[test]
    fn batches_behind_a_catch_up_wait_for_an_answer_being_packed() {
        let conn = slow();
        conn.begin_catching(Revision(5));
        for from in 5..8 {
            conn.offer_rows(&batch(from));
        }
        let held = conn.hold_rows(1).unwrap();
        conn.finish_catching();
        assert!(queued(&conn).is_empty());
        drop(held);
        assert_eq!(queued(&conn), [5], "as one");
        assert!(matches!(conn.lock().rows, RowsState::Live { at: Revision(8) }));
    }

    /// What the writer takes next, as it reads on the wire.
    fn taken(conn: &Conn) -> Vec<pill_proto::client::Rows> {
        let entries = conn.next(16, 1 << 20).now_or_never().flatten().expect("something waits");
        entries
            .iter()
            .map(|entry| match (&entry.kind, crate::codec::decode(&entry.bytes, 1 << 20).unwrap()) {
                (Kind::Rows { .. }, FeedFrame::Rows(rows)) => rows,
                other => panic!("{other:?}"),
            })
            .collect()
    }

    /// Batches held behind a catch-up are queued as they are, and packed as
    /// the writer takes them: the pump, with the copy locked, waits for the
    /// queue's lock, never for the packing.
    #[test]
    fn batches_behind_a_catch_up_are_packed_by_the_writer_not_under_the_queues_lock() {
        let conn = slow();
        conn.begin_catching(Revision(5));
        for from in 5..8 {
            conn.offer_rows(&batch(from));
        }
        conn.finish_catching();
        {
            let state = conn.lock();
            assert!(matches!(&state.queue[0].kind, Kind::Run { batches, .. } if batches.0.len() == 3), "{:?}", state.queue[0].kind);
            assert!(state.queue[0].bytes.is_empty(), "nothing was packed yet");
            assert_eq!(state.bytes, 3, "and it counts for its size meanwhile");
        }
        // One that comes meanwhile goes after them.
        conn.offer_rows(&batch(8));
        let spans: Vec<_> = taken(&conn).iter().map(|rows| (rows.from, rows.to)).collect();
        assert_eq!(spans, [(Some(Revision(5)), Some(Revision(8))), (Some(Revision(8)), Some(Revision(9)))]);
        assert_eq!(conn.lock().bytes, 0);
    }

    /// A slow line with batches of about `sizes` bytes of JSON each held
    /// behind a catch-up from 5, queued unpacked, and an answer after them.
    fn queued_unpacked(sizes: &[usize]) -> Arc<Conn> {
        let conn = slow();
        conn.begin_catching(Revision(5));
        for (from, size) in (5..).zip(sizes) {
            let row = pill_proto::RowRef::new(pill_proto::RowKind::Thread, format!("{from}{}", "x".repeat(*size)));
            conn.offer_rows(&Arc::new(Batch::gone(Revision(from), Revision(from + 1), row)));
        }
        conn.finish_catching();
        assert!(conn.lock().queue.iter().all(|entry| matches!(entry.kind, Kind::Run { .. })));
        assert!(conn.try_push_kept(Bytes::from_static(b"an answer")));
        conn
    }

    /// Batches large together, be it one alone or several runs, are packed
    /// on a thread that may block, and go in their order; small ones are
    /// packed by the writer itself.
    #[test]
    fn large_batches_are_packed_off_the_async_threads() {
        let runtime = tokio::runtime::Builder::new_current_thread().max_blocking_threads(1).build().unwrap();
        let _in = runtime.enter();
        for (sizes, runs, apart) in [(&[70 * 1024][..], 1, true), (&[30 * 1024; 3][..], 3, true), (&[30 * 1024; 2][..], 2, false)] {
            let conn = queued_unpacked(sizes);
            assert_eq!(queued(&conn).len(), runs);
            // The one thread that may block is taken until it is let go.
            let (let_go, kept) = std::sync::mpsc::channel::<()>();
            tokio::task::spawn_blocking(move || kept.recv());
            let mut next = std::pin::pin!(conn.next(16, 1 << 20));
            let at_once = next.as_mut().now_or_never();
            assert_eq!(at_once.is_none(), apart, "{sizes:?}");
            drop(let_go);
            let entries = at_once.unwrap_or_else(|| runtime.block_on(next)).expect("the line is open");
            let (answer, rows) = entries.split_last().unwrap();
            assert_eq!(&answer.bytes[..], b"an answer");
            let spans: Vec<_> = rows
                .iter()
                .map(|entry| match (&entry.kind, crate::codec::decode(&entry.bytes, 1 << 20).unwrap()) {
                    (Kind::Rows { .. }, FeedFrame::Rows(rows)) => (rows.from.unwrap().0, rows.to.unwrap().0, rows.changes.len()),
                    other => panic!("{other:?}"),
                })
                .collect();
            assert_eq!(spans, (5..).take(runs).map(|from| (from, from + 1, 1)).collect::<Vec<_>>());
            assert_eq!(conn.lock().bytes, 0);
        }
    }

    /// Batches that could not be packed are not passed over: the line ends.
    #[test]
    fn a_line_ends_when_its_batches_cannot_be_packed() {
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let handle = runtime.handle().clone();
        let _in = handle.enter();
        runtime.shutdown_background();
        let conn = queued_unpacked(&[70 * 1024]);
        assert!(matches!(conn.next(16, 1 << 20).now_or_never(), Some(None)));
        assert!(conn.lock().closed);
    }

    /// Dropped before the writer took them, they are what the client is
    /// behind from, as any batch is; kept, where a slow write keeps batches.
    #[test]
    fn batches_queued_unpacked_are_kept_or_let_go_as_any_other() {
        let conn = slow();
        conn.begin_catching(Revision(5));
        for from in 5..8 {
            conn.offer_rows(&batch(from));
        }
        conn.finish_catching();
        assert!(matches!(conn.lock().rows, RowsState::Live { at: Revision(8) }));
        conn.fall_behind();
        assert_eq!(conn.lock().behind_from(), Some(Revision(5)));
        assert!(queued(&conn).is_empty());
        assert_eq!(conn.lock().bytes, 0);

        // Draining still, as the queue has no room for the rest: they stay.
        let conn = slow();
        conn.begin_catching(Revision(5));
        for from in 5..8 {
            conn.offer_rows(&batch(from));
        }
        conn.finish_catching();
        conn.lock().rows = RowsState::Draining { at: Revision(8), held: VecDeque::new() };
        conn.stalled();
        assert_eq!(queued(&conn), [5]);
        assert_eq!(conn.lock().lagged, 0);
    }

    /// The counts of items in no outcome that batches held behind a slow
    /// line's catch-up changed go with them, each as the last left it, to a
    /// client that takes them alone.
    #[test]
    fn batches_behind_a_catch_up_say_the_last_counts_of_items_in_no_outcome() {
        let project = |n: u8| pill_proto::ProjectId::parse(&format!("prj_01JD00000000000000000000{n:02}")).unwrap();
        for takes in [true, false] {
            let conn = slow();
            conn.lock().other_item_counts = takes;
            conn.begin_catching(Revision(5));
            for (from, counts) in [(5, vec![(project(1), 3), (project(2), 1)]), (6, vec![(project(1), 4)]), (7, vec![(project(2), 0)])] {
                conn.offer_rows(&Arc::new(Batch::counting(Revision(from), Revision(from + 1), counts)));
            }
            conn.offer_rows(&batch(8));
            conn.finish_catching();
            let rows = taken(&conn);
            assert_eq!(rows.len(), 1, "as one");
            assert_eq!((rows[0].from, rows[0].to), (Some(Revision(5)), Some(Revision(9))));
            let last = [(project(1), 4), (project(2), 0)].into_iter().collect();
            assert_eq!(rows[0].other_items, takes.then_some(last), "a count of none left is said too");
        }
    }

    /// Answers packed at once may be done in any order, each naming what it
    /// answers: the batches wait for the last of them, whichever it is.
    #[test]
    fn answers_done_out_of_order_keep_every_batch_behind_the_last() {
        let conn = slow();
        conn.offer_rows(&batch(1));
        let first = conn.hold_rows(2).unwrap();
        conn.offer_rows(&batch(2));
        let second = conn.hold_rows(2).unwrap();
        conn.pace(None);
        conn.offer_rows(&batch(3));
        for (held, answer) in [(second, &b"second"[..]), (first, b"first")] {
            assert!(conn.try_push_kept(Bytes::from_static(answer)));
            assert_eq!(queued(&conn), [1]);
            drop(held);
        }
        let order: Vec<String> = conn
            .lock()
            .queue
            .iter()
            .map(|e| match e.kind {
                Kind::Rows { from } | Kind::Run { from, .. } => format!("rows {}", from.0),
                _ => String::from_utf8_lossy(&e.bytes).into_owned(),
            })
            .collect();
        assert_eq!(order, ["rows 1", "second", "first", "rows 2"]);
    }

    /// Who waits for the answers being packed goes on once the last is, or
    /// is told that the line ended.
    #[test]
    fn a_wait_for_answers_being_packed_ends_with_the_last_or_the_line() {
        let conn = slow();
        assert_eq!(conn.rows_let_go().now_or_never(), Some(true));
        let (first, second) = (conn.hold_rows(2).unwrap(), conn.hold_rows(2).unwrap());
        let mut waiting = std::pin::pin!(conn.rows_let_go());
        assert!(waiting.as_mut().now_or_never().is_none());
        drop(first);
        assert!(waiting.as_mut().now_or_never().is_none());
        drop(second);
        assert_eq!(waiting.as_mut().now_or_never(), Some(true));

        let _held = conn.hold_rows(1).unwrap();
        let mut waiting = std::pin::pin!(conn.rows_let_go());
        assert!(waiting.as_mut().now_or_never().is_none());
        conn.close();
        assert_eq!(waiting.as_mut().now_or_never(), Some(false));
    }
}
