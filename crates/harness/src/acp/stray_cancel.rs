//! A `session/cancel` of ours that reached an idle session, and the prompt
//! after it.
//!
//! A steer preempts an agent without `_session/steering` by cancelling the
//! generation, and a turn stop sends the same `session/cancel`. Either can
//! race the turn finishing of itself: the prompt settles `end_turn` (not
//! `cancelled`) and the cancel lands on a session with nothing to cancel.
//! Some agents keep such a stray cancel and spend it on the NEXT prompt:
//!
//! - Hermes (`hermes acp`, verified live 2026-12-09): the next prompt answers
//!   "Stopped waiting for another Hermes process on this session." and ends
//!   its turn, having done nothing.
//! - Hermes 0.20 fails it with an internal error.
//! - An agent may also settle it `cancelled` at once.
//! - Antigravity (read from agy_acp_server 1.5.2's own code, not captured
//!   live) keeps none on an idle session: sending a prompt clears it. Where
//!   its Cascade still ran on as the cancel came, the next prompt first
//!   drains that run, meets the cancel there and never reaches the model: it
//!   streams its cancel echo ([`super::cancel_echo`]) and settles
//!   `cancelled`. Where the cancel ends its run instead, its reply is an
//!   execution error that says only so (`Agent execution error: context
//!   canceled`).
//!
//! That next prompt carries the steers (or the member's next message), and a
//! clean settle, or the reply's text, confirms them (`Steered`): the
//! engine's ledger retires a steer the agent never took.
//!
//! [`StrayCancelWatch`] watches the one prompt sent right after a stray
//! cancel. Until it shows anything else, text that may still be one of the
//! agent's known answers to the cancel ([`STRAY_REPLIES`], agy's
//! [`ECHOES`], or an execution error of agy's) is held back (from the
//! transcript, and from confirming a steer). The prompt counts as spent on
//! the cancel ([`StrayCancelWatch::spent`]) when it settled with nothing but
//! such an answer (the echo only where it settled `cancelled`, as agy always
//! does; the execution error only where it names a cancellation and nothing
//! else, [`is_cancelled_run`]), or settled `cancelled` or failed with no
//! progress at all. The run then sends it once more, with the same steers
//! owing the same boundaries. The cancel is spent by then: the re-send is not
//! watched.
//!
//! The close of a call from before the prompt is no sign of it while it is
//! watched ([`StrayCancelWatch::closes_earlier_call`]): agy fails the calls it
//! was allowed but never ran, left from the run it drained, between its echo
//! and the `cancelled` settle. Such a close is a bare result, or the call
//! said again with its result (an update that carries a fresh title or input,
//! or a spawn call held back until it failed). The second is told from a call
//! of the prompt's own by its id: one still open as the prompt went out.
//!
//! An execution error of any other cause is the prompt's own failure: it is
//! let go ([`StrayCancelWatch::release_failure`]) before the turn's end is
//! read for one, and the turn fails on it. So is it where the prompt never
//! settles ([`StrayCancelWatch::end_unsettled`]); an answer to the cancel is
//! dropped there, its steers left for the engine to send again.

use super::cancel_echo::ECHOES;
use super::provider_error::is_our_cancel;
use std::collections::HashSet;
use zeron_proto::{
    AGENT_EXECUTION_ERROR_SAID, AgentEvent, BARE_EXECUTION_ERROR_CAP, agent_execution_error,
    bare_execution_error,
};

/// What an agent answers a prompt with when it spends a stray cancel on it.
const STRAY_REPLIES: &[&str] = &["Stopped waiting for another Hermes process on this session."];

/// The per-run watch on the prompt after a stray cancel.
#[derive(Debug, Default)]
pub(crate) struct StrayCancelWatch {
    /// The prompt in flight went out right after a stray cancel, and has
    /// shown nothing yet but text that may be its answer to the cancel.
    watching: bool,
    /// Text held while watching: whitespace and the start (or all) of a
    /// known reply.
    held: String,
    /// The calls said and not yet resolved, whichever prompt they came under.
    open: HashSet<String>,
    /// The calls still open as the watched prompt went out. Empty unless it
    /// is watched.
    earlier: HashSet<String>,
}

