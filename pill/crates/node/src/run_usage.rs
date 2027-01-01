//! Usage of the runs of the node's own threads that the gateway never sees.
//!
//! A thread's harness on its own account (Claude Code, Codex, Antigravity,
//! Muse, with a grant or the sign-in the machine has), or one whose settings
//! never point it at the gateway (none shipped now), sends its model requests
//! straight to its provider: the gateway, which counts every request it
//! passes on, never sees them. What they used is counted here, on the node,
//! and goes to the hub in the importer's queue (`crate::usage`), kept once
//! there by each request's key as everything else in it is.
//!
//! Two ways, by what the harness gives:
//!
//! - **Its own transcripts.** A harness whose transcripts the importer reads
//!   (Claude Code, Codex, Antigravity, Pi) writes them in its folder inside
//!   the node's (its settings' `sessions.usage_in`, else `place_in`). Those
//!   folders are read every [`EVERY`], and each request is counted from what the transcript says of
//!   it: every token, the cache's included, its model and its provider's id
//!   for it. They are not sources of past sessions: the node's own threads
//!   are no past sessions.
//! - **Its run's events.** A harness the importer reads no transcript of
//!   in its folder (Muse, OpenCode) reports what a turn or a request used in
//!   its run's journal (`usage`): each such event is counted as it comes, under a key of the
//!   thread, its session and the event's number in the journal, with the
//!   cache's part of the prompt and the reasoning where the event says them.
//!
//! A system job runs Antigravity in a home of the job's own, taken away
//! when the job ends: its transcripts there are read once before
//! ([`read_job_home`]).
//!
//! Neither counts a request the gateway counted. Each run notes how it was
//! signed in as it starts (`Store::note_run_mode`, from the run hook): a
//! request read from a transcript is counted only when the run of its
//! thread (or, for a session of no known thread, the last run of its
//! harness) went straight to its provider at the time, and a run's event
//! only when its run did. A request the gateway did see that is read anyway
//! (a run started on the gateway just before its harness moved to its own
//! account) has the provider's id for it on both paths, and is kept once by
//! the hub. Sessions are matched to threads by the session ids the run's
//! journal names (`sessionStarted`, `done`), and each request counted goes
//! with its thread and its account; the hub puts it under the thread's
//! project and role.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pill_proto::usage::{ImportedUsage, Tokens};
use pill_proto::wire::HarnessSettings;
use rusqlite::Connection;
use serde_json::Value;

use crate::harness_tools::Paths;
use crate::node::{Node, now_ms};
use crate::store::{RunMode, Store, ThreadRow};
use crate::vm::driver::aside;

/// How often the harnesses' folders inside the node's are read.
pub const EVERY: Duration = Duration::from_secs(30);

/// How long what was read of the runs' modes and sessions is used before it
/// is read again, within one reading of a folder.
const FRESH: Duration = Duration::from_secs(1);

/// The folder `harness` writes its transcripts in inside its own folder in
/// the node's, where the importer reads its transcripts. None for a harness
/// whose transcripts it does not read, or that names no such folder: its
/// runs' events are counted instead.
pub fn home_root(harness: &HarnessSettings, paths: &Paths) -> Option<PathBuf> {
    crate::usage::Extract::of(&pill_proto::api::harness_id(&harness.harness))?;
    paths.write_target(&harness.harness, usage_in(harness)?).ok()
}

/// Where a harness writes its transcripts in its own folder: its settings'
/// `sessions.usage_in` (read for usage alone), else the folder copies of its
/// sessions are placed in for it to resume (`place_in`). A blank `usage_in`
/// names no folder, as the hub reads it: `place_in` is used then.
fn usage_in(harness: &HarnessSettings) -> Option<&str> {
    let shape = harness.sessions.as_ref()?;
    shape.usage_in.as_deref().filter(|at| !at.trim().is_empty()).or(shape.place_in.as_deref())
}

/// How one harness's runs were signed in, and which thread ran each
/// session, as last read.
pub struct Runs {
    modes: Vec<RunMode>,
    sessions: HashMap<String, String>,
}

impl Runs {
    pub fn read(store: &Store, harness: &str) -> anyhow::Result<Runs> {
        Ok(Runs { modes: store.run_modes(harness)?, sessions: store.run_sessions(harness)? })
    }

    /// How the run that made a request at `at` was signed in: the last run
    /// of `thread` started before it, or with no thread known, the last run
    /// of the harness. None when no run had started then: not one of the
    /// node's runs (a copy of a past session placed for a thread to go on
    /// from), or one from before runs were noted.
    pub fn mode_at(&self, thread: Option<&str>, at: i64) -> Option<&RunMode> {
        self.modes.iter().rev().find(|mode| mode.at <= at && thread.is_none_or(|thread| mode.thread == thread))
    }

    /// Whether a request read from a transcript is counted here, with its
    /// thread and account put on it: only when its run went straight to its
    /// provider.
    pub fn keep(&self, event: &mut ImportedUsage) -> bool {
        let thread = event.session.as_deref().and_then(|session| self.sessions.get(session)).cloned();
        let Some(mode) = self.mode_at(thread.as_deref(), event.at) else { return false };
        if mode.gateway {
            return false;
        }
        event.account = mode.account.clone();
        event.thread = thread;
        true
    }

    /// Whether a request of an OpenCode session read from the person's own
    /// store (an OpenCode source, `crate::usage::poll_opencode`) is counted
    /// there. The node's own OpenCode runs that keep their sessions in that
    /// same store (when OpenCode's settings name no home of their own for
    /// them; the shipped ones give them their own `XDG_DATA_HOME`) were
    /// counted already, from their run's events or by the gateway: passed
    /// over. A subagent's session of one of theirs
    /// (`parent`) goes with its run: passed over when the run went through
    /// the gateway, which counted its requests too; counted, with the
    /// thread and account put on it, when the run went straight to its
    /// provider, whose run's events say nothing of its subagents'. A run of
    /// which nothing is known is passed over, as [`Runs::keep`] does.
    pub fn keep_opencode(&self, parent: Option<&str>, event: &mut ImportedUsage) -> bool {
        if event.session.as_deref().is_some_and(|session| self.sessions.contains_key(session)) {
            return false;
        }
        let Some(thread) = parent.and_then(|parent| self.sessions.get(parent)).cloned() else { return true };
        let Some(mode) = self.mode_at(Some(&thread), event.at) else { return false };
        if mode.gateway {
            return false;
        }
        event.account = mode.account.clone();
        event.thread = Some(thread);
        true
    }
}

/// A thread's `harness` process was starting as another sign-in was written
/// to its home, at `at` (`crate::grants::drop_drifted`): which one it read
/// is not known. Its runs are noted from then as straight to its provider
/// on no account, so each request it makes after goes to the hub with no
/// account ([`Runs::keep`]) and is never put on the lease its run was noted
/// on, nor reported to pill-router under it. Noted only where its run, as
/// noted at `at`, went straight to its provider on an account: one through
/// the gateway (which counts its requests itself), on none, or of which
/// nothing is noted is left as it is. Says whether it was noted.
pub fn note_drifted(store: &Store, harness: &str, thread: &str, at: i64) -> anyhow::Result<bool> {
    let harness = pill_proto::api::harness_id(harness);
    let on_account = store.run_mode_at(&harness, thread, at)?.is_some_and(|mode| !mode.gateway && mode.account.is_some());
    if on_account {
        store.note_run_mode(&harness, Some(thread), at, false, None)?;
    }
    Ok(on_account)
}

/// [`note_drifted`] for each thread a grant's files left on what is not
/// known (`crate::grants::drop_drifted`), by the engine's id for it: its
/// thread found in `store`, and its runs noted on no account from when it
/// drifted. A chat the node has no thread of is passed over; one that
/// cannot be read or noted is logged and the rest are still noted. What
/// whatever writes a grant does once it is written, a grant's frame or a
/// turn's (`crate::drive::note_drifted`). Says the threads noted so.
pub fn note_drifted_chats(store: &Store, harness: &str, drifted: &[crate::grants::Drift]) -> Vec<String> {
    let mut noted = Vec::new();
    for drift in drifted {
        let thread = match store.thread_id_of_chat(&drift.chat) {
            Ok(Some(thread)) => thread,
            Ok(None) => continue,
            Err(err) => {
                tracing::warn!(chat = %drift.chat, error = %err, "whose chat's process drifted could not be read: its runs stay noted on the account it was bound to");
                continue;
            }
        };
        match note_drifted(store, harness, thread.as_str(), drift.at) {
            Ok(true) => noted.push(thread.as_str().to_owned()),
            Ok(false) => {}
            Err(err) => tracing::warn!(%thread, error = %err, "a drifted process's runs could not be noted on no account: what it uses may be put on the account it was bound to"),
        }
    }
    noted
}

