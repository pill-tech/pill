//! One request, from its arrival to the last byte of its answer.
//!
//! In order: the token is checked, the account is picked, the request goes
//! out with the account's key and the model's name there, and the answer is
//! carried back piece by piece as it arrives.
//!
//! What is never done here:
//!
//! - A request is never sent again to the same account because its answer
//!   was slow, and slowness is never held against an account. Where another
//!   healthy account could serve it, a streamed request's answer head is
//!   waited for a shorter while ([`FAILOVER_FIRST_BYTE`]) before it is
//!   given to that one; the last account to try is waited for in full.
//! - A thread is never moved once its request has been answered in part.
//!   The picker is asked only before anything of an answer has reached the
//!   caller: a provider's failure (5xx), or a stream that ended or was cut
//!   before it said anything ([`peek_stream`]), may still go to another
//!   account.
//! - A provider's answer is never changed. Its errors pass through as they
//!   came; the gateway only adds a header that says where the answer is
//!   from, and an error event of its own where a stream could not be
//!   finished.
//! - Nothing of the request's or the answer's text is kept or recorded.

use std::future::Future;
use std::io;
use std::collections::HashSet;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use http_body_util::BodyExt;
use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};
use hyper::http::header::{
    HeaderName, HeaderValue, ACCEPT_ENCODING, CONNECTION, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE,
    HOST, RETRY_AFTER, TRANSFER_ENCODING,
};
use hyper::http::request::Parts;
use hyper::http::{HeaderMap, Method, StatusCode};
use hyper::{Request, Response};
use pill_proto::sandbox_tunnel::{connection_names, is_one_hop};
use pill_proto::{AccountState, Millis};
use tokio::sync::mpsc;

use crate::credentials::Whose as Holder;
use crate::error::{Fault, Origin, Refusal, ORIGIN_HEADER, SHOULD_RETRY_HEADER};
use crate::format::{self, find_usage_at, Format, Kept, ModelIn, Peek, PeekEvent, Reading, Route, SseScan};
use crate::hub::{
    AccountView, Arriving, Binding, Credential, CredentialError, Ended, Learned, ModelState,
    RequestRecord, Sizes, Whose,
};
use crate::ledger::Note;
use crate::pick::{limit_hint, pick, quota_reads_free, retry_after, untimed_lock, verdict, Ask, Pick, Verdict};
use crate::server::{STRIKES, STRIKE_LOCK_MS};
use crate::server::{wall_now, Admit, Conn, Core, SpentLock, Worker};
use crate::subscription::{self, Via};
use crate::watch::Carried;

/// An account whose refused credential could not be renewed for now (its
/// provider's token endpoint busy, slow or not reached) is passed over for
/// this long, and is not taken to need signing in.
const RENEWAL_COOLDOWN_MS: Millis = 30_000;
use crate::upstream;

/// The most of a provider's refusal read before it is judged: Google says
/// when to try again in the body, not the headers.
const ERROR_BODY_MOST: usize = 64 * 1024;
/// How long reading it may take.
const ERROR_BODY_WITHIN: Duration = Duration::from_secs(10);

/// pill-router's word for why an answer it composed itself failed
/// ([`has_pill_router_error`]).
const PILL_ROUTER_ERROR_HEADER: &str = "x-pill-router-error";

/// The cause of a strike-breaker lock.
pub const STRIKE_CAUSE: &str = "the provider keeps refusing though its quota reads free";

/// How many pieces of an answer may wait between the loop that reads them
/// and the connection that writes them.
const PIPE: usize = 8;
/// After this many pieces in a row the loop gives way to the others.
const GIVE_WAY_EVERY: u32 = 8;
/// How long the last pieces of an answer broken off are given to reach the
/// caller before the connection is closed.
const LAST_WORDS: Duration = Duration::from_millis(50);
/// How often the hub is told how much of an answer has arrived.
const TELL_EVERY: Duration = Duration::from_secs(1);

/// The most of a streamed answer held back before it is passed on, while
/// it is not yet known whether it says anything ([`peek_stream`]).
const PEEK_MAX_BYTES: usize = 256 * 1024;
/// The most events of it held back.
const PEEK_MAX_EVENTS: usize = 200;
/// How many of the provider's signs that it is working on the answer
/// ([`Format::pulse`]) end the holding back: about a second each, a run
/// this long means the model is thinking (and its thinking is paid for),
/// not that the answer is still opening. Less than this, and an answer cut
/// is still asked again; more, and a caller that did not ask for thinking
/// to be counted waits up to [`PEEK_MAX_EVENTS`] of them for its answer to
/// begin, and has it sent again (paid for again) when it is cut.
const PEEK_PULSES: usize = 3;
/// How many sends one request may take whose answers ended, or were cut,
/// before they said anything.
const PEEK_ATTEMPTS: u32 = 2;
/// The longest a streamed request's answer head is waited for where another
/// healthy account could serve it: at most this, and at most half the
/// whole wait ([`failover_first_byte`]). Only the head: once the provider
/// has answered, its stream is given the whole silence a stream may keep.
const FAILOVER_FIRST_BYTE: Duration = Duration::from_secs(60);

/// Takes out the headers that belong to one connection and are not passed
/// on: the standard ones, and any `Connection` names (RFC 9110, 7.6.1), as
/// every tunnel of Pill's tells them ([`is_one_hop`]). The length of the body
/// stays, for whoever sends it to say or drop.
fn strip_hops(headers: &mut HeaderMap) {
    let named = connection_names(headers.get_all(CONNECTION).iter().map(HeaderValue::as_bytes));
    let gone: Vec<HeaderName> = headers.keys().filter(|name| **name != CONTENT_LENGTH && is_one_hop(name.as_str(), &named)).cloned().collect();
    for name in gone {
        headers.remove(name);
    }
}

/// Whether a header says where a request came from, by way of what: this
/// machine's business and never a provider's, and never a caller's to make up.
fn says_whence(name: &HeaderName) -> bool {
    let name = name.as_str();
    matches!(name, "forwarded" | "via" | "x-real-ip") || name.starts_with("x-forwarded-")
}

// ------------------------------------------------------------------- answer

/// The body of an answer to a caller.
pub(crate) enum AnswerBody {
    /// All of it at once: a refusal, or the model list.
    Whole(Option<Bytes>),
    /// A provider's answer, piece by piece.
    Piped(Pipe),
}

pub(crate) struct Pipe {
    rx: mpsc::Receiver<Frame<Bytes>>,
    /// Shared with the loop that carries the answer: it is under way until
    /// both are gone, the loop and this end the caller's connection reads.
    _under_way: Arc<UnderWay>,
    hint: SizeHint,
    gauge: Arc<Gauge>,
    /// Set when the answer could not be finished: the connection is then
    /// broken off, so that half an answer is not taken for a whole one.
    broken: Arc<AtomicBool>,
    /// The moment given to what was already handed over before the
    /// connection is broken off.
    breaking: Option<Pin<Box<tokio::time::Sleep>>>,
    over: bool,
}

impl Body for AnswerBody {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        match self.get_mut() {
            AnswerBody::Whole(bytes) => Poll::Ready(
                bytes
                    .take()
                    .filter(|b| !b.is_empty())
                    .map(|b| Ok(Frame::data(b))),
            ),
            AnswerBody::Piped(pipe) => {
                if pipe.over {
                    return Poll::Ready(None);
                }
                if pipe.breaking.is_none() {
                    match pipe.rx.poll_recv(cx) {
                        Poll::Pending => return Poll::Pending,
                        Poll::Ready(Some(frame)) => {
                            if let Some(data) = frame.data_ref() {
                                pipe.gauge.passed(data.len());
                            }
                            return Poll::Ready(Some(Ok(frame)));
                        }
                        Poll::Ready(None) if !pipe.broken.load(Ordering::Relaxed) => {
                            pipe.over = true;
                            return Poll::Ready(None);
                        }
                        // Broken off. What was already handed over, the
                        // last words on why among it, is given a moment to
                        // reach the caller before the connection goes.
                        Poll::Ready(None) => {
                            pipe.breaking = Some(Box::pin(tokio::time::sleep(LAST_WORDS)));
                        }
                    }
                }
                let Some(moment) = pipe.breaking.as_mut() else {
                    return Poll::Ready(None);
                };
                if moment.as_mut().poll(cx).is_pending() {
                    return Poll::Pending;
                }
                pipe.over = true;
                let error = io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "the answer could not be finished",
                );
                Poll::Ready(Some(Err(error)))
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        matches!(self, AnswerBody::Whole(None))
    }

    fn size_hint(&self) -> SizeHint {
        match self {
            AnswerBody::Whole(bytes) => {
                SizeHint::with_exact(bytes.as_ref().map_or(0, |b| b.len() as u64))
            }
            AnswerBody::Piped(pipe) => pipe.hint,
        }
    }
}

/// Counts the bytes of one answer that were read from the provider and not
/// yet handed to the caller's connection.
pub(crate) struct Gauge {
    mine: AtomicUsize,
    core: Arc<Core>,
}

impl Gauge {
    fn took(&self, bytes: usize) {
        self.mine.fetch_add(bytes, Ordering::Relaxed);
        let now = self.core.stats.held_now.fetch_add(bytes, Ordering::Relaxed) + bytes;
        self.core.stats.held_most.fetch_max(now, Ordering::Relaxed);
    }

    fn passed(&self, bytes: usize) {
        self.mine.fetch_sub(bytes, Ordering::Relaxed);
        self.core.stats.held_now.fetch_sub(bytes, Ordering::Relaxed);
    }

    /// Everything read from the provider has been handed to the caller's
    /// connection.
    fn handed_over(&self) -> bool {
        self.mine.load(Ordering::Relaxed) == 0
    }
}

impl Drop for Gauge {
    fn drop(&mut self) {
        let left = self.mine.load(Ordering::Relaxed);
        self.core.stats.held_now.fetch_sub(left, Ordering::Relaxed);
    }
}

fn whole(
    status: u16,
    origin: Origin,
    retry_after: Option<u64>,
    body: Vec<u8>,
) -> Response<AnswerBody> {
    let mut response = Response::new(AnswerBody::Whole(Some(Bytes::from(body))));
    *response.status_mut() =
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(
        HeaderName::from_static(ORIGIN_HEADER),
        HeaderValue::from_static(origin.as_str()),
    );
    if let Some(seconds) = retry_after {
        headers.insert(RETRY_AFTER, HeaderValue::from(seconds));
    }
    response
}

fn refused(shape: Option<&dyn Format>, refusal: &Refusal) -> Response<AnswerBody> {
    let body = match shape {
        Some(format) => format.refusal(refusal),
        None => format::plain_refusal(refusal),
    };
    let mut response = whole(
        refusal.fault.status(),
        refusal.fault.origin(),
        refusal.retry_after,
        body,
    );
    if refusal.should_retry == Some(false) {
        response.headers_mut().insert(
            HeaderName::from_static(SHOULD_RETRY_HEADER),
            HeaderValue::from_static("false"),
        );
    }
    response
}

// ------------------------------------------------------------------ request

/// A request's body, as the gateway has it.
enum Asked {
    /// All of it. It can be sent to an account more than once.
    Whole(Bytes),
    /// A large one: its first part, in which the model is named, and the
    /// rest, which is passed on as it arrives and so can be sent once.
    Passing {
        first: Bytes,
        rest: Arc<Passing>,
        /// How long the whole is, where the caller said.
        length: Option<u64>,
    },
}

impl Asked {
    /// Something of it has been passed on that the gateway no longer has:
    /// it cannot be sent again.
    fn spent(&self) -> bool {
        match self {
            Asked::Whole(_) => false,
            Asked::Passing { rest, .. } => rest.lock().taken,
        }
    }

    /// Why its rest could not be passed on, if that is the caller's doing
    /// and not the provider's.
    fn fault(&self, core: &Core) -> Option<Stop> {
        let Asked::Passing { rest, .. } = self else {
            return None;
        };
        let fault = rest.lock().fault?;
        Some(match fault {
            Upload::TooLarge => too_large(core),
            Upload::Bad(why) => stop(Fault::BadRequest, why),
            Upload::Left => left_early(),
            Upload::Stalled => stalled(core),
            Upload::Overdue => overdue(core),
        })
    }
}

/// What came of a request's [`admit`].
enum Admitted {
    /// It goes: as the canary of its account's trial, or with none.
    Go(Option<Canary>),
    /// It waited, and something changed (or the canary's time is up): it
    /// looks again from the start.
    Again,
    /// Its account's trial is shut (its canary failed): given up at once,
    /// never waiting.
    Shut,
    /// What it may wait behind a canary still under way, as for a short
    /// lock ([`crate::pick::Rules::short_lock_ms`]), ran out first.
    Parked,
    /// Its whole time ran out first.
    TimedOut,
}

/// The canary of an account's trial ([`crate::server::Board::admit`]),
/// said back once it has gone, however it went.
struct Canary {
    core: Arc<Core>,
    account: String,
    ticket: u64,
}

impl Canary {
    /// It ended with no verdict of its address (no first byte in time,
    /// silent, out of time): the trial ends, and the rest go together.
    fn unjudged(&self) {
        self.core.board.canary_unjudged(&self.account, self.ticket);
    }
}

impl Drop for Canary {
    fn drop(&mut self) {
        self.core.board.canary_gone(&self.account, self.ticket);
    }
}

/// Whether a request for `account` goes now, its account on trial or not:
/// where another is its canary, it waits for the trial to change, and at
/// most until `hard`, until `budget` (what it may wait, as for a short
/// lock) or until the canary's own time is up. Where its canary failed and
/// shut the trial, it is given up at once ([`Admitted::Shut`]), never
/// parked for a probe that may be a minute off: the caller is told now.
async fn admit(core: &Arc<Core>, account: &str, hard: Instant, budget: Instant, canary_ttl: Duration) -> Admitted {
    let ttl = canary_ttl.as_millis() as Millis;
    let go = |admit: Admit| match admit {
        Admit::Go => Ok(Admitted::Go(None)),
        Admit::Canary(ticket) => Ok(Admitted::Go(Some(Canary { core: core.clone(), account: account.to_owned(), ticket }))),
        Admit::Shut => Ok(Admitted::Shut),
        Admit::Wait(due) => Err(due),
    };
    if let Ok(admitted) = go(core.board.admit(account, wall_now(), ttl)) {
        return admitted;
    }
    // Listened for first, then looked at again: no change is missed between.
    let changed = core.board.trial_changed.notified();
    tokio::pin!(changed);
    changed.as_mut().enable();
    let due = match go(core.board.admit(account, wall_now(), ttl)) {
        Ok(admitted) => return admitted,
        Err(due) => due,
    };
    let limit = budget.min(hard);
    let left = Duration::from_millis((due - wall_now()).max(0) as u64);
    let wake = (Instant::now() + left).min(limit);
    match tokio::time::timeout_at(wake.into(), changed).await {
        Ok(()) => Admitted::Again,
        // The canary's time is up: looked at again, which ends its trial.
        Err(_) if wake < limit => Admitted::Again,
        Err(_) if hard <= budget => Admitted::TimedOut,
        Err(_) => Admitted::Parked,
    }
}

fn too_large(core: &Core) -> Stop {
    let most = core.config.max_request_bytes;
    stop(
        Fault::TooLarge,
        format!("the request is larger than {most} bytes"),
    )
}

fn left_early() -> Stop {
    let refusal = Refusal::new(Fault::BadRequest, "the request's body could not be read");
    (refusal, Ended::CallerLeft)
}

fn stalled(core: &Core) -> Stop {
    let seconds = core.config.waits.head().as_secs_f32();
    let refusal = Refusal::new(
        Fault::BadRequest,
        format!("the request did not arrive within {seconds} s: nothing more of it came for that long"),
    );
    (refusal, Ended::CallerStalled)
}

fn overdue(core: &Core) -> Stop {
    let seconds = core.config.waits.upload().as_secs_f32();
    let refusal = Refusal::new(
        Fault::BadRequest,
        format!("the request did not arrive within {seconds} s: it came too slowly to be waited for"),
    );
    (refusal, Ended::CallerStalled)
}

/// When a body that last made progress at `heard` is given up on: after
/// `idle` with nothing of it, and never later than `cap`.
fn due(heard: Instant, idle: Duration, cap: Instant) -> Instant {
    (heard + idle).min(cap)
}

/// Why a body that did not come in time was given up on.
fn late_by(cap: Instant) -> Upload {
    if Instant::now() >= cap {
        Upload::Overdue
    } else {
        Upload::Stalled
    }
}

