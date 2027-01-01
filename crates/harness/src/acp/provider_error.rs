//! B96: agy_acp_server reports a model-API refusal as reply text.
//!
//! When Google's API refuses a request with `400 INVALID_ARGUMENT`,
//! agy_acp_server (verified against 1.3.0's `prompt()`) retries inside its
//! own session, then catches the `AntigravityExecutionError`, streams
//! `api_errors.format_execution_error(e)` to the client as one ordinary
//! `agent_message_chunk` and settles `session/prompt` with
//! `stopReason: end_turn`. That text is the API's own `Message:` field
//! (`Request contains an invalid argument.`) or, when the error has no such
//! field, `Agent execution error: <the error, its details stripped>`. Its
//! `finally` may still close open tool calls after the chunk. Read as
//! written, the turn completed: nothing retries it, and the process, whose
//! session now refuses every request, stays parked for the next message.
//!
//! [`LastTextRun`] keeps the turn's last run of reply text, and [`refusal`]
//! reads it as agy's refusal only when that run is nothing but one of those
//! two shapes. Any event other than text, thinking or bookkeeping (a tool
//! call or result) closes the run: the next text starts a new one, while the closed run keeps its text until then, so a tool agy closes
//! after the chunk never hides it. A new assistant message (a steer, the
//! next turn) starts a new run too. Prose that quotes or explains the
//! error, or a refusal of a kind no retry changes, is never read as one.
//!
//! B96 follow-up 4: agy streams every other execution error it gives up on
//! the same way, `Agent execution error: could not find doneCh for
//! checkpoint` among them, and a session left that way fails every later
//! turn alike (1,563 turns in a row, each read as completed, on one Hive).
//! [`LastTextRun::provider_error`] also reads a turn whose last run of reply
//! text is one such line ([`execution_error`]) as failing, after tool calls
//! too (bugs #55601: `Agent execution error: model unreachable: Error 502,
//! …` after several calls read as completed, so nothing ran it again): the
//! run, trimmed, is one line that opens with agy's exact `Agent execution
//! error:`, holds no backtick and is at most
//! [`zeron_proto::BARE_EXECUTION_ERROR_CAP`] bytes. A run that opens with
//! other words, spans lines or quotes the error in backticks stays an
//! answer. One that opens with those exact words and goes on to explain
//! them on that same line, unquoted, does not: nothing tells it from agy's
//! own cause, so it is read as the error. An execution error that says only
//! that the run was cancelled, after a steer's preempting cancel of ours, is
//! that cancel and no failure ([`is_our_cancel`]). Both shapes are among
//! those `zeron_proto`'s [`zeron_proto::is_bare_provider_error`] reads (with a
//! bare executor fault, a request failure with a passing status and an MCP
//! start failure), which the engine also uses to leave such replies out of
//! a fresh session's history replay.
//!
//! B96 follow-up 6: agy does the same with Google's passing
//! `404 NOT_FOUND` (`Error 404, Message: Requested entity was not found.,
//! Status: NOT_FOUND`): `format_execution_error` keeps only its message,
//! `Requested entity was not found.`, and streams that as the reply, most
//! often right after a tool call. [`zeron_proto::bare_refusal`] reads it as
//! agy's refusal ([`zeron_proto::is_entity_not_found_error`]), so it fails
//! the turn after tool calls too, in words the hub runs again and the
//! engine counts toward retiring the session; one that names a permanent
//! cause beside it (`404 Not Found: …`, `model not found: …`) never is.
//!
//! B96 follow-up 9: agy does the same with Google's `400` for a file part
//! it could not decode (an image its own `view_file` attached, a WebP
//! screenshot among them): it streams only `The provided file is malformed
//! or corrupted and could not be decoded.` and settles `end_turn`, after the
//! tool call and then on every later turn, for the bad part stays in its
//! session's history. [`zeron_proto::bare_refusal`] reads it as agy's
//! refusal ([`zeron_proto::is_file_decode_error`]), so it fails the turn,
//! and the engine retires the session on that first strike; the fresh one
//! is handed the conversation as text alone, without the image. Prose
//! quoting it, or one naming a permanent cause beside it, never is.
//! Google words the same refusal a second way too, `Unable to process
//! input: the file or media data is empty, corrupted, or malformed.`
//! ([`zeron_proto::MEDIA_DECODE_SAID`], most often right after agy's own
//! `read_file` or `view_file` opened an image), read alike: both are
//! [`zeron_proto::FILE_DECODE_PHRASES`]. Below the agent's own prose either
//! one is read on its own last line too
//! ([`zeron_proto::trailing_refusal_line`]), never behind `Agent execution
//! error:` there, indented (Review 1 M2), in a code fence or a quote.
//!
//! Google having no capacity for the model right now reaches the reply the
//! same way: `No capacity available for model <model> on the server`, on
//! its own or behind `Agent execution error:`, after a tool call or as the
//! whole reply, the turn settled `end_turn`. [`zeron_proto::bare_refusal`]
//! reads it as agy's refusal ([`zeron_proto::bare_capacity_error`]), so it
//! fails the turn in words that keep `no capacity`, which the hub's
//! `retryable` waits out, and that retire no session. Below the agent's own
//! prose its bare line (maybe signed) is read on its own last line too
//! ([`LastTextRun::trailing`]), with nothing after it; behind
//! `Agent execution error:` there it never is, nor is prose quoting it, a
//! code fence, or a line of the agent's own after it.
//!
//! A reply Google's content safety filters blocked reaches the transcript
//! the same way: `The response was blocked by content safety filters.` as
//! the whole reply, the turn settled `end_turn`, often a false positive on
//! an ordinary prompt. [`zeron_proto::bare_refusal`] reads it as agy's
//! refusal ([`zeron_proto::bare_content_block`]), after tool calls and on
//! its own last line too, and its error opens with
//! [`zeron_proto::CONTENT_BLOCKED_CODE`] ([`refusal_error`]): the hub runs
//! the turn again once, then fails it. It retires no session. agy words it
//! a second way, as an execution error with its own instruction to the
//! model below: `Agent execution error: model output error: response
//! blocked by content safety filters: The prompt is blocked due to safety.`
//! (or a full stop and no reason), then `Please provide a response that
//! complies with content policies, …`. Read alike as the whole last run;
//! where the prompt itself was blocked, the hub does not run it again.
//!
//! A gateway that answers agy's reply stream with an HTTP failure reaches
//! the reply as `Agent execution error: iterateResponseStream: invalid
//! stream chunk: HTTP/1.0 502 Bad Gateway`, that answer's header lines below
//! it, and often the whole said twice. [`zeron_proto::bare_invalid_stream_chunk`]
//! reads it as a refusal, after tool calls too (an execution error is read
//! only on one line), its status kept for the hub. The stream may
//! fail part-way through the agent's prose, the error then in the same run,
//! below or glued onto it: [`LastTextRun::trailing_stream_error`] keeps the
//! run's lines from there on and splits it off, as the engine's replay does.
//!
//! B97: agy does the same when an MCP server it was configured with fails
//! to start: `The MCP server '<name>' failed to initialize: … rejected by
//! transport: Post "…": EOF. Fix the MCP server, or remove it from your
//! configuration and start a new session, to continue.` streamed as the
//! whole reply, the turn settled `end_turn`, and the process kept with its
//! broken MCP connection. It is read the same way
//! ([`zeron_proto::bare_mcp_init_failure`], which the engine's replay also
//! leaves out through [`zeron_proto::is_bare_provider_error`]), in all three
//! shapes agy writes it (its own message, the SDK's `MCP load failed for
//! <name>: …` behind `Agent execution error:` or bare) and for any cause:
//! a server that is not there, or refuses the sign-in, fails the turn too,
//! in words that are no passing cause ([`zeron_proto::is_transient_mcp_init_error`]),
//! so the hub never runs it again as it is, while the engine leaves an
//! optional server out and runs the turn without it
//! ([`zeron_proto::mcp_init_failure_in_error`]). The usage-limit gate holds
//! the words back and catches them where the turn ends on them
//! ([`super::mcp_init_gate`]), so they never reach the transcript; the
//! turn's read here gets them all the same.
//!
//! B129: `antigravity-cli` handed a gateway it refuses (plain `http://` to
//! a non-loopback host) prints `Ignoring admin settings: invalid admin
//! settings: …` and then cannot build its executor (`failed to construct
//! executor: plan model not specified`). It may stream those lines as the
//! whole reply ([`zeron_proto::bare_executor_fault`]), or write them to
//! stderr alone and settle the prompt with nothing, or only warnings, as
//! its reply. Either way the turn failed: [`LastTextRun::provider_error`]
//! reads the first, [`LastTextRun::stderr_executor_fault`] the second, and
//! neither ever reads a turn that acted, or real prose, as one.
//!
//! agy 1.5.2 behind an API gateway: when the gateway's model API refuses
//! the request (a strict Gemini API endpoint answering `400` to its
//! lower-case `thinkingLevel`), agy streams the refusal's JSON body as the
//! whole reply and settles the prompt `end_turn`, so the turn read as
//! completed with the error as its answer. [`LastTextRun::http_error`]
//! reads a message as that only when it held no tool call or result and
//! its text, trimmed (and maybe behind `Agent execution error:`), is
//! nothing but one Google or OpenRouter error envelope
//! ([`upstream_http_error`]): one JSON object (or a one-element array of
//! one, as Gemini's streaming endpoint answers) whose only keys are
//! `error` and, as OpenRouter sends it, a string `user_id`, `error`
//! holding a numeric HTTP `code` of 400 to 599, a non-empty `message`, an
//! upper-case `status` if any, and no field those APIs do not send.
//! Prose before or after it, a code fence, any other key, a code that is
//! no HTTP error, or a tool call in the message, and it stays an answer.
//! OpenRouter's own message is only `Provider returned error`: the turn's
//! error carries its `metadata` too (the provider's name, the upstream's
//! own reason out of `raw`, bounded), so the hub reads a refused history,
//! an overflow or a limit by the upstream's words.
//!
//! Swallowed-error follow-up: agy prints a gateway's refusal as
//! `⚠ request failed (code 503): <body>` and settles `end_turn`; it is read
//! as a refusal ([`zeron_proto::bare_request_failed`]), its status kept for
//! the hub. agy can also append its one-line errors (that, a bare refusal,
//! Google having no capacity) on their own last line below the agent's own
//! text: [`LastTextRun`] keeps the run's lines and reads that line alone
//! when it stands outside a code fence and no quote, with nothing after it
//! ([`LastTextRun::trailing`]). agy_acp_server also glues a failed request
//! straight onto the end of the agent's prose, with no line break (`…on
//! the delta.⚠ request failed (code 502): …`): that line is read too,
//! below other text or as the run's only line (any run whose text that is
//! not blank is one line, after a tool call or not)
//! ([`LastTextRun::trailing_refusal`],
//! [`zeron_proto::split_trailing_provider_error`], as the engine's replay
//! strips it). agy's words for an MCP server that failed to start may come
//! behind its warning sign too.
//!
//! #32234: agy_acp_server 1.5.2 raises only Google's `400`, `401` and
//! `403` out of a failed agent step. For a `429` or a `5xx` it only logs
//! `local_connection.py:526] System step error (HTTP 429): Agent execution
//! terminated due to error. (…)` (behind the CLI's own `harness stderr:
//! Agent run failed: executor run failed: Error 429, Message: …, Status:
//! RESOURCE_EXHAUSTED, …`) and counts on its idle state to carry the error;
//! when that state omits it, the prompt settles `end_turn` with no reply and
//! no usage-limit banner, at the start of the turn or right after its tool
//! calls. [`is_stderr_turn_error`] reads those two lines, anchored to agy's
//! own log framing, as the turn's terminal provider error (kept per prompt
//! by `StderrTail::note_turn_error`), and [`LastTextRun::stderr_turn_error`]
//! fails a turn that settled on one with no reply after it, in words the
//! hub reads as the limit or outage it was ([`stderr_turn_error`]). agy's
//! passing `Encountered retryable api error. retrying in …` is never one,
//! nor the same words in a tool's output, nor a turn that answered after.
//!
//! A stopped or failed turn can leave agy's harness process dead. The next
//! prompt has agy_acp_server rebuild it, and where that fails too it streams
//! `Agent connection was lost and could not be re-established: <why>`
//! (`Harness process exited with code -15.`, then up to 100 lines of the
//! process's stderr) as the reply, settles `end_turn`, and drops the session:
//! the prompt never ran, and every later one is refused `Session not found`.
//! Read as an answer, the message was lost with nothing said.
//! [`LastTextRun::connection_lost`] fails the turn on that first line
//! ([`zeron_proto::bare_connection_lost`]), read before the dump runs past
//! [`RUN_CAP`], and never on the dump's own words, which name failures that
//! are not this turn's. The process is retired; a fresh one resumes the
//! session from disk.
//! Where the harness process dies with the prompt already sent, agy streams
//! `Agent execution error: Harness process exited unexpectedly (WS close code
//! 1006).` and the same dump, after tool calls too. [`LastTextRun::harness_exit`]
//! fails the turn on that line alike, never as an execution error of the
//! session's own, which would count toward retiring it. The usage-limit gate
//! holds both back ([`super::quota_banner`]): a prompt that never ran confirms
//! no steer, and that stderr is no one's to read.

use zeron_proto::AgentEvent;
use zeron_proto::bare_execution_error as execution_error;

/// More reply text than this in one run is never agy's refusal: the run
/// stops being kept past it. Room past agy's longest one-line error
/// ([`zeron_proto::BARE_REQUEST_FAILED_CAP`]) for the line breaks and
/// spaces agy streams around it, which the readers trim.
const RUN_CAP: usize = zeron_proto::BARE_REQUEST_FAILED_CAP + 64;

// Every shape the run is read as fits in it: each matcher holds its own cap.
const _: () = assert!(RUN_CAP >= zeron_proto::BARE_REFUSAL_CAP && RUN_CAP >= zeron_proto::BARE_EXECUTOR_FAULT_CAP);

/// The most of the run's last line kept to read on its own
/// ([`LastTextRun::trailing`]): agy's longest one-line error, its request
/// failure with the gateway's JSON body in it, and room past it (as
/// [`RUN_CAP`] has) for the indentation and `\r` a line carries untrimmed,
/// which the readers trim ([`zeron_proto::TRAILING_REFUSAL_LINE_CAP`]).
const LINE_CAP: usize = zeron_proto::TRAILING_REFUSAL_LINE_CAP;

/// The turn's last run of reply text, kept to tell agy's error-as-reply
/// apart from a real answer.
#[derive(Debug, Default)]
pub(super) struct LastTextRun {
    /// The assistant message the run was streamed into.
    message_id: String,
    text: String,
    /// The run took more than [`RUN_CAP`] bytes.
    overflow: bool,
    /// The start of a run that went past [`RUN_CAP`], where it is agy's
    /// harness lost ([`zeron_proto::bare_harness_loss`]): its stderr alone
    /// runs past it.
    overflow_loss: Option<String>,
    /// Whether the next text continues this run.
    open: bool,
    /// Something other than text, thinking or bookkeeping (a tool call or
    /// result) was streamed into the message.
    acted: bool,
    /// The run's last line, as it streams in: what follows its last line
    /// break, up to [`LINE_CAP`] bytes.
    line: String,
    /// The line being streamed ran past [`LINE_CAP`].
    line_overflow: bool,
    /// The run's last complete line that is not blank, as streamed
    /// (untrimmed, so its indentation is read: Review 1 M2), when it can be
    /// read on its own ([`Self::trailing`]): outside a code fence, no
    /// quote, within [`LINE_CAP`]. `None` when it cannot, or there is none.
    last_line: Option<String>,
    /// Text that is not blank came in the run before the line being
    /// streamed.
    text_before_line: bool,
    /// Text that is not blank came in the run before [`Self::last_line`].
    text_before_last: bool,
    /// The line being streamed is inside a code fence the run opened.
    in_fence: bool,
    /// The run's complete lines from the one before the last that opened
    /// agy's failed reply stream, outside a code fence
    /// ([`zeron_proto::opens_stream_chunk_error`]), each with its line
    /// break; `None` with no such line, or once they run past twice
    /// [`LINE_CAP`], the line before counted ([`Self::trailing_stream_error`]).
    stream_error: Option<String>,
}

impl LastTextRun {
    /// Fold one event the turn streamed into `message_id`.
    pub(super) fn observe(&mut self, event: &AgentEvent, message_id: &str) {
        // A new message (a steer, the next turn) starts over, whatever it
        // streams first.
        if self.message_id != message_id {
            self.message_id.clear();
            self.message_id.push_str(message_id);
            self.text.clear();
            self.overflow = false;
            self.overflow_loss = None;
            self.open = false;
            self.acted = false;
            self.new_lines();
        }
        match event {
            AgentEvent::TextDelta { text } => {
                if !self.open {
                    self.text.clear();
                    self.overflow = false;
                    self.overflow_loss = None;
                    self.open = true;
                    self.new_lines();
                }
                self.read_lines(text);
                if self.overflow {
                    return;
                }
                if self.text.len() + text.len() > RUN_CAP {
                    self.overflow = true;
                    let room = RUN_CAP - self.text.len();
                    self.text.push_str(&text[..text.floor_char_boundary(room)]);
                    let start = std::mem::take(&mut self.text);
                    self.overflow_loss = zeron_proto::bare_harness_loss(&start).is_some().then_some(start);
                } else {
                    self.text.push_str(text);
                }
            }
            // Neither ends a run of reply text: thinking, bookkeeping, and
            // a subagent's own transcript.
            AgentEvent::ReasoningDelta { .. }
            | AgentEvent::Usage { .. }
            | AgentEvent::ContextUsage { .. }
            | AgentEvent::PlanUsage { .. }
            | AgentEvent::AvailableCommands { .. }
            | AgentEvent::VerificationAction(_)
            | AgentEvent::Subagent { .. } => {}
            // A tool call or result: the run is closed, and the
            // next text starts a new one. Its text is kept until then, so
            // one that ends the turn is still read.
            _ => {
                self.open = false;
                self.acted = true;
            }
        }
    }

    /// A new run: no line read yet.
    fn new_lines(&mut self) {
        self.line.clear();
        self.line_overflow = false;
        self.last_line = None;
        self.text_before_line = false;
        self.text_before_last = false;
        self.in_fence = false;
        self.stream_error = None;
    }

    /// Fold a run's `text` into its lines, whatever the run's own cap.
    fn read_lines(&mut self, text: &str) {
        let mut parts = text.split('\n');
        // Everything before the first break continues the line being
        // streamed; every break closes it.
        if let Some(first) = parts.next() {
            self.push_line(first);
        }
        for part in parts {
            self.close_line();
            self.push_line(part);
        }
    }

    fn push_line(&mut self, part: &str) {
        if self.line_overflow {
            return;
        }
        if self.line.len() + part.len() > LINE_CAP {
            self.line_overflow = true;
            self.line.clear();
        } else {
            self.line.push_str(part);
        }
    }

    /// A line break: the line being streamed is complete.
    fn close_line(&mut self) {
        let line = std::mem::take(&mut self.line);
        let overflow = std::mem::take(&mut self.line_overflow);
        let trimmed = line.trim();
        if !self.in_fence && zeron_proto::opens_stream_chunk_error(&line) {
            self.stream_error = Some(self.after_last_line(&line));
        } else if let Some(lines) = &mut self.stream_error {
            lines.push_str(&line);
        }
        if let Some(lines) = &mut self.stream_error {
            lines.push('\n');
        }
        // Past the cap (the line before may be as long again), or a line
        // dropped: never one.
        self.stream_error.take_if(|lines| overflow || lines.len() > 2 * LINE_CAP);
        if zeron_proto::is_code_fence_line(&line) {
            self.in_fence = !self.in_fence;
            self.last_line = None;
            self.text_before_line = true;
            return;
        }
        if trimmed.is_empty() && !overflow {
            return;
        }
        // A line inside a fence, a quote or one past the cap is the
        // agent's own: kept as the run's last line, never read.
        let readable = !overflow && !self.in_fence && !trimmed.starts_with('>');
        self.text_before_last = self.text_before_line;
        self.last_line = readable.then_some(line);
        self.text_before_line = true;
    }

