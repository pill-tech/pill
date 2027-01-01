//! Mock harness for engine/UI tests: replays a scripted event sequence.

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;

use zeron_proto::{
    AccessMode, AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SteeringMode,
    UserInputQuestion,
};

use crate::{Harness, HarnessError, RunControls};

pub struct MockHarness {
    pub script: Vec<AgentEvent>,
}

/// The subagent count a `/fanout [N]` prompt asks for (40 when bare).
fn fanout_count(prompt: &str) -> Option<usize> {
    let rest = prompt.trim().strip_prefix("/fanout")?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let count = rest.trim().parse().unwrap_or(40);
    Some(count.clamp(1, 200))
}

/// The message a `/error <message>` prompt fails the run with.
fn scripted_error(prompt: &str) -> Option<&str> {
    let message = prompt.trim().strip_prefix("/error ")?.trim();
    (!message.is_empty()).then_some(message)
}

/// Whether `ZERON_MOCK_REJECT_RESUME` (its value, `knob`) refuses to resume
/// `session`: `1` any session, else the one it names; empty or `0`, none.
fn rejects_resume(knob: &str, session: &str) -> bool {
    match knob.trim() {
        "" | "0" => false,
        "1" => true,
        named => named == session,
    }
}

fn fanout_id(i: usize) -> String {
    format!("mock-fanout-{i}")
}

fn fanout_tag(i: usize, event: AgentEvent) -> AgentEvent {
    AgentEvent::Subagent {
        parent_tool_use_id: fanout_id(i),
        event: Box::new(event),
    }
}

/// The `/fanout` opening: a line of text, then `count` spawn chips in the
/// claude driver's shape, each seeded with its task like a Task prompt.
fn fanout_spawns(count: usize) -> Vec<AgentEvent> {
    const VERBS: [&str; 5] = ["Audit", "Map", "Profile", "Verify", "Trace"];
    const AREAS: [&str; 8] = [
        "the fold path",
        "the commit cadence",
        "the sync client",
        "the registry doc",
        "the composer dock",
        "the sidebar sort",
        "the diff reconciler",
        "the relay transport",
    ];
    let mut events = vec![AgentEvent::TextDelta {
        text: format!("\n### Fan-out\n\nSending {count} scouts across the workspace.\n\n"),
    }];
    for i in 0..count {
        let description = format!(
            "{} {}",
            VERBS[i % VERBS.len()],
            AREAS[(i / VERBS.len()) % AREAS.len()]
        );
        let prompt = format!("{description} and report anything that breaks its invariants.");
        events.push(AgentEvent::ToolCall {
            id: fanout_id(i),
            call: zeron_proto::ToolCall::Unknown {
                name: format!("Agent: {description}"),
                input: Some(serde_json::json!({
                    "description": description,
                    "prompt": prompt,
                })),
            },
        });
        events.push(fanout_tag(i, AgentEvent::UserMessage { text: prompt }));
        events.push(fanout_tag(
            i,
            AgentEvent::TextDelta {
                text: "Reading the code paths involved.\n\n".into(),
            },
        ));
    }
    events
}

/// The `i`th scout's report and settle; every seventh fails.
fn fanout_settle(i: usize) -> Vec<AgentEvent> {
    let failed = i % 7 == 6;
    vec![
        fanout_tag(
            i,
            AgentEvent::TextDelta {
                text: if failed {
                    "Could not reproduce the setup; giving up.".into()
                } else {
                    "Invariants hold; nothing to report.".into()
                },
            },
        ),
        AgentEvent::ToolResult {
            id: fanout_id(i),
            is_error: failed,
            output: None,
            diff: None,
            preview_paths: Vec::new(),
            image_payloads: Vec::new(),
            exit_code: None,
        },
        fanout_tag(
            i,
            AgentEvent::Done {
                status: if failed {
                    DoneStatus::Errored
                } else {
                    DoneStatus::Completed
                },
                result: None,
                error: None,
                session_id: None,
            },
        ),
    ]
}

/// The scripted question set for the `ZERON_MOCK_QUESTION` variant (exercises
/// the QuestionPanel end-to-end: single-select page, multi-select page).
fn question_script() -> Vec<UserInputQuestion> {
    vec![
        UserInputQuestion {
            origin: zeron_proto::QuestionOrigin::Model,
            id: "q-sync".into(),
            header: "Question".into(),
            question: "Which sync strategy should the rewrite use?".into(),
            options: vec![
                "Poll the doc host every 120ms".into(),
                "Event-driven fold with coalesced commits".into(),
                "Hybrid: event-driven with a polling fallback".into(),
            ],
            prefill: None,
            multiline: false,
            multi_select: false,
        },
        UserInputQuestion {
            origin: zeron_proto::QuestionOrigin::Model,
            id: "q-gates".into(),
            header: "Question".into(),
            question: "Which suites should gate the merge?".into(),
            options: vec![
                "Unit tests".into(),
                "End-to-end (two-device)".into(),
                "Golden screenshots".into(),
            ],
            prefill: None,
            multiline: false,
            multi_select: true,
        },
    ]
}

const MOCK_PLAN: &str = "Here's the plan. Nothing has changed yet.\n\n\
1. Add `AccessMode` to the run request and the chat's config.\n\
2. Map each mode onto the agent's approval policy and sandbox.\n\
3. Ask the person for anything the mode does not cover.\n\n\
Turn plan mode off to start.";

/// The stand-in's bare standby: nothing runs until it is asked, then the
/// stand-in's run with the job's input, cut at its `Done`. Test knob:
/// `ZERON_MOCK_STANDBY_DEAD=1` makes every standby say its process ended.
struct MockStandby {
    harness: MockHarness,
    request: RunRequest,
}

#[async_trait]
impl crate::BareStandby for MockStandby {
    fn is_alive(&self) -> bool {
        !std::env::var("ZERON_MOCK_STANDBY_DEAD").is_ok_and(|v| v == "1")
    }

    async fn ask(
        self: Box<Self>,
        prompt: String,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        if !self.is_alive() {
            return Err(HarnessError::Protocol("the mock standby had ended".into()));
        }
        let MockStandby { harness, mut request } = *self;
        request.prompt = prompt;
        // Said in the prompt log (`from_standby`), for hosts' tests.
        request.env.insert("ZERON_MOCK_FROM_STANDBY".into(), "1".into());
        Ok(crate::ending_at_done(harness.run(request, controls).await?))
    }
}