/// The rest of a large request, on its way from the caller to an account.
/// The gateway reads it as it passes, for the `stream` field and for a
/// second naming of the model, and counts it against the limit on the
/// whole. It holds none of it.
pub(crate) struct Passing {
    rest: Mutex<Rest>,
}

struct Rest {
    body: Incoming,
    reading: Reading,
    /// Bytes of the request so far, its first part included.
    total: u64,
    /// The most the whole may be.
    most: u64,
    /// How long the caller may go without sending any of it, while an
    /// account is asking for it.
    idle: Duration,
    /// When the whole must have arrived, however steadily it comes.
    cap: Instant,
    /// When the caller last sent some of it, or when an account began (or
    /// came back) asking for more: the time the caller is waited on from.
    /// Time an account is not asking is never counted against the caller.
    heard: Instant,
    /// Some of it has been passed on.
    taken: bool,
    /// When the last of it was passed on.
    done: Option<Instant>,
    fault: Option<Upload>,
}

/// Why the rest of a request stopped being passed on.
#[derive(Clone, Copy, Debug)]
enum Upload {
    TooLarge,
    Bad(&'static str),
    /// The caller's connection broke.
    Left,
    /// The caller stopped sending.
    Stalled,
    /// The caller kept sending, too slowly for the whole to arrive in time.
    Overdue,
}

impl Rest {
    /// When the caller is given up on, if nothing more comes.
    fn due(&self) -> Instant {
        due(self.heard, self.idle, self.cap)
    }

    /// Waiting on the caller starts now: `late` is set to when it ends.
    fn wait_from_now(&mut self, late: &mut Pin<Box<tokio::time::Sleep>>) {
        self.heard = self.heard.max(Instant::now());
        late.as_mut().reset(self.due().into());
    }
}

impl Passing {
    fn lock(&self) -> std::sync::MutexGuard<'_, Rest> {
        self.rest.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The next piece of the rest. `late` fires when the caller has sent
    /// nothing for too long, or the whole should have arrived.
    ///
    /// `waiting` says whether the account asking is already waiting on the
    /// caller. When it is not (its first ask, or its next after a piece was
    /// handed to it), the wait starts now: the time it took to reach the
    /// account, or to send it the last piece, is not the caller's.
    fn poll_next(
        &self,
        cx: &mut Context<'_>,
        late: &mut Pin<Box<tokio::time::Sleep>>,
        waiting: &mut bool,
    ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        let mut guard = self.lock();
        let rest = &mut *guard;
        let stopped = |rest: &mut Rest, why: Upload| {
            rest.fault = Some(why);
            // The request to the account is broken off unfinished: it is
            // never taken for a whole one.
            let error = io::Error::new(io::ErrorKind::InvalidData, "the request was cut off");
            Poll::Ready(Some(Err(error)))
        };
        if let Some(why) = rest.fault {
            return stopped(rest, why);
        }
        if rest.done.is_some() {
            return Poll::Ready(None);
        }
        if !std::mem::replace(waiting, true) {
            rest.wait_from_now(late);
        }
        loop {
            match Pin::new(&mut rest.body).poll_frame(cx) {
                Poll::Ready(None) => {
                    rest.done = Some(Instant::now());
                    return Poll::Ready(None);
                }
                Poll::Ready(Some(Err(_))) => return stopped(rest, Upload::Left),
                Poll::Ready(Some(Ok(frame))) => {
                    // Only the body's bytes are passed on.
                    let Ok(data) = frame.into_data() else {
                        continue;
                    };
                    if data.is_empty() {
                        // Nothing came: the wait goes on.
                        continue;
                    }
                    rest.taken = true;
                    rest.total += data.len() as u64;
                    if rest.total > rest.most {
                        return stopped(rest, Upload::TooLarge);
                    }
                    rest.reading.feed(&data);
                    if let Some(why) = rest.reading.fault(false) {
                        return stopped(rest, Upload::Bad(why));
                    }
                    // However steadily it comes, a body still arriving when
                    // the whole should have is given up on.
                    if Instant::now() >= rest.cap {
                        return stopped(rest, Upload::Overdue);
                    }
                    // Progress: the next wait starts when the account asks
                    // for more.
                    rest.heard = Instant::now();
                    *waiting = false;
                    return Poll::Ready(Some(Ok(Frame::data(data))));
                }
                Poll::Pending => {
                    if late.as_mut().poll(cx).is_ready() {
                        let cap = rest.cap;
                        return stopped(rest, late_by(cap));
                    }
                    return Poll::Pending;
                }
            }
        }
    }
}

/// The body of a request to an account.
pub(crate) enum Outgoing {
    Whole(Option<Bytes>),
    Passing {
        first: Option<Bytes>,
        rest: Arc<Passing>,
        /// When the caller is given up on; set when this body starts
        /// waiting on the caller, never before.
        late: Pin<Box<tokio::time::Sleep>>,
        /// This body is waiting on the caller for its next piece.
        waiting: bool,
        /// How much is still to go, where the caller said how long the
        /// whole is.
        left: Option<u64>,
        /// What goes after the rest: the end of an envelope the body is
        /// wrapped in.
        suffix: Option<Bytes>,
    },
}

impl Body for Outgoing {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        match self.get_mut() {
            Outgoing::Whole(bytes) => Poll::Ready(
                bytes
                    .take()
                    .filter(|b| !b.is_empty())
                    .map(|b| Ok(Frame::data(b))),
            ),
            Outgoing::Passing {
                first,
                rest,
                late,
                waiting,
                left,
                suffix,
            } => {
                let next = match first.take() {
                    Some(first) => Poll::Ready(Some(Ok(Frame::data(first)))),
                    None => match rest.poll_next(cx, late, waiting) {
                        Poll::Ready(None) => match suffix.take() {
                            Some(end) => Poll::Ready(Some(Ok(Frame::data(end)))),
                            None => Poll::Ready(None),
                        },
                        other => other,
                    },
                };
                if let (Poll::Ready(Some(Ok(frame))), Some(left)) = (&next, left.as_mut()) {
                    let sent = frame.data_ref().map_or(0, |data| data.len() as u64);
                    *left = left.saturating_sub(sent);
                }
                next
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        matches!(self, Outgoing::Whole(None))
    }

    fn size_hint(&self) -> SizeHint {
        match self {
            Outgoing::Whole(bytes) => {
                SizeHint::with_exact(bytes.as_ref().map_or(0, |b| b.len() as u64))
            }
            Outgoing::Passing {
                left: Some(left), ..
            } => SizeHint::with_exact(*left),
            Outgoing::Passing { .. } => SizeHint::default(),
        }
    }
}

// ------------------------------------------------------------------- flight

/// One request under way. However it ends, and whoever drops it, it is
/// recorded once.
pub(crate) struct Flight {
    core: Arc<Core>,
    conn: Arc<Conn>,
    arrived: Instant,
    rec: RequestRecord,
    open: bool,
    /// The answer was begun and could not be finished.
    broken_off: bool,
    /// A large request's rest, and how its `stream` field is read: what
    /// the record says of the request is known only once it has passed.
    #[allow(clippy::type_complexity)]
    upload: Option<(Arc<Passing>, Arc<dyn Format>, Route, String)>,
    /// The trial epoch its last send went in ([`crate::server::Board::epoch`]),
    /// for judging its account by how its answer ends.
    trial_epoch: u64,
    /// The address its last send went to, for the same.
    address: String,
    /// Its worker beats fast for as long as this is held.
    _carried: Carried,
}

impl Flight {
    fn new(worker: &Worker, conn: Arc<Conn>, arrived: Instant, began: Instant) -> Self {
        let core = worker.core.clone();
        core.stats.in_flight.fetch_add(1, Ordering::Relaxed);
        let queued = began.saturating_duration_since(arrived);
        let now = wall_now();
        let rec = RequestRecord {
            id: core.record_id(now),
            at: now - queued.as_millis() as Millis,
            thread: None,
            role: None,
            project: None,
            compartment: None,
            account: None,
            model: None,
            format: None,
            streamed: false,
            sizes: Sizes::default(),
            bytes_in: 0,
            bytes_out: 0,
            queued_ms: queued.as_millis() as u64,
            waited_ms: 0,
            first_byte_ms: None,
            total_ms: 0,
            attempts: 0,
            // 0 until the caller is answered.
            status: 0,
            origin: Origin::Gateway,
            ended: Ended::CallerLeft,
            moved_from: None,
            harness: None,
            provider: None,
            turn: None,
            provider_msg_id: None,
            speed: None,
            router: None,
            geo_us: false,
            reported_usd: None,
        };
        Self {
            core,
            conn,
            arrived,
            rec,
            open: true,
            broken_off: false,
            upload: None,
            trial_epoch: 0,
            address: String::new(),
            _carried: worker.carry(),
        }
    }

    fn finish(mut self, ended: Ended) {
        self.close(ended);
    }

    fn close(&mut self, ended: Ended) {
        if !std::mem::replace(&mut self.open, false) {
            return;
        }
        if let Some((rest, format, route, path)) = self.upload.take() {
            let rest = rest.lock();
            self.rec.bytes_in = rest.total;
            self.rec.streamed = route == Route::Ask && format.is_streamed(&path, rest.reading.stream());
        }
        self.rec.ended = ended;
        self.rec.total_ms = self.arrived.elapsed().as_millis() as u64;
        self.core.stats.in_flight.fetch_sub(1, Ordering::Relaxed);
        self.conn.rest();
        let close_at = if self.broken_off {
            // The answer was broken off in the middle. If the loop has not
            // closed the connection within the grace given, the watch
            // does: a caller that has stopped taking anything would
            // otherwise keep it, and what was read for it, until the
            // connection's rest ran out.
            Instant::now()
        } else {
            // The connection rests until its next request.
            Instant::now() + self.core.config.waits.rest()
        };
        self.core.watch.deadline(self.conn.sock, close_at);
        self.core
            .ledger
            .note(Note::Request(Box::new(self.rec.clone())));
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        // Dropped unfinished: the caller went away, or the gateway is
        // stopping, and everything for the request stopped with it.
        let ended = if self.core.stopping.load(Ordering::Relaxed) {
            Ended::Stopped
        } else {
            Ended::CallerLeft
        };
        self.close(ended);
    }
}

/// A refusal, and how the request ended.
type Stop = (Refusal, Ended);

fn stop(fault: Fault, message: impl Into<String>) -> Stop {
    (Refusal::new(fault, message), Ended::Refused)
}

/// What is said when the hub is needed and cannot be reached: come back in
/// a moment.
fn hub_away(message: &str) -> Stop {
    (
        Refusal::new(Fault::HubAway, message).after(1),
        Ended::Refused,
    )
}

fn rec(flight: &mut Option<Flight>) -> &mut RequestRecord {
    &mut flight.as_mut().expect("the request is still under way").rec
}

fn take(flight: &mut Option<Flight>) -> Flight {
    flight.take().expect("the request is still under way")
}

// ------------------------------------------------------------------- handle

/// Answers one request.
pub(crate) async fn handle(
    worker: Arc<Worker>,
    conn: Arc<Conn>,
    request: Request<Incoming>,
) -> Response<AnswerBody> {
    let core = worker.core.clone();
    let began = Instant::now();
    // Time is counted from when the connection was accepted, by the thread
    // that accepted it. What passed before this line is the wait. A
    // connection's rest between requests is not ([`Conn::arrival`]).
    let arrived = conn.arrival(core.began, began, core.config.waits.head());
    let hard = arrived + core.config.waits.total();
    // From here the request's end is kept by the watch, outside this loop.
    core.watch.deadline(conn.sock, hard);
    core.stats.requests.fetch_add(1, Ordering::Relaxed);

    let mut flight = Some(Flight::new(&worker, conn, arrived, began));
    let mut shape: Option<Arc<dyn Format>> = None;
    match run(&worker, request, arrived, hard, &mut flight, &mut shape).await {
        Ok(answer) => answer,
        Err((refusal, ended)) => {
            if let Some(mut flight) = flight.take() {
                flight.rec.status = refusal.fault.status();
                flight.rec.origin = refusal.fault.origin();
                flight.finish(ended);
            }
            refused(shape.as_deref(), &refusal)
        }
    }
}

async fn run(
    worker: &Arc<Worker>,
    request: Request<Incoming>,
    arrived: Instant,
    hard: Instant,
    flight: &mut Option<Flight>,
    shape: &mut Option<Arc<dyn Format>>,
) -> Result<Response<AnswerBody>, Stop> {
    let core = &worker.core;
    let (parts, body) = request.into_parts();
    let path = parts.uri.path().to_owned();

    let routed = core.formats.iter().find_map(|format| {
        format
            .route(&parts.method, &path)
            .map(|route| (format.clone(), route))
    });
    if let Some((format, _)) = &routed {
        *shape = Some(format.clone());
        rec(flight).format = Some(format.name().into());
    }

    // The token comes first. Nothing is said about a request without one,
    // not even whether its path exists.
    let query = parts.uri.query();
    let token = match &routed {
        Some((format, _)) => format.token(&parts.headers).or_else(|| format.query_token(query)),
        None => core
            .formats
            .iter()
            .find_map(|format| format.token(&parts.headers))
            .or_else(|| core.formats.iter().find_map(|format| format.query_token(query))),
    };
    let Some(token) = token else {
        return Err(stop(Fault::NoToken, "the request carries no token"));
    };
    let side = matches!(routed, Some((_, Route::Side)));
    let whose = match core.hub.threads.whose(token).await {
        // About to be refused: its harness may have just woken by itself,
        // the hub not having heard yet. Only for what a harness asks a
        // model: a path of no format (the model list, or one not known) is
        // refused at once.
        said @ Whose::Closed(_) if routed.is_some() => core.hub.threads.woken(token, said).await,
        said @ Whose::SideGrace(_) if routed.is_some() && !side => core.hub.threads.woken(token, said).await,
        said => said,
    };
    let seat = match whose {
        Whose::Thread(seat) => seat,
        // Just after a clean turn end: a request beside the turn (a
        // compaction, a count of tokens) alone, never a model request.
        Whose::SideGrace(seat) if side => seat,
        Whose::SideGrace(seat) => {
            rec(flight).thread = Some(seat.thread);
            return Err(stop(Fault::TurnClosed, "the token's thread has no open turn"));
        }
        Whose::Ended(thread) => {
            rec(flight).thread = Some(thread);
            return Err(stop(Fault::ThreadEnded, "the token's thread has ended"));
        }
        // A thread between turns: refused as before, and the record says
        // whose token it was.
        Whose::Closed(thread) => {
            rec(flight).thread = Some(thread);
            return Err(stop(Fault::TurnClosed, "the token's thread has no open turn"));
        }
        Whose::Unknown => return Err(stop(Fault::UnknownToken, "the token belongs to no thread")),
        Whose::Away => return Err(hub_away(
            "the token is not one the gateway has seen, and the hub cannot be asked now; try again",
        )),
    };
    {
        let rec = rec(flight);
        rec.thread = Some(seat.thread.clone());
        rec.role = seat.role.clone();
        rec.project = seat.project.clone();
        rec.compartment = seat.compartment.clone();
        rec.harness = seat.harness.clone();
        // The turn it is asked in, so its usage is kept with that turn (and
        // with why the turn woke, as the hub said when it started it).
        rec.turn = seat.turn.as_ref().map(ToString::to_string);
    }
    if core.stopping.load(Ordering::Relaxed) {
        return Err(stop(Fault::Stopping, "the gateway is stopping"));
    }

    // The model list: what the thread's harness may be sent ([`model_list`]).
    if parts.method == Method::GET && (path == "/v1/models" || path == "/v1beta/models") {
        let accounts = core.hub.accounts.copy().await;
        let mut names = model_list(&accounts, seat.harness.as_deref());
        names.sort();
        names.dedup();
        let bound = core.hub.accounts.bound(&seat.thread).await;
        let caps = crate::pick::listed_caps(&accounts, &names, &seat, bound.as_deref());
        let body = format::model_list_with_caps(&core.formats, &names, &caps);
        let mut flight = take(flight);
        flight.rec.status = 200;
        flight.rec.bytes_out = body.len() as u64;
        flight.finish(Ended::Done);
        return Ok(whole(200, Origin::Gateway, None, body));
    }
    // Muse Code's model list, at the origin's root (`/muse-code/models`):
    // the models served in OpenAI's Responses API alone, the one wire it
    // sends, in Muse's own shape. Meta's other routes there (its hosted
    // search, browsing, config) are no account's: said so, never passed on.
    if path.starts_with(format::MUSE_CODE_ROOT) {
        if parts.method == Method::GET && path == format::MUSE_CODE_MODELS {
            let accounts = core.hub.accounts.copy().await;
            let mut names = muse_code_model_list(&accounts, seat.harness.as_deref());
            names.sort();
            names.dedup();
            let bound = core.hub.accounts.bound(&seat.thread).await;
            let caps = crate::pick::listed_caps(&accounts, &names, &seat, bound.as_deref());
            let body = format::muse_code_model_list(&names, &caps);
            let mut flight = take(flight);
            flight.rec.status = 200;
            flight.rec.bytes_out = body.len() as u64;
            flight.finish(Ended::Done);
            return Ok(whole(200, Origin::Gateway, None, body));
        }
        return Err(stop(
            Fault::NotServed,
            format!("{} {path} is a Meta product route the gateway does not serve: only GET {} is", parts.method, format::MUSE_CODE_MODELS),
        ));
    }
    let Some((format, route)) = routed else {
        return Err(stop(
            Fault::NoSuchPath,
            format!("no such path: {} {path}", parts.method),
        ));
    };

    // The request's body. A body no larger than the gateway holds is read
    // whole, and can then be sent to an account more than once. Of a larger
    // one the first part is read, until the model is named in it, and the
    // rest is passed on as it arrives. The limit is on the whole either way.
    let waits = &core.config.waits;
    let most = core.config.max_request_bytes;
    let hold = core.config.hold_request_bytes.min(most);
    let length = parts
        .headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok());
    if length.is_some_and(|length| length > most as u64) {
        return Err(too_large(core));
    }
    let mut body = body;
    // A format that names the model in the path: the body is read only for
    // its shape and its `stream` field.
    let path_model = format.model_in_path(&path).map(str::to_owned);
    if path_model.as_ref().is_some_and(|m| m.len() > 512) {
        return Err(stop(Fault::BadRequest, "the request's model is longer than a name can be"));
    }
    let mut reading = if path_model.is_some() { Reading::model_in_path() } else { Reading::default() };
    let mut first: Vec<u8> = Vec::new();
    // The body is waited for from now, when the token's thread is known:
    // however long the hub took to say whose it is, that is not the
    // caller's. It may pause for `head` at a time, and all of it must come
    // within `upload` (and the request's own end).
    let idle = waits.head();
    let mut heard = Instant::now();
    let cap = (heard + waits.upload()).min(hard);
    let whole = loop {
        if body.is_end_stream() {
            break true;
        }
        if first.len() > hold && (path_model.is_some() || reading.model().is_some()) {
            break false;
        }
        match tokio::time::timeout_at(due(heard, idle, cap).into(), body.frame()).await {
            Ok(None) => break true,
            Ok(Some(Ok(frame))) => {
                let Ok(data) = frame.into_data() else {
                    continue;
                };
                if data.is_empty() {
                    continue;
                }
                heard = Instant::now();
                if heard >= cap {
                    return Err(overdue(core));
                }
                if first.len() + data.len() > most {
                    return Err(too_large(core));
                }
                reading.feed(&data);
                // What is wrong with it is said as soon as it is known.
                if let Some(why) = reading.fault(false) {
                    return Err(stop(Fault::BadRequest, why));
                }
                first.extend_from_slice(&data);
            }
            Ok(Some(Err(_))) => return Err(left_early()),
            Err(_) => {
                return Err(match late_by(cap) {
                    Upload::Overdue => overdue(core),
                    _ => stalled(core),
                })
            }
        }
    };
    rec(flight).bytes_in = first.len() as u64;
    if let Some(why) = reading.fault(whole) {
        return Err(stop(Fault::BadRequest, why));
    }
    let peek = match path_model {
        Some(model) => Peek { model, model_at: 0..0, stream: reading.stream(), model_in: ModelIn::Path },
        None => {
            let Some((model, model_at)) = reading.model() else {
                return Err(stop(Fault::BadRequest, "the request names no model"));
            };
            Peek { model, model_at, stream: reading.stream(), model_in: ModelIn::Body }
        }
    };
    // Of a large request this is what is known so far: the field may come
    // later, and the record is set right when it has.
    let streamed = route == Route::Ask && format.is_streamed(&path, peek.stream);
    {
        let rec = rec(flight);
        rec.model = Some(peek.model.clone());
        rec.streamed = streamed;
    }
    let asked = if whole {
        Asked::Whole(Bytes::from(first))
    } else {
        let rest = Arc::new(Passing {
            rest: Mutex::new(Rest {
                body,
                reading,
                total: first.len() as u64,
                most: most as u64,
                idle,
                cap,
                heard,
                taken: false,
                done: None,
                fault: None,
            }),
        });
        if let Some(flight) = flight.as_mut() {
            flight.upload = Some((rest.clone(), format.clone(), route, path.clone()));
        }
        Asked::Passing {
            first: Bytes::from(first),
            rest,
            length,
        }
    };

