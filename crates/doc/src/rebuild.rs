//! M1 epoch rebuild (docs/chat2-sync.md) — the whale-healing step.
//!
//! On first chat2 seed the host does NOT upload its fat doc: it rebuilds a
//! thin one. Every entry is copied with the A1 strip applied retroactively —
//! fat inline tool outputs become one-line summaries, inline diffs become
//! per-file stats — and the stripped full payloads are returned so the host
//! can upload them to the A2 sidecar (existing whale outputs stay viewable;
//! zero information loss). Commands: only unresolved entries carry over (the
//! `processed_commands` mark-before-execute ledger protects against
//! re-execution regardless).
//!
//! `meta.epoch = 2` marks the new lineage. Other devices seeing a
//! `roomGen: 2` chat with a local `epoch < 2` doc discard-and-adopt (M3);
//! the epoch check makes re-entry a no-op.

use crate::SessionCommandStatus;
use crate::parts::{
    COMMAND_TAIL_MAX_BYTES, ERROR_MESSAGE_MAX_BYTES, MessagePart, SidecarPayload, cap_utf8_bytes,
    diff_stat, sanitize_tool_call, summarize_tool_output,
};
use crate::schema::{DocError, SessionDoc};

/// Doc lineage epoch written by [`rebuild_thin_doc`]. Pre-migration s2 docs
/// read back as 0.
pub const THIN_DOC_EPOCH: u32 = 2;

/// Read `meta.epoch` (0 = pre-migration doc).
pub fn doc_epoch(doc: &SessionDoc) -> u32 {
    match doc.doc().get_map("meta").get("epoch") {
        Some(loro::ValueOrContainer::Value(loro::LoroValue::I64(n))) => n.max(0) as u32,
        _ => 0,
    }
}

/// A completed rebuild: the thin doc plus everything it stripped out (owed
/// to the sidecar) and the copy accounting.
pub struct ThinRebuild {
    pub doc: SessionDoc,
    /// Full outputs/diffs stripped from old fat parts — upload to the A2
    /// sidecar under `{chatId}/{partId}[.diff]` before flipping `roomGen`.
    pub sidecar: Vec<SidecarPayload>,
    pub entries: usize,
    pub commands_copied: usize,
}

/// Rebuild a thin epoch-2 doc from a (possibly fat) source doc.
///
/// Pure over doc contents — no I/O; idempotent in the sense that rebuilding
/// an already-thin doc strips nothing and owes the sidecar nothing.
pub fn rebuild_thin_doc(source: &SessionDoc) -> Result<ThinRebuild, DocError> {
    let chat_id = source
        .chat_id()
        .ok_or_else(|| DocError::Schema("source doc has no chatId".into()))?;
    let thin = SessionDoc::init(&chat_id)?;
    thin.doc()
        .get_map("meta")
        .insert("epoch", THIN_DOC_EPOCH as i64)?;

    if let Some(usage) = source.context_usage() {
        thin.update_context_usage(usage.tokens, usage.window)?;
    }
    // An edit restart's marker crosses the epoch: a pending fresh start
    // still sends only the edit's prompt, and the cut it made stays out of
    // every replay. Entry ids are kept below, so `through` still names its
    // entry. (An unreadable marker counts as none, here as anywhere.)
    if let Some(fork) = source.fresh_fork() {
        thin.set_fresh_fork(&fork)?;
    }
    let mut sidecar = Vec::new();
    let entries = source.read_entries()?;
    let entry_count = entries.len();
    for mut entry in entries {
        for part in entry.parts.iter_mut() {
            if let Some(payload) = strip_part(&chat_id, part) {
                sidecar.push(payload);
            }
        }
        thin.push_message(&entry)?;
    }

    let mut commands_copied = 0;
    for command in source.read_commands()? {
        // Only unresolved work crosses the epoch: resolved/expired ledger
        // history is exactly the bulk a wedged room can't afford to carry.
        if command.status == SessionCommandStatus::Pending {
            thin.queue_command(&command)?;
            commands_copied += 1;
        }
    }
    thin.doc().commit();

    Ok(ThinRebuild {
        doc: thin,
        sidecar,
        entries: entry_count,
        commands_copied,
    })
}

