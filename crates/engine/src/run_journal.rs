//! Per-session on-disk event journal (port of zeron's `run-journal.ts`, JSONL-shaped).
//!
//! One append-only JSONL file per chat under `{data_dir}/journals/{chat_id}.jsonl`; each
//! line is `{"seq": n, "event": AgentEvent}` with a monotonically increasing `seq`. The
//! journal is the durable replay source for live streams (`Subscribe` = replay then tail
//! the broadcast hub) and the crash-recovery gauge: a journal whose LAST event is not
//! `Done` belongs to a run that died mid-stream — boot recovery stamps its doc entry
//! `aborted` and closes the journal with a synthetic `Done`. A turn the engine's own
//! shutdown cut off closes normally, so a `{chat_id}.shutdown` marker beside the
//! journal flags it for the same pick-up on the next boot. A `{chat_id}.owed` marker says
//! the chat's next session is still owed the conversation so far
//! ([`RunJournal::note_history_owed`]).
//!
//! Bounded-window compaction is deferred (whole file kept for now, per M2 scope); a torn
//! trailing line from a crash mid-write is tolerated everywhere.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use zeron_proto::{AgentEvent, DoneStatus, ToolCall};

#[derive(Debug, thiserror::Error)]
pub enum JournalError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JournalLine {
    seq: u64,
    event: AgentEvent,
}

struct ChatJournal {
    file: File,
    next_seq: u64,
    /// When it was last appended to ([`RunJournal::append_clock`]): the
    /// least recently used is the one closed when too many are open.
    last_used: u64,
    /// True when the file ends without a newline (torn write) — the next append
    /// starts with one so the torn line stays isolated.
    needs_newline: bool,
}

/// A chat whose journal is kept in memory alone ([`RunJournal::keep_in_memory`]).
#[derive(Default)]
struct MemoryJournal {
    events: Vec<(u64, AgentEvent)>,
    user_stopped: bool,
    /// Its stop mark is a drain's ([`RunJournal::note_drain_stop`]).
    drain_stopped: bool,
}

/// What the stop marker of a turn a handoff stopped as it left the chat
/// draining holds; the user's is empty.
const DRAIN_STOP_MARK: &str = "drain";

/// How many chats' journals stay open at once. A chat's file closes as its
/// run settles ([`RunJournal::close_file`]), so this is about concurrent runs;
/// past it, the least recently appended-to closes (and reopens, rescanning
/// its tail, on its next append).
const OPEN_FILE_CAP: usize = 64;

/// What every owed mark ([`RunJournal::note_history_owed`]) says, whatever
/// else it holds: the chat it is for.
#[derive(Deserialize)]
struct OwedChat {
    chat: String,
}

/// The extension of an owed mark being written ([`RunJournal::write_owed`]).
const OWED_HALF_EXT: &str = "owed-tmp";

/// Append-only JSONL journal store, one file per chat.
pub struct RunJournal {
    dir: PathBuf,
    /// Held while an owed mark is written, changed or removed: a change
    /// reads the mark it writes over.
    owed_marks: Mutex<()>,
    open_files: Mutex<HashMap<String, ChatJournal>>,
    /// Ticks once per append to a file, under `open_files`.
    append_clock: std::sync::atomic::AtomicU64,
    /// Chats journaled in memory alone (a host's system job): nothing of
    /// theirs is ever written beside the others', so nothing survives the
    /// process and boot recovery never finds them.
    memory: Mutex<HashMap<String, MemoryJournal>>,
}

