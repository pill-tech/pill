//! NI-W6: DocuSign envelopes sent under a pre-flight approval, followed to
//! the end by the hub (`Sent → Delivered → Signed / Declined / Voided`).
//!
//! Zero webhooks: the leader polls DocuSign outbound through its own MCP
//! session (`getEnvelope`, [`EnvelopeReader`]), at most
//! [`POLL_CONCURRENCY`] at once. DocuSign allows one status poll per
//! envelope every 15 minutes: no envelope is ever read twice within
//! [`MIN_POLL_GAP_MS`] (16 minutes), automatic or asked for, and while
//! nothing changes the wait grows `16m → 20m → 30m → 60m`, for at most
//! [`OPEN_TTL_MS`], never again once it is signed, declined or voided. Each
//! envelope is kept in a small JSON ledger in the hub's data folder, written
//! off the async workers (compact, synced, to a temporary file renamed into
//! place), at most [`LEDGER_MOST`] of them (the oldest settled first,
//! settled ones gone after [`SETTLED_KEEP_MS`]), loaded as the hub starts;
//! one that cannot be read is moved aside, never written over.
//!
//! A change of status updates the ledger and the outward action the yes
//! recorded (`Resolved` once signed, `Cancelled` once declined or voided),
//! and a settled one posts one Inbox notice (keyed, so never twice). The
//! member's app reads where a Deliverable's signature stands
//! (`deliverables.signature_status`, [`DocusignEnvelopes::read`]).

use std::collections::HashSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::{Actor, AskId, Command, DeliverableId, IntegrationProfileId, Millis, OutwardActionId, OutwardActionStatus, OutwardRecord, ThreadId};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::record::Record;

/// The ledger, in the hub's data folder.
pub const LEDGER_FILE: &str = "docusign-envelopes.json";
/// The most envelopes kept: past it, the oldest settled ones go.
pub const LEDGER_MOST: usize = 2_000;
/// How long an envelope still out is followed, from its sending.
pub const OPEN_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// The least time between two reads of one envelope, automatic or asked
/// for: DocuSign's floor (15 minutes) and a minute's margin.
pub const MIN_POLL_GAP_MS: i64 = 16 * 60 * 1000;
/// The waits between polls while nothing changes, the last repeated.
pub const BACKOFF_MS: [i64; 4] = [16 * 60 * 1000, 20 * 60 * 1000, 30 * 60 * 1000, 60 * 60 * 1000];
/// How long a settled envelope is kept.
pub const SETTLED_KEEP_MS: i64 = 90 * 24 * 60 * 60 * 1000;
/// The most polls under way at once.
pub const POLL_CONCURRENCY: usize = 4;
/// The most Deliverables one batch read names.
pub const BATCH_MOST: usize = 50;
/// The app's read.
pub const SIGNATURE_STATUS_READ: &str = pill_proto::reads::SIGNATURE_STATUS_READ;
/// The DocuSign tool polled.
pub const POLL_TOOL: &str = "getEnvelope";

/// Where an envelope stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvelopeStatus {
    Created,
    Sent,
    Delivered,
    Signed,
    Declined,
    Voided,
}

impl EnvelopeStatus {
    /// Settled: never polled again.
    pub fn terminal(self) -> bool {
        matches!(self, EnvelopeStatus::Signed | EnvelopeStatus::Declined | EnvelopeStatus::Voided)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            EnvelopeStatus::Created => "created",
            EnvelopeStatus::Sent => "sent",
            EnvelopeStatus::Delivered => "delivered",
            EnvelopeStatus::Signed => "signed",
            EnvelopeStatus::Declined => "declined",
            EnvelopeStatus::Voided => "voided",
        }
    }

    /// DocuSign's own word for it (`completed` is signed by all).
    pub fn of_provider(word: &str) -> Option<EnvelopeStatus> {
        Some(match word.trim().to_ascii_lowercase().as_str() {
            "created" | "draft" => EnvelopeStatus::Created,
            "sent" => EnvelopeStatus::Sent,
            "delivered" => EnvelopeStatus::Delivered,
            "completed" | "signed" => EnvelopeStatus::Signed,
            "declined" => EnvelopeStatus::Declined,
            "voided" | "deleted" => EnvelopeStatus::Voided,
            _ => return None,
        })
    }

    /// How the outward action stands with it.
    pub fn outward(self) -> OutwardActionStatus {
        match self {
            EnvelopeStatus::Signed => OutwardActionStatus::Resolved,
            EnvelopeStatus::Declined | EnvelopeStatus::Voided => OutwardActionStatus::Cancelled,
            _ => OutwardActionStatus::Open,
        }
    }
}