    // A streamed Chat Completions request that does not ask for its usage
    // is sent asking for it: without it the stream says nothing of what the
    // answer used. A provider that refuses what was put in (400, 422) is
    // asked once more as the caller asked, and never again with it.
    let mut with_usage: Option<(Asked, Peek)> = match &asked {
        Asked::Whole(bytes) if route == Route::Ask && streamed && format.name() == "chat" => {
            format::chat::with_usage(bytes, &peek).map(|(body, peek)| (Asked::Whole(Bytes::from(body)), peek))
        }
        _ => None,
    };

    let rules = &core.config.rules;
    // What the account answers here is held for or against it (most paths),
    // or passed on and held against nobody (an alpha endpoint beside the
    // turn): no health, sign-in, lock or binding is learned from it.
    let judges = format.judges_account(&path);
    let thread = seat.thread.clone();
    let mut bound = core.hub.accounts.bound(&thread).await;
    let mut waited = Duration::ZERO;
    let (mut attempts, mut moves) = (0u32, 0u32);
    // A provider's own refusal, kept while another way is looked for. If
    // none is found it is the answer, passed on as it came.
    let mut kept: Option<Response<FromProvider>> = None;
    // An account this request found unreachable, and what to say of it if
    // no other can serve. Nothing was sent, so another may be asked.
    let mut unreached: Option<(String, Stop)> = None;
    // Accounts that failed this request before anything of an answer
    // reached the caller: a provider's failure (5xx), a stream that ended or
    // was cut before it said anything, a first byte that did not come in
    // the shorter wait. Passed over while another account can serve it.
    let mut failed_accounts: HashSet<String> = HashSet::new();
    // What to say where the last of them gave no answer to pass on and no
    // other account can serve the request.
    let mut failed_stop: Option<Stop> = None;
    // The account whose stream said nothing, which may be asked once more
    // where no other can serve the request.
    let mut retry_same: Option<String> = None;
    // Sends whose streams ended, or were cut, before they said anything.
    let mut empty_attempts = 0u32;