impl RunJournal {
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, JournalError> {
        let dir = dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir)?;
        Ok(Self {
            dir,
            owed_marks: Mutex::new(()),
            open_files: Mutex::new(HashMap::new()),
            append_clock: std::sync::atomic::AtomicU64::new(0),
            memory: Mutex::new(HashMap::new()),
        })
    }

    fn memory(&self) -> MutexGuard<'_, HashMap<String, MemoryJournal>> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Journal `chat_id` in memory alone from now on, until
    /// [`Self::discard`]: its events, its stop mark; never its revival
    /// ledger or shutdown mark, which exist only for boot recovery. Whatever
    /// it had on disk moves into memory and goes from disk, markers too.
    pub fn keep_in_memory(&self, chat_id: &str) {
        let mut memory = self.memory();
        if memory.contains_key(chat_id) {
            return;
        }
        self.lock().remove(chat_id);
        let path = self.path_for(chat_id);
        let events = read_lines(&path).unwrap_or_default();
        let drain_stopped = self.drain_marked(chat_id);
        let user_stopped = self.stop_path(chat_id).exists() && !drain_stopped;
        self.remove_files(chat_id);
        memory.insert(chat_id.to_string(), MemoryJournal { events, user_stopped, drain_stopped });
    }

    /// Whether `chat_id` is journaled in memory alone.
    pub fn in_memory(&self, chat_id: &str) -> bool {
        self.memory().contains_key(chat_id)
    }

    /// Every file of `chat_id`'s: its journal and its markers.
    fn remove_files(&self, chat_id: &str) {
        for path in [
            self.path_for(chat_id),
            self.attempts_path(chat_id),
            self.shutdown_path(chat_id),
            self.stop_path(chat_id),
            self.owed_path(chat_id),
        ] {
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => tracing::warn!(path = %path.display(), error = %err, "journal file removal failed"),
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, ChatJournal>> {
        self.open_files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn path_for(&self, chat_id: &str) -> PathBuf {
        self.dir.join(format!("{}.jsonl", sanitize_id(chat_id)))
    }

    fn attempts_path(&self, chat_id: &str) -> PathBuf {
        self.dir.join(format!("{}.resume", sanitize_id(chat_id)))
    }

    fn shutdown_path(&self, chat_id: &str) -> PathBuf {
        self.dir.join(format!("{}.shutdown", sanitize_id(chat_id)))
    }

    fn stop_path(&self, chat_id: &str) -> PathBuf {
        self.dir.join(format!("{}.stopped", sanitize_id(chat_id)))
    }

    fn owed_path(&self, chat_id: &str) -> PathBuf {
        self.dir.join(format!("{}.owed", sanitize_id(chat_id)))
    }

    /// Auto-resume revival budget (zeron `resumeAttempt`/`MAX_AUTO_RESUME`):
    /// persisted beside the journal so a run that CRASHES THE ENGINE cannot
    /// revive itself in an infinite boot loop. Stored as `{count} {last_ms}`;
    /// a ledger whose last revival is older than `since_ms` has expired (a
    /// chain from days ago must not refuse today's crash). A bare count (the
    /// older format) never expires.
    pub fn resume_attempts(&self, chat_id: &str, since_ms: i64) -> u32 {
        let Ok(raw) = std::fs::read_to_string(self.attempts_path(chat_id)) else {
            return 0;
        };
        let mut fields = raw.split_whitespace();
        let count = fields.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        match fields.next().and_then(|s| s.parse::<i64>().ok()) {
            Some(last) if last < since_ms => 0,
            _ => count,
        }
    }

    /// Record one revival at `at_ms`, counting on from the unexpired ledger
    /// (`since_ms` as in [`Self::resume_attempts`]); returns the new count.
    pub fn note_resume_attempt(&self, chat_id: &str, at_ms: i64, since_ms: i64) -> u32 {
        let next = self.resume_attempts(chat_id, since_ms) + 1;
        if self.in_memory(chat_id) {
            return next;
        }
        if let Err(err) = std::fs::write(self.attempts_path(chat_id), format!("{next} {at_ms}")) {
            tracing::warn!(chat = %chat_id, error = %err, "resume-attempt ledger write failed");
        }
        next
    }

    /// Mark a chat whose turn the engine's own shutdown cut off (at `at_ms`):
    /// its journal closes with an ordinary `Done{interrupted}`, so this marker
    /// is what tells the next boot the turn was not the user's to end.
    pub fn note_shutdown_interrupt(&self, chat_id: &str, at_ms: i64) {
        if self.in_memory(chat_id) {
            return;
        }
        if let Err(err) = std::fs::write(self.shutdown_path(chat_id), at_ms.to_string()) {
            tracing::warn!(chat = %chat_id, error = %err, "shutdown marker write failed");
        }
    }

    /// Chats marked by [`Self::note_shutdown_interrupt`], with when.
    pub fn shutdown_interrupts(&self) -> Result<Vec<(String, i64)>, JournalError> {
        let mut marked = Vec::new();
        for entry in std::fs::read_dir(&self.dir)? {
            let path = entry?.path();
            if path.extension().and_then(|e| e.to_str()) != Some("shutdown") {
                continue;
            }
            let Some(chat_id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let at = std::fs::read_to_string(&path)
                .ok()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
            marked.push((chat_id.to_string(), at));
        }
        marked.sort();
        Ok(marked)
    }

    pub fn clear_shutdown_interrupt(&self, chat_id: &str) {
        let _ = std::fs::remove_file(self.shutdown_path(chat_id));
    }

    /// Mark a chat whose turn the user stopped. Its journal closes only once
    /// the stopped run settles (seconds later, for a harness slow to let
    /// go): an engine that dies in between leaves a journal that reads as a
    /// crash, and this marker keeps the next boot from reviving the turn.
    pub fn note_user_stop(&self, chat_id: &str) {
        if let Some(chat) = self.memory().get_mut(chat_id) {
            chat.user_stopped = true;
            chat.drain_stopped = false;
            return;
        }
        if let Err(err) = std::fs::write(self.stop_path(chat_id), b"") {
            tracing::warn!(chat = %chat_id, error = %err, "stop marker write failed");
        }
    }

    /// Mark a chat whose turn a handoff stopped as it left the chat draining
    /// (NH-3): as [`Self::note_user_stop`] does, so no boot revives the cut
    /// turn, but as a drain's stop, never read as the user's. A turn the
    /// user stopped already keeps the user's mark.
    pub fn note_drain_stop(&self, chat_id: &str) {
        if let Some(chat) = self.memory().get_mut(chat_id) {
            chat.drain_stopped |= !chat.user_stopped;
            return;
        }
        let path = self.stop_path(chat_id);
        if path.exists() {
            return;
        }
        if let Err(err) = std::fs::write(path, DRAIN_STOP_MARK.as_bytes()) {
            tracing::warn!(chat = %chat_id, error = %err, "drain stop marker write failed");
        }
    }

    /// Whether the stop marker on disk is a drain's.
    fn drain_marked(&self, chat_id: &str) -> bool {
        std::fs::read_to_string(self.stop_path(chat_id)).is_ok_and(|mark| mark.trim() == DRAIN_STOP_MARK)
    }

    /// Whether [`Self::note_user_stop`] marked the chat's last turn: the
    /// user's Stop, never a drain's.
    pub fn user_stopped(&self, chat_id: &str) -> bool {
        if let Some(chat) = self.memory().get(chat_id) {
            return chat.user_stopped;
        }
        self.stop_path(chat_id).exists() && !self.drain_marked(chat_id)
    }

    /// Whether [`Self::note_drain_stop`] marked the chat's last turn.
    pub fn drain_stopped(&self, chat_id: &str) -> bool {
        if let Some(chat) = self.memory().get(chat_id) {
            return chat.drain_stopped;
        }
        self.drain_marked(chat_id)
    }

    /// Whether the chat's last turn was stopped at all, by the user or a
    /// drain: either way it is never revived.
    pub fn stopped(&self, chat_id: &str) -> bool {
        self.user_stopped(chat_id) || self.drain_stopped(chat_id)
    }

    /// Clears the chat's stop mark, the user's or a drain's.
    pub fn clear_user_stop(&self, chat_id: &str) {
        if let Some(chat) = self.memory().get_mut(chat_id) {
            chat.user_stopped = false;
            chat.drain_stopped = false;
            return;
        }
        let _ = std::fs::remove_file(self.stop_path(chat_id));
    }

    /// Mark a chat whose next session is still owed the conversation so far,
    /// `mark` saying how: one JSON object, the session engine's own but for
    /// its `chat`, this chat's id ([`Self::history_owed`] reads no other).
    /// Written before this returns, never on the chat doc's debounced save,
    /// so in order with the events journaled around it: whatever the engine
    /// dies in, the next boot reads the mark with the journal it qualifies.
    ///
    /// Whole or not at all, a power cut included: it is flushed to the disk
    /// before it takes the mark's name. Its taking the name is not, nor are
    /// the journal's lines: a power cut may lose the newest of either, and
    /// leaves the mark before it, or none. An engine that knows no such
    /// marker ignores the file.
    pub fn note_history_owed(&self, chat_id: &str, mark: &str) {
        if self.in_memory(chat_id) {
            return;
        }
        let _marks = self.owed_marks();
        self.write_owed(chat_id, mark);
    }

    /// Replace the chat's owed mark, if it has one, with what `change` makes
    /// of it (`None`: left as it is).
    pub fn change_history_owed(&self, chat_id: &str, change: impl FnOnce(&str) -> Option<String>) {
        let _marks = self.owed_marks();
        if let Some(mark) = self.history_owed(chat_id).as_deref().and_then(change) {
            self.write_owed(chat_id, &mark);
        }
    }

    fn owed_marks(&self) -> MutexGuard<'_, ()> {
        self.owed_marks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Under a name no other write has, this process's or another's, then
    /// under the mark's own.
    fn write_owed(&self, chat_id: &str, mark: &str) {
        static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let half = self.dir.join(format!(
            "{}.{}-{}.{OWED_HALF_EXT}",
            sanitize_id(chat_id),
            std::process::id(),
            WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let written = File::create_new(&half)
            .and_then(|mut file| {
                file.write_all(mark.as_bytes())?;
                file.sync_all()
            })
            .and_then(|()| std::fs::rename(&half, self.owed_path(chat_id)));
        if let Err(err) = written {
            tracing::warn!(chat = %chat_id, error = %err, "owed-history marker write failed");
            let _ = std::fs::remove_file(&half);
        }
    }

    /// The mark [`Self::note_history_owed`] left on the chat, if any.
    pub fn history_owed(&self, chat_id: &str) -> Option<String> {
        read_owed(&self.owed_path(chat_id))
    }

    /// Every mark [`Self::note_history_owed`] left. For a boot, before any is
    /// written: what a write cut short left behind is removed.
    pub fn histories_owed(&self) -> Result<Vec<String>, JournalError> {
        let mut marks = Vec::new();
        for entry in std::fs::read_dir(&self.dir)? {
            let path = entry?.path();
            match path.extension().and_then(|e| e.to_str()) {
                Some("owed") => marks.extend(read_owed(&path)),
                Some(OWED_HALF_EXT) => {
                    let _ = std::fs::remove_file(&path);
                }
                _ => {}
            }
        }
        marks.sort();
        Ok(marks)
    }

    /// The chat's session has the conversation, or its host gives it anew.
    pub fn clear_history_owed(&self, chat_id: &str) {
        let _marks = self.owed_marks();
        let _ = std::fs::remove_file(self.owed_path(chat_id));
    }

    /// A cleanly completed turn resets the budget — only consecutive
    /// crash-revive-crash cycles exhaust it.
    pub fn clear_resume_attempts(&self, chat_id: &str) {
        let _ = std::fs::remove_file(self.attempts_path(chat_id));
    }

    /// Append one event; returns its journal seq.
    pub fn append(&self, chat_id: &str, event: &AgentEvent) -> Result<u64, JournalError> {
        if let Some(chat) = self.memory().get_mut(chat_id) {
            let seq = chat.events.last().map(|(seq, _)| seq + 1).unwrap_or(1);
            chat.events.push((seq, event.clone()));
            return Ok(seq);
        }
        let mut files = self.lock();
        let now = self
            .append_clock
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if !files.contains_key(chat_id) {
            // Bound the open-fd set by closing only the least recently used
            // file: closing is safe (the next append reopens and rescans the
            // tail), but closing them all made every busy chat pay that on
            // its next append once more chats than the cap ran at once.
            if files.len() >= OPEN_FILE_CAP
                && let Some(oldest) = files
                    .iter()
                    .min_by_key(|(_, journal)| journal.last_used)
                    .map(|(chat, _)| chat.clone())
            {
                files.remove(&oldest);
            }
            let path = self.path_for(chat_id);
            let (next_seq, needs_newline) = scan_tail(&path)?;
            let file = OpenOptions::new().create(true).append(true).open(&path)?;
            files.insert(
                chat_id.to_string(),
                ChatJournal {
                    file,
                    next_seq,
                    last_used: now,
                    needs_newline,
                },
            );
        }
        // Entry guaranteed present; avoid unwrap in a library path regardless.
        let Some(journal) = files.get_mut(chat_id) else {
            return Err(JournalError::Io(std::io::Error::other(
                "journal entry vanished under lock",
            )));
        };
        journal.last_used = now;
        let seq = journal.next_seq;
        let line = serde_json::to_string(&JournalLine {
            seq,
            event: event.clone(),
        })?;
        let mut buf = Vec::with_capacity(line.len() + 2);
        if journal.needs_newline {
            buf.push(b'\n');
        }
        buf.extend_from_slice(line.as_bytes());
        buf.push(b'\n');
        journal.file.write_all(&buf)?;
        journal.file.flush()?;
        journal.needs_newline = false;
        journal.next_seq = seq + 1;
        Ok(seq)
    }

    /// Events with `seq > after_seq`, in order. A cursor ahead of the last issued seq is
    /// from a previous era (file replaced) — falls back to a full replay, mirroring zeron.
    pub fn replay(
        &self,
        chat_id: &str,
        after_seq: u64,
    ) -> Result<Vec<(u64, AgentEvent)>, JournalError> {
        let all = match self.memory().get(chat_id) {
            Some(chat) => chat.events.clone(),
            None => {
                let path = self.path_for(chat_id);
                if !path.exists() {
                    return Ok(Vec::new());
                }
                read_lines(&path)?
            }
        };
        let last_seq = all.last().map(|(seq, _)| *seq).unwrap_or(0);
        let from = if after_seq > last_seq { 0 } else { after_seq };
        Ok(all.into_iter().filter(|(seq, _)| *seq > from).collect())
    }

    /// The last event in a chat's journal, if any (ignores a torn tail line).
    pub fn last_event(&self, chat_id: &str) -> Result<Option<(u64, AgentEvent)>, JournalError> {
        if let Some(chat) = self.memory().get(chat_id) {
            return Ok(chat.events.last().cloned());
        }
        last_valid_line(&self.path_for(chat_id))
    }

    /// Valid events newest-first, read backwards from the end of the file — for
    /// callers that want the most recent match and can stop early instead of
    /// materialising the whole journal like `replay` does.
    #[allow(clippy::type_complexity)]
    pub fn events_rev(
        &self,
        chat_id: &str,
    ) -> Result<Box<dyn Iterator<Item = Result<(u64, AgentEvent), JournalError>> + Send>, JournalError> {
        if let Some(chat) = self.memory().get(chat_id) {
            let events: Vec<_> = chat.events.iter().rev().cloned().map(Ok).collect();
            return Ok(Box::new(events.into_iter()));
        }
        Ok(Box::new(RevEvents::open(&self.path_for(chat_id))?))
    }

    /// One tool's call and (once it settled) its result, as the chat's
    /// journal last recorded them — what `ReadToolOutput` serves the whole
    /// output from. A subagent's tools are journaled under the chat that
    /// started it, wrapped in [`AgentEvent::Subagent`]; they are found the
    /// same way. Read newest-first, and only lines naming `tool_id` are
    /// parsed, so a long journal costs a byte scan, not a parse.
    /// `None` when the journal has no such call (an old chat whose journal
    /// is gone, or a chat this device never ran).
    pub fn tool_exchange(
        &self,
        chat_id: &str,
        tool_id: &str,
    ) -> Result<Option<ToolExchange>, JournalError> {
        if let Some(chat) = self.memory().get(chat_id) {
            let mut result: Option<ToolResultRecord> = None;
            for (_, event) in chat.events.iter().rev() {
                let mut event = event;
                while let AgentEvent::Subagent { event: inner, .. } = event {
                    event = inner;
                }
                match event {
                    AgentEvent::ToolResult { id, output, exit_code, is_error, .. }
                        if id == tool_id && result.is_none() =>
                    {
                        result = Some(ToolResultRecord {
                            output: output.clone(),
                            exit_code: *exit_code,
                            is_error: *is_error,
                        });
                    }
                    AgentEvent::ToolCall { id, call } if id == tool_id => {
                        return Ok(Some(ToolExchange { call: call.clone(), result }));
                    }
                    _ => {}
                }
            }
            return Ok(None);
        }
        let path = self.path_for(chat_id);
        let Some(mut lines) = RevLines::open(&path)? else {
            return Ok(None);
        };
        // The id as it is written in a line: a JSON string.
        let needle = serde_json::to_string(tool_id)?;
        let mut result: Option<ToolResultRecord> = None;
        while let Some(raw) = lines.next_line()? {
            if !contains(&raw, needle.as_bytes()) {
                continue;
            }
            let Ok(line) = std::str::from_utf8(&raw) else {
                continue;
            };
            let Some((_, mut event)) = parse_line(&path, line) else {
                continue;
            };
            while let AgentEvent::Subagent { event: inner, .. } = event {
                event = *inner;
            }
            match event {
                AgentEvent::ToolResult {
                    id,
                    output,
                    exit_code,
                    is_error,
                    ..
                } if id == tool_id && result.is_none() => {
                    result = Some(ToolResultRecord {
                        output,
                        exit_code,
                        is_error,
                    });
                }
                AgentEvent::ToolCall { id, call } if id == tool_id => {
                    return Ok(Some(ToolExchange { call, result }));
                }
                _ => {}
            }
        }
        Ok(None)
    }

    /// Whether `session_id`'s last `limit` turn-ends in `chat_id`'s journal
    /// were all turn-silence timeouts ([`zeron_proto::is_turn_silence_error`]),
    /// with none of its turns completing since (B76). Only that session's
    /// own turn-ends count: a stop or any other error of it is passed over,
    /// and so is every other session's turn, so switching provider and back
    /// never makes a stalled session look healthy. A turn that failed with
    /// no error on its end is read by the last one it showed
    /// ([`TurnEndScan`]). Read newest-first, and on disk only lines naming
    /// both the session and a `done` are parsed, and those that may show
    /// such a turn's error, so a long journal costs a byte scan; it stops at
    /// the session's last completed turn. Holds only while journals are whole
    /// files: they are never compacted (see this module's head).
    pub fn is_session_silence_retired(
        &self,
        chat_id: &str,
        session_id: &str,
        limit: usize,
    ) -> Result<bool, JournalError> {
        self.is_session_retired_by(chat_id, session_id, limit, zeron_proto::is_turn_silence_error)
    }

    /// Whether `session_id`'s last `limit` turn-ends in `chat_id`'s journal
    /// were all errors that say the session may be poisoned
    /// ([`zeron_proto::is_poisoned_session_error`]: Google's passing
    /// `400 INVALID_ARGUMENT`, an execution error agy gave up on such as
    /// `could not find doneCh for checkpoint`, media the model or route
    /// cannot take, or any provider refusing the session's own tool-call or
    /// signed-reasoning history), in any mix,
    /// with none of its turns completing since (B96, any harness). Read
    /// exactly as
    /// [`Self::is_session_silence_retired`] reads silences.
    pub fn is_session_poisoned_retired(
        &self,
        chat_id: &str,
        session_id: &str,
        limit: usize,
    ) -> Result<bool, JournalError> {
        self.is_session_poisoned_retired_for(
            zeron_proto::HarnessId::Antigravity,
            chat_id,
            session_id,
            limit,
        )
    }

    /// Harness-scoped [`Self::is_session_poisoned_retired`]: uses
    /// [`zeron_proto::is_poisoned_session_error_for`] so agy execution errors
    /// retire only Antigravity sessions while poisoned-history refusals retire
    /// any harness.
    pub fn is_session_poisoned_retired_for(
        &self,
        harness_id: zeron_proto::HarnessId,
        chat_id: &str,
        session_id: &str,
        limit: usize,
    ) -> Result<bool, JournalError> {
        self.is_session_retired_by(chat_id, session_id, limit, |err| {
            zeron_proto::is_poisoned_session_error_for(harness_id, err)
        })
    }

    /// Whether one of `session_id`'s turn-ends in `chat_id`'s journal was
    /// one of `harness_id`'s known bad-session errors that retire it on the
    /// first strike ([`zeron_proto::is_first_strike_poisoned_error`]: on any
    /// harness, media the model or route cannot take; on Antigravity alone, a
    /// passing `400 INVALID_ARGUMENT`, a lost `doneCh` for a checkpoint, a
    /// passing `404 NOT_FOUND`, or Google's file-decode `400` for a malformed
    /// or corrupted file or image, B96 follow-up 9), with none of its turns
    /// completing since (B96 follow-up 8). Read exactly as
    /// [`Self::is_session_silence_retired`] reads silences: the session's
    /// stops and other errors are passed over.
    pub fn is_session_first_strike_poisoned_retired(
        &self,
        harness_id: zeron_proto::HarnessId,
        chat_id: &str,
        session_id: &str,
    ) -> Result<bool, JournalError> {
        self.is_session_retired_by(chat_id, session_id, 1, |err| {
            zeron_proto::is_first_strike_poisoned_error(harness_id, err)
        })
    }

    /// Whether one of `session_id`'s turn-ends in `chat_id`'s journal since
    /// its last completed turn was the provider refusing a file or image it
    /// could not decode ([`zeron_proto::is_file_decode_error`], B96
    /// follow-up 9): a session retired with that among its failures tells
    /// the fresh one not to reopen the file unchecked. Read as
    /// [`Self::is_session_first_strike_poisoned_retired`] reads.
    pub fn is_session_file_decode_failed(
        &self,
        chat_id: &str,
        session_id: &str,
    ) -> Result<bool, JournalError> {
        self.is_session_retired_by(chat_id, session_id, 1, zeron_proto::is_file_decode_error)
    }

    /// Whether one of `session_id`'s turn-ends in `chat_id`'s journal since
    /// its last completed turn was pill-router refusing media the model or
    /// route cannot take
    /// ([`zeron_proto::is_unsupported_input_modality_error`]): a session
    /// retired with that among its failures tells the fresh one not to pass
    /// such media inline again. Read as
    /// [`Self::is_session_first_strike_poisoned_retired`] reads.
    pub fn is_session_unsupported_modality_failed(
        &self,
        chat_id: &str,
        session_id: &str,
    ) -> Result<bool, JournalError> {
        self.is_session_retired_by(chat_id, session_id, 1, zeron_proto::is_unsupported_input_modality_error)
    }

    /// Whether `session_id`'s last `limit` turn-ends in `chat_id`'s journal
    /// were all an MCP server failing to start for a passing reason of its
    /// own ([`zeron_proto::is_session_mcp_init_error`]: never Pill's own
    /// proxy to it away or busy), with none of its turns
    /// completing since (B97): Antigravity's session can keep failing that
    /// way once its on-disk state is poisoned. Read exactly as
    /// [`Self::is_session_silence_retired`] reads silences.
    pub fn is_session_mcp_init_retired(
        &self,
        chat_id: &str,
        session_id: &str,
        limit: usize,
    ) -> Result<bool, JournalError> {
        self.is_session_retired_by(chat_id, session_id, limit, zeron_proto::is_session_mcp_init_error)
    }

    /// Whether `session_id` replayed a persisted stale error once
    /// ([`zeron_proto::is_stale_quota_replay_error`]: Antigravity's frozen
    /// usage-limit banner or a failed quota checkpoint) with none of its
    /// turns completing since. One is enough: such a session meets the same
    /// failure on every resume. Read exactly as
    /// [`Self::is_session_silence_retired`] reads silences, so the retirement
    /// holds across restarts.
    pub fn is_session_stale_replay_retired(
        &self,
        chat_id: &str,
        session_id: &str,
    ) -> Result<bool, JournalError> {
        self.is_session_retired_by(chat_id, session_id, 1, zeron_proto::is_stale_quota_replay_error)
    }

    /// The Antigravity usage-limit banner
    /// ([`zeron_proto::is_antigravity_quota_banner`]) `session_id`'s newest
    /// turn-end in `chat_id`'s journal errored on, if that is how it ended.
    /// A stop (`Interrupted`) is passed over, as [`Self::is_session_retired_by`]
    /// passes it over: the banner before it is still the session's last word.
    /// `None` when its newest other turn-end is anything else (completed,
    /// another error) or the session has none. The engine compares the next
    /// resumed turn's error with it word for word to tell a replay of the
    /// frozen banner from a genuine limit
    /// ([`zeron_proto::is_stale_quota_banner_replay`]).
    pub fn last_session_quota_banner(
        &self,
        chat_id: &str,
        session_id: &str,
    ) -> Result<Option<String>, JournalError> {
        if session_id.is_empty() {
            return Ok(None);
        }
        let banner = |event: &AgentEvent| -> Option<Option<String>> {
            let AgentEvent::Done { status, error, session_id: Some(id), .. } = event else {
                return None;
            };
            if id != session_id || matches!(status, DoneStatus::Interrupted) {
                return None;
            }
            Some(match (status, error) {
                (DoneStatus::Errored, Some(error)) if zeron_proto::is_antigravity_quota_banner(error) => {
                    Some(error.clone())
                }
                _ => None,
            })
        };
        if let Some(chat) = self.memory().get(chat_id) {
            for (seq, event) in chat.events.iter().rev() {
                if *seq == 0 {
                    continue;
                }
                if let Some(found) = banner(event) {
                    return Ok(found);
                }
            }
            return Ok(None);
        }
        let path = self.path_for(chat_id);
        let Some(mut lines) = RevLines::open(&path)? else {
            return Ok(None);
        };
        let needle = serde_json::to_string(session_id)?;
        while let Some(raw) = lines.next_line()? {
            if !contains(&raw, needle.as_bytes()) || !contains(&raw, b"\"done\"") {
                continue;
            }
            let Ok(line) = std::str::from_utf8(&raw) else {
                continue;
            };
            let Some((seq, event)) = parse_line(&path, line) else {
                continue;
            };
            if seq == 0 {
                continue;
            }
            if let Some(found) = banner(&event) {
                return Ok(found);
            }
        }
        Ok(None)
    }

    /// Whether `session_id`'s last `limit` turn-ends were all errors
    /// `retires` matches, with none of its turns completing since; every
    /// other turn-end of it (a stop, another error) and every other
    /// session's are passed over ([`TurnEndScan`]).
    fn is_session_retired_by(
        &self,
        chat_id: &str,
        session_id: &str,
        limit: usize,
        retires: impl Fn(&str) -> bool,
    ) -> Result<bool, JournalError> {
        if session_id.is_empty() || limit == 0 {
            return Ok(false);
        }
        let mut scan = TurnEndScan { session_id, limit, retires, matched: 0, unsaid: false };
        if let Some(chat) = self.memory().get(chat_id) {
            for (seq, event) in chat.events.iter().rev() {
                if *seq == 0 {
                    continue;
                }
                if let Some(retired) = scan.read(event) {
                    return Ok(retired);
                }
            }
            return Ok(false);
        }
        let path = self.path_for(chat_id);
        let Some(mut lines) = RevLines::open(&path)? else {
            return Ok(false);
        };
        // The id and the event's type as a line writes them: JSON strings.
        let needle = serde_json::to_string(session_id)?;
        while let Some(raw) = lines.next_line()? {
            // Only while a failed turn's error is looked for does any line
            // but the session's own turn-ends matter.
            let read = if scan.unsaid {
                [&b"\"error\""[..], b"\"done\"", b"\"sessionStarted\""].iter().any(|kind| contains(&raw, kind))
            } else {
                contains(&raw, needle.as_bytes()) && contains(&raw, b"\"done\"")
            };
            if !read {
                continue;
            }
            let Ok(line) = std::str::from_utf8(&raw) else {
                continue;
            };
            let Some((seq, event)) = parse_line(&path, line) else {
                continue;
            };
            if seq == 0 {
                continue;
            }
            if let Some(retired) = scan.read(&event) {
                return Ok(retired);
            }
        }
        Ok(false)
    }

    /// Crash-recovery scan: chat ids whose journal's last event is NOT a `Done` — their
    /// runs died mid-stream and need recovery (stamp `aborted`, close the journal).
    pub fn stale_sessions(&self) -> Result<Vec<String>, JournalError> {
        let mut stale = Vec::new();
        for entry in std::fs::read_dir(&self.dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let Some(chat_id) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            // Tail read only: journals reach tens of MB and boot scans every one.
            match last_valid_line(&path)? {
                Some((_, AgentEvent::Done { .. })) | None => {}
                Some(_) => stale.push(chat_id.to_string()),
            }
        }
        stale.sort();
        Ok(stale)
    }

    /// Close `chat_id`'s journal file, if open (its run settled). The next
    /// append reopens it and numbers on from its last line.
    pub fn close_file(&self, chat_id: &str) {
        self.lock().remove(chat_id);
    }

    /// How many chats' journal files are open now.
    #[cfg(test)]
    pub(crate) fn open_file_count(&self) -> usize {
        self.lock().len()
    }

    /// Whether `chat_id`'s journal file is open now.
    #[cfg(test)]
    pub(crate) fn is_open(&self, chat_id: &str) -> bool {
        self.lock().contains_key(chat_id)
    }

    /// Remove a chat's journal entirely: its file and its markers (revival
    /// ledger, shutdown, stop and owed marks), or what memory holds of it. A
    /// deleted chat keeps nothing here.
    pub fn discard(&self, chat_id: &str) -> Result<(), JournalError> {
        self.discard_keeping_owed(chat_id)?;
        let _marks = self.owed_marks();
        remove_if_there(&self.owed_path(chat_id))
    }

    /// [`Self::discard`] for a chat that lives on: its owed mark, which its
    /// next session is still to be given the conversation by, is never
    /// touched.
    pub fn discard_keeping_owed(&self, chat_id: &str) -> Result<(), JournalError> {
        // A chat kept in memory stays so, emptied: a run still settling
        // after its chat was deleted appends its last events to memory,
        // never to a file of its own on disk.
        if let Some(chat) = self.memory().get_mut(chat_id) {
            *chat = MemoryJournal::default();
        }
        self.lock().remove(chat_id);
        let path = self.path_for(chat_id);
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        for marker in [
            self.attempts_path(chat_id),
            self.shutdown_path(chat_id),
            self.stop_path(chat_id),
        ] {
            remove_if_there(&marker)?;
        }
        Ok(())
    }
}

fn remove_if_there(path: &Path) -> Result<(), JournalError> {
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
        _ => Ok(()),
    }
}

/// The owed mark at `path`, a file of its own (never a link's target) that
/// names the chat the path is for: one that named another would be taken
/// for that chat's at every boot, and never cleared.
fn read_owed(path: &Path) -> Option<String> {
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mark = match std::fs::read_to_string(path) {
        Ok(mark) => mark,
        Err(err) => {
            tracing::warn!(path = %path.display(), error = %err, "owed-history marker read failed");
            return None;
        }
    };
    let stem = path.file_stem().and_then(|stem| stem.to_str());
    match serde_json::from_str::<OwedChat>(&mark) {
        Ok(owed) if Some(sanitize_id(&owed.chat).as_str()) == stem => Some(mark),
        Ok(_) => {
            tracing::warn!(path = %path.display(), "owed-history marker of another chat: ignored");
            None
        }
        Err(err) => {
            tracing::warn!(path = %path.display(), error = %err, "owed-history marker could not be read");
            None
        }
    }
}

/// A tool's call and its result, from the journal ([`RunJournal::tool_exchange`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ToolExchange {
    /// The call as last recorded (a harness may refine it in place).
    pub call: ToolCall,
    /// `None` while the tool is still running.
    pub result: Option<ToolResultRecord>,
}

/// What a tool's [`AgentEvent::ToolResult`] carried.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolResultRecord {
    pub output: Option<String>,
    pub exit_code: Option<i32>,
    pub is_error: bool,
}

/// A session's turn-ends as [`RunJournal::is_session_retired_by`] reads them,
/// newest first: how many of its last ones were errors `retires` matches.
///
/// A harness that showed a turn's error ends the turn with none on its `Done`
/// (Claude Code: `Error { message }`, then an errored `Done` with no `error`),
/// so such a turn is read by the last error it showed. Only that turn's own,
/// at its top level: any turn's end or a session's start before one is found
/// ends the look, and a subagent's error is the subagent's.
struct TurnEndScan<'a, F> {
    session_id: &'a str,
    limit: usize,
    retires: F,
    matched: usize,
    /// The turn being read failed and has not said why yet.
    unsaid: bool,
}

impl<F: Fn(&str) -> bool> TurnEndScan<'_, F> {
    /// Reads the event before the last one read: `Some(retired)` once the
    /// session's turn-ends settle it.
    fn read(&mut self, event: &AgentEvent) -> Option<bool> {
        match event {
            AgentEvent::Done { status, error, session_id, .. } => {
                self.unsaid = false;
                if session_id.as_deref() != Some(self.session_id) {
                    return None;
                }
                match (status, error.as_deref().filter(|error| !error.trim().is_empty())) {
                    (DoneStatus::Completed, _) => Some(false),
                    (DoneStatus::Errored, Some(error)) => self.strike(error),
                    (DoneStatus::Errored, None) => {
                        self.unsaid = true;
                        None
                    }
                    _ => None,
                }
            }
            AgentEvent::Error { message } if self.unsaid => {
                self.unsaid = false;
                self.strike(message)
            }
            AgentEvent::SessionStarted { .. } => {
                self.unsaid = false;
                None
            }
            _ => None,
        }
    }

    /// Counts a failed turn's `error`, if it is one that retires.
    fn strike(&mut self, error: &str) -> Option<bool> {
        if !(self.retires)(error) {
            return None;
        }
        self.matched += 1;
        (self.matched >= self.limit).then_some(true)
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

/// Parse every valid line; malformed lines (torn tail writes) are skipped.
fn read_lines(path: &Path) -> Result<Vec<(u64, AgentEvent)>, JournalError> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut out = Vec::new();
    for line in BufReader::new(file).lines() {
        if let Some(parsed) = parse_line(path, &line?) {
            out.push(parsed);
        }
    }
    Ok(out)
}

/// One journal line → `(seq, event)`; blank lines are skipped silently, malformed
/// ones (torn tail writes) with a warning.
fn parse_line(path: &Path, line: &str) -> Option<(u64, AgentEvent)> {
    if line.trim().is_empty() {
        return None;
    }
    match serde_json::from_str::<JournalLine>(line) {
        Ok(parsed) => Some((parsed.seq, parsed.event)),
        Err(err) => {
            tracing::warn!(path = %path.display(), error = %err, "journal: skipping malformed line");
            None
        }
    }
}

/// The last valid event in the file — what `read_lines(path).last()` returns, without
/// reading more than the tail.
fn last_valid_line(path: &Path) -> Result<Option<(u64, AgentEvent)>, JournalError> {
    RevEvents::open(path)?.next().transpose()
}

/// Next seq (last valid seq + 1, starting at 1) and whether the file ends mid-line.
fn scan_tail(path: &Path) -> Result<(u64, bool), JournalError> {
    let Some(mut lines) = RevLines::open(path)? else {
        return Ok((1, false));
    };
    let needs_newline = lines.ends_mid_line()?;
    let next_seq = RevEvents::from_lines(path, Some(lines))
        .next()
        .transpose()?
        .map(|(seq, _)| seq + 1)
        .unwrap_or(1);
    Ok((next_seq, needs_newline))
}

/// First tail-read size. Journal lines are usually far shorter; a longer line grows the
/// read geometrically, so a multi-MB line costs O(len) rather than O(len²).
const TAIL_CHUNK: usize = 64 * 1024;

/// Raw lines of a file, last to first, read backwards in chunks — memory is bounded by
/// the longest line rather than the file. `\n` separators are stripped (a preceding `\r`
/// is left in place; JSON parsing treats it as whitespace), so a file ending in `\n`
/// yields an empty line first, which callers skip like any blank line.
struct RevLines {
    file: File,
    /// File offset of `buf[0]`; bytes before it have not been read yet.
    pos: u64,
    /// Read but not yet yielded: the file's bytes `[pos, pos + buf.len())`.
    buf: Vec<u8>,
    finished: bool,
}

impl RevLines {
    /// `None` when the file does not exist (an empty journal, as `read_lines` treats it).
    fn open(path: &Path) -> std::io::Result<Option<Self>> {
        let file = match File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let pos = file.metadata()?.len();
        Ok(Some(Self {
            file,
            pos,
            buf: Vec::new(),
            finished: false,
        }))
    }

    /// Prepend the previous chunk of the file to `buf` (at least as large as `buf`).
    fn fill(&mut self) -> std::io::Result<()> {
        let want = TAIL_CHUNK.max(self.buf.len()) as u64;
        let n = want.min(self.pos);
        self.pos -= n;
        let mut chunk = vec![0u8; n as usize];
        self.file.seek(SeekFrom::Start(self.pos))?;
        self.file.read_exact(&mut chunk)?;
        chunk.extend_from_slice(&self.buf);
        self.buf = chunk;
        Ok(())
    }

    /// True when the file is non-empty and its last byte is not `\n` (a torn write).
    /// Call before the first `next_line`.
    fn ends_mid_line(&mut self) -> std::io::Result<bool> {
        if self.buf.is_empty() && self.pos > 0 {
            self.fill()?;
        }
        Ok(self.buf.last().is_some_and(|b| *b != b'\n'))
    }

    fn next_line(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        loop {
            if self.finished {
                return Ok(None);
            }
            if let Some(i) = self.buf.iter().rposition(|b| *b == b'\n') {
                let line = self.buf.split_off(i + 1);
                self.buf.truncate(i);
                return Ok(Some(line));
            }
            if self.pos == 0 {
                self.finished = true;
                return Ok(Some(std::mem::take(&mut self.buf)));
            }
            self.fill()?;
        }
    }
}

/// Valid journal events newest-first: `read_lines` in reverse, with the same
/// blank/malformed-line skipping, reading only as far back as the caller iterates.
struct RevEvents {
    path: PathBuf,
    /// `None` once exhausted, after an I/O error, or when the file does not exist.
    lines: Option<RevLines>,
}

impl RevEvents {
    fn open(path: &Path) -> Result<Self, JournalError> {
        Ok(Self::from_lines(path, RevLines::open(path)?))
    }

    fn from_lines(path: &Path, lines: Option<RevLines>) -> Self {
        Self {
            path: path.to_path_buf(),
            lines,
        }
    }
}

impl Iterator for RevEvents {
    type Item = Result<(u64, AgentEvent), JournalError>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let raw = match self.lines.as_mut()?.next_line() {
                Ok(Some(raw)) => raw,
                Ok(None) => {
                    self.lines = None;
                    return None;
                }
                Err(err) => {
                    self.lines = None;
                    return Some(Err(err.into()));
                }
            };
            // A torn write can split a multi-byte char: treat it as malformed too.
            let Ok(line) = std::str::from_utf8(&raw) else {
                tracing::warn!(path = %self.path.display(), "journal: skipping non-UTF-8 line");
                continue;
            };
            if let Some(parsed) = parse_line(&self.path, line) {
                return Some(Ok(parsed));
            }
        }
    }
}