    /// `line` below the run's last complete line that is not blank, if that
    /// can be read on its own.
    fn after_last_line(&self, line: &str) -> String {
        format!("{}\n{line}", self.last_line.as_deref().unwrap_or_default())
    }

    /// agy's raw error for a reply stream that failed part-way through the
    /// agent's own prose, when the last run of text streamed into
    /// `message_id` ends on one, as the engine's replay splits it off
    /// ([`zeron_proto::split_trailing_provider_error`]): glued onto the
    /// prose or below it, its header lines with it, however long the run.
    /// One that is the whole run is [`refusal`]'s; an agent's account of
    /// one stays its answer.
    fn trailing_stream_error(&self, message_id: &str) -> Option<String> {
        if self.message_id != message_id || self.line_overflow || self.in_fence {
            return None;
        }
        let text = if zeron_proto::opens_stream_chunk_error(&self.line) {
            self.after_last_line(&self.line)
        } else {
            format!("{}{}", self.stream_error.as_deref()?, self.line)
        };
        zeron_proto::split_trailing_provider_error(&text).map(|(_, said)| said.to_owned())
    }

    /// The run's last line that is not blank, when it is a line of its own
    /// below other text of the run: no text after it on its line or any
    /// later one, outside a code fence, no quote (`> `), within
    /// [`LINE_CAP`]. `None` when the run is that line alone (the whole run
    /// is read as it is, [`refusal`], and a failed request glued onto its
    /// prose by [`Self::lone_inline_refusal`]), or its last line is none of
    /// those. The line as streamed, untrimmed: its readers trim it, and
    /// read its indentation ([`zeron_proto::trailing_refusal_line`]).
    fn trailing(&self) -> Option<&str> {
        if self.line_overflow {
            return None;
        }
        let streaming = self.line.trim();
        if !streaming.is_empty() {
            let own = self.text_before_line
                && !self.in_fence
                && !streaming.starts_with('>')
                && !zeron_proto::is_code_fence_line(streaming);
            return own.then_some(self.line.as_str());
        }
        self.last_line.as_deref().filter(|_| self.text_before_last)
    }

    /// agy's error-as-reply on the run's last line, below the agent's own
    /// text ([`Self::trailing`]), as the engine's replay reads it too
    /// ([`zeron_proto::trailing_refusal_line`]): only the one-line shapes
    /// no agent writes as a line of its own, a failed request
    /// ([`zeron_proto::bare_request_failed`]), Google having no capacity
    /// ([`zeron_proto::bare_capacity_error`]), and, unindented (Review 1
    /// M2), Google's exact invalid-argument sentence
    /// ([`zeron_proto::INVALID_ARGUMENT_SAID`]), its exact content-block
    /// sentence ([`zeron_proto::CONTENT_BLOCKED_SAID`]) or one of its exact
    /// file-decode sentences ([`zeron_proto::FILE_DECODE_PHRASES`]). Never
    /// a `Requested entity was not found.` (a tool's own 404 an agent may
    /// quote), anything behind `Agent execution error:`, an MCP server's
    /// failure or an execution error, whose words an agent reporting one
    /// writes alike.
    ///
    /// A failed request agy glued onto the end of the agent's prose, with
    /// no line break before it (`Done.⚠ request failed (code 502): …`), is
    /// read off that line whether text came before it or not: below other
    /// text through the same reading, and as the run's only line (R1: any
    /// run whose text that is not blank is one line, after a tool call or
    /// not, which [`Self::trailing`] never hands on and [`refusal`] never
    /// reads, its warning sign not at its start) by the engine replay's own
    /// split
    /// ([`zeron_proto::split_trailing_provider_error`]) of the run, so the
    /// turn fails on what the replay strips. The suffix is returned, from
    /// its warning sign on.
    fn trailing_refusal(&self) -> Option<&str> {
        match self.trailing() {
            Some(line) => zeron_proto::trailing_refusal_line(line),
            None => self.lone_inline_refusal(),
        }
    }

    /// R1: a failed request glued onto the run's only line that is not
    /// blank (the whole reply, or the run after its last tool call), with
    /// prose before it on that line
    /// ([`zeron_proto::split_trailing_provider_error`] of the whole run,
    /// kept whole within [`RUN_CAP`]). A line that is the failure alone is
    /// [`refusal`]'s, and the split never reads one (no prose before it).
    fn lone_inline_refusal(&self) -> Option<&str> {
        if self.overflow || !self.lone_line() {
            return None;
        }
        zeron_proto::split_trailing_provider_error(&self.text).map(|(_, said)| said)
    }

    /// Whether the run's text that is not blank is one line: the line
    /// being streamed with no text before it, or, with none being
    /// streamed, a last complete line with none before it.
    fn lone_line(&self) -> bool {
        if self.line_overflow {
            return false;
        }
        if !self.line.trim().is_empty() {
            return !self.text_before_line;
        }
        self.last_line.is_some() && !self.text_before_last
    }

    /// agy's refusal, when the last run of text streamed into `message_id`
    /// is nothing but one ([`refusal`]), or its last line, below the
    /// agent's own text, is one of the one-line shapes read there
    /// ([`Self::trailing_refusal`]).
    pub(super) fn refusal(&self, message_id: &str) -> Option<&str> {
        if self.message_id != message_id {
            return None;
        }
        (!self.overflow)
            .then(|| refusal(&self.text))
            .flatten()
            .or_else(|| self.trailing_refusal())
    }

    /// agy's bare execution error, when the last run of text streamed into
    /// `message_id` is nothing but one ([`execution_error`]), after tool
    /// calls too. Unlike a refusal it is never read on a last line below
    /// the agent's own text ([`Self::trailing_refusal`]): an agent
    /// reporting one writes the same words.
    pub(super) fn execution_error(&self, message_id: &str) -> Option<&str> {
        if self.overflow || self.message_id != message_id {
            return None;
        }
        execution_error(&self.text)
    }

    /// agy's admin-settings or executor-construction failure (B129), when
    /// the message streamed into `message_id` held nothing but it: no tool
    /// call or result, and its text is one ([`zeron_proto::bare_executor_fault`]).
    pub(super) fn executor_fault(&self, message_id: &str) -> Option<&str> {
        if self.overflow || self.acted || self.message_id != message_id {
            return None;
        }
        zeron_proto::bare_executor_fault(&self.text)
    }

    /// The headline of agy's reply for a harness connection it could not
    /// re-establish, when the message streamed into `message_id` held nothing
    /// but it: no tool call or result, and its text is one
    /// ([`zeron_proto::bare_connection_lost`]), however long its stderr dump.
    pub(super) fn connection_lost(&self, message_id: &str) -> Option<&str> {
        if self.acted || self.message_id != message_id {
            return None;
        }
        zeron_proto::bare_connection_lost(self.loss_text())
    }

    /// The headline of agy's reply for a harness process that died under the
    /// prompt, when the last run of text streamed into `message_id` is
    /// nothing but one ([`zeron_proto::bare_harness_exit`]), after tool calls
    /// too, however long its stderr dump.
    pub(super) fn harness_exit(&self, message_id: &str) -> Option<&str> {
        if self.message_id != message_id {
            return None;
        }
        zeron_proto::bare_harness_exit(self.loss_text())
    }

    /// The run, or as much of its start as says agy's harness was lost.
    fn loss_text(&self) -> &str {
        if self.overflow { self.overflow_loss.as_deref().unwrap_or_default() } else { &self.text }
    }

    /// The upstream model API's refusal, when the message streamed into
    /// `message_id` held nothing but its JSON error body: no tool call or
    /// result, and its text is one ([`upstream_http_error`]).
    pub(super) fn http_error(&self, message_id: &str) -> Option<UpstreamHttpError> {
        if self.overflow || self.acted || self.message_id != message_id {
            return None;
        }
        upstream_http_error(&self.text)
    }

    /// The `Done.error` of a turn whose reply into `message_id` was agy's
    /// own failure, if it was: its harness connection lost for good
    /// ([`Self::connection_lost`]) or dead under the prompt
    /// ([`Self::harness_exit`]), ahead of what its stderr dump may hold,
    /// its refusal ([`Self::refusal`], [`refusal_error`]), or a reply stream that failed part-way through
    /// ([`Self::trailing_stream_error`]), else its bare execution error
    /// ([`Self::execution_error`], [`zeron_proto::agent_execution_error`]),
    /// else its executor fault ([`Self::executor_fault`],
    /// [`executor_fault_error`]), else the upstream API's error body
    /// ([`Self::http_error`], [`UpstreamHttpError::turn_error`]).
    pub(super) fn provider_error(&self, message_id: &str, agent_name: &str) -> Option<String> {
        let lost = self.connection_lost(message_id).or_else(|| self.harness_exit(message_id));
        if let Some(said) = lost.or_else(|| self.refusal(message_id)) {
            return Some(refusal_error(agent_name, said));
        }
        if let Some(said) = self.trailing_stream_error(message_id) {
            return Some(refusal_error(agent_name, &said));
        }
        if let Some(said) = self.execution_error(message_id) {
            return Some(zeron_proto::agent_execution_error(agent_name, said));
        }
        if let Some(said) = self.executor_fault(message_id) {
            return Some(executor_fault_error(agent_name, said));
        }
        self.http_error(message_id).map(|error| error.turn_error(agent_name))
    }

    /// The `Done.error` of a turn into `message_id` that settled with no
    /// reply, or only agy's own warning lines ([`zeron_proto::bare_executor_fault`]),
    /// and no tool call or result, while agy's stderr said it dropped its
    /// admin settings or could not build its executor (`stderr_fault`,
    /// [`is_stderr_executor_fault`]). A turn that acted, or answered in
    /// words of its own, is never one.
    pub(super) fn stderr_executor_fault(
        &self,
        message_id: &str,
        agent_name: &str,
        stderr_fault: Option<&str>,
    ) -> Option<String> {
        let fault = stderr_fault.map(str::trim).filter(|fault| !fault.is_empty())?;
        // Nothing at all streamed into this message: no reply.
        let silent = self.message_id != message_id;
        let warnings_only = !self.overflow
            && !self.acted
            && (self.text.trim().is_empty() || zeron_proto::bare_executor_fault(&self.text).is_some());
        (silent || warnings_only).then(|| executor_fault_error(agent_name, fault))
    }

    /// Whether the turn into `message_id` settled with no reply after its
    /// last action (#32234): nothing streamed into it at all, or only
    /// thinking; no reply text since its last tool call or result; or a
    /// reply that is blank or only agy's own warning lines
    /// ([`zeron_proto::bare_executor_fault`]). A reply of the agent's own
    /// words after its last action is never one.
    pub(super) fn unanswered(&self, message_id: &str) -> bool {
        if self.message_id != message_id || !self.open {
            return true;
        }
        !self.overflow && (self.text.trim().is_empty() || zeron_proto::bare_executor_fault(&self.text).is_some())
    }

    /// The `Done.error` of a turn into `message_id` that settled with no
    /// reply after its last action ([`Self::unanswered`]): at its start
    /// (nothing answered) or right after its tool calls, while agy's stderr
    /// said the agent run ended on a provider error (`turn_error`, the lines
    /// [`is_stderr_turn_error`] read this prompt, [`stderr_turn_error`]).
    pub(super) fn stderr_turn_error(&self, message_id: &str, agent_name: &str, turn_error: Option<&str>) -> Option<String> {
        let said = turn_error.map(str::trim).filter(|said| !said.is_empty())?;
        self.unanswered(message_id).then(|| stderr_turn_error(agent_name, said))
    }
}

/// The `Done.error` of a turn agy could not run because it dropped its
/// admin settings or could not build its executor (B129): its own words,
/// which name a fault no retry changes (`zeron_proto::INVALID_ARGUMENT_PERMANENT`).
pub(super) fn executor_fault_error(agent_name: &str, said: &str) -> String {
    format!("{agent_name} could not run the turn: {said}")
}

/// Whether a line agy wrote to stderr says it dropped its admin settings
/// or could not build its executor (B129), whatever log prefix it carries.
pub(crate) fn is_stderr_executor_fault(line: &str) -> bool {
    let lower = line.to_lowercase();
    ["ignoring admin settings:", "invalid admin settings:", "failed to construct executor:"]
        .iter()
        .any(|said| lower.contains(said))
}

/// agy_acp_server's own words for an agent step that failed on the
/// provider, behind `local_connection.py:<line>]`, lowercase.
const SYSTEM_STEP_ERROR: &str = "system step error (http ";

/// The CLI's words for an agent run it gave up on, as agy_acp_server
/// relays its stderr (`harness stderr: …`) or the CLI writes them itself,
/// lowercase.
const AGENT_RUN_FAILED: &str = "agent run failed: executor run failed:";

/// agy_acp_server's prefix for a line its CLI wrote to stderr, lowercase.
const HARNESS_STDERR: &str = "harness stderr:";

/// The longest log prefix (`W1219 17:08:07.123456 12345 file.py:526] `)
/// read before a record's message.
const LOG_PREFIX_MOST: usize = 160;

/// The message of a log record agy wrote, and the source file it names:
/// what follows its abseil/klog `<file>.py:<line>] ` or `<file>.go:<line>] `
/// prefix (the file `None` and the whole line when it has none), trimmed.
fn log_record(line: &str) -> (Option<&str>, &str) {
    let line = line.trim();
    let head = &line[..line.floor_char_boundary(LOG_PREFIX_MOST)];
    let Some(close) = head.find("] ") else { return (None, line) };
    let mut words: Vec<&str> = head[..close].split_whitespace().collect();
    let Some(source) = words.pop() else { return (None, line) };
    // Nothing before the source but abseil's or klog's own header:
    // `W1219 17:08:07.412093 48211` (its thread id optional). Never a
    // grep's `node.log:123:` or other words a tool printed.
    let header = match words.as_slice() {
        [] => true,
        [level, time, rest @ ..] => {
            let level = level.as_bytes();
            level.len() == 5
                && matches!(level[0], b'I' | b'W' | b'E' | b'F' | b'D')
                && level[1..].iter().all(u8::is_ascii_digit)
                && time.contains(':')
                && time.bytes().all(|b| b.is_ascii_digit() || matches!(b, b':' | b'.'))
                && match rest {
                    [] => true,
                    [thread] => thread.bytes().all(|b| b.is_ascii_digit()),
                    _ => false,
                }
        }
        _ => false,
    };
    if !header {
        return (None, line);
    }
    let Some((file, number)) = source.rsplit_once(':') else { return (None, line) };
    let numbered = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    if !numbered || !(file.ends_with(".py") || file.ends_with(".go")) {
        return (None, line);
    }
    let file = file.rsplit('/').next().unwrap_or(file);
    (Some(file), line[close + 2..].trim())
}

/// The HTTP status agy's `System step error (HTTP <code>)` names, where
/// `message` (a log record's, [`log_record`]) is one that ends the agent
/// run: a `429`, any `5xx`, or the `400`, `401` and `403` it otherwise
/// raises (should one ever be swallowed the same way).
fn system_step_status(message: &str) -> Option<u16> {
    let rest = message.get(..SYSTEM_STEP_ERROR.len()).filter(|head| head.eq_ignore_ascii_case(SYSTEM_STEP_ERROR))?;
    let rest = &message[rest.len()..];
    let digits = rest.split(')').next()?.trim();
    let code: u16 = digits.parse().ok().filter(|_| digits.len() == 3)?;
    ends_run(code).then_some(code)
}

/// The words of a cause that is a cancellation, lowercase: Go's
/// `context.Canceled` (either spelling) and gRPC's `codes.Canceled`.
const CANCELLED_SAID: &[&str] = &["context canceled", "context cancelled", "code = canceled"];

/// Whether a turn's error `error` ([`LastTextRun::provider_error`]) is only
/// a `session/cancel` reaching agy, so that after a preempting cancel of
/// ours it is that cancel's doing and no failure of agy's: an MCP server's
/// start it aborted ([`zeron_proto::is_cancelled_mcp_init_error`], #31717),
/// or an execution error whose cause is a cancellation ([`CANCELLED_SAID`])
/// and names no HTTP status that ends a run ([`cause_status`]): a 429 or
/// 5xx racing the cancel is still the turn's error, as on stderr
/// ([`stderr_turn_error_says_status`]).
pub(super) fn is_our_cancel(error: &str) -> bool {
    if zeron_proto::is_cancelled_mcp_init_error(error) {
        return true;
    }
    let lower = error.to_ascii_lowercase();
    zeron_proto::is_agent_execution_error(error)
        && CANCELLED_SAID.iter().any(|said| lower.contains(said))
        && !cause_status(error).is_some_and(ends_run)
}

/// What the CLI said its agent run failed on, where `message` (a log
/// record's, [`log_record`]) is its `Agent run failed: executor run failed:
/// <cause>`, maybe behind agy's `harness stderr:`: the cause, trimmed. A run
/// we cancelled is none wherever its cause says so ([`CANCELLED_SAID`]),
/// wrapped too (`MCP load failed for dia: context canceled`, `Post "…":
/// context canceled`, `rpc error: code = Canceled desc = …`): a stop, a
/// steer's preempt or the end-turn drain, no provider error.
fn agent_run_failure(message: &str) -> Option<&str> {
    // The CLI's own line as agy relays it, maybe with the CLI's own klog
    // header (`harness stderr: E1219 … agent.go:212] Agent run failed: …`).
    let message = match message.get(..HARNESS_STDERR.len()) {
        Some(head) if head.eq_ignore_ascii_case(HARNESS_STDERR) => log_record(&message[HARNESS_STDERR.len()..]).1,
        _ => message,
    };
    if !message.get(..AGENT_RUN_FAILED.len()).is_some_and(|head| head.eq_ignore_ascii_case(AGENT_RUN_FAILED)) {
        return None;
    }
    let cause = message[AGENT_RUN_FAILED.len()..].trim();
    let lower = cause.to_ascii_lowercase();
    let cancelled = CANCELLED_SAID.iter().any(|said| lower.contains(said));
    (!cause.is_empty() && !cancelled).then_some(cause)
}

/// The HTTP status the CLI's cause names as Google's `Error <code>`
/// (`Error 429, Message: …`): the first `error ` followed by three digits
/// standing alone.
fn cause_status(cause: &str) -> Option<u16> {
    let lower = cause.to_ascii_lowercase();
    lower.match_indices("error ").find_map(|(at, said)| {
        let at = at + said.len();
        let digits = lower.get(at..at + 3)?;
        let next = lower[at + 3..].chars().next();
        (digits.bytes().all(|b| b.is_ascii_digit()) && !next.is_some_and(|c| c.is_ascii_alphanumeric()))
            .then(|| digits.parse::<u16>().ok())
            .flatten()
    })
}

/// Whether a status ends an agent run as agy's swallowed provider errors
/// do: a `429`, any `5xx`, the `400`, `401` and `403` it otherwise raises,
/// and the node's own Cloud Code proxy's (`antigravity_ccpa_proxy.rs`)
/// `410` for a leased grant rotated or revoked and `408` for a request
/// body that never came in time (#41939), which agy swallows the same
/// way. Never a `404`.
fn ends_run(code: u16) -> bool {
    code == 429 || (500..=599).contains(&code) || matches!(code, 400 | 401 | 403 | 408 | 410)
}

/// The node's Cloud Code proxy's own words for a request it refused
/// (`⚠ request failed (code <status>): …`, `antigravity_ccpa_proxy.rs`),
/// as agy relays them in its `Message:`.
const PROXY_REFUSED: &str = "\u{26a0} request failed (code ";

/// The proxy's refusal said in `detail` ([`PROXY_REFUSED`]), up to Google's
/// `, Status:` or `, Details:` after it or its line's end, bounded on a
/// char boundary: the passing status (`502`, `504`) it words its refusal
/// as, which the hub runs the turn again on, kept on the headline.
fn proxy_refusal(detail: &str) -> Option<&str> {
    let at = detail.find(PROXY_REFUSED)?;
    let rest = detail[at..].lines().next().unwrap_or_default();
    let end = [", Status:", ", Details:"].iter().filter_map(|said| rest.find(said)).min().unwrap_or(rest.len());
    let said = rest[..end].trim_end();
    let said = &said[..said.floor_char_boundary(CAUSE_HEADLINE_MOST)];
    (said.len() > PROXY_REFUSED.len()).then_some(said)
}

