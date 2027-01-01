//! The node's queues for the line to its hub, kept apart from the socket
//! that drains them so they can be driven alone: by `pill-node`'s link
//! (`pill/crates/node/src/link.rs`, its only production user) and by model
//! tests that move their clock by hand (`pill/tear-hosts`, `node-link`).
//!
//! - [`JobLines`]: each job's output, bounded ([`JOB_HELD`]) and paced
//!   ([`JOB_RATE`]), its start and end never dropped.
//! - [`RoutineLines`]: routines' results and states (never pushed out by
//!   events) and their watchers' events, bounded ([`ROUTINE_EVENTS_HELD`])
//!   with what was let go counted on.
//! - [`BulkLines`]: pieces of files, pages and matches, small ahead of large
//!   with a large one's turn after [`BULK_SMALL_BURST`], each let go past
//!   [`BULK_TTL`].
//! - [`BundleLines`]: branch handoffs' bundles and pieces of them, one a
//!   turn, each kept for as long as the hub waits for it ([`GIT_BUNDLE_TTL`]).
//!
//! Nothing here reads a clock: every call that needs the time is handed it.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use crate::wire::{JobOut, JobOutKind, JobStream, NodeFrame, RoutineWatchEventFrame, BULK_TTL, GIT_BUNDLE_TTL};
use crate::{JobId, RoutineId};

/// What a job printed that is held for the line, at most, for each job:
/// past it, what more it prints is skipped and said to be.
pub const JOB_HELD: usize = 256 * 1024;
/// The most of one job's output sent each second.
pub const JOB_RATE: usize = 1024 * 1024;
/// The most job output sent before the line's other frames get a turn.
pub const JOB_TURN: usize = 64 * 1024;

/// One job's frames waiting for the line, in their order: that it started,
/// what it printed (bounded), how it ended. Its start and end are never
/// dropped, however much it prints.
#[derive(Default)]
pub struct JobLine {
    pub started: bool,
    pub printed: VecDeque<(JobStream, String)>,
    pub bytes: usize,
    /// Bytes not held since the last said.
    pub skipped: u64,
    pub end: Option<JobOutKind>,
    /// This second's window, and what was sent in it.
    pub window: Option<std::time::Instant>,
    pub sent: usize,
}

impl JobLine {
    fn skip_said(&mut self) {
        if self.skipped > 0 {
            let marker = format!("\n... {} bytes skipped\n", self.skipped);
            self.bytes += marker.len();
            self.printed.push_back((JobStream::Stderr, marker));
            self.skipped = 0;
        }
    }
}

#[derive(Default)]
pub struct JobLines {
    pub order: VecDeque<JobId>,
    pub lines: HashMap<JobId, JobLine>,
}

impl JobLines {
    pub fn put(&mut self, out: JobOut) {
        if !self.lines.contains_key(&out.job) {
            self.order.push_back(out.job.clone());
        }
        let line = self.lines.entry(out.job).or_default();
        match out.out {
            JobOutKind::Started => line.started = true,
            JobOutKind::Printed { stream, text } => {
                if text.is_empty() {
                    return;
                }
                if line.bytes + text.len() > JOB_HELD {
                    line.skipped += text.len() as u64;
                } else {
                    line.skip_said();
                    line.bytes += text.len();
                    line.printed.push_back((stream, text));
                }
            }
            end => line.end = Some(end),
        }
    }

    /// Frames to send now, at most `budget` bytes of output in all and each
    /// job's within its rate, taking turns between jobs; and whether output
    /// is left waiting.
    pub fn take(&mut self, budget: usize, now: std::time::Instant) -> (Vec<NodeFrame>, bool) {
        let mut frames = Vec::new();
        let mut given = 0usize;
        let mut left = false;
        let mut done = Vec::new();
        for job in &self.order {
            let Some(line) = self.lines.get_mut(job) else { continue };
            if line.started {
                frames.push(NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started }));
                line.started = false;
            }
            if line.window.is_none_or(|at| now.duration_since(at) >= Duration::from_secs(1)) {
                line.window = Some(now);
                line.sent = 0;
            }
            while given < budget && line.sent < JOB_RATE {
                let Some((stream, text)) = line.printed.pop_front() else { break };
                line.bytes -= text.len();
                given += text.len();
                line.sent += text.len();
                frames.push(NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Printed { stream, text } }));
            }
            if line.printed.is_empty() {
                line.skip_said();
                if let Some((stream, text)) = line.printed.pop_front() {
                    line.bytes -= text.len();
                    frames.push(NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Printed { stream, text } }));
                }
            }
            if line.printed.is_empty() {
                if let Some(end) = line.end.take() {
                    frames.push(NodeFrame::JobOut(JobOut { job: job.clone(), out: end }));
                    done.push(job.clone());
                }
            } else {
                left = true;
            }
        }
        for job in done {
            self.lines.remove(&job);
            self.order.retain(|j| *j != job);
        }
        // The next turn starts with the next job.
        if self.order.len() > 1 {
            self.order.rotate_left(1);
        }
        (frames, left)
    }
}

