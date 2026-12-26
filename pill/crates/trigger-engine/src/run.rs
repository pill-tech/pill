//! The loop every polled trigger runs in, wherever it runs: asked at its
//! interval, backed off as it fails, parked once it cannot work, and its
//! events gathered on their way to the hub's listeners.

use std::future::Future;
use std::time::Duration;

use pill_proto::wire::{IntegrationTriggerRun, ROUTINE_WATCH_EVENT_PAYLOADS_MAX};
use pill_proto::{retry_after_secs, Millis, ROUTINE_PAYLOAD_MAX, TRIGGER_RETRY_AFTER_MOST_SECS, WATCH_BACKOFF_MAX_MS};
use serde_json::Value;
use tokio::time::Instant;

use crate::read::{read_tool_result, tool_items, tool_state, PollMiss};
use crate::store::{TriggerKey, TriggerState, TriggerStore};
use crate::take::{pages_by_cursor, state_epoch, take_items, take_state, Taking, TRIGGER_PRIME_POLLS_MAX};

/// The most polls one after another that fail before a poller is parked,
/// however far apart they come.
pub const POLL_CRASH_CONSECUTIVE: u32 = 5;

/// How long the events of a trigger several listen to gather before they go
/// to the hub, which gathers them again for each as it asked.
pub const SHARED_GATHER: Duration = Duration::from_millis(100);

/// Said of what is given up on until it changes.
pub const PARKED_NOTICE: &str = "stopped after repeated crashes; not started again until the routine changes";

/// A watcher's lines on their way to the hub: the first after a quiet spell
/// goes at once. With `coalesce`, those that follow within the debounce are
/// gathered and go together when it has passed; without, they are dropped,
/// counted in the next one sent. Either way a watcher sends at most about
/// one event per debounce.
pub struct Batch {
    debounce: Duration,
    coalesce: bool,
    /// Never leaves a line out: what has gathered goes at once when the next
    /// line would not fit beside it.
    whole: bool,
    last_flush: Option<Instant>,
    pending: Vec<String>,
    bytes: usize,
    dropped: u32,
    /// When what has gathered is to go.
    pub deadline: Option<Instant>,
}

impl Batch {
    pub fn new(debounce: Duration, coalesce: bool) -> Self {
        Self { debounce, coalesce, whole: false, last_flush: None, pending: Vec::new(), bytes: 0, dropped: 0, deadline: None }
    }

    /// One that gathers for `debounce` and leaves no line out, however many
    /// come at once: for a trigger several listen to, whose filters the hub
    /// reads ([`pill_proto::wire::IntegrationTriggerRun::shared`]). A line
    /// left out here might be the one another waits for.
    pub fn whole(debounce: Duration) -> Self {
        Self { whole: true, ..Self::new(debounce, true) }
    }

    /// A line: what to send now, if anything.
    pub fn push(&mut self, payload: String, now: Instant) -> Option<(Vec<String>, u32)> {
        let quiet = self.last_flush.is_none_or(|at| now.duration_since(at) >= self.debounce);
        if !self.coalesce {
            if quiet {
                self.last_flush = Some(now);
                return Some((vec![payload], std::mem::take(&mut self.dropped)));
            }
            self.dropped = self.dropped.saturating_add(1);
            return None;
        }
        if self.pending.is_empty() && self.deadline.is_none() && quiet {
            self.last_flush = Some(now);
            return Some((vec![payload], 0));
        }
        if self.pending.len() < ROUTINE_WATCH_EVENT_PAYLOADS_MAX && self.bytes + payload.len() <= ROUTINE_PAYLOAD_MAX {
            self.bytes += payload.len();
            self.pending.push(payload);
        } else if self.whole {
            // Its deadline stands for the line that begins the next.
            let full = std::mem::replace(&mut self.pending, vec![payload]);
            self.bytes = self.pending[0].len();
            self.last_flush = Some(now);
            self.deadline = Some(now + self.debounce);
            return Some((full, std::mem::take(&mut self.dropped)));
        } else {
            self.dropped = self.dropped.saturating_add(1);
        }
        if self.deadline.is_none() {
            self.deadline = Some(self.last_flush.unwrap_or(now) + self.debounce);
        }
        None
    }