/// Whether a line agy wrote to stderr says the agent run of the prompt in
/// flight ended on a provider error (#32234): agy_acp_server's own
/// `local_connection.py:<line>] System step error (HTTP <code>): …` for a
/// `429` or `5xx` ([`system_step_status`]), or the CLI's `Agent run failed:
/// executor run failed: <cause>` as the record's whole message, maybe
/// behind `harness stderr:` ([`agent_run_failure`]). Anchored to that
/// framing, so the same words in a tool's output agy logs are never one,
/// nor its passing `Encountered retryable api error. retrying in …`.
pub(crate) fn is_stderr_turn_error(line: &str) -> bool {
    let (file, message) = log_record(line);
    let system_step = file == Some("local_connection.py") && system_step_status(message).is_some();
    system_step || agent_run_failure(message).is_some()
}

/// Whether a line [`is_stderr_turn_error`] reads names the HTTP status the
/// provider failed with: agy's own `System step error (HTTP <code>)`, or
/// the CLI's cause as Google's `Error <code>` ([`cause_status`]) for a
/// status that ends the run. Such a line is the turn's error even past a
/// `session/cancel` of ours (`StderrTail::mark_turn_cancel`): a 429 or 5xx
/// racing a preempt, never words for the run our cancel ended.
pub(crate) fn stderr_turn_error_says_status(line: &str) -> bool {
    let (file, message) = log_record(line);
    if file == Some("local_connection.py") && system_step_status(message).is_some() {
        return true;
    }
    agent_run_failure(message).and_then(cause_status).is_some_and(ends_run)
}

/// The most bytes of a cause a [`stderr_turn_error`] headline keeps when it
/// names no status (Step 3 P2-1).
const CAUSE_HEADLINE_MOST: usize = 256;

/// The value of `key` the first place `text` says it: `"key":"…"` (JSON,
/// its quotes maybe escaped inside another string), `key: …` or `key=…`,
/// running to a quote, space, `,`, `;`, `}` or `]`. The key must stand
/// alone (`xkey` is not it).
fn said_value<'t>(text: &'t str, key: &str) -> Option<&'t str> {
    let mut from = 0;
    while let Some(found) = text[from..].find(key) {
        let start = from + found;
        from = start + key.len();
        if text[..start].chars().next_back().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let rest = text[from..].trim_start_matches(['\\', '"']).trim_start();
        let Some(rest) = rest.strip_prefix(':').or_else(|| rest.strip_prefix('=')) else { continue };
        let rest = rest.trim_start().trim_start_matches(['\\', '"']);
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\\' | '\'' | ',' | ';' | '}' | ']' | ')')).unwrap_or(rest.len());
        let value = rest[..end].trim_end_matches('.');
        if !value.is_empty() {
            return Some(value);
        }
    }
    None
}

/// An upper-case status name (`RESOURCE_EXHAUSTED`) at the start of `text`.
fn status_name(text: &str) -> Option<&str> {
    let end = text.find(|c: char| !(c.is_ascii_uppercase() || c == '_')).unwrap_or(text.len());
    (end >= 3).then(|| &text[..end])
}

/// The most bytes of the provider's own words a [`stderr_turn_error`] keeps
/// below its headline.
const TURN_ERROR_DETAIL_MOST: usize = 4096;

/// The `Done.error` of a turn whose agent run agy's stderr said ended on a
/// provider error (#32234, `said`: the lines [`is_stderr_turn_error`]
/// read). Its headline is what the hub reads a limit or an outage by, and
/// as agy's other provider errors are ([`refusal_error`]): the HTTP status,
/// Google's status name and `reason`, and the quota's `quotaResetDelay` and
/// `quotaResetTimeStamp`, each where said. Below it, the CLI's own cause
/// (`Error 429, Message: … Resets in …, Status: …, Details: [...]`) first,
/// as the richer, then agy's `System step error (HTTP …)` line, each once,
/// their log prefixes left out.
pub(super) fn stderr_turn_error(agent_name: &str, said: &str) -> String {
    let mut causes: Vec<&str> = Vec::new();
    let mut steps: Vec<&str> = Vec::new();
    let mut code = None;
    for line in said.lines() {
        let (file, message) = log_record(line);
        if let Some(cause) = agent_run_failure(message) {
            if !causes.contains(&cause) {
                causes.push(cause);
            }
        } else if file == Some("local_connection.py")
            && let Some(status) = system_step_status(message)
        {
            code = code.or(Some(status));
            let step = &message["System step error ".len()..];
            if !steps.contains(&step) {
                steps.push(step);
            }
        }
    }
    let detail = causes.iter().chain(steps.iter()).copied().collect::<Vec<_>>().join("\n");
    let detail = &detail[..detail.floor_char_boundary(TURN_ERROR_DETAIL_MOST)];
    // The CLI's `Error 429, …` where agy's own line was not read.
    let code = code.or_else(|| causes.iter().copied().find_map(cause_status));
    let status = detail.find("Status: ").and_then(|at| status_name(&detail[at + "Status: ".len()..])).or_else(|| said_value(detail, "status").and_then(status_name));
    let reason = said_value(detail, "reason").and_then(status_name).filter(|reason| Some(*reason) != status);
    let mut headline = String::from("agent run failed");
    // No status said (Step 3 P2-1): the CLI's own cause heads the error, as
    // the hub reads it (`MCP load failed for <server>: …` an MCP start
    // failure, `connection reset by peer` a transient one), its first line
    // up to `CAUSE_HEADLINE_MOST` bytes. Not said again below when that is
    // all the detail there was.
    let mut detail = detail;
    if code.is_none()
        && status.is_none()
        && let Some(cause) = causes.first()
    {
        let first = cause.lines().next().unwrap_or_default().trim_end();
        let line = &first[..first.floor_char_boundary(CAUSE_HEADLINE_MOST)];
        if !line.is_empty() {
            headline = line.to_owned();
            if line == detail {
                detail = "";
            }
        }
    }
    if let Some(code) = code {
        headline = format!("HTTP {code}");
    }
    if let Some(status) = status {
        headline.push(' ');
        headline.push_str(status);
    }
    if let Some(reason) = reason {
        headline.push_str(&format!(" ({reason})"));
    }
    for key in ["quotaResetDelay", "quotaResetTimeStamp"] {
        if let Some(value) = said_value(detail, key) {
            headline.push_str(&format!("; {key}: {value}"));
        }
    }
    // The node's proxy refused the request (a `410` for a rotated or
    // revoked lease, a `408` for a body cut short): its words, and the
    // passing status they give, head the error too, so the hub runs the
    // turn again on a fresh process (no limit held, no account blamed).
    if let Some(said) = proxy_refusal(detail)
        && !headline.contains(said)
    {
        headline.push_str(" \u{2014} ");
        headline.push_str(said);
    }
    let error = refusal_error(agent_name, &headline);
    if detail.is_empty() { error } else { format!("{error}\n{detail}") }
}

/// The fields a Google (`code`, `message`, `status`, `details`, and its
/// legacy `errors`) or OpenRouter (`code`, `message`, `metadata`, with
/// OpenAI's `type` and `param`) error envelope carries. Any other field and
/// the JSON is no such envelope.
const HTTP_ERROR_FIELDS: &[&str] = &["code", "message", "status", "details", "errors", "metadata", "type", "param"];

/// The most characters of an upstream's own reason (OpenRouter's
/// `metadata.raw`) a turn's error carries.
const UPSTREAM_DETAIL_CAP: usize = 400;

/// An upstream model API's refusal agy streamed as its reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct UpstreamHttpError {
    /// The HTTP status, 400 to 599.
    pub(super) code: u16,
    /// Google's status name (`INVALID_ARGUMENT`), when it gave one.
    pub(super) status: Option<String>,
    /// The API's message, on one line ([`one_line`]), so the gateway's
    /// `detail` after it stays on the headline the hub reads.
    pub(super) message: String,
    /// What a gateway's `metadata` says of the provider behind it
    /// (OpenRouter's `provider_name` and the upstream's own reason out of
    /// `raw`), on one line, bounded: its `message` alone is only
    /// `Provider returned error`.
    pub(super) detail: Option<String>,
}

impl UpstreamHttpError {
    /// The `Done.error` of a turn that ended on it: the API's own code,
    /// status and words, so the hub reads a limit (`429`), a passing fault
    /// (`503`) or a permanent refusal as it would from any provider.
    pub(super) fn turn_error(&self, agent_name: &str) -> String {
        let status = self.status.as_deref().map(|s| format!(" {s}")).unwrap_or_default();
        let detail = self.detail.as_deref().map(|d| format!(" ({d})")).unwrap_or_default();
        format!(
            "{agent_name} ended the turn on an upstream API error: HTTP {}{status}: {}{detail}",
            self.code, self.message
        )
    }
}

/// A gateway's word on the provider behind it, out of OpenRouter's
/// `metadata`: `<provider_name>: <reason>`, either alone, or `None` when it
/// says neither. The reason is `raw`'s own error (its `status` and
/// `message`) when `raw` is an error body, else `raw` itself; on one line,
/// at most [`UPSTREAM_DETAIL_CAP`] characters.
fn gateway_detail(metadata: Option<&serde_json::Value>) -> Option<String> {
    let metadata = metadata?.as_object()?;
    let provider = metadata
        .get("provider_name")
        .and_then(serde_json::Value::as_str)
        .map(one_line)
        .filter(|name| !name.is_empty());
    let reason = metadata.get("raw").and_then(upstream_reason);
    let detail = match (provider, reason) {
        (Some(provider), Some(reason)) => format!("{provider}: {reason}"),
        (provider, reason) => provider.or(reason)?,
    };
    if detail.chars().count() <= UPSTREAM_DETAIL_CAP {
        return Some(detail);
    }
    let mut cut: String = detail.chars().take(UPSTREAM_DETAIL_CAP).collect();
    cut.push('…');
    Some(cut)
}

/// The upstream's own reason in OpenRouter's `metadata.raw`: a string (most
/// often the upstream's JSON body as text) or the body itself. An error
/// body (`{"error": {…}}`, maybe in a one-element array, or Anthropic's
/// `{"type": "error", "error": {…}}`) gives its `status` (Google's
/// upper-case name) and `message`; any other text is itself, on one line;
/// an empty one, or JSON with nothing to say (`{}`), none.
fn upstream_reason(raw: &serde_json::Value) -> Option<String> {
    let parsed;
    let body = match raw {
        serde_json::Value::String(text) => match serde_json::from_str(text.trim()) {
            Ok(value) => {
                parsed = value;
                &parsed
            }
            Err(_) => return Some(one_line(text)).filter(|text| !text.is_empty()),
        },
        other => other,
    };
    let body = match body {
        serde_json::Value::Array(items) if items.len() == 1 => &items[0],
        other => other,
    };
    let error = body.get("error");
    let said = |key: &str| {
        error
            .and_then(|error| error.get(key))
            .and_then(serde_json::Value::as_str)
            .map(one_line)
            .filter(|said| !said.is_empty())
    };
    match (said("status"), said("message")) {
        (Some(status), Some(message)) => Some(format!("{status}: {message}")),
        (None, Some(message)) => Some(message),
        _ => match body {
            serde_json::Value::String(text) => Some(one_line(text)),
            serde_json::Value::Object(fields) if fields.is_empty() => None,
            serde_json::Value::Null => None,
            other => Some(other.to_string()),
        }
        .filter(|text| !text.is_empty()),
    }
}