/// How many of one routine's watcher events wait for the line, at most:
/// past it the oldest is let go, its lines counted as dropped in the next.
pub const ROUTINE_EVENTS_HELD: usize = 16;
/// How many routines' state frames wait, at most, before the oldest state
/// (never a script's result) is let go.
pub const ROUTINE_CONTROL_HELD: usize = 4_096;
/// The most watcher payload bytes sent before the line's other frames get
/// a turn, and the most of one routine's sent each second.
pub const ROUTINE_TURN: usize = 64 * 1024;
pub const ROUTINE_RATE: usize = 128 * 1024;

/// One routine's watcher events waiting for the line, oldest first.
#[derive(Default)]
pub struct RoutineLine {
    pub events: VecDeque<RoutineWatchEventFrame>,
    /// Lines of events let go before they were sent, not yet said.
    pub lost: u32,
    pub window: Option<std::time::Instant>,
    pub sent: usize,
}

/// Routines' frames waiting for the line, never in `loose`: a script's
/// result and a watcher's state go first and are never pushed out by a
/// watcher's events; events are bounded for each routine and take turns
/// within a budget and a rate, as jobs' output does.
#[derive(Default)]
pub struct RoutineLines {
    pub control: VecDeque<NodeFrame>,
    pub order: VecDeque<RoutineId>,
    pub lines: HashMap<RoutineId, RoutineLine>,
}

pub fn event_bytes(event: &RoutineWatchEventFrame) -> usize {
    event.payloads.iter().map(String::len).sum::<usize>() + 64
}

impl RoutineLines {
    pub fn put(&mut self, frame: NodeFrame) {
        match frame {
            NodeFrame::RoutineWatchEvent(event) => {
                if !self.lines.contains_key(&event.routine) {
                    self.order.push_back(event.routine.clone());
                }
                let line = self.lines.entry(event.routine.clone()).or_default();
                line.events.push_back(event);
                while line.events.len() > ROUTINE_EVENTS_HELD {
                    if let Some(old) = line.events.pop_front() {
                        let lines = u32::try_from(old.payloads.len()).unwrap_or(u32::MAX).saturating_add(old.dropped);
                        line.lost = line.lost.saturating_add(lines);
                    }
                }
            }
            frame => {
                self.control.push_back(frame);
                if self.control.len() > ROUTINE_CONTROL_HELD {
                    // The oldest state goes; a result is always kept.
                    if let Some(at) = self.control.iter().position(|f| matches!(f, NodeFrame::RoutineWatchState(_))) {
                        self.control.remove(at);
                    }
                }
            }
        }
    }

    /// Frames to send now: every result and state, then events within
    /// `budget` bytes in all and each routine's rate, taking turns between
    /// routines; and whether events are left waiting.
    pub fn take(&mut self, budget: usize, now: std::time::Instant) -> (Vec<NodeFrame>, bool) {
        let mut frames: Vec<NodeFrame> = self.control.drain(..).collect();
        let mut given = 0usize;
        let mut left = false;
        for routine in &self.order {
            let Some(line) = self.lines.get_mut(routine) else { continue };
            if line.window.is_none_or(|at| now.duration_since(at) >= Duration::from_secs(1)) {
                line.window = Some(now);
                line.sent = 0;
            }
            while let Some(next) = line.events.front() {
                let size = event_bytes(next);
                // One event always goes when nothing has yet this turn, so
                // a large one is never stuck.
                if line.sent >= ROUTINE_RATE || (given > 0 && given + size > budget) {
                    break;
                }
                let mut event = line.events.pop_front().expect("a front");
                event.dropped = event.dropped.saturating_add(std::mem::take(&mut line.lost));
                given += size;
                line.sent += size;
                frames.push(NodeFrame::RoutineWatchEvent(event));
            }
            left |= !line.events.is_empty();
        }
        self.lines.retain(|_, line| !line.events.is_empty() || line.lost > 0);
        let lines = &self.lines;
        self.order.retain(|routine| lines.contains_key(routine));
        if self.order.len() > 1 {
            self.order.rotate_left(1);
        }
        (frames, left)
    }
}