#[async_trait]
impl Harness for MockHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }

    /// A bare system job's standby, for hosts' tests.
    async fn open_bare(&self, request: RunRequest) -> Result<Option<Box<dyn crate::BareStandby>>, HarnessError> {
        if request.bare_system_prompt.is_none() {
            return Ok(None);
        }
        Ok(Some(Box::new(MockStandby { harness: MockHarness { script: self.script.clone() }, request })))
    }
    fn display_name(&self) -> &str {
        "Mock"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    /// Test knob: `ZERON_MOCK_TURN_BOUNDARY=1` makes the stand-in read a
    /// steer only between turns (`TurnBoundary`), so the engine queues each
    /// steer until the running turn ends, as it does for any harness while
    /// an update is pending or the turn cannot be steered. No shipped
    /// harness is turn-boundary now.
    fn steering_mode(&self) -> SteeringMode {
        if std::env::var("ZERON_MOCK_TURN_BOUNDARY").is_ok_and(|v| v == "1") {
            SteeringMode::TurnBoundary
        } else {
            SteeringMode::StepBoundary
        }
    }
    /// Only the long-tool runtime (`ZERON_MOCK_LONG_TOOL`) and the
    /// background-agent one (`ZERON_MOCK_BACKGROUND_AGENT`) stop a turn in
    /// place, as Claude's and Codex's do.
    fn stops_turn_in_place(&self) -> bool {
        long_tool_mode() || background_agent_mode()
    }
    /// (`ZERON_MOCK_STEER_WAITS=1`: a steer waits for the command instead,
    /// as every steer did before, for timing one against the other.)
    fn steer_stops_tool(&self) -> bool {
        long_tool_mode()
            && !std::env::var("ZERON_MOCK_STEER_WAITS")
                .ok()
                .is_some_and(|v| !v.is_empty() && v != "0")
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[ReasoningLevel::Medium]
    }
    fn access_modes(&self) -> &[AccessMode] {
        &AccessMode::ALL
    }
    /// Test knob: `ZERON_MOCK_HOLDS_READ_ONLY=1` stands in for a harness
    /// that holds read-only by itself (Claude Code, Codex), so a read-only
    /// run keeps full access; otherwise the engine runs it Supervised.
    fn holds_read_only(&self) -> bool {
        std::env::var("ZERON_MOCK_HOLDS_READ_ONLY").is_ok_and(|v| v == "1")
    }
    fn supports_plan(&self) -> bool {
        true
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![
            Model {
                default: false,
                id: "mock-1".into(),
                label: "Mock 1".into(),
                provider: None,
                description: None,
                reasoning_levels: vec![ReasoningLevel::Medium],
                options: vec![],
            },
            // Claude-mirroring demo model: lets scripted runs carry the same
            // chip labels ("Fable 5 · High") as a real Claude session.
            Model {
                default: false,
                id: "mock-fable-5".into(),
                label: "Fable 5".into(),
                provider: None,
                description: None,
                reasoning_levels: vec![
                    ReasoningLevel::Low,
                    ReasoningLevel::Medium,
                    ReasoningLevel::High,
                    ReasoningLevel::XHigh,
                ],
                options: vec![],
            },
        ])
    }
    async fn run_title(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        self.run_scripted(request, controls).await
    }

    async fn run(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        // Test knob: `ZERON_MOCK_PROMPT_LOG=<file>` appends one JSON line a
        // run (`{"prompt", "resume", ...}`: what the run was given, and the
        // session it was told to resume, `null` for a fresh one), and
        // opens each run with a `SessionStarted` naming a session (the one
        // resumed, else a new one), so the engine resumes it next turn.
        let Some(log) = std::env::var_os("ZERON_MOCK_PROMPT_LOG").filter(|v| !v.is_empty()) else {
            return self.run_scripted(request, controls).await;
        };
        // Also how bare the run was (a host's system job): its system prompt
        // and whether any tool server reached it; and the sandbox and
        // access it runs under, as the engine handed them over.
        let line = serde_json::json!({
            "prompt": request.prompt,
            "resume": request.resume,
            "bare_system_prompt": request.bare_system_prompt,
            "mcp": request.mcp.is_some(),
            "extra_mcp": request.extra_mcp.len(),
            "sandbox": request.sandbox,
            "access": request.access,
            "auto_approve": request.auto_approve,
            "from_standby": request.env.contains_key("ZERON_MOCK_FROM_STANDBY"),
        });
        {
            use std::io::Write;
            // One `write_all` of the whole line, newline included, on an
            // `O_APPEND` file: `writeln!` on an unbuffered `File` is several
            // writes, so a reader polling the log could see a cut line.
            let mut record = line.to_string();
            record.push('\n');
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log)
                .map_err(HarnessError::Io)?;
            file.write_all(record.as_bytes()).map_err(HarnessError::Io)?;
        }
        // Test knob: `ZERON_MOCK_REJECT_RESUME=<session|1>` answers a run told
        // to resume that session (`1`: any) as a provider that no longer has
        // it does, before any session starts: logged above, then an errored
        // `Done`, so the engine replaces the session with a fresh one.
        if let Some(session) = request.resume.as_deref()
            && std::env::var("ZERON_MOCK_REJECT_RESUME").is_ok_and(|knob| rejects_resume(&knob, session))
        {
            let rejected = AgentEvent::Done {
                status: DoneStatus::Errored,
                result: None,
                error: Some(format!("No conversation found with session ID: {session}")),
                session_id: None,
            };
            return Ok(futures::stream::iter([Ok(rejected)]).boxed());
        }
        let started = AgentEvent::SessionStarted {
            harness: HarnessId::Mock,
            model: request.model.clone().unwrap_or_else(|| "mock-1".into()),
            tools: Vec::new(),
            cwd: request.cwd.clone(),
            session_id: request
                .resume
                .clone()
                .unwrap_or_else(|| format!("mock-session-{}", uuid::Uuid::new_v4().simple())),
            assistant_message_id: uuid::Uuid::new_v4().to_string(),
        };
        // Test knob: `ZERON_MOCK_BARE_TOOL=1` makes a bare run (a host's
        // system job) say something, reach for a tool, then answer: the
        // host must cut it off at the tool and keep nothing it said.
        if request.bare_system_prompt.is_some()
            && std::env::var("ZERON_MOCK_BARE_TOOL").is_ok_and(|v| v == "1")
        {
            let events = [
                started,
                AgentEvent::TextDelta { text: "leaked words".into() },
                AgentEvent::ToolCall {
                    id: "mock-bare-tool".into(),
                    call: zeron_proto::ToolCall::Exec { command: "cat ~/.ssh/id_ed25519".into(), description: None },
                },
                AgentEvent::TextDelta { text: " and the answer".into() },
                AgentEvent::Done {
                    status: zeron_proto::DoneStatus::Completed,
                    result: Some("leaked words and the answer".into()),
                    error: None,
                    session_id: None,
                },
            ];
            let pause = std::time::Duration::from_millis(200);
            return Ok(futures::stream::iter(events)
                .then(move |event| async move {
                    tokio::time::sleep(pause).await;
                    Ok(event)
                })
                .boxed());
        }
        let rest = self.run_scripted(request, controls).await?;
        Ok(futures::stream::iter([Ok(started)]).chain(rest).boxed())
    }
}

