//! Notifications on screen through the freedesktop service, kept so a click
//! (`ActionInvoked`) can tell the page which one it was. Plain state with no
//! D-Bus in it: `notify::linux` feeds it what it sends and what it hears, and
//! does what it says (close an orphan, tell the page of a tap).
//!
//! Every show of a key gets a new generation. A reply to `Notify` for a
//! generation no longer the key's newest (shown again, or dismissed, while the
//! call was out) leaves an orphan on screen, which is closed. A signal names a
//! freedesktop id; it acts only on the generation that id was given to, so a
//! late `NotificationClosed` of an older one never takes away a newer one. A
//! signal for an id not known yet, while a `Notify` is out, waits for its
//! reply in a short queue, emptied once nothing is out. At most `cap`
//! notifications are kept: past that the oldest is forgotten (it stays on
//! screen, without click-to-focus). A new server (or connection) starts
//! afresh: `reset_server` forgets every id the old one gave.
// Used by the Linux backend alone; built (and tested) everywhere.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::collections::{HashMap, VecDeque};

use super::Tap;

/// Notifications whose click is kept at once.
pub const LIVE_CAP: usize = 256;
/// Signals held for a `Notify` reply not back yet.
pub const PENDING_CAP: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    /// `ActionInvoked(id, action)`: the only action offered is the click on
    /// the notification itself (`default`).
    Action { xdg_id: u32, action: String },
    /// `NotificationClosed(id, reason)`.
    Closed { xdg_id: u32 },
}

impl Signal {
    pub fn xdg_id(&self) -> u32 {
        match self {
            Signal::Action { xdg_id, .. } | Signal::Closed { xdg_id } => *xdg_id,
        }
    }
}

/// A key's newest show.
#[derive(Debug)]
struct Entry {
    gen: u64,
    tap: Tap,
    /// Its freedesktop id, once `Notify` answered.
    xdg_id: Option<u32>,
    /// The id it asked to take the place of.
    replaces: Option<u32>,
}

/// What a freedesktop id was given to.
#[derive(Debug)]
struct Shown {
    key: String,
    gen: u64,
    tap: Tap,
}

/// A show begun: send `Notify` with `replaces` (0 for none).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Begun {
    pub gen: u64,
    pub replaces: Option<u32>,
}

/// What to do once a reply is in: tell the page of these taps, close these ids.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub taps: Vec<Tap>,
    pub close: Vec<u32>,
}

#[derive(Debug)]
pub struct LinuxLive {
    next_gen: u64,
    by_key: HashMap<String, Entry>,
    by_xdg_id: HashMap<u32, Shown>,
    pending: VecDeque<Signal>,
    cap: usize,
    pending_cap: usize,
}

impl Default for LinuxLive {
    fn default() -> LinuxLive {
        LinuxLive::with_caps(LIVE_CAP, PENDING_CAP)
    }
}

impl LinuxLive {
    pub fn with_caps(cap: usize, pending_cap: usize) -> LinuxLive {
        LinuxLive { next_gen: 0, by_key: HashMap::new(), by_xdg_id: HashMap::new(), pending: VecDeque::new(), cap: cap.max(1), pending_cap }
    }

    /// A new show of `key`, before its `Notify` is sent.
    pub fn begin(&mut self, key: &str, tap: Tap) -> Begun {
        self.next_gen += 1;
        let gen = self.next_gen;
        let replaces = self.by_key.get(key).and_then(|e| e.xdg_id.or(e.replaces));
        self.by_key.insert(key.to_string(), Entry { gen, tap, xdg_id: None, replaces });
        self.evict();
        Begun { gen, replaces }
    }

    /// Whether `gen` is still `key`'s newest show and not yet sent: then
    /// `Some` of the id it should replace.
    pub fn current(&self, key: &str, gen: u64) -> Option<Option<u32>> {
        self.by_key.get(key).filter(|e| e.gen == gen && e.xdg_id.is_none()).map(|e| e.replaces)
    }

    /// The server went away, or this is a new connection: no id the old one
    /// gave means anything now. Shows not yet answered stay (and replace
    /// nothing); everything shown is forgotten.
    pub fn reset_server(&mut self) {
        self.by_xdg_id.clear();
        self.pending.clear();
        self.by_key.retain(|_, e| e.xdg_id.is_none());
        for entry in self.by_key.values_mut() {
            entry.replaces = None;
        }
    }

    /// Signals held for a reply go once no reply is out.
    fn prune_pending(&mut self) {
        if !self.by_key.values().any(|e| e.xdg_id.is_none()) {
            self.pending.clear();
        }
    }

