//! Antigravity's echo of Pill's own `session/cancel`, caught before it
//! reaches the transcript.
//!
//! `agy_acp_server` has no `_session/steering` extension, so Pill steers it
//! by cancelling the generation (`preempt_sent`), and a turn stop and an
//! interrupt send the same `session/cancel`. The adapter answers the cancel
//! (from `AgyAdapter.prompt`'s `except AntigravityCancelledError`, so only
//! while a `session/prompt` is in flight) by streaming
//!
//! ```text
//! The request was cancelled by the client.
//! ```
//!
//! as an ordinary `agent_message_chunk` right before it settles
//! `session/prompt` `cancelled`. It was glued straight onto whatever was
//! streamed before it (`…halfway through a sentThe request was cancelled by
//! the client.`); 1.5.2 leads it with a blank line. The gate takes both.
//!
//! A busy-session flush (a steer into an unowned, self-continued turn) also
//! sends `session/cancel`, but no Pill-owned prompt is in flight to echo
//! into, and the flush starts the next prompt without a turn boundary: the
//! gate stays disarmed there, so the queued prompt's reply is never touched.
//! Should agy spend that cancel on the queued prompt, its echo there is
//! [`super::stray_cancel`]'s to catch, as after any stray cancel.
//!
//! Read as-is, the echo is assistant prose: the transcript shows it after
//! whatever the agent was saying when the steer cut in (often mid-sentence),
//! and the turn reads as having made progress.
//!
//! [`CancelEchoGate`] drops that echo, and only it:
//!
//! - It is armed by [`CancelEchoGate::cancel_sent`] when a cancel goes out
//!   on the current turn and disarmed by [`CancelEchoGate::new_turn`]. A turn
//!   no cancel touched passes through untouched, so an answer that quotes the
//!   phrase is never cut.
//! - Armed, it finds the echo anywhere in the streamed text — mid-sentence,
//!   behind a newline, or split across any number of chunks. Only the tail
//!   that could still grow into the echo (whitespace, then a prefix of it) is
//!   held; everything before it passes at once. A held tail that turns out
//!   not to be the echo is released in full on the next chunk, on any other
//!   event, or at [`CancelEchoGate::flush`].
//! - The echo goes with any whitespace that leads into it and the
//!   whitespace right after it.
//!
//! The gate runs inside the run's text gate ([`super::quota_banner`]), first:
//! the usage-limit banner logic sees the text with the echo already gone.

use zeron_proto::AgentEvent;

/// What `agy_acp_server` streams as assistant text when a `session/cancel`
/// ends a prompt (both spellings: Google surfaces use either).
pub(super) const ECHOES: &[&str] = &[
    "The request was cancelled by the client.",
    "The request was canceled by the client.",
];

/// The most whitespace held ahead of a possible echo; past it the run of
/// whitespace is prose (the echo's own separator is a newline or two).
const WS_HOLD_MAX: usize = 64;

/// The per-run cancel-echo filter. Disabled (a pass-through) for every
/// harness but Antigravity.
#[derive(Debug, Default)]
pub(crate) struct CancelEchoGate {
    enabled: bool,
    /// A `session/cancel` went out on the current turn.
    armed: bool,
    /// Streamed text not yet released: whitespace and/or the start of an
    /// echo at the end of what came so far.
    held: String,
    /// An echo was just dropped: whitespace that follows goes with it.
    after_echo: bool,
    /// `progress_seq` when the turn's first cancel went out.
    progress_at_cancel: Option<u64>,
    /// Since that cancel, the turn showed something other than the echo.
    progressed_since_cancel: bool,
    /// An echo was dropped this turn.
    dropped: bool,
}