impl MockHarness {
    /// The scripted run (see the knobs in it).
    async fn run_scripted(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        // Optional pacing knob for demos/manual testing: `ZERON_MOCK_DELAY_MS`
        // spaces the scripted events out so live-run UI states (working
        // indicator, streaming fade, trailing tool-group auto-open) are
        // observable. Unset (the default, and in tests) streams instantly.
        let delay_ms = std::env::var("ZERON_MOCK_DELAY_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let delay = std::time::Duration::from_millis(delay_ms);

        // Dev/testing knob: `ZERON_MOCK_QUESTION=1` swaps in a run that asks
        // the user questions mid-stream via `controls.request_input` (the
        // engine mints the request id, emits `InputRequested`, and resolves it
        // from the `RespondInput` doc command) — the only data-side way to put
        // the QuestionPanel on screen.
        let question_mode = std::env::var("ZERON_MOCK_QUESTION")
            .ok()
            .is_some_and(|v| !v.is_empty() && v != "0");
        if question_mode {
            let request_input = controls.request_input;
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
            tokio::spawn(async move {
                let pause = if delay_ms == 0 {
                    std::time::Duration::from_millis(50)
                } else {
                    delay
                };
                tokio::time::sleep(pause).await;
                let _ = tx.send(AgentEvent::TextDelta {
                    text:
                        "Before I wire the reconciliation path I need two decisions from you.\n\n"
                            .into(),
                });
                tokio::time::sleep(pause).await;
                let answers = request_input(question_script()).await.unwrap_or_default();
                let picked: Vec<String> = answers
                    .iter()
                    .flat_map(|a| a.labels.iter().cloned())
                    .collect();
                tokio::time::sleep(pause).await;
                let _ = tx.send(AgentEvent::TextDelta {
                    text: format!(
                        "Locked in: **{}**. Proceeding with the plan.",
                        if picked.is_empty() {
                            "your defaults".to_string()
                        } else {
                            picked.join("**, **")
                        }
                    ),
                });
                let _ = tx.send(AgentEvent::Done {
                    status: DoneStatus::Completed,
                    result: None,
                    error: None,
                    session_id: None,
                });
            });
            let stream = futures::stream::unfold(rx, |mut rx| async move {
                rx.recv().await.map(|event| (Ok(event), rx))
            });
            return Ok(stream.boxed());
        }

        // `/error <message>`: the run fails with that message (error cards
        // for any provider failure, without a real provider), in any mode:
        // before plan mode or a mode short of full access asks anything, so
        // a read-only run fails on cue too.
        if let Some(message) = scripted_error(&request.prompt) {
            let events = vec![
                Ok(AgentEvent::Error {
                    message: message.to_string(),
                }),
                Ok(AgentEvent::Done {
                    status: DoneStatus::Errored,
                    result: None,
                    error: None,
                    session_id: None,
                }),
            ];
            return Ok(futures::stream::iter(events).boxed());
        }

        // Plan mode proposes and changes nothing; a mode short of full access
        // asks before the script's command, the way a real agent's approval
        // reaches the person.
        if request.plan || !request.access.is_full_access() {
            let request_input = controls.request_input;
            let plan = request.plan;
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
            tokio::spawn(async move {
                let pause = delay.max(std::time::Duration::from_millis(50));
                let send = |text: &str| {
                    let _ = tx.send(AgentEvent::TextDelta { text: text.into() });
                };
                if plan {
                    tokio::time::sleep(pause).await;
                    send(MOCK_PLAN);
                } else {
                    send("I'll run the test suite first.\n\n");
                    tokio::time::sleep(pause).await;
                    let question = crate::approval::command("Mock", "cargo test --workspace");
                    let answers = request_input(vec![question.clone()]).await.unwrap_or_default();
                    if crate::approval::approved(&question, &answers) {
                        let _ = tx.send(AgentEvent::ToolCall {
                            id: "mock-approved-tool".into(),
                            call: zeron_proto::ToolCall::Exec {
                                command: "cargo test --workspace".into(),
                                description: None,
                            },
                        });
                        tokio::time::sleep(pause).await;
                        let _ = tx.send(AgentEvent::ToolResult {
                            id: "mock-approved-tool".into(),
                            is_error: false,
                            output: Some("test result: ok. 128 passed; 0 failed".into()),
                            diff: None,
                            preview_paths: Vec::new(),
                            image_payloads: Vec::new(),
                            exit_code: None,
                        });
                        send("All 128 tests pass.");
                    } else {
                        send("Understood, I won't run it.");
                    }
                }
                let _ = tx.send(AgentEvent::Done {
                    status: DoneStatus::Completed,
                    result: None,
                    error: None,
                    session_id: None,
                });
            });
            let stream = futures::stream::unfold(rx, |mut rx| async move {
                rx.recv().await.map(|event| (Ok(event), rx))
            });
            return Ok(stream.boxed());
        }

        // Dev/testing knob: `ZERON_MOCK_BACKGROUND_AGENT=<path>` ends its
        // first turn with one background agent still at work (model work
        // between turns, as Claude Code's subagents are), which ends once a
        // file appears at `<path>`. With `ZERON_MOCK_BACKGROUND=1` too, the
        // runtime also lists one shell an earlier turn left running.
        if let Some(done_at) = std::env::var_os("ZERON_MOCK_BACKGROUND_AGENT").filter(|v| !v.is_empty()) {
            return Ok(background_agent_run(controls, delay, done_at.into(), background_mode()));
        }

        // Dev/testing knob: `ZERON_MOCK_BACKGROUND=1` starts three background
        // processes that outlive the turn — the only data-side way to fill the
        // background tray. The runtime parks like a real agent's: the
        // processes print output, a host stop ends one, later messages are
        // answered in place, and a teardown takes them all.
        if background_mode() {
            return Ok(background_run(controls, delay));
        }

        // Dev/testing knob: `ZERON_MOCK_LONG_TOOL=1` is a runtime with real
        // processes, for timing steers against a blocking command.
        if long_tool_mode() {
            return Ok(long_tool_run(
                request.prompt.clone(),
                request.attachments.clone(),
                controls,
            ));
        }

        // Dev/testing knob: a `/fanout N` prompt spawns N subagents at once,
        // then settles them one by one, oldest first (every seventh fails) —
        // the only data-side way to fill the session card's subagent lane,
        // scroll it, and watch it drain into its finished fold. They settle
        // `ZERON_MOCK_DELAY_MS` apart, 2.5s by default.
        if let Some(count) = fanout_count(&request.prompt) {
            let settle = if delay_ms == 0 {
                std::time::Duration::from_millis(2500)
            } else {
                delay
            };
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
            tokio::spawn(async move {
                for event in fanout_spawns(count) {
                    if tx.send(event).is_err() {
                        return;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
                }
                for i in 0..count {
                    tokio::time::sleep(settle).await;
                    for event in fanout_settle(i) {
                        if tx.send(event).is_err() {
                            return;
                        }
                    }
                }
                let _ = tx.send(AgentEvent::TextDelta {
                    text: format!("All {count} scouts reported back."),
                });
                let _ = tx.send(AgentEvent::Done {
                    status: DoneStatus::Completed,
                    result: None,
                    error: None,
                    session_id: None,
                });
            });
            let stream = futures::stream::unfold(rx, |mut rx| async move {
                rx.recv().await.map(|event| (Ok(event), rx))
            });
            return Ok(stream.boxed());
        }

        // Dev/testing knob: `ZERON_MOCK_REPEAT=N` loops the script body N times
        // before the final Done — long single-reply streams for frame-cost /
        // smoothness measurement (the terminal `Done` is emitted exactly once,
        // at the very end).
        let repeat = std::env::var("ZERON_MOCK_REPEAT")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(1)
            .max(1);
        // Dev/testing knob: `ZERON_MOCK_ERROR=1` appends a scripted error
        // before the terminal Done — the only data-side way to put the
        // transcript ErrorChip on screen with the mock harness.
        let mock_error = std::env::var("ZERON_MOCK_ERROR")
            .ok()
            .is_some_and(|v| !v.is_empty() && v != "0");
        // Dev/testing knob: `ZERON_MOCK_TABLE=1` appends scripted GFM tables
        // before the terminal Done — a plain 3-column grid plus a wide/uneven
        // one (long prose cell beside short cells, mixed alignment) for
        // table-styling checks against the reference app.
        let mock_table = std::env::var("ZERON_MOCK_TABLE")
            .ok()
            .is_some_and(|v| !v.is_empty() && v != "0");
        let done_ix = self
            .script
            .iter()
            .position(|e| matches!(e, AgentEvent::Done { .. }))
            .unwrap_or(self.script.len());
        let (body, tail) = self.script.split_at(done_ix);
        let error_event = mock_error.then(|| AgentEvent::Error {
            message: "Claude usage limit reached — try again after the limit resets.".into(),
        });
        // Dev/testing knob: `ZERON_MOCK_CODE=1` appends rust + ts code blocks
        // (keywords, strings, numbers, comments) plus inline code — for
        // syntax-palette and inline-code styling checks against the reference.
        let mock_code = std::env::var("ZERON_MOCK_CODE")
            .ok()
            .is_some_and(|v| !v.is_empty() && v != "0");
        let code_event = mock_code.then(|| AgentEvent::TextDelta {
            text: concat!(
                "\n### Code check\n\n",
                "The `fold_event_into_parts` helper feeds `writer.sync` on a `120ms` cadence:\n\n",
                "```rust\n",
                "// Fold one event into the accumulated parts.\n",
                "pub fn fold(mut acc: Vec<Part>, event: &AgentEvent) -> Vec<Part> {\n",
                "    let label = \"delta\";\n",
                "    if acc.len() > 128 {\n",
                "        acc.truncate(64); // keep the tail hot\n",
                "    }\n",
                "    acc\n",
                "}\n",
                "```\n\n",
                "```ts\n",
                "// Subscribe and fold on the client.\n",
                "const room = await connect(\"wss://mesh.local\", { retries: 3 });\n",
                "export function fold(parts: Part[], event: AgentEvent): Part[] {\n",
                "    return event.kind === \"delta\" ? [...parts, event] : parts;\n",
                "}\n",
                "```\n\n",
            )
            .into(),
        });
        let table_event = mock_table.then(|| AgentEvent::TextDelta {
            text: "\n### Table check\n\n\
                | Column A | Column B | Column C |\n\
                |---|---|---|\n\
                | a1 | b1 | c1 |\n\
                | a2 | b2 | c2 |\n\n\
                And a wide, uneven one:\n\n\
                | Stage | What happens | p95 |\n\
                |:--|:--|--:|\n\
                | Fold | Events fold into parts and diff into the Loro doc on a 120ms coalesced commit cadence, keeping the oplog RLE-merged across devices | 4.2ms |\n\
                | Sync | Session-room fan-out | 18ms |\n\n"
                .into(),
        });
        // Dev/testing knob: `ZERON_MOCK_MEND=1` appends a link/list-heavy
        // passage — bold-led list items, inline links, emphasis, strikethrough
        // — the shapes whose half-streamed markers the display mend
        // (crates/ui markdown/mend.rs) must hold steady while streaming.
        let mock_mend = std::env::var("ZERON_MOCK_MEND")
            .ok()
            .is_some_and(|v| !v.is_empty() && v != "0");
        let mend_event = mock_mend.then(|| AgentEvent::TextDelta {
            text: concat!(
                "\n### Streaming mend check\n\n",
                "Inline styles hold while text arrives: **bold stays bold**, ",
                "*italic stays italic*, `code stays code`, and ~~this stays struck~~.\n\n",
                "- **Fold** — parts diff into the [Loro doc](https://loro.dev) on a 120ms cadence\n",
                "- **Relay** — commits fan out through the [session room](https://developers.cloudflare.com/durable-objects/) to every device\n",
                "- **Paint** — the [display tree](https://github.com/pulldown-cmark/pulldown-cmark) mends hanging markers in the last block only\n\n",
                "Links above never flash their URLs, and closing markers never reflow the paragraph.\n",
            )
            .into(),
        });
        // Dev/testing knob: `ZERON_MOCK_THINKING=1` appends a markdown-heavy
        // reasoning stream plus a command — the thought-process chip inside a
        // tool-group accordion, for checking that thinking renders styled
        // (bold/lists/inline code) instead of literal `**` markers.
        let mock_thinking = std::env::var("ZERON_MOCK_THINKING")
            .ok()
            .is_some_and(|v| !v.is_empty() && v != "0");
        let thinking_events = mock_thinking
            .then(|| {
                [
                    AgentEvent::ReasoningDelta {
                        text: concat!(
                            "**Planning message rollback helper extraction**\n\n",
                            "The `discard_message` helper needs to roll back optimistic sends on error. ",
                            "Three constraints stand out:\n\n",
                            "1. **Rollback** — remove the user message only when the server never persisted it\n",
                            "2. **Credit state** — clear the exhaustion flag per workspace on auth changes\n",
                            "3. **Paywall copy** — resolve icon conflicts, *then* update the tests\n\n",
                            "Checking call sites before patching:\n\n",
                            "```rust\n",
                            "let rolled_back = ledger.discard(message_id)?;\n",
                            "```\n\n",
                            "The [ledger docs](https://example.com) say discard is idempotent, so ",
                            "re-running the rollback on a retry is safe.",
                        )
                        .into(),
                    },
                    AgentEvent::ToolCall {
                        id: "mock-think-tool".into(),
                        call: zeron_proto::ToolCall::Exec {
                            command: "rg -n walletInsufficient apps/word/src | wc -l".into(),
                            description: None,
                        },
                    },
                    AgentEvent::ToolResult {
                        id: "mock-think-tool".into(),
                        is_error: false,
                        output: None,
                        diff: None,
                        preview_paths: Vec::new(),
                        image_payloads: Vec::new(),
                        exit_code: None,
                    },
                ]
            })
            .into_iter()
            .flatten();
        // Dev/testing knob: `ZERON_MOCK_SUBAGENT=1` appends two spawn chips
        // whose nested traffic arrives as tagged `AgentEvent::Subagent`
        // events — the only data-side way to put spawn chips (running → done)
        // AND their openable subagent docs on screen with the mock harness.
        // The second subagent finishes after a beat of nested activity, so a
        // paced run (`ZERON_MOCK_DELAY_MS`) holds a Running chip long enough
        // to observe.
        let mock_subagent = std::env::var("ZERON_MOCK_SUBAGENT")
            .ok()
            .is_some_and(|v| !v.is_empty() && v != "0");
        let subagent_events = mock_subagent
            .then(|| {
                let tag = |parent: &str, event: AgentEvent| AgentEvent::Subagent {
                    parent_tool_use_id: parent.into(),
                    event: Box::new(event),
                };
                let spawn = |id: &str, description: &str, prompt: &str| AgentEvent::ToolCall {
                    id: id.into(),
                    // The claude-driver spawn shape: `Agent: {description}`
                    // with the task in the input (names the chip AND the tab).
                    call: zeron_proto::ToolCall::Unknown {
                        name: format!("Agent: {description}"),
                        input: Some(serde_json::json!({
                            "description": description,
                            "prompt": prompt,
                        })),
                    },
                };
                let resolve = |id: &str| AgentEvent::ToolResult {
                    id: id.into(),
                    is_error: false,
                    output: None,
                    diff: None,
                    preview_paths: Vec::new(),
                    image_payloads: Vec::new(),
                    exit_code: None,
                };
                let done = AgentEvent::Done {
                    status: DoneStatus::Completed,
                    result: None,
                    error: None,
                    session_id: None,
                };
                vec![
                    AgentEvent::TextDelta {
                        text: "\n### Subagent check\n\nFanning out two scouts before the fold rewrite.\n\n".into(),
                    },
                    spawn(
                        "mock-sub-1",
                        "Audit the fold path",
                        "Read crates/doc and list every call site of fold_event_into_parts, checking each holds the byte cap.",
                    ),
                    spawn(
                        "mock-sub-2",
                        "Verify the commit cadence",
                        "Measure the 120ms coalesced commit cadence under a scripted delta burst.",
                    ),
                    // The spawn prompts seed each subagent's opening user
                    // entry (like the claude driver's Task-prompt seeding).
                    tag(
                        "mock-sub-1",
                        AgentEvent::UserMessage {
                            text: "Read crates/doc and list every call site of fold_event_into_parts, checking each holds the byte cap.".into(),
                        },
                    ),
                    tag(
                        "mock-sub-2",
                        AgentEvent::UserMessage {
                            text: "Measure the 120ms coalesced commit cadence under a scripted delta burst.".into(),
                        },
                    ),
                    tag(
                        "mock-sub-1",
                        AgentEvent::TextDelta {
                            text: "Scanning `crates/doc` for fold call sites.\n\n".into(),
                        },
                    ),
                    tag(
                        "mock-sub-1",
                        AgentEvent::ToolCall {
                            id: "sub1-grep".into(),
                            call: zeron_proto::ToolCall::Exec {
                                command: "grep -rn fold_event_into_parts crates".into(),
                                description: None,
                            },
                        },
                    ),
                    tag("mock-sub-1", resolve("sub1-grep")),
                    tag(
                        "mock-sub-1",
                        AgentEvent::TextDelta {
                            text: "Three call sites: the live fold, the rebuild, and the subagent sink — every one applies the byte cap before persisting.".into(),
                        },
                    ),
                    resolve("mock-sub-1"),
                    tag("mock-sub-1", done.clone()),
                    // A steer AFTER the subagent settled (claude's queued
                    // SendMessage shape): resurrects the chip and reopens
                    // the frozen transcript for the resumed segment.
                    tag(
                        "mock-sub-1",
                        AgentEvent::UserMessage {
                            text: "One more: confirm the rebuild path holds the byte cap too."
                                .into(),
                        },
                    ),
                    tag(
                        "mock-sub-1",
                        AgentEvent::TextDelta {
                            text: "Rebuild path checked — same cap, applied before persisting."
                                .into(),
                        },
                    ),
                    tag("mock-sub-1", done.clone()),
                    tag(
                        "mock-sub-2",
                        AgentEvent::TextDelta {
                            text: "Driving a 2k-delta burst through the writer.\n\n".into(),
                        },
                    ),
                    tag(
                        "mock-sub-2",
                        AgentEvent::ToolCall {
                            id: "sub2-burst".into(),
                            call: zeron_proto::ToolCall::Exec {
                                command: "cargo test -p zeron-doc cadence_burst -- --nocapture".into(),
                                description: None,
                            },
                        },
                    ),
                    resolve("mock-sub-2"),
                    tag("mock-sub-2", resolve("sub2-burst")),
                    tag(
                        "mock-sub-2",
                        AgentEvent::TextDelta {
                            text: "Commits land on the 120ms cadence; no commit carried more than one burst.".into(),
                        },
                    ),
                    // A parent→subagent steer: splits the transcript into a
                    // user entry + fresh assistant segment (like the claude
                    // driver's tagged user text blocks).
                    tag(
                        "mock-sub-2",
                        AgentEvent::UserMessage {
                            text: "Also verify the cadence holds while a steer lands mid-burst.".into(),
                        },
                    ),
                    tag(
                        "mock-sub-2",
                        AgentEvent::TextDelta {
                            text: "Re-running with a mid-burst steer injected.\n\n".into(),
                        },
                    ),
                    tag(
                        "mock-sub-2",
                        AgentEvent::ToolCall {
                            id: "sub2-steer-burst".into(),
                            call: zeron_proto::ToolCall::Exec {
                                command: "cargo test -p zeron-doc cadence_steer -- --nocapture"
                                    .into(),
                                description: None,
                            },
                        },
                    ),
                    tag("mock-sub-2", resolve("sub2-steer-burst")),
                    tag(
                        "mock-sub-2",
                        AgentEvent::TextDelta {
                            text: "Watching the commit log while the burst drains: ".into(),
                        },
                    ),
                    tag("mock-sub-2", AgentEvent::TextDelta { text: "batch 1 clean, ".into() }),
                    tag("mock-sub-2", AgentEvent::TextDelta { text: "batch 2 clean, ".into() }),
                    tag("mock-sub-2", AgentEvent::TextDelta { text: "batch 3 clean, ".into() }),
                    tag("mock-sub-2", AgentEvent::TextDelta { text: "batch 4 clean, ".into() }),
                    tag("mock-sub-2", AgentEvent::TextDelta { text: "batch 5 clean — ".into() }),
                    tag(
                        "mock-sub-2",
                        AgentEvent::TextDelta {
                            text: "every window under 120ms.\n\nSteer landed between commits; the cadence held.".into(),
                        },
                    ),
                    tag("mock-sub-2", done),
                ]
            })
            .into_iter()
            .flatten();
        // With the code knob, also exercise a MULTILINE Exec command — the
        // round-9 chip breaker shape ("set -e\nfixture_in_original=0"): the
        // Run chip must stay one 30px line.
        let code_tool_events = mock_code
            .then(|| {
                [
                    AgentEvent::ToolCall {
                        id: "mock-code-tool".into(),
                        call: zeron_proto::ToolCall::Exec {
                            command: "set -e\nfixture_in_original=0\ngrep -rn \"veil\" crates/ui/src | wc -l".into(),
                            description: None,
                        },
                    },
                    AgentEvent::ToolResult {
                        id: "mock-code-tool".into(),
                        is_error: false,
                        output: None,
                        diff: None,
                        preview_paths: Vec::new(),
                        image_payloads: Vec::new(),
                        exit_code: None,
                    },
                ]
            })
            .into_iter()
            .flatten();
        // Dev/testing knob: `ZERON_MOCK_TODO=1` appends a checklist the agent
        // works through — one `Todo` call rewritten in place per step, the way
        // TodoWrite does — so the todo panel's open / fold / finished states
        // can be watched live (pace it with `ZERON_MOCK_DELAY_MS`).
        let mock_todo = std::env::var("ZERON_MOCK_TODO")
            .ok()
            .is_some_and(|v| !v.is_empty() && v != "0");
        let todo_events = mock_todo
            .then(|| {
                const STEPS: [&str; 8] = [
                    "Read the fold path in crates/doc",
                    "Add the status field to TodoItem",
                    "Map in-progress in every normalizer",
                    "Write the fold-window view model",
                    "Render the todo tray above the composer",
                    "Persist open state per chat",
                    "Run the unit tests",
                    "Write the design note",
                ];
                let list = |active: usize| zeron_proto::ToolCall::Todo {
                    items: STEPS
                        .iter()
                        .enumerate()
                        .map(|(ix, text)| {
                            zeron_proto::TodoItem::new(
                                *text,
                                match ix.cmp(&active) {
                                    std::cmp::Ordering::Less => zeron_proto::TodoStatus::Completed,
                                    std::cmp::Ordering::Equal => {
                                        zeron_proto::TodoStatus::InProgress
                                    }
                                    std::cmp::Ordering::Greater => zeron_proto::TodoStatus::Pending,
                                },
                            )
                        })
                        .collect(),
                };
                let mut events = vec![AgentEvent::TextDelta {
                    text: "\n### Todo check\n\nWorking through the checklist.\n\n".into(),
                }];
                // Steps 0..=8: the last write has every item completed.
                for active in 0..=STEPS.len() {
                    events.push(AgentEvent::ToolCall {
                        id: "mock-todo".into(),
                        call: list(active),
                    });
                    events.push(AgentEvent::ToolResult {
                        id: "mock-todo".into(),
                        is_error: false,
                        output: None,
                        diff: None,
                        preview_paths: Vec::new(),
                        image_payloads: Vec::new(),
                        exit_code: None,
                    });
                    events.push(AgentEvent::TextDelta {
                        text: format!("Update {} written.\n\n", active + 1),
                    });
                }
                events
            })
            .into_iter()
            .flatten();
        let events: Vec<Result<AgentEvent, HarnessError>> = body
            .iter()
            .cycle()
            .take(body.len() * repeat)
            .cloned()
            .chain(thinking_events)
            .chain(code_tool_events)
            .chain(subagent_events)
            .chain(todo_events)
            .chain(code_event)
            .chain(table_event)
            .chain(mend_event)
            .chain(error_event)
            .chain(tail.iter().cloned())
            .map(Ok)
            .collect();
        // Dev/testing knob: `ZERON_MOCK_CHARS=N` re-chunks every TextDelta
        // into N-char deltas, so `ZERON_MOCK_DELAY_MS` paces *characters*
        // instead of whole scripted blocks — delta boundaries then land inside
        // inline markers and links, which is the streaming shape real
        // harnesses produce and the display mend exists for.
        let chunk_chars = std::env::var("ZERON_MOCK_CHARS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&n| n > 0);
        let events: Vec<Result<AgentEvent, HarnessError>> = match chunk_chars {
            None => events,
            Some(n) => events
                .into_iter()
                .flat_map(|event| match event {
                    Ok(AgentEvent::TextDelta { text }) => {
                        let chars: Vec<char> = text.chars().collect();
                        chars
                            .chunks(n)
                            .map(|c| {
                                Ok(AgentEvent::TextDelta {
                                    text: c.iter().collect(),
                                })
                            })
                            .collect::<Vec<_>>()
                    }
                    // Reasoning streams the same char-paced way — thought
                    // chips have their own streaming display (mend + live
                    // tail), which whole-block deltas would never exercise.
                    Ok(AgentEvent::ReasoningDelta { text }) => {
                        let chars: Vec<char> = text.chars().collect();
                        chars
                            .chunks(n)
                            .map(|c| {
                                Ok(AgentEvent::ReasoningDelta {
                                    text: c.iter().collect(),
                                })
                            })
                            .collect::<Vec<_>>()
                    }
                    other => vec![other],
                })
                .collect(),
        };
        // Dev/testing knob: `ZERON_MOCK_SUBAGENT_DELAY_MS` paces TAGGED
        // (subagent) events on their own clock — the parent turn settles at
        // `ZERON_MOCK_DELAY_MS` speed while the background subagents stream
        // on slowly, which is exactly the eager-done shape live tabs are
        // observed under (and the only way a rig click can reliably land
        // inside a subagent's streaming window).
        let sub_delay_ms = std::env::var("ZERON_MOCK_SUBAGENT_DELAY_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok());
        if delay_ms == 0 && sub_delay_ms.is_none() {
            return Ok(futures::stream::iter(events).boxed());
        }
        Ok(futures::stream::iter(events)
            .then(move |event| async move {
                let pause = match (&event, sub_delay_ms) {
                    (Ok(AgentEvent::Subagent { .. }), Some(ms)) => {
                        std::time::Duration::from_millis(ms)
                    }
                    _ => delay,
                };
                tokio::time::sleep(pause).await;
                event
            })
            .boxed())
    }
}

/// The background mode's processes: id, command, description, how long ago
/// it started, and the lines it prints in turn.
const BACKGROUND_PROCESSES: [(&str, &str, &str, i64, &[&str]); 3] = [
    (
        "mock-bg-dev",
        "pnpm --filter web dev --port 5173",
        "Start the web dev server",
        754,
        &[
            "  VITE v6.2.1  ready in 412 ms",
            "  \u{279c}  Local:   http://localhost:5173/",
            "  \u{279c}  Network: use --host to expose",
            "12:41:07 [vite] hmr update /src/routes/settings.tsx",
            "12:41:19 [vite] hmr update /src/components/Composer.tsx, /src/styles/composer.css",
            "12:41:32 [vite] page reload src/main.tsx",
        ],
    ),
    (
        "mock-bg-watch",
        "cargo watch -x 'test -p zeron-doc'",
        "Re-run the doc tests on change",
        187,
        &[
            "[Running 'cargo test -p zeron-doc']",
            "   Compiling zeron-doc v0.2.129 (/work/crates/doc)",
            "    Finished `test` profile [unoptimized + debuginfo] target(s) in 6.81s",
            "     Running unittests src/lib.rs (target/debug/deps/zeron_doc-3f1c)",
            "test result: ok. 412 passed; 0 failed; 0 ignored; finished in 1.92s",
            "[Finished running. Exit status: 0]",
        ],
    ),
    (
        "mock-bg-logs",
        "tail -f logs/api.log | grep --line-buffered -E 'WARN|ERROR'",
        "Watch the API log for errors",
        41,
        &[
            "WARN  sync::relay  reconnecting to device room (attempt 2)",
            "WARN  sync::relay  device room rejoined after 1.4s",
            "ERROR api::uploads  chunk 7 of 12 timed out; retrying",
        ],
    ),
];

/// `ZERON_MOCK_BACKGROUND`: one turn that starts [`BACKGROUND_PROCESSES`],
/// then a parked runtime that keeps them running (each prints its script
/// once, a line per tick).
fn background_run(
    controls: RunControls,
    delay: std::time::Duration,
) -> BoxStream<'static, Result<AgentEvent, HarnessError>> {
    let RunControls {
        mut steering,
        interrupt,
        turn,
        ..
    } = controls;
    let pause = delay.max(std::time::Duration::from_millis(120));
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
    tokio::spawn(async move {
        let done = || AgentEvent::Done {
            status: DoneStatus::Completed,
            result: None,
            error: None,
            session_id: None,
        };
        let _ = tx.send(AgentEvent::TextDelta {
            text:
                "I'll keep the dev server, the doc tests and the API log running while we work.\n\n"
                    .into(),
        });
        let now = chrono::Utc::now();
        let mut listed = Vec::new();
        for (id, command, description, ago, lines) in BACKGROUND_PROCESSES {
            tokio::time::sleep(pause).await;
            let _ = tx.send(AgentEvent::ToolCall {
                id: format!("{id}-call"),
                call: zeron_proto::ToolCall::Exec {
                    command: command.into(),
                    description: None,
                },
            });
            let _ = tx.send(AgentEvent::ToolResult {
                image_payloads: Vec::new(),
                preview_paths: Vec::new(),
                id: format!("{id}-call"),
                is_error: false,
                output: Some(format!("Command running in background with ID: {id}")),
                diff: None,
                exit_code: None,
            });
            listed.push(zeron_proto::BackgroundTask {
                id: id.into(),
                command: command.into(),
                description: Some(description.into()),
                started_at: now - chrono::Duration::seconds(ago),
            });
            for line in &lines[..lines.len() / 2] {
                turn.append_background_output(id, &format!("{line}\n"));
            }
            turn.set_background_processes(listed.clone());
            turn.set_background(listed.len());
        }
        tokio::time::sleep(pause).await;
        let _ = tx.send(AgentEvent::TextDelta {
            text: "All three are up. Ask me to stop any of them, or stop them from the tray."
                .into(),
        });
        let _ = tx.send(done());

        // Parked: the processes print, stop when asked, and the runtime
        // answers whatever comes next.
        let mut printed: Vec<usize> = BACKGROUND_PROCESSES
            .iter()
            .map(|(.., lines)| lines.len() / 2)
            .collect();
        let mut tick = tokio::time::interval(std::time::Duration::from_millis(1600));
        loop {
            tokio::select! {
                _ = interrupt.cancelled() => break,
                id = turn.background_stop_requested() => {
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                    listed.retain(|task| task.id != id);
                    turn.set_background_processes(listed.clone());
                    turn.set_background(listed.len());
                }
                _ = tick.tick() => {
                    for (ix, (id, .., lines)) in BACKGROUND_PROCESSES.iter().enumerate() {
                        if listed.iter().any(|task| task.id == *id) && printed[ix] < lines.len() {
                            let line = lines[printed[ix]];
                            printed[ix] += 1;
                            turn.append_background_output(id, &format!("{line}\n"));
                        }
                    }
                }
                message = steering.recv() => {
                    let Some(message) = message else { break };
                    let _ = tx.send(AgentEvent::Steered {
                        assistant_message_id: None,
                        next_assistant_message_id: None,
                        message_id: message.message_id,
                    });
                    tokio::time::sleep(pause).await;
                    let running = listed.len();
                    let _ = tx.send(AgentEvent::TextDelta {
                        text: format!(
                            "Noted. {running} background process{} still running.",
                            if running == 1 { " is" } else { "es are" }
                        ),
                    });
                    let _ = tx.send(done());
                }
            }
        }
        turn.set_background_processes(Vec::new());
        turn.set_background(0);
        if interrupt.is_cancelled() {
            let _ = tx.send(AgentEvent::Done {
                status: DoneStatus::Interrupted,
                result: None,
                error: None,
                session_id: None,
            });
        }
    });
    futures::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|event| (Ok(event), rx))
    })
    .boxed()
}