/// One who signs, in order, as DocuSign last said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signer {
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default)]
    pub order: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

impl Signer {
    fn signed(&self) -> bool {
        self.status.as_deref().is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "completed" | "signed"))
    }
}

/// One envelope followed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub envelope_id: String,
    #[serde(default = "docusign")]
    pub integration: String,
    #[serde(default)]
    pub profile_id: Option<IntegrationProfileId>,
    #[serde(default)]
    pub thread: Option<ThreadId>,
    #[serde(default)]
    pub ask: Option<AskId>,
    #[serde(default)]
    pub outward_action_id: Option<OutwardActionId>,
    #[serde(default)]
    pub deliverables: Vec<DeliverableId>,
    pub status: EnvelopeStatus,
    #[serde(default)]
    pub signers: Vec<Signer>,
    pub created_at: Millis,
    pub updated_at: Millis,
    /// When it is polled next; none: no longer polled.
    #[serde(default)]
    pub next_poll_at: Option<Millis>,
    /// Polls in a row that changed nothing (or failed).
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub terminal_at: Option<Millis>,
    /// When DocuSign was last read for it (a poll that ran, automatic or
    /// asked for): the next is never within [`MIN_POLL_GAP_MS`].
    #[serde(default, alias = "last_refresh_at")]
    pub last_polled_at: Option<Millis>,
    /// A change of status whose outward action or notice is still to be
    /// told (retried every pass until it is).
    #[serde(default)]
    pub pending_settle: bool,
}

fn docusign() -> String {
    super::preflight::DOCUSIGN.to_owned()
}

impl Envelope {
    /// Whether DocuSign may be read for it now.
    pub fn may_poll(&self, now: Millis) -> bool {
        !self.status.terminal() && self.last_polled_at.is_none_or(|at| now - at >= MIN_POLL_GAP_MS)
    }

    /// How it reads to the member's app.
    pub fn said(&self, deliverable: &DeliverableId, refreshed: Option<bool>) -> Value {
        let mut signers = self.signers.clone();
        signers.sort_by_key(|s| s.order);
        let signed = signers.iter().filter(|s| s.signed()).count();
        let mut out = json!({
            "deliverable": deliverable,
            "provider": "docusign",
            "status": self.status.as_str(),
            "signers": signers,
            "signed_count": signed,
            "signer_count": signers.len(),
            "updated_at": self.updated_at,
            "terminal": self.status.terminal(),
            "refresh_after": self.last_polled_at.map(|at| at + MIN_POLL_GAP_MS),
        });
        if let Some(ask) = &self.ask {
            out["ask_id"] = json!(ask);
        }
        if let Some(refreshed) = refreshed {
            out["refreshed"] = json!(refreshed);
        }
        out
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Ledger {
    #[serde(default = "version")]
    version: u32,
    #[serde(default)]
    envelopes: Vec<Envelope>,
}

fn version() -> u32 {
    1
}

/// The wait before the next poll after `attempts` unchanged ones.
pub fn backoff(attempts: u32) -> i64 {
    BACKOFF_MS[(attempts as usize).min(BACKOFF_MS.len() - 1)]
}

/// What DocuSign's `getEnvelope` said: its status and signers. The MCP
/// result's text is parsed again where it is JSON.
/// The envelope a `getEnvelope` answer carries: its structured content,
/// else the first of its texts that is JSON, else its result.
pub fn envelope_body(answer: &Value) -> Value {
    let result = answer.get("result").unwrap_or(answer);
    if let Some(structured) = result.get("structuredContent").filter(|v| v.is_object()) {
        return structured.clone();
    }
    if let Some(texts) = result.get("content").and_then(Value::as_array) {
        for text in texts.iter().filter_map(|c| c.get("text").and_then(Value::as_str)) {
            if let Ok(value) = serde_json::from_str::<Value>(text.trim()) {
                return value;
            }
        }
    }
    result.clone()
}

pub fn parse_envelope(answer: &Value) -> (Option<EnvelopeStatus>, Vec<Signer>) {
    let body = envelope_body(answer);
    let envelope = body.get("envelope").filter(|v| v.is_object()).unwrap_or(&body);
    let status = ["status", "envelopeStatus"].iter().find_map(|key| envelope.get(*key).and_then(Value::as_str)).and_then(EnvelopeStatus::of_provider);
    let signers = envelope
        .pointer("/recipients/signers")
        .or_else(|| envelope.get("signers"))
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .enumerate()
                .map(|(at, s)| {
                    let text = |key: &str| s.get(key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned);
                    let order = s.get("routingOrder").and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|t| t.parse().ok()))).map_or(at as u16 + 1, |o| o.min(u64::from(u16::MAX)) as u16);
                    Signer { name: text("name").unwrap_or_default(), email: text("email"), role: text("roleName").or_else(|| text("role")), order, status: text("status") }
                })
                .collect()
        })
        .unwrap_or_default();
    (status, signers)
}

