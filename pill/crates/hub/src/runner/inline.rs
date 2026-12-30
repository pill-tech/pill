//! What a thread's harness session holds natively ([`InlineSpent`]: raw
//! bytes and PDF pages, a request carrying its history), by the frame each
//! part went with. A frame dropped with its connection is made again under
//! its own id ([`super::turn_frame_id`], [`crate::orders::frame_id`]), and a
//! node carries an id out once: counted by it, a file sent twice is held
//! once, and one a node never took is held not at all.

use std::collections::HashMap;

use pill_proto::wire::{PreviewMade, StagedAttachment};
use pill_proto::{AttachmentId, InlineSpent, ThreadId, TurnId};

/// How a turn's frame ids begin, a steer's apart.
const TURN: &str = "turn:";

/// How many turns on a frame given up unanswered is still remembered, in
/// case its node's answer, or its turn's start, comes after all. A turn made
/// again (its line replaced before its node took it) is one more.
const LEFT_FOR: u8 = 8;

/// What one thread's session holds since it last started afresh or was
/// compacted. In memory: a hub restart starts it again at nothing.
#[derive(Debug, Default)]
pub struct SessionInline {
    /// Of frames their node took, no longer told apart.
    settled: InlineSpent,
    /// Of each frame not settled yet, by its id: those sent since the last
    /// turn's, a steer's that still waits for its answer, and those given up
    /// unanswered up to [`LEFT_FOR`] turns back ([`Counted::left`]).
    frames: HashMap<String, Counted>,
}

/// What one frame's files take.
#[derive(Debug, Default)]
struct Counted {
    bytes: u64,
    pdf_pages: u32,
    /// Of `bytes`, the most kept for each smaller copy the node may make
    /// ([`StagedAttachment::native_preview_max_bytes`]), until it says what
    /// it made.
    kept: Vec<(AttachmentId, u64)>,
    /// Its node took it: the session holds its files.
    taken: bool,
    /// How many turns were made since the hub gave it up with no word from
    /// its node that it took it: not counted, unless that word comes yet.
    left: u8,
    /// The thread's last piece as a compaction of the hub's own was handed
    /// ahead of its turn, the first since the frame was sent: a start after
    /// it that names the turn is the compaction's ([`SessionInline::compacts_ahead`]).
    compacts_after: Option<u64>,
}

/// What `thread`'s session holds beside frame `id`
/// ([`SessionInline::beside`]), nothing where none is kept of it.
pub fn beside(all: &HashMap<ThreadId, SessionInline>, thread: &ThreadId, id: &str) -> InlineSpent {
    all.get(thread).map(|held| held.beside(id)).unwrap_or_default()
}

/// [`SessionInline::sent`] of `thread`'s session, begun only by a frame that
/// took something.
pub fn sent(all: &mut HashMap<ThreadId, SessionInline>, thread: &ThreadId, id: &str, beside: InlineSpent, now: InlineSpent, staged: &[StagedAttachment]) {
    let held = match took(beside, now) {
        (0, 0) => all.get_mut(thread),
        _ => Some(all.entry(thread.clone()).or_default()),
    };
    if let Some(held) = held {
        held.sent(id, beside, now, staged);
    }
}

/// The bytes and pages a frame took that brought a session from `beside` to
/// `now`.
fn took(beside: InlineSpent, now: InlineSpent) -> (u64, u32) {
    (now.bytes.saturating_sub(beside.bytes), now.pdf_pages.saturating_sub(beside.pdf_pages))
}

/// Whether turn frame `id` is of `turn` by its name, or (`unnamed`) may be,
/// either naming none.
fn is_of(id: &str, turn: Option<&TurnId>, unnamed: bool) -> bool {
    let Some(rest) = id.strip_prefix(TURN).and_then(|rest| rest.split_once(':')).map(|(_, rest)| rest) else { return false };
    match (super::turn_frame_parts(rest).0, turn) {
        (Some(named), Some(turn)) => named == turn.as_str(),
        _ => unnamed,
    }
}