    loop {
        let now = wall_now();
        let accounts = core.hub.accounts.copy().await;
        // An account that is gone takes what was held for it along.
        core.keeper.keep_only(&accounts);
        let mut down = core.board.down(now, rules.down_after);
        for name in &failed_accounts {
            if !down.contains(name) {
                down.push(name.clone());
            }
        }
        // Sends have a budget, and so do moves.
        let picked = (attempts < rules.attempts).then(|| {
            let ask = Ask {
                format: format.name(),
                model: &peek.model,
                bound: bound.as_deref(),
                waited_ms: waited.as_millis() as i64,
                may_move: moves < rules.moves,
                down: &down,
                now,
                harness: seat.harness.as_deref(),
                eligible: seat.eligible.as_deref(),
                prefer: &seat.prefer,
            };
            pick(&accounts, &ask, rules)
        });
        // What has been passed on as it arrived cannot be sent a second
        // time. Where the request can still be served, the caller is asked
        // to send it again; where it cannot, the account's own answer is
        // the answer, as for any request.
        if asked.spent() {
            let again = match &picked {
                Some(Pick::Go { .. }) => Some(1),
                Some(Pick::Wait { until, .. }) => {
                    Some(((until - now).max(1) as u64).div_ceil(1000))
                }
                _ => None,
            };
            if let Some(seconds) = again {
                let refusal = Refusal::new(
                    Fault::Again,
                    "the request was passed on as it arrived and cannot be sent a second time; send it again",
                )
                .after(seconds);
                return Err((refusal, Ended::Refused));
            }
        }
        let (name, from, why) = match picked {
            Some(Pick::Go { account, .. })
                if unreached.as_ref().is_some_and(|(name, _)| *name == account) =>
            {
                // Nothing else can serve it, and this one was just tried.
                return Err(unreached.take().expect("it was just looked at").1);
            }
            Some(Pick::Go { account, .. }) if failed_accounts.contains(&account) && retry_same.as_ref() != Some(&account) => {
                // Nothing else can serve it, and this one failed it: its
                // answer is the answer, as it came.
                if let Some(response) = kept.take() {
                    return Ok(pass_on(worker, take(flight), &format, response, hard, false, false));
                }
                return Err(failed_stop.take().unwrap_or_else(|| {
                    stop(Fault::NoRoom, format!("account `{account}` failed this request, and no other account can serve it"))
                }));
            }
            Some(Pick::Go { account, from, why }) => (account, from, why),
            _ if unreached.is_some() => {
                return Err(unreached.take().expect("it was just looked at").1);
            }
            Some(Pick::Wait { account, .. })
                if failed_accounts.contains(&account)
                    && retry_same.as_ref() != Some(&account)
                    && (kept.is_some() || failed_stop.is_some()) =>
            {
                // The account to wait for failed this request already: what
                // it said is the answer, never dropped for a wait. One whose
                // stream only said nothing is waited for: it has its one
                // more ask still to come.
                if let Some(response) = kept.take() {
                    return Ok(pass_on(worker, take(flight), &format, response, hard, false, false));
                }
                return Err(failed_stop.take().expect("it was just looked at"));
            }
            Some(Pick::Wait { until, .. }) => {
                // A short lock: wait for it, without moving.
                let wait = Duration::from_millis((until - now).max(1) as u64);
                if Instant::now() + wait < hard {
                    kept = None;
                    tokio::time::sleep(wait).await;
                    waited += wait;
                    rec(flight).waited_ms = waited.as_millis() as u64;
                    continue;
                }
                if let Some(response) = kept.take() {
                    return Ok(pass_on(worker, take(flight), &format, response, hard, false, false));
                }
                if let Some(stopped) = failed_stop.take() {
                    return Err(stopped);
                }
                let state = ModelState::Limited { until: Some(until) };
                return Err(no_room(&peek.model, &state, now));
            }
            other => {
                if let Some(response) = kept.take() {
                    return Ok(pass_on(worker, take(flight), &format, response, hard, false, false));
                }
                if let Some(stopped) = failed_stop.take() {
                    return Err(stopped);
                }
                return Err(match other {
                    Some(Pick::NoSuchModel) => stop(Fault::NoSuchModel, no_such_model(format.name(), &peek.model, seat.harness.as_deref())),
                    Some(Pick::NoRoom { state }) => no_room(&peek.model, &state, now),
                    Some(Pick::OutOfReach) => stop(
                        Fault::OutOfReach,
                        format!(
                            "no account that serves `{}` reaches this thread's project or compartment",
                            peek.model
                        ),
                    ),
                    _ => stop(
                        Fault::NoRoom,
                        "the request was sent as often as one request may be",
                    ),
                });
            }
        };
        // An account a probe found answering again takes one real request
        // first, its canary; every other waits for its word ([`Board::admit`]).
        // Woken, it looks again from the start. It waits as for a short
        // lock at most, the time it waited counted as such; past that (or
        // past its whole time), it is given up. The ask again of a stream
        // that said nothing (`retry_same`) is its canary's own second ask,
        // never parked behind the trial its first shut.
        let canary = if judges && retry_same.as_deref() != Some(name.as_str()) {
            let parked = Instant::now();
            let left = Duration::from_millis((rules.short_lock_ms - waited.as_millis() as i64).max(0) as u64);
            let admitted = admit(core, &name, hard, parked + left, failover_first_byte(waits)).await;
            let parked = parked.elapsed();
            if !parked.is_zero() {
                waited += parked;
                rec(flight).waited_ms = waited.as_millis() as u64;
            }
            match admitted {
                Admitted::Go(canary) => canary,
                Admitted::Again => continue,
                Admitted::Shut | Admitted::Parked | Admitted::TimedOut => {
                    if let Some(response) = kept.take() {
                        return Ok(pass_on(worker, take(flight), &format, response, hard, false, false));
                    }
                    if let Some(stopped) = failed_stop.take() {
                        return Err(stopped);
                    }
                    if let Some((_, stopped)) = unreached.take() {
                        return Err(stopped);
                    }
                    let now = wall_now();
                    if matches!(admitted, Admitted::Shut) {
                        // Its account's sends still fail whatever its
                        // probes find, and no other can serve it: down,
                        // and nothing more is sent to it. The caller is
                        // told when its next probe is due, and not to send
                        // the same request again before.
                        let after = core.board.probe_wait_secs(&name, now).unwrap_or(DOWN_RETRY_AFTER_SECS);
                        return Err(no_room_after(&peek.model, &ModelState::Down { since: now }, now, after));
                    }
                    if matches!(admitted, Admitted::Parked) {
                        // Its short lock's time ran out behind a canary
                        // still under way, which may yet be served: no
                        // word of the address either way, nothing sent, so
                        // the caller may send it again (Track C FU R2 m3).
                        return Err(parked_behind_canary(&name, &peek.model));
                    }
                    let refusal = Refusal::new(
                        Fault::Deadline,
                        format!("account `{name}` is being tried again with one request first, and the time this one may take ran out waiting for it"),
                    );
                    return Err((refusal, Ended::Deadline));
                }
            }
        } else {
            None
        };
        kept = None;
        failed_stop = None;
        retry_same = None;
        let Some(account) = accounts.iter().find(|a| a.name == name) else {
            return Err(stop(Fault::NoRoom, "the account picked is gone"));
        };
        // A path that does not judge its account never moves the thread off
        // the one its turns are bound to (and their prompt cache with it).
        if bound.as_deref() != Some(account.name.as_str()) && (judges || bound.is_none()) {
            if from.is_some() {
                moves += 1;
                rec(flight).moved_from = from.clone();
            }
            let binding = Binding {
                thread: thread.clone(),
                account: account.name.clone(),
                from,
                why,
                at: now,
            };
            if core.hub.accounts.bind(binding).await.is_err() {
                // No binding is made that the hub would not hear of.
                return Err(hub_away(
                    "the thread needs an account, and the hub cannot be told now which it is given; try again",
                ));
            }
            bound = Some(account.name.clone());
        }
        attempts += 1;
        {
            let rec = rec(flight);
            rec.account = Some(account.name.clone());
            rec.provider = Some(account.provider.clone()).filter(|provider| !provider.is_empty());
            rec.attempts = attempts;
            // What pill-router said is the answering attempt's alone: an
            // attempt that fails before an answer leaves none of it.
            rec.router = None;
        }
        if judges {
            core.board.trying(&account.name, now, rules);
        }
        // The trial epoch this send is of: its answer, however late, ends
        // no trial opened after it went ([`crate::server::Board::answered`]).
        let sent_epoch = core.board.epoch();
        if let Some(flight) = flight.as_mut() {
            flight.trial_epoch = sent_epoch;
            account.address.clone_into(&mut flight.address);
        }

        // Where another healthy account could serve a streamed request
        // that can be sent again, its first byte is waited for a shorter
        // while: the last account to try is waited for in full.
        let cap = (streamed && matches!(asked, Asked::Whole(_)) && attempts < rules.attempts)
            .then(|| {
                let mut passed_over = down.clone();
                passed_over.push(account.name.clone());
                let ask = Ask {
                    format: format.name(),
                    model: &peek.model,
                    bound: Some(account.name.as_str()),
                    waited_ms: waited.as_millis() as i64,
                    may_move: moves < rules.moves,
                    down: &passed_over,
                    now,
                    harness: seat.harness.as_deref(),
                    eligible: seat.eligible.as_deref(),
                    prefer: &seat.prefer,
                };
                matches!(pick(&accounts, &ask, rules), Pick::Go { account: other, .. } if !passed_over.contains(&other))
            })
            .filter(|another| *another)
            .map(|_| failover_first_byte(waits));

        let sent = match &with_usage {
            Some((asking, asking_peek)) => send(worker, account, &format, route, &parts, asking, asking_peek, &thread, hard, cap).await,
            None => send(worker, account, &format, route, &parts, &asked, &peek, &thread, hard, cap).await,
        };
        let refused_usage = with_usage.is_some() && matches!(&sent, Sent::Answer(response, _) if matches!(response.status().as_u16(), 400 | 422));
        let sent = if refused_usage {
            with_usage = None;
            drop(sent);
            send(worker, account, &format, route, &parts, &asked, &peek, &thread, hard, cap).await
        } else {
            sent
        };
        let (response, credential) = match sent {
            Sent::Answer(response, credential) => (response, credential),
            // The caller's own doing: nothing is held against anyone.
            Sent::Asker(stopped) => return Err(stopped),
            // The account moved, or went, while its credential was asked
            // for: what was said is of the account as it was, and nothing
            // was sent. The request is looked at again by the accounts as
            // they are (within the sends it has).
            Sent::NoCredential(_) if has_moved(core, account).await => continue,
            Sent::NoCredential(CredentialError::SignIn(cause)) => {
                // The account cannot be used until someone signs it in
                // again. Look for another.
                core.hub
                    .accounts
                    .learned(&account.name, Learned::SignIn { cause }, now)
                    .await;
                core.recheck().await;
                continue;
            }
            Sent::NoCredential(CredentialError::Later(why)) => {
                // Not had now, and not lost: nothing is held against the
                // account, and the caller is told to try again.
                let message = format!("account `{}` has no credential now: {why}", account.name);
                return Err(stop(Fault::NoCredential, message));
            }
            Sent::Failed(stopped) if stopped.1 == Ended::Slow && cap.is_some() => {
                // No answer head in the shorter wait, and another account
                // can serve it: it goes there. Slowness is held against no
                // account: only this request passes it over. A canary's
                // trial ends: no word, and the rest go together.
                if let Some(canary) = &canary {
                    canary.unjudged();
                }
                failed_accounts.insert(account.name.clone());
                failed_stop = Some(stopped);
                unreached = None;
                continue;
            }
            Sent::Failed(stopped) => {
                // A slow answer is not held against the account. An address
                // that could not be reached, or that cut the connection
                // before answering, is counted, and nothing more: what is
                // held against it lifts with its next answer.
                // Nor is it held against an account that has left that
                // address since: it says nothing of where it is now.
                let unreachable = stopped.1 == Ended::Unreachable;
                let left = has_left(core, &account.name, &account.address).await;
                if judges
                    && !left
                    && (unreachable || stopped.1 == Ended::Cut)
                    && core.board.failed(&account.name, &account.address, now, rules, sent_epoch)
                {
                    core.recheck().await;
                }
                // A canary that ended with no verdict of its address (slow,
                // silent, out of time) ends its trial: the rest go together.
                if let Some(canary) = canary.as_ref().filter(|_| matches!(stopped.1, Ended::Slow | Ended::Silent | Ended::Deadline)) {
                    canary.unjudged();
                }
                // The request is not sent again, with two exceptions, both
                // where it never reached the address. The account has left
                // that address: the request may go to where it is now.
                if unreachable && left && !asked.spent() && attempts < rules.attempts && Instant::now() < hard {
                    failed_stop = Some(stopped);
                    unreached = None;
                    continue;
                }
                // Or the address is known not to be answering: another
                // account may serve it.
                if unreachable
                    && unreached.is_none()
                    && !asked.spent()
                    && core.board.is_down(&account.name, rules.down_after)
                {
                    failed_accounts.insert(account.name.clone());
                    unreached = Some((account.name.clone(), stopped));
                    continue;
                }
                return Err(stopped);
            }
        };
        rec(flight).first_byte_ms = Some(arrived.elapsed().as_millis() as u64);

        let status = response.status().as_u16();
        // What pill-router said of this answer's route and cache, where it
        // is pill-router answering: the last attempt's is the request's.
        rec(flight).router = router_said_of(response.headers());
        // A refusal is read, up to a point, before it is judged: Google says
        // in the body when to try again. What was read goes on with the rest.
        let (response, said) = read_refusal(response, status).await;
        let after = response
            .headers()
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| retry_after(value, now));
        let hint = limit_hint(status, response.headers(), &said, now).map(|ms| Duration::from_millis(ms.max(0) as u64));
        let judged = match verdict(status, hint.or(after)) {
            // Where the account is not judged, a refusal or a "try later" is
            // the provider's answer, passed on as it came. A failure (5xx)
            // may still go to another account.
            Verdict::Refused | Verdict::TryLater { .. } | Verdict::Spent if !judges => Verdict::Fine,
            judged => judged,
        };
        // A stream the caller asked for is judged once it has shown what it
        // is: only an answer that ends with its last event has answered. A
        // path answered whole never is.
        let stream_ok = judges
            && judged == Verdict::Fine
            && status < 400
            && route == Route::Ask
            && format.streamed_by_path(&path) != Some(false)
            && is_event_stream(response.headers());
        // A failure (5xx) the upstream says is final (`x-should-retry:
        // false`): its answer to this request, not the account failing. Its
        // address answered, so nothing is held against it; another healthy
        // account may still serve the request (pill-router's credit
        // reservation 503, its web-search 502). Only pill-router's empty
        // completion on every target it tried is the same wherever it is
        // sent: no other account is asked it.
        let final_failure = judged == Verdict::Failed && says_no_retry(response.headers());
        let same_everywhere = final_failure && status == 502 && is_empty_completion_refusal(&said);
        // pill-router's own 503 for one model it has no room for (a dry
        // pool, every target failing, its credit run out) while it keeps
        // serving the others: its address answered, so nothing is held
        // against the account, which serves its other models still, and a
        // probe's trial is never shut by it. Another healthy account may
        // still serve the request; with none, the router's 503 is the
        // answer, its `retry-after` with it.
        let model_capacity_refusal = judged == Verdict::Failed
            && status == 503
            && (has_pill_router_error(response.headers()) || is_router_model_capacity_refusal(&said));
        // Once the account has moved, to another address or to another
        // credential at the same one, what was said here says nothing of its
        // limits or its key as they are now. Whether its address answers is
        // apart from that: a failure is held against the address, whatever
        // the credential, until the account has left it.
        let moved = has_moved(core, account).await;
        let left = has_left(core, &account.name, &account.address).await;
        let changed = match judged {
            _ if !judges || stream_ok => false,
            Verdict::Failed if !final_failure && !model_capacity_refusal => {
                !left && core.board.failed(&account.name, &account.address, now, rules, sent_epoch)
            }
            _ => address_answered(core, &account.name, &account.address, left, sent_epoch),
        };
        match judged {
            Verdict::Failed if same_everywhere => {
                if changed {
                    core.recheck().await;
                }
                // Passed on as it came, `x-should-retry: false` with it.
                return Ok(pass_on(worker, take(flight), &format, response, hard, false, false));
            }
            Verdict::Failed => {
                if changed {
                    core.recheck().await;
                }
                // The provider failed, and nothing of it has reached the
                // caller. Another healthy account may serve the request,
                // where it can be sent again; this one is never asked
                // again (unless it is at another address now, which has
                // not failed this request), and nothing is learned against
                // it. Where none can, this answer is the answer, as it came.
                // Only a request held whole is sent again: the rest of one
                // passed on as it arrives may still be being read by the
                // account that failed.
                if matches!(asked, Asked::Whole(_)) && attempts < rules.attempts && Instant::now() < hard {
                    if !left {
                        failed_accounts.insert(account.name.clone());
                    }
                    failed_stop = None;
                    retry_same = None;
                    unreached = None;
                    kept = Some(response);
                    continue;
                }
                return Ok(pass_on(worker, take(flight), &format, response, hard, false, false));
            }
            Verdict::Fine if stream_ok => {
                let peeked = peek_stream(format.as_ref(), response, waits.silence(), hard).await;
                // Looked at again: it may have moved while its stream was
                // waited for.
                let moved = has_moved(core, account).await;
                let left = has_left(core, &account.name, &account.address).await;
                match peeked {
                    Peeked::Commit(response) => {
                        if !moved {
                            core.board.served(&account.name, &peek.model, sent_epoch);
                        }
                        // An account counted as not answering has begun to
                        // answer: it is up again now, not once its stream
                        // ends (three streams cut short in a row on an
                        // account that answers still count it down).
                        if core.board.is_down(&account.name, rules.down_after)
                            && address_answered(core, &account.name, &account.address, left, sent_epoch)
                        {
                            core.recheck().await;
                        }
                        // The usage the gateway asked for, the caller not,
                        // is not passed on.
                        return Ok(pass_on(worker, take(flight), &format, response, hard, with_usage.is_some(), true));
                    }
                    Peeked::Empty { cut } => {
                        // An answer that said nothing is no answer: never
                        // passed off as a whole one. From an address the
                        // account has left, it is not counted against it,
                        // and the request may go to where it is now.
                        if !left {
                            if core.board.failed(&account.name, &account.address, now, rules, sent_epoch) {
                                core.recheck().await;
                            }
                            failed_accounts.insert(account.name.clone());
                        }
                        empty_attempts += 1;
                        let message = if cut {
                            format!("the connection to account `{}` was cut before its answer said anything", account.name)
                        } else {
                            format!("account `{}` ended its answer before it said anything", account.name)
                        };
                        let stopped = (Refusal::new(Fault::Cut, message), Ended::Cut);
                        if empty_attempts >= PEEK_ATTEMPTS
                            || !matches!(asked, Asked::Whole(_))
                            || attempts >= rules.attempts
                            || Instant::now() >= hard
                        {
                            return Err(stopped);
                        }
                        failed_stop = Some(stopped);
                        retry_same = (!left).then(|| account.name.clone());
                        unreached = None;
                        continue;
                    }
                    Peeked::Silent if cap.is_some() => {
                        // Nothing but comments for the silence a stream may
                        // keep, and another account can serve it (`cap`:
                        // the request is held whole and another healthy
                        // account would take it). A silence is held against
                        // no account: only this request passes it over. A
                        // canary's trial ends: no word, and the rest go.
                        if let Some(canary) = &canary {
                            canary.unjudged();
                        }
                        failed_accounts.insert(account.name.clone());
                        let message = format!("account `{}` said nothing of its answer in time", account.name);
                        failed_stop = Some((Refusal::new(Fault::Silent, message), Ended::Silent));
                        unreached = None;
                        continue;
                    }
                    Peeked::Silent => {
                        // A silence is not held against the account.
                        if address_answered(core, &account.name, &account.address, left, sent_epoch) {
                            core.recheck().await;
                        }
                        let refusal = Refusal::new(Fault::Silent, "the provider's answer went silent before it said anything and was given up on");
                        return Err((refusal, Ended::Silent));
                    }
                    Peeked::Deadline => {
                        // No verdict of the address: a canary's trial ends.
                        if let Some(canary) = &canary {
                            canary.unjudged();
                        }
                        let refusal = Refusal::new(Fault::Deadline, "the time a request may take ran out before the answer said anything");
                        return Err((refusal, Ended::Deadline));
                    }
                }
            }
            Verdict::Fine => {
                if status < 400 && judges && !moved {
                    core.board.served(&account.name, &peek.model, sent_epoch);
                }
                if changed {
                    core.recheck().await;
                }
                // A context overflow in words the callers' overflow
                // detection does not know is said in the words it does.
                let response = name_overflow(format.as_ref(), response, &said);
                // The usage the gateway asked for, the caller not, is not
                // passed on.
                return Ok(pass_on(worker, take(flight), &format, response, hard, with_usage.is_some(), false));
            }
            // Of the account before it moved: no lock is set, its limits are
            // not said to be out of date, and its key, not the one it has
            // now, is not renewed. What the models are told to
            // be is worked out again below, as after any refusal.
            Verdict::TryLater { .. } | Verdict::Spent | Verdict::Refused if moved => {}
            Verdict::TryLater { after } => {
                let in_a_row = core.board.put_off(&account.name, &peek.model);
                let mut lock_ms = after
                    .map_or_else(|| untimed_lock(rules, in_a_row), |d| d.as_millis() as i64)
                    .max(1);
                let mut cause = format!("the provider answered {status}");
                // The strike breaker: refused again and again while its
                // quota reads free, its figures are not trusted for a while.
                if status == 429
                    && core.board.strike(&account.name, &peek.model, now) >= STRIKES
                    && quota_reads_free(account, &peek.model)
                {
                    lock_ms = lock_ms.max(STRIKE_LOCK_MS);
                    cause = STRIKE_CAUSE.to_owned();
                }
                let learned = Learned::Locked {
                    model: peek.model.clone(),
                    until: now + lock_ms,
                    cause,
                };
                core.hub.accounts.learned(&account.name, learned, now).await;
                // What the hub last read of its limits may be out of date.
                core.ledger.note(Note::QuotaStale(account.name.clone()));
            }
            Verdict::Spent => {
                // Out of what it pays with, for this model. An API key or a
                // router serves many models, and one model's 402 says
                // nothing of the rest: only this model is locked. And for a
                // while, never for good: nothing reads an API key's limits
                // to say when it is back, so the lock ends by itself, longer
                // for each 402 in a row (B73).
                // Its own count, apart from 429s'. A 402 from a request
                // already in flight when an earlier one set the lock neither
                // grows the count nor moves the lock's end; it only puts the
                // lock back where the hub no longer holds it (a passing key
                // test lifts locks the gateway set).
                let until = match core.board.spent(&account.name, &peek.model, now, rules) {
                    SpentLock::New(until) => Some(until),
                    SpentLock::Held(until) => {
                        let accounts = core.hub.accounts.copy().await;
                        let held = accounts.iter().find(|a| a.name == account.name).is_some_and(|a| {
                            if peek.model.is_empty() {
                                a.state == AccountState::Limited && a.until.is_some_and(|u| u > now)
                            } else {
                                a.locks.iter().any(|lock| lock.model == peek.model && lock.until > now)
                            }
                        });
                        (!held).then_some(until)
                    }
                };
                if let Some(until) = until {
                    let cause = format!("the provider answered {status}");
                    let learned = if peek.model.is_empty() {
                        Learned::Limited { until: Some(until), cause }
                    } else {
                        Learned::Locked { model: peek.model.clone(), until, cause }
                    };
                    core.hub.accounts.learned(&account.name, learned, now).await;
                }
            }
            Verdict::Refused => {
                // One renewal, shared by every request on this account.
                // Only a renewal refused for good signs the account out: one
                // that could not be had now passes it over for a while.
                let learned = match core.keeper.renew(account, &credential, now).await {
                    Ok(newer) if newer.version > credential.version => None,
                    Ok(_) => Some(Learned::SignIn {
                        cause: format!(
                            "the provider answered {status} and no newer credential could be had"
                        ),
                    }),
                    Err(CredentialError::SignIn(why)) => Some(Learned::SignIn {
                        cause: format!("the provider answered {status}: {why}"),
                    }),
                    Err(CredentialError::Later(why)) => Some(Learned::Limited {
                        until: Some(now + RENEWAL_COOLDOWN_MS),
                        cause: format!(
                            "the provider answered {status}, and its credential could not be renewed now: {why}"
                        ),
                    }),
                };
                if let Some(learned) = learned {
                    // Looked at again: it may have moved while it renewed.
                    if !has_moved(core, account).await {
                        core.hub.accounts.learned(&account.name, learned, now).await;
                    }
                }
            }
        }
        core.recheck().await;
        kept = Some(response);
    }
}

/// Whether `account`, as a request took it, is no longer among the
/// accounts: gone, made anew, or now with another address or credential.
async fn has_moved(core: &Core, account: &AccountView) -> bool {
    !Holder::of(account).is_in(&account.name, &core.hub.accounts.copy().await)
}

/// Whether the account `name` is no longer at `address`: gone, or reached at
/// another. One that only names another credential now has moved
/// ([`has_moved`]), and has not left.
pub(crate) async fn has_left(core: &Core, name: &str, address: &str) -> bool {
    let accounts = core.hub.accounts.copy().await;
    !accounts.iter().any(|account| account.name == name && account.address.trim() == address.trim())
}

/// A send of trial epoch `sent` to the account was answered by `address`,
/// which it has `left` since or not. Returns true when that changes whether
/// it counts as answering: an address it has left lifts only what was held
/// against it there.
fn address_answered(core: &Core, name: &str, address: &str, left: bool, sent: u64) -> bool {
    let down_after = core.config.rules.down_after;
    if left {
        core.board.answered_before_move(name, address, down_after)
    } else {
        core.board.answered(name, down_after, sent)
    }
}