/// Reads one harness's transcripts in its folder inside the node's, and
/// queues what its runs straight to their provider used. Returns how many
/// requests were queued.
pub fn read_home(store: &Store, db: &Mutex<Connection>, harness: &str, root: &Path) -> anyhow::Result<usize> {
    Ok(read_home_report(store, db, harness, root)?.queued)
}

/// [`read_home`], saying whether every transcript was read through
/// ([`crate::usage::RootRead`]).
pub fn read_home_report(store: &Store, db: &Mutex<Connection>, harness: &str, root: &Path) -> anyhow::Result<crate::usage::RootRead> {
    let id = pill_proto::api::harness_id(harness);
    let mut runs = Runs::read(store, &id)?;
    let mut read_at = Instant::now();
    let mut failed = None;
    let mut keep = |event: &mut ImportedUsage| {
        if read_at.elapsed() >= FRESH {
            match Runs::read(store, &id) {
                Ok(again) => runs = again,
                Err(err) => failed = Some(err),
            }
            read_at = Instant::now();
        }
        runs.keep(event)
    };
    let read = crate::usage::import_root_report(db, &id, root, &mut keep)?;
    if let Some(err) = failed {
        tracing::warn!(harness = %id, error = %err, "how runs were signed in could not be read again");
    }
    Ok(read)
}

/// What an OpenCode source keeps of the person's own OpenCode sessions
/// ([`Runs::keep_opencode`]), given a session's parent and each request: the
/// node's runs as they stand, read again when older than [`FRESH`], so a run
/// that starts during a long look is known before its session is read.
pub fn opencode_keep(store: &Store) -> anyhow::Result<impl FnMut(Option<&str>, &mut ImportedUsage) -> bool + '_> {
    let id = pill_proto::api::harness_id("opencode");
    let mut runs = Runs::read(store, &id)?;
    let mut read_at = Instant::now();
    Ok(move |parent: Option<&str>, event: &mut ImportedUsage| {
        if read_at.elapsed() >= FRESH {
            match Runs::read(store, &id) {
                Ok(again) => runs = again,
                Err(err) => tracing::warn!(error = %err, "how OpenCode's runs were signed in could not be read again"),
            }
            read_at = Instant::now();
        }
        runs.keep_opencode(parent, event)
    })
}

/// Reads every harness's folder inside the node's whose transcripts say
/// what was used.
fn read_homes(node: &Node) {
    let settings = node.shared.settings();
    let paths = node.shared.config.paths();
    let mut queued = 0;
    for harness in &settings.harnesses {
        let Some(root) = home_root(harness, &paths) else { continue };
        if !root.is_dir() {
            continue;
        }
        match read_home(node.store(), node.sessions.db_mutex(), &harness.harness, &root) {
            Ok(n) => queued += n,
            Err(err) => tracing::warn!(harness = %harness.harness, error = %err, "usage of the node's own runs could not be read"),
        }
    }
    if queued > 0 {
        node.sessions.usage_progress.changed.notify_one();
    }
}

/// Whether what `harness`'s runs used can be read only from its own
/// transcripts in its folder inside the node's, at its settings'
/// `sessions.usage_in` (else `place_in`): Antigravity, whose runs report no
/// usage in their journal. Claude Code, Codex and Pi report each turn's in
/// their run's journal (`usage`), as Muse and OpenCode do: with no folder
/// named, those events are counted instead ([`journal_event`]), so nothing
/// is lost when their transcripts go.
fn requires_home_usage(id: &str) -> bool {
    matches!(crate::usage::Extract::of(id), Some(crate::usage::Extract::Antigravity))
}

/// What is to be done before `harness`'s transcripts are removed, given the
/// node's harness settings.
#[derive(Debug, PartialEq, Eq)]
enum Flush {
    /// Nothing to read first: no transcript of the harness is read for
    /// usage here (its runs' events are counted), or there is none.
    Nothing,
    /// Its transcripts are kept: what they used cannot be read yet, for the
    /// reason given.
    Keep(&'static str),
    /// Read what is left to read in this folder first, as the harness its
    /// settings name.
    Read { harness: String, root: PathBuf },
}

fn flush_of(harnesses: &[HarnessSettings], harness: &str, paths: &Paths) -> Flush {
    let id = pill_proto::api::harness_id(harness);
    let Some(table) = harnesses.iter().find(|table| pill_proto::api::harness_id(&table.harness) == id) else {
        return if crate::usage::Extract::of(&id).is_some() {
            Flush::Keep("the harness's settings are not here: its transcripts are kept until its usage can be read")
        } else {
            Flush::Nothing
        };
    };
    match home_root(table, paths) {
        Some(root) if root.is_dir() => Flush::Read { harness: table.harness.clone(), root },
        Some(_) => Flush::Nothing,
        // Its usage can be read only from its transcripts (Antigravity), but
        // its settings name no folder they are read in (a row an earlier hub
        // seeded, before its `usage_in`), or one outside its own: removing
        // them would lose every request not yet counted. Any other harness
        // with no folder named has its runs' journal events counted.
        None if requires_home_usage(&id) => Flush::Keep("the harness's settings name no folder its transcripts are read in: they are kept until its usage can be read"),
        None => Flush::Nothing,
    }
}

/// Reads what is left to read of `harness`'s transcripts in its folder
/// inside the node's, before any of them is removed (a removed thread, the
/// retention sweep): what its runs used is queued for the hub first, so
/// removing a transcript never loses a request not yet counted. True only
/// when every transcript was read through, or the node reads none of the
/// harness's for usage (no reader of its transcripts, or settings naming no
/// folder for a harness whose runs' journal events are counted instead:
/// Claude Code, Codex, Pi, Muse, OpenCode). False, and nothing of the
/// harness's is to be removed, when its settings are not here though its
/// transcripts are of a kind read, when Antigravity's settings name no
/// folder for them (`sessions.usage_in`, `place_in`;
/// [`requires_home_usage`]), when reading failed, when a file could not be
/// read or scanned, or when reading stopped with the queue full.
pub fn flush_harness(node: &Node, harness: &str) -> bool {
    let settings = node.shared.settings();
    let (table, root) = match flush_of(&settings.harnesses, harness, &node.shared.config.paths()) {
        Flush::Nothing => return true,
        Flush::Keep(why) => {
            tracing::warn!(%harness, "{why}");
            return false;
        }
        Flush::Read { harness, root } => (harness, root),
    };
    match read_home_report(node.store(), node.sessions.db_mutex(), &table, &root) {
        Ok(read) => {
            if read.queued > 0 {
                node.sessions.usage_progress.changed.notify_one();
            }
            read.complete
        }
        Err(err) => {
            tracing::warn!(%harness, error = %err, "usage could not be read before a harness's transcripts are removed: they are kept");
            false
        }
    }
}

/// Reads the harnesses' folders inside the node's from now on.
pub fn run(node: &Arc<Node>) {
    let node = node.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(EVERY).await;
            let inner = node.clone();
            if let Err(err) = tokio::task::spawn_blocking(move || read_homes(&inner)).await {
                tracing::warn!(error = %err, "usage of the node's own runs could not be read");
            }
        }
    });
}

// --- a system job's home -----------------------------------------------------

