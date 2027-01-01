//! Bounded ACP startup concurrency.
//!
//! An ACP agent's cold start (`initialize`, `session/resume` or `session/new`,
//! configuration) is CPU- and disk-heavy, and on Windows Antigravity's one-file
//! server also unpacks about a gigabyte first, on every launch (on Unix it
//! unpacks nothing). Dozens of agents starting at once on one node (a burst of
//! messages, idle-cap evictions refilling) pushed load past 50 on 16 cores,
//! stretched `initialize` from seconds to minutes and failed handshakes that
//! would each have finished in seconds alone. The gate lets at most N agents
//! of one kind run setup at a time; the rest wait their turn before spawning
//! anything. A permit is held only through setup, so warm sessions prompt in
//! parallel unbounded.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use zeron_proto::HarnessId;

use crate::CancellationToken;

/// How many agents of one kind may run their startup at once by default.
pub const DEFAULT_MAX_CONCURRENT_STARTUPS: usize = 4;

/// Overrides [`DEFAULT_MAX_CONCURRENT_STARTUPS`]: a positive count, or `0`
/// (or anything above [`Semaphore::MAX_PERMITS`]) for no bound at all.
pub const MAX_CONCURRENT_STARTUPS_ENV: &str = "ZERON_ACP_MAX_CONCURRENT_STARTUPS";

/// The startup bound `value` (the env var's, if set) asks for: unset,
/// blank or not a number is the default; `0`, or more than a semaphore can
/// hold ([`Semaphore::MAX_PERMITS`]), is unbounded (`None`).
pub fn parse_max_concurrent_startups(value: Option<&str>) -> Option<usize> {
    match value.map(str::trim).and_then(|v| v.parse::<usize>().ok()) {
        Some(0) => None,
        Some(n) if n > Semaphore::MAX_PERMITS => None,
        Some(n) => Some(n),
        None => Some(DEFAULT_MAX_CONCURRENT_STARTUPS),
    }
}

/// The bound this process runs with ([`MAX_CONCURRENT_STARTUPS_ENV`]).
fn configured_max_concurrent_startups() -> Option<usize> {
    parse_max_concurrent_startups(std::env::var(MAX_CONCURRENT_STARTUPS_ENV).ok().as_deref())
}

/// The run was interrupted while it waited for a startup slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interrupted;

/// A startup slot: released when dropped.
#[derive(Debug)]
pub struct StartupPermit {
    _permit: OwnedSemaphorePermit,
}

/// At most `max` startups at a time (`None`: no bound).
#[derive(Debug)]
pub struct StartupGate {
    semaphore: Option<Arc<Semaphore>>,
    max: Option<usize>,
}

impl StartupGate {
    /// A gate for at most `max` startups at a time. `None`, `0`, or more
    /// than a semaphore can hold ([`Semaphore::MAX_PERMITS`], where
    /// `Semaphore::new` would panic) is unbounded.
    pub fn new(max: Option<usize>) -> Self {
        let max = max.filter(|&n| n > 0 && n <= Semaphore::MAX_PERMITS);
        Self {
            semaphore: max.map(|n| Arc::new(Semaphore::new(n))),
            max,
        }
    }

    /// The process-wide gate for `harness`, shared by every `AcpHarness` of
    /// that kind in this process, so several harness instances cannot
    /// exceed the bound between them.
    pub fn shared(harness: HarnessId) -> Arc<Self> {
        static GATES: OnceLock<Mutex<HashMap<HarnessId, Arc<StartupGate>>>> = OnceLock::new();
        let mut gates = GATES
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        gates
            .entry(harness)
            .or_insert_with(|| Arc::new(Self::new(configured_max_concurrent_startups())))
            .clone()
    }

    /// The bound (`None`: unbounded).
    pub fn max(&self) -> Option<usize> {
        self.max
    }

    /// Slots free right now (`None`: unbounded).
    pub fn available(&self) -> Option<usize> {
        self.semaphore.as_ref().map(|s| s.available_permits())
    }