    /// What has gathered, if anything. Lines dropped with nothing gathered
    /// wait to be counted in the next event.
    pub fn flush(&mut self, now: Instant) -> Option<(Vec<String>, u32)> {
        self.deadline = None;
        if self.pending.is_empty() {
            return None;
        }
        self.last_flush = Some(now);
        self.bytes = 0;
        Some((std::mem::take(&mut self.pending), std::mem::take(&mut self.dropped)))
    }
}

// ------------------------------------------------------------- one poll

/// A poll about to be made: where its trigger stopped, and how what it reads
/// is taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Began {
    pub state: TriggerState,
    pub taking: Taking,
}

impl Began {
    /// Where it stopped reading; empty when nowhere yet.
    pub fn cursor(&self) -> &str {
        self.state.cursor.as_deref().unwrap_or_default()
    }
}

/// Begins a poll: a trigger not yet caught up passes nothing on; one that
/// reads by `{cursor}` pages on until a poll finds nothing new, at most
/// [`TRIGGER_PRIME_POLLS_MAX`] polls (`primed_polls` so far), each at its own
/// interval.
pub fn begin(store: &TriggerStore, key: &TriggerKey, run: &IntegrationTriggerRun, primed_polls: u32, now: Millis) -> Result<Began, PollMiss> {
    let state = store.start(key, &state_epoch(run), now).map_err(PollMiss::Failed)?;
    let taking = if state.primed { Taking::Live } else { Taking::Priming { settle: !pages_by_cursor(run) || primed_polls + 1 >= TRIGGER_PRIME_POLLS_MAX } };
    Ok(Began { state, taking })
}

/// Takes what a tool's poll was answered (`tools/call`'s `result`): read as
/// its manifest says, and what is new or changed kept before it is passed
/// on. The lines to pass on, and whether it is still catching up. An answer
/// that is a failure keeps nothing, and moves nothing.
pub fn take_tool_result(store: &TriggerStore, key: &TriggerKey, run: &IntegrationTriggerRun, began: &Began, result: &Value, scrub: &dyn Fn(&mut Value), now: Millis) -> Result<(Vec<String>, bool), PollMiss> {
    let call = run.mcp.as_ref().ok_or_else(|| PollMiss::Failed("the trigger names no tool to call".into()))?;
    let said = read_tool_result(result, call, scrub)?;
    if !run.diff_fields.is_empty() {
        let lines = take_state(store, key, run, tool_state(said, run)?, began.state.primed, now).map_err(PollMiss::Failed)?;
        return Ok((lines, false));
    }
    let (lines, caught_up) = take_items(store, key, run, tool_items(said, run)?, began.taking, now).map_err(PollMiss::Failed)?;
    Ok((lines, !caught_up))
}

// ------------------------------------------------------------- the loop

/// Polls failed one after another.
#[derive(Debug, Default)]
pub struct PollFailures {
    /// How many times it has waited longer than its interval, rate limits
    /// too.
    pub attempt: u32,
    /// Polls failed one after another, however far apart.
    pub in_a_row: u32,
}

impl PollFailures {
    /// One more failed poll: whether the poller is now parked, after
    /// [`POLL_CRASH_CONSECUTIVE`] in a row. Never forgotten for coming
    /// slowly; only a poll that worked starts the count again.
    pub fn failed(&mut self) -> bool {
        self.attempt += 1;
        self.in_a_row += 1;
        self.in_a_row >= POLL_CRASH_CONSECUTIVE
    }

    pub fn clear(&mut self) {
        *self = PollFailures::default();
    }
}

/// How a poller stands, for whoever listens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PollerState {
    Starting,
    Running,
    /// Told to wait (a rate limit): no failure of its own.
    Waiting(String),
    /// A poll failed; `parked`: it is not tried again until it changes.
    Failed { error: String, parked: bool },
}

/// Where a trigger's polls are made, and what they come to is said.
pub trait Poller: Send {
    /// One poll: the lines to pass on, and whether it is still catching up
    /// (`primed_polls` made so far while it does).
    fn poll(&mut self, primed_polls: u32) -> impl Future<Output = Result<(Vec<String>, bool), PollMiss>> + Send;
    fn stands(&mut self, state: PollerState);
    /// Lines passed on together, and how many were left out before them.
    fn passes_on(&mut self, lines: Vec<String>, dropped: u32);
}