// ------------------------------------------------------- a provider's answer

/// A provider's answer body: as it comes, or with its first part read
/// already (a refusal read before it was judged) and the rest after it.
pub(crate) enum FromProvider {
    Live(Incoming),
    Read { first: Option<Bytes>, rest: Option<Incoming> },
}

impl Body for FromProvider {
    type Data = Bytes;
    type Error = hyper::Error;

    fn poll_frame(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, hyper::Error>>> {
        match self.get_mut() {
            FromProvider::Live(body) => Pin::new(body).poll_frame(cx),
            FromProvider::Read { first, rest } => {
                if let Some(first) = first.take().filter(|b| !b.is_empty()) {
                    return Poll::Ready(Some(Ok(Frame::data(first))));
                }
                match rest {
                    Some(body) => Pin::new(body).poll_frame(cx),
                    None => Poll::Ready(None),
                }
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        match self {
            FromProvider::Live(body) => body.is_end_stream(),
            FromProvider::Read { first, rest } => first.as_ref().is_none_or(|b| b.is_empty()) && rest.as_ref().is_none_or(|b| b.is_end_stream()),
        }
    }

    fn size_hint(&self) -> SizeHint {
        match self {
            FromProvider::Live(body) => body.size_hint(),
            FromProvider::Read { first, rest: None } => SizeHint::with_exact(first.as_ref().map_or(0, |b| b.len() as u64)),
            FromProvider::Read { .. } => SizeHint::default(),
        }
    }
}

/// Reads up to [`ERROR_BODY_MOST`] of a refusal (any status from 400), and
/// gives the answer back with what was read still in front of the rest.
/// A success is not read here.
async fn read_refusal(response: Response<Incoming>, status: u16) -> (Response<FromProvider>, Vec<u8>) {
    let (head, mut body) = response.into_parts();
    if status < 400 {
        return (Response::from_parts(head, FromProvider::Live(body)), Vec::new());
    }
    let mut said = Vec::new();
    let mut ended = false;
    let by = Instant::now() + ERROR_BODY_WITHIN;
    while said.len() < ERROR_BODY_MOST {
        match tokio::time::timeout_at(by.into(), body.frame()).await {
            Ok(Some(Ok(frame))) => {
                if let Ok(data) = frame.into_data() {
                    said.extend_from_slice(&data);
                }
            }
            Ok(None) => {
                ended = true;
                break;
            }
            // Broken off, or slow: judged by what came.
            Ok(Some(Err(_))) | Err(_) => break,
        }
    }
    let first = Some(Bytes::from(said.clone()));
    let rest = (!ended).then_some(body);
    let mut head = head;
    if ended {
        // Whole now: its length is what was read.
        head.headers.insert(CONTENT_LENGTH, HeaderValue::from(said.len() as u64));
    }
    (Response::from_parts(head, FromProvider::Read { first, rest }), said)
}

/// The speed an answer ran at, as its record keeps it: pill-router's word
/// first (`x-pill-router-speed`, on every committed answer to a request
/// that asked for one), so a request it downgraded records as `standard`
/// (none), never as the speed asked; else the provider's own (`fast` in
/// its usage). None is `standard`.
fn applied_speed(router: Option<&pill_proto::usage::RouterSaid>, provider_fast: Option<bool>) -> Option<String> {
    match router.and_then(|said| said.speed.as_deref()) {
        Some(speed) => (speed != pill_proto::catalog::STANDARD_SPEED).then(|| speed.to_owned()),
        None => (provider_fast == Some(true)).then(|| "fast".to_owned()),
    }
}

/// The `x-pill-router-*` headers of an answer, each kept only when of its
/// shape ([`pill_proto::usage::router_said`]); none for any other answer.
fn router_said_of(headers: &hyper::http::HeaderMap) -> Option<pill_proto::usage::RouterSaid> {
    pill_proto::usage::router_said(
        headers
            .iter()
            .filter(|(name, _)| name.as_str().starts_with(pill_proto::usage::ROUTER_HEADER_PREFIX))
            .filter_map(|(name, value)| Some((name.as_str(), value.to_str().ok()?))),
    )
}

// ------------------------------------------- a stream, before it is passed on

/// Whether an answer is a stream of server-sent events.
fn is_event_stream(headers: &hyper::http::HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim_start().to_ascii_lowercase().starts_with("text/event-stream"))
}

/// How long a streamed request's first byte is waited for where another
/// healthy account could serve it: half the whole wait, and at most
/// [`FAILOVER_FIRST_BYTE`].
fn failover_first_byte(waits: &crate::waits::Waits) -> Duration {
    (waits.first_byte(true) / 2).min(FAILOVER_FIRST_BYTE)
}

/// What the first part of a streamed answer showed.
enum Peeked {
    /// It said something, or more of it came than is held back: the answer,
    /// every byte read so far in front of the rest, to be passed on.
    Commit(Response<FromProvider>),
    /// It ended (`cut`: its connection broke) before it said anything.
    Empty { cut: bool },
    /// Nothing but comments came for [`crate::waits::Waits::silence`].
    Silent,
    /// The request's whole time ran out.
    Deadline,
}

/// Reads a streamed answer to a model request, before the caller is
/// answered, until it says something ([`PeekEvent::Substantive`]): an
/// answer that ends, or is cut, having said nothing can then be asked of
/// another account, or of the same one again, and is never passed off as a
/// whole one. What it reads is held, at most [`PEEK_MAX_BYTES`] or
/// [`PEEK_MAX_EVENTS`], and passed on byte for byte in front of the rest.
/// A run of [`PEEK_PULSES`] of the provider's signs that it is working on
/// the answer ends it too.
///
/// Comments (`: ping`) keep a line open and say nothing: they do not end a
/// silence.
async fn peek_stream(
    format: &dyn Format,
    response: Response<FromProvider>,
    silence: Duration,
    hard: Instant,
) -> Peeked {
    let (head, body) = response.into_parts();
    let mut body = match body {
        FromProvider::Live(body) => body,
        // Part of it read already: it is passed on as it is.
        read => return Peeked::Commit(Response::from_parts(head, read)),
    };
    let mut held: Vec<u8> = Vec::new();
    let mut scan = SseScan::default();
    let mut events = 0usize;
    let mut pulses = 0usize;
    let mut said = false;
    // When something other than a comment last came.
    let mut live_at: Option<Instant> = None;
    let began = Instant::now();
    let commit = |held: Vec<u8>, rest: Option<Incoming>| {
        let body = FromProvider::Read { first: Some(Bytes::from(held)), rest };
        Peeked::Commit(Response::from_parts(head, body))
    };
    loop {
        let now = Instant::now();
        if now >= hard {
            return Peeked::Deadline;
        }
        let quiet_since = live_at.unwrap_or(began);
        if now.duration_since(quiet_since) >= silence {
            return Peeked::Silent;
        }
        let wake = hard.min(quiet_since + silence);
        tokio::select! {
            frame = body.frame() => match frame {
                Some(Ok(frame)) => {
                    let Ok(data) = frame.into_data() else {
                        continue;
                    };
                    let live = scan.live();
                    scan.feed(&data, |name, event| {
                        events += 1;
                        said |= format.peek_event_kept(name, event) == PeekEvent::Substantive;
                        pulses += usize::from(!said && event.joined().is_some_and(|whole| format.pulse(name, &whole)));
                    });
                    if scan.live() > live {
                        live_at = Some(Instant::now());
                    }
                    held.extend_from_slice(&data);
                    if said || pulses >= PEEK_PULSES || held.len() >= PEEK_MAX_BYTES || events >= PEEK_MAX_EVENTS {
                        return commit(held, Some(body));
                    }
                }
                // A cut before anything was said: whatever came of an event
                // is a fragment, never passed off as an answer.
                Some(Err(_)) => return Peeked::Empty { cut: true },
                // The end. A last event the stream did not close with a
                // blank line is read as if it had, if it is whole JSON (a
                // fragment of one says nothing): if it says something, the
                // answer is passed on as far as it came, and its end is
                // judged as any stream's ([`Carrier::carry`]).
                None => {
                    scan.feed(b"\n\n", |name, event| {
                        let whole = event.joined().is_some_and(|data| {
                            data.trim_ascii() == b"[DONE]" || serde_json::from_slice::<serde_json::Value>(&data).is_ok()
                        });
                        said |= whole && format.peek_event_kept(name, event) == PeekEvent::Substantive;
                    });
                    if said {
                        return commit(held, None);
                    }
                    return Peeked::Empty { cut: false };
                }
            },
            _ = tokio::time::sleep_until(wake.into()) => {}
        }
    }
}

// ------------------------------------------------- a context overflow, named

/// Provider wordings of a 400 for a request over the model's context window
/// that the callers' own overflow detection does not know (lower case). A
/// harness that does not see an overflow never compacts: every later turn
/// sends the same input again and is refused again.
///
/// Kept to wordings seen live that say nothing else: Lyber's "Model rejected
/// the request or context limits" (P0-D). A refusal of another kind (a bad
/// tool call, a bad argument, an unknown model, a key, a limit, a safety
/// refusal) never says it.
const UNNAMED_OVERFLOW: &[&str] = &["model rejected the request or context limits"];

/// Wordings the callers already read as a context overflow (lower case),
/// as substrings of the error's message: pi-ai's overflow patterns, the Pi
/// driver's overflow backstop and Claude Code all know both. A refusal saying
/// one is passed on as it came, and a named overflow says both, so nothing is
/// named twice.
///
/// Only these two: pi-ai reads the message alone (an OpenAI `code` it never
/// sees), and its other patterns need more than a phrase ("maximum context
/// length is N tokens", "input is too long for requested model"), so a body
/// with Lyber's words and only one of those is still named.
const NAMED_OVERFLOW: &[&str] = &["exceeds the context window", "prompt is too long"];

/// Wordings of a rate limit, throttling or unavailability (lower case): a
/// refusal saying one of them is never named an overflow, as compacting
/// would not help it. As the Pi driver's `RATE_LIMIT_PHRASES` and pi-ai's
/// `NON_OVERFLOW_PATTERNS`.
const NOT_OVERFLOW: &[&str] = &[
    "rate limit",
    "rate_limit",
    "per min",
    "throttl",
    "too many requests",
    "service unavailable",
    "quota",
    "overloaded",
];

/// What every named overflow begins with: both of the wordings the callers
/// know best ("exceeds the context window", "prompt is too long").
const OVERFLOW_LEAD: &str = "Input exceeds the context window (prompt is too long).";

/// The most of the provider's own words a named overflow keeps, in chars.
const OVERFLOW_WORDS_MOST: usize = 512;

/// Whether a refusal's body reads as a context overflow in words the callers
/// do not know (case aside). Each list is looked for both in the body as it
/// came and in the provider's words ([`provider_words`]): a JSON escape can
/// split a phrase in the body (`rate\nlimit`) that reads whole in the words.
fn unnamed_overflow(said: &[u8]) -> bool {
    let body = String::from_utf8_lossy(said).to_lowercase();
    let words = provider_words(said).to_lowercase();
    let says = |phrases: &[&str]| {
        phrases
            .iter()
            .any(|p| body.contains(p) || words.contains(p))
    };
    says(UNNAMED_OVERFLOW) && !says(NAMED_OVERFLOW) && !says(NOT_OVERFLOW)
}

/// Whether some text says one of [`UNNAMED_OVERFLOW`] (case aside).
fn says_unnamed_overflow(text: &str) -> bool {
    let text = text.to_lowercase();
    UNNAMED_OVERFLOW.iter().any(|p| text.contains(p))
}

/// Text on one line: control characters and runs of white space are one
/// space, and none at either end.
fn one_line(text: &str) -> String {
    let spaced = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The provider's own words in a refusal: the first of a JSON error body's
/// `error.message`, `error`, `message` or `detail` that is not blank and says
/// one of [`UNNAMED_OVERFLOW`]; else the body's whole text, as where the
/// words are nested deeper (a router's `{"error":{"message":"Provider
/// returned error","metadata":{"raw":"..."}}}`). One line, without control
/// characters, at most [`OVERFLOW_WORDS_MOST`] chars.
fn provider_words(said: &[u8]) -> String {
    let field = serde_json::from_slice::<serde_json::Value>(said)
        .ok()
        .and_then(|value| {
            let error = value.get("error");
            [
                error.and_then(|e| e.get("message")),
                error,
                value.get("message"),
                value.get("detail"),
            ]
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .map(one_line)
            .find(|words| !words.is_empty() && says_unnamed_overflow(words))
        });
    let words = field.unwrap_or_else(|| one_line(&String::from_utf8_lossy(said)));
    match words.char_indices().nth(OVERFLOW_WORDS_MOST) {
        Some((at, _)) => format!("{}…", &words[..at]),
        None => words,
    }
}

/// A provider's 400 that reads as a context overflow in words the callers
/// do not know ([`UNNAMED_OVERFLOW`]), said again in this format's words for
/// one ([`Format::context_overflow`]) with the provider's own words kept.
/// Still the provider's: the status stays 400 and `pass_on` marks it
/// `x-pill-origin: provider`. Any other answer, a stream, or a body not
/// sent as it is (`content-encoding`) is given back as it came.
///
/// The body is judged on what [`read_refusal`] read of it. Where that was
/// not the whole of it, the rest is left unread and dropped: the caller
/// gets the named overflow alone.
fn name_overflow(
    format: &dyn Format,
    response: Response<FromProvider>,
    said: &[u8],
) -> Response<FromProvider> {
    let headers = response.headers();
    let streamed = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("text/event-stream")
        });
    let encoded = headers.get(CONTENT_ENCODING).is_some_and(|value| {
        !value
            .to_str()
            .is_ok_and(|value| value.trim().eq_ignore_ascii_case("identity"))
    });
    if response.status() != StatusCode::BAD_REQUEST
        || streamed
        || encoded
        || !unnamed_overflow(said)
    {
        return response;
    }
    let message = format!(
        "{OVERFLOW_LEAD} The provider said: {}",
        provider_words(said)
    );
    let body = format.context_overflow(&message);
    // Whatever was not read of the provider's body goes with it.
    let (mut head, _) = response.into_parts();
    head.headers.remove(CONTENT_ENCODING);
    head.headers.remove(TRANSFER_ENCODING);
    head.headers
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    head.headers
        .insert(CONTENT_LENGTH, HeaderValue::from(body.len() as u64));
    Response::from_parts(
        head,
        FromProvider::Read {
            first: Some(Bytes::from(body)),
            rest: None,
        },
    )
}

/// What a caller refused for accounts not answering is told to wait, where
/// no probe of theirs is known to be due sooner.
const DOWN_RETRY_AFTER_SECS: u64 = 30;

/// What a caller whose request waited its short lock behind an account's
/// canary is told to wait before sending it again.
const PARKED_RETRY_AFTER_SECS: u64 = 5;

/// A request that waited behind the canary of `account`'s trial
/// ([`Admitted::Parked`]) as long as a short lock may, with no word of the
/// address yet: refused with nothing sent, and free to be sent again (no
/// `x-should-retry: false`): the canary may yet be served.
fn parked_behind_canary(account: &str, model: &str) -> Stop {
    let refusal = Refusal::new(
        Fault::NoRoom,
        format!("account `{account}` serving `{model}` is being tried again with one request first, and this request's short wait for that answer ran out with nothing sent; try again in {PARKED_RETRY_AFTER_SECS} s"),
    )
    .after(PARKED_RETRY_AFTER_SECS);
    (refusal, Ended::Refused)
}

fn no_room(model: &str, state: &ModelState, now: Millis) -> Stop {
    no_room_after(model, state, now, DOWN_RETRY_AFTER_SECS)
}

/// [`no_room`], a caller refused for accounts not answering told to wait
/// `down_after` seconds.
fn no_room_after(model: &str, state: &ModelState, now: Millis, down_after: u64) -> Stop {
    let refusal = match state {
        ModelState::Limited { until: Some(until) } => {
            let seconds = ((until - now).max(1) as u64).div_ceil(1000);
            Refusal::new(
                Fault::NoRoom,
                format!("every account that serves `{model}` is at a limit; try again in {seconds} s"),
            )
            .after(seconds)
        }
        ModelState::Limited { until: None } => Refusal::new(
            Fault::NoRoom,
            format!("every account that serves `{model}` is at a limit, with no end known"),
        ),
        ModelState::SignIn => Refusal::new(
            Fault::NoRoom,
            format!("every account that serves `{model}` needs signing in again"),
        ),
        ModelState::Off => Refusal::new(
            Fault::NoRoom,
            format!("every account that serves `{model}` is switched off"),
        ),
        // Every account that serves it is not answering: its SDK sending the
        // same request again on its own backoff only lands on the same
        // refusal, and keeps its turn silent meanwhile. It is told at once.
        ModelState::Down { .. } => Refusal::new(
            Fault::NoRoom,
            format!("every account that serves `{model}` is not answering right now"),
        )
        .after(down_after)
        .no_retry(),
        ModelState::Up => Refusal::new(
            Fault::NoRoom,
            format!("the thread's account cannot serve `{model}` now, and this request may not move it again"),
        )
        .after(30),
    };
    (refusal, Ended::Refused)
}

// --------------------------------------------------------------------- send

enum Sent {
    /// The provider answered. The credential is the one that was used.
    Answer(Response<Incoming>, Credential),
    NoCredential(CredentialError),
    Failed(Stop),
    /// The rest of the request could not be passed on, and that was the
    /// caller's doing.
    Asker(Stop),
}

/// Sends the request to one account and waits for the head of its answer.
#[allow(clippy::too_many_arguments)]
async fn send(
    worker: &Arc<Worker>,
    account: &AccountView,
    format: &Arc<dyn Format>,
    route: Route,
    parts: &Parts,
    asked: &Asked,
    peek: &Peek,
    _thread: &pill_proto::ThreadId,
    hard: Instant,
    first_byte_cap: Option<Duration>,
) -> Sent {
    let core = &worker.core;
    let via = Via::of(account);
    // A sign-in is never reached through the gateway: its token is not even
    // fetched, so it can never be put on a request as a key.
    if !via.sendable() {
        let message = format!("account `{}` is a sign-in: its harness runs on it directly, never through the hub; nothing was sent", account.name);
        return Sent::Failed((Refusal::new(Fault::Unreachable, message), Ended::Refused));
    }
    let credential = match core.keeper.get(account, wall_now()).await {
        Ok(credential) => credential,
        Err(error) => return Sent::NoCredential(error),
    };

    // What changes: the model's name where the account calls it something
    // else, the key, and thinking asked for in a way the model there
    // refuses. Every other byte goes on as it came.
    let there = account
        .models
        .get(&peek.model)
        .map_or(peek.model.as_str(), String::as_str);
    let renamed = |part: &Bytes| {
        if there == peek.model || peek.model_in == ModelIn::Path {
            part.clone()
        } else {
            Bytes::from(format::with_model(part, peek, there))
        }
    };
    let mut converted = false;
    let out = match asked {
        Asked::Whole(bytes) => {
            let mut out = renamed(bytes);
            // By the model's name there: another account may serve the same
            // request with a model that thinks another way.
            if format.name() == "messages" {
                if let Some(thinking) = format::messages::normalize_thinking(&out, there) {
                    converted = thinking.converted;
                    out = Bytes::from(thinking.body);
                }
            }
            Outgoing::Whole(Some(out))
        }
        Asked::Passing {
            first,
            rest,
            length,
        } => {
            // The model is named in the first part, so that is where its
            // name is changed, and the whole is longer or shorter by that.
            let out = renamed(first);
            let left = length.map(|whole| whole - first.len() as u64 + out.len() as u64);
            // Set when the account first asks for the rest, after it has
            // been reached: the time that takes is not the caller's.
            let late = Box::pin(tokio::time::sleep_until(rest.lock().due().into()));
            Outgoing::Passing {
                first: Some(out),
                rest: rest.clone(),
                late,
                waiting: false,
                left,
                suffix: None,
            }
        }
    };
    let asked_path = parts.uri.path_and_query().map_or("/", |p| p.as_str());
    // The caller's token goes no further, whichever part of the address it came in.
    let asked_path = format.strip_query_token(asked_path);
    let asked_path = match peek.model_in {
        ModelIn::Path if there != peek.model => std::borrow::Cow::Owned(format::path_with_model(&asked_path, &peek.model, there)),
        _ => asked_path,
    };
    let Ok(uri) = subscription::join(&account.address, &asked_path).parse::<hyper::Uri>()
    else {
        let message = format!(
            "account `{}` has an address that cannot be called",
            account.name
        );
        return Sent::Failed((
            Refusal::new(Fault::Unreachable, message),
            Ended::Unreachable,
        ));
    };
    if let Err(why) = via.may_reach_for(&uri, Some(account)) {
        let message = format!("account `{}`: {why}", account.name);
        return Sent::Failed((
            Refusal::new(Fault::Unreachable, message),
            Ended::Unreachable,
        ));
    }
    let mut headers = parts.headers.clone();
    strip_hops(&mut headers);
    let whence: Vec<HeaderName> = headers.keys().filter(|name| says_whence(name)).cloned().collect();
    for name in whence {
        headers.remove(name);
    }
    headers.remove(HOST);
    headers.remove(CONTENT_LENGTH);
    headers.remove("expect");
    // The caller's token goes no further, whichever header it came in.
    for known in &core.formats {
        for name in known.token_headers() {
            headers.remove(*name);
        }
    }
    if converted {
        format::messages::drop_interleaved_beta(&mut headers);
    }
    // Asked for as it is, so the sizes in the answer can be read.
    headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
    let how = account.key_in.clone().unwrap_or_else(|| format.key_in());
    if let Err(why) = via.put(&mut headers, &how, &credential) {
        return Sent::NoCredential(CredentialError::Later(why));
    }
    let mut request = Request::new(out);
    *request.method_mut() = parts.method.clone();
    *request.uri_mut() = uri;
    *request.headers_mut() = headers;

    // The answer's first byte is waited for from when the last of the
    // request went out. A request held whole goes out at once. One that is
    // passed on as it arrives has until its own time to arrive, and what it
    // asks for, a stream or not, may only be known when it has. Where
    // another account could serve it, the wait is no longer than the cap.
    let waits = &core.config.waits;
    let began = Instant::now();
    let capped = |first_byte: Duration| first_byte_cap.map_or(first_byte, |cap| first_byte.min(cap));
    let wait = || match asked {
        Asked::Whole(_) => {
            let first_byte = capped(waits.first_byte(route == Route::Ask && format.is_streamed(parts.uri.path(), peek.stream)));
            (began + first_byte, first_byte)
        }
        Asked::Passing { rest, .. } => {
            let rest = rest.lock();
            let streamed = route == Route::Ask && format.is_streamed(parts.uri.path(), rest.reading.stream());
            let first_byte = capped(waits.first_byte(streamed));
            // Until the rest is in, the wait is the caller's, and moves
            // as the caller sends. Never from before this request was
            // made: the gateway's own work before it (the hub, a lock,
            // the credential, the connect) is not the account's.
            (rest.done.unwrap_or_else(|| rest.due().max(began)) + first_byte, first_byte)
        }
    };
    let answering = worker.client.request(request);
    tokio::pin!(answering);
    let (answered, first_byte) = loop {
        let (until, first_byte) = wait();
        let until = until.min(hard);
        if Instant::now() >= until {
            break (Err(()), first_byte);
        }
        tokio::select! {
            answered = &mut answering => break (Ok(answered), first_byte),
            // Looked at again: the last of the request may have gone out
            // meanwhile, and the wait begun.
            _ = tokio::time::sleep_until(until.into()) => {}
        }
    };
    if let Ok(Err(_)) = &answered {
        if let Some(stopped) = asked.fault(core) {
            return Sent::Asker(stopped);
        }
    }
    match answered {
        Ok(Ok(response)) => Sent::Answer(response, credential),
        Ok(Err(error)) if error.is_connect() => {
            let message = match upstream::tls_failure(&error) {
                // Nothing was sent: the key goes only to an address that
                // has shown a certificate the gateway accepts.
                Some(why) => format!(
                    "account `{}` could not be reached at its address: the TLS handshake failed, and nothing was sent ({why})",
                    account.name
                ),
                None => format!(
                    "account `{}` could not be reached at its address",
                    account.name
                ),
            };
            Sent::Failed((
                Refusal::new(Fault::Unreachable, message),
                Ended::Unreachable,
            ))
        }
        Ok(Err(_)) => {
            let message = format!(
                "the connection to account `{}` was cut before it answered",
                account.name
            );
            Sent::Failed((Refusal::new(Fault::Cut, message), Ended::Cut))
        }
        Err(()) if Instant::now() >= hard => {
            let seconds = core.config.waits.total_ms / 1000;
            let message = format!("the {seconds} s a request may take ran out");
            Sent::Failed((Refusal::new(Fault::Deadline, message), Ended::Deadline))
        }
        Err(()) => {
            let message = format!(
                "account `{}` sent nothing in {} s; the request was not sent again",
                account.name,
                first_byte.as_secs_f32()
            );
            Sent::Failed((Refusal::new(Fault::Slow, message), Ended::Slow))
        }
    }
}

// -------------------------------------------------------------------- carry

/// Whether an upstream answer says it is not to be sent again: any of its
/// [`SHOULD_RETRY_HEADER`]s `false`, in any case.
fn says_no_retry(headers: &hyper::http::HeaderMap) -> bool {
    headers
        .get_all(SHOULD_RETRY_HEADER)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|value| value.trim().eq_ignore_ascii_case("false"))
}

