//! One request under way: whether it was cancelled, how long it has, and
//! the sandbox it made.
//!
//! A command run by itself needs none: it is killed when nobody waits for
//! it. A daemon's request ([`crate::daemon`]) shares its process with every
//! other, so what it does (a call to the API, a wait between two looks) asks
//! its [`Ticket`] whether to go on. [`crate::Api::with_ticket`] gives a client
//! one; a client with none is never cancelled and never cut short.

use crate::deadline::answer_within;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::Waker;
use std::time::{Duration, Instant};

/// One request's cancel, time and sandbox, shared by all that work on it.
#[derive(Clone, Default)]
pub struct Ticket(Arc<Inner>);

#[derive(Default)]
struct Inner {
    now: Mutex<Now>,
    changed: Condvar,
    /// When pill stops waiting for it, and when it is to answer by.
    ends: Option<(Instant, Instant)>,
}

#[derive(Default)]
struct Now {
    cancelled: bool,
    /// Who waits on a call to the API, woken by a cancel.
    wakers: Vec<Waker>,
    made: Option<String>,
}

impl std::fmt::Debug for Ticket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let now = self.now();
        f.debug_struct("Ticket").field("cancelled", &now.cancelled).field("made", &now.made).field("time_left", &self.time_left()).finish()
    }
}

impl Ticket {
    /// A request pill gives `time` from now, if it gives it one.
    pub fn new(time: Option<Duration>) -> Ticket {
        let now = Instant::now();
        let ends = time.and_then(|time| Some((now.checked_add(time)?, now.checked_add(answer_within(Some(time))?)?)));
        Ticket(Arc::new(Inner { ends, ..Inner::default() }))
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.0.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets go of the request: a wait of its ends now, and so does a call to
    /// the API but one made to be answered ([`crate::Api::detached`]).
    pub fn cancel(&self) {
        let wakers = {
            let mut now = self.now();
            now.cancelled = true;
            std::mem::take(&mut now.wakers)
        };
        self.0.changed.notify_all();
        wakers.into_iter().for_each(Waker::wake);
    }

    pub fn is_cancelled(&self) -> bool {
        self.now().cancelled
    }

    /// Whether it is cancelled; if not yet, `waker` is woken once it is.
    pub(crate) fn cancelled_or_wakes(&self, waker: &Waker) -> bool {
        let mut now = self.now();
        if !now.cancelled && !now.wakers.iter().any(|w| w.will_wake(waker)) {
            now.wakers.push(waker.clone());
        }
        now.cancelled
    }

    /// Waits `most`, or until it is cancelled: whether it was not.
    pub fn sleep(&self, most: Duration) -> bool {
        let now = self.now();
        let (now, _) = self.0.changed.wait_timeout_while(now, most, |now| !now.cancelled).unwrap_or_else(PoisonError::into_inner);
        !now.cancelled
    }

    /// What is left of the time pill gave it: what a command is told in
    /// `PILL_SANDBOX_TIMEOUT_S`. None where pill gave none.
    pub fn time_left(&self) -> Option<Duration> {
        self.0.ends.map(|(end, _)| end.saturating_duration_since(Instant::now()))
    }

    /// What is left of it to answer in ([`crate::ANSWER_MARGIN`] less).
    pub fn answer_left(&self) -> Option<Duration> {
        self.0.ends.map(|(_, by)| by.saturating_duration_since(Instant::now()))
    }

    /// A `create` was given a sandbox: from now on it is answered with its
    /// `id`, should the request be cancelled or its handler panic.
    pub fn made(&self, id: &str) {
        self.now().made = Some(id.to_owned());
    }

    /// The sandbox made is deleted: there is none to answer with.
    pub fn unmade(&self) {
        self.now().made = None;
    }

    /// The sandbox its `create` made, still there as far as is known.
    pub fn sandbox(&self) -> Option<String> {
        self.now().made.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_ends_as_its_request_is_cancelled() {
        let ticket = Ticket::default();
        assert!(ticket.sleep(Duration::from_millis(5)) && !ticket.is_cancelled());
        let (other, started) = (ticket.clone(), Instant::now());
        let waits = std::thread::spawn(move || other.sleep(Duration::from_secs(30)));
        std::thread::sleep(Duration::from_millis(30));
        ticket.cancel();
        assert!(!waits.join().unwrap() && started.elapsed() < Duration::from_secs(10));
        // Cancelled before: no wait at all.
        assert!(!ticket.sleep(Duration::from_secs(30)) && started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_request_has_the_time_pill_gave_it() {
        assert_eq!((Ticket::default().time_left(), Ticket::new(None).answer_left()), (None, None));
        let ticket = Ticket::new(Some(Duration::from_secs(60)));
        let (left, answer) = (ticket.time_left().unwrap(), ticket.answer_left().unwrap());
        assert!(left <= Duration::from_secs(60) && left > Duration::from_secs(50), "{left:?}");
        assert!(answer <= Duration::from_secs(57) && answer > Duration::from_secs(47), "{answer:?}");
        // More than a clock can say is no end at all, never a panic.
        assert_eq!(Ticket::new(Some(Duration::MAX)).time_left(), None);
    }

    #[test]
    fn a_sandbox_made_is_kept_until_it_is_deleted() {
        let ticket = Ticket::default();
        ticket.clone().made("sb-1");
        assert_eq!(ticket.sandbox().as_deref(), Some("sb-1"));
        ticket.unmade();
        assert_eq!(ticket.sandbox(), None);
    }
}