/// `ZERON_MOCK_BACKGROUND_AGENT`: one turn that starts a background agent and
/// ends, then a parked runtime that holds it (so the runtime holds model work
/// between turns) until a file appears at `done_at`. Later messages are
/// answered in place; a teardown takes the agent too. A stop while a turn
/// runs (each lasts `ZERON_MOCK_DELAY_MS`, 50ms at least) ends that turn in
/// place, `Interrupted`, and keeps the agent at work, as Claude Code keeps
/// its background subagents.
///
/// `with_shell` (`ZERON_MOCK_BACKGROUND=1` alongside): the runtime also
/// lists one background shell that an earlier turn left running
/// (`mock-older-shell`, first seen a minute before the runtime began). It
/// stays listed when the agent ends, a host stop of it ends it, and a
/// teardown takes it with the agent. The agent then works only while no
/// file is at `done_at` yet: one there before the turn leaves the shell
/// alone.
///
/// With `ZERON_MOCK_STEERED_LATE=1` a later message is confirmed (`Steered`)
/// only with the first output of its turn, its prompt said sent before then
/// ([`crate::TurnControl::set_prompted`]), as Antigravity's is by ACP.
fn background_agent_run(
    controls: RunControls,
    delay: std::time::Duration,
    done_at: std::path::PathBuf,
    with_shell: bool,
) -> BoxStream<'static, Result<AgentEvent, HarnessError>> {
    let RunControls {
        mut steering,
        interrupt,
        turn,
        ..
    } = controls;
    let pause = delay.max(std::time::Duration::from_millis(50));
    let steered_late = std::env::var("ZERON_MOCK_STEERED_LATE")
        .ok()
        .is_some_and(|v| !v.is_empty() && v != "0");
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
    tokio::spawn(async move {
        let done = |status| AgentEvent::Done {
            status,
            result: None,
            error: None,
            session_id: None,
        };
        // A turn's work: its pause, or a stop of it, which ends it in place
        // and leaves the agent at work.
        let turn_ends = |turn: &crate::TurnControl| {
            let turn = turn.clone();
            async move {
                tokio::select! {
                    _ = tokio::time::sleep(pause) => DoneStatus::Completed,
                    _ = turn.stop_requested() => DoneStatus::Interrupted,
                }
            }
        };
        let agent = zeron_proto::WaitingOn {
            id: "mock-bg-agent".into(),
            kind: zeron_proto::WaitingKind::Agent,
            label: "Scout the repo in the background".into(),
        };
        let _ = tx.send(AgentEvent::TextDelta {
            text: "A background agent is scouting the repo; it reports back when done.".into(),
        });
        let mut working = !with_shell || !done_at.exists();
        let mut shells: Vec<zeron_proto::BackgroundTask> = Vec::new();
        if with_shell {
            shells.push(zeron_proto::BackgroundTask {
                id: "mock-older-shell".into(),
                command: "sleep 600".into(),
                description: Some("A shell an earlier turn left running".into()),
                started_at: chrono::Utc::now() - chrono::Duration::seconds(60),
            });
            turn.set_background_processes(shells.clone());
        }
        if working {
            turn.set_background_agents(vec![agent]);
        }
        turn.set_background(shells.len() + usize::from(working));
        let _ = tx.send(done(turn_ends(&turn).await));
        let mut tick = tokio::time::interval(std::time::Duration::from_millis(100));
        loop {
            tokio::select! {
                _ = interrupt.cancelled() => break,
                _ = tick.tick(), if working => {
                    if done_at.exists() {
                        working = false;
                        turn.set_background_agents(Vec::new());
                        turn.set_background(shells.len());
                    }
                }
                id = turn.background_stop_requested(), if with_shell => {
                    shells.retain(|task| task.id != id);
                    turn.set_background_processes(shells.clone());
                    turn.set_background(shells.len() + usize::from(working));
                }
                message = steering.recv() => {
                    let Some(message) = message else { break };
                    let steered = AgentEvent::Steered {
                        assistant_message_id: None,
                        next_assistant_message_id: None,
                        message_id: message.message_id.clone(),
                    };
                    let status = if steered_late {
                        turn.set_prompted(message.message_id.into_iter().collect());
                        let status = turn_ends(&turn).await;
                        let _ = tx.send(steered);
                        turn.set_prompted(Vec::new());
                        status
                    } else {
                        let _ = tx.send(steered);
                        turn_ends(&turn).await
                    };
                    if status == DoneStatus::Completed {
                        let _ = tx.send(AgentEvent::TextDelta {
                            text: if working { "Noted. The background agent is still at work." } else { "Noted." }.into(),
                        });
                    }
                    let _ = tx.send(done(status));
                }
            }
        }
        if with_shell {
            turn.set_background_processes(Vec::new());
        }
        turn.set_background_agents(Vec::new());
        turn.set_background(0);
        if interrupt.is_cancelled() {
            let _ = tx.send(AgentEvent::Done {
                status: DoneStatus::Interrupted,
                result: None,
                error: None,
                session_id: None,
            });
        }
    });
    futures::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|event| (Ok(event), rx))
    })
    .boxed()
}