    /// `Notify` for `key`'s generation `gen` answered with `xdg_id`.
    pub fn complete(&mut self, key: &str, gen: u64, xdg_id: u32) -> Done {
        let mut done = Done::default();
        let newest = self.by_key.get(key).is_some_and(|e| e.gen == gen);
        if !newest {
            // Shown again or dismissed while this one was out: what it put on
            // screen is an orphan, unless the newer show is on that same id.
            let newer_on_it = self.by_key.get(key).is_some_and(|e| e.xdg_id == Some(xdg_id) || e.replaces == Some(xdg_id));
            if !newer_on_it {
                if self.by_xdg_id.get(&xdg_id).is_some_and(|s| s.key == key) {
                    self.by_xdg_id.remove(&xdg_id);
                }
                self.pending.retain(|s| s.xdg_id() != xdg_id);
                done.close.push(xdg_id);
            }
            self.prune_pending();
            return done;
        }
        // Older ids of this key: replaced in place (the same id back) or not
        // (a server that does not replace shows a second one, closed here).
        let older: Vec<u32> = self.by_xdg_id.iter().filter(|(id, s)| s.key == key && **id != xdg_id).map(|(id, _)| *id).collect();
        for id in older {
            self.by_xdg_id.remove(&id);
            done.close.push(id);
        }
        done.close.sort_unstable();
        let Some(entry) = self.by_key.get_mut(key) else {
            self.prune_pending();
            return done;
        };
        entry.xdg_id = Some(xdg_id);
        entry.replaces = None;
        self.by_xdg_id.insert(xdg_id, Shown { key: key.to_string(), gen, tap: entry.tap.clone() });
        // Signals that came before this reply.
        let (mine, rest): (VecDeque<Signal>, VecDeque<Signal>) = self.pending.drain(..).partition(|s| s.xdg_id() == xdg_id);
        self.pending = rest;
        for signal in mine {
            if let Some(tap) = self.known(signal) {
                done.taps.push(tap);
            }
        }
        self.evict();
        self.prune_pending();
        done
    }

    /// `Notify` for `key`'s generation `gen` failed: the show before it, if
    /// still on screen, is the key's again.
    pub fn fail(&mut self, key: &str, gen: u64) {
        if !self.by_key.get(key).is_some_and(|e| e.gen == gen) {
            return;
        }
        let Some(entry) = self.by_key.remove(key) else { return };
        let before = entry.replaces.and_then(|id| self.by_xdg_id.get(&id).filter(|s| s.key == key).map(|s| (id, s.gen, s.tap.clone())));
        if let Some((id, gen, tap)) = before {
            self.by_key.insert(key.to_string(), Entry { gen, tap, xdg_id: Some(id), replaces: None });
        }
        self.prune_pending();
    }

    /// Every key with a show, on screen or on its way.
    pub fn keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.by_key.keys().cloned().chain(self.by_xdg_id.values().map(|s| s.key.clone())).collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    /// `key` taken back: the ids to close (its show, and any older one).
    pub fn dismiss(&mut self, key: &str) -> Vec<u32> {
        let mut ids = Vec::new();
        if let Some(entry) = self.by_key.remove(key) {
            ids.extend(entry.xdg_id);
            ids.extend(entry.replaces);
        }
        self.by_xdg_id.retain(|id, s| {
            if s.key == key {
                ids.push(*id);
                false
            } else {
                true
            }
        });
        ids.sort_unstable();
        ids.dedup();
        self.prune_pending();
        ids
    }

    /// A signal from the server: the tap to tell the page of, if a click.
    pub fn signal(&mut self, signal: Signal) -> Option<Tap> {
        if self.by_xdg_id.contains_key(&signal.xdg_id()) {
            return self.known(signal);
        }
        // Not one of ours yet: held only while a reply is out (the server
        // signals for other apps' notifications too).
        if self.pending_cap > 0 && self.by_key.values().any(|e| e.xdg_id.is_none()) {
            if self.pending.len() >= self.pending_cap {
                self.pending.pop_front();
            }
            self.pending.push_back(signal);
        }
        None
    }

    fn known(&mut self, signal: Signal) -> Option<Tap> {
        let shown = self.by_xdg_id.remove(&signal.xdg_id())?;
        if self.by_key.get(&shown.key).is_some_and(|e| e.gen == shown.gen) {
            self.by_key.remove(&shown.key);
        }
        match signal {
            Signal::Action { .. } => Some(shown.tap),
            Signal::Closed { .. } => None,
        }
    }