/// pill-router's words for an upstream that gave an empty completion on
/// every target it tried (`upstream returned an empty completion on 2
/// targets; not trying further targets ...`), in any case: the same
/// wherever the request is sent. The same needles as
/// `zeron_proto::run_errors::is_terminal_upstream_empty_completion` and
/// the hub's `runner/retry.rs::is_context_poison_or_refusal`.
fn is_empty_completion_refusal(said: &[u8]) -> bool {
    let said = String::from_utf8_lossy(said).to_ascii_lowercase();
    ["empty completion on", "upstream returned an empty completion", "not trying further targets"]
        .iter()
        .any(|needle| said.contains(needle))
}

/// Whether an answer carries pill-router's own word for why it failed
/// (`x-pill-router-error`: `no_capacity`, `session_limit`,
/// `upstream_credit_exhausted`, ...): any value that is not blank.
fn has_pill_router_error(headers: &hyper::http::HeaderMap) -> bool {
    headers
        .get_all(PILL_ROUTER_ERROR_HEADER)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|value| !value.trim().is_empty())
}

/// pill-router's words, in any case, for a 503 of one model it has no room
/// for while it serves the others: a dry pool (`no capacity for <model>
/// [until <t>]: ...`), every target failing (`every target failed; last error:
/// ...`), its web search (`every target that can serve it is rate-limited,
/// out of capacity or failing`), its credit run out (`the router keeps
/// serving other models`) and every target busy (`every target for
/// <model> is at its concurrent session limit; retry shortly`). For a
/// router too old to say `x-pill-router-error` ([`has_pill_router_error`]).
fn is_router_model_capacity_refusal(said: &[u8]) -> bool {
    let said = String::from_utf8_lossy(said).to_ascii_lowercase();
    [
        "no capacity for ",
        "every target failed",
        "every target that can serve it is rate-limited, out of capacity or failing",
        "the router keeps serving other models",
        "is at its concurrent session limit",
    ]
    .iter()
    .any(|needle| said.contains(needle))
}

/// Starts passing a provider's answer on, and gives back the head to
/// answer the caller with.
fn pass_on(
    worker: &Arc<Worker>,
    mut flight: Flight,
    format: &Arc<dyn Format>,
    response: Response<FromProvider>,
    hard: Instant,
    strip_injected_usage: bool,
    expect_terminal: bool,
) -> Response<AnswerBody> {
    let core = worker.core.clone();
    let (mut head, body) = response.into_parts();
    strip_hops(&mut head.headers);
    let events = is_event_stream(&head.headers);
    if events {
        head.headers.remove(CONTENT_LENGTH);
    }
    head.headers.insert(
        HeaderName::from_static(ORIGIN_HEADER),
        HeaderValue::from_static(Origin::Provider.as_str()),
    );
    flight.rec.status = head.status.as_u16();
    flight.rec.origin = Origin::Provider;

    let hint = if events {
        SizeHint::default()
    } else {
        body.size_hint()
    };
    let (tx, rx) = mpsc::channel(PIPE);
    let gauge = Arc::new(Gauge {
        mine: AtomicUsize::new(0),
        core: core.clone(),
    });
    let broken = Arc::new(AtomicBool::new(false));
    // Under way from here until the loop has ended and the caller's
    // connection has taken the last piece (or let go of the answer): what
    // is still queued for a slow caller is part of it.
    core.stats.answers_under_way.fetch_add(1, Ordering::Relaxed);
    let under_way = Arc::new(UnderWay(core.clone()));
    let carrier = Carrier {
        core,
        _under_way: under_way.clone(),
        flight,
        format: format.clone(),
        events,
        hard,
        gauge: gauge.clone(),
        broken: broken.clone(),
        strip: (strip_injected_usage && events).then(format::chat::StripUsage::default),
        expect_terminal: expect_terminal && events,
    };
    tokio::spawn(carrier.carry(body, tx));
    let pipe = Pipe {
        rx,
        _under_way: under_way,
        hint,
        gauge,
        broken,
        breaking: None,
        over: false,
    };
    Response::from_parts(head, AnswerBody::Piped(pipe))
}

struct Carrier {
    core: Arc<Core>,
    /// The answer is under way while this or the caller's end of it is.
    _under_way: Arc<UnderWay>,
    flight: Flight,
    format: Arc<dyn Format>,
    /// The answer is a stream of events.
    events: bool,
    hard: Instant,
    gauge: Arc<Gauge>,
    broken: Arc<AtomicBool>,
    /// The usage-only chunk the gateway asked for, the caller not, held back
    /// ([`format::chat::StripUsage`]).
    strip: Option<format::chat::StripUsage>,
    /// A model request's stream, answered with a success: whole only once
    /// its last event ([`Format::ends`]) has come. One that ends without it
    /// was cut short. The account is judged by how it ends: answered, or
    /// failed where it was cut.
    expect_terminal: bool,
}

/// One fewer answer under way when it is dropped: by the last of the loop
/// that carries the answer and the caller's end of it.
pub(crate) struct UnderWay(Arc<Core>);

impl Drop for UnderWay {
    fn drop(&mut self) {
        self.0
            .stats
            .answers_under_way
            .fetch_sub(1, Ordering::Relaxed);
    }
}

