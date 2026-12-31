//! How long Memory's answer (`recall.ask`) may take for a caller that stops
//! waiting on a tool sooner than Memory would take.
//!
//! Memory itself has no deadline (the owner's rule: "if memory takes longer
//! than so be it"): the node waits for it as long as a harness ever waits
//! on a tool (`node::tools::RECALL_ASK_WAIT`), and its answer's model is
//! never cut off while it runs. But some harnesses give up on any tool call
//! long before that, whatever the node would wait: Antigravity's MCP client
//! stops at 3 minutes (`context deadline exceeded`), and its turn is then
//! told nothing at all, its evidence lost with the answer that was late.
//!
//! For a thread on such a harness ([`harness_tool_ceiling`]), the hub gives
//! Memory a budget under that ceiling ([`RecallBudget::for_harness`]),
//! scoped to the call ([`RECALL_BUDGET`]): the answer's model is stopped
//! when the budget is near spent and the evidence itself is the answer
//! (`registry::SYNTHESIS_LATE`), and a search that has not found its
//! evidence by the budget's end says so in words the caller can act on
//! ([`RecallBudget::late`]). A caller on any other harness, the member's
//! own Memory view and the hub's own reads keep Memory's whole time.

use std::time::Duration;

use tokio::time::Instant;

/// How long a harness waits on one tool call, said once for the hub and the
/// node.
pub use pill_proto::api::{ANTIGRAVITY_TOOL_CEILING, harness_tool_ceiling};

/// How far under the harness's ceiling Memory's answer is given: the node's
/// and the harness's own hops, and an answer of many kilobytes sent back.
pub const CEILING_MARGIN: Duration = Duration::from_secs(45);

/// How long before the budget's end the answer's model is stopped, so what
/// follows it (the sources picked, the answer written to the record) still
/// lands within the budget.
pub const SYNTHESIS_MARGIN: Duration = Duration::from_secs(5);

/// Memory's budget for one call: when its answer must be given by, and the
/// ceiling it was set under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecallBudget {
    /// When the answer must be given by.
    pub by: Instant,
    /// The caller's harness's ceiling for a tool call, said when the budget
    /// runs out.
    pub ceiling: Duration,
}

tokio::task_local! {
    /// Memory's budget for the call this task is doing, where its caller's
    /// harness gives up on a tool before Memory would be done: set by the
    /// hub around a thread's `recall_ask` ([`RecallBudget::for_harness`]).
    pub static RECALL_BUDGET: RecallBudget;
}

impl RecallBudget {
    /// The budget for a call that came in at `started` from a thread on
    /// `harness`: its ceiling less [`CEILING_MARGIN`] (never under a
    /// second). `None` where the harness waits as long as Memory takes.
    pub fn for_harness(harness: Option<&str>, started: Instant) -> Option<RecallBudget> {
        let ceiling = harness_tool_ceiling(harness?)?;
        Some(RecallBudget::within(started, ceiling.saturating_sub(CEILING_MARGIN).max(Duration::from_secs(1)), ceiling))
    }

    /// A budget of `within` from `started`, under `ceiling`.
    pub fn within(started: Instant, within: Duration, ceiling: Duration) -> RecallBudget {
        RecallBudget { by: started + within, ceiling }
    }

    /// The budget of the call this task is doing, if it has one.
    pub fn current() -> Option<RecallBudget> {
        RECALL_BUDGET.try_with(|budget| *budget).ok()
    }

    /// When the answer's model must be done by: [`SYNTHESIS_MARGIN`] before
    /// the budget's end.
    pub fn synthesis_by(&self) -> Instant {
        self.by.checked_sub(SYNTHESIS_MARGIN).unwrap_or(self.by)
    }

    /// Why no answer came: the evidence was not found within the budget.
    pub fn late(&self, started: Instant) -> String {
        format!(
            "memory could not gather its evidence within {} s, under the {} s this thread's harness waits on a tool: ask again with fewer, more telling words, a narrower `after`/`before` window or one `project`, or use `recall_search`",
            self.by.saturating_duration_since(started).as_secs().max(1),
            self.ceiling.as_secs()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_harness_with_a_short_ceiling_gets_a_budget_under_it() {
        let now = Instant::now();
        let budget = RecallBudget::for_harness(Some("antigravity"), now).expect("Antigravity gives up at 3 minutes");
        assert_eq!(budget.by, now + Duration::from_secs(135));
        assert_eq!(budget.ceiling, ANTIGRAVITY_TOOL_CEILING);
        assert_eq!(budget.synthesis_by(), now + Duration::from_secs(130));
        for waits in [Some("claude-code"), Some("codex"), Some("opencode"), Some(""), None] {
            assert_eq!(RecallBudget::for_harness(waits, now), None, "{waits:?} waits as long as Memory takes");
        }
    }

    #[test]
    fn a_budget_is_read_only_inside_its_scope_and_says_what_to_do_when_late() {
        assert_eq!(RecallBudget::current(), None);
        let now = Instant::now();
        let budget = RecallBudget::within(now, Duration::from_secs(2), Duration::from_secs(180));
        let read = futures_util::FutureExt::now_or_never(RECALL_BUDGET.scope(budget, async { RecallBudget::current() })).unwrap();
        assert_eq!(read, Some(budget));
        // A budget shorter than its margin: its model is stopped at once.
        assert_eq!(budget.synthesis_by(), budget.by.checked_sub(SYNTHESIS_MARGIN).unwrap_or(budget.by));
        let said = budget.late(now);
        assert!(said.contains("within 2 s") && said.contains("180 s") && said.contains("recall_search"), "{said}");
    }
}