/// How many bulk frames (pieces of files, pages, matches) wait for the line,
/// at most: past it the oldest of the same tier is let go. The hub asks for
/// the next piece of a file only once it has the one before, so this is a
/// safety bound, never reached by a working line.
pub const BULK_LIMIT: usize = 10_000;
/// A bulk frame up to this many bytes is small: an interactive read, a page,
/// a batch of matches. Small ones go ahead of large ones.
pub const BULK_SMALL_MAX: usize = 64 * 1024;
/// A piece of a file the hub reads (its `files-*` orders, every one
/// `Files::order_id("files")` makes: a member's own reads such as an image
/// in an Ask or a file opened, agents' reads, a thread's file sent on a
/// channel or to the wiki, and file streams) up to this many bytes is small
/// too: the web client reads in pieces of a megabyte, so an image of a few
/// hundred KiB never waits behind a sandbox's pull (`sandbox-pull-*`).
pub const BULK_INTERACTIVE_MAX: usize = 1024 * 1024;
/// The most bulk bytes sent before the line's other frames get a turn (one
/// frame always goes, however large).
pub const BULK_TURN_BYTES: usize = 128 * 1024;
/// The most small bulk frames sent in one turn.
pub const BULK_SMALL_TURN: usize = 16;
/// How many turns in a row small bulk frames may take while a large one
/// waits: then the large one has a turn, so a stream of small reads never
/// starves a large transfer.
pub const BULK_SMALL_BURST: usize = 4;

/// Bulk frames waiting for the line, never in `loose`: a file pulled in
/// pieces of a megabyte never holds back a thread's state, an answer or a
/// heartbeat. Small frames (an interactive read, a page) go ahead of large
/// ones, and a large one still has a turn after [`BULK_SMALL_BURST`] turns
/// of small ones. Each tier keeps its order; a search's batches of matches
/// are always small, so its last batch never overtakes the ones before it.
/// A piece of a file is small or large by the bytes it holds, not by its
/// size on the line, so the usual 64 KiB first piece of a read is small;
/// so is any piece of a hub's file read (`files-*`: a member's, an agent's,
/// a thread's file sent on, a file stream) up to [`BULK_INTERACTIVE_MAX`].
/// Each frame keeps when it was put; one older than [`BULK_TTL`] is let go.
#[derive(Default)]
pub struct BulkLines {
    pub small: VecDeque<(NodeFrame, usize, std::time::Instant)>,
    pub large: VecDeque<(NodeFrame, usize, std::time::Instant)>,
    /// Turns in a row small frames took while a large one waited.
    pub small_streak: usize,
    /// Frames let go past [`BULK_TTL`] since this was last taken, and how
    /// old the oldest of them was: said in the log by whoever holds the
    /// lines, once it lets them go (the node's `Link::take_bulk_kept`).
    pub expired: Option<(usize, Duration)>,
}

impl BulkLines {
    pub fn len(&self) -> usize {
        self.small.len() + self.large.len()
    }

    pub fn is_empty(&self) -> bool {
        self.small.is_empty() && self.large.is_empty()
    }

    /// A frame of about `size` bytes on the line (the node's `bulk_bytes`), put at
    /// `now`.
    pub fn put(&mut self, frame: NodeFrame, size: usize, now: std::time::Instant) {
        let small = match &frame {
            NodeFrame::FilePiece(piece) => {
                piece.length <= BULK_SMALL_MAX as u64 || (piece.id.starts_with("files-") && piece.length <= BULK_INTERACTIVE_MAX as u64)
            }
            NodeFrame::SearchFound(_) => true,
            _ => size <= BULK_SMALL_MAX,
        };
        if self.len() >= BULK_LIMIT {
            // The oldest of the same tier goes, or of the other when that
            // one is empty.
            let (same, other) = if small { (&mut self.small, &mut self.large) } else { (&mut self.large, &mut self.small) };
            if same.pop_front().is_none() {
                other.pop_front();
            }
        }
        if small { self.small.push_back((frame, size, now)) } else { self.large.push_back((frame, size, now)) }
    }