impl Carrier {
    /// Carries the answer from the provider to the caller, a piece at a
    /// time.
    ///
    /// Every turn of the loop looks at the clock itself, so no timer has to
    /// fire for a deadline to be seen. It holds at most a few pieces: when
    /// the caller is slow to take them it stops reading from the provider.
    /// And it gives way to the other requests after a few pieces in a row,
    /// so one answer that arrives all at once cannot hold up the rest.
    async fn carry(mut self, mut body: FromProvider, tx: mpsc::Sender<Frame<Bytes>>) {
        let core = self.core.clone();
        let waits = &core.config.waits;

        let mut scan = SseScan::default();
        let mut whole = Kept::default();
        let mut sizes = Sizes::default();
        let (mut bytes, mut pieces) = (0u64, 0u64);
        let mut last_in = Instant::now();
        let mut last_out = last_in;
        let mut told = (last_in, 0u64);
        let mut in_a_row = 0u32;
        // The event that ends the answer has been read.
        let mut last_event = false;
        // The id the provider gave its answer, from the first event or the
        // head of a whole answer that has one.
        let mut msg_id: Option<String> = None;
        // The stream ended before its last event.
        let mut short = false;
        // Whether the scan stood between two events when the stream closed
        // cleanly, read before the last event is flushed: a line the
        // provider left unfinished is never closed by the gateway's flush.
        let mut between_at_end: Option<bool> = None;

        let ended = loop {
            let now = Instant::now();
            if now >= self.hard {
                break Ended::Deadline;
            }
            let quiet = now.duration_since(last_in);
            if quiet >= waits.silence() {
                break Ended::Silent;
            }
            // A long silence in a stream: send something to keep the line
            // open. Only between two events, where it cannot break one.
            if self.events
                && quiet >= waits.keep_alive()
                && now.duration_since(last_out) >= waits.keep_alive()
                && scan.between_events()
            {
                let filler = self.format.keep_alive();
                // Counted as held like the provider's bytes, as the pipe
                // counts every frame it hands over as passed.
                self.gauge.took(filler.len());
                if tx.try_send(Frame::data(Bytes::from_static(filler))).is_err() {
                    self.gauge.passed(filler.len());
                    if tx.is_closed() {
                        break Ended::CallerLeft;
                    }
                }
                last_out = now;
            }
            if bytes > told.1 && now.duration_since(told.0) >= TELL_EVERY {
                told = (now, bytes);
                self.tell(bytes, pieces);
            }
            let mut wake = self.hard.min(last_in + waits.silence());
            if self.events {
                wake = wake.min(last_in.max(last_out) + waits.keep_alive());
            }
            if bytes > told.1 {
                wake = wake.min(told.0 + TELL_EVERY);
            }

            tokio::select! {
                biased;
                // The caller left: everything for this request stops.
                _ = tx.closed() => break Ended::CallerLeft,
                frame = body.frame() => match frame {
                    None => {
                        between_at_end = Some(scan.between_events());
                        // A last event the stream did not close with a blank
                        // line is read as if it had (`data: [DONE]\n`).
                        if self.events {
                            scan.feed(b"\n\n", |name, event| {
                                read_event(self.format.as_ref(), name, event, &mut sizes, &mut msg_id, &mut last_event);
                            });
                        }
                        // A stream that ends before its last event was cut
                        // short, however cleanly its connection closed.
                        if self.expect_terminal && !last_event {
                            short = true;
                            break Ended::Cut;
                        }
                        break Ended::Done;
                    }
                    Some(Err(_)) => break Ended::Cut,
                    Some(Ok(frame)) => {
                        let frame = match frame.into_data() {
                            Ok(data) => Frame::data(data),
                            Err(frame) => frame,
                        };
                        if let Some(data) = frame.data_ref() {
                            let live = scan.live();
                            bytes += data.len() as u64;
                            pieces += 1;
                            self.took(data, &mut scan, &mut whole, &mut sizes, &mut msg_id, &mut last_event);
                            // Comments alone (`: ping`) keep a line open and
                            // say nothing: they do not end a silence.
                            if !self.events || scan.live() > live {
                                last_in = Instant::now();
                            }
                        }
                        // Counted before anything is held back, so a
                        // provider that dribbles one large event in ready
                        // frames still gives way to the others.
                        in_a_row += 1;
                        if in_a_row >= GIVE_WAY_EVERY {
                            in_a_row = 0;
                            tokio::task::yield_now().await;
                        }
                        let frame = match (self.strip.as_mut(), frame.data_ref()) {
                            (Some(strip), Some(data)) => {
                                let (passed, dropped) = strip.take(data);
                                self.gauge.passed(dropped);
                                if passed.is_empty() {
                                    continue;
                                }
                                Frame::data(Bytes::from(passed))
                            }
                            _ => frame,
                        };
                        match tokio::time::timeout(waits.caller_stall(), tx.send(frame)).await {
                            Ok(Ok(())) => last_out = Instant::now(),
                            Ok(Err(_)) => break Ended::CallerLeft,
                            Err(_) => break Ended::CallerStalled,
                        }
                    }
                },
                _ = tokio::time::sleep_until(wake.into()) => in_a_row = 0,
            }
        };

        // What the strip still held (an event the stream cut off) goes on as
        // it came.
        // Only a stream that ended well waits for the caller to take it: one
        // that stalled, ran out of time or was cut never waits a second
        // `caller_stall` on top.
        if let Some(rest) = self.strip.as_mut().map(format::chat::StripUsage::rest).filter(|rest| !rest.is_empty()) {
            let rest = Frame::data(Bytes::from(rest));
            if ended == Ended::Done {
                let _ = tokio::time::timeout(waits.caller_stall(), tx.send(rest)).await;
            } else {
                let _ = tx.try_send(rest);
            }
        }

        // A caller that hung up once the event that ends the answer had
        // been handed to its connection has had the whole answer: it did
        // not leave, it only did not wait for the stream to be closed.
        let ended = match ended {
            Ended::CallerLeft if last_event && self.gauge.handed_over() => Ended::Done,
            other => other,
        };

        if !self.events {
            if let Some(usage) = find_usage_at(&whole, self.format.usage_key()) {
                sizes.take(self.format.sizes(&usage));
            }
            msg_id = self.format.message_id(whole.head(), true);
        }
        self.flight.rec.sizes = sizes;
        self.flight.rec.provider_msg_id = msg_id;
        self.flight.rec.speed = applied_speed(self.flight.rec.router.as_ref(), sizes.fast);
        self.flight.rec.geo_us = sizes.geo_us == Some(true);
        self.flight.rec.bytes_out = bytes;
        if bytes > told.1 {
            self.tell(bytes, pieces);
        }

        let fault = match ended {
            Ended::Silent => Some((
                Fault::Silent,
                "the provider's answer went silent and was given up on",
            )),
            Ended::Cut if short => Some((
                Fault::Cut,
                "the provider's stream ended before its terminal event",
            )),
            Ended::Cut => Some((
                Fault::Cut,
                "the provider's connection was cut before the answer ended",
            )),
            Ended::Deadline => Some((
                Fault::Deadline,
                "the time a request may take ran out before the answer ended",
            )),
            Ended::CallerStalled => {
                Some((Fault::CallerStalled, "the caller stopped taking the answer"))
            }
            _ => None,
        };
        if let Some((fault, message)) = fault {
            // The answer cannot be finished. Say so in the stream where
            // that can be read, then break the connection off, so the
            // caller cannot take half an answer for a whole one. Where the
            // provider stopped inside an event, nothing is added to it: an
            // error glued onto its unfinished line would be read as part of
            // that event. The connection is broken off all the same.
            let between = between_at_end.unwrap_or_else(|| scan.between_events());
            if self.events && between {
                let event = self.format.refusal_event(&Refusal::new(fault, message));
                let len = event.len();
                self.gauge.took(len);
                if tx.try_send(Frame::data(Bytes::from(event))).is_err() {
                    self.gauge.passed(len);
                }
            }
            self.broken.store(true, Ordering::Relaxed);
            self.flight.broken_off = true;
        }
        // The account is judged by how its answer ended: one cut off is
        // counted against its address, as a failure is (three in a row and
        // the model is down); a stream that ended with its last event, or
        // any other way, has answered. Only a stream's judging waited for
        // its end: a whole answer was judged when it began. Cut by an
        // address the account has left since, it is counted against nothing.
        if self.flight.rec.status < 400 {
            if let Some(account) = self.flight.rec.account.clone() {
                let (address, sent) = (&self.flight.address, self.flight.trial_epoch);
                let left = has_left(&core, &account, address).await;
                let changed = if ended == Ended::Cut {
                    !left && core.board.failed(&account, address, wall_now(), &core.config.rules, sent)
                } else if self.expect_terminal {
                    // Of the epoch it was sent in: a stream committed
                    // before its account's outage, ending only now, lifts
                    // no trial a probe opened since.
                    address_answered(&core, &account, address, left, sent)
                } else {
                    false
                };
                if changed {
                    core.recheck().await;
                }
            }
        }
        // Recorded, and the connection set to rest, before the caller can
        // see the end and send its next request.
        self.flight.finish(ended);
        drop(tx);
    }

    /// Reads what passes for its sizes and its end, and counts it as held.
    fn took(&self, data: &[u8], scan: &mut SseScan, whole: &mut Kept, sizes: &mut Sizes, msg_id: &mut Option<String>, last_event: &mut bool) {
        if self.events {
            let format = self.format.as_ref();
            scan.feed(data, |name, event| read_event(format, name, event, sizes, msg_id, last_event));
        } else {
            whole.push(data);
        }
        self.gauge.took(data.len());
    }

    fn tell(&self, bytes: u64, pieces: u64) {
        let rec = &self.flight.rec;
        let (Some(thread), Some(account), Some(model)) = (&rec.thread, &rec.account, &rec.model)
        else {
            return;
        };
        self.core.ledger.note(Note::Arriving(Arriving {
            thread: thread.clone(),
            account: account.clone(),
            model: model.clone(),
            bytes,
            pieces,
            for_ms: self.flight.arrived.elapsed().as_millis() as u64,
        }));
    }
}

/// Reads one event of a streamed answer as it passes: its sizes, the
/// answer's id, and whether it ends the answer.
fn read_event(format: &dyn Format, name: &str, event: &Kept, sizes: &mut Sizes, msg_id: &mut Option<String>, last_event: &mut bool) {
    if let Some(usage) = find_usage_at(event, format.usage_key()) {
        sizes.take(format.sizes(&usage));
    }
    if msg_id.is_none() {
        *msg_id = format.message_id(event.head(), false);
    }
    *last_event |= format.ends_kept(name, event);
}

/// The models a thread in `harness` is told of: every model an account
/// serves that would serve that harness's requests
/// ([`crate::pick::serves_harness`]), but one the hub withholds from it
/// there ([`crate::pick::serves_model_to`]). Where the seat names no
/// harness, every model some account serves, as ever.
fn model_list(accounts: &[AccountView], harness: Option<&str>) -> Vec<String> {
    let harness = harness.map(str::trim).filter(|h| !h.is_empty());
    accounts
        .iter()
        .filter(|a| harness.is_none() || crate::pick::serves_harness(a, harness))
        .flat_map(|a| a.models.keys().filter(|m| crate::pick::serves_model_to(a, m, harness)).cloned())
        .collect()
}

/// The models Muse Code is told of ([`format::muse_code_model_list`]): as
/// [`model_list`], from accounts that speak OpenAI's Responses API alone,
/// so it is never told of a model it could only send in another wire.
fn muse_code_model_list(accounts: &[AccountView], harness: Option<&str>) -> Vec<String> {
    let responses: Vec<AccountView> = accounts.iter().filter(|a| pill_proto::request_format(&a.format) == "responses").cloned().collect();
    model_list(&responses, harness)
}

/// Why no account takes a request for `model` in `format`, naming the
/// harness it came from where the seat names one: a model the hub
/// withholds from that harness is served, only not to it.
fn no_such_model(format: &str, model: &str, harness: Option<&str>) -> String {
    match harness.map(str::trim).filter(|h| !h.is_empty()) {
        Some(harness) => format!("no account that speaks `{format}` serves a model named `{model}` to the harness `{harness}`"),
        None => format!("no account that speaks `{format}` serves a model named `{model}`"),
    }
}

#[cfg(test)]
mod tests {
    /// The speed a record keeps is pill-router's word on what ran, over
    /// the provider's: a downgraded request records as `standard` (none),
    /// never as the `fast` asked.
    #[test]
    fn the_applied_speed_is_the_routers_word_first() {
        use super::applied_speed;
        let said = |speed: &str| pill_proto::usage::router_said([("x-pill-router-speed", speed)]);
        assert_eq!(applied_speed(said("standard").as_ref(), Some(true)), None, "downgraded: standard, whatever the usage says");
        assert_eq!(applied_speed(said("fast").as_ref(), None).as_deref(), Some("fast"));
        assert_eq!(applied_speed(said("ultrafast").as_ref(), Some(false)).as_deref(), Some("ultrafast"));
        assert_eq!(applied_speed(None, Some(true)).as_deref(), Some("fast"), "no router: the provider's own");
        assert_eq!(applied_speed(None, None), None);
        let other = pill_proto::usage::router_said([("x-pill-router-transport", "api")]);
        assert_eq!(applied_speed(other.as_ref(), Some(true)).as_deref(), Some("fast"), "a router saying no speed: the provider's");
    }

    use super::*;
    use pill_proto::{AccountKind, AccountState};
    use std::collections::BTreeMap;

    fn account(name: &str, harnesses: &[&str], models: &[&str], withheld: &[(&str, &[&str])]) -> AccountView {
        AccountView {
            name: name.into(),
            provider: "north".into(),
            kind: AccountKind::Key,
            format: "messages".into(),
            address: "http://north.example".into(),
            credential: name.into(),
            key_in: None,
            models: models.iter().map(|m| ((*m).to_owned(), (*m).to_owned())).collect(),
            state: AccountState::Ok,
            cause: None,
            until: None,
            locks: vec![],
            windows: vec![],
            billed_by_use: true,
            threads: 0,
            created_rev: Default::default(),
            renew_lead_ms: None,
            harnesses: harnesses.iter().map(|h| (*h).to_owned()).collect(),
            only_harnesses: true,
            withheld: withheld.iter().map(|(h, ms)| ((*h).to_owned(), ms.iter().map(|m| (*m).to_owned()).collect())).collect::<BTreeMap<_, _>>(),
            leased: false,
            model_caps: BTreeMap::new(),
        }
    }

    #[test]
    fn a_harness_is_told_only_the_models_it_may_be_sent() {
        // A shared router Antigravity and OpenCode run on, Claude withheld
        // from Antigravity; and an Anthropic key only Claude Code runs on.
        let accounts = [
            account("router", &["antigravity", "opencode"], &["gemini-4-carbon", "claude-haiku-5-5"], &[("antigravity", &["claude-haiku-5-5"])]),
            account("anthropic", &["claude-code"], &["claude-opus-5-5"], &[]),
        ];
        let list = |harness: Option<&str>| {
            let mut names = model_list(&accounts, harness);
            names.sort();
            names
        };
        assert_eq!(list(Some("Antigravity")), ["gemini-4-carbon"], "neither the withheld model nor another harness's key");
        assert_eq!(list(Some("opencode")), ["claude-haiku-5-5", "gemini-4-carbon"]);
        assert_eq!(list(Some("claude-code")), ["claude-opus-5-5"]);
        assert!(list(Some("codex")).is_empty(), "a harness no account serves is told of none");
        // No harness on the seat: every model, as ever.
        assert_eq!(list(None), ["claude-haiku-5-5", "claude-opus-5-5", "gemini-4-carbon"]);
        assert_eq!(list(Some(" ")), list(None));
    }

    #[test]
    fn a_model_withheld_from_a_harness_is_refused_naming_the_harness() {
        assert_eq!(
            no_such_model("chat", "claude-haiku-5-5", Some("antigravity")),
            "no account that speaks `chat` serves a model named `claude-haiku-5-5` to the harness `antigravity`"
        );
        assert_eq!(no_such_model("messages", "nothing-here", None), "no account that speaks `messages` serves a model named `nothing-here`");
        assert_eq!(no_such_model("messages", "nothing-here", Some("")), no_such_model("messages", "nothing-here", None));
    }

    // ------------------------------------------- one connection's headers

