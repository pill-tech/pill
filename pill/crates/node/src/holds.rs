//! One thing held at a time, by key: a look at the store and what is made of
//! it, which nothing else may come between for the same key. Another key's
//! goes on meanwhile, and one that waits for its turn does so with the
//! runtime's other tasks taken off its thread ([`crate::vm::driver::aside`]).
//!
//! What a map keeps of each key stays under that map's own lock, taken for a
//! look or a change and never while the store is waited for: a hold on the
//! key is what keeps the two together.

use std::collections::HashSet;
use std::hash::Hash;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// The keys held now.
pub(crate) struct Holds<K> {
    held: Mutex<HashSet<K>>,
    /// Told as one is let go.
    freed: Condvar,
}

impl<K> Default for Holds<K> {
    fn default() -> Self {
        Self { held: Mutex::new(HashSet::new()), freed: Condvar::new() }
    }
}

impl<K: Clone + Eq + Hash> Holds<K> {
    fn held(&self) -> MutexGuard<'_, HashSet<K>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Holds `key` until what this returns is dropped, by a panic too: waited
    /// for where another holds it. Never asked for again by who holds it, nor
    /// kept across an await.
    pub(crate) fn hold(&self, key: &K) -> Hold<'_, K> {
        if !self.held().insert(key.clone()) {
            crate::vm::driver::aside(|| {
                let mut held = self.held();
                while !held.insert(key.clone()) {
                    held = self.freed.wait(held).unwrap_or_else(PoisonError::into_inner);
                }
            });
        }
        Hold { holds: self, key: key.clone() }
    }
}

/// One key held ([`Holds::hold`]).
#[must_use = "the key is let go as this is dropped"]
pub(crate) struct Hold<'a, K: Clone + Eq + Hash> {
    holds: &'a Holds<K>,
    key: K,
}

impl<K: Clone + Eq + Hash> Drop for Hold<'_, K> {
    fn drop(&mut self) {
        self.holds.held().remove(&self.key);
        // All: each waits for a key of its own.
        self.holds.freed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use super::*;

    /// One holder of a key at a time, however many ask, and each gets it.
    #[test]
    fn a_key_is_held_by_one_at_a_time() {
        let holds = Arc::new(Holds::<u8>::default());
        let within = Arc::new(AtomicU64::new(0));
        let asking: Vec<_> = (0..8)
            .map(|n| {
                let (holds, within) = (holds.clone(), within.clone());
                std::thread::spawn(move || {
                    for _ in 0..200 {
                        let _hold = holds.hold(&(n % 2));
                        let among = within.fetch_add(1 << (32 * u64::from(n % 2)), Ordering::SeqCst) >> (32 * u64::from(n % 2));
                        assert_eq!(among & 0xffff_ffff, 0, "another holds it");
                        std::thread::yield_now();
                        within.fetch_sub(1 << (32 * u64::from(n % 2)), Ordering::SeqCst);
                    }
                })
            })
            .collect();
        asking.into_iter().for_each(|asks| asks.join().unwrap());
        assert!(holds.held().is_empty());
    }

    /// Another key is free meanwhile, and a holder's panic lets its own go.
    #[test]
    fn a_key_held_keeps_no_other_and_goes_with_a_panic() {
        let holds = Arc::new(Holds::<&str>::default());
        let _other = holds.hold(&"another");
        let panics = {
            let holds = holds.clone();
            std::thread::spawn(move || {
                let _hold = holds.hold(&"one");
                panic!("a test's own");
            })
        };
        assert!(panics.join().is_err());
        drop(holds.hold(&"one"));
    }

    /// One that waits for its key keeps the runtime's only worker from
    /// nothing else: the holder is a task of that very runtime.
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn a_wait_for_a_key_is_off_the_runtime() {
        let holds = Arc::new(Holds::<u8>::default());
        let hold = holds.hold(&1);
        let waits = {
            let holds = holds.clone();
            tokio::spawn(async move { drop(holds.hold(&1)) })
        };
        // The worker goes on, where the wait has it: on timers, and tasks.
        for _ in 0..20 {
            tokio::spawn(tokio::time::sleep(Duration::from_millis(5))).await.unwrap();
        }
        assert!(!waits.is_finished(), "held still");
        drop(hold);
        tokio::time::timeout(Duration::from_secs(20), waits).await.unwrap().unwrap();
    }
}