/// Reads what a system job's run of `harness` used from its transcripts in
/// the job's own home (`<job folder>/home`, [`crate::ask::HOME_DIR`]), once,
/// before the job's folder is taken away, and queues it when the run went
/// straight to its provider (the gateway counted it otherwise). Only a
/// harness given a home of the job's own whose transcripts say what was used
/// (Antigravity); none for any other. Returns how many requests were queued.
///
/// `mode`: how the job's run was signed in (its own, never a thread's).
pub fn read_job_home(node: &Node, harness: &str, job_folder: &Path, mode: crate::grants::RunAuth) -> usize {
    let settings = node.shared.settings();
    let Some(table) = crate::settings::for_harness(&settings, harness) else { return 0 };
    let paths = node.shared.config.paths();
    let Some(root) = job_root(table, &job_folder.join(crate::ask::HOME_DIR)) else { return 0 };
    if crate::settings::reaches_gateway(table, mode) || !root.is_dir() {
        return 0;
    }
    let account = (mode == crate::grants::RunAuth::Account).then(|| crate::grants::account_name(&paths, &table.harness)).flatten();
    let events = job_events(table, &root, account);
    if let Err(err) = crate::usage::queue_events(node.sessions.db_mutex(), &node.sessions.usage_progress, &events) {
        tracing::warn!(%harness, error = %err, "what a system job used could not be queued for the hub");
        return 0;
    }
    events.len()
}

/// Where a job's run of `harness` writes its transcripts in the job's own
/// home: its settings' `sessions.usage_in` (else `place_in`), under that home. Only for a
/// harness that runs a job in a home of its own (Antigravity).
fn job_root(harness: &HarnessSettings, job_home: &Path) -> Option<PathBuf> {
    if pill_proto::api::harness_id(&harness.harness) != "antigravity" {
        return None;
    }
    crate::usage::Extract::of(&pill_proto::api::harness_id(&harness.harness))?;
    let inside = Path::new(usage_in(harness)?.strip_prefix("{home}/")?);
    inside.components().all(|part| matches!(part, std::path::Component::Normal(_))).then(|| job_home.join(inside))
}

/// The requests in a job's transcripts, with its account and no thread.
fn job_events(harness: &HarnessSettings, root: &Path, account: Option<String>) -> Vec<ImportedUsage> {
    let Some(extract) = crate::usage::Extract::of(&pill_proto::api::harness_id(&harness.harness)) else { return Vec::new() };
    let mut events = crate::usage::read_once(extract, root);
    for event in &mut events {
        event.account = account.clone();
        event.thread = None;
    }
    events
}

// --- a run's events ----------------------------------------------------------

/// What a thread's follower keeps of its journal for this, between events.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    session: Option<String>,
    model: Option<String>,
    /// The era of the thread's journal (`MergeState::journal_era`): how
    /// many times it was removed and begun again from its first event.
    era: u64,
}

impl Seen {
    /// For a thread whose journal is in era `era` ([`Seen::era`]).
    pub fn in_era(era: u64) -> Seen {
        Seen { era, ..Seen::default() }
    }
}

/// One event of a thread's run journal: a session it names is noted as the
/// thread's; a run's usage, for a harness whose transcripts are not read,
/// is queued if the run went straight to its provider.
pub fn journal_event(node: &Node, row: &ThreadRow, seen: &mut Seen, seq: u64, event: &Value) {
    let harness = pill_proto::api::harness_id(&row.harness);
    let thread = row.thread.to_string();
    if let Some(session) = take_session(seen, event)
        && let Err(err) = aside(|| node.store().note_run_session(&harness, &session, &thread, now_ms()))
    {
        tracing::warn!(%thread, error = %err, "a thread's session could not be noted: what it used may not be put under it");
    }
    if event.get("type").and_then(Value::as_str) != Some("usage") {
        return;
    }
    let settings = node.shared.settings();
    let read_from_home = crate::settings::for_harness(&settings, &row.harness).is_some_and(|table| home_root(table, &node.shared.config.paths()).is_some());
    if read_from_home {
        return;
    }
    let runs = match aside(|| Runs::read(node.store(), &harness)) {
        Ok(runs) => runs,
        Err(err) => {
            tracing::warn!(%thread, error = %err, "how a run was signed in could not be read: what it used is not counted");
            return;
        }
    };
    let at = now_ms();
    let Some(used) = run_usage(&harness, &thread, seen, row.model.as_deref(), seq, event, runs.mode_at(Some(&thread), at), at) else { return };
    if let Err(err) = aside(|| crate::usage::queue_events(node.sessions.db_mutex(), &node.sessions.usage_progress, &[used])) {
        tracing::warn!(%thread, error = %err, "what a run used could not be queued for the hub");
    }
}

/// A model's id as a harness wrote it, if it names one: neither empty nor
/// the harness's own `default`.
pub(crate) fn real_model(raw: &str) -> Option<&str> {
    let model = raw.trim();
    (!model.is_empty() && !model.eq_ignore_ascii_case("default")).then_some(model)
}

/// Takes the session a journal event names, if it names one.
fn take_session(seen: &mut Seen, event: &Value) -> Option<String> {
    let kind = event.get("type").and_then(Value::as_str)?;
    // A session started on the harness's own default names no model: the
    // one known before stays.
    if kind == "sessionStarted"
        && let Some(model) = event.get("model").and_then(Value::as_str).and_then(real_model)
    {
        seen.model = Some(model.to_owned());
    }
    if !matches!(kind, "sessionStarted" | "done") {
        return None;
    }
    let session = event.get("sessionId").and_then(Value::as_str).map(str::trim).filter(|session| !session.is_empty())?;
    seen.session = Some(session.to_owned());
    Some(session.to_owned())
}