/// `text` with every run of whitespace (line breaks among it) one space,
/// trimmed.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text`, trimmed, read as an upstream model API's error body and nothing
/// else: maybe behind agy's `Agent execution error:`, then exactly one JSON
/// value, an object (or a one-element array of one) whose only keys are
/// `error` and maybe OpenRouter's string `user_id`, `error` an object of
/// [`HTTP_ERROR_FIELDS`] alone with a numeric `code` of 400 to 599, a
/// non-empty string `message` (read on one line) and, if any, a `status`
/// of upper-case letters, digits and `_`. At most [`RUN_CAP`] bytes, on
/// purpose: a gateway nests the last upstream error in its envelope as it
/// does in agy's request failure ([`zeron_proto::BARE_REQUEST_FAILED_CAP`]),
/// so the envelope runs as long, and its strict shape, not its length, is
/// what keeps prose out.
pub(super) fn upstream_http_error(text: &str) -> Option<UpstreamHttpError> {
    let text = text.trim();
    if text.is_empty() || text.len() > RUN_CAP {
        return None;
    }
    let body = text
        .strip_prefix(zeron_proto::AGENT_EXECUTION_ERROR_SAID)
        .map_or(text, str::trim_start);
    // Nothing of the agent's own before the JSON (serde refuses anything
    // after it).
    if !body.starts_with(['{', '[']) {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let envelope = match &value {
        serde_json::Value::Array(items) if items.len() == 1 => items[0].as_object()?,
        serde_json::Value::Object(envelope) => envelope,
        _ => return None,
    };
    // OpenRouter sends the caller's `user_id` beside its `error`.
    let only_error = envelope.iter().all(|(key, value)| match key.as_str() {
        "error" => true,
        "user_id" => value.is_string(),
        _ => false,
    });
    if !only_error {
        return None;
    }
    let error = envelope.get("error")?.as_object()?;
    if error.keys().any(|key| !HTTP_ERROR_FIELDS.contains(&key.as_str())) {
        return None;
    }
    let code = error
        .get("code")?
        .as_u64()
        .filter(|code| (400..=599).contains(code))?;
    // On one line: a detail after it never leaves the headline.
    let message = one_line(error.get("message")?.as_str()?);
    if message.is_empty() {
        return None;
    }
    let status = match error.get("status") {
        None => None,
        Some(status) => {
            let status = status.as_str()?;
            let named = !status.is_empty()
                && status
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
            if !named {
                return None;
            }
            Some(status.to_owned())
        }
    };
    Some(UpstreamHttpError {
        code: u16::try_from(code).ok()?,
        status,
        message,
        detail: gateway_detail(error.get("metadata")),
    })
}

/// The `Done.error` of a turn agy ended with `refusal`: its own words, which
/// say how the turn runs again. A passing `INVALID_ARGUMENT` or
/// `NOT_FOUND`, or a passing MCP start failure, the hub's transient-resume
/// runs again on a fresh process, and the first two the engine counts
/// toward retiring the session. Google having no capacity for the model
/// ([`zeron_proto::bare_capacity_error`]) keeps its `no capacity`, a limit
/// the hub's `retryable` holds and waits out, and never counts toward
/// retiring a session. A reply the content safety filters blocked
/// ([`zeron_proto::bare_content_block`]) opens with its own code,
/// [`zeron_proto::CONTENT_BLOCKED_CODE`]; agy's words stay last and whole,
/// as the hub matches them to what was streamed.
pub(super) fn refusal_error(agent_name: &str, refusal: &str) -> String {
    let error = format!("{agent_name} ended the turn on a provider error: {refusal}");
    match zeron_proto::bare_content_block(refusal) {
        Some(_) => format!("{}: {error}", zeron_proto::CONTENT_BLOCKED_CODE),
        None => error,
    }
}

/// `text`, trimmed, when it is agy's error-as-reply for a passing
/// `400 INVALID_ARGUMENT` or `404 NOT_FOUND` (B96 follow-up 6), Google's
/// file-decode `400` (B96 follow-up 9), Google having no capacity for
/// the model ([`zeron_proto::bare_capacity_error`]), or a reply its content
/// safety filters blocked ([`zeron_proto::bare_content_block`]), and nothing else
/// ([`zeron_proto::bare_refusal`]).
///
/// Or a model request that failed with a passing status, behind agy's
/// warning sign ([`zeron_proto::bare_request_failed`]), or a reply stream
/// answered with one ([`zeron_proto::bare_invalid_stream_chunk`]).
///
/// Or (B97) agy's words for an MCP server that failed to start, for any
/// cause, on their own ([`zeron_proto::bare_mcp_init_failure`]),
/// read by the same proto helper the engine leaves out of a fresh
/// session's replay ([`zeron_proto::is_bare_provider_error`]).
pub(super) fn refusal(text: &str) -> Option<&str> {
    zeron_proto::bare_refusal(text)
        .or_else(|| zeron_proto::bare_request_failed(text))
        .or_else(|| zeron_proto::bare_invalid_stream_chunk(text))
        .or_else(|| zeron_proto::bare_mcp_init_failure(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> AgentEvent {
        AgentEvent::TextDelta { text: s.into() }
    }

    fn tool(id: &str) -> AgentEvent {
        AgentEvent::ToolResult {
            id: id.into(),
            is_error: false,
            output: Some("ok".into()),
            diff: None,
            preview_paths: Vec::new(),
            image_payloads: Vec::new(),
            exit_code: None,
        }
    }

    /// What a strict Gemini API endpoint answers agy 1.5.2's lower-case
    /// `thinkingLevel` with, as agy streams it back.
    const THINKING_LEVEL_400: &str = r#"{
  "error": {
    "code": 400,
    "message": "Invalid value at 'generation_config.thinking_config.thinking_level' (type.googleapis.com/google.ai.generativelanguage.v1beta.ThinkingConfig.ThinkingLevel), \"high\"",
    "status": "INVALID_ARGUMENT",
    "details": [
      {
        "@type": "type.googleapis.com/google.rpc.BadRequest",
        "fieldViolations": [
          {
            "field": "generation_config.thinking_config.thinking_level",
            "description": "Invalid value at 'generation_config.thinking_config.thinking_level', \"high\""
          }
        ]
      }
    ]
  }
}"#;

    #[test]
    fn an_upstream_error_body_alone_is_an_http_error() {
        let read = upstream_http_error(THINKING_LEVEL_400).expect("Google's 400 body");
        assert_eq!(read.code, 400);
        assert_eq!(read.status.as_deref(), Some("INVALID_ARGUMENT"));
        assert!(read.message.starts_with("Invalid value at 'generation_config"), "{read:?}");
        assert_eq!(
            read.turn_error("Antigravity"),
            format!("Antigravity ended the turn on an upstream API error: HTTP 400 INVALID_ARGUMENT: {}", read.message)
        );
        for body in [
            // OpenRouter's envelope: no status, its metadata.
            r#"{"error":{"code":400,"message":"Provider returned error","metadata":{"provider_name":"Google AI Studio","raw":"{}"}}}"#,
            // Gemini's streaming endpoint answers with a one-element array.
            r#"[{"error":{"code":503,"message":"The model is overloaded. Please try again later.","status":"UNAVAILABLE"}}]"#,
            r#"  {"error": {"code": 429, "message": "Resource has been exhausted (e.g. check quota).", "status": "RESOURCE_EXHAUSTED"}}
"#,
            r#"{"error":{"message":"Rate limit exceeded","code":429,"type":"rate_limit","param":null}}"#,
            r#"Agent execution error: {"error":{"code":500,"message":"Internal error encountered.","status":"INTERNAL"}}"#,
        ] {
            assert!(upstream_http_error(body).is_some(), "{body}");
        }
        assert_eq!(
            upstream_http_error(r#"[{"error":{"code":503,"message":" overloaded ","status":"UNAVAILABLE"}}]"#),
            Some(UpstreamHttpError {
                code: 503,
                status: Some("UNAVAILABLE".into()),
                message: "overloaded".into(),
                detail: None,
            })
        );
    }

    /// OpenRouter's error body as it answers a refused request: its own
    /// message says nothing, the caller's `user_id` beside `error`, the
    /// provider and the upstream's body (as text) in `metadata`.
    const OPENROUTER_400: &str = r#"{"error":{"message":"Provider returned error","code":400,"metadata":{"raw":"{\n  \"error\": {\n    \"code\": 400,\n    \"message\": \"Corrupted thought signature.\",\n    \"status\": \"INVALID_ARGUMENT\"\n  }\n}\n","provider_name":"Google AI Studio"}},"user_id":"user_2zX9kQ"}"#;

    /// Swallowed-error follow-up M3: an upstream's error body is read up to
    /// the run's cap ([`RUN_CAP`]), past [`zeron_proto::BARE_REFUSAL_CAP`],
    /// on purpose: a gateway's envelope with the last upstream error nested
    /// in it runs as long as agy's request failure carrying it does. One
    /// byte past the run's cap is never one.
    #[test]
    fn an_upstream_error_body_is_read_up_to_the_runs_cap() {
        let (head, tail) = (
            r#"{"error":{"message":"Provider returned error","code":503,"metadata":{"raw":""#,
            r#"","provider_name":"Google AI Studio"}}}"#,
        );
        let body = |len: usize| format!("{head}{}{tail}", "x".repeat(len - head.len() - tail.len()));
        let at_cap = body(RUN_CAP);
        assert!(at_cap.len() > zeron_proto::BARE_REFUSAL_CAP);
        let read = upstream_http_error(&at_cap).expect("an envelope at the run's cap");
        assert_eq!((read.code, read.message.as_str()), (503, "Provider returned error"));
        let mut run = LastTextRun::default();
        run.observe(&text(&at_cap), "m1");
        assert!(run.provider_error("m1", "Antigravity").is_some());
        assert_eq!(upstream_http_error(&body(RUN_CAP + 1)), None);
    }

    #[test]
    fn openrouters_body_beside_its_user_id_fails_the_turn_with_the_upstreams_reason() {
        let read = upstream_http_error(OPENROUTER_400).expect("OpenRouter's 400 body");
        assert_eq!(read.code, 400);
        assert_eq!(read.status, None);
        assert_eq!(read.message, "Provider returned error");
        assert_eq!(
            read.detail.as_deref(),
            Some("Google AI Studio: INVALID_ARGUMENT: Corrupted thought signature.")
        );
        let error = read.turn_error("Antigravity");
        assert_eq!(
            error,
            "Antigravity ended the turn on an upstream API error: HTTP 400: Provider returned error \
             (Google AI Studio: INVALID_ARGUMENT: Corrupted thought signature.)"
        );
        assert_eq!(error.lines().count(), 1, "one headline line: {error}");
        // Streamed as the whole tool-free reply.
        let mut run = LastTextRun::default();
        run.observe(&text(OPENROUTER_400), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), Some(error));
        // Behind agy's `Agent execution error:` it reads the same, though
        // the turn fails first as agy's execution error, the body (and so
        // the upstream's reason) in its words.
        let wrapped = format!("Agent execution error: {OPENROUTER_400}");
        assert_eq!(upstream_http_error(&wrapped), Some(read));
        let mut run = LastTextRun::default();
        run.observe(&text(&wrapped), "m1");
        let said = run.provider_error("m1", "Antigravity").expect("the turn failed");
        assert!(said.contains("Corrupted thought signature."), "{said}");

        let detail = |metadata: serde_json::Value| gateway_detail(Some(&metadata));
        // Other upstreams' bodies: Anthropic's, an overflow; plain text; the
        // body itself rather than its text.
        assert_eq!(
            detail(serde_json::json!({
                "provider_name": "Anthropic",
                "raw": r#"{"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 210000 tokens > 200000 maximum"}}"#
            })),
            Some("Anthropic: prompt is too long: 210000 tokens > 200000 maximum".into())
        );
        assert_eq!(
            detail(serde_json::json!({"raw": " Upstream\nrate limited "})),
            Some("Upstream rate limited".into())
        );
        assert_eq!(
            detail(serde_json::json!({"raw": [{"error": {"code": 429, "message": "Quota exceeded", "status": "RESOURCE_EXHAUSTED"}}]})),
            Some("RESOURCE_EXHAUSTED: Quota exceeded".into())
        );
        // Nothing to say: no metadata, an empty `raw`, `{}`.
        assert_eq!(gateway_detail(None), None);
        assert_eq!(detail(serde_json::json!({"raw": "{}"})), None);
        assert_eq!(detail(serde_json::json!({"raw": "  ", "provider_name": ""})), None);
        assert_eq!(detail(serde_json::json!({"provider_name": "Google AI Studio", "raw": "{}"})), Some("Google AI Studio".into()));
        // Bounded, on a character boundary, the provider's name and all.
        let long = detail(serde_json::json!({"raw": "é".repeat(UPSTREAM_DETAIL_CAP + 50)})).expect("a reason");
        assert_eq!(long.chars().count(), UPSTREAM_DETAIL_CAP + 1);
        assert!(long.ends_with('…'), "{long}");
        let named = detail(serde_json::json!({
            "provider_name": "P".repeat(UPSTREAM_DETAIL_CAP),
            "raw": "x".repeat(UPSTREAM_DETAIL_CAP),
        }))
        .expect("a detail");
        assert_eq!(named.chars().count(), UPSTREAM_DETAIL_CAP + 1, "{named}");
        assert!(named.starts_with('P') && named.ends_with('…'), "{named}");
        // A message over many lines is read on one: the detail stays on
        // the headline.
        let multi = upstream_http_error(
            r#"{"error":{"code":400,"message":"Provider returned\n  error","metadata":{"provider_name":"Google AI Studio","raw":"Corrupted thought signature."}}}"#,
        )
        .expect("a multi-line message");
        assert_eq!(multi.message, "Provider returned error");
        let error = multi.turn_error("Antigravity");
        assert_eq!(error.lines().count(), 1, "{error}");
        assert!(error.ends_with("(Google AI Studio: Corrupted thought signature.)"), "{error}");
        // Google's legacy `errors` list is part of its envelope.
        assert!(
            upstream_http_error(r#"{"error":{"code":400,"message":"Bad Request","errors":[{"message":"Bad Request","domain":"global","reason":"badRequest"}],"status":"INVALID_ARGUMENT"}}"#)
                .is_some()
        );
    }

    #[test]
    fn prose_or_any_other_json_is_never_an_http_error() {
        let fenced = format!("```json\n{THINKING_LEVEL_400}\n```");
        let introduced = format!("The API answered:\n{THINKING_LEVEL_400}");
        let followed = format!("{THINKING_LEVEL_400}\nThat 400 means the level must be upper case.");
        for text in [
            "",
            "Request failed with HTTP 400 INVALID_ARGUMENT.",
            fenced.as_str(),
            introduced.as_str(),
            followed.as_str(),
            // Not an HTTP error code, or none.
            r#"{"error":{"code":200,"message":"ok"}}"#,
            r#"{"error":{"code":399,"message":"no"}}"#,
            r#"{"error":{"code":600,"message":"no"}}"#,
            r#"{"error":{"code":"400","message":"no"}}"#,
            r#"{"error":{"code":"invalid_api_key","message":"Incorrect API key provided"}}"#,
            r#"{"error":{"code":400.5,"message":"no"}}"#,
            // No message, an empty one, or one that is no string.
            r#"{"error":{"code":400,"status":"INVALID_ARGUMENT"}}"#,
            r#"{"error":{"code":400,"message":"  "}}"#,
            r#"{"error":{"code":400,"message":{"text":"no"}}}"#,
            // A status no API writes.
            r#"{"error":{"code":400,"message":"no","status":"invalid argument"}}"#,
            r#"{"error":{"code":400,"message":"no","status":""}}"#,
            // More than the envelope: another key beside `error`, or in it.
            r#"{"error":{"code":400,"message":"no"},"example":true}"#,
            // OpenRouter's `user_id` is a string, and comes with an `error`.
            r#"{"error":{"code":400,"message":"no"},"user_id":42}"#,
            r#"{"error":{"code":400,"message":"no"},"user_id":"u1","example":true}"#,
            r#"{"user_id":"u1"}"#,
            r#"{"error":{"code":400,"message":"no","explanation":"this is how a 400 looks"}}"#,
            r#"{"result":{"code":400,"message":"no"}}"#,
            r#"{"error":"Bad Request"}"#,
            // Two envelopes, or none in the array.
            r#"[{"error":{"code":400,"message":"a"}},{"error":{"code":400,"message":"b"}}]"#,
            r#"[]"#,
            r#"[{"error":{"code":400,"message":"a"}}, "and more"]"#,
            // Not JSON, or JSON with more after it.
            r#"{"error":{"code":400,"message":"no"}"#,
            r#"{"error":{"code":400,"message":"no"}} {"error":{"code":400,"message":"no"}}"#,
            r#"Agent execution error: see {"error":{"code":400,"message":"no"}}"#,
        ] {
            assert_eq!(upstream_http_error(text), None, "{text}");
        }
        let long = format!(r#"{{"error":{{"code":400,"message":"{}"}}}}"#, "x".repeat(RUN_CAP));
        assert_eq!(upstream_http_error(&long), None, "past the run's cap");
    }

    #[test]
    fn an_error_body_fails_the_turn_only_as_the_whole_tool_free_message() {
        // Streamed in pieces, it is still the whole message.
        let mut run = LastTextRun::default();
        let (head, tail) = THINKING_LEVEL_400.split_at(37);
        run.observe(&text(head), "m1");
        run.observe(&AgentEvent::ReasoningDelta { text: "…".into() }, "m1");
        run.observe(&text(tail), "m1");
        let error = run.provider_error("m1", "Antigravity").expect("the turn failed");
        assert!(
            error.starts_with("Antigravity ended the turn on an upstream API error: HTTP 400 INVALID_ARGUMENT: Invalid value at"),
            "{error}"
        );
        assert_eq!(run.provider_error("m2", "Antigravity"), None, "another message");

        // After a tool call, the turn acted: its words stay its answer.
        let mut run = LastTextRun::default();
        run.observe(&tool("t1"), "m1");
        run.observe(&text(THINKING_LEVEL_400), "m1");
        assert_eq!(run.http_error("m1"), None);
        assert_eq!(run.provider_error("m1", "Antigravity"), None);

        // A reply that quotes the body to explain it is an answer.
        let mut run = LastTextRun::default();
        run.observe(&text("Here is the error you asked about:\n"), "m1");
        run.observe(&text(THINKING_LEVEL_400), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), None);

        // agy's own bare refusals still read first, as they did.
        let mut run = LastTextRun::default();
        run.observe(&text("Request contains an invalid argument."), "m1");
        assert_eq!(
            run.provider_error("m1", "Antigravity"),
            Some(refusal_error("Antigravity", "Request contains an invalid argument."))
        );
    }

    #[test]
    fn only_agys_own_wording_on_its_own_is_a_refusal() {
        for said in [
            "Request contains an invalid argument.",
            "  Request contains an invalid argument\n",
            "request contains an invalid argument.",
            "Agent execution error: rpc error: code = InvalidArgument desc = Request contains an invalid argument.",
        ] {
            assert_eq!(refusal(said), Some(said.trim()), "{said:?}");
        }
        for prose in [
            "",
            "B69 retries a turn that ends with `Request contains an invalid argument`.",
            "The error was: Request contains an invalid argument.",
            "```\nRequest contains an invalid argument.\n```",
            "Agent execution error: see this:\n```\nRequest contains an invalid argument.\n```",
            "Request contains an invalid argument. I'll try again with a smaller prompt.",
            "Agent execution error: Invalid JSON payload received. Unknown name \"mode\": Request contains an invalid argument.",
            "Agent execution error: Request contains an invalid argument: the input context is too long",
            "Agent execution error: connection reset",
            "INVALID_ARGUMENT",
        ] {
            assert_eq!(refusal(prose), None, "{prose:?}");
        }
        let long = format!(
            "Agent execution error: {} Request contains an invalid argument.",
            "x".repeat(RUN_CAP)
        );
        assert_eq!(refusal(&long), None);
    }

    #[test]
    fn the_last_run_of_text_is_the_one_read() {
        let mut run = LastTextRun::default();
        run.observe(&text("Let me check."), "m1");
        run.observe(&tool("t1"), "m1");
        run.observe(&text("Request contains "), "m1");
        run.observe(&text("an invalid argument."), "m1");
        // agy's `finally` closes a tool left open after the chunk and
        // reports usage: the run is closed, its text kept.
        run.observe(&tool("t2"), "m1");
        run.observe(
            &AgentEvent::Usage {
                input_tokens: 1,
                output_tokens: 1,
                cache_read_tokens: None,
                cache_write_tokens: None,
                reasoning_tokens: None,
            },
            "m1",
        );
        assert_eq!(
            run.refusal("m1"),
            Some("Request contains an invalid argument.")
        );
        // Read against another message (a steer moved on), it is not this turn's.
        assert_eq!(run.refusal("m2"), None);
        // Text after the closed run starts a new one: an answer that went on
        // past the tool is no refusal.
        run.observe(&text("Fixed it."), "m1");
        assert_eq!(run.refusal("m1"), None);

        // Prose ahead of the error in the same run keeps it an answer.
        let mut run = LastTextRun::default();
        run.observe(&text("It said: "), "m1");
        run.observe(&text("Request contains an invalid argument."), "m1");
        assert_eq!(run.refusal("m1"), None);

        // A new message starts a new run: the old one's text never masks it.
        let mut run = LastTextRun::default();
        run.observe(&text("Here is the answer."), "m1");
        run.observe(&text("Request contains an invalid argument."), "m2");
        assert_eq!(
            run.refusal("m2"),
            Some("Request contains an invalid argument.")
        );
        assert_eq!(run.refusal("m1"), None);

        // A run past the cap is never a refusal, whatever follows in it.
        let mut run = LastTextRun::default();
        run.observe(&text(&"x".repeat(RUN_CAP + 1)), "m1");
        run.observe(&text("Request contains an invalid argument."), "m1");
        assert_eq!(run.refusal("m1"), None);
    }

    /// agy's words for an MCP server whose transport cut out as it
    /// started (B97), as seen live, the server's name and port made up.
    const MCP_EOF: &str = "The MCP server 'acme-logs' failed to initialize: calling \"initialize\": sending \"initialize\": rejected by transport: Post \"http://127.0.0.1:40999/mcp/acme-logs\": EOF. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
    const MCP_RESET: &str = "The MCP server 'acme-logs' failed to initialize: calling \"initialize\": sending \"initialize\": rejected by transport: Post \"http://127.0.0.1:40999/mcp/acme-logs\": read tcp 127.0.0.1:52114->127.0.0.1:40999: read: connection reset by peer. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";

    /// agy's remedy, as `mcp_load_failed_message` closes every message.
    const FIX_IT: &str = ". Fix the MCP server, or remove it from your configuration and start a new session, to continue.";

    #[test]
    fn only_agys_own_words_for_an_mcp_init_failure_are_a_refusal() {
        for said in [
            MCP_EOF.to_owned(),
            MCP_RESET.to_owned(),
            format!("  {MCP_EOF}\n"),
            format!("Agent execution error: {MCP_EOF}"),
            format!("The MCP server 'docs' failed to initialize: dial tcp 127.0.0.1:7001: connect: connection refused{FIX_IT}"),
            "Agent execution error: MCP load failed for docs: read: EOF".into(),
            format!("The MCP server 'docs' failed to initialize: 503 Service Unavailable{FIX_IT}"),
            // agy's wording when the SDK gave no reason, its remedy without the full stop.
            "The MCP server 'docs' failed to initialize: EOF. Fix the MCP server, or remove it from your configuration and start a new session, to continue".into(),
            // The SDK's raw words on their own, as redpill.25 streamed them.
            "MCP load failed for docs: read: EOF".into(),
            "MCP load failed for me-rowan-flighty: calling \"initialize\": this MCP server's session ended before it answered".into(),
            // A permanent cause fails the turn too (the optional-MCP skip).
            "The MCP server 'docs' failed to initialize: Post \"http://localhost:7001/mcp\": 401 Unauthorized. Fix the MCP server, or remove it from your configuration and start a new session, to continue.".into(),
            format!("The MCP server 'me-rowan-dia' failed to initialize: refused: runs other programs or code{FIX_IT}"),
            // redpill.26, verbatim (#25814).
            "The MCP server 'better-stack' failed to initialize: failed to get tools: context canceled. Fix the MCP server, or remove it from your configuration and start a new session, to continue.".into(),
            format!("The MCP server 'pill' failed to initialize: context canceled{FIX_IT}"),
        ] {
            assert_eq!(refusal(&said), Some(said.trim()), "{said:?}");
        }
        // redpill.26's Go `context canceled` is a passing cause, on an
        // optional server and on Pill's own alike.
        let canceled = "The MCP server 'better-stack' failed to initialize: failed to get tools: context canceled. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
        let read = zeron_proto::mcp_init_failure_info(canceled).expect("one");
        assert_eq!((read.server.as_str(), read.transient), ("better-stack", true));
        assert!(zeron_proto::is_transient_mcp_init_error(&refusal_error("Antigravity", canceled)));
        for other in [
            // Prose quoting or explaining it.
            format!("The error was: {MCP_EOF}"),
            format!("It said:\n\n```\n{MCP_EOF}\n```"),
            format!("Agent execution error: see this:\n```\n{MCP_EOF}\n```"),
            format!("{MCP_EOF} I'll carry on without it."),
            format!("{MCP_EOF}\n\nI'll carry on without it."),
            "B97 retries a turn whose MCP server failed to initialize: EOF.".into(),
            "the MCP server 'docs' is up again; it failed to initialize: EOF earlier".into(),
            // Review 1, P1-1: an agent's own line that opens with agy's
            // words and names a passing cause, with no remedy closing it.
            "The MCP server 'docs' failed to initialize again (connection reset by peer at the proxy), so I filed the fix and handed it on.".into(),
            "The MCP server 'docs' failed to initialize: EOF".into(),
            // agy's remedy on a line of its own: never agy's one line.
            format!("The MCP server 'docs' failed to initialize: EOF.\n{}", &FIX_IT[2..]),
            // The SDK's raw words with the agent going on after them.
            "MCP load failed for docs: connection refused\nI'll carry on without it.".into(),
            "MCP load failed for the docs server, so I'll carry on without it.".into(),
            "MCP load failed for docs: connection refused. I'll carry on without it.".into(),
            // agy's own message never comes without its remedy.
            "The MCP server 'docs' failed to initialize: Post \"http://localhost:7001/mcp\": 404 page not found: EOF".into(),
            "The MCP server 'docs' failed to initialize: exec: \"docs-mcp\": executable file not found in $PATH".into(),
            "The MCP server 'docs' failed to initialize: fork/exec /opt/docs: no such file or directory".into(),
            "The MCP server 'docs' failed to initialize: permission denied: connection refused".into(),
            "The MCP server 'docs' failed to initialize: the server said no.".into(),
            // No server named: agy's whole line, remedy and a passing
            // cause with its network address, so only the name rejects it.
            format!("The MCP server '' failed to initialize: Post \"http://127.0.0.1:7001/mcp\": EOF{FIX_IT}"),
        ] {
            assert_eq!(refusal(&other), None, "{other:?}");
        }
        // The empty-name row's twin with a name is one: only the name rejects it.
        let named = format!(
            "The MCP server 'docs' failed to initialize: Post \"http://127.0.0.1:7001/mcp\": EOF{FIX_IT}"
        );
        assert_eq!(refusal(&named), Some(named.as_str()));
        let long = format!(
            "The MCP server 'docs' failed to initialize: {}: EOF{FIX_IT}",
            "x".repeat(RUN_CAP)
        );
        assert_eq!(refusal(&long), None);
    }

    #[test]
    fn an_mcp_init_failure_after_tools_is_the_last_run_read() {
        let mut run = LastTextRun::default();
        run.observe(&text("Let me check the logs."), "m1");
        run.observe(&tool("t1"), "m1");
        run.observe(&text(&MCP_EOF[..40]), "m1");
        run.observe(&text(&MCP_EOF[40..]), "m1");
        run.observe(&tool("t2"), "m1");
        assert_eq!(run.refusal("m1"), Some(MCP_EOF));
        run.observe(&text("Never mind, it works now."), "m1");
        assert_eq!(run.refusal("m1"), None);
    }

    #[test]
    fn the_error_reads_back_as_a_passing_mcp_init_failure() {
        let error = refusal_error("Antigravity", MCP_EOF);
        assert_eq!(
            error,
            format!("Antigravity ended the turn on a provider error: {MCP_EOF}")
        );
        assert!(zeron_proto::is_transient_mcp_init_error(&error));
        assert!(!zeron_proto::is_invalid_argument_error(&error));
    }

    /// B97 beside B96 follow-up 4: agy's MCP init failure behind its
    /// `Agent execution error:` is read as the MCP failure it is (its own
    /// retire rule, its own words to the hub), not as a bare execution
    /// error; any other bare execution error still is one.
    #[test]
    fn a_wrapped_mcp_init_failure_is_read_before_a_bare_execution_error() {
        let wrapped = "Agent execution error: MCP load failed for docs: read: EOF";
        let mut run = LastTextRun::default();
        run.observe(&text(wrapped), "m1");
        let error = run.provider_error("m1", "Antigravity").unwrap();
        assert_eq!(error, refusal_error("Antigravity", wrapped));
        assert!(zeron_proto::is_transient_mcp_init_error(&error));
        assert!(!zeron_proto::is_agent_execution_error(&error));
        let done_ch = "Agent execution error: could not find doneCh for checkpoint";
        let mut run = LastTextRun::default();
        run.observe(&text(done_ch), "m1");
        assert_eq!(
            run.provider_error("m1", "Antigravity"),
            Some(zeron_proto::agent_execution_error("Antigravity", done_ch))
        );
    }

    #[test]
    fn the_error_reads_back_as_a_passing_invalid_argument() {
        let error = refusal_error("Antigravity", "Request contains an invalid argument.");
        assert_eq!(
            error,
            "Antigravity ended the turn on a provider error: Request contains an invalid argument."
        );
        assert!(zeron_proto::is_invalid_argument_error(&error));
    }

    const DONE_CH: &str = "Agent execution error: could not find doneCh for checkpoint";

    #[test]
    fn only_agys_bare_execution_error_on_one_line_is_one() {
        for said in [
            DONE_CH,
            "  Agent execution error: could not find doneCh for checkpoint\n",
            "Agent execution error: rpc error: code = Unavailable desc = connection reset",
        ] {
            assert_eq!(execution_error(said), Some(said.trim()), "{said:?}");
        }
        for prose in [
            "",
            "Agent execution error:",
            "Agent execution error:   ",
            "agent execution error: could not find doneCh for checkpoint",
            "The turn failed with Agent execution error: could not find doneCh for checkpoint",
            "Agent execution error: could not find doneCh for checkpoint\nI will retry from the last step.",
            "Agent execution error: `could not find doneCh for checkpoint` means the checkpoint store lost a channel.",
            "Agent execution error: see this:\n```\nstack\n```",
            "> Agent execution error: could not find doneCh for checkpoint",
        ] {
            assert_eq!(execution_error(prose), None, "{prose:?}");
        }
        let long = format!(
            "Agent execution error: {}",
            "x".repeat(zeron_proto::BARE_EXECUTION_ERROR_CAP)
        );
        assert_eq!(execution_error(&long), None);

        // Explained on its own line with no quote around it, it cannot be
        // told from a cause of agy's own, and is read as the error.
        let explained = "Agent execution error: could not find doneCh for checkpoint means the checkpoint store lost a channel.";
        assert_eq!(execution_error(explained), Some(explained));
    }

    /// Review 1 M3: an execution error that says only that the run was
    /// cancelled is a preempting cancel of ours; one that names a status,
    /// or any other cause, is not.
    #[test]
    fn only_a_cancelled_run_reads_as_our_cancel() {
        let ended = |said: &str| zeron_proto::agent_execution_error("Antigravity", said);
        for ours in [
            ended("Agent execution error: context canceled"),
            ended("Agent execution error: Post \"https://example.com/v1\": context cancelled"),
            ended("Agent execution error: rpc error: code = Canceled desc = stopped"),
            refusal_error(
                "Antigravity",
                "MCP load failed for docs: calling \"initialize\": context canceled",
            ),
        ] {
            assert!(is_our_cancel(&ours), "{ours}");
        }
        for its_own in [
            ended(DONE_CH),
            ended("Agent execution error: context deadline exceeded"),
            ended(
                "Agent execution error: Error 503, Message: context canceled, Status: UNAVAILABLE",
            ),
            refusal_error("Antigravity", "Request contains an invalid argument."),
            "Antigravity didn't respond for 10 min, so the turn was ended.".to_owned(),
        ] {
            assert!(!is_our_cancel(&its_own), "{its_own}");
        }
    }

    #[test]
    fn an_execution_error_counts_only_as_the_whole_last_run() {
        // The incident's shape: the message's only reply, maybe after a
        // thought and with usage after it.
        let mut run = LastTextRun::default();
        run.observe(&AgentEvent::ReasoningDelta { text: "Thinking.".into() }, "m1");
        run.observe(&text("Agent execution error: "), "m1");
        run.observe(&text("could not find doneCh for checkpoint"), "m1");
        run.observe(
            &AgentEvent::Usage {
                input_tokens: 1,
                output_tokens: 1,
                cache_read_tokens: None,
                cache_write_tokens: None,
                reasoning_tokens: None,
            },
            "m1",
        );
        assert_eq!(run.execution_error("m1"), Some(DONE_CH));
        assert_eq!(
            run.provider_error("m1", "Antigravity").as_deref(),
            Some("Antigravity hit an internal error and ended the turn: Agent execution error: could not find doneCh for checkpoint")
        );
        assert_eq!(run.execution_error("m2"), None);

        // After prose and a tool call in the same message, the last run is
        // still nothing but it.
        let mut run = LastTextRun::default();
        run.observe(&text("Let me look."), "m1");
        run.observe(&tool("t1"), "m1");
        run.observe(&text(DONE_CH), "m1");
        assert_eq!(run.execution_error("m1"), Some(DONE_CH));
        assert_eq!(
            run.provider_error("m1", "Antigravity"),
            Some(zeron_proto::agent_execution_error("Antigravity", DONE_CH))
        );

        // An answer after it, past another tool call, is the turn's.
        run.observe(&tool("t2"), "m1");
        run.observe(&text("Fixed and verified."), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), None);

        // Prose about it after a tool call keeps the run an answer: before
        // it on its line, above it, below it, or quoting it.
        for prose in [
            format!("The log says: {DONE_CH}"),
            format!("The last line of the log is:\n{DONE_CH}"),
            format!("{DONE_CH}\n\nThat is what the log ends on."),
            format!("`{DONE_CH}`"),
            format!("> {DONE_CH}"),
        ] {
            let mut run = LastTextRun::default();
            run.observe(&tool("t1"), "m1");
            run.observe(&text(&prose), "m1");
            assert_eq!(run.provider_error("m1", "Antigravity"), None, "{prose:?}");
        }

        // A tool call in an earlier message (before a steer) does not
        // count against the new one, and the earlier text never leaks in.
        let mut run = LastTextRun::default();
        run.observe(&text("Working on it."), "m1");
        run.observe(&tool("t1"), "m1");
        run.observe(&text(DONE_CH), "m2");
        assert_eq!(run.execution_error("m2"), Some(DONE_CH));

        // A refusal wins over the execution-error reading.
        let mut run = LastTextRun::default();
        let refused = "Agent execution error: rpc error: code = InvalidArgument desc = Request contains an invalid argument.";
        run.observe(&text(refused), "m1");
        assert_eq!(
            run.provider_error("m1", "Antigravity").as_deref(),
            Some(refusal_error("Antigravity", refused).as_str())
        );

        // Prose around it in the message keeps it an answer.
        let mut run = LastTextRun::default();
        run.observe(&text("It said: "), "m1");
        run.observe(&text(DONE_CH), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), None);
    }

    /// bugs #55601, the incident's shape: tool calls and their results, then
    /// agy's gateway failure as the turn's only reply text.
    #[test]
    fn a_model_unreachable_after_tool_calls_fails_the_turn() {
        let said = "Agent execution error: model unreachable: Error 502, Message: Bad Gateway: Failed to connect to backend API, Status: 502 Bad Gateway";
        let mut run = LastTextRun::default();
        run.observe(&tool("t1"), "m1");
        run.observe(&tool("t2"), "m1");
        run.observe(&text(said), "m1");
        assert_eq!(
            run.provider_error("m1", "Antigravity"),
            Some(zeron_proto::agent_execution_error("Antigravity", said))
        );
    }

    const ENTITY: &str = "Requested entity was not found.";

    /// B96 follow-up 6: Google's passing `404 NOT_FOUND`, as agy streams
    /// it, is its refusal, on its own or behind `Agent execution error:`;
    /// prose about it, or one naming a permanent cause, is not.
    #[test]
    fn agys_bare_entity_not_found_is_a_refusal() {
        for said in [
            ENTITY,
            "  Requested entity was not found\n",
            "requested entity was not found.",
            "Agent execution error: Requested entity was not found.",
        ] {
            assert_eq!(refusal(said), Some(said.trim()), "{said:?}");
        }
        for prose in [
            "The error was: Requested entity was not found.",
            "Requested entity was not found. I'll look in the other bucket.",
            "```\nRequested entity was not found.\n```",
            "404 Not Found: Requested entity was not found.",
            "Agent execution error: model not found: Requested entity was not found.",
            "Agent execution error: 429 Too Many Requests: Requested entity was not found.",
        ] {
            assert_eq!(refusal(prose), None, "{prose:?}");
        }
    }

    /// The incident's shape: a tool call, its result, then agy's bare
    /// `Requested entity was not found.` ending the turn. It is the last
    /// run read, and fails the turn in words the hub runs again and the
    /// engine counts toward retiring the session.
    #[test]
    fn an_entity_not_found_after_a_tool_call_fails_the_turn() {
        let mut run = LastTextRun::default();
        run.observe(&text("Let me read the file."), "m1");
        run.observe(&tool("t1"), "m1");
        run.observe(&text(ENTITY), "m1");
        assert_eq!(run.refusal("m1"), Some(ENTITY));
        let error = run.provider_error("m1", "Antigravity").unwrap();
        assert_eq!(
            error,
            "Antigravity ended the turn on a provider error: Requested entity was not found."
        );
        assert!(zeron_proto::is_entity_not_found_error(&error));
        assert!(zeron_proto::is_poisoned_session_error_for(
            zeron_proto::HarnessId::Antigravity,
            &error
        ));
        assert!(!zeron_proto::is_poisoned_session_error_for(
            zeron_proto::HarnessId::Grok,
            &error
        ));
        assert!(!zeron_proto::is_invalid_argument_error(&error));
        assert!(!zeron_proto::is_agent_execution_error(&error));

        // At a turn's start, the whole reply: the same.
        let mut run = LastTextRun::default();
        run.observe(&text(ENTITY), "m1");
        assert_eq!(
            run.provider_error("m1", "Antigravity"),
            Some(refusal_error("Antigravity", ENTITY))
        );

        // Behind agy's wrapper it is read as the refusal, ahead of the
        // bare execution error reading.
        let wrapped = "Agent execution error: Requested entity was not found.";
        let mut run = LastTextRun::default();
        run.observe(&text(wrapped), "m1");
        let error = run.provider_error("m1", "Antigravity").unwrap();
        assert_eq!(error, refusal_error("Antigravity", wrapped));
        assert!(zeron_proto::is_entity_not_found_error(&error));

        // An answer that went on past it is no refusal.
        let mut run = LastTextRun::default();
        run.observe(&tool("t1"), "m1");
        run.observe(&text(ENTITY), "m1");
        run.observe(&tool("t2"), "m1");
        run.observe(&text("Found it in the other bucket."), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), None);

        // A permanent one after a tool call is left as written.
        let mut run = LastTextRun::default();
        run.observe(&tool("t1"), "m1");
        run.observe(
            &text("404 Not Found: Requested entity was not found."),
            "m1",
        );
        assert_eq!(run.provider_error("m1", "Antigravity"), None);
    }

    /// Google's file-decode `400` as agy streamed it live (B96 follow-up 9).
    const DECODE: &str = "The provided file is malformed or corrupted and could not be decoded.";

    #[test]
    fn agys_bare_file_decode_refusal_is_a_refusal() {
        for said in [
            DECODE,
            "  The provided file is malformed or corrupted and could not be decoded\n",
            "the provided file is malformed or corrupted and could not be decoded.",
            "Agent execution error: The provided file is malformed or corrupted and could not be decoded.",
        ] {
            assert_eq!(refusal(said), Some(said.trim()), "{said:?}");
        }
        for prose in [
            "The screenshot failed: The provided file is malformed or corrupted and could not be decoded.",
            "The provided file is malformed or corrupted and could not be decoded. I'll convert it to PNG.",
            "```\nThe provided file is malformed or corrupted and could not be decoded.\n```",
            "403 Forbidden: The provided file is malformed or corrupted and could not be decoded.",
            "Agent execution error: 429 Too Many Requests: The provided file is malformed or corrupted and could not be decoded.",
        ] {
            assert_eq!(refusal(prose), None, "{prose:?}");
        }
    }

    /// The incident's shape: agy reads two WebP screenshots with its own
    /// `view_file`, then answers every later turn with nothing but Google's
    /// file-decode refusal, settled `end_turn`. After the tool calls and on
    /// a tool-free wake alike, the turn fails in words the engine retires
    /// the session on at the first strike (its history then replayed as
    /// text alone, the bad image parts left behind); the reply itself drops
    /// out of that replay.
    #[test]
    fn a_file_decode_refusal_fails_the_turn_and_retires_the_session() {
        const AGY: zeron_proto::HarnessId = zeron_proto::HarnessId::Antigravity;
        let expected = refusal_error("Antigravity", DECODE);
        assert_eq!(
            expected,
            "Antigravity ended the turn on a provider error: \
             The provided file is malformed or corrupted and could not be decoded."
        );

        // After two `view_file` calls in the same message.
        let mut run = LastTextRun::default();
        run.observe(&text("Let me look at the screenshots."), "m1");
        run.observe(&tool("view_file-1"), "m1");
        run.observe(&tool("view_file-2"), "m1");
        run.observe(&text(DECODE), "m1");
        assert_eq!(run.refusal("m1"), Some(DECODE));
        assert_eq!(run.provider_error("m1", "Antigravity"), Some(expected.clone()));

        // Every later wake: a tool-free reply of nothing but the refusal.
        let mut run = LastTextRun::default();
        run.observe(&text(DECODE), "m2");
        assert_eq!(run.provider_error("m2", "Antigravity"), Some(expected.clone()));

        // Streamed in pieces, as agy chunks it.
        let mut run = LastTextRun::default();
        run.observe(&text("The provided file is malformed "), "m3");
        run.observe(&text("or corrupted and could not be decoded."), "m3");
        assert_eq!(run.provider_error("m3", "Antigravity"), Some(expected.clone()));

        assert!(zeron_proto::is_file_decode_error(&expected));
        assert!(zeron_proto::is_poisoned_session_error_for(AGY, &expected));
        assert!(zeron_proto::is_first_strike_poisoned_error(AGY, &expected));
        assert!(!zeron_proto::is_poisoned_session_error_for(zeron_proto::HarnessId::Grok, &expected));
        assert!(!zeron_proto::is_agent_execution_error(&expected));
        assert!(zeron_proto::is_bare_provider_error(DECODE));

        // Behind agy's wrapper it is read as the refusal, ahead of the
        // bare execution error reading, and poisons the session the same.
        let wrapped = "Agent execution error: The provided file is malformed or corrupted and could not be decoded.";
        let mut run = LastTextRun::default();
        run.observe(&text(wrapped), "m1");
        let error = run.provider_error("m1", "Antigravity").unwrap();
        assert_eq!(error, refusal_error("Antigravity", wrapped));
        assert!(zeron_proto::is_first_strike_poisoned_error(AGY, &error));

        // An answer that went on past it is no refusal.
        let mut run = LastTextRun::default();
        run.observe(&tool("view_file-1"), "m1");
        run.observe(&text(DECODE), "m1");
        run.observe(&tool("run_command-1"), "m1");
        run.observe(&text("Converted it to PNG; it reads fine now."), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), None);

        // Prose explaining it is an answer.
        let mut run = LastTextRun::default();
        run.observe(&text("Gemini said: "), "m1");
        run.observe(&text(DECODE), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), None);
    }

    /// Google's other file-decode wording, as agy streamed it live after
    /// its own `read_file` opened a WebP or PNG.
    const MEDIA_DECODE: &str = "Unable to process input: the file or media data is empty, corrupted, or malformed.";

    #[test]
    fn agys_bare_media_decode_refusal_is_a_refusal() {
        for said in [
            MEDIA_DECODE,
            "  Unable to process input: the file or media data is empty, corrupted, or malformed\n",
            "unable to process input: the file or media data is empty, corrupted, or malformed.",
            "UNABLE TO PROCESS INPUT: THE FILE OR MEDIA DATA IS EMPTY, CORRUPTED, OR MALFORMED.",
            "\u{26a0} Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "\u{26a0}\u{fe0f} Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "Agent execution error: Unable to process input: the file or media data is empty, corrupted, or malformed.",
        ] {
            assert_eq!(refusal(said), Some(said.trim()), "{said:?}");
        }
        for prose in [
            "The screenshot failed: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "Unable to process input: the file or media data is empty, corrupted, or malformed. I'll convert it to PNG.",
            "```\nUnable to process input: the file or media data is empty, corrupted, or malformed.\n```",
            "403 Forbidden: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "413 Payload Too Large: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "Agent execution error: 429 Too Many Requests: Unable to process input: the file or media data is empty, corrupted, or malformed.",
            "Unable to process input",
        ] {
            assert_eq!(refusal(prose), None, "{prose:?}");
        }
    }

    /// The live incident's shape for the second wording: agy reads images
    /// with its own `read_file`/`view_file`, then answers with nothing but
    /// Google's media-decode refusal, settled `end_turn`. It fails the turn
    /// after the tool calls, on a tool-free wake, streamed in pieces and on
    /// its own last line below prose, in words the engine retires
    /// Antigravity's session on at the first strike; never another
    /// harness's, and never prose about it.
    #[test]
    fn a_media_decode_refusal_fails_the_turn_and_retires_the_session() {
        const AGY: zeron_proto::HarnessId = zeron_proto::HarnessId::Antigravity;
        let expected = refusal_error("Antigravity", MEDIA_DECODE);
        assert_eq!(
            expected,
            "Antigravity ended the turn on a provider error: \
             Unable to process input: the file or media data is empty, corrupted, or malformed."
        );

        // After `read_file` and `view_file` calls in the same message.
        let mut run = LastTextRun::default();
        run.observe(&text("Let me look at the screenshots."), "m1");
        run.observe(&tool("read_file-1"), "m1");
        run.observe(&tool("view_file-2"), "m1");
        run.observe(&text(MEDIA_DECODE), "m1");
        assert_eq!(run.refusal("m1"), Some(MEDIA_DECODE));
        assert_eq!(run.provider_error("m1", "Antigravity"), Some(expected.clone()));

        // Every later wake: a tool-free reply of nothing but the refusal.
        let mut run = LastTextRun::default();
        run.observe(&text(MEDIA_DECODE), "m2");
        assert_eq!(run.provider_error("m2", "Antigravity"), Some(expected.clone()));

        // Streamed in pieces, as agy chunks it.
        let mut run = LastTextRun::default();
        run.observe(&text("Unable to process input: the file "), "m3");
        run.observe(&text("or media data is empty, corrupted, "), "m3");
        run.observe(&text("or malformed."), "m3");
        assert_eq!(run.provider_error("m3", "Antigravity"), Some(expected.clone()));

        assert!(zeron_proto::is_file_decode_error(&expected));
        assert!(zeron_proto::is_poisoned_session_error_for(AGY, &expected));
        assert!(zeron_proto::is_first_strike_poisoned_error(AGY, &expected));
        for other in [zeron_proto::HarnessId::Grok, zeron_proto::HarnessId::ClaudeCode, zeron_proto::HarnessId::Pi] {
            assert!(!zeron_proto::is_poisoned_session_error_for(other, &expected), "{other:?}");
            assert!(!zeron_proto::is_first_strike_poisoned_error(other, &expected), "{other:?}");
        }
        assert!(!zeron_proto::is_agent_execution_error(&expected));
        assert!(zeron_proto::is_bare_provider_error(MEDIA_DECODE));

        // Behind agy's wrapper it is read as the refusal, ahead of the
        // bare execution error reading, and poisons the session the same.
        let wrapped = "Agent execution error: Unable to process input: the file or media data is empty, corrupted, or malformed.";
        let mut run = LastTextRun::default();
        run.observe(&text(wrapped), "m1");
        let error = run.provider_error("m1", "Antigravity").unwrap();
        assert_eq!(error, refusal_error("Antigravity", wrapped));
        assert!(zeron_proto::is_first_strike_poisoned_error(AGY, &error));

        // An answer that went on past it is no refusal.
        let mut run = LastTextRun::default();
        run.observe(&tool("read_file-1"), "m1");
        run.observe(&text(MEDIA_DECODE), "m1");
        run.observe(&tool("run_command-1"), "m1");
        run.observe(&text("Converted it to PNG; it reads fine now."), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), None);

        // Prose explaining it on the same line is an answer.
        let mut run = LastTextRun::default();
        run.observe(&text("Gemini said: "), "m1");
        run.observe(&text(MEDIA_DECODE), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), None);
    }

    /// Either file-decode sentence on its own last line below the agent's
    /// prose fails the turn ([`zeron_proto::trailing_refusal_line`]), with or without its
    /// full stop or agy's warning sign; behind `Agent execution error:`,
    /// in a fence, quoted, with words after it, or naming a permanent
    /// cause there, it stays the agent's answer.
    #[test]
    fn a_file_decode_sentence_on_the_last_line_below_prose_fails_the_turn() {
        for said in [
            MEDIA_DECODE,
            "unable to process input: the file or media data is empty, corrupted, or malformed",
            "\u{26a0}\u{fe0f} Unable to process input: the file or media data is empty, corrupted, or malformed.",
            DECODE,
            "\u{26a0} The provided file is malformed or corrupted and could not be decoded",
        ] {
            assert_eq!(zeron_proto::trailing_refusal_line(said), Some(said), "{said}");
            let mut run = LastTextRun::default();
            run.observe(&text("I opened the screenshots to compare them.\n"), "m1");
            run.observe(&text(said), "m1");
            assert_eq!(run.refusal("m1"), Some(said), "{said}");
            let error = run.provider_error("m1", "Antigravity").unwrap();
            assert!(zeron_proto::is_first_strike_poisoned_error(zeron_proto::HarnessId::Antigravity, &error), "{error}");
            let mut run = LastTextRun::default();
            run.observe(&text("I opened the screenshots.\n\n"), "m1");
            run.observe(&text(&format!("{said}\n\n")), "m1");
            assert_eq!(run.refusal("m1"), Some(said), "{said}");
        }
        for (lead, said, tail) in [
            ("Look:\n", MEDIA_DECODE, "\nSo I re-exported it."),
            ("Look:\n", MEDIA_DECODE, " So I re-exported it."),
            ("The log:\n```\n", MEDIA_DECODE, "\n```"),
            ("The log:\n~~~\n", DECODE, ""),
            ("It said:\n> ", MEDIA_DECODE, ""),
            ("It failed:\n", "Agent execution error: Unable to process input: the file or media data is empty, corrupted, or malformed.", ""),
            ("It failed:\n", "\u{26a0} Agent execution error: The provided file is malformed or corrupted and could not be decoded.", ""),
            ("It failed:\n", "403 Forbidden: Unable to process input: the file or media data is empty, corrupted, or malformed.", ""),
            ("It failed:\n", "429 Too Many Requests: Unable to process input: the file or media data is empty, corrupted, or malformed.", ""),
            ("It failed:\n", "quota exceeded: Unable to process input: the file or media data is empty, corrupted, or malformed.", ""),
            ("It failed:\n", "Unable to process input", ""),
        ] {
            let mut run = LastTextRun::default();
            run.observe(&text(lead), "m1");
            run.observe(&text(said), "m1");
            run.observe(&text(tail), "m1");
            assert_eq!(run.refusal("m1"), None, "{lead:?} {said:?} {tail:?}");
            assert_eq!(run.provider_error("m1", "Antigravity"), None, "{lead:?} {said:?} {tail:?}");
        }
    }

    /// A reply Google's content safety filters blocked, as agy streamed it
    /// live: the whole reply, after a tool call, in pieces and below prose
    /// alike it fails the turn in an error that opens with its code and ends
    /// in agy's words as streamed; prose about it, or a reply that went on
    /// past it, is an answer.
    #[test]
    fn a_blocked_reply_fails_the_turn_with_its_own_code() {
        const BLOCKED: &str = "The response was blocked by content safety filters.";
        let expected = "content_blocked: Antigravity ended the turn on a provider error: \
                        The response was blocked by content safety filters.";
        let read = |events: &[AgentEvent]| {
            let mut run = LastTextRun::default();
            for event in events {
                run.observe(event, "m1");
            }
            run.provider_error("m1", "Antigravity")
        };
        for blocked in [
            vec![text(BLOCKED)],
            vec![text("Checking the queue."), tool("t1"), text(BLOCKED)],
            vec![text("The response was blocked "), text("by content safety filters.")],
            vec![text("Merging the hotkey fix now.\n\n"), text(BLOCKED)],
        ] {
            assert_eq!(read(&blocked).as_deref(), Some(expected), "{blocked:?}");
        }
        for answer in [
            vec![text("Last turn said: "), text(BLOCKED)],
            vec![text(BLOCKED), text(" I'll rephrase it.")],
            vec![text(BLOCKED), tool("t1"), text("Merged.")],
        ] {
            assert_eq!(read(&answer), None, "{answer:?}");
        }
    }

    /// What agy streams for a turn it gave up on, `said`, alone, in pieces
    /// and after tool calls: the turn's `Done.error`.
    fn errors_of(said: &str) -> Vec<Option<String>> {
        let (head, tail) = said.split_at(60);
        [
            vec![text(said)],
            vec![text(head), text(tail)],
            vec![text("Checking the queue."), tool("t1"), tool("t2"), text(said)],
            vec![tool("t1"), text(head), text(tail), tool("t2")],
        ]
        .iter()
        .map(|events| {
            let mut run = LastTextRun::default();
            for event in events {
                run.observe(event, "m1");
            }
            run.provider_error("m1", "Antigravity")
        })
        .collect()
    }

    /// agy's two-line content block, as streamed live with and without a
    /// reason: after tool calls too it fails the turn with its own code and
    /// agy's words whole.
    #[test]
    fn a_two_line_content_block_fails_the_turn_after_tool_calls_too() {
        for why in [": The prompt is blocked due to safety.", "."] {
            let said = format!("Agent execution error: model output error: response blocked by content safety filters{why}\nPlease provide a response that complies with content policies, or briefly explain to the user why you cannot help with this request.");
            let expected = format!("content_blocked: Antigravity ended the turn on a provider error: {said}");
            for error in errors_of(&said) {
                assert_eq!(error.as_deref(), Some(expected.as_str()));
            }
        }
    }

    /// A reply stream its gateway answered with a passing status, as
    /// streamed live (CRLF, said twice): after tool calls too it fails the
    /// turn in agy's words, status first; a refusal, or prose after its
    /// headers, stays an answer there.
    #[test]
    fn an_invalid_stream_chunk_fails_the_turn_after_tool_calls_too() {
        let answer = |status: &str| format!("iterateResponseStream: invalid stream chunk: HTTP/1.0 {status}\r\nServer: BaseHTTP/0.6 Python/3.14.8\r\nDate: Thu, 24 Dec 2026 07:14:47 GMT\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 20");
        let twice = |status: &str| format!("Agent execution error: {0}: {0}", answer(status));
        for said in [
            twice("502 Bad Gateway"),
            twice("502 Bad Gateway").replace("\r\n", "\n"),
            format!("Agent execution error: {}", answer("503 Service Unavailable")),
            twice("429 Too Many Requests"),
        ] {
            let expected = format!("Antigravity ended the turn on a provider error: {said}");
            for error in errors_of(&said) {
                assert_eq!(error.as_deref(), Some(expected.as_str()));
            }
        }
        for said in [twice("400 Bad Request"), twice("401 Unauthorized"), format!("{}\n\nI'll try again.", twice("502 Bad Gateway")), format!("It said: {}", twice("502 Bad Gateway"))] {
            assert_eq!(errors_of(&said), [const { None::<String> }; 4], "{said:?}");
        }
    }

    /// A reply stream that failed part-way through the agent's prose, in
    /// the same run: glued onto it or below it, in any pieces, after tool
    /// calls too and past the run's cap, the turn fails in agy's words, on
    /// just what the engine's replay strips. An agent's account of one is an
    /// answer.
    #[test]
    fn a_stream_error_part_way_through_prose_fails_the_turn() {
        const HEAD: &str = "Agent execution error: iterateResponseStream: invalid stream chunk: HTTP/1.0 502 Bad Gateway";
        let raw = format!("{HEAD}\r\nServer: BaseHTTP/0.6 Python/3.14.8\r\nContent-Length: 20: iterateResponseStream: invalid stream chunk: HTTP/1.0 502 Bad Gateway\r\nServer: BaseHTTP/0.6 Python/3.14.8\r\nContent-Length: 20");
        let raw = raw.as_str();
        // Whole, in pieces of a few sizes, and with an action either side.
        let errors = |reply: &str| {
            let chars: Vec<char> = reply.chars().collect();
            let mut errors = Vec::new();
            for size in [1, 7, 60, chars.len()] {
                for tools in [false, true] {
                    let mut run = LastTextRun::default();
                    if tools {
                        run.observe(&text("Let me check."), "m1");
                        run.observe(&tool("t1"), "m1");
                    }
                    for piece in chars.chunks(size) {
                        run.observe(&text(&piece.iter().collect::<String>()), "m1");
                    }
                    if tools {
                        run.observe(&tool("t2"), "m1");
                    }
                    assert_eq!(run.provider_error("m2", "Antigravity"), None, "another message's");
                    errors.push(run.provider_error("m1", "Antigravity"));
                }
            }
            errors
        };
        let long = "I checked one more file.\n".repeat(RUN_CAP / 10);
        for (reply, said) in [
            (format!("I rebased on the delta.{raw}"), raw),
            (format!("I rebased on the del{raw}\r\n"), raw),
            (format!("First.\n\nDone.{raw}"), raw),
            (format!("变基完成{raw}"), raw),
            (format!("I rebased.\n\n{raw}\n"), raw),
            (format!("{long}Then I{raw}"), raw),
            (format!("{long}{raw}"), raw),
            (format!("It said: {HEAD}\nI went on.{raw}"), raw),
            (format!("Look:\n```\n{raw}\n```\nAll good.{raw}"), raw),
        ] {
            let expected = refusal_error("Antigravity", said);
            for error in errors(&reply) {
                assert_eq!(error.as_deref(), Some(expected.as_str()), "{reply:?}");
            }
            assert_eq!(zeron_proto::split_trailing_provider_error(&reply).map(|(_, said)| said), Some(said), "{reply:?}");
        }
        for reply in [
            format!("It said: {raw}"),
            format!("It said:\n{raw}"),
            format!("The last turn died on this.\n{}", raw.replace("\r\n", "\n")),
            format!("The last turn died on this.\n\n{HEAD}"),
            format!("First.\n\nDone.{HEAD}"),
            format!("Done.{}", raw.replace("\r\n", "\n")),
            format!("上一轮失败的错误是{HEAD}"),
            format!("ข้อผิดพลาดคือ{HEAD}\r\n"),
            format!("> Done.\n{raw}"),
            format!("The log.\n```\nDone.{raw}"),
            format!("The log.\n```\n{raw}\n```"),
            format!("The log.\n```\ncode\n```\n{raw}"),
            format!("Done.{raw}\nI'll try again."),
            format!("Done.{raw}\r\n\r\nI'll try again."),
            format!("{long}It said: {raw}"),
            format!("{long}Done.{raw}\n{long}"),
            format!("Done.{}", raw.replace("502 Bad Gateway", "401 Unauthorized")),
            format!("{}.{raw}", "x".repeat(LINE_CAP)),
            format!("{}\n{raw}", "x".repeat(LINE_CAP + 1)),
        ] {
            assert_eq!(errors(&reply), [const { None::<String> }; 8], "{reply:?}");
            assert_eq!(zeron_proto::split_trailing_provider_error(&reply), None, "{reply:?}");
        }
        // The next run starts over.
        let mut run = LastTextRun::default();
        run.observe(&text(&format!("Done.{raw}\r\n")), "m1");
        run.observe(&tool("t1"), "m1");
        run.observe(&text("Fine now."), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), None);
    }

    /// Google's capacity error as agy streamed it live, the whole reply.
    const NO_CAPACITY: &str = "No capacity available for model gemini-4-neon-high on the server";

    #[test]
    fn agys_bare_no_capacity_is_a_refusal() {
        for said in [
            NO_CAPACITY,
            "No capacity available for model gemini-4-neon-high on the server.",
            "  no capacity available for model Gemini-4-Neon-High ON THE SERVER\n",
            "Agent execution error: No capacity available for model gemini-4-neon-high on the server",
        ] {
            assert_eq!(refusal(said), Some(said.trim()), "{said:?}");
        }
        for prose in [
            "I saw 'No capacity available for model gemini-4-neon-high on the server' in the logs.",
            "No capacity available for model gemini-4-neon-high on the server\nI'll wait a minute and retry.",
            "```\nNo capacity available for model gemini-4-neon-high on the server\n```",
            "No capacity available for model  on the server",
            "No capacity available for model foo bar on the server",
        ] {
            assert_eq!(refusal(prose), None, "{prose:?}");
        }
    }

    /// The incident's two turns (B96 shape, Google's capacity error): after
    /// a tool call, and on a tool-free nudge, agy streams the bare capacity
    /// error and settles `end_turn`. Both fail the turn in words that keep
    /// `no capacity` verbatim (the hub's `retryable` waits it out), retire
    /// no session, and drop out of a fresh session's replay.
    #[test]
    fn a_bare_no_capacity_fails_the_turn_with_or_without_a_tool_call() {
        // After a tool call: `acted`, the last run read all the same.
        let mut acted = LastTextRun::default();
        acted.observe(&text("Let me run the script."), "m1");
        acted.observe(&tool("t1"), "m1");
        acted.observe(&text(NO_CAPACITY), "m1");
        // Tool-free: the whole reply.
        let mut tool_free = LastTextRun::default();
        tool_free.observe(&text(NO_CAPACITY), "m2");
        for (run, message_id) in [(&acted, "m1"), (&tool_free, "m2")] {
            assert_eq!(run.refusal(message_id), Some(NO_CAPACITY));
            let error = run.provider_error(message_id, "Antigravity").unwrap();
            assert_eq!(error, refusal_error("Antigravity", NO_CAPACITY));
            assert_eq!(
                error,
                "Antigravity ended the turn on a provider error: No capacity available for model gemini-4-neon-high on the server"
            );
            assert!(error.to_lowercase().contains("no capacity"), "{error}");
            assert!(zeron_proto::is_bare_provider_error(NO_CAPACITY));
            for harness_id in zeron_proto::HarnessId::ALL {
                assert!(!zeron_proto::is_poisoned_session_error_for(harness_id, &error), "{harness_id:?}");
            }
            assert!(!zeron_proto::is_invalid_argument_error(&error));
            assert!(!zeron_proto::is_entity_not_found_error(&error));
            assert!(!zeron_proto::is_agent_execution_error(&error));
        }

        // Behind agy's wrapper it is read as the refusal, ahead of the
        // bare execution error reading, after a tool call too.
        let wrapped = "Agent execution error: No capacity available for model gemini-4-neon-high on the server.";
        let mut run = LastTextRun::default();
        run.observe(&tool("t1"), "m1");
        run.observe(&text(wrapped), "m1");
        assert_eq!(
            run.provider_error("m1", "Antigravity"),
            Some(refusal_error("Antigravity", wrapped))
        );

        // An answer that went on past it is no refusal.
        let mut run = LastTextRun::default();
        run.observe(&tool("t1"), "m1");
        run.observe(&text(NO_CAPACITY), "m1");
        run.observe(&tool("t2"), "m1");
        run.observe(&text("The retry went through; here is the result."), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), None);

        // Prose quoting it, after a tool call, is left as written.
        let mut run = LastTextRun::default();
        run.observe(&tool("t1"), "m1");
        run.observe(
            &text("The log says 'No capacity available for model gemini-4-neon-high on the server'."),
            "m1",
        );
        assert_eq!(run.provider_error("m1", "Antigravity"), None);
    }

    const FAULT: &str = "Ignoring admin settings: invalid admin settings: gateway URL \"http://100.64.0.7:7422\" uses plain http to a non-loopback host; use https";

    /// B129: agy's executor fault, as the whole tool-free reply, fails the
    /// turn; after a tool call, or in prose, it never does.
    #[test]
    fn a_bare_executor_fault_reply_is_a_provider_error() {
        let mut run = LastTextRun::default();
        run.observe(&text("failed to construct executor: "), "m1");
        run.observe(&text("plan model not specified"), "m1");
        let error = run.provider_error("m1", "Antigravity").expect("a bare executor fault");
        assert_eq!(error, "Antigravity could not run the turn: failed to construct executor: plan model not specified");
        assert!(zeron_proto::INVALID_ARGUMENT_PERMANENT.iter().any(|said| error.to_lowercase().contains(said)));

        let mut run = LastTextRun::default();
        run.observe(&tool("t1"), "m1");
        run.observe(&text("failed to construct executor: plan model not specified"), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), None);

        let mut run = LastTextRun::default();
        run.observe(&text("The log said failed to construct executor: plan model not specified, so I set one."), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), None);

        // As agy prints it live: behind its warning sign, with or without
        // the emoji variation selector.
        for said in [
            "\u{26a0} failed to construct executor: plan model not specified",
            "\u{26a0}\u{fe0f} Ignoring admin settings: invalid admin settings: gateway URL uses plain http",
        ] {
            let mut run = LastTextRun::default();
            run.observe(&text(said), "m1");
            assert_eq!(run.provider_error("m1", "Antigravity"), Some(format!("Antigravity could not run the turn: {said}")), "{said:?}");
            // ...and as the only reply after a stderr fault.
            assert!(run.stderr_executor_fault("m1", "Antigravity", Some(FAULT)).is_some(), "{said:?}");
        }
        for prose in [
            "\u{26a0} Note: failed to construct executor: plan model not specified",
            "\u{26a0} failed to construct executor: plan model not specified\nI will pick another model.",
        ] {
            let mut run = LastTextRun::default();
            run.observe(&text(prose), "m1");
            assert_eq!(run.provider_error("m1", "Antigravity"), None, "{prose:?}");
            assert_eq!(run.stderr_executor_fault("m1", "Antigravity", Some(FAULT)), None, "{prose:?}");
        }
        let mut run = LastTextRun::default();
        run.observe(&tool("t1"), "m1");
        run.observe(&text("\u{26a0} failed to construct executor: plan model not specified"), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), None, "a turn that acted");
    }

    /// B129: a tool-free turn with no reply, or only agy's warnings, while
    /// stderr said it dropped its admin settings, fails; a real answer or a
    /// turn that acted never does, and nothing on stderr fails nothing.
    #[test]
    fn a_silent_turn_after_a_stderr_executor_fault_fails() {
        // Nothing streamed into the message at all.
        let run = LastTextRun::default();
        let error = run.stderr_executor_fault("m1", "Antigravity", Some(FAULT)).expect("a silent turn");
        assert_eq!(error, format!("Antigravity could not run the turn: {FAULT}"));
        assert_eq!(run.stderr_executor_fault("m1", "Antigravity", None), None);
        assert_eq!(run.stderr_executor_fault("m1", "Antigravity", Some("  ")), None);

        // Thinking only, then nothing.
        let mut run = LastTextRun::default();
        run.observe(&AgentEvent::ReasoningDelta { text: "hm".into() }, "m1");
        assert!(run.stderr_executor_fault("m1", "Antigravity", Some(FAULT)).is_some());

        // Warnings only.
        let mut run = LastTextRun::default();
        run.observe(&text("Ignoring admin settings: invalid admin settings: x"), "m1");
        assert!(run.stderr_executor_fault("m1", "Antigravity", Some(FAULT)).is_some());

        // A real answer.
        let mut run = LastTextRun::default();
        run.observe(&text("Here is the summary you asked for."), "m1");
        assert_eq!(run.stderr_executor_fault("m1", "Antigravity", Some(FAULT)), None);

        // A turn that acted.
        let mut run = LastTextRun::default();
        run.observe(&tool("t1"), "m1");
        assert_eq!(run.stderr_executor_fault("m1", "Antigravity", Some(FAULT)), None);
    }

    #[test]
    fn stderr_fault_lines_are_read_under_any_log_prefix() {
        for line in [
            FAULT,
            "2026/12/11 10:00:00 WARN Ignoring admin settings: invalid admin settings: x",
            "E1211 failed to construct executor: plan model not specified",
            "invalid admin settings: gateway URL uses plain http",
        ] {
            assert!(is_stderr_executor_fault(line), "{line}");
        }
        for line in ["", "loaded admin settings", "plan model not specified", "starting executor"] {
            assert!(!is_stderr_executor_fault(line), "{line}");
        }
    }

    /// agy's request failure as seen live, the request id made up.
    const REQUEST_FAILED: &str = "\u{26a0} request failed (code 503): {\"error\":{\"message\":\"every target failed; last error: {\\\"type\\\":\\\"error\\\",\\\"error\\\":{\\\"type\\\":\\\"rate_limit_error\\\",\\\"message\\\":\\\"Error\\\"},\\\"request_id\\\":\\\"req_1\\\"}\",\"type\":\"overloaded_error\",\"code\":\"overloaded_error\"}}";

    #[test]
    fn a_request_failure_is_read_alone_after_tools_and_below_prose() {
        // The whole reply, with the line breaks agy puts around it.
        let mut run = LastTextRun::default();
        run.observe(&text("\n"), "m1");
        run.observe(&text(REQUEST_FAILED), "m1");
        run.observe(&text("\n"), "m1");
        let error = run.provider_error("m1", "Antigravity").unwrap();
        assert_eq!(error, refusal_error("Antigravity", REQUEST_FAILED));
        assert!(!zeron_proto::is_poisoned_session_error(&error));

        // After a tool call.
        let mut run = LastTextRun::default();
        run.observe(&text("Let me check."), "m1");
        run.observe(&tool("t1"), "m1");
        run.observe(&text(REQUEST_FAILED), "m1");
        assert_eq!(run.refusal("m1"), Some(REQUEST_FAILED));

        // On its own line below the agent's prose, however long that ran.
        let mut run = LastTextRun::default();
        run.observe(&text(&"Working through the plan. ".repeat(400)), "m1");
        run.observe(&text("\n"), "m1");
        run.observe(&text(&REQUEST_FAILED[..30]), "m1");
        run.observe(&text(&REQUEST_FAILED[30..]), "m1");
        run.observe(&text("\n"), "m1");
        assert_eq!(run.refusal("m1"), Some(REQUEST_FAILED));
    }

    /// R1/m4: agy_acp_server glues its failed request onto the prose it
    /// had streamed, with no line break, as its own delta. The turn fails
    /// on it whether the prose is the run's only line (a one-line reply
    /// after a tool call, which the line below other text never covered)
    /// or the last of several, as the engine's replay strips it
    /// ([`zeron_proto::split_trailing_provider_error`]).
    #[test]
    fn a_failed_request_glued_onto_prose_fails_the_turn_on_one_line_or_many() {
        const ROTATED: &str = "\u{26a0} request failed (code 502): Antigravity leased grant rotated on node.";
        let read = |deltas: &[&str], tools: bool| {
            let mut run = LastTextRun::default();
            if tools {
                run.observe(&text("Let me check."), "m1");
                run.observe(&tool("t1"), "m1");
            }
            for delta in deltas {
                run.observe(&text(delta), "m1");
            }
            run
        };
        let replay_said =
            |deltas: &[&str]| zeron_proto::split_trailing_provider_error(&deltas.concat()).map(|(_, said)| said.to_owned());
        for tools in [true, false] {
            for deltas in [
                // One line: the prose's delta, then agy's.
                &["Done.", ROTATED][..],
                &["Done.", ROTATED, "\n"][..],
                &["\n", "Done.", ROTATED, "\r\n", "\n"][..],
                &["I rebased on the ", "delta.", &ROTATED[..20], &ROTATED[20..]][..],
                &["完了しました。", ROTATED][..],
                &["Verdict: **APPROVE**", ROTATED][..],
                // Many lines: the last one's.
                &["I rebased.\n\nThen I checked the tests on the delta.", ROTATED][..],
                &["I rebased.\n", "Done.", ROTATED, "\n"][..],
                &["Look:\n```\ncode\n```\n", "All good.", ROTATED][..],
                // #46174 m1/m2: a closed typographic quote; a closer run on
                // a pictograph with its variation selector.
                &["I opened \u{201c}foo.rs\u{201d}", ROTATED][..],
                &["\u{300c}完了\u{300d}", ROTATED][..],
                &["**Done \u{2714}\u{fe0f}**", ROTATED][..],
                // #45977 m2: prose after a list item's closed fence.
                &["Steps:\n- ```bash\n  ls\n  ```\n", "- Done.", ROTATED][..],
            ] {
                let run = read(deltas, tools);
                assert_eq!(run.refusal("m1"), Some(ROTATED), "{deltas:?} {tools}");
                assert_eq!(replay_said(deltas).as_deref(), Some(ROTATED), "{deltas:?}");
                let error = run.provider_error("m1", "Antigravity").unwrap();
                assert_eq!(error, refusal_error("Antigravity", ROTATED), "{deltas:?}");
                assert!(!zeron_proto::is_poisoned_session_error(&error), "{error}");
            }
            // The agent's own words, on one line or many: an answer, as the
            // replay keeps them.
            for deltas in [
                &["It said: ", ROTATED][..],
                &["It said:", ROTATED][..],
                &["Agy wrote `", ROTATED, "`"][..],
                &["> Done.", ROTATED][..],
                &["- > Done.", ROTATED][..],
                &["[agy]", ROTATED][..],
                &["It said\u{ff1a}", ROTATED][..],
                &["Done.", ROTATED, "\nSo I retried."][..],
                &["The log:\n```\n", "Done.", ROTATED][..],
                &["Result:\n| status |", ROTATED, " |"][..],
                &["```bash", ROTATED][..],
                &["Done.\u{26a0} request failed (code 400): bad request"][..],
                // Step 3 P2-1: an open straight double quote before it.
                &["\"Done.", ROTATED][..],
                &["It said \"Done.", ROTATED][..],
                &["He said \"the file", ROTATED][..],
                &["| \"x |", ROTATED][..],
                &["Result:\n| build | Done.", ROTATED, " |"][..],
                // #46174 m1: a typographic quote left open before it, on
                // one line (R1) or the last of many.
                &["\u{201c}Done.", ROTATED, " x\u{201d}"][..],
                &["It said \u{201c}Done.", ROTATED, " x\u{201d} and stopped."][..],
                &["agy\u{306e}\u{51fa}\u{529b}\u{306f}\u{300c}完了", ROTATED, "\u{300d}\u{3067}\u{3059}\u{3002}"][..],
                &["Er sagte \u{201e}Fertig.", ROTATED, "\u{201c}"][..],
                &["Il a dit \u{ab} Fini.", ROTATED, " \u{bb}"][..],
                &["Look:\nIt said \u{2018}Done.", ROTATED, "\u{2019}"][..],
                // #46174 m2: agy's own sign in a closer run.
                &["\u{26a0}\u{fe0f}**", ROTATED][..],
                // #45977 m2: inside a fence a list item opens, its lines
                // indented, streamed whole or still streaming.
                &["Steps:\n- ```bash\n  Done.", ROTATED][..],
                &["Steps:\n- ```bash\n  Done.", ROTATED, "\n"][..],
                &["Steps:\n1. ~~~\n   Done.", ROTATED, "\n  ~~~"][..],
                &["Steps:\n- a\n  - ```\n    Done.", ROTATED, "\n"][..],
            ] {
                let run = read(deltas, tools);
                assert_eq!(run.refusal("m1"), None, "{deltas:?} {tools}");
                assert_eq!(run.provider_error("m1", "Antigravity"), None, "{deltas:?} {tools}");
                assert_eq!(replay_said(deltas), None, "{deltas:?}");
            }
        }
        // A one-line run past the run's cap is never read.
        let long = "x".repeat(RUN_CAP);
        let run = read(&[&long, ROTATED], true);
        assert_eq!(run.refusal("m1"), None);
        // The failure alone is still the whole run's reading, not a split.
        let run = read(&[ROTATED], true);
        assert_eq!(run.refusal("m1"), Some(ROTATED));
        // The next message's run starts over.
        let mut run = read(&["Done.", ROTATED], true);
        run.observe(&text("Fine now."), "m2");
        assert_eq!(run.refusal("m2"), None);
    }

    #[test]
    fn a_bare_error_on_the_last_line_of_its_own_fails_the_turn() {
        for said in [
            "Request contains an invalid argument.",
            "\u{26a0} Request contains an invalid argument.",
            "request contains an invalid argument",
            "No capacity available for model model-x on the server",
            "\u{26a0} No capacity available for model model-x on the server.",
            REQUEST_FAILED,
        ] {
            let mut run = LastTextRun::default();
            run.observe(&text("I updated the config and reran the build.\n"), "m1");
            run.observe(&text(said), "m1");
            assert_eq!(run.refusal("m1"), Some(said), "{said}");
            let mut run = LastTextRun::default();
            run.observe(&text("I updated the config.\n\n"), "m1");
            run.observe(&text(&format!("{said}\n\n")), "m1");
            assert_eq!(run.refusal("m1"), Some(said), "{said}");
        }
    }

    #[test]
    fn a_bare_error_the_agent_wrote_into_its_own_text_stays_an_answer() {
        for (lead, said, tail) in [
            // Same line, no break before it.
            ("It said: ", "Request contains an invalid argument.", ""),
            // Prose after it.
            ("Look:\n", "Request contains an invalid argument.", "\nSo I retried."),
            ("Look:\n", "Request contains an invalid argument.", " So I retried."),
            // In a code fence, open or closed.
            ("The log:\n```\n", "Request contains an invalid argument.", "\n```"),
            ("The log:\n```text\n", REQUEST_FAILED, "\n"),
            ("The log:\n~~~\n", "No capacity available for model model-x on the server", ""),
            // Quoted.
            ("It said:\n> ", "Request contains an invalid argument.", ""),
            ("It said:\n", "> \u{26a0} request failed (code 503): overloaded", ""),
            // Not one of the one-line shapes no agent writes as its own.
            ("Sorry:\n", "Agent execution error: could not find doneCh for checkpoint", ""),
            ("Status:\n", "The MCP server 'docs' failed to initialize: EOF. Fix the MCP server, or remove it from your configuration and start a new session, to continue.", ""),
            ("Status:\n", "request failed (code 503): overloaded", ""),
            ("Status:\n", "\u{26a0} request failed (code 400): bad request", ""),
            // Review 1 P2-1: Google's passing 404 and anything behind agy's
            // `Agent execution error:` are read as the whole reply only,
            // never on a line below prose (a tool's own 404 the agent
            // quotes, a wrapped error it reports).
            ("The bucket is gone:\n", "Requested entity was not found.", ""),
            ("The bucket is gone:\n", "\u{26a0} Requested entity was not found.", ""),
            ("It failed:\n", "Agent execution error: Request contains an invalid argument.", ""),
            ("It failed:\n", "Agent execution error: rpc error: code = InvalidArgument desc = Request contains an invalid argument.", ""),
            ("It failed:\n", "Agent execution error: No capacity available for model model-x on the server", ""),
            ("It failed:\n", "Agent execution error: \u{26a0} request failed (code 503): overloaded", ""),
        ] {
            let mut run = LastTextRun::default();
            run.observe(&text(lead), "m1");
            run.observe(&text(said), "m1");
            run.observe(&text(tail), "m1");
            assert_eq!(run.refusal("m1"), None, "{lead:?} {said:?} {tail:?}");
            assert_eq!(run.provider_error("m1", "Antigravity"), None, "{lead:?} {said:?} {tail:?}");
        }
        // A line past the cap, the error glued onto it.
        let mut run = LastTextRun::default();
        run.observe(&text("Intro\n"), "m1");
        run.observe(&text(&"x".repeat(LINE_CAP + 1)), "m1");
        run.observe(&text("Request contains an invalid argument."), "m1");
        assert_eq!(run.refusal("m1"), None);
        // The next message's run starts over: the last line is its own.
        let mut run = LastTextRun::default();
        run.observe(&text("Intro\nRequest contains an invalid argument."), "m1");
        run.observe(&text("Fine now."), "m2");
        assert_eq!(run.refusal("m2"), None);
        // A tool call after the prose starts a new run: the error alone in
        // it is the whole run's.
        let mut run = LastTextRun::default();
        run.observe(&text("```\nopen fence"), "m1");
        run.observe(&tool("t1"), "m1");
        run.observe(&text("Request contains an invalid argument."), "m1");
        assert_eq!(run.refusal("m1"), Some("Request contains an invalid argument."));
    }

    #[test]
    fn a_cut_initialize_context_fails_the_turn_as_a_passing_mcp_init_failure() {
        let said = format!("The MCP server 'acme-logs' failed to initialize: context canceled{FIX_IT}");
        let mut run = LastTextRun::default();
        run.observe(&text(&said), "m1");
        let error = run.provider_error("m1", "Antigravity").unwrap();
        assert_eq!(error, refusal_error("Antigravity", &said));
        assert!(zeron_proto::is_transient_mcp_init_error(&error));
        let signed = format!("\u{26a0} {said}");
        assert_eq!(refusal(&signed), Some(signed.as_str()));
    }

    /// The engine's optional-server skip reads every MCP start failure as
    /// a refusal; one for a cause no fresh process changes keeps words the
    /// hub never runs again.
    #[test]
    fn an_mcp_server_that_cannot_start_for_good_fails_the_turn_unretried() {
        for said in [
            format!("The MCP server 'docs' failed to initialize: Post \"http://localhost:7001/mcp\": 401 Unauthorized{FIX_IT}"),
            format!("The MCP server 'docs' failed to initialize: exec: \"docs-mcp\": executable file not found in $PATH{FIX_IT}"),
            "Agent execution error: MCP load failed for docs: no such file or directory".to_owned(),
        ] {
            assert_eq!(refusal(&said), Some(said.as_str()), "{said}");
            let mut run = LastTextRun::default();
            run.observe(&text(&said), "m1");
            assert_eq!(run.refusal("m1"), Some(said.as_str()));
            let error = run.provider_error("m1", "Antigravity").unwrap();
            assert_eq!(error, refusal_error("Antigravity", &said));
            assert!(!zeron_proto::is_transient_mcp_init_error(&error), "{error}");
            assert!(!zeron_proto::is_poisoned_session_error(&error), "{error}");
            assert!(!zeron_proto::is_agent_execution_error(&error), "{error}");
        }
        // After a tool call it is still the last run read, as B97's
        // passing failure is (agy's failure follows the calls it gave up
        // on).
        let said = format!("The MCP server 'docs' failed to initialize: 401 Unauthorized{FIX_IT}");
        let mut run = LastTextRun::default();
        run.observe(&text("Let me read the logs."), "m1");
        run.observe(&tool("t1"), "m1");
        run.observe(&text(&said), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), Some(refusal_error("Antigravity", &said)));
        // Prose around it in the same run stays the agent's.
        for said in [
            format!("The logs server is gone: The MCP server 'docs' failed to initialize: 401 Unauthorized{FIX_IT}"),
            format!("The MCP server 'docs' failed to initialize: 401 Unauthorized{FIX_IT} I'll go on without it."),
        ] {
            let mut run = LastTextRun::default();
            run.observe(&text(&said), "m1");
            assert_eq!(run.provider_error("m1", "Antigravity"), None, "{said}");
        }
    }

    /// Swallowed-error follow-up R2: a request failure at its longest on its
    /// own last line below prose, indented and closed by `\r\n`, is still
    /// read: the line's cap has room for what the readers trim.
    #[test]
    fn a_trailing_request_failure_at_its_cap_indented_with_a_carriage_return_is_read() {
        let head = "\u{26a0} request failed (code 503): ";
        let at_cap = format!("{head}{}", "x".repeat(zeron_proto::BARE_REQUEST_FAILED_CAP - head.len()));
        let mut run = LastTextRun::default();
        run.observe(&text("I reran the build.\r\n"), "m1");
        run.observe(&text(&format!("    {at_cap}\r\n")), "m1");
        assert_eq!(run.refusal("m1"), Some(at_cap.as_str()));
        // Still streaming, the `\r` not yet followed by its line break.
        let mut run = LastTextRun::default();
        run.observe(&text(&format!("I reran the build.\n\t{at_cap}\r")), "m1");
        assert_eq!(run.refusal("m1"), Some(at_cap.as_str()));
        // One byte past agy's cap is never one, however it is trimmed.
        let mut run = LastTextRun::default();
        run.observe(&text(&format!("I reran the build.\n  {at_cap}x\r\n")), "m1");
        assert_eq!(run.refusal("m1"), None);
    }

    /// Review 1 M2: a request failure at its longest, with the line breaks
    /// agy streams around it, still fits the run and is read whole; one
    /// byte longer is never one.
    #[test]
    fn a_request_failure_at_its_cap_with_line_breaks_is_still_read() {
        let head = "\u{26a0} request failed (code 503): ";
        let at_cap = format!("{head}{}", "x".repeat(zeron_proto::BARE_REQUEST_FAILED_CAP - head.len()));
        assert_eq!(at_cap.len(), zeron_proto::BARE_REQUEST_FAILED_CAP);
        let mut run = LastTextRun::default();
        run.observe(&text("\n\n"), "m1");
        run.observe(&text(&at_cap), "m1");
        run.observe(&text("\n  \n"), "m1");
        assert_eq!(run.refusal("m1"), Some(at_cap.as_str()));
        let past_cap = format!("{at_cap}x");
        let mut run = LastTextRun::default();
        run.observe(&text("\n"), "m1");
        run.observe(&text(&past_cap), "m1");
        run.observe(&text("\n"), "m1");
        assert_eq!(run.refusal("m1"), None);
    }

    /// #32234 Hit #2 (2026-12-19 17:08:07Z): agy_acp_server's own line and
    /// the CLI's cause behind it, as node.log kept them (account and token
    /// left out).
    const AGY_STEP_429: &str = "W1219 17:08:07.412093 48211 local_connection.py:526] System step error (HTTP 429): Agent execution terminated due to error. (agent executor error: Error 429, Message: Individual quota reached for gemini-4-neon-high. Resets in 1h13m47s., Status: RESOURCE_EXHAUSTED)";
    const AGY_RUN_FAILED_429: &str = r#"I1219 17:08:07.398112 48211 server.py:1904] harness stderr: Agent run failed: executor run failed: Error 429, Message: Individual quota reached for gemini-4-neon-high. Resets in 1h13m47s., Status: RESOURCE_EXHAUSTED, Details: [{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"QUOTA_EXHAUSTED","domain":"cloudcode-pa.googleapis.com","metadata":{"model":"gemini-4-neon-high","quotaResetDelay":"1h13m47s","quotaResetTimeStamp":"2026-12-19T18:21:55Z"}}]"#;
    /// Hit #1 (12:41:51Z): the same after the turn's tool calls, the CLI's
    /// cause relayed bare.
    const AGY_STEP_429_HIT1: &str = "W1219 12:41:51.020311 3317 local_connection.py:526] System step error (HTTP 429): Agent execution terminated due to error. (agent executor error: Error 429, Message: Resource has been exhausted (e.g. check quota)., Status: RESOURCE_EXHAUSTED)";
    const AGY_STEP_503: &str = "W1219 09:12:44.501230 3317 local_connection.py:526] System step error (HTTP 503): Agent execution terminated due to error. (agent executor error: Error 503, Message: The service is currently unavailable., Status: UNAVAILABLE)";

    fn reasoning(s: &str) -> AgentEvent {
        AgentEvent::ReasoningDelta { text: s.into() }
    }

    #[test]
    fn agys_terminal_provider_errors_on_stderr_are_read() {
        for line in [
            AGY_STEP_429,
            AGY_RUN_FAILED_429,
            AGY_STEP_429_HIT1,
            AGY_STEP_503,
            "W1219 09:12:44.501230 3317 local_connection.py:526] System step error (HTTP 500): Agent execution terminated due to error.",
            "W1219 09:12:44.501230 3317 local_connection.py:526] System step error (HTTP 502): Agent execution terminated due to error.",
            "W1219 09:12:44.501230 3317 /opt/agy/lib/local_connection.py:519] System step error (HTTP 403): Agent execution terminated due to error.",
            "harness stderr: Agent run failed: executor run failed: Error 503, Message: The service is currently unavailable., Status: UNAVAILABLE",
            "Agent run failed: executor run failed: Error 429, Message: Resource has been exhausted (e.g. check quota)., Status: RESOURCE_EXHAUSTED",
            "E1219 12:41:51.004000 9911 agent.go:212] Agent run failed: executor run failed: Error 500, Message: Internal error encountered., Status: INTERNAL",
            "I1219 12:41:51.004000 3317 server.py:1904] harness stderr: E1219 12:41:51.004000 9911 agent.go:212] Agent run failed: executor run failed: Error 429, Message: Resource has been exhausted (e.g. check quota)., Status: RESOURCE_EXHAUSTED",
        ] {
            assert!(is_stderr_turn_error(line), "{line}");
        }
    }

    #[test]
    fn passing_retries_tool_output_and_our_own_cancels_are_never_read() {
        for line in [
            // agy retries these itself: the turn goes on.
            "W1219 17:07:58.001100 48211 planner_generator.go:388] Encountered retryable api error. retrying in 4s: Error 429, Message: Resource has been exhausted (e.g. check quota)., Status: RESOURCE_EXHAUSTED",
            "I1219 17:07:58.001100 48211 server.py:1904] harness stderr: W1219 planner_generator.go:388] Encountered retryable api error. retrying in 4s",
            // The same words in a tool's output agy logged, or a member's
            // grep over node.log, never behind agy's own framing.
            "I1219 17:07:58.001100 48211 server.py:2210] tool output: local_connection.py:526] System step error (HTTP 429): Agent execution terminated due to error.",
            "node.log:1659364: W1219 local_connection.py:526] System step error (HTTP 429): Agent execution terminated due to error.",
            "System step error (HTTP 429): Agent execution terminated due to error.",
            "I1219 17:07:58.001100 48211 server.py:2210] System step error (HTTP 429): Agent execution terminated due to error.",
            "I1219 17:07:58.001100 48211 server.py:2210] bash: grep 'Agent run failed: executor run failed:' node.log",
            "$ grep 'harness stderr: Agent run failed: executor run failed:' node.log",
            // A status agy raises, or no failure at all.
            "W1219 17:07:58.001100 48211 local_connection.py:526] System step error (HTTP 404): Agent execution terminated due to error.",
            "W1219 17:07:58.001100 48211 local_connection.py:526] System step error (HTTP 4290): x",
            // Our own stop or a steer's preempt.
            "harness stderr: Agent run failed: executor run failed: context canceled",
            "Agent run failed: executor run failed: context cancelled",
            "harness stderr: Agent run failed: executor run failed:",
        ] {
            assert!(!is_stderr_turn_error(line), "{line}");
        }
    }

    /// The hub reads the turn's error as the limit it was: the status,
    /// Google's status and reason, the quota's reset, and the CLI's own
    /// `Error 429, Message: …` below the headline.
    #[test]
    fn a_silent_429_reads_as_the_quota_it_was() {
        let said = format!("{AGY_STEP_429}\n{AGY_RUN_FAILED_429}");
        let error = stderr_turn_error("Antigravity", &said);
        let headline = error.lines().next().unwrap();
        assert_eq!(
            headline,
            "Antigravity ended the turn on a provider error: HTTP 429 RESOURCE_EXHAUSTED (QUOTA_EXHAUSTED); quotaResetDelay: 1h13m47s; quotaResetTimeStamp: 2026-12-19T18:21:55Z"
        );
        // Word for word what the hub's
        // `antigravitys_stderr_provider_error_reads_as_the_limit_it_was`
        // reads (pill/crates/hub/src/grant_broker.rs).
        assert_eq!(
            error,
            format!(
                "{headline}\n{}\n(HTTP 429): Agent execution terminated due to error. (agent executor error: Error 429, Message: Individual quota reached for gemini-4-neon-high. Resets in 1h13m47s., Status: RESOURCE_EXHAUSTED)",
                AGY_RUN_FAILED_429.split_once("executor run failed: ").unwrap().1
            )
        );
        let below: Vec<&str> = error.lines().skip(1).collect();
        assert!(below[0].starts_with("Error 429, Message: Individual quota reached for gemini-4-neon-high. Resets in 1h13m47s., Status: RESOURCE_EXHAUSTED, Details: ["), "{error}");
        assert!(below[1].starts_with("(HTTP 429): Agent execution terminated due to error."), "{error}");
        assert!(!error.contains("local_connection.py") && !error.contains("harness stderr"), "{error}");
        // Never a cause no retry changes.
        let lower = error.to_lowercase();
        assert!(!zeron_proto::INVALID_ARGUMENT_PERMANENT.iter().any(|word| lower.contains(word)), "{error}");

        // agy's own line alone still names the status and the reset.
        let error = stderr_turn_error("Antigravity", AGY_STEP_429_HIT1);
        assert!(error.starts_with("Antigravity ended the turn on a provider error: HTTP 429 RESOURCE_EXHAUSTED\n"), "{error}");
        // The CLI's line alone gives the status from its `Error 429`.
        let error = stderr_turn_error("Antigravity", "harness stderr: Agent run failed: executor run failed: Error 503, Message: The service is currently unavailable., Status: UNAVAILABLE");
        assert!(error.starts_with("Antigravity ended the turn on a provider error: HTTP 503 UNAVAILABLE\n"), "{error}");
        let error = stderr_turn_error("Antigravity", AGY_STEP_503);
        assert!(error.starts_with("Antigravity ended the turn on a provider error: HTTP 503 UNAVAILABLE\n"), "{error}");
    }

    /// Step 3 P1-1: a run our cancel ended is never the turn's error,
    /// whatever its cause wraps the cancellation in, bare or relayed, with
    /// the CLI's own klog header or not.
    #[test]
    fn a_wrapped_cancellation_is_never_read() {
        for cause in [
            "MCP load failed for dia: context canceled",
            "MCP load failed for dia: Context Cancelled",
            r#"Post "https://cloudcode-pa.googleapis.com/v1internal:streamGenerateContent?alt=sse": context canceled"#,
            "rpc error: code = Canceled desc = context canceled",
            "rpc error: code = Canceled desc = grpc: the client connection is closing",
        ] {
            for line in [
                format!("Agent run failed: executor run failed: {cause}"),
                format!("harness stderr: Agent run failed: executor run failed: {cause}"),
                format!("I1219 17:08:07.398112 48211 server.py:1904] harness stderr: Agent run failed: executor run failed: {cause}"),
                format!("I1219 17:08:07.398112 48211 server.py:1904] harness stderr: E1219 17:08:07.398000 9911 agent.go:212] Agent run failed: executor run failed: {cause}"),
            ] {
                assert!(!is_stderr_turn_error(&line), "{line}");
                assert!(!stderr_turn_error_says_status(&line), "{line}");
            }
        }
        // A cause that only mentions cancelling, not a cancellation, still is.
        assert!(is_stderr_turn_error("Agent run failed: executor run failed: MCP load failed for dia: connection refused"));
    }

    /// #41939: the node's Cloud Code proxy answers a rotated or revoked
    /// lease `410` and a body cut short `408`; agy swallows both as it does
    /// a 429. Read, keeping the proxy's own `⚠ request failed (code 502|504)`
    /// on the headline; a `404` still is not.
    const PROXY_410: &str = "W1221 06:41:02.118220 3317 local_connection.py:526] System step error (HTTP 410): Agent execution terminated due to error. (agent executor error: Error 410, Message: \u{26a0} request failed (code 502): Antigravity leased grant rotated on node., Status: UNAVAILABLE)";
    const PROXY_410_CLI: &str = "I1221 06:41:02.101000 3317 server.py:1904] harness stderr: Agent run failed: executor run failed: Error 410, Message: \u{26a0} request failed (code 502): Antigravity leased grant rotated on node., Status: UNAVAILABLE";
    const PROXY_408: &str = "W1221 06:41:02.118220 3317 local_connection.py:526] System step error (HTTP 408): Agent execution terminated due to error. (agent executor error: Error 408, Message: \u{26a0} request failed (code 504): the request's body did not arrive in time., Status: DEADLINE_EXCEEDED)";

    #[test]
    fn the_node_proxys_410_and_408_are_read_with_their_passing_status() {
        for line in [PROXY_410, PROXY_410_CLI, PROXY_408, "W1221 06:41:02.118220 3317 local_connection.py:526] System step error (HTTP 410): Agent execution terminated due to error. (agent executor error: Error 410, Message: \u{26a0} request failed (code 502): Antigravity leased grant revoked on node., Status: UNAVAILABLE)"] {
            assert!(is_stderr_turn_error(line), "{line}");
            assert!(stderr_turn_error_says_status(line), "{line}");
        }
        assert!(!is_stderr_turn_error("W1221 06:41:02.118220 3317 local_connection.py:526] System step error (HTTP 404): Agent execution terminated due to error."));
        let error = stderr_turn_error("Antigravity", &format!("{PROXY_410_CLI}\n{PROXY_410}"));
        // Word for word what the hub's
        // `antigravitys_stderr_proxy_refusal_runs_again_unheld` reads
        // (pill/crates/hub/src/grant_broker.rs).
        assert_eq!(
            error,
            concat!(
                "Antigravity ended the turn on a provider error: HTTP 410 UNAVAILABLE \u{2014} \u{26a0} request failed (code 502): Antigravity leased grant rotated on node.\n",
                "Error 410, Message: \u{26a0} request failed (code 502): Antigravity leased grant rotated on node., Status: UNAVAILABLE\n",
                "(HTTP 410): Agent execution terminated due to error. (agent executor error: Error 410, Message: \u{26a0} request failed (code 502): Antigravity leased grant rotated on node., Status: UNAVAILABLE)",
            )
        );
        let error = stderr_turn_error("Antigravity", PROXY_408);
        assert_eq!(
            error.lines().next().unwrap(),
            "Antigravity ended the turn on a provider error: HTTP 408 DEADLINE_EXCEEDED \u{2014} \u{26a0} request failed (code 504): the request's body did not arrive in time."
        );
        // Google's own 429 carries no such words: its headline is as before.
        assert!(!stderr_turn_error("Antigravity", AGY_STEP_429).contains("\u{2014}"));
    }

    /// Step 3 P1-1: what names the HTTP status the provider failed with is
    /// read past a cancel of ours; the CLI's other causes are not.
    #[test]
    fn only_lines_naming_a_status_say_one() {
        for line in [AGY_STEP_429, AGY_RUN_FAILED_429, AGY_STEP_429_HIT1, AGY_STEP_503, "harness stderr: Agent run failed: executor run failed: Error 503, Message: The service is currently unavailable., Status: UNAVAILABLE"] {
            assert!(stderr_turn_error_says_status(line), "{line}");
        }
        for line in [
            "harness stderr: Agent run failed: executor run failed: MCP load failed for dia: connection refused",
            r#"harness stderr: Agent run failed: executor run failed: Post "https://cloudcode-pa.googleapis.com/v1internal:streamGenerateContent": read tcp 10.0.0.2:51234->142.250.1.95:443: read: connection reset by peer"#,
            "Agent run failed: executor run failed: Error 404, Message: Not found., Status: NOT_FOUND",
            "Agent run failed: executor run failed: Error 4290",
        ] {
            assert!(!stderr_turn_error_says_status(line), "{line}");
        }
    }

    /// Step 3 P2-1: a cause naming no status heads the error itself, so
    /// the hub reads it as what it was: an MCP start failure, a transient
    /// connection drop.
    #[test]
    fn a_cause_naming_no_status_heads_the_error() {
        // The cause as agy's Go SDK words it (`MCP_SDK_CAUSE_OPENS`).
        let error = stderr_turn_error("Antigravity", r#"harness stderr: Agent run failed: executor run failed: MCP load failed for dia: calling "initialize": dial tcp 127.0.0.1:9222: connect: connection refused"#);
        assert_eq!(error, r#"Antigravity ended the turn on a provider error: MCP load failed for dia: calling "initialize": dial tcp 127.0.0.1:9222: connect: connection refused"#, "said once");
        let failure = zeron_proto::mcp_init_failure_in_error(&error).expect("an MCP start failure");
        assert_eq!(failure.server, "dia");

        let cause = r#"Post "https://cloudcode-pa.googleapis.com/v1internal:streamGenerateContent?alt=sse": read tcp 10.0.0.2:51234->142.250.1.95:443: read: connection reset by peer"#;
        let error = stderr_turn_error("Antigravity", &format!("Agent run failed: executor run failed: {cause}"));
        assert_eq!(error, format!("Antigravity ended the turn on a provider error: {cause}"));

        // Past its bound the headline is cut on a char boundary, and the
        // whole cause follows below it.
        let long = format!(r#"MCP load failed for dia: calling "initialize": {}"#, "é".repeat(300));
        let error = stderr_turn_error("Antigravity", &format!("Agent run failed: executor run failed: {long}"));
        let (headline, below) = error.split_once('\n').expect("detail below");
        let said = headline.strip_prefix("Antigravity ended the turn on a provider error: ").unwrap();
        assert!(said.len() <= CAUSE_HEADLINE_MOST && long.starts_with(said), "{said}");
        assert_eq!(below, long);
        assert!(zeron_proto::mcp_init_failure_in_error(&error).is_some(), "{error}");

        // Two causes: the first heads, both follow.
        let said = "Agent run failed: executor run failed: unexpected EOF\nharness stderr: Agent run failed: executor run failed: stream closed";
        let error = stderr_turn_error("Antigravity", said);
        assert_eq!(error, "Antigravity ended the turn on a provider error: unexpected EOF\nunexpected EOF\nstream closed");
        // A status still heads as before.
        let error = stderr_turn_error("Antigravity", AGY_RUN_FAILED_429);
        assert!(error.starts_with("Antigravity ended the turn on a provider error: HTTP 429 RESOURCE_EXHAUSTED"), "{error}");
    }

    /// Hit #2: nothing (or only thinking, or only agy's warnings) answered
    /// the prompt.
    #[test]
    fn a_turn_that_settled_with_no_reply_fails_on_its_stderr_error() {
        let run = LastTextRun::default();
        assert!(run.stderr_turn_error("m1", "Antigravity", Some(AGY_STEP_429)).is_some(), "nothing streamed");
        let mut run = LastTextRun::default();
        run.observe(&reasoning("Thinking it over."), "m1");
        assert!(run.stderr_turn_error("m1", "Antigravity", Some(AGY_STEP_429)).is_some(), "thinking only");
        let mut run = LastTextRun::default();
        run.observe(&text("  \n"), "m1");
        assert!(run.stderr_turn_error("m1", "Antigravity", Some(AGY_STEP_429)).is_some(), "blank");
        // No stderr error: the turn stands.
        let run = LastTextRun::default();
        assert_eq!(run.stderr_turn_error("m1", "Antigravity", None), None);
        assert_eq!(run.stderr_turn_error("m1", "Antigravity", Some(" \n ")), None);
    }

    /// Hit #1: the agent acted, then the run ended on the limit with no
    /// reply after its tool calls, whatever it said before them.
    #[test]
    fn a_turn_that_acted_then_went_silent_fails_on_its_stderr_error() {
        let mut run = LastTextRun::default();
        run.observe(&text("Let me look at the site."), "m1");
        run.observe(&tool("t1"), "m1");
        assert!(run.unanswered("m1"));
        let error = run.stderr_turn_error("m1", "Antigravity", Some(AGY_STEP_429_HIT1)).expect("no reply after the tool call");
        assert!(error.contains("HTTP 429"), "{error}");
    }

    /// A reply of the agent's own after its last action stands, whatever
    /// stderr said: agy recovered, or the line was not this turn's end.
    #[test]
    fn a_turn_that_answered_after_its_last_action_stands() {
        let mut run = LastTextRun::default();
        run.observe(&tool("t1"), "m1");
        run.observe(&text("Here is what I found."), "m1");
        assert!(!run.unanswered("m1"));
        assert_eq!(run.stderr_turn_error("m1", "Antigravity", Some(AGY_STEP_429)), None);
        let mut run = LastTextRun::default();
        run.observe(&text(&"a long answer ".repeat(400)), "m1");
        assert_eq!(run.stderr_turn_error("m1", "Antigravity", Some(AGY_STEP_429)), None, "a reply past the run's cap");
        // A new message (the next turn) is read on its own.
        run.observe(&reasoning("hm"), "m2");
        assert!(run.unanswered("m2"));
    }

    /// Review 1 M2: Google's invalid-argument and file-decode sentences on
    /// the last line below prose fail the turn only unindented, as
    /// agy_acp_server streams them; indented (a list item's continuation,
    /// an indented code block, a tab, its warning sign indented) they are
    /// the agent's own text, completed or still streaming.
    #[test]
    fn an_indented_trailing_sentence_stays_the_agents_answer() {
        const INVALID: &str = "Request contains an invalid argument.";
        for said in [INVALID, MEDIA_DECODE, DECODE] {
            for (lead, indent) in [
                ("I opened the screenshots.\n", " "),
                ("- Gemini said:\n", "   "),
                ("The log:\n\n", "    "),
                ("The log:\n", "\t"),
                ("It said:\n", "  \u{26a0} "),
            ] {
                for tail in ["\n", "\r\n", ""] {
                    let mut run = LastTextRun::default();
                    run.observe(&text(lead), "m1");
                    run.observe(&text(&format!("{indent}{said}{tail}")), "m1");
                    assert_eq!(run.refusal("m1"), None, "{lead:?} {indent:?} {said:?} {tail:?}");
                    assert_eq!(run.provider_error("m1", "Antigravity"), None, "{lead:?} {indent:?} {said:?} {tail:?}");
                }
            }
            // Unindented, with `\r\n` or trailing spaces, still completed
            // or streaming, it is agy's refusal.
            for tail in ["\n", "\r\n", "  \n", "", "\r", "  "] {
                let mut run = LastTextRun::default();
                run.observe(&text("I opened the screenshots.\n"), "m1");
                run.observe(&text(&format!("{said}{tail}")), "m1");
                assert_eq!(run.refusal("m1"), Some(said), "{said:?} {tail:?}");
                let error = run.provider_error("m1", "Antigravity").expect("a refusal");
                assert_eq!(error, refusal_error("Antigravity", said));
            }
        }
        // agy's request failure and capacity error still read indented.
        for said in [NO_CAPACITY, "\u{26a0} request failed (code 503): overloaded"] {
            for tail in ["\n", ""] {
                let mut run = LastTextRun::default();
                run.observe(&text("I reran the build.\n"), "m1");
                run.observe(&text(&format!("    {said}{tail}")), "m1");
                assert_eq!(run.refusal("m1"), Some(said), "{said:?} {tail:?}");
            }
        }
    }

    /// agy's lost connection is read off the start of the reply however long
    /// its stderr dump and however it was cut into pieces, ahead of any
    /// refusal the dump ends on; never after a tool call, below other words,
    /// or carried into the next message or run.
    #[test]
    fn a_lost_connection_is_read_past_the_runs_cap() {
        const LOST: &str = "Agent connection was lost and could not be re-established: Failed to rebuild agent: Harness process exited with code -15.";
        let line = "E1226 server.go:12] open /tmp/é: permission denied: context canceled\n";
        let expected = Some(refusal_error("Antigravity", LOST));
        for dump in [String::new(), line.to_owned(), line.repeat(100), format!("{}{NO_CAPACITY}", line.repeat(100))] {
            let whole = format!("{LOST}\nHarness stderr:\n{dump}");
            for size in [1, 7, 150, RUN_CAP, usize::MAX] {
                let mut run = LastTextRun::default();
                let mut rest = whole.as_str();
                while !rest.is_empty() {
                    let mut at = size.min(rest.len());
                    while !rest.is_char_boundary(at) {
                        at += 1;
                    }
                    run.observe(&text(&rest[..at]), "m1");
                    rest = &rest[at..];
                }
                assert_eq!(run.provider_error("m1", "Antigravity"), expected, "{size} {}", dump.len());
                assert_eq!(run.provider_error("m2", "Antigravity"), None);
                // The next message is read on its own.
                run.observe(&text(&"fine ".repeat(RUN_CAP)), "m2");
                assert_eq!(run.provider_error("m2", "Antigravity"), None);
            }
        }
        let whole = format!("{LOST}\nHarness stderr:\n{}", line.repeat(100));
        let mut run = LastTextRun::default();
        run.observe(&tool("t1"), "m1");
        run.observe(&text(&whole), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), None, "after a tool call");
        let mut run = LastTextRun::default();
        run.observe(&text("It printed:\n"), "m1");
        run.observe(&text(&whole), "m1");
        assert_eq!(run.provider_error("m1", "Antigravity"), None, "below other words");
    }
}