    fn headers(all: &[(&str, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in all {
            headers.append(HeaderName::from_bytes(name.as_bytes()).unwrap(), HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    fn names(headers: &HeaderMap) -> Vec<&str> {
        let mut names: Vec<&str> = headers.keys().map(HeaderName::as_str).collect();
        names.sort_unstable();
        names
    }

    /// What `Connection` names is one connection's too, in any case, on any
    /// of its lines; the rest goes on, each value of it.
    #[test]
    fn a_header_connection_names_goes_no_further() {
        let mut one = headers(&[
            ("connection", "keep-alive, X-Internal-Auth"),
            ("connection", " x-second ,,"),
            ("keep-alive", "timeout=5"),
            ("te", "trailers"),
            ("transfer-encoding", "chunked"),
            ("proxy-authorization", "Basic x"),
            ("x-internal-auth", "secret"),
            ("x-second", "1"),
            ("anthropic-beta", "a"),
            ("anthropic-beta", "b"),
            ("content-length", "2"),
            ("content-type", "application/json"),
        ]);
        one.append("x-opaque", HeaderValue::from_bytes(b"\xff\xfe").unwrap());
        strip_hops(&mut one);
        assert_eq!(names(&one), ["anthropic-beta", "content-length", "content-type", "x-opaque"]);
        assert_eq!(one.get_all("anthropic-beta").iter().count(), 2);
        assert_eq!(one["x-opaque"].as_bytes(), b"\xff\xfe");
        // However many there are, one that is not that connection's goes on.
        let mut many = headers(&[("connection", "x-named")]);
        for n in 0..400 {
            many.append("x-many", HeaderValue::from(n));
            many.insert(HeaderName::try_from(format!("x-{n}")).unwrap(), HeaderValue::from(n));
        }
        many.append("x-last", HeaderValue::from_static("1"));
        many.append("x-named", HeaderValue::from_static("1"));
        strip_hops(&mut many);
        assert!(many.contains_key("x-last") && many.contains_key("x-399") && !many.contains_key("x-named") && !many.contains_key("connection"));
        assert_eq!((many.keys_len(), many.get_all("x-many").iter().count()), (402, 400));
        // A value that is no text still names what it names.
        let mut one = headers(&[("x-named", "1"), ("x-kept", "1")]);
        one.append("connection", HeaderValue::from_bytes(b"\xff, x-named").unwrap());
        strip_hops(&mut one);
        assert_eq!(names(&one), ["x-kept"]);
    }

    #[test]
    fn where_a_request_came_from_is_told_by_its_names() {
        for name in ["forwarded", "x-forwarded-for", "x-forwarded-host", "x-forwarded-proto", "x-forwarded-client-cert", "X-Forwarded-Port", "via", "X-Real-IP"] {
            assert!(says_whence(&HeaderName::from_bytes(name.as_bytes()).unwrap()), "{name}");
        }
        for name in ["x-forward", "forwarded-by", "x-via", "x-real-ip-x", "user-agent", "anthropic-version"] {
            assert!(!says_whence(&HeaderName::from_bytes(name.as_bytes()).unwrap()), "{name}");
        }
    }

    // ------------------------------------------- a context overflow, named

    /// Lyber's 400 for a request over the model's context window, as it
    /// came live (P0-D).
    const LYBER_OVERFLOW: &[u8] = br#"{"error":{"message":"Model rejected the request or context limits","type":"invalid_request_error","code":null}}"#;

    fn refusal(status: u16, headers: &[(&str, &str)], body: &[u8]) -> Response<FromProvider> {
        let mut response = Response::builder().status(status);
        for (name, value) in headers {
            response = response.header(*name, *value);
        }
        response
            .body(FromProvider::Read {
                first: Some(Bytes::copy_from_slice(body)),
                rest: None,
            })
            .unwrap()
    }

    fn named(
        format: &str,
        status: u16,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Response<FromProvider> {
        let format = format::all()
            .into_iter()
            .find(|f| f.name() == format)
            .unwrap();
        name_overflow(format.as_ref(), refusal(status, headers, body), body)
    }

    fn bytes_of(response: Response<FromProvider>) -> Vec<u8> {
        match response.into_body() {
            FromProvider::Read { first, rest: None } => {
                first.map(|b| b.to_vec()).unwrap_or_default()
            }
            _ => panic!("a body read whole"),
        }
    }

    const JSON: &[(&str, &str)] = &[("content-type", "application/json")];

    #[test]
    fn lybers_context_limits_400_is_named_an_overflow_in_every_format() {
        for name in ["chat", "responses", "messages", "gemini"] {
            let headers = [
                ("content-type", "application/json; charset=utf-8"),
                ("content-length", "111"),
                ("x-request-id", "r1"),
            ];
            let response = named(name, 400, &headers, LYBER_OVERFLOW);
            assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{name}");
            assert_eq!(
                response.headers()[CONTENT_TYPE],
                "application/json",
                "{name}"
            );
            assert_eq!(
                response.headers()["x-request-id"],
                "r1",
                "the provider's other headers kept: {name}"
            );
            let length: usize = response.headers()[CONTENT_LENGTH]
                .to_str()
                .unwrap()
                .parse()
                .unwrap();
            let body = bytes_of(response);
            assert_eq!(length, body.len(), "{name}");
            let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let error = &value["error"];
            let message = error["message"].as_str().unwrap();
            assert!(message.starts_with(OVERFLOW_LEAD), "{name}: {message}");
            assert!(
                message
                    .ends_with("The provider said: Model rejected the request or context limits"),
                "{name}: {message}"
            );
            match name {
                "gemini" => {
                    assert_eq!(error["code"], 400);
                    assert_eq!(error["status"], "INVALID_ARGUMENT");
                    assert_eq!(error["details"][0]["reason"], "context_length_exceeded");
                    assert_eq!(error["details"][0]["origin"], "provider");
                }
                _ => {
                    assert_eq!(error["code"], "context_length_exceeded", "{name}");
                    assert_eq!(error["type"], "invalid_request_error", "{name}");
                    assert_eq!(error["origin"], "provider", "{name}");
                }
            }
            if name == "messages" {
                assert_eq!(value["type"], "error");
            }
            // Named once, it reads as named: never named twice.
            assert!(!unnamed_overflow(&body), "{name}");
        }
    }

    /// What the named overflow says is an overflow to every caller: pi-ai's
    /// patterns, the Pi driver's backstop and Claude Code's words,
    /// and nothing that reads as a rate limit.
    #[test]
    fn the_named_overflow_says_what_every_caller_knows() {
        let message = format!(
            "{OVERFLOW_LEAD} The provider said: {}",
            provider_words(LYBER_OVERFLOW)
        )
        .to_lowercase();
        for known in [
            "exceeds the context window",
            "prompt is too long",
            "context window",
            "context limit",
        ] {
            assert!(message.contains(known), "{known}: {message}");
        }
        for not in NOT_OVERFLOW {
            assert!(!message.contains(not), "{not}: {message}");
        }
    }

    #[test]
    fn the_wording_is_found_case_aside_and_in_a_body_that_is_not_json() {
        assert!(unnamed_overflow(
            b"MODEL REJECTED THE REQUEST OR CONTEXT LIMITS"
        ));
        let response = named(
            "responses",
            400,
            &[("content-type", "text/plain")],
            b"upstream: Model rejected the request or context limits\n",
        );
        let value: serde_json::Value = serde_json::from_slice(&bytes_of(response)).unwrap();
        assert!(value["error"]["message"].as_str().unwrap().ends_with(
            "The provider said: upstream: Model rejected the request or context limits"
        ));
        // A body with no content type at all.
        let response = named("chat", 400, &[], LYBER_OVERFLOW);
        assert_eq!(response.headers()[CONTENT_TYPE], "application/json");
    }

    #[test]
    fn an_overflow_already_named_is_passed_on_as_it_came() {
        for body in [
            &br#"{"error":{"message":"This model's maximum context length is 200000 tokens.","code":"context_length_exceeded"}}"#[..],
            br#"{"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 262144 tokens > 200000 maximum"}}"#,
            br#"{"error":{"message":"Your input exceeds the context window of this model."}}"#,
            // Lyber's words beside words the callers know.
            br#"{"error":{"message":"Model rejected the request or context limits: prompt is too long: 262144 tokens > 200000 maximum"}}"#,
        ] {
            let response = named("chat", 400, JSON, body);
            assert!(response.headers().get(CONTENT_LENGTH).is_none(), "headers untouched");
            assert_eq!(bytes_of(response), body);
        }
    }

    #[test]
    fn a_400_of_another_kind_is_passed_on_as_it_came() {
        for body in [
            &br#"{"type":"error","error":{"type":"invalid_request_error","message":"Invalid assistant tool calls: messages.3: tool_use ids were found without tool_result blocks"}}"#[..],
            br#"{"error":{"code":400,"message":"Request contains an invalid argument.","status":"INVALID_ARGUMENT"}}"#,
            br#"{"error":{"message":"The model `x` does not exist","code":"model_not_found"}}"#,
            br#"{"error":{"message":"rate limit reached","code":"rate_limit_exceeded"}}"#,
            br#"{"error":{"message":"401 Unauthorized: invalid api key"}}"#,
            br#"{"error":{"message":"Model rejected the request: content policy"}}"#,
            br#"{"error":{"message":"malformed JSON"#,
            b"",
            // Lyber's words, but a rate limit too: compacting would not help.
            br#"{"error":{"message":"Model rejected the request or context limits (rate limit: too many requests)"}}"#,
        ] {
            for name in ["chat", "responses", "messages", "gemini"] {
                assert_eq!(bytes_of(named(name, 400, JSON, body)), body, "{name}: {}", String::from_utf8_lossy(body));
            }
        }
    }

    #[test]
    fn only_a_400_is_named() {
        for status in [200, 401, 402, 403, 404, 413, 422, 429, 500, 502, 503, 529] {
            assert_eq!(
                bytes_of(named("chat", status, JSON, LYBER_OVERFLOW)),
                LYBER_OVERFLOW,
                "{status}"
            );
        }
    }

    #[test]
    fn a_stream_or_an_encoded_body_is_passed_on_as_it_came() {
        let stream = [("content-type", "text/event-stream")];
        assert_eq!(
            bytes_of(named("responses", 400, &stream, LYBER_OVERFLOW)),
            LYBER_OVERFLOW
        );
        let gzip = [
            ("content-type", "application/json"),
            ("content-encoding", "gzip"),
        ];
        let response = named("responses", 400, &gzip, LYBER_OVERFLOW);
        assert_eq!(response.headers()[CONTENT_ENCODING], "gzip");
        assert_eq!(bytes_of(response), LYBER_OVERFLOW);
        // `identity` is not an encoding: named, and the header taken off.
        let identity = [
            ("content-type", "application/json"),
            ("content-encoding", "identity"),
            ("transfer-encoding", "chunked"),
        ];
        let response = named("responses", 400, &identity, LYBER_OVERFLOW);
        assert!(response.headers().get(CONTENT_ENCODING).is_none());
        assert!(response.headers().get(TRANSFER_ENCODING).is_none());
        assert!(String::from_utf8(bytes_of(response))
            .unwrap()
            .contains("context_length_exceeded"));
    }

    #[test]
    fn the_providers_words_are_kept_on_one_line_and_bounded() {
        assert_eq!(
            provider_words(br#"{"error":"Model rejected the request or context limits"}"#),
            "Model rejected the request or context limits"
        );
        assert_eq!(
            provider_words(
                br#"{"message":"Model rejected\nthe request\u0007or\t context limits"}"#
            ),
            "Model rejected the request or context limits"
        );
        assert_eq!(
            provider_words(br#"{"detail":"Model rejected the request or context limits"}"#),
            "Model rejected the request or context limits"
        );
        let long = format!(
            r#"{{"error":{{"message":"Model rejected the request or context limits {}"}}}}"#,
            "é".repeat(2000)
        );
        let words = provider_words(long.as_bytes());
        assert_eq!(words.chars().count(), OVERFLOW_WORDS_MOST + 1);
        assert!(words.ends_with('…'));
        // Not JSON: the text, lossily.
        assert_eq!(provider_words(b"bad \xff bytes"), "bad \u{fffd} bytes");
    }

    /// The first field that is not blank and says Lyber's words; else the
    /// whole body, so words nested deeper are never lost.
    #[test]
    fn the_providers_words_come_from_the_field_that_says_them() {
        // A blank `error.message`: the next field that says them.
        assert_eq!(
            provider_words(br#"{"error":{"message":"  "},"detail":"Model rejected the request or context limits"}"#),
            "Model rejected the request or context limits"
        );
        // A field that does not say them is passed over for one that does.
        assert_eq!(
            provider_words(br#"{"error":{"message":"Bad Request"},"message":"Model rejected the request or context limits"}"#),
            "Model rejected the request or context limits"
        );
        // Nested deeper, as a router passes an upstream's error on: the body.
        let nested = br#"{"error":{"message":"Provider returned error","metadata":{"raw":"Model rejected the request or context limits"}}}"#;
        assert_eq!(provider_words(nested), String::from_utf8_lossy(nested));
        assert!(unnamed_overflow(nested));
        let response = named("chat", 400, JSON, nested);
        let value: serde_json::Value = serde_json::from_slice(&bytes_of(response)).unwrap();
        let message = value["error"]["message"].as_str().unwrap();
        assert!(message.starts_with(OVERFLOW_LEAD), "{message}");
        assert!(
            message.contains(r#""raw":"Model rejected the request or context limits""#),
            "{message}"
        );
    }

    /// A body with Lyber's words and a wording pi-ai does not read as an
    /// overflow on its own is named, in every format.
    #[test]
    fn lybers_words_beside_a_wording_pi_ai_does_not_know_are_named() {
        for body in [
            &br#"{"error":{"message":"Model rejected the request or context limits (maximum context length)"}}"#[..],
            br#"{"error":{"message":"Model rejected the request or context limits: input is too long"}}"#,
            br#"{"error":{"message":"Model rejected the request or context limits","type":"invalid_request_error","code":"context_length_exceeded"}}"#,
            br#"{"type":"error","error":{"type":"invalid_request_error","message":"Model rejected the request or context limits","code":"context_length_exceeded"}}"#,
        ] {
            for name in ["chat", "responses", "messages", "gemini"] {
                let response = named(name, 400, JSON, body);
                assert!(response.headers().get(CONTENT_LENGTH).is_some(), "{name}: named");
                let value: serde_json::Value = serde_json::from_slice(&bytes_of(response)).unwrap();
                let message = value["error"]["message"].as_str().unwrap();
                assert!(message.starts_with(OVERFLOW_LEAD), "{name}: {message}");
                assert!(message.contains("Model rejected the request or context limits"), "{name}: {message}");
                if name == "messages" {
                    assert_eq!(value["type"], "error");
                    assert_eq!(value["error"]["code"], "context_length_exceeded");
                }
            }
        }
    }

    /// A rate limit a JSON escape splits in the body (`rate\nlimit`) reads
    /// whole in the provider's words, and is never named an overflow.
    #[test]
    fn a_rate_limit_split_by_an_escape_is_still_not_an_overflow() {
        for body in [
            &br#"{"error":{"message":"Model rejected the request or context limits (rate\nlimit reached)"}}"#[..],
            br#"{"error":{"message":"Model rejected the request or context limits: too many\trequests"}}"#,
        ] {
            assert!(!unnamed_overflow(body), "{}", String::from_utf8_lossy(body));
            assert_eq!(bytes_of(named("chat", 400, JSON, body)), body);
        }
    }

    /// pill-router's own word for a failure it composed: any value not
    /// blank, `no_capacity` and the credit ones alike.
    #[test]
    fn a_pill_router_error_is_any_value_not_blank() {
        let with = |values: &[&'static str]| {
            let mut headers = hyper::http::HeaderMap::new();
            for value in values {
                headers.append(PILL_ROUTER_ERROR_HEADER, HeaderValue::from_static(value));
            }
            headers
        };
        for said in ["no_capacity", "session_limit", "upstream_credit_exhausted", "upstream_credit_reservation", " all_targets_failed "] {
            assert!(has_pill_router_error(&with(&[said])), "{said:?}");
        }
        assert!(has_pill_router_error(&with(&["", "no_capacity"])), "one not blank of many");
        assert!(!has_pill_router_error(&with(&[])), "absent");
        for said in ["", " ", "\t"] {
            assert!(!has_pill_router_error(&with(&[said])), "{said:?}");
        }
        // Not text: never read as a word, nor in the way of one that is.
        let mut headers = hyper::http::HeaderMap::new();
        headers.append(PILL_ROUTER_ERROR_HEADER, HeaderValue::from_bytes(b"\xff").unwrap());
        assert!(!has_pill_router_error(&headers), "opaque alone");
        headers.append(PILL_ROUTER_ERROR_HEADER, HeaderValue::from_static("no_capacity"));
        assert!(has_pill_router_error(&headers), "opaque with no_capacity");
    }

    /// pill-router's words for one model it has no room for, in any case;
    /// never a plain overload, a bare 503, Google's own "no capacity", nor
    /// its empty completion.
    #[test]
    fn a_router_model_capacity_refusal_is_read_in_its_own_words() {
        for said in [
            &br#"{"type":"error","error":{"type":"api_error","message":"no capacity for `claude-opus-5-5`: every tier is exhausted or ineligible"}}"#[..],
            br#"{"error":{"message":"No Capacity For `claude-opus-5-5` until 2026-12-21T09:50:00Z: every target failed"}}"#,
            br#"{"error":{"message":"no capacity for `img-1` with the tools asked"}}"#,
            br#"{"error":{"message":"Every target failed; last error: upstream 529 overloaded"}}"#,
            br#"{"error":{"message":"web search: every target that can serve it is rate-limited, out of capacity or failing"}}"#,
            br#"{"error":{"message":"upstream_credit_exhausted: out of credit; The Router Keeps Serving Other Models"}}"#,
            br#"{"type":"error","error":{"type":"api_error","message":"every target for `claude-opus-5-5` is at its concurrent session limit; retry shortly"}}"#,
        ] {
            assert!(is_router_model_capacity_refusal(said), "{}", String::from_utf8_lossy(said));
        }
        for said in [
            &br#"{"error":{"message":"overloaded"}}"#[..],
            b"503 Service Unavailable",
            br#"{"error":{"code":503,"message":"No capacity available for model x on the server","status":"UNAVAILABLE"}}"#,
            br#"{"type":"error","error":{"type":"api_error","message":"upstream returned an empty completion on 2 targets; not trying further targets (last: empty completion from upstream (stop_reason=end_turn, output_tokens=4))."}}"#,
            b"",
        ] {
            assert!(!is_router_model_capacity_refusal(said), "{}", String::from_utf8_lossy(said));
        }
    }
}