/// A changed status, as told after a poll or a refresh.
#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    pub envelope: Envelope,
    pub from: EnvelopeStatus,
}

/// How an envelope's status is read from DocuSign: the hub's MCP session
/// with the profile the envelope was sent under (tests: a fake).
pub trait EnvelopeReader: Send + Sync {
    fn read<'a>(&'a self, envelope: &'a Envelope) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>>;
}

/// The hub's own reader: `getEnvelope` in a session of the hub's under the
/// profile's sign-in, at any level ([`crate::mcp_proxy::McpHub::hub_read_tool_call`]).
pub struct McpReader {
    pub mcp: std::sync::Weak<crate::mcp_proxy::McpHub>,
}

impl EnvelopeReader for McpReader {
    fn read<'a>(&'a self, envelope: &'a Envelope) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>> {
        Box::pin(async move {
            let mcp = self.mcp.upgrade().ok_or("the hub is stopping")?;
            let thread = envelope.thread.clone().ok_or("no thread to read it for")?;
            mcp.hub_read_tool_call(&thread, &envelope.integration, envelope.profile_id.as_ref(), POLL_TOOL, json!({ "envelopeId": envelope.envelope_id, "include": "recipients" })).await
        })
    }
}

/// The envelopes followed, their ledger and their poller.
pub struct DocusignEnvelopes {
    ledger: Mutex<Ledger>,
    record: Record,
    reader: Mutex<Option<Arc<dyn EnvelopeReader>>>,
    polling: Mutex<HashSet<String>>,
    wake: tokio::sync::Notify,
    writer: Arc<Writer>,
}

/// The ledger's writer: the newest bytes waiting, written one at a time
/// off the async workers.
struct Writer {
    path: Option<PathBuf>,
    pending: Mutex<Option<Vec<u8>>>,
    turn: tokio::sync::Mutex<()>,
}

impl Writer {
    /// The newest bytes waiting, if any, written (one write at a time).
    async fn write_pending(self: Arc<Self>) {
        let _turn = self.turn.lock().await;
        let Some(bytes) = self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() else { return };
        let Some(path) = self.path.clone() else { return };
        match tokio::task::spawn_blocking(move || write_synced(&path, &bytes)).await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => eprintln!("pill-hub: the DocuSign envelope ledger could not be written: {err}"),
            Err(err) => eprintln!("pill-hub: the DocuSign envelope ledger's write stopped: {err}"),
        }
    }
}

/// `bytes` to `path` durably: a temporary file written and synced, renamed
/// into place, its folder synced.
fn write_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let temp = path.with_extension("json.tmp");
    let written = (|| {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&temp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
        return written;
    }
    if let Some(folder) = path.parent() {
        if let Ok(dir) = std::fs::File::open(folder) {
            let _ = dir.sync_all();
        }
    }
    Ok(())
}

/// A clock read as a poll starts and ends.
pub type Clock<'a> = &'a (dyn Fn() -> Millis + Send + Sync);