/// A run's `usage` event as a request to count: none when the run went
/// through the gateway (it counted it), when how the run was signed in is
/// not known, or when it used nothing.
#[allow(clippy::too_many_arguments)]
pub fn run_usage(harness: &str, thread: &str, seen: &Seen, model: Option<&str>, seq: u64, event: &Value, mode: Option<&RunMode>, at: i64) -> Option<ImportedUsage> {
    let mode = mode.filter(|mode| !mode.gateway)?;
    let count = |name: &str| event.get(name).and_then(Value::as_u64).unwrap_or(0);
    // The input is the prompt's fresh part where the cache's is said apart
    // (`AgentEvent::Usage`), and the reasoning is inside the output.
    let output = count("outputTokens");
    let tokens = Tokens {
        input: count("inputTokens"),
        output,
        reasoning: count("reasoningTokens").min(output),
        cache_read: count("cacheReadTokens"),
        cache_write_short: count("cacheWriteTokens"),
        cache_write_long: 0,
    };
    if tokens.is_empty() {
        return None;
    }
    let session = seen.session.clone();
    Some(ImportedUsage {
        // The thread's journal numbers its events once for good: the key
        // names no session, which a node restarted mid-turn reads the event
        // again without having seen. A journal removed and begun again (the
        // retention sweep) numbers them from one again: its era tells its
        // events from the first's, whose keys the hub keeps for good. The
        // first era keeps the keys it always had.
        key: match seen.era {
            0 => format!("run:{thread}:{seq}"),
            era => format!("run:{thread}:e{era}:{seq}"),
        },
        at,
        harness: harness.to_owned(),
        provider: Some(harness.to_owned()),
        model: seen.model.as_deref().and_then(real_model).or_else(|| model.and_then(real_model)).map(str::to_owned),
        session,
        project: None,
        tokens,
        gen_ms: 0,
        speed: None,
        thread: Some(thread.to_owned()),
        account: mode.account.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 20 Nov 2026, 10:00 UTC.
    const T0: i64 = 1_795_168_800_000;
    const MINUTE: i64 = 60_000;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("pill-node-run-usage-{name}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(dir.join("node")).unwrap();
            Scratch(dir)
        }

        fn paths(&self) -> Paths {
            Paths::with_home(&self.0.join("node"), self.0.join("realhome"))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn queue() -> Mutex<Connection> {
        let db = Connection::open_in_memory().unwrap();
        crate::usage::migrate(&db).unwrap();
        Mutex::new(db)
    }

    /// What waits in the queue for the hub, oldest first.
    fn queued(db: &Mutex<Connection>) -> Vec<ImportedUsage> {
        let db = db.lock().unwrap();
        let mut statement = db.prepare("SELECT body FROM usage_out ORDER BY seq").unwrap();
        statement.query_map([], |row| row.get::<_, String>(0)).unwrap().map(|body| serde_json::from_str(&body.unwrap()).unwrap()).collect()
    }

    fn shipped(name: &str) -> HarnessSettings {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses");
        let mut table: Value = serde_json::from_str(&std::fs::read_to_string(folder.join(format!("{name}.json"))).unwrap()).unwrap();
        // A file whose body the hub reads from beside the settings (Pi's
        // extension): its body does not matter here.
        for file in table.get_mut("files").and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(file) = file.as_object_mut().filter(|file| file.contains_key("body_from")) {
                file.remove("body_from");
                file.insert("body".into(), json!(""));
            }
        }
        serde_json::from_value(table).unwrap()
    }

    fn time(at: i64) -> String {
        let seconds = (at - T0) / 1000;
        format!("2026-11-20T{:02}:{:02}:{:02}.000Z", 10 + seconds / 3600, (seconds / 60) % 60, seconds % 60)
    }

    fn claude_line(session: &str, id: &str, at: i64) -> String {
        let line = json!({
            "type": "assistant", "timestamp": time(at), "sessionId": session, "cwd": "/w/pill",
            "message": { "id": id, "model": "claude-opus-5-5", "usage": {
                "input_tokens": 10, "output_tokens": 40, "cache_read_input_tokens": 1_000,
                "cache_creation": { "ephemeral_5m_input_tokens": 5, "ephemeral_1h_input_tokens": 15 } } }
        });
        format!("{line}\n")
    }

    fn append(path: &Path, text: &str) {
        use std::io::Write;
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap().write_all(text.as_bytes()).unwrap();
    }

    #[test]
    fn the_folders_read_are_those_of_harnesses_whose_transcripts_say_what_they_used() {
        let scratch = Scratch::new("roots");
        let paths = scratch.paths();
        let homes = paths.homes();
        assert_eq!(home_root(&shipped("claude-code"), &paths), Some(homes.join("claude-code/.claude/projects")));
        assert_eq!(home_root(&shipped("codex"), &paths), Some(homes.join("codex/sessions")));
        // Antigravity's ACP server keeps a `.db` a session there, named by
        // the session's id.
        assert_eq!(home_root(&shipped("antigravity"), &paths), Some(homes.join("antigravity/.gemini/antigravity-acp/conversations")));
        // Read there for usage alone: no copy of a past session is placed in
        // it to resume from (a `.db` copied alone, its log and `.meta` left
        // behind, would not resume), so the node still refuses one.
        let agy = shipped("antigravity").sessions.unwrap();
        assert_eq!((agy.place_in, agy.usage_in.as_deref()), (None, Some("{home}/.gemini/antigravity-acp/conversations")));
        assert_eq!(home_root(&shipped("pi"), &paths), Some(homes.join("pi/agent/sessions")));
        // No transcript of theirs is read in their folder: their runs' events
        // are counted (OpenCode's, an event for each answer).
        for name in ["muse", "opencode"] {
            assert_eq!(home_root(&shipped(name), &paths), None, "{name}");
        }
    }

    /// Antigravity, whose usage is read only from its transcripts, with
    /// settings that name no folder for them (a row an earlier hub seeded,
    /// before its `usage_in`; `sessions` gone; a folder outside its own): its
    /// transcripts are kept, never removed unread. A harness whose runs'
    /// journal events are counted when no folder is named (Claude Code,
    /// Codex, Pi, Muse, OpenCode) is not held back.
    #[test]
    fn antigravity_whose_settings_name_no_folder_keeps_its_transcripts() {
        let scratch = Scratch::new("flush-no-folder");
        let paths = scratch.paths();
        let keeps = |flush: Flush| matches!(flush, Flush::Keep(_));
        let mut table = shipped("antigravity");
        let shape = table.sessions.as_mut().unwrap();
        (shape.usage_in, shape.place_in) = (None, None);
        assert!(keeps(flush_of(std::slice::from_ref(&table), "antigravity", &paths)), "neither usage_in nor place_in");
        for outside in ["~/.elsewhere", "", "   ", "{home}/../../escape", "/tmp/elsewhere"] {
            table.sessions.as_mut().unwrap().usage_in = Some(outside.into());
            assert!(keeps(flush_of(std::slice::from_ref(&table), "antigravity", &paths)), "usage_in {outside:?}");
            let shape = table.sessions.as_mut().unwrap();
            (shape.usage_in, shape.place_in) = (None, Some(outside.into()));
            assert!(keeps(flush_of(std::slice::from_ref(&table), "antigravity", &paths)), "place_in {outside:?}");
            table.sessions.as_mut().unwrap().place_in = None;
        }
        table.sessions = None;
        assert!(keeps(flush_of(std::slice::from_ref(&table), "antigravity", &paths)), "no sessions");
    }

    /// Claude Code, Codex and Pi report each turn's usage in their run's
    /// journal, as Muse and OpenCode do: with no folder named, those events
    /// are counted ([`journal_event`]), and their transcripts are not held
    /// back.
    #[test]
    fn a_journal_counted_harness_whose_settings_name_no_folder_is_not_held_back() {
        let scratch = Scratch::new("flush-journal");
        let paths = scratch.paths();
        for name in ["claude-code", "codex", "pi", "muse", "opencode"] {
            let mut table = shipped(name);
            if let Some(shape) = table.sessions.as_mut() {
                (shape.usage_in, shape.place_in) = (None, None);
                assert_eq!(home_root(&table, &paths), None, "{name}");
                assert_eq!(flush_of(std::slice::from_ref(&table), name, &paths), Flush::Nothing, "{name}: neither usage_in nor place_in");
                for outside in ["~/.elsewhere", "", "   ", "{home}/../../escape", "/tmp/elsewhere"] {
                    table.sessions.as_mut().unwrap().usage_in = Some(outside.into());
                    assert_eq!(flush_of(std::slice::from_ref(&table), name, &paths), Flush::Nothing, "{name}: usage_in {outside:?}");
                }
            }
            table.sessions = None;
            assert_eq!(flush_of(std::slice::from_ref(&table), name, &paths), Flush::Nothing, "{name}: no sessions");
            // Settings not here at all: kept, as for any harness whose
            // transcripts are of a kind read.
            assert!(matches!(flush_of(&[], name, &paths), Flush::Keep(_)), "{name}: no settings");
        }
        // Named by another of its names, as the hub's rows may.
        assert!(matches!(flush_of(&[], "claude", &paths), Flush::Keep(_)), "claude: no settings");
        let mut claude = shipped("claude-code");
        claude.sessions = None;
        assert_eq!(flush_of(&[claude], "claude", &paths), Flush::Nothing, "claude: no sessions");
    }

    /// A blank `usage_in` names no folder, as the hub reads it: `place_in`
    /// is read instead, and with neither Antigravity's transcripts are kept.
    #[test]
    fn a_blank_usage_in_falls_back_to_place_in() {
        let scratch = Scratch::new("blank-usage-in");
        let paths = scratch.paths();
        let root = paths.homes().join("antigravity/.gemini/antigravity-acp/conversations");
        for blank in ["", "   "] {
            let mut table = shipped("antigravity");
            let shape = table.sessions.as_mut().unwrap();
            (shape.usage_in, shape.place_in) = (Some(blank.into()), Some("{home}/.gemini/antigravity-acp/conversations".into()));
            assert_eq!(home_root(&table, &paths), Some(root.clone()), "usage_in {blank:?}");
            assert_eq!(flush_of(std::slice::from_ref(&table), "antigravity", &paths), Flush::Nothing, "usage_in {blank:?}: no folder yet");
            std::fs::create_dir_all(&root).unwrap();
            assert_eq!(flush_of(std::slice::from_ref(&table), "antigravity", &paths), Flush::Read { harness: "antigravity".into(), root: root.clone() }, "usage_in {blank:?}");
            std::fs::remove_dir_all(&root).unwrap();
            table.sessions.as_mut().unwrap().place_in = None;
            assert_eq!(home_root(&table, &paths), None, "usage_in {blank:?}, no place_in");
            assert!(matches!(flush_of(std::slice::from_ref(&table), "antigravity", &paths), Flush::Keep(_)), "usage_in {blank:?}, no place_in");
        }
    }

    /// What is done before a harness's transcripts go, by what the node has
    /// of its settings and its folder.
    #[test]
    fn a_harnesss_transcripts_are_read_before_they_go_or_kept() {
        let scratch = Scratch::new("flush-of");
        let paths = scratch.paths();
        let homes = paths.homes();
        let all: Vec<HarnessSettings> = ["claude-code", "codex", "antigravity", "pi", "muse", "opencode"].into_iter().map(shipped).collect();
        // No folder yet: no transcript to lose.
        assert_eq!(flush_of(&all, "claude-code", &paths), Flush::Nothing);
        let root = homes.join("claude-code/.claude/projects");
        std::fs::create_dir_all(&root).unwrap();
        assert_eq!(flush_of(&all, "claude-code", &paths), Flush::Read { harness: "claude-code".into(), root: root.clone() });
        assert_eq!(flush_of(&all, "claude", &paths), Flush::Read { harness: "claude-code".into(), root });
        let agy = homes.join("antigravity/.gemini/antigravity-acp/conversations");
        std::fs::create_dir_all(&agy).unwrap();
        assert_eq!(flush_of(&all, "antigravity", &paths), Flush::Read { harness: "antigravity".into(), root: agy });
        // Settings not here: kept for a harness whose transcripts are of a
        // kind read; nothing for one of none.
        for name in ["claude-code", "codex", "antigravity", "pi", "muse", "opencode"] {
            assert!(matches!(flush_of(&[], name, &paths), Flush::Keep(_)), "{name}");
        }
        assert_eq!(flush_of(&all, "unknown-harness", &paths), Flush::Nothing);
    }

    /// The drifted process's usage (item `itm_01MA24R0VB36G058V2QBYSFZN9`):
    /// a thread's Antigravity process bound to lease A, B written while it
    /// starts. Its requests after that go to the hub with no account (so
    /// the hub reports none of them under A's lease), still with their
    /// thread; one before it keeps A. A thread through the gateway, or one
    /// already on no account, is left as it is.
    #[test]
    fn a_drifted_antigravity_process_s_requests_carry_no_account_from_then() {
        use pill_proto::wire::{GrantFile, GrantWrite, HarnessGrant, Settings, TurnAuth};
        let scratch = Scratch::new("drifted");
        let paths = scratch.paths();
        let settings = Settings::default();
        let store = Store::open(&scratch.0.join("node/node.sqlite3")).unwrap();
        let lease = |version: u64, account: &str, token: &str| HarnessGrant {
            harness: "antigravity".into(),
            account: account.into(),
            version,
            expires_at: None,
            files: vec![GrantFile {
                path: "{home}/.gemini/antigravity-acp/acp_token.json".into(),
                write: GrantWrite::Whole { body: format!("{}\n", json!({ "token": token, "refresh_token": "", "client_id": "", "client_secret": "" })) },
            }],
            revoked: false,
        };
        let turn = |grant: HarnessGrant| crate::grants::take_turn_reporting_drift(&paths, &settings, "antigravity", Some(&TurnAuth::Account { grant: Some(grant) }));
        let chat = format!("chat-{}", uuid::Uuid::new_v4());
        assert_eq!(turn(lease(100, "pill-router:ag-a", "tok-a")).outcome, Ok(crate::grants::RunAuth::Account));
        // Spawned on A (its run noted on A, as `before_run` does), then
        // another thread's turn hands the node B while it starts.
        let a = crate::grants::bind_run_grant(&paths, &settings, &chat, "antigravity", crate::grants::RunAuth::Account, crate::grants::JournalAt::default()).expect("a lease");
        let written = turn(lease(101, "pill-router:ag-b", "tok-b"));
        assert_eq!(written.outcome, Ok(crate::grants::RunAuth::Account));
        let [drift] = written.drifted.as_slice() else { panic!("one thread drifted: {:?}", written.drifted) };
        assert_eq!(drift.chat, chat);
        let spawned = drift.at - 1_000;
        store.note_run_mode("antigravity", Some("thr_agy"), spawned, false, Some(&a.account)).unwrap();
        store.note_run_mode("antigravity", Some("thr_api"), spawned, true, None).unwrap();
        assert!(note_drifted(&store, "antigravity", "thr_agy", drift.at).unwrap());
        assert!(!note_drifted(&store, "antigravity", "thr_agy", drift.at).unwrap(), "on no account already");
        assert!(!note_drifted(&store, "Antigravity", "thr_api", drift.at).unwrap(), "through the gateway: left as it is");
        assert!(!note_drifted(&store, "antigravity", "thr_none", drift.at).unwrap(), "nothing noted: left as it is");

        store.note_run_session("antigravity", "agy-s", "thr_agy", spawned).unwrap();
        let runs = Runs::read(&store, "antigravity").unwrap();
        let request = |at: i64| ImportedUsage { key: format!("k-{at}"), at, harness: "antigravity".into(), session: Some("agy-s".into()), ..ImportedUsage::default() };
        // Before it drifted: on A.
        let mut before = request(drift.at - 500);
        assert!(runs.keep(&mut before));
        assert_eq!((before.thread.as_deref(), before.account.as_deref()), (Some("thr_agy"), Some("pill-router:ag-a")));
        // After: counted, with its thread, on no account.
        let mut after = request(drift.at + 1);
        assert!(runs.keep(&mut after));
        assert_eq!((after.thread.as_deref(), after.account.as_deref()), (Some("thr_agy"), None));
        crate::grants::forget_started(&chat);
    }

    /// Minor-3 of Review 1 #23219: what a frame that writes a grant does with
    /// the threads it drifted (`crate::drive::note_drifted`), chat by chat:
    /// each chat's thread found in the store, and noted on no account from
    /// when it drifted where its run was on an account; one through the
    /// gateway left as it is; a chat the node has no thread of (a system
    /// job's) passed over, and the rest still noted.
    #[test]
    fn drifted_chats_are_noted_on_their_threads() {
        use crate::grants::Drift;
        let scratch = Scratch::new("drifted-chats");
        let store = Store::open(&scratch.0.join("node/node.sqlite3")).unwrap();
        let mut ids = pill_proto::IdGen::new();
        let row = |thread: pill_proto::ThreadId, chat: &str| crate::store::ThreadRow {
            thread,
            chat: chat.to_owned(),
            title: String::new(),
            harness: "antigravity".into(),
            model: None,
            folder: scratch.0.to_string_lossy().into_owned(),
            parent: None,
            token: None,
            merge: String::new(),
            quiet_after_ms: None,
            created_at: 1,
            ask_before: Default::default(),
            effort: None,
            run_auth: None,
        };
        let (leased, gateway) = (row(ids.id(1), "chat-leased"), row(ids.id(2), "chat-gateway"));
        for row in [&leased, &gateway] {
            store.add_thread(row).unwrap();
        }
        store.note_run_mode("antigravity", Some(leased.thread.as_str()), T0, false, Some("pill-router:ag-a")).unwrap();
        store.note_run_mode("antigravity", Some(gateway.thread.as_str()), T0, true, None).unwrap();
        let at = T0 + MINUTE;
        let drifted = [Drift { chat: "chat-system-job".into(), at }, Drift { chat: "chat-gateway".into(), at }, Drift { chat: "chat-leased".into(), at }];
        assert_eq!(note_drifted_chats(&store, "Antigravity", &drifted), vec![leased.thread.as_str().to_owned()]);
        let noted = store.run_mode_at("antigravity", leased.thread.as_str(), at).unwrap().expect("noted");
        assert_eq!((noted.at, noted.gateway, noted.account.as_deref()), (at, false, None));
        // Before it drifted, still on its lease.
        assert_eq!(store.run_mode_at("antigravity", leased.thread.as_str(), at - 1).unwrap().and_then(|mode| mode.account).as_deref(), Some("pill-router:ag-a"));
        let through = store.run_mode_at("antigravity", gateway.thread.as_str(), at).unwrap().expect("noted");
        assert_eq!((through.at, through.gateway), (T0, true), "left as it is");
        // Said again: on no account already, nothing more noted.
        assert_eq!(note_drifted_chats(&store, "antigravity", &drifted), Vec::<String>::new());
        assert!(note_drifted_chats(&store, "antigravity", &[]).is_empty());
    }

    /// The Nit of Review 1 #23219: a thread's run as noted at a moment is
    /// read by its index (`run_modes_by_thread`), the latest at or before
    /// it, of that harness and thread alone; of two at the same moment, the
    /// one noted last, as [`Runs::mode_at`] reads them.
    #[test]
    fn a_threads_run_is_read_as_noted_at_a_moment() {
        let scratch = Scratch::new("run-mode-at");
        let store = Store::open(&scratch.0.join("node/node.sqlite3")).unwrap();
        assert_eq!(store.run_mode_at("antigravity", "thr_a", T0).unwrap(), None);
        store.note_run_mode("antigravity", Some("thr_a"), T0, false, Some("pill-router:ag-a")).unwrap();
        store.note_run_mode("antigravity", Some("thr_a"), T0, false, None).unwrap();
        store.note_run_mode("antigravity", Some("thr_a"), T0 + MINUTE, true, None).unwrap();
        store.note_run_mode("antigravity", Some("thr_b"), T0 + 1, false, Some("pill-router:ag-b")).unwrap();
        store.note_run_mode("codex", Some("thr_a"), T0 + 1, false, Some("codex-own")).unwrap();
        assert_eq!(store.run_mode_at("antigravity", "thr_a", T0 - 1).unwrap(), None, "nothing noted by then");
        for at in [T0, T0 + 1, T0 + MINUTE - 1] {
            let mode = store.run_mode_at("antigravity", "thr_a", at).unwrap().expect("noted");
            assert_eq!((mode.at, mode.gateway, mode.account), (T0, false, None), "the one noted last at T0, at {at}");
        }
        let mode = store.run_mode_at("antigravity", "thr_a", T0 + MINUTE).unwrap().expect("noted");
        assert!(mode.gateway);
        let runs = Runs::read(&store, "antigravity").unwrap();
        assert_eq!(runs.mode_at(Some("thr_a"), T0 + 1).map(|mode| (mode.gateway, mode.account.clone())), Some((false, None)), "as the runs read it");
    }

    /// The sample Antigravity session, as its ACP server keeps it.
    const AGY_SAMPLE: &[u8] = include_bytes!("../../../harnesses/samples/antigravity/3f2b9c1e-5d7a-4e8b-9c0d-1a2b3c4d5e6f.db");
    const AGY_SESSION: &str = "3f2b9c1e-5d7a-4e8b-9c0d-1a2b3c4d5e6f";
    /// 5 Dec 2026, 05:00 UTC: before the sample's requests.
    const AGY_T0: i64 = 1_796_446_800_000;

    /// An Antigravity thread on its own sign-in: each request of its
    /// session's `.db` in its home, with its thread and account; a thread
    /// through the gateway (which counted it) has none of its counted.
    #[test]
    fn an_antigravity_turn_on_its_own_sign_in_is_read_from_its_home() {
        let scratch = Scratch::new("antigravity");
        let store = Store::open(&scratch.0.join("node/node.sqlite3")).unwrap();
        let db = queue();
        let root = home_root(&shipped("antigravity"), &scratch.paths()).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(format!("{AGY_SESSION}.db")), AGY_SAMPLE).unwrap();
        store.note_run_mode("antigravity", Some("thr_agy"), AGY_T0, false, Some("Google AI Ultra")).unwrap();
        store.note_run_session("antigravity", AGY_SESSION, "thr_agy", AGY_T0).unwrap();
        assert_eq!(read_home(&store, &db, "antigravity", &root).unwrap(), 3);
        let got = queued(&db);
        for event in &got {
            assert_eq!((event.thread.as_deref(), event.account.as_deref(), event.session.as_deref()), (Some("thr_agy"), Some("Google AI Ultra"), Some(AGY_SESSION)));
        }
        assert_eq!(got[0].model.as_deref(), Some("gemini-4-neon"));
        assert_eq!(read_home(&store, &db, "antigravity", &root).unwrap(), 0, "each once");

        // The same session run through the gateway: nothing.
        let scratch = Scratch::new("antigravity-gateway");
        let store = Store::open(&scratch.0.join("node/node.sqlite3")).unwrap();
        let db = queue();
        let root = home_root(&shipped("antigravity"), &scratch.paths()).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(format!("{AGY_SESSION}.db")), AGY_SAMPLE).unwrap();
        store.note_run_mode("antigravity", Some("thr_api"), AGY_T0, true, None).unwrap();
        store.note_run_session("antigravity", AGY_SESSION, "thr_api", AGY_T0).unwrap();
        assert_eq!(read_home(&store, &db, "antigravity", &root).unwrap(), 0);
    }

    /// A system job on Antigravity's own sign-in: its home's `.db` read
    /// once, under no thread, with the account; the job's home of any other
    /// harness, or its place outside the home, is not looked at.
    #[test]
    fn a_system_jobs_antigravity_home_is_read_once_before_it_goes() {
        let scratch = Scratch::new("job");
        let job_home = scratch.0.join("node/ephemeral/job-1/home");
        let agy = shipped("antigravity");
        let root = job_root(&agy, &job_home).unwrap();
        assert_eq!(root, job_home.join(".gemini/antigravity-acp/conversations"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(format!("{AGY_SESSION}.db")), AGY_SAMPLE).unwrap();
        let events = job_events(&agy, &root, Some("Google AI Pro".into()));
        assert_eq!(events.len(), 3);
        assert!(events.iter().all(|event| event.thread.is_none() && event.account.as_deref() == Some("Google AI Pro") && event.harness == "antigravity"));
        assert_eq!(job_root(&shipped("claude-code"), &job_home), None);
        assert_eq!(job_root(&shipped("muse"), &job_home), None);
        let mut outside = agy.clone();
        outside.sessions.as_mut().unwrap().usage_in = Some("{home}/../elsewhere".into());
        assert_eq!(job_root(&outside, &job_home), None);
    }

    /// Antigravity's sessions as a hub before W8a pushed them (no
    /// `usage_in`): its runs' `.db` files are read nowhere. As the hub's
    /// upgrade gives them (`usage_in` added): read from the thread's home
    /// and a job's, each request with its model.
    #[test]
    fn antigravity_sessions_from_before_usage_was_read_are_read_once_upgraded() {
        let scratch = Scratch::new("antigravity-upgraded");
        let paths = scratch.paths();
        let job_home = scratch.0.join("node/ephemeral/job-1/home");
        let mut earlier = shipped("antigravity");
        let shape = earlier.sessions.as_mut().unwrap();
        shape.usage_in = None;
        shape.place_in = None;
        shape.folder = "~/.gemini/antigravity-acp/conversations".into();
        shape.folder_else.clear();
        assert_eq!(home_root(&earlier, &paths), None);
        assert_eq!(job_root(&earlier, &job_home), None);

        let mut upgraded = earlier.clone();
        upgraded.sessions.as_mut().unwrap().usage_in = Some("{home}/.gemini/antigravity-acp/conversations".into());
        let root = home_root(&upgraded, &paths).unwrap();
        assert_eq!(root, paths.homes().join("antigravity/.gemini/antigravity-acp/conversations"));
        assert_eq!(job_root(&upgraded, &job_home), Some(job_home.join(".gemini/antigravity-acp/conversations")));
        let store = Store::open(&scratch.0.join("node/node.sqlite3")).unwrap();
        let db = queue();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(format!("{AGY_SESSION}.db")), AGY_SAMPLE).unwrap();
        store.note_run_mode("antigravity", Some("thr_agy"), AGY_T0, false, None).unwrap();
        store.note_run_session("antigravity", AGY_SESSION, "thr_agy", AGY_T0).unwrap();
        assert_eq!(read_home(&store, &db, "antigravity", &root).unwrap(), 3);
        let got = queued(&db);
        assert!(got.iter().all(|event| event.harness == "antigravity" && event.thread.as_deref() == Some("thr_agy")), "{got:?}");
        assert_eq!(got[0].model.as_deref(), Some("gemini-4-neon"));
    }

    fn pi_line(session: &str, id: &str, at: i64) -> String {
        let line = json!({ "type": "message", "id": id, "parentId": "p", "timestamp": time(at), "message": {
            "role": "assistant", "content": [], "provider": "my-gateway", "model": "kimi-k3", "responseId": format!("resp_{id}"),
            "usage": { "input": 100, "output": 20, "cacheRead": 400, "cacheWrite": 0, "reasoning": 5 } } });
        format!("{}\n{line}\n", json!({ "type": "session", "version": 3, "id": session, "timestamp": time(at), "cwd": "/w/pill" }))
    }

    /// Pi's transcripts in its home: a run straight to its provider counted
    /// with its thread and every token; one through the gateway not.
    #[test]
    fn a_pi_turn_is_read_from_its_home_unless_the_gateway_counted_it() {
        let scratch = Scratch::new("pi");
        let store = Store::open(&scratch.0.join("node/node.sqlite3")).unwrap();
        let db = queue();
        let root = home_root(&shipped("pi"), &scratch.paths()).unwrap();
        store.note_run_mode("pi", Some("thr_own"), T0, false, None).unwrap();
        store.note_run_mode("pi", Some("thr_api"), T0, true, None).unwrap();
        store.note_run_session("pi", "01aa-own", "thr_own", T0).unwrap();
        store.note_run_session("pi", "01aa-api", "thr_api", T0).unwrap();
        append(&root.join("--w-pill--/2026-11-20T10-00-00-000Z_01aa-own.jsonl"), &pi_line("01aa-own", "e1", T0 + MINUTE));
        append(&root.join("--w-pill--/2026-11-20T10-00-00-000Z_01aa-api.jsonl"), &pi_line("01aa-api", "e2", T0 + MINUTE));
        assert_eq!(read_home(&store, &db, "pi", &root).unwrap(), 1);
        let got = queued(&db);
        assert_eq!((got[0].thread.as_deref(), got[0].session.as_deref(), got[0].key.as_str()), (Some("thr_own"), Some("01aa-own"), "msg:my-gateway:resp_e1"));
        assert_eq!((got[0].tokens.input, got[0].tokens.cache_read, got[0].tokens.output, got[0].tokens.reasoning), (100, 400, 20, 5));
    }

    /// A Claude Code turn on its own account reaches the queue for the hub,
    /// each request once, with its thread and account; a turn through the
    /// gateway (which counted it) and a copy of a past session placed for a
    /// thread to go on from do not.
    #[test]
    fn a_claude_code_turn_on_its_own_account_is_counted_and_a_gateway_turn_is_not() {
        let scratch = Scratch::new("claude");
        let store = Store::open(&scratch.0.join("node/node.sqlite3")).unwrap();
        let db = queue();
        let root = scratch.paths().homes().join("claude-code/.claude/projects");
        let (own, api) = ("thr_on_its_account", "thr_through_the_gateway");
        store.note_run_mode("claude-code", Some(own), T0, false, Some("Claude Max")).unwrap();
        store.note_run_mode("claude-code", Some(api), T0, true, None).unwrap();
        store.note_run_session("claude-code", "s-own", own, T0).unwrap();
        store.note_run_session("claude-code", "s-api", api, T0).unwrap();
        let mine = root.join("-w-pill/s-own.jsonl");
        // One answer in two blocks (its sums as they grew), and another.
        append(&mine, &claude_line("s-own", "msg_a", T0 + MINUTE));
        append(&mine, &claude_line("s-own", "msg_a", T0 + MINUTE));
        append(&mine, &claude_line("s-own", "msg_b", T0 + 2 * MINUTE));
        append(&root.join("-w-pill/s-api.jsonl"), &claude_line("s-api", "msg_c", T0 + MINUTE));
        // A copy of a past session, from before any run here.
        append(&root.join("-w-pill/s-past.jsonl"), &claude_line("s-past", "msg_old", T0 - 60 * MINUTE));

        assert_eq!(read_home(&store, &db, "claude-code", &root).unwrap(), 2);
        let got = queued(&db);
        let keys: Vec<&str> = got.iter().map(|event| event.key.as_str()).collect();
        assert_eq!(keys, ["msg:anthropic:msg_a", "msg:anthropic:msg_b"]);
        for event in &got {
            assert_eq!((event.thread.as_deref(), event.account.as_deref(), event.harness.as_str()), (Some(own), Some("Claude Max"), "claude-code"));
            assert_eq!((event.tokens.input, event.tokens.output, event.tokens.cache_read), (10, 40, 1_000), "every token, the cache's too");
        }
        // Read again with nothing new: nothing more.
        assert_eq!(read_home(&store, &db, "claude-code", &root).unwrap(), 0);

        // The thread moves to the gateway, then back to its account.
        store.note_run_mode("claude-code", Some(own), T0 + 10 * MINUTE, true, None).unwrap();
        append(&mine, &claude_line("s-own", "msg_d", T0 + 11 * MINUTE));
        assert_eq!(read_home(&store, &db, "claude-code", &root).unwrap(), 0, "the gateway counted it");
        store.note_run_mode("claude-code", Some(own), T0 + 20 * MINUTE, false, Some("Claude Max")).unwrap();
        append(&mine, &claude_line("s-own", "msg_e", T0 + 21 * MINUTE));
        assert_eq!(read_home(&store, &db, "claude-code", &root).unwrap(), 1);
        assert_eq!(queued(&db).last().unwrap().key, "msg:anthropic:msg_e");
    }

    /// A session no thread is known to have run (a helper's, a subagent's
    /// transcript of its own) is counted by how the harness's last run was
    /// signed in, under no thread.
    #[test]
    fn a_session_of_no_known_thread_goes_by_the_harnesss_last_run() {
        let scratch = Scratch::new("unknown-session");
        let store = Store::open(&scratch.0.join("node/node.sqlite3")).unwrap();
        let db = queue();
        let root = scratch.paths().homes().join("claude-code/.claude/projects");
        store.note_run_mode("claude-code", None, T0, false, None).unwrap();
        append(&root.join("-w-pill/s-x.jsonl"), &claude_line("s-x", "msg_x", T0 + MINUTE));
        assert_eq!(read_home(&store, &db, "claude-code", &root).unwrap(), 1);
        store.note_run_mode("claude-code", None, T0 + 2 * MINUTE, true, None).unwrap();
        append(&root.join("-w-pill/s-y.jsonl"), &claude_line("s-y", "msg_y", T0 + 3 * MINUTE));
        assert_eq!(read_home(&store, &db, "claude-code", &root).unwrap(), 0);
        let got = queued(&db);
        assert_eq!((got.len(), got[0].thread.as_deref(), got[0].account.as_deref()), (1, None, None));
    }

    /// Codex on its own account (its sign-in, `model_provider = "openai"`):
    /// each turn's tokens from its rollout, with its thread.
    #[test]
    fn a_codex_turn_on_its_own_account_is_counted() {
        let scratch = Scratch::new("codex");
        let store = Store::open(&scratch.0.join("node/node.sqlite3")).unwrap();
        let db = queue();
        let root = scratch.paths().homes().join("codex/sessions");
        store.note_run_mode("codex", Some("thr_codex"), T0, false, Some("Codex Pro")).unwrap();
        store.note_run_session("codex", "cx1", "thr_codex", T0).unwrap();
        let rollout = root.join("2026/11/20/rollout-2026-11-20T10-00-00-cx1.jsonl");
        append(&rollout, &format!("{}\n", json!({ "timestamp": time(T0 + 1000), "type": "session_meta", "payload": { "id": "cx1", "cwd": "/w/pill", "model_provider": "openai" } })));
        append(&rollout, &format!("{}\n", json!({ "timestamp": time(T0 + 1000), "type": "turn_context", "payload": { "model": "gpt-6.1-sol", "cwd": "/w/pill" } })));
        let usage = json!({ "total_token_usage": { "total_tokens": 160 }, "last_token_usage": { "input_tokens": 120, "cached_input_tokens": 100, "output_tokens": 40, "reasoning_output_tokens": 10 } });
        append(&rollout, &format!("{}\n", json!({ "timestamp": time(T0 + MINUTE), "type": "event_msg", "payload": { "type": "token_count", "info": usage } })));
        assert_eq!(read_home(&store, &db, "codex", &root).unwrap(), 1);
        let got = queued(&db);
        assert_eq!((got[0].thread.as_deref(), got[0].account.as_deref(), got[0].model.as_deref()), (Some("thr_codex"), Some("Codex Pro"), Some("gpt-6.1-sol")));
        assert_eq!((got[0].tokens.input, got[0].tokens.cache_read, got[0].tokens.output), (20, 100, 40));
    }

    /// A subagent's session of one of the node's OpenCode runs, read from
    /// the person's store, goes by how its run was signed in when it made
    /// its request: passed over when nothing is known of the run then.
    #[test]
    fn an_opencode_subagent_of_a_run_not_known_then_is_passed_over() {
        let runs = Runs {
            modes: vec![RunMode { harness: "opencode".into(), thread: "thr_o".into(), at: T0 + MINUTE, gateway: false, account: Some("Kimi".into()) }],
            sessions: HashMap::from([("ses_run".to_owned(), "thr_o".to_owned())]),
        };
        let child = |at: i64| ImportedUsage { key: format!("imp:opencode:ses_child:{at}"), at, harness: "opencode".into(), session: Some("ses_child".into()), ..ImportedUsage::default() };
        let mut before = child(T0);
        assert!(!runs.keep_opencode(Some("ses_run"), &mut before));
        assert_eq!((before.thread, before.account), (None, None));
        let mut after = child(T0 + 2 * MINUTE);
        assert!(runs.keep_opencode(Some("ses_run"), &mut after));
        assert_eq!((after.thread.as_deref(), after.account.as_deref()), (Some("thr_o"), Some("Kimi")));
        // The run's own session is passed over; the person's own child kept.
        assert!(!runs.keep_opencode(None, &mut ImportedUsage { session: Some("ses_run".into()), at: T0 + 2 * MINUTE, ..ImportedUsage::default() }));
        assert!(runs.keep_opencode(Some("ses_person"), &mut child(T0)));
    }

    /// A harness whose transcripts are not read (Muse, Antigravity): what
    /// its run's events say it used, counted once each under a key of the
    /// thread and the event's number; nothing for a run
    /// through the gateway, or one of which nothing is known.
    #[test]
    fn a_runs_usage_event_is_counted_only_when_the_run_went_straight_to_its_provider() {
        let mut seen = Seen::default();
        let started = json!({ "type": "sessionStarted", "harness": "muse", "model": "muse-spark-1.3", "sessionId": "ms-1", "cwd": "/w", "tools": [], "assistantMessageId": "a" });
        assert_eq!(take_session(&mut seen, &started).as_deref(), Some("ms-1"));
        assert_eq!(take_session(&mut seen, &json!({ "type": "textDelta", "text": "hi" })), None);
        let usage = json!({ "type": "usage", "inputTokens": 403, "outputTokens": 129, "cacheReadTokens": 32_497, "reasoningTokens": 36 });
        let own = RunMode { harness: "muse".into(), thread: "thr_m".into(), at: T0, gateway: false, account: None };
        let used = run_usage("muse", "thr_m", &seen, Some("a-model"), 7, &usage, Some(&own), T0 + MINUTE).unwrap();
        assert_eq!(used.key, "run:thr_m:7");
        assert_eq!((used.thread.as_deref(), used.model.as_deref(), used.session.as_deref()), (Some("thr_m"), Some("muse-spark-1.3"), Some("ms-1")));
        assert_eq!((used.tokens.input, used.tokens.output, used.at), (403, 129, T0 + MINUTE));
        // The cache and the reasoning the event says apart are counted too.
        assert_eq!((used.tokens.cache_read, used.tokens.reasoning, used.tokens.cache_write_short), (32_497, 36, 0));
        // An older event says the prompt and the output alone.
        let plain = run_usage("muse", "thr_m", &seen, None, 70, &json!({ "type": "usage", "inputTokens": 32_900, "outputTokens": 129 }), Some(&own), T0).unwrap();
        assert_eq!(plain.tokens, Tokens { input: 32_900, output: 129, ..Tokens::default() });
        // The same event read again after a restart mid-turn, by a node that
        // has seen nothing of the run yet (not its session), has the same
        // key: the hub keeps it once.
        let replayed = run_usage("muse", "thr_m", &Seen::default(), None, 7, &usage, Some(&own), T0 + 2 * MINUTE).unwrap();
        assert_eq!(replayed.key, used.key);
        assert_eq!(replayed.session, None);
        // A journal removed and begun again numbers its events from one
        // again: its era keeps its keys apart from the first journal's, and
        // the same event read again in that era keeps its own key.
        let next_era = run_usage("muse", "thr_m", &Seen::in_era(1), None, 7, &usage, Some(&own), T0).unwrap();
        assert_eq!(next_era.key, "run:thr_m:e1:7");
        assert_ne!(next_era.key, used.key);
        assert_eq!(run_usage("muse", "thr_m", &Seen::in_era(1), None, 7, &usage, Some(&own), T0 + MINUTE).unwrap().key, next_era.key);
        assert_eq!(run_usage("muse", "thr_m", &Seen::in_era(2), None, 7, &usage, Some(&own), T0).unwrap().key, "run:thr_m:e2:7");
        let through = RunMode { gateway: true, ..own.clone() };
        assert_eq!(run_usage("antigravity", "thr_m", &seen, None, 8, &usage, Some(&through), T0), None, "the gateway counted it");
        assert_eq!(run_usage("antigravity", "thr_m", &seen, None, 8, &usage, None, T0), None);
        assert_eq!(run_usage("muse", "thr_m", &seen, None, 9, &json!({ "type": "usage", "inputTokens": 0, "outputTokens": 0 }), Some(&own), T0), None);
        // A session the turn ends with is the thread's too.
        assert_eq!(take_session(&mut seen, &json!({ "type": "done", "status": "completed", "sessionId": "ms-2" })).as_deref(), Some("ms-2"));
    }

    /// A Muse wake starts its session again on the harness's own `default`:
    /// the model known before stays, and `default` is never counted as a
    /// model.
    #[test]
    fn a_wake_started_on_default_keeps_the_model_seen_before() {
        let own = RunMode { harness: "muse".into(), thread: "thr_m".into(), at: T0, gateway: false, account: None };
        let usage = json!({ "type": "usage", "inputTokens": 403, "outputTokens": 129 });
        let started = |model: &str| json!({ "type": "sessionStarted", "harness": "muse", "model": model, "sessionId": "ms-1", "cwd": "/w", "tools": [], "assistantMessageId": "a" });
        let mut seen = Seen::default();
        take_session(&mut seen, &started("muse-wonder-1.0-contributor"));
        for wake in ["default", "DEFAULT", " Default ", ""] {
            assert_eq!(take_session(&mut seen, &started(wake)).as_deref(), Some("ms-1"), "{wake:?}");
            assert_eq!(seen.model.as_deref(), Some("muse-wonder-1.0-contributor"), "{wake:?}");
        }
        take_session(&mut seen, &json!({ "type": "sessionStarted", "harness": "muse", "sessionId": "ms-1" }));
        assert_eq!(seen.model.as_deref(), Some("muse-wonder-1.0-contributor"), "no model named");
        let used = run_usage("muse", "thr_m", &seen, Some("muse-spark-1.3"), 3, &usage, Some(&own), T0).unwrap();
        assert_eq!(used.model.as_deref(), Some("muse-wonder-1.0-contributor"), "the session's model before the thread's");
        // A real model named after it is taken.
        take_session(&mut seen, &started("muse-spark-1.3"));
        assert_eq!(seen.model.as_deref(), Some("muse-spark-1.3"));

        // Only ever `default`: the thread's own model, else none.
        let mut seen = Seen::default();
        take_session(&mut seen, &started("default"));
        assert_eq!(seen.model, None);
        let used = run_usage("muse", "thr_m", &seen, Some("muse-spark-1.3"), 4, &usage, Some(&own), T0).unwrap();
        assert_eq!(used.model.as_deref(), Some("muse-spark-1.3"));
        for row in [None, Some("default"), Some("Default"), Some("  ")] {
            let used = run_usage("muse", "thr_m", &seen, row, 5, &usage, Some(&own), T0).unwrap();
            assert_eq!(used.model, None, "{row:?}");
        }
        // A `default` kept by an older follower is passed over too.
        let kept = Seen { model: Some("default".into()), ..Seen::default() };
        assert_eq!(run_usage("muse", "thr_m", &kept, Some("muse-spark-1.3"), 6, &usage, Some(&own), T0).unwrap().model.as_deref(), Some("muse-spark-1.3"));
        assert_eq!(run_usage("muse", "thr_m", &kept, None, 7, &usage, Some(&own), T0).unwrap().model, None);
    }
}