/// Journal (`.jsonl`), resume-budget (`.resume`) and owed-history (`.owed`)
/// paths for `chat_id` under an arbitrary journals directory — profile import
/// copies these files between profiles without opening a `RunJournal`.
pub fn journal_paths(dir: &Path, chat_id: &str) -> (PathBuf, PathBuf, PathBuf) {
    let stem = sanitize_id(chat_id);
    (
        dir.join(format!("{stem}.jsonl")),
        dir.join(format!("{stem}.resume")),
        dir.join(format!("{stem}.owed")),
    )
}

/// Chat ids become file names; anything outside a conservative set is replaced so a
/// hostile id cannot traverse paths. (Ids are uuids in practice.)
fn sanitize_id(chat_id: &str) -> String {
    chat_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use zeron_proto::DoneStatus;

    fn text(s: &str) -> AgentEvent {
        AgentEvent::TextDelta { text: s.into() }
    }

    fn done() -> AgentEvent {
        AgentEvent::Done {
            status: DoneStatus::Completed,
            result: None,
            error: None,
            session_id: None,
        }
    }

    /// A system job's chat is journaled in memory alone: it replays and
    /// tails as any other, yet nothing of it is ever on disk, so a crash
    /// mid-job leaves nothing for boot recovery to revive.
    #[test]
    fn a_chat_kept_in_memory_writes_nothing_and_is_never_stale() {
        let dir = tempfile::tempdir().unwrap();
        let journal = RunJournal::open(dir.path()).unwrap();
        // Whatever it had on disk moves into memory and leaves the disk.
        journal.append("job", &text("before")).unwrap();
        journal.note_resume_attempt("job", 1, 0);
        journal.note_history_owed("job", "{}");
        journal.keep_in_memory("job");
        assert!(journal.in_memory("job"));
        assert_eq!(journal.append("job", &text("sealed words")).unwrap(), 2);
        journal.note_user_stop("job");
        journal.note_shutdown_interrupt("job", 5);
        journal.note_resume_attempt("job", 9, 0);
        journal.note_history_owed("job", "{}");
        assert!(journal.user_stopped("job"));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "nothing on disk");
        assert_eq!(journal.replay("job", 0).unwrap().len(), 2);
        assert_eq!(journal.replay("job", 1).unwrap().len(), 1);
        assert_eq!(journal.last_event("job").unwrap().map(|(seq, _)| seq), Some(2));
        assert_eq!(journal.events_rev("job").unwrap().count(), 2);
        // Cut mid-stream (no `Done`), yet nothing for a boot to find.
        assert!(journal.stale_sessions().unwrap().is_empty());
        assert!(journal.shutdown_interrupts().unwrap().is_empty());
        // A new process (a crash and restart) sees nothing of it at all.
        let after_crash = RunJournal::open(dir.path()).unwrap();
        assert!(after_crash.replay("job", 0).unwrap().is_empty());
        assert!(after_crash.stale_sessions().unwrap().is_empty());
        // Deleted, it is gone from memory too, and a run still settling
        // after its chat was deleted writes nothing to disk either.
        journal.discard("job").unwrap();
        assert!(journal.replay("job", 0).unwrap().is_empty());
        journal.append("job", &done()).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "still nothing on disk");
    }

    /// A settled chat's file closes; its next append reopens it and numbers
    /// on from its last line, with no gap and no repeat.
    #[test]
    fn a_closed_file_reopens_and_numbers_on() {
        let dir = tempfile::tempdir().unwrap();
        let journal = RunJournal::open(dir.path()).unwrap();
        assert_eq!(journal.append("chat", &text("a")).unwrap(), 1);
        assert_eq!(journal.append("chat", &text("b")).unwrap(), 2);
        assert!(journal.is_open("chat"));
        journal.close_file("chat");
        assert!(!journal.is_open("chat"));
        assert_eq!(journal.open_file_count(), 0);
        // Closing what is not open is nothing.
        journal.close_file("chat");
        journal.close_file("never");
        assert_eq!(journal.append("chat", &text("c")).unwrap(), 3);
        let seqs: Vec<u64> = journal.replay("chat", 0).unwrap().into_iter().map(|(seq, _)| seq).collect();
        assert_eq!(seqs, [1, 2, 3]);
    }

    /// Past the cap, only the least recently appended-to file closes: the
    /// busy chats keep theirs, and every chat numbers on unbroken.
    #[test]
    fn past_the_cap_only_the_least_recently_used_file_closes() {
        let dir = tempfile::tempdir().unwrap();
        let journal = RunJournal::open(dir.path()).unwrap();
        for i in 0..OPEN_FILE_CAP {
            journal.append(&format!("chat-{i}"), &text("a")).unwrap();
        }
        assert_eq!(journal.open_file_count(), OPEN_FILE_CAP);
        // chat-0 is busy again: chat-1 is now the least recently used.
        journal.append("chat-0", &text("b")).unwrap();
        journal.append("newcomer", &text("a")).unwrap();
        assert_eq!(journal.open_file_count(), OPEN_FILE_CAP);
        assert!(journal.is_open("chat-0"), "the busy chat keeps its file");
        assert!(!journal.is_open("chat-1"), "the least recently used closed");
        for i in 2..OPEN_FILE_CAP {
            assert!(journal.is_open(&format!("chat-{i}")), "chat-{i} kept its file");
        }
        // Many more chats than the cap: never more files than it.
        for round in 0..3 {
            for i in 0..(OPEN_FILE_CAP + 10) {
                journal.append(&format!("chat-{i}"), &text(&format!("r{round}"))).unwrap();
                assert!(journal.open_file_count() <= OPEN_FILE_CAP);
            }
        }
        // The evicted chat numbered on across its reopen.
        let seqs: Vec<u64> = journal.replay("chat-1", 0).unwrap().into_iter().map(|(seq, _)| seq).collect();
        assert_eq!(seqs, [1, 2, 3, 4]);
        let seqs: Vec<u64> = journal.replay("chat-0", 0).unwrap().into_iter().map(|(seq, _)| seq).collect();
        assert_eq!(seqs, [1, 2, 3, 4, 5]);
    }

    /// NH-3 Review 2b: a turn a handoff stopped as it left its chat
    /// draining is marked as a drain's stop, never the user's: either way
    /// the turn reads as stopped (no boot revives it), and the mark clears
    /// as the user's does. A user's Stop already there is never made a
    /// drain's; one after a drain's is the user's. In memory alike.
    #[test]
    fn a_drain_stop_is_marked_apart_from_the_users() {
        let dir = tempfile::tempdir().unwrap();
        let journal = RunJournal::open(dir.path()).unwrap();
        journal.append("chat", &text("a")).unwrap();
        journal.note_drain_stop("chat");
        assert!(journal.drain_stopped("chat") && !journal.user_stopped("chat") && journal.stopped("chat"));
        journal.clear_user_stop("chat");
        assert!(!journal.drain_stopped("chat") && !journal.stopped("chat"));
        journal.note_user_stop("chat");
        journal.note_drain_stop("chat");
        assert!(journal.user_stopped("chat") && !journal.drain_stopped("chat"), "the user's Stop stays the user's");
        journal.clear_user_stop("chat");
        journal.note_drain_stop("chat");
        journal.note_user_stop("chat");
        assert!(journal.user_stopped("chat") && !journal.drain_stopped("chat"));
        journal.clear_user_stop("chat");

        // Moved into memory, its mark goes with it, still a drain's.
        journal.note_drain_stop("chat");
        journal.keep_in_memory("chat");
        assert!(journal.drain_stopped("chat") && !journal.user_stopped("chat") && journal.stopped("chat"));
        journal.clear_user_stop("chat");
        assert!(!journal.stopped("chat"));
        journal.note_user_stop("chat");
        journal.note_drain_stop("chat");
        assert!(journal.user_stopped("chat") && !journal.drain_stopped("chat"));
    }

    #[test]
    fn discard_takes_a_chats_markers_with_its_journal() {
        let dir = tempfile::tempdir().unwrap();
        let journal = RunJournal::open(dir.path()).unwrap();
        journal.append("chat", &text("a")).unwrap();
        journal.note_resume_attempt("chat", 1, 0);
        journal.note_shutdown_interrupt("chat", 2);
        journal.note_user_stop("chat");
        journal.note_history_owed("chat", "{}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 5);
        journal.discard("chat").unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        journal.discard("chat").unwrap();
    }

    #[test]
    fn appends_are_monotonic_and_replayable() {
        let dir = tempfile::tempdir().unwrap();
        let journal = RunJournal::open(dir.path()).unwrap();
        assert_eq!(journal.append("chat-1", &text("a")).unwrap(), 1);
        assert_eq!(journal.append("chat-1", &text("b")).unwrap(), 2);
        assert_eq!(journal.append("chat-1", &done()).unwrap(), 3);

        let all = journal.replay("chat-1", 0).unwrap();
        assert_eq!(all.len(), 3);
        let after = journal.replay("chat-1", 2).unwrap();
        assert_eq!(after.len(), 1);
        assert!(matches!(after[0].1, AgentEvent::Done { .. }));
        // Era fallback: cursor ahead of last seq replays everything.
        assert_eq!(journal.replay("chat-1", 99).unwrap().len(), 3);
    }

    #[test]
    fn seq_continues_across_reopen() {
        let dir = tempfile::tempdir().unwrap();
        {
            let journal = RunJournal::open(dir.path()).unwrap();
            journal.append("chat-1", &text("a")).unwrap();
        }
        let journal = RunJournal::open(dir.path()).unwrap();
        assert_eq!(journal.append("chat-1", &text("b")).unwrap(), 2);
    }

    #[test]
    fn stale_scan_flags_journals_without_terminal_done() {
        let dir = tempfile::tempdir().unwrap();
        let journal = RunJournal::open(dir.path()).unwrap();
        journal.append("dead", &text("partial")).unwrap();
        journal.append("clean", &text("full")).unwrap();
        journal.append("clean", &done()).unwrap();
        assert_eq!(journal.stale_sessions().unwrap(), vec!["dead".to_string()]);
        // Closing the stale journal with a Done clears the flag.
        journal.append("dead", &done()).unwrap();
        assert!(journal.stale_sessions().unwrap().is_empty());
    }

    #[test]
    fn resume_ledger_counts_on_and_expires() {
        let dir = tempfile::tempdir().unwrap();
        let journal = RunJournal::open(dir.path()).unwrap();
        assert_eq!(journal.resume_attempts("chat-1", 0), 0);
        assert_eq!(journal.note_resume_attempt("chat-1", 1_000, 0), 1);
        assert_eq!(journal.note_resume_attempt("chat-1", 2_000, 0), 2);
        assert_eq!(journal.resume_attempts("chat-1", 2_000), 2);
        // The last revival is older than the window: the chain has expired.
        assert_eq!(journal.resume_attempts("chat-1", 2_001), 0);
        assert_eq!(journal.note_resume_attempt("chat-1", 9_000, 5_000), 1);
        journal.clear_resume_attempts("chat-1");
        assert_eq!(journal.resume_attempts("chat-1", 0), 0);
        // The older bare-count format still counts, and never expires.
        std::fs::write(dir.path().join("chat-2.resume"), "3").unwrap();
        assert_eq!(journal.resume_attempts("chat-2", i64::MAX), 3);
    }

    #[test]
    fn shutdown_markers_list_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        let journal = RunJournal::open(dir.path()).unwrap();
        journal.append("chat-b", &done()).unwrap();
        journal.note_shutdown_interrupt("chat-b", 42);
        journal.note_shutdown_interrupt("chat-a", 7);
        assert_eq!(
            journal.shutdown_interrupts().unwrap(),
            vec![("chat-a".to_string(), 7), ("chat-b".to_string(), 42)]
        );
        // A marker never makes a closed journal stale.
        assert!(journal.stale_sessions().unwrap().is_empty());
        journal.clear_shutdown_interrupt("chat-a");
        assert_eq!(
            journal.shutdown_interrupts().unwrap(),
            vec![("chat-b".to_string(), 42)]
        );
    }

    fn owed(chat: &str, says: &str) -> String {
        format!(r#"{{"chat":"{chat}","says":"{says}"}}"#)
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// An owed mark is there the moment it is made, replaced whole, read by
    /// the next process, never taken for a journal or another marker, and
    /// gone once cleared.
    #[test]
    fn owed_marks_outlive_the_process_until_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let journal = RunJournal::open(dir.path()).unwrap();
        journal.append("chat", &done()).unwrap();
        assert_eq!(journal.history_owed("chat"), None);
        journal.change_history_owed("chat", |_| panic!("there is none to change"));
        journal.note_history_owed("chat", &owed("chat", "first, and longer"));
        journal.note_history_owed("chat", &owed("chat", "second"));
        journal.change_history_owed("chat", |_| None);
        journal.note_history_owed("a/b", &owed("a/b", "also"));

        let next = RunJournal::open(dir.path()).unwrap();
        assert_eq!(next.history_owed("chat"), Some(owed("chat", "second")));
        assert_eq!(next.histories_owed().unwrap(), [owed("a/b", "also"), owed("chat", "second")]);
        assert!(next.stale_sessions().unwrap().is_empty());
        assert!(next.shutdown_interrupts().unwrap().is_empty());
        assert!(!next.stopped("chat"));
        next.change_history_owed("chat", |mark| Some(mark.replace("second", "third")));
        assert_eq!(next.history_owed("chat"), Some(owed("chat", "third")));

        next.clear_history_owed("chat");
        next.clear_history_owed("chat");
        assert_eq!(next.history_owed("chat"), None);
        assert_eq!(files(dir.path()), ["a_b.owed", "chat.jsonl"]);
    }

    /// Marks made of one chat at once, each of a process's own threads or of
    /// another journal on the same folder, never tear or lose one another's
    /// half: one of them stands, whole, and no half is left. What a crash
    /// left of one goes at the next boot.
    #[test]
    fn owed_marks_written_at_once_leave_one_whole() {
        let dir = tempfile::tempdir().unwrap();
        let journals = [RunJournal::open(dir.path()).unwrap(), RunJournal::open(dir.path()).unwrap()];
        std::thread::scope(|scope| {
            for writer in 0..8 {
                let journal = &journals[writer % 2];
                scope.spawn(move || {
                    for n in 0..25 {
                        journal.note_history_owed("chat", &owed("chat", &format!("{writer}-{n}").repeat(200)));
                        assert!(journal.history_owed("chat").is_some(), "whole at any moment");
                    }
                });
            }
        });
        assert_eq!(files(dir.path()), ["chat.owed"]);
        std::fs::write(dir.path().join("chat.1-0.owed-tmp"), "{\"ch").unwrap();
        assert_eq!(journals[0].histories_owed().unwrap().len(), 1);
        assert_eq!(files(dir.path()), ["chat.owed"]);
    }

    /// Only a file of the chat's own is its mark: not one that names another
    /// chat, a torn one, a folder, nor a link to one that would be.
    #[test]
    fn a_foreign_owed_mark_is_no_chats() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let journal = RunJournal::open(dir.path()).unwrap();
        std::fs::write(dir.path().join("foo.owed"), owed("other", "poison")).unwrap();
        std::fs::write(dir.path().join("torn.owed"), "{\"chat\":\"to").unwrap();
        std::fs::create_dir(dir.path().join("folder.owed")).unwrap();
        #[cfg(unix)]
        {
            let target = elsewhere.path().join("linked");
            std::fs::write(&target, owed("linked", "elsewhere")).unwrap();
            std::os::unix::fs::symlink(&target, dir.path().join("linked.owed")).unwrap();
        }
        drop(elsewhere);
        assert!(journal.histories_owed().unwrap().is_empty());
        for chat in ["foo", "other", "torn", "folder", "linked"] {
            assert_eq!(journal.history_owed(chat), None, "{chat}");
        }
    }

    /// Discarded for a chat that lives on, its journal goes and its owed mark
    /// is left as it is, the very same file; for a deleted one both go.
    #[test]
    fn a_discard_that_keeps_the_owed_mark_never_touches_it() {
        let dir = tempfile::tempdir().unwrap();
        let journal = RunJournal::open(dir.path()).unwrap();
        journal.append("chat", &text("a")).unwrap();
        journal.note_user_stop("chat");
        journal.note_history_owed("chat", &owed("chat", "kept"));
        #[cfg(unix)]
        let inode = |path: &Path| std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(path).unwrap());
        #[cfg(unix)]
        let (before, _held) = {
            let path = dir.path().join("chat.owed");
            // Held open, so its number is not given to another file.
            (inode(&path), File::open(&path).unwrap())
        };
        journal.discard_keeping_owed("chat").unwrap();
        assert_eq!(files(dir.path()), ["chat.owed"]);
        assert_eq!(journal.history_owed("chat"), Some(owed("chat", "kept")));
        #[cfg(unix)]
        assert_eq!(inode(&dir.path().join("chat.owed")), before, "never removed and made again");
        journal.discard("chat").unwrap();
        assert!(files(dir.path()).is_empty());
    }

    #[test]
    fn torn_tail_line_is_tolerated() {
        let dir = tempfile::tempdir().unwrap();
        {
            let journal = RunJournal::open(dir.path()).unwrap();
            journal.append("chat-1", &text("a")).unwrap();
        }
        // Simulate a crash mid-write: garbage with no trailing newline.
        let path = dir.path().join("chat-1.jsonl");
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"{\"seq\":2,\"event\":{\"type\":\"textD")
            .unwrap();
        drop(f);

        let journal = RunJournal::open(dir.path()).unwrap();
        assert_eq!(journal.replay("chat-1", 0).unwrap().len(), 1);
        assert_eq!(journal.append("chat-1", &text("b")).unwrap(), 2);
        let all = journal.replay("chat-1", 0).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].0, 2);
    }

    fn line(seq: u64, event: AgentEvent) -> String {
        serde_json::to_string(&JournalLine { seq, event }).unwrap()
    }

    fn rev_lines(path: &Path) -> Vec<Vec<u8>> {
        let Some(mut lines) = RevLines::open(path).unwrap() else {
            return Vec::new();
        };
        std::iter::from_fn(|| lines.next_line().unwrap()).collect()
    }

    /// Journal contents covering the tail reader's edge cases; each must read the same
    /// backwards as the full forward parse did.
    fn tail_cases() -> Vec<(&'static str, Vec<u8>)> {
        let huge = "x".repeat(5 * TAIL_CHUNK + 123);
        let a = line(1, text("a"));
        let b = line(2, text("b"));
        let big = line(3, text(&huge));
        let fin = line(4, done());
        vec![
            ("empty", Vec::new()),
            ("only-newlines", b"\n\n\r\n  \n".to_vec()),
            ("trailing-newline", format!("{a}\n{b}\n").into_bytes()),
            ("no-trailing-newline", format!("{a}\n{b}").into_bytes()),
            ("crlf", format!("{a}\r\n{b}\r\n").into_bytes()),
            (
                "blank-lines-at-end",
                format!("{a}\n{b}\n\n  \n").into_bytes(),
            ),
            (
                "garbage-last-line",
                format!("{a}\n{b}\n{{\"seq\":3,\"event\":{{\"type\":\"textD").into_bytes(),
            ),
            (
                "garbage-then-newline",
                format!("{a}\n{b}\nnot json\n\n").into_bytes(),
            ),
            ("all-garbage", b"nope\n{\"seq\":\nstill nope".to_vec()),
            (
                "multi-chunk-last-line",
                format!("{a}\n{big}\n").into_bytes(),
            ),
            (
                "multi-chunk-last-line-unterminated",
                format!("{a}\n{big}").into_bytes(),
            ),
            (
                "multi-chunk-middle-line",
                format!("{a}\n{big}\n{fin}\n").into_bytes(),
            ),
            (
                "multi-chunk-garbage-tail",
                format!("{a}\n{b}\n{}", &big[..big.len() - 7]).into_bytes(),
            ),
            ("multi-chunk-only-line", big.clone().into_bytes()),
        ]
    }

    #[test]
    fn rev_lines_are_forward_lines_reversed() {
        let dir = tempfile::tempdir().unwrap();
        for (name, bytes) in tail_cases() {
            let path = dir.path().join(format!("{name}.jsonl"));
            std::fs::write(&path, &bytes).unwrap();
            let mut expected: Vec<Vec<u8>> =
                bytes.split(|b| *b == b'\n').map(<[u8]>::to_vec).collect();
            expected.reverse();
            assert_eq!(rev_lines(&path), expected, "{name}");
        }
        assert!(rev_lines(&dir.path().join("missing.jsonl")).is_empty());
    }

    #[test]
    fn tail_reads_match_a_full_forward_parse() {
        let dir = tempfile::tempdir().unwrap();
        for (name, bytes) in tail_cases() {
            let path = dir.path().join(format!("{name}.jsonl"));
            std::fs::write(&path, &bytes).unwrap();
            let all = read_lines(&path).unwrap();

            // Every valid event, newest-first.
            let mut expected = all.clone();
            expected.reverse();
            let rev: Vec<_> = RevEvents::open(&path)
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            assert_eq!(rev, expected, "{name}");

            assert_eq!(
                last_valid_line(&path).unwrap(),
                all.last().cloned(),
                "{name}"
            );
            let old_scan_tail = (
                all.last().map(|(seq, _)| seq + 1).unwrap_or(1),
                bytes.last().is_some_and(|b| *b != b'\n'),
            );
            assert_eq!(scan_tail(&path).unwrap(), old_scan_tail, "{name}");
        }
        let missing = dir.path().join("missing.jsonl");
        assert_eq!(last_valid_line(&missing).unwrap(), None);
        assert_eq!(scan_tail(&missing).unwrap(), (1, false));
    }

    #[test]
    fn stale_sessions_unchanged_by_tail_reads() {
        let dir = tempfile::tempdir().unwrap();
        for (name, bytes) in tail_cases() {
            std::fs::write(dir.path().join(format!("{name}.jsonl")), bytes).unwrap();
        }
        std::fs::write(dir.path().join("ignored.resume"), "2").unwrap();
        let journal = RunJournal::open(dir.path()).unwrap();

        // The pre-tail-read implementation: full parse, inspect the last event.
        let mut expected = Vec::new();
        for entry in std::fs::read_dir(dir.path()).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let last = read_lines(&path).unwrap().into_iter().next_back();
            if matches!(last, Some((_, ref event)) if !matches!(event, AgentEvent::Done { .. })) {
                expected.push(path.file_stem().unwrap().to_str().unwrap().to_string());
            }
        }
        expected.sort();
        assert_eq!(journal.stale_sessions().unwrap(), expected);
        assert!(expected.contains(&"multi-chunk-garbage-tail".to_string()));
        assert!(!expected.contains(&"multi-chunk-middle-line".to_string()));
    }

    #[test]
    fn append_after_multi_chunk_torn_tail_isolates_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chat-1.jsonl");
        let big = line(7, text(&"y".repeat(3 * TAIL_CHUNK)));
        std::fs::write(
            &path,
            format!("{}\n{}", line(6, text("a")), &big[..big.len() / 2]),
        )
        .unwrap();
        let journal = RunJournal::open(dir.path()).unwrap();
        assert_eq!(journal.append("chat-1", &text("b")).unwrap(), 7);
        assert!(matches!(
            journal.last_event("chat-1").unwrap(),
            Some((7, AgentEvent::TextDelta { .. }))
        ));
        assert_eq!(journal.replay("chat-1", 0).unwrap().len(), 2);
    }

    #[test]
    fn non_utf8_tail_line_is_skipped_as_malformed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chat-1.jsonl");
        let mut bytes = format!("{}\n", line(1, done())).into_bytes();
        // A torn write that split a multi-byte char.
        bytes
            .extend_from_slice(b"{\"seq\":2,\"event\":{\"type\":\"textDelta\",\"text\":\"\xE2\x82");
        std::fs::write(&path, bytes).unwrap();
        let journal = RunJournal::open(dir.path()).unwrap();
        assert!(matches!(
            journal.last_event("chat-1").unwrap(),
            Some((1, AgentEvent::Done { .. }))
        ));
        assert!(journal.stale_sessions().unwrap().is_empty());
    }

    fn turn_end(status: DoneStatus, error: Option<&str>, session: &str) -> AgentEvent {
        AgentEvent::Done {
            status,
            result: None,
            error: error.map(Into::into),
            session_id: Some(session.into()),
        }
    }

    /// B76: a session is retired by its own turn-ends alone, on disk and in
    /// memory alike.
    #[test]
    fn a_session_is_retired_by_its_own_silences_alone() {
        let silent = zeron_proto::turn_silence_error("Antigravity", "stopped responding", "10 min");
        let silence = |session: &str| turn_end(DoneStatus::Errored, Some(&silent), session);
        let completed = |session: &str| turn_end(DoneStatus::Completed, None, session);
        let stopped = |session: &str| turn_end(DoneStatus::Interrupted, None, session);
        let failed = |session: &str| turn_end(DoneStatus::Errored, Some("429 Too Many Requests"), session);
        for in_memory in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let journal = RunJournal::open(dir.path()).unwrap();
            let chat = "chat";
            if in_memory {
                journal.keep_in_memory(chat);
            }
            let retired = |session: &str| journal.is_session_silence_retired(chat, session, 2).unwrap();
            assert!(!retired("s1"), "no journal yet");
            journal.append(chat, &completed("s1")).unwrap();
            journal.append(chat, &silence("s1")).unwrap();
            assert!(!retired("s1"), "one silence is kept");
            // Another session's completed turn, a stop and an ordinary error
            // in between are passed over.
            journal.append(chat, &completed("s2")).unwrap();
            journal.append(chat, &stopped("s1")).unwrap();
            journal.append(chat, &failed("s1")).unwrap();
            journal.append(chat, &silence("s1")).unwrap();
            assert!(retired("s1"), "in_memory={in_memory}");
            assert!(!retired("s2"));
            assert!(!retired("s3"), "a session never journaled");
            assert!(!retired(""));
            // A session's own completed turn ends its streak.
            journal.append(chat, &completed("s1")).unwrap();
            journal.append(chat, &silence("s1")).unwrap();
            assert!(!retired("s1"));
            // A subagent's turn-ends are its own, never its parent session's.
            for _ in 0..2 {
                let nested = AgentEvent::Subagent { parent_tool_use_id: "t".into(), event: Box::new(silence("s2")) };
                journal.append(chat, &nested).unwrap();
            }
            assert!(!retired("s2"));
        }
    }

    /// B96: two passing `INVALID_ARGUMENT` turn-ends of a session in a row
    /// retire it; a silence, a permanent refusal and other sessions' turns
    /// are passed over, and a completed turn of its own ends the streak.
    #[test]
    fn a_session_is_retired_by_its_own_refusals_alone() {
        let refused = |session: &str| {
            turn_end(
                DoneStatus::Errored,
                Some("Antigravity ended the turn on a provider error: Request contains an invalid argument."),
                session,
            )
        };
        let payload = |session: &str| {
            turn_end(
                DoneStatus::Errored,
                Some("Invalid JSON payload received. Unknown name \"mode\": Request contains an invalid argument."),
                session,
            )
        };
        let silent = zeron_proto::turn_silence_error("Antigravity", "stopped responding", "10 min");
        let completed = |session: &str| turn_end(DoneStatus::Completed, None, session);
        for in_memory in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let journal = RunJournal::open(dir.path()).unwrap();
            let chat = "chat";
            if in_memory {
                journal.keep_in_memory(chat);
            }
            let retired = |session: &str| journal.is_session_poisoned_retired(chat, session, 2).unwrap();
            journal.append(chat, &refused("s1")).unwrap();
            assert!(!retired("s1"), "one refusal is kept");
            journal.append(chat, &payload("s1")).unwrap();
            journal.append(chat, &turn_end(DoneStatus::Errored, Some(&silent), "s1")).unwrap();
            journal.append(chat, &completed("s2")).unwrap();
            assert!(!retired("s1"), "a permanent refusal and a silence count for nothing");
            assert!(!journal.is_session_silence_retired(chat, "s1", 2).unwrap());
            journal.append(chat, &refused("s1")).unwrap();
            assert!(retired("s1"), "in_memory={in_memory}");
            assert!(!journal.is_session_silence_retired(chat, "s1", 2).unwrap(), "refusals are not silences");
            journal.append(chat, &completed("s1")).unwrap();
            journal.append(chat, &refused("s1")).unwrap();
            assert!(!retired("s1"), "a completed turn ends the streak");
        }
    }

    /// B96 follow-up 4: agy's execution errors it gave up on count toward
    /// retiring a session as refusals do, in any mix with them; a permanent
    /// one or a limit counts for nothing, nor does a completed turn's text.
    #[test]
    fn a_session_is_retired_by_execution_errors_and_refusals_in_any_mix() {
        let failed = |session: &str, said: &str| {
            turn_end(
                DoneStatus::Errored,
                Some(&zeron_proto::agent_execution_error("Antigravity", said)),
                session,
            )
        };
        let done_ch = "Agent execution error: could not find doneCh for checkpoint";
        let refused = turn_end(
            DoneStatus::Errored,
            Some("Antigravity ended the turn on a provider error: Request contains an invalid argument."),
            "s1",
        );
        let completed = |session: &str| turn_end(DoneStatus::Completed, None, session);
        for in_memory in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let journal = RunJournal::open(dir.path()).unwrap();
            let chat = "chat";
            if in_memory {
                journal.keep_in_memory(chat);
            }
            let retired = |session: &str| journal.is_session_poisoned_retired(chat, session, 2).unwrap();
            journal.append(chat, &completed("s1")).unwrap();
            journal.append(chat, &failed("s1", done_ch)).unwrap();
            assert!(!retired("s1"), "one execution error is kept");
            journal.append(chat, &failed("s1", "Agent execution error: API key not valid")).unwrap();
            journal.append(chat, &failed("s1", "Agent execution error: 429 Too Many Requests")).unwrap();
            journal.append(chat, &failed("s2", done_ch)).unwrap();
            assert!(!retired("s1"), "a permanent error, a limit and another session's count for nothing");
            journal.append(chat, &failed("s1", done_ch)).unwrap();
            assert!(retired("s1"), "in_memory={in_memory}");
            assert!(!retired("s2"));
            assert!(!journal.is_session_silence_retired(chat, "s1", 2).unwrap(), "execution errors are not silences");
            journal.append(chat, &completed("s1")).unwrap();
            assert!(!retired("s1"), "a completed turn ends the streak");
            journal.append(chat, &refused).unwrap();
            journal.append(chat, &failed("s1", done_ch)).unwrap();
            assert!(retired("s1"), "a refusal and an execution error in a row: in_memory={in_memory}");
        }
    }

    /// B96 follow-up 8: one of Antigravity's known bad-session errors as a
    /// session's newest turn-end retires it on the first strike; another
    /// poisoned error, another harness, another session, a stop or a
    /// completed turn since does not.
    #[test]
    fn a_known_bad_session_error_retires_an_antigravity_session_on_the_first_strike() {
        use zeron_proto::HarnessId;
        let errored = |session: &str, error: &str| turn_end(DoneStatus::Errored, Some(error), session);
        let completed = |session: &str| turn_end(DoneStatus::Completed, None, session);
        let refused = "Antigravity ended the turn on a provider error: Request contains an invalid argument.";
        let done_ch = zeron_proto::agent_execution_error(
            "Antigravity",
            "Agent execution error: could not find doneCh for checkpoint",
        );
        let entity = "Antigravity ended the turn on a provider error: Requested entity was not found.";
        // B96 follow-up 9: Google's file-decode refusal of an image part.
        let decode = "Antigravity ended the turn on a provider error: \
                      The provided file is malformed or corrupted and could not be decoded.";
        // Google's other wording of it, after agy's own `read_file`.
        let media = "Antigravity ended the turn on a provider error: \
                     Unable to process input: the file or media data is empty, corrupted, or malformed.";
        let other = zeron_proto::agent_execution_error("Antigravity", "Agent execution error: trajectory step 41 missing");
        for in_memory in [false, true] {
            for bad in [refused, done_ch.as_str(), entity, decode, media] {
                let dir = tempfile::tempdir().unwrap();
                let journal = RunJournal::open(dir.path()).unwrap();
                let chat = "chat";
                if in_memory {
                    journal.keep_in_memory(chat);
                }
                let first = |harness: HarnessId, session: &str| {
                    journal
                        .is_session_first_strike_poisoned_retired(harness, chat, session)
                        .unwrap()
                };
                journal.append(chat, &completed("s1")).unwrap();
                assert!(!first(HarnessId::Antigravity, "s1"));
                journal.append(chat, &errored("s1", bad)).unwrap();
                assert!(first(HarnessId::Antigravity, "s1"), "{bad}: in_memory={in_memory}");
                assert!(!first(HarnessId::Mock, "s1"), "{bad}: another harness keeps two strikes");
                assert!(!first(HarnessId::ClaudeCode, "s1"), "{bad}");
                assert!(!first(HarnessId::Antigravity, "s2"), "another session's error");
                // The two-strike scan still holds one.
                assert!(!journal.is_session_poisoned_retired(chat, "s1", 2).unwrap());
                // A stop after it changes nothing; a completed turn ends it.
                journal.append(chat, &turn_end(DoneStatus::Interrupted, None, "s1")).unwrap();
                assert!(first(HarnessId::Antigravity, "s1"), "{bad}");
                journal.append(chat, &completed("s1")).unwrap();
                assert!(!first(HarnessId::Antigravity, "s1"), "{bad}");
                // Another poisoned execution error is no first strike; one
                // after a known error is passed over, as every scan here
                // passes over the session's other errors.
                journal.append(chat, &errored("s1", &other)).unwrap();
                assert!(!first(HarnessId::Antigravity, "s1"));
                journal.append(chat, &completed("s1")).unwrap();
                journal.append(chat, &errored("s1", bad)).unwrap();
                journal.append(chat, &errored("s1", &other)).unwrap();
                assert!(first(HarnessId::Antigravity, "s1"), "{bad}");
                assert!(
                    journal
                        .is_session_poisoned_retired_for(HarnessId::Antigravity, chat, "s1", 2)
                        .unwrap(),
                    "two poisoned in a row still retire"
                );
            }
        }
    }

    /// B96 follow-up 9 (Step 3 M2): a file-decode refusal among a session's
    /// failures since its last completed turn is found behind its other
    /// errors and stops; a completed turn, another session's or another
    /// error alone says nothing.
    #[test]
    fn a_sessions_file_decode_failure_is_found_until_a_turn_completes() {
        let errored = |session: &str, error: &str| turn_end(DoneStatus::Errored, Some(error), session);
        let completed = |session: &str| turn_end(DoneStatus::Completed, None, session);
        let media = "Antigravity ended the turn on a provider error: \
                     Unable to process input: the file or media data is empty, corrupted, or malformed.";
        let refused = "Antigravity ended the turn on a provider error: Request contains an invalid argument.";
        // Both of Google's wordings of the file-decode refusal.
        for (in_memory, decode) in [false, true].into_iter().flat_map(|in_memory| {
            [
                (
                    in_memory,
                    "Antigravity ended the turn on a provider error: \
                     The provided file is malformed or corrupted and could not be decoded.",
                ),
                (in_memory, media),
            ]
        }) {
            let dir = tempfile::tempdir().unwrap();
            let journal = RunJournal::open(dir.path()).unwrap();
            let chat = "chat";
            if in_memory {
                journal.keep_in_memory(chat);
            }
            let failed = |session: &str| journal.is_session_file_decode_failed(chat, session).unwrap();
            journal.append(chat, &completed("s1")).unwrap();
            journal.append(chat, &errored("s1", refused)).unwrap();
            assert!(!failed("s1"), "another error alone");
            journal.append(chat, &errored("s1", decode)).unwrap();
            assert!(failed("s1"), "{decode}: in_memory={in_memory}");
            assert!(!failed("s2"), "another session's");
            journal.append(chat, &errored("s1", refused)).unwrap();
            journal.append(chat, &turn_end(DoneStatus::Interrupted, None, "s1")).unwrap();
            assert!(failed("s1"), "found behind later errors and stops");
            journal.append(chat, &completed("s1")).unwrap();
            assert!(!failed("s1"), "a completed turn ends it");
        }
    }

    /// One refusal of media the model or route cannot take retires any
    /// harness's session until a turn of it completes, found behind its
    /// later errors and stops; the same code beside a limit retires none,
    /// and a refused history keeps the two-strike rule.
    #[test]
    fn an_unsupported_modality_retires_any_harnesss_session_on_the_first_strike() {
        use zeron_proto::HarnessId;
        const MODALITY: &str = r#"{"error":{"message":"model gpt-6.3-astra cannot take audio input on this route","type":"invalid_request_error","code":"unsupported_input_modality"}}"#;
        const LIMITED: &str = "429 Too Many Requests\n{\"code\":\"unsupported_input_modality\"}";
        const HISTORY: &str = "No tool output found for function call call_abc.";
        let errored = |session: &str, error: &str| turn_end(DoneStatus::Errored, Some(error), session);
        let completed = |session: &str| turn_end(DoneStatus::Completed, None, session);
        for harness in [
            HarnessId::Codex,
            HarnessId::ClaudeCode,
            HarnessId::Antigravity,
            HarnessId::Pi,
            HarnessId::Opencode,
            HarnessId::Muse,
        ] {
            for in_memory in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                let journal = RunJournal::open(dir.path()).unwrap();
                let chat = "chat";
                if in_memory {
                    journal.keep_in_memory(chat);
                }
                let first = |session: &str| {
                    journal.is_session_first_strike_poisoned_retired(harness, chat, session).unwrap()
                };
                let failed = |session: &str| journal.is_session_unsupported_modality_failed(chat, session).unwrap();
                let twice = || journal.is_session_poisoned_retired_for(harness, chat, "s1", 2).unwrap();
                journal.append(chat, &completed("s1")).unwrap();
                journal.append(chat, &errored("s1", LIMITED)).unwrap();
                assert!(!first("s1") && !failed("s1"), "{harness:?}: a limit retires nothing");
                journal.append(chat, &errored("s1", MODALITY)).unwrap();
                assert!(first("s1") && failed("s1"), "{harness:?}: in_memory={in_memory}");
                assert!(!first("s2") && !failed("s2"), "{harness:?}: another session's");
                journal.append(chat, &errored("s1", LIMITED)).unwrap();
                journal.append(chat, &turn_end(DoneStatus::Interrupted, None, "s1")).unwrap();
                assert!(first("s1") && failed("s1"), "{harness:?}: behind later errors and stops");
                journal.append(chat, &completed("s1")).unwrap();
                assert!(!first("s1") && !failed("s1"), "{harness:?}: a completed turn ends it");
                // A refused history: still two in a row, on every harness.
                journal.append(chat, &errored("s1", HISTORY)).unwrap();
                assert!(!first("s1") && !failed("s1") && !twice(), "{harness:?}: one is kept");
                journal.append(chat, &errored("s1", HISTORY)).unwrap();
                assert!(!first("s1") && !failed("s1") && twice(), "{harness:?}: two retire it");
            }
        }
    }

    /// pill-router's `400 input_modality_disabled`, turn after turn, retires
    /// no harness's session: it goes on once the target that can take the
    /// media is switched back on. A refusal no target can change still does.
    #[test]
    fn media_only_a_switched_off_target_can_take_retires_no_session() {
        use zeron_proto::HarnessId;
        const BODY: &str = r#"{"error":{"message":"model gpt-6.3-astra has no target switched on that can take pdf input: one that can is disabled or paused by a $0 spend cap","type":"invalid_request_error","code":"input_modality_disabled"}}"#;
        const MESSAGE: &str = "model gpt-6.3-astra has no target switched on that can take pdf input: one that can is disabled or paused by a $0 spend cap";
        const REFUSED: &str = "API Error: 400 model gpt-6.3-astra cannot take pdf input on this route";
        let errors = [
            BODY.to_owned(),
            format!("API Error: 400 {BODY}"),
            format!("The request was rejected as invalid. API Error: 400 {MESSAGE}"),
            format!("unexpected status 400 Bad Request: {BODY}, url: http://127.0.0.1:4100/v1/responses"),
            zeron_proto::agent_execution_error("Antigravity", &format!("Agent execution error: {MESSAGE}")),
        ];
        for harness in HarnessId::ALL {
            for in_memory in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                let journal = RunJournal::open(dir.path()).unwrap();
                let chat = "chat";
                if in_memory {
                    journal.keep_in_memory(chat);
                }
                let first = || journal.is_session_first_strike_poisoned_retired(harness, chat, "s1").unwrap();
                let failed = || journal.is_session_unsupported_modality_failed(chat, "s1").unwrap();
                for error in &errors {
                    journal.append(chat, &turn_end(DoneStatus::Errored, Some(error), "s1")).unwrap();
                    assert!(!first() && !failed(), "{harness:?}: in_memory={in_memory}: {error}");
                    for limit in [1, 2] {
                        let retired = journal.is_session_poisoned_retired_for(harness, chat, "s1", limit).unwrap();
                        assert!(!retired, "{harness:?}: in_memory={in_memory}: after {limit}: {error}");
                    }
                }
                journal.append(chat, &turn_end(DoneStatus::Errored, Some(REFUSED), "s1")).unwrap();
                assert!(first() && failed(), "{harness:?}: media no target can take still retires it");
            }
        }
    }

    /// A turn that failed with no error on its `Done` (Claude Code's, once
    /// the error was shown) is read by the last error it showed at its top
    /// level, in memory, on disk and after a restart alike: never by another
    /// turn's, a subagent's, or more than one of its own.
    #[test]
    fn a_failed_turn_with_no_error_of_its_own_is_read_by_the_one_it_showed() {
        use zeron_proto::HarnessId;
        const CLAUDE: HarnessId = HarnessId::ClaudeCode;
        const MEDIA: &str = "The request was rejected as invalid. API Error: 400 model claude-opus-5-6 cannot take pdf input on this route";
        const HISTORY: &str = "API Error: 400 messages.4: `tool_use` ids were found without `tool_result` blocks immediately after";
        let shown = |message: &str| AgentEvent::Error { message: message.into() };
        let subagents = |message: &str| AgentEvent::Subagent {
            parent_tool_use_id: "toolu_1".into(),
            event: Box::new(shown(message)),
        };
        let started = |session: &str| AgentEvent::SessionStarted {
            harness: CLAUDE,
            model: "claude-opus-5-6".into(),
            tools: vec![],
            cwd: "/tmp".into(),
            session_id: session.into(),
            assistant_message_id: "a1".into(),
        };
        let text = AgentEvent::TextDelta { text: "an \"error\" is \"done\"".into() };
        let failed = |session: &str| turn_end(DoneStatus::Errored, None, session);
        let nameless = AgentEvent::Done {
            status: DoneStatus::Errored,
            result: None,
            error: None,
            session_id: None,
        };
        // What a journal of `events` says of `session`: retired on the first
        // strike, for its media, and after two.
        let said = |events: &[AgentEvent], session: &str| {
            let read = |journal: &RunJournal| {
                (
                    journal.is_session_first_strike_poisoned_retired(CLAUDE, "chat", session).unwrap(),
                    journal.is_session_unsupported_modality_failed("chat", session).unwrap(),
                    journal.is_session_poisoned_retired_for(CLAUDE, "chat", session, 2).unwrap(),
                )
            };
            let dir = tempfile::tempdir().unwrap();
            let journal = RunJournal::open(dir.path()).unwrap();
            journal.keep_in_memory("chat");
            for event in events {
                journal.append("chat", event).unwrap();
            }
            let in_memory = read(&journal);

            let dir = tempfile::tempdir().unwrap();
            let journal = RunJournal::open(dir.path()).unwrap();
            for event in events {
                journal.append("chat", event).unwrap();
            }
            assert_eq!(read(&journal), in_memory, "on disk: {events:?}");
            drop(journal);
            let reopened = RunJournal::open(dir.path()).unwrap();
            assert_eq!(read(&reopened), in_memory, "reopened: {events:?}");
            in_memory
        };
        const KEPT: (bool, bool, bool) = (false, false, false);
        const REFUSED: (bool, bool, bool) = (true, true, false);
        const TWICE: (bool, bool, bool) = (false, false, true);

        let turn = [started("s1"), text.clone(), shown(MEDIA), text.clone(), failed("s1")];
        assert_eq!(said(&turn, "s1"), REFUSED);
        assert_eq!(said(&turn, "s2"), KEPT, "another session's");
        let blank = [shown(MEDIA), turn_end(DoneStatus::Errored, Some(" "), "s1")];
        assert_eq!(said(&blank, "s1"), REFUSED, "a blank error is none");
        let stopped = [turn.to_vec(), vec![turn_end(DoneStatus::Interrupted, None, "s1")]].concat();
        assert_eq!(said(&stopped, "s1"), REFUSED, "behind a stop");
        let completed = [turn.to_vec(), vec![turn_end(DoneStatus::Completed, None, "s1")]].concat();
        assert_eq!(said(&completed, "s1"), KEPT, "a completed turn ends it");

        // Its own words win, and of several shown the last.
        assert_eq!(said(&[shown(MEDIA), turn_end(DoneStatus::Errored, Some("overloaded"), "s1")], "s1"), KEPT);
        assert_eq!(said(&[shown(MEDIA), shown("overloaded"), failed("s1")], "s1"), KEPT);
        assert_eq!(said(&[shown("overloaded"), shown(MEDIA), failed("s1")], "s1"), REFUSED);
        // A subagent's is not the turn's, nor hides it.
        assert_eq!(said(&[subagents(MEDIA), failed("s1")], "s1"), KEPT);
        assert_eq!(said(&[shown(MEDIA), subagents("overloaded"), failed("s1")], "s1"), REFUSED);

        // Never the turn before's: one that ended, whosever it was and
        // however, or one that died before its end.
        for before in [
            failed("s2"),
            nameless,
            turn_end(DoneStatus::Interrupted, None, "s1"),
            turn_end(DoneStatus::Completed, None, "s2"),
            started("s1"),
        ] {
            let events = [shown(MEDIA), before.clone(), text.clone(), failed("s1")];
            assert_eq!(said(&events, "s1"), KEPT, "{before:?}");
        }
        assert_eq!(said(&[shown(MEDIA), failed("s2"), failed("s1")], "s2"), REFUSED, "its own turn's");

        // One turn is one strike, however often it said so; two are two.
        let once = [started("s1"), shown(HISTORY), shown(HISTORY), failed("s1")];
        assert_eq!(said(&once, "s1"), KEPT);
        assert_eq!(said(&[&once[..], &once[..]].concat(), "s1"), TWICE);
        let mixed = [&once[..], &[turn_end(DoneStatus::Errored, Some(HISTORY), "s1")]].concat();
        assert_eq!(said(&mixed, "s1"), TWICE, "said on its end or shown");
    }

    /// B97: two passing MCP init failures of a session in a row retire it;
    /// a permanent one, a refusal, a silence and other sessions' turns are
    /// passed over, and a completed turn of its own ends the streak.
    #[test]
    fn a_session_is_retired_by_its_own_mcp_init_failures_alone() {
        const EOF: &str = "Antigravity ended the turn on a provider error: The MCP server 'docs' failed to initialize: calling \"initialize\": rejected by transport: Post \"http://127.0.0.1:7001/mcp/docs\": EOF. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
        const RESET: &str = "Antigravity ended the turn on a provider error: The MCP server 'docs' failed to initialize: read tcp 127.0.0.1:1->127.0.0.1:7001: read: connection reset by peer";
        const MISSING: &str = "Antigravity ended the turn on a provider error: The MCP server 'docs' failed to initialize: exec: \"docs\": executable file not found in $PATH";
        const REFUSED: &str = "Antigravity ended the turn on a provider error: Request contains an invalid argument.";
        let failed = |error: &str, session: &str| turn_end(DoneStatus::Errored, Some(error), session);
        let silent = zeron_proto::turn_silence_error("Antigravity", "stopped responding", "10 min");
        let completed = |session: &str| turn_end(DoneStatus::Completed, None, session);
        for in_memory in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let journal = RunJournal::open(dir.path()).unwrap();
            let chat = "chat";
            if in_memory {
                journal.keep_in_memory(chat);
            }
            let retired = |session: &str| journal.is_session_mcp_init_retired(chat, session, 2).unwrap();
            journal.append(chat, &failed(EOF, "s1")).unwrap();
            assert!(!retired("s1"), "one failure is kept");
            journal.append(chat, &failed(MISSING, "s1")).unwrap();
            journal.append(chat, &failed(REFUSED, "s1")).unwrap();
            journal.append(chat, &failed(&silent, "s1")).unwrap();
            journal.append(chat, &failed(EOF, "s2")).unwrap();
            journal.append(chat, &completed("s2")).unwrap();
            assert!(!retired("s1"), "a permanent failure, a refusal and a silence count for nothing");
            journal.append(chat, &failed(RESET, "s1")).unwrap();
            assert!(retired("s1"), "in_memory={in_memory}");
            assert!(!journal.is_session_poisoned_retired(chat, "s1", 2).unwrap(), "MCP failures are not refusals");
            assert!(!journal.is_session_silence_retired(chat, "s1", 2).unwrap(), "nor silences");
            assert!(!retired("s2"), "another session's streak is its own");
            journal.append(chat, &completed("s1")).unwrap();
            journal.append(chat, &failed(EOF, "s1")).unwrap();
            assert!(!retired("s1"), "a completed turn ends the streak");
        }
    }

    /// A hub restarting (the node's `NO_HUB`), or a machine busy, fails any
    /// session's servers alike: however often, it retires none, though the
    /// hub runs the turn again on it as on any passing MCP failure. So too
    /// where the MCP client says its connection closed on it; a connection
    /// that closed on a cause of its own still retires one.
    #[test]
    fn a_hub_away_retires_no_session() {
        for (closed, cause) in zeron_proto::MCP_INIT_PILL_PROXY_SAID.iter().flat_map(|cause| [("", cause), ("connection closed: ", cause)]) {
            let error = format!("Antigravity ended the turn on a provider error: The MCP server 'better-stack' failed to initialize: calling \"initialize\": {closed}{cause}: try again shortly. Fix the MCP server, or remove it from your configuration and start a new session, to continue.");
            assert!(zeron_proto::is_transient_mcp_init_error(&error), "{error}");
            let dir = tempfile::tempdir().unwrap();
            let journal = RunJournal::open(dir.path()).unwrap();
            for _ in 0..4 {
                journal.append("chat", &turn_end(DoneStatus::Errored, Some(&error), "s1")).unwrap();
            }
            assert!(!journal.is_session_mcp_init_retired("chat", "s1", 2).unwrap(), "{error}");
            // Nor does it end or add to a streak of the session's own.
            let own = "MCP load failed for better-stack: calling \"initialize\": connection closed: EOF";
            journal.append("chat", &turn_end(DoneStatus::Errored, Some(own), "s1")).unwrap();
            assert!(!journal.is_session_mcp_init_retired("chat", "s1", 2).unwrap(), "one of its own: {error}");
            journal.append("chat", &turn_end(DoneStatus::Errored, Some(&error), "s1")).unwrap();
            journal.append("chat", &turn_end(DoneStatus::Errored, Some(own), "s1")).unwrap();
            assert!(journal.is_session_mcp_init_retired("chat", "s1", 2).unwrap(), "two of its own: {error}");
        }
    }

    /// P0 (itm_01M9KNK8E7KH17MRDP50APY1ZW): the session's newest turn-end
    /// is the banner a resumed turn is compared with; anything after it
    /// (a completed turn, another error) clears it.
    #[test]
    fn the_last_quota_banner_is_the_sessions_newest_turn_end() {
        const BANNER: &str = "Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 2 hours, 29 minutes.";
        let failed = |error: &str, session: &str| turn_end(DoneStatus::Errored, Some(error), session);
        let completed = |session: &str| turn_end(DoneStatus::Completed, None, session);
        for in_memory in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let journal = RunJournal::open(dir.path()).unwrap();
            let chat = "chat";
            if in_memory {
                journal.keep_in_memory(chat);
            }
            let banner = |session: &str| journal.last_session_quota_banner(chat, session).unwrap();
            assert_eq!(banner("s-poison"), None, "no turns yet");
            assert_eq!(banner(""), None);
            journal.append(chat, &completed("s-poison")).unwrap();
            journal.append(chat, &failed(BANNER, "s-poison")).unwrap();
            journal.append(chat, &completed("s-other")).unwrap();
            assert_eq!(banner("s-poison").as_deref(), Some(BANNER), "in_memory={in_memory}");
            assert_eq!(banner("s-other"), None, "another session's turns are its own");
            journal.append(chat, &failed("429 Too Many Requests", "s-poison")).unwrap();
            assert_eq!(banner("s-poison"), None, "a different error is newest");
            journal.append(chat, &failed(BANNER, "s-poison")).unwrap();
            assert_eq!(banner("s-poison").as_deref(), Some(BANNER));
            journal.append(chat, &completed("s-poison")).unwrap();
            assert_eq!(banner("s-poison"), None, "a completed turn is newest");
        }
    }

    /// A stop between the banner and the next resume (the member stopped a
    /// turn of the session) never hides the banner the session ended on.
    #[test]
    fn a_stop_after_the_quota_banner_keeps_it_the_sessions_last() {
        const BANNER: &str = "Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 2 hours, 29 minutes.";
        for in_memory in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let journal = RunJournal::open(dir.path()).unwrap();
            let chat = "chat";
            if in_memory {
                journal.keep_in_memory(chat);
            }
            journal.append(chat, &turn_end(DoneStatus::Completed, None, "s-poison")).unwrap();
            journal.append(chat, &turn_end(DoneStatus::Errored, Some(BANNER), "s-poison")).unwrap();
            journal.append(chat, &turn_end(DoneStatus::Interrupted, None, "s-poison")).unwrap();
            assert_eq!(
                journal.last_session_quota_banner(chat, "s-poison").unwrap().as_deref(),
                Some(BANNER),
                "in_memory={in_memory}"
            );
            if !in_memory {
                let reopened = RunJournal::open(dir.path()).unwrap();
                assert_eq!(reopened.last_session_quota_banner(chat, "s-poison").unwrap().as_deref(), Some(BANNER));
            }
        }
    }

    /// One stale replay retires the session, across a restart (the journal
    /// read from disk), until a turn of it completes.
    #[test]
    fn one_stale_replay_retires_the_session() {
        let failed = |error: &str, session: &str| turn_end(DoneStatus::Errored, Some(error), session);
        let completed = |session: &str| turn_end(DoneStatus::Completed, None, session);
        for in_memory in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let journal = RunJournal::open(dir.path()).unwrap();
            let chat = "chat";
            if in_memory {
                journal.keep_in_memory(chat);
            }
            let retired = |session: &str| journal.is_session_stale_replay_retired(chat, session).unwrap();
            journal.append(chat, &completed("s-poison")).unwrap();
            assert!(!retired("s-poison"));
            journal.append(chat, &failed("Usage Limit Reached\n\nYou have reached your current quota", "s-poison")).unwrap();
            assert!(!retired("s-poison"), "the banner itself retires nothing");
            journal.append(chat, &failed(&zeron_proto::stale_quota_replay_error("s-poison"), "s-poison")).unwrap();
            assert!(retired("s-poison"), "in_memory={in_memory}");
            assert!(!retired("s-other"));
            assert!(
                journal.is_session_poisoned_retired_for(zeron_proto::HarnessId::Antigravity, chat, "s-poison", 1).unwrap(),
                "a stale replay is a poisoned Antigravity session"
            );
            if !in_memory {
                let reopened = RunJournal::open(dir.path()).unwrap();
                assert!(reopened.is_session_stale_replay_retired(chat, "s-poison").unwrap(), "survives a restart");
            }
            journal.append(chat, &completed("s-poison")).unwrap();
            assert!(!retired("s-poison"), "a completed turn ends it");
        }
    }
}