    /// Let go every frame older than [`BULK_TTL`] at `now`. Each tier is in
    /// the order its frames were put, so they are all at its front. Says
    /// how many went and how old the oldest of them was, and keeps the same
    /// tally for the log ([`BulkLines::expired`]): never let go unsaid.
    pub fn expire(&mut self, now: std::time::Instant) -> (usize, Duration) {
        let (mut dropped, mut oldest) = (0usize, Duration::ZERO);
        for tier in [&mut self.small, &mut self.large] {
            while let Some((_, _, at)) = tier.front() {
                let age = now.saturating_duration_since(*at);
                if age <= BULK_TTL {
                    break;
                }
                oldest = oldest.max(age);
                dropped += 1;
                tier.pop_front();
            }
        }
        if dropped > 0 {
            let (before, age) = self.expired.unwrap_or((0, Duration::ZERO));
            self.expired = Some((before + dropped, age.max(oldest)));
        }
        (dropped, oldest)
    }

    /// As [`BulkLines::take_kept`], the frames alone.
    pub fn take(&mut self, budget: usize, now: std::time::Instant) -> (Vec<NodeFrame>, bool) {
        let (taken, left) = self.take_kept(budget, now);
        (taken.into_iter().map(|taken| taken.frame).collect(), left)
    }

    /// Frames to send now: small ones within `budget` bytes and
    /// [`BULK_SMALL_TURN`] frames (one always), or one large one when no
    /// small one waits or small ones have had their burst; and whether any
    /// is left waiting. Frames past [`BULK_TTL`] are let go first. Each is
    /// kept with what it was put with, so one not sent after all goes back
    /// where it was ([`BulkLines::put_back`]).
    pub fn take_kept(&mut self, budget: usize, now: std::time::Instant) -> (Vec<BulkTaken>, bool) {
        self.expire(now);
        let mut frames = Vec::new();
        if !self.small.is_empty() && (self.large.is_empty() || self.small_streak < BULK_SMALL_BURST) {
            let mut given = 0usize;
            while frames.len() < BULK_SMALL_TURN {
                let Some((_, size, _)) = self.small.front() else { break };
                if !frames.is_empty() && given + size > budget {
                    break;
                }
                let (frame, size, at) = self.small.pop_front().expect("a front");
                given += size;
                frames.push(BulkTaken { frame, size, at, small: true });
            }
            self.small_streak = if self.large.is_empty() { 0 } else { self.small_streak + 1 };
        } else if let Some((frame, size, at)) = self.large.pop_front() {
            frames.push(BulkTaken { frame, size, at, small: false });
            self.small_streak = 0;
        }
        (frames, !self.small.is_empty() || !self.large.is_empty())
    }

    /// Frames taken for the line and not sent after all (the writer gave
    /// the line to something urgent first), put back at the front of their
    /// tiers, in their order, as they were put: they go next, and are let
    /// go past [`BULK_TTL`] of when they were first put, as ever.
    pub fn put_back(&mut self, rest: Vec<BulkTaken>) {
        for BulkTaken { frame, size, at, small } in rest.into_iter().rev() {
            if small { self.small.push_front((frame, size, at)) } else { self.large.push_front((frame, size, at)) }
        }
    }
}

/// A bulk frame taken for the line ([`BulkLines::take_kept`]), with its
/// size, when it was put, and its tier.
pub struct BulkTaken {
    pub frame: NodeFrame,
    pub size: usize,
    pub at: std::time::Instant,
    pub small: bool,
}

/// The most bundle frames held for the line: far more than every handoff
/// under way asks for at once.
pub const BUNDLES_HELD: usize = 256;

/// Branch handoffs' bundles and pieces of them waiting for the line, never
/// in `loose`: up to a megabyte each, several asked for at once, they would
/// hold back a call of the hub's tools and every other answer queued behind
/// them. Nor in [`BulkLines`], which lets a frame go at [`BULK_TTL`]: the hub
/// waits for these up to [`GIT_BUNDLE_TTL`], and asks for none again. They
/// keep their order.
#[derive(Default)]
pub struct BundleLines {
    waiting: VecDeque<(NodeFrame, std::time::Instant)>,
    /// Frames let go unsent (past [`GIT_BUNDLE_TTL`], or past
    /// [`BUNDLES_HELD`]) since this was last taken, and how long the one
    /// that waited longest had: said in the log by whoever holds the lines.
    pub let_go: Option<(usize, Duration)>,
}