impl CancelEchoGate {
    pub(crate) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            ..Self::default()
        }
    }

    /// A `session/cancel` went out on the current turn: from here to the
    /// turn's end the echo is dropped. `progress_seq` is the run's progress
    /// mark at that moment (see [`Self::progress`]). A second cancel in the
    /// same turn keeps the first one's mark.
    pub(crate) fn cancel_sent(&mut self, progress_seq: u64) {
        if !self.enabled || self.armed {
            return;
        }
        self.armed = true;
        self.progress_at_cancel = Some(progress_seq);
        self.progressed_since_cancel = false;
    }

    /// The run's progress mark with the echo taken out of it. The echo is an
    /// `agent_message_chunk`, so the frame that carried it marked the prompt
    /// under way; a prompt cancelled before its first output, whose only
    /// output since is the echo, did not get under way (Antigravity drops
    /// such a prompt, and a preempt sends it again). Anything else since the
    /// cancel — text that is not the echo, a thought, a tool call — keeps the
    /// mark as it is.
    pub(crate) fn progress(&self, progress_seq: u64) -> u64 {
        match self.progress_at_cancel {
            Some(at_cancel)
                if self.dropped && !self.progressed_since_cancel && !self.holds_prose() =>
            {
                at_cancel
            }
            _ => progress_seq,
        }
    }

    /// The events to emit for `event`, in order. Armed, text may be held (an
    /// empty result) while it could still be the echo; any other event
    /// releases held text first. Usage bookkeeping and a background
    /// subagent's traffic pass without releasing it.
    pub(crate) fn pass(&mut self, event: AgentEvent) -> Vec<AgentEvent> {
        if !self.armed {
            return vec![event];
        }
        match event {
            AgentEvent::TextDelta { text } => self.text(text).into_iter().collect(),
            AgentEvent::Usage { .. }
            | AgentEvent::ContextUsage { .. }
            | AgentEvent::PlanUsage { .. }
            | AgentEvent::Subagent { .. } => vec![event],
            other => {
                if matches!(
                    other,
                    AgentEvent::ReasoningDelta { .. }
                        | AgentEvent::ToolCall { .. }
                        | AgentEvent::ToolResult { .. }
                        | AgentEvent::GeneratedImage { .. }
                        | AgentEvent::Visual { .. }
                ) {
                    self.progressed_since_cancel = true;
                }
                let mut out = self.flush();
                out.push(other);
                out
            }
        }
    }

    /// Release held text that is not the echo, and start a new text segment.
    /// A held echo missing only its closing period (the stream ended on it)
    /// is still the echo and is dropped.
    pub(crate) fn flush(&mut self) -> Vec<AgentEvent> {
        self.after_echo = false;
        let held = std::mem::take(&mut self.held);
        if held.is_empty() {
            return Vec::new();
        }
        if is_unterminated_echo(held.trim()) {
            self.dropped = true;
            return Vec::new();
        }
        if !held.trim().is_empty() {
            self.progressed_since_cancel = true;
        }
        vec![AgentEvent::TextDelta { text: held }]
    }

    /// A new prompt turn: disarmed, nothing held.
    pub(crate) fn new_turn(&mut self) {
        *self = Self::new(self.enabled);
    }

    /// Held text that will be released as prose (not the echo, nor only
    /// whitespace).
    fn holds_prose(&self) -> bool {
        let held = self.held.trim();
        !held.is_empty() && !is_unterminated_echo(held)
    }

    /// One armed text chunk: what to release now, if anything.
    fn text(&mut self, chunk: String) -> Option<AgentEvent> {
        let mut buf = std::mem::take(&mut self.held);
        buf.push_str(&chunk);
        if self.after_echo {
            let rest = buf.trim_start();
            if rest.is_empty() {
                return None;
            }
            buf = rest.to_owned();
            self.after_echo = false;
        }
        let mut out = String::new();
        while let Some((at, len)) = find_echo(&buf) {
            out.push_str(buf[..at].trim_end());
            self.dropped = true;
            let rest = buf[at + len..].trim_start();
            if rest.is_empty() {
                self.after_echo = true;
            }
            buf = rest.to_owned();
        }
        let hold_at = hold_start(&buf);
        out.push_str(&buf[..hold_at]);
        self.held = buf[hold_at..].to_owned();
        if out.is_empty() {
            return None;
        }
        if !out.trim().is_empty() {
            self.progressed_since_cancel = true;
        }
        Some(AgentEvent::TextDelta { text: out })
    }
}

/// The first echo in `text`: its byte offset and length.
fn find_echo(text: &str) -> Option<(usize, usize)> {
    ECHOES
        .iter()
        .filter_map(|echo| text.find(echo).map(|at| (at, echo.len())))
        .min_by_key(|(at, _)| *at)
}

/// Where the tail of `text` that could still grow into an echo starts
/// (`text.len()` when none could): a proper prefix of an echo at the very
/// end, with the whitespace run right before it, or a run of trailing
/// whitespace alone (at most [`WS_HOLD_MAX`] bytes of it).
fn hold_start(text: &str) -> usize {
    let prefix = ECHOES
        .iter()
        .flat_map(|echo| (1..echo.len()).filter(move |k| text.ends_with(&echo[..*k])))
        .max()
        .unwrap_or(0);
    let at = text.len() - prefix;
    let ws_from = text[..at]
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_whitespace())
        .last()
        .map_or(at, |(i, _)| i);
    // A long whitespace run is prose: keep only its end held.
    if at - ws_from > WS_HOLD_MAX {
        let floor = at - WS_HOLD_MAX;
        return (floor..=at)
            .find(|i| text.is_char_boundary(*i))
            .unwrap_or(at);
    }
    ws_from
}

