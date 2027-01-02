//! The one connection to the hub.
//!
//! The node dials out and keeps one WebSocket. Nothing dials in. When the
//! connection drops the node dials again, waiting a little longer each time,
//! and when it is back sends again everything the hub has not acknowledged.
//!
//! Five kinds of frame go out:
//!
//! - **kept** pieces of threads' lists, read from the store in the order they
//!   were made. A piece stays in the store until the hub acknowledges it, so
//!   a drop loses nothing and a reconnect repeats at most what was in flight.
//! - **live frames** of computer use ([`Link::pip`]): one per thread at
//!   most, the latest replacing the one before in place, sent only when
//!   nothing else waits and never kept across a reconnect. A slow line
//!   drops pictures, never pieces, tool calls, answers or heartbeats.
//! - **loose** frames that say how things are now (a thread's state, a quiet
//!   turn, what became of an order). They are held in memory and sent when
//!   there is a connection. A thread's state, the context it has used, the
//!   messages held for it, whether nobody asked for its last turn and how
//!   each folder of past sessions stands are sent whole again after every
//!   reconnect, and so is every question to the hub that is still waiting
//!   for its answer: a helper that wants to start, a call of one of the
//!   hub's tools.
//! - **bulk** frames that answer a read ([`BulkLines`]): pieces of files,
//!   pages of folders, past sessions and changes, matches of a search. They
//!   wait in their own lane and go last, a bounded turn at a time, after
//!   states, answers, kept pieces and jobs' output, so a file pulled a
//!   megabyte at a time never holds those back. Small reads go ahead of
//!   large pieces; a frame the hub has stopped waiting for ([`BULK_TTL`]) is
//!   let go unsent.
//! - **bundle** frames of a branch handoff the hub reads ([`BundleLines`]):
//!   up to a megabyte each, one a turn beside the bulk frames, so a branch
//!   published over a slow line never holds back a call of the hub's tools.
//!   The hub waits for each far longer than for a read, and so do they.
//!
//! Each turn of the writer beats first when a heartbeat is due, then sends
//! states, contexts, held messages, how the folders of past sessions stand,
//! the gateway tunnel's frames and loose frames and flushes them, before any
//! kept piece or bulk frame.
//!
//! The same session runs over a connection the node accepted: a sandbox
//! server (`pill-node sandbox-server`, [`serve_ws`]) is dialled by its hub.
//! There one session stands at a time; a new one replaces it without a
//! running turn noticing, and the gateway tunnel's frames
//! ([`crate::gateway_tunnel`]) ride beside the rest.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use pill_proto::{JobId, ThreadId};
use pill_proto::wire::JobOut;
// What the queues' tests (`use super::*`) name, beside the queues.
#[cfg(test)]
use pill_proto::RoutineId;
#[cfg(test)]
use pill_proto::wire::{JobOutKind, JobStream};
// The line's queues live in `pill_proto::link_queue`, so model tests drive
// the very queues this link drains (pill/tear-hosts, `node-link`).
pub use pill_proto::link_queue::{BULK_INTERACTIVE_MAX, BULK_LIMIT, BULK_SMALL_BURST, BULK_SMALL_MAX, BULK_SMALL_TURN, BULK_TURN_BYTES, JOB_HELD, JOB_RATE, JOB_TURN, ROUTINE_CONTROL_HELD, ROUTINE_EVENTS_HELD, ROUTINE_RATE, ROUTINE_TURN};
use pill_proto::link_queue::{BulkLines, BulkTaken, BundleLines, JobLines, RoutineLines};
use pill_proto::wire::{ContextFrame, Heartbeat, HeldFrame, Hello, HubFrame, LiveState, NodeFrame, SourceStateFrame, StateFrame, Welcome, WIRE_FEATURES, WIRE_MIN_VERSION, WIRE_VERSION};
use tokio::sync::{Notify, mpsc, watch};
use tokio_tungstenite::tungstenite::Message;

use crate::node::{Node, now_ms};
use crate::{drive, engine};

/// How many loose frames are held while there is no connection.
const LOOSE_LIMIT: usize = 10_000;
/// How many kept pieces are read from the store at a time.
const READ_AT_ONCE: usize = 256;
/// How many frames of rows of past sessions wait for room on the line.
const ROWS_WAITING: usize = 4;
/// How soon held job output is looked at again while it waits on its rate.
const JOB_AGAIN: Duration = Duration::from_millis(100);

/// How long a bulk frame waits for the line, at most: past it the hub has
/// stopped waiting for it (its longest wait, for a page of a past session,
/// is 30 s; for a read 20 s; each held to this at compile time) and it is
/// let go unsent, so a slow line spends nothing on answers nobody takes,
/// and none outlives a hub's restart long. Shared with the hub
/// ([`pill_proto::wire::BULK_TTL`]).
pub use pill_proto::wire::BULK_TTL;
/// The most loose frames sent before the line looks again at what is more
/// urgent (states, the gateway tunnel) and gives the rest a turn.
pub const LOOSE_TURN: usize = 64;
/// The most loose frames' bytes sent in one turn, beside [`LOOSE_TURN`]
/// (one frame always goes): a turn of large tool calls or answers never
/// holds the line for megabytes before kept pieces, jobs and bulk frames
/// get theirs.
pub const LOOSE_TURN_BYTES: usize = 256 * 1024;
/// The most gateway tunnel frames' bytes sent in one turn, beside
/// [`GATEWAY_TURN`] (one frame always goes), the same way.
pub const GATEWAY_TURN_BYTES: usize = 256 * 1024;
/// The most kept pieces' bytes sent in one turn (one piece always goes):
/// a long backlog never keeps a thread's state waiting behind it.
pub const ENTRY_TURN_BYTES: usize = 128 * 1024;
/// How many turns in a row the writer may start over for urgent frames
/// alone (states, contexts, held messages, the gateway tunnel, loose
/// frames) before kept pieces, jobs, routines and bulk frames get one
/// turn: a node streaming many threads' states never starves a read the
/// hub waits on past its answer's time.
pub const URGENT_STREAK_MAX: usize = 4;

/// The longest one batch of writes to the hub (a hello, a turn of frames
/// and its flush, a heartbeat and its ping) may wait with nothing going on
/// the line, and the hub not saying it is busy ([`until_stalled`]). Past it
/// the line is given up and dialled again: a TCP connection whose sending
/// side has wedged (its send queue full, nothing taken for minutes, while
/// the hub's frames still arrive) never holds the writer, and with it every
/// heartbeat, for ever. A slow line that still moves has up to
/// [`MAX_WRITE_MULTIPLIER`] of it for one batch.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(20);

/// How many [`WRITE_TIMEOUT`]s one batch of writes may take at most, however
/// steadily its bytes go or however long the hub says it is busy: 20 s × 15
/// = 300 s, the hub's own `STALLED_PING_FOR`. A 3 MiB frame still goes at
/// ~10 KB/s; a line trickling a byte every few seconds, or a hub busy for
/// ever, is given up.
pub const MAX_WRITE_MULTIPLIER: u32 = 15;

/// How the bytes of one connection's transport move, as [`Tracked`] sees
/// them below the WebSocket (and below TLS): how many went each way and
/// when last, and how often (and when last) the hub said it is busy
/// ([`StreamProgress::note_peer_busy`]). Lock-free; clones share it.
#[derive(Clone)]
pub struct StreamProgress(Arc<StreamProgressInner>);

struct StreamProgressInner {
    /// The clock the times below count from: tokio's, so paused in tests.
    origin: tokio::time::Instant,
    write_bytes: std::sync::atomic::AtomicU64,
    last_write_us: std::sync::atomic::AtomicU64,
    read_bytes: std::sync::atomic::AtomicU64,
    last_read_us: std::sync::atomic::AtomicU64,
    busy_seq: std::sync::atomic::AtomicU64,
    last_busy_us: std::sync::atomic::AtomicU64,
}

impl Default for StreamProgress {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamProgress {
    /// Progress with nothing moved yet, its clock starting now. One never
    /// handed to a [`Tracked`] never moves: its writes wait
    /// [`WRITE_TIMEOUT`] as before there was progress to look at.
    pub fn new() -> StreamProgress {
        use std::sync::atomic::AtomicU64;
        StreamProgress(Arc::new(StreamProgressInner {
            origin: tokio::time::Instant::now(),
            write_bytes: AtomicU64::new(0),
            last_write_us: AtomicU64::new(0),
            read_bytes: AtomicU64::new(0),
            last_read_us: AtomicU64::new(0),
            busy_seq: AtomicU64::new(0),
            last_busy_us: AtomicU64::new(0),
        }))
    }

    fn now_us(&self) -> u64 {
        u64::try_from(self.0.origin.elapsed().as_micros()).unwrap_or(u64::MAX)
    }

    fn at(&self, us: u64) -> tokio::time::Instant {
        self.0.origin + Duration::from_micros(us)
    }

    fn wrote(&self, n: usize) {
        self.0.last_write_us.fetch_max(self.now_us(), Ordering::Relaxed);
        self.0.write_bytes.fetch_add(n as u64, Ordering::Release);
    }

    fn read(&self, n: usize) {
        self.0.last_read_us.fetch_max(self.now_us(), Ordering::Relaxed);
        self.0.read_bytes.fetch_add(n as u64, Ordering::Release);
    }

    /// The hub said its reader is behind on a slow frame
    /// ([`pill_proto::wire::BUSY_PING_PAYLOAD`]): a writer it holds up is
    /// not wedged, only waiting its turn.
    pub fn note_peer_busy(&self) {
        self.0.last_busy_us.fetch_max(self.now_us(), Ordering::Relaxed);
        self.0.busy_seq.fetch_add(1, Ordering::Release);
    }

    /// The bytes the transport took so far.
    pub fn write_bytes(&self) -> u64 {
        self.0.write_bytes.load(Ordering::Acquire)
    }

    /// The bytes the transport took so far, and when it last took any.
    pub fn write_state(&self) -> (u64, tokio::time::Instant) {
        let bytes = self.0.write_bytes.load(Ordering::Acquire);
        (bytes, self.at(self.0.last_write_us.load(Ordering::Relaxed)))
    }

    /// The bytes read off the transport so far.
    pub fn read_bytes(&self) -> u64 {
        self.0.read_bytes.load(Ordering::Acquire)
    }

    /// When bytes were last read off the transport (its start, if never).
    pub fn last_read_at(&self) -> tokio::time::Instant {
        self.at(self.0.last_read_us.load(Ordering::Relaxed))
    }

    /// The bytes read off the transport so far, and when it last read any
    /// (its start, if never).
    pub fn read_state(&self) -> (u64, tokio::time::Instant) {
        let bytes = self.0.read_bytes.load(Ordering::Acquire);
        (bytes, self.at(self.0.last_read_us.load(Ordering::Relaxed)))
    }

    /// How many times the hub said it is busy so far.
    pub fn busy_seq(&self) -> u64 {
        self.0.busy_seq.load(Ordering::Acquire)
    }

    /// How many times the hub said it is busy, and when it last did.
    pub fn busy_state(&self) -> (u64, tokio::time::Instant) {
        let seq = self.0.busy_seq.load(Ordering::Acquire);
        (seq, self.at(self.0.last_busy_us.load(Ordering::Relaxed)))
    }
}

/// A transport whose every byte read and written is counted in its
/// [`StreamProgress`]: wrapped below TLS, what it counts is what the
/// kernel's socket took, so a write that waits on a slow line that still
/// moves is told from one on a line that has wedged.
pub struct Tracked<S> {
    inner: S,
    progress: StreamProgress,
}

impl<S> Tracked<S> {
    pub fn new(inner: S) -> (Tracked<S>, StreamProgress) {
        let progress = StreamProgress::new();
        (Tracked { inner, progress: progress.clone() }, progress)
    }
}

impl<S: tokio::io::AsyncRead + Unpin> tokio::io::AsyncRead for Tracked<S> {
    fn poll_read(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let polled = std::pin::Pin::new(&mut this.inner).poll_read(cx, buf);
        if let std::task::Poll::Ready(Ok(())) = &polled {
            let read = buf.filled().len().saturating_sub(before);
            if read > 0 {
                this.progress.read(read);
            }
        }
        polled
    }
}

impl<S: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for Tracked<S> {
    fn poll_write(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        let polled = std::pin::Pin::new(&mut this.inner).poll_write(cx, buf);
        if let std::task::Poll::Ready(Ok(n)) = &polled
            && *n > 0
        {
            this.progress.wrote(*n);
        }
        polled
    }

    fn poll_write_vectored(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, bufs: &[std::io::IoSlice<'_>]) -> std::task::Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        let polled = std::pin::Pin::new(&mut this.inner).poll_write_vectored(cx, bufs);
        if let std::task::Poll::Ready(Ok(n)) = &polled
            && *n > 0
        {
            this.progress.wrote(*n);
        }
        polled
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }

    fn poll_flush(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

/// Why a write was given up ([`until_stalled`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteTimeout {
    /// Nothing went for a whole stall timeout, and the hub did not say it
    /// was busy meanwhile.
    Stalled,
    /// It went on past its hard cap ([`MAX_WRITE_MULTIPLIER`]).
    Cap,
}

/// Waits for `fut` (a write to the line) for as long as the line moves:
/// given up once no byte has gone and the hub has not said it is busy for
/// `stall_timeout` ([`WriteTimeout::Stalled`]), or at `hard_deadline`
/// however it moves ([`WriteTimeout::Cap`]). A burst taken at once and then
/// nothing is given up `stall_timeout` after the burst, never later.
pub async fn until_stalled<F: std::future::Future>(fut: F, progress: &StreamProgress, stall_timeout: Duration, hard_deadline: tokio::time::Instant) -> Result<F::Output, WriteTimeout> {
    let mut seen_bytes = progress.write_bytes();
    let mut seen_busy = progress.busy_seq();
    let mut fut = std::pin::pin!(fut);
    let mut sleep = std::pin::pin!(tokio::time::sleep_until((tokio::time::Instant::now() + stall_timeout).min(hard_deadline)));
    loop {
        tokio::select! {
            biased;
            res = fut.as_mut() => return Ok(res),
            () = sleep.as_mut() => {
                let now = tokio::time::Instant::now();
                if now >= hard_deadline {
                    return Err(WriteTimeout::Cap);
                }
                let (now_bytes, last_write) = progress.write_state();
                let (now_busy, last_busy) = progress.busy_state();
                let mut next: Option<tokio::time::Instant> = None;
                if now_bytes != seen_bytes {
                    seen_bytes = now_bytes;
                    next = Some(last_write + stall_timeout);
                }
                if now_busy != seen_busy {
                    seen_busy = now_busy;
                    let busy = last_busy + stall_timeout;
                    next = Some(next.map_or(busy, |next| next.max(busy)));
                }
                match next {
                    Some(next) if next > now => sleep.as_mut().reset(next.min(hard_deadline)),
                    _ => return Err(WriteTimeout::Stalled),
                }
            }
        }
    }
}

/// Waits for `fut` (a read of the line) for as long as bytes arrive: given
/// up once none has been read for `stall_timeout`
/// ([`WriteTimeout::Stalled`]), or at `hard_deadline` however they come
/// ([`WriteTimeout::Cap`]). As [`until_stalled`], on what is read.
pub async fn until_read_stalled<F: std::future::Future>(fut: F, progress: &StreamProgress, stall_timeout: Duration, hard_deadline: tokio::time::Instant) -> Result<F::Output, WriteTimeout> {
    let mut seen_bytes = progress.read_bytes();
    let mut fut = std::pin::pin!(fut);
    let mut sleep = std::pin::pin!(tokio::time::sleep_until((tokio::time::Instant::now() + stall_timeout).min(hard_deadline)));
    loop {
        tokio::select! {
            biased;
            res = fut.as_mut() => return Ok(res),
            () = sleep.as_mut() => {
                let now = tokio::time::Instant::now();
                if now >= hard_deadline {
                    return Err(WriteTimeout::Cap);
                }
                let (now_bytes, last_read) = progress.read_state();
                let next = (now_bytes != seen_bytes).then_some(last_read + stall_timeout);
                seen_bytes = now_bytes;
                match next {
                    Some(next) if next > now => sleep.as_mut().reset(next.min(hard_deadline)),
                    _ => return Err(WriteTimeout::Stalled),
                }
            }
        }
    }
}

/// When the hub was last heard (a frame whole, a ping or a pong): by the
/// wall clock and by the monotonic one, with the bytes read off the line by
/// then, all taken together ([`Heard::mark`]). The wall clock goes on while
/// the machine sleeps and the monotonic one does not: a gap between them
/// says the machine slept ([`beat_once`]). The bytes say whether anything
/// arrived since ([`StreamProgress::read_bytes`]).
struct Heard {
    at: Mutex<HeardAt>,
}

#[derive(Clone, Copy)]
struct HeardAt {
    wall_ms: i64,
    mono: tokio::time::Instant,
    read_bytes: u64,
}

impl Heard {
    /// Heard now, with what `progress` has read so far.
    fn new(progress: &StreamProgress) -> Heard {
        Heard { at: Mutex::new(HeardAt { wall_ms: now_ms(), mono: tokio::time::Instant::now(), read_bytes: progress.read_bytes() }) }
    }

    /// The hub was heard just now.
    fn mark(&self, progress: &StreamProgress) {
        let now = HeardAt { wall_ms: now_ms(), mono: tokio::time::Instant::now(), read_bytes: progress.read_bytes() };
        *self.at.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = now;
    }

    fn get(&self) -> HeardAt {
        *self.at.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// How long the node waits for the hub's welcome with no byte of it
/// arriving ([`recv_welcome`]): a hub held up answers late, one that is
/// gone not at all. A large welcome arriving slowly is waited for, up to
/// [`MAX_WRITE_MULTIPLIER`] × [`WRITE_TIMEOUT`].
const WELCOME_TIMEOUT: Duration = Duration::from_secs(10);

/// Reads `stream` until the hub's welcome, passing over anything else:
/// given up once nothing has arrived for `stall_timeout`, or `hard_cap`
/// after it began however slowly it comes ([`until_read_stalled`]).
async fn recv_welcome<St>(stream: &mut St, progress: &StreamProgress, stall_timeout: Duration, hard_cap: Duration) -> anyhow::Result<Welcome>
where
    St: futures::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    // How long it took, said when the hub does not answer.
    let said_at = tokio::time::Instant::now();
    let hard_deadline = said_at + hard_cap;
    loop {
        let message = until_read_stalled(stream.next(), progress, stall_timeout, hard_deadline)
            .await
            .map_err(|_| anyhow::anyhow!("the hub did not answer the hello in {} ms", said_at.elapsed().as_millis()))?
            .ok_or_else(|| anyhow::anyhow!("the hub closed before answering the hello, after {} ms", said_at.elapsed().as_millis()))??;
        match message {
            Message::Text(text) => match serde_json::from_str::<HubFrame>(&text) {
                Ok(HubFrame::Welcome(welcome)) => return Ok(welcome),
                Ok(_) => {}
                Err(err) => tracing::warn!(error = %err, "hub: a frame that could not be read"),
            },
            // Turned away before the welcome: said as the hub said it, and
            // heard as on a welcomed line (a hub that began to restart or
            // stop between the hello and its welcome: [`heard_close`]).
            Message::Close(frame) => {
                let end = ReaderEnd::closed(frame.as_ref());
                tracing::info!(code = ?end.code(), reason = %end.reason(), "hub: received close frame before the welcome");
                return Err(ClosedBeforeWelcome {
                    reason: end.reason().to_owned(),
                    said: format!("the hub closed before answering the hello, after {} ms {}", said_at.elapsed().as_millis(), end.said()),
                }
                .into());
            }
            _ => {}
        }
    }
}

/// How the session's reader ended: the hub's close frame (its code and
/// reason, as the hub said them), an error reading the line, the line
/// ending with no close frame, or the session's orders gone.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ReaderEnd {
    Close { code: Option<u16>, reason: String },
    ReadError(String),
    Eof,
    OrdersClosed,
}

impl ReaderEnd {
    /// The end a close frame (or one with no code) says.
    fn closed(frame: Option<&tokio_tungstenite::tungstenite::protocol::CloseFrame<'_>>) -> ReaderEnd {
        match frame {
            Some(frame) => ReaderEnd::Close { code: Some(u16::from(frame.code)), reason: frame.reason.to_string() },
            None => ReaderEnd::Close { code: None, reason: String::new() },
        }
    }

    fn code(&self) -> Option<u16> {
        match self {
            ReaderEnd::Close { code, .. } => *code,
            _ => None,
        }
    }

    fn reason(&self) -> &str {
        match self {
            ReaderEnd::Close { reason, .. } => reason,
            _ => "",
        }
    }

    /// What it says after "the hub closed the connection": the close's
    /// code and reason, or how the line ended without one.
    fn said(&self) -> String {
        match self {
            ReaderEnd::Close { code: Some(code), reason } if reason.is_empty() => format!("(code {code})"),
            ReaderEnd::Close { code: Some(code), reason } => format!("(code {code}: {reason})"),
            ReaderEnd::Close { code: None, .. } => "(close frame without code)".to_owned(),
            ReaderEnd::ReadError(err) => format!("(read error: {err})"),
            ReaderEnd::Eof => "(stream ended without close frame)".to_owned(),
            ReaderEnd::OrdersClosed => "(the session's orders ended)".to_owned(),
        }
    }

    /// Whether it says why the hub went: a close frame or a read error.
    fn says_why(&self) -> bool {
        matches!(self, ReaderEnd::Close { .. } | ReaderEnd::ReadError(_))
    }

    fn into_error(self) -> anyhow::Error {
        match self {
            ReaderEnd::ReadError(err) => anyhow::anyhow!("the hub connection read error: {err}"),
            // The node's own end, not the hub's.
            ReaderEnd::OrdersClosed => anyhow::anyhow!("the session's orders ended"),
            other => anyhow::anyhow!("the hub closed the connection {}", other.said()),
        }
    }
}

/// The next message the hub sent, or how the line ended: its close frame
/// (code and reason), an error reading it, or its end with no close frame
/// (the stream over, or reset without a closing handshake). Each end is
/// logged as it is heard.
async fn next_message<St>(stream: &mut St) -> Result<Message, ReaderEnd>
where
    St: futures::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    use tokio_tungstenite::tungstenite::error::{Error, ProtocolError};
    match stream.next().await {
        Some(Ok(Message::Close(frame))) => {
            let end = ReaderEnd::closed(frame.as_ref());
            tracing::info!(code = ?end.code(), reason = %end.reason(), "hub: received close frame");
            Err(end)
        }
        Some(Ok(message)) => Ok(message),
        Some(Err(Error::Protocol(ProtocolError::ResetWithoutClosingHandshake))) | None => {
            tracing::info!("hub: the line ended without a close frame");
            Err(ReaderEnd::Eof)
        }
        Some(Err(err)) => {
            tracing::warn!(error = %err, "hub: websocket read error");
            Err(ReaderEnd::ReadError(err.to_string()))
        }
    }
}

/// The session's reader task, awaited at most once: its end is kept as it
/// finishes, taken once, and the task never polled again after.
struct ReaderHandle {
    task: Option<tokio::task::JoinHandle<ReaderEnd>>,
    end: Option<ReaderEnd>,
}

impl ReaderHandle {
    /// Starts the reader of a line that is up: only [`line_up`] says one is,
    /// so a session that read before it would not build.
    fn start(_up: LineUp, read: impl Future<Output = ReaderEnd> + Send + 'static) -> ReaderHandle {
        ReaderHandle { task: Some(tokio::spawn(read)), end: None }
    }

    /// A stand-in for a session's reader, on no line.
    #[cfg(test)]
    fn new(task: tokio::task::JoinHandle<ReaderEnd>) -> ReaderHandle {
        ReaderHandle { task: Some(task), end: None }
    }

    /// Whether it has ended (or its end was taken already).
    fn is_finished(&self) -> bool {
        self.task.as_ref().is_none_or(tokio::task::JoinHandle::is_finished)
    }

    fn abort_handle(&self) -> Option<tokio::task::AbortHandle> {
        self.task.as_ref().map(tokio::task::JoinHandle::abort_handle)
    }

    /// Waits until it has ended, its end kept to be taken
    /// ([`ReaderHandle::end`]); at once when it has already. Given up part
    /// way, nothing is lost.
    ///
    /// An idle writer waits on this, never on a wake from the reader: one
    /// sent as the reader's last act comes before its task has finished, so
    /// a writer that took it at once saw the reader still running and slept
    /// until its next heartbeat; and a reader that panicked sends none.
    async fn finished(&mut self) {
        if let Some(task) = self.task.as_mut() {
            let ended = task.await;
            self.task = None;
            self.end = Some(ended.unwrap_or_else(|err| ReaderEnd::ReadError(format!("the reader stopped: {err}"))));
        }
    }

    /// How it ended, once it has: `None` while it runs, or once taken.
    async fn end(&mut self) -> Option<ReaderEnd> {
        if !self.is_finished() {
            return None;
        }
        self.finished().await;
        self.end.take()
    }

    /// How it ended, waiting at most `within` for it to: `None` if it goes
    /// on past that, or was taken already.
    async fn end_within(&mut self, within: Duration) -> Option<ReaderEnd> {
        tokio::time::timeout(within, self.finished()).await.ok()?;
        self.end.take()
    }

    /// The error a writer ends with once the reader has ended. A close
    /// the hub sent is answered first: tungstenite queued its answer as the
    /// close was read, and only a write or a flush sends it, so the line is
    /// flushed, a moment at most ([`CLOSE_REPLY_FLUSH`]), for the hub to
    /// hear the close was read.
    async fn ended<S>(&mut self, sink: &mut Sink<S>) -> anyhow::Error
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        match self.end().await {
            Some(end) => {
                if matches!(end, ReaderEnd::Close { .. }) {
                    let _ = tokio::time::timeout(CLOSE_REPLY_FLUSH, sink.flush()).await;
                }
                end.into_error()
            }
            None => anyhow::anyhow!("the hub closed the connection"),
        }
    }
}

/// How long the writer tries to send the answer to the hub's close once
/// the reader has read it ([`ReaderHandle::ended`]).
const CLOSE_REPLY_FLUSH: Duration = Duration::from_millis(100);

/// A writer's error, said with why the hub went when the reader heard it
/// (its close frame, or a read error): a write that failed because the hub
/// closed says what the hub said. A write the line itself refused waits a
/// moment ([`READER_END_GRACE`]) for the reader to hear the close that
/// raced it; a write that timed out, the line wedged, never waits. An
/// error the reader's end made already is as it was.
async fn with_reader_end(err: anyhow::Error, reader: &mut ReaderHandle) -> anyhow::Error {
    let refused = err.chain().any(|cause| cause.downcast_ref::<tokio_tungstenite::tungstenite::Error>().is_some());
    let end = if refused { reader.end_within(READER_END_GRACE).await } else { reader.end().await };
    match end {
        Some(end) if end.says_why() => {
            let why = end.into_error();
            anyhow::anyhow!("{why} (writing: {err:#})")
        }
        _ => err,
    }
}

/// How long a writer whose write failed waits for the reader to say why
/// the hub went ([`with_reader_end`]).
const READER_END_GRACE: Duration = Duration::from_millis(250);

/// The hub closed the line before it welcomed the node: its reason, and
/// what is said of it.
#[derive(Debug)]
struct ClosedBeforeWelcome {
    reason: String,
    said: String,
}

impl std::fmt::Display for ClosedBeforeWelcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.said)
    }
}

impl std::error::Error for ClosedBeforeWelcome {}

/// What a hub says as it closes the line, before its welcome or after:
/// one restarting arms the node's restart grace and is dialled again soon;
/// one stopping stops a node a restart left running.
fn heard_close(link: &Link, reason: &str) {
    if reason == HUB_RESTARTING {
        link.hub_restarting.store(true, Ordering::Release);
        crate::lifeline::arm_restart_grace();
    } else if reason == HUB_STOPPING {
        crate::lifeline::hub_stopping();
    }
}

/// One batch of writes to the hub ([`until_stalled`]): each of its writes
/// is given up once the line has not moved for `stall` (the hub not busy),
/// and all of them by `stall` × [`MAX_WRITE_MULTIPLIER`] from its start.
struct WriteBudget<'a> {
    progress: &'a StreamProgress,
    stall: Duration,
    hard_deadline: tokio::time::Instant,
}

impl<'a> WriteBudget<'a> {
    fn new(progress: &'a StreamProgress, stall: Duration) -> WriteBudget<'a> {
        WriteBudget { progress, stall, hard_deadline: tokio::time::Instant::now() + stall.saturating_mul(MAX_WRITE_MULTIPLIER) }
    }

    fn timed_out(&self, what: &str, why: WriteTimeout) -> anyhow::Error {
        match why {
            WriteTimeout::Stalled => anyhow::anyhow!("{what} the hub timed out: nothing went for {} ms: the line is given up", self.stall.as_millis()),
            WriteTimeout::Cap => anyhow::anyhow!(
                "{what} the hub timed out: still going after its cap of {} ms ({MAX_WRITE_MULTIPLIER} × {} ms): the line is given up",
                self.stall.saturating_mul(MAX_WRITE_MULTIPLIER).as_millis(),
                self.stall.as_millis()
            ),
        }
    }

    /// Feeds `message` to the line.
    async fn feed<S>(&self, sink: &mut Sink<S>, message: Message) -> anyhow::Result<()>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        until_stalled(sink.feed(message), self.progress, self.stall, self.hard_deadline).await.map_err(|why| self.timed_out("writing to", why))??;
        Ok(())
    }

    /// Flushes what was fed.
    async fn flush<S>(&self, sink: &mut Sink<S>) -> anyhow::Result<()>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        until_stalled(sink.flush(), self.progress, self.stall, self.hard_deadline).await.map_err(|why| self.timed_out("flushing to", why))??;
        Ok(())
    }
}

/// What the session's reader does with the hub's ping: the hub is heard
/// (by the caller), and the writer is woken to flush the pong tungstenite
/// queued. Only the hub's busy ping ([`pill_proto::wire::BUSY_PING_PAYLOAD`])
/// says a writer it holds up is waiting its turn: an empty probe, or any
/// other frame, says only that the hub is there, and never keeps a wedged
/// writer waiting.
fn heard_ping(link: &Link, progress: &StreamProgress, payload: &[u8]) {
    if payload == pill_proto::wire::BUSY_PING_PAYLOAD {
        progress.note_peer_busy();
    }
    link.note_ping();
}

/// Whether a frame is bulk: a piece of a file, or a page or batch answering
/// a read of the node's files, past sessions or changes. Those wait in their
/// own lane ([`BulkLines`]), behind every state, answer and kept piece.
fn is_bulk(frame: &NodeFrame) -> bool {
    matches!(
        frame,
        NodeFrame::FilePiece(_)
            | NodeFrame::SearchFound(_)
            | NodeFrame::SessionPage(_)
            | NodeFrame::FolderPage(_)
            | NodeFrame::FilesFound(_)
            | NodeFrame::RecentFilesPage(_)
            | NodeFrame::VolumesPage(_)
            | NodeFrame::Changes(_)
    )
}

/// Whether a frame carries a branch handoff's bundle, or a piece of one, to
/// the hub: up to a megabyte, it waits in a lane of its own
/// ([`BundleLines`]). An export's answer that names a staged bundle, or says
/// why there is none, is small and goes as any other answer.
fn carries_bundle(frame: &NodeFrame) -> bool {
    match frame {
        NodeFrame::GitBundlePiece(_) => true,
        NodeFrame::GitBundleExported(exported) => exported.base64.is_some(),
        _ => false,
    }
}

/// About how many bytes a bulk frame takes on the line, from the sizes of
/// what it carries, without writing it out: an upper bound for lists of
/// small rows, close for the pieces and patches that make a frame large.
fn bulk_bytes(frame: &NodeFrame) -> usize {
    const ROW: usize = 256;
    let len = |text: &Option<String>| text.as_ref().map_or(0, String::len);
    match frame {
        NodeFrame::FilePiece(piece) => piece.path.len() + len(&piece.text) + len(&piece.base64) + len(&piece.error),
        NodeFrame::SearchFound(found) => found
            .matches
            .iter()
            .map(|m| {
                let context = |lines: &Option<Vec<String>>| lines.as_ref().map_or(0, |lines| lines.iter().map(|line| line.len() + 4).sum::<usize>());
                m.path.len() + len(&m.text) + context(&m.context_before) + context(&m.context_after) + 64
            })
            .sum::<usize>(),
        NodeFrame::SessionPage(page) => page
            .entries
            .iter()
            .map(|entry| {
                len(&entry.text) + len(&entry.thinking) + len(&entry.action) + len(&entry.input) + len(&entry.output) + len(&entry.note)
                    + entry.files.iter().map(String::len).sum::<usize>()
                    + entry.rest.len() * ROW
                    + 64
            })
            .sum::<usize>(),
        NodeFrame::FolderPage(page) => page.entries.iter().map(|entry| entry.name.len() + 64).sum::<usize>(),
        NodeFrame::FilesFound(found) => found.hits.len() * ROW,
        NodeFrame::RecentFilesPage(page) => (page.files.len() + page.threads.iter().map(|thread| thread.entries.len() + 1).sum::<usize>()) * ROW,
        NodeFrame::VolumesPage(page) => page.volumes.len() * ROW,
        NodeFrame::Changes(changes) => changes.files.iter().map(|file| file.path.len() + file.patch.len() + 64).sum::<usize>(),
        _ => 0,
    }
}

/// Says in the log that `dropped` bulk frames waited past [`BULK_TTL`]
/// (the oldest `oldest`) and were let go unsent: the hub had stopped
/// waiting for them, and its reads of them will have failed.
fn warn_expired(dropped: usize, oldest: Duration) {
    tracing::warn!(dropped, oldest_ms = u64::try_from(oldest.as_millis()).unwrap_or(u64::MAX), ttl_ms = u64::try_from(BULK_TTL.as_millis()).unwrap_or(u64::MAX), "bulk frames waited past their time for the line and were let go unsent");
}


/// A batch of jobs' frames taken from the link's lane and not yet on the
/// line ([`Link::take_jobs`]): in flight until dropped, however the write
/// ends (sent, failed, or its task stopped).
struct JobsInFlight<'a>(&'a AtomicUsize);

impl<'a> JobsInFlight<'a> {
    fn new(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::AcqRel);
        Self(count)
    }
}

impl Drop for JobsInFlight<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// A job the hub sends: refused at once, for `refused`, its failure handed
/// to the line and nothing taken or run ([`crate::jobs::arrival_refusal`]);
/// else given to `run`.
fn take_run_job(link: &Link, order: pill_proto::wire::RunJob, refused: Option<String>, run: impl FnOnce(pill_proto::wire::RunJob)) {
    match refused {
        Some(reason) => link.job(JobOut { job: order.job, out: pill_proto::wire::JobOutKind::Failed { reason } }),
        None => run(order),
    }
}

/// The most bytes of terminals' events that wait for the line
/// ([`Link::terminal`]): past it a terminal's waiting output is let go for
/// one `Lagged`.
pub const TERMINAL_HELD_BYTES: usize = 4 * 1024 * 1024;
/// The most terminals' events' bytes sent in one turn (one always goes).
pub const TERMINAL_TURN_BYTES: usize = 256 * 1024;

/// Standalone terminals' frames waiting for the line, each terminal's in
/// order, the terminals taken in turn ([`Link::terminal`],
/// [`Link::terminal_kept`]).
///
/// - A terminal's output may be let go: past the lane's bound, the terminal
///   holding the most of it waiting, live and replayed (the flood, not the
///   one whose event just came), has all of it let go for one `Lagged` from
///   its first, and nothing more of its output goes until the hub subscribes
///   to it again. Its replays go with the rest: a hub told `Lagged` ahead of
///   a subscribe's answer shows none of that replay, and asks again.
/// - A terminal the hub lets go of has all of its output let go, with
///   nothing said: nobody watches it.
/// - A replay is never let go for another subscribe of its terminal: two
///   viewers' subscribes stand side by side, and only the hub knows whose
///   is whose.
/// - Answers to the hub's orders are kept: never let go, bounded by the
///   orders the hub asks.
/// - Terminals are taken in turn, a frame each: one terminal's flood never
///   holds up another's echo.
#[derive(Default)]
struct TerminalLane {
    queues: HashMap<String, VecDeque<Waiting>>,
    /// The terminals with frames waiting, in the order they are taken.
    turn: VecDeque<String>,
    bytes: usize,
    /// Each terminal's output bytes waiting, live and replayed (what may be
    /// let go).
    output: HashMap<String, usize>,
    /// Terminals told `Lagged`: nothing more of their output goes until the
    /// hub subscribes to them again.
    lagged: HashSet<String>,
}

struct Waiting {
    frame: NodeFrame,
    size: usize,
    /// The `seq` of output, live or replayed, which may be let go for a
    /// `Lagged`.
    output: Option<u64>,
}

/// About what a terminal's frame takes on the line, in bytes.
fn terminal_frame_size(terminal_id: &str, event: &pill_proto::terminal::TerminalEventKind) -> usize {
    use pill_proto::terminal::TerminalEventKind;
    96 + terminal_id.len()
        + match event {
            TerminalEventKind::Data { data_b64, .. } => data_b64.len(),
            TerminalEventKind::InputRefused { viewer_id, reason, .. } => viewer_id.len() + reason.len(),
            _ => 32,
        }
}

impl TerminalLane {
    fn queue(&mut self, terminal_id: &str, waiting: Waiting) {
        self.bytes += waiting.size;
        if waiting.output.is_some() {
            *self.output.entry(terminal_id.to_owned()).or_default() += waiting.size;
        }
        let queue = self.queues.entry(terminal_id.to_owned()).or_default();
        queue.push_back(waiting);
        if !self.turn.iter().any(|of| of == terminal_id) {
            self.turn.push_back(terminal_id.to_owned());
        }
    }

    /// A live event of a terminal, `most` bytes waiting at most.
    fn put(&mut self, terminal_id: &str, event: pill_proto::terminal::TerminalEventKind, most: usize) {
        use pill_proto::terminal::{NodeTerminalFrame, TerminalEventKind};
        let refusal = matches!(event, TerminalEventKind::InputRefused { .. });
        // A refused input is said whatever: it is no output.
        if self.lagged.contains(terminal_id) && !refusal {
            return;
        }
        let size = terminal_frame_size(terminal_id, &event);
        let output = event.seq().filter(|_| matches!(event, TerminalEventKind::Data { .. } | TerminalEventKind::Exit { .. }));
        if let Some(seq) = output {
            while self.bytes + size > most {
                // The flood: the terminal with the most output waiting, this
                // event counted as its own terminal's.
                let mine = self.output.get(terminal_id).copied().unwrap_or(0) + size;
                let hog = self.output.iter().filter(|(of, _)| of.as_str() != terminal_id).max_by_key(|(_, bytes)| **bytes).map(|(of, bytes)| (of.clone(), *bytes));
                match hog {
                    Some((of, bytes)) if bytes > mine => self.lag(&of, None),
                    // This one is the flood (or nothing else can be let go):
                    // its waiting output goes, this event with it.
                    _ => {
                        self.lag(terminal_id, Some(seq));
                        return;
                    }
                }
            }
        }
        let frame = NodeFrame::Terminal(NodeTerminalFrame::Event { terminal_id: terminal_id.to_owned(), event });
        self.queue(terminal_id, Waiting { frame, size, output });
    }

    /// A frame put on the lane however much waits: an answer, or a piece of
    /// a replay (`output`, its `seq`).
    fn put_kept(&mut self, terminal_id: &str, frame: NodeFrame, size: usize, output: Option<u64>) {
        self.queue(terminal_id, Waiting { frame, size, output });
    }

    /// Lets go of a terminal's waiting output, live and replayed: the lowest
    /// `seq` of it, and the place in its queue the first of it had.
    fn let_go(&mut self, terminal_id: &str) -> Option<(u64, usize)> {
        let queue = self.queues.get_mut(terminal_id)?;
        let mut first: Option<(u64, usize)> = None;
        let mut freed = 0usize;
        let mut kept = 0usize;
        queue.retain(|waiting| match waiting.output {
            Some(seq) => {
                first = Some(first.map_or((seq, kept), |(earliest, place)| (earliest.min(seq), place)));
                freed += waiting.size;
                false
            }
            None => {
                kept += 1;
                true
            }
        });
        if queue.is_empty() {
            self.queues.remove(terminal_id);
            self.turn.retain(|of| of != terminal_id);
        }
        self.bytes -= freed;
        self.output.remove(terminal_id);
        first
    }

    /// Lets go of a terminal's waiting output for one `Lagged` from the
    /// first of it (or `also`, an event let go with it), said in its place
    /// (ahead of the answer of a subscribe whose replay went with it), and
    /// holds back its output until the hub subscribes to it again.
    fn lag(&mut self, terminal_id: &str, also: Option<u64>) {
        use pill_proto::terminal::{NodeTerminalFrame, TerminalEventKind};
        let first = self.let_go(terminal_id);
        let earliest = first.map(|(seq, _)| seq).into_iter().chain(also).min();
        self.lagged.insert(terminal_id.to_owned());
        let lagged = TerminalEventKind::Lagged { earliest_seq: earliest.unwrap_or_default() };
        let size = terminal_frame_size(terminal_id, &lagged);
        let frame = NodeFrame::Terminal(NodeTerminalFrame::Event { terminal_id: terminal_id.to_owned(), event: lagged });
        self.queue(terminal_id, Waiting { frame, size, output: None });
        if let Some((_, place)) = first
            && let Some(queue) = self.queues.get_mut(terminal_id)
            && let Some(lagged) = queue.pop_back()
        {
            queue.insert(place, lagged);
        }
    }

    /// Frames to send now, at most `budget` bytes of them (one always
    /// goes), a frame of each terminal in turn.
    fn take(&mut self, budget: usize) -> Vec<NodeFrame> {
        let mut taken = Vec::new();
        let mut bytes = 0usize;
        while let Some(of) = self.turn.pop_front() {
            let Some(queue) = self.queues.get_mut(&of) else { continue };
            let Some(next) = queue.front() else {
                self.queues.remove(&of);
                continue;
            };
            if !taken.is_empty() && bytes + next.size > budget {
                self.turn.push_front(of);
                break;
            }
            let waiting = queue.pop_front().expect("looked at");
            let empty = queue.is_empty();
            bytes += waiting.size;
            self.bytes -= waiting.size;
            if waiting.output.is_some()
                && let Some(output) = self.output.get_mut(&of)
            {
                *output = output.saturating_sub(waiting.size);
                if *output == 0 {
                    self.output.remove(&of);
                }
            }
            taken.push(waiting.frame);
            if empty {
                self.queues.remove(&of);
            } else {
                self.turn.push_back(of);
            }
        }
        taken
    }

    fn is_empty(&self) -> bool {
        self.turn.is_empty()
    }

    fn clear(&mut self) {
        self.queues.clear();
        self.turn.clear();
        self.bytes = 0;
        self.output.clear();
        self.lagged.clear();
    }
}

pub struct Link {
    wake: Notify,
    loose: Mutex<VecDeque<NodeFrame>>,
    /// Bulk frames ([`BulkLines`]): never in `loose`, so a file pulled
    /// piece by piece never holds back a state, an answer or a heartbeat.
    /// Kept across a brief reconnect, since the hub may still wait for
    /// them, up to [`BULK_TTL`]; past it they are let go unsent.
    bulk: Mutex<BulkLines>,
    /// Branch handoffs' bundles ([`BundleLines`]): never in `loose`, where
    /// several would hold back a call of the hub's tools, nor in `bulk`,
    /// which lets go of a frame long before the hub stops waiting for these.
    /// Kept across a brief reconnect, as `bulk` is.
    bundles: Mutex<BundleLines>,
    /// Jobs' frames: never in `loose`, so a chatty job neither pushes
    /// out other frames nor its own start and end.
    jobs: Mutex<JobLines>,
    /// Batches of jobs' frames taken from `jobs` and not yet on the line
    /// ([`JobsInFlight`]): a stopping node waits for them as for `jobs`
    /// ([`Link::jobs_flushed`]).
    jobs_in_flight: AtomicUsize,
    /// Routines' frames, likewise never in `loose` ([`RoutineLines`]).
    routines: Mutex<RoutineLines>,
    /// Every thread's state as last known, and the ones not yet sent.
    states: Mutex<(HashMap<ThreadId, StateFrame>, HashSet<ThreadId>)>,
    /// The latest live computer-use frame of each thread not yet sent.
    pips: Mutex<std::collections::BTreeMap<ThreadId, pill_proto::cua::CuaPipFrameEvent>>,
    /// Standalone terminals' live events not yet sent ([`Link::terminal`]).
    terminals: Mutex<TerminalLane>,
    /// The same for the context each thread has used.
    contexts: Mutex<(HashMap<ThreadId, ContextFrame>, HashSet<ThreadId>)>,
    /// The same for the messages held for each thread.
    helds: Mutex<(HashMap<ThreadId, HeldFrame>, HashSet<ThreadId>)>,
    /// The same for how each folder of past sessions stands: never in
    /// `loose`, where one said before could go after a later one.
    source_states: Mutex<(HashMap<String, SourceStateFrame>, HashSet<String>)>,
    /// The threads whose last turn nobody asked for, and the ones not yet
    /// sent.
    connected: AtomicBool,
    /// When the present connection was made.
    connected_at: AtomicI64,
    /// How the present connection's bytes move ([`Link::heard_at`]).
    progress: Mutex<Option<StreamProgress>>,
    /// The hub closed the present connection saying it is restarting
    /// ([`HUB_RESTARTING`]): the next dials come quickly ([`next_wait`]).
    hub_restarting: AtomicBool,
    /// The hub reads a message of the system's as one
    /// ([`pill_proto::wire::SYSTEM_MESSAGE_FEATURE`]), as its last welcome
    /// said: only then is one sent as such.
    hub_system_message: AtomicBool,
    /// [`Link::hub_reads_previews_made`].
    hub_previews_made: AtomicBool,
    /// [`Link::hub_reads_helper_in_vm`].
    hub_helper_in_vm: AtomicBool,
    /// The hub takes back what the node held for a turn that no longer
    /// runs ([`pill_proto::wire::HELD_RETURN_FEATURE`]), as its last
    /// welcome said: only then is anything handed back. [`HELD_RETURN_UNSAID`]
    /// until a hub has welcomed the node.
    hub_held_return: std::sync::atomic::AtomicU8,
    /// [`Link::hub_checks_askers`].
    hub_checks_askers: Mutex<Option<bool>>,
    /// Time from the node first having a piece to the piece leaving, for the
    /// pieces made while connected, since the last heartbeat.
    delays: Mutex<Vec<u32>>,
    /// The hub pinged, and the pong tungstenite queued for it waits to be
    /// flushed: the writer flushes it at once, idle or not.
    pong_pending: AtomicBool,
    /// Bulk frames let go past [`BULK_TTL`] not yet said in the log
    /// ([`Link::note_expired`]).
    expire_log: Mutex<ExpireLog>,
    /// When the line last moved on, read by the watchdog outside Tokio,
    /// and its word to tear a wedged line down ([`LinkLiveness`]).
    pub liveness: LinkLiveness,
    /// OS permissions blocked, said to a hub that takes them
    /// ([`crate::os_alerts`]).
    pub alerts: crate::os_alerts::OsAlerts,
}

/// [`Link::hub_takes_returns`] before any hub said.
const HELD_RETURN_UNSAID: u8 = 0;
/// [`Link::hub_takes_returns`]: the hub does not take back what was held.
const HELD_RETURN_REFUSED: u8 = 1;
/// [`Link::hub_takes_returns`]: the hub takes back what was held.
const HELD_RETURN_TAKEN: u8 = 2;

/// Milliseconds on a clock that only goes forward, from the first read of
/// it: what the watchdog's thread and Tokio's tasks compare.
pub fn mono_ms() -> i64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    i64::try_from(START.get_or_init(std::time::Instant::now).elapsed().as_millis()).unwrap_or(i64::MAX)
}

/// Whether the link to the hub moves on: when it last heard the hub (a
/// frame, a ping), was welcomed, or went round to dial again
/// ([`LinkLiveness::progress_ms`], on [`mono_ms`]); and a word that tears a
/// wedged line down so it is dialled again ([`LinkLiveness::force_reconnect`]).
/// Lock-free: read from a thread outside Tokio that a stalled runtime never
/// holds up.
pub struct LinkLiveness {
    progress: AtomicI64,
    forced: watch::Sender<u64>,
}

impl Default for LinkLiveness {
    fn default() -> Self {
        LinkLiveness { progress: AtomicI64::new(mono_ms()), forced: watch::channel(0).0 }
    }
}

impl LinkLiveness {
    /// The line moved on just now.
    pub fn note(&self) {
        self.progress.store(mono_ms(), Ordering::Release);
    }

    /// When it last moved on ([`mono_ms`]).
    pub fn progress_ms(&self) -> i64 {
        self.progress.load(Ordering::Acquire)
    }

    /// Tear the present line down: its writer ends, and the node dials the
    /// hub again.
    pub fn force_reconnect(&self) {
        self.forced.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Told of every [`LinkLiveness::force_reconnect`] from now on.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.forced.subscribe()
    }
}

/// Bulk frames let go past [`BULK_TTL`] since the log last said so, and
/// when it did.
#[derive(Default)]
struct ExpireLog {
    said_at: Option<std::time::Instant>,
    dropped: usize,
    oldest: Duration,
}

/// The least time between two warnings that bulk frames were let go.
pub const BULK_EXPIRE_WARN_EVERY: Duration = Duration::from_secs(10);

impl Link {
    pub fn new() -> Self {
        Self {
            wake: Notify::new(),
            loose: Mutex::new(VecDeque::new()),
            bulk: Mutex::new(BulkLines::default()),
            bundles: Mutex::new(BundleLines::default()),
            jobs: Mutex::new(JobLines::default()),
            jobs_in_flight: AtomicUsize::new(0),
            routines: Mutex::new(RoutineLines::default()),
            states: Mutex::new((HashMap::new(), HashSet::new())),
            pips: Mutex::new(std::collections::BTreeMap::new()),
            terminals: Mutex::new(TerminalLane::default()),
            contexts: Mutex::new((HashMap::new(), HashSet::new())),
            helds: Mutex::new((HashMap::new(), HashSet::new())),
            source_states: Mutex::new((HashMap::new(), HashSet::new())),
            connected: AtomicBool::new(false),
            connected_at: AtomicI64::new(0),
            progress: Mutex::new(None),
            hub_restarting: AtomicBool::new(false),
            hub_system_message: AtomicBool::new(false),
            hub_previews_made: AtomicBool::new(false),
            hub_helper_in_vm: AtomicBool::new(false),
            hub_held_return: std::sync::atomic::AtomicU8::new(HELD_RETURN_UNSAID),
            hub_checks_askers: Mutex::new(None),
            delays: Mutex::new(Vec::new()),
            pong_pending: AtomicBool::new(false),
            expire_log: Mutex::new(ExpireLog::default()),
            liveness: LinkLiveness::default(),
            alerts: crate::os_alerts::OsAlerts::default(),
        }
    }

    /// An OS permission the node lacks or waits on, said to the hub once
    /// (and again on each welcome) while it stands ([`crate::os_alerts`]).
    pub fn permission_blocked(&self, alert: pill_proto::wire::OsPermissionAlert) {
        self.alerts.raise(alert, |frame| self.send(frame));
    }

    /// One said blocked is resolved: the hub takes its ask back.
    pub fn permission_resolved(&self, key: &str) {
        self.alerts.resolve(key, now_ms(), |frame| self.send(frame));
    }

    /// New pieces are in the store.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// The hub pinged: the writer is woken to flush the pong queued for it,
    /// so a node with nothing to send answers at once, not at its next
    /// heartbeat.
    fn note_ping(&self) {
        self.pong_pending.store(true, Ordering::Release);
        self.wake.notify_one();
    }

    /// Whether a pong waits to be flushed, and from now on none does.
    fn take_pong_pending(&self) -> bool {
        self.pong_pending.swap(false, Ordering::AcqRel)
    }

    /// Send a frame that says how things are now. A bulk frame (a piece of
    /// a file, a page of a listing) waits in its own lane ([`BulkLines`]),
    /// behind everything else, and so does a branch's bundle
    /// ([`BundleLines`]).
    pub fn send(&self, frame: NodeFrame) {
        if is_bulk(&frame) {
            let size = bulk_bytes(&frame);
            let mut bulk = self.bulk.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // Stamped under the lock, so each tier stays in time order.
            bulk.put(frame, size, std::time::Instant::now());
            drop(bulk);
            self.wake.notify_one();
            return;
        }
        if carries_bundle(&frame) {
            let mut bundles = self.bundles.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // Stamped under the lock, so they stay in time order.
            bundles.put(frame, std::time::Instant::now());
            drop(bundles);
            self.wake.notify_one();
            return;
        }
        let mut loose = self.loose.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if loose.len() >= LOOSE_LIMIT {
            loose.pop_front();
        }
        loose.push_back(frame);
        drop(loose);
        self.wake.notify_one();
    }

    /// An account to verify, on the line that stands or not at all: its
    /// address signs whoever opens it in, so none waits for a later line,
    /// whose hub may be another, or for a thread whose account is signed in
    /// again by then ([`Self::let_go_verifications`]).
    pub fn verification(&self, frame: pill_proto::verification::VerificationRequiredFrame) {
        let mut loose = self.loose.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // Under the lock: a line that goes down from here on lets go of it.
        if !self.connected() {
            return;
        }
        if loose.len() >= LOOSE_LIMIT {
            loose.pop_front();
        }
        loose.push_back(NodeFrame::VerificationRequired(frame));
        drop(loose);
        self.wake.notify_one();
    }

    /// Lets go of every account to verify not sent yet: its line is over.
    fn let_go_verifications(&self) {
        self.loose.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|frame| !matches!(frame, NodeFrame::VerificationRequired(_)));
    }

    /// Lets go of every word of what this node carries not sent yet: the
    /// hello being made says it ([`crate::node::Node::carries_for_hello`]).
    pub(crate) fn let_go_carries(&self) {
        self.loose.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|frame| !matches!(frame, NodeFrame::Carries(_)));
    }

    /// Whether a word of what this node carries waits for the line.
    #[cfg(test)]
    pub(crate) fn has_queued_carries(&self) -> bool {
        self.loose.lock().unwrap().iter().any(|frame| matches!(frame, NodeFrame::Carries(_)))
    }

    /// The line is down. Whether it was up.
    fn line_down(&self) -> bool {
        let was = self.connected.swap(false, Ordering::AcqRel);
        self.set_hub_reads_helper_in_vm(false);
        self.let_go_verifications();
        was
    }

    /// Takes every call `call` of the hub's tools ([`NodeFrame::ToolCall`])
    /// still waiting in the loose frames out of them, unsent: a call nobody
    /// waits for any longer is never put on the line, and a call sent again
    /// after a reconnect is never sent a second time from here. Says how
    /// many were taken out.
    pub fn evict_tool_call(&self, call: &str) -> usize {
        let mut loose = self.loose.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = loose.len();
        loose.retain(|frame| !matches!(frame, NodeFrame::ToolCall(f) if f.call == call));
        before - loose.len()
    }

    /// The next loose frame to put on the line, in order: a call of the
    /// hub's tools nobody waits for any longer is dropped on the way
    /// ([`loose_goes`]), and a live one marked as on the line. None once
    /// every loose frame has gone. The lock is never held while a frame is
    /// looked at.
    pub(crate) fn next_loose(&self, tools: &crate::tools::Tools) -> Option<NodeFrame> {
        loop {
            let frame = self.loose.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pop_front()?;
            if loose_goes(tools, &frame)
                && let Some(frame) = self.as_read(frame)
            {
                return Some(frame);
            }
        }
    }

    /// A job's frame: held in its job's order, its output bounded.
    pub fn job(&self, out: JobOut) {
        self.jobs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).put(out);
        self.wake.notify_one();
    }

    /// The jobs whose frames wait for the line.
    pub fn jobs_waiting(&self) -> Vec<JobId> {
        self.jobs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).order.iter().cloned().collect()
    }

    /// A routine's frame: a script's result, a watcher's state or its
    /// event. Held in the routines' own lane ([`RoutineLines`]).
    pub fn routine(&self, frame: NodeFrame) {
        match frame {
            frame @ (NodeFrame::RoutineWatchEvent(_) | NodeFrame::RoutineWatchState(_) | NodeFrame::RoutineScriptResult(_)) => {
                self.routines.lock().unwrap_or_else(std::sync::PoisonError::into_inner).put(frame);
                self.wake.notify_one();
            }
            other => self.send(other),
        }
    }

    fn take_routines(&self) -> (Vec<NodeFrame>, bool) {
        self.routines.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take(ROUTINE_TURN, std::time::Instant::now())
    }

    /// Loose frames to send now, at most `max`, oldest first, filtering dead
    /// tool calls and marking live ones as on the line via [`Self::next_loose`];
    /// and whether any is left waiting. The writer takes them as text, held
    /// to a turn's bytes too ([`Self::take_loose_text`]).
    #[cfg(test)]
    pub(crate) fn take_loose(&self, max: usize, tools: &crate::tools::Tools) -> (Vec<NodeFrame>, bool) {
        let mut frames = Vec::with_capacity(max);
        while frames.len() < max {
            let Some(frame) = self.next_loose(tools) else { break };
            frames.push(frame);
        }
        let left = !self.loose.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty();
        (frames, left)
    }

    /// Loose frames to send now, as their text on the line: at most `max`
    /// frames, and no more once `max_bytes` have been taken (one frame
    /// always goes), oldest first, dead tool calls dropped and live ones
    /// marked as on the line ([`Self::next_loose`]); and whether any is
    /// left waiting. Each frame taken is put on the line: none is taken
    /// and then left.
    fn take_loose_text(&self, max: usize, max_bytes: usize, tools: &crate::tools::Tools) -> serde_json::Result<(Vec<String>, bool)> {
        let mut texts = Vec::new();
        let mut bytes = 0usize;
        while texts.len() < max && bytes < max_bytes {
            let Some(frame) = self.next_loose(tools) else { break };
            let text = serde_json::to_string(&frame)?;
            bytes += text.len();
            texts.push(text);
        }
        let left = !self.loose.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty();
        Ok((texts, left))
    }

    /// Bulk frames to send now, a turn's worth ([`BulkLines::take`]).
    #[cfg(test)]
    fn take_bulk(&self, budget: usize) -> (Vec<NodeFrame>, bool) {
        self.bulk.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take(budget, std::time::Instant::now())
    }

    /// Bulk frames to send now, a turn's worth, each kept with what it was
    /// put with ([`BulkLines::take_kept`]).
    /// Frames let go past [`BULK_TTL`] on the way are said in the log,
    /// once the lock is let go.
    fn take_bulk_kept(&self, budget: usize) -> (Vec<BulkTaken>, bool) {
        self.take_bulk_kept_at(budget, std::time::Instant::now())
    }

    /// As [`Link::take_bulk_kept`], at `now`.
    fn take_bulk_kept_at(&self, budget: usize, now: std::time::Instant) -> (Vec<BulkTaken>, bool) {
        let mut bulk = self.bulk.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let taken = bulk.take_kept(budget, now);
        let expired = bulk.expired.take();
        drop(bulk);
        if let Some((dropped, oldest)) = expired
            && let Some((dropped, oldest)) = self.note_expired(dropped, oldest, now)
        {
            warn_expired(dropped, oldest);
        }
        taken
    }

    /// Bulk frames let go past [`BULK_TTL`] at `now`: what to say in the
    /// log now, if anything. Said at once the first time, then at most once
    /// every [`BULK_EXPIRE_WARN_EVERY`], with every frame let go since the
    /// last saying and the oldest of them, so a long stall never fills the
    /// log with a warning a turn.
    fn note_expired(&self, dropped: usize, oldest: Duration, now: std::time::Instant) -> Option<(usize, Duration)> {
        let mut log = self.expire_log.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        log.dropped += dropped;
        log.oldest = log.oldest.max(oldest);
        if log.said_at.is_some_and(|at| now.saturating_duration_since(at) < BULK_EXPIRE_WARN_EVERY) {
            return None;
        }
        log.said_at = Some(now);
        Some((std::mem::take(&mut log.dropped), std::mem::take(&mut log.oldest)))
    }

    /// Bulk frames taken and not sent after all, back at the front of the
    /// line's bulk frames ([`BulkLines::put_back`]).
    fn put_back_bulk(&self, rest: Vec<BulkTaken>) {
        if rest.is_empty() {
            return;
        }
        self.bulk.lock().unwrap_or_else(std::sync::PoisonError::into_inner).put_back(rest);
    }

    /// The next bundle frame to send at `now`, and whether any is left
    /// waiting ([`BundleLines::take`]). What was let go is said in the log,
    /// once the lock is let go: it takes minutes of a line that moves
    /// nothing else, so never often.
    fn take_bundle_at(&self, now: std::time::Instant) -> (Option<NodeFrame>, bool) {
        let mut bundles = self.bundles.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let taken = bundles.take(now);
        let let_go = bundles.let_go.take();
        drop(bundles);
        if let Some((dropped, oldest)) = let_go {
            tracing::warn!(dropped, oldest_ms = u64::try_from(oldest.as_millis()).unwrap_or(u64::MAX), "pieces of a branch's bundle waited too long for the line and were let go unsent");
        }
        taken
    }

    /// Whether anything that goes before kept pieces, jobs and bulk frames
    /// waits: the gateway tunnel's frames, a state, a context, held
    /// messages or a source's state not yet sent, a loose frame.
    fn has_urgent(&self, gateway: &Option<mpsc::Receiver<NodeFrame>>) -> bool {
        use std::sync::PoisonError;
        gateway.as_ref().is_some_and(|rx| !rx.is_empty())
            || !self.states.lock().unwrap_or_else(PoisonError::into_inner).1.is_empty()
            || !self.contexts.lock().unwrap_or_else(PoisonError::into_inner).1.is_empty()
            || !self.helds.lock().unwrap_or_else(PoisonError::into_inner).1.is_empty()
            || !self.source_states.lock().unwrap_or_else(PoisonError::into_inner).1.is_empty()
            || !self.loose.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
            || self.has_terminals()
    }

    /// Jobs' frames to send now, a turn's worth, whether more wait, and,
    /// for frames taken, what marks them in flight until it drops: counted
    /// before the lock on `jobs` is let go, so [`Link::jobs_flushed`] never
    /// sees them neither waiting nor in flight.
    fn take_jobs(&self) -> (Vec<NodeFrame>, bool, Option<JobsInFlight<'_>>) {
        let mut jobs = self.jobs.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (frames, left) = jobs.take(JOB_TURN, std::time::Instant::now());
        let in_flight = (!frames.is_empty()).then(|| JobsInFlight::new(&self.jobs_in_flight));
        drop(jobs);
        (frames, left, in_flight)
    }

    /// Whether every job's frame handed to the link has gone on the line:
    /// no job is held in `jobs`, and no batch taken from it is still being
    /// written. A job is held there from its first frame until its end
    /// (`Ended` or `Failed`) is taken, so one still running (started, or
    /// printing, and not ended) keeps this false. A stopping node waits for
    /// this, after its jobs are stopped, before it closes the link, so the
    /// output and the end of the jobs its stop cut reach the hub.
    pub fn jobs_flushed(&self) -> bool {
        let jobs = self.jobs.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        jobs.order.is_empty() && self.jobs_in_flight.load(Ordering::Acquire) == 0
    }

    /// A live computer-use frame: it replaces the thread's frame still
    /// waiting, if any. Sent only when nothing else waits; while the line is
    /// down none is kept.
    pub fn pip(&self, frame: pill_proto::cua::CuaPipFrameEvent) {
        if !self.connected() {
            return;
        }
        self.pips.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(frame.thread_id.clone(), frame);
        self.wake.notify_one();
    }

    /// A live frame waiting, the one of the first thread.
    fn take_pip(&self) -> Option<NodeFrame> {
        self.pips.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pop_first().map(|(_, frame)| NodeFrame::CuaPip(frame))
    }

    fn has_pip(&self) -> bool {
        !self.pips.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
    }

    /// A standalone terminal's live event, for the hub's viewers of it: it
    /// goes with the urgent frames, never behind a file's pieces or a
    /// page of a listing, and none is kept while the line is down (a
    /// viewer is replayed what it lacks when it subscribes again). Past
    /// [`TERMINAL_HELD_BYTES`] waiting, the terminal's output still waiting
    /// is let go for one [`TerminalEventKind::Lagged`] from its first, and
    /// nothing more of that terminal is sent until the hub subscribes to it
    /// again ([`Link::terminal_resumed`]): a viewer never sees output with
    /// a hole in it.
    ///
    /// [`TerminalEventKind::Lagged`]: pill_proto::terminal::TerminalEventKind::Lagged
    pub fn terminal(&self, terminal_id: &str, event: pill_proto::terminal::TerminalEventKind) {
        if !self.connected() {
            return;
        }
        self.terminals.lock().unwrap_or_else(std::sync::PoisonError::into_inner).put(terminal_id, event, TERMINAL_HELD_BYTES);
        self.wake.notify_one();
    }

    /// An answer to one of the hub's terminal orders, or a piece of a
    /// subscribe's replay: on the terminal lane behind what waits of
    /// `terminal_id` (its pieces before its answer), never on the line's
    /// lane for anything else. An answer is never let go while the line is
    /// up; a replay only as its terminal's live output is ([`Link::terminal`],
    /// [`Link::terminal_let_go`]). None is kept while the line is down (the
    /// hub fails whatever it asked then).
    pub fn terminal_kept(&self, terminal_id: &str, frame: pill_proto::terminal::NodeTerminalFrame) {
        use pill_proto::terminal::NodeTerminalFrame;
        if !self.connected() {
            return;
        }
        let (size, output) = match &frame {
            NodeTerminalFrame::Replay { event, .. } => (terminal_frame_size(terminal_id, event), event.seq()),
            other => (serde_json::to_vec(other).map_or(256, |bytes| bytes.len() + 32), None),
        };
        self.terminals.lock().unwrap_or_else(std::sync::PoisonError::into_inner).put_kept(terminal_id, NodeFrame::Terminal(frame), size, output);
        self.wake.notify_one();
    }

    /// The hub subscribed to a terminal again: its output goes once more.
    pub fn terminal_resumed(&self, terminal_id: &str) {
        self.terminals.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lagged.remove(terminal_id);
    }

    /// The hub has no viewer of a terminal any longer: what waits of its
    /// output, live and replayed, is let go. Answers still go.
    pub fn terminal_let_go(&self, terminal_id: &str) {
        self.terminals.lock().unwrap_or_else(std::sync::PoisonError::into_inner).let_go(terminal_id);
    }

    /// Terminals' events to send now, at most `budget` bytes of them (one
    /// always goes).
    fn take_terminals(&self, budget: usize) -> Vec<NodeFrame> {
        self.terminals.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take(budget)
    }

    fn has_terminals(&self) -> bool {
        !self.terminals.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
    }

    /// A thread's state. Only the latest for each thread is ever sent.
    pub fn state(&self, frame: StateFrame) {
        let mut states = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        states.1.insert(frame.thread.clone());
        states.0.insert(frame.thread.clone(), frame);
        drop(states);
        self.wake.notify_one();
    }

    /// A thread's task stopped: what was last said of it, if it said the
    /// thread runs a turn or holds work, is said again as idle (`state`,
    /// never `Running`, holding no work). So no live state outlives the
    /// task that watched it, nor is said again on the next connection.
    pub fn state_idle(&self, thread: &ThreadId, state: LiveState) {
        let state = if state == LiveState::Running { LiveState::Warm } else { state };
        let mut states = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(known) = states.0.get(thread) else { return };
        if known.state != LiveState::Running && !known.holds_work && !known.holds_background {
            return;
        }
        let frame = StateFrame { state, holds_work: false, holds_background: false, at: now_ms(), ..known.clone() };
        states.1.insert(thread.clone());
        states.0.insert(thread.clone(), frame);
        drop(states);
        self.wake.notify_one();
    }

    /// The context a thread has used. Only the latest for each thread is
    /// ever sent.
    pub fn context(&self, frame: ContextFrame) {
        let mut contexts = self.contexts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        contexts.1.insert(frame.thread.clone());
        contexts.0.insert(frame.thread.clone(), frame);
        drop(contexts);
        self.wake.notify_one();
    }

    /// Whether every loose frame has gone out.
    pub fn loose_sent(&self) -> bool {
        self.loose.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
    }

    /// Whether what a stopping node last says has gone out (DUR-1): every
    /// loose frame (an update's `swapping`, an order refused as the stop
    /// began) and every routine's result or state.
    pub fn stop_words_sent(&self) -> bool {
        self.loose_sent() && self.routines.lock().unwrap_or_else(std::sync::PoisonError::into_inner).control.is_empty()
    }

    /// Whether the hub reads a message of the system's as one
    /// ([`MessageFrom::System`](pill_proto::transcript::MessageFrom::System)),
    /// as its last welcome said. A hub from before could not read a piece
    /// that held one, and would lose the whole batch it came in.
    pub fn hub_speaks_system_message(&self) -> bool {
        self.hub_system_message.load(Ordering::Acquire)
    }

    /// What the hub's welcome said of [`Link::hub_speaks_system_message`].
    pub fn set_hub_speaks_system_message(&self, on: bool) {
        self.hub_system_message.store(on, Ordering::Release);
    }

    /// Whether the hub reads what a frame's smaller copies came to
    /// ([`NodeFrame::PreviewsMade`]), as its last welcome said.
    pub fn hub_reads_previews_made(&self) -> bool {
        self.hub_previews_made.load(Ordering::Acquire)
    }

    /// What the hub's welcome said of [`Link::hub_reads_previews_made`].
    pub fn set_hub_reads_previews_made(&self, on: bool) {
        self.hub_previews_made.store(on, Ordering::Release);
    }

    /// Whether the hub reads where the thread that asks for a run is
    /// ([`pill_proto::wire::HELPER_IN_VM_FEATURE`]), as the welcome of the line
    /// that stands said; never with no line.
    pub fn hub_reads_helper_in_vm(&self) -> bool {
        self.hub_helper_in_vm.load(Ordering::Acquire)
    }

    /// What the hub's welcome said of [`Link::hub_reads_helper_in_vm`].
    pub fn set_hub_reads_helper_in_vm(&self, on: bool) {
        self.hub_helper_in_vm.store(on, Ordering::Release);
    }

    /// Whether the hub answers who may ask for a run in a thread whose token the
    /// node holds ([`pill_proto::wire::ASKER_CHECK_FEATURE`]), as its last
    /// welcome said: with no line too, unlike the above, or a thread that moved
    /// while this machine was cut off would be asked for here unasked. None
    /// before the first welcome since the node started: not known.
    pub fn hub_checks_askers(&self) -> Option<bool> {
        *self.hub_checks_askers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// What the hub's welcome said of [`Link::hub_checks_askers`].
    pub fn set_hub_checks_askers(&self, on: bool) {
        *self.hub_checks_askers.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(on);
    }

    /// `frame` as the hub on the line reads it, a question of a run one thread
    /// asks for in another; none where it reads no such frame. Any other as it
    /// is. Looked at as it is written, not as it is asked: one asked on another
    /// line, its first copy or one asked again, may go to another hub.
    fn as_read(&self, mut frame: NodeFrame) -> Option<NodeFrame> {
        let in_vm = match &mut frame {
            NodeFrame::Helper(question) => &mut question.in_vm,
            NodeFrame::AskerCheck(_) if self.hub_checks_askers() != Some(true) => return None,
            NodeFrame::AskerCheck(question) => &mut question.in_vm,
            _ => return Some(frame),
        };
        *in_vm = in_vm.filter(|_| self.hub_reads_helper_in_vm());
        Some(frame)
    }

    /// Whether the hub takes back what the node held for a turn that no
    /// longer runs ([`pill_proto::wire::HeldFrame::returned`]), as its last
    /// welcome said.
    pub fn hub_takes_returns(&self) -> bool {
        self.hub_held_return.load(Ordering::Acquire) == HELD_RETURN_TAKEN
    }

    /// Whether no hub has welcomed the node yet, to say whether it takes
    /// back what the node held ([`Link::hub_takes_returns`]).
    pub fn hub_returns_unsaid(&self) -> bool {
        self.hub_held_return.load(Ordering::Acquire) == HELD_RETURN_UNSAID
    }

    /// What the hub's welcome said of [`Link::hub_takes_returns`].
    pub fn set_hub_takes_returns(&self, on: bool) {
        self.hub_held_return.store(if on { HELD_RETURN_TAKEN } else { HELD_RETURN_REFUSED }, Ordering::Release);
    }

    /// Whether the hub has welcomed the node on a connection that stands.
    pub fn connected(&self) -> bool {
        self.connected.load(Ordering::Acquire)
    }

    /// When bytes from the hub last arrived on the connection that stands,
    /// None when none does. Bytes, not whole frames: a slow line may be a
    /// long time over one large frame, with everything else behind it.
    pub fn heard_at(&self) -> Option<tokio::time::Instant> {
        let progress = self.progress.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        progress.as_ref().filter(|_| self.connected()).map(StreamProgress::last_read_at)
    }

    /// The messages held for a thread. Only the latest for each thread is
    /// ever sent.
    pub fn held(&self, frame: HeldFrame) {
        let mut helds = self.helds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        helds.1.insert(frame.thread.clone());
        helds.0.insert(frame.thread.clone(), frame);
        drop(helds);
        self.wake.notify_one();
    }

    /// [`Link::take_helds`], for tests elsewhere in the node.
    #[cfg(test)]
    pub(crate) fn take_helds_for_test(&self, all: bool) -> Vec<HeldFrame> {
        self.take_helds(all)
    }

    /// With `all`, every thread that has a message held as well as those
    /// not yet sent. A thread with none held is said once and then forgotten.
    fn take_helds(&self, all: bool) -> Vec<HeldFrame> {
        let mut helds = self.helds.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (known, unsent) = &mut *helds;
        let mut frames: Vec<HeldFrame> = known.values().filter(|frame| unsent.contains(&frame.thread) || (all && !frame.messages.is_empty())).cloned().collect();
        frames.sort_by_key(|frame| frame.at);
        known.retain(|_, frame| !frame.messages.is_empty());
        unsent.clear();
        frames
    }

    /// How a folder of past sessions stands. Only the latest for each
    /// folder is ever sent.
    pub fn source_state(&self, frame: SourceStateFrame) {
        let mut sources = self.source_states.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        sources.1.insert(frame.source.clone());
        sources.0.insert(frame.source.clone(), frame);
        drop(sources);
        self.wake.notify_one();
    }

    /// A folder no longer read: nothing said of it is sent, now or on the
    /// next connection.
    pub fn forget_source_state(&self, source: &str) {
        let mut sources = self.source_states.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        sources.0.remove(source);
        sources.1.remove(source);
    }

    /// With `all`, every folder's state; else those not yet sent.
    pub(crate) fn take_source_states(&self, all: bool) -> Vec<SourceStateFrame> {
        let mut sources = self.source_states.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (known, unsent) = &mut *sources;
        let mut frames: Vec<SourceStateFrame> = if all {
            known.values().cloned().collect()
        } else {
            unsent.iter().filter_map(|source| known.get(source).cloned()).collect()
        };
        frames.sort_by_key(|frame| frame.at);
        unsent.clear();
        frames
    }

    fn take_contexts(&self, all: bool) -> Vec<ContextFrame> {
        let mut contexts = self.contexts.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (known, unsent) = &mut *contexts;
        let frames = if all {
            known.values().cloned().collect()
        } else {
            unsent.iter().filter_map(|thread| known.get(thread).cloned()).collect()
        };
        unsent.clear();
        frames
    }

    pub fn counts(&self) -> (u32, u32) {
        let states = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let count = |wanted: LiveState| states.0.values().filter(|frame| frame.state == wanted).count() as u32;
        (count(LiveState::Running), count(LiveState::Warm))
    }

    /// How many threads, as last said, run a turn or hold model work in the
    /// background (`holds_work`: agents of their own). Commands and shells
    /// left running alone (`holds_background`) never count, though the
    /// restart ends them with their harness (their threads are told,
    /// [`crate::node::Node::keep_interrupted_background`]): what an update
    /// waits on before it restarts the node.
    pub fn active_work_count(&self) -> usize {
        let states = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        states.0.values().filter(|frame| frame.state == LiveState::Running || frame.holds_work).count()
    }

    fn take_states(&self, all: bool) -> Vec<StateFrame> {
        let mut states = self.states.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (known, unsent) = &mut *states;
        let mut frames: Vec<StateFrame> = if all {
            known.values().cloned().collect()
        } else {
            unsent.iter().filter_map(|thread| known.get(thread).cloned()).collect()
        };
        // In the order they were said, as the messages held are.
        frames.sort_by_key(|frame| frame.at);
        unsent.clear();
        frames
    }

    fn take_delays(&self) -> (Option<u32>, Option<u32>) {
        let mut delays = std::mem::take(&mut *self.delays.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        if delays.is_empty() {
            return (None, None);
        }
        delays.sort_unstable();
        (Some(delays[delays.len() / 2]), delays.last().copied())
    }
}

impl Default for Link {
    fn default() -> Self {
        Self::new()
    }
}

/// The first wait before dialling again, and the longest.
const FIRST_WAIT: Duration = Duration::from_millis(100);
const LONGEST_WAIT: Duration = Duration::from_secs(5);
/// A connection that lasted this long was a good one: the next wait starts
/// short again. One that was welcomed and dropped at once was not, so a hub
/// that keeps dropping the node is not dialled many times a second.
const GOOD_CONNECTION_MS: i64 = 5_000;
/// How far each wait before dialling again strays from what the backoff
/// says, either way, as a share of it: nodes dropped together (a hub that
/// restarted, or was held up) do not all dial back at one moment, into a
/// hub busy with the hellos of all the others.
const JITTER: f64 = 0.2;

/// What a hub that is restarting says as it closes every node's connection
/// (`pill-hub`'s `nodes::RESTARTING`).
pub const HUB_RESTARTING: &str = "the hub is restarting";
/// What a hub that stops says as it closes every node's connection
/// (`pill-hub`'s `nodes::STOPPING`).
pub const HUB_STOPPING: &str = "the hub is stopping";
/// After the hub on this machine said it is restarting: the first wait
/// before dialling it again, the longest, and for how long the waits stay
/// that short. The hub
/// that comes back is dialled within moments of listening, so the turns
/// the node runs meanwhile lose no time.
const RESTART_FIRST_WAIT: Duration = Duration::from_millis(200);
const RESTART_LONGEST_WAIT: Duration = Duration::from_millis(500);
const RESTART_DIAL_WINDOW: Duration = Duration::from_secs(60);

/// The wait after `wait` before the next dial: twice as long, up to
/// [`LONGEST_WAIT`], or [`RESTART_LONGEST_WAIT`] while a hub that said it
/// restarts is awaited.
fn next_wait(wait: Duration, restarting: bool) -> Duration {
    (wait * 2).min(if restarting { RESTART_LONGEST_WAIT } else { LONGEST_WAIT })
}

/// `wait`, strayed by up to [`JITTER`] of it either way: `roll`, from 0 up
/// to 1, says where in that range.
fn jittered(wait: Duration, roll: f64) -> Duration {
    let roll = if roll.is_finite() { roll.clamp(0.0, 1.0) } else { 0.5 };
    wait.mul_f64(1.0 + JITTER * (2.0 * roll - 1.0))
}

/// A number from 0 up to 1, at random.
fn roll() -> f64 {
    // The low 53 bits of a random id: all of them random (a v4 id's fixed
    // version and variant bits are above them, at bits 76-79 and 62-63),
    // and as many as a double holds exactly.
    (uuid::Uuid::new_v4().as_u128() & ((1u128 << 53) - 1)) as f64 / (1u64 << 53) as f64
}

/// Keep a connection to the hub for as long as the node runs.
pub async fn run(node: Arc<Node>) {
    let mut wait = FIRST_WAIT;
    // Until when a hub that said it restarts is dialled quickly.
    let mut restart_until: Option<tokio::time::Instant> = None;
    loop {
        node.link.liveness.note();
        if let Err(err) = session_until_forced(&node).await {
            tracing::info!(error = %err, "hub: not connected");
        }
        node.link.alerts.lost();
        crate::lifeline::hub_lost();
        let welcomed = node.link.line_down();
        // What the hub acknowledged stays kept by age from now until a hub
        // welcomes the node again: one put back to an earlier copy while
        // it was away is sent what it lost.
        node.store().line_lost(now_ms());
        if welcomed {
            restart_until = None;
            if now_ms() - node.link.connected_at.load(Ordering::Acquire) >= GOOD_CONNECTION_MS {
                wait = FIRST_WAIT;
            }
        }
        // Quickly only for the hub on this machine (its local socket, or a
        // node it started): a fleet of remote nodes behind a proxy keeps
        // its backoff, so a hub restarting is not dialled ten times as often.
        if node.link.hub_restarting.swap(false, Ordering::AcqRel) && (local_socket(&node.shared.config.hub).is_some() || crate::lifeline::managed()) {
            restart_until = Some(tokio::time::Instant::now() + RESTART_DIAL_WINDOW);
            wait = RESTART_FIRST_WAIT;
        }
        tokio::time::sleep(jittered(wait, roll())).await;
        wait = next_wait(wait, restart_until.is_some_and(|until| tokio::time::Instant::now() < until));
    }
}

/// How long a session told to tear down ([`LinkLiveness::force_reconnect`])
/// is given to end by itself (its writer sees the word, and ends in order)
/// before it is dropped where it stands.
const FORCED_GRACE: Duration = Duration::from_secs(10);

/// One connection ([`connected`]), torn down when the watchdog says the line
/// is wedged, or what this node says in its hello has changed
/// ([`says_again_when_it_holds_otherwise`]): its writer hears it and ends the session in order; one that
/// does not within [`FORCED_GRACE`] (held in a dial, a TLS handshake, a
/// write the kernel never takes) is dropped, its socket with it.
async fn session_until_forced(node: &Arc<Node>) -> anyhow::Result<()> {
    let mut forced = node.link.liveness.subscribe();
    let session = connected(node);
    tokio::pin!(session);
    tokio::select! {
        result = &mut session => result,
        Ok(()) = forced.changed() => {
            // Why, whoever asked for it has said ([`crate::watchdog`],
            // [`says_again_when_it_holds_otherwise`]).
            tracing::info!("hub: the line is torn down, to be dialled again");
            match tokio::time::timeout(FORCED_GRACE, &mut session).await {
                Ok(result) => result,
                Err(_) => Err(anyhow::anyhow!("the line did not end when told to: dropped and dialled again")),
            }
        }
    }
}

/// The path of the hub's socket, when the hub's address is a local one:
/// `unix:` and the path.
pub fn local_socket(hub: &str) -> Option<&std::path::Path> {
    hub.strip_prefix("unix:").filter(|path| !path.is_empty()).map(std::path::Path::new)
}

/// Dial the socket a hub on this machine listens on for its own node.
///
/// Over this socket nobody types anything, so each end has to know who the
/// other is before a word is said. The system says it. The socket's file
/// must be this user's, and whoever listens there must run as this user:
/// then it is the hub that started this node, or one the same person runs.
/// To anything else the node says nothing, its key least of all. The hub
/// checks the node the same way, and then its key like any node's.
#[cfg(unix)]
async fn dial_local(path: &std::path::Path) -> anyhow::Result<tokio::net::UnixStream> {
    use std::os::unix::fs::MetadataExt;
    let me = crate::process::user();
    let owner = std::fs::metadata(path).map_err(|err| anyhow::anyhow!("{}: {err}", path.display()))?.uid();
    anyhow::ensure!(owner == me, "the socket {} belongs to another user: not dialled", path.display());
    let stream = tokio::time::timeout(Duration::from_secs(10), tokio::net::UnixStream::connect(path))
        .await
        .map_err(|_| anyhow::anyhow!("no answer at {}", path.display()))?
        .map_err(|err| anyhow::anyhow!("{}: {err}", path.display()))?;
    let listener = stream.peer_cred()?.uid();
    anyhow::ensure!(listener == me, "whoever listens at {} runs as another user: nothing is said to it", path.display());
    Ok(stream)
}

/// The same on Windows, where a hub's local socket is a named pipe and the
/// file at `path` only names it (`pill_platform::transport::hub_pipe`). The
/// system says who listens there too: the pipe must be this user's and open
/// to this user alone, checked before a word is said to it. The hub's end is
/// closed to everyone else by that same list, and the hub then checks this
/// node's key like any node's.
#[cfg(windows)]
async fn dial_local(path: &std::path::Path) -> anyhow::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    pill_platform::transport::hub_pipe::connect(path, Duration::from_secs(10)).await.map_err(|err| anyhow::anyhow!("{}: {err}", path.display()))
}

/// One connection, from dial to drop.
async fn connected(node: &Arc<Node>) -> anyhow::Result<()> {
    let config = &node.shared.config;
    if let Some(path) = local_socket(&config.hub) {
        #[cfg(any(unix, windows))]
        {
            let stream = dial_local(path).await?;
            let (stream, progress) = Tracked::new(stream);
            // The address is only a form: the socket is already the hub's.
            let (socket, _) = tokio::time::timeout(Duration::from_secs(10), tokio_tungstenite::client_async("ws://localhost/", stream))
                .await
                .map_err(|_| anyhow::anyhow!("no answer at {}", path.display()))??;
            return over(node, socket, progress, Session::default()).await;
        }
        #[cfg(not(any(unix, windows)))]
        anyhow::bail!("{}: a hub's local socket cannot be dialled on this system", path.display());
    }
    let (socket, progress) = tokio::time::timeout(Duration::from_secs(10), dial_remote(&config.hub))
        .await
        .map_err(|_| anyhow::anyhow!("no answer from {}", config.hub))??;
    over(node, socket, progress, Session::default()).await
}

/// Where a hub's `ws://` or `wss://` address points ([`parse_remote_hub`]).
#[derive(Debug)]
struct RemoteHub {
    /// The WebSocket request: the address whole, its path and query kept.
    request: tokio_tungstenite::tungstenite::handshake::client::Request,
    /// `wss`: TLS over the TCP connection.
    #[cfg_attr(not(test), allow(dead_code))]
    secure: bool,
    /// The host to dial, an IPv6 address without its brackets.
    host: String,
    /// The port named, or 443 (`wss`) or 80 (`ws`).
    port: u16,
}

/// Reads a hub's network address: `ws://` or `wss://` only.
fn parse_remote_hub(hub: &str) -> anyhow::Result<RemoteHub> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let request = hub.into_client_request()?;
    let uri = request.uri();
    let secure = match uri.scheme_str() {
        Some("wss") => true,
        Some("ws") => false,
        _ => anyhow::bail!("{hub}: the hub's address must be ws:// or wss://"),
    };
    let host = uri.host().ok_or_else(|| anyhow::anyhow!("{hub}: the hub's address names no host"))?.trim_start_matches('[').trim_end_matches(']').to_owned();
    let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
    Ok(RemoteHub { request, secure, host, port })
}

/// The WebSocket to a hub dialled over the network ([`dial_remote`]).
type RemoteSocket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<Tracked<tokio::net::TcpStream>>>;

/// Dials the hub at its `ws://` or `wss://` address, the TCP connection
/// counted below TLS ([`Tracked`]): what it counts as written is what the
/// kernel took, never what TLS only buffered.
async fn dial_remote(hub: &str) -> anyhow::Result<(RemoteSocket, StreamProgress)> {
    let RemoteHub { request, host, port, .. } = parse_remote_hub(hub)?;
    let tcp = tokio::net::TcpStream::connect((host.as_str(), port)).await.map_err(|err| anyhow::anyhow!("{host}:{port}: {err}"))?;
    // With no delay on the line: a frame of a few bytes, such as the word
    // that an order is done, otherwise waits for the hub to acknowledge the
    // one before it, which can be 40 ms.
    tcp.set_nodelay(true)?;
    // Keepalive on: a hub gone without a word (its machine off, the
    // network cut, a half-open line in CLOSE_WAIT) is found by the kernel,
    // and the read below ends, rather than the line waiting forever.
    if let Err(err) = keepalive(&tcp) {
        tracing::debug!(error = %err, "hub: TCP keepalive could not be set");
    }
    let (tcp, progress) = Tracked::new(tcp);
    let (socket, _) = tokio_tungstenite::client_async_tls_with_config(request, tcp, None, None).await?;
    Ok((socket, progress))
}

/// How long a line to the hub may be idle before the kernel asks whether
/// the other end is still there, and how often it asks again.
pub const KEEPALIVE_IDLE: Duration = Duration::from_secs(30);
pub const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(10);

/// Turns TCP keepalive on for a line to the hub ([`KEEPALIVE_IDLE`],
/// [`KEEPALIVE_INTERVAL`]).
pub fn keepalive(tcp: &tokio::net::TcpStream) -> std::io::Result<()> {
    let keepalive = socket2::TcpKeepalive::new().with_time(KEEPALIVE_IDLE);
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", target_os = "freebsd", target_os = "ios", target_os = "windows"))]
    let keepalive = keepalive.with_interval(KEEPALIVE_INTERVAL);
    socket2::SockRef::from(tcp).set_tcp_keepalive(&keepalive)
}

/// How soon a writer that found the store busy looks at its kept pieces
/// again, when nothing else wakes it first.
const SPOOL_RETRY: Duration = Duration::from_millis(25);
/// How long the writer's reads of kept pieces may be put off, the store
/// busy each time it looks, before one read waits its turn for the store
/// (off the runtime's threads): under a store that is never free for long,
/// kept pieces still go, late but never left to chance.
const SPOOL_FALLBACK: Duration = Duration::from_millis(250);

/// Kept pieces as the store gives them ([`crate::store::Store::kept_after`]).
type SpoolRows = Vec<(i64, i64, String)>;
/// How the writer reads kept pieces when it waits its turn for the store:
/// the store's [`crate::store::Store::kept_after`].
type SpoolRead = Arc<dyn Fn(i64, usize) -> anyhow::Result<SpoolRows> + Send + Sync>;
/// A read of kept pieces waiting its turn for the store, with the store's
/// count of writes of pieces read before it.
type SpoolPending = Option<(u64, tokio::task::JoinHandle<anyhow::Result<SpoolRows>>)>;

/// The pending read's answer, once it has one; never, with none.
async fn spool_answer(pending: &mut SpoolPending) -> Result<anyhow::Result<SpoolRows>, tokio::task::JoinError> {
    match pending {
        Some((_, read)) => read.await,
        None => std::future::pending().await,
    }
}

/// How an acknowledgement is written: the store's [`crate::store::Store::ack`].
type AckWrite = Arc<dyn Fn(&ThreadId, u64) + Send + Sync>;

/// How the hub's acknowledgement of usage is taken: [`crate::usage::take_ack`].
type UsageAckTake = Arc<dyn Fn(u64, &str) + Send + Sync>;

/// The hub's acknowledgements of usage, taken beside the reader: taking
/// one writes to the sessions' file, which an import of transcripts holds
/// for as long as it runs, and the reader never waits on it. One at a
/// time, in the order they came, each as it is ([`crate::usage::take_ack`]
/// checks each against what was sent). Once its session is over none is
/// begun: the next session's welcome says what the hub holds.
#[derive(Clone)]
struct UsageAcks {
    queue: mpsc::UnboundedSender<(u64, String)>,
    open: Arc<AtomicBool>,
}

impl UsageAcks {
    /// Starts the taker: it ends once the session is over ([`Self::close`])
    /// or every handle to the queue is gone, the one it is taking done.
    fn start(take: UsageAckTake) -> (UsageAcks, tokio::task::JoinHandle<()>) {
        let (queue, mut taken) = mpsc::unbounded_channel::<(u64, String)>();
        let open = Arc::new(AtomicBool::new(true));
        let worker = {
            let open = open.clone();
            tokio::spawn(async move {
                while let Some((upto, epoch)) = taken.recv().await {
                    if !open.load(Ordering::Acquire) {
                        break;
                    }
                    let take = take.clone();
                    if let Err(err) = tokio::task::spawn_blocking(move || take(upto, &epoch)).await {
                        tracing::warn!(error = %err, "an acknowledgement of usage could not be taken");
                    }
                }
            })
        };
        (UsageAcks { queue, open }, worker)
    }

    fn take(&self, upto: u64, epoch: String) {
        let _ = self.queue.send((upto, epoch));
    }

    fn close(&self) {
        self.open.store(false, Ordering::Release);
    }
}

/// Closes a session's [`UsageAcks`] however the session ends.
struct UsageAcksDone(UsageAcks);

impl Drop for UsageAcksDone {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// The hub's acknowledgements, written to the store beside the reader so
/// the reader never waits on the store's file: only the furthest of each
/// thread's waits, and each is written once, in its own step, while no
/// later welcome was taken ([`crate::store::Store::ack_since`],
/// [`crate::store::Store::welcome`]). Ended with its session: what waits is
/// written first, and no write is cut off part way. One taken as the
/// session ends (the reader stopped as the writer looked last) may go
/// unwritten: the next session's welcome says it again ([`Welcome::have`]),
/// and a piece sent again meanwhile is told by its number.
#[derive(Default)]
struct Acks {
    waiting: Mutex<HashMap<ThreadId, u64>>,
    wake: Notify,
    done: AtomicBool,
}

impl Acks {
    /// The hub holds every piece of `thread` up to `seq`.
    fn take(&self, thread: ThreadId, seq: u64) {
        {
            let mut waiting = self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let furthest = waiting.entry(thread).or_insert(seq);
            *furthest = (*furthest).max(seq);
        }
        self.wake.notify_one();
    }

    fn drain(&self) -> HashMap<ThreadId, u64> {
        std::mem::take(&mut *self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// The session is over: what waits is written, then the writer ends.
    fn finish(&self) {
        self.done.store(true, Ordering::Release);
        self.wake.notify_one();
    }

    /// Writes what waits with `ack` (the store's), off the runtime's own
    /// threads, until the session is over and nothing waits.
    async fn write(self: Arc<Self>, ack: AckWrite) {
        loop {
            let batch = self.drain();
            if !batch.is_empty() {
                let ack = ack.clone();
                let written = tokio::task::spawn_blocking(move || {
                    for (thread, seq) in batch {
                        ack(&thread, seq);
                    }
                })
                .await;
                if let Err(err) = written {
                    tracing::warn!(error = %err, "acknowledgements could not be recorded");
                }
                continue;
            }
            if self.done.load(Ordering::Acquire) {
                // One taken between the look and the end is written too.
                if self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
                    return;
                }
                continue;
            }
            self.wake.notified().await;
        }
    }
}

/// A rollback that changed nothing (a thread left with only a gap: nothing
/// follows on from what the hub holds) is found again at every welcome
/// until the hub holds more: said once a run, by its thread and marks.
/// Rollbacks that send something again change the spool, and are said
/// each time.
#[derive(Default)]
struct RolledBackNoted(Mutex<HashSet<(ThreadId, u64, u64)>>);

impl RolledBackNoted {
    /// Most kept before the set starts again (a warning said twice, the
    /// worst of it).
    const MAX: usize = 4096;

    /// Whether `back` is to be said: true unless it changed nothing and
    /// was said already this run.
    fn first(&self, back: &crate::store::RolledBack) -> bool {
        if back.replayed > 0 {
            return true;
        }
        let mut noted = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if noted.len() >= Self::MAX {
            noted.clear();
        }
        noted.insert((back.thread.clone(), back.hub_has, back.acked_was))
    }
}

/// This run's [`RolledBackNoted`].
static ROLLED_BACK_NOTED: std::sync::LazyLock<RolledBackNoted> = std::sync::LazyLock::new(RolledBackNoted::default);

/// Says, for each thread the hub holds less of than it acknowledged, what
/// is sent again and what is lost for good, and what that points to
/// ([`rollback_cause`]). `away_ms`: how long no hub had welcomed this node
/// before this one (acknowledged pieces are kept by age over all of it,
/// [`crate::store::Store::line_lost`]). `restore`: the restore of the hub's
/// databases its welcome named, and how long ago it was, when recent
/// ([`pill_proto::wire::HubRestored::recent_at`]). How many it said.
fn note_rolled_back(rolled_back: &[crate::store::RolledBack], away_ms: Option<i64>, restore: Option<(&str, i64)>, noted: &RolledBackNoted) -> usize {
    let away_ms = away_ms.unwrap_or(0);
    let (restore_id, restore_age_ms) = restore.unwrap_or(("", -1));
    let mut said = 0;
    for back in rolled_back {
        if !noted.first(back) {
            continue;
        }
        said += 1;
        let cause = rollback_cause(back, restore.is_some());
        if back.missing.is_empty() {
            tracing::warn!(
                thread = %back.thread,
                hub_has = back.hub_has,
                acked_was = back.acked_was,
                replayed = back.replayed,
                pending = back.pending,
                away_ms,
                restore_id,
                restore_age_ms,
                cause,
                "hub: holds less of a thread than it acknowledged (put back to an earlier copy); what it lost is sent again"
            );
        } else {
            let missing: Vec<String> = back.missing.iter().map(|(from, to)| if from == to { from.to_string() } else { format!("{from}-{to}") }).collect();
            let missing_pieces: u64 = back.missing.iter().map(|(from, to)| to.saturating_sub(*from) + 1).sum();
            tracing::warn!(
                thread = %back.thread,
                hub_has = back.hub_has,
                acked_was = back.acked_was,
                replayed = back.replayed,
                pending = back.pending,
                missing = %missing.join(","),
                missing_pieces,
                away_ms,
                restore_id,
                restore_age_ms,
                cause,
                "hub: holds less of a thread than it acknowledged (put back to an earlier copy), and some of what it lost is no longer kept here: only what follows on from what it holds is sent again, the rest stays a gap"
            );
        }
    }
    said
}

/// What a thread's hub holding less than it acknowledged points to, for the
/// log ([`note_rolled_back`]): a recent restore of the hub's databases by
/// its watchdog, when its welcome named one (`restored`); else, a hub that
/// names a thread it holds none of forgot it, or never kept it (a hub
/// that says restores never names a dropped thread, nor one it holds
/// nothing of, outside one); one that holds some lost pieces it had
/// written. A hub too old to say restores may have been restored all the
/// same.
fn rollback_cause(back: &crate::store::RolledBack, restored: bool) -> &'static str {
    if restored {
        "the hub's watchdog put its databases back to the copy made before an update that failed: what it acknowledged after that copy it lost"
    } else if back.hub_has == 0 {
        "the hub names the thread and holds none of it, and says no recent restore (or is too old to say one): forgotten or never kept there"
    } else {
        "the hub holds less of the thread than it acknowledged, and says no recent restore (or is too old to say one): its record lost pieces it had written"
    }
}

/// Ends a session's [`Acks`] however the session ends, even dropped mid-way.
struct AcksDone(Arc<Acks>);

impl Drop for AcksDone {
    fn drop(&mut self) {
        self.0.finish();
    }
}

/// How one session behaves beyond the frames themselves.
#[derive(Default)]
struct Session {
    /// A sandbox server's: no self-update, no past sessions of the machine
    /// (only its own runs' usage), and the gateway tunnel carried when the
    /// hub does.
    sandbox: bool,
    /// Set to true to end the session (a newer one replaces it): the hub is
    /// sent a close, and nothing a turn runs is touched.
    stop: Option<watch::Receiver<bool>>,
}

/// Run one hub session over a WebSocket the node accepted, from the hello
/// to the drop or until `stop` turns true: the same session `run` keeps
/// over the connection it dials, for a sandbox server's hub. Turns go on
/// whatever becomes of the session; what the hub has not acknowledged is
/// sent again to the next ([`Welcome::have`]).
pub async fn serve_ws<S>(node: &Arc<Node>, socket: tokio_tungstenite::WebSocketStream<S>, progress: StreamProgress, stop: watch::Receiver<bool>) -> anyhow::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    /// However the session ends, even dropped mid-way, the node is no
    /// longer connected.
    struct Disconnected<'a>(&'a Arc<Node>);
    impl Drop for Disconnected<'_> {
        fn drop(&mut self) {
            self.0.link.line_down();
            // As [`run`]'s: kept by age until the next welcome.
            self.0.store().line_lost(now_ms());
        }
    }
    let _disconnected = Disconnected(node);
    over(node, socket, progress, Session { sandbox: true, stop: Some(stop) }).await
}

/// Tasks a session started: ended with it, however it ends, so a session
/// that is dropped mid-way (replaced by a newer one) leaves none running.
#[derive(Default)]
struct SessionTasks(Vec<tokio::task::AbortHandle>);

impl Drop for SessionTasks {
    fn drop(&mut self) {
        for task in &self.0 {
            task.abort();
        }
    }
}

/// A session's end, for routines' scripts ([`crate::routines::RoutineSupervisor::disconnected`]).
struct RoutinesEnd<'a>(&'a crate::routines::RoutineSupervisor, u64);

/// A session's line for the hub's MCP servers: what waits on the hub
/// through it fails as it ends.
struct McpLine<'a>(&'a crate::mcp_proxy::McpProxy);

impl Drop for McpLine<'_> {
    fn drop(&mut self) {
        self.0.line_down();
    }
}

impl Drop for RoutinesEnd<'_> {
    fn drop(&mut self) {
        self.0.disconnected(self.1);
    }
}

/// A session's standbys ([`crate::ask::StandbyPool`]), ended with it.
struct StandbysOfSession<'a>(&'a Arc<Node>);

impl Drop for StandbysOfSession<'_> {
    fn drop(&mut self) {
        crate::ask::flush_standbys(self.0, "the hub's line ended");
    }
}

/// The gateway tunnel's hold on a session, let go with it.
struct TunnelAttached(Arc<crate::gateway_tunnel::GatewayTunnel>, u64);

impl Drop for TunnelAttached {
    fn drop(&mut self) {
        self.0.detach(self.1);
    }
}

/// The lists of tools the hello names as held, so the hub does not send
/// them again ([`Hello::tool_catalogs`]). None when they cannot be read:
/// the hub then sends each list once on this connection, as to a node from
/// before.
fn held_catalogs(node: &Node) -> Vec<String> {
    match node.store().held_catalogs(pill_proto::wire::HELD_CATALOGS_MAX) {
        Ok(held) => held,
        Err(err) => {
            tracing::warn!(error = %err, "the lists of tools held were not read: the hub sends each again");
            Vec::new()
        }
    }
}

/// Where this node keeps its threads' own folders (`<data>/threads`), links
/// followed, as an agent working in one sees it: said in its hello when the
/// hub would take it ([`pill_proto::threads_dir_ok`]).
fn threads_dir(data: &std::path::Path) -> Option<String> {
    let threads = data.join("threads");
    // Before its first thread the folder is not there: its data folder is.
    let real = std::fs::canonicalize(&threads).or_else(|_| std::fs::canonicalize(data).map(|data| data.join("threads"))).ok()?;
    pill_proto::threads_dir_ok(real.to_str()?)
}

/// The person's home folder as this node writes `~/` out
/// ([`crate::sessions::expand`]): as it is named, links not followed. Said in
/// its hello when the hub would take it ([`pill_proto::home_ok`]).
fn home() -> Option<String> {
    pill_proto::home_ok(crate::harness_tools::real_home().to_str()?)
}

/// What this node says it can do in its hello: every one of
/// [`WIRE_FEATURES`], and `files_reveal` only when its machine has a
/// desktop to show a path on (`can_reveal`) and it is no cloud sandbox
/// (`sandbox`: a sandbox server's link, or [`crate::node::Shared::in_sandbox`]);
/// `vault_card_fill`, `vault_login_fill`, `vault_login_anywhere`, `vault_fill_frame_host` and
/// `oauth_capture` likewise, only
/// where it has a desktop and is no cloud sandbox; `vault_sync` and `machine_telemetry` on any
/// machine that is no cloud sandbox (a headless one syncs a local password file, and says what it
/// is busy with, too).
/// Where it holds a call from elsewhere (`confines`), the sandbox, egress
/// confinement, helper programs and the one tier it holds the network in;
/// on Windows without its administrator setup, the last two alone
/// ([`crate::integration_egress::Holds::features`]).
/// `integration_secret_env_helper` where `pill-printenv` is beside it, at a
/// path a config can name (`secret_env_helper`,
/// [`crate::integrations::has_pill_printenv`]), whatever it confines.
fn hello_features(sandbox: bool, can_reveal: bool, confines: Option<crate::integration_egress::Holds>, secret_env_helper: bool) -> Vec<String> {
    let mut features: Vec<String> = WIRE_FEATURES.iter().map(|feature| (*feature).to_owned()).collect();
    if can_reveal && !sandbox {
        features.push(pill_proto::wire::FILES_REVEAL_FEATURE.to_owned());
    }
    // A vaulted card's field typed into a page of this machine's browser
    // (VC-4): only by a machine with a desktop a person browses on, never
    // a cloud sandbox or a headless server.
    if can_reveal && !sandbox {
        features.push(pill_proto::vault::VAULT_CARD_FILL_FEATURE.to_owned());
        // A vaulted login's field likewise (VS-1): into any secure page its
        // owner allows, or through computer use.
        features.push(pill_proto::vault::VAULT_LOGIN_FILL_FEATURE.to_owned());
        features.push(pill_proto::vault::VAULT_LOGIN_ANYWHERE_FEATURE.to_owned());
        // Either in the frame of the page it names.
        features.push(pill_proto::vault::VAULT_FILL_FRAME_HOST_FEATURE.to_owned());
    }
    // A sign-in's return caught on its loopback: only where a person's
    // browser comes back to.
    if can_reveal && !sandbox {
        features.push(pill_proto::wire::OAUTH_CAPTURE_FEATURE.to_owned());
    }
    // A password manager synced on this machine (VS-1): any machine of the
    // owner's, desktop or not, never a cloud sandbox.
    if !sandbox {
        features.push(pill_proto::vault::VAULT_SYNC_FEATURE.to_owned());
        // And one item's values fetched when used, for a live-fetch source
        // of its pool (VS-1R3).
        features.push(pill_proto::vault::VAULT_SYNC_JIT_FEATURE.to_owned());
    }
    // What the machine is busy with (`crate::telemetry`): a machine of the
    // owner's alone, desktop or not. A cloud sandbox refuses the read too.
    if !sandbox {
        features.push(pill_proto::wire::MACHINE_TELEMETRY_FEATURE.to_owned());
    }
    // An owner's sign-in at a terminal: wherever one can be opened.
    if cfg!(unix) {
        features.push(pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_TERMINAL_FEATURE.to_owned());
        features.push(pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_TERMINAL_ENTER_FEATURE.to_owned());
    }
    // Pill's own Telegram app: only where this node holds one.
    if crate::integrations::holds_telegram_app() {
        features.push(pill_proto::integrations_exec::INTEGRATION_TELEGRAM_DEFAULT_APP_FEATURE.to_owned());
    }
    // Pill's own `pill-printenv`, which a seeded config names: only where it
    // is beside this node, for its own machine's calls and one from
    // elsewhere alike. The hub names the system's to any other.
    if secret_env_helper {
        features.push(pill_proto::integrations_exec::INTEGRATION_SECRET_ENV_HELPER_FEATURE.to_owned());
    }
    // Only a machine that can hold a call from elsewhere in the OS's own
    // sandbox, its network included, says so (`sandbox-exec` on macOS;
    // Landlock and a namespace of its own or Landlock's TCP rules on
    // Linux; an AppContainer and its administrator setup on Windows): the
    // hub sends no other one such a call. Windows without that setup says
    // what it does hold, an offline one, in words of its own.
    if let Some(holds) = confines {
        features.extend(holds.features().into_iter().map(str::to_owned));
    }
    features
}

/// How often a Windows node looks whether it still holds of a call from
/// elsewhere what its hello said ([`says_again_when_it_holds_otherwise`]).
const HOLDS_LOOKED_AT_EVERY: Duration = Duration::from_secs(30);

/// What this node holds of a call from elsewhere now, read off the
/// runtime's threads (on Windows, the system's filters are): one that could
/// not be read holds none.
async fn holds_now(node: &Arc<Node>) -> Option<crate::integration_egress::Holds> {
    let data = node.shared.config.data.clone();
    tokio::task::spawn_blocking(move || crate::integrations::confinement(&data)).await.unwrap_or(None)
}

/// The longest a Windows node's hello waits to read its administrator setup:
/// well within what the hub gives a new line to say hello (10 s).
const HOLDS_SAID_WITHIN: Duration = Duration::from_secs(3);

/// What the hello says this node holds of a call from elsewhere
/// ([`holds_now`]). On Windows the firewall is asked, which may not answer:
/// past [`HOLDS_SAID_WITHIN`] the hello says the offline tier alone, and the
/// line is dialled again once the setup is read whole
/// ([`says_again_when_it_holds_otherwise`]).
async fn holds_for_hello(node: &Arc<Node>) -> Option<crate::integration_egress::Holds> {
    if !cfg!(windows) {
        return holds_now(node).await;
    }
    crate::integration_egress::holds_within(HOLDS_SAID_WITHIN, holds_now(node), || {
        tracing::warn!("hub: this machine's setup for integration calls from elsewhere could not be read in time: only offline ones are taken until it is");
        crate::integration_egress::holds_unread()
    })
    .await
}

/// Windows: an administrator makes or takes down the setup that lets a call
/// from elsewhere reach the network while the line is up, and features are
/// said in the hello alone. So once this node holds other than it `said`,
/// the line ends in order and is dialled again. Until then each run is
/// checked here all the same, and refused where the setup is gone. A call
/// out on the line at that moment is lost to its caller, and the routine
/// scripts running here end with the session ([`RoutinesEnd`]).
async fn says_again_when_it_holds_otherwise(node: Arc<Node>, said: Option<crate::integration_egress::Holds>) {
    crate::integration_egress::holds_otherwise(said, HOLDS_LOOKED_AT_EVERY, || holds_now(&node)).await;
    tracing::info!("hub: what this machine can hold of integration calls from elsewhere has changed: the line is dialled again to say so");
    node.link.liveness.force_reconnect();
}

/// One connection once it is made, from the hello to the drop. `progress`
/// is its transport's ([`Tracked`]): how its writes are timed.
async fn over<S>(node: &Arc<Node>, socket: tokio_tungstenite::WebSocketStream<S>, progress: StreamProgress, session: Session) -> anyhow::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let config = &node.shared.config;
    // A standby warmed for this line's hub is never asked over another:
    // every one is ended with the session, however it ends.
    let _standbys = StandbysOfSession(node);
    // Where the line stands, for a call the hub does not answer in time:
    // awaiting the hub's welcome now, down once this session ends however
    // it ends.
    let line = node.shared.tools.line_opening();
    let (mut sink, mut stream) = socket.split();
    // Said in this hello, and removed once the hub has welcomed it. A
    // sandbox server never updates itself: its image is its hub's to swap.
    let outcome = if session.sandbox { None } else { crate::update::take_outcome(&config.data) };
    let capabilities = if session.sandbox { crate::update::capabilities_for(true, crate::shims::shim_bin().is_some()) } else { crate::update::capabilities() };

    // How long the hub waited for the hello, for a sandbox's own account of
    // its start.
    let greeting = std::time::Instant::now();
    let holds = holds_for_hello(node).await;
    // A sandbox server's link, or any node a sandbox provider started
    // (`PILL_SANDBOX_PROVIDER`): its desktop is no one's to show on, so
    // whether it has one is not looked at.
    let sandbox = session.sandbox || node.shared.in_sandbox();
    let can_reveal = !sandbox && pill_files::reveal::can_reveal_on_this_host();
    let hello = NodeFrame::Hello(Hello {
        wire: WIRE_VERSION,
        min_version: Some(WIRE_MIN_VERSION),
        max_version: Some(WIRE_VERSION),
        features: hello_features(sandbox, can_reveal, holds, crate::integrations::has_pill_printenv()),
        node: node.shared.node.clone(),
        key: config.key.clone(),
        engine: engine::version(),
        version: crate::update::version().to_owned(),
        carries: node.carries_for_hello().await,
        live: Some(node.live_turns()?),
        sends_bodies: true,
        join: config.join.clone(),
        machine: Some(node.shared.machine.name.clone()).filter(|n| !n.is_empty()),
        os: Some(node.shared.machine.os.clone()).filter(|o| !o.is_empty()),
        microvm: Some(node.shared.vm.report()),
        computer_use: Some(node.shared.cua.status()),
        capacity: node.shared.machine.capacity,
        sandbox: std::env::var("PILL_SANDBOX_PROVIDER").ok().map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()),
        jobs: crate::jobs::hello_ids(|| node.link.jobs_waiting()),
        binary_version: Some(crate::update::version().into()),
        protocol_version: Some(pill_proto::wire::WIRE_VERSION),
        capabilities,
        arch: Some(std::env::consts::ARCH.into()),
        update: outcome.clone(),
        tool_catalogs: held_catalogs(node),
        boot_id: Some(crate::node::boot_id().to_owned()),
        threads_dir: threads_dir(&config.data),
        home: home(),
    });
    send_within(&mut sink, Message::Text(serde_json::to_string(&hello)?), &progress, WRITE_TIMEOUT).await?;
    if session.sandbox
        && let Some(boot) = crate::sandbox_server::BootTimes::of_this_start()
    {
        boot.hello_sent(greeting.elapsed());
    }

    // The hub answers with what it already holds, so nothing it has is sent
    // again: a large answer arriving slowly is waited for.
    let welcome = match recv_welcome(&mut stream, &progress, WELCOME_TIMEOUT, WRITE_TIMEOUT.saturating_mul(MAX_WRITE_MULTIPLIER)).await {
        Ok(welcome) => welcome,
        Err(err) => {
            if let Some(closed) = err.downcast_ref::<ClosedBeforeWelcome>() {
                heard_close(&node.link, &closed.reason);
                crate::spotlight::hub_closed(node, &closed.reason);
            }
            return Err(err);
        }
    };
    // The hub picks the version from the range the hello gave; one outside
    // it is a hub this node cannot follow.
    if !(WIRE_MIN_VERSION..=WIRE_VERSION).contains(&welcome.wire) {
        anyhow::bail!("the hub chose version {} of the frames; this node speaks {WIRE_MIN_VERSION}-{WIRE_VERSION}", welcome.wire);
    }
    // A call given up on is said only to a hub that takes it.
    node.shared.tools.hub_cancels(welcome.features.iter().any(|feature| feature == pill_proto::wire::CANCEL_TOOL_CALL_FEATURE));
    // What its threads' slots still drain, said again on every connection
    // (NH-3): a hub started again since puts their draining leases back.
    crate::handoff::announce_draining(node);
    // Computer use is offered, and said, only to a hub that speaks it.
    node.shared.cua.set_hub_speaks(welcome.features.iter().any(|feature| feature == pill_proto::cua::CUA_FEATURE)).await;
    // What the node's folder holds is said only to a hub that hears it: as
    // it last said it, or measured now.
    crate::retention::hub_welcomed(node, welcome.features.iter().any(|feature| feature == pill_proto::storage::NODE_STORAGE_GC_FEATURE));
    // What a frame's smaller copies came to is said only to a hub that reads it.
    node.link.set_hub_reads_previews_made(welcome.features.iter().any(|feature| feature == pill_proto::wire::PREVIEWS_MADE_FEATURE));
    // Where the thread that asks for a run is, only to a hub that reads it.
    node.link.set_hub_reads_helper_in_vm(welcome.features.iter().any(|feature| feature == pill_proto::wire::HELPER_IN_VM_FEATURE));
    // Whether a thread may still ask for runs from here, only of a hub that
    // answers it; with one that does not, a run that waits for its word goes
    // on, and an answer or a stop is refused.
    node.link.set_hub_checks_askers(welcome.features.iter().any(|feature| feature == pill_proto::wire::ASKER_CHECK_FEATURE));
    crate::helpers::hub_welcomed(node);
    crate::spotlight::hub_welcomed(node, welcome.features.iter().any(|feature| feature == pill_proto::spotlight::NODE_SPOTLIGHT_EXCLUSIONS_FEATURE));
    // A message of the system's is sent as one only to a hub that reads it.
    node.link.set_hub_speaks_system_message(welcome.features.iter().any(|feature| feature == pill_proto::wire::SYSTEM_MESSAGE_FEATURE));
    // An account to verify is said only to a hub that reads it, on the line
    // as it stands: its address is never kept here for a later one.
    let verifies = welcome.features.iter().any(|feature| feature == pill_proto::verification::VERIFICATION_REQUIRED_FEATURE);
    let weak = Arc::downgrade(node);
    node.shared.send_verifications_to(verifies.then(|| -> crate::node::VerificationsTo {
        Box::new(move |frame| {
            if let Some(node) = weak.upgrade() {
                node.link.verification(frame);
            }
        })
    }));
    // What the node held for a turn that no longer runs is handed back only
    // to a hub that takes it; to one that does not, it waits for the hub's
    // next turn again ([`crate::threads::hub_takes_returns`]).
    crate::threads::hub_takes_returns(node, welcome.features.iter().any(|feature| feature == pill_proto::wire::HELD_RETURN_FEATURE));
    // The node's own skills linked before are taken away only on a hub
    // that gives turns the hub's skills.
    node.shared.set_hub_skills(welcome.features.iter().any(|feature| feature == pill_proto::wire::HUB_SKILLS_FEATURE));
    // A skill is asked for whole only of a hub that sends one so.
    node.skill_cache.hub_packs(welcome.features.iter().any(|feature| feature == pill_proto::wire::SKILL_BUNDLES_FEATURE));
    // A hub that has macOS asked by an order of its own, or one from before.
    crate::integrations::welcomed(&config.data, &welcome.features);
    // The hub's MCP servers are reached through a hub that carries them,
    // and their frames go out on this line; however it ends, what waits on
    // the hub through it fails.
    let hub_mcp = welcome.features.iter().any(|feature| feature == pill_proto::wire::HUB_MCP_PROXY_FEATURE);
    welcome_mcp(&node.shared.mcp, hub_mcp, |names| node.engine.clear_mcp_cooldowns(names));
    {
        let weak = Arc::downgrade(node);
        node.shared.mcp.send_to(Box::new(move |frame| match weak.upgrade() {
            Some(node) if node.link.connected() => {
                node.link.send(frame);
                true
            }
            _ => false,
        }));
    }
    {
        let weak = Arc::downgrade(node);
        node.shared.mcp.set_live(Box::new(move |thread| {
            let Some(node) = weak.upgrade() else { return false };
            let Some(row) = node.store().thread(thread).ok().flatten() else { return false };
            (node.engine.turn_running(&row.chat) || node.engine.holds_model_work(&row.chat)) && !node.threads.stopping(thread)
        }));
    }
    let _mcp_line = McpLine(&node.shared.mcp);
    // What the hub holds of each thread, in one step. A thread it holds
    // less of than it acknowledged (put back to an earlier copy of its
    // record) has what it lost waiting again, ahead of what it never had:
    // the line below sends it all, in order, before anything newer.
    let have: Vec<(ThreadId, u64)> = welcome.have.iter().map(|have| (have.thread.clone(), have.seq)).collect();
    let away_since = node.store().line_down_since();
    let welcomed_at = now_ms();
    let welcomed = node.store().welcome(&have, welcomed_at)?;
    // A restore of the hub's databases its welcome names, if recent: then
    // what it lost is the restore's doing, never a thread it forgot.
    let restore = welcome.restored.as_ref().and_then(|restore| restore.recent_at(welcomed_at).map(|age| (restore.id.as_str(), age)));
    note_rolled_back(&welcomed.rolled_back, away_since.map(|since| welcomed_at.saturating_sub(since)), restore, &ROLLED_BACK_NOTED);
    // The rows of past sessions the hub already has are not sent again.
    let sessions_held = crate::sessions::Sent::held(welcome.sources.iter().map(|have| (have.source.clone(), have.version)));
    node.sessions.welcomed(&welcome.sources);
    node.sessions.retry_now(&welcome.retry);
    let up = line_up(node, &progress);
    node.link.liveness.note();
    // OS permissions still blocked, and those resolved while the line was
    // down, to a hub that takes them.
    node.link.alerts.welcomed(&welcome.features, |frame| node.link.send(frame));
    line.welcomed();
    // A hub back from a restart keeps this node from now on.
    crate::lifeline::hub_reconnected();
    // A rewind the hub had yet to settle is settled: it lost track of it.
    crate::checkpoints::hub_welcomed(node);
    // The models a harness signed in here lists, to a hub that takes them.
    crate::harness_models::welcomed(node, welcome.features.iter().any(|feature| feature == pill_proto::wire::HARNESS_MODELS_FEATURE), session.sandbox);
    // Its own look at its disk, logs and stores, to a hub that takes it.
    crate::diagnostics::welcomed(node, welcome.features.iter().any(|feature| feature == pill_proto::wire::NODE_DIAGNOSTICS_FEATURE), session.sandbox);
    // Codex Security's sealed scans, to a hub that takes them.
    node.shared.set_hub_takes_codex_security_scan(welcome.features.iter().any(|feature| feature == pill_proto::wire::CODEX_SECURITY_SCAN_FEATURE));
    if session.sandbox {
        tracing::info!("hub: connected to this sandbox");
        // Its hello asked no harness its version: they are asked now, beside
        // the session.
        crate::harness_updates::carries_after_welcome(node);
    } else {
        tracing::info!(hub = %config.hub, "hub: connected");
        crate::update::on_welcome(node, outcome.as_ref());
    }
    let mut tasks = SessionTasks::default();
    if cfg!(windows) {
        tasks.0.push(tokio::spawn(says_again_when_it_holds_otherwise(node.clone(), holds)).abort_handle());
    }
    // However the session ends, routines' scripts end with it: nothing
    // they start runs on without a hub to hear it. A sync is taken only
    // from the session it came on, and only while that session is open.
    let routine_session = node.routines.begin_session();
    // A sandbox's grants taken back as it went to sleep are written again
    // from this session on; a turn its last session left on a thread's
    // line still never writes its own (`crate::grants::begin_session`).
    crate::grants::begin_session(&node.shared.config.paths());
    let routines_end = RoutinesEnd(&node.routines, routine_session);

    // A sandbox server's harnesses reach the gateway through this session,
    // when the hub carries the tunnel; their frames wait here for the line.
    let (gateway_rx, tunnel) = match node.gateway_tunnel.get() {
        Some(tunnel) if session.sandbox && welcome.features.iter().any(|feature| feature == pill_proto::sandbox_tunnel::GATEWAY_TUNNEL_FEATURE) => {
            let (tx, rx) = mpsc::channel(crate::gateway_tunnel::SEND_QUEUE);
            let generation = tunnel.attach(tx);
            (Some(rx), Some(TunnelAttached(tunnel.clone(), generation)))
        }
        Some(tunnel) if session.sandbox => {
            // No request waits for a tunnel this hub will never carry.
            tunnel.mark_unsupported();
            tracing::warn!("hub: this hub does not carry the gateway tunnel; harnesses here cannot reach the gateway");
            (None, None)
        }
        _ => (None, None),
    };

    // What the hub reads comes back through here, in the order it was sent.
    let (orders_tx, mut orders_rx) = mpsc::unbounded_channel::<(HubFrame, String)>();
    let heard = Arc::new(Heard::new(&progress));
    // Acknowledgements are written beside the reader, never on it; those
    // of the welcome above were written before anything else was read.
    let acks = Arc::new(Acks::default());
    {
        let node = node.clone();
        // Only while no later welcome was taken: one of a session gone,
        // written late, never says more than a hub put back holds.
        let epoch = welcomed.epoch;
        tokio::spawn(acks.clone().write(Arc::new(move |thread: &ThreadId, seq: u64| match node.store().ack_since(thread, seq, epoch) {
            Ok(true) => {}
            Ok(false) => tracing::debug!(thread = %thread, seq, "an acknowledgement of a session before the hub's last welcome was not recorded"),
            Err(err) => tracing::warn!(error = %err, "could not record an acknowledgement"),
        })));
    }
    let _acks_done = AcksDone(acks.clone());
    // The hub's acknowledgements of usage, the same way.
    let (usage_acks, mut usage_taker) = {
        let node = node.clone();
        UsageAcks::start(Arc::new(move |upto: u64, epoch: &str| crate::usage::take_ack(&node, upto, epoch)))
    };
    let usage_done = UsageAcksDone(usage_acks.clone());
    let mut reader = {
        let (node, heard, progress) = (node.clone(), heard.clone(), progress.clone());
        let tunnel = tunnel.as_ref().map(|attached| attached.0.clone());
        let sandbox = session.sandbox;
        ReaderHandle::start(up, async move {
            let end = loop {
                // Why the hub ends the line, as it said it, ends the reader.
                let message = match next_message(&mut stream).await {
                    Ok(message) => message,
                    Err(end) => {
                        // A hub that restarts says so as it closes the
                        // line: this node runs on, every turn with it, and
                        // dials it again soon. One that stops says so: a
                        // node of its machine a restart left running stops.
                        if let ReaderEnd::Close { reason, .. } = &end {
                            heard_close(&node.link, reason);
                            crate::spotlight::hub_closed(&node, reason);
                        }
                        break end;
                    }
                };
                heard.mark(&progress);
                node.link.liveness.note();
                // The line is up after the welcome took what went
                // unanswered on the last one: an `initialize` unanswered
                // before now hung on a working line (#36562 R1-N2).
                node.shared.mcp.note_hub_alive();
                let mut text = match message {
                    // Its pong is queued: the writer flushes it. Only the
                    // hub's busy ping keeps a writer it holds up waiting.
                    Message::Ping(payload) => {
                        heard_ping(&node.link, &progress, &payload);
                        continue;
                    }
                    Message::Text(text) => text,
                    _ => continue,
                };
                match serde_json::from_str::<HubFrame>(&text) {
                    // A vaulted card's field to type into a page (VC-4):
                    // its text, which holds the value, wiped at once; the
                    // fill done beside the orders in a task of its own,
                    // never behind one that waits, and answered by its own
                    // frame.
                    Ok(HubFrame::VaultCardFill(order)) => {
                        zeroize::Zeroize::zeroize(&mut text);
                        // A sandbox says no `vault_card_fill`; one sent all
                        // the same is refused, never filled.
                        if sandbox || node.shared.in_sandbox() {
                            crate::vault_fill::refuse(&node, order, crate::vault_fill::FillError::NotHere);
                        } else {
                            crate::vault_fill::take(&node, order);
                        }
                    }
                    // A vaulted login's field (VS-1): as a card's, its text
                    // wiped at once, done beside the orders.
                    Ok(HubFrame::VaultLoginFill(order)) => {
                        zeroize::Zeroize::zeroize(&mut text);
                        if sandbox || node.shared.in_sandbox() {
                            crate::vault_fill::refuse_login(&node, order, crate::vault_fill::FillError::NotHere);
                        } else {
                            crate::vault_fill::take_login(&node, order);
                        }
                    }
                    // What a person does on a desktop they took over: its text,
                    // which holds what they type, wiped at once, and taken
                    // here in the order it came, never behind the orders.
                    Ok(HubFrame::CuaInput(order)) => {
                        zeroize::Zeroize::zeroize(&mut text);
                        crate::drive::take_cua_input(&node, order, sandbox);
                    }
                    // A password manager's probe, pull or push (VS-1): its
                    // text (a pull's credential, a push's item) wiped at
                    // once, run beside the orders, refused in a sandbox.
                    Ok(frame @ (HubFrame::VaultSyncProbe(_) | HubFrame::VaultSyncPull(_) | HubFrame::VaultSyncPush(_) | HubFrame::VaultSyncJitFetch(_))) => {
                        zeroize::Zeroize::zeroize(&mut text);
                        crate::vault_sync::take(&node, frame, sandbox || node.shared.in_sandbox());
                    }
                    // The gateway's answers go straight to the request that
                    // waits, never behind the orders.
                    Ok(frame @ (HubFrame::GatewayHttpHead(_) | HubFrame::GatewayHttpChunk(_) | HubFrame::GatewayHttpEnd(_))) => {
                        if let Some(tunnel) = &tunnel {
                            tunnel.deliver(frame);
                        }
                    }
                    // Whether a thread may still ask goes straight to the run
                    // that waits for it, never behind the orders.
                    Ok(HubFrame::AskerChecked(said)) => crate::helpers::checked(&node, said),
                    // A piece of a file the hub keeps goes straight to the
                    // start of a turn that waits for it in its thread's line.
                    Ok(HubFrame::AttachmentPiece(piece)) => {
                        node.pending_attachments.answered(piece);
                    }
                    // The hub's answer to a tool's call goes straight to the
                    // call that waits, never behind the orders, and on a
                    // node that is stopping too.
                    Ok(HubFrame::ToolResult(result)) => crate::drive::take_tool_result(&node, result),
                    // A piece of a skill's file or bundle goes straight to the
                    // start of a turn that waits for it; a look at the node's
                    // own skill folders is taken off the line.
                    Ok(frame @ (HubFrame::SkillBlobPiece(_) | HubFrame::SkillBundlePiece(_) | HubFrame::DetectLocalSkills(_))) => {
                        if !node.closing.load(Ordering::Acquire) || !matches!(frame, HubFrame::DetectLocalSkills(_)) {
                            crate::skill_sync::take(&node, &frame);
                        }
                    }
                    // A read of the machine's telemetry is answered off the
                    // line, never behind the orders; a sandbox's refused
                    // (`crate::telemetry`).
                    Ok(HubFrame::ReadMachineTelemetry(order)) => {
                        if !node.closing.load(Ordering::Acquire) {
                            crate::telemetry::take(&node, order, sandbox || node.shared.in_sandbox());
                        }
                    }
                    // The hub's MCP servers: a host's catalog and orders, and
                    // the answers and servers' messages of this node's
                    // sessions, beside the line, never behind the orders.
                    Ok(
                        frame @ (HubFrame::McpHostCatalog(_)
                        | HubFrame::McpProxyReq(_)
                        | HubFrame::McpProxyReply(_)
                        | HubFrame::McpProxyCancel(_)
                        | HubFrame::McpProxyClose(_)
                        | HubFrame::McpProxyServerNotice(_)
                        | HubFrame::McpTest(_)),
                    ) => {
                        if !node.closing.load(Ordering::Acquire) || matches!(frame, HubFrame::McpProxyReply(_)) {
                            node.shared.mcp.take(frame, sandbox || node.shared.in_sandbox());
                        }
                    }
                    Ok(HubFrame::Update(order)) if sandbox => {
                        tracing::warn!(update = %order.id, "hub: a sandbox server does not update itself; the order is passed over");
                    }
                    Ok(HubFrame::UpdateCancel(cancel)) if sandbox => {
                        tracing::debug!(update = %cancel.id, "hub: a sandbox server holds no update to call off; the cancel is passed over");
                    }
                    Ok(HubFrame::Ack(ack)) => acks.take(ack.thread, ack.seq),
                    // A job, a stop of one and a read of a file go from
                    // here, in the order they came, never behind the
                    // orders: none of them waits on the store (or the disk)
                    // before it is taken; only the first frame about files
                    // after a start makes the node's file state, once (a
                    // look at its folders, and their watch). A node that is
                    // stopping takes none, as it takes no order: a job is
                    // refused in so many words then, as is a remote command
                    // while the node drains for an update, never left for
                    // the hub to find lost. A stop is taken while it
                    // drains: a job stopped lets the update go sooner.
                    Ok(HubFrame::RunJob(order)) => {
                        // How the drain stands is told from memory alone:
                        // the threads' states as last said, never the store
                        // (but for the few large outputs kept, looked at in
                        // their folder).
                        let drain = || crate::update::draining_detail(node.link.active_work_count(), crate::jobs::running_count(), crate::integrations::unfinished_count(&node.shared.config.data)).unwrap_or_default();
                        // Looked at before `closing`: a drain that ends as
                        // the node restarts ends once `closing` is set, so
                        // one seen over is never seen with the node open.
                        let draining = crate::update::draining();
                        let refused = crate::jobs::arrival_refusal(node.closing.load(Ordering::Acquire), draining, order.remote, || node.stop_why(), drain);
                        take_run_job(&node.link, order, refused, |order| crate::jobs::run(&node, order));
                    }
                    Ok(HubFrame::StopJob(order)) => {
                        if !node.closing.load(Ordering::Acquire) {
                            crate::jobs::stop(&order);
                        }
                    }
                    // A standalone terminal's order is taken as it comes:
                    // typing never waits behind another order, and nothing
                    // here waits on a PTY (`crate::terminals::take` answers
                    // from the blocking pool). A node that is stopping
                    // refuses it there, in so many words.
                    Ok(HubFrame::Terminal(order)) => crate::terminals::take(&node, order),
                    // Every order about files (a listing, a read, a search
                    // and its stop, the volumes, Quick Go-To, what changed
                    // lately, a reveal) is taken here too: each is done
                    // beside the line and never waits behind an order that
                    // waits on the store ([`taken_beside_orders`]).
                    Ok(frame) if taken_beside_orders(&frame) => {
                        // One `files::take` gives back after all goes the
                        // orders' way, never dropped.
                        if !node.closing.load(Ordering::Acquire)
                            && let Some(frame) = crate::files::take(&node, frame)
                            && orders_tx.send((frame, text)).is_err()
                        {
                            break ReaderEnd::OrdersClosed;
                        }
                    }
                    Ok(HubFrame::UsageAck(ack)) => usage_acks.take(ack.upto, ack.epoch),
                    // The hub took what the node handed back: held no longer.
                    Ok(HubFrame::HeldReturned(taken)) => crate::threads::returned_taken(&node, taken),
                    Ok(HubFrame::Welcome(_)) | Ok(HubFrame::Unknown) => {}
                    Ok(frame) => {
                        // Noted before it waits its turn: a server the hub
                        // closes from here on, taken above as it comes, is
                        // not given to this turn either.
                        if let HubFrame::StartTurn(order) = &frame {
                            node.shared.mcp.start_arrived(&order.id, &order.thread);
                        }
                        if orders_tx.send((frame, text)).is_err() {
                            break ReaderEnd::OrdersClosed;
                        }
                    }
                    // A frame that cannot be read may hold a card's value
                    // (VC-4): its text is wiped before it is let go.
                    Err(err) => {
                        zeroize::Zeroize::zeroize(&mut text);
                        tracing::warn!(error = %err, "hub: a frame that could not be read");
                    }
                }
            };
            // A writer waiting for something to send sees the task end
            // ([`ReaderHandle::finished`]).
            end
        })
    };
    tasks.0.extend(reader.abort_handle());
    let mut orders = {
        let node = node.clone();
        tokio::spawn(async move {
            // A node just started takes no order until what the engine lost
            // is put back ([`drive::put_back`]): the link is up meanwhile.
            if !drive::put_back_settled(drive::PUT_BACK_MOST).await {
                tracing::warn!("hub: what the engine lost is still being put back; the hub's orders are taken all the same");
            }
            while let Some((frame, text)) = orders_rx.recv().await {
                drive::take_from(&node, frame, text, Some(routine_session)).await;
            }
        })
    };
    tasks.0.push(orders.abort_handle());

    // Rows of past sessions are read beside the line and wait for room on it.
    let (rows_tx, rows_rx) = mpsc::channel(ROWS_WAITING);
    // Usage goes the same way, to a hub that takes it. In a sandbox it is
    // only its own runs' (`run_usage`): the machine's transcripts are never
    // read there (`sessions::run` does not start).
    if welcome.features.iter().any(|feature| feature == "usage_import") {
        tasks.0.push(tokio::spawn(crate::usage::send(node.clone(), welcome.usage, welcome.usage_epoch.clone(), rows_tx.clone())).abort_handle());
    }
    // A sandbox sends no rows of past sessions of the machine it is on: its
    // own turns reach the hub as they run.
    if session.sandbox {
        drop((rows_tx, sessions_held));
    } else {
        tasks.0.push(tokio::spawn(crate::sessions::send_rows(node.clone(), sessions_held, rows_tx)).abort_handle());
    }
    // The writer holds the session's hold on the tunnel, and lets it go the
    // moment it is done with the line (`Lines::tunnel`).
    let lines = Lines { rows: rows_rx, gateway: gateway_rx, tunnel, stop: session.stop };
    let result = write(node, &mut sink, &heard, &mut reader, lines, &progress).await;
    // The orders task has ended, not only been told to, before the
    // routines hear the session is over: no order of this session is
    // taken after.
    orders.abort();
    let _ = tokio::time::timeout(Duration::from_secs(5), &mut orders).await;
    // No acknowledgement of usage of this session is begun from now, and
    // the one being taken is done before the next session's welcome.
    drop(usage_done);
    drop(tasks);
    let _ = tokio::time::timeout(Duration::from_secs(5), &mut usage_taker).await;
    drop(routines_end);
    result
}

/// The hub welcomed the node on a new line: what the last one left behind
/// is let go, then the line is up. In that order, and before the session's
/// reader starts: the reader answers a terminal's order the moment it
/// arrives, often before the writer first runs, and that answer is this
/// line's, never to be let go as stale. What it returns is what a reader is
/// started with ([`ReaderHandle::start`]).
fn line_up(node: &Node, progress: &StreamProgress) -> LineUp {
    let link = &node.link;
    // Pictures from before the line went down are stale: none is sent.
    link.pips.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
    // So are terminals' events: a viewer is replayed what it lacks when it
    // subscribes again on this line, and the hub has none until one does.
    node.terminals.welcomed();
    link.terminals.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
    link.let_go_verifications();
    link.connected_at.store(now_ms(), Ordering::Release);
    *link.progress.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(progress.clone());
    link.connected.store(true, Ordering::Release);
    LineUp(())
}

/// The line is up, what the last one left let go: made by [`line_up`] alone.
struct LineUp(());

/// Whether an order from the hub is about files ([`crate::files::take`]):
/// taken by the reader as it arrives, never queued behind the orders (a
/// turn's start, a grant waited for, a look at the store), since each is
/// done beside the line and answered under its own id.
fn taken_beside_orders(frame: &HubFrame) -> bool {
    matches!(
        frame,
        HubFrame::ListFolder(_)
            | HubFrame::ReadFile(_)
            | HubFrame::SearchFiles(_)
            | HubFrame::StopSearch(_)
            | HubFrame::ListVolumes(_)
            | HubFrame::FindFiles(_)
            | HubFrame::RecentFiles(_)
            | HubFrame::RevealFile(_)
    )
}

/// What a session's writer takes beside the store and the loose frames.
struct Lines {
    /// Rows of past sessions, read beside the line.
    rows: mpsc::Receiver<NodeFrame>,
    /// The session's hold on the gateway tunnel, when it carries it: let go
    /// (with `gateway`) the moment the writer is done with the line, before
    /// any wait on its end (the close sent to the hub, the reader's word of
    /// why it went), so a harness's request in flight ends at once and a
    /// new one waits for the next session, never for this one's goodbye.
    ///
    /// Declared before `gateway` on purpose: Rust drops a struct's fields in
    /// declaration order, so a whole `drop(lines)` lets go of the tunnel
    /// before its frames, just as [`let_go_of_tunnel`] does.
    tunnel: Option<TunnelAttached>,
    /// The gateway tunnel's frames, when this session carries it.
    gateway: Option<mpsc::Receiver<NodeFrame>>,
    /// Turns true when the session is to end.
    stop: Option<watch::Receiver<bool>>,
}

/// The most gateway frames sent before the line's other frames get a turn.
pub const GATEWAY_TURN: usize = 64;

/// The gateway tunnel's frames to send now, as their text on the line: at
/// most `max` frames, and no more once `max_bytes` have been taken (one
/// frame always goes, when one waits).
fn take_gateway_text(rx: &mut mpsc::Receiver<NodeFrame>, max: usize, max_bytes: usize) -> serde_json::Result<Vec<String>> {
    let mut texts = Vec::new();
    let mut bytes = 0usize;
    while texts.len() < max && bytes < max_bytes {
        let Ok(frame) = rx.try_recv() else { break };
        let text = serde_json::to_string(&frame)?;
        bytes += text.len();
        texts.push(text);
    }
    Ok(texts)
}

async fn next_gateway(gateway: &mut Option<mpsc::Receiver<NodeFrame>>) -> Option<NodeFrame> {
    match gateway {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// Let go of the session's hold on the gateway tunnel, then of its frames
/// ([`Lines::tunnel`]): its requests in flight end, and a request from now
/// on waits for the next session.
fn let_go_of_tunnel(tunnel: &mut Option<TunnelAttached>, gateway: &mut Option<mpsc::Receiver<NodeFrame>>) {
    drop(tunnel.take());
    drop(gateway.take());
}

async fn stop_asked(stop: &mut Option<watch::Receiver<bool>>) {
    match stop {
        Some(rx) => {
            let gone = rx.wait_for(|stop| *stop).await.is_err();
            if gone {
                // Whoever could stop it is gone: it runs until it drops.
                std::future::pending::<()>().await;
            }
        }
        None => std::future::pending().await,
    }
}

fn stopped(stop: &Option<watch::Receiver<bool>>) -> bool {
    stop.as_ref().is_some_and(|rx| *rx.borrow())
}

type Sink<S> = futures::stream::SplitSink<tokio_tungstenite::WebSocketStream<S>, Message>;

/// Sends one message, fed and flushed as one batch ([`WriteBudget`]):
/// given up once the line has not moved for `timeout`.
async fn send_within<S>(sink: &mut Sink<S>, message: Message, progress: &StreamProgress, timeout: Duration) -> anyhow::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let budget = WriteBudget::new(progress, timeout);
    budget.feed(sink, message).await?;
    budget.flush(sink).await
}

/// Writes to the hub until the session ends: what was said before the
/// line went down ([`catch_up`]), then what waits ([`pump`]). A write that
/// fails once the hub has closed says what the hub said, or why the line
/// could not be read ([`with_reader_end`]).
async fn write<S>(
    node: &Arc<Node>,
    sink: &mut Sink<S>,
    heard: &Heard,
    reader: &mut ReaderHandle,
    lines: Lines,
    progress: &StreamProgress,
) -> anyhow::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let link = &node.link;
    if reader.is_finished() {
        // The tunnel is let go before the line's end is waited on.
        drop(lines);
        return Err(reader.ended(sink).await);
    }
    let caught_up = catch_up(
        link,
        sink,
        &WriteBudget::new(progress, WRITE_TIMEOUT),
        || node.helpers.ask_again(),
        || calls_again(link, &node.shared.tools),
    )
    .await;
    if let Err(err) = caught_up {
        drop(lines);
        return Err(with_reader_end(err, reader).await);
    }

    let kept_after: SpoolRead = {
        let node = node.clone();
        Arc::new(move |after: i64, limit: usize| node.store().kept_after(after, limit))
    };
    let ends = Ends {
        link,
        store: node.store(),
        kept_after,
        asks: &node.asks,
        tools: &node.shared.tools,
        beat: Duration::from_millis(node.shared.config.heartbeat_ms.max(50)),
        progress: progress.clone(),
    };
    pump(&ends, sink, heard, reader, lines).await
}

/// What was said before the line went down, said again on a new one, in
/// one `budget`: first every thread's state, flushed alone, so the hub
/// opens the seats at the gateway of the turns and background work the
/// node runs before anything else of this node's is on the line (a harness
/// woken with the line, its model requests waiting on its token, is never
/// refused behind a backlog of tool calls); then the questions of threads
/// still waiting for the hub's leave to start (`helpers`), the calls of the
/// hub's tools still waiting (`calls`, asked for only once the states are
/// on the line), every thread's context and held messages, and how each
/// folder of past sessions stands, flushed together.
async fn catch_up<S>(
    link: &Link,
    sink: &mut Sink<S>,
    budget: &WriteBudget<'_>,
    helpers: impl FnOnce() -> Vec<NodeFrame>,
    calls: impl FnOnce() -> Vec<pill_proto::wire::ToolCallFrame>,
) -> anyhow::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let text = |frame: &NodeFrame| serde_json::to_string(frame);
    let states = link.take_states(true);
    if !states.is_empty() {
        for state in states {
            budget.feed(sink, Message::Text(text(&NodeFrame::State(state))?)).await?;
        }
        budget.flush(sink).await?;
    }
    // A thread still waiting for the hub's leave to start: the question may
    // have been lost with the last connection, so it is asked again.
    // So is whether the thread that asked for a run still runs here.
    for question in helpers().into_iter().filter_map(|question| link.as_read(question)) {
        budget.feed(sink, Message::Text(text(&question)?)).await?;
    }
    // The same for a call of one of the hub's tools. The hub tells a repeat
    // by the call's id. Each is marked as on the line (so a give-up of it
    // tells the hub), and taken out of the loose frames, where one made
    // while the line was down still waits: it is never sent twice.
    for call in calls() {
        budget.feed(sink, Message::Text(text(&NodeFrame::ToolCall(call))?)).await?;
    }
    for context in link.take_contexts(true) {
        budget.feed(sink, Message::Text(text(&NodeFrame::Context(context))?)).await?;
    }
    for held in link.take_helds(true) {
        budget.feed(sink, Message::Text(text(&NodeFrame::Held(held))?)).await?;
    }
    for source in link.take_source_states(true) {
        budget.feed(sink, Message::Text(text(&NodeFrame::SourceState(source))?)).await?;
    }
    budget.flush(sink).await
}

/// What the writer reads beside the line: the link's lanes, the store's
/// kept pieces, the waiting tool calls, and for the heartbeat its beat
/// and the system jobs' progress.
struct Ends<'a> {
    link: &'a Link,
    store: &'a crate::store::Store,
    /// The store's kept pieces read waiting the store's turn, off the
    /// runtime's threads ([`SPOOL_FALLBACK`]).
    kept_after: SpoolRead,
    asks: &'a crate::ask::Jobs,
    tools: &'a crate::tools::Tools,
    beat: Duration,
    /// How the line's transport moves ([`Tracked`]): each batch of writes is
    /// given up once it stops moving ([`WriteBudget`]), and a hub whose
    /// bytes still arrive, a large frame slowly, is never taken as silent.
    progress: StreamProgress,
}

/// A lane of what is not urgent, in the ring the writer serves them in:
/// kept pieces, then jobs' and routines' frames, then bulk frames, then
/// branches' bundles, then kept pieces again. The writer keeps which comes next across its turns, so a
/// turn given up for something urgent never starts the ring over.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum NonUrgentLane {
    Entries,
    JobsAndRoutines,
    Bulk,
    Bundles,
}

impl NonUrgentLane {
    const COUNT: usize = 4;

    fn next(self) -> NonUrgentLane {
        match self {
            NonUrgentLane::Entries => NonUrgentLane::JobsAndRoutines,
            NonUrgentLane::JobsAndRoutines => NonUrgentLane::Bulk,
            NonUrgentLane::Bulk => NonUrgentLane::Bundles,
            NonUrgentLane::Bundles => NonUrgentLane::Entries,
        }
    }
}

/// Send what waits, most urgent first, until the session ends.
///
/// Each turn: a heartbeat when one is due; then states, contexts, held
/// messages, sources' states, the gateway tunnel's frames and loose frames
/// (a bounded turn of each), flushed at once, and while more of them wait nothing
/// else goes; then the rest in a ring ([`NonUrgentLane`]): a turn of kept
/// pieces (at most [`ENTRY_TURN_BYTES`]), of jobs' and routines' frames,
/// of bulk frames ([`BulkLines`]) and of branches' bundles (one frame,
/// [`BundleLines`]), each lane's turn after the last's,
/// something urgent that came meanwhile going between them. A heavy file
/// transfer or a long backlog of pieces never keeps a thread's state, an
/// answer or a heartbeat waiting for more than one turn of either; and
/// urgent frames that never stop coming skip the rest for at most
/// [`URGENT_STREAK_MAX`] turns in a row, so a read is never starved.
async fn pump<S>(
    ends: &Ends<'_>,
    sink: &mut Sink<S>,
    heard: &Heard,
    reader: &mut ReaderHandle,
    lines: Lines,
) -> anyhow::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    pump_within(ends, sink, heard, reader, lines, WRITE_TIMEOUT).await
}

/// As [`pump`], each batch of writes (a turn of one lane's frames and its
/// flush, a heartbeat and its ping, a frame sent alone) timed by
/// `write_timeout` ([`WriteBudget`]): a line that takes nothing for that
/// long (the hub not saying it is busy) is given up with an error, its TCP
/// connection dropped with the session, and the node dials again. Frames
/// from the hub may go on arriving all the while (the line half-dead, only
/// its sending side wedged): what is heard, a probe ping among it, never
/// keeps a wedged writer waiting. A pong queued for the hub's ping is
/// flushed at once ([`Link::note_ping`]).
async fn pump_within<S>(
    ends: &Ends<'_>,
    sink: &mut Sink<S>,
    heard: &Heard,
    reader: &mut ReaderHandle,
    lines: Lines,
    write_timeout: Duration,
) -> anyhow::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    match pump_lanes(ends, sink, heard, reader, lines, write_timeout).await {
        Ok(()) => Ok(()),
        Err(err) => Err(with_reader_end(err, reader).await),
    }
}

/// [`pump_within`]'s turns, its error said as it came.
async fn pump_lanes<S>(
    ends: &Ends<'_>,
    sink: &mut Sink<S>,
    heard: &Heard,
    reader: &mut ReaderHandle,
    lines: Lines,
    write_timeout: Duration,
) -> anyhow::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let link = ends.link;
    // A ping of a session before this one is answered on no line now.
    link.take_pong_pending();
    let batch = || WriteBudget::new(&ends.progress, write_timeout);
    let mut heartbeat = tokio::time::interval(ends.beat);
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let connected_at = link.connected_at.load(Ordering::Acquire);
    let text = |frame: &NodeFrame| serde_json::to_string(frame);
    // Whatever ends this writer lets the tunnel go before it waits on the
    // line: a stop before its close is sent, the reader's end before it is
    // waited on, and an error as it returns (before [`with_reader_end`]).
    let Lines { rows: mut rows_rx, mut gateway, mut tunnel, mut stop } = lines;
    // The watchdog's word that the line is wedged ends this writer.
    let mut wedged = link.liveness.subscribe();

    // Where this connection is in the store's order of pieces. A new
    // connection starts from the beginning: everything still kept is sent.
    let mut cursor = 0i64;
    // Pieces read from the store and not yet sent, so a turn that stops
    // part way does not read them again; and whether the last read filled
    // its count, so more may be kept past them.
    let mut spool: VecDeque<(i64, i64, String)> = VecDeque::new();
    let mut fetched_full = false;
    // The store's count of writes of pieces as of the last read: unchanged,
    // and the last read did not fill its count, nothing new is kept and the
    // store is not read. And whether a read was put off, the store busy:
    // tried again soon, while everything else goes meanwhile.
    let mut last_spool_rev = 0u64;
    let mut entries_deferred = false;
    // Since when the reads have been put off, one after another; and the
    // one read that then waits its turn for the store, with its answer once
    // it has one.
    let mut deferred_since: Option<tokio::time::Instant> = None;
    let mut pending_spool: SpoolPending = None;
    let mut spool_done: Option<(u64, Result<anyhow::Result<SpoolRows>, tokio::task::JoinError>)> = None;
    // The count of kept pieces a heartbeat says when the store is busy.
    let mut last_kept = 0u64;
    // Turns in a row started over for urgent frames alone, skipping the
    // rest: at URGENT_STREAK_MAX the rest has its turn all the same.
    let mut urgent_streak = 0usize;
    // The lane of the rest whose turn comes next ([`NonUrgentLane`]).
    let mut next_lane = NonUrgentLane::Entries;
    'turns: loop {
        if stopped(&stop) {
            let_go_of_tunnel(&mut tunnel, &mut gateway);
            return close(sink).await;
        }
        if reader.is_finished() {
            let_go_of_tunnel(&mut tunnel, &mut gateway);
            return Err(reader.ended(sink).await);
        }
        // A line that is never idle still beats on time.
        if futures::FutureExt::now_or_never(heartbeat.tick()).is_some() {
            beat_once(ends, sink, heard, &mut last_kept, write_timeout).await?;
        }

        // What is urgent: states, contexts, held messages, how the folders of
        // past sessions stand, then the gateway tunnel's frames (a harness waits on each, and a request's body can
        // be large, so they go after the small frames a thread waits on),
        // then loose frames. Flushed at once, before anything larger is fed
        // behind them.
        let mut control = false;
        let budget = batch();
        // The kept pieces' turn below, one batch from its first.
        let mut entries_budget = None;
        for state in link.take_states(false) {
            budget.feed(sink, Message::Text(text(&NodeFrame::State(state))?)).await?;
            control = true;
        }
        for context in link.take_contexts(false) {
            budget.feed(sink, Message::Text(text(&NodeFrame::Context(context))?)).await?;
            control = true;
        }
        for held in link.take_helds(false) {
            budget.feed(sink, Message::Text(text(&NodeFrame::Held(held))?)).await?;
            control = true;
        }
        for source in link.take_source_states(false) {
            budget.feed(sink, Message::Text(text(&NodeFrame::SourceState(source))?)).await?;
            control = true;
        }
        // Standalone terminals' output, a bounded turn of it: typing echoes
        // at once, and a flood of output never holds the line for long.
        for frame in link.take_terminals(TERMINAL_TURN_BYTES) {
            budget.feed(sink, Message::Text(text(&frame)?)).await?;
            control = true;
        }
        // Each a bounded turn of frames and of bytes: a large request's
        // body or tool call never holds the line for megabytes.
        if let Some(rx) = gateway.as_mut() {
            for frame in take_gateway_text(rx, GATEWAY_TURN, GATEWAY_TURN_BYTES)? {
                budget.feed(sink, Message::Text(frame)).await?;
                control = true;
            }
        }
        let (loose_frames, loose_left) = link.take_loose_text(LOOSE_TURN, LOOSE_TURN_BYTES, ends.tools)?;
        for frame in loose_frames {
            budget.feed(sink, Message::Text(frame)).await?;
            control = true;
        }
        // The pong to a ping of the hub's goes with this flush, or alone
        // when nothing else went: never counted as sent, so an idle line
        // does not go round again for it.
        let pong = link.take_pong_pending();
        if control || pong {
            budget.flush(sink).await?;
        }
        if (loose_left || link.has_urgent(&gateway)) && urgent_streak < URGENT_STREAK_MAX {
            urgent_streak += 1;
            continue 'turns;
        }

        // Kept pieces of threads' lists, a turn's worth of bytes. The count
        // is read before the pieces: one kept after the read changes it.
        // Never waited for: a busy store puts the read off, and jobs',
        // routines' and bulk frames go meanwhile.
        // Put off past SPOOL_FALLBACK, one read waits its turn for the
        // store beside the line, and the rest goes on meanwhile.
        if spool.is_empty() {
            // The read that waited its turn, done while the line was busy.
            if spool_done.is_none()
                && let Some((rev, read)) = pending_spool.take_if(|(_, read)| read.is_finished())
            {
                spool_done = Some((rev, read.await));
            }
            if let Some((rev, read)) = spool_done.take() {
                let rows = read.map_err(|err| anyhow::anyhow!("the read of kept pieces stopped: {err}"))??;
                last_spool_rev = rev;
                entries_deferred = false;
                fetched_full = rows.len() == READ_AT_ONCE;
                // A full page that had to wait its turn: the store is still
                // busy, most likely, so the next page waits its turn at once
                // rather than after SPOOL_FALLBACK again. A look that finds
                // the store free clears it.
                deferred_since = if fetched_full {
                    Some(tokio::time::Instant::now().checked_sub(SPOOL_FALLBACK).unwrap_or_else(tokio::time::Instant::now))
                } else {
                    None
                };
                spool.extend(rows);
            } else if pending_spool.is_none() {
                let rev = ends.store.spool_rev();
                if fetched_full || entries_deferred || rev != last_spool_rev {
                    match ends.store.try_kept_after(cursor, READ_AT_ONCE)? {
                        Some(rows) => {
                            last_spool_rev = rev;
                            entries_deferred = false;
                            deferred_since = None;
                            fetched_full = rows.len() == READ_AT_ONCE;
                            spool.extend(rows);
                        }
                        None => {
                            entries_deferred = true;
                            let since = *deferred_since.get_or_insert_with(tokio::time::Instant::now);
                            if since.elapsed() >= SPOOL_FALLBACK {
                                let (read, after) = (ends.kept_after.clone(), cursor);
                                pending_spool = Some((rev, tokio::task::spawn_blocking(move || read(after, READ_AT_ONCE))));
                            }
                        }
                    }
                }
            }
        }
        // The rest takes its turns in a ring: kept pieces, then jobs' and
        // routines' frames, then bulk frames, then a branch's bundle, then
        // kept pieces again. A turn given up for something urgent said meanwhile starts the
        // next one at the lane not yet served, never back at kept pieces:
        // under many threads' states, said while each lane's frames go, every
        // lane still gets one turn in four, and a read the hub waits on
        // is never left behind five turns of the others ([`NonUrgentLane`]).
        // A pass owed after URGENT_STREAK_MAX urgent turns goes whole, each
        // lane's turn uncut; one that is not gives the line to anything
        // urgent between lanes, and in a lane's turn after the frame going.
        let forced = urgent_streak >= URGENT_STREAK_MAX;
        let yields = !forced;
        let (mut entries_sent, mut lanes_sent, mut bulk_sent, mut bundle_sent) = (false, false, false, false);
        let (mut jobs_left, mut routines_left, mut bulk_left, mut bundles_left) = (false, false, false, false);
        for slot in 0..NonUrgentLane::COUNT {
            if slot > 0 {
                if stopped(&stop) {
                    let_go_of_tunnel(&mut tunnel, &mut gateway);
                    return close(sink).await;
                }
                if reader.is_finished() {
                    let_go_of_tunnel(&mut tunnel, &mut gateway);
                    return Err(reader.ended(sink).await);
                }
                if futures::FutureExt::now_or_never(heartbeat.tick()).is_some() {
                    beat_once(ends, sink, heard, &mut last_kept, write_timeout).await?;
                }
                // Something urgent came while the last lane went: it goes
                // first, and the next lane's turn waits, first next time.
                if yields && link.has_urgent(&gateway) {
                    urgent_streak += 1;
                    continue 'turns;
                }
            }
            match next_lane {
                NonUrgentLane::Entries => {
                    next_lane = next_lane.next();
                    let mut made_at = Vec::new();
                    let mut entry_bytes = 0usize;
                    // Something urgent (a thread's state above all) said
                    // while this turn's pieces go has the line after the
                    // piece going, the rest of the turn left for later: but
                    // never in a pass owed after URGENT_STREAK_MAX urgent
                    // turns, so pieces always go on.
                    let mut entries_yielded = false;
                    while entry_bytes < ENTRY_TURN_BYTES {
                        let Some((n, at, frame)) = spool.pop_front() else { break };
                        cursor = n;
                        made_at.push(at);
                        entry_bytes += frame.len();
                        entries_budget.get_or_insert_with(batch).feed(sink, Message::Text(frame)).await?;
                        if yields && entry_bytes < ENTRY_TURN_BYTES && !spool.is_empty() && link.has_urgent(&gateway) {
                            entries_yielded = true;
                            break;
                        }
                    }
                    if !made_at.is_empty() {
                        entries_sent = true;
                        entries_budget.take().unwrap_or_else(batch).flush(sink).await?;
                        let now = now_ms();
                        let mut delays = link.delays.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        // Only pieces made while this connection was up: the
                        // rest waited for the connection, not for the node.
                        delays.extend(made_at.into_iter().filter(|at| *at >= connected_at).map(|at| (now - at).max(0) as u32));
                        if delays.len() > 100_000 {
                            delays.clear();
                        }
                    }
                    // What is urgent goes at once, as at the top: the next
                    // lane's turn waits, as do the rest of these pieces.
                    if entries_yielded {
                        urgent_streak += 1;
                        continue 'turns;
                    }
                }
                NonUrgentLane::JobsAndRoutines => {
                    next_lane = next_lane.next();
                    // Jobs' frames, a turn's worth: what else waits goes
                    // between. Routines' frames, a turn's worth, the same way.
                    let budget = batch();
                    // In flight until this turn's frames are on the line
                    // (or the write fails, or the task is stopped).
                    let (job_frames, left, _in_flight) = link.take_jobs();
                    jobs_left = left;
                    for frame in job_frames {
                        budget.feed(sink, Message::Text(text(&frame)?)).await?;
                        lanes_sent = true;
                    }
                    let (routine_frames, left) = link.take_routines();
                    routines_left = left;
                    for frame in routine_frames {
                        budget.feed(sink, Message::Text(text(&frame)?)).await?;
                        lanes_sent = true;
                    }
                    if lanes_sent {
                        budget.flush(sink).await?;
                    }
                }
                NonUrgentLane::Bulk => {
                    next_lane = next_lane.next();
                    // A pass owed after URGENT_STREAK_MAX urgent turns goes
                    // whole; any other gives the line to something urgent
                    // said while its frames go, after the one going: the
                    // rest go back where they were, first next time. One
                    // frame always goes.
                    let (bulk_frames, left) = link.take_bulk_kept(BULK_TURN_BYTES);
                    bulk_left = left;
                    bulk_sent = !bulk_frames.is_empty();
                    let budget = batch();
                    let mut bulk_frames = bulk_frames.into_iter();
                    let mut bulk_yielded = false;
                    while let Some(taken) = bulk_frames.next() {
                        budget.feed(sink, Message::Text(text(&taken.frame)?)).await?;
                        if yields && !bulk_frames.as_slice().is_empty() && link.has_urgent(&gateway) {
                            link.put_back_bulk(bulk_frames.collect());
                            bulk_left = true;
                            bulk_yielded = true;
                            break;
                        }
                    }
                    if bulk_sent {
                        budget.flush(sink).await?;
                    }
                    if bulk_yielded {
                        urgent_streak += 1;
                        continue 'turns;
                    }
                }
                NonUrgentLane::Bundles => {
                    next_lane = next_lane.next();
                    // One frame, up to a megabyte: what else waits goes
                    // before the next.
                    let (bundle, left) = link.take_bundle_at(std::time::Instant::now());
                    bundles_left = left;
                    if let Some(frame) = bundle {
                        let budget = batch();
                        budget.feed(sink, Message::Text(text(&frame)?)).await?;
                        budget.flush(sink).await?;
                        bundle_sent = true;
                    }
                }
            }
        }
        // A whole pass of the ring went: the next urgent streak starts anew.
        urgent_streak = 0;
        // A read put off is tried again after a short wait below, never at
        // once over and over.
        let entries_left = !spool.is_empty() || (fetched_full && !entries_deferred);

        let sent = control || entries_sent || lanes_sent || bulk_sent || bundle_sent;
        if sent || entries_left || bulk_left || bundles_left || link.has_urgent(&gateway) {
            continue;
        }
        // Rows of past sessions, read beside the line, come one frame at a
        // time through this wait, beside heartbeats: a slow line never
        // keeps a heartbeat waiting behind them.
        tokio::select! {
            _ = link.wake.notified() => {}
            // The hub is gone: said at the top of the next turn.
            _ = reader.finished() => {}
            // Output held back by its rate is looked at again soon.
            _ = tokio::time::sleep(JOB_AGAIN), if jobs_left || routines_left => {}
            // A read of kept pieces put off, the store busy, is tried again.
            // One waiting its turn for the store needs no retry: its answer
            // wakes the writer.
            _ = tokio::time::sleep(SPOOL_RETRY), if entries_deferred && pending_spool.is_none() => {}
            read = spool_answer(&mut pending_spool), if pending_spool.is_some() => {
                if let Some((rev, _)) = pending_spool.take() {
                    spool_done = Some((rev, read));
                }
            }
            Some(frame) = rows_rx.recv() => {
                send_within(sink, Message::Text(text(&frame)?), &ends.progress, write_timeout).await?;
            }
            Some(frame) = next_gateway(&mut gateway) => {
                send_within(sink, Message::Text(text(&frame)?), &ends.progress, write_timeout).await?;
            }
            _ = stop_asked(&mut stop) => {
                let_go_of_tunnel(&mut tunnel, &mut gateway);
                return close(sink).await;
            }
            // Told the line is wedged: it ends here, and is dialled again.
            Ok(()) = wedged.changed() => anyhow::bail!("the line was torn down, to be dialled again"),
            // Last of all: a live picture, only when nothing above is ready
            // to go (a heartbeat due is as likely to go first), one at a
            // time, and everything else waiting goes before the next.
            Some(frame) = async { link.take_pip() }, if link.has_pip() => {
                send_within(sink, Message::Text(text(&frame)?), &ends.progress, write_timeout).await?;
            }
            _ = heartbeat.tick() => beat_once(ends, sink, heard, &mut last_kept, write_timeout).await?,
        }
    }
}

/// The calls of the hub's tools still waited for, sent again first on a
/// new line ([`crate::tools::Tools::waiting`]). Each is taken out of the
/// loose frames, where one made while the line was down still waits, so it
/// is never sent twice, and marked as on the line; one given up on since
/// the list was read is left out.
fn calls_again(link: &Link, tools: &crate::tools::Tools) -> Vec<pill_proto::wire::ToolCallFrame> {
    tools
        .waiting()
        .into_iter()
        .filter(|call| {
            link.evict_tool_call(&call.call);
            tools.mark_transmitted(&call.call)
        })
        .collect()
}

/// Whether a loose frame taken off the queue goes on the line. A call of
/// the hub's tools goes only while something still waits for it, and is
/// marked as on the line as it goes, in one step ([`Tools::mark_transmitted`]):
/// a call given up on before it left (its time up, its turn stopped) is
/// dropped unsent, so the hub never does a call whose cancel it would read
/// after it. Every other frame goes.
fn loose_goes(tools: &crate::tools::Tools, frame: &NodeFrame) -> bool {
    match frame {
        NodeFrame::ToolCall(f) => {
            let live = tools.mark_transmitted(&f.call);
            if !live {
                tracing::info!(thread = %f.thread, tool = %f.tool, call = %f.call, "a call nobody waits for any longer: dropped before it left the node");
            }
            live
        }
        _ => true,
    }
}

/// One heartbeat, and a ping the hub answers; the line is given up when
/// nothing was heard from the hub for three of them (no frame whole, and no
/// byte of one arriving slowly), or when the two find no room on it, the
/// line not moving for `write_timeout` ([`WriteBudget`]).
///
/// How many pieces are kept is read only when the store is free: a busy
/// one gives the count last read (`last_kept`), so a heartbeat never waits.
async fn beat_once<S>(ends: &Ends<'_>, sink: &mut Sink<S>, heard: &Heard, last_kept: &mut u64, write_timeout: Duration) -> anyhow::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (link, beat) = (ends.link, ends.beat);
    let silence_limit = beat.saturating_mul(3) + Duration::from_secs(2);
    let at = heard.get();
    let wall_silent = Duration::from_millis(u64::try_from(now_ms() - at.wall_ms).unwrap_or(0));
    let mono_silent = at.mono.elapsed();
    if wall_silent > silence_limit || mono_silent > silence_limit {
        // No frame whole for that long: a large one may still be arriving,
        // byte by byte over a slow line, and the hub is alive. Not when the
        // machine slept meanwhile (the wall clock ran on, the monotonic one
        // did not: the line is most likely gone), nor for bytes counted
        // when the hub was last heard, nor past the longest one frame may
        // take ([`MAX_WRITE_MULTIPLIER`]).
        let slept = wall_silent > mono_silent.saturating_add(Duration::from_secs(5));
        let read_cap = write_timeout.saturating_mul(MAX_WRITE_MULTIPLIER);
        let (read_bytes, last_read_at) = ends.progress.read_state();
        let arriving = !slept && read_bytes > at.read_bytes && last_read_at.elapsed() <= silence_limit && mono_silent <= read_cap;
        if !arriving {
            anyhow::bail!("nothing heard from the hub for three heartbeats");
        }
    }
    let (running, warm) = link.counts();
    let (median, max) = link.take_delays();
    if let Some(kept) = ends.store.try_kept()? {
        *last_kept = kept;
    }
    let frame = NodeFrame::Heartbeat(Heartbeat {
        at: now_ms(),
        running,
        warm,
        unacknowledged: *last_kept,
        delay_ms_median: median,
        delay_ms_max: max,
        every_ms: u64::try_from(beat.as_millis()).ok(),
        // How each system job's run stands: the hub tells a
        // harness hung on this live node from one still working.
        jobs: ends.asks.progress(std::time::Instant::now()),
    });
    let budget = WriteBudget::new(&ends.progress, write_timeout);
    budget.feed(sink, Message::Text(serde_json::to_string(&frame)?)).await?;
    // The hub's answer to a ping is how the node knows the line is alive.
    budget.feed(sink, Message::Ping(Vec::new())).await?;
    budget.flush(sink).await?;
    Ok(())
}

/// End a session the node was asked to end: the hub is told with a close,
/// and is not waited for.
async fn close<S>(sink: &mut Sink<S>) -> anyhow::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let frame = tokio_tungstenite::tungstenite::protocol::CloseFrame {
        code: tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode::Away,
        reason: "a newer hub connection replaces this one".into(),
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), sink.send(Message::Close(Some(frame)))).await;
    tracing::info!("hub: this session ended for a newer one");
    Ok(())
}

/// The hub's MCP servers at its welcome (`hub_mcp`: whether it carries
/// them): reached through it from now on, or not. Servers whose
/// `initialize` went unanswered on the line that dropped (its `NO_ANSWER`,
/// read as a hang) were never at fault: taken either way, and with the hub
/// back and carrying them, their cooldowns are cleared (`clear_cooldowns`,
/// the engine's; #36562 R1-N2).
fn welcome_mcp(mcp: &crate::mcp_proxy::McpProxy, hub_mcp: bool, clear_cooldowns: impl FnOnce(&[String])) {
    mcp.set_hub_speaks(hub_mcp);
    let timed_out = mcp.take_timed_out_remote();
    if hub_mcp && !timed_out.is_empty() {
        clear_cooldowns(&timed_out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On Windows a hub's local socket is a named pipe the file at its path
    /// names: the node dials it and speaks its WebSocket over it, both ways,
    /// as over a Unix socket. A hub not there yet is an error that names the
    /// path, so the node tries again.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_hubs_local_socket_is_dialled_through_the_pipe_its_file_names() {
        use pill_platform::transport::{Endpoint, windows::bind};
        let dir = std::env::temp_dir().join(format!("pill-node-local-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("node.sock");
        let hub = format!("unix:{}", socket.display());
        let path = local_socket(&hub).expect("a local address, drive letter and all");
        assert_eq!(path, socket);
        let early = dial_local(path).await.unwrap_err().to_string();
        assert!(early.contains("node.sock"), "{early}");

        let name = format!(r"\\.\pipe\pill-hub-test-link-{}", std::process::id());
        let listener = bind(&Endpoint::from(name.clone())).unwrap();
        std::fs::write(&socket, &name).unwrap();
        let served = std::thread::spawn(move || {
            let mut line = tokio_tungstenite::tungstenite::accept(listener.accept().unwrap()).unwrap();
            let asked = line.read().unwrap();
            // Longer than a pipe's buffer: read as it is written.
            line.send(Message::Binary(vec![7u8; 300_000])).unwrap();
            // Until the node's end goes.
            while line.read().is_ok() {}
            asked
        });
        let (stream, progress) = Tracked::new(dial_local(path).await.unwrap());
        let (mut line, _) = tokio_tungstenite::client_async("ws://localhost/", stream).await.unwrap();
        futures::SinkExt::send(&mut line, Message::Text("hello".into())).await.unwrap();
        let answer = futures::StreamExt::next(&mut line).await.unwrap().unwrap();
        assert_eq!(answer.into_data(), vec![7u8; 300_000]);
        drop((line, progress));
        // Waited for off this runtime's thread: a dropped pipe closes only
        // once its runtime has run again.
        let asked = tokio::task::spawn_blocking(move || served.join().unwrap()).await.unwrap();
        assert_eq!(asked, Message::Text("hello".into()));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A node says where its threads' folders really are, links followed,
    /// before its first thread too; one the hub would never take, or that is
    /// not there, it does not say.
    #[test]
    #[cfg(unix)]
    fn a_node_says_where_its_threads_folders_really_are() {
        let dir = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("pill-link-threads-dir-{}", uuid::Uuid::new_v4()));
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::os::unix::fs::symlink(&data, dir.join("alias")).unwrap();
        let real = data.join("threads").to_string_lossy().into_owned();
        assert_eq!(threads_dir(&data), Some(real.clone()), "before its first thread");
        std::fs::create_dir_all(data.join("threads")).unwrap();
        assert_eq!(threads_dir(&data), Some(real.clone()));
        assert_eq!(threads_dir(&dir.join("alias")), Some(real));
        assert_eq!(threads_dir(&dir.join("gone")), None);
        assert_eq!(threads_dir(std::path::Path::new("/")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The home a node says is the one it reads `~/` from; none that the hub
    /// would not take.
    #[test]
    fn a_node_says_the_home_it_reads_from() {
        let set = |home: &str| crate::harness_tools::TEST_REAL_HOME.with(|at| *at.borrow_mut() = Some(home.into()));
        set("/Users/ana/");
        let said = home().expect("it is one");
        assert_eq!(said, "/Users/ana");
        let folder = crate::sessions::expand("~/.codex/sessions");
        assert!(pill_proto::same_folder("~/.codex/sessions", folder.to_str().unwrap(), &said));
        for none in ["/", "ana"] {
            set(none);
            assert_eq!(home(), None, "{none:?}");
        }
        crate::harness_tools::TEST_REAL_HOME.with(|at| *at.borrow_mut() = None);
    }

    /// #36562 R1-N2 (#36848): a welcome from a hub that carries MCP
    /// servers says so, takes the servers whose `initialize` went
    /// unanswered on the last line, and clears their cooldowns; one from a
    /// hub that does not says so and takes them too, clearing none.
    #[test]
    fn a_welcome_clears_the_cooldowns_of_servers_unanswered_only_through_a_hub_carrying_mcp() {
        let cleared = std::cell::RefCell::new(Vec::<Vec<String>>::new());
        let mcp = crate::mcp_proxy::McpProxy::default();
        mcp.note_timed_out_remote("perplexity");
        mcp.note_timed_out_remote("better-stack");
        welcome_mcp(&mcp, true, |names| cleared.borrow_mut().push(names.to_vec()));
        assert!(mcp.hub_connected());
        assert_eq!(*cleared.borrow(), [vec!["better-stack".to_owned(), "perplexity".to_owned()]]);
        assert!(mcp.take_timed_out_remote().is_empty(), "taken");
        // Nothing kept: nothing to clear.
        welcome_mcp(&mcp, true, |names| cleared.borrow_mut().push(names.to_vec()));
        assert_eq!(cleared.borrow().len(), 1, "no clear with nothing kept");

        let mcp = crate::mcp_proxy::McpProxy::default();
        mcp.set_hub_speaks(true);
        mcp.note_timed_out_remote("perplexity");
        welcome_mcp(&mcp, false, |names| cleared.borrow_mut().push(names.to_vec()));
        assert!(!mcp.hub_connected());
        assert_eq!(cleared.borrow().len(), 1, "a hub carrying no MCP clears none");
        assert!(mcp.take_timed_out_remote().is_empty(), "taken all the same");
    }

    /// Each wait before dialling again strays by at most a fifth of it
    /// either way, never to nothing and never past a fifth over the longest
    /// wait, and nodes waiting together do not all wait alike.
    #[test]
    fn the_wait_before_dialling_again_strays_within_its_bounds() {
        let ms = |d: Duration| d.as_secs_f64() * 1_000.0;
        let mut wait = FIRST_WAIT;
        let mut waits = Vec::new();
        for _ in 0..12 {
            for roll in [0.0, 0.5, 1.0, -3.0, 7.0, f64::NAN] {
                let got = ms(jittered(wait, roll));
                assert!(got >= ms(wait) * 0.8 - 1e-6 && got <= ms(wait) * 1.2 + 1e-6, "{got} ms for {wait:?} at {roll}");
            }
            for _ in 0..200 {
                let got = jittered(wait, roll());
                assert!(got > Duration::ZERO && got <= LONGEST_WAIT.mul_f64(1.0 + JITTER));
                assert!(ms(got) >= ms(wait) * (1.0 - JITTER) - 1e-6 && ms(got) <= ms(wait) * (1.0 + JITTER) + 1e-6);
            }
            waits.push(wait);
            wait = (wait * 2).min(LONGEST_WAIT);
        }
        assert_eq!(waits.last(), Some(&LONGEST_WAIT));
        let rolls: Vec<f64> = (0..64).map(|_| roll()).collect();
        assert!(rolls.iter().all(|r| (0.0..1.0).contains(r)), "{rolls:?}");
        let spread = rolls.iter().cloned().fold(f64::MIN, f64::max) - rolls.iter().cloned().fold(f64::MAX, f64::min);
        assert!(spread > 0.25, "rolls spread out: {rolls:?}");
    }

    /// A machine that holds a call from elsewhere, the hosts it names too.
    fn whole(net: crate::integration_egress::Net) -> Option<crate::integration_egress::Holds> {
        Some(crate::integration_egress::Holds { net, hosts: true, browser: false })
    }

    /// Windows without its administrator setup: an offline call alone.
    const OFFLINE_ALONE: Option<crate::integration_egress::Holds> = Some(crate::integration_egress::Holds { net: crate::integration_egress::Net::AppContainer, hosts: false, browser: false });

    /// `files_reveal` is said only by a machine with a desktop, never by a
    /// cloud sandbox; every other feature always.
    #[test]
    fn files_reveal_is_said_only_where_a_path_can_be_shown() {
        let reveal = pill_proto::wire::FILES_REVEAL_FEATURE.to_owned();
        let wire: Vec<String> = WIRE_FEATURES.iter().map(|f| (*f).to_owned()).collect();
        // Review 1 (r3) M2: a sign-in at a terminal, said wherever one can be
        // opened, never by every machine; said after the vault's features.
        let terminal = pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_TERMINAL_FEATURE.to_owned();
        // With it, the one key such a sign-in may wait for.
        let enter = pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_TERMINAL_ENTER_FEATURE.to_owned();
        assert!(!wire.contains(&terminal) && !wire.contains(&enter));
        let with_terminal = |mut features: Vec<String>| {
            if cfg!(unix) {
                features.push(terminal.clone());
                features.push(enter.clone());
            }
            features
        };
        let always = with_terminal(wire.clone());
        // A desktop also says `vault_card_fill` (VC-4).
        assert_eq!(hello_features(true, false, None, false), always);
        assert_eq!(hello_features(true, true, None, false), always);
        // Any machine that is no sandbox says `vault_sync` (VS-1); a desktop
        // `vault_login_fill` too.
        // And `vault_sync_jit` beside it (VS-1R3), then `machine_telemetry`.
        let sync = pill_proto::vault::VAULT_SYNC_FEATURE.to_owned();
        let jit = pill_proto::vault::VAULT_SYNC_JIT_FEATURE.to_owned();
        let telemetry = pill_proto::wire::MACHINE_TELEMETRY_FEATURE.to_owned();
        let headless = with_terminal([wire, vec![sync.clone(), jit.clone(), telemetry.clone()]].concat());
        assert_eq!(hello_features(false, false, None, false), headless);
        let desktop = hello_features(false, true, None, false);
        assert_eq!(desktop.len(), always.len() + 9);
        assert!(desktop.contains(&jit) && desktop.contains(&telemetry));
        assert!(desktop.contains(&sync) && desktop.iter().any(|f| f == pill_proto::vault::VAULT_LOGIN_FILL_FEATURE));
        assert!(desktop.contains(&reveal) && desktop.iter().any(|f| f == pill_proto::vault::VAULT_CARD_FILL_FEATURE) && always.iter().all(|f| desktop.contains(f)));
    }

    /// `vault_card_fill` (VC-4), and `vault_fill_frame_host` beside it, is
    /// said only by a machine with a desktop a person browses on: never by
    /// a cloud sandbox or a headless server, and by no machine as a matter
    /// of course ([`WIRE_FEATURES`]). The hub sends a card's value only to a
    /// node that says it.
    #[test]
    fn vault_card_fill_is_said_only_by_a_desktop_that_is_no_sandbox() {
        let (vault, frame_host) = (pill_proto::vault::VAULT_CARD_FILL_FEATURE, pill_proto::vault::VAULT_FILL_FRAME_HOST_FEATURE);
        assert_eq!((vault, frame_host), ("vault_card_fill", "vault_fill_frame_host"));
        for feature in [vault, frame_host] {
            assert!(!WIRE_FEATURES.contains(&feature), "{feature}: never said by every machine");
            for confines in [None, whole(crate::integration_egress::Net::Seatbelt)] {
                assert!(hello_features(false, true, confines, false).iter().any(|f| f == feature), "a desktop: {feature} {confines:?}");
                assert!(!hello_features(false, false, confines, false).iter().any(|f| f == feature), "a headless server: {feature} {confines:?}");
                assert!(!hello_features(true, true, confines, false).iter().any(|f| f == feature), "a sandbox: {feature} {confines:?}");
            }
        }
    }

    /// `oauth_capture` is said only where a person's browser comes back to:
    /// a sign-in's `state` is sent to no headless server or cloud sandbox.
    #[test]
    fn oauth_capture_is_said_only_by_a_desktop_that_is_no_sandbox() {
        let capture = pill_proto::wire::OAUTH_CAPTURE_FEATURE;
        assert!(!WIRE_FEATURES.contains(&capture), "never said by every machine");
        let says = |sandbox, reveal| hello_features(sandbox, reveal, None, false).iter().any(|f| f == capture);
        assert!(says(false, true) && !says(false, false) && !says(true, true) && !says(true, false));
    }

    /// VS-1: `vault_login_fill` is said only by a desktop that is no
    /// sandbox; `vault_sync` by any machine that is no sandbox, headless
    /// too; neither by every machine as a matter of course.
    #[test]
    fn vault_login_fill_and_sync_are_said_only_by_the_owners_machines() {
        let (login, sync) = (pill_proto::vault::VAULT_LOGIN_FILL_FEATURE, pill_proto::vault::VAULT_SYNC_FEATURE);
        assert!(!WIRE_FEATURES.contains(&login) && !WIRE_FEATURES.contains(&sync));
        let says = |sandbox, reveal, feature: &str| hello_features(sandbox, reveal, None, false).iter().any(|f| f == feature);
        assert!(says(false, true, login) && !says(false, false, login) && !says(true, true, login));
        let anywhere = pill_proto::vault::VAULT_LOGIN_ANYWHERE_FEATURE;
        assert!(!WIRE_FEATURES.contains(&anywhere) && says(false, true, anywhere) && !says(false, false, anywhere) && !says(true, true, anywhere));
        assert!(says(false, true, sync) && says(false, false, sync) && !says(true, true, sync) && !says(true, false, sync));
        // A live fetch (VS-1R3) wherever a sync runs, never in a sandbox.
        let jit = pill_proto::vault::VAULT_SYNC_JIT_FEATURE;
        assert!(!WIRE_FEATURES.contains(&jit));
        assert!(says(false, true, jit) && says(false, false, jit) && !says(true, true, jit) && !says(true, false, jit));
    }

    /// `machine_telemetry` is said by any machine that is no sandbox,
    /// headless too, and by no cloud sandbox: what runs in one is no machine
    /// of the owner's to look at.
    #[test]
    fn machine_telemetry_is_said_on_a_hosts_link_and_never_on_a_sandboxs() {
        let telemetry = pill_proto::wire::MACHINE_TELEMETRY_FEATURE;
        assert!(!WIRE_FEATURES.contains(&telemetry), "never said by every node");
        for reveal in [false, true] {
            for confines in [None, whole(crate::integration_egress::Net::Seatbelt)] {
                let says = |sandbox| hello_features(sandbox, reveal, confines, true).iter().filter(|f| *f == telemetry).count();
                assert_eq!((says(false), says(true)), (1, 0), "{reveal} {confines:?}");
            }
        }
    }

    /// Every feature a hello can say is one the hub takes
    /// ([`pill_proto::wire::known_features`]): one it does not know is
    /// dropped at the handshake, and the hub then calls a current machine
    /// outdated (the Uber sign-in P1: `integration_owner_step_terminal`
    /// said, never in `HOST_FEATURES`).
    #[test]
    fn every_hello_feature_is_known_to_the_hub() {
        use crate::integration_egress::Net;
        let known = pill_proto::wire::known_features();
        for sandbox in [false, true] {
            for reveal in [false, true] {
                for confines in [None, whole(Net::UserNetns), whole(Net::LandlockTcp), whole(Net::Seatbelt), whole(Net::AppContainer), OFFLINE_ALONE] {
                    for feature in hello_features(sandbox, reveal, confines, true) {
                        assert!(known.contains(&feature.as_str()), "{feature} is said ({sandbox} {reveal} {confines:?}) but the hub drops it: add it to WIRE_FEATURES or HOST_FEATURES");
                    }
                }
            }
        }
    }

    /// `integration_sandbox` is said only by a machine that can hold a call
    /// from elsewhere in the OS's own sandbox (A3b-2 Review 1 P2-8).
    #[test]
    fn integration_sandbox_is_said_only_where_a_call_can_be_confined() {
        let sandboxing = pill_proto::integrations_exec::INTEGRATION_SANDBOX_FEATURE.to_owned();
        assert!(!WIRE_FEATURES.contains(&sandboxing.as_str()), "never said by every machine");
        use crate::integration_egress::Net;
        let seatbelt = whole(Net::Seatbelt);
        assert!(!hello_features(false, true, None, false).contains(&sandboxing));
        assert!(hello_features(false, true, seatbelt, false).contains(&sandboxing));
        assert!(hello_features(true, false, whole(Net::UserNetns), false).contains(&sandboxing));
        // No setup is made for this folder: on Windows, an offline call alone.
        let here = crate::integrations::confinement(std::path::Path::new("/no-such-node-data"));
        assert_eq!(hello_features(false, false, here, false).contains(&sandboxing), crate::integrations::can_confine() && !cfg!(windows), "said as this machine can");
        assert_eq!(here.is_some(), crate::integrations::can_confine());
        // `#17089`: egress confinement is said with the sandbox, never alone
        // and never by every machine; `#18273`: so are helper programs and
        // the one tier it holds the network in.
        let egress = pill_proto::integrations_exec::INTEGRATION_EGRESS_CONFINEMENT_FEATURE.to_owned();
        let helpers = pill_proto::integrations_exec::INTEGRATION_EXEC_HELPERS_FEATURE.to_owned();
        let cidrs = pill_proto::integrations_exec::INTEGRATION_EGRESS_CIDRS_FEATURE.to_owned();
        assert!(!WIRE_FEATURES.contains(&egress.as_str()) && !WIRE_FEATURES.contains(&helpers.as_str()));
        let tiers: Vec<String> = pill_proto::integrations_exec::INTEGRATION_EGRESS_TIER_FEATURES.iter().map(|(feature, _)| (*feature).to_owned()).collect();
        for (sandbox, reveal, confines) in [(false, false, None), (false, true, seatbelt), (true, false, whole(Net::LandlockTcp)), (true, true, None), (false, false, whole(Net::UserNetns)), (false, true, whole(Net::AppContainer))] {
            let said = hello_features(sandbox, reveal, confines, false);
            let on = confines.is_some();
            assert_eq!((said.contains(&sandboxing), said.contains(&egress), said.contains(&cidrs), said.contains(&helpers)), (on, on, on, on), "{sandbox} {reveal} {confines:?}");
            let tier: Vec<&String> = tiers.iter().filter(|tier| said.contains(tier)).collect();
            assert_eq!(tier, confines.map(|holds| holds.net.feature().to_owned()).iter().collect::<Vec<_>>(), "the one tier it holds, or none: {confines:?}");
        }
        assert!(hello_features(false, false, whole(Net::UserNetns), false).contains(&pill_proto::integrations_exec::INTEGRATION_EGRESS_USER_NETNS_FEATURE.to_owned()));
        assert!(hello_features(false, false, whole(Net::LandlockTcp), false).contains(&pill_proto::integrations_exec::INTEGRATION_EGRESS_LANDLOCK_TCP_FEATURE.to_owned()));
        assert!(hello_features(false, false, seatbelt, false).contains(&pill_proto::integrations_exec::INTEGRATION_EGRESS_SEATBELT_FEATURE.to_owned()));
        // A3b-2 Review 2 P2-1: what a profile adds to a run is said by
        // every machine, one that cannot confine included.
        let profiles = pill_proto::integrations_exec::INTEGRATION_PROFILES_V2_FEATURE.to_owned();
        for (sandbox, reveal, confines) in [(false, false, None), (false, true, seatbelt), (true, false, None)] {
            assert!(hello_features(sandbox, reveal, confines, false).contains(&profiles), "{sandbox} {reveal} {confines:?}");
        }
    }

    /// `integration_secret_env_helper` is said exactly where `pill-printenv` is
    /// beside the node, whatever the machine confines or is: the hub names it
    /// to no other.
    #[test]
    fn the_secret_env_helper_is_said_exactly_where_it_is_beside_the_node() {
        use crate::integration_egress::Net;
        let secret = pill_proto::integrations_exec::INTEGRATION_SECRET_ENV_HELPER_FEATURE;
        assert!(!WIRE_FEATURES.contains(&secret), "never said by every machine");
        assert!(pill_proto::wire::known_features().contains(&secret), "one the hub takes");
        for sandbox in [false, true] {
            for reveal in [false, true] {
                for confines in [None, whole(Net::UserNetns), whole(Net::LandlockTcp), whole(Net::Seatbelt), whole(Net::AppContainer), OFFLINE_ALONE] {
                    let (with, without) = (hello_features(sandbox, reveal, confines, true), hello_features(sandbox, reveal, confines, false));
                    assert!(!without.iter().any(|f| f == secret), "{sandbox} {reveal} {confines:?}");
                    assert_eq!(with.into_iter().filter(|f| f != secret).collect::<Vec<_>>(), without, "and nothing else with it: {sandbox} {reveal} {confines:?}");
                    assert_eq!(hello_features(sandbox, reveal, confines, true).iter().filter(|f| *f == secret).count(), 1);
                }
            }
        }
    }

    /// `#54761` n2: Windows says the sandbox and egress confinement only once
    /// its administrator setup is whole, with the word that it is; before, its
    /// tier, that it holds a server, and helper programs alone. The hub reads each as it is meant, and
    /// no other system says Windows' words.
    #[test]
    fn windows_says_egress_confinement_only_with_its_setup_whole() {
        use crate::integration_egress::Net;
        use pill_proto::integrations_exec::{
            CallsHeld, INTEGRATION_EGRESS_APPCONTAINER_FEATURE as CONTAINER, INTEGRATION_EGRESS_APPCONTAINER_MCP_FEATURE as SERVERS, INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE as PROXIED, INTEGRATION_EGRESS_CIDRS_FEATURE as CIDRS,
            INTEGRATION_EGRESS_CONFINEMENT_FEATURE as EGRESS, INTEGRATION_EGRESS_PORTS_FEATURE as PORTS, INTEGRATION_EXEC_HELPERS_FEATURE as HELPERS, INTEGRATION_SANDBOX_FEATURE as SANDBOX,
            INTEGRATION_UNIX_SOCKETS_FEATURE as SOCKETS,
        };
        let said = |confines| {
            let without = hello_features(false, true, None, false);
            hello_features(false, true, confines, false).into_iter().filter(|feature| !without.contains(feature)).collect::<Vec<_>>()
        };
        let read = |confines| {
            let said = said(confines);
            CallsHeld::said(|feature| said.iter().any(|f| f == feature))
        };
        assert_eq!(said(OFFLINE_ALONE), [HELPERS, CONTAINER, SERVERS]);
        assert_eq!(read(OFFLINE_ALONE), CallsHeld { sandbox: false, egress: false, container: true, servers: true });
        assert_eq!(said(whole(Net::AppContainer)), [SANDBOX, EGRESS, CIDRS, PORTS, HELPERS, CONTAINER, SERVERS, PROXIED]);
        assert_eq!(read(whole(Net::AppContainer)), CallsHeld { sandbox: true, egress: true, container: true, servers: true });
        for net in [Net::Seatbelt, Net::UserNetns, Net::LandlockTcp] {
            let mut each = vec![SANDBOX, EGRESS, CIDRS, PORTS, HELPERS, net.feature()];
            // But for the local sockets a Mac's sandbox alone can name.
            each.extend((net == Net::Seatbelt).then_some(SOCKETS));
            assert_eq!(said(whole(net)), each, "the same of each");
            assert_eq!(read(whole(net)), CallsHeld { sandbox: true, egress: true, container: false, servers: false });
        }
    }

    /// `integration_remote_browser` is said only where a browser can be held:
    /// macOS, and Linux in namespaces of its own. Never by Windows, by Linux
    /// held by ports alone, by a machine that holds no call or by every one.
    #[test]
    fn a_held_browser_is_said_only_where_it_can_be_held() {
        use crate::integration_egress::{Holds, Net};
        let browser = pill_proto::integrations_exec::INTEGRATION_REMOTE_BROWSER_FEATURE;
        assert!(!WIRE_FEATURES.contains(&browser) && pill_proto::wire::known_features().contains(&browser));
        let says = |confines| hello_features(false, true, confines, false).iter().any(|feature| feature == browser);
        for net in [Net::Seatbelt, Net::UserNetns, Net::LandlockTcp, Net::AppContainer] {
            for hosts in [false, true] {
                assert!(!says(Some(Holds { net, hosts, browser: false })), "{net:?}");
                assert_eq!(says(Some(Holds { net, hosts, browser: true })), hosts && matches!(net, Net::Seatbelt | Net::UserNetns), "{net:?} {hosts}");
            }
        }
        assert!(!says(None));
    }

    fn thread(n: u8) -> ThreadId {
        ThreadId::parse(&format!("thr_01JD00000000000000000000{n:02}")).unwrap()
    }

    /// A thread's task that stops leaves no live state behind: a turn or
    /// work it said it held is said again as idle, its sequence kept, and
    /// that is what a new connection hears. A state already idle is left.
    #[test]
    fn a_stopped_task_leaves_no_live_state_to_be_said_again() {
        let link = Link::new();
        let (working, idle) = (thread(1), thread(2));
        link.state(StateFrame { thread: working.clone(), state: LiveState::Running, at: 1, last_seq: 7, holds_work: true, holds_background: false });
        link.state(StateFrame { thread: idle.clone(), state: LiveState::Warm, at: 1, last_seq: 3, holds_work: false, holds_background: false });
        link.take_states(false);

        link.state_idle(&working, LiveState::Running);
        link.state_idle(&idle, LiveState::Asleep);
        let sent = link.take_states(false);
        assert_eq!(sent.len(), 1, "only the live one is said again: {sent:?}");
        assert_eq!((sent[0].state, sent[0].holds_work, sent[0].last_seq), (LiveState::Warm, false, 7), "never Running, holding nothing");

        let replayed = link.take_states(true);
        let of = |thread: &ThreadId| replayed.iter().find(|frame| &frame.thread == thread).cloned().unwrap();
        assert_eq!((of(&working).state, of(&working).holds_work), (LiveState::Warm, false));
        assert_eq!((of(&idle).state, of(&idle).holds_work), (LiveState::Warm, false), "left as it was");
        link.state_idle(&thread(3), LiveState::Asleep);
        assert!(link.take_states(false).is_empty(), "a thread never said is not made up");
    }

    /// A live picture never rides the loose frames (tool calls, answers):
    /// each thread keeps its latest alone, replaced in place, and none is
    /// kept while the line is down.
    #[test]
    fn live_pictures_keep_one_per_thread_beside_the_loose_frames() {
        let link = Link::new();
        let thread = |n: u8| -> ThreadId { format!("thr_01JD00000000000000000000{n:02}").parse().unwrap() };
        let frame = |of: ThreadId, seq: u64| pill_proto::cua::CuaPipFrameEvent {
            thread_id: of,
            seq,
            timestamp_ms: 1,
            mime_type: "image/png".into(),
            width: 1,
            height: 1,
            data_base64: "iVBORw0KGgo=".into(),
            active_app: None,
            last_action_label: None,
            cursor: None,
            target_kind: None,
        };
        link.pip(frame(thread(1), 1));
        assert!(!link.has_pip(), "none kept while the line is down");
        link.connected.store(true, Ordering::Release);
        for seq in 1..=50 {
            link.pip(frame(thread(1), seq));
        }
        link.pip(frame(thread(2), 1));
        assert!(link.loose_sent(), "nothing in the loose frames");
        let NodeFrame::CuaPip(first) = link.take_pip().unwrap() else { panic!("a picture") };
        assert_eq!((first.thread_id, first.seq), (thread(1), 50), "only the latest of a thread's");
        let NodeFrame::CuaPip(second) = link.take_pip().unwrap() else { panic!("a picture") };
        assert_eq!(second.thread_id, thread(2));
        assert!(link.take_pip().is_none());
    }

    /// An account to verify goes on the line it was said on or on none: its
    /// address is never kept for the next line, whose hub may be another.
    /// What else waits is kept as ever.
    #[test]
    fn an_account_to_verify_never_waits_for_another_line() {
        let link = Link::new();
        let asks = || pill_proto::verification::VerificationRequiredFrame {
            thread: thread(1),
            harness: "antigravity".into(),
            reason: "Verify your account to continue.".into(),
            verification_url: "https://accounts.google.com/v3/signin/continue?plt=SECRET".into(),
            credentials_cleared: true,
        };
        let waits = || link.loose.lock().unwrap().iter().filter(|frame| matches!(frame, NodeFrame::VerificationRequired(_))).count();
        link.verification(asks());
        assert!(link.loose_sent(), "none is kept while the line is down");
        link.connected.store(true, Ordering::Release);
        link.verification(asks());
        link.verification(asks());
        link.send(NodeFrame::Applied(pill_proto::wire::Applied { id: "x".into(), ok: true, error: None, stopped: false, rotated: false }));
        assert_eq!(waits(), 2);
        assert!(link.has_urgent(&None));
        assert!(link.line_down());
        assert_eq!(waits(), 0, "gone with its line");
        assert_eq!(link.loose.lock().unwrap().len(), 1, "and it alone");
        assert!(!link.line_down());
        link.verification(asks());
        assert_eq!(waits(), 0);
    }

    /// A terminal's live events are urgent and go in order, none while the
    /// line is down; past the lane's bound, that terminal's waiting output
    /// is let go for one `Lagged` from its first, nothing more of it goes
    /// until the hub subscribes again, and another terminal's is untouched.
    #[test]
    fn terminals_output_goes_in_order_and_a_flood_is_told_as_lagged() {
        use pill_proto::terminal::{NodeTerminalFrame, TerminalEventKind};
        let link = Link::new();
        let data = |seq: u64, bytes: usize| TerminalEventKind::Data { seq, data_b64: "A".repeat(bytes) };
        link.terminal("t1", data(1, 10));
        assert!(!link.has_terminals(), "none kept while the line is down");
        link.connected.store(true, Ordering::Release);
        link.terminal("t2", data(1, 10));
        link.terminal("t1", data(1, 10));
        link.terminal("t1", TerminalEventKind::Status { busy: true, exited: false, program: Some("vim".into()), cwd: None, title: None });
        assert!(link.has_urgent(&None), "a terminal's output is urgent");
        let said = |frames: Vec<NodeFrame>| -> Vec<(String, TerminalEventKind)> {
            frames
                .into_iter()
                .map(|frame| match frame {
                    NodeFrame::Terminal(NodeTerminalFrame::Event { terminal_id, event }) => (terminal_id, event),
                    other => panic!("not a terminal's event: {other:?}"),
                })
                .collect()
        };
        let first = said(link.take_terminals(TERMINAL_TURN_BYTES));
        assert_eq!(first.iter().map(|(of, event)| (of.as_str(), event.seq())).collect::<Vec<_>>(), [("t2", Some(1)), ("t1", Some(1)), ("t1", None)]);
        assert!(!link.has_terminals());

        // A turn is bounded in bytes, one always going.
        link.terminal("t1", data(2, TERMINAL_TURN_BYTES));
        link.terminal("t1", data(3, 10));
        assert_eq!(said(link.take_terminals(TERMINAL_TURN_BYTES)).len(), 1);
        assert_eq!(said(link.take_terminals(TERMINAL_TURN_BYTES)).len(), 1);

        // A flood: t1's waiting output goes for one `Lagged` from its first.
        link.terminal("t2", data(2, 100));
        let chunk = TERMINAL_HELD_BYTES / 8;
        for seq in 4..=20 {
            link.terminal("t1", data(seq, chunk));
        }
        let left = said(link.take_terminals(usize::MAX));
        let t1: Vec<&TerminalEventKind> = left.iter().filter(|(of, _)| of == "t1").map(|(_, event)| event).collect();
        let lagged = t1.iter().position(|event| matches!(event, TerminalEventKind::Lagged { .. })).expect("told lagged");
        assert_eq!(*t1[lagged], TerminalEventKind::Lagged { earliest_seq: 4 }, "from the first output let go");
        assert_eq!(lagged, t1.len() - 1, "nothing of it after `Lagged`");
        let kept: Vec<u64> = t1.iter().filter_map(|event| event.seq()).collect();
        assert!(kept.is_empty(), "output before the hole was let go with it: {kept:?}");
        assert!(left.iter().any(|(of, event)| of == "t2" && event.seq() == Some(2)), "another terminal's output was let go");
        // Nothing more of t1 until the hub subscribes again.
        link.terminal("t1", data(21, 10));
        assert!(!link.has_terminals());
        link.terminal_resumed("t1");
        link.terminal("t1", data(22, 10));
        assert_eq!(said(link.take_terminals(usize::MAX)).iter().map(|(_, event)| event.seq()).collect::<Vec<_>>(), [Some(22)]);
    }

    /// Review 1 M1 + P2-6: past the lane's bound the flood is let go, not
    /// the quiet terminal whose small event tipped it over; terminals are
    /// taken in turn, so one's flood never holds up another's echo; a
    /// subscribe's replay pieces and its answer are kept, in order, while
    /// another is the flood, and none of it outlives the line.
    #[test]
    fn the_flood_lags_not_the_bystander_and_answers_are_kept_in_order() {
        use pill_proto::terminal::{NodeTerminalFrame, TerminalEventKind, TerminalReply};
        let link = Link::new();
        link.connected.store(true, Ordering::Release);
        let data = |seq: u64, bytes: usize| TerminalEventKind::Data { seq, data_b64: "A".repeat(bytes) };
        // Each frame as (terminal, what): an output's seq, `Lagged`, a
        // replay piece's seq, or an answer's req.
        let said = |frames: Vec<NodeFrame>| -> Vec<(String, String)> {
            frames
                .into_iter()
                .map(|frame| match frame {
                    NodeFrame::Terminal(NodeTerminalFrame::Event { terminal_id, event }) => {
                        let what = match event {
                            TerminalEventKind::Lagged { .. } => "Lagged".to_owned(),
                            other => other.seq().map_or_else(|| format!("{other:?}"), |seq| seq.to_string()),
                        };
                        (terminal_id, what)
                    }
                    NodeFrame::Terminal(NodeTerminalFrame::Replay { terminal_id, event, .. }) => (terminal_id, format!("replay {}", event.seq().unwrap_or(0))),
                    NodeFrame::Terminal(NodeTerminalFrame::Reply { req, .. }) => ("t1".to_owned(), format!("reply {req}")),
                    other => panic!("not a terminal's frame: {other:?}"),
                })
                .collect()
        };

        // Taken in turn: t2's one echo goes second, not after t1's three.
        let chunk = TERMINAL_TURN_BYTES / 2;
        for seq in 1..=3 {
            link.terminal("t1", data(seq, chunk));
        }
        link.terminal("t2", data(1, 4));
        let first = said(link.take_terminals(chunk * 2));
        assert_eq!(first, [("t1".into(), "1".into()), ("t2".into(), "1".into())]);
        link.take_terminals(usize::MAX);

        // t1 floods to just under the bound; a small event of t2's tips it
        // over: t1 is let go, t2's event goes.
        let big = TERMINAL_HELD_BYTES / 8;
        for seq in 10..17 {
            link.terminal("t1", data(seq, big));
        }
        link.terminal("t2", data(2, big));
        let left = said(link.take_terminals(usize::MAX));
        assert!(left.contains(&("t2".into(), "2".into())), "the bystander's output was let go: {left:?}");
        assert!(left.iter().any(|(of, what)| of == "t1" && what.starts_with("Lagged")), "the flood was never told it lagged: {left:?}");
        assert!(left.iter().all(|(of, what)| of != "t1" || what.starts_with("Lagged")), "output of the flood went after its hole: {left:?}");

        // A subscribe's replay and answer are kept, in order, while another
        // terminal holds more.
        link.terminal_resumed("t1");
        for seq in 1..=3 {
            link.terminal_kept("t1", NodeTerminalFrame::Replay { req: 7, terminal_id: "t1".into(), event: data(seq, big) });
        }
        link.terminal_kept("t1", NodeTerminalFrame::Reply { req: 7, reply: TerminalReply::Failed { error: "x".into() } });
        for seq in 20..30 {
            link.terminal("t3", data(seq, big));
        }
        let left: Vec<(String, String)> = said(link.take_terminals(usize::MAX)).into_iter().filter(|(of, _)| of != "t3").collect();
        let want: Vec<(String, String)> = ["replay 1", "replay 2", "replay 3", "reply 7"].iter().map(|what| ("t1".to_owned(), (*what).to_owned())).collect();
        assert_eq!(left, want);

        // None of it outlives the line.
        link.terminal_kept("t1", NodeTerminalFrame::Replay { req: 8, terminal_id: "t1".into(), event: data(40, 10) });
        link.terminal("t2", data(3, 10));
        link.terminals.lock().unwrap().clear();
        assert!(!link.has_terminals());
        link.connected.store(false, Ordering::Release);
        link.terminal_kept("t1", NodeTerminalFrame::Reply { req: 9, reply: TerminalReply::Failed { error: "x".into() } });
        link.terminal("t1", TerminalEventKind::InputRefused { viewer_id: "v".into(), seq: 1, reason: "r".into() });
        assert!(!link.has_terminals(), "kept while the line was down");
    }

    /// Terminal W1.5 M-c: a replay counts as its terminal's output waiting.
    /// The terminal holding the most is let go, replay and all, told so
    /// ahead of its subscribe's answer; one whose few bytes tipped the lane
    /// over never is. Two subscribes of one terminal each keep their replay;
    /// a terminal let go of has none sent, and its answers still are.
    #[test]
    fn a_waiting_replay_counts_as_its_terminals_and_goes_with_it() {
        use pill_proto::terminal::{NodeTerminalFrame, TerminalEventKind, TerminalReply};
        let link = Link::new();
        link.connected.store(true, Ordering::Release);
        let data = |seq: u64, bytes: usize| TerminalEventKind::Data { seq, data_b64: "A".repeat(bytes) };
        let piece = |id: &str, req: u64, seq: u64, bytes: usize| link.terminal_kept(id, NodeTerminalFrame::Replay { req, terminal_id: id.into(), event: data(seq, bytes) });
        let answer = |id: &str, req: u64| link.terminal_kept(id, NodeTerminalFrame::Reply { req, reply: TerminalReply::Failed { error: "x".into() } });
        let said = || -> Vec<String> {
            link.take_terminals(usize::MAX)
                .into_iter()
                .map(|frame| match frame {
                    NodeFrame::Terminal(NodeTerminalFrame::Event { terminal_id, event: TerminalEventKind::Lagged { earliest_seq } }) => format!("{terminal_id} lagged {earliest_seq}"),
                    NodeFrame::Terminal(NodeTerminalFrame::Event { terminal_id, event }) => format!("{terminal_id} live {}", event.seq().unwrap_or(0)),
                    NodeFrame::Terminal(NodeTerminalFrame::Replay { req, event, .. }) => format!("piece {req}/{}", event.seq().unwrap_or(0)),
                    NodeFrame::Terminal(NodeTerminalFrame::Reply { req, .. }) => format!("answer {req}"),
                    other => panic!("not a terminal's frame: {other:?}"),
                })
                .collect()
        };
        let part = TERMINAL_HELD_BYTES / 8;

        // big's replay is most of a lane over its bound; an echo of small's
        // comes. An answer ahead of the replay stays ahead of it.
        answer("big", 1);
        for seq in 3..=7 {
            piece("big", 2, seq, part);
        }
        answer("big", 2);
        for seq in 1..=3 {
            piece("other", 3, seq, part);
        }
        answer("other", 3);
        link.terminal("small", data(9, 4));
        assert_eq!(said(), ["answer 1", "piece 3/1", "small live 9", "big lagged 3", "piece 3/2", "answer 2", "piece 3/3", "answer 3"]);
        assert_eq!(link.terminals.lock().unwrap().bytes, 0, "bytes let go are still counted");
        // Nothing more of big until the hub subscribes to it again.
        link.terminal("big", data(8, 4));
        assert!(!link.has_terminals());
        link.terminal_resumed("big");

        // Two viewers subscribe to one terminal: both replays go whole.
        piece("t", 4, 1, 10);
        answer("t", 4);
        piece("t", 5, 1, 10);
        answer("t", 5);
        assert_eq!(said(), ["piece 4/1", "answer 4", "piece 5/1", "answer 5"]);

        // Let go of: only its answers go, another's output is untouched.
        piece("t", 6, 1, 10);
        answer("t", 6);
        link.terminal("t", data(2, 10));
        link.terminal("u", data(1, 10));
        link.terminal("v", data(1, 10));
        link.terminal_let_go("t");
        link.terminal_let_go("v");
        link.terminal_let_go("never");
        assert_eq!(said(), ["answer 6", "u live 1"]);
        assert!(!link.has_terminals());
        let lane = link.terminals.lock().unwrap();
        assert!(lane.bytes == 0 && lane.output.is_empty() && lane.queues.is_empty() && lane.lagged.is_empty());
    }

    /// Terminal W1.5 M-9: a node that is stopping refuses a terminal's order
    /// at once, under its `req`, and says of input that it was not written.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stopping_node_refuses_terminals_orders_at_once() {
        use pill_proto::terminal::{HubTerminalFrame, NodeTerminalFrame, TerminalEventKind, TerminalReply, TERMINAL_MACHINE_OFFLINE};
        let dir = std::env::temp_dir().join(format!("pill-link-stopping-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let _dir = TempDir(dir.clone());
        let node = node_at(&dir).await;
        node.link.connected.store(true, Ordering::Release);
        node.closing.store(true, Ordering::Release);
        let id = || "t1".to_owned();
        for order in [
            HubTerminalFrame::Open { req: 1, cwd: None, cols: 80, rows: 24, shell: None },
            HubTerminalFrame::List { req: 2 },
            HubTerminalFrame::Subscribe { req: 3, terminal_id: id(), after_seq: None },
            HubTerminalFrame::Status { req: 4, terminal_id: id() },
            HubTerminalFrame::Close { req: 5, terminal_id: id() },
            HubTerminalFrame::ClipboardRead { req: 6 },
            HubTerminalFrame::Resize { terminal_id: id(), cols: 80, rows: 24 },
            HubTerminalFrame::Unsubscribe { terminal_id: id() },
            HubTerminalFrame::Input { terminal_id: id(), viewer_id: "v".into(), seq: 7, data_b64: "aGk=".into() },
        ] {
            crate::terminals::take(&node, order);
        }
        // Nothing was waited for: each is refused by now.
        let mut refused = Vec::new();
        for frame in node.link.take_terminals(usize::MAX) {
            match frame {
                NodeFrame::Terminal(NodeTerminalFrame::Reply { req, reply: TerminalReply::Failed { error } }) if error == TERMINAL_MACHINE_OFFLINE => refused.push(req),
                NodeFrame::Terminal(NodeTerminalFrame::Event { event: TerminalEventKind::InputRefused { seq, reason, .. }, .. }) if reason == TERMINAL_MACHINE_OFFLINE => refused.push(seq),
                other => panic!("{other:?}"),
            }
        }
        refused.sort_unstable();
        assert_eq!(refused, [1, 2, 3, 4, 5, 6, 7]);
    }

    /// A node of its own at `dir`, with no hub to dial.
    async fn node_at(dir: &std::path::Path) -> Arc<Node> {
        let config = crate::node::Config {
            data: dir.to_path_buf(),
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
        let store = crate::store::Store::open(&dir.join("node.sqlite3")).unwrap();
        let shared = Arc::new(crate::node::Shared::open(config, store, pill_proto::wire::Settings::default()).unwrap());
        let options = engine::Options { data_dir: dir.join("engine"), port: Some(0), feed: "http://127.0.0.1:9".into(), forget: Vec::new() };
        let engine = engine::Engine::start(options, shared.clone(), shared.clone()).await.unwrap();
        Arc::new(Node::new(shared, engine, crate::sessions::Sessions::open(dir).unwrap()))
    }

    /// Wave 4C: whether a hub has macOS asked by an order of its own is
    /// taken from each welcome of a session, so a check never holds back
    /// the first question of a hub that will not ask it, nor lets a test
    /// raise one behind a hub that will.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn each_welcome_says_whether_its_hub_asks_for_a_macs_permission() {
        use pill_proto::integrations_exec::INTEGRATION_LOCAL_PERMISSION_NATIVE_FEATURE as NATIVE;
        use tokio_tungstenite::tungstenite::protocol::Role;
        let dir = std::env::temp_dir().join(format!("pill-link-permission-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let _dir = TempDir(dir.clone());
        let node = node_at(&dir).await;
        assert!(crate::integrations::hub_asks_permission(&dir), "not heard yet: no question is raised on a guess");
        // A hub from before, one updated, and one put back.
        for (features, asks) in [(vec![], false), (vec![NATIVE.to_owned()], true), (vec!["another".to_owned()], false)] {
            let (node_end, hub_end) = tokio::io::duplex(1 << 20);
            let (node_end, progress) = Tracked::new(node_end);
            let node_ws = tokio_tungstenite::WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
            let mut hub_ws = tokio_tungstenite::WebSocketStream::from_raw_socket(hub_end, Role::Server, None).await;
            let (stop, stop_rx) = watch::channel(false);
            let session = {
                let node = node.clone();
                tokio::spawn(async move { serve_ws(&node, node_ws, progress, stop_rx).await })
            };
            let hello = tokio::time::timeout(Duration::from_secs(10), hub_ws.next()).await.expect("the node says hello").unwrap().unwrap();
            assert!(matches!(serde_json::from_str::<NodeFrame>(hello.to_text().unwrap()).unwrap(), NodeFrame::Hello(_)));
            let welcome = Welcome { wire: WIRE_VERSION, features: features.clone(), ..Welcome::default() };
            hub_ws.send(Message::Text(serde_json::to_string(&HubFrame::Welcome(welcome)).unwrap())).await.unwrap();
            let until = std::time::Instant::now() + Duration::from_secs(10);
            while !node.link.connected() || crate::integrations::hub_asks_permission(&dir) != asks {
                assert!(std::time::Instant::now() < until, "{features:?}: the welcome's word was not taken");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            stop.send(true).unwrap();
            let reading = tokio::spawn(async move { while let Some(Ok(_)) = hub_ws.next().await {} });
            let _ = tokio::time::timeout(Duration::from_secs(10), session).await.expect("the session ends when asked").unwrap();
            reading.abort();
        }
    }

    /// Where the thread that asks for a run is goes only to a hub whose welcome
    /// says it reads it: in a question's first copy, whichever line it was asked
    /// on, and as it is asked again on each new line, a hub put back to an older
    /// build and one updated again among them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_question_says_where_its_asker_is_only_to_a_hub_that_reads_it() {
        use crate::engine::{StartAsk, StartGate};
        use pill_proto::wire::HELPER_IN_VM_FEATURE;
        use tokio_tungstenite::tungstenite::protocol::Role;
        let place = crate::node::test_node::Place::new("link-helper-in-vm");
        let node = place.node().await;
        crate::helpers::run(&node);
        let asker = place.thread(node.store(), "asker", None);
        let mut asked = 0;
        let mut ask = || {
            asked += 1;
            let ask = StartAsk { act: Default::default(), chat: format!("helper-{asked}"), asking: asker.chat.clone(), title: format!("Helps {asked}"), harness: "mock".into(), model: None, folder: place.work().to_string_lossy().into_owned(), ask_before: Default::default() };
            let gate = node.shared.clone();
            tokio::spawn(async move { gate.may_start(ask).await })
        };
        // Asked with no line: its first copy waits for one.
        let mut held = vec![ask()];
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while node.link.loose_sent() {
            assert!(std::time::Instant::now() < until, "the question was not put");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        for (features, said) in [(vec![], None), (vec![HELPER_IN_VM_FEATURE.to_owned()], Some(false)), (vec!["another".to_owned()], None), (vec![HELPER_IN_VM_FEATURE.to_owned()], Some(false))] {
            assert!(!node.link.hub_reads_helper_in_vm(), "{features:?}: no line, none reads it");
            let (node_end, hub_end) = tokio::io::duplex(1 << 20);
            let (node_end, progress) = Tracked::new(node_end);
            let node_ws = tokio_tungstenite::WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
            let mut hub_ws = tokio_tungstenite::WebSocketStream::from_raw_socket(hub_end, Role::Server, None).await;
            let (stop, stop_rx) = watch::channel(false);
            let session = {
                let node = node.clone();
                tokio::spawn(async move { serve_ws(&node, node_ws, progress, stop_rx).await })
            };
            let hello = tokio::time::timeout(Duration::from_secs(10), hub_ws.next()).await.expect("the node says hello").unwrap().unwrap();
            assert!(matches!(serde_json::from_str::<NodeFrame>(hello.to_text().unwrap()).unwrap(), NodeFrame::Hello(_)));
            let welcome = Welcome { wire: WIRE_VERSION, features: features.clone(), ..Welcome::default() };
            hub_ws.send(Message::Text(serde_json::to_string(&HubFrame::Welcome(welcome)).unwrap())).await.unwrap();
            // Those held are asked again; then one more is asked on this line.
            let mut titles = std::collections::BTreeSet::new();
            let again = held.len();
            while titles.len() <= again {
                let message = tokio::time::timeout(Duration::from_secs(10), hub_ws.next()).await.unwrap_or_else(|_| panic!("{features:?}: only {titles:?} were asked")).unwrap().unwrap();
                let Message::Text(text) = message else { continue };
                let NodeFrame::Helper(question) = serde_json::from_str(&text).unwrap() else { continue };
                assert_eq!(question.in_vm, said, "{features:?}: {}", question.title);
                assert_eq!(text.contains("in_vm"), said.is_some(), "{features:?}: {text}");
                titles.insert(question.title);
                if titles.len() == again && held.len() == again {
                    held.push(ask());
                }
            }
            stop.send(true).unwrap();
            let reading = tokio::spawn(async move { while let Some(Ok(_)) = hub_ws.next().await {} });
            let _ = tokio::time::timeout(Duration::from_secs(10), session).await.expect("the session ends when asked").unwrap();
            reading.abort();
        }
        assert_eq!(node.helpers.waiting().into_iter().map(|question| question.in_vm).collect::<Vec<_>>(), vec![Some(false); held.len()], "what the node found is kept as it was");
        node.engine.shutdown().await;
    }

    /// Who asks for a run in a thread that holds its token is asked only of a
    /// hub whose welcome says it answers. One from before is asked nothing, and
    /// what waited goes on; one that answers is asked on the line that stands
    /// and, for a run asked for while the machine was cut off, on the next: it
    /// never starts unasked for want of a line.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_for_a_token_held_waits_for_a_hub_that_says_who_may_ask() {
        use crate::engine::{StartAsk, StartGate};
        use pill_proto::wire::{ASKER_CHECK_FEATURE, AskerChecked};
        use tokio_tungstenite::tungstenite::protocol::Role;
        const WITHIN: Duration = Duration::from_secs(10);
        let place = crate::node::test_node::Place::new("link-asker-check");
        let node = place.node().await;
        crate::helpers::run(&node);
        let asker = place.thread(node.store(), "asker", None);
        let helper = place.thread(node.store(), "helper", Some(&asker));
        let ask = || {
            let ask = StartAsk { act: Default::default(), chat: helper.chat.clone(), asking: asker.chat.clone(), title: "Helps".into(), harness: "mock".into(), model: None, folder: place.work().to_string_lossy().into_owned(), ask_before: Default::default() };
            let gate = node.shared.clone();
            tokio::spawn(async move { gate.may_start(ask).await })
        };
        // Asked before any hub was heard from.
        let mut held = ask();
        let mut last = None;
        for (answers, yes) in [(false, true), (true, false), (true, true), (false, true)] {
            // With the last hub one from before, the token is enough with no line
            // too, as it ever was; else it waits for one.
            let waits = last != Some(false);
            last = Some(answers);
            if waits {
                tokio::time::sleep(Duration::from_millis(100)).await;
                assert!(!held.is_finished(), "answers: {answers}, yes: {yes}: it started with no line");
            } else {
                tokio::time::timeout(WITHIN, &mut held).await.expect("the run was never told").unwrap().expect("the token is enough");
            }
            let (node_end, hub_end) = tokio::io::duplex(1 << 20);
            let (node_end, progress) = Tracked::new(node_end);
            let node_ws = tokio_tungstenite::WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
            let mut hub_ws = tokio_tungstenite::WebSocketStream::from_raw_socket(hub_end, Role::Server, None).await;
            let (stop, stop_rx) = watch::channel(false);
            let session = {
                let node = node.clone();
                tokio::spawn(async move { serve_ws(&node, node_ws, progress, stop_rx).await })
            };
            tokio::time::timeout(WITHIN, hub_ws.next()).await.expect("the node says hello").unwrap().unwrap();
            let features = if answers { vec![ASKER_CHECK_FEATURE.to_owned()] } else { Vec::new() };
            hub_ws.send(Message::Text(serde_json::to_string(&HubFrame::Welcome(Welcome { wire: WIRE_VERSION, features, ..Welcome::default() })).unwrap())).await.unwrap();
            // Read by the node before one is asked on this line: until then what
            // the last hub said stands, and one from before is asked nothing.
            tokio::time::timeout(WITHIN, async {
                while node.link.hub_checks_askers() != Some(answers) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .expect("the node reads the welcome");
            // The one held from before this line, then one asked on it.
            for on_line in [false, true].into_iter().filter(|on_line| *on_line || waits) {
                if on_line {
                    held = ask();
                }
                if answers {
                    let question = loop {
                        let message = tokio::time::timeout(WITHIN, hub_ws.next()).await.expect("the hub is asked").unwrap().unwrap();
                        let Message::Text(text) = message else { continue };
                        // One held may have been sent twice, first copy and again: the
                        // copy of one answered already is passed over.
                        if let NodeFrame::AskerCheck(question) = serde_json::from_str(&text).unwrap()
                            && node.helpers.ask_again().contains(&NodeFrame::AskerCheck(pill_proto::wire::AskerCheck { in_vm: Some(false), ..question.clone() }))
                        {
                            assert_eq!(question.in_vm, None, "this hub does not read where it is");
                            break question;
                        }
                    };
                    assert_eq!((&question.thread, &question.parent), (&helper.thread, &asker.thread));
                    assert!(!held.is_finished(), "it started before the hub said so");
                    let said = AskerChecked { id: question.id, ok: yes, reason: "it moved".into() };
                    hub_ws.send(Message::Text(serde_json::to_string(&HubFrame::AskerChecked(said)).unwrap())).await.unwrap();
                }
                let told = tokio::time::timeout(WITHIN, &mut held).await.expect("the run was never told").unwrap();
                assert_eq!(told.err().map(|no| no.reason), (!yes).then(|| "it moved".to_owned()), "answers: {answers}, on the line: {on_line}");
            }
            stop.send(true).unwrap();
            let rest = tokio::spawn(async move {
                let mut asked = 0;
                while let Some(Ok(message)) = hub_ws.next().await {
                    asked += usize::from(message.to_text().is_ok_and(|text| text.contains("asker_check")));
                }
                asked
            });
            let _ = tokio::time::timeout(WITHIN, session).await.expect("the session ends when asked").unwrap();
            if !answers {
                assert_eq!(tokio::time::timeout(WITHIN, rest).await.expect("the line ends").unwrap(), 0, "a hub from before was asked");
            }
            // The line is down: one more, for the next.
            held = ask();
        }
        node.engine.shutdown().await;
    }

    /// An answer to what another thread asks, and a stop of its turn, never go
    /// ahead with a hub that does not say who may ask: not one that waits as it
    /// welcomes the node, asked for before any hub or after one that answers,
    /// not on its line, and not with that line down. A run asked for beside
    /// them goes on by its thread's token each time.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_answer_and_a_stop_are_refused_by_a_hub_from_before_and_once_its_line_is_down() {
        use crate::engine::{Act, StartAsk, StartGate};
        use pill_proto::wire::ASKER_CHECK_FEATURE;
        use tokio_tungstenite::tungstenite::protocol::Role;
        const WITHIN: Duration = Duration::from_secs(10);
        let place = crate::node::test_node::Place::new("link-asker-before");
        let node = place.node().await;
        crate::helpers::run(&node);
        let asker = place.thread(node.store(), "asker", None);
        let helper = place.thread(node.store(), "helper", Some(&asker));
        let ask = || {
            [Act::Answer, Act::Stop, Act::Run].map(|act| {
                let ask = StartAsk { act, chat: helper.chat.clone(), asking: asker.chat.clone(), title: "Helps".into(), harness: "mock".into(), model: None, folder: place.work().to_string_lossy().into_owned(), ask_before: Default::default() };
                let gate = node.shared.clone();
                (act, tokio::spawn(async move { gate.may_start(ask).await }))
            })
        };
        let checks = || node.helpers.ask_again().iter().filter(|frame| matches!(frame, NodeFrame::AskerCheck(_))).count();
        // Every one of `asked` is told: the run to go on, the others not to.
        async fn told(when: &str, asked: [(Act, tokio::task::JoinHandle<Result<(), crate::engine::NotStarted>>); 3]) {
            for (act, asked) in asked {
                let told = tokio::time::timeout(WITHIN, asked).await.unwrap_or_else(|_| panic!("{when}: {act:?} was never told")).unwrap();
                match act {
                    Act::Run => told.unwrap_or_else(|no| panic!("{when}: the token is enough for a run: {}", no.reason)),
                    _ => {
                        let no = told.expect_err("it went ahead with no word of who asks");
                        assert!(no.reason.contains("too old to say") && !no.leave_nothing, "{when}: {act:?}: {no:?}");
                    }
                }
            }
        }
        // Before any hub, and on and after one that answers, they wait.
        let mut held = Some(ask());
        for answers in [false, true, false] {
            if held.is_some() {
                tokio::time::timeout(WITHIN, async {
                    while checks() != 3 {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
                .await
                .expect("all three are held");
            }
            let (node_end, hub_end) = tokio::io::duplex(1 << 20);
            let (node_end, progress) = Tracked::new(node_end);
            let node_ws = tokio_tungstenite::WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
            let mut hub_ws = tokio_tungstenite::WebSocketStream::from_raw_socket(hub_end, Role::Server, None).await;
            let (stop, stop_rx) = watch::channel(false);
            let session = {
                let node = node.clone();
                tokio::spawn(async move { serve_ws(&node, node_ws, progress, stop_rx).await })
            };
            tokio::time::timeout(WITHIN, hub_ws.next()).await.expect("the node says hello").unwrap().unwrap();
            let features = if answers { vec![ASKER_CHECK_FEATURE.to_owned()] } else { Vec::new() };
            hub_ws.send(Message::Text(serde_json::to_string(&HubFrame::Welcome(Welcome { wire: WIRE_VERSION, features, ..Welcome::default() })).unwrap())).await.unwrap();
            tokio::time::timeout(WITHIN, async {
                while node.link.hub_checks_askers() != Some(answers) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .expect("the node reads the welcome");
            let reading = tokio::spawn(async move {
                let mut asked = 0;
                while let Some(Ok(message)) = hub_ws.next().await {
                    asked += usize::from(message.to_text().is_ok_and(|text| text.contains("asker_check")));
                }
                asked
            });
            if answers {
                // Asked of this hub, which says nothing before its line is down.
                held = Some(ask());
            } else {
                told("as it welcomes the node", held.take().expect("they waited for a hub")).await;
                told("on its line", ask()).await;
            }
            stop.send(true).unwrap();
            let _ = tokio::time::timeout(WITHIN, session).await.expect("the session ends when asked").unwrap();
            let asked = tokio::time::timeout(WITHIN, reading).await.expect("the line ends").unwrap();
            if !answers {
                assert_eq!(asked, 0, "a hub from before was asked");
                told("with its line down", ask()).await;
                assert_eq!(checks(), 0, "one is still held");
            }
        }
        node.engine.shutdown().await;
    }

    /// A hub's terminal order can come right behind its welcome, and be
    /// answered before the session's writer first runs: the answer is sent
    /// all the same, and nothing the last line left waiting is.
    ///
    /// In a child process of its own, since it changes the process's
    /// environment for the engine, whose home is a folder of the test's.
    #[test]
    fn a_terminals_answer_given_before_the_writer_starts_is_sent() {
        const CHILD: &str = "PILL_LINK_LINE_UP_CHILD";
        if let Some(dir) = std::env::var_os(CHILD) {
            let dir = std::path::PathBuf::from(dir);
            // Before any runtime: nothing else reads the environment.
            engine::prepare_process(&dir.join("engine"), None);
            let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
            return runtime.block_on(answered_before_the_writer_starts(&dir));
        }
        let dir = std::env::temp_dir().join(format!("pill-link-line-up-{}", uuid::Uuid::new_v4()));
        let _dir = TempDir(dir.clone());
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let name = "link::tests::a_terminals_answer_given_before_the_writer_starts_is_sent";
        let done = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--test-threads=1"])
            .env(CHILD, &dir)
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&done.stdout);
        assert!(done.status.success(), "{out}{}", String::from_utf8_lossy(&done.stderr));
        assert!(out.contains("1 passed"), "the child ran no test: {out}");
    }

    async fn answered_before_the_writer_starts(dir: &std::path::Path) {
        use pill_proto::terminal::{NodeTerminalFrame, TerminalEventKind, TerminalReply};
        use tokio_tungstenite::tungstenite::protocol::Role;
        let node = node_at(dir).await;
        let answer = |req: u64| NodeTerminalFrame::Reply { req, reply: TerminalReply::Sessions { sessions: Vec::new() } };

        // The last line went down with these waiting on it.
        node.link.connected.store(true, Ordering::Release);
        node.link.terminal_kept("t1", answer(1));
        node.link.terminal("t1", TerminalEventKind::Data { seq: 1, data_b64: "aGk=".into() });
        node.link.pip(pill_proto::cua::CuaPipFrameEvent {
            thread_id: thread(1),
            seq: 1,
            timestamp_ms: 1,
            mime_type: "image/png".into(),
            width: 1,
            height: 1,
            data_base64: "iVBORw0KGgo=".into(),
            active_app: None,
            last_action_label: None,
            cursor: None,
            target_kind: None,
        });
        node.link.connected.store(false, Ordering::Release);

        // Welcomed; the reader takes an order and it is answered; only then
        // does the writer run.
        line_up(&node, &StreamProgress::new());
        assert!(node.link.connected());
        assert!(!node.link.has_terminals() && !node.link.has_pip(), "the last line's frames wait on the new one");
        node.link.terminal_kept("", answer(2));

        let (node_end, hub_end) = tokio::io::duplex(1 << 20);
        let (node_end, progress) = Tracked::new(node_end);
        let node_ws = tokio_tungstenite::WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
        let mut hub_ws = tokio_tungstenite::WebSocketStream::from_raw_socket(hub_end, Role::Server, None).await;
        let (mut sink, _stream) = node_ws.split();
        let (stop, stop_rx) = watch::channel(false);
        let writer = {
            let node = node.clone();
            tokio::spawn(async move {
                let heard = Heard::new(&progress);
                let mut reader = ReaderHandle::new(tokio::spawn(std::future::pending()));
                let (_rows_tx, rows) = mpsc::channel(1);
                let lines = Lines { rows, gateway: None, tunnel: None, stop: Some(stop_rx) };
                write(&node, &mut sink, &heard, &mut reader, lines, &progress).await
            })
        };
        let sent = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let Some(Ok(message)) = hub_ws.next().await else { panic!("the line ended with no answer on it") };
                let Message::Text(text) = message else { continue };
                if let NodeFrame::Terminal(frame) = serde_json::from_str(&text).unwrap() {
                    break frame;
                }
            }
        })
        .await
        .expect("the answer given before the writer started was never sent");
        assert_eq!(sent, answer(2));

        stop.send(true).unwrap();
        // The hub reads on, so the writer's close is taken.
        let reading = tokio::spawn(async move { while let Some(Ok(_)) = hub_ws.next().await {} });
        let _ = tokio::time::timeout(Duration::from_secs(10), writer).await.expect("the writer ends when asked").unwrap();
        reading.abort();
    }

    /// The hub is heard by every byte that arrives, a large frame's still
    /// coming among them, on the line that stands alone.
    #[tokio::test]
    async fn the_hub_is_heard_by_its_bytes_on_the_line_that_stands() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = std::env::temp_dir().join(format!("pill-link-heard-at-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let _dir = TempDir(dir.clone());
        let node = node_at(&dir).await;
        assert!(node.link.heard_at().is_none(), "no hub yet");

        let (node_end, mut hub_end) = tokio::io::duplex(1024);
        let (mut node_end, progress) = Tracked::new(node_end);
        line_up(&node, &progress);
        let before = node.link.heard_at().expect("the line stands");
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(node.link.heard_at(), Some(before), "nothing arrived");
        let asked = tokio::time::Instant::now();
        // The head of a frame of 1 MiB, and a little of it.
        hub_end.write_all(&[0x81, 0x7f, 0, 0, 0, 0, 0, 0x10, 0, 0, b'{']).await.unwrap();
        node_end.read_exact(&mut [0; 11]).await.unwrap();
        // Kept to the microsecond.
        assert!(node.link.heard_at().unwrap() + Duration::from_micros(1) >= asked, "a frame's first bytes are heard");

        node.link.line_down();
        assert!(node.link.heard_at().is_none(), "the line is gone");
        // The next line's own bytes, never the last one's.
        let (_next, progress) = Tracked::new(tokio::io::empty());
        line_up(&node, &progress);
        assert_eq!(node.link.heard_at(), Some(progress.last_read_at()));
    }

    /// Review 1 P2-1: a refused input is said even of a terminal told it
    /// lagged (it is no output).
    #[test]
    fn a_refusal_is_said_of_a_lagged_terminal() {
        use pill_proto::terminal::{NodeTerminalFrame, TerminalEventKind};
        let link = Link::new();
        link.connected.store(true, Ordering::Release);
        link.terminals.lock().unwrap().lag("t1", Some(3));
        link.terminal("t1", TerminalEventKind::Data { seq: 4, data_b64: "aGk=".into() });
        link.terminal("t1", TerminalEventKind::InputRefused { viewer_id: "v".into(), seq: 2, reason: "full".into() });
        let events: Vec<TerminalEventKind> = link
            .take_terminals(usize::MAX)
            .into_iter()
            .map(|frame| match frame {
                NodeFrame::Terminal(NodeTerminalFrame::Event { event, .. }) => event,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(events, [TerminalEventKind::Lagged { earliest_seq: 3 }, TerminalEventKind::InputRefused { viewer_id: "v".into(), seq: 2, reason: "full".into() }]);
    }

    fn id(n: u8) -> JobId {
        format!("job_01JD00000000000000000000{n:02}").parse().unwrap()
    }

    fn out(job: &JobId, out: JobOutKind) -> JobOut {
        JobOut { job: job.clone(), out }
    }

    fn printed(stream: JobStream, text: &str) -> JobOutKind {
        JobOutKind::Printed { stream, text: text.into() }
    }

    fn of(frames: &[NodeFrame]) -> Vec<&JobOut> {
        frames.iter().filter_map(|f| if let NodeFrame::JobOut(o) = f { Some(o) } else { None }).collect()
    }

    fn bytes(frames: &[NodeFrame]) -> usize {
        of(frames).iter().map(|o| if let JobOutKind::Printed { text, .. } = &o.out { text.len() } else { 0 }).sum()
    }

    #[test]
    fn a_chatty_job_is_bounded_its_start_and_end_kept_and_what_it_skipped_said() {
        let mut lines = JobLines::default();
        let job = id(1);
        lines.put(out(&job, JobOutKind::Started));
        let piece = "x".repeat(16 * 1024);
        // Far more than is held.
        for _ in 0..(JOB_HELD / piece.len()) * 4 {
            lines.put(out(&job, printed(JobStream::Stdout, &piece)));
        }
        lines.put(out(&job, JobOutKind::Ended { exit_code: Some(0), stopped: false }));
        assert!(lines.lines[&job].bytes <= JOB_HELD);
        let mut all = Vec::new();
        let mut at = std::time::Instant::now();
        for _ in 0..100 {
            let (frames, left) = lines.take(JOB_TURN, at);
            // A turn never holds more than its share of output, and one piece.
            assert!(bytes(&frames) <= JOB_TURN + 64, "{}", bytes(&frames));
            all.extend(frames);
            if !left {
                break;
            }
            at += Duration::from_millis(1100);
        }
        let all = of(&all);
        assert_eq!(all.first().unwrap().out, JobOutKind::Started);
        assert_eq!(all.last().unwrap().out, JobOutKind::Ended { exit_code: Some(0), stopped: false });
        let said: String = all.iter().filter_map(|o| if let JobOutKind::Printed { text, .. } = &o.out { Some(text.as_str()) } else { None }).collect();
        assert!(said.contains(&format!("... {} bytes skipped", 3 * JOB_HELD)), "the skip is said");
        assert!(lines.lines.is_empty() && lines.order.is_empty());
    }

    #[test]
    fn output_keeps_to_its_rate_and_its_end_waits_for_it() {
        let mut lines = JobLines::default();
        let job = id(2);
        let piece = "y".repeat(16 * 1024);
        let at = std::time::Instant::now();
        let mut sent = 0;
        // A job that never stops printing: in one second, however many
        // turns, no more than its rate leaves.
        for _ in 0..200 {
            for _ in 0..4 {
                lines.put(out(&job, printed(JobStream::Stdout, &piece)));
            }
            let (frames, _) = lines.take(JOB_TURN, at);
            sent += bytes(&frames);
        }
        assert!(sent <= JOB_RATE, "{sent}");
        assert!(sent >= JOB_RATE / 2, "{sent}");
        lines.put(out(&job, JobOutKind::Ended { exit_code: Some(0), stopped: false }));
        let (frames, left) = lines.take(JOB_TURN, at);
        assert!(left && !of(&frames).iter().any(|o| matches!(o.out, JobOutKind::Ended { .. })), "its end waits behind what it printed");
        // The next second, the rest goes, then the end.
        let mut later = at;
        let mut end = false;
        for _ in 0..20 {
            later += Duration::from_millis(1100);
            let (frames, _) = lines.take(JOB_TURN * 100, later);
            end |= of(&frames).iter().any(|o| matches!(o.out, JobOutKind::Ended { .. }));
        }
        assert!(end);
    }

    #[test]
    fn jobs_take_turns_and_loose_frames_never_push_out_a_jobs_end() {
        let link = Link::new();
        let (a, b) = (id(3), id(4));
        let piece = "z".repeat(16 * 1024);
        for _ in 0..12 {
            link.job(out(&a, printed(JobStream::Stdout, &piece)));
        }
        link.job(out(&b, printed(JobStream::Stdout, "b says one line\n")));
        link.job(out(&b, JobOutKind::Ended { exit_code: Some(0), stopped: false }));
        // A flood of other frames.
        for _ in 0..(LOOSE_LIMIT + 10) {
            link.send(NodeFrame::Unknown);
        }
        let (first, left, _) = link.take_jobs();
        assert!(left, "a's output waits for the next turn");
        assert!(bytes(&first) <= JOB_TURN + piece.len());
        // b, behind a, has the next turn: a never starves it.
        let (second, _, _) = link.take_jobs();
        assert!(of(&second).iter().any(|o| o.job == b && matches!(o.out, JobOutKind::Ended { .. })), "{:?}", of(&second));
        // The flood of other frames pushed out none of the jobs'.
        assert_eq!(link.loose.lock().unwrap().len(), LOOSE_LIMIT);
    }

    /// [#44028] A stopping node waits for its jobs' frames: they count as
    /// not yet on the line while they wait in the lane, and while a batch
    /// taken from it is still being written, until that write is done or
    /// let go (dropped, as a failed or stopped write drops it).
    #[test]
    fn jobs_frames_are_flushed_only_once_none_waits_and_none_is_in_flight() {
        let link = Link::new();
        assert!(link.jobs_flushed(), "nothing handed over");
        link.job(out(&id(20), printed(JobStream::Stdout, "partial\n")));
        link.job(out(&id(20), JobOutKind::Failed { reason: "cut".into() }));
        assert!(!link.jobs_flushed(), "frames wait in the lane");
        let (frames, left, in_flight) = link.take_jobs();
        assert!(!left);
        assert_eq!(of(&frames).len(), 2, "{:?}", of(&frames));
        assert!(link.jobs_waiting().is_empty(), "taken from the lane");
        assert!(in_flight.is_some());
        assert!(!link.jobs_flushed(), "a batch taken is in flight until written");
        drop(in_flight);
        assert!(link.jobs_flushed());
        // A batch let go on the way (its write failed, its task stopped)
        // counts as gone too, and so does a turn that took nothing.
        link.job(out(&id(21), JobOutKind::Ended { exit_code: Some(0), stopped: false }));
        {
            let (_, _, in_flight) = link.take_jobs();
            assert!(in_flight.is_some());
            assert!(!link.jobs_flushed());
        }
        assert!(link.jobs_flushed());
        let (frames, _, in_flight) = link.take_jobs();
        assert!(frames.is_empty() && in_flight.is_none());
        assert!(link.jobs_flushed());
        // A job still running, its start and output gone and no end yet,
        // is still held: not flushed until its end has gone too.
        link.job(out(&id(26), JobOutKind::Started));
        link.job(out(&id(26), printed(JobStream::Stdout, "still going\n")));
        let (frames, _, in_flight) = link.take_jobs();
        assert_eq!(of(&frames).len(), 2);
        drop(in_flight);
        assert!(!link.jobs_flushed(), "a job with no end yet is held");
        link.job(out(&id(26), JobOutKind::Ended { exit_code: Some(0), stopped: false }));
        let (_, _, in_flight) = link.take_jobs();
        drop(in_flight);
        assert!(link.jobs_flushed());
    }

    /// [#44028] A job the hub sends while the node stops is refused at once,
    /// saying it never ran; while the node drains for an update, a remote
    /// command is, and any other job runs. A refusal
    /// is handed to the line, the job never taken nor run, never left for
    /// the hub to find lost once the node is back.
    #[test]
    fn a_job_sent_to_a_stopping_or_draining_node_is_refused_at_once() {
        use pill_proto::wire::{job_draining_reason, job_stopping_reason};
        let order = |job: JobId, remote: bool| pill_proto::wire::RunJob { job, thread: pill_proto::IdGen::new().id(1_700_000_000_000), command: "true".into(), isolated: false, env: Default::default(), folder: None, remote };
        let link = Link::new();
        let why = "the node is restarting on version 0.1.1-redpill.40";
        let drain = "swapping to 0.1.1-redpill.40; restarting momentarily";
        let refusals = [
            (id(22), true, false, false, job_stopping_reason(why)),
            (id(23), true, false, true, job_stopping_reason(why)),
            (id(24), true, true, true, job_stopping_reason(why)),
            (id(27), true, true, false, job_stopping_reason(why)),
            (id(28), false, true, true, job_draining_reason(drain)),
        ];
        for (job, closing, draining, remote, reason) in refusals {
            let refused = crate::jobs::arrival_refusal(closing, draining, remote, || why.to_owned(), || drain.to_owned());
            take_run_job(&link, order(job.clone(), remote), refused, |_| panic!("a refused job ran"));
            let (frames, _, _) = link.take_jobs();
            assert_eq!(of(&frames), vec![&out(&job, JobOutKind::Failed { reason })]);
            assert!(!crate::jobs::running_ids().contains(&job), "a refused job was taken");
        }
        // Not stopping: what is neither a remote command while it drains,
        // nor sent while it stops, runs.
        for (job, draining, remote) in [(id(25), false, true), (id(29), false, false), (id(30), true, false)] {
            let mut ran = None;
            take_run_job(&link, order(job.clone(), remote), crate::jobs::arrival_refusal(false, draining, remote, || unreachable!(), || unreachable!()), |order| ran = Some(order.job));
            assert_eq!(ran, Some(job), "draining {draining}, remote {remote}");
        }
        assert!(link.jobs_flushed(), "nothing said for a job that runs");
    }

    fn routine(n: u8) -> RoutineId {
        format!("rtn_01JD00000000000000000000{n:02}").parse().unwrap()
    }

    fn event(routine: &RoutineId, seq: u64, bytes: usize) -> NodeFrame {
        NodeFrame::RoutineWatchEvent(pill_proto::wire::RoutineWatchEventFrame {
            routine: routine.clone(),
            fingerprint: "fp".into(),
            instance: 1,
            seq,
            at: 0,
            payloads: vec!["x".repeat(bytes)],
            dropped: 0,
        })
    }

    fn state(routine: &RoutineId) -> NodeFrame {
        NodeFrame::RoutineWatchState(pill_proto::wire::RoutineWatchStateFrame {
            routine: routine.clone(),
            fingerprint: "fp".into(),
            instance: 1,
            report: pill_proto::RoutineWatchReport::Stopped { reason: None },
            parked: false,
            capacity_limit: false,
            pid: None,
            at: 0,
        })
    }

    fn result(routine: &RoutineId, n: u8) -> NodeFrame {
        NodeFrame::RoutineScriptResult(pill_proto::wire::RoutineScriptResultFrame {
            run: format!("run_01JD00000000000000000000{n:02}").parse().unwrap(),
            routine: routine.clone(),
            stage: pill_proto::wire::RoutineScriptStage::Script,
            duration_ms: 1,
            exit_code: Some(0),
            timed_out: false,
            cancelled: false,
            stdout: String::new(),
            stderr: String::new(),
            gate: None,
            error: None,
        })
    }

    fn events_in(frames: &[NodeFrame]) -> Vec<&pill_proto::wire::RoutineWatchEventFrame> {
        frames.iter().filter_map(|f| if let NodeFrame::RoutineWatchEvent(e) = f { Some(e) } else { None }).collect()
    }

    #[test]
    fn a_flooding_watcher_never_pushes_out_results_or_states_and_takes_its_turn() {
        let (a, b) = (routine(1), routine(2));
        let mut lines = RoutineLines::default();
        lines.put(state(&a));
        for seq in 0..10_000 {
            lines.put(event(&a, seq, 1_000));
        }
        lines.put(result(&b, 1));
        for seq in 0..10 {
            lines.put(event(&b, seq, 10));
        }
        let now = std::time::Instant::now();
        let (frames, _) = lines.take(ROUTINE_TURN, now);
        assert!(matches!(frames[0], NodeFrame::RoutineWatchState(_)) && matches!(frames[1], NodeFrame::RoutineScriptResult(_)), "results and states go first");
        let first = events_in(&frames);
        assert!(first.iter().map(|e| e.payloads[0].len() + 64).sum::<usize>() <= ROUTINE_TURN + 1_064);
        let a_first = first.iter().find(|e| e.routine == a).unwrap();
        assert_eq!(a_first.seq, 10_000 - ROUTINE_EVENTS_HELD as u64, "the oldest were let go");
        assert_eq!(a_first.dropped, 10_000 - ROUTINE_EVENTS_HELD as u32, "and counted");
        let mut all = first.into_iter().cloned().collect::<Vec<_>>();
        let mut later = now;
        loop {
            later += Duration::from_secs(1);
            let (frames, left) = lines.take(ROUTINE_TURN, later);
            all.extend(events_in(&frames).into_iter().cloned());
            if !left {
                break;
            }
        }
        assert_eq!(all.iter().filter(|e| e.routine == a).count(), ROUTINE_EVENTS_HELD);
        assert_eq!(all.iter().filter(|e| e.routine == b).count(), 10);
        assert!(lines.lines.is_empty() && lines.order.is_empty());
    }

    #[test]
    fn a_routines_events_keep_to_their_rate_and_its_results_are_never_let_go() {
        let a = routine(1);
        let mut lines = RoutineLines::default();
        for seq in 0..6 {
            lines.put(event(&a, seq, 60_000));
        }
        let now = std::time::Instant::now();
        let mut sent = 0;
        for _ in 0..4 {
            let (frames, left) = lines.take(ROUTINE_TURN, now);
            sent += events_in(&frames).len();
            assert!(left);
        }
        assert_eq!(sent, 3, "at most its rate in a second: {sent}");
        let (frames, _) = lines.take(ROUTINE_TURN, now + Duration::from_secs(1));
        assert_eq!(events_in(&frames).len(), 1);
        // States past the bound go oldest first; a result never does.
        let mut lines = RoutineLines::default();
        lines.put(result(&a, 1));
        for _ in 0..ROUTINE_CONTROL_HELD + 500 {
            lines.put(state(&a));
        }
        lines.put(result(&a, 2));
        let (frames, _) = lines.take(ROUTINE_TURN, now);
        assert_eq!(frames.len(), ROUTINE_CONTROL_HELD);
        assert_eq!(frames.iter().filter(|f| matches!(f, NodeFrame::RoutineScriptResult(_))).count(), 2);
    }

    #[test]
    fn a_routines_frame_never_goes_to_the_loose_frames() {
        let link = Link::new();
        let a = routine(1);
        for seq in 0..1_000 {
            link.routine(event(&a, seq, 10));
        }
        link.routine(result(&a, 1));
        assert!(link.loose_sent(), "nothing in loose");
        link.routine(NodeFrame::Unknown);
        assert!(!link.loose_sent(), "any other frame still goes the usual way");
    }

    fn tool_call(call: &str) -> pill_proto::wire::ToolCallFrame {
        pill_proto::wire::ToolCallFrame { call: call.into(), thread: thread(1), tool: "channel_send".into(), arguments: serde_json::json!({ "messages": ["hi"] }), at: 1 }
    }

    /// The loose frames as the writer drains them ([`Link::next_loose`]),
    /// named for the asserts: `call:` a tool call, `cancel:` its cancel.
    fn drained(link: &Link, tools: &crate::tools::Tools) -> Vec<String> {
        let mut out = Vec::new();
        while let Some(frame) = link.next_loose(tools) {
            out.push(match frame {
                NodeFrame::ToolCall(f) => format!("call:{}", f.call),
                NodeFrame::CancelToolCall(c) => format!("cancel:{}", c.call),
                _ => "other".into(),
            });
        }
        out
    }

    /// A call nobody waits for any longer never leaves the node, even if it
    /// is still queued (its cancel is not sent ahead of nothing); a live one
    /// goes, marked as on the line as it goes. `evict_tool_call` takes only
    /// the named call's frames out, and says how many.
    #[test]
    fn a_dead_call_in_the_loose_frames_is_dropped_and_a_live_one_marked_as_it_goes() {
        let (link, tools) = (Link::new(), crate::tools::Tools::open().unwrap());
        let _dead = tools.put_waiting_for_tests(tool_call("dead"));
        let _live = tools.put_waiting_for_tests(tool_call("live"));
        link.send(NodeFrame::ToolCall(tool_call("dead")));
        link.send(NodeFrame::ToolCall(tool_call("live")));
        link.send(NodeFrame::Unknown);
        // Given up with nothing wired to evict it: still queued.
        tools.give_up_for_tests("dead");
        assert!(!tools.is_waiting("dead"));
        assert_eq!(drained(&link, &tools), ["call:live", "other"], "the dead call never goes");
        assert_eq!(tools.transmitted_for_tests("live"), Some(true));

        link.send(NodeFrame::ToolCall(tool_call("a")));
        link.send(NodeFrame::ToolCall(tool_call("b")));
        link.send(NodeFrame::ToolCall(tool_call("a")));
        assert_eq!(link.evict_tool_call("a"), 2);
        assert_eq!(link.evict_tool_call("a"), 0);
        assert_eq!(link.evict_tool_call("never"), 0);
        assert_eq!(link.loose.lock().unwrap().len(), 1);
    }

    /// The writer's give-up wiring ([`crate::tools::run`]'s): a call given
    /// up on before it left is taken out of the loose frames and never
    /// cancelled; one that left is cancelled, its cancel the only frame of
    /// it still to go. The stale `ToolCall` -> `CancelToolCall` order of a
    /// call timed out while the line was down never reaches the hub.
    #[test]
    fn a_call_given_up_is_evicted_and_cancelled_only_if_it_left() {
        let link = Arc::new(Link::new());
        let tools = crate::tools::Tools::open().unwrap();
        tools.cancel_to(Box::new({
            let link = link.clone();
            move |cancel| link.send(NodeFrame::CancelToolCall(cancel))
        }));
        tools.evict_to(Box::new({
            let link = link.clone();
            move |call| {
                link.evict_tool_call(call);
            }
        }));
        tools.hub_cancels(true);

        // Queued while the line was down, then timed out: nothing goes.
        let _queued = tools.put_waiting_for_tests(tool_call("call_1"));
        link.send(NodeFrame::ToolCall(tool_call("call_1")));
        tools.give_up_for_tests("call_1");
        assert!(link.loose_sent(), "neither the call nor a cancel of it is queued");

        // Sent, then given up: only its cancel goes.
        let _sent = tools.put_waiting_for_tests(tool_call("call_2"));
        link.send(NodeFrame::ToolCall(tool_call("call_2")));
        assert_eq!(drained(&link, &tools), ["call:call_2"]);
        // Queued again (as a busy retry is) and given up: evicted, cancelled.
        link.send(NodeFrame::ToolCall(tool_call("call_2")));
        tools.give_up_for_tests("call_2");
        assert_eq!(drained(&link, &tools), ["cancel:call_2"]);
    }

    /// A reconnect sends each live call once: from the waiting calls, with
    /// any copy still in the loose frames taken out, and each marked as on
    /// the line. A call given up on is not among them.
    #[test]
    fn a_reconnect_sends_each_waiting_call_once() {
        let (link, tools) = (Link::new(), crate::tools::Tools::open().unwrap());
        let _a = tools.put_waiting_for_tests(tool_call("a"));
        let _b = tools.put_waiting_for_tests(tool_call("b"));
        let _gone = tools.put_waiting_for_tests(tool_call("gone"));
        // Made while the line was down: queued in the loose frames too.
        link.send(NodeFrame::ToolCall(tool_call("a")));
        link.send(NodeFrame::ToolCall(tool_call("gone")));
        link.send(NodeFrame::Unknown);
        tools.give_up_for_tests("gone");
        let mut again: Vec<String> = calls_again(&link, &tools).into_iter().map(|f| f.call).collect();
        again.sort();
        assert_eq!(again, ["a", "b"]);
        assert_eq!(tools.transmitted_for_tests("a"), Some(true));
        assert_eq!(tools.transmitted_for_tests("b"), Some(true));
        assert_eq!(drained(&link, &tools), ["other"], "neither `a` again nor the dead `gone`");
    }

    /// A hub restart: a call that went out on the line the restart closed
    /// is still waited for while no line is up, goes out again first on the
    /// line to the hub that came back, and its answer there reaches the
    /// harness, with no error in between.
    #[tokio::test]
    async fn a_call_on_the_line_a_restart_closed_is_answered_after_the_welcome() {
        let (link, tools) = (Link::new(), crate::tools::Tools::open().unwrap());
        let mut answered = tools.put_waiting_for_tests(tool_call("mid"));
        // The line before the restart: the call goes out on it.
        let line = tools.line_opening();
        line.welcomed();
        link.send(NodeFrame::ToolCall(tool_call("mid")));
        assert_eq!(drained(&link, &tools), ["call:mid"]);
        assert_eq!(tools.transmitted_for_tests("mid"), Some(true));
        // The hub restarts: the line is down, the call still waits.
        drop(line);
        assert_eq!(tools.link_phase(), crate::tools::LinkPhase::Disconnected);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(tools.is_waiting("mid"), "a call is not given up on for a line that went down");
        assert!(answered.try_recv().is_err(), "nothing told the harness meanwhile");
        // The hub back: the call goes again first, once.
        let line = tools.line_opening();
        line.welcomed();
        let again: Vec<String> = calls_again(&link, &tools).into_iter().map(|f| f.call).collect();
        assert_eq!(again, ["mid"]);
        assert!(link.loose_sent());
        // Its answer from the hub that came back reaches the harness.
        tools.answer_for_tests(pill_proto::wire::ToolResult { id: String::new(), call: "mid".into(), thread: thread(1), content: "done".into(), error: None, images: Vec::new() });
        let result = answered.await.expect("the harness has its answer");
        assert_eq!((result.content.as_str(), result.error), ("done", None));
        assert!(!tools.is_waiting("mid"));
    }

    /// The hub's welcome names a thread it holds no piece of at 0
    /// (`pill-hub`'s `Transcripts::have`): one this node had pieces of
    /// acknowledged (the hub put back to before its first) has them all
    /// waiting again, from the first, in order; one with none here is a
    /// no-op.
    #[test]
    fn a_welcome_at_0_sends_a_thread_again_from_its_first_piece() {
        use pill_proto::IdGen;
        let dir = std::env::temp_dir().join(format!("pill-node-welcome-0-{}", uuid::Uuid::new_v4()));
        let store = crate::store::Store::open(&dir.join("node.sqlite3")).unwrap();
        let mut ids = IdGen::new();
        let row = |thread: ThreadId| crate::store::ThreadRow {
            thread,
            chat: uuid::Uuid::new_v4().to_string(),
            title: "A thread".into(),
            harness: "p".into(),
            model: None,
            folder: "/tmp".into(),
            parent: None,
            token: None,
            merge: "{}".into(),
            quiet_after_ms: None,
            created_at: 1,
            ask_before: pill_proto::wire::AskBefore::Nothing,
            effort: None,
            run_auth: None,
        };
        let (a, b): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        store.add_thread(&row(a.clone())).unwrap();
        store.add_thread(&row(b.clone())).unwrap();
        let pieces: Vec<(u64, i64, String)> = (1..=3).map(|seq| (seq, seq as i64, format!("a{seq}"))).collect();
        store.append(&a, &pieces, &[], &[], &[], "{}").unwrap();
        store.ack_at(&a, 3, 1_000).unwrap();
        assert!(store.kept_after(0, 10).unwrap().is_empty(), "all three acknowledged");

        let welcomed = store.welcome(&[(a.clone(), 0), (b.clone(), 0)], 2_000).unwrap();
        assert_eq!(welcomed.rolled_back.len(), 1, "{:?}", welcomed.rolled_back);
        let back = &welcomed.rolled_back[0];
        assert_eq!((&back.thread, back.hub_has, back.acked_was, back.replayed, back.missing.len()), (&a, 0, 3, 3, 0));
        let frames: Vec<String> = store.kept_after(0, 10).unwrap().into_iter().map(|(_, _, frame)| frame).collect();
        assert_eq!(frames, ["a1", "a2", "a3"], "every piece again, from the first, in order");

        // The same welcome again changes nothing; nor does it for `b`.
        assert!(store.welcome(&[(a.clone(), 0), (b, 0)], 2_100).unwrap().rolled_back.is_empty());
        assert_eq!(store.kept_after(0, 10).unwrap().len(), 3);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A rollback that changed nothing is said once a run for the same
    /// marks; one that sends something again, or new marks, each time.
    #[test]
    fn a_rollback_that_changed_nothing_is_said_once_a_run() {
        let mut ids = pill_proto::IdGen::new();
        let (a, b): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let back = |thread: &ThreadId, hub_has: u64, replayed: u64| crate::store::RolledBack {
            thread: thread.clone(),
            hub_has,
            acked_was: 5,
            replayed,
            pending: 0,
            missing: vec![(hub_has + replayed + 1, 5)],
        };
        let noted = RolledBackNoted::default();
        assert_eq!(note_rolled_back(&[back(&a, 1, 0), back(&b, 1, 0)], None, None, &noted), 2);
        assert_eq!(note_rolled_back(&[back(&a, 1, 0), back(&b, 1, 0)], None, None, &noted), 0, "every reconnect after: not again");
        assert_eq!(note_rolled_back(&[back(&a, 3, 0)], Some(60_000), Some(("r1", 5_000)), &noted), 1, "the hub holds more: said");
        assert_eq!(note_rolled_back(&[back(&a, 1, 2), back(&a, 1, 2)], None, None, &noted), 2, "sent again: said each time");
        assert_eq!(note_rolled_back(&[back(&a, 1, 0)], None, None, &RolledBackNoted::default()), 1, "a new run says it again");
    }

    /// The cause said of a hub holding less than it acknowledged: a recent
    /// restore its welcome names, whatever the hub holds; else a thread it
    /// holds none of is forgotten (or never kept), and one it holds some of
    /// lost written pieces. A restore said long ago is no cause.
    #[test]
    fn a_rollback_is_put_down_to_a_restore_only_when_the_welcome_names_a_recent_one() {
        use pill_proto::wire::{HubRestored, HUB_RESTORE_RECENT_MS};
        let mut ids = pill_proto::IdGen::new();
        let thread: ThreadId = ids.id(1);
        let back = |hub_has: u64| crate::store::RolledBack { thread: thread.clone(), hub_has, acked_was: 5, replayed: 0, pending: 0, missing: vec![] };
        assert!(rollback_cause(&back(0), true).contains("watchdog put its databases back"));
        assert!(rollback_cause(&back(3), true).contains("watchdog put its databases back"));
        assert!(rollback_cause(&back(0), false).contains("forgotten or never kept"));
        assert!(rollback_cause(&back(3), false).contains("lost pieces it had written"));
        let restore = HubRestored { id: "r1".into(), at: 1_000, copy_at: 400 };
        assert_eq!(restore.recent_at(1_000 + 60_000), Some(60_000));
        assert_eq!(restore.recent_at(500), Some(0), "a clock behind the hub's: just now");
        assert_eq!(restore.recent_at(1_000 + HUB_RESTORE_RECENT_MS), None, "a day on: no cause");
    }

    /// A hub that closes the line before its welcome, saying it restarts,
    /// is heard as on a welcomed line: the reason reaches the caller.
    #[tokio::test]
    async fn a_close_before_the_welcome_says_why() {
        use tokio_tungstenite::tungstenite::protocol::{CloseFrame, frame::coding::CloseCode};
        let (stream, progress) = Tracked::new(tokio::io::empty());
        drop(stream);
        let frames: Vec<Result<Message, tokio_tungstenite::tungstenite::Error>> = vec![Ok(Message::Close(Some(CloseFrame { code: CloseCode::Policy, reason: HUB_RESTARTING.into() })))];
        let mut stream = futures::stream::iter(frames);
        let err = recv_welcome(&mut stream, &progress, Duration::from_secs(1), Duration::from_secs(2)).await.expect_err("closed");
        let closed = err.downcast_ref::<ClosedBeforeWelcome>().expect("the reason is kept");
        assert_eq!(closed.reason, HUB_RESTARTING);
        assert!(closed.to_string().starts_with("the hub closed before answering the hello"), "{closed}");
        let link = Link::new();
        heard_close(&link, &closed.reason);
        assert!(link.hub_restarting.load(Ordering::Acquire), "dialled again soon");
    }

    /// After a hub says it restarts, it is dialled again within moments:
    /// waits from [`RESTART_FIRST_WAIT`], never past [`RESTART_LONGEST_WAIT`];
    /// otherwise the backoff is as it was.
    #[test]
    fn a_hub_that_restarts_is_dialled_again_quickly() {
        let mut wait = RESTART_FIRST_WAIT;
        let mut waits = vec![wait];
        for _ in 0..5 {
            wait = next_wait(wait, true);
            waits.push(wait);
        }
        assert_eq!(waits.iter().map(Duration::as_millis).collect::<Vec<_>>(), [200, 400, 500, 500, 500, 500]);
        assert!(jittered(RESTART_FIRST_WAIT, 1.0) <= Duration::from_millis(250));
        let mut wait = FIRST_WAIT;
        for _ in 0..10 {
            wait = next_wait(wait, false);
        }
        assert_eq!(wait, LONGEST_WAIT);
        assert_eq!(HUB_RESTARTING, "the hub is restarting");
        assert_eq!(HUB_STOPPING, "the hub is stopping");
    }

    // --- bulk frames, bounded turns and the writer's priorities -----------

    fn piece(id: &str, bytes: usize) -> NodeFrame {
        NodeFrame::FilePiece(pill_proto::wire::FilePiece { id: id.into(), base64: Some("A".repeat(bytes)), length: bytes as u64, ..Default::default() })
    }

    fn bulk_ids(frames: &[NodeFrame]) -> Vec<String> {
        frames
            .iter()
            .map(|frame| match frame {
                NodeFrame::FilePiece(p) => p.id.clone(),
                NodeFrame::SearchFound(s) => s.id.clone(),
                NodeFrame::SessionPage(p) => p.id.clone(),
                NodeFrame::FolderPage(p) => p.id.clone(),
                NodeFrame::FilesFound(f) => f.id.clone(),
                NodeFrame::RecentFilesPage(p) => p.id.clone(),
                NodeFrame::VolumesPage(p) => p.id.clone(),
                NodeFrame::Changes(c) => c.id.clone(),
                other => panic!("not a bulk frame: {other:?}"),
            })
            .collect()
    }

    /// Pieces of files and pages of listings never go to the loose frames
    /// (a graceful restart never waits on them); a small read goes ahead of
    /// queued pieces of a megabyte, and those still have a turn after
    /// [`BULK_SMALL_BURST`] turns of small ones; a search's batches keep
    /// their order however large; the lane is bounded.
    #[test]
    fn bulk_frames_bypass_loose_and_small_preempts_large_without_starvation() {
        use pill_proto::wire::{ChangesFrame, FileMatch, FilesFound, FolderPage, RecentFilesPage, SearchEnd, SearchFound, SessionPage, VolumesPage};
        let link = Link::new();
        for n in 0..3 {
            link.send(piece(&format!("big-{n}"), 1024 * 1024));
        }
        link.send(NodeFrame::FolderPage(FolderPage { id: "folder".into(), ..Default::default() }));
        link.send(NodeFrame::SessionPage(SessionPage { id: "session".into(), ..Default::default() }));
        link.send(NodeFrame::FilesFound(FilesFound { id: "found".into(), ..Default::default() }));
        link.send(NodeFrame::RecentFilesPage(RecentFilesPage { id: "recent".into(), ..Default::default() }));
        link.send(NodeFrame::VolumesPage(VolumesPage { id: "volumes".into(), ..Default::default() }));
        link.send(NodeFrame::Changes(ChangesFrame { id: "changes".into(), thread: thread(1), branch: None, files: Vec::new(), additions: 0, deletions: 0, truncated: false, not_git: None, error: None }));
        // A search's batch far past the small bound, then its small last one.
        let many = (0..400).map(|n| FileMatch { path: format!("src/{n}.rs"), line: Some(1), column: None, text: Some("x".repeat(400)), ..FileMatch::default() }).collect();
        link.send(NodeFrame::SearchFound(SearchFound { id: "search".into(), matches: many, end: None }));
        link.send(NodeFrame::SearchFound(SearchFound { id: "search".into(), matches: Vec::new(), end: Some(SearchEnd::default()) }));
        assert!(link.loose_sent(), "no bulk frame is a loose frame");
        assert!(!link.has_urgent(&None), "bulk frames are never urgent");
        for n in 0..100 {
            link.send(piece(&format!("small-{n}"), 1024));
        }
        assert_eq!(link.bulk.lock().unwrap().len(), 3 + 8 + 100);

        let mut turns = Vec::new();
        let mut search_ends = Vec::new();
        loop {
            let (frames, left) = link.take_bulk(BULK_TURN_BYTES);
            assert!(!frames.is_empty());
            search_ends.extend(frames.iter().filter_map(|f| if let NodeFrame::SearchFound(s) = f { Some(s.end.is_some()) } else { None }));
            assert!(frames.len() <= BULK_SMALL_TURN);
            turns.push(bulk_ids(&frames));
            if !left {
                break;
            }
        }
        let large_turns: Vec<usize> = turns.iter().enumerate().filter(|(_, ids)| ids.iter().any(|id| id.starts_with("big-"))).map(|(n, _)| n).collect();
        assert_eq!(large_turns.len(), 3, "each piece of a megabyte goes alone: {turns:?}");
        for &n in &large_turns {
            assert_eq!(turns[n].len(), 1, "at most one large frame a turn");
        }
        assert_eq!(large_turns[0], BULK_SMALL_BURST, "small reads go first, then a large one has its turn: {turns:?}");
        assert!(large_turns.windows(2).all(|w| w[1] - w[0] <= BULK_SMALL_BURST + 1), "never starved: {large_turns:?}");
        let all: Vec<String> = turns.concat();
        assert_eq!(all.len(), 111);
        let bigs: Vec<&String> = all.iter().filter(|id| id.starts_with("big-")).collect();
        assert_eq!(bigs, ["big-0", "big-1", "big-2"]);
        assert_eq!(search_ends, [false, true], "a search's last batch never overtakes a large one before it");
        // The first turn starts with the small replies, in their order.
        assert_eq!(&turns[0][..6], ["folder", "session", "found", "recent", "volumes", "changes"]);
        // With no small frame waiting, a large one goes each turn.
        for n in 0..2 {
            link.send(piece(&format!("alone-{n}"), 512 * 1024));
        }
        let (frames, left) = link.take_bulk(BULK_TURN_BYTES);
        assert_eq!((bulk_ids(&frames), left), (vec!["alone-0".to_owned()], true));

        // Bounded: the oldest goes past the limit.
        let mut lines = BulkLines::default();
        let now = std::time::Instant::now();
        for n in 0..BULK_LIMIT + 5 {
            put(&mut lines, piece(&format!("p-{n}"), 8), now);
        }
        assert_eq!(lines.len(), BULK_LIMIT);
        let (frames, _) = lines.take(BULK_TURN_BYTES, now);
        assert_eq!(bulk_ids(&frames)[0], "p-5");
    }

    fn put(lines: &mut BulkLines, frame: NodeFrame, at: std::time::Instant) {
        let size = bulk_bytes(&frame);
        lines.put(frame, size, at);
    }

    /// A member's interactive read (`files-*`) of a few hundred KiB, as an
    /// Ask's image read in pieces of a megabyte, goes ahead of a sandbox's
    /// pull of megabyte pieces; the pull still has its turn after
    /// [`BULK_SMALL_BURST`] turns. Any other piece past [`BULK_SMALL_MAX`],
    /// and a `files-*` one past [`BULK_INTERACTIVE_MAX`], stays large.
    #[test]
    fn interactive_files_piece_overtakes_large_pull() {
        let now = std::time::Instant::now();
        let mut lines = BulkLines::default();
        for n in 0..3 {
            put(&mut lines, piece(&format!("sandbox-pull-{n}"), 1024 * 1024), now);
        }
        put(&mut lines, piece("files-abc-1", 300 * 1024), now);
        let (frames, left) = lines.take(BULK_TURN_BYTES, now);
        assert_eq!((bulk_ids(&frames), left), (vec!["files-abc-1".to_owned()], true), "the image first");

        // A run of images: a pull's piece still has its turn.
        for n in 0..8 {
            put(&mut lines, piece(&format!("files-abc-{}", n + 2), 300 * 1024), now);
        }
        let mut turns = Vec::new();
        loop {
            let (frames, left) = lines.take(BULK_TURN_BYTES, now);
            turns.push(bulk_ids(&frames));
            if !left {
                break;
            }
        }
        let first_pull = turns.iter().position(|ids| ids.iter().any(|id| id.starts_with("sandbox-pull-"))).expect("a pull's turn");
        assert!(first_pull < BULK_SMALL_BURST, "never starved: {turns:?}");
        assert_eq!(turns.concat().len(), 11);

        // What stays large: a pull's piece of the same size, and an
        // interactive one past a megabyte.
        let mut lines = BulkLines::default();
        put(&mut lines, piece("sandbox-pull-9", 300 * 1024), now);
        put(&mut lines, piece("files-abc-99", BULK_INTERACTIVE_MAX + 1), now);
        put(&mut lines, piece("files-abc-100", BULK_INTERACTIVE_MAX), now);
        assert_eq!((lines.small.len(), lines.large.len()), (1, 2));
        let (frames, _) = lines.take(BULK_TURN_BYTES, now);
        assert_eq!(bulk_ids(&frames), ["files-abc-100"]);
    }

    /// The usual first piece of a read (64 KiB, the hub's and the node's
    /// default), as text with its path or as base64, is small by the bytes
    /// it holds though larger than that on the line, so it goes ahead of
    /// pieces of a megabyte a job's pull has queued.
    #[test]
    fn a_64_kib_read_is_small_and_goes_ahead_of_queued_megabyte_pulls() {
        use pill_proto::wire::FilePiece;
        let link = Link::new();
        for n in 0..3 {
            // 1 MiB, as base64 on the line.
            let pull = FilePiece { id: format!("pull-{n}"), path: "/tmp/pack.tgz".into(), base64: Some("A".repeat(1_398_104)), length: 1024 * 1024, ..Default::default() };
            link.send(NodeFrame::FilePiece(pull));
        }
        let path = "/Users/rowan/project/src/main.rs".to_owned();
        let text = NodeFrame::FilePiece(FilePiece { id: "read-text".into(), path: path.clone(), text: Some("x".repeat(64 * 1024)), length: 64 * 1024, size: 200_000, ..Default::default() });
        let binary = NodeFrame::FilePiece(FilePiece { id: "read-binary".into(), path, base64: Some("A".repeat(87_384)), length: 64 * 1024, size: 200_000, ..Default::default() });
        assert!(bulk_bytes(&text) > BULK_SMALL_MAX && bulk_bytes(&binary) > BULK_SMALL_MAX, "both are larger than that on the line");
        link.send(text);
        link.send(binary);
        assert_eq!(link.bulk.lock().unwrap().small.len(), 2, "both reads are small");
        let mut order = Vec::new();
        loop {
            let (frames, left) = link.take_bulk(BULK_TURN_BYTES);
            order.push(bulk_ids(&frames));
            if !left {
                break;
            }
        }
        assert_eq!(order, [vec!["read-text"], vec!["read-binary"], vec!["pull-0"], vec!["pull-1"], vec!["pull-2"]], "the reads go first, each turn within its budget");
    }

    /// A bulk frame past [`BULK_TTL`] is let go unsent, from either tier:
    /// fresh ones behind it still go, an empty turn is never said to leave
    /// frames waiting, and expired small ones never count toward the small
    /// burst that holds a fresh large one back.
    #[test]
    fn expired_bulk_frames_are_dropped_and_fresh_ones_still_go() {
        let t0 = std::time::Instant::now();
        let later = t0 + BULK_TTL + Duration::from_secs(1);
        let mut lines = BulkLines::default();
        for n in 0..20 {
            put(&mut lines, piece(&format!("old-small-{n}"), 1024), t0);
        }
        put(&mut lines, piece("old-large", 512 * 1024), t0);
        put(&mut lines, piece("fresh-small", 1024), later);
        put(&mut lines, piece("fresh-large", 512 * 1024), later);
        // Within the bound nothing is let go.
        let (frames, left) = lines.take(BULK_TURN_BYTES, t0 + BULK_TTL);
        assert_eq!((frames.len(), left), (BULK_SMALL_TURN, true));
        let now = later + Duration::from_millis(1);
        let (frames, left) = lines.take(BULK_TURN_BYTES, now);
        assert_eq!((bulk_ids(&frames), left), (vec!["fresh-small".to_owned()], true), "the old ones are gone");
        let (frames, left) = lines.take(BULK_TURN_BYTES, now);
        assert_eq!((bulk_ids(&frames), left), (vec!["fresh-large".to_owned()], false));
        assert_eq!(lines.len(), 0);

        // Only expired small frames ahead of a fresh large one: it goes at
        // once, and the streak is not bumped.
        let mut lines = BulkLines::default();
        for n in 0..(BULK_SMALL_TURN * BULK_SMALL_BURST * 2) {
            put(&mut lines, piece(&format!("old-{n}"), 1024), t0);
        }
        put(&mut lines, piece("fresh-large", 512 * 1024), later);
        let (frames, left) = lines.take(BULK_TURN_BYTES, now);
        assert_eq!((bulk_ids(&frames), left), (vec!["fresh-large".to_owned()], false));
        assert_eq!(lines.small_streak, 0);

        // Everything expired: an empty turn, nothing left.
        let mut lines = BulkLines::default();
        put(&mut lines, piece("old-small", 1024), t0);
        put(&mut lines, piece("old-large", 512 * 1024), t0);
        assert_eq!(lines.take(BULK_TURN_BYTES, now), (Vec::new(), false));
    }

    /// The loose frames go a turn at a time, oldest first.
    #[test]
    fn take_loose_is_bounded_per_turn() {
        let (link, tools) = (Link::new(), crate::tools::Tools::open().unwrap());
        for n in 0..(LOOSE_TURN * 2 + 3) {
            link.send(NodeFrame::Applied(pill_proto::wire::Applied { id: format!("a-{n}"), ok: true, error: None, stopped: false, rotated: false }));
        }
        let ids = |frames: &[NodeFrame]| frames.iter().map(|f| if let NodeFrame::Applied(a) = f { a.id.clone() } else { panic!() }).collect::<Vec<_>>();
        let (first, left) = link.take_loose(LOOSE_TURN, &tools);
        assert_eq!((first.len(), left), (LOOSE_TURN, true));
        assert_eq!(ids(&first)[0], "a-0");
        assert!(link.has_urgent(&None), "loose frames left are urgent");
        let (second, left) = link.take_loose(LOOSE_TURN, &tools);
        assert_eq!((second.len(), left), (LOOSE_TURN, true));
        assert_eq!(ids(&second)[0], format!("a-{LOOSE_TURN}"));
        let (third, left) = link.take_loose(LOOSE_TURN, &tools);
        assert_eq!((third.len(), left), (3, false));
        assert!(link.loose_sent() && !link.has_urgent(&None));
    }

    fn applied_of(id: &str, bytes: usize) -> NodeFrame {
        NodeFrame::Applied(pill_proto::wire::Applied { id: id.into(), ok: false, error: Some("x".repeat(bytes)), stopped: false, rotated: false })
    }

    /// A turn of loose frames is held to its bytes as well as its count:
    /// large frames go a few a turn, one always goes however large, and
    /// what is left is still said to wait (and is urgent).
    #[test]
    fn loose_frames_are_bounded_by_bytes_per_turn() {
        let (link, tools) = (Link::new(), crate::tools::Tools::open().unwrap());
        const BIG: usize = 100 * 1024;
        for n in 0..10 {
            link.send(applied_of(&format!("big-{n}"), BIG));
        }
        let (first, left) = link.take_loose_text(LOOSE_TURN, LOOSE_TURN_BYTES, &tools).unwrap();
        let bytes: usize = first.iter().map(String::len).sum();
        assert_eq!(first.len(), LOOSE_TURN_BYTES.div_ceil(BIG + 64).max(1), "{bytes} bytes in {} frames", first.len());
        assert!(bytes < LOOSE_TURN_BYTES + BIG + 1024, "at most one frame past the budget: {bytes}");
        assert!(left && link.has_urgent(&None), "the rest still wait, and are urgent");
        assert!(first[0].contains("big-0"), "oldest first");
        // A single frame larger than a whole turn still goes, alone.
        let link = Link::new();
        link.send(applied_of("huge", 4 * LOOSE_TURN_BYTES));
        link.send(applied_of("after", 8));
        let (one, left) = link.take_loose_text(LOOSE_TURN, LOOSE_TURN_BYTES, &tools).unwrap();
        assert_eq!((one.len(), left), (1, true));
        assert!(one[0].contains("huge"));
        let (next, left) = link.take_loose_text(LOOSE_TURN, LOOSE_TURN_BYTES, &tools).unwrap();
        assert_eq!((next.len(), left), (1, false));
        // Small frames are still held to the count.
        let link = Link::new();
        for n in 0..(LOOSE_TURN + 5) {
            link.send(applied_of(&format!("s-{n}"), 8));
        }
        let (turn, left) = link.take_loose_text(LOOSE_TURN, LOOSE_TURN_BYTES, &tools).unwrap();
        assert_eq!((turn.len(), left), (LOOSE_TURN, true));
    }

    /// The gateway tunnel's frames are held to a turn's bytes the same way,
    /// one always going however large.
    #[test]
    fn gateway_frames_are_bounded_by_bytes_per_turn() {
        const BIG: usize = 200 * 1024;
        let (tx, mut rx) = mpsc::channel(64);
        for n in 0..6 {
            tx.try_send(applied_of(&format!("gw-{n}"), BIG)).unwrap();
        }
        let first = take_gateway_text(&mut rx, GATEWAY_TURN, GATEWAY_TURN_BYTES).unwrap();
        assert_eq!(first.len(), GATEWAY_TURN_BYTES.div_ceil(BIG + 64), "{} frames", first.len());
        assert!(!rx.is_empty(), "the rest wait for the next turn");
        assert!(first[0].contains("gw-0"));
        let (tx, mut rx) = mpsc::channel(4);
        tx.try_send(applied_of("huge", 4 * GATEWAY_TURN_BYTES)).unwrap();
        tx.try_send(applied_of("next", 8)).unwrap();
        assert_eq!(take_gateway_text(&mut rx, GATEWAY_TURN, GATEWAY_TURN_BYTES).unwrap().len(), 1, "one always goes");
        assert_eq!(take_gateway_text(&mut rx, GATEWAY_TURN, GATEWAY_TURN_BYTES).unwrap().len(), 1);
        assert!(take_gateway_text(&mut rx, GATEWAY_TURN, GATEWAY_TURN_BYTES).unwrap().is_empty());
        // Small frames are held to the count.
        let (tx, mut rx) = mpsc::channel(GATEWAY_TURN * 2);
        for n in 0..(GATEWAY_TURN + 3) {
            tx.try_send(applied_of(&format!("g-{n}"), 8)).unwrap();
        }
        assert_eq!(take_gateway_text(&mut rx, GATEWAY_TURN, GATEWAY_TURN_BYTES).unwrap().len(), GATEWAY_TURN);
    }

    /// Bulk frames let go past [`BULK_TTL`] are counted, with the age of
    /// the oldest, and the tally is taken (for the log) by the link's take,
    /// once; nothing is counted while every frame is within its time.
    #[test]
    fn expired_bulk_frames_are_counted_for_the_log() {
        let t0 = std::time::Instant::now();
        let mut lines = BulkLines::default();
        for n in 0..3 {
            let frame = piece(&format!("files-old-{n}"), 1024);
            let size = bulk_bytes(&frame);
            lines.put(frame, size, t0);
        }
        let frame = piece("sandbox-pull-old", 512 * 1024);
        let size = bulk_bytes(&frame);
        lines.put(frame, size, t0 + Duration::from_secs(1));
        assert_eq!(lines.expire(t0 + BULK_TTL), (0, Duration::ZERO), "within its time nothing goes");
        assert!(lines.expired.is_none());
        let later = t0 + BULK_TTL + Duration::from_secs(5);
        assert_eq!(lines.expire(later), (4, BULK_TTL + Duration::from_secs(5)));
        assert_eq!(lines.expired, Some((4, BULK_TTL + Duration::from_secs(5))));
        assert_eq!(lines.len(), 0);

        // Through the link: the tally is taken with the turn, and only once.
        // Times only ever after `t0`: never one before a machine's start.
        let link = Link::new();
        let t0 = std::time::Instant::now();
        {
            let mut bulk = link.bulk.lock().unwrap();
            for (id, at) in [("files-stale", t0), ("files-fresh", t0 + BULK_TTL)] {
                let frame = piece(id, 1024);
                let size = bulk_bytes(&frame);
                bulk.put(frame, size, at);
            }
        }
        let now = t0 + BULK_TTL + Duration::from_secs(1);
        let (taken, left) = link.take_bulk_kept_at(BULK_TURN_BYTES, now);
        assert_eq!(taken.len(), 1, "only the fresh one goes");
        assert!(matches!(&taken[0].frame, NodeFrame::FilePiece(p) if p.id == "files-fresh"));
        assert!(!left);
        assert!(link.bulk.lock().unwrap().expired.is_none(), "the tally was taken for the log");
        // It was said at once, the first time: nothing is left to say.
        assert_eq!(link.expire_log.lock().unwrap().dropped, 0);
    }

    /// Frames let go are said in the log at once the first time, then at
    /// most once a window, each saying with every frame let go since the
    /// last and the oldest of them.
    #[test]
    fn expired_bulk_frames_are_said_at_most_once_a_window() {
        let link = Link::new();
        let t0 = std::time::Instant::now();
        let s = Duration::from_secs;
        assert_eq!(link.note_expired(2, s(31), t0), Some((2, s(31))), "said at once the first time");
        assert_eq!(link.note_expired(3, s(40), t0 + s(1)), None);
        assert_eq!(link.note_expired(1, s(35), t0 + BULK_EXPIRE_WARN_EVERY - s(1)), None);
        assert_eq!(link.note_expired(4, s(32), t0 + BULK_EXPIRE_WARN_EVERY), Some((8, s(40))), "everything since, the oldest of it");
        assert_eq!(link.note_expired(1, s(31), t0 + BULK_EXPIRE_WARN_EVERY + s(1)), None);
        assert_eq!(link.note_expired(1, s(33), t0 + 2 * BULK_EXPIRE_WARN_EVERY + s(1)), Some((2, s(33))));
    }

    /// The writer's ring of lanes that are not urgent goes round in order.
    #[test]
    fn the_lanes_not_urgent_take_turns_in_a_ring() {
        let mut lane = NonUrgentLane::Entries;
        let mut seen = Vec::new();
        for _ in 0..(2 * NonUrgentLane::COUNT) {
            seen.push(lane);
            lane = lane.next();
        }
        use NonUrgentLane::*;
        assert_eq!(seen, [Entries, JobsAndRoutines, Bulk, Bundles, Entries, JobsAndRoutines, Bulk, Bundles]);
    }

    /// Every order about files is taken by the reader beside the line of
    /// orders; nothing else is.
    #[test]
    fn every_order_about_files_is_taken_beside_the_orders() {
        use pill_proto::wire as w;
        let files = [
            HubFrame::ListFolder(w::ListFolder::default()),
            HubFrame::ReadFile(w::ReadFile::default()),
            HubFrame::SearchFiles(w::SearchFiles::default()),
            HubFrame::StopSearch(w::StopSearch::default()),
            HubFrame::ListVolumes(w::ListVolumes::default()),
            HubFrame::FindFiles(w::FindFiles::default()),
            HubFrame::RecentFiles(w::RecentFiles::default()),
            HubFrame::RevealFile(w::RevealFile::default()),
        ];
        for frame in &files {
            assert!(taken_beside_orders(frame), "{frame:?}");
        }
        assert!(!taken_beside_orders(&HubFrame::Ack(w::Ack { thread: thread(1), seq: 1 })));
        assert!(!taken_beside_orders(&HubFrame::Unknown));
    }

    /// States go in the order they were said, a dirty one is urgent.
    #[test]
    fn take_states_returns_chronological_order() {
        let link = Link::new();
        for (n, at) in [(1u8, 30i64), (2, 10), (3, 20), (4, 5)] {
            link.state(StateFrame { thread: thread(n), state: LiveState::Warm, at, last_seq: 0, holds_work: false, holds_background: false });
        }
        assert!(link.has_urgent(&None));
        let ats: Vec<i64> = link.take_states(false).iter().map(|frame| frame.at).collect();
        assert_eq!(ats, [5, 10, 20, 30]);
        assert!(!link.has_urgent(&None));
        let ats: Vec<i64> = link.take_states(true).iter().map(|frame| frame.at).collect();
        assert_eq!(ats, [5, 10, 20, 30]);
    }

    /// A writer whose line makes no room gives the line up within its time
    /// ([`pump_within`], [`beat_once`]), however fresh what it hears from
    /// the hub; one whose line still moves, however slowly, or whose hub
    /// says it is busy, goes on up to its cap ([`until_stalled`]); and an
    /// idle writer flushes the pong to a hub's ping at once.
    mod write_timeout_tests {
        use super::*;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio_tungstenite::WebSocketStream;
        use tokio_tungstenite::tungstenite::protocol::Role;

        /// The write timeout these writers run under.
        const QUICK: Duration = Duration::from_millis(150);

        /// What a writer reads beside the line, in a folder of its own.
        struct Bench {
            link: Arc<Link>,
            store: Arc<crate::store::Store>,
            _dir: TempDir,
        }

        impl Bench {
            fn new() -> Bench {
                let dir = std::env::temp_dir().join(format!("pill-link-write-timeout-{}", uuid::Uuid::new_v4()));
                let store = Arc::new(crate::store::Store::open(&dir.join("node.sqlite3")).unwrap());
                let link = Arc::new(Link::new());
                link.connected_at.store(now_ms(), Ordering::Release);
                Bench { link, store, _dir: TempDir(dir) }
            }

            /// The writer over `sink`, beating every `beat`, each batch of
            /// its writes timed by `write_timeout` over `progress`.
            fn pump<S>(&self, mut sink: Sink<S>, heard: Arc<Heard>, reader: tokio::task::JoinHandle<ReaderEnd>, beat: Duration, write_timeout: Duration, progress: StreamProgress) -> tokio::task::JoinHandle<anyhow::Result<()>>
            where
                S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
            {
                let (link, store) = (self.link.clone(), self.store.clone());
                tokio::spawn(async move {
                    let (_rows_tx, rows_rx) = mpsc::channel(1);
                    let asks = crate::ask::Jobs::default();
                    let tools = crate::tools::Tools::open().unwrap();
                    let kept_after: SpoolRead = {
                        let store = store.clone();
                        Arc::new(move |after: i64, limit: usize| store.kept_after(after, limit))
                    };
                    let ends = Ends { link: &link, store: &store, kept_after, asks: &asks, tools: &tools, beat, progress };
                    let lines = Lines { rows: rows_rx, gateway: None, tunnel: None, stop: None };
                    let mut reader = ReaderHandle::new(reader);
                    pump_within(&ends, &mut sink, &heard, &mut reader, lines, write_timeout).await
                })
            }
        }

        /// The session's reader, as [`over`]'s: anything heard keeps the
        /// hub heard, and a ping wakes the writer to flush its pong (a busy
        /// one noted in `progress`, [`heard_ping`]). With `stop_at_ping` it
        /// reads nothing past a ping, so tungstenite's own flush on the next
        /// read never comes: only the writer can send the pong. It never
        /// ends, so the writer never sees the hub gone.
        fn reader<S>(mut stream: futures::stream::SplitStream<WebSocketStream<S>>, link: Arc<Link>, heard: Arc<Heard>, progress: StreamProgress, stop_at_ping: bool) -> tokio::task::JoinHandle<ReaderEnd>
        where
            S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
        {
            tokio::spawn(async move {
                while let Some(Ok(message)) = stream.next().await {
                    heard.mark(&progress);
                    if let Message::Ping(payload) = &message {
                        heard_ping(&link, &progress, payload);
                        if stop_at_ping {
                            break;
                        }
                    }
                }
                std::future::pending::<ReaderEnd>().await
            })
        }

        fn timed_out(ended: anyhow::Result<()>) -> String {
            let err = ended.expect_err("the writer gives the line up with an error");
            assert!(err.to_string().contains("timed out"), "{err}");
            err.to_string()
        }

        /// A node's end of an in-memory line, counted.
        type NodeEnd = Tracked<tokio::io::DuplexStream>;
        /// What the node's reader reads off it.
        type NodeStream = futures::stream::SplitStream<WebSocketStream<NodeEnd>>;

        /// A node's end of an in-memory line of `buffer` bytes each way,
        /// counted ([`Tracked`]), split; and the hub's end, as a WebSocket.
        async fn tracked_line(buffer: usize) -> (Sink<NodeEnd>, NodeStream, StreamProgress, WebSocketStream<tokio::io::DuplexStream>) {
            let (node_end, hub_end) = tokio::io::duplex(buffer);
            let (node_end, progress) = Tracked::new(node_end);
            let node_ws = WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
            let hub_ws = WebSocketStream::from_raw_socket(hub_end, Role::Server, None).await;
            let (sink, stream) = node_ws.split();
            (sink, stream, progress, hub_ws)
        }

        /// The live incident: the node's side of the line wedged (its send
        /// queue full, nothing taken), while the hub's frames and pings go
        /// on arriving, so the hub stays heard. The writer, stuck in a
        /// flush, gives the line up within its time all the same.
        #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        async fn stalled_writer_times_out_during_pump_flush_even_while_hub_keeps_sending() {
            let bench = Bench::new();
            let (sink, stream, progress, mut hub_ws) = tracked_line(4 * 1024).await;
            let heard = Arc::new(Heard::new(&progress));
            let reader = reader(stream, bench.link.clone(), heard.clone(), progress.clone(), false);
            // The hub reads nothing, and goes on sending: frames and pings.
            let talking = tokio::spawn(async move {
                for n in 0u64.. {
                    let message = if n % 2 == 0 { Message::Text(r#"{"frame":"not_a_frame_this_node_knows"}"#.into()) } else { Message::Ping(Vec::new()) };
                    if hub_ws.send(message).await.is_err() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            });
            for n in 0..8 {
                bench.link.send(piece(&format!("big-{n}"), 64 * 1024));
            }
            let began = std::time::Instant::now();
            let writer = bench.pump(sink, heard.clone(), reader, Duration::from_secs(30), QUICK, progress.clone());
            let ended = tokio::time::timeout(Duration::from_secs(1), writer).await.expect("the wedged writer gives the line up in time").unwrap();
            let said = timed_out(ended);
            assert!(began.elapsed() < Duration::from_secs(1), "{:?}: {said}", began.elapsed());
            // All the while the hub was heard: only the write could tell.
            let quiet = now_ms() - heard.get().wall_ms;
            assert!(quiet < 1_500, "the hub was heard {quiet} ms before");
            assert_eq!(progress.busy_seq(), 0, "an empty ping never says the hub is busy");
            talking.abort();
        }

        /// The watchdog's word that the line is wedged ends an idle writer
        /// at once, its line open and the hub silent, so the node dials
        /// again ([`LinkLiveness::force_reconnect`]).
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_forced_reconnect_ends_an_idle_writer_at_once() {
            let bench = Bench::new();
            let (sink, stream, progress, _hub_ws) = tracked_line(64 * 1024).await;
            let heard = Arc::new(Heard::new(&progress));
            let reader = reader(stream, bench.link.clone(), heard.clone(), progress.clone(), false);
            let before = bench.link.liveness.progress_ms();
            let writer = bench.pump(sink, heard.clone(), reader, Duration::from_secs(30), Duration::from_secs(30), progress.clone());
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(!writer.is_finished(), "idle, it waits");
            bench.link.liveness.force_reconnect();
            let ended = tokio::time::timeout(Duration::from_secs(2), writer).await.expect("the writer ends at once").unwrap();
            assert!(ended.unwrap_err().to_string().contains("torn down"));
            bench.link.liveness.note();
            assert!(bench.link.liveness.progress_ms() >= before);
        }

        /// A session asked to stop (taken over by a newer one) lets its
        /// hold on the gateway tunnel go before it sends its close: on a
        /// wedged line, where the close waits up to two seconds for room,
        /// the tunnel already waits for the next session and a harness's
        /// request in flight on this one has ended, `502` "dropped".
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_stop_lets_the_gateway_tunnel_go_before_its_close_is_sent() {
            let bench = Bench::new();
            // Its other end held open and never read: full, so the close waits.
            let (mut sink, stream, progress, _hub_ws) = tracked_line(1024).await;
            timed_out(send_within(&mut sink, Message::Text("f".repeat(64 * 1024)), &progress, QUICK).await);
            let heard = Arc::new(Heard::new(&progress));
            let reader = reader(stream, bench.link.clone(), heard.clone(), progress.clone(), false);

            let tunnel = crate::gateway_tunnel::GatewayTunnel::start().await.unwrap();
            let (gateway_tx, gateway_rx) = mpsc::channel(crate::gateway_tunnel::SEND_QUEUE);
            let generation = tunnel.attach(gateway_tx);
            // A harness's request, handed to this session.
            let addr = tunnel.local_addr();
            let harness = tokio::spawn(async move {
                let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
                stream.write_all(b"GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await.unwrap();
                let mut out = Vec::new();
                let _ = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut out)).await;
                String::from_utf8_lossy(&out).into_owned()
            });
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while gateway_rx.is_empty() {
                assert!(std::time::Instant::now() < deadline, "the request never reached the session");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert!(tunnel.connected());
            assert_eq!(tunnel.in_flight(), 1);

            // Asked to stop before its first turn: the close is the first thing it writes.
            let (stop, stop_rx) = watch::channel(false);
            stop.send(true).unwrap();
            let writer = {
                let (link, store, tunnel) = (bench.link.clone(), bench.store.clone(), tunnel.clone());
                tokio::spawn(async move {
                    let (_rows_tx, rows_rx) = mpsc::channel(1);
                    let asks = crate::ask::Jobs::default();
                    let tools = crate::tools::Tools::open().unwrap();
                    let kept_after: SpoolRead = {
                        let store = store.clone();
                        Arc::new(move |after: i64, limit: usize| store.kept_after(after, limit))
                    };
                    let ends = Ends { link: &link, store: &store, kept_after, asks: &asks, tools: &tools, beat: Duration::from_secs(30), progress };
                    let lines = Lines { rows: rows_rx, gateway: Some(gateway_rx), tunnel: Some(TunnelAttached(tunnel, generation)), stop: Some(stop_rx) };
                    let mut reader = ReaderHandle::new(reader);
                    pump_within(&ends, &mut sink, &heard, &mut reader, lines, Duration::from_secs(30)).await
                })
            };
            let began = std::time::Instant::now();
            while tunnel.connected() {
                assert!(began.elapsed() < Duration::from_secs(1), "the tunnel was not let go at the stop");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert!(!writer.is_finished(), "let go while the close still waits for room on the line ({:?})", began.elapsed());
            let answer = tokio::time::timeout(Duration::from_secs(5), harness).await.expect("the request ends with its session").unwrap();
            assert!(answer.starts_with("HTTP/1.1 502 "), "{answer}");
            assert!(answer.contains("the sandbox's connection to its hub dropped"), "{answer}");
            assert_eq!(tunnel.in_flight(), 0);
            let ended = tokio::time::timeout(Duration::from_secs(5), writer).await.expect("the writer ends once its close is given up").unwrap();
            ended.unwrap();
            assert!(began.elapsed() >= Duration::from_secs(1), "the close waited for room on the line: {:?}", began.elapsed());
        }

        /// A line whose writes can be shut from outside: once shut, nothing
        /// more is taken, as on a wedged line, while its reads go on.
        struct Gate<S> {
            inner: S,
            shut: Arc<AtomicBool>,
        }

        impl<S: tokio::io::AsyncRead + Unpin> tokio::io::AsyncRead for Gate<S> {
            fn poll_read(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
                std::pin::Pin::new(&mut self.get_mut().inner).poll_read(cx, buf)
            }
        }

        impl<S: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for Gate<S> {
            fn poll_write(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
                let this = self.get_mut();
                // Shut for good: nothing wakes a write it holds up.
                if this.shut.load(Ordering::Acquire) {
                    return std::task::Poll::Pending;
                }
                std::pin::Pin::new(&mut this.inner).poll_write(cx, buf)
            }

            fn poll_flush(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
                let this = self.get_mut();
                if this.shut.load(Ordering::Acquire) {
                    return std::task::Poll::Pending;
                }
                std::pin::Pin::new(&mut this.inner).poll_flush(cx)
            }

            fn poll_shutdown(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
                std::pin::Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
            }
        }

        /// A session asked to stop while it waits idle (in its `select!`,
        /// nothing to send) lets its hold on the gateway tunnel go before
        /// it sends its close, as one stopped before its first turn does:
        /// on a line wedged meanwhile, the tunnel already waits for the
        /// next session and a harness's request in flight on this one has
        /// ended, `502` "dropped", while the close still waits for room.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_stop_while_idle_lets_the_gateway_tunnel_go_before_its_close_is_sent() {
            let bench = Bench::new();
            // Open at first, for the writer's first heartbeat; shut once it waits idle.
            let (node_end, hub_end) = tokio::io::duplex(64 * 1024);
            let shut = Arc::new(AtomicBool::new(false));
            let (node_end, progress) = Tracked::new(Gate { inner: node_end, shut: shut.clone() });
            let node_ws = WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
            let mut hub_ws = WebSocketStream::from_raw_socket(hub_end, Role::Server, None).await;
            let (mut sink, stream) = node_ws.split();
            let heard = Arc::new(Heard::new(&progress));
            let reader = reader(stream, bench.link.clone(), heard.clone(), progress.clone(), false);

            let tunnel = crate::gateway_tunnel::GatewayTunnel::start().await.unwrap();
            let (gateway_tx, mut gateway_rx) = mpsc::channel(crate::gateway_tunnel::SEND_QUEUE);
            let generation = tunnel.attach(gateway_tx);
            // A harness's request, handed to this session.
            let addr = tunnel.local_addr();
            let harness = tokio::spawn(async move {
                let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
                stream.write_all(b"GET /v1/models HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await.unwrap();
                let mut out = Vec::new();
                let _ = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut out)).await;
                String::from_utf8_lossy(&out).into_owned()
            });
            // Taken off the session's queue as if already sent: the request
            // stays in flight, and the writer has nothing of it to write.
            let frame = tokio::time::timeout(Duration::from_secs(5), gateway_rx.recv()).await.expect("the request never reached the session");
            assert!(matches!(frame, Some(NodeFrame::GatewayHttpReq(_))), "not a request: {frame:?}");
            assert!(gateway_rx.is_empty());
            assert!(tunnel.connected());
            assert_eq!(tunnel.in_flight(), 1);

            let (stop, stop_rx) = watch::channel(false);
            let writer = {
                let (link, store, tunnel) = (bench.link.clone(), bench.store.clone(), tunnel.clone());
                tokio::spawn(async move {
                    let (_rows_tx, rows_rx) = mpsc::channel(1);
                    let asks = crate::ask::Jobs::default();
                    let tools = crate::tools::Tools::open().unwrap();
                    let kept_after: SpoolRead = {
                        let store = store.clone();
                        Arc::new(move |after: i64, limit: usize| store.kept_after(after, limit))
                    };
                    let ends = Ends { link: &link, store: &store, kept_after, asks: &asks, tools: &tools, beat: Duration::from_secs(30), progress };
                    let lines = Lines { rows: rows_rx, gateway: Some(gateway_rx), tunnel: Some(TunnelAttached(tunnel, generation)), stop: Some(stop_rx) };
                    let mut reader = ReaderHandle::new(reader);
                    pump_within(&ends, &mut sink, &heard, &mut reader, lines, Duration::from_secs(30)).await
                })
            };
            // Its first turn's heartbeat (a frame, then a ping) reaches the hub.
            tokio::time::timeout(Duration::from_secs(5), async {
                while let Some(message) = hub_ws.next().await {
                    if matches!(message.unwrap(), Message::Ping(_)) {
                        break;
                    }
                }
            })
            .await
            .expect("the first heartbeat never came");
            // Then idle: parked in its wait, the tunnel still held.
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(!writer.is_finished(), "idle, it waits");
            assert!(tunnel.connected());
            assert_eq!(tunnel.in_flight(), 1);
            // The line wedges under the idle writer: its close will wait.
            shut.store(true, Ordering::Release);

            // Asked to stop in its wait: only the wait's stop arm sees it.
            stop.send(true).unwrap();
            let began = std::time::Instant::now();
            while tunnel.connected() {
                assert!(began.elapsed() < Duration::from_secs(1), "the tunnel was not let go at the stop");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert!(!writer.is_finished(), "let go while the close still waits for room on the line ({:?})", began.elapsed());
            let answer = tokio::time::timeout(Duration::from_secs(5), harness).await.expect("the request ends with its session").unwrap();
            assert!(answer.starts_with("HTTP/1.1 502 "), "{answer}");
            assert!(answer.contains("the sandbox's connection to its hub dropped"), "{answer}");
            assert_eq!(tunnel.in_flight(), 0);
            let ended = tokio::time::timeout(Duration::from_secs(5), writer).await.expect("the writer ends once its close is given up").unwrap();
            ended.unwrap();
            assert!(began.elapsed() >= Duration::from_secs(1), "the close waited for room on the line: {:?}", began.elapsed());
            drop(hub_ws);
        }

        /// A heartbeat that finds no room on the line gives the line up
        /// within its time, rather than waiting for ever.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn stalled_writer_times_out_during_beat_once() {
            let bench = Bench::new();
            // Its other end held open and never read.
            let (mut sink, _stream, progress, _hub_ws) = tracked_line(1024).await;
            let filled = send_within(&mut sink, Message::Text("f".repeat(64 * 1024)), &progress, QUICK).await;
            timed_out(filled);

            let asks = crate::ask::Jobs::default();
            let tools = crate::tools::Tools::open().unwrap();
            let kept_after: SpoolRead = {
                let store = bench.store.clone();
                Arc::new(move |after: i64, limit: usize| store.kept_after(after, limit))
            };
            let heard = Heard::new(&progress);
            let ends = Ends { link: &bench.link, store: &bench.store, kept_after, asks: &asks, tools: &tools, beat: Duration::from_secs(30), progress };
            let mut last_kept = 0;
            let began = std::time::Instant::now();
            let beat = tokio::time::timeout(Duration::from_secs(1), beat_once(&ends, &mut sink, &heard, &mut last_kept, QUICK)).await.expect("the heartbeat gives the wedged line up in time");
            let said = timed_out(beat);
            assert!(began.elapsed() < Duration::from_secs(1), "{:?}: {said}", began.elapsed());
        }

        /// Over a real TCP connection whose far end never reads: pieces go
        /// until the kernel's send queue (and the far end's receive queue)
        /// are full, and the writer then gives the line up within its time.
        #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        async fn stalled_writer_times_out_on_wedged_tcp_send_q() {
            let bench = Bench::new();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let (tcp, accepted) = tokio::join!(tokio::net::TcpStream::connect(address), listener.accept());
            let (tcp, progress) = Tracked::new(tcp.unwrap());
            // The hub's end: open, never read.
            let (_hub_end, _) = accepted.unwrap();
            let node_ws = WebSocketStream::from_raw_socket(tcp, Role::Client, None).await;
            let (sink, stream) = node_ws.split();
            let heard = Arc::new(Heard::new(&progress));
            let reader = reader(stream, bench.link.clone(), heard.clone(), progress.clone(), false);
            // The hub counts as heard throughout, as when its frames still
            // arrive: only the write can tell.
            let alive = {
                let (heard, progress) = (heard.clone(), progress.clone());
                tokio::spawn(async move {
                    loop {
                        heard.mark(&progress);
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                })
            };
            // Pieces never stop coming: more than any send queue holds.
            let feeding = Arc::new(AtomicBool::new(true));
            let producer = {
                let (link, feeding) = (bench.link.clone(), feeding.clone());
                tokio::spawn(async move {
                    let mut n = 0u64;
                    while feeding.load(Ordering::Acquire) {
                        while link.bulk.lock().unwrap().len() < 4 {
                            link.send(piece(&format!("tcp-{n}"), 256 * 1024));
                            n += 1;
                        }
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                })
            };
            let began = std::time::Instant::now();
            let writer = bench.pump(sink, heard, reader, Duration::from_secs(30), QUICK, progress.clone());
            let ended = tokio::time::timeout(Duration::from_secs(10), writer).await.expect("the writer on a wedged TCP line gives it up").unwrap();
            let said = timed_out(ended);
            assert!(began.elapsed() < Duration::from_secs(3), "{:?}: {said}", began.elapsed());
            assert!(progress.write_bytes() > 0, "the kernel took the first of it");
            feeding.store(false, Ordering::Release);
            producer.await.unwrap();
            alive.abort();
        }

        /// An idle node (its next heartbeat half a minute off) answers the
        /// hub's ping at once: the reader wakes the writer, which flushes
        /// the pong tungstenite queued, though nothing else goes.
        #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        async fn idle_node_flushes_pong_promptly_on_hub_ping() {
            let bench = Bench::new();
            let (sink, stream, progress, mut hub_ws) = tracked_line(64 * 1024).await;
            let heard = Arc::new(Heard::new(&progress));
            let reader = reader(stream, bench.link.clone(), heard.clone(), progress.clone(), true);
            let writer = bench.pump(sink, heard, reader, Duration::from_secs(30), WRITE_TIMEOUT, progress);
            // Its first heartbeat goes at once; then it is idle.
            let first = tokio::time::timeout(Duration::from_secs(2), hub_ws.next()).await.expect("the first heartbeat").unwrap().unwrap();
            assert!(matches!(&first, Message::Text(text) if text.contains("heartbeat")), "{first:?}");
            tokio::time::sleep(Duration::from_millis(100)).await;

            let probe = b"is this node there".to_vec();
            let began = std::time::Instant::now();
            hub_ws.send(Message::Ping(probe.clone())).await.unwrap();
            let pong = tokio::time::timeout(Duration::from_millis(500), async {
                loop {
                    match hub_ws.next().await {
                        Some(Ok(Message::Pong(data))) => return data,
                        Some(Ok(_)) => continue,
                        other => panic!("the line ended before the pong: {other:?}"),
                    }
                }
            })
            .await
            .expect("the idle node answers the hub's ping at once");
            assert_eq!(pong, probe);
            assert!(began.elapsed() < Duration::from_millis(500), "{:?}", began.elapsed());
            assert!(!writer.is_finished(), "the writer goes on");
            writer.abort();
        }

        /// A large frame over a slow line that still moves (the hub takes
        /// a KiB every half a write timeout) goes whole, long past one
        /// write timeout, and the line is kept.
        #[tokio::test(start_paused = true)]
        async fn slow_progressing_large_write_completes_past_write_timeout() {
            let write_timeout = Duration::from_secs(2);
            let (node_end, mut hub_end) = tokio::io::duplex(1024);
            let (node_end, progress) = Tracked::new(node_end);
            let node_ws = WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
            let (mut sink, _stream) = node_ws.split();
            let hub = tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                loop {
                    tokio::time::sleep(write_timeout / 2).await;
                    if !matches!(hub_end.read(&mut buf).await, Ok(n) if n > 0) {
                        break;
                    }
                }
            });
            let frame = 16 * 1024;
            let began = tokio::time::Instant::now();
            send_within(&mut sink, Message::Text("s".repeat(frame)), &progress, write_timeout).await.expect("a line that moves is never given up");
            let took = began.elapsed();
            assert!(took > write_timeout * 5 / 2, "slow enough to have outlived a fixed timeout: {took:?}");
            assert!(took < write_timeout * MAX_WRITE_MULTIPLIER, "{took:?}");
            assert!(progress.write_bytes() >= frame as u64, "{} bytes", progress.write_bytes());
            hub.abort();
        }

        /// The line takes a burst and then wedges, while the hub goes on
        /// sending empty pings and frames: the writer is given up one write
        /// timeout after the burst, never later, as nothing the hub says
        /// but its busy ping keeps a writer waiting.
        #[tokio::test(start_paused = true)]
        async fn wedged_writer_still_times_out_after_initial_burst_and_empty_pings() {
            let write_timeout = Duration::from_secs(1);
            let bench = Bench::new();
            let (mut sink, stream, progress, hub_ws) = tracked_line(4 * 1024).await;
            let heard = Arc::new(Heard::new(&progress));
            let _reader = reader(stream, bench.link.clone(), heard, progress.clone(), false);
            let (mut hub_sink, _hub_stream) = hub_ws.split();
            let talking = tokio::spawn(async move {
                for n in 0u64.. {
                    let message = if n % 2 == 0 { Message::Ping(Vec::new()) } else { Message::Text(r#"{"frame":"not_a_frame_this_node_knows"}"#.into()) };
                    if hub_sink.send(message).await.is_err() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            });
            let began = tokio::time::Instant::now();
            let said = timed_out(send_within(&mut sink, Message::Text("w".repeat(64 * 1024)), &progress, write_timeout).await);
            let took = began.elapsed();
            assert!(took >= write_timeout && took < write_timeout + write_timeout / 2, "cut a write timeout after the burst, not two: {took:?}: {said}");
            assert!(said.contains("nothing went"), "{said}");
            assert!(progress.write_bytes() > 0, "the burst was taken");
            assert!(progress.read_bytes() > 0, "the hub's pings arrived");
            assert_eq!(progress.busy_seq(), 0, "an empty ping or a frame never says the hub is busy");
            talking.abort();
        }

        /// The hub reads nothing for well past a write timeout, saying it is
        /// busy all the while (its busy ping), then reads on: the writer
        /// waits its turn, and its frame goes whole.
        #[tokio::test(start_paused = true)]
        async fn hub_busy_ping_extends_stalled_writer_until_hub_drains() {
            let write_timeout = Duration::from_secs(1);
            let bench = Bench::new();
            let (mut sink, stream, progress, hub_ws) = tracked_line(4 * 1024).await;
            let heard = Arc::new(Heard::new(&progress));
            let _reader = reader(stream, bench.link.clone(), heard, progress.clone(), false);
            let (mut hub_sink, mut hub_stream) = hub_ws.split();
            let hub = tokio::spawn(async move {
                for _ in 0..6 {
                    tokio::time::sleep(write_timeout / 2).await;
                    hub_sink.send(Message::Ping(pill_proto::wire::BUSY_PING_PAYLOAD.to_vec())).await.unwrap();
                }
                // Caught up: it reads on until the frame.
                while let Some(Ok(message)) = hub_stream.next().await {
                    if let Message::Text(text) = message {
                        return text.len();
                    }
                }
                0
            });
            let frame = 64 * 1024;
            let began = tokio::time::Instant::now();
            send_within(&mut sink, Message::Text("b".repeat(frame)), &progress, write_timeout).await.expect("a writer the hub holds up while busy waits its turn");
            let took = began.elapsed();
            assert!(took > write_timeout * 5 / 2, "{took:?}");
            assert!(progress.busy_seq() >= 5, "{} busy pings", progress.busy_seq());
            assert_eq!(tokio::time::timeout(Duration::from_secs(5), hub).await.unwrap().unwrap(), frame, "the frame arrived whole");
        }

        /// Busy pings keep a writer the hub holds up waiting only while
        /// they come: once they stop it is given up a write timeout after
        /// the last; and pings that never stop hold it no longer than its
        /// cap ([`MAX_WRITE_MULTIPLIER`]).
        #[tokio::test(start_paused = true)]
        async fn hub_busy_ping_stops_or_hits_hard_cap_cuts_writer() {
            let write_timeout = Duration::from_secs(1);
            for pings in [Some(6usize), None] {
                let bench = Bench::new();
                let (mut sink, stream, progress, hub_ws) = tracked_line(4 * 1024).await;
                let heard = Arc::new(Heard::new(&progress));
                let _reader = reader(stream, bench.link.clone(), heard, progress.clone(), false);
                let (mut hub_sink, _hub_stream) = hub_ws.split();
                let hub = tokio::spawn(async move {
                    let mut n = 0;
                    while pings.is_none_or(|pings| n < pings) {
                        tokio::time::sleep(write_timeout / 2).await;
                        if hub_sink.send(Message::Ping(pill_proto::wire::BUSY_PING_PAYLOAD.to_vec())).await.is_err() {
                            break;
                        }
                        n += 1;
                    }
                    std::future::pending::<()>().await;
                });
                let began = tokio::time::Instant::now();
                let said = timed_out(send_within(&mut sink, Message::Text("c".repeat(64 * 1024)), &progress, write_timeout).await);
                let took = began.elapsed();
                match pings {
                    Some(pings) => {
                        let last = write_timeout / 2 * u32::try_from(pings).unwrap();
                        assert!(took >= last + write_timeout && took < last + write_timeout + write_timeout / 2, "cut a write timeout after the last busy ping: {took:?}: {said}");
                        assert!(said.contains("nothing went"), "{said}");
                    }
                    None => {
                        let cap = write_timeout * MAX_WRITE_MULTIPLIER;
                        assert!(took >= cap && took < cap + write_timeout / 2, "cut at the cap: {took:?}: {said}");
                        assert!(said.contains("cap"), "{said}");
                    }
                }
                hub.abort();
            }
        }

        /// A line that trickles a few bytes now and then, each sooner than a
        /// write timeout, never stalls, but is given up at its cap.
        #[tokio::test(start_paused = true)]
        async fn trickle_write_hits_hard_cap() {
            let write_timeout = Duration::from_secs(1);
            let (node_end, mut hub_end) = tokio::io::duplex(64);
            let (node_end, progress) = Tracked::new(node_end);
            let node_ws = WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
            let (mut sink, _stream) = node_ws.split();
            let hub = tokio::spawn(async move {
                let mut buf = [0u8; 8];
                loop {
                    tokio::time::sleep(write_timeout / 2).await;
                    if !matches!(hub_end.read(&mut buf).await, Ok(n) if n > 0) {
                        break;
                    }
                }
            });
            let began = tokio::time::Instant::now();
            let said = timed_out(send_within(&mut sink, Message::Text("t".repeat(64 * 1024)), &progress, write_timeout).await);
            let took = began.elapsed();
            let cap = write_timeout * MAX_WRITE_MULTIPLIER;
            assert!(took >= cap && took < cap + write_timeout / 2, "cut at the cap: {took:?}: {said}");
            assert!(said.contains("cap"), "{said}");
            assert!(progress.write_bytes() > 64, "it trickled on all the while: {} bytes", progress.write_bytes());
            hub.abort();
        }

        /// A node's end of an in-memory line, counted, with its reader
        /// running, and what a writer reads beside it, beating every `beat`.
        /// The hub's end is raw: what is written to it arrives as written.
        struct BeatBench {
            bench: Bench,
            sink: Sink<NodeEnd>,
            progress: StreamProgress,
            heard: Arc<Heard>,
            hub_end: tokio::io::DuplexStream,
            asks: crate::ask::Jobs,
            tools: crate::tools::Tools,
            beat: Duration,
        }

        impl BeatBench {
            async fn new(beat: Duration) -> BeatBench {
                let bench = Bench::new();
                let (node_end, hub_end) = tokio::io::duplex(64 * 1024);
                let (node_end, progress) = Tracked::new(node_end);
                let node_ws = WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
                let (sink, stream) = node_ws.split();
                let heard = Arc::new(Heard::new(&progress));
                let _reader = reader(stream, bench.link.clone(), heard.clone(), progress.clone(), false);
                BeatBench { bench, sink, progress, heard, hub_end, asks: crate::ask::Jobs::default(), tools: crate::tools::Tools::open().unwrap(), beat }
            }

            /// One heartbeat, its writes and its reads timed by `write_timeout`.
            async fn beat(&mut self, write_timeout: Duration) -> anyhow::Result<()> {
                let kept_after: SpoolRead = {
                    let store = self.bench.store.clone();
                    Arc::new(move |after: i64, limit: usize| store.kept_after(after, limit))
                };
                let ends = Ends { link: &self.bench.link, store: &self.bench.store, kept_after, asks: &self.asks, tools: &self.tools, beat: self.beat, progress: self.progress.clone() };
                let mut last_kept = 0;
                beat_once(&ends, &mut self.sink, &self.heard, &mut last_kept, write_timeout).await
            }

            /// The hub sends `bytes` raw, and the reader has read them.
            async fn arrive(&mut self, bytes: &[u8]) {
                self.hub_end.write_all(bytes).await.unwrap();
                tokio::time::sleep(Duration::from_millis(10)).await;
            }

            /// The head of a 3 MiB text frame from the hub, its body to come.
            async fn begin_large_frame(&mut self) {
                let mut head = vec![0x81u8, 127];
                head.extend_from_slice(&(3u64 << 20).to_be_bytes());
                self.arrive(&head).await;
            }

            /// When the hub was last heard, by the wall clock, put back `ms`.
            fn backdate_wall(&self, ms: i64) {
                self.heard.at.lock().unwrap().wall_ms -= ms;
            }
        }

        fn nothing_heard(ended: anyhow::Result<()>) {
            let err = ended.expect_err("the hub counts as silent");
            assert!(err.to_string().contains("nothing heard"), "{err}");
        }

        /// A large frame arriving slowly (its bytes trickling in, no frame
        /// whole for longer than three heartbeats) keeps the hub heard; a
        /// line that brings nothing at all for as long is given up.
        #[tokio::test(start_paused = true)]
        async fn slow_large_frame_download_keeps_beat_once_alive() {
            let beat = Duration::from_secs(1);
            let silence_limit = beat * 3 + Duration::from_secs(2);
            let mut bench = BeatBench::new(beat).await;
            // Not a byte from the hub for longer than the silence: silent.
            tokio::time::sleep(silence_limit + Duration::from_secs(1)).await;
            nothing_heard(bench.beat(WRITE_TIMEOUT).await);

            // A 3 MiB text frame begins, a KiB a beat.
            bench.begin_large_frame().await;
            let began = tokio::time::Instant::now();
            while began.elapsed() <= silence_limit * 2 {
                bench.arrive(&[b'a'; 1024]).await;
                tokio::time::sleep(beat).await;
                bench.beat(WRITE_TIMEOUT).await.expect("a frame still arriving keeps the hub heard");
            }
            assert!(bench.progress.read_bytes() > 8 * 1024, "{} bytes read", bench.progress.read_bytes());
            assert!(bench.heard.get().mono.elapsed() > silence_limit * 2, "no frame was heard whole");

            // The trickle stops: past the silence, the line is given up.
            tokio::time::sleep(silence_limit + Duration::from_secs(1)).await;
            nothing_heard(bench.beat(WRITE_TIMEOUT).await);
        }

        /// The machine slept (the wall clock ran on past the silence, the
        /// monotonic one did not): the line is given up at once, though
        /// bytes arrived just now; awake, the same bytes keep it.
        #[tokio::test(start_paused = true)]
        async fn beat_once_bails_at_once_after_the_machine_slept() {
            let mut bench = BeatBench::new(Duration::from_secs(1)).await;
            bench.begin_large_frame().await;
            bench.arrive(&[b'a'; 100]).await;
            bench.beat(WRITE_TIMEOUT).await.expect("heard just now");
            bench.backdate_wall(60_000);
            nothing_heard(bench.beat(WRITE_TIMEOUT).await);
        }

        /// Bytes already counted when the hub was last heard (the
        /// handshake's, or a frame's taken whole) never count as a frame
        /// arriving; a byte since does.
        #[tokio::test(start_paused = true)]
        async fn beat_once_ignores_bytes_read_before_the_hub_was_last_heard() {
            let mut bench = BeatBench::new(Duration::from_secs(1)).await;
            bench.begin_large_frame().await;
            bench.arrive(&[b'a'; 100]).await;
            bench.heard.mark(&bench.progress);
            tokio::time::sleep(Duration::from_secs(1)).await;
            // Silent past the limit by the wall clock, though not so far
            // past the monotonic one as to say the machine slept.
            bench.backdate_wall(5_500);
            nothing_heard(bench.beat(WRITE_TIMEOUT).await);
            bench.arrive(&[b'a'; 100]).await;
            bench.beat(WRITE_TIMEOUT).await.expect("a byte since the hub was last heard keeps it heard");
        }

        /// A frame that trickles on for longer than one may take
        /// ([`MAX_WRITE_MULTIPLIER`] write timeouts), never whole, is silence.
        #[tokio::test(start_paused = true)]
        async fn beat_once_gives_up_a_trickle_past_the_read_cap() {
            let beat = Duration::from_secs(1);
            let write_timeout = Duration::from_secs(1);
            let read_cap = write_timeout * MAX_WRITE_MULTIPLIER;
            let mut bench = BeatBench::new(beat).await;
            bench.begin_large_frame().await;
            let began = tokio::time::Instant::now();
            let cut = loop {
                bench.arrive(&[b'a'; 100]).await;
                tokio::time::sleep(beat).await;
                if let Err(err) = bench.beat(write_timeout).await {
                    assert!(err.to_string().contains("nothing heard"), "{err}");
                    break began.elapsed();
                }
                assert!(began.elapsed() < read_cap * 2, "never given up");
            };
            assert!(cut > read_cap && cut <= read_cap + beat * 2, "given up at the cap: {cut:?}");
        }

        /// The live case behind the silence check: an upload longer than
        /// three heartbeats holds the writer, and the hub, reading it
        /// slowly, has no frame to answer with. Its keep-alive pings (empty,
        /// as its silent watch sends them while bytes arrive) keep it heard
        /// past the next heartbeat; with none, the line is given up as
        /// silent. (A writer whose line wedges is still given up one write
        /// timeout after its last byte, empty pings or not:
        /// [`wedged_writer_still_times_out_after_initial_burst_and_empty_pings`].)
        #[tokio::test(start_paused = true)]
        async fn slow_upload_with_hub_keepalive_pings_passes_the_next_heartbeat() {
            let beat = Duration::from_secs(1);
            let silence_limit = beat * 3 + Duration::from_secs(2);
            let write_timeout = Duration::from_secs(2);
            for keepalives in [true, false] {
                let bench = Bench::new();
                let (node_end, hub_end) = tokio::io::duplex(1024);
                let (node_end, progress) = Tracked::new(node_end);
                let node_ws = WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
                let (mut sink, stream) = node_ws.split();
                let heard = Arc::new(Heard::new(&progress));
                let _reader = reader(stream, bench.link.clone(), heard.clone(), progress.clone(), false);
                let (mut hub_read, mut hub_write) = tokio::io::split(hub_end);
                // The hub takes a KiB a second, and pings every two.
                let hub = tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    for n in 0u64.. {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        if keepalives && n % 2 == 1 {
                            hub_write.write_all(&[0x89, 0x00]).await.unwrap();
                        }
                        if !matches!(hub_read.read(&mut buf).await, Ok(n) if n > 0) {
                            break;
                        }
                    }
                });
                let began = tokio::time::Instant::now();
                send_within(&mut sink, Message::Text("u".repeat(16 * 1024)), &progress, write_timeout).await.expect("a slow upload that moves goes whole");
                assert!(began.elapsed() > silence_limit * 2, "longer than the silence: {:?}", began.elapsed());

                let asks = crate::ask::Jobs::default();
                let tools = crate::tools::Tools::open().unwrap();
                let kept_after: SpoolRead = {
                    let store = bench.store.clone();
                    Arc::new(move |after: i64, limit: usize| store.kept_after(after, limit))
                };
                let ends = Ends { link: &bench.link, store: &bench.store, kept_after, asks: &asks, tools: &tools, beat, progress: progress.clone() };
                let mut last_kept = 0;
                let next = beat_once(&ends, &mut sink, &heard, &mut last_kept, write_timeout).await;
                if keepalives {
                    next.expect("the hub's keep-alives kept it heard");
                } else {
                    nothing_heard(next);
                }
                hub.abort();
            }
        }

        /// The session's reader as [`over`]'s ends: each message read
        /// until the line ends ([`next_message`]). Nothing wakes the writer
        /// then: it sees the task end ([`ReaderHandle::finished`]).
        fn ending_reader<S>(mut stream: futures::stream::SplitStream<WebSocketStream<S>>, heard: Arc<Heard>, progress: StreamProgress) -> tokio::task::JoinHandle<ReaderEnd>
        where
            S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
        {
            tokio::spawn(async move {
                loop {
                    match next_message(&mut stream).await {
                        Ok(_) => heard.mark(&progress),
                        Err(end) => break end,
                    }
                }
            })
        }

        /// A writer over a line the hub ends with `end`, and the error it
        /// gives the line up with.
        async fn writer_ended_by(end: impl FnOnce(WebSocketStream<tokio::io::DuplexStream>) -> futures::future::BoxFuture<'static, ()>) -> String {
            let bench = Bench::new();
            let (sink, stream, progress, mut hub_ws) = tracked_line(64 * 1024).await;
            let heard = Arc::new(Heard::new(&progress));
            let reader = ending_reader(stream, heard.clone(), progress.clone());
            let writer = bench.pump(sink, heard, reader, Duration::from_secs(30), WRITE_TIMEOUT, progress);
            // Its first heartbeat goes at once; then it is idle.
            let first = tokio::time::timeout(Duration::from_secs(2), hub_ws.next()).await.expect("the first heartbeat").unwrap().unwrap();
            assert!(matches!(&first, Message::Text(text) if text.contains("heartbeat")), "{first:?}");
            end(hub_ws).await;
            let ended = tokio::time::timeout(Duration::from_secs(5), writer).await.expect("the writer sees the hub gone").unwrap();
            ended.expect_err("the writer ends with why").to_string()
        }

        /// A hub that closes the line with a code and a reason: the writer
        /// ends saying both, as the hub said them.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_hub_close_frame_is_said_with_its_code_and_reason() {
            use tokio_tungstenite::tungstenite::protocol::CloseFrame;
            use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
            let answered = Arc::new(AtomicBool::new(false));
            let said = writer_ended_by({
                let answered = answered.clone();
                |mut hub_ws| {
                    Box::pin(async move {
                        let frame = CloseFrame { code: CloseCode::Policy, reason: "the node fell too far behind reading".into() };
                        hub_ws.send(Message::Close(Some(frame))).await.unwrap();
                        // Held open: only the close says the hub went. The
                        // node's answer to it is heard here.
                        tokio::spawn(async move {
                            while let Some(message) = hub_ws.next().await {
                                if matches!(message, Ok(Message::Close(_))) {
                                    answered.store(true, Ordering::SeqCst);
                                }
                            }
                            std::future::pending::<()>().await;
                        });
                    })
                }
            })
            .await;
            assert_eq!(said, "the hub closed the connection (code 1008: the node fell too far behind reading)");
            // The writer flushed the answer to the close before it ended.
            let until = std::time::Instant::now() + Duration::from_secs(2);
            while !answered.load(Ordering::SeqCst) {
                assert!(std::time::Instant::now() < until, "the hub never heard the node answer its close");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }

        /// A close with no code, and a line that ends with no close at
        /// all, are each said for what they are.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_close_without_code_and_a_line_ended_without_close_are_told_apart() {
            let said = writer_ended_by(|mut hub_ws| {
                Box::pin(async move {
                    hub_ws.send(Message::Close(None)).await.unwrap();
                    tokio::spawn(async move {
                        while hub_ws.next().await.is_some() {}
                        std::future::pending::<()>().await;
                    });
                })
            })
            .await;
            assert_eq!(said, "the hub closed the connection (close frame without code)");

            let said = writer_ended_by(|hub_ws| {
                Box::pin(async move {
                    drop(hub_ws);
                })
            })
            .await;
            assert!(said.starts_with("the hub closed the connection"), "{said}");
            assert!(said.contains("stream ended without close frame") || said.contains("writing:"), "{said}");
        }

        /// A reader that panics says nothing as it goes: an idle writer
        /// still ends at once, not at its next heartbeat.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_reader_that_panics_ends_an_idle_writer_at_once() {
            let bench = Bench::new();
            let (sink, _stream, progress, mut hub_ws) = tracked_line(64 * 1024).await;
            let heard = Arc::new(Heard::new(&progress));
            let (fail, failed) = tokio::sync::oneshot::channel::<()>();
            let reader = tokio::spawn(async move {
                let _ = failed.await;
                panic!("a reader's own fault, on purpose");
            });
            let writer = bench.pump(sink, heard, reader, Duration::from_secs(30), WRITE_TIMEOUT, progress);
            let first = tokio::time::timeout(Duration::from_secs(2), hub_ws.next()).await.expect("the first heartbeat").unwrap().unwrap();
            assert!(matches!(&first, Message::Text(text) if text.contains("heartbeat")), "{first:?}");
            fail.send(()).unwrap();
            let ended = tokio::time::timeout(Duration::from_secs(5), writer).await.expect("the writer sees the reader gone").unwrap();
            let said = ended.expect_err("the writer ends with why").to_string();
            assert!(said.contains("the reader stopped"), "{said}");
        }

        /// A line the node cannot read (the hub sent what is no WebSocket
        /// frame): the writer ends with the read error as it was.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_websocket_read_error_is_said_as_it_was() {
            let said = writer_ended_by(|mut hub_ws| {
                Box::pin(async move {
                    // A final frame of a reserved opcode: no frame at all.
                    hub_ws.get_mut().write_all(&[0x83, 0x00]).await.unwrap();
                    tokio::spawn(async move {
                        let _hub_ws = hub_ws;
                        std::future::pending::<()>().await;
                    });
                })
            })
            .await;
            assert!(said.starts_with("the hub connection read error: "), "{said}");
            assert!(said.contains("opcode"), "{said}");
        }

        /// A write that fails as the hub closes says what the hub said once
        /// the reader heard it; one that timed out never waits for it, and a
        /// reader's end is taken once only.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn a_failed_write_says_why_the_hub_went() {
            let closing = || {
                ReaderHandle::new(tokio::spawn(async {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    ReaderEnd::Close { code: Some(1008), reason: "revoked".into() }
                }))
            };
            let mut reader = closing();
            let refused = anyhow::Error::from(tokio_tungstenite::tungstenite::Error::ConnectionClosed);
            let said = with_reader_end(refused, &mut reader).await.to_string();
            assert!(said.starts_with("the hub closed the connection (code 1008: revoked)"), "{said}");
            assert!(said.contains("writing:"), "{said}");
            assert!(reader.is_finished());
            assert_eq!(reader.end().await, None, "taken once only");

            let mut reader = closing();
            let began = std::time::Instant::now();
            let said = with_reader_end(anyhow::anyhow!("writing to the hub timed out"), &mut reader).await.to_string();
            assert_eq!(said, "writing to the hub timed out");
            assert!(began.elapsed() < Duration::from_millis(40), "{:?}", began.elapsed());
            assert!(!reader.is_finished());
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert_eq!(reader.end().await.map(|end| end.into_error().to_string()).as_deref(), Some("the hub closed the connection (code 1008: revoked)"));

            // A reader that ends with no close says nothing more of a write.
            let mut reader = ReaderHandle::new(tokio::spawn(async { ReaderEnd::Eof }));
            tokio::time::sleep(Duration::from_millis(20)).await;
            let refused = anyhow::Error::from(tokio_tungstenite::tungstenite::Error::ConnectionClosed);
            assert_eq!(with_reader_end(refused, &mut reader).await.to_string(), tokio_tungstenite::tungstenite::Error::ConnectionClosed.to_string());
            assert_eq!(ReaderEnd::ReadError("boom".into()).into_error().to_string(), "the hub connection read error: boom");
            assert_eq!(ReaderEnd::OrdersClosed.into_error().to_string(), "the session's orders ended", "the node's own end is never the hub's");
            assert_eq!(ReaderEnd::Close { code: Some(1000), reason: String::new() }.into_error().to_string(), "the hub closed the connection (code 1000)");
        }

        /// A hub that turns the node away before its welcome, with a close
        /// frame: the hello's answer says the close's code and reason.
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn recv_welcome_says_a_close_frame_before_the_welcome() {
            use tokio_tungstenite::tungstenite::protocol::CloseFrame;
            use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
            let (_sink, mut stream, progress, mut hub_ws) = tracked_line(64 * 1024).await;
            hub_ws.send(Message::Close(Some(CloseFrame { code: CloseCode::Policy, reason: "revoked".into() }))).await.unwrap();
            let err = recv_welcome(&mut stream, &progress, WELCOME_TIMEOUT, WRITE_TIMEOUT).await.expect_err("turned away");
            let said = err.to_string();
            assert!(said.starts_with("the hub closed before answering the hello"), "{said}");
            assert!(said.contains("(code 1008: revoked)"), "{said}");
        }

        /// The hub's welcome, however large, is waited for while its bytes
        /// arrive, each sooner than the stall timeout; a hub that sends
        /// nothing is given up at the stall timeout, as before.
        #[tokio::test(start_paused = true)]
        async fn recv_welcome_waits_for_a_large_welcome_arriving_slowly() {
            let stall = WELCOME_TIMEOUT;
            let cap = WRITE_TIMEOUT * MAX_WRITE_MULTIPLIER;
            let welcome = Welcome { wire: WIRE_VERSION, features: (0..200).map(|n| format!("a-feature-of-the-hubs-{n:04}")).collect(), ..Welcome::default() };
            let text = serde_json::to_string(&HubFrame::Welcome(welcome.clone())).unwrap();
            assert!(text.len() > 4 * 1024, "{}", text.len());

            let (node_end, mut hub_end) = tokio::io::duplex(64 * 1024);
            let (node_end, progress) = Tracked::new(node_end);
            let node_ws = WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
            let (_sink, mut stream) = node_ws.split();
            let hub = tokio::spawn(async move {
                let mut frame = vec![0x81u8, 126];
                frame.extend_from_slice(&u16::try_from(text.len()).unwrap().to_be_bytes());
                frame.extend_from_slice(text.as_bytes());
                for piece in frame.chunks(500) {
                    hub_end.write_all(piece).await.unwrap();
                    tokio::time::sleep(stall / 2).await;
                }
                hub_end
            });
            let began = tokio::time::Instant::now();
            let got = recv_welcome(&mut stream, &progress, stall, cap).await.expect("a welcome arriving slowly is waited for");
            assert_eq!(got, welcome);
            assert!(began.elapsed() > stall * 2, "it took longer than the stall timeout: {:?}", began.elapsed());
            drop(hub.await.unwrap());

            // A hub that says nothing.
            let (node_end, _hub_end) = tokio::io::duplex(64 * 1024);
            let (node_end, progress) = Tracked::new(node_end);
            let node_ws = WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
            let (_sink, mut stream) = node_ws.split();
            let began = tokio::time::Instant::now();
            let err = recv_welcome(&mut stream, &progress, stall, cap).await.expect_err("a silent hub is given up");
            assert_eq!(began.elapsed(), stall);
            assert!(err.to_string().contains("did not answer the hello in 10000 ms"), "{err}");
        }

        /// A hub's network address: its scheme says TLS or not and the port
        /// when none is named, an IPv6 host loses its brackets, the request
        /// keeps its path and query, and anything but `ws`/`wss` is refused.
        #[test]
        fn a_hubs_address_is_read_for_its_host_port_and_request() {
            let hub = parse_remote_hub("ws://hub.example/").unwrap();
            assert_eq!((hub.secure, hub.host.as_str(), hub.port), (false, "hub.example", 80));
            let hub = parse_remote_hub("wss://hub.example").unwrap();
            assert_eq!((hub.secure, hub.host.as_str(), hub.port), (true, "hub.example", 443));
            let hub = parse_remote_hub("wss://hub.example:8443/node?key=k&x=1").unwrap();
            assert_eq!((hub.secure, hub.host.as_str(), hub.port), (true, "hub.example", 8443));
            assert_eq!(hub.request.uri().path_and_query().map(|p| p.as_str()), Some("/node?key=k&x=1"));
            assert_eq!(hub.request.uri().to_string(), "wss://hub.example:8443/node?key=k&x=1");
            let hub = parse_remote_hub("ws://[::1]:8080/").unwrap();
            assert_eq!((hub.secure, hub.host.as_str(), hub.port), (false, "::1", 8080));
            let hub = parse_remote_hub("wss://[2001:db8::7]/").unwrap();
            assert_eq!((hub.host.as_str(), hub.port), ("2001:db8::7", 443));
            for refused in ["http://hub.example/", "https://hub.example/", "unix:/run/pill/hub.sock", "hub.example:443"] {
                assert!(parse_remote_hub(refused).is_err(), "{refused}");
            }
        }

        /// Only the hub's busy ping counts as the hub being busy: an empty
        /// probe, or any other payload, never does, and every ping wakes the
        /// writer for its pong.
        #[test]
        fn only_the_busy_ping_says_the_hub_is_busy() {
            let link = Link::new();
            let progress = StreamProgress::new();
            heard_ping(&link, &progress, &[]);
            heard_ping(&link, &progress, b"is this node there");
            assert_eq!(progress.busy_seq(), 0);
            assert!(link.take_pong_pending());
            heard_ping(&link, &progress, pill_proto::wire::BUSY_PING_PAYLOAD);
            assert_eq!(progress.busy_seq(), 1);
            assert!(link.take_pong_pending());
        }
    }

    /// A stand-in hub over an in-memory line that reads slowly, as a busy
    /// Tailscale link: what arrived, in order, by kind and id.
    struct SlowHub {
        link: Arc<Link>,
        store: Arc<crate::store::Store>,
        /// The calls of the hub's tools waiting for it.
        tools: Arc<crate::tools::Tools>,
        arrived: Arc<Mutex<Vec<(String, String)>>>,
        stop: watch::Sender<bool>,
        writer: tokio::task::JoinHandle<anyhow::Result<()>>,
        /// Lets the hub read on past the frame it was told to hold at.
        release: Arc<tokio::sync::Notify>,
        /// The reads of kept pieces that waited their turn for the store
        /// ([`SPOOL_FALLBACK`]): begun, and ended.
        fallback_reads: Arc<std::sync::atomic::AtomicUsize>,
        fallback_ended: Arc<std::sync::atomic::AtomicUsize>,
        /// When each of those reads began and ended, in order.
        fallback_times: Arc<Mutex<FallbackTimes>>,
        /// Set by a test that takes the store again after each such read:
        /// the read gives its rows back only once the store is taken again
        /// ([`FallbackRetake`]), so the writer never finds it free between.
        fallback_retake: Arc<FallbackRetake>,
        _dir: TempDir,
    }

    /// Shown each write of the writer's as it goes ([`SlowHub::start_with`]).
    type OnWrite = Arc<dyn Fn(&Link, &[u8]) + Send + Sync>;

    /// The node's side of a stand-in line, each write shown to `on_write`
    /// with the link before it goes.
    struct Hooked<S> {
        inner: S,
        on_write: Option<(Arc<Link>, OnWrite)>,
    }

    impl<S: tokio::io::AsyncRead + Unpin> tokio::io::AsyncRead for Hooked<S> {
        fn poll_read(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
            std::pin::Pin::new(&mut self.get_mut().inner).poll_read(cx, buf)
        }
    }

    impl<S: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for Hooked<S> {
        fn poll_write(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
            let this = self.get_mut();
            if let Some((link, on_write)) = &this.on_write {
                on_write(link, buf);
            }
            std::pin::Pin::new(&mut this.inner).poll_write(cx, buf)
        }

        fn poll_flush(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
            std::pin::Pin::new(&mut self.get_mut().inner).poll_flush(cx)
        }

        fn poll_shutdown(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
            std::pin::Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
        }
    }

    /// A holder of the store that takes it again after each read that
    /// waited its turn, and the read that waits for that before it gives
    /// its rows back: however the threads are put off on a busy machine,
    /// the writer's own looks never find the store free between.
    #[derive(Default)]
    struct FallbackRetake {
        /// The holder takes the store again after each read.
        on: AtomicBool,
        /// How many times it has; `usize::MAX` once it holds it no more.
        taken: std::sync::atomic::AtomicUsize,
    }

    impl FallbackRetake {
        /// The holder has the store again after `reads` reads.
        fn taken(&self, reads: usize) {
            self.taken.fetch_max(reads, Ordering::SeqCst);
        }

        /// The holder lets the store go for good: no read waits on it.
        fn done(&self) {
            self.taken.store(usize::MAX, Ordering::SeqCst);
        }

        /// In the read: wait for the holder to have the store again.
        fn wait(&self, reads: usize) {
            let began = std::time::Instant::now();
            while self.on.load(Ordering::SeqCst) && self.taken.load(Ordering::SeqCst) < reads && began.elapsed() < Duration::from_secs(10) {
                std::thread::yield_now();
            }
        }
    }

    /// When each read that waited its turn began, and when each ended.
    #[derive(Default)]
    struct FallbackTimes {
        starts: Vec<std::time::Instant>,
        ends: Vec<std::time::Instant>,
    }

    struct TempDir(std::path::PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl SlowHub {
        /// The writer runs over a line of `buffer` bytes whose hub takes
        /// `per_kib` to read each KiB of a frame. With `hold`, the hub stops
        /// reading once that frame (kind, id) arrives, until [`Self::release`].
        async fn start(beat: Duration, buffer: usize, per_kib: Duration, hold: Option<(&'static str, &'static str)>, keep: impl FnOnce(&crate::store::Store)) -> SlowHub {
            Self::start_with(beat, buffer, per_kib, hold, None, None, keep).await
        }

        /// As [`SlowHub::start`], the node's side of the line under `config`:
        /// one that writes each frame as it is fed (no write buffer) holds
        /// the writer up on the very frame the line has no room for. With
        /// `on_write`, each write of the writer's is shown to it, as it goes,
        /// with the link: the node's side then speaks as the server, its
        /// frames unmasked, so what it writes can be read there.
        #[allow(clippy::too_many_arguments)]
        async fn start_with(
            beat: Duration,
            buffer: usize,
            per_kib: Duration,
            hold: Option<(&'static str, &'static str)>,
            config: Option<tokio_tungstenite::tungstenite::protocol::WebSocketConfig>,
            on_write: Option<OnWrite>,
            keep: impl FnOnce(&crate::store::Store),
        ) -> SlowHub {
            use tokio_tungstenite::tungstenite::protocol::Role;
            let dir = std::env::temp_dir().join(format!("pill-link-priority-{}", uuid::Uuid::new_v4()));
            let store = Arc::new(crate::store::Store::open(&dir.join("node.sqlite3")).unwrap());
            keep(&store);
            let link = Arc::new(Link::new());
            link.connected_at.store(now_ms(), Ordering::Release);
            let (node_role, hub_role) = if on_write.is_some() { (Role::Server, Role::Client) } else { (Role::Client, Role::Server) };
            let (node_end, hub_end) = tokio::io::duplex(buffer);
            let node_end = Hooked { inner: node_end, on_write: on_write.map(|on_write| (link.clone(), on_write)) };
            let (node_end, progress) = Tracked::new(node_end);
            let node_ws = tokio_tungstenite::WebSocketStream::from_raw_socket(node_end, node_role, config).await;
            let mut hub_ws = tokio_tungstenite::WebSocketStream::from_raw_socket(hub_end, hub_role, None).await;
            let arrived = Arc::new(Mutex::new(Vec::new()));
            let release = Arc::new(tokio::sync::Notify::new());
            {
                let (arrived, release) = (arrived.clone(), release.clone());
                tokio::spawn(async move {
                    while let Some(Ok(message)) = hub_ws.next().await {
                        let Message::Text(text) = message else { continue };
                        let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                        let kind = value["frame"].as_str().unwrap_or_default().to_owned();
                        let id = value["id"].as_str().map(str::to_owned).or_else(|| value["n"].as_u64().map(|n| n.to_string())).unwrap_or_default();
                        let held = hold.is_some_and(|(k, i)| k == kind && i == id);
                        arrived.lock().unwrap().push((kind, id));
                        if held {
                            release.notified().await;
                        }
                        let kib = u32::try_from(text.len() / 1024).unwrap_or(u32::MAX);
                        if kib > 0 {
                            tokio::time::sleep(per_kib * kib).await;
                        }
                    }
                });
            }
            let heard = Arc::new(Heard::new(&progress));
            let (mut sink, mut stream) = node_ws.split();
            let reader = {
                let (heard, progress) = (heard.clone(), progress.clone());
                tokio::spawn(async move {
                    while let Some(Ok(_)) = stream.next().await {
                        heard.mark(&progress);
                    }
                    std::future::pending::<ReaderEnd>().await
                })
            };
            {
                // The hub is alive throughout: only the writer's order is tested.
                let (heard, progress) = (heard.clone(), progress.clone());
                tokio::spawn(async move {
                    loop {
                        heard.mark(&progress);
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                });
            }
            let (stop, stop_rx) = watch::channel(false);
            let (_rows_tx, rows_rx) = mpsc::channel(1);
            let fallback_reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let fallback_ended = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let fallback_times = Arc::new(Mutex::new(FallbackTimes::default()));
            let fallback_retake = Arc::new(FallbackRetake::default());
            let tools = Arc::new(crate::tools::Tools::open().unwrap());
            let writer = {
                let (link, store, tools) = (link.clone(), store.clone(), tools.clone());
                let (reads, ended, times, retake) = (fallback_reads.clone(), fallback_ended.clone(), fallback_times.clone(), fallback_retake.clone());
                tokio::spawn(async move {
                    let _rows_tx = _rows_tx;
                    let asks = crate::ask::Jobs::default();
                    let kept_after: SpoolRead = {
                        let store = store.clone();
                        Arc::new(move |after: i64, limit: usize| {
                            times.lock().unwrap().starts.push(std::time::Instant::now());
                            reads.fetch_add(1, Ordering::SeqCst);
                            let rows = store.kept_after(after, limit);
                            let read = ended.fetch_add(1, Ordering::SeqCst) + 1;
                            // Ended for the writer once its rows are back.
                            retake.wait(read);
                            times.lock().unwrap().ends.push(std::time::Instant::now());
                            rows
                        })
                    };
                    let ends = Ends { link: &link, store: &store, kept_after, asks: &asks, tools: &tools, beat, progress };
                    let lines = Lines { rows: rows_rx, gateway: None, tunnel: None, stop: Some(stop_rx) };
                    let mut reader = ReaderHandle::new(reader);
                    pump(&ends, &mut sink, &heard, &mut reader, lines).await
                })
            };
            SlowHub { link, store, tools, arrived, stop, writer, release, fallback_reads, fallback_ended, fallback_times, fallback_retake, _dir: TempDir(dir) }
        }

        fn release(&self) {
            self.release.notify_one();
        }

        /// How many reads of kept pieces waited their turn for the store.
        fn fallback_reads(&self) -> usize {
            self.fallback_reads.load(Ordering::SeqCst)
        }

        fn arrived(&self) -> Vec<(String, String)> {
            self.arrived.lock().unwrap().clone()
        }

        fn position(&self, kind: &str, id: &str) -> Option<usize> {
            self.arrived().iter().position(|(k, i)| k == kind && i == id)
        }

        async fn wait_for(&self, what: &str, within: Duration, kind: &str, id: &str) -> (usize, std::time::Duration) {
            let began = std::time::Instant::now();
            loop {
                if let Some(at) = self.position(kind, id) {
                    return (at, began.elapsed());
                }
                assert!(began.elapsed() < within, "{what} did not arrive in {within:?}; arrived: {} frames, last {:?}", self.arrived().len(), self.arrived().last());
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        }

        async fn end(self) {
            self.stop.send(true).unwrap();
            let ended = tokio::time::timeout(Duration::from_secs(10), self.writer).await.expect("the writer ends when asked");
            ended.unwrap().unwrap();
        }
    }

    fn entry_piece(n: u64, bytes: usize) -> (u64, i64, String) {
        (n, now_ms(), serde_json::json!({ "frame": "entry", "n": n, "pad": "e".repeat(bytes) }).to_string())
    }

    /// The hub pulls files piece by piece, the next as soon as it has one,
    /// over a slow line, so pieces never stop coming: a thread's state, an
    /// answer, a kept piece and heartbeats all still arrive promptly, while
    /// pieces go on arriving between them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn write_delivers_state_control_entries_and_heartbeat_during_continuous_file_piece_flood() {
        let hub = SlowHub::start(Duration::from_millis(200), 64 * 1024, Duration::from_millis(1) / 8, None, |_| {}).await;
        let flooding = Arc::new(AtomicBool::new(true));
        let producer = {
            let (link, flooding) = (hub.link.clone(), flooding.clone());
            tokio::spawn(async move {
                let mut n = 0u64;
                while flooding.load(Ordering::Acquire) {
                    while link.bulk.lock().unwrap().len() < 4 {
                        link.send(piece(&format!("pull-{n}"), 256 * 1024));
                        n += 1;
                    }
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
            })
        };
        // The flood is under way.
        hub.wait_for("the first piece", Duration::from_secs(5), "file_piece", "pull-0").await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let before = hub.arrived().len();

        hub.link.state(StateFrame { thread: thread(1), state: LiveState::Running, at: now_ms(), last_seq: 1, holds_work: true, holds_background: false });
        hub.link.send(NodeFrame::Applied(pill_proto::wire::Applied { id: "applied-1".into(), ok: true, error: None, stopped: false, rotated: false }));
        hub.store.append(&thread(1), &[entry_piece(1, 512)], &[], &[], &[], "").unwrap();
        hub.link.wake();
        // Measured once it is kept: the pieces that went while the store was
        // still writing it never had it to wait for them.
        let kept = hub.arrived().len();

        let soon = Duration::from_millis(1_500);
        let (state_at, state_took) = hub.wait_for("the thread's state", soon, "state", "").await;
        let (applied_at, applied_took) = hub.wait_for("the answer", soon, "applied", "applied-1").await;
        let (entry_at, entry_took) = hub.wait_for("the kept piece", soon, "entry", "1").await;
        assert!(state_at > before && applied_at > before && entry_at > before);
        // At most a couple of pieces of a quarter megabyte (in flight on the
        // line) go ahead of them: never the whole flood.
        let pieces_between = |from: usize, at: usize| hub.arrived()[from.min(at)..at].iter().filter(|(k, _)| k == "file_piece").count();
        assert!(pieces_between(before, state_at) <= 4, "state waited behind {} pieces", pieces_between(before, state_at));
        assert!(pieces_between(before, applied_at) <= 4, "answer waited behind {} pieces", pieces_between(before, applied_at));
        assert!(pieces_between(kept, entry_at) <= 5, "kept piece waited behind {} pieces", pieces_between(kept, entry_at));
        assert!(state_took < Duration::from_millis(500) && applied_took < Duration::from_millis(500), "{state_took:?} {applied_took:?} {entry_took:?}");

        // Heartbeats keep their beat while the flood goes on.
        let beats_before = hub.arrived().iter().filter(|(k, _)| k == "heartbeat").count();
        tokio::time::sleep(Duration::from_millis(900)).await;
        let arrived = hub.arrived();
        let beats = arrived.iter().filter(|(k, _)| k == "heartbeat").count() - beats_before;
        assert!(beats >= 3, "{beats} heartbeats in 900 ms at a 200 ms beat");
        let last = state_at.max(applied_at).max(entry_at);
        let pieces_after = arrived[last..].iter().filter(|(k, _)| k == "file_piece").count();
        assert!(pieces_after >= 5, "the flood went on meanwhile: {pieces_after} pieces after");

        flooding.store(false, Ordering::Release);
        producer.await.unwrap();
        hub.end().await;
    }

    /// Urgent frames that never stop coming (a busy machine's loose frames,
    /// a long backlog of them) still let a read's piece the hub waits on
    /// go within [`URGENT_STREAK_MAX`] turns, never behind all of them;
    /// and the urgent ones still flow before and after it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn pump_drains_bulk_under_sustained_urgent_traffic() {
        let hub = SlowHub::start(Duration::from_secs(30), 64 * 1024, Duration::ZERO, None, |_| {}).await;
        let applied = |n: usize| NodeFrame::Applied(pill_proto::wire::Applied { id: format!("applied-{n}"), ok: true, error: None, stopped: false, rotated: false });
        for n in 0..LOOSE_LIMIT {
            hub.link.send(applied(n));
        }
        // A state, said again and again, keeps urgent frames coming too.
        let saying = Arc::new(AtomicBool::new(true));
        let sayer = {
            let (link, saying) = (hub.link.clone(), saying.clone());
            tokio::spawn(async move {
                let mut n = 0u64;
                while saying.load(Ordering::Acquire) {
                    link.state(StateFrame { thread: thread(3), state: LiveState::Running, at: now_ms(), last_seq: n, holds_work: true, holds_background: false });
                    n += 1;
                    tokio::task::yield_now().await;
                }
            })
        };
        hub.link.send(piece("files-abc-1", 300 * 1024));
        // Measured once it is put: what went before then is never counted against it.
        let waiting = hub.link.loose.lock().unwrap().len();
        let (piece_at, took) = hub.wait_for("the read's piece", Duration::from_secs(5), "file_piece", "files-abc-1").await;
        let arrived = hub.arrived();
        let applied_before = arrived[..piece_at].iter().filter(|(k, _)| k == "applied").count();
        // What had gone before the piece was put, and at most the turns of
        // a streak (and the one it was put in) after it.
        let sent_when_put = LOOSE_LIMIT - waiting;
        let ahead = applied_before.saturating_sub(sent_when_put);
        assert!(ahead <= (URGENT_STREAK_MAX + 2) * LOOSE_TURN, "the piece waited behind {ahead} loose frames ({took:?})");
        assert!(applied_before < LOOSE_LIMIT, "not behind every urgent frame");
        // The urgent frames go on after it, every one of them.
        hub.wait_for("the last loose frame", Duration::from_secs(10), "applied", &format!("applied-{}", LOOSE_LIMIT - 1)).await;
        assert!(hub.position("applied", &format!("applied-{}", LOOSE_LIMIT - 1)).unwrap() > piece_at);
        // A second read, while states never stop: it goes as well.
        hub.link.send(piece("files-abc-2", 300 * 1024));
        hub.wait_for("the second read's piece", Duration::from_secs(5), "file_piece", "files-abc-2").await;
        saying.store(false, Ordering::Release);
        sayer.await.unwrap();
        hub.end().await;
    }

    /// A long backlog of kept pieces goes a turn of bytes at a time: a
    /// thread's state said once it began goes before the rest of it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn write_caps_entry_turn_bytes_so_state_preempts_large_spool_backlog() {
        const PIECES: u64 = 40;
        const BYTES: usize = 16 * 1024;
        assert!(PIECES as usize * BYTES > 3 * ENTRY_TURN_BYTES);
        // The hub stops reading once the first piece is in, so the state is
        // said while the writer is still in its first turn, however loaded
        // the machine running the test is.
        let hub = SlowHub::start(Duration::from_secs(30), 64 * 1024, Duration::from_millis(1), Some(("entry", "1")), |store| {
            let pieces: Vec<_> = (1..=PIECES).map(|n| entry_piece(n, BYTES)).collect();
            store.append(&thread(2), &pieces, &[], &[], &[], "").unwrap();
        })
        .await;
        let (first, _) = hub.wait_for("the first kept piece", Duration::from_secs(5), "entry", "1").await;
        hub.link.state(StateFrame { thread: thread(2), state: LiveState::Running, at: now_ms(), last_seq: 1, holds_work: true, holds_background: false });
        hub.release();
        let (state_at, _) = hub.wait_for("the thread's state", Duration::from_secs(5), "state", "").await;
        let (last_at, _) = hub.wait_for("the last kept piece", Duration::from_secs(10), "entry", &PIECES.to_string()).await;
        let arrived = hub.arrived();
        let entries_before = arrived[first..state_at].iter().filter(|(k, _)| k == "entry").count();
        let entries_after = arrived[state_at..=last_at].iter().filter(|(k, _)| k == "entry").count();
        assert_eq!(entries_before + entries_after, PIECES as usize, "every piece arrived once: {arrived:?}");
        assert!(state_at < last_at, "the state went before the backlog was through");
        // Only the turn the writer was in when the state was said: no more.
        let turn = ENTRY_TURN_BYTES / BYTES;
        assert!(entries_before <= turn, "the state waited behind {entries_before} pieces (a turn is {turn})");
        assert!(entries_after >= PIECES as usize - turn, "{entries_after} after");
        hub.end().await;
    }

    /// The node's side of a line that writes each frame as it is fed: the
    /// writer is held up on the very frame the hub has no room for.
    fn unbuffered() -> Option<tokio_tungstenite::tungstenite::protocol::WebSocketConfig> {
        Some(tokio_tungstenite::tungstenite::protocol::WebSocketConfig { write_buffer_size: 0, ..Default::default() })
    }

    /// A thread's state said while a turn of kept pieces is going (the
    /// writer held up by a slow hub) goes right after the piece going:
    /// the rest of the turn waits for it, then goes on, every piece once
    /// and in its order.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_state_said_mid_turn_goes_after_the_kept_piece_going() {
        const PIECES: u64 = 64;
        const BYTES: usize = 4 * 1024;
        let turn = ENTRY_TURN_BYTES / BYTES;
        assert!(turn >= 16, "a turn of many pieces: {turn}");
        let hub = SlowHub::start_with(Duration::from_secs(30), BYTES, Duration::ZERO, Some(("entry", "1")), unbuffered(), None, |store| {
            let pieces: Vec<_> = (1..=PIECES).map(|n| entry_piece(n, BYTES)).collect();
            store.append(&thread(2), &pieces, &[], &[], &[], "").unwrap();
        })
        .await;
        let (first, _) = hub.wait_for("the first kept piece", Duration::from_secs(5), "entry", "1").await;
        hub.link.state(StateFrame { thread: thread(2), state: LiveState::Running, at: now_ms(), last_seq: 1, holds_work: true, holds_background: false });
        hub.release();
        let (state_at, _) = hub.wait_for("the thread's state", Duration::from_secs(5), "state", "").await;
        let (last_at, _) = hub.wait_for("the last kept piece", Duration::from_secs(10), "entry", &PIECES.to_string()).await;
        let arrived = hub.arrived();
        let entries: Vec<String> = arrived.iter().filter(|(k, _)| k == "entry").map(|(_, id)| id.clone()).collect();
        assert_eq!(entries, (1..=PIECES).map(|n| n.to_string()).collect::<Vec<_>>(), "every piece once, in its order");
        let entries_before = arrived[first..state_at].iter().filter(|(k, _)| k == "entry").count();
        // The writer is a few pieces ahead of the hub when it holds (what
        // the line and the hub's read buffer take), never the whole turn.
        assert!(entries_before <= turn / 4, "the state waited behind {entries_before} pieces of a turn of {turn}: {arrived:?}");
        assert!(state_at < last_at);
        hub.end().await;
    }

    /// The same for a turn of small bulk frames (a file read in pieces):
    /// the state goes right after the piece going, the rest of the turn
    /// back where it was and sent next, every piece once and in its order.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_state_said_mid_turn_goes_after_the_bulk_frame_going() {
        const PIECES: usize = BULK_SMALL_TURN;
        // As large as a turn takes all of: few of them ahead of the hub.
        const BYTES: usize = BULK_TURN_BYTES / BULK_SMALL_TURN - 1024;
        let hub = SlowHub::start_with(Duration::from_secs(30), 4 * 1024, Duration::ZERO, Some(("file_piece", "files-r-0")), unbuffered(), None, |_| {}).await;
        {
            // Put at once, so one turn takes them all.
            let mut bulk = hub.link.bulk.lock().unwrap();
            for n in 0..PIECES {
                let frame = piece(&format!("files-r-{n}"), BYTES);
                let size = bulk_bytes(&frame);
                bulk.put(frame, size, std::time::Instant::now());
            }
        }
        hub.link.wake();
        let (first, _) = hub.wait_for("the first piece", Duration::from_secs(5), "file_piece", "files-r-0").await;
        hub.link.state(StateFrame { thread: thread(4), state: LiveState::Running, at: now_ms(), last_seq: 1, holds_work: true, holds_background: false });
        hub.release();
        let (state_at, _) = hub.wait_for("the thread's state", Duration::from_secs(5), "state", "").await;
        let last = format!("files-r-{}", PIECES - 1);
        let (last_at, _) = hub.wait_for("the last piece", Duration::from_secs(10), "file_piece", &last).await;
        let arrived = hub.arrived();
        let pieces: Vec<String> = arrived.iter().filter(|(k, _)| k == "file_piece").map(|(_, id)| id.clone()).collect();
        assert_eq!(pieces, (0..PIECES).map(|n| format!("files-r-{n}")).collect::<Vec<_>>(), "every piece once, in its order");
        let before = arrived[first..state_at].iter().filter(|(k, _)| k == "file_piece").count();
        assert!(before <= PIECES / 2, "the state waited behind {before} pieces of a turn of {PIECES}: {arrived:?}");
        assert!(state_at < last_at);
        hub.end().await;
    }

    /// A piece of a branch's bundle, as the node answers the hub with one.
    fn bundle_piece(id: &str, bytes: usize) -> NodeFrame {
        NodeFrame::GitBundlePiece(pill_proto::wire::GitBundlePiece { id: id.into(), offset: 0, size: bytes as u64, base64: Some("A".repeat(bytes)), error: None })
    }

    /// A call of the hub's tools made while a branch is being published over
    /// a slow line goes right after the piece of its bundle going, ahead of
    /// every piece queued before it; and each piece still goes, in its order.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_tool_call_overtakes_the_pieces_of_a_branchs_bundle() {
        const PIECES: usize = 8;
        let hub = SlowHub::start_with(Duration::from_secs(30), 4 * 1024, Duration::ZERO, Some(("git_bundle_piece", "b-0")), unbuffered(), None, |_| {}).await;
        for n in 0..PIECES {
            hub.link.send(bundle_piece(&format!("b-{n}"), 256 * 1024));
        }
        let (first, _) = hub.wait_for("the first piece", Duration::from_secs(5), "git_bundle_piece", "b-0").await;
        let call = tool_call("call_1");
        let _answer = hub.tools.put_waiting_for_tests(call.clone());
        hub.link.send(NodeFrame::ToolCall(call));
        hub.release();
        let (call_at, _) = hub.wait_for("the call", Duration::from_secs(5), "tool_call", "").await;
        let last = format!("b-{}", PIECES - 1);
        hub.wait_for("the last piece", Duration::from_secs(10), "git_bundle_piece", &last).await;
        let arrived = hub.arrived();
        let pieces: Vec<&str> = arrived.iter().filter(|(k, _)| k == "git_bundle_piece").map(|(_, id)| id.as_str()).collect();
        assert_eq!(pieces, (0..PIECES).map(|n| format!("b-{n}")).collect::<Vec<_>>(), "every piece once, in its order");
        let before = arrived[first..call_at].iter().filter(|(k, _)| k == "git_bundle_piece").count();
        // The one the hub stopped at, and one already given to the line.
        assert!(before <= 2, "the call waited behind {before} pieces: {arrived:?}");
        hub.end().await;
    }

    /// What carries a bundle waits in a lane of its own, neither urgent nor
    /// let go with the reads nobody waits for any longer: the hub waits far
    /// longer for it. An export's small answer goes as any other answer.
    #[test]
    fn a_branchs_bundle_waits_in_its_own_lane_past_the_time_of_a_read() {
        use pill_proto::wire::GitBundleExported;
        let link = Link::new();
        let began = std::time::Instant::now();
        link.send(bundle_piece("b-0", 1024));
        link.send(NodeFrame::GitBundleExported(GitBundleExported { id: "whole".into(), base64: Some("YWJj".into()), ..Default::default() }));
        assert!(link.loose_sent() && !link.has_urgent(&None));
        assert!(link.bulk.lock().unwrap().is_empty());
        let later = began + 2 * BULK_TTL;
        let (piece, left) = link.take_bundle_at(later);
        assert!(matches!(&piece, Some(NodeFrame::GitBundlePiece(p)) if p.id == "b-0") && left, "{piece:?}");
        let (whole, left) = link.take_bundle_at(later);
        assert!(matches!(&whole, Some(NodeFrame::GitBundleExported(e)) if e.id == "whole") && !left, "{whole:?}");
        for small in [GitBundleExported { id: "named".into(), token: Some("gh-a".into()), ..Default::default() }, GitBundleExported { id: "refused".into(), error: Some("no".into()), ..Default::default() }] {
            link.send(NodeFrame::GitBundleExported(small));
        }
        assert_eq!(link.loose.lock().unwrap().len(), 2);
        assert!(link.take_bundle_at(later).0.is_none());
    }

    /// How urgent frames come in a fairness run ([`fairness_run`]).
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum UrgentSaid {
        /// A thread's state said again and again, all the while.
        Throughout,
        /// A state said only as each kept piece goes on the line: never
        /// waiting at the top of a turn, always while pieces are fed.
        WhilePiecesGo,
    }

    /// What a fairness run ([`fairness_run`]) saw.
    struct FairnessRun {
        /// What arrived after the last kept piece written before the bulk
        /// frames and the job's frame were put.
        arrived: Vec<(String, String)>,
        /// How many pieces make a turn.
        turn: usize,
        /// The kept pieces written while they were being put: on a busy
        /// machine the test may be put off between the two, and those may
        /// all have gone ahead of the job's frame without the link's fault.
        put_meanwhile: usize,
    }

    /// A backlog of many turns of kept pieces, more than two turns of small
    /// bulk frames and a job's frame, sent while urgent frames keep coming
    /// (`said`). Kept pieces are counted as the writer writes them, not as
    /// the hub reads them, so a hub or a test put off on a busy machine
    /// never counts against the link pieces it wrote before the job.
    async fn fairness_run(said: UrgentSaid) -> FairnessRun {
        // Enough that the bounds below are well short of the whole backlog.
        let pieces: u64 = match said {
            UrgentSaid::Throughout => 1500,
            UrgentSaid::WhilePiecesGo => 600,
        };
        const BYTES: usize = 2 * 1024;
        const BULK: usize = 2 * BULK_SMALL_TURN + 8;
        // Pieces with longer numbers are a byte or two longer: a turn is
        // counted in the longest of them.
        let piece_len = entry_piece(pieces, BYTES).2.len();
        let turn = ENTRY_TURN_BYTES.div_ceil(piece_len);
        assert!(pieces as usize > 6 * turn, "a backlog of many turns");
        // Kept pieces written so far, counted before each write goes.
        let written = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let on_write: OnWrite = {
            let written = written.clone();
            Arc::new(move |link: &Link, bytes: &[u8]| {
                let tag = br#""frame":"entry""#;
                let entries = bytes.windows(tag.len()).filter(|w| *w == tag).count();
                if entries > 0 {
                    written.fetch_add(entries, Ordering::SeqCst);
                    if said == UrgentSaid::WhilePiecesGo {
                        link.state(StateFrame { thread: thread(9), state: LiveState::Running, at: now_ms(), last_seq: 0, holds_work: true, holds_background: false });
                    }
                }
            })
        };
        let hub = SlowHub::start_with(Duration::from_secs(30), 4 << 20, Duration::ZERO, None, unbuffered(), Some(on_write), |store| {
            let kept: Vec<_> = (1..=pieces).map(|n| entry_piece(n, BYTES)).collect();
            store.append(&thread(2), &kept, &[], &[], &[], "").unwrap();
        })
        .await;
        // Counted from the pieces written before they are put: the turn
        // under way then, and what is written while they are put, are
        // allowed for below.
        let written_before = written.load(Ordering::SeqCst);
        {
            let mut bulk = hub.link.bulk.lock().unwrap();
            for n in 0..BULK {
                let frame = piece(&format!("files-f-{n}"), 1024);
                let size = bulk_bytes(&frame);
                bulk.put(frame, size, std::time::Instant::now());
            }
        }
        hub.link.job(out(&id(1), JobOutKind::Started));
        let put_meanwhile = written.load(Ordering::SeqCst) - written_before;
        let saying = Arc::new(AtomicBool::new(said == UrgentSaid::Throughout));
        let sayer = {
            let (link, saying) = (hub.link.clone(), saying.clone());
            tokio::spawn(async move {
                let mut n = 0u64;
                while saying.load(Ordering::Acquire) {
                    link.state(StateFrame { thread: thread(3), state: LiveState::Running, at: now_ms(), last_seq: n, holds_work: true, holds_background: false });
                    n += 1;
                    tokio::task::yield_now().await;
                }
            })
        };
        let within = Duration::from_secs(30);
        hub.wait_for("the job's frame", within, "job_out", "").await;
        hub.wait_for("the last bulk frame", within, "file_piece", &format!("files-f-{}", BULK - 1)).await;
        hub.wait_for("the last kept piece", within, "entry", &pieces.to_string()).await;
        saying.store(false, Ordering::Release);
        sayer.await.unwrap();
        let arrived = hub.arrived();
        hub.end().await;
        // The hub reads in the order written: after the last piece written
        // before they were put, everything goes after them.
        let from = match written_before.checked_sub(1) {
            None => 0,
            Some(last) => arrived.iter().enumerate().filter(|(_, (k, _))| k == "entry").nth(last).map(|(at, _)| at + 1).expect("every piece written arrives"),
        };
        FairnessRun { arrived: arrived[from..].to_vec(), turn, put_meanwhile }
    }

    /// What a fairness run must show, however urgent frames come: the job's
    /// frame and every bulk frame go within a few turns of kept pieces (a
    /// turn of each kind after at most URGENT_STREAK_MAX urgent turns), not
    /// behind the whole backlog; and a turn of pieces owed after those
    /// urgent turns goes whole, never cut short by what is urgent.
    fn assert_fair(said: UrgentSaid, run: &FairnessRun) {
        let FairnessRun { arrived, turn, put_meanwhile } = run;
        let (arrived, turn) = (arrived.as_slice(), *turn);
        let at = |kind: &str, id: &str| arrived.iter().position(|(k, i)| k == kind && i == id).unwrap_or_else(|| panic!("{said:?}: no {kind} {id}"));
        let pieces_before = |to: usize| arrived[..to].iter().filter(|(k, _)| k == "entry").count();
        let job_at = at("job_out", "");
        let last_bulk = (2 * BULK_SMALL_TURN + 8) - 1;
        let last_bulk_at = at("file_piece", &format!("files-f-{last_bulk}"));
        let last_piece_at = arrived.iter().rposition(|(k, _)| k == "entry").unwrap();
        // One turn may be under way when they are put, and the pieces
        // written while they were put may go first; then a cycle of at
        // most URGENT_STREAK_MAX urgent turns and the turn owed. Said only
        // while pieces go, a turn cut short sends the piece going and at
        // most the one fed just before it (the sink holds one fed frame
        // until the next is fed). Said throughout, a turn may go most of
        // its way before something urgent comes and cuts it short.
        let cycle = match said {
            UrgentSaid::WhilePiecesGo => turn + 2 * (URGENT_STREAK_MAX + 1),
            UrgentSaid::Throughout => (URGENT_STREAK_MAX + 1) * turn,
        };
        let under_way = turn + put_meanwhile;
        assert!(pieces_before(job_at) <= under_way + cycle, "{said:?}: the job's frame waited behind {} pieces (a turn is {turn}, {put_meanwhile} written while put)", pieces_before(job_at));
        // Bulk frames go a turn a cycle: three turns of them.
        assert!(pieces_before(last_bulk_at) <= under_way + 3 * cycle, "{said:?}: the last bulk frame waited behind {} pieces (a turn is {turn}, {put_meanwhile} written while put)", pieces_before(last_bulk_at));
        assert!(last_bulk_at < last_piece_at && job_at < last_piece_at, "{said:?}: not behind the whole backlog");
        let bulk_ids: Vec<&str> = arrived.iter().filter(|(k, _)| k == "file_piece").map(|(_, i)| i.as_str()).collect();
        assert_eq!(bulk_ids.len(), last_bulk + 1, "{said:?}: every bulk frame once");
        // The turn owed goes whole: a run of a turn's pieces, nothing
        // between them.
        let longest = arrived.chunk_by(|a, b| a.0 == b.0).filter(|run| run[0].0 == "entry").map(<[_]>::len).max().unwrap_or(0);
        assert!(longest >= turn, "{said:?}: the longest run of pieces was {longest}, a turn is {turn}");
    }

    /// Urgent frames that never stop (a thread's state said over and over)
    /// beside a long backlog of kept pieces, bulk frames and a job: each
    /// still goes within a cycle of URGENT_STREAK_MAX urgent turns, and the
    /// turn owed to pieces goes whole.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn sustained_urgent_frames_leave_pieces_jobs_and_bulk_their_turns() {
        let run = fairness_run(UrgentSaid::Throughout).await;
        assert_fair(UrgentSaid::Throughout, &run);
    }

    /// Urgent frames said only while kept pieces go: each turn of pieces
    /// gives the line up after its first piece or two, and those turns count
    /// toward URGENT_STREAK_MAX like any started over for urgent frames, so
    /// the job's frame and the bulk frames still go, and the turn owed to
    /// pieces goes whole.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn urgent_frames_said_only_while_pieces_go_leave_jobs_and_bulk_their_turns() {
        let run = fairness_run(UrgentSaid::WhilePiecesGo).await;
        // The pieces did give the line up: many turns cut short.
        let short = run.arrived.chunk_by(|a, b| a.0 == b.0).filter(|run| run[0].0 == "entry" && run.len() <= 2).count();
        assert!(short >= URGENT_STREAK_MAX, "turns of pieces cut short by the states said: {short}");
        assert_fair(UrgentSaid::WhilePiecesGo, &run);
    }

    /// Many agents at once: a long backlog of kept pieces, jobs, a member's
    /// reads (`files-*`) and a sandbox's pull in pieces of 128 KiB, while a
    /// thread's state is said each time a kept piece or a job's frame goes
    /// on the line, so every turn of those is cut short by something urgent.
    /// The lanes still take turns in a ring: a turn of bulk frames for about
    /// every turn of kept pieces (never five of them to one), every read and
    /// every piece of the pull arrives, and a turn of pieces owed after
    /// URGENT_STREAK_MAX urgent ones still goes whole.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn urgent_frames_said_as_pieces_and_jobs_go_leave_bulk_a_turn_in_three() {
        const PIECES: u64 = 1500;
        const BYTES: usize = 2 * 1024;
        const PULLS: usize = 12;
        const READS: usize = 4;
        const JOBS: u8 = 30;
        let piece_len = entry_piece(PIECES, BYTES).2.len();
        let turn = ENTRY_TURN_BYTES.div_ceil(piece_len);
        let says: OnWrite = Arc::new(|link: &Link, written: &[u8]| {
            let said = |tag: &[u8]| written.windows(tag.len()).any(|w| w == tag);
            if said(br#""frame":"entry""#) || said(br#""frame":"job_out""#) {
                link.state(StateFrame { thread: thread(9), state: LiveState::Running, at: now_ms(), last_seq: 0, holds_work: true, holds_background: false });
            }
        });
        let hub = SlowHub::start_with(Duration::from_secs(30), 4 << 20, Duration::ZERO, None, unbuffered(), Some(says), |store| {
            let kept: Vec<_> = (1..=PIECES).map(|n| entry_piece(n, BYTES)).collect();
            store.append(&thread(2), &kept, &[], &[], &[], "").unwrap();
        })
        .await;
        let before = hub.arrived().len();
        {
            let now = std::time::Instant::now();
            let mut bulk = hub.link.bulk.lock().unwrap();
            for n in 0..PULLS {
                let frame = piece(&format!("sandbox-pull-{n}"), BULK_TURN_BYTES);
                let size = bulk_bytes(&frame);
                bulk.put(frame, size, now);
            }
            for n in 0..READS {
                let frame = piece(&format!("files-i-{n}"), 4 * 1024);
                let size = bulk_bytes(&frame);
                bulk.put(frame, size, now);
            }
        }
        for n in 1..=JOBS {
            hub.link.job(out(&id(n), JobOutKind::Started));
        }
        hub.link.wake();
        let within = Duration::from_secs(30);
        let (last_pull_at, took) = hub.wait_for("the pull's last piece", within, "file_piece", &format!("sandbox-pull-{}", PULLS - 1)).await;
        hub.wait_for("the last read", within, "file_piece", &format!("files-i-{}", READS - 1)).await;
        hub.wait_for("a job's frame", within, "job_out", "").await;
        let arrived = hub.arrived()[before..].to_vec();
        let last_pull_at = last_pull_at - before;
        hub.end().await;

        let ids: Vec<&str> = arrived.iter().filter(|(k, _)| k == "file_piece").map(|(_, i)| i.as_str()).collect();
        for n in 0..PULLS {
            assert_eq!(ids.iter().filter(|i| **i == format!("sandbox-pull-{n}")).count(), 1, "piece {n} of the pull arrived once: {ids:?}");
        }
        for n in 0..READS {
            assert_eq!(ids.iter().filter(|i| **i == format!("files-i-{n}")).count(), 1, "read {n} arrived once");
        }
        // A member's reads go ahead of the pull's large pieces.
        let at = |id: &str| arrived.iter().position(|(k, i)| k == "file_piece" && i == id).unwrap();
        assert!(at(&format!("files-i-{}", READS - 1)) < at("sandbox-pull-1"), "the reads waited behind the pull");
        // One bulk turn for the reads, one for each large piece.
        let bulk_turns = PULLS + 1;
        let entry_runs = arrived[..last_pull_at].chunk_by(|a, b| a.0 == b.0).filter(|run| run[0].0 == "entry").count();
        assert!(
            entry_runs <= 2 * bulk_turns + 2,
            "{entry_runs} turns of kept pieces went before the pull's last piece, against {bulk_turns} turns of bulk frames ({took:?})"
        );
        // Kept pieces still had their turns meanwhile, and a whole one.
        assert!(entry_runs >= bulk_turns / 2, "kept pieces kept going: {entry_runs} turns");
        let longest = arrived.chunk_by(|a, b| a.0 == b.0).filter(|run| run[0].0 == "entry").map(<[_]>::len).max().unwrap_or(0);
        assert!(longest >= turn, "the turn owed went whole: the longest run of pieces was {longest}, a turn is {turn}");
    }

    /// Bulk frames taken and put back go first next time, in their order
    /// and tiers, and are let go past their time as when first put.
    #[test]
    fn bulk_frames_put_back_go_first_and_keep_their_time() {
        let mut lines = BulkLines::default();
        let t0 = std::time::Instant::now();
        for n in 0..4 {
            let frame = piece(&format!("files-s-{n}"), 1024);
            let size = bulk_bytes(&frame);
            lines.put(frame, size, t0);
        }
        let (taken, left) = lines.take_kept(BULK_TURN_BYTES, t0);
        assert_eq!(taken.len(), 4);
        assert!(!left);
        let mut taken = taken.into_iter();
        let sent = taken.next().unwrap();
        assert!(matches!(&sent.frame, NodeFrame::FilePiece(p) if p.id == "files-s-0"));
        lines.put_back(taken.collect());
        let id = |frame: &NodeFrame| match frame {
            NodeFrame::FilePiece(p) => p.id.clone(),
            other => panic!("{other:?}"),
        };
        let (again, _) = lines.take(BULK_TURN_BYTES, t0);
        assert_eq!(again.iter().map(id).collect::<Vec<_>>(), ["files-s-1", "files-s-2", "files-s-3"]);
        // Put back, they keep when they were first put.
        for n in 1..4 {
            let frame = piece(&format!("files-s-{n}"), 1024);
            let size = bulk_bytes(&frame);
            lines.put_back(vec![BulkTaken { frame, size, at: t0, small: true }]);
        }
        assert_eq!(lines.take(BULK_TURN_BYTES, t0 + BULK_TTL + Duration::from_secs(1)), (Vec::new(), false));
    }

    /// On a new line every thread's state goes first, flushed onto the line
    /// before the questions and tool calls asked again are even gathered;
    /// then those, contexts, held messages and sources, in that order.
    #[tokio::test]
    async fn catch_up_flushes_every_state_before_helpers_and_calls() {
        use tokio_tungstenite::tungstenite::protocol::Role;
        let link = Link::new();
        link.state(StateFrame { thread: thread(1), state: LiveState::Running, at: 2, last_seq: 4, holds_work: true, holds_background: false });
        link.state(StateFrame { thread: thread(2), state: LiveState::Warm, at: 1, last_seq: 3, holds_work: true, holds_background: false });
        link.context(ContextFrame { thread: thread(1), used: Some(10), limit: Some(100), at: 3 });
        let (node_end, hub_end) = tokio::io::duplex(1 << 20);
        let (node_end, progress) = Tracked::new(node_end);
        let node_ws = tokio_tungstenite::WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
        let mut hub_ws = tokio_tungstenite::WebSocketStream::from_raw_socket(hub_end, Role::Server, None).await;
        let (mut sink, _stream) = node_ws.split();
        let written_when_asked = Arc::new(Mutex::new(Vec::new()));
        let helper: pill_proto::wire::HelperFrame = serde_json::from_value(serde_json::json!({ "thread": thread(5), "parent": thread(1), "at": 1 })).unwrap();
        let call = pill_proto::wire::ToolCallFrame { call: "call-1".into(), thread: thread(1), tool: "channel_send".into(), arguments: serde_json::json!({ "a": "x".repeat(4096) }), at: 1 };
        link.source_state(serde_json::from_value(serde_json::json!({ "source": "s", "state": "ready", "version": 1, "at": 1 })).unwrap());
        catch_up(
            &link,
            &mut sink,
            &WriteBudget::new(&progress, Duration::from_secs(5)),
            || {
                written_when_asked.lock().unwrap().push(progress.write_bytes());
                vec![NodeFrame::Helper(helper.clone())]
            },
            || {
                written_when_asked.lock().unwrap().push(progress.write_bytes());
                vec![call.clone()]
            },
        )
        .await
        .unwrap();
        let mut kinds = Vec::new();
        while kinds.len() < 6 {
            let Some(Ok(Message::Text(text))) = tokio::time::timeout(Duration::from_secs(2), hub_ws.next()).await.unwrap() else { panic!("a frame") };
            let value: serde_json::Value = serde_json::from_str(&text).unwrap();
            let thread = value["thread"].as_str().unwrap_or_default().to_owned();
            kinds.push((value["frame"].as_str().unwrap().to_owned(), thread));
        }
        let wanted = [("state", thread(2)), ("state", thread(1)), ("helper", thread(5)), ("tool_call", thread(1)), ("context", thread(1))];
        let wanted: Vec<(String, String)> = wanted.iter().map(|(k, t)| (k.to_string(), t.to_string())).chain([("source_state".to_owned(), String::new())]).collect();
        assert_eq!(kinds, wanted, "states first, in the order said; then the rest");
        let asked = written_when_asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 2);
        assert!(asked.iter().all(|written| *written > 0), "the states were on the line before the rest was gathered: {asked:?}");
    }

    /// How a source stands goes out once, as last said: what was said of it
    /// while the line was down is never sent after a later word, on the new
    /// line or behind it, and a source forgotten is said nothing more of.
    #[tokio::test]
    async fn only_the_last_word_of_a_source_is_sent_and_none_of_one_forgotten() {
        use tokio_tungstenite::tungstenite::protocol::Role;
        let source = |source: &str, state: &str, version: u64, at: i64| -> SourceStateFrame {
            serde_json::from_value(serde_json::json!({ "source": source, "state": state, "version": version, "at": at })).unwrap()
        };
        let link = Link::new();
        link.source_state(source("s", "indexing", 0, 1));
        link.source_state(source("s", "ready", 3, 2));
        link.source_state(source("gone", "ready", 1, 3));
        link.forget_source_state("gone");
        assert!(link.loose_sent(), "never among the loose frames, which keep every one said");
        assert!(link.has_urgent(&None), "a source's state is urgent");

        let (node_end, hub_end) = tokio::io::duplex(1 << 20);
        let (node_end, progress) = Tracked::new(node_end);
        let node_ws = tokio_tungstenite::WebSocketStream::from_raw_socket(node_end, Role::Client, None).await;
        let mut hub_ws = tokio_tungstenite::WebSocketStream::from_raw_socket(hub_end, Role::Server, None).await;
        let (mut sink, _stream) = node_ws.split();
        catch_up(&link, &mut sink, &WriteBudget::new(&progress, Duration::from_secs(5)), Vec::new, Vec::new).await.unwrap();
        let Some(Ok(Message::Text(first))) = tokio::time::timeout(Duration::from_secs(2), hub_ws.next()).await.unwrap() else { panic!("a frame") };
        let NodeFrame::SourceState(first) = serde_json::from_str(&first).unwrap() else { panic!("a source's state: {first}") };
        assert_eq!(first, source("s", "ready", 3, 2));
        assert!(tokio::time::timeout(Duration::from_millis(100), hub_ws.next()).await.is_err(), "nothing else was on the line");

        // What the writer looks at next holds none of it either.
        assert!(!link.has_urgent(&None));
        assert_eq!(link.take_source_states(false), []);
        link.source_state(source("s", "indexing", 3, 4));
        link.source_state(source("s", "ready", 4, 5));
        assert_eq!(link.take_source_states(false), [source("s", "ready", 4, 5)]);
        // The next connection is told it again, and nothing of one forgotten.
        assert_eq!(link.take_source_states(true), [source("s", "ready", 4, 5)]);
        link.forget_source_state("s");
        assert_eq!(link.take_source_states(true), []);
    }

    /// A source said while the line stands goes out with the urgent frames.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sources_state_is_sent_while_the_line_stands() {
        let hub = SlowHub::start(Duration::from_secs(30), 64 * 1024, Duration::ZERO, None, |_| {}).await;
        hub.link.source_state(serde_json::from_value(serde_json::json!({ "source": "s", "state": "ready", "version": 1, "at": 1 })).unwrap());
        hub.wait_for("the source's state", Duration::from_secs(5), "source_state", "").await;
    }

    /// The store's file is held by someone else throughout: a job's frames,
    /// a file's piece and heartbeats still go at once; a piece kept
    /// meanwhile is read once the file is free, by the writer itself.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn write_sends_jobs_pieces_and_heartbeats_while_the_store_is_busy() {
        let hub = SlowHub::start(Duration::from_millis(100), 64 * 1024, Duration::ZERO, None, |_| {}).await;
        hub.wait_for("the first heartbeat", Duration::from_secs(5), "heartbeat", "").await;
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let holder = {
            let store = hub.store.clone();
            std::thread::spawn(move || {
                let db = store.hold_db_for_test();
                // A piece kept by a writer that holds the file still.
                let (_, at, frame) = entry_piece(1, 64);
                db.execute("INSERT INTO spool (thread, seq, at, frame) VALUES (?1, 1, ?2, ?3)", rusqlite::params![thread(3).as_str(), at, frame]).unwrap();
                store.spool_written_for_test();
                held_tx.send(()).unwrap();
                let _ = go_rx.recv();
            })
        };
        held_rx.recv().unwrap();
        hub.link.wake();
        let beats_before = hub.arrived().iter().filter(|(k, _)| k == "heartbeat").count();
        hub.link.job(out(&id(1), JobOutKind::Started));
        hub.link.send(piece("pull-busy", 4 * 1024));
        let soon = Duration::from_millis(500);
        hub.wait_for("the job's start", soon, "job_out", "").await;
        hub.wait_for("the file's piece", soon, "file_piece", "pull-busy").await;
        tokio::time::sleep(Duration::from_millis(450)).await;
        let beats = hub.arrived().iter().filter(|(k, _)| k == "heartbeat").count() - beats_before;
        assert!(beats >= 2, "{beats} heartbeats in 450 ms at a 100 ms beat, the store busy");
        assert_eq!(hub.position("entry", "1"), None, "read while the file was held");
        go_tx.send(()).unwrap();
        holder.join().unwrap();
        // Nothing wakes the writer: held past SPOOL_FALLBACK, its one read
        // waiting its turn gives the piece once the file is free.
        hub.wait_for("the piece kept meanwhile", Duration::from_secs(2), "entry", "1").await;
        assert_eq!(hub.fallback_reads(), 1, "one read waited its turn, and only one");
        hub.end().await;
    }

    /// A read put off for a moment, shorter than [`SPOOL_FALLBACK`], is
    /// tried again by the writer's own retry: with a heartbeat far off and
    /// nothing waking the writer, the piece kept meanwhile still goes as
    /// soon as the store is free.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_read_put_off_is_retried_by_itself_with_no_wake_and_no_heartbeat() {
        let hub = SlowHub::start(Duration::from_secs(10), 64 * 1024, Duration::ZERO, None, |_| {}).await;
        hub.wait_for("the first heartbeat", Duration::from_secs(5), "heartbeat", "").await;
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let holder = {
            let store = hub.store.clone();
            std::thread::spawn(move || {
                let db = store.hold_db_for_test();
                let (_, at, frame) = entry_piece(7, 64);
                db.execute("INSERT INTO spool (thread, seq, at, frame) VALUES (?1, 7, ?2, ?3)", rusqlite::params![thread(7).as_str(), at, frame]).unwrap();
                store.spool_written_for_test();
                held_tx.send(()).unwrap();
                // Short of SPOOL_FALLBACK: no read waits its turn.
                std::thread::sleep(SPOOL_FALLBACK / 2);
            })
        };
        held_rx.recv().unwrap();
        // The one wake: the writer finds the store busy and puts the read off.
        hub.link.wake();
        holder.join().unwrap();
        let freed = std::time::Instant::now();
        hub.wait_for("the piece put off", Duration::from_secs(2), "entry", "7").await;
        assert!(freed.elapsed() < Duration::from_secs(1), "the retry took {:?}", freed.elapsed());
        assert_eq!(hub.arrived().iter().filter(|(k, _)| k == "heartbeat").count(), 1, "no heartbeat drove it");
        assert_eq!(hub.fallback_reads(), 0, "put off for less than SPOOL_FALLBACK, no read waited its turn");
        hub.end().await;
    }

    /// The store is taken again and again with only a moment free between,
    /// so the writer's looks almost never find it free: a kept piece still
    /// goes within [`SPOOL_FALLBACK`] and a margin, as one read waits its
    /// turn, while a job's frames and a file's piece go at once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_kept_piece_goes_in_bounded_time_while_the_store_is_almost_never_free() {
        let hub = SlowHub::start(Duration::from_millis(100), 64 * 1024, Duration::ZERO, None, |_| {}).await;
        hub.wait_for("the first heartbeat", Duration::from_secs(5), "heartbeat", "").await;
        let busy = Arc::new(AtomicBool::new(true));
        let holder = {
            let (store, busy) = (hub.store.clone(), busy.clone());
            std::thread::spawn(move || {
                let began = std::time::Instant::now();
                while busy.load(Ordering::Acquire) && began.elapsed() < Duration::from_secs(4) {
                    let db = store.hold_db_for_test();
                    std::thread::sleep(Duration::from_millis(5));
                    drop(db);
                    std::thread::sleep(Duration::from_micros(300));
                }
            })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        // A piece kept by a writer that waits its turn, as the lanes do.
        let kept = {
            let (store, link) = (hub.store.clone(), hub.link.clone());
            tokio::task::spawn_blocking(move || {
                store.append(&thread(8), &[entry_piece(8, 64)], &[], &[], &[], "").unwrap();
                link.wake();
                std::time::Instant::now()
            })
        };
        hub.link.job(out(&id(2), JobOutKind::Started));
        hub.link.send(piece("pull-contended", 4 * 1024));
        let soon = Duration::from_millis(500);
        hub.wait_for("the job's start", soon, "job_out", "").await;
        hub.wait_for("the file's piece", soon, "file_piece", "pull-contended").await;
        let kept_at = kept.await.unwrap();
        hub.wait_for("the kept piece", Duration::from_millis(1_500), "entry", "8").await;
        let took = kept_at.elapsed();
        assert!(!holder.is_finished(), "the store was still being taken again and again");
        assert!(took < Duration::from_millis(1_500), "the kept piece took {took:?}");
        busy.store(false, Ordering::Release);
        holder.join().unwrap();
        hub.end().await;
    }

    /// A backlog of more than a page of kept pieces while the store is let
    /// go only to a read that waits its turn: once a full page came that
    /// way, the next waits its turn at once, never after SPOOL_FALLBACK
    /// again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_next_page_of_a_backlog_waits_its_turn_at_once_while_the_store_stays_busy() {
        const PIECES: usize = READ_AT_ONCE + 5;
        let hub = SlowHub::start(Duration::from_secs(10), 256 * 1024, Duration::ZERO, None, |_| {}).await;
        hub.wait_for("the first heartbeat", Duration::from_secs(5), "heartbeat", "").await;
        let done = Arc::new(AtomicBool::new(false));
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        hub.fallback_retake.on.store(true, Ordering::SeqCst);
        let holder = {
            let (store, done) = (hub.store.clone(), done.clone());
            let (reads, ended, retake) = (hub.fallback_reads.clone(), hub.fallback_ended.clone(), hub.fallback_retake.clone());
            std::thread::spawn(move || {
                let mut db = Some(store.hold_db_for_test());
                // The backlog, kept by a writer that holds the file still.
                {
                    let held = db.as_ref().unwrap();
                    for n in 1..=PIECES as u64 {
                        let (_, at, frame) = entry_piece(n, 64);
                        held.execute("INSERT INTO spool (thread, seq, at, frame) VALUES (?1, ?2, ?3, ?4)", rusqlite::params![thread(9).as_str(), n as i64, at, frame]).unwrap();
                    }
                }
                store.spool_written_for_test();
                held_tx.send(()).unwrap();
                // Let go only to a read waiting its turn, and taken again
                // as soon as it is done: the writer's own looks never find
                // the store free.
                let began = std::time::Instant::now();
                let mut seen = 0;
                while !done.load(Ordering::Acquire) && began.elapsed() < Duration::from_secs(10) {
                    let waiting = reads.load(Ordering::SeqCst);
                    if waiting > seen {
                        seen = waiting;
                        drop(db.take());
                        while ended.load(Ordering::SeqCst) < seen && began.elapsed() < Duration::from_secs(10) {
                            std::thread::yield_now();
                        }
                        db = Some(store.hold_db_for_test());
                        retake.taken(seen);
                    } else {
                        std::thread::sleep(Duration::from_micros(200));
                    }
                }
                retake.done();
            })
        };
        held_rx.recv().unwrap();
        hub.link.wake();
        // The first page waits SPOOL_FALLBACK, then its turn.
        hub.wait_for("the first page", Duration::from_secs(3), "entry", &READ_AT_ONCE.to_string()).await;
        let first_page = std::time::Instant::now();
        let (_, took) = hub.wait_for("the second page", Duration::from_secs(3), "entry", &PIECES.to_string()).await;
        // Bounds of a whole SPOOL_FALLBACK, not half: a full test run on a
        // busy machine puts threads off for tens of ms, and the gap below
        // is never under SPOOL_FALLBACK when the next page waits for it.
        assert!(took < SPOOL_FALLBACK, "the second page waited {took:?} (and {:?} since the first)", first_page.elapsed());
        assert!(hub.fallback_reads() >= 2, "{} reads waited their turn", hub.fallback_reads());
        // The second read waiting its turn began at once after the first
        // ended, not a SPOOL_FALLBACK later: put off from when the writer
        // first finds the store busy, after the first ended, it would be
        // SPOOL_FALLBACK or more.
        let (starts, ends) = {
            let times = hub.fallback_times.lock().unwrap();
            (times.starts.clone(), times.ends.clone())
        };
        let gap = starts[1].saturating_duration_since(ends[0]);
        assert!(gap < SPOOL_FALLBACK, "the second read began {gap:?} after the first ended (starts {starts:?}, ends {ends:?})");
        let arrived = hub.arrived();
        assert_eq!(arrived.iter().filter(|(k, _)| k == "entry").count(), PIECES, "every piece arrived once");
        done.store(true, Ordering::Release);
        holder.join().unwrap();
        hub.end().await;
    }

    /// Acknowledgements are taken at once while the store's file is held,
    /// only the furthest of each thread's is written, and all that wait are
    /// written before the writer ends with its session.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn acks_are_taken_at_once_and_the_furthest_written_by_the_end() {
        let dir = std::env::temp_dir().join(format!("pill-link-acks-{}", uuid::Uuid::new_v4()));
        let _dir = TempDir(dir.clone());
        let store = Arc::new(crate::store::Store::open(&dir.join("node.sqlite3")).unwrap());
        let (a, b) = (thread(4), thread(5));
        let pieces: Vec<_> = (1..=5).map(|n| (n, now_ms(), format!("{{\"n\":{n}}}"))).collect();
        store.append(&a, &pieces, &[], &[], &[], "").unwrap();
        store.append(&b, &pieces, &[], &[], &[], "").unwrap();
        let written = Arc::new(Mutex::new(Vec::new()));
        let acks = Arc::new(Acks::default());
        let writer = {
            let (store, written) = (store.clone(), written.clone());
            tokio::spawn(acks.clone().write(Arc::new(move |thread: &ThreadId, seq: u64| {
                store.ack(thread, seq).unwrap();
                written.lock().unwrap().push((thread.clone(), seq));
            })))
        };
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let holder = {
            let store = store.clone();
            std::thread::spawn(move || {
                let _db = store.hold_db_for_test();
                held_tx.send(()).unwrap();
                let _ = go_rx.recv();
            })
        };
        held_rx.recv().unwrap();
        let began = std::time::Instant::now();
        for seq in 1..=1_000u64 {
            acks.take(a.clone(), seq.min(3));
        }
        acks.take(b.clone(), 4);
        acks.take(b.clone(), 2);
        assert!(began.elapsed() < Duration::from_millis(200), "taking acks waited: {:?}", began.elapsed());
        acks.finish();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!writer.is_finished(), "the writer ended with acks unwritten");
        go_tx.send(()).unwrap();
        holder.join().unwrap();
        tokio::time::timeout(Duration::from_secs(5), writer).await.expect("the writer ends once all is written").unwrap();
        let written = written.lock().unwrap().clone();
        assert_eq!(written.iter().filter(|(t, _)| *t == b).map(|(_, s)| *s).max(), Some(4));
        assert_eq!(written.iter().filter(|(t, _)| *t == a).map(|(_, s)| *s).max(), Some(3));
        assert!(written.len() <= 4, "coalesced, not one write a frame: {written:?}");
        // Pieces 4 and 5 of `a`, and 5 of `b`, are still kept.
        assert_eq!(store.kept().unwrap(), 3);
    }
}