impl StrayCancelWatch {
    /// A new prompt goes out (never the re-send): watched when it follows a
    /// stray cancel. Anything still held from the prompt before is dropped.
    /// `unsaid` are the calls open on the wire that were never passed on
    /// ([`super::SubagentObserver::held_spawns`]).
    pub(crate) fn prompt_sent(&mut self, after_stray_cancel: bool, unsaid: Vec<String>) {
        self.end_watch();
        if after_stray_cancel {
            self.watching = true;
            self.earlier = self.open.iter().cloned().chain(unsaid).collect();
        }
    }

    /// Nothing is watched, held or told apart any more.
    fn end_watch(&mut self) {
        self.watching = false;
        self.held.clear();
        self.earlier.clear();
    }

    /// The prompt in flight is sent once more: what it held was the
    /// agent's answer to the cancel, and goes. The re-send is not watched.
    pub(crate) fn resent(&mut self) {
        self.end_watch();
    }

    /// The prompt in flight was spent on the cancel but is not sent once
    /// more here (a stop, an interrupt, or a preempt that folds it into the
    /// next prompt): its answer to the cancel goes all the same, and the
    /// watch ends.
    pub(crate) fn drop_reply(&mut self) {
        self.end_watch();
    }

    /// The prompt in flight is still watched: what it streamed so far may
    /// be its answer to a stray cancel, so its end is not yet known to be
    /// its own (the end-turn drain never settles it).
    pub(crate) fn is_watching(&self) -> bool {
        self.watching
    }

    /// The prompt in flight, now settled with `result_ok` and `cancelled`
    /// (its stop reason was `cancelled`), was spent on the stray cancel:
    /// watched to its end, and it answered only with a known reply (agy's
    /// echo counts only where it settled `cancelled`: ended otherwise, the
    /// words are an answer) or with its run cancelled ([`is_cancelled_run`],
    /// however it settled), or settled `cancelled` or failed with nothing
    /// held.
    pub(crate) fn spent(&self, result_ok: bool, cancelled: bool) -> bool {
        if !self.watching {
            return false;
        }
        let held = self.held.trim();
        if held.is_empty() {
            return !result_ok || cancelled;
        }
        is_one_of(held, STRAY_REPLIES)
            || (cancelled && is_one_of(held, ECHOES))
            || is_cancelled_run(held)
    }

    /// `event`, passed on by [`Self::pass_all`], is of the close of a tool
    /// call from before the watched prompt: its result (one the prompt opened
    /// would have ended the watch as it opened), or the call said again with
    /// it (said again alone, it would have ended the watch too). It says
    /// nothing of whether the agent took the prompt, so it neither ends the
    /// watch nor confirms a steer.
    pub(crate) fn closes_earlier_call(&self, event: &AgentEvent) -> bool {
        self.watching
            && match event {
                AgentEvent::ToolResult { .. } => true,
                AgentEvent::ToolCall { id, .. } => self.earlier.contains(id),
                _ => false,
            }
    }

    /// Keep [`Self::open`] up with an event passed on. (The live plan is said
    /// with its result each time, so it is never left open.)
    fn track(&mut self, event: &AgentEvent) {
        match event {
            AgentEvent::ToolCall { id, .. } => {
                self.open.insert(id.clone());
            }
            AgentEvent::ToolResult { id, .. } => {
                self.open.remove(id);
            }
            _ => {}
        }
    }

