//! What was last asked of each notification key, for macOS: Notification
//! Center keeps the notifications themselves, but a show waits (on the
//! settings, on the first permission prompt) before it is added, and a
//! dismissal or a newer show of its key may come in the meantime. Every show
//! and dismissal gets a new generation; a show is added only while it is
//! still its key's latest, and a dismissal that came after a show was added
//! takes it out again once the add has answered.
//!
//! Plain state: `notify::macos` checks and adds under its lock, so the order
//! of adds is the order of these answers.
// Used by the macOS backend alone; built (and tested) everywhere.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::collections::HashMap;

/// Keys kept at once: shows still waiting, and dismissals an older show may
/// still need to hear of. Past this the oldest dismissals go first.
pub const KEYS_CAP: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Show(u64),
    Dismiss(u64),
}

impl Op {
    fn gen(self) -> u64 {
        match self {
            Op::Show(gen) | Op::Dismiss(gen) => gen,
        }
    }
}

/// Once a show's add has answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterAdd {
    Keep,
    /// Dismissed while it was being added: take it out again.
    Remove,
}

#[derive(Debug)]
pub struct KeyOps {
    next_gen: u64,
    ops: HashMap<String, Op>,
    cap: usize,
}

impl Default for KeyOps {
    fn default() -> KeyOps {
        KeyOps::with_cap(KEYS_CAP)
    }
}

impl KeyOps {
    pub fn with_cap(cap: usize) -> KeyOps {
        KeyOps { next_gen: 0, ops: HashMap::new(), cap: cap.max(1) }
    }

    /// A show of `key` begins: its generation.
    pub fn show(&mut self, key: &str) -> u64 {
        self.next_gen += 1;
        self.ops.insert(key.to_string(), Op::Show(self.next_gen));
        self.evict();
        self.next_gen
    }

    /// `key` is dismissed.
    pub fn dismiss(&mut self, key: &str) {
        self.next_gen += 1;
        self.ops.insert(key.to_string(), Op::Dismiss(self.next_gen));
        self.evict();
    }

    /// Every key with a show on its way is dismissed.
    pub fn dismiss_all(&mut self) {
        let showing: Vec<String> = self.ops.iter().filter(|(_, op)| matches!(op, Op::Show(_))).map(|(key, _)| key.clone()).collect();
        for key in showing {
            self.dismiss(&key);
        }
    }

    /// Whether the show `gen` is still the latest asked of `key`: only then
    /// is it added.
    pub fn is_current(&self, key: &str, gen: u64) -> bool {
        self.ops.get(key) == Some(&Op::Show(gen))
    }

    /// The add of the show `gen` answered.
    pub fn added(&mut self, key: &str, gen: u64) -> AfterAdd {
        match self.ops.get(key) {
            Some(Op::Show(latest)) if *latest == gen => {
                // Done with: nothing about this key needs keeping.
                self.ops.remove(key);
                AfterAdd::Keep
            }
            Some(Op::Dismiss(at)) if *at > gen => AfterAdd::Remove,
            // A newer show takes its place by identifier.
            _ => AfterAdd::Keep,
        }
    }

    /// A show that was never added (not current any more, or no
    /// notification center) is done with.
    pub fn finished(&mut self, key: &str, gen: u64) {
        if self.is_current(key, gen) {
            self.ops.remove(key);
        }
    }

    fn evict(&mut self) {
        while self.ops.len() > self.cap {
            let oldest_dismissal = self.ops.iter().filter(|(_, op)| matches!(op, Op::Dismiss(_))).min_by_key(|(_, op)| op.gen()).map(|(k, _)| k.clone());
            let oldest = oldest_dismissal.or_else(|| self.ops.iter().min_by_key(|(_, op)| op.gen()).map(|(k, _)| k.clone()));
            let Some(key) = oldest else { break };
            self.ops.remove(&key);
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.ops.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_show_is_added_and_then_forgotten() {
        let mut keys = KeyOps::default();
        let gen = keys.show("k");
        assert!(keys.is_current("k", gen));
        assert_eq!(keys.added("k", gen), AfterAdd::Keep);
        assert_eq!(keys.len(), 0);
    }

    #[test]
    fn dismissed_while_waiting_it_is_never_added() {
        let mut keys = KeyOps::default();
        let gen = keys.show("k");
        keys.dismiss("k");
        assert!(!keys.is_current("k", gen));
        keys.finished("k", gen);
        // The dismissal is kept for any other show still on its way.
        assert_eq!(keys.len(), 1);
    }

    #[test]
    fn an_older_show_waiting_behind_a_newer_one_is_not_added() {
        let mut keys = KeyOps::default();
        let first = keys.show("k");
        let second = keys.show("k");
        assert!(!keys.is_current("k", first));
        assert!(keys.is_current("k", second));
        keys.finished("k", first);
        assert!(keys.is_current("k", second));
        assert_eq!(keys.added("k", second), AfterAdd::Keep);
        // Other keys are their own.
        let other = keys.show("other");
        assert!(keys.is_current("other", other));
    }

    #[test]
    fn dismissed_while_being_added_it_is_taken_out_again() {
        let mut keys = KeyOps::default();
        let gen = keys.show("k");
        assert!(keys.is_current("k", gen));
        // Added; the dismissal comes before the add answers.
        keys.dismiss("k");
        assert_eq!(keys.added("k", gen), AfterAdd::Remove);
        // Shown again after: that one stays.
        let again = keys.show("k");
        assert_eq!(keys.added("k", again), AfterAdd::Keep);
    }

    #[test]
    fn a_newer_show_after_the_add_is_left_to_replace_it() {
        let mut keys = KeyOps::default();
        let first = keys.show("k");
        let second = keys.show("k");
        assert_eq!(keys.added("k", first), AfterAdd::Keep);
        assert!(keys.is_current("k", second));
        // A dismissal older than the add does not take it out.
        let mut keys = KeyOps::default();
        keys.dismiss("k");
        let gen = keys.show("k");
        assert_eq!(keys.added("k", gen), AfterAdd::Keep);
    }

    #[test]
    fn past_the_cap_old_dismissals_go_before_waiting_shows() {
        let mut keys = KeyOps::with_cap(3);
        let waiting = keys.show("w");
        for key in ["a", "b", "c", "d"] {
            keys.dismiss(key);
        }
        assert_eq!(keys.len(), 3);
        assert!(keys.is_current("w", waiting));
        // Only shows left: the oldest goes.
        let mut keys = KeyOps::with_cap(2);
        let a = keys.show("a");
        let b = keys.show("b");
        let c = keys.show("c");
        assert!(!keys.is_current("a", a));
        assert!(keys.is_current("b", b) && keys.is_current("c", c));
    }
}
