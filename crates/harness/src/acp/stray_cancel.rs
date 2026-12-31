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
//!   `cancelled`.
//!
//! That next prompt carries the steers (or the member's next message), and a
//! clean settle, or the reply's text, confirms them (`Steered`): the
//! engine's ledger retires a steer the agent never took.
//!
//! [`StrayCancelWatch`] watches the one prompt sent right after a stray
//! cancel. Until it shows anything else, text that may still be one of the
//! agent's known answers to the cancel ([`STRAY_REPLIES`], agy's
//! [`ECHOES`]) is held back (from the transcript, and from confirming a
//! steer). The prompt counts as spent on the cancel
//! ([`StrayCancelWatch::spent`]) when it settled with nothing but such an
//! answer (the echo only where it settled `cancelled`, as agy always does),
//! or settled `cancelled` or failed with no progress at all. The run then
//! sends it once more, with the same steers owing the same boundaries. The
//! cancel is spent by then: the re-send is not watched.

use super::cancel_echo::ECHOES;
use zeron_proto::AgentEvent;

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
}

impl StrayCancelWatch {
    /// A new prompt goes out (never the re-send): watched when it follows a
    /// stray cancel. Anything still held from the prompt before is dropped.
    pub(crate) fn prompt_sent(&mut self, after_stray_cancel: bool) {
        self.watching = after_stray_cancel;
        self.held.clear();
    }

    /// The prompt in flight is sent once more: what it held was the
    /// agent's answer to the cancel, and goes. The re-send is not watched.
    pub(crate) fn resent(&mut self) {
        self.prompt_sent(false);
    }

    /// The prompt in flight was spent on the cancel but is not sent once
    /// more here (a stop, an interrupt, or a preempt that folds it into the
    /// next prompt): its answer to the cancel goes all the same, and the
    /// watch ends.
    pub(crate) fn drop_reply(&mut self) {
        self.prompt_sent(false);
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
    /// words are an answer), or settled `cancelled` or failed with nothing
    /// held.
    pub(crate) fn spent(&self, result_ok: bool, cancelled: bool) -> bool {
        if !self.watching {
            return false;
        }
        let held = self.held.trim();
        if held.is_empty() {
            return !result_ok || cancelled;
        }
        is_one_of(held, STRAY_REPLIES) || (cancelled && is_one_of(held, ECHOES))
    }

    /// The events to emit for `events`, in order: held text is released
    /// (and the watch ends) once the prompt shows real progress
    /// ([`super::confirms_steer`]: text that is no possible answer to the
    /// cancel, a thought, a tool call, an image or a question). Anything
    /// else passes without ending it: usage bookkeeping, a background
    /// subagent's traffic, and boilerplate such as a re-advertised command
    /// list, which no agent sends as an answer.
    pub(crate) fn pass_all(&mut self, events: Vec<AgentEvent>) -> Vec<AgentEvent> {
        if !self.watching {
            return events;
        }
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
                other if super::confirms_steer(&other) => {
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
}

/// `text` (leading whitespace aside) is a known reply, or could still grow
/// into one; whitespace after a complete one is still held.
fn may_be_reply(text: &str) -> bool {
    let text = text.trim_start();
    STRAY_REPLIES.iter().chain(ECHOES).any(|reply| {
        reply.starts_with(text)
            || text
                .strip_prefix(reply)
                .is_some_and(|rest| rest.trim().is_empty())
    })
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
        watch.prompt_sent(true);
        watch
    }

    #[test]
    fn an_unwatched_prompt_passes_through_and_is_never_spent() {
        let mut watch = StrayCancelWatch::default();
        watch.prompt_sent(false);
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
        watch.prompt_sent(true);
        assert!(watch.release().is_empty());
    }
}