    /// The events to emit for `events`, in order: held text is released
    /// (and the watch ends) once the prompt shows real progress
    /// ([`super::confirms_steer`]: text that is no possible answer to the
    /// cancel, a thought, a tool call, an image or a question). Anything
    /// else passes without ending it: an earlier call's close
    /// ([`Self::closes_earlier_call`]), usage bookkeeping, a background
    /// subagent's traffic, and boilerplate such as a re-advertised command
    /// list, which no agent sends as an answer.
    ///
    /// An earlier call said again with no result in `events` is no close, and
    /// ends the watch: an agent may use an id again for a call of the
    /// prompt's own.
    pub(crate) fn pass_all(&mut self, events: Vec<AgentEvent>) -> Vec<AgentEvent> {
        for event in &events {
            self.track(event);
        }
        if !self.watching {
            return events;
        }
        let resolved: HashSet<String> = events
            .iter()
            .filter_map(|event| match event {
                AgentEvent::ToolResult { id, .. } => Some(id.clone()),
                _ => None,
            })
            .collect();
        let said_alone = |event: &AgentEvent| match event {
            AgentEvent::ToolCall { id, .. } => !resolved.contains(id),
            _ => false,
        };
        let mut out = Vec::with_capacity(events.len());
        for event in events {
            if !self.watching {
                out.push(event);
                continue;
            }
            match event {
                AgentEvent::TextDelta { text } => {
                    self.held.push_str(&text);
                    if !may_be_reply(&self.held) {
                        out.extend(self.release());
                    }
                }
                other
                    if super::confirms_steer(&other)
                        && (!self.closes_earlier_call(&other) || said_alone(&other)) =>
                {
                    out.extend(self.release());
                    out.push(other);
                }
                other => out.push(other),
            }
        }
        out
    }

    /// End the watch: held text goes out as the prose it turned out to be
    /// (the agent asked us something, or the prompt is not re-sent).
    pub(crate) fn release(&mut self) -> Vec<AgentEvent> {
        self.watching = false;
        let held = std::mem::take(&mut self.held);
        if held.is_empty() {
            Vec::new()
        } else {
            vec![AgentEvent::TextDelta { text: held }]
        }
    }

    /// The prompt settled, or ends unanswered: an execution error held that
    /// names any cause but a cancellation (a 502, a 429 racing the cancel) is
    /// its own failure. It goes out, so the turn's end is read as failing on
    /// it. Whatever else is held stays, for [`Self::spent`].
    pub(crate) fn release_failure(&mut self) -> Vec<AgentEvent> {
        if bare_execution_error(&self.held).is_none() || self.holds_cancelled_run() {
            return Vec::new();
        }
        self.release()
    }

    /// The turn ends on a prompt that never settled and is not sent once
    /// more: its agent died, fell silent, or is retired. The prompt's own
    /// failure goes out ([`Self::release_failure`]) and the watch ends. What
    /// else it held may be the agent's answer to the stray cancel (its run
    /// cancelled, above all): that is no reply, so it is never shown and
    /// confirms no steer.
    pub(crate) fn end_unsettled(&mut self) -> Vec<AgentEvent> {
        let own = self.release_failure();
        self.drop_reply();
        own
    }

    /// All the prompt in flight has said is that its run was cancelled
    /// ([`is_cancelled_run`]): it never answered.
    pub(crate) fn holds_cancelled_run(&self) -> bool {
        is_cancelled_run(&self.held)
    }
}

/// `text` (leading whitespace aside) is a known reply or agy's bare
/// execution error, or could still grow into one; whitespace after a complete
/// one is still held.
fn may_be_reply(text: &str) -> bool {
    let text = text.trim_start();
    if AGENT_EXECUTION_ERROR_SAID.starts_with(text) {
        return true;
    }
    if text.starts_with(AGENT_EXECUTION_ERROR_SAID) {
        // One line, as `bare_execution_error` reads it.
        let said = text.trim_end();
        return said.len() <= BARE_EXECUTION_ERROR_CAP && !said.contains(['\n', '\r', '`']);
    }
    STRAY_REPLIES.iter().chain(ECHOES).any(|reply| {
        reply.starts_with(text)
            || text
                .strip_prefix(reply)
                .is_some_and(|rest| rest.trim().is_empty())
    })
}