impl SessionInline {
    /// What the session holds beside what frame `id` itself brought, sent
    /// before or not: what that frame's files are judged against. No images
    /// yet of its message's.
    pub fn beside(&self, id: &str) -> InlineSpent {
        self.frames.iter().filter(|(frame, counted)| *frame != id && counted.left == 0).fold(self.settled, |held, (_, counted)| add(held, counted))
    }

    /// Frame `id` goes with the files of `staged`, having brought what the
    /// session holds from `beside` ([`SessionInline::beside`]) to `now`: in
    /// place of whatever it took when it went before.
    pub fn sent(&mut self, id: &str, beside: InlineSpent, now: InlineSpent, staged: &[StagedAttachment]) {
        let (bytes, pdf_pages) = took(beside, now);
        if bytes == 0 && pdf_pages == 0 {
            self.frames.remove(id);
            return;
        }
        let kept = staged.iter().filter_map(|file| file.native_preview_max_bytes.map(|most| (file.id.clone(), most))).collect();
        self.frames.insert(id.to_owned(), Counted { bytes, pdf_pages, kept, taken: false, left: 0, compacts_after: None });
    }

    /// Its node made these smaller copies of frame `id`'s files: each takes
    /// what it is, not the most kept for it.
    pub fn made(&mut self, id: &str, made: &[PreviewMade]) {
        let Some(counted) = self.frames.get_mut(id) else { return };
        for one in made {
            let Some(at) = counted.kept.iter().position(|(file, _)| *file == one.attachment) else { continue };
            let (_, most) = counted.kept.remove(at);
            counted.bytes = counted.bytes.saturating_sub(most.saturating_sub(one.size));
        }
    }

    /// Its node answered frame `id`: done, its files are the session's,
    /// also where the hub had given the frame up by then; not done, they
    /// never came into it.
    pub fn answered(&mut self, id: &str, done: bool) {
        if !done {
            self.frames.remove(id);
        } else if let Some(counted) = self.frames.get_mut(id) {
            (counted.taken, counted.left) = (true, 0);
        }
    }

    /// A compaction of the hub's own is handed ahead of `turn`, the thread's
    /// last piece at `after`: it brings no files, and its start may name that
    /// turn, however late it comes. So no start after `after` is taken for
    /// one of what was sent for the turn before, until the turn's own message
    /// is sent again ([`SessionInline::sent`]). Kept with the frame, it goes
    /// as that does.
    pub fn compacts_ahead(&mut self, turn: &TurnId, after: u64) {
        for (id, counted) in &mut self.frames {
            if is_of(id, Some(turn), false) {
                counted.compacts_after.get_or_insert(after);
            }
        }
    }

    /// A turn began on the thread's node at piece `seq`, `turn` where it is
    /// named: it took that turn's frame, whether or not its answer ever
    /// comes. Never another turn's; one given up only where it is that turn's
    /// by name; nor one a compaction went ahead of
    /// ([`SessionInline::compacts_ahead`]), whose start this is.
    pub fn begun(&mut self, turn: Option<&TurnId>, seq: u64) {
        for (id, counted) in &mut self.frames {
            if counted.compacts_after.is_some_and(|after| seq > after) {
                continue;
            }
            if is_of(id, turn, counted.left == 0) {
                (counted.taken, counted.left) = (true, 0);
            }
        }
    }

    /// The turn of frame `id` is made. Of the frames before it, those taken
    /// need no telling apart any more. A turn's its node said nothing of is
    /// given up (its message goes in another), and so is a steer's unless it
    /// still waits for its answer (`waits`): neither counts from now, but
    /// each is remembered a while ([`LEFT_FOR`]), as its node may have taken
    /// it unheard and say so late.
    pub fn next_turn(&mut self, id: &str, waits: impl Fn(&str) -> bool) {
        let settled = &mut self.settled;
        self.frames.retain(|frame, counted| {
            if frame == id {
                return true;
            }
            if counted.taken {
                *settled = add(*settled, counted);
                return false;
            }
            if !frame.starts_with(TURN) && waits(frame) {
                return true;
            }
            counted.left += 1;
            counted.left <= LEFT_FOR
        });
    }