/// `text` is an echo short of its closing period.
fn is_unterminated_echo(text: &str) -> bool {
    ECHOES
        .iter()
        .any(|echo| echo.strip_suffix('.') == Some(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ECHO: &str = "The request was cancelled by the client.";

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

    fn feed(gate: &mut CancelEchoGate, chunks: &[&str]) -> Vec<AgentEvent> {
        let mut out = Vec::new();
        for c in chunks {
            out.extend(gate.pass(text(c)));
        }
        out
    }

    /// Feeds the chunks, flushes, and returns everything released.
    fn run(gate: &mut CancelEchoGate, chunks: &[&str]) -> String {
        let mut out = feed(gate, chunks);
        out.extend(gate.flush());
        texts(&out)
    }

    fn armed() -> CancelEchoGate {
        let mut gate = CancelEchoGate::new(true);
        gate.cancel_sent(0);
        gate
    }

    #[test]
    fn a_single_chunk_echo_is_dropped() {
        let mut gate = armed();
        assert!(feed(&mut gate, &[ECHO]).is_empty());
        assert!(gate.flush().is_empty());
    }

    #[test]
    fn both_spellings_are_dropped() {
        for echo in ECHOES {
            let mut gate = armed();
            assert_eq!(run(&mut gate, &[echo]), "", "{echo}");
        }
    }

    #[test]
    fn an_echo_split_byte_by_byte_is_dropped() {
        let body = format!("Reading the files now and\n\n{ECHO}\n");
        let chunks: Vec<String> = body.chars().map(String::from).collect();
        let chunks: Vec<&str> = chunks.iter().map(String::as_str).collect();
        let mut gate = armed();
        assert_eq!(run(&mut gate, &chunks), "Reading the files now and");
    }

    #[test]
    fn an_echo_split_at_every_point_is_dropped() {
        let body = format!("Let me check the config{ECHO}");
        for cut in 1..body.len() {
            let mut gate = armed();
            assert_eq!(
                run(&mut gate, &[&body[..cut], &body[cut..]]),
                "Let me check the config",
                "cut at {cut}"
            );
        }
    }

    #[test]
    fn an_echo_mid_sentence_leaves_the_prose_before_it() {
        let mut gate = armed();
        let out = feed(
            &mut gate,
            &[
                "I'll start by reading ",
                "the main",
                &format!(" file {ECHO}"),
            ],
        );
        assert_eq!(texts(&out), "I'll start by reading the main file");
        assert!(gate.flush().is_empty());
    }

    #[test]
    fn prose_streams_without_waiting_for_the_echo() {
        let mut gate = armed();
        assert_eq!(texts(&gate.pass(text("Hello world"))), "Hello world");
        // Only the tail that could start the echo is held.
        assert_eq!(texts(&gate.pass(text(", and Th"))), ", and");
        assert_eq!(texts(&gate.pass(text("en more."))), " Then more.");
    }

    #[test]
    fn whitespace_around_the_echo_goes_with_it() {
        let mut gate = armed();
        assert_eq!(run(&mut gate, &["Done.\n\n", ECHO, "\n", "  \n"]), "Done.");
        let mut gate = armed();
        assert_eq!(run(&mut gate, &[&format!("\n{ECHO}\n")]), "");
    }

    #[test]
    fn text_after_the_echo_still_passes() {
        let mut gate = armed();
        assert_eq!(
            run(&mut gate, &["Before ", ECHO, "\n", "After."]),
            "BeforeAfter."
        );
    }

    #[test]
    fn a_partial_prefix_that_diverges_is_released_in_full() {
        let mut gate = armed();
        assert!(feed(&mut gate, &["The request was "]).is_empty());
        let out = feed(&mut gate, &["approved by the reviewer."]);
        assert_eq!(texts(&out), "The request was approved by the reviewer.");
        assert!(gate.flush().is_empty());
    }

    #[test]
    fn a_partial_prefix_is_released_at_flush() {
        let mut gate = armed();
        assert_eq!(
            texts(&feed(&mut gate, &["Summary:\n", "The req"])),
            "Summary:"
        );
        assert_eq!(texts(&gate.flush()), "\nThe req");
    }

    #[test]
    fn whitespace_held_at_flush_is_released() {
        let mut gate = armed();
        assert_eq!(texts(&feed(&mut gate, &["Line one\n\n"])), "Line one");
        assert_eq!(texts(&gate.flush()), "\n\n");
    }

    #[test]
    fn an_echo_cut_before_its_period_is_dropped_at_flush() {
        let mut gate = armed();
        assert_eq!(
            run(&mut gate, &["The request was cancelled by the client"]),
            ""
        );
    }

    #[test]
    fn another_event_releases_held_text_first() {
        let mut gate = armed();
        assert!(feed(&mut gate, &["The request"]).is_empty());
        let out = gate.pass(AgentEvent::ReasoningDelta { text: "hm".into() });
        assert!(matches!(&out[0], AgentEvent::TextDelta { text } if text == "The request"));
        assert!(matches!(&out[1], AgentEvent::ReasoningDelta { .. }));
    }

    #[test]
    fn usage_and_subagent_traffic_do_not_split_the_echo() {
        let mut gate = armed();
        let mut out = feed(&mut gate, &["The request was"]);
        out.extend(gate.pass(AgentEvent::Usage {
            input_tokens: 1,
            output_tokens: 1,
            cache_read_tokens: None,
            cache_write_tokens: None,
            reasoning_tokens: None,
        }));
        out.extend(gate.pass(AgentEvent::Subagent {
            parent_tool_use_id: "t1".into(),
            event: Box::new(text("child text")),
        }));
        out.extend(feed(&mut gate, &[" cancelled by the client."]));
        out.extend(gate.flush());
        assert_eq!(texts(&out), "");
        assert_eq!(out.len(), 2, "{out:?}");
    }

    #[test]
    fn an_uncancelled_turn_quoting_the_echo_passes_untouched() {
        let mut gate = CancelEchoGate::new(true);
        let body = format!("Antigravity then says \"{ECHO}\"\n{ECHO}\n");
        let out = feed(&mut gate, &[&body]);
        assert_eq!(texts(&out), body);
        assert_eq!(out.len(), 1);
        assert!(gate.flush().is_empty());
    }

    #[test]
    fn new_turn_disarms() {
        let mut gate = armed();
        assert_eq!(run(&mut gate, &[ECHO]), "");
        gate.new_turn();
        assert_eq!(run(&mut gate, &[ECHO]), ECHO);
    }

    #[test]
    fn a_disabled_gate_never_arms() {
        let mut gate = CancelEchoGate::new(false);
        gate.cancel_sent(0);
        assert_eq!(run(&mut gate, &[ECHO]), ECHO);
        assert_eq!(gate.progress(3), 3);
    }

    #[test]
    fn long_whitespace_runs_are_not_held_whole() {
        let mut gate = armed();
        let ws = " ".repeat(WS_HOLD_MAX * 2);
        let out = feed(&mut gate, &[&format!("x{ws}")]);
        assert_eq!(texts(&out), format!("x{}", " ".repeat(WS_HOLD_MAX)));
    }

    #[test]
    fn multibyte_text_is_cut_on_char_boundaries() {
        let mut gate = armed();
        // Non-breaking spaces: whitespace, two bytes each.
        let body = format!("é — ü{}{ECHO}", "\u{a0}".repeat(WS_HOLD_MAX / 4));
        for cut in (1..body.len()).filter(|c| body.is_char_boundary(*c)) {
            let mut gate = armed();
            let got = run(&mut gate, &[&body[..cut], &body[cut..]]);
            assert_eq!(got, "é — ü", "cut at {cut}");
        }
        assert_eq!(run(&mut gate, &["naïve ", "Thé"]), "naïve Thé");
    }

    #[test]
    fn progress_forgets_a_turn_whose_only_output_since_the_cancel_is_the_echo() {
        let mut gate = CancelEchoGate::new(true);
        gate.cancel_sent(4);
        // No echo dropped: the mark stands.
        assert_eq!(gate.progress(5), 5);
        feed(&mut gate, &["\n", ECHO]);
        assert_eq!(gate.progress(5), 4);
        // A second cancel keeps the first one's mark.
        gate.cancel_sent(5);
        assert_eq!(gate.progress(5), 4);
        gate.flush();
        assert_eq!(gate.progress(5), 4);
    }

    #[test]
    fn progress_stands_once_anything_but_the_echo_came() {
        let mut gate = CancelEchoGate::new(true);
        gate.cancel_sent(4);
        feed(&mut gate, &["Partial answer ", ECHO]);
        assert_eq!(gate.progress(5), 5);

        let mut gate = CancelEchoGate::new(true);
        gate.cancel_sent(4);
        feed(&mut gate, &[ECHO]);
        gate.pass(AgentEvent::ReasoningDelta { text: "hm".into() });
        assert_eq!(gate.progress(5), 5);

        // Prose held at the settle will be released: progress.
        let mut gate = CancelEchoGate::new(true);
        gate.cancel_sent(4);
        feed(&mut gate, &[ECHO, " The req"]);
        assert_eq!(gate.progress(5), 5);
    }
}