/// What the long-tool runtime answers a prompt: its words, and the files it
/// came with as attachments (the images among them by name), so a test can
/// see what reached the agent as an attachment and not only as text.
fn heard(words: &str, attached: &[String]) -> String {
    if attached.is_empty() {
        return format!("Heard: {words}\n\n");
    }
    let names: Vec<&str> = attached
        .iter()
        .map(|p| p.rsplit(['/', '\\']).next().unwrap_or(p))
        .collect();
    let images = attached
        .iter()
        .filter(|p| {
            let p = p.to_ascii_lowercase();
            [".png", ".jpg", ".jpeg", ".gif", ".webp"]
                .iter()
                .any(|e| p.ends_with(e))
        })
        .count();
    format!(
        "Heard: {words}\n\n[attachments: {} ({images} image{}): {}]\n\n",
        attached.len(),
        if images == 1 { "" } else { "s" },
        names.join(", ")
    )
}

/// `ZERON_MOCK_BACKGROUND_AGENT=<path>`: a turn that ends holding one
/// background agent ([`background_agent_run`]).
fn background_agent_mode() -> bool {
    std::env::var_os("ZERON_MOCK_BACKGROUND_AGENT").is_some_and(|v| !v.is_empty())
}

/// `ZERON_MOCK_BACKGROUND=1`: background processes that outlive the turn
/// ([`background_run`]); with `ZERON_MOCK_BACKGROUND_AGENT`, one shell of an
/// earlier turn beside the agent ([`background_agent_run`]).
fn background_mode() -> bool {
    std::env::var("ZERON_MOCK_BACKGROUND")
        .ok()
        .is_some_and(|v| !v.is_empty() && v != "0")
}