/// Apply the A1 strip to one part in place. `Some` = payload owed to the
/// sidecar (the part was fat). Already-thin parts pass through untouched.
///
/// The fold's byte caps apply retroactively too (upstream zeron #1704): an
/// error message is capped at [`ERROR_MESSAGE_MAX_BYTES`], a tool call is
/// re-sanitized (heavy inputs dropped, kept fields capped), and an inline
/// output that already has a ref yet outgrew a command tail becomes a summary.
fn strip_part(chat_id: &str, part: &mut MessagePart) -> Option<SidecarPayload> {
    if let MessagePart::Error { message, .. } = part {
        if message.len() > ERROR_MESSAGE_MAX_BYTES {
            *message = cap_utf8_bytes(message, ERROR_MESSAGE_MAX_BYTES);
        }
        return None;
    }
    let MessagePart::Tool {
        id,
        call,
        output,
        diff,
        output_ref,
        output_bytes,
        diff_ref,
        diff_stats,
        ..
    } = part
    else {
        return None;
    };
    *call = sanitize_tool_call(call);
    let mut payload = SidecarPayload {
        part_id: id.clone(),
        output: None,
        diff: None,
    };
    // Fat inline output = text with no sidecar ref (the new fold always
    // stamps `output_ref` beside a summary). Blank output just drops.
    if output_ref.is_none()
        && let Some(full) = output.take()
    {
        if full.trim().is_empty() {
            *output = None;
        } else {
            *output = summarize_tool_output(&full);
            *output_bytes = Some(full.len() as u64);
            *output_ref = Some(format!("{chat_id}/{id}"));
            payload.output = Some(full);
        }
    } else if let Some(existing) = output.as_deref()
        && existing.len() > COMMAND_TAIL_MAX_BYTES
    {
        *output = summarize_tool_output(existing);
    }
    // Inline diff text dies entirely: stats + ref replace it.
    if let Some(full) = diff.take() {
        *diff_stats = Some(vec![diff_stat(&full)]);
        if diff_ref.is_none() {
            *diff_ref = Some(format!("{chat_id}/{id}.diff"));
        }
        payload.diff = Some(full);
    }
    (payload.output.is_some() || payload.diff.is_some()).then_some(payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{MessageRole, SessionMessageEntry};
    use crate::{MessageStatus, SessionCommandEntry, SessionCommandPayload};
    use zeron_proto::{ToolCall, ToolDiff};

    /// ~4KB of varied output — repeated text would compress away inside the
    /// Loro snapshot and hide the size win the assertion checks.
    fn fat_output() -> String {
        let mut out = String::new();
        let mut x: u64 = 0x9e37_79b9;
        for i in 0..200 {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            out.push_str(&format!("line {i}: {x:016x} {:08x}\n", x >> 13));
        }
        out
    }

    fn fat_entry(id: &str) -> SessionMessageEntry {
        SessionMessageEntry {
            id: id.into(),
            role: MessageRole::Assistant,
            parts: vec![
                MessagePart::Text {
                    id: format!("{id}-t"),
                    text: "did the thing".into(),
                },
                MessagePart::Tool {
                    id: format!("{id}-tool"),
                    call: ToolCall::Exec {
                        command: "cargo test".into(),
                        description: None,
                    },
                    is_error: false,
                    resolved: true,
                    output: Some(fat_output()), // ~4KB fat inline, incompressible
                    diff: Some(ToolDiff {
                        path: "/w/a.rs".into(),
                        old_text: Some("a\nb\n".into()),
                        new_text: "a\nc\nd\n".into(),
                    }),
                    output_ref: None,
                    output_bytes: None,
                    diff_ref: None,
                    diff_stats: None,
                    subagent_ref: None,
                    subagent_status: None,
                    subagent_tail: None,
                    preview_paths: Vec::new(),
                    exit_code: None,
                    output_truncated: false,
                    output_lines: None,
                    review: None,
                },
            ],
            created_at: 5,
            device_id: "dev-a".into(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        }
    }

    fn command(id: &str, status: SessionCommandStatus) -> SessionCommandEntry {
        SessionCommandEntry {
            id: id.into(),
            payload: SessionCommandPayload::Interrupt {},
            issued_by: "dev-b".into(),
            issued_at: 9,
            based_on: None,
            expires_at: None,
            status,
            resolution: None,
            by_agent: false,
        }
    }

    fn tool_part(id: &str, call: ToolCall, output: Option<String>) -> MessagePart {
        MessagePart::Tool {
            id: id.into(),
            call,
            is_error: false,
            resolved: true,
            output_ref: output.as_ref().map(|_| format!("chat-heavy/{id}")),
            output,
            diff: None,
            output_bytes: None,
            diff_ref: None,
            diff_stats: None,
            subagent_ref: None,
            subagent_status: None,
            subagent_tail: None,
            preview_paths: Vec::new(),
            exit_code: None,
            output_truncated: false,
            output_lines: None,
            review: None,
        }
    }

    #[test]
    fn rebuild_caps_heavy_calls_errors_and_refd_outputs() {
        let source = SessionDoc::init("chat-heavy").unwrap();
        source
            .push_message(&SessionMessageEntry {
                id: "m1".into(),
                role: MessageRole::Assistant,
                parts: vec![
                    tool_part(
                        "t1",
                        ToolCall::WriteFile {
                            path: "/w/big.bin".into(),
                            content: Some("a".repeat(2 * 1024 * 1024)),
                        },
                        None,
                    ),
                    tool_part(
                        "t2",
                        ToolCall::Exec {
                            command: format!("echo {}", "b".repeat(2 * 1024 * 1024)),
                            description: None,
                        },
                        Some(format!("first line\n{}", "c".repeat(64 * 1024))),
                    ),
                    MessagePart::Error {
                        id: "e3".into(),
                        message: "d".repeat(2 * 1024 * 1024),
                    },
                ],
                created_at: 10,
                device_id: "dev-1".into(),
                status: Some(MessageStatus::Complete),
                continuation_of: None,
                duration_ms: None,
                by_agent: false,
            })
            .unwrap();
        let rebuilt = rebuild_thin_doc(&source).unwrap();
        // Nothing here was fat in the sidecar's sense: t2 already had a ref.
        assert!(rebuilt.sidecar.is_empty());
        let entries = rebuilt.doc.read_entries().unwrap();
        let parts = &entries[0].parts;
        assert!(matches!(
            &parts[0],
            MessagePart::Tool {
                call: ToolCall::WriteFile { content: None, .. },
                ..
            }
        ));
        let MessagePart::Tool {
            call: ToolCall::Exec { command, .. },
            output,
            ..
        } = &parts[1]
        else {
            panic!("expected an Exec tool part");
        };
        assert!(command.len() <= crate::parts::TOOL_CALL_FIELD_MAX_BYTES);
        assert!(command.ends_with('…'));
        assert_eq!(output.as_deref(), Some("first line…"));
        let MessagePart::Error { message, .. } = &parts[2] else {
            panic!("expected an Error part");
        };
        assert!(message.len() <= ERROR_MESSAGE_MAX_BYTES);
        assert!(message.ends_with('…'));
        assert!(rebuilt.doc.export_snapshot().unwrap().len() < 128 * 1024);

        // A second rebuild changes nothing more.
        let again = rebuild_thin_doc(&rebuilt.doc).unwrap();
        assert_eq!(again.doc.read_entries().unwrap(), entries);
    }

    #[test]
    fn rebuild_strips_fat_parts_and_owes_them_to_the_sidecar() {
        let source = SessionDoc::init("chat-w").unwrap();
        source.push_message(&fat_entry("m1")).unwrap();
        source
            .queue_command(&command("c1", SessionCommandStatus::Pending))
            .unwrap();
        source
            .queue_command(&command("c2", SessionCommandStatus::Applied))
            .unwrap();
        let fat_size = source.export_snapshot().unwrap().len();

        let rebuilt = rebuild_thin_doc(&source).unwrap();
        assert_eq!(doc_epoch(&rebuilt.doc), THIN_DOC_EPOCH);
        assert_eq!(doc_epoch(&source), 0);
        assert_eq!((rebuilt.entries, rebuilt.commands_copied), (1, 1));

        // The whale math: the thin doc must be dramatically smaller.
        let thin_size = rebuilt.doc.export_snapshot().unwrap().len();
        assert!(
            thin_size * 2 < fat_size,
            "thin {thin_size} vs fat {fat_size}"
        );

        let entries = rebuilt.doc.read_entries().unwrap();
        match &entries[0].parts[1] {
            MessagePart::Tool {
                output,
                output_ref,
                output_bytes,
                diff,
                diff_ref,
                diff_stats,
                ..
            } => {
                assert_eq!(
                    output.as_deref(),
                    fat_output()
                        .lines()
                        .next()
                        .map(|l| format!("{l}…"))
                        .as_deref()
                );
                assert_eq!(output_ref.as_deref(), Some("chat-w/m1-tool"));
                assert_eq!(*output_bytes, Some(fat_output().len() as u64));
                assert!(diff.is_none());
                assert_eq!(diff_ref.as_deref(), Some("chat-w/m1-tool.diff"));
                let stats = diff_stats.as_ref().unwrap();
                assert_eq!((stats[0].additions, stats[0].deletions), (2, 1));
            }
            other => panic!("unexpected {other:?}"),
        }

        // Everything stripped is owed to the sidecar — nothing is lost.
        assert_eq!(rebuilt.sidecar.len(), 1);
        assert_eq!(rebuilt.sidecar[0].part_id, "m1-tool");
        assert!(rebuilt.sidecar[0].output.as_deref().unwrap().len() > 3000);
        assert_eq!(rebuilt.sidecar[0].diff.as_ref().unwrap().path, "/w/a.rs");

        // Only the unresolved command crossed the epoch.
        let commands = rebuilt.doc.read_commands().unwrap();
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].id, "c1");
    }

    #[test]
    fn rebuild_keeps_an_edit_restarts_marker() {
        use crate::schema::FreshFork;
        let source = SessionDoc::init("chat-w").unwrap();
        source.push_message(&fat_entry("m1")).unwrap();
        source.push_message(&fat_entry("m2")).unwrap();
        let pending = FreshFork {
            through: Some("m1".into()),
            pending: true,
            ..Default::default()
        };
        source.set_fresh_fork(&pending).unwrap();

        let rebuilt = rebuild_thin_doc(&source).unwrap();
        assert_eq!(rebuilt.doc.fresh_fork(), Some(pending.clone()));
        // The entry it names crossed the epoch under the same id.
        let ids: Vec<_> = rebuilt
            .doc
            .read_entries()
            .unwrap()
            .into_iter()
            .map(|entry| entry.id)
            .collect();
        assert_eq!(ids, ["m1", "m2"]);
        // And it lasts through the thin doc's own snapshot (a reload).
        let reloaded = SessionDoc::from_doc(loro::LoroDoc::new());
        reloaded
            .import(&rebuilt.doc.export_snapshot().unwrap())
            .unwrap();
        assert_eq!(reloaded.fresh_fork(), Some(pending));

        // So does the cut before it, known to be an entry or nothing.
        for through in [Some("m1".to_string()), None] {
            let pending = FreshFork {
                through: Some("m2".into()),
                pending: true,
                prior: Some(crate::schema::PriorCut { through }),
            };
            source.set_fresh_fork(&pending).unwrap();
            let rebuilt = rebuild_thin_doc(&source).unwrap();
            assert_eq!(rebuilt.doc.fresh_fork(), Some(pending));
        }

        // A settled one keeps its cut across the epoch too.
        let settled = FreshFork {
            through: Some("m2".into()),
            pending: false,
            ..Default::default()
        };
        source.set_fresh_fork(&settled).unwrap();
        let rebuilt = rebuild_thin_doc(&source).unwrap();
        assert_eq!(rebuilt.doc.fresh_fork(), Some(settled));
    }

    #[test]
    fn rebuild_without_a_marker_or_with_an_unreadable_one_has_none() {
        let source = SessionDoc::init("chat-w").unwrap();
        let rebuilt = rebuild_thin_doc(&source).unwrap();
        assert_eq!(rebuilt.doc.fresh_fork(), None);
        assert!(
            rebuilt
                .doc
                .doc()
                .get_map("meta")
                .get(crate::schema::FRESH_FORK_META_KEY)
                .is_none()
        );

        source
            .doc()
            .get_map("meta")
            .insert(crate::schema::FRESH_FORK_META_KEY, "not json")
            .unwrap();
        source.commit();
        let rebuilt = rebuild_thin_doc(&source).unwrap();
        assert_eq!(rebuilt.doc.fresh_fork(), None);
        assert!(
            rebuilt
                .doc
                .doc()
                .get_map("meta")
                .get(crate::schema::FRESH_FORK_META_KEY)
                .is_none(),
            "an unreadable marker is not carried"
        );
    }

    #[test]
    fn rebuilding_a_thin_doc_is_a_no_op_strip() {
        let source = SessionDoc::init("chat-w").unwrap();
        source.push_message(&fat_entry("m1")).unwrap();
        let first = rebuild_thin_doc(&source).unwrap();
        let second = rebuild_thin_doc(&first.doc).unwrap();
        assert!(
            second.sidecar.is_empty(),
            "already-thin parts owe the sidecar nothing"
        );
        assert_eq!(
            first.doc.read_entries().unwrap(),
            second.doc.read_entries().unwrap()
        );
    }
}