/// How a poller is timed.
pub struct Pace<'a> {
    /// The trigger's interval: what a wait after a miss grows from.
    pub interval: Duration,
    /// How soon after a poll that worked the next is made.
    pub every: Duration,
    /// The least a wait after the `attempt`th miss in a row is (from 1).
    pub backoff: &'a (dyn Fn(u32) -> Duration + Send + Sync),
}

/// Polls until `stopped`, whose word is handed back. Polls never overlap; one
/// under way as it is stopped is dropped. A poll that fails waits longer each
/// time, never less than its interval, and [`POLL_CRASH_CONSECUTIVE`] in a
/// row park it; one rate limited waits as it was told, no failure of its own.
pub async fn poll_until<P: Poller, H>(poller: &mut P, pace: Pace<'_>, mut batch: Batch, mut stopped: impl Future<Output = H> + Unpin + Send) -> H {
    let mut failures = PollFailures::default();
    let mut running = false;
    let mut next = Instant::now();
    // Polls made while catching up (at its own interval, never faster).
    let mut priming = 0u32;
    poller.stands(PollerState::Starting);
    let how = loop {
        let deadline = batch.deadline;
        tokio::select! {
            biased;
            how = &mut stopped => break how,
            _ = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => {
                if let Some((lines, dropped)) = batch.flush(Instant::now()) {
                    poller.passes_on(lines, dropped);
                }
            }
            _ = tokio::time::sleep_until(next) => {
                let polled = tokio::select! {
                    biased;
                    how = &mut stopped => break how,
                    polled = poller.poll(priming) => polled,
                };
                match polled {
                    Ok((fresh, catching_up)) => {
                        failures.clear();
                        priming = if catching_up { priming + 1 } else { 0 };
                        if !running {
                            running = true;
                            poller.stands(PollerState::Running);
                        }
                        for line in fresh {
                            if let Some((lines, dropped)) = batch.push(line, Instant::now()) {
                                poller.passes_on(lines, dropped);
                            }
                        }
                        next = Instant::now() + pace.every;
                    }
                    // Told to wait: no failure of its own, and it says so.
                    Err(PollMiss::RateLimited(said)) => {
                        failures.attempt += 1;
                        let wait = poll_wait(pace.backoff, failures.attempt, pace.interval, &said);
                        running = false;
                        poller.stands(PollerState::Waiting(format!("rate limited; it polls again in {} s: {said}", wait.as_secs())));
                        next = Instant::now() + wait;
                    }
                    // Parked after a few in a row, however slowly they come:
                    // a poll that cannot work (a bad token, output it cannot
                    // read) asks, never retries for ever.
                    Err(PollMiss::Failed(error)) => {
                        let parked = failures.failed();
                        running = false;
                        let said = if parked { format!("{PARKED_NOTICE} ({} polls failed in a row): {error}", failures.in_a_row) } else { error.clone() };
                        poller.stands(PollerState::Failed { error: said, parked });
                        if parked {
                            break stopped.await;
                        }
                        next = Instant::now() + poll_wait(pace.backoff, failures.attempt, pace.interval, &error);
                    }
                }
            }
        }
    };
    if let Some((lines, dropped)) = batch.flush(Instant::now()) {
        poller.passes_on(lines, dropped);
    }
    how
}

/// How long a poll waits after one that did not pass anything on: as long
/// as a rate limit said (`Retry-After`, within
/// [`TRIGGER_RETRY_AFTER_MOST_SECS`]), else its interval doubled for each
/// miss in a row (at most five minutes, or its interval when that is
/// longer), and never less than `backoff` says. Never sooner than its
/// interval.
pub fn poll_wait(backoff: &(dyn Fn(u32) -> Duration + Send + Sync), attempt: u32, interval: Duration, said: &str) -> Duration {
    if let Some(secs) = retry_after_secs(said) {
        return Duration::from_secs(secs.clamp(1, TRIGGER_RETRY_AFTER_MOST_SECS)).max(interval);
    }
    let most = Duration::from_millis(WATCH_BACKOFF_MAX_MS as u64).max(interval);
    let grown = interval.saturating_mul(1u32 << attempt.saturating_sub(1).min(10)).min(most);
    backoff(attempt.max(1)).max(grown)
}