/// Whether a poll ran.
#[derive(Clone, Debug, PartialEq)]
pub enum Polled {
    /// Not read: under way already, within the floor, settled, or no reader.
    Skipped,
    /// Read; a changed status, if any.
    Ran(Option<Box<Transition>>),
}

impl DocusignEnvelopes {
    /// Loaded from the data folder (`None`: kept in memory alone). A ledger
    /// that cannot be read is moved aside (`.corrupt-<ms>`) and the hub
    /// starts with none, said once.
    pub fn open(data: Option<&Path>, record: Record) -> Arc<DocusignEnvelopes> {
        let mut path = data.map(|d| d.join(LEDGER_FILE));
        // A ledger that is there but cannot be read (unparseable, or its read
        // failing) is moved aside; one that cannot be moved is never written
        // over (kept in memory alone this run).
        let set_aside = |p: &Path, why: String| {
            let aside = p.with_extension(format!("json.corrupt-{}", record.now()));
            match std::fs::rename(p, &aside) {
                Ok(()) => eprintln!("pill-hub: the DocuSign envelope ledger could not be read ({why}); moved aside to {}, starting empty", aside.display()),
                Err(err) => {
                    eprintln!("pill-hub: the DocuSign envelope ledger could not be read ({why}) nor moved aside ({err}): followed in memory alone, the file left as it is");
                    return true;
                }
            }
            false
        };
        let mut keep_off = false;
        let mut ledger = match path.as_deref().map(|p| (p, std::fs::read(p))) {
            Some((p, Ok(bytes))) => match serde_json::from_slice::<Ledger>(&bytes) {
                Ok(ledger) => ledger,
                Err(err) => {
                    keep_off = set_aside(p, err.to_string());
                    Ledger::default()
                }
            },
            Some((_, Err(err))) if err.kind() == std::io::ErrorKind::NotFound => Ledger::default(),
            Some((p, Err(err))) => {
                keep_off = set_aside(p, err.to_string());
                Ledger::default()
            }
            None => Ledger::default(),
        };
        if keep_off {
            path = None;
        }
        ledger.version = 1;
        Self::prune(&mut ledger, record.now());
        let writer = Arc::new(Writer { path, pending: Mutex::default(), turn: tokio::sync::Mutex::new(()) });
        Arc::new(DocusignEnvelopes { ledger: Mutex::new(ledger), record, reader: Mutex::default(), polling: Mutex::default(), wake: tokio::sync::Notify::new(), writer })
    }

    /// How envelopes are read from DocuSign (the hub's MCP session; a
    /// test's fake): the last one set.
    pub fn set_reader(&self, reader: Arc<dyn EnvelopeReader>) {
        *self.reader.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(reader);
    }

    fn ledger(&self) -> std::sync::MutexGuard<'_, Ledger> {
        self.ledger.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Every envelope kept, as they are.
    pub fn envelopes(&self) -> Vec<Envelope> {
        self.ledger().envelopes.clone()
    }

    /// The ledger's bytes as they stand (compact), staged to be written
    /// while its lock is still held, so a newer snapshot is never followed
    /// by an older one; written after it is let go ([`Self::kick`]).
    fn stage(&self, ledger: &Ledger) {
        if self.writer.path.is_none() {
            return;
        }
        if let Ok(bytes) = serde_json::to_vec(ledger) {
            *self.writer.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(bytes);
        }
    }