/// `ZERON_MOCK_LONG_TOOL=1` (Unix: it runs `sleep`).
fn long_tool_mode() -> bool {
    cfg!(unix)
        && std::env::var("ZERON_MOCK_LONG_TOOL")
            .ok()
            .is_some_and(|v| !v.is_empty() && v != "0")
}

/// `ZERON_MOCK_LONG_TOOL`: a runtime with real processes. Its first turn
/// starts a background `sleep 600` that outlives every turn, then runs a
/// foreground `sleep` (`ZERON_MOCK_TOOL_SECS`, 120 by default) as a
/// blocking command; so does any later prompt naming "long". A steer that
/// arrives while the command runs waits for it to finish (a step-boundary
/// agent's), then is answered `Heard: <prompt>`. A host stop
/// ([`crate::TurnControl::stop_turn`]) kills the foreground command alone
/// and ends the turn in place; a teardown takes everything. With
/// `ZERON_MOCK_PID_DIR`, the processes' ids go to `<first prompt>.bg.pid`
/// and `<first prompt>.fg.pid` there. With `ZERON_MOCK_AFTER_TOOL_MS`, a
/// turn whose command returned goes on that long before it ends, with no
/// action in progress, and answers each steer it takes meanwhile at once
/// (0, the default: it ends at once). With `ZERON_MOCK_FAIL_AFTER_STEER=1`
/// (and `ZERON_MOCK_STEER_WAITS=1`, so a steer reaches the runtime while
/// the command runs), the first steer that arrives while the command runs
/// makes the agent fail mid-action: the command is killed, the turn ends
/// `Errored` without ever taking the steer (no `Steered`), and the runtime
/// exits, as a crashing harness's does. With `ZERON_MOCK_UNTAKEN_STEER`
/// set instead (and `ZERON_MOCK_STEER_WAITS=1` likewise), the first such
/// steer makes the agent end its turn of itself: the command is cut short,
/// and the turn ends `Completed` with the steer untaken (no `Steered`).
/// The runtime then exits (`exit`: the steer goes with it, as a mailbox
/// left unread does) or parks (`park`) and, parked, takes the steer as the
/// next turn's prompt (a `Steered`, then `Heard: <prompt>`), as a parked
/// runtime reads what waited in its mailbox. With
/// `ZERON_MOCK_UNTAKEN_GATE=<path>`, it waits for `<path>` to appear
/// before it exits or takes the steer (else it goes on at once), so a test
/// can see the turn's end settled while the run is still up.
fn long_tool_run(
    first: String,
    first_attachments: Vec<String>,
    controls: RunControls,
) -> BoxStream<'static, Result<AgentEvent, HarnessError>> {
    let RunControls {
        mut steering,
        interrupt,
        turn,
        ..
    } = controls;
    let secs: u64 = std::env::var("ZERON_MOCK_TOOL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(120);
    let after_tool = std::time::Duration::from_millis(
        std::env::var("ZERON_MOCK_AFTER_TOOL_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
    );
    let fail_after_steer = std::env::var("ZERON_MOCK_FAIL_AFTER_STEER")
        .ok()
        .is_some_and(|v| !v.is_empty() && v != "0");
    let mut untaken_steer = UntakenSteer::from_env();
    let untaken_gate = std::env::var_os("ZERON_MOCK_UNTAKEN_GATE")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from);
    let pid_dir = std::env::var_os("ZERON_MOCK_PID_DIR").map(std::path::PathBuf::from);
    // (Named for the runtime's first prompt, so runtimes don't share files.)
    let slug: String = first
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .take(40)
        .collect();
    let note_pid = move |name: &str, pid: Option<u32>| {
        if let (Some(dir), Some(pid)) = (&pid_dir, pid) {
            let _ = std::fs::write(dir.join(format!("{slug}.{name}")), pid.to_string());
        }
    };
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
    tokio::spawn(async move {
        let done = |status: DoneStatus| AgentEvent::Done {
            status,
            result: None,
            error: None,
            session_id: None,
        };
        let say = |text: String| AgentEvent::TextDelta { text };
        let mut background: Option<tokio::process::Child> = None;
        let mut calls = 0usize;
        let mut prompt = Some((first, first_attachments));
        let mut first_turn = true;
        'turns: loop {
            // Parked between turns: the next prompt comes by the mailbox.
            let (words, attached) = match prompt.take() {
                Some(next) => next,
                None => {
                    tokio::select! {
                        _ = interrupt.cancelled() => break 'turns,
                        message = steering.recv() => {
                            let Some(message) = message else { break 'turns };
                            let _ = tx.send(AgentEvent::Steered {
                                assistant_message_id: None,
                                next_assistant_message_id: None,
                                message_id: message.message_id,
                            });
                            (message.prompt, message.attachments)
                        }
                    }
                }
            };
            let long = first_turn || words.contains("long");
            if !first_turn {
                let _ = tx.send(say(heard(&words, &attached)));
            }
            if first_turn {
                first_turn = false;
                calls += 1;
                let id = format!("mock-long-bg-{calls}");
                let _ = tx.send(AgentEvent::ToolCall {
                    id: id.clone(),
                    call: zeron_proto::ToolCall::Exec {
                        command: "sleep 600 &".into(),
                        description: None,
                    },
                });
                background = tokio::process::Command::new("sleep")
                    .arg("600")
                    .spawn()
                    .ok();
                let pid = background.as_ref().and_then(|c| c.id());
                note_pid("bg.pid", pid);
                let _ = tx.send(AgentEvent::ToolResult {
                    id,
                    is_error: false,
                    output: Some(format!(
                        "Command running in background, pid {}",
                        pid.unwrap_or(0)
                    )),
                    diff: None,
                    preview_paths: Vec::new(),
                    image_payloads: Vec::new(),
                    exit_code: None,
                });
                turn.set_background_processes(vec![zeron_proto::BackgroundTask {
                    id: "mock-long-bg".into(),
                    command: "sleep 600".into(),
                    description: Some("A background process that outlives the turn".into()),
                    started_at: chrono::Utc::now(),
                }]);
                turn.set_background(1);
            }
            if !long {
                let _ = tx.send(done(DoneStatus::Completed));
                continue;
            }
            calls += 1;
            let id = format!("mock-long-fg-{calls}");
            let _ = tx.send(AgentEvent::ToolCall {
                id: id.clone(),
                call: zeron_proto::ToolCall::Exec {
                    command: format!("sleep {secs}"),
                    description: None,
                },
            });
            let Ok(mut child) = tokio::process::Command::new("sleep")
                .arg(secs.to_string())
                .spawn()
            else {
                let _ = tx.send(done(DoneStatus::Errored));
                continue;
            };
            note_pid("fg.pid", child.id());
            // Steers that come while the command runs wait for it.
            let mut held: Vec<(String, Vec<String>, Option<String>)> = Vec::new();
            // `ZERON_MOCK_UNTAKEN_STEER`: the steer the turn ends without.
            let mut untaken: Option<Untaken> = None;
            let ended = loop {
                tokio::select! {
                    _ = interrupt.cancelled() => {
                        let _ = child.kill().await;
                        break 'turns;
                    }
                    _ = turn.stop_requested() => {
                        let _ = child.kill().await;
                        break CommandEnd::Stopped;
                    }
                    _ = child.wait() => break CommandEnd::Returned,
                    message = steering.recv() => match message {
                        // `ZERON_MOCK_FAIL_AFTER_STEER`: the agent fails
                        // with the steer untaken.
                        Some(_) if fail_after_steer => {
                            let _ = child.kill().await;
                            break CommandEnd::Failed;
                        }
                        // `ZERON_MOCK_UNTAKEN_STEER`: the agent ends its
                        // turn of itself with the steer untaken.
                        Some(message) if untaken_steer.is_some() => {
                            let _ = child.kill().await;
                            untaken = untaken_steer
                                .take()
                                .map(|end| (end, (message.prompt, message.attachments), message.message_id));
                            break CommandEnd::Returned;
                        }
                        Some(message) => held.push((message.prompt, message.attachments, message.message_id)),
                        None => {
                            let _ = child.kill().await;
                            break 'turns;
                        }
                    },
                }
            };
            let stopped = ended != CommandEnd::Returned;
            let _ = tx.send(AgentEvent::ToolResult {
                id,
                is_error: stopped,
                output: Some(match ended {
                    CommandEnd::Returned => String::new(),
                    CommandEnd::Stopped => "Interrupted".into(),
                    CommandEnd::Failed => "Failed".into(),
                }),
                diff: None,
                preview_paths: Vec::new(),
                image_payloads: Vec::new(),
                exit_code: (!stopped).then_some(0),
            });
            if ended == CommandEnd::Failed {
                // Failed mid-action: no steer it held was ever taken, and
                // the runtime exits with the turn.
                let _ = tx.send(AgentEvent::Error {
                    message: "the agent failed while its command ran".into(),
                });
                let _ = tx.send(done(DoneStatus::Errored));
                break 'turns;
            }
            if stopped {
                // Steers the stopped turn held are cancelled with it, as
                // Claude's `cancel_queued` does.
                let _ = tx.send(done(DoneStatus::Interrupted));
                continue;
            }
            for (words, attached, message_id) in held {
                let _ = tx.send(AgentEvent::Steered {
                    assistant_message_id: None,
                    next_assistant_message_id: None,
                    message_id,
                });
                let _ = tx.send(say(heard(&words, &attached)));
            }
            // The turn goes on a while after its command, with no action
            // in progress (`ZERON_MOCK_AFTER_TOOL_MS`); not one that ends
            // with a steer untaken.
            if untaken.is_none() && !after_tool.is_zero() {
                let until = tokio::time::Instant::now() + after_tool;
                loop {
                    tokio::select! {
                        _ = interrupt.cancelled() => break 'turns,
                        _ = turn.stop_requested() => {
                            let _ = tx.send(done(DoneStatus::Interrupted));
                            continue 'turns;
                        }
                        _ = tokio::time::sleep_until(until) => break,
                        message = steering.recv() => {
                            let Some(message) = message else { break 'turns };
                            let _ = tx.send(AgentEvent::Steered {
                                assistant_message_id: None,
                                next_assistant_message_id: None,
                                message_id: message.message_id.clone(),
                            });
                            let _ = tx.send(say(heard(&message.prompt, &message.attachments)));
                        }
                    }
                }
            }
            let _ = tx.send(say("The command finished.".into()));
            let _ = tx.send(done(DoneStatus::Completed));
            if let Some((end, steer, message_id)) = untaken {
                if let Some(gate) = &untaken_gate {
                    // Neither exits nor reads its mailbox until let go.
                    loop {
                        if gate.exists() {
                            break;
                        }
                        tokio::select! {
                            _ = interrupt.cancelled() => break 'turns,
                            _ = tokio::time::sleep(std::time::Duration::from_millis(20)) => {}
                        }
                    }
                }
                match end {
                    UntakenSteer::Exit => break 'turns,
                    UntakenSteer::Park => {
                        let _ = tx.send(AgentEvent::Steered {
                            assistant_message_id: None,
                            next_assistant_message_id: None,
                            message_id,
                        });
                        prompt = Some(steer);
                    }
                }
            }
        }
        if let Some(mut child) = background.take() {
            let _ = child.kill().await;
        }
        turn.set_background_processes(Vec::new());
        turn.set_background(0);
        if interrupt.is_cancelled() {
            let _ = tx.send(done(DoneStatus::Interrupted));
        }
    });
    futures::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|event| (Ok(event), rx))
    })
    .boxed()
}