    /// Wait for a slot: the permit (`None` when unbounded) and how long the
    /// wait took. Cancelling `interrupt` while waiting gives up the place in
    /// line without taking a slot.
    pub async fn acquire(
        &self,
        interrupt: Option<&CancellationToken>,
    ) -> Result<(Option<StartupPermit>, Duration), Interrupted> {
        let started = Instant::now();
        let Some(semaphore) = &self.semaphore else {
            return Ok((None, Duration::ZERO));
        };
        let semaphore = semaphore.clone();
        let permit = match interrupt {
            Some(interrupt) => {
                tokio::select! {
                    biased;
                    _ = interrupt.cancelled() => return Err(Interrupted),
                    permit = semaphore.acquire_owned() => permit,
                }
            }
            None => semaphore.acquire_owned().await,
        };
        // The semaphore is never closed.
        let permit = permit.map_err(|_| Interrupted)?;
        Ok((Some(StartupPermit { _permit: permit }), started.elapsed()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn the_env_bound_parses_like_the_idle_cap() {
        for (value, max) in [
            (None, Some(4)),
            (Some("2"), Some(2)),
            (Some(" 6 "), Some(6)),
            (Some("0"), None),
            (Some("abc"), Some(4)),
            (Some(""), Some(4)),
            (Some("-1"), Some(4)),
        ] {
            assert_eq!(parse_max_concurrent_startups(value), max, "{value:?}");
        }
        assert_eq!(DEFAULT_MAX_CONCURRENT_STARTUPS, 4);
        assert_eq!(
            MAX_CONCURRENT_STARTUPS_ENV,
            "ZERON_ACP_MAX_CONCURRENT_STARTUPS"
        );
    }

    #[test]
    fn a_zero_bound_is_unbounded() {
        assert_eq!(StartupGate::new(Some(0)).max(), None);
        assert_eq!(StartupGate::new(None).available(), None);
        assert_eq!(StartupGate::new(Some(3)).available(), Some(3));
    }

    #[test]
    fn a_bound_past_what_a_semaphore_holds_is_unbounded_not_a_panic() {
        let past = (Semaphore::MAX_PERMITS + 1).to_string();
        assert_eq!(parse_max_concurrent_startups(Some(&past)), None);
        assert_eq!(
            parse_max_concurrent_startups(Some(&usize::MAX.to_string())),
            None
        );
        let most = Semaphore::MAX_PERMITS.to_string();
        assert_eq!(
            parse_max_concurrent_startups(Some(&most)),
            Some(Semaphore::MAX_PERMITS)
        );

        let gate = StartupGate::new(Some(usize::MAX));
        assert_eq!(gate.max(), None);
        assert_eq!(gate.available(), None);
        let gate = StartupGate::new(Some(Semaphore::MAX_PERMITS + 1));
        assert_eq!(gate.max(), None);
        let gate = StartupGate::new(Some(Semaphore::MAX_PERMITS));
        assert_eq!(gate.max(), Some(Semaphore::MAX_PERMITS));
    }

    #[test]
    fn the_shared_gate_is_one_per_harness() {
        let a = StartupGate::shared(HarnessId::Antigravity);
        let b = StartupGate::shared(HarnessId::Antigravity);
        assert!(Arc::ptr_eq(&a, &b));
        let other = StartupGate::shared(HarnessId::Grok);
        assert!(!Arc::ptr_eq(&a, &other));
    }

    #[tokio::test]
    async fn an_unbounded_gate_never_waits() {
        let gate = StartupGate::new(None);
        let (permit, waited) = gate.acquire(None).await.unwrap();
        assert!(permit.is_none());
        assert_eq!(waited, Duration::ZERO);
    }

    #[tokio::test]
    async fn the_bound_holds_and_every_startup_gets_its_turn() {
        let gate = Arc::new(StartupGate::new(Some(2)));
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let mut tasks = Vec::new();
        for _ in 0..8 {
            let (gate, active, peak) = (gate.clone(), active.clone(), peak.clone());
            tasks.push(tokio::spawn(async move {
                let (permit, waited) = gate.acquire(None).await.unwrap();
                assert!(permit.is_some());
                let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(40)).await;
                active.fetch_sub(1, Ordering::SeqCst);
                drop(permit);
                waited
            }));
        }
        let mut waits = Vec::new();
        for task in tasks {
            waits.push(task.await.unwrap());
        }
        assert_eq!(peak.load(Ordering::SeqCst), 2);
        assert_eq!(waits.len(), 8);
        let queued = waits
            .iter()
            .filter(|w| **w >= Duration::from_millis(20))
            .count();
        assert!(queued >= 6, "{waits:?}");
        assert_eq!(gate.available(), Some(2));
    }

    #[tokio::test]
    async fn an_interrupt_while_queued_gives_up_without_a_slot() {
        let gate = Arc::new(StartupGate::new(Some(1)));
        let (held, _) = gate.acquire(None).await.unwrap();
        let interrupt = CancellationToken::new();
        let waiter = {
            let (gate, interrupt) = (gate.clone(), interrupt.clone());
            tokio::spawn(async move { gate.acquire(Some(&interrupt)).await.map(|_| ()) })
        };
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(!waiter.is_finished());
        interrupt.cancel();
        let result = tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .expect("an interrupt ends the wait promptly")
            .unwrap();
        assert_eq!(result, Err(Interrupted));
        // Nothing leaked: the held slot frees the gate entirely.
        assert_eq!(gate.available(), Some(0));
        drop(held);
        assert_eq!(gate.available(), Some(1));
        let (again, _) = gate.acquire(None).await.unwrap();
        assert!(again.is_some());
    }

    #[tokio::test]
    async fn an_already_interrupted_run_never_takes_a_free_slot() {
        let gate = StartupGate::new(Some(1));
        let interrupt = CancellationToken::new();
        interrupt.cancel();
        assert_eq!(
            gate.acquire(Some(&interrupt)).await.map(|_| ()),
            Err(Interrupted)
        );
        assert_eq!(gate.available(), Some(1));
    }
}