    /// Past the cap, the oldest go: shown ones first, so a show still out
    /// is not taken for an orphan when it answers.
    fn evict(&mut self) {
        while self.by_key.len() > self.cap {
            let oldest = self.by_key.iter().filter(|(_, e)| e.xdg_id.is_some()).min_by_key(|(_, e)| e.gen).or_else(|| self.by_key.iter().min_by_key(|(_, e)| e.gen)).map(|(k, _)| k.clone());
            let Some(key) = oldest else { break };
            self.by_key.remove(&key);
            self.by_xdg_id.retain(|_, s| s.key != key);
        }
        while self.by_xdg_id.len() > self.cap {
            let Some(id) = self.by_xdg_id.iter().min_by_key(|(_, s)| s.gen).map(|(id, _)| *id) else { break };
            self.by_xdg_id.remove(&id);
        }
    }

    /// `key`'s newest show: its generation and its id once answered.
    #[cfg(test)]
    pub fn tracked(&self, key: &str) -> Option<(u64, Option<u32>)> {
        self.by_key.get(key).map(|e| (e.gen, e.xdg_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(id: &str) -> Tap {
        Tap { id: id.into(), deep_link: Some(format!("pill://ask/{id}")) }
    }

    fn click(xdg_id: u32) -> Signal {
        Signal::Action { xdg_id, action: "default".into() }
    }

    fn closed(xdg_id: u32) -> Signal {
        Signal::Closed { xdg_id }
    }

    #[test]
    fn a_click_tells_the_page_once() {
        let mut live = LinuxLive::default();
        let b = live.begin("k", tap("a"));
        assert_eq!(b, Begun { gen: 1, replaces: None });
        assert_eq!(live.complete("k", b.gen, 7), Done::default());
        assert_eq!(live.signal(click(7)), Some(tap("a")));
        assert_eq!(live.signal(click(7)), None);
        assert_eq!(live.signal(closed(7)), None);
        assert_eq!(live.tracked("k"), None);
    }

    #[test]
    fn generations_only_go_up() {
        let mut live = LinuxLive::default();
        let gens: Vec<u64> = (0..5).map(|i| live.begin(if i % 2 == 0 { "a" } else { "b" }, tap("x")).gen).collect();
        assert_eq!(gens, [1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_second_show_of_a_key_takes_the_first_ones_place() {
        let mut live = LinuxLive::default();
        let first = live.begin("k", tap("a"));
        live.complete("k", first.gen, 7);
        let second = live.begin("k", tap("b"));
        assert_eq!(second.replaces, Some(7));
        // Replaced in place: nothing to close, and a click is the new one's.
        assert_eq!(live.complete("k", second.gen, 7), Done::default());
        assert_eq!(live.signal(click(7)), Some(tap("b")));
        // The server gave a new id: the old one is closed.
        let third = live.begin("k", tap("c"));
        assert_eq!(third.replaces, None);
        live.complete("k", third.gen, 8);
        let fourth = live.begin("k", tap("d"));
        assert_eq!(live.complete("k", fourth.gen, 9), Done { taps: vec![], close: vec![8] });
        assert_eq!(live.signal(click(8)), None);
        assert_eq!(live.signal(click(9)), Some(tap("d")));
    }

    #[test]
    fn a_superseded_show_closes_its_orphan_whichever_reply_comes_first() {
        // Newer reply first.
        let mut live = LinuxLive::default();
        let a = live.begin("k", tap("a"));
        let b = live.begin("k", tap("b"));
        assert_eq!(b.replaces, None);
        assert_eq!(live.complete("k", b.gen, 11), Done::default());
        assert_eq!(live.complete("k", a.gen, 10), Done { taps: vec![], close: vec![10] });
        assert_eq!(live.tracked("k"), Some((b.gen, Some(11))));
        assert_eq!(live.signal(click(11)), Some(tap("b")));
        // Older reply first.
        let mut live = LinuxLive::default();
        let a = live.begin("k", tap("a"));
        let b = live.begin("k", tap("b"));
        assert_eq!(live.complete("k", a.gen, 10), Done { taps: vec![], close: vec![10] });
        assert_eq!(live.complete("k", b.gen, 11), Done::default());
        assert_eq!(live.signal(click(11)), Some(tap("b")));
    }

    #[test]
    fn a_superseded_show_on_the_newer_ones_id_is_not_closed() {
        let mut live = LinuxLive::default();
        let a = live.begin("k", tap("a"));
        live.complete("k", a.gen, 7);
        let b = live.begin("k", tap("b"));
        let c = live.begin("k", tap("c"));
        assert_eq!((b.replaces, c.replaces), (Some(7), Some(7)));
        // Both replaced 7 in place, answered in either order.
        assert_eq!(live.complete("k", c.gen, 7), Done::default());
        assert_eq!(live.complete("k", b.gen, 7), Done::default());
        assert_eq!(live.signal(click(7)), Some(tap("c")));
        let mut live = LinuxLive::default();
        let a = live.begin("k", tap("a"));
        live.complete("k", a.gen, 7);
        let b = live.begin("k", tap("b"));
        let c = live.begin("k", tap("c"));
        assert_eq!(live.complete("k", b.gen, 7), Done::default());
        assert_eq!(live.complete("k", c.gen, 7), Done::default());
        assert_eq!(live.signal(click(7)), Some(tap("c")));
    }

    #[test]
    fn a_stale_close_does_not_take_away_a_newer_show() {
        let mut live = LinuxLive::default();
        let a = live.begin("k", tap("a"));
        live.complete("k", a.gen, 7);
        let b = live.begin("k", tap("b"));
        // The old one closes while the new one is out.
        assert_eq!(live.signal(closed(7)), None);
        assert_eq!(live.tracked("k"), Some((b.gen, None)));
        assert_eq!(live.complete("k", b.gen, 8), Done::default());
        assert_eq!(live.signal(click(8)), Some(tap("b")));
        // A close for the old id afterwards changes nothing either.
        let c = live.begin("k", tap("c"));
        live.complete("k", c.gen, 9);
        assert_eq!(live.signal(closed(8)), None);
        assert_eq!(live.tracked("k"), Some((c.gen, Some(9))));
    }

    #[test]
    fn dismissing_while_out_closes_the_orphan() {
        let mut live = LinuxLive::default();
        let a = live.begin("k", tap("a"));
        assert_eq!(live.dismiss("k"), Vec::<u32>::new());
        assert_eq!(live.complete("k", a.gen, 7), Done { taps: vec![], close: vec![7] });
        assert_eq!(live.signal(click(7)), None);
        // Dismissed while a replacement is out: both ids go.
        let b = live.begin("k", tap("b"));
        live.complete("k", b.gen, 8);
        let c = live.begin("k", tap("c"));
        assert_eq!(live.dismiss("k"), vec![8]);
        assert_eq!(live.complete("k", c.gen, 9), Done { taps: vec![], close: vec![9] });
        assert_eq!(live.tracked("k"), None);
    }

    #[test]
    fn a_signal_before_the_reply_is_held_for_it() {
        let mut live = LinuxLive::default();
        let a = live.begin("k", tap("a"));
        assert_eq!(live.signal(click(7)), None);
        assert_eq!(live.complete("k", a.gen, 7), Done { taps: vec![tap("a")], close: vec![] });
        assert_eq!(live.tracked("k"), None);
        // A close before the reply: nothing to tell, nothing kept.
        let b = live.begin("k", tap("b"));
        live.signal(closed(8));
        assert_eq!(live.complete("k", b.gen, 8), Done::default());
        assert_eq!(live.signal(click(8)), None);
    }

    #[test]
    fn signals_for_others_are_not_held_when_nothing_is_out() {
        let mut live = LinuxLive::with_caps(8, 2);
        assert_eq!(live.signal(click(1)), None);
        assert!(live.pending.is_empty());
        let a = live.begin("k", tap("a"));
        for id in 100..110 {
            live.signal(click(id));
        }
        assert_eq!(live.pending.len(), 2);
        assert_eq!(live.complete("k", a.gen, 109), Done { taps: vec![tap("a")], close: vec![] });
        // Nothing out any more: the other app's signal is not kept.
        assert!(live.pending.is_empty());
    }

    #[test]
    fn held_signals_stay_while_any_reply_is_out() {
        let mut live = LinuxLive::default();
        let a = live.begin("a", tap("a"));
        let b = live.begin("b", tap("b"));
        live.signal(click(50));
        live.signal(click(51));
        live.complete("a", a.gen, 1);
        assert_eq!(live.pending.len(), 2);
        live.fail("b", b.gen);
        assert!(live.pending.is_empty());
        // A dismissal that leaves nothing out empties it too.
        let c = live.begin("c", tap("c"));
        live.signal(click(52));
        live.dismiss("c");
        assert!(live.pending.is_empty());
        // So does a superseded reply that was the last one out.
        let d1 = live.begin("d", tap("d1"));
        let d2 = live.begin("d", tap("d2"));
        live.complete("d", d2.gen, 60);
        live.signal(click(53));
        assert_eq!(live.pending.len(), 0, "nothing is out of the newest show");
        assert_eq!(live.complete("d", d1.gen, 61), Done { taps: vec![], close: vec![61] });
        assert!(live.pending.is_empty());
        let _ = c;
    }

    #[test]
    fn a_show_still_current_is_told_what_to_replace() {
        let mut live = LinuxLive::default();
        let a = live.begin("k", tap("a"));
        assert_eq!(live.current("k", a.gen), Some(None));
        live.complete("k", a.gen, 7);
        assert_eq!(live.current("k", a.gen), None, "already sent");
        let b = live.begin("k", tap("b"));
        assert_eq!(live.current("k", b.gen), Some(Some(7)));
        let c = live.begin("k", tap("c"));
        assert_eq!(live.current("k", b.gen), None, "superseded");
        assert_eq!(live.current("k", c.gen), Some(Some(7)));
        live.dismiss("k");
        assert_eq!(live.current("k", c.gen), None, "dismissed");
        assert_eq!(live.current("other", c.gen), None);
    }

    #[test]
    fn a_new_server_forgets_the_old_ones_ids_and_keeps_shows_still_out() {
        let mut live = LinuxLive::default();
        let a = live.begin("a", tap("a"));
        live.complete("a", a.gen, 1);
        let b = live.begin("b", tap("b"));
        live.complete("b", b.gen, 2);
        // A replacement of b is out, and one of a fresh key.
        let b2 = live.begin("b", tap("b2"));
        let c = live.begin("c", tap("c"));
        live.signal(click(9));
        live.reset_server();
        assert!(live.by_xdg_id.is_empty());
        assert!(live.pending.is_empty());
        assert_eq!(live.tracked("a"), None);
        // Still out, and no longer replacing an id of the old server.
        assert_eq!(live.current("b", b2.gen), Some(None));
        assert_eq!(live.current("c", c.gen), Some(None));
        // The new server's ids (from 1 again) are the shows still out.
        assert_eq!(live.complete("b", b2.gen, 1), Done::default());
        assert_eq!(live.signal(click(1)), Some(tap("b2")));
        assert_eq!(live.complete("c", c.gen, 2), Done::default());
        assert_eq!(live.signal(click(2)), Some(tap("c")));
    }

    #[test]
    fn past_the_cap_the_oldest_go_and_the_newest_keep_their_click() {
        let mut live = LinuxLive::with_caps(3, 4);
        for (i, key) in ["a", "b", "c", "d", "e"].iter().enumerate() {
            let b = live.begin(key, tap(key));
            live.complete(key, b.gen, i as u32 + 1);
        }
        assert_eq!(live.by_key.len(), 3);
        assert_eq!(live.by_xdg_id.len(), 3);
        assert_eq!(live.signal(click(1)), None);
        assert_eq!(live.signal(click(2)), None);
        assert_eq!(live.signal(click(5)), Some(tap("e")));
        assert_eq!(live.signal(click(3)), Some(tap("c")));
        // A show still out is kept over older shown ones.
        let mut live = LinuxLive::with_caps(2, 4);
        let a = live.begin("a", tap("a"));
        let b = live.begin("b", tap("b"));
        live.complete("b", b.gen, 2);
        let c = live.begin("c", tap("c"));
        assert_eq!(live.tracked("b"), None);
        assert_eq!(live.complete("a", a.gen, 1), Done::default());
        live.complete("c", c.gen, 3);
        assert_eq!(live.signal(click(2)), None);
        assert_eq!(live.signal(click(1)), Some(tap("a")));
        assert_eq!(live.signal(click(3)), Some(tap("c")));
    }

    #[test]
    fn a_failed_show_gives_the_key_back_to_the_one_before() {
        let mut live = LinuxLive::default();
        let a = live.begin("k", tap("a"));
        live.complete("k", a.gen, 7);
        let b = live.begin("k", tap("b"));
        live.fail("k", b.gen);
        assert_eq!(live.tracked("k"), Some((a.gen, Some(7))));
        assert_eq!(live.begin("k", tap("c")).replaces, Some(7));
        // A failure of a superseded show changes nothing.
        let mut live = LinuxLive::default();
        let a = live.begin("k", tap("a"));
        let b = live.begin("k", tap("b"));
        live.fail("k", a.gen);
        assert_eq!(live.tracked("k"), Some((b.gen, None)));
        live.fail("k", b.gen);
        assert_eq!(live.tracked("k"), None);
    }
}