    /// The session was compacted: it holds nothing it was sent before (what
    /// was given up included), and what is still on its way comes after.
    pub fn compacted(&mut self) {
        self.settled = InlineSpent::default();
        self.frames.retain(|_, counted| !counted.taken && counted.left == 0);
    }
}

fn add(held: InlineSpent, counted: &Counted) -> InlineSpent {
    InlineSpent { bytes: held.bytes.saturating_add(counted.bytes), pdf_pages: held.pdf_pages.saturating_add(counted.pdf_pages), ..held }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::IdGen;

    fn spent(bytes: u64, pdf_pages: u32) -> InlineSpent {
        InlineSpent { images: 0, bytes, pdf_pages }
    }

    /// Frame `id` sent with files that take this much.
    fn send(held: &mut SessionInline, id: &str, bytes: u64, pdf_pages: u32, staged: &[StagedAttachment]) {
        let beside = held.beside(id);
        held.sent(id, beside, spent(beside.bytes + bytes, beside.pdf_pages + pdf_pages), staged);
    }

    fn may_make(id: &AttachmentId, most: u64) -> StagedAttachment {
        serde_json::from_value(serde_json::json!({ "id": id, "name": "PTT.ogg", "mime": "audio/ogg", "sha256": "ab", "size": 4, "hub_path": "/u/PTT.ogg", "native_preview_max_bytes": most })).unwrap()
    }

    #[test]
    fn a_frame_sent_again_is_counted_once_and_one_refused_not_at_all() {
        let mut held = SessionInline::default();
        send(&mut held, "turn:t:1:m", 12, 60, &[]);
        assert_eq!(held.beside("turn:t:1:m"), spent(0, 0), "made again, judged as the first time");
        send(&mut held, "turn:t:1:m", 12, 60, &[]);
        assert_eq!(held.beside("steer:s"), spent(12, 60));
        held.answered("turn:t:1:m", true);
        // Even taken already (its answer lost with the line): held once.
        send(&mut held, "turn:t:1:m", 12, 60, &[]);
        held.answered("turn:t:1:m", true);
        send(&mut held, "steer:s", 5, 10, &[]);
        assert_eq!(held.beside("next"), spent(17, 70));
        held.answered("steer:s", false);
        assert_eq!(held.beside("next"), spent(12, 60));
        // Made again with nothing native (an older node): nothing held.
        send(&mut held, "steer:u", 5, 10, &[]);
        send(&mut held, "steer:u", 0, 0, &[]);
        assert_eq!(held.beside("next"), spent(12, 60));
    }

    #[test]
    fn the_next_turn_keeps_what_was_taken_and_what_may_yet_be() {
        let mut held = SessionInline::default();
        // Begun, its answer never heard; and one no node ever began.
        send(&mut held, "turn:t:1:a", 1, 0, &[]);
        held.begun(None, 9);
        send(&mut held, "steer:gone", 10, 0, &[]);
        send(&mut held, "steer:waits", 100, 0, &[]);
        held.next_turn("turn:t:2:b", |id| id == "steer:waits");
        send(&mut held, "turn:t:2:b", 1_000, 0, &[]);
        assert_eq!(held.beside("next"), spent(1_101, 0));
        held.next_turn("turn:t:3:c", |_| false);
        assert_eq!(held.beside("next"), spent(1, 0), "never begun, never taken");
    }

    /// A turn the hub ended with no word from its node, which had taken it:
    /// not counted once the next is made (its message goes in another),
    /// until its node says so after all, however the wait went between.
    #[test]
    fn a_turn_given_up_unheard_counts_again_once_its_node_says_it_took_it() {
        let mut ids = IdGen::new();
        let turns: Vec<TurnId> = (1..=3).map(|at| ids.id(at)).collect();
        let frame = |n: usize| format!("turn:t:{}:m{n}", turns[n]);
        let photo: AttachmentId = ids.id(9);
        let given_up = || {
            let mut held = SessionInline::default();
            send(&mut held, &frame(0), 10, 5, &[may_make(&photo, 9)]);
            held.next_turn(&frame(1), |_| false);
            send(&mut held, &frame(1), 100, 0, &[]);
            assert_eq!(held.beside("next"), spent(100, 0), "given up: not counted");
            held
        };
        // Its answer, what its node made of its files said before it.
        let mut held = given_up();
        held.made(&frame(0), &[PreviewMade { attachment: photo.clone(), size: 2 }]);
        assert_eq!(held.beside("next"), spent(100, 0));
        held.answered(&frame(0), true);
        assert_eq!(held.beside("next"), spent(103, 5));
        held.answered(&frame(1), true);
        held.next_turn(&frame(2), |_| false);
        assert_eq!(held.beside("next"), spent(103, 5), "and kept as any taken");
        // Refused after all, or lost in a compaction since: never counted.
        let mut held = given_up();
        held.answered(&frame(0), false);
        held.answered(&frame(0), true);
        assert_eq!(held.beside("next"), spent(100, 0));
        let mut held = given_up();
        held.compacted();
        held.answered(&frame(0), true);
        assert_eq!(held.beside("next"), spent(100, 0));
        // The start of the turn made since says nothing of it; its own does.
        let mut held = given_up();
        held.begun(Some(&turns[1]), 9);
        held.begun(None, 9);
        assert_eq!(held.beside("next"), spent(100, 0));
        held.begun(Some(&turns[0]), 9);
        assert_eq!(held.beside("next"), spent(110, 5));
        // Not remembered for good.
        let mut held = given_up();
        for _ in 0..=LEFT_FOR {
            held.next_turn("turn:t:x", |_| false);
        }
        held.answered(&frame(0), true);
        assert!(held.frames.is_empty(), "{held:?}");
    }

    /// The start of a named turn takes that turn's frame alone, never one
    /// just sent for another.
    #[test]
    fn a_named_start_takes_only_its_own_turns_frame() {
        let mut ids = IdGen::new();
        let (this, other): (TurnId, TurnId) = (ids.id(1), ids.id(2));
        let mut held = SessionInline::default();
        send(&mut held, &format!("turn:t:{this}:m"), 10, 0, &[]);
        held.begun(Some(&other), 9);
        held.next_turn("turn:t:n", |_| false);
        assert_eq!(held.beside("next"), spent(0, 0), "never begun");
        send(&mut held, &format!("turn:t:{this}:m"), 10, 0, &[]);
        held.begun(Some(&this), 9);
        held.next_turn("turn:t:n", |_| false);
        assert_eq!(held.beside("next"), spent(10, 0));
    }

    /// A start after a compaction was handed ahead of a turn is never one of
    /// what was sent for that turn before, given up or not, named or not; one
    /// from before it is, and so is any once its message is sent again. Its
    /// node's own answer always counts.
    #[test]
    fn a_start_after_a_compaction_went_ahead_takes_nothing_sent_before_it() {
        let mut ids = IdGen::new();
        let (this, other): (TurnId, TurnId) = (ids.id(1), ids.id(2));
        let (frame, next) = (format!("turn:t:{this}:m"), format!("turn:t:{other}:n"));
        let compacts = |given_up: bool| {
            let mut held = SessionInline::default();
            send(&mut held, &frame, 10, 5, &[]);
            held.compacts_ahead(&this, 4);
            // Another ahead of it since: the first still counts.
            held.compacts_ahead(&this, 7);
            if given_up {
                held.next_turn(&next, |_| false);
                send(&mut held, &next, 100, 0, &[]);
                assert_eq!(held.beside("new"), spent(100, 0));
            }
            held
        };
        let taken = |held: &SessionInline| held.frames[&frame].taken;
        for given_up in [false, true] {
            let mut held = compacts(given_up);
            held.begun(Some(&this), 5);
            held.begun(None, 6);
            held.begun(Some(&this), 8);
            assert!(!taken(&held), "the compaction's: given up {given_up}");
            held.begun(Some(&this), 4);
            assert!(taken(&held), "its own, from before: given up {given_up}");
            let mut held = compacts(given_up);
            held.answered(&frame, true);
            assert!(taken(&held), "answered: given up {given_up}");
            let mut held = compacts(given_up);
            send(&mut held, &frame, 10, 5, &[]);
            held.begun(Some(&this), 8);
            assert!(taken(&held), "sent again: given up {given_up}");
        }
        // Only that turn's.
        let mut held = compacts(true);
        held.begun(Some(&other), 8);
        assert!(held.frames[&next].taken && !taken(&held));
    }

    /// Nothing is kept of a thread whose frames took nothing.
    #[test]
    fn a_frame_that_takes_nothing_begins_no_count() {
        let thread: ThreadId = IdGen::new().id(1);
        let mut all = HashMap::new();
        sent(&mut all, &thread, "steer:s", spent(0, 0), InlineSpent { images: 3, ..spent(0, 0) }, &[]);
        assert!(all.is_empty());
        let held = beside(&all, &thread, "steer:s");
        sent(&mut all, &thread, "steer:s", held, spent(5, 1), &[]);
        assert_eq!(beside(&all, &thread, "next"), spent(5, 1));
        // The same frame made again with nothing: what it took goes.
        let held = beside(&all, &thread, "steer:s");
        sent(&mut all, &thread, "steer:s", held, spent(0, 0), &[]);
        assert_eq!(beside(&all, &thread, "next"), spent(0, 0));
    }

    #[test]
    fn compacted_it_holds_only_what_is_still_on_its_way() {
        let mut held = SessionInline::default();
        send(&mut held, "turn:t:1:a", 1, 1, &[]);
        held.answered("turn:t:1:a", true);
        held.next_turn("turn:t:2:b", |_| false);
        send(&mut held, "turn:t:2:b", 10, 10, &[]);
        held.answered("turn:t:2:b", true);
        send(&mut held, "steer:s", 100, 100, &[]);
        held.compacted();
        assert_eq!(held.beside("next"), spent(100, 100));
    }

    /// The most kept for each copy a node may make goes back to what it
    /// made: nothing where it made none; never more than was kept; each
    /// once; and only for a frame and a file it was kept for.
    #[test]
    fn what_was_kept_for_a_copy_settles_to_what_was_made() {
        let mut ids = IdGen::new();
        let (a, b, other): (AttachmentId, AttachmentId, AttachmentId) = (ids.id(1), ids.id(2), ids.id(3));
        let files = [may_make(&a, 9), may_make(&b, 9)];
        let mut held = SessionInline::default();
        send(&mut held, "turn:t:1:m", 20, 3, &files);
        let made = |attachment: &AttachmentId, size: u64| PreviewMade { attachment: attachment.clone(), size };
        held.made("turn:t:9:m", &[made(&a, 0)]);
        held.made("turn:t:1:m", &[made(&other, 0)]);
        assert_eq!(held.beside("next"), spent(20, 3));
        held.made("turn:t:1:m", &[made(&a, 4), made(&b, 0)]);
        assert_eq!(held.beside("next"), spent(6, 3), "2 of its own files, and the 4 made");
        held.made("turn:t:1:m", &[made(&a, 0), made(&b, 0)]);
        assert_eq!(held.beside("next"), spent(6, 3), "said again: nothing more");
        // More than was kept is never counted past it.
        send(&mut held, "steer:s", 9, 0, &files[..1]);
        held.made("steer:s", &[made(&a, 50)]);
        assert_eq!(held.beside("next"), spent(15, 3));
    }
}