/// `text` is agy's bare execution error and says only that its run was
/// cancelled (`Agent execution error: context canceled`), as the error a turn
/// would end on is read ([`is_our_cancel`]): never one that names an HTTP
/// status, whatever else it says.
fn is_cancelled_run(text: &str) -> bool {
    bare_execution_error(text).is_some_and(|said| is_our_cancel(&agent_execution_error("", said)))
}

/// `text` (trimmed) is one of `replies`, its closing period optional.
fn is_one_of(text: &str, replies: &[&str]) -> bool {
    replies
        .iter()
        .any(|reply| text == *reply || reply.strip_suffix('.') == Some(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERMES: &str = "Stopped waiting for another Hermes process on this session.";

    fn text(t: &str) -> AgentEvent {
        AgentEvent::TextDelta { text: t.into() }
    }

    fn texts(events: &[AgentEvent]) -> String {
        events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::TextDelta { text } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn watched() -> StrayCancelWatch {
        let mut watch = StrayCancelWatch::default();
        watch.prompt_sent(true, Vec::new());
        watch
    }

    #[test]
    fn an_unwatched_prompt_passes_through_and_is_never_spent() {
        let mut watch = StrayCancelWatch::default();
        watch.prompt_sent(false, Vec::new());
        assert_eq!(texts(&watch.pass_all(vec![text(HERMES)])), HERMES);
        assert!(!watch.spent(true, false));
        assert!(!watch.spent(false, false));
        assert!(!watch.spent(true, true));
    }

    #[test]
    fn the_hermes_reply_split_at_every_point_is_held_and_spends_the_prompt() {
        for cut in 1..HERMES.len() {
            let mut watch = watched();
            let out = watch.pass_all(vec![text(&HERMES[..cut]), text(&HERMES[cut..]), text("\n")]);
            assert!(out.is_empty(), "cut at {cut}: {out:?}");
            assert!(watch.is_watching());
            assert!(watch.spent(true, false), "cut at {cut}");
        }
        let mut watch = watched();
        assert!(
            watch
                .pass_all(vec![text(HERMES.strip_suffix('.').unwrap())])
                .is_empty()
        );
        assert!(watch.spent(true, false), "the closing period is optional");
    }

    #[test]
    fn agys_echo_split_at_every_point_spends_only_a_prompt_settled_cancelled() {
        for echo in ECHOES {
            let said = format!("\n\n{echo}");
            for cut in 1..said.len() {
                let mut watch = watched();
                let out = watch.pass_all(vec![text(&said[..cut]), text(&said[cut..])]);
                assert!(out.is_empty(), "cut at {cut}: {out:?}");
                assert!(watch.spent(true, true), "cut at {cut}");
                assert!(!watch.spent(true, false), "ended of itself: an answer");
                assert_eq!(texts(&watch.release()), said, "and shown as one");
            }
        }
    }

    #[test]
    fn agys_cancelled_run_split_at_every_point_spends_the_prompt_however_it_settled() {
        for said in [
            "Agent execution error: context canceled",
            "Agent execution error: Post \"https://x\": context canceled",
            "\nAgent execution error: rpc error: code = Canceled desc = context canceled\n",
        ] {
            for cut in 1..said.len() {
                let mut watch = watched();
                let out = watch.pass_all(vec![text(&said[..cut]), text(&said[cut..])]);
                assert!(out.is_empty(), "{said:?} cut at {cut}: {out:?}");
                assert!(watch.release_failure().is_empty(), "no failure of its own");
                assert!(watch.is_watching());
                for (ok, cancelled) in [(true, false), (true, true), (false, false)] {
                    assert!(watch.spent(ok, cancelled), "{said:?} cut at {cut}");
                }
            }
        }
    }

    #[test]
    fn an_execution_error_of_its_own_is_let_go_before_the_end_is_read() {
        for said in [
            "Agent execution error: model unreachable: Error 502, Message: Bad Gateway",
            "Agent execution error: could not find doneCh for checkpoint",
            "Agent execution error: Error 429, Message: context canceled, Status: 429 Too Many Requests",
        ] {
            let mut watch = watched();
            assert!(watch.pass_all(vec![text(said)]).is_empty(), "{said:?}");
            assert!(!watch.spent(true, false), "{said:?}");
            assert_eq!(texts(&watch.release_failure()), said);
            assert!(!watch.is_watching(), "{said:?}");
        }
        // What is no execution error stays held for `spent`.
        for said in [HERMES, "Agent execution error:", "Agent exec"] {
            let mut watch = watched();
            assert!(watch.pass_all(vec![text(said)]).is_empty(), "{said:?}");
            assert!(watch.release_failure().is_empty(), "{said:?}");
            assert!(watch.is_watching(), "{said:?}");
        }
    }

    #[test]
    fn a_prompt_never_settled_shows_its_own_failure_and_never_a_cancelled_run() {
        for (said, shown) in [
            ("Agent execution error: context canceled", ""),
            (
                "Agent execution error: Error 502",
                "Agent execution error: Error 502",
            ),
            (HERMES, ""),
            ("Agent exec", ""),
        ] {
            let mut watch = watched();
            assert!(watch.pass_all(vec![text(said)]).is_empty(), "{said:?}");
            assert_eq!(watch.holds_cancelled_run(), said.ends_with("canceled"));
            assert_eq!(texts(&watch.end_unsettled()), shown, "{said:?}");
            assert!(!watch.is_watching(), "{said:?}");
            assert!(watch.end_unsettled().is_empty(), "once: {said:?}");
        }
    }

    /// The last characters of an error may come late, held by the banner
    /// gate as the start of a link: joined onto what is held, never ahead.
    #[test]
    fn a_late_tail_joins_the_error_held() {
        let mut watch = watched();
        assert!(
            watch
                .pass_all(vec![text("Agent execution error: refused the aut")])
                .is_empty()
        );
        assert!(watch.pass_all(vec![text("h")]).is_empty());
        assert_eq!(
            texts(&watch.end_unsettled()),
            "Agent execution error: refused the auth"
        );
    }

    #[test]
    fn prose_about_an_execution_error_is_released() {
        let long = format!(
            "Agent execution error: {}",
            "x".repeat(BARE_EXECUTION_ERROR_CAP)
        );
        for said in [
            "Agent executed it.",
            "Agent execution error: context canceled\nI ran it again.",
            "Agent execution error: `context canceled`",
            long.as_str(),
        ] {
            let mut watch = watched();
            assert_eq!(texts(&watch.pass_all(vec![text(said)])), said);
            assert!(!watch.spent(true, true), "{said:?}");
        }
    }

    fn call(id: &str) -> AgentEvent {
        AgentEvent::ToolCall {
            id: id.into(),
            call: zeron_proto::ToolCall::Exec {
                command: "ls".into(),
                description: None,
            },
        }
    }

    fn failed(id: &str) -> AgentEvent {
        AgentEvent::ToolResult {
            id: id.into(),
            is_error: true,
            output: None,
            diff: None,
            preview_paths: Vec::new(),
            image_payloads: Vec::new(),
            exit_code: None,
        }
    }

    #[test]
    fn an_earlier_calls_result_passes_and_leaves_the_prompt_watched() {
        let echo = format!("\n\n{}", ECHOES[0]);
        let old = || vec![failed("old-1"), failed("old-2")];
        let mut watch = watched();
        assert!(watch.pass_all(vec![text(&echo)]).is_empty());
        assert_eq!(
            watch.pass_all(old()),
            old(),
            "passed on, the echo still held"
        );
        assert!(watch.closes_earlier_call(&failed("old-1")));
        assert!(watch.spent(true, true));
        // The prompt's own words after one are still its answer.
        let out = watch.pass_all(vec![text(" Anyway, done.")]);
        assert_eq!(texts(&out), format!("{echo} Anyway, done."));
        assert!(
            !watch.closes_earlier_call(&failed("old-1")),
            "no longer watched"
        );
    }

    #[test]
    fn a_call_the_prompt_opens_ends_the_watch_ahead_of_its_result() {
        let echo = ECHOES[0];
        let mut watch = watched();
        assert!(watch.pass_all(vec![text(echo)]).is_empty());
        let out = watch.pass_all(vec![call("own"), failed("own")]);
        assert_eq!(out, vec![text(echo), call("own"), failed("own")]);
        assert!(!watch.is_watching());
        assert!(!watch.spent(true, true));
    }

    /// The prompt after a stray cancel, sent with `open` calls said before it
    /// and never resolved, and with `unsaid` held back by the tracker.
    fn watched_after(open: &[&str], unsaid: &[&str]) -> StrayCancelWatch {
        let mut watch = StrayCancelWatch::default();
        watch.prompt_sent(false, Vec::new());
        let calls: Vec<_> = open.iter().map(|id| call(id)).collect();
        assert_eq!(watch.pass_all(calls.clone()), calls);
        watch.prompt_sent(true, unsaid.iter().map(|id| (*id).to_owned()).collect());
        watch
    }

    /// An update that closes a call with a fresh title or input says the call
    /// again with its result, and so does a spawn call held until it failed.
    #[test]
    fn an_earlier_call_said_again_with_its_result_leaves_the_prompt_watched() {
        let echo = format!("\n\n{}", ECHOES[0]);
        for (open, unsaid) in [(&["old"][..], &[][..]), (&[][..], &["old"][..])] {
            let mut watch = watched_after(open, unsaid);
            assert!(watch.pass_all(vec![text(&echo)]).is_empty());
            // Said twice, as a late refresh may be: no news either time.
            for _ in 0..2 {
                let close = vec![call("old"), failed("old")];
                assert_eq!(watch.pass_all(close.clone()), close, "{open:?} {unsaid:?}");
                for event in &close {
                    assert!(
                        watch.closes_earlier_call(event),
                        "confirms no steer: {open:?} {unsaid:?} {event:?}"
                    );
                }
                assert!(watch.is_watching(), "{open:?} {unsaid:?}");
            }
            assert!(watch.spent(true, true), "{open:?} {unsaid:?}");
            // The prompt's own call after it still ends the watch.
            let out = watch.pass_all(vec![call("own"), failed("own")]);
            assert_eq!(out, vec![text(&echo), call("own"), failed("own")]);
            assert!(
                !watch.closes_earlier_call(&call("old")),
                "no longer watched"
            );
        }
    }

    #[test]
    fn an_earlier_call_said_again_with_no_result_ends_the_watch() {
        let echo = ECHOES[0];
        let mut watch = watched_after(&["old", "other"], &[]);
        assert!(watch.pass_all(vec![text(echo)]).is_empty());
        let out = watch.pass_all(vec![call("old"), failed("other")]);
        assert_eq!(out, vec![text(echo), call("old"), failed("other")]);
        assert!(!watch.is_watching());
        assert!(!watch.closes_earlier_call(&call("old")), "so it confirms");
    }

    /// Only a call still open as the watched prompt went out is an earlier
    /// one: its id resolved by then, or opened since, is the prompt's own.
    #[test]
    fn a_call_not_open_before_the_prompt_is_its_own() {
        let echo = ECHOES[0];
        let mut resolved = StrayCancelWatch::default();
        resolved.pass_all(vec![call("id"), failed("id")]);
        resolved.prompt_sent(true, Vec::new());
        // What one watched prompt was told is not kept for the next.
        let mut told = watched_after(&[], &["id"]);
        told.prompt_sent(true, Vec::new());
        for mut watch in [resolved, told] {
            assert!(watch.pass_all(vec![text(echo)]).is_empty());
            let out = watch.pass_all(vec![call("id"), failed("id")]);
            assert_eq!(out, vec![text(echo), call("id"), failed("id")]);
            assert!(!watch.is_watching());
            assert!(!watch.spent(true, true));
        }
    }

    #[test]
    fn a_plan_said_before_the_prompt_is_no_earlier_call() {
        let plan = || {
            vec![
                call(zeron_proto::LIVE_PLAN_TOOL_ID),
                failed(zeron_proto::LIVE_PLAN_TOOL_ID),
            ]
        };
        let mut watch = StrayCancelWatch::default();
        watch.pass_all(plan());
        watch.prompt_sent(true, Vec::new());
        assert_eq!(watch.pass_all(plan()), plan());
        assert!(!watch.is_watching(), "the prompt's own plan is progress");
    }

    #[test]
    fn prose_that_opens_as_agys_echo_is_released() {
        let mut watch = watched();
        assert!(watch.pass_all(vec![text("The request was ")]).is_empty());
        let out = watch.pass_all(vec![text("approved.")]);
        assert_eq!(texts(&out), "The request was approved.");
        assert!(!watch.spent(true, true));
    }

    #[test]
    fn prose_is_released_at_once_and_ends_the_watch() {
        let mut watch = watched();
        assert!(watch.pass_all(vec![text("Stop")]).is_empty());
        let out = watch.pass_all(vec![text("ping here: done.")]);
        assert_eq!(texts(&out), "Stopping here: done.");
        assert!(!watch.is_watching());
        assert!(!watch.spent(true, false));
        // Later text passes untouched, the reply included.
        assert_eq!(texts(&watch.pass_all(vec![text(HERMES)])), HERMES);
    }

    #[test]
    fn the_reply_followed_by_more_is_prose() {
        let mut watch = watched();
        let out = watch.pass_all(vec![text(HERMES), text(" Anyway, here is the answer.")]);
        assert_eq!(texts(&out), format!("{HERMES} Anyway, here is the answer."));
        assert!(!watch.spent(true, false));
    }

    #[test]
    fn any_other_progress_releases_held_text_first() {
        let mut watch = watched();
        let thought = AgentEvent::ReasoningDelta { text: "hm".into() };
        let out = watch.pass_all(vec![text("Stopped"), thought]);
        assert_eq!(out.len(), 2);
        assert_eq!(texts(&out[..1]), "Stopped");
        assert!(matches!(out[1], AgentEvent::ReasoningDelta { .. }));
        assert!(!watch.spent(false, false));
    }

    #[test]
    fn non_progress_passes_without_ending_the_watch() {
        let mut watch = watched();
        assert!(watch.pass_all(vec![text("Stopped")]).is_empty());
        let commands = AgentEvent::AvailableCommands {
            commands: Vec::new(),
        };
        let usage = AgentEvent::ContextUsage {
            tokens: Some(1),
            window: Some(2),
        };
        let out = watch.pass_all(vec![commands, usage, text(&HERMES["Stopped".len()..])]);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(texts(&out).is_empty(), "the reply is still held: {out:?}");
        assert!(watch.is_watching());
        assert!(watch.spent(true, false));
    }

    #[test]
    fn nothing_at_all_is_spent_only_when_failed_or_cancelled() {
        assert!(watched().spent(false, false), "failed before any progress");
        assert!(watched().spent(true, true), "settled cancelled at once");
        assert!(
            !watched().spent(true, false),
            "an empty clean answer is an answer: its steers are confirmed"
        );
    }

    #[test]
    fn the_re_send_drops_the_reply_and_is_not_watched() {
        let mut watch = watched();
        assert!(watch.pass_all(vec![text(HERMES)]).is_empty());
        watch.resent();
        assert!(!watch.is_watching());
        assert!(watch.release().is_empty(), "the reply is gone");
    }

    #[test]
    fn a_new_prompt_drops_what_the_last_one_held() {
        let mut watch = watched();
        assert!(watch.pass_all(vec![text("Stopped")]).is_empty());
        watch.prompt_sent(true, Vec::new());
        assert!(watch.release().is_empty());
    }
}