    /// What is staged, written off the async workers; at once where no
    /// runtime runs.
    fn kick(&self) {
        if self.writer.path.is_none() {
            return;
        }
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                runtime.spawn(self.writer.clone().write_pending());
            }
            Err(_) => {
                let taken = self.writer.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                if let (Some(path), Some(bytes)) = (&self.writer.path, taken) {
                    if let Err(err) = write_synced(path, &bytes) {
                        eprintln!("pill-hub: the DocuSign envelope ledger could not be written: {err}");
                    }
                }
            }
        }
    }

    /// Every write asked for so far, on disk.
    pub async fn flush(&self) {
        self.writer.clone().write_pending().await;
    }

    /// Settled ones past [`SETTLED_KEEP_MS`] gone; past [`LEDGER_MOST`],
    /// the oldest settled go first, then the oldest.
    fn prune(ledger: &mut Ledger, now: Millis) {
        ledger.envelopes.retain(|e| !(e.status.terminal() && !e.pending_settle && now - e.terminal_at.unwrap_or(e.updated_at) > SETTLED_KEEP_MS));
        while ledger.envelopes.len() > LEDGER_MOST {
            let oldest_settled = ledger.envelopes.iter().enumerate().filter(|(_, e)| e.status.terminal()).min_by_key(|(_, e)| e.terminal_at.unwrap_or(e.updated_at)).map(|(at, _)| at);
            let at = oldest_settled.unwrap_or_else(|| ledger.envelopes.iter().enumerate().min_by_key(|(_, e)| e.created_at).map_or(0, |(at, _)| at));
            ledger.envelopes.remove(at);
        }
    }

    /// An envelope sent under a claimed approval, followed from now: first
    /// read after [`MIN_POLL_GAP_MS`].
    pub fn track(&self, claimed: &super::preflight::Claimed, envelope_id: &str, said: Option<&str>, outward: Option<OutwardActionId>, now: Millis) {
        let envelope_id = envelope_id.trim();
        if envelope_id.is_empty() || envelope_id.len() > 120 {
            return;
        }
        let status = said.and_then(EnvelopeStatus::of_provider).filter(|s| *s != EnvelopeStatus::Created).unwrap_or(EnvelopeStatus::Sent);
        let signers = claimed
            .signers()
            .into_iter()
            .enumerate()
            .map(|(at, s)| Signer { name: s.name, email: s.email, role: s.role, order: s.order.unwrap_or(at as u16 + 1), status: Some(s.status.unwrap_or_else(|| "sent".into())) })
            .collect();
        let envelope = Envelope {
            envelope_id: envelope_id.to_owned(),
            integration: claimed.need.integration.to_owned(),
            profile_id: claimed.profile.clone(),
            thread: Some(claimed.thread.clone()),
            ask: Some(claimed.ask.clone()),
            outward_action_id: outward.or_else(|| claimed.outward_action_id.clone()),
            deliverables: claimed.deliverables(),
            status,
            signers,
            created_at: now,
            updated_at: now,
            next_poll_at: (!status.terminal()).then_some(now + MIN_POLL_GAP_MS),
            attempts: 0,
            terminal_at: status.terminal().then_some(now),
            last_polled_at: None,
            pending_settle: false,
        };
        {
            let mut ledger = self.ledger();
            ledger.envelopes.retain(|e| e.envelope_id != envelope.envelope_id);
            ledger.envelopes.push(envelope);
            Self::prune(&mut ledger, now);
            self.stage(&ledger);
        }
        self.kick();
        self.wake.notify_one();
    }

    /// What a poll (or a failed one: `None`) found, kept: the next poll put
    /// off (never within the floor), or the envelope settled; a changed
    /// status handed back, its settling owed until told.
    pub fn apply(&self, envelope_id: &str, answer: Option<&Value>, now: Millis) -> Option<Transition> {
        let (status, signers) = answer.map(parse_envelope).unwrap_or((None, Vec::new()));
        let told = {
            let mut ledger = self.ledger();
            let envelope = ledger.envelopes.iter_mut().find(|e| e.envelope_id == envelope_id)?;
            let from = envelope.status;
            let mut changed = false;
            if !signers.is_empty() && signers != envelope.signers {
                envelope.signers = signers;
                changed = true;
            }
            let moved = status.filter(|s| *s != from && *s != EnvelopeStatus::Created);
            if let Some(to) = moved {
                envelope.status = to;
                envelope.pending_settle = true;
                changed = true;
            }
            if changed {
                envelope.updated_at = now;
                envelope.attempts = 0;
            } else {
                envelope.attempts = envelope.attempts.saturating_add(1);
            }
            let floor = envelope.last_polled_at.map_or(now, |at| at + MIN_POLL_GAP_MS);
            envelope.next_poll_at = if envelope.status.terminal() {
                envelope.terminal_at.get_or_insert(now);
                None
            } else if now - envelope.created_at >= OPEN_TTL_MS {
                None
            } else {
                Some((now + backoff(envelope.attempts)).max(floor))
            };
            let told = moved.map(|_| Transition { envelope: envelope.clone(), from });
            self.stage(&ledger);
            told
        };
        self.kick();
        told
    }

    /// The envelopes due a poll now, oldest due first: none under way, none
    /// read within the floor.
    pub fn due(&self, now: Millis) -> Vec<Envelope> {
        let polling = self.polling.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let mut due: Vec<Envelope> = self.ledger().envelopes.iter().filter(|e| e.next_poll_at.is_some_and(|at| at <= now) && e.may_poll(now) && !polling.contains(&e.envelope_id)).cloned().collect();
        due.sort_by_key(|e| e.next_poll_at);
        due
    }

    /// When the next poll is due, if any is.
    fn next_due(&self) -> Option<Millis> {
        self.ledger().envelopes.iter().filter_map(|e| e.next_poll_at.map(|at| e.last_polled_at.map_or(at, |polled| at.max(polled + MIN_POLL_GAP_MS)))).min()
    }

    /// One envelope read from DocuSign and kept, its read stamped only as it
    /// runs: never within the floor, never two at once; a change told on.
    /// The clock is read as the read starts (the floor and its stamp) and as
    /// it ends (when the next is due), never a pass's own start: a slow read
    /// late in a long pass never brings the next one inside the floor.
    pub async fn poll_one(&self, envelope_id: &str, clock: Clock<'_>) -> Polled {
        let now = clock();
        let Some(reader) = self.reader.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() else { return Polled::Skipped };
        let envelope = {
            let mut polling = self.polling.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut ledger = self.ledger();
            let Some(envelope) = ledger.envelopes.iter_mut().find(|e| e.envelope_id == envelope_id) else { return Polled::Skipped };
            if !envelope.may_poll(now) || !polling.insert(envelope_id.to_owned()) {
                return Polled::Skipped;
            }
            envelope.last_polled_at = Some(now);
            envelope.clone()
        };
        let read = reader.read(&envelope).await;
        self.polling.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(envelope_id);
        let told = self.apply(envelope_id, read.as_ref().ok(), clock().max(now));
        if let Some(transition) = &told {
            self.settle_owed(&transition.envelope).await;
        }
        Polled::Ran(told.map(Box::new))
    }

    /// One pass: every envelope due polled, [`POLL_CONCURRENCY`] at a time,
    /// then every change still owed its outward action or notice told again.
    /// With the time fixed at `now` (a test's clock).
    pub async fn tick(&self, now: Millis) -> Vec<Transition> {
        self.tick_with(now, &move || now).await
    }

    /// A pass: what is due at `pass` picked, each read on `clock`.
    pub async fn tick_with(&self, pass: Millis, clock: Clock<'_>) -> Vec<Transition> {
        let mut told = Vec::new();
        for batch in self.due(pass).chunks(POLL_CONCURRENCY) {
            let polls = batch.iter().map(|envelope| self.poll_one(&envelope.envelope_id, clock));
            for polled in futures_util::future::join_all(polls).await {
                if let Polled::Ran(Some(transition)) = polled {
                    told.push(*transition);
                }
            }
        }
        let owed: Vec<Envelope> = self.ledger().envelopes.iter().filter(|e| e.pending_settle).cloned().collect();
        for envelope in owed {
            self.settle_owed(&envelope).await;
        }
        told
    }

    /// The leader's poller: a pass whenever one is due (or an envelope is
    /// tracked), at least once a minute. Aborted on demotion.
    pub fn start(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                let now = me.record.now();
                let clock = || me.record.now();
                me.tick_with(now, &clock).await;
                let wait = me.next_due().map_or(60_000, |at| (at - me.record.now()).clamp(1_000, 60_000));
                tokio::select! {
                    () = tokio::time::sleep(Duration::from_millis(wait as u64)) => {}
                    () = me.wake.notified() => {}
                }
            }
        })
    }

    /// A change of status told, and no longer owed once it is.
    async fn settle_owed(&self, envelope: &Envelope) {
        if !self.settle(envelope).await {
            return;
        }
        {
            let mut ledger = self.ledger();
            let Some(kept) = ledger.envelopes.iter_mut().find(|e| e.envelope_id == envelope.envelope_id) else { return };
            // Told for the status it is at still (a newer change stays owed).
            if kept.status != envelope.status {
                return;
            }
            kept.pending_settle = false;
            self.stage(&ledger);
        }
        self.kick();
    }

    /// A changed status told on: the outward action brought up to date and,
    /// once settled, one Inbox notice (keyed per envelope and status).
    /// Whether every part of it was told.
    pub async fn settle(&self, envelope: &Envelope) -> bool {
        let mut told = true;
        if let Some(action) = &envelope.outward_action_id {
            let update = OutwardRecord { id: Some(action.clone()), project: None, kind: None, counterparty: None, references: None, summary: None, status: Some(envelope.status.outward()), item: None, thread_settles_draft: false };
            let id = format!("docusign-outward:{}:{}", envelope.envelope_id, envelope.status.as_str());
            if let Err(rejected) = self.record.hub(id, Command::OutwardRecord(update)).await {
                eprintln!("pill-hub: a DocuSign envelope's outward action could not be updated: {rejected:?}");
                told = false;
            }
        }
        if envelope.status.terminal() {
            let names: Vec<&str> = envelope.signers.iter().map(|s| s.name.trim()).filter(|n| !n.is_empty()).collect();
            let who = if names.is_empty() { "the signers".to_owned() } else { names.join(", ") };
            let text = match envelope.status {
                EnvelopeStatus::Signed => format!("DocuSign: signed by {who}"),
                EnvelopeStatus::Declined => format!("DocuSign: declined ({who})"),
                _ => format!("DocuSign: voided ({who})"),
            };
            let key = format!("docusign-envelope:{}:{}", envelope.envelope_id, envelope.status.as_str());
            let notice = Command::NoticePost(pill_proto::command::NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text, key: Some(key.clone()), project: None, thread: envelope.thread.clone(), supersedes: Vec::new() });
            if let Err(rejected) = self.record.hub(format!("notice:{key}"), notice).await {
                eprintln!("pill-hub: a DocuSign envelope's notice could not be posted: {rejected:?}");
                told = false;
            }
        }
        told
    }

    /// The newest envelope of each Deliverable named, as the app reads it.
    fn statuses(&self, deliverables: &[DeliverableId], refreshed: Option<(&str, bool)>) -> Vec<Value> {
        let ledger = self.ledger();
        deliverables
            .iter()
            .filter_map(|d| {
                let newest = ledger.envelopes.iter().filter(|e| e.deliverables.contains(d)).max_by_key(|e| (e.created_at, e.updated_at))?;
                let flag = refreshed.filter(|(id, _)| *id == newest.envelope_id).map(|(_, f)| f);
                Some(newest.said(d, flag))
            })
            .collect()
    }

    /// `deliverables.signature_status`: `{ deliverable, refresh? }` or
    /// `{ deliverables: [..] }` (at most [`BATCH_MOST`]): only those with an
    /// envelope looked at, each held to what the caller sees. A refresh
    /// reads the newest envelope now if the floor allows (`refreshed`: it
    /// ran).
    pub async fn read(&self, record: &Record, actor: &Actor, args: Value, now: Millis) -> Result<Value, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Args {
            #[serde(default)]
            deliverable: Option<DeliverableId>,
            #[serde(default)]
            deliverables: Vec<DeliverableId>,
            #[serde(default)]
            refresh: bool,
        }
        let args: Args = serde_json::from_value(if args.is_null() { json!({}) } else { args }).map_err(|err| format!("the arguments of `{SIGNATURE_STATUS_READ}`: {err}"))?;
        if args.deliverable.is_some() && !args.deliverables.is_empty() {
            return Err("name one `deliverable` or a batch of `deliverables`, not both".into());
        }
        if args.refresh && args.deliverable.is_none() {
            return Err("`refresh` takes one `deliverable`".into());
        }
        let mut asked: Vec<DeliverableId> = match args.deliverable {
            Some(one) => vec![one],
            None => args.deliverables,
        };
        if asked.is_empty() {
            return Err("name a `deliverable`, or up to 50 `deliverables`".into());
        }
        if asked.len() > BATCH_MOST {
            return Err(format!("at most {BATCH_MOST} `deliverables` at once"));
        }
        let mut seen = HashSet::new();
        asked.retain(|d| seen.insert(d.clone()));
        // Only those an envelope pins are looked up at all (most have none).
        {
            let ledger = self.ledger();
            asked.retain(|d| ledger.envelopes.iter().any(|e| e.deliverables.contains(d)));
        }
        if asked.is_empty() {
            return Ok(json!({ "statuses": [] }));
        }
        // Held to what the caller sees: one it may not see reads as untracked.
        let who = actor.clone();
        let visible: Vec<DeliverableId> = record
            .read(move |store| Ok(asked.into_iter().filter(|d| store.deliverables_read(&who, "deliverables.get", json!({ "deliverable": d })).is_ok()).collect()))
            .await
            .map_err(|err| err.to_string())?;
        let mut refreshed: Option<(String, bool)> = None;
        if args.refresh {
            if let Some(d) = visible.first() {
                let newest = self.ledger().envelopes.iter().filter(|e| e.deliverables.contains(d)).max_by_key(|e| (e.created_at, e.updated_at)).map(|e| e.envelope_id.clone());
                if let Some(envelope_id) = newest {
                    let ran = matches!(self.poll_one(&envelope_id, &|| self.record.now().max(now)).await, Polled::Ran(_));
                    refreshed = Some((envelope_id, ran));
                }
            }
        }
        Ok(json!({ "statuses": self.statuses(&visible, refreshed.as_ref().map(|(id, f)| (id.as_str(), *f))) }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docusign_words_map_to_a_status() {
        assert_eq!(EnvelopeStatus::of_provider("completed"), Some(EnvelopeStatus::Signed));
        assert_eq!(EnvelopeStatus::of_provider("Delivered"), Some(EnvelopeStatus::Delivered));
        assert_eq!(EnvelopeStatus::of_provider("voided"), Some(EnvelopeStatus::Voided));
        assert_eq!(EnvelopeStatus::of_provider("declined"), Some(EnvelopeStatus::Declined));
        assert_eq!(EnvelopeStatus::of_provider("processing"), None);
        assert!(EnvelopeStatus::Signed.terminal() && EnvelopeStatus::Declined.terminal() && EnvelopeStatus::Voided.terminal());
        assert!(!EnvelopeStatus::Sent.terminal() && !EnvelopeStatus::Delivered.terminal());
        assert_eq!(EnvelopeStatus::Signed.outward(), OutwardActionStatus::Resolved);
        assert_eq!(EnvelopeStatus::Voided.outward(), OutwardActionStatus::Cancelled);
        assert_eq!(EnvelopeStatus::Delivered.outward(), OutwardActionStatus::Open);
    }

    #[test]
    fn backoff_climbs_and_caps() {
        let m = 60 * 1000;
        assert_eq!((0..6).map(backoff).collect::<Vec<_>>(), vec![16 * m, 20 * m, 30 * m, 60 * m, 60 * m, 60 * m]);
        assert!(BACKOFF_MS.iter().all(|wait| *wait >= MIN_POLL_GAP_MS), "never under DocuSign's 15-minute floor");
    }

    #[test]
    fn a_get_envelope_answer_is_read() {
        let text = json!({ "envelopeId": "e1", "status": "delivered", "recipients": { "signers": [
            { "name": "Sam", "email": "sam@example.com", "routingOrder": "2", "status": "sent", "roleName": "Counter-signer" },
            { "name": "Dana", "email": "dana@example.com", "routingOrder": "1", "status": "completed" }
        ] } })
        .to_string();
        let answer = json!({ "jsonrpc": "2.0", "id": 1, "result": { "content": [{ "type": "text", "text": text }] } });
        let (status, signers) = parse_envelope(&answer);
        assert_eq!(status, Some(EnvelopeStatus::Delivered));
        assert_eq!(signers.len(), 2);
        assert_eq!((signers[0].order, signers[0].role.as_deref()), (2, Some("Counter-signer")));
        assert!(signers[1].signed());
        let structured = json!({ "result": { "structuredContent": { "envelope": { "status": "completed" } } } });
        assert_eq!(parse_envelope(&structured).0, Some(EnvelopeStatus::Signed));
        assert_eq!(parse_envelope(&json!({ "error": { "code": 1 } })).0, None);
    }
}