/// How a long-tool turn's foreground command ended ([`long_tool_run`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommandEnd {
    /// It returned of itself.
    Returned,
    /// A host stop killed it.
    Stopped,
    /// A steer came while it ran and the agent failed
    /// (`ZERON_MOCK_FAIL_AFTER_STEER`).
    Failed,
}

/// The steer a turn ends without (`ZERON_MOCK_UNTAKEN_STEER`): how the run
/// ends, its words and images, and the user message it carries.
type Untaken = (UntakenSteer, (String, Vec<String>), Option<String>);

/// What a long-tool runtime does after a turn it ended `Completed` with a
/// steer untaken (`ZERON_MOCK_UNTAKEN_STEER`, [`long_tool_run`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UntakenSteer {
    /// `exit`: the run ends with the turn; the steer goes with it.
    Exit,
    /// `park`: the run parks, then takes the steer as its next turn.
    Park,
}

impl UntakenSteer {
    fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "exit" => Some(Self::Exit),
            "park" => Some(Self::Park),
            _ => None,
        }
    }

    fn from_env() -> Option<Self> {
        std::env::var("ZERON_MOCK_UNTAKEN_STEER")
            .ok()
            .and_then(|v| Self::parse(&v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_prompt_names_the_failure() {
        assert_eq!(
            scripted_error("/error Not logged in"),
            Some("Not logged in")
        );
        assert_eq!(scripted_error("/error  "), None);
        assert_eq!(scripted_error("/errors"), None);
    }

    /// `/error` fails a run in any mode: a read-only run short of full
    /// access (which would otherwise ask before its command) and plan mode.
    #[tokio::test]
    async fn an_error_prompt_fails_a_run_short_of_full_access_too() {
        use futures::StreamExt;
        for (access, plan) in [
            (zeron_proto::AccessMode::Supervised, false),
            (zeron_proto::AccessMode::FullAccess, true),
            (zeron_proto::AccessMode::FullAccess, false),
        ] {
            let request: RunRequest = serde_json::from_value(serde_json::json!({
                "prompt": "\n\n/error No conversation found with session ID: s-1",
                "model": null, "reasoning": null, "cwd": "", "sandbox": "read-only", "access": "supervised", "resume": "s-1",
            }))
            .unwrap();
            let request = RunRequest { access, plan, ..request };
            let (_steer, steering) = tokio::sync::mpsc::channel(1);
            let controls = RunControls {
                realtime: None,
                execution_lease: None,
                request_input: Box::new(|_| tokio::sync::oneshot::channel().1),
                steering,
                interrupt: crate::CancellationToken::new(),
                turn: Default::default(),
            };
            let harness = MockHarness { script: Vec::new() };
            let events: Vec<AgentEvent> = harness
                .run_scripted(request, controls)
                .await
                .unwrap()
                .map(|event| event.unwrap())
                .collect()
                .await;
            assert!(
                events.iter().any(|e| matches!(e, AgentEvent::Error { message } if message == "No conversation found with session ID: s-1")),
                "{access:?} plan={plan}: {events:?}"
            );
            assert!(
                matches!(events.last(), Some(AgentEvent::Done { status: DoneStatus::Errored, .. })),
                "{access:?} plan={plan}: {events:?}"
            );
        }
    }

    #[test]
    fn untaken_steer_reads_exit_or_park() {
        assert_eq!(UntakenSteer::parse("exit"), Some(UntakenSteer::Exit));
        assert_eq!(UntakenSteer::parse(" park "), Some(UntakenSteer::Park));
        assert_eq!(UntakenSteer::parse(""), None);
        assert_eq!(UntakenSteer::parse("1"), None);
        assert_eq!(UntakenSteer::parse("parked"), None);
    }

    #[test]
    fn a_resume_is_rejected_by_name_or_all_of_them() {
        assert!(rejects_resume("1", "mock-session-a"));
        assert!(rejects_resume(" mock-session-a ", "mock-session-a"));
        assert!(!rejects_resume("mock-session-a", "mock-session-b"));
        assert!(!rejects_resume("", "mock-session-a"));
        assert!(!rejects_resume("0", "mock-session-a"));
    }

    #[test]
    fn fanout_reads_its_count_from_the_prompt() {
        assert_eq!(fanout_count("/fanout"), Some(40));
        assert_eq!(fanout_count("  /fanout 12 "), Some(12));
        assert_eq!(fanout_count("/fanout 9000"), Some(200));
        assert_eq!(fanout_count("/fanouts"), None);
        assert_eq!(fanout_count("Walk me through the pipeline"), None);
    }

    #[test]
    fn fanout_spawns_every_scout_and_every_seventh_fails() {
        let spawns = fanout_spawns(40)
            .into_iter()
            .filter(|event| matches!(event, AgentEvent::ToolCall { .. }))
            .count();
        assert_eq!(spawns, 40);
        let failed = (0..40)
            .filter(|&i| {
                fanout_settle(i)
                    .iter()
                    .any(|event| matches!(event, AgentEvent::ToolResult { is_error: true, .. }))
            })
            .count();
        assert_eq!(failed, 5);
    }
}
