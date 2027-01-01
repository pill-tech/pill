//! Durable command ledger — port of `packages/session-doc/src/commands.ts`.
//!
//! Rules (verbatim from zeron's design):
//! 1. Each device inserts only its own entries; entries are append-only and immutable.
//! 2. The chat's HOST is the sole writer of command outcomes; a composer may only set
//!    `cancelled` on its own still-pending entries.
//! 3. Evaluation (`evaluate_command`, pure): processed-id dedupe → Skip; expired TTL → Expired;
//!    a newer interrupt supersedes an older interrupt; user prompts never supersede each other; an interrupt whose
//!    `based_on.turn_id` is already past → Superseded; otherwise Execute.

use serde::{Deserialize, Serialize};

use zeron_proto::{RunRequest, UserInputAnswer};

use crate::constants::COMMAND_DEFAULT_TTL_MS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionCommandKind {
    Run,
    Steer,
    Interrupt,
    RespondInput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionCommandStatus {
    Pending,
    Applied,
    Rejected,
    Expired,
    Superseded,
    Cancelled,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SessionCommandPayload {
    #[serde(rename_all = "camelCase")]
    Run {
        request: RunRequest,
        /// Client-minted message id for the optimistic user entry (dedup key).
        message_id: String,
    },
    #[serde(rename_all = "camelCase")]
    Steer {
        /// The message's own words (`RunRequest::prompt`).
        prompt: String,
        /// What the host says before them, as `RunRequest::prompt_prefix`
        /// for a run: the two are the steer's whole text. Absent on the
        /// wire when there is none, so older readers and writers agree.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt_prefix: Option<String>,
        message_id: Option<String>,
        /// Only into a turn running when the host gets to it: rejected,
        /// never held for the turn's end nor started as a new turn, and
        /// nothing written to the transcript. Absent (false) on the wire
        /// for every other steer, so older readers and writers agree.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        only_if_running: bool,
        /// With `only_if_running`: once the running turn took it, it is
        /// durable. A turn that then dies or stalls before the agent
        /// confirmed it (its runtime retired, the turn errored) leaves it to
        /// go again as a turn of its own, as any accepted steer, rather than
        /// dropped with the turn: the sender already counts it delivered (a
        /// durable message of the hub's, such as an ask's answer). Only the
        /// admission is the running turn's; without it (false), a steer only
        /// for its turn (a nudge, B112) is dropped with that turn. Absent
        /// (false) on the wire unless set, so older readers and writers
        /// agree; an older engine ignores it (drops it, as before).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        keep_if_orphaned: bool,
        /// A steer of the system's (a hub notice, a nudge, an ask's answer,
        /// an ephemeral peer steer), never the person's: it waits for the
        /// running turn's next step boundary and never stops a tool call in
        /// flight to be read at once. Absent (false) on the wire unless set,
        /// so older readers and writers agree; an older engine ignores it
        /// (reads it as any steer, as before).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        non_preemptive: bool,
        /// Absolute paths of image files already on the host, sent with
        /// this prompt for a harness that inlines images (as
        /// `RunRequest::attachments` for a run). Their paths also ride the
        /// prompt's text. Absent (empty) on the wire when there are none,
        /// so older readers and writers agree.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<String>,
    },
    Interrupt {},
    #[serde(rename_all = "camelCase")]
    RespondInput {
        request_id: String,
        answers: Vec<UserInputAnswer>,
        /// The chat whose agent answers, as the engine it asked knows it
        /// (its gate's to say, never the agent's): named in the turn the
        /// answer begins where the asking run is gone. Absent on the wire
        /// for the person's own answer, so older readers and writers agree.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answered_by: Option<AnsweredBy>,
        /// Only for the run that asked: where it is gone, the host refuses
        /// the answer and leaves the question open, rather than begin a turn
        /// with it. Whoever lets an agent's answer past unchecked because the
        /// question was live says so, as the run may die before the answer
        /// gets there. Absent (false) on the wire unless set, so older
        /// readers and writers agree; an older engine ignores it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        only_if_asking: bool,
    },
}

/// The chat an agent's answer comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnsweredBy {
    pub chat_id: String,
    /// `Title (short-id)`, as a message's header names it.
    pub label: String,
}

impl SessionCommandPayload {
    /// The whole text of the message a run or a steer brings, what its host
    /// says before it included, as the transcript keeps it. `None` for any
    /// other command.
    pub fn message_text(&self) -> Option<std::borrow::Cow<'_, str>> {
        match self {
            Self::Run { request, .. } => Some(request.combined_prompt()),
            Self::Steer { prompt, prompt_prefix, .. } => {
                Some(zeron_proto::combine_prompt(prompt_prefix.as_deref(), prompt))
            }
            _ => None,
        }
    }

    /// The id a run's or a steer's message was sent under, where it names one.
    pub fn message_id(&self) -> Option<&str> {
        match self {
            Self::Run { message_id, .. } => Some(message_id),
            Self::Steer { message_id, .. } => message_id.as_deref(),
            _ => None,
        }
    }

    /// Sends a run's or a steer's message under `id`.
    pub fn set_message_id(&mut self, id: &str) {
        match self {
            Self::Run { message_id, .. } => *message_id = id.to_owned(),
            Self::Steer { message_id, .. } => *message_id = Some(id.to_owned()),
            _ => {}
        }
    }

    pub fn kind(&self) -> SessionCommandKind {
        match self {
            SessionCommandPayload::Run { .. } => SessionCommandKind::Run,
            SessionCommandPayload::Steer { .. } => SessionCommandKind::Steer,
            SessionCommandPayload::Interrupt {} => SessionCommandKind::Interrupt,
            SessionCommandPayload::RespondInput { .. } => SessionCommandKind::RespondInput,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandBasedOn {
    pub turn_id: Option<String>,
    pub frontier: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCommandEntry {
    pub id: String,
    pub payload: SessionCommandPayload,
    pub issued_by: String,
    /// Epoch millis.
    pub issued_at: i64,
    #[serde(default)]
    pub based_on: Option<CommandBasedOn>,
    /// Epoch millis; defaults to issued_at + COMMAND_DEFAULT_TTL_MS when absent.
    #[serde(default)]
    pub expires_at: Option<i64>,
    pub status: SessionCommandStatus,
    #[serde(default)]
    pub resolution: Option<String>,
    /// Sent by an agent, as the engine it asked says (its gate's to say,
    /// never the agent's), so its host can tell it from the person's. Absent
    /// (false) on the wire for anyone else's, so older readers and writers
    /// agree.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_agent: bool,
}

impl SessionCommandEntry {
    pub fn kind(&self) -> SessionCommandKind {
        self.payload.kind()
    }

    pub fn effective_expiry(&self) -> i64 {
        self.expires_at
            .unwrap_or(self.issued_at + COMMAND_DEFAULT_TTL_MS)
    }
}

/// Rule 2: only the composer that issued a still-pending command may cancel it.
pub fn can_composer_cancel(entry: &SessionCommandEntry, device_id: &str) -> bool {
    entry.status == SessionCommandStatus::Pending && entry.issued_by == device_id
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandDisposition {
    /// Already in the processed ledger — do nothing (idempotence).
    Skip,
    /// Mark expired.
    Expired,
    /// Mark superseded.
    Superseded,
    /// Mark processed BEFORE executing, then execute.
    Execute,
}

/// Context the host evaluates a pending command against.
pub struct EvaluationContext<'a> {
    /// Processed-command ledger membership test.
    pub is_processed: &'a dyn Fn(&str) -> bool,
    /// Current wall clock, epoch millis.
    pub now_ms: i64,
    /// All command entries in doc order (used to find newer same-kind entries).
    pub entries: &'a [SessionCommandEntry],
    /// The id of the turn currently (or most recently) running, if any.
    pub current_turn_id: Option<&'a str>,
    /// True when the turn the given id names has ended: a host may count only
    /// a later turn the command doesn't cover (see the engine's caller).
    pub turn_is_past: &'a dyn Fn(&str) -> bool,
}

/// Rule 3 — pure evaluation of a single pending command.
pub fn evaluate_command(
    entry: &SessionCommandEntry,
    cx: &EvaluationContext<'_>,
) -> CommandDisposition {
    if (cx.is_processed)(&entry.id) {
        return CommandDisposition::Skip;
    }
    if cx.now_ms >= entry.effective_expiry() {
        return CommandDisposition::Expired;
    }
    // Interrupts are redundant control signals; steers are distinct user messages.
    // Coalescing steers loses prompts when remote sync delivers a batch.
    let kind = entry.kind();
    if kind == SessionCommandKind::Interrupt {
        let has_newer_same_kind = cx.entries.iter().any(|other| {
            other.id != entry.id
                && other.kind() == kind
                && other.status == SessionCommandStatus::Pending
                && other.issued_at > entry.issued_at
        });
        if has_newer_same_kind {
            return CommandDisposition::Superseded;
        }
    }
    // An interrupt aimed at a turn that already finished is moot.
    if kind == SessionCommandKind::Interrupt
        && let Some(based_on) = &entry.based_on
        && let Some(turn_id) = &based_on.turn_id
    {
        let is_current = cx.current_turn_id == Some(turn_id.as_str());
        if !is_current && (cx.turn_is_past)(turn_id) {
            return CommandDisposition::Superseded;
        }
    }
    CommandDisposition::Execute
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, payload: SessionCommandPayload, issued_at: i64) -> SessionCommandEntry {
        SessionCommandEntry {
            id: id.into(),
            payload,
            issued_by: "device-a".into(),
            issued_at,
            based_on: None,
            expires_at: None,
            status: SessionCommandStatus::Pending,
            resolution: None,
            by_agent: false,
        }
    }

    fn steer(id: &str, issued_at: i64) -> SessionCommandEntry {
        entry(
            id,
            SessionCommandPayload::Steer {
                prompt: "go".into(),
                prompt_prefix: None,
                message_id: None,
                only_if_running: false,
                keep_if_orphaned: false,
                non_preemptive: false,
                attachments: Vec::new(),
            },
            issued_at,
        )
    }

    fn cx<'a>(
        entries: &'a [SessionCommandEntry],
        processed: &'a dyn Fn(&str) -> bool,
        turn_is_past: &'a dyn Fn(&str) -> bool,
        now_ms: i64,
        current_turn_id: Option<&'a str>,
    ) -> EvaluationContext<'a> {
        EvaluationContext {
            is_processed: processed,
            now_ms,
            entries,
            current_turn_id,
            turn_is_past,
        }
    }

    const NEVER: fn(&str) -> bool = |_| false;

    #[test]
    fn steer_non_preemptive_is_absent_unless_set() {
        let steer = |non_preemptive| SessionCommandPayload::Steer {
            prompt: "notice".into(),
            prompt_prefix: None,
            message_id: Some("m1".into()),
            only_if_running: false,
            keep_if_orphaned: false,
            non_preemptive,
            attachments: Vec::new(),
        };
        let plain = serde_json::to_value(steer(false)).unwrap();
        assert!(plain.get("nonPreemptive").is_none(), "{plain}");
        let system = serde_json::to_value(steer(true)).unwrap();
        assert_eq!(system["nonPreemptive"], serde_json::json!(true), "{system}");
        // Round trips, and an older writer's steer (no field) reads as false.
        assert_eq!(serde_json::from_value::<SessionCommandPayload>(system).unwrap(), steer(true));
        assert_eq!(serde_json::from_value::<SessionCommandPayload>(plain).unwrap(), steer(false));
        let older = serde_json::json!({"kind": "steer", "prompt": "notice", "messageId": "m1"});
        assert_eq!(serde_json::from_value::<SessionCommandPayload>(older).unwrap(), steer(false));
    }

    #[test]
    fn processed_commands_are_skipped() {
        let e = steer("c1", 1_000);
        let entries = vec![e.clone()];
        let processed = |id: &str| id == "c1";
        let cx = cx(&entries, &processed, &NEVER, 2_000, None);
        assert_eq!(evaluate_command(&e, &cx), CommandDisposition::Skip);
    }

    #[test]
    fn expired_commands_are_expired() {
        let e = steer("c1", 0);
        let entries = vec![e.clone()];
        let cx = cx(&entries, &NEVER, &NEVER, COMMAND_DEFAULT_TTL_MS + 1, None);
        assert_eq!(evaluate_command(&e, &cx), CommandDisposition::Expired);
    }

    #[test]
    fn newer_steer_preserves_older_pending_steer() {
        let older = steer("c1", 1_000);
        let newer = steer("c2", 2_000);
        let entries = vec![older.clone(), newer.clone()];
        let cx1 = cx(&entries, &NEVER, &NEVER, 3_000, None);
        assert_eq!(evaluate_command(&older, &cx1), CommandDisposition::Execute);
        assert_eq!(evaluate_command(&newer, &cx1), CommandDisposition::Execute);
    }

    #[test]
    fn batched_remote_steers_all_execute_once_even_with_clock_skew() {
        use std::collections::HashSet;
        for count in [2, 20, 200] {
            let entries: Vec<_> = (0..count)
                .map(|i| {
                    entry(
                        &format!("c{i}"),
                        SessionCommandPayload::Steer {
                            prompt: format!("unique message {i}"),
                            prompt_prefix: None,
                            message_id: Some(format!("m{i}")),
                            only_if_running: false,
                            keep_if_orphaned: false,
                            non_preemptive: false,
                            attachments: Vec::new(),
                        },
                        1_000 + (i * 17 % 23),
                    )
                })
                .collect();
            let mut processed = HashSet::new();
            for _ in 0..3 {
                for entry in &entries {
                    let expected = if processed.contains(&entry.id) {
                        CommandDisposition::Skip
                    } else {
                        CommandDisposition::Execute
                    };
                    let seen = |id: &str| processed.contains(id);
                    let context = cx(&entries, &seen, &NEVER, 2_000, None);
                    assert_eq!(evaluate_command(entry, &context), expected);
                    processed.insert(entry.id.clone());
                }
            }
            assert_eq!(processed.len(), count as usize);
        }
    }

    #[test]
    fn newer_interrupt_still_supersedes_older_interrupt() {
        let entries = vec![
            entry("i1", SessionCommandPayload::Interrupt {}, 1_000),
            entry("i2", SessionCommandPayload::Interrupt {}, 2_000),
        ];
        let context = cx(&entries, &NEVER, &NEVER, 3_000, None);
        assert_eq!(
            evaluate_command(&entries[0], &context),
            CommandDisposition::Superseded
        );
        assert_eq!(
            evaluate_command(&entries[1], &context),
            CommandDisposition::Execute
        );
    }

    #[test]
    fn interrupt_for_past_turn_is_superseded() {
        let mut e = entry("c1", SessionCommandPayload::Interrupt {}, 1_000);
        e.based_on = Some(CommandBasedOn {
            turn_id: Some("turn-1".into()),
            frontier: None,
        });
        let entries = vec![e.clone()];
        let past = |id: &str| id == "turn-1";
        let cx1 = cx(&entries, &NEVER, &past, 2_000, Some("turn-2"));
        assert_eq!(evaluate_command(&e, &cx1), CommandDisposition::Superseded);
        // …but if that turn is still the current one, execute.
        let cx2 = cx(&entries, &NEVER, &past, 2_000, Some("turn-1"));
        assert_eq!(evaluate_command(&e, &cx2), CommandDisposition::Execute);
    }

    #[test]
    fn runs_are_not_superseded_by_newer_runs() {
        // Two queued runs both execute (in order); supersession applies to interrupts only.
        let r1 = entry(
            "r1",
            SessionCommandPayload::Run {
                request: run_request(),
                message_id: "m1".into(),
            },
            1_000,
        );
        let r2 = entry(
            "r2",
            SessionCommandPayload::Run {
                request: run_request(),
                message_id: "m2".into(),
            },
            2_000,
        );
        let entries = vec![r1.clone(), r2.clone()];
        let cx1 = cx(&entries, &NEVER, &NEVER, 3_000, None);
        assert_eq!(evaluate_command(&r1, &cx1), CommandDisposition::Execute);
        assert_eq!(evaluate_command(&r2, &cx1), CommandDisposition::Execute);
    }

    #[test]
    fn composer_cancel_rules() {
        let e = steer("c1", 1_000);
        assert!(can_composer_cancel(&e, "device-a"));
        assert!(!can_composer_cancel(&e, "device-b"));
        let mut applied = e.clone();
        applied.status = SessionCommandStatus::Applied;
        assert!(!can_composer_cancel(&applied, "device-a"));
    }

    fn run_request() -> RunRequest {
        RunRequest {
            mcp: None,
            prompt: "hello".into(),
            prompt_prefix: None,
            harness: None,
            model: None,
            reasoning: None,
            model_options: Default::default(),
            cwd: "/tmp".into(),
            sandbox: zeron_proto::SandboxLevel::WorkspaceWrite,
            auto_approve: false,
            access: Default::default(),
            plan: false,
            attachments: Vec::new(),
            worktree: None,
            resume: None,
            env: Default::default(),
            bare_system_prompt: None,
            extra_mcp: Vec::new(),
        }
    }
}
