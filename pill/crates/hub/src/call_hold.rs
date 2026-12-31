//! How long the hub may hold a call that waits on purpose, for a caller
//! whose harness gives up on a tool sooner than the call asks to wait.
//!
//! A blocking consult or peer question, an `op_wait`, a `job_start` with
//! `wait_ms`, and a `board_read` or `board_task_claim` with `wait` are held
//! until what they wait on comes or their wait runs out, and then answer how
//! it stands (`still_running`, `waiting`, nothing new). Some harnesses give
//! up on any tool call before that, whatever it asked for
//! ([`harness_tool_ceiling`]: Antigravity at 3 minutes), and the node just
//! before them. The hub is then told the call was given up, so a blocking
//! consult was stopped with its answer lost, on a line with nothing wrong.
//!
//! So each such call is held no longer than [`HOLD_MARGIN`] under that
//! ceiling and answers first, what it waited on going on in the background.
//! The hold is scoped to the call ([`CALL_HOLD`]) and only for one a harness
//! made: a thread's own call on the hub's socket has no such ceiling.

use std::time::Duration;

use pill_proto::api::harness_tool_ceiling;
use tokio::time::Instant;

/// How far under the harness's ceiling the hub answers a call it holds:
/// ahead of the node, which gives the call up 5 s under it, by enough to
/// write the answer (a job's last output read from its node) and send it.
pub const HOLD_MARGIN: Duration = Duration::from_secs(15);

/// How long one call may be held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallHold {
    /// When it must be answered by.
    pub by: Instant,
    /// How long that is, from when the call came in.
    pub most: Duration,
}

tokio::task_local! {
    /// How long the call this task is doing may be held, where its caller's
    /// harness has a ceiling: set around a node's call by `Tools`.
    pub static CALL_HOLD: CallHold;
}

/// The most a call from a thread on `harness` is held; `None` where the
/// harness waits as long as the call asks.
pub fn most_for(harness: &str) -> Option<Duration> {
    harness_tool_ceiling(harness).map(|ceiling| ceiling.saturating_sub(HOLD_MARGIN))
}

impl CallHold {
    /// A hold of `most` for a call that came in at `started`.
    pub fn within(started: Instant, most: Duration) -> CallHold {
        CallHold { by: started + most, most }
    }

    /// The hold of the call this task is doing, if it has one.
    pub fn current() -> Option<CallHold> {
        CALL_HOLD.try_with(|hold| *hold).ok()
    }

    /// What is left of it now, for a call that `spent` some of it before it
    /// came in this time (one sent again after the hub restarted, which the
    /// node still counts from when it first sent it).
    pub fn left(&self, spent: Duration) -> Duration {
        self.by.saturating_duration_since(Instant::now()).min(self.most.saturating_sub(spent))
    }
}

/// `deadline`, or when the call this task is doing must be answered by if
/// that is sooner.
pub fn until(deadline: Instant) -> Instant {
    CallHold::current().map_or(deadline, |hold| deadline.min(hold.by))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_harness_with_a_ceiling_is_held_under_it() {
        assert_eq!(most_for("antigravity"), Some(Duration::from_secs(165)));
        for waits in ["claude-code", "codex", "opencode", ""] {
            assert_eq!(most_for(waits), None, "{waits:?} waits as long as the call asks");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_hold_ends_a_wait_sooner_and_never_later() {
        let secs = Duration::from_secs;
        let now = Instant::now();
        assert_eq!(CallHold::current(), None);
        assert_eq!(until(now + secs(300)), now + secs(300), "no hold: as asked");
        CALL_HOLD
            .scope(CallHold::within(now, secs(165)), async {
                assert_eq!(until(now + secs(300)), now + secs(165));
                assert_eq!(until(now + secs(20)), now + secs(20), "a shorter wait stays");
                let hold = CallHold::current().unwrap();
                tokio::time::advance(secs(5)).await;
                assert_eq!(hold.left(Duration::ZERO), secs(160), "from when the call came in");
                assert_eq!(hold.left(secs(100)), secs(65), "less what it spent before");
                assert_eq!(hold.left(secs(500)), Duration::ZERO);
                tokio::time::advance(secs(400)).await;
                assert_eq!(hold.left(Duration::ZERO), Duration::ZERO);
            })
            .await;
    }
}