/// The order a bundle frame answers.
fn bundle_id(frame: &NodeFrame) -> Option<&str> {
    match frame {
        NodeFrame::GitBundlePiece(piece) => Some(&piece.id),
        NodeFrame::GitBundleExported(exported) => Some(&exported.id),
        _ => None,
    }
}

impl BundleLines {
    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// A frame put at `now`. An answer to an order whose answer waits
    /// already (the order came twice, its line lost between) takes that
    /// one's place, and is not sent twice.
    pub fn put(&mut self, frame: NodeFrame, now: std::time::Instant) {
        if let Some(id) = bundle_id(&frame) {
            self.waiting.retain(|(held, _)| bundle_id(held) != Some(id));
        }
        if self.waiting.len() >= BUNDLES_HELD {
            self.let_go_first(now);
        }
        self.waiting.push_back((frame, now));
    }

    /// The next frame to send, and whether any is left waiting. Those past
    /// [`GIT_BUNDLE_TTL`] are let go first: the hub waits for them no more.
    pub fn take(&mut self, now: std::time::Instant) -> (Option<NodeFrame>, bool) {
        while self.waiting.front().is_some_and(|(_, at)| now.saturating_duration_since(*at) > GIT_BUNDLE_TTL) {
            self.let_go_first(now);
        }
        let next = self.waiting.pop_front().map(|(frame, _)| frame);
        (next, !self.waiting.is_empty())
    }

    /// Lets go of the frame that waited longest, and counts it.
    fn let_go_first(&mut self, now: std::time::Instant) {
        let Some((_, at)) = self.waiting.pop_front() else { return };
        let (count, oldest) = self.let_go.unwrap_or_default();
        self.let_go = Some((count + 1, oldest.max(now.saturating_duration_since(at))));
    }
}

#[cfg(test)]
mod bundle_tests {
    use super::*;
    use crate::wire::{GitBundleExported, GitBundlePiece};
    use std::time::Instant;

    fn piece(id: &str) -> NodeFrame {
        NodeFrame::GitBundlePiece(GitBundlePiece { id: id.to_owned(), ..Default::default() })
    }

    /// All that goes at `now`, in order.
    fn all_at(lines: &mut BundleLines, now: Instant) -> Vec<String> {
        std::iter::from_fn(|| lines.take(now).0).map(|frame| bundle_id(&frame).expect("a bundle's").to_owned()).collect()
    }

    /// A bundle's frames go one at a time in their order, kept ten times as
    /// long as any other bulk frame and for as long as the hub waits for
    /// them, then let go and counted.
    #[test]
    fn a_bundles_pieces_wait_as_long_as_the_hub_does() {
        let t0 = Instant::now();
        let mut lines = BundleLines::default();
        lines.put(piece("b-0"), t0);
        lines.put(NodeFrame::GitBundleExported(GitBundleExported { id: "e-0".into(), ..Default::default() }), t0);
        lines.put(piece("b-1"), t0 + Duration::from_secs(60));
        let (first, left) = lines.take(t0 + 2 * BULK_TTL);
        assert_eq!((first, left, lines.len()), (Some(piece("b-0")), true, 2));
        assert_eq!(all_at(&mut lines, t0 + GIT_BUNDLE_TTL), ["e-0", "b-1"]);
        assert!(lines.is_empty() && lines.let_go.is_none());

        lines.put(piece("old"), t0);
        lines.put(piece("fresh"), t0 + Duration::from_secs(60));
        assert_eq!(all_at(&mut lines, t0 + GIT_BUNDLE_TTL + Duration::from_secs(1)), ["fresh"]);
        assert_eq!(lines.let_go.take(), Some((1, GIT_BUNDLE_TTL + Duration::from_secs(1))));
    }

    /// An order answered twice has one answer on the line, the later; and
    /// what waits is bounded, the one that waited longest let go.
    #[test]
    fn an_order_has_one_answer_waiting_and_what_waits_is_bounded() {
        let t0 = Instant::now();
        let mut lines = BundleLines::default();
        for id in ["a", "b", "a"] {
            lines.put(piece(id), t0);
        }
        assert_eq!(all_at(&mut lines, t0), ["b", "a"]);
        for n in 0..=BUNDLES_HELD {
            lines.put(piece(&n.to_string()), t0);
        }
        assert_eq!((lines.len(), lines.let_go), (BUNDLES_HELD, Some((1, Duration::ZERO))));
        assert_eq!(all_at(&mut lines, t0)[0], "1");
    }
}
