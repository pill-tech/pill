//! `dev.pill.sendblue`: iMessage through Sendblue, a channel plugin like any
//! other. It speaks the channel protocol (spec 2) on its standard input and
//! output and reaches Sendblue only through the proxy its host gives it.
//!
//! In: no webhooks, no public address. The plugin keeps Sendblue's live
//! account events open itself (`GET /api/v2/events`, server-sent events,
//! with the key's headers), opening it again after a drop with a growing,
//! jittered wait. Sendblue's event `data` is minimal, so a message is never
//! taken from it: an inbound message event wakes a read of the line's
//! inbound history (`GET /api/v2/messages`), which gives the full row.
//! Typing and our own sends' statuses come from the stream itself. The
//! history is also read every 60 s from a cursor kept in `inbound.json`, so
//! nothing the stream missed (a drop, a restart) is lost, and a fresh start
//! replays only its clock slack from before it. Reads, and the host's `backfill`, go
//! through one reader ([`read`]) and one repeat filter keyed by Sendblue's
//! handle, kept in memory only: after a restart a message may be given
//! again, and the hub's record knows it by its handle. 1:1 and group
//! messages, tapbacks as reactions, the swiped message
//! (`thread_originator`) as `reply_to`, SMS as the `basic` transport,
//! typing, and our own sends as `status`. Files are announced by an opaque
//! `media_ref` and fetched by `fetch_media` through the proxy, streamed to
//! the host's file.
//!
//! Out: `POST /api/send-message` or `/api/send-group-message` with
//! `sb-api-key-id` and `sb-api-secret-key`; files are uploaded first
//! (`/api/upload-file`, multipart, streamed from disk). Sendblue has no
//! idempotency keys and a send can land 37-42 s after it timed out, so each
//! key is kept in `sends.json` and an uncertain one is looked for among the
//! line's outbound messages before it is ever sent again.
//!
//! Pairing: the member claims the line by texting it a phrase
//! (`pill_plugin::pairing`). The phrase in a 1:1 is swallowed, never passed
//! on and never answered; in a group it is void. Nothing is ever sent back.
//!
//! A `configure` with `check_only` (a check of pasted keys before they are
//! kept) starts no stream or poll, writes nothing under `data_dir` and sends
//! nothing; `health` still asks Sendblue, and lists the account's lines.
//!
//! Profile photo: the assistant's picture is the line's contact-card photo
//! (`POST /api/v2/contact-sharing/profile`, `fromNumber` and `photoUrl` of a
//! file uploaded first, no name fields, so the card's name stays as it is),
//! cleared with `clearPhoto`. JPEG or PNG only. A plan or a shared line that
//! cannot, or Sendblue's limit, is a skip, never a failure.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};
use hyper::HeaderMap;
use hyper_util::rt::TokioIo;
use pill_plugin::manifest::{Address, ConversationKind, PartKind};
use pill_plugin::pairing::{CodePairing, MatchOutcome, Swallowed, PAIR_TTL};
use pill_plugin::protocol::{
    code, line_status, method, AccountLine, Backfill, CardPart, Configure, ConversationIn, DeliveryState, FetchMedia, Health, HealthState, InboundEvent, LocationFix, LocationQuery, LocationRequest, LocationRequested,
    LocationResult, LocationState, Membership, Part, PluginTier, ProfilePhotoResult, Received, Send, SetProfilePhoto, Status, Target, TierRestriction, Transport, Typing,
};
use pill_plugin::card_text::{CardApp, CARD_APP_OFF};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Digest;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

const SENDBLUE: &str = "https://api.sendblue.com";
/// The longest bubble: Sendblue takes more, Messages shows this well.
const TEXT_MOST: usize = 3500;
const MEDIA_MOST: u64 = 100 << 20;
/// Message handles remembered to know a repeat (the reads, backfill), in
/// memory only.
const SEEN_MOST: usize = 2048;
/// Sendblue's live account events, as server-sent events: only the kinds
/// it reads (lines, contacts and verifications are not asked for).
const EVENTS: &str = "/api/v2/events?types=message.received,message.created,message.updated,typing.changed";
/// The check every key answers, for `health` and Sendblue's clock: one row
/// of the message history this plugin reads anyway. Never a webhook
/// endpoint: this plugin takes no webhooks.
const HEALTH_PROBE: &str = "/api/v2/messages?limit=1";
/// How often the line's inbound history is read for what the stream missed.
const POLL: Duration = Duration::from_secs(60);
/// The shortest time between two reads of it.
const POLL_GAP: Duration = Duration::from_secs(1);
/// A message the stream named and a read did not list yet: read for again
/// after this, doubling, [`AWAIT_TRIES`] times.
const AWAIT_FIRST: Duration = Duration::from_secs(1);
const AWAIT_TRIES: u32 = 3;
const AWAITED_MOST: usize = 1024;
/// The first wait before the stream is opened again; doubled each time it
/// fails, up to [`RETRY_MOST`].
const RETRY_FIRST: Duration = Duration::from_secs(1);
const RETRY_MOST: Duration = Duration::from_secs(60);
/// A stream open this long was steady: the next drop waits from the start.
const STEADY: Duration = Duration::from_secs(30);
/// A stream that says nothing (not even a heartbeat, which Sendblue sends
/// every 15 s) this long is dead.
const STREAM_IDLE: Duration = Duration::from_secs(60);
/// The longest one event may be.
const EVENT_MOST: usize = 1 << 20;
/// After an uncertain send, how long its copy may still turn up.
const SETTLE_MS: i64 = 120_000;
/// How far before a first attempt its copy is looked for.
const LOOKBACK_MS: i64 = 60_000;
/// Clock slack: under a new channel's floor (Sendblue's own `Date`, to the
/// second, taken back to when it was asked), and around a send's first
/// attempt when its copy is looked for.
const SKEW_MS: i64 = 5_000;
/// A new channel's floor, when Sendblue's own clock could not be read:
/// this far before this machine's, so a clock that runs ahead of Sendblue's
/// by up to a minute still takes the first messages after setup.
const FRESH_SLACK_MS: i64 = 60_000;
/// Sendblue's clock is believed only this close to this machine's; further
/// off, the `Date` it gave is taken as wrong, not the clock.
const CLOCK_TRUSTED_MS: i64 = 24 * 3600 * 1000;
/// Backfill reads this much before `since`.
const OVERLAP_MS: i64 = 120_000;
/// How far before its last message in the hub asks a channel to backfill
/// from (`backfill_since` in `hub/src/channels.rs`, `last_in` less 60 s):
/// a backfill from at or after the cursor's `made` less this (and
/// [`SKEW_MS`] for a clock step) is from a hub that first heard the line
/// after its setup, and only that one is floored (see [`backfill_floor`]).
const HUB_LOOK_BACK_MS: i64 = 60_000;
/// Sendblue keeps inbound files this long.
const MEDIA_LIFE_MS: i64 = 30 * 24 * 3600 * 1000;
const PAGE: usize = 100;
const PAGES_MOST: usize = 50;
/// Keys older than this are forgotten.
const JOURNAL_MS: i64 = 7 * 24 * 3600 * 1000;
const REDIRECTS_MOST: usize = 3;
const TYPING_MS: u64 = 15_000;
/// The most a typing indicator may take, its tries together: typing is a
/// nicety, and never holds a reply ([`Plugin::typing`]).
const TYPING_WAIT: Duration = Duration::from_millis(1500);
const WAIT: Duration = Duration::from_secs(20);
/// A download that sends nothing for this long is given up.
const IDLE: Duration = Duration::from_secs(60);
/// The longest one file's download takes, from the first request to the
/// last byte, redirects included.
const MEDIA_WHOLE: Duration = Duration::from_secs(600);
/// How long `pair_finish` waits for the phrase, within the host's own wait.
const PAIR_WAIT: Duration = Duration::from_secs(290);

// The first of an extension's names is the one it is sent as; the others are
// only known as it (`audio/caf` a voice memo too).
const AUDIO: &[(&str, &str)] = &[("caf", "audio/x-caf"), ("caf", "audio/caf"), ("m4a", "audio/mp4"), ("m4a", "audio/x-m4a"), ("mp3", "audio/mpeg"), ("aac", "audio/aac"), ("amr", "audio/amr"), ("ogg", "audio/ogg"), ("opus", "audio/opus"), ("wav", "audio/wav")];
const IMAGE: &[(&str, &str)] =
    &[("jpg", "image/jpeg"), ("jpeg", "image/jpeg"), ("png", "image/png"), ("gif", "image/gif"), ("heic", "image/heic"), ("heif", "image/heif"), ("webp", "image/webp"), ("tif", "image/tiff"), ("tiff", "image/tiff"), ("bmp", "image/bmp")];
const OTHER: &[(&str, &str)] = &[
    ("mov", "video/quicktime"),
    ("mp4", "video/mp4"),
    ("m4v", "video/x-m4v"),
    ("pdf", "application/pdf"),
    ("zip", "application/zip"),
    ("usdz", "model/vnd.usdz+zip"),
    ("glb", "model/gltf-binary"),
    ("gltf", "model/gltf+json"),
    ("txt", "text/plain"),
    ("csv", "text/csv"),
    ("vcf", "text/vcard"),
    ("json", "application/json"),
    ("docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
    ("xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
    ("pptx", "application/vnd.openxmlformats-officedocument.presentationml.presentation"),
    ("pkpass", "application/vnd.apple.pkpass"),
];

/// Where messages to the host are written: stdout, or a test's tape.
type Out = Arc<Mutex<dyn std::io::Write + std::marker::Send>>;

fn locked<T: ?Sized>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn log(line: &str) {
    eprintln!("{line}");
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64)
}

/// A JSON-RPC error: its code, its words, and data when there is some.
#[derive(Debug)]
struct Fail {
    code: i64,
    message: String,
    data: Option<Value>,
}

fn fail(code: i64, message: impl Into<String>) -> Fail {
    Fail { code, message: message.into(), data: None }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let plugin = Arc::new(Plugin::new(Arc::new(Mutex::new(std::io::stdout()))));
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let id = message.get("id").cloned();
        let name = message.get("method").and_then(Value::as_str).unwrap_or_default().to_owned();
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        // `configure` before anything else, `stop` last; the rest at once,
        // so a slow send never holds a backfill or a download. The stream
        // and the poll stop while it is configured, and start again after.
        if name == method::CONFIGURE || name == method::STOP {
            plugin.stop_inbound();
            let answer = plugin.handle(&name, params).await;
            let configured = name == method::CONFIGURE && answer.is_ok();
            plugin.answer(id, answer);
            if name == method::STOP {
                break;
            }
            if configured {
                plugin.start_inbound();
            }
            continue;
        }
        let plugin = plugin.clone();
        tokio::spawn(async move {
            let answer = plugin.handle(&name, params).await;
            plugin.answer(id, answer);
        });
    }
}

// --- memory -----------------------------------------------------------------

/// A bounded set that forgets its oldest.
struct Recent {
    order: VecDeque<String>,
    set: HashSet<String>,
    most: usize,
}

impl Recent {
    fn new(most: usize) -> Recent {
        Recent { order: VecDeque::new(), set: HashSet::new(), most }
    }

    fn contains(&self, id: &str) -> bool {
        self.set.contains(id)
    }

    /// Whether a message was seen by its handle in any form: the message
    /// itself, or an event about it (`<handle>:edit:...`, `<handle>:unsend`).
    fn has_handle(&self, handle: &str) -> bool {
        self.set.contains(handle) || self.order.iter().any(|key| key.strip_prefix(handle).is_some_and(|rest| rest.starts_with(':')))
    }

    /// Whether it is new.
    fn insert(&mut self, id: &str) -> bool {
        if !self.set.insert(id.to_owned()) {
            return false;
        }
        self.order.push_back(id.to_owned());
        while self.order.len() > self.most {
            if let Some(old) = self.order.pop_front() {
                self.set.remove(&old);
            }
        }
        true
    }
}

struct Memory {
    seen: Recent,
    /// Handles that were tapbacks: never threaded onto, never reacted to.
    reactions: Recent,
    /// How each conversation last travelled, by its key.
    transports: HashMap<String, Transport>,
    /// Each group's members and name as last seen.
    groups: HashMap<String, (Vec<Target>, Option<String>)>,
    /// The plan last named, normalized, and who named it (an API answer, an
    /// event, or a send Sendblue declined for the plan): the most recent
    /// wins.
    named_plan: Option<(String, &'static str)>,
    /// Whether `named_plan` was only inferred from a send declined for the
    /// plan (`INBOUND_ONLY_PLAN`), never said outright: then lines that say
    /// otherwise (shared, or writing first) replace it.
    plan_from_decline: bool,
    /// Bumped whenever the plan is learned out of band (an event, a send
    /// declined for the plan, a new key or line), so a plan probe already
    /// in flight never overwrites it.
    plan_seq: u64,
    /// What Sendblue's lines said of the account, when it said.
    lines: Option<LineKind>,
    /// The state and reason of the last health answer, for a
    /// `health_changed` sent when an event or a declined send reveals the
    /// plan.
    last_health: Option<(String, Option<String>)>,
    /// The account's lines as the last health check listed them.
    discovered: Vec<AccountLine>,
}

/// What the account's lines say of its plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LineKind {
    /// Only shared lines: the free plan.
    Shared,
    /// A dedicated line that says nothing of outbound: which paid plan,
    /// and whether it may message anyone first, is not known.
    Dedicated,
    /// A dedicated line, with outbound to anyone switched off.
    DedicatedInbound,
    /// A dedicated line that may message anyone first.
    DedicatedOutbound,
}

const CONVERSATIONS_MOST: usize = 4096;

impl Memory {
    fn new() -> Memory {
        Memory {
            seen: Recent::new(SEEN_MOST),
            reactions: Recent::new(SEEN_MOST),
            transports: HashMap::new(),
            groups: HashMap::new(),
            named_plan: None,
            plan_from_decline: false,
            plan_seq: 0,
            lines: None,
            last_health: None,
            discovered: Vec::new(),
        }
    }

    /// The plan as best known: the one last named, else what the lines say.
    fn tier(&self) -> PluginTier {
        tier_of(self.named_plan.as_ref().map(|(plan, source)| (plan.as_str(), *source)), self.lines)
    }

    /// A plan Sendblue named (an API answer or an event; the stream is its
    /// API too): the newest word wins, but for a generic `dedicated` (as
    /// every message row says), which never replaces a dedicated plan named
    /// exactly (AI Agent, Paid, Blue Ocean, Enterprise). It does replace the
    /// Free plan: a dedicated line is past it.
    fn adopt_plan(&mut self, plan: String) {
        let known_exactly = self.named_plan.as_ref().is_some_and(|(named, _)| !generic_dedicated(named) && named_tier(named, pill_proto::tier::source::API).is_some_and(|tier| tier.id != "free"));
        if generic_dedicated(&plan) && known_exactly {
            return;
        }
        self.named_plan = Some((plan, pill_proto::tier::source::API));
        self.plan_from_decline = false;
    }

    /// Another account's key: nothing known of the old one's plan is kept.
    fn forget_account(&mut self) {
        self.named_plan = None;
        self.plan_from_decline = false;
        self.lines = None;
        self.last_health = None;
        self.discovered.clear();
        self.plan_seq += 1;
    }

    /// Another line on the same key: what its lines said, and a plan only
    /// a decline from the old line implied, are the old line's. A plan
    /// Sendblue named is the account's, and kept.
    fn forget_line(&mut self) {
        if self.plan_from_decline {
            self.named_plan = None;
            self.plan_from_decline = false;
        }
        self.lines = None;
        self.discovered.clear();
        self.plan_seq += 1;
    }

    fn travelled(&mut self, key: String, transport: Transport) {
        if self.transports.len() >= CONVERSATIONS_MOST && !self.transports.contains_key(&key) {
            self.transports.clear();
        }
        self.transports.insert(key, transport);
    }

    /// How a message in travelled. Anyone can send an SMS in someone's name,
    /// so one never makes a conversation known to be iMessage an SMS one:
    /// what became of our own sends there does ([`Read::Status`]).
    fn came_by(&mut self, key: String, transport: Transport) {
        if transport == Transport::Rich || !self.transports.contains_key(&key) {
            self.travelled(key, transport);
        }
    }
}

#[derive(Clone)]
struct Config {
    base: String,
    key_id: String,
    secret: String,
    /// Our line, normalized: what it sends from, and the only line whose
    /// messages it takes (events are account-wide).
    line: Option<String>,
    wait: Duration,
    /// How often the inbound history is read.
    poll: Duration,
    /// The first wait before the stream is opened again.
    retry: Duration,
    /// How long a silent stream is given.
    idle: Duration,
    /// Only a check of pasted keys: no stream, no poll, no state written,
    /// nothing sent.
    check_only: bool,
    /// The iMessage app its cards open in (`card_*` settings): none, and
    /// a card is answered as not supported, so the hub sends its link.
    card_app: Option<CardApp>,
}

impl Default for Config {
    fn default() -> Config {
        Config { base: SENDBLUE.to_owned(), key_id: String::new(), secret: String::new(), line: None, wait: WAIT, poll: POLL, retry: RETRY_FIRST, idle: STREAM_IDLE, check_only: false, card_app: None }
    }
}

// --- the journal of sends ---------------------------------------------------

/// One idempotency key: when it was first and last tried, and Sendblue's
/// handle once known. No handle: it may or may not have gone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    first_at: i64,
    last_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    handle: Option<String>,
    /// The conversation's key: an address, or `group:<id>`.
    to: String,
    /// SHA-256 of the normalized text, to know its copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    media_url: Option<String>,
}

#[derive(Default)]
struct Journal {
    path: Option<PathBuf>,
    entries: BTreeMap<String, Entry>,
}

impl Journal {
    fn load(path: PathBuf) -> Journal {
        let entries = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|err| {
                log(&format!("sends.json is not readable ({err}); starting a new one"));
                let _ = std::fs::rename(&path, path.with_extension("json.unreadable"));
                BTreeMap::new()
            }),
            Err(_) => BTreeMap::new(),
        };
        Journal { path: Some(path), entries }
    }

    /// Written whole, then moved into place.
    #[cfg(test)]
    fn save(&mut self) {
        if let Some((path, bytes)) = self.pending_save() {
            write_journal(&path, &bytes);
        }
    }

    /// What is written for it now, old entries let go first: where and the
    /// bytes, so the write itself can go off the runtime's thread
    /// ([`Plugin::journal_saved`]).
    fn pending_save(&mut self) -> Option<(PathBuf, Vec<u8>)> {
        let horizon = now_ms() - JOURNAL_MS;
        self.entries.retain(|_, entry| entry.last_at >= horizon);
        let path = self.path.clone()?;
        Some((path, serde_json::to_vec(&self.entries).unwrap_or_default()))
    }

    fn claimed(&self) -> HashSet<String> {
        self.entries.values().filter_map(|entry| entry.handle.clone()).filter(|handle| !handle.is_empty()).collect()
    }
}

/// `sends.json` written whole, synced, then moved into place: blocking
/// disk work, never on the runtime's own thread in a send.
fn write_journal(path: &Path, bytes: &[u8]) {
    let temporary = path.with_extension("json.tmp");
    let written = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)
    })();
    if let Err(err) = written {
        log(&format!("sends.json could not be written: {err}; a resend after a restart may not be recognised"));
    }
}

// --- where the inbound history was read to ------------------------------------

/// `inbound.json`: from when the inbound history is read next, the floor
/// no poll goes under (when the line was first read, less clock slack, so
/// a new channel replays little from before it, see [`fresh_floor`]), and
/// when this cursor was made (this machine's clock as the line was first
/// read), so a backfill is floored only for a hub that first heard the
/// line after that (see [`backfill_floor`]). No handle of an ordinary
/// message and no event id (fields an earlier version wrote are ignored):
/// only the handles of pairing claims it swallowed lately (`swallowed`),
/// so a claim read again after a restart is never passed on.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Cursor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    since: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    floor: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    made: Option<i64>,
    #[serde(default, skip_serializing_if = "Swallowed::is_empty")]
    swallowed: Swallowed,
}

#[derive(Default)]
struct Inbound {
    path: Option<PathBuf>,
    /// None until the first poll is due: the cursor is new (a new channel,
    /// or one whose `inbound.json` was lost), and the poll reads from the
    /// floor, not from any history before it.
    since: Option<i64>,
    floor: Option<i64>,
    made: Option<i64>,
    /// The last event the stream gave, for `Last-Event-ID`: in memory only,
    /// forgotten on `configure` and on any refusal.
    last_event_id: Option<String>,
    /// Pairing claims swallowed lately, by handle: saved with the cursor.
    swallowed: Swallowed,
}

impl Cursor {
    fn load(path: &Path) -> Cursor {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|err| {
                log(&format!("inbound.json is not readable ({err}); starting from now"));
                let _ = std::fs::rename(path, path.with_extension("json.unreadable"));
                Cursor::default()
            }),
            Err(_) => Cursor::default(),
        }
    }

    /// Written whole, then moved into place.
    fn save(&self, path: &Path) {
        let temporary = path.with_extension("json.tmp");
        let written = (|| -> std::io::Result<()> {
            let mut file = std::fs::File::create(&temporary)?;
            file.write_all(&serde_json::to_vec(self).unwrap_or_default())?;
            file.sync_all()?;
            std::fs::rename(&temporary, path)
        })();
        if let Err(err) = written {
            log(&format!("inbound.json could not be written: {err}; after a restart the history is read again from further back"));
        }
    }
}

/// One cursor written, unless a newer one was already: blocking disk work.
fn write_inbound(saving: &Mutex<u64>, (generation, path, cursor): (u64, PathBuf, Cursor)) {
    let mut saved = locked(saving);
    if generation <= *saved {
        return;
    }
    cursor.save(&path);
    *saved = generation;
}

// --- the plugin -------------------------------------------------------------

/// Where a send's time went: waiting its turn and the journal
/// (`lock_wait`), looking for an earlier attempt (`reconcile`), uploading
/// its file (`upload`) and posting it (`http`). Logged with every send and
/// told in its answer (`timing`), so a slow one says why.
#[derive(Clone, Copy, Debug, Default)]
struct Timing {
    lock_wait: Duration,
    reconcile: Duration,
    upload: Duration,
    http: Duration,
}

impl Timing {
    fn json(&self, total: Duration) -> Value {
        json!({
            "lock_wait_ms": self.lock_wait.as_millis() as u64,
            "reconcile_ms": self.reconcile.as_millis() as u64,
            "upload_ms": self.upload.as_millis() as u64,
            "http_ms": self.http.as_millis() as u64,
            "total_ms": total.as_millis() as u64,
        })
    }

    /// One log line, `key=value` each: no address and no words in it.
    fn line(&self, phase: &str, outcome: &str, units: usize, total: Duration) -> String {
        format!(
            "sendblue latency: phase={phase} outcome={outcome} units={units} lock_wait_ms={} reconcile_ms={} upload_ms={} http_ms={} total_ms={}",
            self.lock_wait.as_millis(),
            self.reconcile.as_millis(),
            self.upload.as_millis(),
            self.http.as_millis(),
            total.as_millis()
        )
    }
}

struct Plugin {
    config: Mutex<Arc<Config>>,
    memory: Mutex<Memory>,
    /// Held only while it is read or written, never across a request.
    journal: tokio::sync::Mutex<Journal>,
    /// Each conversation's turn: held across a send to it, so sends to one
    /// conversation go one at a time, in order, and sends to others beside
    /// them ([`Plugin::turn`]).
    turns: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// The line took only the bare typing start (older firmware answered
    /// the full one 503): asked that way from then on, never twice a time.
    legacy_typing: std::sync::atomic::AtomicBool,
    out: Out,
    inbound: Mutex<Inbound>,
    /// Held while `inbound.json` is written, so two writes never cross:
    /// the generation last written, so an older cursor never lands over a
    /// newer one ([`Plugin::save_inbound`]).
    saving: Arc<Mutex<u64>>,
    /// The generation of the cursor taken to be written last.
    saves: std::sync::atomic::AtomicU64,
    /// The event stream and the poll, while it is configured.
    tasks: Mutex<Vec<JoinHandle<()>>>,
    /// Wakes the poll at once: the stream named a message, or is back
    /// after it was down.
    catch_up: Notify,
    /// Handles the stream named that no read has given yet.
    awaited: Mutex<Awaited>,
    /// The member's claim of the line by a phrase they text it.
    pairing: CodePairing,
}

/// Messages the stream said came in that no read has given yet, each on
/// its own clock: due at once when named, then [`AWAIT_FIRST`] after its
/// first miss, doubling (1, 2 and 4 s), and let go after [`AWAIT_TRIES`]
/// misses. Only a read that began at or after a message's due time counts
/// as its miss: a read for another one, or one woken by anything else,
/// never shortens its ladder. Bounded at [`AWAITED_MOST`]: a flood past it
/// starts the set again.
#[derive(Debug, Default)]
struct Awaited(HashMap<String, Await>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Await {
    missed: u32,
    due: Instant,
}

impl Awaited {
    fn name(&mut self, handle: String, now: Instant) {
        if self.0.len() >= AWAITED_MOST && !self.0.contains_key(&handle) {
            self.0.clear();
        }
        self.0.entry(handle).or_insert(Await { missed: 0, due: now });
    }

    /// How long from `now` until a read is due for one of them (none when
    /// nothing is awaited; zero when one is due already).
    fn wait(&self, now: Instant) -> Option<Duration> {
        self.0.values().map(|one| one.due).min().map(|due| due.saturating_duration_since(now))
    }

    /// After a read that began at `began`: those given (in any form)
    /// dropped; each one due by then counted a miss and due again after its
    /// next step, or let go after its last. How many were let go.
    fn after_read(&mut self, seen: &Recent, began: Instant) -> usize {
        self.0.retain(|handle, _| !seen.has_handle(handle));
        let before = self.0.len();
        self.0.retain(|_, one| {
            if one.due > began {
                return true;
            }
            one.missed += 1;
            one.due = began + AWAIT_FIRST * 2u32.pow(one.missed.saturating_sub(1).min(4));
            one.missed <= AWAIT_TRIES
        });
        before - self.0.len()
    }
}

/// Whom a send is for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Recipient {
    Direct(String),
    Group(String),
}

impl Recipient {
    fn of(send: &Send) -> Result<Recipient, Fail> {
        let conversation = send.conversation.as_ref();
        let group = conversation.is_some_and(|conversation| conversation.kind == ConversationKind::Group) || send.to.kind == Address::GroupId;
        if !group {
            let address = normal_address(&send.to.address);
            if address.is_empty() {
                return Err(fail(code::INVALID_PARAMS, "a send to no one"));
            }
            return Ok(Recipient::Direct(address));
        }
        let raw = conversation.filter(|conversation| conversation.kind == ConversationKind::Group).map_or(send.to.address.as_str(), |conversation| conversation.key.as_str()).trim();
        let id = raw.strip_prefix("group:").unwrap_or(raw).trim();
        if id.is_empty() {
            return Err(fail(code::INVALID_PARAMS, "a group with no id"));
        }
        Ok(Recipient::Group(id.to_owned()))
    }

    fn key(&self) -> String {
        match self {
            Recipient::Direct(address) => address.clone(),
            Recipient::Group(id) => format!("group:{id}"),
        }
    }
}

/// One Sendblue message a send becomes.
enum Unit {
    Text(String),
    Media(Media),
    Reaction { to: String, reaction: String },
    /// An App Card (`app_card`), or one sent before changed in place.
    Card(CardPart),
}

enum Media {
    /// An address Sendblue fetches itself (spec 1).
    Url(String),
    /// A file the host put where this plugin may read it.
    Path { path: PathBuf, name: String, mime: String },
    Data { bytes: Vec<u8>, name: String, mime: String },
}

enum Outcome {
    Accepted(String),
    Uncertain,
}

/// What one post to Sendblue came to.
enum Posted {
    Handle(String),
    Uncertain(String),
    Failed(Fail),
}

impl Plugin {
    fn new(out: Out) -> Plugin {
        Plugin {
            config: Mutex::new(Arc::new(Config::default())),
            memory: Mutex::new(Memory::new()),
            journal: tokio::sync::Mutex::default(),
            turns: Mutex::default(),
            legacy_typing: std::sync::atomic::AtomicBool::new(false),
            out,
            inbound: Mutex::default(),
            saving: Arc::default(),
            saves: std::sync::atomic::AtomicU64::new(0),
            tasks: Mutex::default(),
            catch_up: Notify::new(),
            awaited: Mutex::default(),
            pairing: CodePairing::new(),
        }
    }

    fn config(&self) -> Arc<Config> {
        locked(&self.config).clone()
    }

    fn say(&self, message: Value) {
        let mut out = locked(&self.out);
        let _ = writeln!(out, "{message}");
        let _ = out.flush();
    }

    fn notify(&self, name: &str, params: impl Serialize) {
        match serde_json::to_value(params) {
            Ok(params) => self.say(json!({ "jsonrpc": "2.0", "method": name, "params": params })),
            Err(err) => log(&format!("a {name} could not be written: {err}")),
        }
    }

    fn answer(&self, id: Option<Value>, answer: Result<Value, Fail>) {
        let Some(id) = id else { return };
        match answer {
            Ok(result) => self.say(json!({ "jsonrpc": "2.0", "id": id, "result": result })),
            Err(Fail { code, message, data }) => {
                let mut error = json!({ "code": code, "message": message });
                if let Some(data) = data {
                    error["data"] = data;
                }
                self.say(json!({ "jsonrpc": "2.0", "id": id, "error": error }));
            }
        }
    }

    async fn handle(&self, name: &str, params: Value) -> Result<Value, Fail> {
        match name {
            method::CONFIGURE => self.configure(serde_json::from_value(params).map_err(|err| fail(code::INVALID_PARAMS, err.to_string()))?).await,
            method::HEALTH => Ok(self.health().await),
            method::SEND => self.send(serde_json::from_value(params).map_err(|err| fail(code::INVALID_PARAMS, err.to_string()))?).await,
            method::RESOLVE => {
                // Sendblue reaches any number or address, by iMessage or
                // SMS; the host has already checked the address's form.
                let kind = params.pointer("/address/kind").and_then(Value::as_str).unwrap_or_default();
                match kind {
                    "phone" | "email" | "group_id" => Ok(json!({ "reachable": true })),
                    other => Ok(json!({ "reachable": false, "reason": format!("Sendblue reaches no {other} addresses") })),
                }
            }
            method::FETCH_MEDIA => self.fetch_media(serde_json::from_value(params).map_err(|err| fail(code::INVALID_PARAMS, err.to_string()))?).await,
            method::BACKFILL => self.backfill(serde_json::from_value(params).map_err(|err| fail(code::INVALID_PARAMS, err.to_string()))?).await,
            method::LOCATION => self.location(serde_json::from_value(params).map_err(|err| fail(code::INVALID_PARAMS, err.to_string()))?).await,
            method::REQUEST_LOCATION => self.request_location(serde_json::from_value(params).map_err(|err| fail(code::INVALID_PARAMS, err.to_string()))?).await,
            method::SET_PROFILE_PHOTO => self.set_profile_photo(serde_json::from_value(params).map_err(|err| fail(code::INVALID_PARAMS, err.to_string()))?).await,
            method::PAIR_START => self.pair_start(),
            method::PAIR_FINISH => Ok(serde_json::to_value(self.pairing.finish(PAIR_WAIT).await).unwrap_or_default()),
            method::PAIR_CANCEL => {
                self.pairing.cancel();
                Ok(json!({}))
            }
            method::STOP => Ok(json!({})),
            _ => Err(fail(code::NOT_SUPPORTED, format!("`{name}` is not something this plugin does"))),
        }
    }

    async fn configure(&self, configure: Configure) -> Result<Value, Fail> {
        let secret = |name: &str| configure.secrets.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let setting = |name: &str| configure.settings.get(name).and_then(Value::as_str).map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned);
        // A test may shorten Sendblue's wait, the poll, and the stream's
        // waits; none is a member's setting.
        let ms = |name: &str, or: Duration| configure.settings.get(name).and_then(|value| value.as_u64().or_else(|| value.as_str().and_then(|text| text.parse().ok()))).filter(|ms| *ms > 0).map_or(or, Duration::from_millis);
        let own = configure.own_address.filter(|own| matches!(own.kind, Address::Phone | Address::Email)).map(|own| own.address);
        let config = Config {
            base: setting("base_url").unwrap_or_else(|| SENDBLUE.to_owned()).trim_end_matches('/').to_owned(),
            key_id: secret("api_key_id"),
            secret: secret("api_secret"),
            line: setting("from_number").or(own).map(|line| normal_address(&line)).filter(|line| !line.is_empty()),
            wait: ms("timeout_ms", WAIT),
            poll: ms("poll_ms", POLL),
            retry: ms("stream_retry_ms", RETRY_FIRST),
            idle: ms("stream_idle_ms", STREAM_IDLE),
            check_only: configure.check_only,
            card_app: CardApp::of_settings(setting, CARD_APP_OFF).map_err(|why| fail(code::INVALID_PARAMS, why))?,
        };
        parse(&config.base).map_err(|why| fail(code::INVALID_PARAMS, format!("base_url: {why}")))?;
        let (account_changed, line_changed) = {
            let mut current = locked(&self.config);
            let changed = (current.key_id != config.key_id || current.secret != config.secret, current.line != config.line);
            *current = Arc::new(config);
            changed
        };
        if account_changed {
            locked(&self.memory).forget_account();
        } else if line_changed {
            locked(&self.memory).forget_line();
        }
        // Another line or account may be on newer firmware: the full typing
        // start is tried again.
        if account_changed || line_changed {
            self.legacy_typing.store(false, std::sync::atomic::Ordering::Relaxed);
        }
        // A phrase given out before is for the line as it was.
        self.pairing.cancel();
        // A check writes nothing: no journal, no cursor, not even its folder.
        if !configure.data_dir.is_empty() && !configure.check_only {
            let dir = PathBuf::from(&configure.data_dir);
            let _ = std::fs::create_dir_all(&dir);
            *self.journal.lock().await = Journal::load(dir.join("sends.json"));
            self.load_inbound(dir.join("inbound.json"));
        }
        // A new configuration (a new key, perhaps another account) resumes
        // from no event of the old one.
        locked(&self.inbound).last_event_id = None;
        Ok(json!({}))
    }

    async fn health(&self) -> Value {
        let health = self.check().await;
        locked(&self.memory).last_health = Some((health.state.as_str().to_owned(), health.reason.clone()));
        serde_json::to_value(health).unwrap_or_default()
    }

    /// How the account is: Sendblue asked, and, when the key is good, its
    /// plan and lines. A trouble says its kind (`error_kind`), the fields
    /// it is about, and Sendblue's own words apart (`detail`).
    async fn check(&self) -> Health {
        let config = self.config();
        if config.key_id.is_empty() || config.secret.is_empty() {
            let missing: Vec<String> = [("api_key_id", &config.key_id), ("api_secret", &config.secret)].into_iter().filter(|(_, value)| value.is_empty()).map(|(name, _)| name.to_owned()).collect();
            return Health { error_kind: Some("missing_fields".into()), invalid: missing, ..Health::of(HealthState::NeedsSetup, Some("Sendblue's key id and secret key are not set".into())) };
        }
        match api(&config, "GET", HEALTH_PROBE, None).await {
            Ok((200..=299, _, said)) => {
                let (tier, lines) = self.discover_tier(&config, &said).await;
                let own_address = match &config.line {
                    Some(line) => Some(target_of(line)),
                    None => (lines.len() == 1).then(|| Target { kind: lines[0].kind, address: lines[0].address.clone() }),
                };
                let account_label = (!tier.is_unknown()).then(|| format!("Sendblue {}", tier.label));
                let mut health = Health { tier: Some(tier), account_label, own_address, ..Health::of(HealthState::Ok, None) };
                // A line set that the account does not list. In a check, the
                // setting needs changing before it is kept. On a running
                // channel it is only degraded: the listing is best effort
                // (four probes, each may miss), Sendblue lists a shared
                // line's assignment only in `/api/v2/lines/state`, and the
                // line may be the one Sendblue delivered a claim on. Sends
                // go on, and a line Sendblue will not send from is refused
                // in each send's own answer.
                if let Some(line) = config.line.as_deref().filter(|line| !line.contains('@')) {
                    if !lines.is_empty() && !lines.iter().any(|listed| listed.address == line) {
                        let listed: Vec<&str> = lines.iter().map(|listed| listed.address.as_str()).collect();
                        health.detail = Some(format!("{line} is not among the lines Sendblue listed: {}", listed.join(", ")));
                        health.error_kind = Some("invalid_settings".into());
                        health.invalid = vec!["from_number".into()];
                        if config.check_only {
                            health.state = HealthState::NeedsSetup;
                            health.reason = Some(format!("The line set to send from ({line}) is not one of this Sendblue account's lines"));
                        } else {
                            health.state = HealthState::Degraded;
                            health.reason = Some(format!("The line it sends from ({line}) is not among this Sendblue account's listed lines: if messages fail, choose one of its lines"));
                        }
                    }
                }
                health.lines = lines;
                health
            }
            Ok((status @ (401 | 403), _, said)) => Health {
                error_kind: Some("auth_failed".into()),
                invalid: vec!["api_key_id".into(), "api_secret".into()],
                detail: Some(format!("Sendblue answered {status}: {}", words(&said))),
                ..Health::of(HealthState::NeedsSetup, Some("Sendblue refused the key".into()))
            },
            Ok((429, headers, said)) => {
                let retry_after_ms = headers.get("retry-after").and_then(|value| value.to_str().ok()).and_then(|value| value.trim().parse::<f64>().ok()).filter(|seconds| seconds.is_finite() && *seconds >= 0.0).map(|seconds| (seconds * 1000.0) as u64);
                Health {
                    error_kind: Some("rate_limited".into()),
                    retry_after_ms,
                    detail: Some(format!("Sendblue answered 429: {}", words(&said))),
                    ..Health::of(HealthState::Failing, Some("Sendblue asked to slow down: try again shortly".into()))
                }
            }
            Ok((status, _, said)) => Health {
                error_kind: Some("provider_error".into()),
                detail: Some(format!("Sendblue answered {status}: {}", words(&said))),
                ..Health::of(HealthState::Failing, Some("Sendblue answered with an error".into()))
            },
            Err(net) => Health {
                error_kind: Some("unreachable".into()),
                detail: Some(net.words().to_owned()),
                ..Health::of(HealthState::Failing, Some("Sendblue could not be reached".into()))
            },
        }
    }

    /// `pair_start`: a fresh phrase for the member to text the line, which
    /// claims it; nothing is ever sent from here. The line it goes to is the
    /// one set, else the account's only line.
    fn pair_start(&self) -> Result<Value, Fail> {
        let config = self.config();
        if config.key_id.is_empty() || config.secret.is_empty() {
            return Err(fail(code::AUTH_FAILED, "Sendblue's key id and secret key are not set"));
        }
        let to = config.line.clone().filter(|line| line.starts_with('+')).or_else(|| match locked(&self.memory).discovered.as_slice() {
            [only] => Some(only.address.clone()),
            _ => None,
        });
        let show = self.pairing.start(to, PAIR_TTL).map_err(|why| fail(code::PROVIDER, why))?;
        Ok(json!({ "show": show }))
    }

    /// A message in that is the pairing phrase, texted 1:1 while it holds:
    /// the line is claimed for its sender, and the message is swallowed.
    /// Only words: a reaction, an edit or a file never claims.
    fn claims(&self, config: &Config, row: &Value, received: &Received) -> bool {
        if received.event != InboundEvent::Message || received.parts.iter().any(|part| part.kind != PartKind::Text) {
            return false;
        }
        let text: String = received.parts.iter().filter_map(|part| part.text.as_deref()).collect::<Vec<_>>().join(" ");
        if text.trim().is_empty() || !self.pairing.pending() {
            return false;
        }
        let line = text_of(row, "sendblue_number").or_else(|| text_of(row, "to_number")).or_else(|| config.line.clone()).map(|line| target_of(&line));
        match self.pairing.try_match(&text, received.kind() == ConversationKind::Group, received.from.clone(), line, received.from_name.clone()) {
            MatchOutcome::Claimed => {
                log("the line was claimed by its pairing phrase; that message is not passed on");
                true
            }
            MatchOutcome::VoidedInGroup => {
                log("the pairing phrase was texted in a group: it is void, and claims nothing");
                false
            }
            MatchOutcome::NotClaim => false,
        }
    }

    /// The account's plan, best effort: Sendblue's lines (their state and
    /// usage, and the older list) and limits are asked at once, each within
    /// `PROBE_WAIT`, and whatever they say (a plan, or whether the lines
    /// are shared or dedicated, and whether a dedicated one writes first)
    /// is kept (see [`line_kind`]);
    /// an endpoint that is missing, refuses or does not answer in time says
    /// nothing and never fails the check, nor loses what the others said. A
    /// plan learned while they were asked (an event, a declined send, a new
    /// key or line) is newer, and what they said is dropped.
    /// The health check's own row (`probed`, one message) may name the plan
    /// too, as every row does: taken only when neither probe named one.
    async fn discover_tier(&self, config: &Config, probed: &Value) -> (PluginTier, Vec<AccountLine>) {
        let seq = locked(&self.memory).plan_seq;
        let probing = Config { wait: config.wait.min(PROBE_WAIT), ..config.clone() };
        let probing = &probing;
        // Each within `PROBE_WAIT` of its own, all at once: one that stalls
        // says nothing, and never loses what the others said.
        let probe = |path: &'static str| async move {
            match tokio::time::timeout(PROBE_WAIT, api(probing, "GET", path, None)).await {
                Ok(Ok((200..=299, _, said))) => Some(said),
                Ok(_) => None,
                Err(_) => {
                    log(&format!("the plan probe {path} did not answer in time"));
                    None
                }
            }
        };
        let (state, usage, lines, limits) = tokio::join!(probe("/api/v2/lines/state"), probe("/api/v2/lines/usage"), probe("/api/lines"), probe("/api/accounts/limits"));
        let answers = [lines, limits];
        // A row's plan counts only when it is one this plugin knows: an
        // unknown name never undoes what the lines said.
        let row_plan = || probed.get("data").and_then(Value::as_array).and_then(|rows| rows.first()).or(Some(probed)).and_then(|row| text_of(row, "plan")).map(|plan| normal_plan(&plan)).filter(|plan| recognized_plan(plan));
        let plan = answers.iter().flatten().find_map(|said| plan_in(said, 0)).or_else(row_plan);
        let listed = account_lines(state.as_ref(), &answers);
        let lines = line_kind(state.as_ref(), usage.as_ref(), &answers, config.line.as_deref());
        let mut memory = locked(&self.memory);
        if memory.plan_seq == seq {
            memory.discovered = listed.clone();
        }
        if memory.plan_seq == seq {
            if let Some(plan) = plan {
                memory.adopt_plan(plan);
            }
            if lines.is_some() {
                memory.lines = lines;
            }
            // A plan only a decline implied yields to lines that say
            // otherwise: shared, or a line that writes first (an upgrade).
            if memory.plan_from_decline && matches!(lines, Some(LineKind::Shared | LineKind::DedicatedOutbound)) {
                memory.named_plan = None;
                memory.plan_from_decline = false;
            }
        }
        (memory.tier(), listed)
    }

    // --- in -----------------------------------------------------------------

    // The stream and the poll start once it is configured with a key, and
    // stop (and start again) whenever it is configured anew or stopped.

    fn start_inbound(self: &Arc<Self>) {
        let config = self.config();
        if config.key_id.is_empty() || config.secret.is_empty() || config.check_only {
            return;
        }
        let stream = tokio::spawn(self.clone().stream_loop(config.clone()));
        let poll = tokio::spawn(self.clone().poll_loop(config));
        locked(&self.tasks).extend([stream, poll]);
    }

    fn stop_inbound(&self) {
        let tasks: Vec<JoinHandle<()>> = locked(&self.tasks).drain(..).collect();
        if tasks.is_empty() {
            return;
        }
        for task in tasks {
            task.abort();
        }
        // Written before it is configured again or stops: not left behind.
        if let Some(cursor) = self.inbound_to_save() {
            write_inbound(&self.saving, cursor);
        }
    }

    /// The cursor in `inbound.json`. Read once for a folder: what is held
    /// is never older than what is on disk. No handle is kept on disk: a
    /// message given before a restart that the hub never committed (it was
    /// still held, waiting out its quiet) is given again after it, and the
    /// hub's record knows a repeat by its handle (`channel:<id>:<handle>`).
    fn load_inbound(&self, path: PathBuf) {
        if locked(&self.inbound).path.as_ref() == Some(&path) {
            return;
        }
        let mut cursor = Cursor::load(&path);
        cursor.swallowed.prune(now_ms());
        *locked(&self.inbound) = Inbound { path: Some(path), since: cursor.since, floor: cursor.floor, made: cursor.made, last_event_id: None, swallowed: cursor.swallowed };
    }

    /// The cursor written to `inbound.json`, off the runtime's thread: the
    /// write is synced to disk, and the poll never holds a send while it
    /// is (this runtime has the one thread). Writes land in the order the
    /// cursor was taken; one overtaken by a newer is let go.
    fn save_inbound(&self) {
        let Some(cursor) = self.inbound_to_save() else { return };
        let saving = self.saving.clone();
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => drop(runtime.spawn_blocking(move || write_inbound(&saving, cursor))),
            Err(_) => write_inbound(&saving, cursor),
        }
    }

    /// The cursor as it is now, with its generation and where it goes.
    fn inbound_to_save(&self) -> Option<(u64, PathBuf, Cursor)> {
        let mut inbound = locked(&self.inbound);
        inbound.swallowed.prune(now_ms());
        let path = inbound.path.clone()?;
        // Taken under the cursor's lock: a later generation is a later cursor.
        let generation = self.saves.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        Some((generation, path, Cursor { since: inbound.since, floor: inbound.floor, made: inbound.made, swallowed: inbound.swallowed.clone() }))
    }

    /// Sendblue's event stream, kept open: after a drop it is opened again
    /// with a growing, jittered wait, from the first again only once a
    /// stream stayed open [`STEADY`] (heartbeats alone never reset it), the
    /// most for a refused key. A stream that comes back after one was lost
    /// wakes the poll to catch up, at most once each [`STEADY`], so a
    /// flapping stream never floods the message list.
    async fn stream_loop(self: Arc<Self>, config: Arc<Config>) {
        let most = RETRY_MOST.max(config.retry);
        let mut wait = config.retry;
        let mut again = false;
        let mut caught_up: Option<tokio::time::Instant> = None;
        loop {
            let opened = tokio::time::Instant::now();
            let wake = again && caught_up.is_none_or(|at| at.elapsed() >= STEADY);
            let ended = self.stream_once(&config, wake).await;
            again = true;
            match ended {
                Ended::Dropped { events, why } => {
                    if wake {
                        caught_up = Some(opened);
                    }
                    log(&format!("Sendblue's event stream ended after {events} events ({why}); opening it again"));
                    if opened.elapsed() >= STEADY {
                        wait = config.retry;
                    }
                }
                Ended::Refused { status, why } => {
                    // Whatever it was resuming from, it is not that now.
                    if (400..500).contains(&status) {
                        locked(&self.inbound).last_event_id = None;
                    }
                    if matches!(status, 401 | 403) {
                        log(&format!("Sendblue refused the key for its event stream ({status}: {why}); the poll goes on"));
                        wait = most;
                    } else {
                        log(&format!("Sendblue's event stream answered {status}: {why}; the poll goes on"));
                    }
                }
                Ended::Failed(why) => log(&format!("Sendblue's event stream did not open: {why}")),
            }
            tokio::time::sleep(jittered(wait)).await;
            wait = (wait * 2).min(most);
        }
    }

    /// One opening of the stream, read until it ends; `wake` wakes the poll
    /// once it is open.
    async fn stream_once(&self, config: &Config, wake: bool) -> Ended {
        let url = format!("{}{EVENTS}", config.base);
        let last = {
            let mut inbound = locked(&self.inbound);
            // An id that is no header value is never sent, nor kept.
            if inbound.last_event_id.as_deref().is_some_and(|id| !header_safe(id)) {
                inbound.last_event_id = None;
            }
            inbound.last_event_id.clone()
        };
        let mut headers = vec![("accept", "text/event-stream"), ("cache-control", "no-cache"), ("sb-api-key-id", config.key_id.as_str()), ("sb-api-secret-key", config.secret.as_str())];
        if let Some(last) = last.as_deref() {
            headers.push(("last-event-id", last));
        }
        let response = match request("GET", &url, &headers, empty(), None, config.wait).await {
            Ok(response) => response,
            Err(net) => return Ended::Failed(net.words().to_owned()),
        };
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            let said = read_json(response.into_body(), config.wait).await.unwrap_or(Value::Null);
            return Ended::Refused { status, why: words(&said) };
        }
        if wake {
            self.catch_up.notify_one();
        }
        let mut body = response.into_body();
        let mut sse = Sse::default();
        let mut events = 0usize;
        loop {
            let frame = match tokio::time::timeout(config.idle, body.frame()).await {
                Err(_) => return Ended::Dropped { events, why: format!("nothing came for {} s", config.idle.as_secs_f32()) },
                Ok(None) => return Ended::Dropped { events, why: "Sendblue closed it".into() },
                Ok(Some(Err(err))) => return Ended::Dropped { events, why: err.to_string() },
                Ok(Some(Ok(frame))) => frame,
            };
            let Ok(bytes) = frame.into_data() else { continue };
            match sse.feed(&bytes) {
                Ok(said) => {
                    for event in said {
                        events += 1;
                        self.on_event(event);
                    }
                }
                Err(why) => return Ended::Dropped { events, why },
            }
        }
    }

    /// One event from the stream: Sendblue's `{id, type, occurred_at,
    /// version, data}`, or a bare row with its type in `event:`. Sendblue
    /// says `data` is minimal, so a message is never taken from it: an
    /// inbound `message.*` event only wakes the poll, which gives the full
    /// row from the message list. Only a message that came in
    /// (`message.received`, or a bare row read as one) is awaited, tried
    /// again shortly when it is not listed yet; an edit, an unsend or any
    /// other change to a message wakes the poll once and is left to it.
    /// Typing and our own sends' statuses are taken from the stream,
    /// the only place they come from. Heartbeats in any form, and events
    /// that are not messages, pass quietly.
    fn on_event(&self, event: SseEvent) {
        if let Some(id) = &event.id {
            locked(&self.inbound).last_event_id = Some(id.clone()).filter(|id| !id.is_empty());
        }
        if event.event.as_deref().is_some_and(|kind| KEEPALIVES.contains(&kind.to_ascii_lowercase().as_str())) {
            return;
        }
        let Some(posted) = event_body(&event) else { return };
        let kind = posted.get("type").and_then(Value::as_str).unwrap_or_default().to_owned();
        if !kind.is_empty() && !kind.contains('.') {
            return;
        }
        self.observe_plan(&posted);
        if kind.contains('.') && !(kind.starts_with("message.") || kind.starts_with("typing.")) {
            return;
        }
        let line = self.config().line.clone();
        let read = {
            let memory = locked(&self.memory);
            read(&posted, line.as_deref(), &|handle| memory.reactions.contains(handle))
        };
        match read {
            Read::Typing(_) | Read::Status { .. } => {
                self.take(read);
            }
            Read::Message { .. } | Read::Nothing(_) => {
                let row = row_of(&posted);
                let named = matches!(read, Read::Message { .. }) || message_handle(row).is_some();
                if !named || kind.starts_with("typing.") || row.get("is_typing").is_some() || flag(row, "is_outbound") {
                    return;
                }
                if let (Some(line), Some(ours)) = (line.as_deref(), text_of(row, "sendblue_number").or_else(|| text_of(row, "to_number"))) {
                    if normal_address(&ours) != line {
                        return;
                    }
                }
                if came_in(&kind, &read) {
                    self.await_row(row);
                } else {
                    self.catch_up.notify_one();
                }
            }
        }
    }

    /// A message the stream named: the poll is woken for its full row, and
    /// its handle awaited until a read gives it.
    fn await_row(&self, row: &Value) {
        if let Some(handle) = message_handle(row) {
            if !locked(&self.memory).seen.has_handle(&handle) {
                locked(&self.awaited).name(handle, Instant::now());
            }
        }
        self.catch_up.notify_one();
    }

    /// Every [`POLL`] the line's inbound history from the cursor; at once
    /// when the stream names a message, when the stream is back, or on a
    /// start with a cursor from before; never two reads within
    /// [`POLL_GAP`]. A message the stream said came in that a read did not
    /// list yet is read for again after 1, 2 and 4 s, each on its own clock
    /// ([`Awaited`]), then left to the next interval. With no cursor (a new
    /// channel, or a lost `inbound.json`), the cursor starts now and a
    /// floor under every poll starts at Sendblue's own now (see
    /// [`fresh_floor`]): the poll replays only the few seconds of clock
    /// slack under it, and what a lost cursor missed is left to the hub's
    /// backfill (see [`backfill_floor`]).
    async fn poll_loop(self: Arc<Self>, config: Arc<Config>) {
        let fresh = locked(&self.inbound).since.is_none();
        if fresh {
            let asked = now_ms();
            let started = Instant::now();
            let said = sendblue_now(&config).await;
            let took = took_ms(started, Instant::now(), asked, now_ms());
            if let Some(at) = said.filter(|at| !believed(*at, asked)) {
                log(&format!("Sendblue's Date ({}) is not believed, over a day from this machine's ({}); the first reads start a minute back", iso(at), iso(asked)));
            }
            let floor = fresh_floor(asked, took, said);
            {
                let mut inbound = locked(&self.inbound);
                if inbound.since.is_none() {
                    inbound.since = Some(asked);
                    inbound.floor = Some(floor);
                    inbound.made = Some(asked);
                }
            }
            self.save_inbound();
        }
        let mut due = !fresh;
        let mut last: Option<tokio::time::Instant> = None;
        loop {
            if !due {
                let wait = locked(&self.awaited).wait(Instant::now()).map_or(config.poll, |wait| wait.min(config.poll));
                tokio::select! {
                    () = tokio::time::sleep(wait) => {}
                    () = self.catch_up.notified() => {}
                }
            }
            due = false;
            if let Some(gap) = last.map(|at| at.elapsed()).filter(|gap| *gap < POLL_GAP) {
                tokio::time::sleep(POLL_GAP - gap).await;
            }
            last = Some(tokio::time::Instant::now());
            let began = Instant::now();
            if let Err(why) = self.poll_once(&config).await {
                log(&format!("the inbound history was not read: {why}; tried again in {} s", config.poll.as_secs()));
            }
            let let_go = {
                let memory = locked(&self.memory);
                locked(&self.awaited).after_read(&memory.seen, began)
            };
            if let_go > 0 {
                log(&format!("{let_go} messages the stream named are not listed yet; the next read takes them"));
            }
        }
    }

    /// The history since the cursor (less [`OVERLAP_MS`], never under the
    /// floor), passed on unless seen; the cursor moves to when this read
    /// began, or, when the history ran past what one read takes, to the
    /// newest row it got.
    async fn poll_once(&self, config: &Config) -> Result<usize, String> {
        let began = now_ms();
        let (since, floor) = {
            let inbound = locked(&self.inbound);
            (inbound.since.unwrap_or(began), inbound.floor)
        };
        let (rows, whole) = list_all(config, false, read_from(since, floor), None).await?;
        let received = self.read_rows(config, &rows);
        let count = received.len();
        for one in received {
            self.notify(method::RECEIVED, one);
        }
        let next = if whole { began } else { rows.iter().filter_map(updated_of).max().unwrap_or(since) };
        {
            let mut inbound = locked(&self.inbound);
            inbound.since = Some(next.max(inbound.since.unwrap_or(since)));
        }
        self.save_inbound();
        Ok(count)
    }

    /// Listed rows read, the new ones taken, oldest first.
    fn read_rows(&self, config: &Config, rows: &[Value]) -> Vec<Received> {
        let mut received = Vec::new();
        for row in rows {
            let read = {
                let memory = locked(&self.memory);
                read(row, config.line.as_deref(), &|handle| memory.reactions.contains(handle))
            };
            // A claim swallowed before (this process or the one before it,
            // a restart re-reading the overlap): never given, phrase or not.
            if let Read::Message { received: one, .. } = &read {
                if one.id.as_deref().is_some_and(|id| locked(&self.inbound).swallowed.contains(id, now_ms())) {
                    continue;
                }
            }
            // Taken first, so a claim is seen once and never given by a
            // later read or backfill either.
            if let Some(one) = self.take(read) {
                if self.claims(config, row, &one) {
                    // Kept with the cursor, so a restart never gives it.
                    if let Some(id) = one.id.as_deref() {
                        locked(&self.inbound).swallowed.insert(id, now_ms());
                        self.save_inbound();
                    }
                    continue;
                }
                received.push(one);
            }
        }
        received.sort_by_key(|one| one.at);
        received
    }

    /// A plan an event names (`plan`, on a message or a status): the newest
    /// word on the plan, so it replaces whatever was known (an earlier probe
    /// included), and when the tier it makes differs the host is told at
    /// once, so the hub shows the plan without waiting for the next check.
    fn observe_plan(&self, posted: &Value) {
        let row = posted.get("data").filter(|data| data.is_object()).unwrap_or(posted);
        // Only a plan this plugin knows: an unknown name on a row never
        // undoes what the lines or an earlier answer said.
        let Some(plan) = ["plan", "account_plan", "plan_type"].iter().find_map(|key| text_of(row, key).or_else(|| text_of(posted, key))).map(|plan| normal_plan(&plan)).filter(|plan| recognized_plan(plan)) else {
            return;
        };
        self.learn_plan(plan, false);
    }

    /// A plan Sendblue said out of band (an event, or a send it declined for
    /// the plan, `declined`): the newest word, so it replaces what was known
    /// and a probe in flight never overwrites it; when the tier it makes
    /// differs, the host is told at once (`health_changed`). A plan only a
    /// decline implied yields to the next lines that say otherwise.
    fn learn_plan(&self, plan: String, declined: bool) {
        let health = {
            let mut memory = locked(&self.memory);
            let before = memory.tier();
            memory.plan_seq += 1;
            // A decline confirming a plan Sendblue already named outright
            // leaves it named outright.
            let api = pill_proto::tier::source::API;
            let said_outright = !memory.plan_from_decline && memory.named_plan.as_ref().is_some_and(|(named, _)| named_tier(named, api).map(|tier| tier.id) == named_tier(&plan, api).map(|tier| tier.id));
            // The stream is Sendblue's API too, and so is its decline.
            memory.adopt_plan(plan);
            if declined {
                memory.plan_from_decline = !said_outright;
            }
            if memory.tier() == before {
                return;
            }
            let (state, reason) = memory.last_health.clone().unwrap_or_else(|| ("ok".into(), None));
            let mut health = json!({ "state": state, "tier": memory.tier() });
            if let Some(reason) = reason {
                health["reason"] = json!(reason);
            }
            health
        };
        self.notify(method::HEALTH_CHANGED, health);
    }

    /// What was read, remembered and passed on: notifications at once, a
    /// message given back unless it was seen before.
    fn take(&self, read: Read) -> Option<Received> {
        match read {
            Read::Nothing(why) => {
                log(&format!("not taken: {why}"));
                None
            }
            Read::Typing(typing) => {
                self.notify(method::TYPING, typing);
                None
            }
            Read::Status { status, conversation } => {
                if let (Some(key), Some(transport)) = (conversation, status.transport) {
                    locked(&self.memory).travelled(key, transport);
                }
                self.notify(method::STATUS, status);
                None
            }
            Read::Message { received, conversation, reaction } => {
                let membership = {
                    let mut memory = locked(&self.memory);
                    // A row with no handle (never seen yet) is known by
                    // who, when and what, so the stream's copy and the
                    // poll's are still one.
                    let key = received.id.clone().unwrap_or_else(|| anonymous_key(&received));
                    if !memory.seen.insert(&key) {
                        return None;
                    }
                    if let Some(handle) = reaction.as_deref() {
                        memory.reactions.insert(handle);
                    }
                    if let Some(transport) = received.transport {
                        memory.came_by(conversation.clone(), transport);
                    }
                    match received.conversation.as_ref().filter(|talk| talk.kind == ConversationKind::Group && !talk.participants.is_empty()) {
                        Some(talk) => {
                            let now = (talk.participants.clone(), talk.name.clone());
                            let changed = memory.groups.get(&conversation) != Some(&now);
                            if changed {
                                if memory.groups.len() >= CONVERSATIONS_MOST {
                                    memory.groups.clear();
                                }
                                memory.groups.insert(conversation.clone(), now);
                            }
                            changed.then(|| Membership { conversation: talk.clone(), participants: talk.participants.clone(), name: talk.name.clone() })
                        }
                        None => None,
                    }
                };
                if let Some(membership) = membership {
                    self.notify(method::MEMBERSHIP, membership);
                }
                Some(*received)
            }
        }
    }

    /// The hub's `backfill`: from `since` less [`OVERLAP_MS`]; for a hub
    /// that first heard the line after this cursor was made, never under
    /// the poll's floor (see [`backfill_floor`]), so a backfill soon after
    /// a new channel's setup replays nothing from before it, while one
    /// from older history (a lost cursor) is read whole.
    async fn backfill(&self, backfill: Backfill) -> Result<Value, Fail> {
        let config = self.config();
        let floor = {
            let inbound = locked(&self.inbound);
            backfill_floor(backfill.since, inbound.made, inbound.floor)
        };
        let rows = list(&config, false, read_from(backfill.since, floor), None).await.map_err(|why| fail(code::PROVIDER, why))?;
        let received = self.read_rows(&config, &rows);
        Ok(json!({ "received": received }))
    }

    /// A file fetched into the host's staging file, within [`MEDIA_WHOLE`]
    /// all told (a slow trickle that never stalls is cut off too); what
    /// was written of one cut off is removed.
    async fn fetch_media(&self, fetch: FetchMedia) -> Result<Value, Fail> {
        let dest = PathBuf::from(&fetch.dest);
        match tokio::time::timeout(MEDIA_WHOLE, self.fetch_media_once(fetch)).await {
            Ok(done) => done,
            Err(_) => {
                if std::fs::symlink_metadata(&dest).is_ok_and(|meta| meta.file_type().is_file()) {
                    let _ = std::fs::remove_file(&dest);
                }
                Err(fail(code::PROVIDER, format!("the download took longer than {} s", MEDIA_WHOLE.as_secs())))
            }
        }
    }

    async fn fetch_media_once(&self, fetch: FetchMedia) -> Result<Value, Fail> {
        let config = self.config();
        let dest = PathBuf::from(&fetch.dest);
        match std::fs::symlink_metadata(&dest) {
            Ok(meta) if !meta.file_type().is_file() => return Err(fail(code::INVALID_PARAMS, format!("{} is not a plain file", dest.display()))),
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(fail(code::PROVIDER, format!("{}: {err}", dest.display()))),
        }
        let mut url = fetch.media_ref.trim().to_owned();
        media_allowed(&config, &url)?;
        let mut hops = 0;
        let response = loop {
            let target = parse(&url).map_err(|why| fail(code::INVALID_PARAMS, why))?;
            // The key goes to Sendblue's own address only, never a CDN.
            let ours = parse(&config.base).is_ok_and(|base| base.origin() == target.origin());
            let keys = [("sb-api-key-id", config.key_id.as_str()), ("sb-api-secret-key", config.secret.as_str())];
            let headers: &[(&str, &str)] = if ours { &keys } else { &[] };
            let response = request("GET", &url, headers, empty(), None, config.wait).await.map_err(|net| fail(code::PROVIDER, format!("the file could not be fetched: {}", net.words())))?;
            let status = response.status().as_u16();
            if (300..400).contains(&status) {
                let Some(location) = response.headers().get("location").and_then(|value| value.to_str().ok()) else {
                    return Err(fail(code::PROVIDER, format!("the file's address answered {status} and no location")));
                };
                hops += 1;
                if hops > REDIRECTS_MOST {
                    return Err(fail(code::PROVIDER, "the file's address redirected more than 3 times"));
                }
                url = joined(&url, location);
                media_allowed(&config, &url)?;
                continue;
            }
            break response;
        };
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            let why = if matches!(status, 404 | 410) { format!("the file is gone ({status}); Sendblue keeps files 30 days") } else { format!("the file's address answered {status}") };
            return Err(fail(code::PROVIDER, why));
        }
        let declared = response.headers().get("content-length").and_then(|value| value.to_str().ok()).and_then(|value| value.trim().parse::<u64>().ok());
        if declared.is_some_and(|length| length > fetch.max_bytes) {
            return Err(fail(code::REFUSED, format!("the file is {} bytes, over the {} allowed", declared.unwrap_or_default(), fetch.max_bytes)));
        }
        let mime = response.headers().get("content-type").and_then(|value| value.to_str().ok()).and_then(|value| value.split(';').next()).map(|value| value.trim().to_ascii_lowercase()).filter(|value| !value.is_empty());
        let file = open_dest(&dest).map_err(|why| fail(code::PROVIDER, why))?;
        let mut file = file;
        let mut body = response.into_body();
        let mut size: u64 = 0;
        let streamed: Result<(), Fail> = async {
            loop {
                let frame = match tokio::time::timeout(IDLE, body.frame()).await {
                    Err(_) => return Err(fail(code::PROVIDER, "the download stalled")),
                    Ok(None) => return Ok(()),
                    Ok(Some(Err(err))) => return Err(fail(code::PROVIDER, format!("the download broke off: {err}"))),
                    Ok(Some(Ok(frame))) => frame,
                };
                let Ok(data) = frame.into_data() else { continue };
                size += data.len() as u64;
                if size > fetch.max_bytes {
                    return Err(fail(code::REFUSED, format!("the file is over the {} bytes allowed", fetch.max_bytes)));
                }
                // Local disk, a frame at a time (tokio's fs is not in this build).
                file.write_all(&data).map_err(|err| fail(code::PROVIDER, format!("{}: {err}", dest.display())))?;
            }
        }
        .await;
        let streamed = match streamed {
            Ok(()) => file.flush().map_err(|err| fail(code::PROVIDER, format!("{}: {err}", dest.display()))),
            failed => failed,
        };
        if let Err(failed) = streamed {
            drop(file);
            let _ = std::fs::remove_file(&dest);
            return Err(failed);
        }
        Ok(json!({ "size": size, "mime": mime }))
    }

    // --- out ----------------------------------------------------------------

    async fn send(&self, send: Send) -> Result<Value, Fail> {
        if self.config().check_only {
            return Err(fail(code::REFUSED, "a check sends nothing"));
        }
        let config = self.config();
        let to = Recipient::of(&send)?;
        let (basic, reacted) = {
            let memory = locked(&self.memory);
            let basic = memory.transports.get(&to.key()) == Some(&Transport::Basic);
            let reacted = send.reply_to.as_deref().is_some_and(|handle| memory.reactions.contains(handle));
            (basic, reacted)
        };
        // SMS shows no typing, no read receipt and no tapback: refused here,
        // never sent to be refused by Sendblue.
        if send.parts.iter().any(|part| part.kind == PartKind::Typing) {
            if basic {
                return Err(fail(code::NOT_SUPPORTED, "this conversation is on SMS now, which shows no typing"));
            }
            return self.typing(&config, &to).await;
        }
        if send.parts.iter().any(|part| part.kind == PartKind::ReadReceipt) {
            if basic {
                return Err(fail(code::NOT_SUPPORTED, "this conversation is on SMS now, which shows no read receipts"));
            }
            return self.mark_read(&config, &to).await;
        }
        let mut units = Vec::new();
        for part in &send.parts {
            match part.kind {
                PartKind::Text => units.extend(chunks(part.text.as_deref().unwrap_or_default(), TEXT_MOST).into_iter().map(Unit::Text)),
                PartKind::VoiceNote | PartKind::Image | PartKind::File => units.push(Unit::Media(media_of(part)?)),
                PartKind::Reaction => {
                    if basic {
                        return Err(fail(code::NOT_SUPPORTED, "this conversation is on SMS now, which carries no reactions"));
                    }
                    // Sendblue reacts only from a named line.
                    if config.line.is_none() {
                        return Err(fail(code::REFUSED, "the line it sends from (from_number) is not set: Sendblue reacts only from a named line"));
                    }
                    let to_handle = part.to.clone().filter(|handle| !handle.trim().is_empty()).ok_or_else(|| fail(code::INVALID_PARAMS, "a reaction to no message (to)"))?;
                    if locked(&self.memory).reactions.contains(&to_handle) {
                        return Err(fail(code::INVALID_PARAMS, "that message is a tapback, and a tapback cannot be reacted to"));
                    }
                    let emoji = part.emoji.clone().filter(|emoji| !emoji.trim().is_empty()).ok_or_else(|| fail(code::INVALID_PARAMS, "a reaction with no emoji"))?;
                    units.push(Unit::Reaction { to: to_handle, reaction: tapback_name(&emoji) });
                }
                // An App Card goes over iMessage alone, from a named line,
                // in a 1:1 conversation, opening the line's card app.
                PartKind::Card => {
                    if basic {
                        return Err(fail(code::NOT_SUPPORTED, "this conversation is on SMS now, which carries no app cards"));
                    }
                    let card = part.card.clone().ok_or_else(|| fail(code::INVALID_PARAMS, "a card part with no card"))?;
                    card_request(&config, &to, &card, None)?;
                    units.push(Unit::Card(card));
                }
                other => return Err(fail(code::NOT_SUPPORTED, format!("Sendblue does not send {}", other.as_str()))),
            }
        }
        if units.is_empty() {
            return Err(fail(code::INVALID_PARAMS, "a message with nothing in it"));
        }
        // A group send always names a group that exists (Sendblue makes one
        // only from a list of numbers, which this plugin never sends), so
        // nothing is held back here, even on the Free plan (a plan read from
        // the lines may be stale): a plan refusal is Sendblue's own, said
        // with the plan the line is on and, for a group, why.
        // No thread over SMS, and never onto a tapback.
        let reply_to = send.reply_to.clone().filter(|handle| !handle.trim().is_empty() && !basic && !reacted);
        // Sends to one conversation go one at a time, in order; sends to
        // others go beside them, never behind a slow one. The journal is
        // held only while it is read or written, never across a request.
        let began = Instant::now();
        let _turn = self.turn(&to.key()).await;
        let mut timing = Timing { lock_wait: began.elapsed(), ..Timing::default() };
        let mut last = String::new();
        let many = units.len() > 1;
        let mut answer = json!({ "id": "", "state": "accepted" });
        let mut refused = None;
        for (n, unit) in units.iter().enumerate() {
            let key = send.idempotency_key.as_deref().filter(|key| !key.is_empty()).map(|key| if many { format!("{key}#{n}") } else { key.to_owned() });
            let threaded = if n == 0 { reply_to.clone() } else { None };
            // The plan as known once it was refused: a refusal may teach it.
            match self.unit(&config, key, &to, unit, threaded, &mut timing).await {
                Ok(Outcome::Accepted(handle)) => last = handle,
                // What follows waits for the host's next try, in order.
                Ok(Outcome::Uncertain) => {
                    answer["state"] = json!("uncertain");
                    last.clear();
                    break;
                }
                Err(failed) => {
                    refused = Some(on_plan(failed, &locked(&self.memory).tier()));
                    break;
                }
            }
        }
        let total = began.elapsed();
        let outcome = if refused.is_some() { "failed" } else { answer["state"].as_str().unwrap_or_default() };
        log(&timing.line("send", outcome, units.len(), total));
        if let Some(refused) = refused {
            return Err(refused);
        }
        answer["id"] = json!(last);
        answer["timing"] = timing.json(total);
        Ok(answer)
    }

    /// The turn of one conversation's sends: held across a send, so sends
    /// to it go one at a time, in order. The map keeps only conversations
    /// being written to now.
    async fn turn(&self, conversation: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let one = {
            let mut turns = locked(&self.turns);
            turns.retain(|_, one| Arc::strong_count(one) > 1);
            turns.entry(conversation.to_owned()).or_default().clone()
        };
        one.lock_owned().await
    }

    /// The journal, held only for what is read or written to it there and
    /// then: never across a request. The wait counts as the send's.
    async fn journal<T>(&self, timing: &mut Timing, with: impl FnOnce(&mut Journal) -> T) -> T {
        let began = Instant::now();
        let mut journal = self.journal.lock().await;
        timing.lock_wait += began.elapsed();
        with(&mut journal)
    }

    /// The journal changed and written: the write (synced to disk) goes on
    /// a blocking thread, so sends to other conversations never stall on
    /// it, while the journal stays held, so writes land in order. Its time
    /// counts as the send's wait on the journal.
    async fn journal_saved(&self, timing: &mut Timing, with: impl FnOnce(&mut Journal)) {
        let began = Instant::now();
        let mut journal = self.journal.lock().await;
        with(&mut journal);
        if let Some((path, bytes)) = journal.pending_save() {
            if tokio::task::spawn_blocking(move || write_journal(&path, &bytes)).await.is_err() {
                log("sends.json could not be written: its write stopped; a resend after a restart may not be recognised");
            }
        }
        drop(journal);
        timing.lock_wait += began.elapsed();
    }

    /// One Sendblue message, once per key. Called in its conversation's
    /// turn: no other send of the same key runs meanwhile.
    async fn unit(&self, config: &Config, key: Option<String>, to: &Recipient, unit: &Unit, reply_to: Option<String>, timing: &mut Timing) -> Result<Outcome, Fail> {
        let (before, claimed) = match &key {
            Some(key) => self.journal(timing, |journal| (journal.entries.get(key).cloned(), journal.claimed())).await,
            None => (None, HashSet::new()),
        };
        if let Some(entry) = &before {
            if let Some(handle) = &entry.handle {
                return Ok(Outcome::Accepted(handle.clone()));
            }
            // Tried before, and not known to have gone: look for it first.
            let began = Instant::now();
            let found = reconcile(config, &claimed, entry).await;
            timing.reconcile += began.elapsed();
            match found {
                Ok(Some(handle)) => {
                    if let Some(key) = &key {
                        self.journal_saved(timing, |journal| {
                            if let Some(entry) = journal.entries.get_mut(key) {
                                entry.handle = Some(handle.clone());
                            }
                        })
                        .await;
                    }
                    return Ok(Outcome::Accepted(handle));
                }
                Ok(None) if now_ms() - entry.last_at < SETTLE_MS => return Ok(Outcome::Uncertain),
                Ok(None) => {}
                Err(why) => {
                    log(&format!("could not look for an earlier attempt: {why}"));
                    return Ok(Outcome::Uncertain);
                }
            }
        }
        let media_url = match unit {
            Unit::Media(Media::Url(url)) => Some(url.clone()),
            Unit::Media(media) => match before.as_ref().and_then(|entry| entry.media_url.clone()) {
                Some(url) => Some(url),
                None => {
                    let began = Instant::now();
                    let uploaded = upload(config, media).await;
                    timing.upload += began.elapsed();
                    Some(uploaded?)
                }
            },
            Unit::Text(_) | Unit::Reaction { .. } | Unit::Card(_) => None,
        };
        let now = now_ms();
        if let Some(key) = &key {
            let entry = Entry {
                first_at: before.as_ref().map_or(now, |entry| entry.first_at),
                last_at: now,
                handle: None,
                to: to.key(),
                content: match unit {
                    Unit::Text(text) => Some(digest(&normalized(text))),
                    _ => None,
                },
                media_url: media_url.clone(),
            };
            self.journal_saved(timing, |journal| {
                journal.entries.insert(key.clone(), entry);
            })
            .await;
        }
        let began = Instant::now();
        let mut posted = self.post(config, to, unit, media_url.as_deref(), reply_to.as_deref()).await;
        if reply_to.is_some() && matches!(&posted, Posted::Failed(failed) if failed.data.as_ref().is_some_and(|data| data["thread_refused"] == true)) {
            // SMS refuses threaded replies: once more without the thread.
            // The first surely did not go.
            log("a threaded send was refused; sending it without the thread");
            locked(&self.memory).travelled(to.key(), Transport::Basic);
            posted = self.post(config, to, unit, media_url.as_deref(), None).await;
        }
        timing.http += began.elapsed();
        match posted {
            Posted::Handle(handle) => {
                if let Some(key) = &key {
                    self.journal_saved(timing, |journal| {
                        if let Some(entry) = journal.entries.get_mut(key) {
                            entry.handle = Some(handle.clone());
                        }
                    })
                    .await;
                }
                Ok(Outcome::Accepted(handle))
            }
            Posted::Uncertain(why) => {
                log(&format!("a send may or may not have gone: {why}"));
                if key.is_none() {
                    return Err(fail(code::PROVIDER, format!("Sendblue may or may not have sent it: {why}")));
                }
                Ok(Outcome::Uncertain)
            }
            Posted::Failed(failed) => {
                // Nothing went: the next try need not wait for a copy.
                if let Some(key) = &key {
                    self.journal_saved(timing, |journal| {
                        match before {
                            Some(before) => {
                                journal.entries.insert(key.clone(), before);
                            }
                            None => {
                                journal.entries.remove(key);
                            }
                        }
                    })
                    .await;
                }
                Err(failed)
            }
        }
    }

    async fn post(&self, config: &Config, to: &Recipient, unit: &Unit, media_url: Option<&str>, reply_to: Option<&str>) -> Posted {
        let (path, body) = match unit {
            Unit::Card(card) => match card_request(config, to, card, reply_to) {
                Ok((path, body)) => (path, body),
                Err(failed) => return Posted::Failed(failed),
            },
            Unit::Reaction { to: handle, reaction } => {
                let mut body = json!({ "message_handle": handle, "reaction": reaction });
                if let Some(line) = &config.line {
                    body["from_number"] = json!(line);
                }
                ("/api/send-reaction".to_owned(), body)
            }
            Unit::Text(_) | Unit::Media(_) => {
                let (path, mut body) = match to {
                    Recipient::Direct(number) => ("/api/send-message", json!({ "number": number })),
                    Recipient::Group(id) => ("/api/send-group-message", json!({ "group_id": id })),
                };
                if let Some(line) = &config.line {
                    body["from_number"] = json!(line);
                }
                if let Unit::Text(text) = unit {
                    body["content"] = json!(text);
                }
                if let Some(url) = media_url {
                    body["media_url"] = json!(url);
                }
                if let Some(handle) = reply_to {
                    body["reply_to"] = json!({ "message_handle": handle });
                }
                (path.to_owned(), body)
            }
        };
        let (status, headers, said) = match api(config, "POST", &path, Some(body)).await {
            Ok(answered) => answered,
            Err(Net::NotSent(why)) => return Posted::Failed(fail(code::PROVIDER, format!("Sendblue could not be reached: {why}"))),
            Err(Net::Uncertain(why)) => return Posted::Uncertain(why),
        };
        if status >= 500 {
            return Posted::Uncertain(format!("Sendblue answered {status}: {}", words(&said)));
        }
        if let Some(mut refused) = refusal(status, &headers, &said) {
            // Declined for the plan itself (`INBOUND_ONLY_PLAN`): the line
            // is on the AI Agent plan, learned now, so this refusal and
            // the next health answer say so.
            if refused.code == code::REFUSED && inbound_only_declined(&said) {
                self.learn_plan(INBOUND_ONLY.into(), true);
            }
            // Refused for the thread itself (SMS, or no threading there):
            // sent once more without it. Any other refusal (a handle it does
            // not know, a bad request) is the send's own, and the
            // conversation stays as it travels.
            if reply_to.is_some() && matches!(refused.code, code::PROVIDER | code::NOT_SUPPORTED) && !declined(&said) && thread_unsupported(&said) {
                refused.data = Some(json!({ "thread_refused": true }));
            }
            // A message to a group (not its upload, not a tapback): said as
            // the group's refusal when it is the plan's.
            if matches!(to, Recipient::Group(_)) && !matches!(unit, Unit::Reaction { .. }) {
                let tier = locked(&self.memory).tier();
                refused = about_group(refused, status, &said, &tier);
            }
            return Posted::Failed(refused);
        }
        let handle = handle_of(&said);
        if let Some(transport) = transport_of(&said) {
            locked(&self.memory).travelled(to.key(), transport);
        }
        match (handle, unit) {
            // A reaction has no handle of its own: the one Sendblue gives
            // back is the message reacted to, never named as what was sent.
            (_, Unit::Reaction { .. }) => Posted::Handle(String::new()),
            // A card changed in place is still named by its first handle:
            // every later change continues that one (Sendblue's own rule).
            (_, Unit::Card(CardPart { update_of: Some(original), .. })) => Posted::Handle(original.trim().to_owned()),
            (Some(handle), _) => Posted::Handle(handle),
            // Also what a body lost mid-read looks like.
            (None, _) => Posted::Uncertain("Sendblue took it and gave no message handle".into()),
        }
    }

    /// A typing indicator, within [`TYPING_WAIT`] whatever Sendblue does:
    /// one slow to answer is given up, never waited out. A full start
    /// answered 503 (but for the line away) is asked again as the bare
    /// start, as older firmware takes; once the bare start goes, the line
    /// is sent it from then on (until the line or account changes), so it
    /// is never asked twice a time.
    async fn typing(&self, config: &Config, to: &Recipient) -> Result<Value, Fail> {
        let Recipient::Direct(number) = to else { return Err(fail(code::NOT_SUPPORTED, "Sendblue shows typing in 1:1 conversations only")) };
        let began = Instant::now();
        let quick = Config { wait: config.wait.min(TYPING_WAIT), ..config.clone() };
        let shown = match tokio::time::timeout(TYPING_WAIT, self.typing_once(&quick, number)).await {
            Ok(shown) => shown,
            Err(_) => Err(fail(code::PROVIDER, format!("Sendblue did not show typing within {} ms", TYPING_WAIT.as_millis()))),
        };
        let typing_ms = began.elapsed().as_millis();
        log(&format!("sendblue latency: phase=typing outcome={} typing_ms={typing_ms} total_ms={typing_ms}", if shown.is_ok() { "accepted" } else { "failed" }));
        shown
    }

    async fn typing_once(&self, config: &Config, number: &str) -> Result<Value, Fail> {
        use std::sync::atomic::Ordering;
        let mut legacy = json!({ "number": number });
        if let Some(line) = &config.line {
            legacy["from_number"] = json!(line);
        }
        let (status, headers, said) = if self.legacy_typing.load(Ordering::Relaxed) {
            api(config, "POST", "/api/send-typing-indicator", Some(legacy)).await.map_err(|net| fail(code::PROVIDER, net.words()))?
        } else {
            let mut body = legacy.clone();
            body["state"] = json!("start");
            body["max_duration_ms"] = json!(TYPING_MS);
            let full = api(config, "POST", "/api/send-typing-indicator", Some(body)).await.map_err(|net| fail(code::PROVIDER, net.words()))?;
            if full.0 == 503 && !line_away(&full.2) {
                // Older line firmware takes only the bare start (Sendblue's
                // typing-v2 503: "Worker firmware ... does not yet support
                // typing-v2"): asked so now, within the same typing wait.
                // Only a bare start that goes makes it the line's way from
                // then on (until the line or account changes): a 503 both
                // forms got is a moment's trouble, never remembered. The
                // line away (`worker_unavailable`) is that typing's failure
                // alone, never retried.
                let bare = api(config, "POST", "/api/send-typing-indicator", Some(legacy)).await.map_err(|net| fail(code::PROVIDER, net.words()))?;
                if answered(bare.0, &bare.1, &bare.2).is_ok() {
                    self.legacy_typing.store(true, Ordering::Relaxed);
                }
                bare
            } else {
                full
            }
        };
        answered(status, &headers, &said).map_err(|refused| on_plan(refused, &locked(&self.memory).tier()))?;
        Ok(json!({ "id": "", "state": "accepted" }))
    }

    /// The latest location a contact shares with the line (1:1 only):
    /// `GET /api/location/{number}?from_number={line}`. Sendblue answers
    /// one not shared with a 200 saying so; a 404 that names the line is
    /// a line not on the account, any other 404 no sharing. A `0,0` or no
    /// fix is sharing with no fix yet.
    async fn location(&self, query: LocationQuery) -> Result<Value, Fail> {
        let number = direct_number(&query.to, query.conversation.as_ref(), "location is only supported in 1:1 direct chats")?;
        let config = self.config();
        if config.key_id.is_empty() || config.secret.is_empty() {
            return Err(fail(code::AUTH_FAILED, "Sendblue's key id and secret key are not set"));
        }
        // Sendblue reads a shared location only from a named line.
        let Some(line) = &config.line else {
            return Err(fail(code::REFUSED, "the line it reads from (from_number) is not set: Sendblue reads a shared location only from a named line"));
        };
        let path = format!("/api/location/{}?from_number={}", encoded(&number), encoded(line));
        let (status, headers, said) = api(&config, "GET", &path, None).await.map_err(|net| fail(code::PROVIDER, net.words()))?;
        if status == 404 {
            if line_unknown(&said) {
                return Err(fail(code::REFUSED, format!("the line {line} is not on this Sendblue account: {}", words(&said))));
            }
            return to_value(&LocationResult { state: LocationState::NotShared, location: None });
        }
        answered(status, &headers, &said).map_err(|refused| on_plan(by_policy(refused, status, &said), &locked(&self.memory).tier()))?;
        to_value(&location_answer(&said))
    }

    /// Ask a contact to share their location with the line (1:1 only):
    /// `POST /api/request-location`, from the named line.
    async fn request_location(&self, request: LocationRequest) -> Result<Value, Fail> {
        let number = direct_number(&request.to, request.conversation.as_ref(), "location requests are only supported in 1:1 direct chats")?;
        let config = self.config();
        if config.check_only {
            return Err(fail(code::REFUSED, "a check sends nothing"));
        }
        if config.key_id.is_empty() || config.secret.is_empty() {
            return Err(fail(code::AUTH_FAILED, "Sendblue's key id and secret key are not set"));
        }
        // Sendblue asks for a location only from a named line.
        let Some(line) = &config.line else {
            return Err(fail(code::REFUSED, "the line it sends from (from_number) is not set: Sendblue asks for a location only from a named line"));
        };
        let body = json!({ "number": number, "from_number": line });
        let (status, headers, said) = api(&config, "POST", "/api/request-location", Some(body)).await.map_err(|net| fail(code::PROVIDER, net.words()))?;
        if status == 404 && line_unknown(&said) {
            return Err(fail(code::REFUSED, format!("the line {line} is not on this Sendblue account: {}", words(&said))));
        }
        answered(status, &headers, &said).map_err(|refused| on_plan(by_policy(refused, status, &said), &locked(&self.memory).tier()))?;
        let said = row_of(&said);
        to_value(&LocationRequested { requested: true, id: message_handle(said) })
    }

    /// The line's contact-card photo set from the staged picture (uploaded
    /// first, then `POST /api/v2/contact-sharing/profile` with `fromNumber`
    /// and `photoUrl`), or with no `path` cleared (`clearPhoto`). Only the
    /// photo: no name field is sent, so the card's name stays. A plan or a
    /// shared line that cannot (400, 402, 403, 404), or Sendblue's limit
    /// (429), is a skip with Sendblue's reason, never a failure; a key it
    /// refuses is one, as on any call.
    async fn set_profile_photo(&self, photo: SetProfilePhoto) -> Result<Value, Fail> {
        let config = self.config();
        if config.check_only {
            return to_value(&ProfilePhotoResult::skipped("a check sets nothing"));
        }
        if config.key_id.is_empty() || config.secret.is_empty() {
            return Err(fail(code::AUTH_FAILED, "Sendblue's key id and secret key are not set"));
        }
        let Some(line) = &config.line else {
            return to_value(&ProfilePhotoResult::skipped("set a line (from_number) first: Sendblue sets a contact card's photo only for a named line"));
        };
        let body = if photo.is_clear() {
            json!({ "fromNumber": line, "clearPhoto": true })
        } else {
            let path = PathBuf::from(photo.path.as_deref().unwrap_or_default().trim());
            let mime = match photo_kind(&path) {
                Ok(Some(mime)) => mime,
                Ok(None) => return to_value(&ProfilePhotoResult::skipped("Sendblue takes a JPEG or PNG contact card photo only")),
                Err(why) => return to_value(&ProfilePhotoResult::skipped(format!("the staged picture could not be read: {why}"))),
            };
            let name = format!("profile.{}", if mime == "image/png" { "png" } else { "jpg" });
            let (status, headers, said) = upload_sent(&config, &Media::Path { path, name, mime: mime.to_owned() }).await?;
            // A plan, a shared line or the limit refusing the upload is a
            // skip, as the same refusal of the photo itself is.
            if let Some(skip) = upload_skip(status, &said) {
                return to_value(&skip);
            }
            answered(status, &headers, &said)?;
            let url = media_url(&said)?;
            json!({ "fromNumber": line, "photoUrl": url })
        };
        let (status, headers, said) = api(&config, "POST", "/api/v2/contact-sharing/profile", Some(body)).await.map_err(|net| fail(code::PROVIDER, net.words()))?;
        to_value(&profile_answer(status, &headers, &said)?)
    }

    async fn mark_read(&self, config: &Config, to: &Recipient) -> Result<Value, Fail> {
        let Recipient::Direct(number) = to else { return Err(fail(code::NOT_SUPPORTED, "Sendblue marks 1:1 conversations read only")) };
        // Sendblue needs the line it marks read from.
        let Some(line) = &config.line else {
            return Err(fail(code::REFUSED, "the line it sends from (from_number) is not set: Sendblue marks a conversation read only from a named line"));
        };
        let body = json!({ "number": number, "from_number": line });
        let (status, headers, said) = api(config, "POST", "/api/mark-read", Some(body)).await.map_err(|net| fail(code::PROVIDER, net.words()))?;
        answered(status, &headers, &said).map_err(|refused| on_plan(refused, &locked(&self.memory).tier()))?;
        Ok(json!({ "id": "", "state": "accepted" }))
    }
}

/// Looks for an earlier attempt's copy among the line's outbound messages
/// since it was first tried: to the same conversation, the same text or
/// file, not failed, and not another key's.
async fn reconcile(config: &Config, claimed: &HashSet<String>, entry: &Entry) -> Result<Option<String>, String> {
    if entry.content.is_none() && entry.media_url.is_none() {
        // A reaction: nothing to know it by.
        return Ok(None);
    }
    let rows = list(config, true, entry.first_at - LOOKBACK_MS, Some(&entry.to)).await?;
    Ok(matched(&rows, entry, claimed))
}

fn matched(rows: &[Value], entry: &Entry, claimed: &HashSet<String>) -> Option<String> {
    rows.iter().find_map(|row| {
        let handle = message_handle(row)?;
        if claimed.contains(&handle) {
            return None;
        }
        if text_of(row, "status").is_some_and(|status| matches!(status.to_ascii_uppercase().as_str(), "ERROR" | "DECLINED" | "FAILED")) {
            return None;
        }
        if time_of(row).is_some_and(|at| at < entry.first_at - SKEW_MS) {
            return None;
        }
        let to = match text_of(row, "group_id") {
            Some(group) => format!("group:{group}"),
            None => normal_address(&text_of(row, "number").or_else(|| text_of(row, "to_number")).unwrap_or_default()),
        };
        if to != entry.to {
            return None;
        }
        if let Some(content) = &entry.content {
            if digest(&normalized(&text_of(row, "content").unwrap_or_default())) != *content {
                return None;
            }
        }
        if let Some(url) = &entry.media_url {
            if text_of(row, "media_url").as_deref() != Some(url.as_str()) {
                return None;
            }
        }
        Some(handle)
    })
}

/// The line's messages updated since `since`, oldest first, in or out.
async fn list(config: &Config, outbound: bool, since: i64, to: Option<&str>) -> Result<Vec<Value>, String> {
    list_all(config, outbound, since, to).await.map(|(rows, _)| rows)
}

/// The same, and whether that was all of it (not cut at [`PAGES_MOST`]).
async fn list_all(config: &Config, outbound: bool, since: i64, to: Option<&str>) -> Result<(Vec<Value>, bool), String> {
    let mut rows = Vec::new();
    for page in 0..PAGES_MOST {
        let mut query = vec![
            ("is_outbound", outbound.to_string()),
            ("updated_at_gte", iso(since)),
            ("order_by", "updated_at".to_owned()),
            ("order_direction", "asc".to_owned()),
            ("limit", PAGE.to_string()),
            ("offset", (page * PAGE).to_string()),
        ];
        if let Some(line) = &config.line {
            query.insert(0, ("sendblue_number", line.clone()));
        }
        match to {
            Some(group) if group.starts_with("group:") => query.push(("group_id", group.trim_start_matches("group:").to_owned())),
            Some(number) => query.push(("number", number.to_owned())),
            None => {}
        }
        let path = format!("/api/v2/messages?{}", query.iter().map(|(name, value)| format!("{name}={}", encoded(value))).collect::<Vec<_>>().join("&"));
        let (status, _, said) = api(config, "GET", &path, None).await.map_err(|net| net.words().to_owned())?;
        if !(200..300).contains(&status) {
            return Err(format!("Sendblue's message list answered {status}: {}", words(&said)));
        }
        // A body lost mid-read is not an empty history.
        let page_rows = said.get("data").or_else(|| said.get("messages")).or(Some(&said)).and_then(Value::as_array).ok_or("Sendblue's message list came back without its rows")?;
        let count = page_rows.len();
        rows.extend(page_rows.iter().filter(|row| row.is_object()).cloned());
        if count < PAGE {
            return Ok((rows, true));
        }
    }
    log("the message list ran past 50 pages; the rest is left for the next backfill");
    Ok((rows, false))
}

/// When a listed row was last changed, as the list orders them.
fn updated_of(row: &Value) -> Option<i64> {
    ["date_updated", "updated_at"].iter().find_map(|key| row.get(*key).and_then(time_value)).or_else(|| time_of(row))
}

fn media_of(part: &Part) -> Result<Media, Fail> {
    let named = |fallback: &str| part.name.clone().filter(|name| !name.trim().is_empty()).unwrap_or_else(|| fallback.to_owned());
    let mime_for = |name: &str| part.mime.clone().filter(|mime| mime.contains('/')).or_else(|| mime_of_name(name).map(str::to_owned)).unwrap_or_else(|| "application/octet-stream".into());
    if let Some(path) = part.path.as_deref().filter(|path| !path.is_empty()) {
        let path = PathBuf::from(path);
        let name = named(&path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into()));
        let mime = mime_for(&name);
        return Ok(Media::Path { path, name, mime });
    }
    if let Some(data) = part.data.as_deref().filter(|data| !data.is_empty()) {
        if (data.len() as u64) / 4 * 3 > MEDIA_MOST + 3 {
            return Err(fail(code::INVALID_PARAMS, format!("a file over Sendblue's {MEDIA_MOST} bytes")));
        }
        let bytes = pill_plugin::base64_decode(data).map_err(|why| fail(code::INVALID_PARAMS, why))?;
        let name = named(&format!("file.{}", extension_of_mime(part.mime.as_deref()).unwrap_or("bin")));
        let mime = mime_for(&name);
        return Ok(Media::Data { bytes, name, mime });
    }
    if let Some(url) = part.url.as_deref().filter(|url| !url.is_empty()) {
        return Ok(Media::Url(url.to_owned()));
    }
    Err(fail(code::INVALID_PARAMS, "a file with nothing to send: no path, data or url"))
}

/// What a staged profile photo is, by its first bytes: `image/jpeg` or
/// `image/png`, else none (a kind Sendblue's contact card does not take, or
/// no plain file there).
fn photo_kind(path: &Path) -> Result<Option<&'static str>, String> {
    use std::io::Read as _;
    let meta = std::fs::symlink_metadata(path).map_err(|err| format!("{}: {err}", path.display()))?;
    if !meta.file_type().is_file() {
        return Err(format!("{} is not a plain file", path.display()));
    }
    let mut head = [0u8; 8];
    let mut file = std::fs::File::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
    let n = file.read(&mut head).map_err(|err| format!("{}: {err}", path.display()))?;
    Ok(match &head[..n] {
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a] => Some("image/png"),
        _ => None,
    })
}

/// A contact-card photo's upload Sendblue refused for the plan, a shared
/// line (402, 403 not about the key) or its limit (429): a skip, never
/// tried again here. A key it refuses, or anything else, is not one.
fn upload_skip(status: u16, said: &Value) -> Option<ProfilePhotoResult> {
    match status {
        403 if about_key(&all_words(said)) => None,
        429 => Some(ProfilePhotoResult::skipped("Sendblue's limit on uploads: the photo is set at the next change of picture")),
        402 | 403 => Some(ProfilePhotoResult::skipped(format!("Sendblue did not take the contact card photo's upload: {}", words(said)))),
        _ => None,
    }
}

/// What Sendblue's answer to a contact-card photo means: applied on a 2xx
/// that is no refusal; a skip with its reason on a plan or a shared line
/// that cannot (400, 402, 403 not about the key, 404) or its limit (429,
/// never retried here: the next change of picture tries again); a key it
/// refuses or its own trouble, a failure.
fn profile_answer(status: u16, headers: &HeaderMap, said: &Value) -> Result<ProfilePhotoResult, Fail> {
    let Some(refused) = refusal(status, headers, said) else {
        return Ok(ProfilePhotoResult::applied());
    };
    let reason = words(said);
    match status {
        401 => Err(refused),
        403 if about_key(&all_words(said)) => Err(fail(code::AUTH_FAILED, "Sendblue refused the key")),
        429 => Ok(ProfilePhotoResult::skipped("Sendblue's limit: the photo is set at the next change of picture")),
        400 | 402 | 403 | 404 => Ok(ProfilePhotoResult::skipped(format!("Sendblue did not set the contact card photo: {reason}"))),
        _ if (200..300).contains(&status) => Ok(ProfilePhotoResult::skipped(format!("Sendblue did not set the contact card photo: {reason}"))),
        _ => Err(refused),
    }
}

/// Uploads a file to Sendblue; its `media_url`.
async fn upload(config: &Config, media: &Media) -> Result<String, Fail> {
    if let Media::Url(url) = media {
        return Ok(url.clone());
    }
    let (status, headers, said) = upload_sent(config, media).await?;
    answered(status, &headers, &said)?;
    media_url(&said)
}

/// The `media_url` of an upload Sendblue took.
fn media_url(said: &Value) -> Result<String, Fail> {
    said.get("media_url").or_else(|| said.pointer("/data/media_url")).and_then(Value::as_str).filter(|url| !url.is_empty()).map(str::to_owned).ok_or_else(|| fail(code::PROVIDER, "Sendblue took the file and gave no media_url"))
}

/// Sends a file to Sendblue's `/api/upload-file`: what it answered, read
/// by the caller.
async fn upload_sent(config: &Config, media: &Media) -> Result<(u16, HeaderMap, Value), Fail> {
    let boundary = format!("pill-{}", &pill_plugin::hex(&sha2::Sha256::digest(format!("{}:{}", now_ms(), std::process::id()).as_bytes()))[..32]);
    let head = |name: &str, mime: &str| {
        Bytes::from(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\nContent-Type: {mime}\r\n\r\n", filename(name)))
    };
    let tail = Bytes::from(format!("\r\n--{boundary}--\r\n"));
    let (body, length) = match media {
        Media::Url(_) => return Err(fail(code::INVALID_PARAMS, "a file by address is not uploaded")),
        Media::Data { bytes, name, mime } => {
            let head = head(name, mime);
            let length = (head.len() + bytes.len() + tail.len()) as u64;
            let mut whole = Vec::with_capacity(length as usize);
            whole.extend_from_slice(&head);
            whole.extend_from_slice(bytes);
            whole.extend_from_slice(&tail);
            (Full::new(Bytes::from(whole)).map_err(|never| match never {}).boxed(), length)
        }
        Media::Path { path, name, mime } => {
            let meta = std::fs::symlink_metadata(path).map_err(|err| fail(code::INVALID_PARAMS, format!("{}: {err}", path.display())))?;
            if !meta.file_type().is_file() {
                return Err(fail(code::INVALID_PARAMS, format!("{} is not a plain file", path.display())));
            }
            if meta.len() > MEDIA_MOST {
                return Err(fail(code::INVALID_PARAMS, format!("{} is {} bytes, over Sendblue's {MEDIA_MOST}", name, meta.len())));
            }
            let file = std::fs::File::open(path).map_err(|err| fail(code::INVALID_PARAMS, format!("{}: {err}", path.display())))?;
            let body = FileBody { head: Some(head(name, mime)), file: Some(file), left: meta.len(), tail: Some(tail), buf: vec![0; 64 << 10] };
            let length = body.size_hint().exact().unwrap_or_default();
            (body.boxed(), length)
        }
    };
    let wait = config.wait + Duration::from_secs(length >> 20);
    let content_type = format!("multipart/form-data; boundary={boundary}");
    let headers = [("content-type", content_type.as_str()), ("sb-api-key-id", config.key_id.as_str()), ("sb-api-secret-key", config.secret.as_str())];
    let url = format!("{}/api/upload-file", config.base);
    let answer = async {
        let response = request("POST", &url, &headers, body, Some(length), wait).await?;
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let said = read_json(response.into_body(), config.wait).await?;
        Ok::<_, Net>((status, headers, said))
    };
    answer.await.map_err(|net| fail(code::PROVIDER, format!("the file could not be uploaded to Sendblue: {}", net.words())))
}

/// A name safe in a multipart header.
fn filename(name: &str) -> String {
    let safe: String = name.chars().map(|c| if c == '"' || c == '\\' || c.is_control() { '_' } else { c }).collect();
    if safe.trim().is_empty() {
        "file".into()
    } else {
        safe
    }
}

/// A multipart body: its head, the file streamed from disk, its tail.
struct FileBody {
    head: Option<Bytes>,
    file: Option<std::fs::File>,
    left: u64,
    tail: Option<Bytes>,
    buf: Vec<u8>,
}

impl Body for FileBody {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, std::io::Error>>> {
        let this = self.get_mut();
        if let Some(head) = this.head.take() {
            return Poll::Ready(Some(Ok(Frame::data(head))));
        }
        if this.left > 0 {
            if let Some(file) = this.file.as_mut() {
                // A bounded read from local disk per frame: never the whole
                // file in memory.
                use std::io::Read as _;
                let want = this.buf.len().min(usize::try_from(this.left).unwrap_or(usize::MAX));
                return match file.read(&mut this.buf[..want]) {
                    Err(err) => Poll::Ready(Some(Err(err))),
                    Ok(0) => Poll::Ready(Some(Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the file shrank while it was sent")))),
                    Ok(n) => {
                        this.left -= n as u64;
                        Poll::Ready(Some(Ok(Frame::data(Bytes::copy_from_slice(&this.buf[..n])))))
                    }
                };
            }
        }
        this.file = None;
        Poll::Ready(this.tail.take().map(|tail| Ok(Frame::data(tail))))
    }

    fn is_end_stream(&self) -> bool {
        self.head.is_none() && self.left == 0 && self.tail.is_none()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.head.as_ref().map_or(0, |head| head.len() as u64) + self.left + self.tail.as_ref().map_or(0, |tail| tail.len() as u64))
    }
}

/// `O_NOFOLLOW`: an open that refuses a link where the name was.
#[cfg(any(target_os = "linux", target_os = "android"))]
const NO_FOLLOW: i32 = 0o400_000;
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly"))]
const NO_FOLLOW: i32 = 0x0100;

/// Opens the host's file for writing, refusing a link. Nothing is cut
/// until the file opened is known to be the plain file the name is: a link
/// (or one made between the look and the open) is never followed, written
/// or emptied.
fn open_dest(dest: &Path) -> Result<std::fs::File, String> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true);
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(NO_FOLLOW);
    }
    let file = options.open(dest).map_err(|err| format!("{}: {err}", dest.display()))?;
    let now = std::fs::symlink_metadata(dest).map_err(|err| format!("{}: {err}", dest.display()))?;
    if !now.file_type().is_file() {
        return Err(format!("{} is not a plain file", dest.display()));
    }
    let opened = file.metadata().map_err(|err| err.to_string())?;
    if !opened.file_type().is_file() {
        return Err(format!("{} is not a plain file", dest.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (opened.dev(), opened.ino()) != (now.dev(), now.ino()) {
            return Err(format!("{} changed while it was opened", dest.display()));
        }
    }
    // The plain file it is: emptied now, then written.
    file.set_len(0).map_err(|err| format!("{}: {err}", dest.display()))?;
    Ok(file)
}

/// Only https files, or files at Sendblue's own configured address.
fn media_allowed(config: &Config, url: &str) -> Result<(), Fail> {
    let target = parse(url).map_err(|why| fail(code::INVALID_PARAMS, why))?;
    if target.https || parse(&config.base).is_ok_and(|base| base.origin() == target.origin()) {
        Ok(())
    } else {
        Err(fail(code::INVALID_PARAMS, "only https files are fetched"))
    }
}

/// A redirect's location, against where it came from.
fn joined(from: &str, location: &str) -> String {
    let location = location.trim();
    if location.starts_with("https://") || location.starts_with("http://") {
        return location.to_owned();
    }
    let (scheme, rest) = from.split_once("://").unwrap_or(("https", from));
    if let Some(rest) = location.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if location.starts_with('/') {
        return format!("{scheme}://{authority}{location}");
    }
    let path = rest[authority.len()..].split(['?', '#']).next().unwrap_or("/");
    let dir = path.rfind('/').map_or("/", |at| &path[..=at]);
    format!("{scheme}://{authority}{dir}{location}")
}

// --- the event stream -------------------------------------------------------

/// How one opening of the stream ended.
#[derive(Debug)]
enum Ended {
    /// It was open, then closed, broke or went quiet; how many events came.
    Dropped { events: usize, why: String },
    /// Sendblue answered without opening it.
    Refused { status: u16, why: String },
    /// It never got as far as an answer.
    Failed(String),
}

/// Events that only say the stream is alive.
const KEEPALIVES: &[&str] = &["ping", "heartbeat", "keepalive", "keep-alive"];

/// One server-sent event: its id (the last one given, as the standard
/// says), its name, and its data lines joined.
#[derive(Clone, Debug, PartialEq)]
struct SseEvent {
    id: Option<String>,
    event: Option<String>,
    data: String,
}

/// The `text/event-stream` reader: bytes in, whole events out. Lines end in
/// LF, CR or CRLF; `:` lines are comments (keep-alives); an event ends at a
/// blank line and is given only if it had data.
#[derive(Default)]
struct Sse {
    buffer: Vec<u8>,
    data: String,
    has_data: bool,
    event: Option<String>,
    last_id: Option<String>,
}

impl Sse {
    fn feed(&mut self, bytes: &[u8]) -> Result<Vec<SseEvent>, String> {
        self.buffer.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some(at) = self.buffer.iter().position(|byte| *byte == b'\n' || *byte == b'\r') {
            let mut end = at + 1;
            if self.buffer[at] == b'\r' {
                match self.buffer.get(at + 1) {
                    Some(b'\n') => end += 1,
                    Some(_) => {}
                    // A CR last: whether an LF follows is not known yet.
                    None => break,
                }
            }
            let line = String::from_utf8_lossy(&self.buffer[..at]).into_owned();
            self.buffer.drain(..end);
            self.line(&line, &mut out);
            if self.data.len() > EVENT_MOST {
                return Err(format!("an event longer than {EVENT_MOST} bytes"));
            }
        }
        if self.buffer.len() > EVENT_MOST {
            return Err(format!("a line longer than {EVENT_MOST} bytes"));
        }
        Ok(out)
    }

    fn line(&mut self, line: &str, out: &mut Vec<SseEvent>) {
        if line.is_empty() {
            if self.has_data {
                out.push(SseEvent { id: self.last_id.clone(), event: self.event.take(), data: std::mem::take(&mut self.data) });
            }
            self.data.clear();
            self.has_data = false;
            self.event = None;
            return;
        }
        if line.starts_with(':') {
            return;
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line, ""),
        };
        match field {
            "data" => {
                if self.has_data {
                    self.data.push('\n');
                }
                self.data.push_str(value);
                self.has_data = true;
            }
            "event" => self.event = Some(value.to_owned()).filter(|name| !name.is_empty()),
            "id" if !value.contains('\0') => self.last_id = Some(value.to_owned()),
            _ => {}
        }
    }
}

/// The row a stream event wraps, or the row itself.
fn row_of(posted: &Value) -> &Value {
    match (posted.get("type").and_then(Value::as_str), posted.get("data")) {
        (Some(kind), Some(data)) if data.is_object() && kind.contains('.') => data,
        _ => posted,
    }
}

/// Whether text may go in a header as it is: visible ASCII and spaces.
fn header_safe(value: &str) -> bool {
    !value.is_empty() && value.len() <= 1024 && value.bytes().all(|byte| (0x20..0x7f).contains(&byte))
}

/// What an event says, as [`read`] takes it: Sendblue's envelope as it is,
/// or a bare row wrapped in the type its `event:` named.
fn event_body(event: &SseEvent) -> Option<Value> {
    let parsed: Value = serde_json::from_str(event.data.trim()).ok()?;
    if !parsed.is_object() {
        return None;
    }
    if parsed.get("type").and_then(Value::as_str).is_some() {
        return Some(parsed);
    }
    match event.event.as_deref() {
        Some(kind) if kind.contains('.') => Some(json!({ "type": kind, "data": parsed })),
        _ => Some(parsed),
    }
}

/// A wait with up to a quarter more, so lines that dropped together do not
/// all come back at once.
fn jittered(wait: Duration) -> Duration {
    let spread = u64::try_from(wait.as_millis() / 4).unwrap_or(u64::MAX);
    if spread == 0 {
        return wait;
    }
    let noise = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| u64::from(since.subsec_nanos()));
    wait + Duration::from_millis(noise % (spread + 1))
}

/// The repeat key of a message with no handle: who, when and what.
fn anonymous_key(received: &Received) -> String {
    let what = serde_json::to_string(&received.parts).unwrap_or_default();
    format!("anon:{}", &digest(&format!("{}|{}|{what}", received.from.address, received.at))[..32])
}

// --- reading what Sendblue says ---------------------------------------------

/// What one Sendblue event or row is.
#[derive(Debug)]
enum Read {
    /// `conversation` is its key; `reaction` the handle when it is a tapback.
    Message { received: Box<Received>, conversation: String, reaction: Option<String> },
    Status { status: Status, conversation: Option<String> },
    Typing(Typing),
    Nothing(String),
}

fn text_of(row: &Value, key: &str) -> Option<String> {
    match row.get(key)? {
        Value::String(text) if !text.trim().is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// A row's own message handle, trimmed: the one key a repeat is known by
/// (`memory.seen`, `swallowed`, the hub's `received.id`), so a handle
/// padded with whitespace is never a second message. Whitespace alone is
/// no handle.
fn message_handle(row: &Value) -> Option<String> {
    text_of(row, "message_handle").or_else(|| text_of(row, "message_id")).map(|handle| handle.trim().to_owned()).filter(|handle| !handle.is_empty())
}

fn flag(row: &Value, key: &str) -> bool {
    match row.get(key) {
        Some(Value::Bool(yes)) => *yes,
        Some(Value::String(text)) => text.eq_ignore_ascii_case("true"),
        Some(Value::Number(number)) => number.as_i64() == Some(1),
        _ => false,
    }
}

/// A handle in a field that is a string or `{message_handle}`.
fn handle_in(row: &Value, key: &str) -> Option<String> {
    match row.get(key)? {
        Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_owned()),
        Value::Object(_) => text_of(&row[key], "message_handle").or_else(|| text_of(&row[key], "handle")).or_else(|| text_of(&row[key], "guid")),
        _ => None,
    }
}

fn to_value(value: &impl Serialize) -> Result<Value, Fail> {
    serde_json::to_value(value).map_err(|err| fail(-32603, err.to_string()))
}

/// Every word of a refusal Sendblue gave, in lower case.
fn all_words(said: &Value) -> String {
    ["error_key", "error_code", "error_message", "error_reason", "error", "message", "detail"]
        .iter()
        .filter_map(|key| text_of(said, key))
        .chain(std::iter::once(words(said)))
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// Whether a 404 says the line is not on the account (`The from_number is
/// not registered`), not that the contact shares nothing.
fn line_unknown(said: &Value) -> bool {
    let all = all_words(said);
    all.contains("from_number") || all.contains("not registered")
}

/// A location call's 403 that says nothing of the key is Sendblue's own
/// refusal (`Location request blocked by account policy`), said in its
/// words: never "Sendblue refused the key".
fn by_policy(refused: Fail, status: u16, said: &Value) -> Fail {
    if status == 403 && refused.code == code::AUTH_FAILED && !about_key(&all_words(said)) {
        return fail(code::REFUSED, format!("Sendblue refused it: {}", words(said)));
    }
    refused
}

/// The number a location call is about: a 1:1 address, never a group's,
/// in its one form.
fn direct_number(to: &Target, conversation: Option<&pill_plugin::protocol::ConversationRef>, group_words: &str) -> Result<String, Fail> {
    if to.kind == Address::GroupId || conversation.is_some_and(|conversation| conversation.kind == ConversationKind::Group) || to.address.trim_start().starts_with("group:") {
        return Err(fail(code::REFUSED, group_words));
    }
    let number = normal_address(&to.address);
    if number.trim().is_empty() {
        return Err(fail(code::INVALID_PARAMS, "a location call that names no one"));
    }
    Ok(number)
}

/// A number in a field that is a number or its text.
fn number_in(row: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|key| match row.get(*key)? {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    })
}

/// A location's coordinates, accuracy and time where a row names them:
/// `latitude`/`lat`, `longitude`/`lng`/`lon`, `accuracy`, and
/// `at`/`timestamp`/`updated_at`. Coordinates as given, checked by the
/// caller; an accuracy kept only when finite and never negative.
fn coordinates(row: &Value) -> Option<(f64, f64, Option<f64>, Option<i64>)> {
    let latitude = number_in(row, &["latitude", "lat"])?;
    let longitude = number_in(row, &["longitude", "lng", "lon"])?;
    let accuracy = number_in(row, &["accuracy", "horizontal_accuracy"]).filter(|accuracy| accuracy.is_finite() && *accuracy >= 0.0);
    let at = ["at", "timestamp", "updated_at", "date_updated"].iter().find_map(|key| row.get(*key).and_then(time_value)).filter(|at| *at > 0);
    Some((latitude, longitude, accuracy, at))
}

/// What `GET /api/location/{number}` said, as a location result: its
/// `data` when it is wrapped, its explicit `state` when it says one, a fix
/// only when it is a real place (never the `0,0` shown before one comes).
fn location_answer(said: &Value) -> LocationResult {
    let said = match said.get("data") {
        Some(data @ Value::Object(_)) => data,
        _ => said,
    };
    let state = text_of(said, "state").map(|state| state.trim().to_ascii_lowercase());
    if state.as_deref() == Some("not_shared") {
        return LocationResult { state: LocationState::NotShared, location: None };
    }
    // The fix's time may sit beside its `location` object.
    let beside = ["at", "timestamp", "updated_at", "date_updated"].iter().find_map(|key| said.get(*key).and_then(time_value)).filter(|at| *at > 0);
    let found = match said.get("location") {
        Some(location @ Value::Object(_)) => coordinates(location).map(|(lat, lon, accuracy, at)| (lat, lon, accuracy, at.or(beside))),
        _ => coordinates(said),
    };
    let fix = found.filter(|(lat, lon, _, _)| LocationFix::is_real(*lat, *lon)).map(|(latitude, longitude, accuracy, at)| LocationFix { latitude, longitude, accuracy, at });
    match (state.as_deref(), fix) {
        (Some("shared_no_fix_yet"), _) | (_, None) => LocationResult { state: LocationState::SharedNoFixYet, location: None },
        (_, Some(fix)) => LocationResult { state: LocationState::SharedWithFix, location: Some(fix) },
    }
}

/// A location part, where a row carries a real place: its `location`
/// object, or for a `location` message its own fields.
fn location_part(row: &Value, is_location: bool) -> Option<Part> {
    let found = match row.get("location") {
        Some(location @ Value::Object(_)) => coordinates(location),
        _ if is_location => coordinates(row).map(|(lat, lon, accuracy, _)| (lat, lon, accuracy, ["at", "timestamp", "updated_at"].iter().find_map(|key| row.get(*key).and_then(time_value)).filter(|at| *at > 0))),
        _ => None,
    };
    let (lat, lon, accuracy, at) = found.filter(|(lat, lon, _, _)| LocationFix::is_real(*lat, *lon))?;
    Some(Part { lat: Some(lat), lon: Some(lon), accuracy, at, ..Part::of(PartKind::Location) })
}

/// The one reader of stream events and listed rows.
/// `line` is our line, when known; `is_reaction` says which handles were
/// tapbacks.
fn read(posted: &Value, line: Option<&str>, is_reaction: &dyn Fn(&str) -> bool) -> Read {
    let row = row_of(posted);
    if !row.is_object() {
        return Read::Nothing("not a Sendblue event".into());
    }
    if row.get("is_typing").is_some() && text_of(row, "message_handle").is_none() {
        return typing(row, line);
    }
    if flag(row, "is_outbound") {
        return status(row);
    }
    let kind = text_of(row, "message_type");
    if let Some(kind) = kind.as_deref().filter(|kind| !matches!(*kind, "message" | "group" | "location")) {
        return Read::Nothing(format!("a {kind} event"));
    }
    if let (Some(line), Some(ours)) = (line, text_of(row, "sendblue_number").or_else(|| text_of(row, "to_number"))) {
        if normal_address(&ours) != line {
            return Read::Nothing("a message to another line of the account".into());
        }
    }
    let Some(from) = text_of(row, "from_number").or_else(|| text_of(row, "number")) else {
        return Read::Nothing("a message from no one".into());
    };
    let from = target_of(&from);
    let at = time_of(row).unwrap_or_else(now_ms);
    let handle = message_handle(row);
    let group = text_of(row, "group_id");
    let is_location = kind.as_deref() == Some("location");
    if kind.as_deref() == Some("group") && group.is_none() {
        return Read::Nothing("a group message with no group id".into());
    }
    let (conversation, key) = match &group {
        Some(id) => {
            let mut participants: Vec<Target> = Vec::new();
            for one in row.get("participants").and_then(Value::as_array).into_iter().flatten() {
                let address = match one {
                    Value::String(text) => Some(text.clone()),
                    Value::Object(_) => ["number", "address", "phone", "email", "handle"].iter().find_map(|key| text_of(one, key)),
                    _ => None,
                };
                if let Some(target) = address.filter(|address| !address.trim().is_empty()).map(|address| target_of(&address)) {
                    if !participants.contains(&target) {
                        participants.push(target);
                    }
                }
            }
            let key = format!("group:{id}");
            (ConversationIn { kind: ConversationKind::Group, key: Some(key.clone()), name: text_of(row, "group_display_name"), participants }, key)
        }
        None => (ConversationIn { kind: ConversationKind::Direct, key: None, name: None, participants: Vec::new() }, from.address.clone()),
    };
    let content = text_of(row, "content");
    let mut received = Received {
        from,
        parts: Vec::new(),
        at,
        id: handle.clone(),
        thread_hint: group.as_ref().map(|id| format!("group:{id}")),
        conversation: Some(conversation),
        event: InboundEvent::Message,
        reply_to: None,
        transport: Some(inbound_transport(row)),
        from_name: ["from_name", "contact_name", "display_name"].iter().find_map(|key| text_of(row, key)).map(|name| name.trim().to_owned()),
        from_handle: None,
        reply_to_text: None,
    };
    if let Some(tap) = tapback(row, content.as_deref()) {
        if tap.removed {
            return Read::Nothing("a tapback taken back".into());
        }
        received.event = InboundEvent::Reaction;
        received.parts = vec![Part { emoji: tap.emoji, to: tap.to, text: tap.about, ..Part::of(PartKind::Reaction) }];
        return Read::Message { received: Box::new(received), conversation: key, reaction: handle };
    }
    let unsent = ["is_unsent", "unsent", "is_retracted"].iter().any(|key| flag(row, key)) || ["date_retracted", "date_unsent"].iter().any(|key| text_of(row, key).is_some());
    let edited = ["is_edited", "edited"].iter().any(|key| flag(row, key)) || text_of(row, "date_edited").is_some();
    if unsent {
        let Some(handle) = &handle else { return Read::Nothing("an unsend of no message".into()) };
        received.event = InboundEvent::Unsend;
        received.id = Some(format!("{handle}:unsend"));
        return Read::Message { received: Box::new(received), conversation: key, reaction: None };
    }
    received.reply_to = handle_in(row, "thread_originator").filter(|origin| !is_reaction(origin) && Some(origin) != handle.as_ref());
    if let Some(text) = &content {
        received.parts.push(Part::text(text.clone()));
    }
    received.parts.extend(location_part(row, is_location));
    received.parts.extend(media(row, at));
    if is_location && received.parts.is_empty() {
        return Read::Nothing("a location event with no coordinates".into());
    }
    if edited {
        let Some(handle) = &handle else { return Read::Nothing("an edit of no message".into()) };
        received.event = InboundEvent::Edit;
        received.id = Some(format!("{handle}:edit:{}", &digest(content.as_deref().unwrap_or_default())[..12]));
        for part in &mut received.parts {
            part.to = Some(handle.clone());
        }
    }
    if received.event == InboundEvent::Message && received.parts.is_empty() {
        return Read::Nothing("a message with nothing in it".into());
    }
    Read::Message { received: Box::new(received), conversation: key, reaction: None }
}

fn typing(row: &Value, line: Option<&str>) -> Read {
    if text_of(row, "group_id").is_some() {
        return Read::Nothing("typing in a group".into());
    }
    let Some(number) = text_of(row, "number") else { return Read::Nothing("typing by no one".into()) };
    let from = target_of(&number);
    // A typing event names our line as `from_number`.
    if let (Some(line), Some(ours)) = (line, text_of(row, "from_number").map(|ours| normal_address(&ours))) {
        if ours != line && ours != from.address {
            return Read::Nothing("typing on another line of the account".into());
        }
    }
    let at = row.get("timestamp").and_then(time_value).unwrap_or_else(now_ms);
    Read::Typing(Typing { conversation: Some(ConversationIn { kind: ConversationKind::Direct, key: None, name: None, participants: Vec::new() }), from, on: flag(row, "is_typing"), at })
}

/// Our own send, as Sendblue tells its fate.
fn status(row: &Value) -> Read {
    let Some(handle) = message_handle(row) else {
        return Read::Nothing("our own message, with no handle".into());
    };
    let Some(said) = text_of(row, "status") else { return Read::Nothing("our own message, with no status".into()) };
    let state = match said.to_ascii_uppercase().as_str() {
        "QUEUED" | "PENDING" | "REGISTERED" | "ACCEPTED" => DeliveryState::Queued,
        "SENT" => DeliveryState::Sent,
        "DELIVERED" => DeliveryState::Delivered,
        "READ" => DeliveryState::Read,
        "ERROR" | "DECLINED" | "FAILED" => DeliveryState::Failed,
        other => return Read::Nothing(format!("our own message, in a status unknown here ({other})")),
    };
    let error = (state == DeliveryState::Failed).then(|| {
        let reason = text_of(row, "error_message").or_else(|| text_of(row, "error_reason")).unwrap_or_else(|| said.clone());
        match text_of(row, "error_code").or_else(|| text_of(row, "error_key")) {
            Some(code) => format!("{reason} ({code})"),
            None => reason,
        }
    });
    let conversation = match text_of(row, "group_id") {
        Some(group) => Some(format!("group:{group}")),
        None => text_of(row, "number").or_else(|| text_of(row, "to_number")).map(|number| normal_address(&number)),
    };
    Read::Status { status: Status { id: handle, state, error, transport: transport_of(row) }, conversation }
}

/// What a message in came by: rich only where Sendblue names a service that
/// vouches for its sender (iMessage, RCS). Anything else, one it does not
/// name included, may be an SMS, which anyone can send in someone's name.
fn inbound_transport(row: &Value) -> Transport {
    let vouched = text_of(row, "service").is_some_and(|service| ["iMessage", "RCS"].iter().any(|known| service.trim().eq_ignore_ascii_case(known)));
    if vouched && !flag(row, "was_downgraded") { Transport::Rich } else { Transport::Basic }
}

/// What a message of ours went by, where Sendblue says.
fn transport_of(row: &Value) -> Option<Transport> {
    if flag(row, "was_downgraded") {
        return Some(Transport::Basic);
    }
    let service = text_of(row, "service")?;
    Some(if service.eq_ignore_ascii_case("SMS") || service.eq_ignore_ascii_case("MMS") { Transport::Basic } else { Transport::Rich })
}

/// A tapback: its emoji, the message it is on, the words quoted.
#[derive(Debug, PartialEq)]
struct Tapback {
    emoji: Option<String>,
    to: Option<String>,
    about: Option<String>,
    removed: bool,
}

const TAPBACKS: &[(&str, &str)] = &[("love", "❤️"), ("like", "👍"), ("dislike", "👎"), ("laugh", "😂"), ("emphasize", "‼️"), ("question", "❓")];

fn tapback_emoji(word: &str) -> String {
    let word = word.trim().to_ascii_lowercase();
    let stem = match word.as_str() {
        "loved" | "heart" => "love",
        "liked" | "thumbs_up" => "like",
        "disliked" | "thumbs_down" => "dislike",
        "laughed" | "laughed at" | "haha" => "laugh",
        "emphasized" | "emphasised" | "emphasise" => "emphasize",
        "questioned" => "question",
        other => other,
    };
    TAPBACKS.iter().find(|(name, _)| *name == stem).map_or_else(|| word.clone(), |(_, emoji)| (*emoji).to_owned())
}

/// What Sendblue's send-reaction takes: a classic tapback by its name, any
/// other emoji as it is.
fn tapback_name(emoji: &str) -> String {
    let emoji = emoji.trim();
    let plain = emoji.trim_end_matches('\u{fe0f}');
    match plain {
        "❤" | "♥" => "love".into(),
        "👍" => "like".into(),
        "👎" => "dislike".into(),
        "😂" => "laugh".into(),
        "‼" | "!!" => "emphasize".into(),
        "❓" | "?" => "question".into(),
        _ => emoji.to_owned(),
    }
}

fn tapback_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r#"(?s)^(Loved|Liked|Disliked|Laughed at|Emphasi[sz]ed|Questioned|Reacted (\S{1,16}) to|Removed an? .{1,30}? from) (?:[“"‘'](.*)[”"’']|(an image|a photo|a movie|a video|an attachment|an audio message|a sticker|a link))$"#).unwrap()
    })
}

fn tapback(row: &Value, content: Option<&str>) -> Option<Tapback> {
    let target = ["associated_message_handle", "associated_message_guid", "reaction_to", "reacted_to", "target_message_handle"]
        .iter()
        .find_map(|key| handle_in(row, key))
        .map(|guid| guid.rsplit_once('/').map_or(guid.clone(), |(_, rest)| rest.to_owned()).trim_start_matches("bp:").to_owned());
    if let Some(kind) = row.get("associated_message_type").and_then(Value::as_i64).filter(|kind| (2000..=2006).contains(kind) || (3000..=3006).contains(kind)) {
        let emoji = match kind % 1000 {
            6 => text_of(row, "associated_message_emoji"),
            n => TAPBACKS.get(n as usize).map(|(_, emoji)| (*emoji).to_owned()),
        };
        return Some(Tapback { emoji, to: target, about: None, removed: kind >= 3000 });
    }
    if let Some(word) = ["reaction", "tapback", "reaction_type"].iter().find_map(|key| text_of(row, key)) {
        return Some(Tapback { emoji: Some(tapback_emoji(&word)), to: target, about: content.and_then(quoted), removed: flag(row, "is_removed") || flag(row, "removed") });
    }
    let content = content?.trim();
    let found = tapback_pattern().captures(content)?;
    let verb = found.get(1)?.as_str();
    let emoji = match found.get(2) {
        Some(custom) => custom.as_str().to_owned(),
        None if verb.starts_with("Removed") => String::new(),
        None => tapback_emoji(verb),
    };
    let about = found.get(3).or_else(|| found.get(4)).map(|about| about.as_str().to_owned());
    Some(Tapback { emoji: Some(emoji).filter(|emoji| !emoji.is_empty()), to: target, about, removed: verb.starts_with("Removed") })
}

fn quoted(content: &str) -> Option<String> {
    tapback_pattern().captures(content.trim()).and_then(|found| found.get(3).map(|about| about.as_str().to_owned()))
}

/// Each file a row carries, by an opaque reference.
fn media(row: &Value, at: i64) -> Vec<Part> {
    // Each file's address, type, name and size, in the order first seen.
    type Found = (String, Option<String>, Option<String>, Option<u64>);
    let mut found: Vec<Found> = Vec::new();
    let mut add = |url: Option<String>, mime: Option<String>, name: Option<String>, size: Option<u64>| {
        if let Some(url) = url.map(|url| url.trim().to_owned()).filter(|url| url.starts_with("https://") || url.starts_with("http://")) {
            if !found.iter().any(|(known, ..)| *known == url) {
                found.push((url, mime, name, size));
            }
        }
    };
    add(text_of(row, "media_url"), text_of(row, "media_type").filter(|mime| mime.contains('/')), None, None);
    for key in ["media_urls", "media", "attachments"] {
        for one in row.get(key).and_then(Value::as_array).into_iter().flatten() {
            match one {
                Value::String(url) => add(Some(url.clone()), None, None, None),
                Value::Object(_) => add(
                    ["url", "media_url", "download_url"].iter().find_map(|key| text_of(one, key)),
                    ["mime", "mime_type", "content_type", "type"].iter().find_map(|key| text_of(one, key)).filter(|mime| mime.contains('/')),
                    ["name", "filename", "file_name"].iter().find_map(|key| text_of(one, key)),
                    ["size", "file_size", "bytes"].iter().find_map(|key| one.get(*key).and_then(Value::as_u64)),
                ),
                _ => {}
            }
        }
    }
    found
        .into_iter()
        .map(|(url, mime, name, size)| {
            let name = name.or_else(|| name_of_url(&url));
            let mime = mime.map(|mime| mime.to_ascii_lowercase()).filter(|mime| !matches!(mime.as_str(), "application/octet-stream" | "binary/octet-stream")).or_else(|| name.as_deref().and_then(mime_of_name).map(str::to_owned));
            let kind = kind_of(mime.as_deref(), name.as_deref().unwrap_or_default());
            Part { media_ref: Some(url), mime, name, size, expires_at: (at > 0).then_some(at + MEDIA_LIFE_MS), ..Part::of(kind) }
        })
        .collect()
}

fn name_of_url(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let path = path.split_once("://").map_or(path, |(_, rest)| rest);
    let last = path.split_once('/').map(|(_, path)| path)?.rsplit('/').next()?;
    Some(percent_decoded(last)).filter(|name| !name.trim().is_empty())
}

fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() && text.is_char_boundary(i + 3) {
            if let Ok(byte) = u8::from_str_radix(&text[i + 1..i + 3], 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn extension(name: &str) -> String {
    name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default()
}

fn mime_of_name(name: &str) -> Option<&'static str> {
    let ext = extension(name);
    AUDIO.iter().chain(IMAGE).chain(OTHER).find(|(known, _)| *known == ext).map(|(_, mime)| *mime)
}

fn extension_of_mime(mime: Option<&str>) -> Option<&'static str> {
    let mime = mime?.trim().to_ascii_lowercase();
    AUDIO.iter().chain(IMAGE).chain(OTHER).find(|(_, known)| *known == mime).map(|(ext, _)| *ext)
}

fn kind_of(mime: Option<&str>, name: &str) -> PartKind {
    let ext = extension(name);
    // A type that names nothing (`application/octet-stream`, as storage
    // often serves a `.caf` voice memo) is read by its name instead.
    let mime = mime.filter(|mime| !matches!(mime.trim(), "application/octet-stream" | "binary/octet-stream"));
    match mime {
        Some(mime) if mime.starts_with("audio/") => PartKind::VoiceNote,
        Some(mime) if mime.starts_with("image/") => PartKind::Image,
        Some(_) => PartKind::File,
        None if AUDIO.iter().any(|(known, _)| *known == ext) => PartKind::VoiceNote,
        None if IMAGE.iter().any(|(known, _)| *known == ext) => PartKind::Image,
        None => PartKind::File,
    }
}

/// An address as Sendblue's differ least: phones in E.164, emails lowercase.
fn normal_address(raw: &str) -> String {
    let raw = raw.trim();
    if raw.contains('@') {
        return raw.to_lowercase();
    }
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() {
        raw.to_owned()
    } else {
        format!("+{digits}")
    }
}

fn target_of(raw: &str) -> Target {
    let address = normal_address(raw);
    Target { kind: if address.contains('@') { Address::Email } else { Address::Phone }, address }
}

/// Text as Sendblue stores it, to know a copy: NFKC, straight quotes, one
/// space for any run of white space.
fn normalized(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let folded: String = text
        .nfkc()
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}' | '\u{2032}' => '\'',
            '\u{201c}' | '\u{201d}' | '\u{201e}' | '\u{201f}' | '\u{2033}' => '"',
            other => other,
        })
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn digest(text: &str) -> String {
    pill_plugin::hex(&sha2::Sha256::digest(text.as_bytes()))
}

/// Text in bubbles of at most `most` characters, split where a paragraph,
/// a line or a word ends when one is in the second half.
fn chunks(text: &str, most: usize) -> Vec<String> {
    let most = most.max(1);
    let mut out = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let Some((cut, _)) = rest.char_indices().nth(most) else {
            out.push(rest.to_owned());
            break;
        };
        let window = &rest[..cut];
        let half = |at: &usize| window[..*at].chars().count() >= most / 2;
        let split = window.rfind("\n\n").filter(half).or_else(|| window.rfind('\n').filter(half)).or_else(|| window.char_indices().filter(|(_, c)| c.is_whitespace()).map(|(at, _)| at).rfind(half));
        let (head, tail) = match split {
            Some(at) => (&rest[..at], &rest[at..]),
            None => (window, &rest[cut..]),
        };
        let head = head.trim_end();
        if !head.is_empty() {
            out.push(head.to_owned());
        }
        rest = tail.trim_start();
    }
    out
}

fn words(said: &Value) -> String {
    // Sendblue's `detail` says in words what its `message` names by key
    // (`unsupported_on_this_line`, `worker_unavailable`).
    let text = ["error_message", "error_reason", "detail", "message", "error"].iter().find_map(|key| text_of(said, key)).unwrap_or_else(|| said.to_string());
    text.chars().take(200).collect()
}

/// Whether a 503 says the line itself is away (`worker_unavailable`, "The
/// line is not currently connected."): no other form of the request would
/// go either.
fn line_away(said: &Value) -> bool {
    ["message", "error_message", "detail", "error", "error_key", "error_code"].iter().filter_map(|key| text_of(said, key)).map(|text| text.to_ascii_lowercase()).any(|text| text.contains("worker_unavailable") || text.contains("not currently connected"))
}

/// Where an App Card goes and what is sent (Sendblue's App Cards API):
/// a new one `POST /api/send-message` with `app_card` (its app the
/// line's, its words cleaned again, its picture the card's public
/// `og.png`); one sent before changed in place `POST
/// /api/messages/{original}/update-app-card`, with only what a card
/// shows. Refused, saying why, with no card app set (as not supported,
/// so the hub sends the link), from no named line, to a group, or for a
/// card with no page or no caption.
fn card_request(config: &Config, to: &Recipient, card: &CardPart, reply_to: Option<&str>) -> Result<(String, Value), Fail> {
    let Some(app) = &config.card_app else {
        return Err(fail(code::NOT_SUPPORTED, "no card app is set for this line (card_app): its cards go as links"));
    };
    let layout = card.sound().map_err(|why| fail(code::INVALID_PARAMS, why))?;
    let Recipient::Direct(number) = to else {
        return Err(fail(code::NOT_SUPPORTED, "Sendblue sends app cards in 1:1 conversations only"));
    };
    let Some(line) = &config.line else {
        return Err(fail(code::REFUSED, "the line it sends from (from_number) is not set: Sendblue sends app cards only from a named line"));
    };
    let mut shown = serde_json::Map::new();
    for (key, value) in [("caption", &layout.caption), ("subcaption", &layout.subcaption), ("trailingCaption", &layout.trailing_caption), ("trailingSubcaption", &layout.trailing_subcaption), ("summary", &layout.summary), ("imageUrl", &layout.image_url)] {
        if let Some(value) = value {
            shown.insert(key.to_owned(), json!(value.chars().take(if key == "imageUrl" { 2048 } else { 1024 }).collect::<String>()));
        }
    }
    let url = card.url.trim();
    if let Some(original) = card.update_of.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
        if !original.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) || original.len() > 128 {
            return Err(fail(code::INVALID_PARAMS, "update_of is not a Sendblue message handle"));
        }
        let mut body = json!({ "url": url, "interactive": true, "layout": Value::Object(shown) });
        if let Some(summary) = &layout.summary {
            body["fallback_text"] = json!(summary.chars().take(1024).collect::<String>());
        }
        // One key for one change: a retry of it never lands twice, and
        // the same change asked again is the same update.
        body["idempotency_key"] = json!(format!("pill-card-{}", &digest(&format!("{original}\u{0}{body}"))[..32]));
        return Ok((format!("/api/messages/{original}/update-app-card"), body));
    }
    let mut app_card = json!({
        "appName": app.app_name,
        "extensionBundleId": app.extension_bundle_id,
        "teamId": app.team_id,
        "url": url,
        "interactive": true,
        "layout": Value::Object(shown),
    });
    if let Some(store) = app.app_store_id {
        app_card["appStoreId"] = json!(store);
    }
    let mut body = json!({ "number": number, "from_number": line, "app_card": app_card });
    if let Some(handle) = reply_to {
        body["reply_to"] = json!({ "message_handle": handle });
    }
    Ok(("/api/send-message".to_owned(), body))
}

fn handle_of(said: &Value) -> Option<String> {
    text_of(said, "message_handle").or_else(|| said.get("data").and_then(|data| text_of(data, "message_handle"))).map(|handle| handle.trim().to_owned())
}

/// Whether Sendblue refused a threaded send because the conversation
/// cannot thread: it is SMS, or inline replies are not supported there.
fn thread_unsupported(said: &Value) -> bool {
    let all = ["error_key", "error_code", "error", "error_message", "error_reason", "detail", "message"]
        .iter()
        .filter_map(|key| text_of(said, key))
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    let cannot = ["not supported", "unsupported", "not available", "cannot", "can't"].iter().any(|words| all.contains(words));
    all.contains("sms") || ((all.contains("thread") || all.contains("reply") || all.contains("inline")) && cannot)
}

fn declined(said: &Value) -> bool {
    let key = text_of(said, "error_key").or_else(|| text_of(said, "error_code")).unwrap_or_default();
    text_of(said, "status").is_some_and(|status| status.eq_ignore_ascii_case("DECLINED")) || matches!(key.as_str(), "4009" | "4010") || key.to_ascii_uppercase().contains("DECLINED")
}

/// Why Sendblue's answer is a refusal; none when it took it.
fn refusal(status: u16, headers: &HeaderMap, said: &Value) -> Option<Fail> {
    let errored = text_of(said, "status").is_some_and(|state| matches!(state.to_ascii_uppercase().as_str(), "ERROR" | "DECLINED" | "FAILED"));
    if (200..300).contains(&status) && !errored {
        return None;
    }
    let reason = words(said);
    let all = ["error_key", "error_code", "error_message", "error_reason", "error", "message"]
        .iter()
        .filter_map(|key| text_of(said, key))
        .chain(std::iter::once(reason.clone()))
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    let feature = refused_feature(&all);
    // A refusal for the plan, with the feature it lacks when the words
    // name it, so it is said with the plan's own reason (see [`on_plan`]).
    let for_plan = |message: String| Fail { code: code::REFUSED, message, data: feature.map(|feature| json!({ "feature": feature })) };
    let not_verified = || for_plan(format!("Sendblue refused it: they have not texted this line first: {reason}"));
    Some(match status {
        401 => fail(code::AUTH_FAILED, "Sendblue refused the key"),
        // The AI Agent plan (`INBOUND_ONLY_PLAN`, declined as a billing
        // rule): it never writes first to anyone.
        _ if status != 429 && inbound_only(&all) => for_plan(format!("Sendblue refused the message (inbound-only plan): {reason}")),
        // A 403 is also how a plan without the feature answers, and how the
        // Free plan refuses a contact who has not texted the line first.
        403 if plan_restricted(&all) => for_plan(format!("Sendblue's plan does not allow it: {reason}")),
        403 if feature == Some(PROACTIVE_OUTBOUND) => not_verified(),
        403 if feature.is_some() => for_plan(format!("Sendblue's plan does not allow it: {reason}")),
        403 => fail(code::AUTH_FAILED, "Sendblue refused the key"),
        429 => {
            let retry = headers.get("retry-after").and_then(|value| value.to_str().ok()).and_then(|value| value.trim().parse::<f64>().ok()).map(|seconds| (seconds * 1000.0) as u64);
            Fail { code: code::RATE_LIMITED, message: "Sendblue's limit".into(), data: retry.map(|ms| json!({ "retry_after_ms": ms })) }
        }
        _ if all.contains("opted_out") || all.contains("opted out") => fail(code::UNREACHABLE, "they opted out of messages from this line (texting START opts back in)"),
        _ if plan_restricted(&all) => for_plan(format!("Sendblue's plan does not allow it: {reason}")),
        _ if feature == Some(PROACTIVE_OUTBOUND) && ((400..500).contains(&status) || errored) => not_verified(),
        _ if feature.is_some() && ((400..500).contains(&status) || errored) => for_plan(format!("Sendblue's plan does not allow it: {reason}")),
        // `unsupported_on_this_line`: the line (its plan, or a group) cannot.
        _ if (400..500).contains(&status) && unsupported_on_line(&all) => Fail { code: code::NOT_SUPPORTED, message: format!("Sendblue does not support it on this line: {reason}"), data: feature.map(|feature| json!({ "feature": feature })) },
        _ if declined(said) => fail(code::PROVIDER, format!("Sendblue declined it, a permanent refusal: {reason}")),
        _ if errored => fail(code::PROVIDER, format!("Sendblue could not send it: {reason}")),
        _ => fail(code::PROVIDER, format!("Sendblue answered {status}: {reason}")),
    })
}

fn answered(status: u16, headers: &HeaderMap, said: &Value) -> Result<(), Fail> {
    match refusal(status, headers, said) {
        Some(refused) => Err(refused),
        None => Ok(()),
    }
}

// --- plans -------------------------------------------------------------------

/// How long a plan probe waits: a missing or slow endpoint never holds a
/// health check up for long.
const PROBE_WAIT: Duration = Duration::from_secs(5);
/// The feature starting a new group needs.
const GROUP_CREATE: &str = "group_create";
/// The feature writing in a group that exists needs.
const GROUP_REPLY: &str = "group_reply";
/// The feature messaging someone who has not texted the line first needs.
const PROACTIVE_OUTBOUND: &str = "proactive_outbound";
/// Sendblue's AI Agent plan, as its API names it.
const INBOUND_ONLY: &str = "inbound_only";

/// A plan's name as Sendblue may write it, in one form: `Blue Ocean`,
/// `blue-ocean` and `BLUE_OCEAN` are all `blue_ocean`.
fn normal_plan(plan: &str) -> String {
    plan.trim().to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join("_")
}

/// A plan named anywhere near the top of an answer: `plan`, `tier`,
/// `account_plan`, `plan_type` or `plan_name`, as text or as an object with
/// a name, at the top or in `data`, `account`, `limits` or `subscription`.
fn plan_in(said: &Value, depth: usize) -> Option<String> {
    let Value::Object(map) = said else { return None };
    for key in ["plan", "tier", "account_plan", "plan_type", "plan_name"] {
        match map.get(key) {
            Some(Value::String(plan)) if !plan.trim().is_empty() => return Some(normal_plan(plan)),
            Some(object @ Value::Object(_)) => {
                if let Some(plan) = ["name", "id", "type", "slug"].iter().find_map(|name| text_of(object, name)) {
                    return Some(normal_plan(&plan));
                }
            }
            _ => {}
        }
    }
    if depth >= 2 {
        return None;
    }
    ["data", "account", "limits", "subscription"].iter().filter_map(|key| map.get(*key)).find_map(|inner| plan_in(inner, depth + 1))
}

/// What the account's lines say of the plan: `/api/v2/lines/state` (each
/// line's `assignment`) first, else the lines an older answer lists
/// (`/api/lines`, `/api/accounts/limits`). A dedicated line that says
/// nothing of outbound is then told by `/api/v2/lines/usage`; a shared one
/// never is. A bare list of numbers says nothing.
fn line_kind(state: Option<&Value>, usage: Option<&Value>, older: &[Option<Value>], line: Option<&str>) -> Option<LineKind> {
    let kind = state.and_then(|state| lines_in(state, line)).or_else(|| older.iter().flatten().find_map(|said| lines_in(said, line)))?;
    Some(match (kind, usage.and_then(|usage| usage_in(usage, line))) {
        (LineKind::Dedicated, Some(told)) => told,
        (kind, _) => kind,
    })
}

/// An answer's line rows: the one for our line (`sendblue_number`,
/// `phone` or `number`) when it lists it, else all of them.
fn our_rows<'a>(rows: &'a [Value], line: Option<&str>) -> Vec<&'a Value> {
    let objects = rows.iter().filter(|row| row.is_object());
    let ours = line.map(normal_address).map(|line| objects.clone().filter(|row| ["sendblue_number", "phone", "number"].iter().filter_map(|key| text_of(row, key)).any(|number| normal_address(&number) == line)).collect::<Vec<_>>());
    match ours {
        Some(ours) if !ours.is_empty() => ours,
        _ => objects.collect(),
    }
}

/// What an answer's lines say of the plan: only shared lines is the free
/// plan; a dedicated one is paid, and may message anyone first or not.
fn lines_in(said: &Value, line: Option<&str>) -> Option<LineKind> {
    let rows = match said {
        Value::Array(rows) => rows,
        Value::Object(map) => ["lines", "data", "numbers"].iter().find_map(|key| map.get(*key).and_then(Value::as_array))?,
        _ => return None,
    };
    let mut kinds = Vec::new();
    for row in our_rows(rows, line) {
        let truth = |key: &str| row.get(key).and_then(|value| value.as_bool().or_else(|| value.as_str().map(|text| text.eq_ignore_ascii_case("true"))));
        let kind = text_of(row, "type").or_else(|| text_of(row, "line_type")).map(|kind| kind.to_ascii_lowercase());
        // `/api/v2/lines/state`: `shared`, or a line of the account's own
        // (`assigned`, or `grace_period` while it is being let go).
        let assignment = text_of(row, "assignment").and_then(|assignment| match normal_plan(&assignment).as_str() {
            "shared" => Some(true),
            "assigned" | "grace_period" | "dedicated" => Some(false),
            _ => None,
        });
        let shared = assignment.or(truth("shared")).or(truth("is_shared")).or(truth("is_dedicated").map(|dedicated| !dedicated)).or(kind.as_deref().map(|kind| kind.contains("shared")));
        match shared {
            Some(true) => kinds.push(LineKind::Shared),
            Some(false) => kinds.push(match truth("outbound_enabled") {
                Some(true) => LineKind::DedicatedOutbound,
                Some(false) => LineKind::DedicatedInbound,
                None => LineKind::Dedicated,
            }),
            None => {}
        }
    }
    if kinds.is_empty() {
        None
    } else if kinds.iter().all(|kind| *kind == LineKind::Shared) {
        Some(LineKind::Shared)
    } else if kinds.contains(&LineKind::DedicatedOutbound) {
        Some(LineKind::DedicatedOutbound)
    } else if kinds.contains(&LineKind::Dedicated) {
        Some(LineKind::Dedicated)
    } else {
        Some(LineKind::DedicatedInbound)
    }
}

/// Whether `/api/v2/lines/usage` says a dedicated line writes first: an
/// hourly or daily limit on new contacts is a plan that may; no limit and
/// `not_applicable` is one that only answers. Usage switched off (`enabled`
/// not true), or anything else, says nothing.
fn usage_in(said: &Value, line: Option<&str>) -> Option<LineKind> {
    if said.get("enabled").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let rows = ["lines", "data"].iter().find_map(|key| said.get(*key).and_then(Value::as_array))?;
    let limit = |row: &Value, period: &str| row.get(period).and_then(|period| period.get("limit")).cloned().unwrap_or(Value::Null);
    let kinds = our_rows(rows, line)
        .into_iter()
        .map(|row| {
            let limits = [limit(row, "hourly"), limit(row, "daily")];
            if limits.iter().any(Value::is_number) {
                Some(LineKind::DedicatedOutbound)
            } else if limits.iter().all(Value::is_null) && text_of(row, "state").is_some_and(|state| normal_plan(&state) == "not_applicable") {
                Some(LineKind::DedicatedInbound)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    if kinds.contains(&Some(LineKind::DedicatedOutbound)) {
        Some(LineKind::DedicatedOutbound)
    } else if !kinds.is_empty() && kinds.iter().all(|kind| *kind == Some(LineKind::DedicatedInbound)) {
        Some(LineKind::DedicatedInbound)
    } else {
        None
    }
}

/// The lines an account lists (`/api/v2/lines/state`, then `/api/lines` and
/// `/api/accounts/limits`), each once by its number: whether it is shared,
/// what Sendblue calls it, and its state as one of the closed set. Only
/// phone numbers in E.164.
fn account_lines(state: Option<&Value>, older: &[Option<Value>]) -> Vec<AccountLine> {
    let mut out: Vec<AccountLine> = Vec::new();
    for said in state.into_iter().chain(older.iter().flatten()) {
        let rows = match said {
            Value::Array(rows) => rows,
            Value::Object(map) => match ["lines", "data", "numbers", "phone_numbers"].iter().find_map(|key| map.get(*key).and_then(Value::as_array)) {
                Some(rows) => rows,
                None => continue,
            },
            _ => continue,
        };
        for row in rows {
            let (number, row) = match row {
                Value::String(number) => (Some(number.clone()), None),
                Value::Object(_) => (["sendblue_number", "phone", "number", "phone_number"].iter().find_map(|key| text_of(row, key)), Some(row)),
                _ => continue,
            };
            let Some(address) = number.map(|number| normal_address(&number)).filter(|address| address.starts_with('+') && (8..=16).contains(&address.len())) else { continue };
            let truth = |key: &str| row.and_then(|row| row.get(key)).and_then(|value| value.as_bool().or_else(|| value.as_str().map(|text| text.eq_ignore_ascii_case("true"))));
            let assignment = row.and_then(|row| text_of(row, "assignment")).map(|assignment| normal_plan(&assignment));
            let kind = row.and_then(|row| text_of(row, "type").or_else(|| text_of(row, "line_type"))).map(|kind| kind.to_ascii_lowercase());
            let shared = assignment.as_deref() == Some("shared") || truth("shared") == Some(true) || truth("is_shared") == Some(true) || truth("is_dedicated") == Some(false) || kind.as_deref().is_some_and(|kind| kind.contains("shared"));
            let said_status = row.and_then(|row| text_of(row, "status").or_else(|| text_of(row, "state")));
            let status = match (said_status, assignment.as_deref()) {
                (Some(said), _) => Some(line_status(Some(&said))),
                (None, Some("assigned" | "shared" | "dedicated")) => Some("active".to_owned()),
                (None, Some("grace_period")) => Some("suspended".to_owned()),
                (None, _) => None,
            };
            let label = row.and_then(|row| ["label", "name", "display_name", "nickname"].iter().find_map(|key| text_of(row, key))).map(|label| label.trim().chars().take(80).collect::<String>()).filter(|label| !label.is_empty());
            match out.iter_mut().find(|line| line.address == address) {
                Some(line) => {
                    line.shared |= shared;
                    if line.label.is_none() {
                        line.label = label;
                    }
                    if line.status.as_deref().is_none_or(|status| status == "unknown") && status.is_some() {
                        line.status = status;
                    }
                }
                None => out.push(AccountLine { address, kind: Address::Phone, label, shared, status }),
            }
        }
    }
    out
}

fn pending_tier() -> PluginTier {
    PluginTier::unknown("Plan pending detection", &["direct_dm"])
}

/// The plan as best known, as every plugin says one (`PluginTier`): the plan
/// last named (by an API answer or an event), else what the lines say, else
/// pending. A named plan this plugin does not know is pending, never guessed
/// from the lines. Lines tell shared from dedicated but not which paid plan
/// (Blue Ocean and Enterprise lines look like any other dedicated one), so
/// a tier read from dedicated lines never says `group_create` is missing;
/// only a line that says outbound is off says `proactive_outbound` is.
///
/// A generic `dedicated` plan (what Sendblue's message rows and events say
/// of any dedicated line) names no plan: the lines tell more when they say
/// whether the line writes first, else it is a dedicated line, never
/// pending.
fn tier_of(named: Option<(&str, &str)>, lines: Option<LineKind>) -> PluginTier {
    if let Some((plan, source)) = named {
        if generic_dedicated(plan) {
            return match lines {
                // Shared lines are the Free plan whatever a stale row says.
                Some(kind @ (LineKind::Shared | LineKind::DedicatedInbound | LineKind::DedicatedOutbound)) => lined_tier(kind),
                _ => neutral_dedicated_tier(source),
            };
        }
        return named_tier(plan, source).unwrap_or_else(pending_tier);
    }
    lines.map_or_else(pending_tier, lined_tier)
}

/// What the lines alone say of the plan.
fn lined_tier(lines: LineKind) -> PluginTier {
    let source = pill_proto::tier::source::API;
    let without_group_create = |tier: PluginTier| PluginTier { unavailable: tier.unavailable.into_iter().filter(|restriction| restriction.feature != GROUP_CREATE).collect(), ..tier };
    match lines {
        LineKind::Shared => free_tier(source),
        LineKind::DedicatedInbound => without_group_create(dedicated_tier("ai_agent", "AI Agent (dedicated)", source)),
        LineKind::DedicatedOutbound => without_group_create(dedicated_tier("paid", "Paid (dedicated)", source)),
        // Whether it may write first is not known: neither said.
        LineKind::Dedicated => neutral_dedicated_tier(source),
    }
}

/// Whether a plan's name says only that the line is dedicated: Sendblue's
/// rows say `dedicated` (older docs `blue`), never which paid plan.
/// Whether a plan a message row or an event names is one this plugin
/// knows: a plan by name, or a generic dedicated one.
fn recognized_plan(plan: &str) -> bool {
    !plan.trim().is_empty() && (generic_dedicated(plan) || named_tier(plan, pill_proto::tier::source::API).is_some())
}

fn generic_dedicated(plan: &str) -> bool {
    matches!(normal_plan(plan).as_str(), "dedicated" | "dedicated_line" | "blue")
}

/// A dedicated line, its plan not known: what any dedicated line does,
/// claiming nothing either way of writing first or starting groups.
fn neutral_dedicated_tier(source: &str) -> PluginTier {
    PluginTier {
        id: "dedicated".into(),
        label: "Dedicated line".into(),
        source: source.into(),
        available: with_every_plan(&["direct_dm", "dedicated_line", GROUP_REPLY]),
        unavailable: Vec::new(),
    }
}

/// A plan by its name, or none for a name not known. Sendblue's AI Agent
/// plan is `inbound_only` in its API.
fn named_tier(plan: &str, source: &str) -> Option<PluginTier> {
    let plan = normal_plan(plan);
    Some(match plan.as_str() {
        "free" | "free_api" | "free_tier" | "sandbox" | "trial" | "shared" | "shared_line" => free_tier(source),
        "ai_agent" | "agent" | "ai" | "inbound" | "inbound_only" => dedicated_tier("ai_agent", "AI Agent (dedicated)", source),
        "starter" | "pro" | "paid" | "basic" | "growth" | "business" => dedicated_tier("paid", "Paid (dedicated)", source),
        "enterprise" | "scale" => full_tier("enterprise", "Enterprise", source),
        _ if plan.contains("blue") && plan.contains("ocean") => full_tier("blue_ocean", "Blue Ocean", source),
        _ => return None,
    })
}

fn features(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

/// What every plan's line does in a 1:1 conversation.
const EVERY_PLAN: &[&str] = &["media", "voice_note", "reaction", "reply_to", "typing", "read_receipt"];

fn with_every_plan(keys: &[&str]) -> Vec<String> {
    features(keys).into_iter().chain(features(EVERY_PLAN)).collect()
}

fn free_tier(source: &str) -> PluginTier {
    PluginTier {
        id: "free".into(),
        label: "Free (shared line)".into(),
        source: source.into(),
        available: with_every_plan(&["direct_dm", "verified_contacts"]),
        unavailable: vec![
            TierRestriction::new(PROACTIVE_OUTBOUND, "Proactive outbound messages", "Contacts must text your line first to verify on the Free plan"),
            TierRestriction::new(GROUP_REPLY, "Group replies", "Group messaging is not available on Sendblue's Free plan"),
            TierRestriction::new(GROUP_CREATE, "Create group chats", "Group messaging requires a paid Sendblue plan (Blue Ocean for outbound group creation)"),
            TierRestriction::new("dedicated_line", "Dedicated phone number", "Free plan uses a shared number"),
        ],
    }
}

/// A paid plan's dedicated line. The AI Agent plan (`ai_agent`) only
/// answers: it never writes first.
fn dedicated_tier(id: &str, label: &str, source: &str) -> PluginTier {
    let agent = id == "ai_agent";
    let mut available = features(&["direct_dm", "dedicated_line"]);
    if !agent {
        available.push(PROACTIVE_OUTBOUND.into());
    }
    available.push(GROUP_REPLY.into());
    available.extend(features(EVERY_PLAN));
    let mut unavailable = Vec::new();
    if agent {
        unavailable.push(TierRestriction::new(PROACTIVE_OUTBOUND, "Proactive outbound messages", "AI Agent plan only replies to contacts who messaged your line first"));
    }
    unavailable.push(TierRestriction::new(GROUP_CREATE, "Create outbound group chats", "Requires Sendblue Blue Ocean or Enterprise plan"));
    PluginTier { id: id.into(), label: label.into(), source: source.into(), available, unavailable }
}

fn full_tier(id: &str, label: &str, source: &str) -> PluginTier {
    PluginTier {
        id: id.into(),
        label: label.into(),
        source: source.into(),
        available: with_every_plan(&["direct_dm", "dedicated_line", PROACTIVE_OUTBOUND, GROUP_REPLY, GROUP_CREATE]),
        unavailable: Vec::new(),
    }
}

/// Whether Sendblue's words refuse something for the account's plan. Loose
/// words (`upgrade to`, `blue ocean`) count only beside words about a plan.
fn plan_restricted(words: &str) -> bool {
    let plain = [
        "upgrade your plan",
        "not available on your plan",
        "not included in your plan",
        "requires a paid plan",
        "plan does not",
        "plan doesn't",
        "plan_restricted",
        "plan restricted",
        "feature_not_available",
        "subscription required",
        "not available on the free plan",
        "not available on free plan",
        "unsupported_on_plan",
    ];
    let loose = ["upgrade to", "blue ocean", "blue_ocean"];
    let about_plan = ["plan", "tier", "subscription", "feature", "not allowed", "not permitted"];
    plain.iter().any(|phrase| words.contains(phrase)) || (loose.iter().any(|phrase| words.contains(phrase)) && about_plan.iter().any(|phrase| words.contains(phrase)))
}

/// The feature a refusal's words say is missing, by its tier key: a
/// contact who has not texted the line first (the Free plan's verified
/// contacts, or an AI Agent line) is `proactive_outbound`; groups refused
/// are `group_reply` (this plugin only writes in groups that exist).
fn refused_feature(words: &str) -> Option<&'static str> {
    // Sendblue's AI Agent plan: `INBOUND_ONLY_PLAN`.
    if inbound_only(words) {
        return Some(PROACTIVE_OUTBOUND);
    }
    // Sendblue's Free plan: `Contact has not been verified for this account`.
    let not_verified = [
        "unverified",
        "not verified",
        "not yet verified",
        "not been verified",
        "hasn't been verified",
        "contact_not_verified",
    ];
    let not_first = [
        "must text",
        "must message",
        "texted first",
        "messaged first",
        "text your line first",
        "message your line first",
        "has not texted",
        "hasn't texted",
        "has not messaged",
        "hasn't messaged",
    ];
    // The account's own verification (its email, its sender) is not a
    // contact's.
    let account = ["email", "sender"].iter().any(|phrase| words.contains(phrase));
    let of_contact = words.contains("verified") && ["contact", "recipient"].iter().any(|phrase| words.contains(phrase));
    let verified = !account && (of_contact || not_verified.iter().any(|phrase| words.contains(phrase)));
    if !about_key(words) && (verified || not_first.iter().any(|phrase| words.contains(phrase))) {
        return Some(PROACTIVE_OUTBOUND);
    }
    // An inline reply refused in a group is the thread's refusal, sent
    // again unthreaded, never the group's.
    let about_thread = ["inline", "thread", "reply_to", "swipe"].iter().any(|phrase| words.contains(phrase));
    let cannot = ["not available", "not supported", "unsupported", "not allowed", "not permitted", "not included", "upgrade", "free plan", "shared line"];
    (words.contains("group") && !about_thread && cannot.iter().any(|phrase| words.contains(phrase))).then_some(GROUP_REPLY)
}

/// Whether Sendblue's words (lower case) say the plan only answers:
/// `INBOUND_ONLY_PLAN`, `inbound_only`, `inbound only plan`.
fn inbound_only(words: &str) -> bool {
    ["inbound_only", "inbound only", "inbound-only"].iter().any(|phrase| words.contains(phrase))
}

/// Whether Sendblue declined a send for the AI Agent plan by its key or
/// message (`INBOUND_ONLY_PLAN`), which names the plan the line is on.
fn inbound_only_declined(said: &Value) -> bool {
    ["error_key", "error_message"].iter().filter_map(|key| text_of(said, key)).any(|said| matches!(normal_plan(&said).as_str(), "inbound_only_plan" | "inbound_only"))
}

/// Whether Sendblue's words are about the key itself.
fn about_key(words: &str) -> bool {
    ["api key", "api_key", "apikey", "secret", "credential", "token", "unauthorized", "invalid key"].iter().any(|phrase| words.contains(phrase))
}

/// Whether Sendblue says the line cannot do it (`unsupported_on_this_line`:
/// a read receipt or typing a line, its plan or a group does not carry).
fn unsupported_on_line(words: &str) -> bool {
    words.contains("unsupported_on_this_line") || words.contains("unsupported_on_line") || ((words.contains("not supported") || words.contains("unsupported")) && ["this line", "the line", "your line"].iter().any(|line| words.contains(line)))
}

/// A group message's refusal for the plan names what a group needs, when
/// Sendblue's words did not. On a plan known to lack groups (the Free
/// plan), a bare 403 for the group message (no word of the key) is that
/// plan's refusal, never a bad key: the key answered everything else.
fn about_group(refused: Fail, status: u16, said: &Value, tier: &PluginTier) -> Fail {
    if refused.data.is_some() {
        return refused;
    }
    if matches!(refused.code, code::REFUSED | code::NOT_SUPPORTED) {
        return Fail { data: Some(json!({ "feature": GROUP_REPLY })), ..refused };
    }
    let reason = words(said);
    if status == 403 && refused.code == code::AUTH_FAILED && tier.restriction(GROUP_REPLY).is_some() && !about_key(&reason.to_ascii_lowercase()) {
        return Fail { code: code::REFUSED, message: format!("Sendblue refused the group message: {reason}"), data: Some(json!({ "feature": GROUP_REPLY })) };
    }
    refused
}

/// A refusal for the plan (or the line), said with the plan the line is on
/// and, when the plan lacks the feature refused, the plan's own reason.
fn on_plan(refused: Fail, tier: &PluginTier) -> Fail {
    if !matches!(refused.code, code::REFUSED | code::NOT_SUPPORTED) || tier.is_unknown() {
        return refused;
    }
    let feature = refused.data.as_ref().and_then(|data| data["feature"].as_str());
    // What the line cannot do, for no plan's reason: Sendblue's words alone.
    if refused.code == code::NOT_SUPPORTED && feature.is_none() {
        return refused;
    }
    let why = feature.and_then(|feature| tier.restriction(feature)).map(|restriction| restriction.reason.clone());
    let message = match why {
        Some(why) => format!("{} (this line is on the {} plan: {why})", refused.message, tier.label),
        None => format!("{} (this line is on the {} plan)", refused.message, tier.label),
    };
    Fail { message, ..refused }
}

// --- time --------------------------------------------------------------------

/// Whether a stream event says a message came in, so its row is awaited:
/// `message.received`, or a bare row with no type that reads as a new
/// message (never an edit, an unsend, or our own).
fn came_in(kind: &str, read: &Read) -> bool {
    kind == "message.received" || (kind.is_empty() && matches!(read, Read::Message { received, .. } if received.event == InboundEvent::Message))
}

/// A new channel's floor, its clock asked at `asked` (this machine's
/// clock) and answered `took` ms later (the longer of the monotonic and
/// wall clocks' times, see [`took_ms`]): [`SKEW_MS`] before Sendblue's own clock when it said it
/// (`said`, its `Date`, to the second), taken back by the whole time the
/// answer took, so a `Date` stamped late in a slow answer never puts the
/// floor after setup; this machine running ahead of Sendblue never hides
/// the first messages after setup either. Else [`FRESH_SLACK_MS`] before
/// this machine's `asked`. A `Date` not [`believed`] is not used.
fn fresh_floor(asked: i64, took: i64, said: Option<i64>) -> i64 {
    let took = took.max(0);
    match said.filter(|at| believed(*at, asked)) {
        Some(at) => at.saturating_sub(took).saturating_sub(SKEW_MS),
        None => asked.saturating_sub(FRESH_SLACK_MS),
    }
}

/// Whether Sendblue's `Date` is near enough this machine's clock to be
/// believed: within [`CLOCK_TRUSTED_MS`].
fn believed(said: i64, now: i64) -> bool {
    said.abs_diff(now) <= CLOCK_TRUSTED_MS.unsigned_abs()
}

/// How long since `started`, in ms, by the monotonic clock: a wall clock
/// stepped back or forward meanwhile changes nothing, and `now` before
/// `started` is 0.
fn elapsed_ms(started: Instant, now: Instant) -> i64 {
    i64::try_from(now.saturating_duration_since(started).as_millis()).unwrap_or(i64::MAX)
}

/// How long Sendblue's clock check took, in ms: the longer of the
/// monotonic clock's time (`started` to `now`) and the wall clock's
/// (`asked` to `wall_now`). The monotonic clock is blind to a wall clock
/// stepped back; the wall clock counts time the machine slept, which
/// `Instant` does not on Apple (`CLOCK_UPTIME_RAW`). Neither can lift the
/// floor (see [`fresh_floor`]); a wall clock stepped forward only lowers
/// it, within the overlap.
fn took_ms(started: Instant, now: Instant, asked: i64, wall_now: i64) -> i64 {
    elapsed_ms(started, now).max(wall_now.saturating_sub(asked))
}

/// Where a read of the inbound history from `since` starts:
/// [`OVERLAP_MS`] before it, never under the floor.
fn read_from(since: i64, floor: Option<i64>) -> i64 {
    let from = since.saturating_sub(OVERLAP_MS);
    floor.map_or(from, |floor| from.max(floor))
}

/// The floor under a hub's `backfill` from `since`, given when the cursor
/// was `made` and the poll's `floor`: that floor only when the hub first
/// heard the line after the cursor was made (`since`, its last message in
/// less [`HUB_LOOK_BACK_MS`], at or after `made` less that and
/// [`SKEW_MS`]), the case of a new channel whose first message came soon
/// after setup. Else none, and the whole overlap is read: a hub that heard
/// the line before the cursor was made knew it before this cursor (its
/// `inbound.json` lost or unreadable), and what came in while the plugin
/// was away must still be given (the record knows a repeat by its handle).
/// None too with no cursor yet (its clock check still out) or one kept
/// before `made` was.
fn backfill_floor(since: i64, made: Option<i64>, floor: Option<i64>) -> Option<i64> {
    let made = made?;
    let floor = floor?;
    (since >= made.saturating_sub(HUB_LOOK_BACK_MS).saturating_sub(SKEW_MS)).then_some(floor)
}

/// Sendblue's clock, as the `Date` of the check every key answers; none
/// when it did not answer or said no date.
async fn sendblue_now(config: &Config) -> Option<i64> {
    match api(config, "GET", HEALTH_PROBE, None).await {
        Ok((_, headers, _)) => {
            let said = headers.get("date").and_then(|date| date.to_str().ok()).and_then(http_date);
            if said.is_none() {
                log("Sendblue's answer had no readable Date; the first reads start a minute back");
            }
            said
        }
        Err(net) => {
            log(&format!("Sendblue's clock was not read ({}); the first reads start a minute back", net.words()));
            None
        }
    }
}

/// An HTTP `Date` (`Tue, 08 Dec 2026 10:00:00 GMT`) in milliseconds.
fn http_date(text: &str) -> Option<i64> {
    let mut words = text.split_whitespace();
    let _weekday = words.next()?;
    let (day, month, year, clock) = (words.next()?, words.next()?, words.next()?, words.next()?);
    if !matches!(words.next(), Some("GMT" | "UTC")) || words.next().is_some() {
        return None;
    }
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month = MONTHS.iter().position(|name| name.eq_ignore_ascii_case(month))? + 1;
    let day: u32 = day.parse().ok().filter(|day| (1..=31).contains(day))?;
    let year: u32 = year.parse().ok().filter(|year| (1970..=9999).contains(year))?;
    if clock.len() != 8 || clock.split(':').count() != 3 {
        return None;
    }
    millis(&format!("{year:04}-{month:02}-{day:02}T{clock}Z"))
}

fn time_of(row: &Value) -> Option<i64> {
    ["date_sent", "date_created", "created_at", "date_updated"].iter().find_map(|key| row.get(*key).and_then(time_value))
}

fn time_value(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_f64().map(|n| if n < 1e11 { (n * 1000.0) as i64 } else { n as i64 }),
        Value::String(text) => millis(text).or_else(|| text.trim().parse::<f64>().ok().map(|n| if n < 1e11 { (n * 1000.0) as i64 } else { n as i64 })),
        _ => None,
    }
}

/// `2025-12-12T15:41:20.932Z` (or with an offset) in milliseconds since 1970.
fn millis(date: &str) -> Option<i64> {
    let (day, time) = date.trim().split_once(['T', ' '])?;
    let (time, offset) = if let Some(time) = time.strip_suffix(['Z', 'z']) {
        (time, 0)
    } else if let Some(at) = time.rfind(['+', '-']).filter(|at| *at > 0) {
        let (time, zone) = time.split_at(at);
        let sign = if zone.starts_with('-') { -1 } else { 1 };
        let digits: String = zone[1..].chars().filter(char::is_ascii_digit).collect();
        let (h, m) = (digits.get(..2)?.parse::<i64>().ok()?, digits.get(2..4).and_then(|m| m.parse::<i64>().ok()).unwrap_or(0));
        (time, sign * (h * 60 + m))
    } else {
        (time, 0)
    };
    let mut day = day.split('-').map(|n| n.parse::<i64>().ok());
    let (y, m, d) = (day.next()??, day.next()??, day.next()??);
    let (clock, fraction) = time.split_once('.').unwrap_or((time, "0"));
    let mut clock = clock.split(':').map(|n| n.parse::<i64>().ok());
    let (h, min, s) = (clock.next()??, clock.next()??, clock.next().unwrap_or(Some(0))?);
    let fraction: String = fraction.chars().take_while(char::is_ascii_digit).take(3).collect();
    let ms: i64 = format!("{fraction:0<3}").parse().ok()?;
    // Days from 1970 by the civil calendar.
    let (y, m) = if m <= 2 { (y - 1, m + 12) } else { (y, m) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m - 3) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 24 + h) * 60 + min) * 60_000 + s * 1000 + ms - offset * 60_000)
}

/// Milliseconds since 1970 as `2025-12-12T15:41:20.932Z`.
fn iso(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let rest = ms.rem_euclid(86_400_000);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rest / 3_600_000, rest / 60_000 % 60, rest / 1000 % 60, rest % 1000)
}

// --- HTTP through the host's proxy -------------------------------------------

/// Why a request came to nothing: surely never sent, or perhaps taken.
#[derive(Debug)]
enum Net {
    NotSent(String),
    Uncertain(String),
}

impl Net {
    fn words(&self) -> &str {
        match self {
            Net::NotSent(why) | Net::Uncertain(why) => why,
        }
    }
}

type ReqBody = BoxBody<Bytes, std::io::Error>;

fn empty() -> ReqBody {
    Full::new(Bytes::new()).map_err(|never| match never {}).boxed()
}

/// One JSON request to Sendblue's API: its status, headers and body.
async fn api(config: &Config, method: &str, path: &str, body: Option<Value>) -> Result<(u16, HeaderMap, Value), Net> {
    let url = format!("{}{path}", config.base);
    let headers = [("content-type", "application/json"), ("sb-api-key-id", config.key_id.as_str()), ("sb-api-secret-key", config.secret.as_str())];
    let (body, length) = match body {
        Some(body) => {
            let bytes = Bytes::from(body.to_string());
            let length = bytes.len() as u64;
            (Full::new(bytes).map_err(|never| match never {}).boxed(), Some(length))
        }
        None => (empty(), None),
    };
    let (response, kept) = request_kept(method, &url, if length.is_some() { &headers } else { &headers[1..] }, body, length, config.wait).await?;
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let closing = headers.get_all(hyper::header::CONNECTION).iter().any(|value| value.to_str().is_ok_and(|value| value.split(',').any(|word| word.trim().eq_ignore_ascii_case("close"))));
    let said = read_json(response.into_body(), config.wait).await?;
    // Read whole: the connection is free for the next request, unless
    // Sendblue said it closes it.
    if let Some(kept) = kept.filter(|_| !closing) {
        Pool::give_back(kept);
    }
    Ok((status, headers, said))
}

/// Connections kept alive after a whole answer, so the next request to the
/// same place (the next message of a reply, its typing, a read) skips the
/// connect, the proxy's `CONNECT` and the TLS handshake. Kept by where they
/// lead and how (through the proxy as a plain request, or not): a plain
/// request through the proxy is piped to the host it first named, so a
/// connection is only ever reused for that same host. Each is let go
/// [`POOL_IDLE`] after its last answer, before servers close theirs.
struct Pool;

/// How long a connection is kept after its last answer.
const POOL_IDLE: Duration = Duration::from_secs(15);
/// The most connections kept.
const POOL_MOST: usize = 8;
/// How long a kept connection may take to say it is ready for another
/// request before a new one is made instead.
const POOL_READY: Duration = Duration::from_millis(250);

/// Where a connection leads: https, host, port, and whether its requests
/// go through the proxy as plain ones.
type Origin = (bool, String, u16, bool);

struct Kept {
    origin: Origin,
    sender: hyper::client::conn::http1::SendRequest<ReqBody>,
    /// When its last answer was read, by the monotonic clock...
    at: Instant,
    /// ...and by the wall clock: the monotonic one stands still while the
    /// machine sleeps, so a connection kept over a sleep (which the server
    /// or a network change dropped long ago) is told by this one.
    wall: std::time::SystemTime,
}

impl Kept {
    fn new(origin: Origin, sender: hyper::client::conn::http1::SendRequest<ReqBody>) -> Kept {
        Kept { origin, sender, at: Instant::now(), wall: std::time::SystemTime::now() }
    }

    /// Still worth a request: open, and idle under [`POOL_IDLE`] by both
    /// clocks.
    fn usable(&self) -> bool {
        !self.sender.is_closed() && idle_within(self.at, self.wall, std::time::SystemTime::now())
    }
}

/// Idle under [`POOL_IDLE`] by the monotonic clock and by the wall clock;
/// a wall clock gone back since is taken as too long.
fn idle_within(at: Instant, wall: std::time::SystemTime, now: std::time::SystemTime) -> bool {
    at.elapsed() < POOL_IDLE && now.duration_since(wall).is_ok_and(|idle| idle < POOL_IDLE)
}

impl Pool {
    fn all() -> &'static Mutex<Vec<Kept>> {
        static KEPT: OnceLock<Mutex<Vec<Kept>>> = OnceLock::new();
        KEPT.get_or_init(Mutex::default)
    }

    /// A kept connection to `origin`, the newest first, ready for a request.
    async fn take(origin: &Origin) -> Option<Kept> {
        loop {
            let mut kept = {
                let mut all = locked(Self::all());
                all.retain(Kept::usable);
                let at = all.iter().rposition(|kept| kept.origin == *origin)?;
                all.remove(at)
            };
            if matches!(tokio::time::timeout(POOL_READY, kept.sender.ready()).await, Ok(Ok(()))) {
                return Some(kept);
            }
        }
    }

    fn give_back(mut kept: Kept) {
        if kept.sender.is_closed() {
            return;
        }
        kept.at = Instant::now();
        kept.wall = std::time::SystemTime::now();
        let mut all = locked(Self::all());
        all.retain(Kept::usable);
        while all.len() >= POOL_MOST {
            all.remove(0);
        }
        all.push(kept);
    }

    /// The connections kept to one port let go. Tests share the pool and
    /// run side by side, so each touches only its own stand-in's port.
    #[cfg(test)]
    fn clear(port: u16) {
        locked(Self::all()).retain(|kept| kept.origin.2 != port);
    }

    /// The wall-clock stamp of each connection kept to `port` moved back by
    /// `by`, as if the machine had slept that long since.
    #[cfg(test)]
    fn backdate(port: u16, by: Duration) {
        for kept in locked(Self::all()).iter_mut().filter(|kept| kept.origin.2 == port) {
            kept.wall -= by;
        }
    }

    #[cfg(test)]
    fn kept_to(port: u16) -> usize {
        locked(Self::all()).iter().filter(|kept| kept.origin.2 == port).count()
    }
}

async fn read_json(body: Incoming, wait: Duration) -> Result<Value, Net> {
    let bytes = match tokio::time::timeout(wait, Limited::new(body, 4 << 20).collect()).await {
        Err(_) => return Err(Net::Uncertain(format!("Sendblue's answer did not finish in {} s", wait.as_secs()))),
        Ok(Err(err)) => return Err(Net::Uncertain(format!("Sendblue's answer broke off: {err}"))),
        Ok(Ok(collected)) => collected.to_bytes(),
    };
    Ok(serde_json::from_slice(&bytes).unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes))))
}

#[derive(Clone, Debug, PartialEq)]
struct Url {
    https: bool,
    host: String,
    port: u16,
    path: String,
}

impl Url {
    fn origin(&self) -> (bool, String, u16) {
        (self.https, self.host.to_ascii_lowercase(), self.port)
    }
}

fn parse(url: &str) -> Result<Url, String> {
    let (https, rest) = match url.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") => (true, rest),
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") => (false, rest),
        _ => return Err("not an http(s) address".into()),
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = (&rest[..end], &rest[end..]);
    if authority.contains('@') {
        return Err("an address with a user in it".into());
    }
    let path = path.split('#').next().unwrap_or_default();
    let path = if path.is_empty() { "/".to_owned() } else if path.starts_with('?') { format!("/{path}") } else { path.to_owned() };
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() => (host.to_owned(), port.parse().map_err(|_| "not a port".to_owned())?),
        _ => (authority.to_owned(), if https { 443 } else { 80 }),
    };
    if host.is_empty() {
        return Err("an address with no host".into());
    }
    Ok(Url { https, host, port, path })
}

fn proxy_of(https: bool) -> Option<String> {
    let keys: &[&str] = if https { &["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"] } else { &["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] };
    keys.iter().find_map(|key| std::env::var(key).ok().filter(|value| !value.is_empty()))
}

/// Query text, percent-encoded.
fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

trait Io: AsyncRead + AsyncWrite + Unpin + std::marker::Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + std::marker::Send> Io for T {}

/// A connection to `target`: through `CONNECT` on the proxy for HTTPS, to
/// the proxy itself for HTTP, or straight when there is none.
async fn connect(target: &Url, wait: Duration) -> Result<(Box<dyn Io>, bool), String> {
    let proxy = proxy_of(target.https).map(|proxy| parse(&proxy)).transpose().map_err(|why| format!("the proxy: {why}"))?;
    let (dial_host, dial_port) = proxy.as_ref().map_or((target.host.clone(), target.port), |proxy| (proxy.host.clone(), proxy.port));
    let mut stream = tokio::time::timeout(wait, TcpStream::connect((dial_host.as_str(), dial_port)))
        .await
        .map_err(|_| format!("{dial_host}:{dial_port} did not answer"))?
        .map_err(|err| format!("{dial_host}:{dial_port}: {err}"))?;
    if !target.https {
        return Ok((Box::new(stream), proxy.is_some()));
    }
    let authority = format!("{}:{}", target.host, target.port);
    if proxy.is_some() {
        stream.write_all(format!("CONNECT {authority} HTTP/1.1\r\nhost: {authority}\r\n\r\n").as_bytes()).await.map_err(|err| err.to_string())?;
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        let reading = async {
            while !head.ends_with(b"\r\n\r\n") {
                if stream.read(&mut byte).await.map_err(|err| err.to_string())? == 0 || head.len() > 16 << 10 {
                    return Err("the proxy closed the line".to_owned());
                }
                head.push(byte[0]);
            }
            Ok(())
        };
        tokio::time::timeout(wait, reading).await.map_err(|_| "the proxy did not answer".to_owned())??;
        let first = String::from_utf8_lossy(&head).lines().next().unwrap_or_default().to_owned();
        if first.split_whitespace().nth(1) != Some("200") {
            return Err(format!("the proxy refused {authority}: {first}"));
        }
    }
    // rustls with `ring`, never the system's OpenSSL, TLS 1.2 and 1.3 only:
    // the system's certificates, else the built-in Mozilla roots. Made once.
    static TLS: std::sync::OnceLock<Result<std::sync::Arc<tokio_rustls::rustls::ClientConfig>, String>> = std::sync::OnceLock::new();
    let tls = TLS
        .get_or_init(|| {
            use tokio_rustls::rustls;
            let mut roots = rustls::RootCertStore::empty();
            if roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs).0 == 0 {
                roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            }
            let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
            let config = rustls::ClientConfig::builder_with_provider(provider)
                .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
                .map_err(|err| err.to_string())?
                .with_root_certificates(roots)
                .with_no_client_auth();
            Ok(std::sync::Arc::new(config))
        })
        .clone()?;
    let name = tokio_rustls::rustls::pki_types::ServerName::try_from(target.host.clone()).map_err(|err| format!("TLS to {}: {err}", target.host))?;
    let stream = tokio::time::timeout(wait, tokio_rustls::TlsConnector::from(tls).connect(name, stream))
        .await
        .map_err(|_| format!("TLS to {} did not finish", target.host))?
        .map_err(|err| format!("TLS to {}: {err}", target.host))?;
    Ok((Box::new(stream), false))
}

/// An HTTP/1.1 request, its response's head within `wait`. Up to the
/// request going out, a failure is `NotSent`; after, `Uncertain`. On a
/// connection of its own, closed once the answer is read.
async fn request(method: &str, url: &str, headers: &[(&str, &str)], body: ReqBody, length: Option<u64>, wait: Duration) -> Result<hyper::Response<Incoming>, Net> {
    let target = parse(url).map_err(Net::NotSent)?;
    let absolute = !target.https && proxy_of(false).is_some();
    let request = built(method, url, &target, absolute, headers, body, length)?;
    let (response, _) = fresh(&target, absolute, request, wait).await?;
    Ok(response)
}

/// A request as [`request`] makes it, on a kept connection to the same
/// place when there is one ([`Pool`]), with the connection to give back
/// once its answer is read whole. A kept connection that closed before it
/// took the request gives the request back, and it goes on a new one: a
/// connection reused is never why a request is uncertain when it surely
/// never went.
async fn request_kept(method: &str, url: &str, headers: &[(&str, &str)], body: ReqBody, length: Option<u64>, wait: Duration) -> Result<(hyper::Response<Incoming>, Option<Kept>), Net> {
    let target = parse(url).map_err(Net::NotSent)?;
    let absolute = !target.https && proxy_of(false).is_some();
    let origin: Origin = (target.https, target.host.to_ascii_lowercase(), target.port, absolute);
    let mut request = built(method, url, &target, absolute, headers, body, length)?;
    while let Some(mut kept) = Pool::take(&origin).await {
        match tokio::time::timeout(wait, kept.sender.try_send_request(request)).await {
            Err(_) => return Err(Net::Uncertain(format!("no answer in {} s", wait.as_secs_f32()))),
            Ok(Ok(response)) => return Ok((response, Some(kept))),
            Ok(Err(mut failed)) => match failed.take_message() {
                Some(back) => request = back,
                None => return Err(Net::Uncertain(failed.into_error().to_string())),
            },
        }
    }
    let (response, sender) = fresh(&target, absolute, request, wait).await?;
    Ok((response, Some(Kept::new(origin, sender))))
}

fn built(method: &str, url: &str, target: &Url, absolute: bool, headers: &[(&str, &str)], body: ReqBody, length: Option<u64>) -> Result<hyper::Request<ReqBody>, Net> {
    let uri = if absolute { url.to_owned() } else { target.path.clone() };
    let host = if target.port == if target.https { 443 } else { 80 } { target.host.clone() } else { format!("{}:{}", target.host, target.port) };
    let mut builder = hyper::Request::builder().method(method).uri(uri).header("host", host);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    if let Some(length) = length {
        builder = builder.header("content-length", length);
    }
    builder.body(body).map_err(|err| Net::NotSent(err.to_string()))
}

/// A request on a new connection, and the connection's sender.
async fn fresh(target: &Url, absolute: bool, request: hyper::Request<ReqBody>, wait: Duration) -> Result<(hyper::Response<Incoming>, hyper::client::conn::http1::SendRequest<ReqBody>), Net> {
    let (io, proxied) = connect(target, wait).await.map_err(Net::NotSent)?;
    if proxied != absolute {
        return Err(Net::NotSent("the proxy changed while the request was made".into()));
    }
    let (mut sender, connection) = hyper::client::conn::http1::handshake::<_, ReqBody>(TokioIo::new(io)).await.map_err(|err| Net::NotSent(err.to_string()))?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    match tokio::time::timeout(wait, sender.send_request(request)).await {
        Err(_) => Err(Net::Uncertain(format!("no answer in {} s", wait.as_secs_f32()))),
        Ok(Err(err)) => Err(Net::Uncertain(err.to_string())),
        Ok(Ok(response)) => Ok((response, sender)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in API on a port of its own: each connection answered as
    /// long as it stays open (or closed after one answer, with `once`),
    /// counting the connections it was given.
    async fn keep_alive_server(once: bool) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let connections = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = connections.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                tokio::spawn(async move {
                    let mut reader = BufReader::new(stream);
                    loop {
                        let mut length = 0usize;
                        let mut line = String::new();
                        if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                            return;
                        }
                        loop {
                            let mut header = String::new();
                            if reader.read_line(&mut header).await.unwrap_or(0) == 0 {
                                return;
                            }
                            if header.trim().is_empty() {
                                break;
                            }
                            if let Some((name, value)) = header.split_once(':') {
                                if name.trim().eq_ignore_ascii_case("content-length") {
                                    length = value.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                        let mut body = vec![0; length];
                        if reader.read_exact(&mut body).await.is_err() {
                            return;
                        }
                        let said = r#"{"status":"OK"}"#;
                        let answer = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{said}", said.len());
                        if reader.get_mut().write_all(answer.as_bytes()).await.is_err() {
                            return;
                        }
                        if once {
                            // Closed without a word, as a server whose idle
                            // connection times out.
                            let _ = reader.get_mut().shutdown().await;
                            return;
                        }
                    }
                });
            }
        });
        (format!("http://{addr}"), connections)
    }

    fn port_of(base: &str) -> u16 {
        base.rsplit(':').next().and_then(|port| port.parse().ok()).unwrap()
    }

    #[tokio::test(flavor = "current_thread")]
    async fn requests_to_one_place_reuse_a_kept_connection_and_one_the_server_closed_is_not_reused() {
        if proxy_of(false).is_some() {
            eprintln!("skipped: a proxy is set in this environment");
            return;
        }
        let (base, connections) = keep_alive_server(false).await;
        let port = port_of(&base);
        let config = Config { base, wait: Duration::from_secs(5), ..Config::default() };
        for _ in 0..3 {
            let (status, _, _) = api(&config, "POST", "/api/send-typing-indicator", Some(json!({ "number": "+15550000001" }))).await.unwrap();
            assert_eq!(status, 200);
        }
        assert_eq!(connections.load(std::sync::atomic::Ordering::SeqCst), 1, "three requests, one connection");
        Pool::clear(port);

        // A server that closes each connection after its answer: the next
        // request goes on a new one.
        let (base, connections) = keep_alive_server(true).await;
        let port = port_of(&base);
        let config = Config { base, wait: Duration::from_secs(5), ..Config::default() };
        for _ in 0..3 {
            let answered = api(&config, "POST", "/api/send-message", Some(json!({ "number": "+15550000001", "content": "hi" }))).await;
            assert!(matches!(answered, Ok((200, _, _))), "{answered:?}");
            // Its close is read before the next request.
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(connections.load(std::sync::atomic::Ordering::SeqCst), 3);
        Pool::clear(port);
    }

    /// A connection kept over a sleep is let go by the wall clock, though
    /// the monotonic one (which stands still in a sleep) says it is fresh;
    /// a wall clock gone back lets it go too.
    #[tokio::test(flavor = "current_thread")]
    async fn a_connection_kept_over_a_sleep_is_let_go_by_the_wall_clock() {
        let now = std::time::SystemTime::now();
        assert!(idle_within(Instant::now(), now, now));
        assert!(!idle_within(Instant::now(), now - (POOL_IDLE + Duration::from_secs(1)), now), "backdated past the idle limit");
        assert!(!idle_within(Instant::now(), now + Duration::from_secs(5), now), "the wall clock went back");
        if proxy_of(false).is_some() {
            eprintln!("skipped the pool part: a proxy is set in this environment");
            return;
        }
        let (base, connections) = keep_alive_server(false).await;
        let port = port_of(&base);
        let config = Config { base, wait: Duration::from_secs(5), ..Config::default() };
        let ask = || api(&config, "POST", "/api/send-typing-indicator", Some(json!({ "number": "+15550000001" })));
        assert_eq!(ask().await.unwrap().0, 200);
        assert_eq!(ask().await.unwrap().0, 200);
        assert_eq!(connections.load(std::sync::atomic::Ordering::SeqCst), 1, "reused while fresh");
        assert_eq!(Pool::kept_to(port), 1);
        // Slept past the idle limit: the monotonic stamp is still fresh.
        Pool::backdate(port, POOL_IDLE + Duration::from_secs(1));
        assert_eq!(ask().await.unwrap().0, 200);
        assert_eq!(connections.load(std::sync::atomic::Ordering::SeqCst), 2, "the stale one is let go and a new one made");
        Pool::clear(port);
    }

    /// An App Card (PC-4): sent with the line's app, from the named line,
    /// its words cleaned again and its picture the card's own; changed in
    /// place by its first handle with a key of its own; refused (as not
    /// supported, so the hub sends the link) with no app set, to a group,
    /// or from no named line.
    #[test]
    fn an_app_card_goes_with_the_lines_app_and_changes_in_place() {
        let app = CardApp { app_name: "Pill Cards".into(), extension_bundle_id: "dev.pill.cards.MessagesExtension".into(), team_id: "ABCDE12345".into(), app_store_id: Some(42) };
        let config = Config { line: Some("+15550000009".into()), card_app: Some(app), ..Config::default() };
        let card = CardPart {
            url: "https://pill.link/c/hub/tok".into(),
            id: Some("crd_01J00000000000000000000001".into()),
            layout: pill_plugin::protocol::CardLayout { caption: Some("Gold 2,345.10".into()), subcaption: Some("Closes at 5 pm today".into()), summary: Some("Gold price".into()), image_url: Some("https://pill.link/c/hub/tok/og.png".into()), ..Default::default() },
            live: true,
            update_of: None,
        };
        let to = Recipient::Direct("+15550000001".into());
        let (path, body) = card_request(&config, &to, &card, Some("m-1")).unwrap();
        assert_eq!(path, "/api/send-message");
        assert_eq!(body["number"], "+15550000001");
        assert_eq!(body["from_number"], "+15550000009");
        assert_eq!(body["reply_to"], json!({ "message_handle": "m-1" }));
        let app_card = &body["app_card"];
        assert_eq!((app_card["appName"].as_str(), app_card["extensionBundleId"].as_str(), app_card["teamId"].as_str(), app_card["appStoreId"].as_u64()), (Some("Pill Cards"), Some("dev.pill.cards.MessagesExtension"), Some("ABCDE12345"), Some(42)));
        assert_eq!(app_card["url"], "https://pill.link/c/hub/tok");
        assert_eq!(app_card["interactive"], true);
        // Cleaned of the time and the day word iMessage would detect.
        assert_eq!(app_card["layout"], json!({ "caption": "Gold 2,345.10", "subcaption": "Closes", "summary": "Gold price", "imageUrl": "https://pill.link/c/hub/tok/og.png" }));
        assert!(body.get("content").is_none() && body.get("media_url").is_none(), "an app card goes with no media");

        let change = CardPart { update_of: Some("5a17319e-cbcf-443e-897e-d8b0c04b1b09".into()), layout: pill_plugin::protocol::CardLayout { caption: Some("Gold 2,350.00".into()), ..Default::default() }, ..card.clone() };
        let (path, body) = card_request(&config, &to, &change, None).unwrap();
        assert_eq!(path, "/api/messages/5a17319e-cbcf-443e-897e-d8b0c04b1b09/update-app-card");
        assert_eq!(body["layout"], json!({ "caption": "Gold 2,350.00" }));
        assert!(body.get("app_card").is_none() && body.get("number").is_none(), "its identity and line are the first card's");
        let key = body["idempotency_key"].as_str().unwrap().to_owned();
        assert!(key.starts_with("pill-card-") && key.len() <= 255);
        assert_eq!(card_request(&config, &to, &change, None).unwrap().1["idempotency_key"], json!(key), "the same change, the same key");
        let bad = CardPart { update_of: Some("../x".into()), ..change.clone() };
        assert_eq!(card_request(&config, &to, &bad, None).unwrap_err().code, code::INVALID_PARAMS);
        // A change names its first card and goes nowhere else (P2-A): one
        // Sendblue no longer knows is refused by Sendblue, never sent as a
        // new card in its place, whatever this line keeps.
        let unknown = CardPart { update_of: Some("handle-it-never-had".into()), ..change.clone() };
        let (path, body) = card_request(&config, &to, &unknown, None).unwrap();
        assert_eq!(path, "/api/messages/handle-it-never-had/update-app-card");
        assert!(body.get("number").is_none() && body.get("app_card").is_none(), "never a new card: {body}");

        let no_app = Config { card_app: None, ..config.clone() };
        assert_eq!(card_request(&no_app, &to, &card, None).unwrap_err().code, code::NOT_SUPPORTED);
        assert_eq!(card_request(&config, &Recipient::Group("g-1".into()), &card, None).unwrap_err().code, code::NOT_SUPPORTED);
        let no_line = Config { line: None, ..config.clone() };
        assert_eq!(card_request(&no_line, &to, &card, None).unwrap_err().code, code::REFUSED);
        let plain = CardPart { url: "http://pill.link/c/hub/tok".into(), ..card.clone() };
        assert_eq!(card_request(&config, &to, &plain, None).unwrap_err().code, code::INVALID_PARAMS);
    }

    /// Rich says the sender is vouched for: said only of a service that
    /// does, never of one Sendblue left out or one unknown here, whatever the
    /// row is (a message, a file, a tapback, an edit or an unsend).
    #[test]
    fn what_came_in_is_rich_only_on_a_service_that_vouches_for_its_sender() {
        let base = json!({ "content": "hi", "number": "+15550000001", "message_handle": "v-1" });
        let shapes = [
            json!({}),
            json!({ "media_url": "https://cdn.sendblue.co/a/memo.caf" }),
            json!({ "content": "Loved “hi”" }),
            json!({ "is_edited": true }),
            json!({ "is_unsent": true }),
            json!({ "message_type": "group", "group_id": "g-1" }),
        ];
        let services = [
            (json!("iMessage"), Transport::Rich),
            (json!("imessage"), Transport::Rich),
            (json!("RCS"), Transport::Rich),
            (json!("SMS"), Transport::Basic),
            (json!("mms"), Transport::Basic),
            (json!("SMS/MMS"), Transport::Basic),
            (json!(""), Transport::Basic),
            (json!(7), Transport::Basic),
            (Value::Null, Transport::Basic),
        ];
        for shape in &shapes {
            let mut row = base.clone();
            row.as_object_mut().unwrap().extend(shape.as_object().unwrap().clone());
            assert_eq!(message(row.clone()).transport, Some(Transport::Basic), "no service said: {row}");
            for (service, transport) in &services {
                row["service"] = service.clone();
                assert_eq!(message(row.clone()).transport, Some(*transport), "{row}");
            }
        }
    }

    /// Anyone can send an SMS in someone's name: one that comes in turns off
    /// nothing of a conversation known to be iMessage. What became of our own
    /// send there does, and an iMessage turns it on again.
    #[test]
    fn an_sms_in_never_makes_an_imessage_conversation_an_sms_one() {
        let mut memory = Memory::new();
        let known = |memory: &Memory| memory.transports.get("+15550000001").copied();
        memory.came_by("+15550000001".into(), Transport::Basic);
        assert_eq!(known(&memory), Some(Transport::Basic), "the first thing known of it");
        memory.came_by("+15550000001".into(), Transport::Rich);
        memory.came_by("+15550000001".into(), Transport::Basic);
        assert_eq!(known(&memory), Some(Transport::Rich));
        memory.travelled("+15550000001".into(), Transport::Basic);
        assert_eq!(known(&memory), Some(Transport::Basic));
    }

    #[test]
    fn a_sends_timing_says_each_phase_and_no_address() {
        let timing = Timing { lock_wait: Duration::from_millis(3), reconcile: Duration::ZERO, upload: Duration::from_millis(7), http: Duration::from_millis(120) };
        let total = Duration::from_millis(131);
        assert_eq!(timing.json(total), json!({ "lock_wait_ms": 3, "reconcile_ms": 0, "upload_ms": 7, "http_ms": 120, "total_ms": 131 }));
        assert_eq!(timing.line("send", "accepted", 2, total), "sendblue latency: phase=send outcome=accepted units=2 lock_wait_ms=3 reconcile_ms=0 upload_ms=7 http_ms=120 total_ms=131");
    }

    fn read_of(body: Value) -> Read {
        read(&body, Some("+15550000002"), &|_| false)
    }

    fn message(body: Value) -> Received {
        match read_of(body) {
            Read::Message { received, .. } => *received,
            other => panic!("not a message: {other:?}"),
        }
    }

    #[test]
    fn a_row_is_read_as_a_message_with_its_voice_note_by_reference() {
        let body = json!({ "content": "", "media_url": "https://media.invalid/a/Audio%20Message.caf?sig=1", "is_outbound": false, "number": "+15550000001",
            "message_handle": "h-1", "message_type": "message", "date_sent": "1970-01-02T00:00:01.5Z", "sendblue_number": "+15550000002", "service": "iMessage" });
        let read = message(body);
        assert_eq!(read.from, Target { kind: Address::Phone, address: "+15550000001".into() });
        assert_eq!(read.parts.len(), 1);
        let part = &read.parts[0];
        assert_eq!(part.kind, PartKind::VoiceNote);
        assert_eq!(part.media_ref.as_deref(), Some("https://media.invalid/a/Audio%20Message.caf?sig=1"));
        assert_eq!(part.url, None);
        assert_eq!(part.name.as_deref(), Some("Audio Message.caf"));
        assert_eq!(part.mime.as_deref(), Some("audio/x-caf"));
        assert_eq!(part.expires_at, Some(86_401_500 + MEDIA_LIFE_MS));
        assert_eq!(read.at, 86_401_500);
        assert_eq!(read.id.as_deref(), Some("h-1"));
        assert_eq!(read.transport, Some(Transport::Rich));
        assert_eq!(read.conversation.as_ref().map(|talk| talk.kind), Some(ConversationKind::Direct));
    }

    #[test]
    fn a_handle_is_trimmed_and_whitespace_alone_is_no_handle() {
        let row = |handle: &str| json!({ "content": "Allow it", "is_outbound": false, "number": "+15550000001", "message_handle": handle, "message_type": "message", "sendblue_number": "+15550000002" });
        // Padded and bare handles are one message to `seen`, `swallowed`
        // and the hub alike.
        assert_eq!(message(row("  074FA8DA-1575  ")).id.as_deref(), Some("074FA8DA-1575"));
        assert_eq!(message(row("074FA8DA-1575")).id.as_deref(), Some("074FA8DA-1575"));
        assert_eq!(message_handle(&row(" 074FA8DA-1575\n")).as_deref(), Some("074FA8DA-1575"));
        // Whitespace alone is no handle: never a key two messages share.
        assert_eq!(message(row("   ")).id, None);
        assert_eq!(message_handle(&row(" \t ")), None);
        // `message_id` stands in, trimmed the same way.
        let by_id = json!({ "content": "hi", "number": "+15550000001", "message_id": " m-9 ", "sendblue_number": "+15550000002" });
        assert_eq!(message(by_id).id.as_deref(), Some("m-9"));
        // An edit of a padded handle keys off the trimmed one.
        let edit = json!({ "content": "Allow it!", "number": "+15550000001", "message_handle": " h-2 ", "is_edited": true, "sendblue_number": "+15550000002" });
        assert!(message(edit).id.as_deref().is_some_and(|id| id.starts_with("h-2:edit:")));
    }

    #[test]
    fn our_own_sends_are_statuses_never_messages() {
        let echo = json!({ "content": "sent from the line", "is_outbound": true, "number": "+15550000001", "message_handle": "out-1", "status": "DELIVERED", "service": "SMS" });
        match read_of(echo) {
            Read::Status { status, conversation } => {
                assert_eq!(status, Status { id: "out-1".into(), state: DeliveryState::Delivered, error: None, transport: Some(Transport::Basic) });
                assert_eq!(conversation.as_deref(), Some("+15550000001"));
            }
            other => panic!("{other:?}"),
        }
        let failed = json!({ "is_outbound": true, "number": "+15550000001", "message_handle": "out-2", "status": "ERROR", "error_code": 5504, "error_message": "threaded onto a tapback" });
        assert!(matches!(read_of(failed), Read::Status { status, .. } if status.state == DeliveryState::Failed && status.error.as_deref() == Some("threaded onto a tapback (5504)")));
        assert!(matches!(read_of(json!({ "is_outbound": true, "number": "+15550000001" })), Read::Nothing(_)));
    }

    #[test]
    fn a_group_message_names_its_group_members_and_name() {
        let body = json!({ "content": "dinner?", "from_number": "+1 (555) 000-0001", "number": "+15550000001", "message_type": "group", "group_id": "g-123",
            "group_display_name": "Family", "participants": ["+15550000001", "Someone@Example.com", "+15550000003", "+15550000001"], "message_handle": "g-1", "sendblue_number": "+15550000002" });
        let read = message(body);
        let talk = read.conversation.clone().unwrap();
        assert_eq!(talk.kind, ConversationKind::Group);
        assert_eq!(talk.key.as_deref(), Some("group:g-123"));
        assert_eq!(talk.name.as_deref(), Some("Family"));
        assert_eq!(talk.participants, vec![target_of("+15550000001"), Target { kind: Address::Email, address: "someone@example.com".into() }, target_of("+15550000003")]);
        assert_eq!(read.from.address, "+15550000001");
        assert_eq!(read.thread_hint.as_deref(), Some("group:g-123"));
        // A group message without its id cannot be keyed.
        assert!(matches!(read_of(json!({ "content": "x", "from_number": "+15550000001", "message_type": "group" })), Read::Nothing(_)));
    }

    #[test]
    fn only_our_line_is_taken_and_sms_is_basic() {
        let other = json!({ "content": "hi", "number": "+15550000001", "message_handle": "x", "sendblue_number": "+15550000009" });
        assert!(matches!(read_of(other), Read::Nothing(why) if why.contains("another line")));
        let sms = message(json!({ "content": "hi", "number": "+15550000001", "message_handle": "y", "to_number": "+15550000002", "service": "SMS" }));
        assert_eq!(sms.transport, Some(Transport::Basic));
        let downgraded = message(json!({ "content": "hi", "number": "+15550000001", "message_handle": "z", "was_downgraded": true, "service": "iMessage" }));
        assert_eq!(downgraded.transport, Some(Transport::Basic));
        let unsaid = message(json!({ "content": "hi", "number": "+15550000001", "message_handle": "w" }));
        assert_eq!(unsaid.transport, Some(Transport::Basic));
        assert!(matches!(read_of(json!({ "content": "x", "number": "+15550000001", "message_type": "call_log" })), Read::Nothing(_)));
    }

    #[test]
    fn the_swiped_message_is_the_reply_target_never_the_one_before_or_a_tapback() {
        let body = json!({ "content": "yes that one", "number": "+15550000001", "message_handle": "m-3", "reply_to": { "message_handle": "m-2" }, "thread_originator": { "message_handle": "m-1" } });
        assert_eq!(message(body.clone()).reply_to.as_deref(), Some("m-1"));
        let plain = json!({ "content": "next", "number": "+15550000001", "message_handle": "m-4", "reply_to": { "message_handle": "m-3" } });
        assert_eq!(message(plain).reply_to, None);
        match read(&body, None, &|handle| handle == "m-1") {
            Read::Message { received, .. } => assert_eq!(received.reply_to, None),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn tapbacks_are_reactions_in_every_form_seen() {
        for (content, emoji, about) in [("Loved “Book the venue”", "❤️", "Book the venue"), ("Liked \"ok\"", "👍", "ok"), ("Laughed at “ha”", "😂", "ha"), ("Emphasized “now”", "‼️", "now"), ("Questioned “what”", "❓", "what"), ("Disliked “no”", "👎", "no"), ("Reacted 🎉 to “party”", "🎉", "party"), ("Loved an image", "❤️", "an image")] {
            let read = message(json!({ "content": content, "number": "+15550000001", "message_handle": "t" }));
            assert_eq!(read.event, InboundEvent::Reaction, "{content}");
            assert_eq!(read.parts.len(), 1);
            assert_eq!(read.parts[0].kind, PartKind::Reaction);
            assert_eq!(read.parts[0].emoji.as_deref(), Some(emoji), "{content}");
            assert_eq!(read.parts[0].text.as_deref(), Some(about), "{content}");
        }
        let fielded = message(json!({ "content": "", "number": "+15550000001", "message_handle": "t2", "associated_message_type": 2001, "associated_message_guid": "p:0/ABC-123" }));
        assert_eq!(fielded.event, InboundEvent::Reaction);
        assert_eq!(fielded.parts[0].emoji.as_deref(), Some("👍"));
        assert_eq!(fielded.parts[0].to.as_deref(), Some("ABC-123"));
        let named = message(json!({ "content": "Loved “x”", "number": "+15550000001", "message_handle": "t3", "reaction": "love", "reaction_to": { "message_handle": "out-9" } }));
        assert_eq!(named.parts[0].emoji.as_deref(), Some("❤️"));
        assert_eq!(named.parts[0].to.as_deref(), Some("out-9"));
        assert!(matches!(read_of(json!({ "content": "Removed a heart from “x”", "number": "+15550000001", "message_handle": "t4" })), Read::Nothing(_)));
        // Words that only look like one are a message.
        assert_eq!(message(json!({ "content": "Loved the dinner", "number": "+15550000001", "message_handle": "t5" })).event, InboundEvent::Message);
        assert_eq!(tapback_name("❤️"), "love");
        assert_eq!(tapback_name("🎉"), "🎉");
    }

    #[test]
    fn edits_and_unsends_are_their_own_events() {
        let edit = message(json!({ "content": "fixed", "number": "+15550000001", "message_handle": "e-1", "is_edited": true }));
        assert_eq!(edit.event, InboundEvent::Edit);
        assert!(edit.id.as_deref().unwrap().starts_with("e-1:edit:"));
        assert_eq!(edit.parts[0].to.as_deref(), Some("e-1"));
        let unsend = message(json!({ "number": "+15550000001", "message_handle": "e-2", "date_retracted": "2026-01-01T00:00:00Z" }));
        assert_eq!(unsend.event, InboundEvent::Unsend);
        assert_eq!(unsend.id.as_deref(), Some("e-2:unsend"));
    }

    #[test]
    fn typing_is_read_for_our_line_in_one_to_one_only() {
        match read_of(json!({ "number": "+15550000001", "is_typing": true, "from_number": "+15550000002", "timestamp": "2026-11-22T10:00:00.000Z" })) {
            Read::Typing(typing) => {
                assert!(typing.on);
                assert_eq!(typing.from.address, "+15550000001");
                assert_eq!(typing.at, millis("2026-11-22T10:00:00.000Z").unwrap());
                assert_eq!(typing.conversation.unwrap().kind, ConversationKind::Direct);
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(read_of(json!({ "number": "+15550000001", "is_typing": true, "from_number": "+15550000009" })), Read::Nothing(_)));
        assert!(matches!(read_of(json!({ "number": "+15550000001", "is_typing": true, "group_id": "g" })), Read::Nothing(_)));
        assert!(matches!(read_of(json!({ "number": "+15550000001", "is_typing": false, "timestamp": 1_700_000_000 })), Read::Typing(typing) if !typing.on && typing.at == 1_700_000_000_000));
    }

    #[test]
    fn several_files_each_become_a_part_of_their_kind() {
        let body = json!({ "content": "look", "number": "+15550000001", "message_handle": "f-1", "media_url": "https://cdn.sendblue.co/x/IMG_1.HEIC",
            "attachments": [{ "url": "https://cdn.sendblue.co/x/report.pdf", "size": 1234 }, "https://cdn.sendblue.co/x/clip.mov", "https://cdn.sendblue.co/x/IMG_1.HEIC"] });
        let read = message(body);
        let kinds: Vec<PartKind> = read.parts.iter().map(|part| part.kind).collect();
        assert_eq!(kinds, vec![PartKind::Text, PartKind::Image, PartKind::File, PartKind::File]);
        assert_eq!(read.parts[1].mime.as_deref(), Some("image/heic"));
        assert_eq!(read.parts[2].size, Some(1234));
        assert_eq!(read.parts[3].mime.as_deref(), Some("video/quicktime"));
    }

    #[test]
    fn dates_go_there_and_back() {
        assert_eq!(millis("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(millis("2025-12-12T15:41:20.932Z"), Some(1_765_554_080_932));
        assert_eq!(millis("2025-12-12T19:41:20.932+04:00"), Some(1_765_554_080_932));
        assert_eq!(millis("2025-12-12T15:41:20.932123Z"), Some(1_765_554_080_932));
        for ms in [0, 1_765_554_080_932, 951_782_400_000, 4_102_444_800_000] {
            assert_eq!(millis(&iso(ms)), Some(ms), "{}", iso(ms));
        }
        assert_eq!(iso(1_765_554_080_932), "2025-12-12T15:41:20.932Z");
    }

    #[test]
    fn long_text_is_split_in_order_at_word_ends_within_the_limit() {
        let word = "word ";
        let text = word.repeat(1600);
        let parts = chunks(&text, 3500);
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|part| part.chars().count() <= 3500 && !part.ends_with(' ') && !part.starts_with(' ')));
        assert_eq!(parts.join(" "), text.trim());
        // No white space: cut hard, nothing lost.
        let solid = "é".repeat(8000);
        let parts = chunks(&solid, 3500);
        assert_eq!(parts.iter().map(|part| part.chars().count()).collect::<Vec<_>>(), vec![3500, 3500, 1000]);
        assert_eq!(parts.concat(), solid);
        // A paragraph end in the second half is preferred.
        let paragraphs = format!("{}\n\n{}", "a ".repeat(1200).trim(), "b ".repeat(1500).trim());
        let parts = chunks(&paragraphs, 3500);
        assert!(parts[0].ends_with('a') && parts[1].starts_with('b'), "{:?}", parts.iter().map(|part| part.len()).collect::<Vec<_>>());
        assert!(chunks("   ", 3500).is_empty());
        assert_eq!(chunks("short", 3500), vec!["short".to_owned()]);
    }

    #[test]
    fn copies_are_known_by_normalized_text() {
        assert_eq!(normalized("  It’s  “fine”\n\tok ﬁ "), "It's \"fine\" ok fi");
        let entry = Entry { first_at: 1_000_000, last_at: 1_000_000, handle: None, to: "+15550000001".into(), content: Some(digest(&normalized("It's \"fine\""))), media_url: None };
        let row = |handle: &str, number: &str, content: &str, at: i64, status: &str| json!({ "message_handle": handle, "number": number, "content": content, "date_sent": iso(at), "status": status, "is_outbound": true });
        let rows = vec![
            row("old", "+15550000001", "It’s “fine”", 900_000, "SENT"),
            row("elsewhere", "+15550000009", "It’s “fine”", 1_001_000, "SENT"),
            row("failed", "+15550000001", "It’s “fine”", 1_001_000, "ERROR"),
            row("other", "+15550000001", "Something else", 1_001_000, "SENT"),
            row("claimed", "+15550000001", "It’s  “fine”", 1_001_000, "SENT"),
            row("it", "+15550000001", "It’s  “fine”", 1_002_000, "QUEUED"),
        ];
        let claimed: HashSet<String> = ["claimed".to_owned()].into();
        assert_eq!(matched(&rows, &entry, &claimed).as_deref(), Some("it"));
        let media = Entry { content: None, media_url: Some("https://cdn.sendblue.co/u/a.png".into()), ..entry.clone() };
        let with_media = vec![json!({ "message_handle": "pic", "number": "+15550000001", "media_url": "https://cdn.sendblue.co/u/a.png", "date_sent": iso(1_001_000) })];
        assert_eq!(matched(&with_media, &media, &HashSet::new()).as_deref(), Some("pic"));
        let group = Entry { to: "group:g-1".into(), ..entry };
        let in_group = vec![json!({ "message_handle": "g", "group_id": "g-1", "content": "It's \"fine\"", "date_sent": iso(1_001_000) })];
        assert_eq!(matched(&in_group, &group, &HashSet::new()).as_deref(), Some("g"));
    }

    #[test]
    fn the_journal_is_written_whole_and_read_back() {
        let dir = std::env::temp_dir().join(format!("pill-sendblue-journal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sends.json");
        let mut journal = Journal::load(path.clone());
        let now = now_ms();
        journal.entries.insert("k".into(), Entry { first_at: now, last_at: now, handle: Some("h".into()), to: "+1".into(), content: None, media_url: None });
        journal.entries.insert("old".into(), Entry { first_at: 0, last_at: 0, handle: None, to: "+1".into(), content: None, media_url: None });
        journal.save();
        let again = Journal::load(path.clone());
        assert_eq!(again.entries.keys().collect::<Vec<_>>(), vec!["k"], "an old key is forgotten");
        assert_eq!(again.claimed(), ["h".to_owned()].into());
        std::fs::write(&path, "not json").unwrap();
        assert!(Journal::load(path.clone()).entries.is_empty());
        assert!(dir.join("sends.json.unreadable").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn events(sse: &mut Sse, text: &str) -> Vec<SseEvent> {
        sse.feed(text.as_bytes()).unwrap()
    }

    #[test]
    fn server_sent_events_are_read_whole_across_chunks_and_line_ends() {
        let mut sse = Sse::default();
        // Split anywhere, a CRLF split between its two bytes, a comment.
        assert!(events(&mut sse, ": keep-alive\n\nid: e-1\r").is_empty());
        assert!(events(&mut sse, "\nevent: message.received\r\ndata: {\"a\":").is_empty());
        let got = events(&mut sse, "1}\r\n\r\n");
        assert_eq!(got, vec![SseEvent { id: Some("e-1".into()), event: Some("message.received".into()), data: "{\"a\":1}".into() }]);
        // Data lines are joined; the id is kept for the next; a lone CR ends a line too.
        let got = events(&mut sse, "data:one\rdata: two\r\r\n");
        assert_eq!(got, vec![SseEvent { id: Some("e-1".into()), event: None, data: "one\ntwo".into() }]);
        // An event with no data, or not yet ended, is not given.
        assert!(events(&mut sse, "event: ping\n\ndata: half").is_empty());
        assert_eq!(events(&mut sse, "\n\n")[0].data, "half");
        // An id with a NUL is ignored; an empty one is kept as empty.
        events(&mut sse, "id: a\0b\ndata: x\n\n");
        assert_eq!(events(&mut sse, "id\ndata: y\n\n")[0].id.as_deref(), Some(""));
        // Too long is an error, so the stream is opened again.
        let mut big = Sse::default();
        assert!(big.feed(&vec![b'x'; EVENT_MOST + 1]).is_err());
    }

    #[test]
    fn an_event_is_sendblues_envelope_or_a_bare_row_named_by_its_event() {
        let envelope = SseEvent { id: None, event: None, data: r#"{"id":"evt_1","type":"message.received","occurred_at":"2026-12-07T10:00:00Z","version":1,"data":{"content":"hi","number":"+15550000001","message_handle":"h-9"}}"#.into() };
        let body = event_body(&envelope).unwrap();
        assert_eq!(body["type"], "message.received");
        assert_eq!(message(body).id.as_deref(), Some("h-9"));
        let bare = SseEvent { id: None, event: Some("message.received".into()), data: r#"{"content":"hi","number":"+15550000001","message_handle":"h-10"}"#.into() };
        let body = event_body(&bare).unwrap();
        assert_eq!((body["type"].as_str(), body["data"]["message_handle"].as_str()), (Some("message.received"), Some("h-10")));
        assert_eq!(message(body).id.as_deref(), Some("h-10"));
        let plain = SseEvent { id: None, event: Some("message".into()), data: r#"{"content":"hi","number":"+15550000001","message_handle":"h-11"}"#.into() };
        assert_eq!(message(event_body(&plain).unwrap()).id.as_deref(), Some("h-11"));
        assert!(event_body(&SseEvent { id: None, event: None, data: "not json".into() }).is_none());
        assert!(event_body(&SseEvent { id: None, event: None, data: "[1]".into() }).is_none());
    }

    #[test]
    fn the_cursor_is_written_whole_and_read_back_and_holds_no_handle() {
        let dir = std::env::temp_dir().join(format!("pill-sendblue-cursor-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("inbound.json");
        assert_eq!(Cursor::load(&path), Cursor::default(), "none yet: nothing came in");
        let cursor = Cursor { since: Some(1_795_000_000_000), floor: Some(1_794_999_995_000), made: Some(1_795_000_000_000), ..Cursor::default() };
        cursor.save(&path);
        assert_eq!(Cursor::load(&path), cursor);
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(!written.contains("seen") && !written.contains("event"), "{written}");
        // What an earlier version wrote: its handles and event id are not read.
        std::fs::write(&path, r#"{"since":5,"last_event_id":"e-1","seen":["h-1"]}"#).unwrap();
        assert_eq!(Cursor::load(&path), Cursor { since: Some(5), ..Cursor::default() });
        // What the version before `made` wrote: a floor, no `made`.
        std::fs::write(&path, r#"{"since":5,"floor":3}"#).unwrap();
        assert_eq!(Cursor::load(&path), Cursor { since: Some(5), floor: Some(3), ..Cursor::default() });
        assert!(!dir.join("inbound.json.tmp").exists());
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(Cursor::load(&path), Cursor::default());
        assert!(dir.join("inbound.json.unreadable").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_repeat_filter_forgets_its_oldest() {
        let mut recent = Recent::new(4);
        for n in 0..6 {
            assert!(recent.insert(&format!("h-{n}")));
        }
        assert!(!recent.insert("h-5"), "a repeat");
        assert!(!recent.contains("h-1") && recent.contains("h-2"));
    }

    impl Awaited {
        fn is_empty(&self) -> bool {
            self.0.is_empty()
        }

        fn contains(&self, handle: &str) -> bool {
            self.0.contains_key(handle)
        }

        fn len(&self) -> usize {
            self.0.len()
        }

        fn missed(&self, handle: &str) -> Option<u32> {
            self.0.get(handle).map(|one| one.missed)
        }
    }

    #[test]
    fn a_handle_is_seen_in_any_form_by_its_prefix_never_a_longer_one() {
        let mut recent = Recent::new(8);
        recent.insert("h-1:edit:0123456789ab");
        recent.insert("h-2:unsend");
        recent.insert("h-30");
        assert!(recent.has_handle("h-1") && recent.has_handle("h-2") && recent.has_handle("h-30"));
        assert!(!recent.has_handle("h-3"), "h-30 is another message");
        assert!(!recent.has_handle("h-") && !recent.has_handle("h"));
    }

    #[test]
    fn each_awaited_message_keeps_its_own_clock_whatever_reads_the_others_cause() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let seen = Recent::new(8);
        let mut awaited = Awaited::default();
        assert_eq!(awaited.wait(t0), None);
        awaited.name("a".into(), t0);
        assert_eq!(awaited.wait(t0), Some(Duration::ZERO), "due at once when named");
        // A read that began before it was named is no miss of it.
        assert_eq!(awaited.after_read(&seen, t0 - Duration::from_millis(10)), 0);
        assert_eq!(awaited.missed("a"), Some(0));
        assert_eq!(awaited.after_read(&seen, t0), 0);
        assert_eq!(awaited.missed("a"), Some(1));
        assert_eq!(awaited.wait(t0), Some(AWAIT_FIRST));
        // A read woken by something else before a is due: no miss of a.
        assert_eq!(awaited.after_read(&seen, at(300)), 0);
        assert_eq!(awaited.missed("a"), Some(1));
        assert_eq!(awaited.wait(at(300)), Some(Duration::from_millis(700)));
        assert_eq!(awaited.after_read(&seen, at(1_000)), 0);
        assert_eq!(awaited.missed("a"), Some(2), "due again at 3 s");
        // b, named between: its reads at 1.5 and 2.5 s never count against a.
        awaited.name("b".into(), at(1_500));
        awaited.name("a".into(), at(1_500));
        assert_eq!(awaited.missed("a"), Some(2), "named again, its clock stands");
        assert_eq!(awaited.wait(at(1_500)), Some(Duration::ZERO), "b is due");
        for began in [1_500, 2_500] {
            assert_eq!(awaited.after_read(&seen, at(began)), 0);
        }
        assert_eq!((awaited.missed("a"), awaited.missed("b")), (Some(2), Some(2)));
        assert_eq!(awaited.after_read(&seen, at(3_000)), 0);
        assert_eq!((awaited.missed("a"), awaited.missed("b")), (Some(3), Some(2)), "a's third miss at 3 s, due at 7 s");
        assert_eq!(awaited.after_read(&seen, at(4_500)), 0);
        assert_eq!((awaited.missed("a"), awaited.missed("b")), (Some(3), Some(3)), "b's third, due at 8.5 s");
        // A burst of reads a second apart lets neither go before its time.
        for began in [5_000, 6_000] {
            assert_eq!(awaited.after_read(&seen, at(began)), 0);
        }
        assert_eq!(awaited.after_read(&seen, at(7_000)), 1, "a let go at 7 s, after 0, 1, 3 and 7 s");
        assert!(!awaited.contains("a") && awaited.missed("b") == Some(3));
        assert_eq!(awaited.wait(at(7_000)), Some(Duration::from_millis(1_500)));
        // Given as an edit (the listed row already edited): it was listed.
        let mut given = Recent::new(8);
        given.insert("b:edit:0123456789ab");
        assert_eq!(awaited.after_read(&given, at(7_500)), 0);
        assert!(awaited.is_empty());
    }

    #[test]
    fn only_a_message_that_came_in_is_awaited_and_other_changes_only_wake_the_read() {
        let plugin = Plugin::new(Arc::new(Mutex::new(std::io::stdout())));
        let event = |kind: &str, data: Value| SseEvent { id: None, event: None, data: json!({ "type": kind, "data": data }).to_string() };
        // An edit, an unsend, a created row: not awaited, so they never
        // hold the read to a second's backoff for a row it already gave.
        plugin.on_event(event("message.updated", json!({ "message_handle": "m-1", "is_edited": true, "content": "new words", "number": "+15550000001" })));
        plugin.on_event(event("message.updated", json!({ "message_handle": "m-2", "date_unsent": "2026-12-07T10:00:00Z" })));
        plugin.on_event(event("message.created", json!({ "message_handle": "m-3" })));
        assert!(locked(&plugin.awaited).is_empty(), "{:?}", locked(&plugin.awaited));
        // A bare row with no type: awaited when it reads as a new message,
        // not when it is an edit.
        plugin.on_event(SseEvent { id: None, event: None, data: json!({ "message_handle": "m-4", "content": "hi", "number": "+15550000001" }).to_string() });
        plugin.on_event(SseEvent { id: None, event: None, data: json!({ "message_handle": "m-5", "content": "hi!", "is_edited": true, "number": "+15550000001" }).to_string() });
        assert!(locked(&plugin.awaited).contains("m-4") && !locked(&plugin.awaited).contains("m-5"));
        // Named after the poll gave it as an edit: already seen.
        locked(&plugin.memory).seen.insert("m-6:edit:0123456789ab");
        plugin.on_event(event("message.received", json!({ "message_handle": "m-6" })));
        plugin.on_event(event("message.received", json!({ "message_handle": "m-7" })));
        assert!(!locked(&plugin.awaited).contains("m-6") && locked(&plugin.awaited).contains("m-7"));
        assert_eq!(locked(&plugin.awaited).len(), 2);
    }

    #[test]
    fn a_new_channels_floor_is_set_by_sendblues_clock_so_a_clock_ahead_misses_nothing() {
        let sendblue = 1_796_700_000_000;
        // This machine runs 30 s ahead; Sendblue answers at once, and its
        // first message after setup is dated a second after its own now.
        let ahead = sendblue + 30_000;
        let first = sendblue + 1_000;
        let floor = fresh_floor(ahead, 0, Some(sendblue));
        assert_eq!(floor, sendblue - SKEW_MS);
        assert!(first >= floor);
        assert!(first < ahead - SKEW_MS, "the old floor, this machine's now less 5 s, would have hidden it");
        // Behind: Sendblue's now still, so nothing from before setup.
        assert_eq!(fresh_floor(sendblue - 30_000, 0, Some(sendblue)), sendblue - SKEW_MS);
        // No clock said: a minute's slack, enough for 30 s ahead.
        let fallback = fresh_floor(ahead, 200, None);
        assert_eq!(fallback, ahead - FRESH_SLACK_MS);
        assert!(first >= fallback);
        // A date days off is not believed.
        assert_eq!(fresh_floor(ahead, 0, Some(sendblue - 3 * 24 * 3600 * 1000)), ahead - FRESH_SLACK_MS);
        assert_eq!(fresh_floor(ahead, 0, Some(ahead + CLOCK_TRUSTED_MS + 1)), ahead - FRESH_SLACK_MS);
        assert_eq!(fresh_floor(ahead, 0, Some(ahead - CLOCK_TRUSTED_MS)), ahead - CLOCK_TRUSTED_MS - SKEW_MS, "at the edge, still believed");
        // Nothing overflows, whatever the clocks say.
        assert_eq!(fresh_floor(0, 0, Some(i64::MIN)), -FRESH_SLACK_MS);
        assert_eq!(fresh_floor(i64::MIN, 0, Some(i64::MAX)), i64::MIN);
        assert!(!believed(i64::MIN, i64::MAX) && believed(i64::MAX, i64::MAX));
    }

    #[test]
    fn a_slow_answer_never_puts_the_floor_after_setup() {
        let setup = 1_796_700_000_000;
        // The clocks agree; Sendblue stamps its Date as it answers, 15 s
        // after it was asked. Its first message after setup is a second in.
        let answered = setup + 15_000;
        let said = Some(answered);
        let first = setup + 1_000;
        let floor = fresh_floor(setup, 15_000, said);
        assert_eq!(floor, setup - SKEW_MS, "the Date, taken back to when it was asked");
        assert!(first >= floor);
        assert!(first < answered - SKEW_MS, "the Date as it came, less 5 s, would have hidden it");
        // Slow, and this machine 30 s ahead: still under Sendblue's setup.
        let sendblue_setup = setup - 30_000;
        let floor = fresh_floor(setup, 12_000, Some(sendblue_setup + 12_000));
        assert_eq!(floor, sendblue_setup - SKEW_MS);
        assert!(sendblue_setup + 1_000 >= floor);
        // A Date stamped as soon as it was asked, the answer slow after:
        // lower still, never higher.
        assert_eq!(fresh_floor(setup, 15_000, Some(setup)), setup - 15_000 - SKEW_MS);
        // A time taken below nothing takes nothing back; one past any
        // clock never overflows.
        assert_eq!(fresh_floor(setup, -1_000, Some(setup)), setup - SKEW_MS);
        assert!(fresh_floor(setup, i64::MAX, Some(setup)) < setup - SKEW_MS);
        assert_eq!(fresh_floor(i64::MIN, i64::MAX, Some(i64::MIN)), i64::MIN);
    }

    /// The time the clock check took is the monotonic clock's: the wall
    /// clock stepping back while it is out (which made a wall-clock `took`
    /// 0, and the floor up to the whole answer later) changes nothing.
    #[test]
    fn the_clock_checks_time_is_taken_by_the_monotonic_clock() {
        let started = Instant::now();
        let answered = started + Duration::from_millis(15_000);
        assert_eq!(elapsed_ms(started, answered), 15_000);
        assert_eq!(elapsed_ms(answered, started), 0, "never below nothing");
        assert_eq!(elapsed_ms(started, started), 0);
        // A slow check whose wall clock stepped back 10 s meanwhile: the
        // floor is still the Date taken back by the full 15 s.
        let setup: i64 = 1_796_700_000_000;
        let wall_after = setup - 10_000;
        assert_eq!(wall_after.saturating_sub(setup).max(0), 0, "the wall clock would have said it took no time");
        assert_eq!(fresh_floor(setup, elapsed_ms(started, answered), Some(setup + 15_000)), setup - SKEW_MS);
        // The time taken is the longer of the two clocks': a wall clock
        // stepped back 10 s takes nothing off the monotonic 15 s...
        assert_eq!(took_ms(started, answered, setup, wall_after), 15_000);
        // ...and a Mac asleep 5 minutes in the check (the monotonic clock
        // saw 1 s) is taken back by the whole of it, the wall clock's.
        let woke = started + Duration::from_millis(1_000);
        assert_eq!(took_ms(started, woke, setup, setup + 300_000), 300_000);
        assert_eq!(fresh_floor(setup, took_ms(started, woke, setup, setup + 300_000), Some(setup + 300_000)), setup - SKEW_MS);
        assert_eq!(took_ms(started, started, i64::MIN, i64::MAX), i64::MAX, "never overflows");
        // And it measures for real.
        let started = Instant::now();
        let asked = now_ms();
        std::thread::sleep(Duration::from_millis(20));
        let took = took_ms(started, Instant::now(), asked, now_ms());
        assert!((20..10_000).contains(&took), "{took}");
    }

    /// A read from `since` starts the overlap before it, never under the
    /// floor. A backfill is floored only for a hub that first heard the
    /// line after the cursor was made (its `since` is its last message in
    /// less a minute); one from older history (a lost cursor) is read
    /// whole, as is one with no cursor yet or one from before `made`.
    #[test]
    fn a_backfill_is_floored_only_for_a_hub_that_first_heard_the_line_after_setup() {
        let setup = 1_796_700_000_000;
        let floor = setup - SKEW_MS;
        assert_eq!(read_from(setup - 600_000, Some(floor)), floor);
        assert_eq!(read_from(setup + 30_000, Some(floor)), floor);
        assert_eq!(read_from(setup + 600_000, Some(floor)), setup + 600_000 - OVERLAP_MS);
        assert_eq!(read_from(setup, None), setup - OVERLAP_MS);
        assert_eq!(read_from(i64::MIN, None), i64::MIN);

        let (made, floor) = (Some(setup), Some(floor));
        // The first message a second after setup; the hub asks from its
        // `last_in` less a minute: floored, nothing from before setup.
        let since = setup + 1_000 - HUB_LOOK_BACK_MS;
        assert_eq!(backfill_floor(since, made, floor), floor);
        assert_eq!(read_from(since, backfill_floor(since, made, floor)), setup - SKEW_MS);
        // A `last_in` up to 5 s before setup by this clock (a clock step):
        // still the new channel's.
        assert_eq!(backfill_floor(setup - SKEW_MS - HUB_LOOK_BACK_MS, made, floor), floor);
        // Later, well past the floor: floored, but the overlap is above it.
        assert_eq!(backfill_floor(setup + 600_000, made, floor), floor);
        // A hub that heard the line before this cursor was made (it lost
        // its `inbound.json`): the whole overlap, the gap given.
        let older = setup - 600_000 - HUB_LOOK_BACK_MS;
        assert_eq!(backfill_floor(older, made, floor), None);
        assert_eq!(read_from(older, backfill_floor(older, made, floor)), older - OVERLAP_MS);
        assert_eq!(backfill_floor(setup - SKEW_MS - HUB_LOOK_BACK_MS - 1, made, floor), None);
        // No cursor yet, or one from before `made` was kept: as ever.
        assert_eq!(backfill_floor(since, None, None), None, "the clock check still out");
        assert_eq!(backfill_floor(since, None, floor), None, "a cursor from before `made`");
        assert_eq!(backfill_floor(since, made, None), None);
        assert_eq!(backfill_floor(i64::MIN, Some(i64::MIN), floor), floor, "nothing overflows");
        assert_eq!(backfill_floor(i64::MAX, Some(i64::MAX), floor), floor);
    }

    #[test]
    fn sendblues_date_header_is_read_to_the_second() {
        assert_eq!(http_date("Tue, 08 Dec 2026 10:00:07 GMT"), millis("2026-12-08T10:00:07Z"));
        assert_eq!(http_date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(http_date("  Tue,  08 dec 2026 10:00:07 UTC "), millis("2026-12-08T10:00:07Z"));
        assert_eq!(http_date("Fri, 31 Dec 9999 23:59:59 GMT"), millis("9999-12-31T23:59:59Z"));
        for bad in ["", "Tue, 08 Dec 10000 10:00:07 GMT", "Tue, 08 Dec 1234567890 10:00:07 GMT", "Tue, 08 Dec 1969 10:00:07 GMT", "Tue, 08 Dec 2026 10:00:07", "Tue, 08 Dec 2026 10:00:07 +0400", "Tue, 08 Foo 2026 10:00:07 GMT", "Tue, 32 Dec 2026 10:00:07 GMT", "Tue, 08 Dec 2026 10:00 GMT", "Tue, 08 Dec 2026 10:00:07 GMT extra"] {
            assert_eq!(http_date(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn only_a_header_value_is_sent_as_the_last_event_id() {
        assert!(header_safe("evt_01JABC-12:3"));
        for bad in ["", "a\r\nx-injected: 1", "tab\there", "é", &"x".repeat(1025)] {
            assert!(!header_safe(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_message_event_only_wakes_the_read_while_typing_and_statuses_are_taken_from_the_stream() {
        let plugin = Plugin::new(Arc::new(Mutex::new(std::io::stdout())));
        let event = |kind: &str, data: Value| SseEvent { id: Some("e-1".into()), event: None, data: json!({ "id": "e-1", "type": kind, "data": data }).to_string() };
        // Minimal data: no group, no file, no service. Never taken as it is.
        plugin.on_event(event("message.received", json!({ "message_handle": "m-1", "content": "hi", "number": "+15550000001" })));
        assert!(!locked(&plugin.memory).seen.contains("m-1"), "the read gives it, not the event");
        assert!(locked(&plugin.awaited).contains("m-1"));
        assert_eq!(locked(&plugin.inbound).last_event_id.as_deref(), Some("e-1"));
        // Our own send's status, and typing, from the stream.
        plugin.on_event(event("message.updated", json!({ "message_handle": "out-1", "is_outbound": true, "status": "DELIVERED", "number": "+15550000001" })));
        plugin.on_event(event("typing.changed", json!({ "number": "+15550000001", "is_typing": true })));
        assert_eq!(locked(&plugin.awaited).len(), 1, "neither is awaited from a read");
        // Heartbeats in any form: nothing awaited.
        for data in [r#"{"type":"heartbeat"}"#, "{}", "ping", r#"{"type":"line.assigned","data":{"message_handle":"x"}}"#] {
            plugin.on_event(SseEvent { id: None, event: None, data: data.into() });
        }
        assert_eq!(locked(&plugin.awaited).len(), 1);
        // Another line of the account: not ours to read for.
        *locked(&plugin.config) = Arc::new(Config { line: Some("+15550000002".into()), ..Config::default() });
        plugin.on_event(event("message.received", json!({ "message_handle": "m-2", "content": "hi", "number": "+15550000001", "sendblue_number": "+15550000009" })));
        assert!(!locked(&plugin.awaited).contains("m-2"));
    }

    #[test]
    fn waits_spread_by_at_most_a_quarter() {
        for _ in 0..50 {
            let wait = jittered(Duration::from_millis(1000));
            assert!(wait >= Duration::from_millis(1000) && wait <= Duration::from_millis(1250), "{wait:?}");
        }
        assert_eq!(jittered(Duration::from_millis(2)), Duration::from_millis(2));
    }

    #[test]
    fn a_message_is_taken_once_whichever_way_it_comes_handle_or_none() {
        let plugin = Plugin::new(Arc::new(Mutex::new(std::io::stdout())));
        let row = json!({ "content": "once", "number": "+15550000001", "message_handle": "h-1", "sendblue_number": "+15550000002" });
        let stream = json!({ "id": "evt-1", "type": "message.received", "data": row.clone() });
        let read_it = |body: &Value| read(body, Some("+15550000002"), &|_| false);
        assert!(plugin.take(read_it(&stream)).is_some(), "first by the stream");
        assert!(plugin.take(read_it(&row)).is_none(), "then by the poll: a repeat");
        // With no handle: known by who, when and what.
        let anonymous = json!({ "content": "no handle", "number": "+15550000001", "date_sent": "2026-12-07T10:00:00.000Z" });
        assert!(plugin.take(read_it(&anonymous)).is_some());
        assert!(plugin.take(read_it(&anonymous)).is_none());
        let other = json!({ "content": "another", "number": "+15550000001", "date_sent": "2026-12-07T10:00:00.000Z" });
        assert!(plugin.take(read_it(&other)).is_some());
    }

    #[test]
    fn refusals_say_what_they_are() {
        let none = HeaderMap::new();
        assert!(refusal(200, &none, &json!({ "status": "QUEUED", "message_handle": "h" })).is_none());
        assert_eq!(refusal(401, &none, &json!({})).unwrap().code, code::AUTH_FAILED);
        let mut retry = HeaderMap::new();
        retry.insert("retry-after", "3".parse().unwrap());
        let limited = refusal(429, &retry, &json!({})).unwrap();
        assert_eq!((limited.code, limited.data), (code::RATE_LIMITED, Some(json!({ "retry_after_ms": 3000 }))));
        let declined = refusal(400, &none, &json!({ "status": "DECLINED", "error_key": "4009", "error_message": "new contact limit" })).unwrap();
        assert!(declined.code == code::PROVIDER && declined.message.contains("permanent") && declined.message.contains("new contact limit"));
        assert_eq!(refusal(400, &none, &json!({ "error": "opted_out" })).unwrap().code, code::UNREACHABLE);
        assert!(refusal(200, &none, &json!({ "status": "ERROR", "error_message": "bad number" })).unwrap().message.contains("bad number"));
        // A 403 for the plan is a plan refusal; a 403 for the key is not.
        let planned = refusal(403, &none, &json!({ "error_message": "Group creation is not available on your plan" })).unwrap();
        assert_eq!(planned.code, code::REFUSED, "{planned:?}");
        assert!(planned.message.contains("not available on your plan"), "{}", planned.message);
        assert_eq!(refusal(403, &none, &json!({ "message": "Invalid API key" })).unwrap().code, code::AUTH_FAILED);
        assert_eq!(refusal(422, &none, &json!({ "error_message": "Upgrade to Blue Ocean to use this feature" })).unwrap().code, code::REFUSED);
        // Loose words alone are not about the plan.
        assert!(!plan_restricted("message to blue ocean cafe failed"));
        assert!(!plan_restricted("please upgrade to the latest app"));
        assert!(plan_restricted("upgrade to blue ocean for this feature"));
    }

    #[test]
    fn only_a_refusal_of_the_thread_itself_sends_it_again_unthreaded() {
        assert!(thread_unsupported(&json!({ "status": "ERROR", "error_message": "threaded replies are not supported over SMS" })));
        assert!(thread_unsupported(&json!({ "status": "ERROR", "message": "inline replies are not supported on this line" })));
        assert!(thread_unsupported(&json!({ "error_message": "reply_to is unsupported for this conversation" })));
        for not_the_thread in [
            json!({ "status": "ERROR", "error_message": "The message to reply to was not found" }),
            json!({ "status": "ERROR", "message": "You must specify a valid `from_number` in the request body." }),
            json!({ "status": "ERROR", "error_message": "bad request" }),
            json!({}),
        ] {
            assert!(!thread_unsupported(&not_the_thread), "{not_the_thread}");
        }
    }

    #[test]
    fn a_refusal_says_sendblues_words_before_its_key() {
        let none = HeaderMap::new();
        let unsupported = refusal(422, &none, &json!({ "status": "ERROR", "message": "unsupported_on_this_line", "detail": "Read receipts are not supported on this line." })).unwrap();
        assert!(unsupported.message.contains("Read receipts are not supported on this line."), "{}", unsupported.message);
        let away = refusal(503, &none, &json!({ "status": "ERROR", "message": "worker_unavailable", "detail": "The line is not currently connected." })).unwrap();
        assert!(away.message.contains("not currently connected"), "{}", away.message);
        // Taken: a mark-read's and a typing's 200s are no refusal.
        assert!(refusal(200, &none, &json!({ "status": "OK", "message": "Mark read request sent", "number": "+15550000001" })).is_none());
        assert!(refusal(200, &none, &json!({ "status": "QUEUED", "status_code": 200, "error_message": null, "number": "+15550000001" })).is_none());
    }

    /// Over SMS, typing, a read receipt and a tapback are refused before
    /// anything is asked of Sendblue; without a line, a read receipt and a
    /// tapback are too, as Sendblue needs `from_number` for both.
    #[test]
    fn what_sms_cannot_show_and_what_needs_a_line_is_refused_before_sendblue_is_asked() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let plugin = Plugin::new(Arc::new(Mutex::new(std::io::stdout())));
        // Nothing listens there: a call that went out would fail as a provider error.
        let nowhere = Config { base: "http://127.0.0.1:9".into(), line: Some("+15550000002".into()), ..Config::default() };
        *locked(&plugin.config) = Arc::new(nowhere.clone());
        let to = |parts: Vec<Part>| Send::to(Target { kind: Address::Phone, address: "+15550000001".into() }, parts);
        let reaction = || Part { to: Some("m-1".into()), emoji: Some("❤️".into()), ..Part::of(PartKind::Reaction) };
        locked(&plugin.memory).travelled("+15550000001".into(), Transport::Basic);
        for part in [Part::of(PartKind::Typing), Part::of(PartKind::ReadReceipt), reaction()] {
            let kind = part.kind;
            let refused = runtime.block_on(plugin.send(to(vec![part]))).unwrap_err();
            assert_eq!(refused.code, code::NOT_SUPPORTED, "{kind:?}: {}", refused.message);
            assert!(refused.message.contains("SMS"), "{}", refused.message);
        }
        // iMessage again, with no line named: refused, not sent to be refused.
        locked(&plugin.memory).travelled("+15550000001".into(), Transport::Rich);
        *locked(&plugin.config) = Arc::new(Config { line: None, ..nowhere });
        for part in [Part::of(PartKind::ReadReceipt), reaction()] {
            let kind = part.kind;
            let refused = runtime.block_on(plugin.send(to(vec![part]))).unwrap_err();
            assert_eq!(refused.code, code::REFUSED, "{kind:?}: {}", refused.message);
            assert!(refused.message.contains("from_number"), "{}", refused.message);
        }
    }

    #[test]
    fn lines_alone_never_restrict_what_they_cannot_tell() {
        let api = pill_proto::tier::source::API;
        let outbound = tier_of(None, Some(LineKind::DedicatedOutbound));
        assert_eq!(outbound.id, "paid");
        assert!(outbound.unavailable.is_empty(), "Blue Ocean and Enterprise lines look the same: {outbound:?}");
        assert!(outbound.available.contains(&"proactive_outbound".to_owned()));
        // A line that says it never writes first says only that.
        let inbound = tier_of(None, Some(LineKind::DedicatedInbound));
        assert_eq!(inbound.unavailable.iter().map(|r| r.feature.as_str()).collect::<Vec<_>>(), ["proactive_outbound"], "{inbound:?}");
        assert!(!inbound.available.contains(&"proactive_outbound".to_owned()));
        // A dedicated line that says nothing of outbound claims neither way.
        let dedicated = tier_of(None, Some(LineKind::Dedicated));
        assert!(dedicated.unavailable.is_empty(), "{dedicated:?}");
        assert!(!dedicated.available.contains(&"proactive_outbound".to_owned()), "{dedicated:?}");
        assert_eq!(tier_of(None, Some(LineKind::Shared)).id, "free");
        // A plan named but not known is pending, never guessed from lines.
        let unknown = tier_of(Some(("premium", api)), Some(LineKind::DedicatedInbound));
        assert!(unknown.is_unknown() && unknown.id == "unknown" && unknown.unavailable.is_empty(), "{unknown:?}");
        assert_eq!(tier_of(Some(("Blue Ocean", api)), Some(LineKind::Shared)).id, "blue_ocean");
        assert_eq!(tier_of(None, None).id, "unknown");
    }

    fn keys(tier: &PluginTier) -> (Vec<&str>, Vec<&str>) {
        (tier.available.iter().map(String::as_str).collect(), tier.unavailable.iter().map(|r| r.feature.as_str()).collect())
    }

    #[test]
    fn the_ai_agent_plan_is_known_by_its_api_slug_and_never_writes_first() {
        let api = pill_proto::tier::source::API;
        for slug in ["inbound_only", "inbound-only", "Inbound Only", "INBOUND_ONLY", "ai_agent"] {
            let tier = named_tier(slug, api).unwrap_or_else(|| panic!("{slug} is not known"));
            assert_eq!((tier.id.as_str(), tier.label.as_str()), ("ai_agent", "AI Agent (dedicated)"), "{slug}");
            assert_eq!(
                keys(&tier),
                (vec!["direct_dm", "dedicated_line", "group_reply", "media", "voice_note", "reaction", "reply_to", "typing", "read_receipt"], vec!["proactive_outbound", "group_create"]),
                "{slug}"
            );
            assert_eq!(tier.restriction("proactive_outbound").unwrap().reason, "AI Agent plan only replies to contacts who messaged your line first");
            assert_eq!(tier.restriction("group_create").unwrap().reason, "Requires Sendblue Blue Ocean or Enterprise plan");
        }
        assert_eq!(tier_of(Some(("inbound_only", api)), None).id, "ai_agent", "never pending");
    }

    #[test]
    fn each_plan_says_what_it_can_and_cannot_and_none_says_webhooks() {
        let api = pill_proto::tier::source::API;
        let free = named_tier("free", api).unwrap();
        assert_eq!(
            keys(&free),
            (
                vec!["direct_dm", "verified_contacts", "media", "voice_note", "reaction", "reply_to", "typing", "read_receipt"],
                vec!["proactive_outbound", "group_reply", "group_create", "dedicated_line"]
            )
        );
        assert_eq!(free.restriction("group_reply").unwrap().reason, "Group messaging is not available on Sendblue's Free plan");
        assert_eq!(free.restriction("group_create").unwrap().reason, "Group messaging requires a paid Sendblue plan (Blue Ocean for outbound group creation)");
        assert_eq!(free.restriction("proactive_outbound").unwrap().label, "Proactive outbound messages");
        let paid = named_tier("pro", api).unwrap();
        assert_eq!(
            keys(&paid),
            (vec!["direct_dm", "dedicated_line", "proactive_outbound", "group_reply", "media", "voice_note", "reaction", "reply_to", "typing", "read_receipt"], vec!["group_create"])
        );
        for full in [named_tier("Blue Ocean", api).unwrap(), named_tier("enterprise", api).unwrap()] {
            assert_eq!(
                keys(&full),
                (
                    vec!["direct_dm", "dedicated_line", "proactive_outbound", "group_reply", "group_create", "media", "voice_note", "reaction", "reply_to", "typing", "read_receipt"],
                    vec![]
                )
            );
        }
        assert_eq!(keys(&pending_tier()), (vec!["direct_dm"], vec![]));
        assert_eq!(pending_tier().label, "Plan pending detection");
        let lined = [LineKind::Shared, LineKind::Dedicated, LineKind::DedicatedInbound, LineKind::DedicatedOutbound].map(|lines| tier_of(None, Some(lines)));
        for tier in [free, paid, named_tier("ai_agent", api).unwrap(), named_tier("blue_ocean", api).unwrap(), pending_tier()].iter().chain(&lined) {
            assert!(!tier.available.iter().any(|key| key == "webhooks"), "{tier:?}");
            assert!(!tier.unavailable.iter().any(|r| r.feature == "webhooks"), "{tier:?}");
        }
        // Lines never say a dedicated line lacks group_create.
        for tier in &lined[1..] {
            assert!(tier.restriction("group_create").is_none(), "{tier:?}");
        }
    }

    #[test]
    fn a_line_that_says_nothing_of_outbound_is_dedicated_without_a_guess() {
        assert_eq!(lines_in(&json!({ "data": [{ "shared": false }] }), None), Some(LineKind::Dedicated));
        assert_eq!(lines_in(&json!({ "data": [{ "shared": false, "outbound_enabled": false }] }), None), Some(LineKind::DedicatedInbound));
        assert_eq!(lines_in(&json!({ "data": [{ "shared": false, "outbound_enabled": "true" }, { "shared": false }] }), None), Some(LineKind::DedicatedOutbound));
        assert_eq!(lines_in(&json!({ "data": [{ "shared": false, "outbound_enabled": false }, { "is_dedicated": true }] }), None), Some(LineKind::Dedicated));
        assert_eq!(lines_in(&json!({ "lines": [{ "type": "shared" }] }), None), Some(LineKind::Shared));
    }

    #[test]
    fn the_free_plans_refusals_say_the_plan_never_a_bad_key() {
        let none = HeaderMap::new();
        let feature = |fail: &Fail| fail.data.as_ref().and_then(|data| data["feature"].as_str()).map(str::to_owned);
        // A contact who has not texted the shared line first.
        let unverified = refusal(403, &none, &json!({ "status": "ERROR", "error_message": "Contact is not verified. The contact must text your line first." })).unwrap();
        assert_eq!(unverified.code, code::REFUSED, "{unverified:?}");
        assert!(unverified.message.contains("not texted this line first"), "{}", unverified.message);
        assert_eq!(feature(&unverified).as_deref(), Some("proactive_outbound"));
        let at_400 = refusal(400, &none, &json!({ "status": "ERROR", "error_message": "This contact hasn't messaged first" })).unwrap();
        assert_eq!((at_400.code, feature(&at_400).as_deref()), (code::REFUSED, Some("proactive_outbound")));
        // A group on a plan without groups.
        let group = refusal(403, &none, &json!({ "status": "ERROR", "error_message": "Group messaging is not available for shared lines" })).unwrap();
        assert_eq!((group.code, feature(&group).as_deref()), (code::REFUSED, Some("group_reply")), "{group:?}");
        // What the line cannot do is not supported, said in Sendblue's words.
        let line = refusal(422, &none, &json!({ "status": "ERROR", "message": "unsupported_on_this_line", "detail": "Typing indicators are not supported on this line." })).unwrap();
        assert_eq!(line.code, code::NOT_SUPPORTED, "{line:?}");
        assert!(line.message.contains("Typing indicators are not supported on this line."), "{}", line.message);
        let bare = refusal(422, &none, &json!({ "message": "unsupported_on_this_line" })).unwrap();
        assert_eq!(bare.code, code::NOT_SUPPORTED);
        // Still a bad key: nothing about the plan or a contact.
        assert_eq!(refusal(403, &none, &json!({ "message": "Forbidden" })).unwrap().code, code::AUTH_FAILED);
        assert_eq!(refusal(403, &none, &json!({ "message": "API key not verified" })).unwrap().code, code::AUTH_FAILED);
        assert_eq!(refusal(401, &none, &json!({ "message": "Contact is not verified" })).unwrap().code, code::AUTH_FAILED);
        // A thread refused on the line is still sent again unthreaded.
        let inline = json!({ "status": "ERROR", "message": "inline replies are not supported on this line" });
        assert_eq!(refusal(400, &none, &inline).unwrap().code, code::NOT_SUPPORTED);
        assert!(thread_unsupported(&inline));
    }

    #[test]
    fn a_plan_refusal_is_said_with_the_plans_own_reason() {
        let api = pill_proto::tier::source::API;
        let free = free_tier(api);
        let unverified = Fail { code: code::REFUSED, message: "Sendblue refused it".into(), data: Some(json!({ "feature": "proactive_outbound" })) };
        let said = on_plan(unverified, &free);
        assert!(said.message.contains("Free (shared line) plan: Contacts must text your line first"), "{}", said.message);
        let said = on_plan(about_group(fail(code::REFUSED, "Sendblue's plan does not allow it: Forbidden"), 400, &json!({}), &free), &free);
        assert!(said.message.contains("Group messaging is not available on Sendblue's Free plan"), "{}", said.message);
        // A bare 403 to a group is the Free plan's, never a bad key; with a
        // word of the key, or on a plan with groups, it is the key's.
        let bare = about_group(fail(code::AUTH_FAILED, "Sendblue refused the key"), 403, &json!({ "message": "Forbidden" }), &free);
        assert_eq!((bare.code, bare.data.clone()), (code::REFUSED, Some(json!({ "feature": "group_reply" }))), "{bare:?}");
        let key = about_group(fail(code::AUTH_FAILED, "Sendblue refused the key"), 403, &json!({ "message": "Invalid API key" }), &free);
        assert_eq!(key.code, code::AUTH_FAILED);
        let paid = about_group(fail(code::AUTH_FAILED, "Sendblue refused the key"), 403, &json!({ "message": "Forbidden" }), &named_tier("pro", api).unwrap());
        assert_eq!(paid.code, code::AUTH_FAILED);
        // What the line cannot do, for no plan's reason, is Sendblue's words alone.
        assert_eq!(on_plan(fail(code::NOT_SUPPORTED, "Sendblue does not support it on this line: x"), &free).message, "Sendblue does not support it on this line: x");
        // Not for the plan: as it was.
        let provider = on_plan(fail(code::PROVIDER, "Sendblue answered 400: bad"), &free);
        assert_eq!(provider.message, "Sendblue answered 400: bad");
        // A plan not known yet names none.
        let pending = on_plan(fail(code::NOT_SUPPORTED, "no"), &pending_tier());
        assert_eq!(pending.message, "no");
        let agent = on_plan(Fail { code: code::REFUSED, message: "x".into(), data: Some(json!({ "feature": "proactive_outbound" })) }, &named_tier("inbound_only", api).unwrap());
        assert!(agent.message.ends_with("(this line is on the AI Agent (dedicated) plan: AI Agent plan only replies to contacts who messaged your line first)"), "{}", agent.message);
    }

    #[test]
    fn a_voice_memo_served_as_bytes_is_still_a_voice_note() {
        assert_eq!(kind_of(Some("application/octet-stream"), "Audio Message.caf"), PartKind::VoiceNote);
        assert_eq!(kind_of(Some("audio/caf"), "x"), PartKind::VoiceNote);
        assert_eq!(kind_of(Some("application/octet-stream"), "blob"), PartKind::File);
        let parts = media(&json!({ "media_url": "https://storage.googleapis.com/x/Audio%20Message.caf", "media_type": "application/octet-stream" }), 1);
        assert_eq!((parts[0].kind, parts[0].mime.as_deref()), (PartKind::VoiceNote, Some("audio/x-caf")));
        // Sent as a .caf, whatever name of the type it came with.
        assert_eq!(extension_of_mime(Some("audio/caf")), Some("caf"));
        assert_eq!(mime_of_name("memo.caf"), Some("audio/x-caf"));
    }

    type Answer = fn(&str, &str, &Value) -> (u16, String);

    /// A Sendblue stand-in on a local port: every request's method and path
    /// are kept (and, as `posted`, each JSON body), and each is answered by
    /// `answer`, which sees the body too.
    fn fake_sendblue(answer: Answer) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let kept = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let kept = kept.clone();
                std::thread::spawn(move || {
                    use std::io::{BufRead as _, Read as _, Write as _};
                    let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() {
                        return;
                    }
                    let mut words = line.split_whitespace();
                    let (method, path) = (words.next().unwrap_or_default().to_owned(), words.next().unwrap_or_default().to_owned());
                    let mut length = 0usize;
                    loop {
                        let mut header = String::new();
                        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
                            break;
                        }
                        if let Some((name, value)) = header.split_once(':') {
                            if name.trim().eq_ignore_ascii_case("content-length") {
                                length = value.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    let mut body = vec![0; length];
                    let _ = reader.read_exact(&mut body);
                    locked(&kept).push(format!("{method} {path}"));
                    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    if !body.is_null() {
                        locked(&kept).push(format!("posted {body}"));
                    }
                    let (status, said) = answer(&method, &path, &body);
                    let head = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", said.len());
                    let _ = stream.write_all(format!("{head}{said}").as_bytes());
                });
            }
        });
        (base, asked)
    }

    fn plugin_at(base: &str) -> Plugin {
        let plugin = Plugin::new(Arc::new(Mutex::new(std::io::stdout())));
        *locked(&plugin.config) =
            Arc::new(Config { base: base.to_owned(), key_id: "id".into(), secret: "secret".into(), line: Some("+15550000002".into()), wait: Duration::from_secs(5), ..Config::default() });
        plugin
    }

    #[test]
    fn health_asks_the_message_history_never_a_webhook_and_says_what_it_heard() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, asked) = fake_sendblue(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, r#"{"data":[]}"#.into()),
            "/api/accounts/limits" => (200, r#"{"plan":"inbound_only"}"#.into()),
            _ => (404, r#"{"message":"no such path"}"#.into()),
        });
        let plugin = plugin_at(&base);
        let health = runtime.block_on(plugin.health());
        assert_eq!(health["state"], "ok", "{health}");
        assert_eq!(health["tier"]["id"], "ai_agent", "{health}");
        assert!(!health["tier"]["available"].as_array().unwrap().iter().any(|key| key == "webhooks"), "{health}");
        let asked = locked(&asked).clone();
        assert!(asked.contains(&"GET /api/v2/messages?limit=1".to_owned()), "{asked:?}");
        assert!(!asked.iter().any(|request| request.contains("webhook")), "{asked:?}");
        // The clock check asks the same, never a webhook endpoint.
        let (base, asked) = fake_sendblue(|_, _, _| (200, r#"{"data":[]}"#.into()));
        let config = Config { base, ..Config::default() };
        runtime.block_on(sendblue_now(&config));
        assert_eq!(*locked(&asked), ["GET /api/v2/messages?limit=1"]);

        for (answer, state, reason) in [
            ((|_: &str, _: &str, _: &Value| (401, r#"{"message":"Unauthorized"}"#.to_owned())) as Answer, "needs_setup", "refused the key"),
            ((|_: &str, _: &str, _: &Value| (403, r#"{"message":"Forbidden"}"#.to_owned())) as Answer, "needs_setup", "refused the key"),
            ((|_: &str, _: &str, _: &Value| (429, r#"{"message":"Too many requests"}"#.to_owned())) as Answer, "failing", "slow down"),
            ((|_: &str, _: &str, _: &Value| (500, r#"{"message":"boom"}"#.to_owned())) as Answer, "failing", "answered with an error"),
        ] {
            let (base, _) = fake_sendblue(answer);
            let health = runtime.block_on(plugin_at(&base).health());
            assert_eq!(health["state"], state, "{health}");
            let said = health["reason"].as_str().unwrap();
            assert!(said.contains(reason), "{health}");
            // Plain words: Sendblue's status and own words are the detail's.
            assert!(!said.chars().any(|c| c.is_ascii_digit()) && !said.contains("Unauthorized") && !said.contains("boom"), "{health}");
            assert!(health["detail"].as_str().unwrap().contains("Sendblue answered"), "{health}");
            assert!(health.get("tier").is_none(), "{health}");
        }
        // Nothing listens: failing, in the network's words.
        let health = runtime.block_on(plugin_at("http://127.0.0.1:9").health());
        assert_eq!(health["state"], "failing", "{health}");
    }

    #[test]
    fn typing_and_read_receipts_refused_on_the_free_plan_say_why() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, _) = fake_sendblue(|_, path, _| match path {
            "/api/send-typing-indicator" => (403, r#"{"status":"ERROR","error_message":"Contact is not verified: they must text your line first"}"#.into()),
            "/api/mark-read" => (422, r#"{"status":"ERROR","message":"unsupported_on_this_line","detail":"Read receipts are not supported on this line."}"#.into()),
            _ => (404, "{}".into()),
        });
        let plugin = plugin_at(&base);
        locked(&plugin.memory).lines = Some(LineKind::Shared);
        let to = |part: Part| Send::to(Target { kind: Address::Phone, address: "+15550000001".into() }, vec![part]);
        let typing = runtime.block_on(plugin.send(to(Part::of(PartKind::Typing)))).unwrap_err();
        assert_eq!(typing.code, code::REFUSED, "{typing:?}");
        assert!(typing.message.contains("Free (shared line) plan: Contacts must text your line first"), "{}", typing.message);
        let read = runtime.block_on(plugin.send(to(Part::of(PartKind::ReadReceipt)))).unwrap_err();
        assert_eq!(read.code, code::NOT_SUPPORTED, "{read:?}");
        assert!(read.message.contains("Read receipts are not supported on this line.") && !read.message.contains("plan"), "{}", read.message);
    }

    #[test]
    fn a_free_plans_group_and_unverified_refusals_are_said_plainly() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, asked) = fake_sendblue(|_, path, _| match path {
            "/api/send-group-message" => (403, r#"{"status":"ERROR","error_message":"Forbidden for this account"}"#.into()),
            "/api/send-message" => (403, r#"{"status":"ERROR","error_message":"Contact is not verified"}"#.into()),
            _ => (404, "{}".into()),
        });
        let plugin = plugin_at(&base);
        locked(&plugin.memory).named_plan = Some(("free".into(), pill_proto::tier::source::API));
        let group = Send::to(Target { kind: Address::GroupId, address: "group:g-1".into() }, vec![Part::text("hi all")]);
        // On the Free plan a bare 403 to a group is the plan's, never a bad key.
        let refused = runtime.block_on(plugin.send(group)).unwrap_err();
        assert_eq!(refused.code, code::REFUSED, "{refused:?}");
        assert!(refused.message.contains("Forbidden for this account") && refused.message.contains("Group messaging is not available on Sendblue's Free plan"), "{}", refused.message);
        // Asked of Sendblue, never held back here.
        assert!(locked(&asked).contains(&"POST /api/send-group-message".to_owned()));
        let direct = Send::to(Target { kind: Address::Phone, address: "+15550000001".into() }, vec![Part::text("hi")]);
        let refused = runtime.block_on(plugin.send(direct)).unwrap_err();
        assert_eq!(refused.code, code::REFUSED, "{refused:?}");
        assert!(refused.message.contains("not texted this line first") && refused.message.contains("Contacts must text your line first to verify on the Free plan"), "{}", refused.message);

        let (base, _) = fake_sendblue(|_, _, _| (400, r#"{"status":"ERROR","error_message":"Group messaging is not supported on shared lines"}"#.into()));
        let plugin = plugin_at(&base);
        locked(&plugin.memory).lines = Some(LineKind::Shared);
        let group = Send::to(Target { kind: Address::GroupId, address: "group:g-2".into() }, vec![Part::text("hi all")]);
        let refused = runtime.block_on(plugin.send(group)).unwrap_err();
        assert_eq!(refused.code, code::REFUSED, "{refused:?}");
        assert!(refused.message.contains("Group messaging is not available on Sendblue's Free plan"), "{}", refused.message);
    }

    /// Sendblue's documented Free-plan answer to a contact who has not texted
    /// the line first, word for word, through each way it comes back.
    #[test]
    fn sendblues_documented_unverified_contact_403_is_the_free_plans_refusal() {
        const DOCUMENTED: &str = r#"{"status":"ERROR","message":"Contact has not been verified for this account"}"#;
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, asked) = fake_sendblue(|_, path, _| match path {
            "/api/mark-read" | "/api/send-message" => (403, DOCUMENTED.into()),
            _ => (404, "{}".into()),
        });
        let plugin = plugin_at(&base);
        locked(&plugin.memory).lines = Some(LineKind::Shared);
        let to = |part: Part| Send::to(Target { kind: Address::Phone, address: "+15550000001".into() }, vec![part]);
        for (part, path) in [(Part::of(PartKind::ReadReceipt), "POST /api/mark-read"), (Part::text("hello"), "POST /api/send-message")] {
            let refused = runtime.block_on(plugin.send(to(part))).unwrap_err();
            assert_eq!(refused.code, code::REFUSED, "{path}: {refused:?}");
            assert_eq!(refused.data, Some(json!({ "feature": "proactive_outbound" })), "{path}");
            assert!(refused.message.contains("Contact has not been verified for this account"), "{}", refused.message);
            assert!(refused.message.contains("Contacts must text your line first to verify on the Free plan"), "{}", refused.message);
            assert!(locked(&asked).contains(&path.to_owned()), "{path}");
        }
        assert_eq!(refused_feature("contact has not been verified for this account"), Some("proactive_outbound"));
        assert_eq!(refused_feature("the recipient hasn't been verified"), Some("proactive_outbound"));
        assert_eq!(refused_feature("recipient is not a verified contact"), Some("proactive_outbound"));
        // The account's own verification is not a contact's.
        assert_eq!(refused_feature("your email has not been verified"), None);
        assert_eq!(refused_feature("sender number not verified for contact messaging"), None);
        assert_eq!(refused_feature("api key not verified"), None);
    }

    /// An inline reply a group's line cannot carry is the thread's refusal:
    /// sent again without it, never said as the group's plan.
    #[test]
    fn a_group_inline_reply_refused_on_the_line_goes_again_unthreaded() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, asked) = fake_sendblue(|_, path, body| match path {
            "/api/send-group-message" if body.get("reply_to").is_some() => {
                (422, r#"{"status":"ERROR","message":"unsupported_on_this_line","detail":"Inline replies are not supported in group chats on this line."}"#.into())
            }
            "/api/send-group-message" => (200, r#"{"status":"QUEUED","message_handle":"g-out-1"}"#.into()),
            _ => (404, "{}".into()),
        });
        let plugin = plugin_at(&base);
        locked(&plugin.memory).named_plan = Some(("pro".into(), pill_proto::tier::source::API));
        let send = Send { reply_to: Some("m-1".into()), ..Send::to(Target { kind: Address::GroupId, address: "group:g-1".into() }, vec![Part::text("on it")]) };
        let sent = runtime.block_on(plugin.send(send)).unwrap();
        assert_eq!((&sent["id"], &sent["state"]), (&json!("g-out-1"), &json!("accepted")), "{sent}");
        // Its answer says where its time went, the thread's refusal and the
        // send again counted as its http.
        assert!(sent["timing"]["http_ms"].is_u64(), "{sent}");
        let asked = locked(&asked).clone();
        let posted: Vec<Value> = asked.iter().filter_map(|line| line.strip_prefix("posted ")).map(|body| serde_json::from_str(body).unwrap()).collect();
        assert_eq!(posted.len(), 2, "{asked:?}");
        assert_eq!(posted[0]["reply_to"]["message_handle"], "m-1");
        assert!(posted[1].get("reply_to").is_none(), "{asked:?}");
        let words = "unsupported_on_this_line inline replies are not supported in group chats on this line.";
        assert_eq!(refused_feature(words), None);
        assert!(thread_unsupported(&json!({ "message": "unsupported_on_this_line", "detail": "Inline replies are not supported in group chats on this line." })));
    }

    #[test]
    fn a_generic_dedicated_plan_never_makes_the_tier_pending() {
        let api = pill_proto::tier::source::API;
        for generic in ["dedicated", "Dedicated", "blue"] {
            assert_eq!(tier_of(Some((generic, api)), Some(LineKind::DedicatedOutbound)).id, "paid", "{generic}");
            assert_eq!(tier_of(Some((generic, api)), Some(LineKind::DedicatedInbound)).id, "ai_agent", "{generic}");
            assert_eq!(tier_of(Some((generic, api)), Some(LineKind::Shared)).id, "free", "{generic}: shared lines win");
            for lines in [None, Some(LineKind::Dedicated)] {
                let tier = tier_of(Some((generic, api)), lines);
                assert_eq!((tier.id.as_str(), tier.label.as_str(), tier.source.as_str()), ("dedicated", "Dedicated line", "api"), "{generic} {lines:?}");
                assert!(tier.unavailable.is_empty(), "{tier:?}");
                assert!(!tier.available.iter().any(|key| key == "proactive_outbound" || key == "group_create"), "{tier:?}");
                assert!(tier.available.contains(&"group_reply".to_owned()) && tier.available.contains(&"dedicated_line".to_owned()), "{tier:?}");
            }
        }
        assert_eq!(tier_of(None, Some(LineKind::Dedicated)).id, "dedicated");
        assert_eq!(tier_of(Some(("Blue Ocean", api)), None).id, "blue_ocean");
        // A row's `dedicated` never replaces a dedicated plan named exactly,
        // and moves the Free plan on.
        let mut memory = Memory::new();
        memory.lines = Some(LineKind::DedicatedOutbound);
        memory.adopt_plan("dedicated".into());
        assert_eq!(memory.tier().id, "paid", "the lines tell more");
        memory.adopt_plan("blue_ocean".into());
        memory.adopt_plan("dedicated".into());
        assert_eq!(memory.tier().id, "blue_ocean");
        memory.adopt_plan("free".into());
        assert_eq!(memory.tier().id, "free", "a plan named exactly is the newest word");
        memory.adopt_plan("dedicated".into());
        assert_eq!(memory.tier().id, "paid", "a dedicated line is past the Free plan");
    }

    #[test]
    fn the_health_checks_own_row_names_the_plan_when_nothing_else_does() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, _) = fake_sendblue(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, r#"{"data":[{"message_handle":"h-1","plan":"dedicated"}]}"#.into()),
            "/api/lines" => (200, r#"{"data":[{"number":"+15550000002","shared":false,"outbound_enabled":false}]}"#.into()),
            _ => (404, "{}".into()),
        });
        let health = runtime.block_on(plugin_at(&base).health());
        assert_eq!((health["state"].as_str(), health["tier"]["id"].as_str()), (Some("ok"), Some("ai_agent")), "{health}");
        let (base, _) = fake_sendblue(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, r#"{"data":[{"message_handle":"h-1","plan":"dedicated"}]}"#.into()),
            _ => (404, "{}".into()),
        });
        let health = runtime.block_on(plugin_at(&base).health());
        assert_eq!(health["tier"]["id"], "dedicated", "never pending: {health}");
        let (base, _) = fake_sendblue(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, r#"{"data":[{"message_handle":"h-1","plan":"dedicated"}]}"#.into()),
            "/api/accounts/limits" => (200, r#"{"plan":"Blue Ocean"}"#.into()),
            _ => (404, "{}".into()),
        });
        let health = runtime.block_on(plugin_at(&base).health());
        assert_eq!(health["tier"]["id"], "blue_ocean", "the limits name it exactly: {health}");
    }

    #[test]
    fn sendblues_free_api_plan_is_the_free_plan_and_an_unknown_row_plan_undoes_nothing() {
        let api = pill_proto::tier::source::API;
        for slug in ["free_api", "Free API", "FREE-API"] {
            assert_eq!(named_tier(slug, api).map(|tier| tier.id), Some("free".to_owned()), "{slug}");
        }
        assert!(recognized_plan("free_api") && recognized_plan("dedicated") && recognized_plan("blue_ocean"));
        assert!(!recognized_plan("future_tier") && !recognized_plan(""));
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        // The row says `free_api`, the lines are shared: the Free plan.
        let (base, _) = fake_sendblue(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, r#"{"data":[{"message_handle":"h-1","plan":"free_api"}]}"#.into()),
            "/api/lines" => (200, r#"{"data":[{"number":"+15550000002","shared":true}]}"#.into()),
            _ => (404, "{}".into()),
        });
        let health = runtime.block_on(plugin_at(&base).health());
        assert_eq!((health["state"].as_str(), health["tier"]["id"].as_str()), (Some("ok"), Some("free")), "{health}");
        // A row's plan not known: the lines still say Free, never pending.
        let (base, _) = fake_sendblue(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, r#"{"data":[{"message_handle":"h-1","plan":"future_tier"}]}"#.into()),
            "/api/lines" => (200, r#"{"data":[{"number":"+15550000002","shared":true}]}"#.into()),
            _ => (404, "{}".into()),
        });
        let plugin = plugin_at(&base);
        let health = runtime.block_on(plugin.health());
        assert_eq!(health["tier"]["id"], "free", "{health}");
        // Nor does an event naming a plan not known.
        plugin.observe_plan(&json!({ "message_handle": "h-2", "plan": "future_tier" }));
        assert_eq!(locked(&plugin.memory).tier().id, "free");
        // A stale `dedicated` row never outweighs shared lines.
        plugin.observe_plan(&json!({ "message_handle": "h-3", "plan": "dedicated" }));
        assert_eq!(locked(&plugin.memory).tier().id, "free");
    }

    /// With the plan read from a health row's `free_api`, the Free plan's
    /// refusals are said as its own: a group's bare 403, and Sendblue's
    /// documented 403 for a contact who has not texted first.
    #[test]
    fn the_free_plans_refusals_hold_when_its_plan_came_from_a_row() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, _) = fake_sendblue(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, r#"{"data":[{"message_handle":"h-1","plan":"free_api"}]}"#.into()),
            "/api/send-group-message" => (403, r#"{"status":"ERROR","message":"Forbidden"}"#.into()),
            "/api/send-message" => (403, r#"{"status":"ERROR","message":"Contact has not been verified for this account"}"#.into()),
            _ => (404, "{}".into()),
        });
        let plugin = plugin_at(&base);
        let health = runtime.block_on(plugin.health());
        assert_eq!((health["tier"]["id"].as_str(), health["tier"]["source"].as_str()), (Some("free"), Some("api")), "{health}");
        let group = Send::to(Target { kind: Address::GroupId, address: "group:g-1".into() }, vec![Part::text("hi all")]);
        let refused = runtime.block_on(plugin.send(group)).unwrap_err();
        assert_eq!((refused.code, refused.data.clone()), (code::REFUSED, Some(json!({ "feature": "group_reply" }))), "{refused:?}");
        assert!(refused.message.contains("Group messaging is not available on Sendblue's Free plan"), "{}", refused.message);
        let direct = Send::to(Target { kind: Address::Phone, address: "+15550000001".into() }, vec![Part::text("hello")]);
        let refused = runtime.block_on(plugin.send(direct)).unwrap_err();
        assert_eq!((refused.code, refused.data.clone()), (code::REFUSED, Some(json!({ "feature": "proactive_outbound" }))), "{refused:?}");
        assert!(refused.message.contains("Contacts must text your line first to verify on the Free plan"), "{}", refused.message);
    }

    #[test]
    fn a_multipart_body_streams_its_file_between_head_and_tail() {
        let dir = std::env::temp_dir().join(format!("pill-sendblue-multipart-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.bin");
        let bytes: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
        std::fs::write(&path, &bytes).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let collected = runtime.block_on(async {
            let file = std::fs::File::open(&path).unwrap();
            let body = FileBody { head: Some(Bytes::from_static(b"HEAD")), file: Some(file), left: bytes.len() as u64, tail: Some(Bytes::from_static(b"TAIL")), buf: vec![0; 4096] };
            assert_eq!(body.size_hint().exact(), Some(bytes.len() as u64 + 8));
            body.collect().await.unwrap().to_bytes()
        });
        assert_eq!(&collected[..4], b"HEAD");
        assert_eq!(&collected[4..collected.len() - 4], &bytes[..]);
        assert_eq!(&collected[collected.len() - 4..], b"TAIL");
        assert_eq!(filename("a\"b\r\n.pdf"), "a_b__.pdf");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_where_the_file_goes_is_never_followed_nor_emptied() {
        use std::io::Write as _;
        let dir = std::env::temp_dir().join(format!("pill-sendblue-dest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let precious = dir.join("precious.txt");
        std::fs::write(&precious, b"keep me").unwrap();
        let link = dir.join("dest.bin");
        std::os::unix::fs::symlink(&precious, &link).unwrap();
        assert!(open_dest(&link).is_err(), "a link is refused");
        assert_eq!(std::fs::read(&precious).unwrap(), b"keep me", "what it points at is never emptied");
        // A link to nothing: refused, and nothing made where it points.
        let dangling = dir.join("dangling.bin");
        std::os::unix::fs::symlink(dir.join("made.txt"), &dangling).unwrap();
        assert!(open_dest(&dangling).is_err());
        assert!(!dir.join("made.txt").exists());
        // A plain file is emptied and written.
        let plain = dir.join("plain.bin");
        std::fs::write(&plain, b"old bytes").unwrap();
        let mut file = open_dest(&plain).unwrap();
        file.write_all(b"new").unwrap();
        drop(file);
        assert_eq!(std::fs::read(&plain).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn addresses_and_redirects_are_read_carefully() {
        assert_eq!(normal_address(" +1 (555) 000-0001 "), "+15550000001");
        assert_eq!(normal_address("Someone@Example.COM"), "someone@example.com");
        assert_eq!(joined("https://a.example/x/y?z", "/b"), "https://a.example/b");
        assert_eq!(joined("https://a.example/x/y?z", "c"), "https://a.example/x/c");
        assert_eq!(joined("https://a.example/x/y", "//b.example/c"), "https://b.example/c");
        assert_eq!(joined("http://a.example/x", "https://b.example/"), "https://b.example/");
        assert!(parse("https://user@a.example/").is_err());
        assert_eq!(parse("https://a.example?x=1").unwrap().path, "/?x=1");
        let config = Config { base: "http://127.0.0.1:9".into(), ..Config::default() };
        assert!(media_allowed(&config, "https://cdn.sendblue.co/a").is_ok());
        assert!(media_allowed(&config, "http://127.0.0.1:9/media/a").is_ok());
        assert!(media_allowed(&config, "http://cdn.sendblue.co/a").is_err());
        assert!(media_allowed(&config, "file:///etc/passwd").is_err());
        assert_eq!(encoded("+1 2:3"), "%2B1%202%3A3");
        assert_eq!(name_of_url("https://a.example/").as_deref(), None);
        assert_eq!(percent_decoded("a%2"), "a%2");
    }

    // --- Sendblue's v2 lines, as the live API answered (2026-12-10) -------

    /// The owner's AI Agent line, `/api/v2/lines/state` and `/usage`.
    const STATE_ASSIGNED: &str = r#"{"status":"OK","data":[{"sendblue_number":"+15550000002","status":"ONLINE","assignment":"assigned"}]}"#;
    const STATE_SHARED: &str = r#"{"status":"OK","data":[{"sendblue_number":"+15550000002","status":"ONLINE","assignment":"shared"}]}"#;
    const USAGE_NOT_APPLICABLE: &str = r#"{"status":"OK","enabled":true,"lines":[{"phone":"+15550000002","state":"not_applicable","hourly":{"used":null,"limit":null,"resets_at":null},"daily":{"used":null,"limit":null,"resets_at":null}}]}"#;
    const USAGE_LIMITED: &str = r#"{"status":"OK","enabled":true,"lines":[{"phone":"+15550000002","state":"ok","hourly":{"used":3,"limit":50},"daily":{"used":12,"limit":200}}]}"#;
    /// `/api/lines` as it answers now: bare numbers, saying nothing.
    const BARE_LINES: &str = r#"{"numbers":["+15550000002"]}"#;
    /// What every live message row says of the plan: nothing.
    const ROW: &str = r#"{"data":[{"plan":""}]}"#;

    /// A captured writer for what the plugin says to the host.
    #[derive(Clone, Default)]
    struct Tape(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Tape {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            locked(&self.0).extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Tape {
        fn health_changes(&self) -> Vec<Value> {
            String::from_utf8_lossy(&locked(&self.0)).lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()).filter(|said| said["method"] == method::HEALTH_CHANGED).map(|said| said["params"].clone()).collect()
        }
    }

    fn tier_heard(answer: Answer) -> Value {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, asked) = fake_sendblue(answer);
        let health = runtime.block_on(plugin_at(&base).health());
        assert_eq!(health["state"], "ok", "{health}");
        let asked = locked(&asked).clone();
        for path in ["/api/v2/lines/state", "/api/v2/lines/usage", "/api/lines", "/api/accounts/limits"] {
            assert!(asked.contains(&format!("GET {path}")), "{path} not asked: {asked:?}");
        }
        health["tier"].clone()
    }

    #[test]
    fn an_assigned_line_with_no_limits_that_do_not_apply_is_the_ai_agent_plan() {
        let tier = tier_heard(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, ROW.into()),
            "/api/v2/lines/state" => (200, STATE_ASSIGNED.into()),
            "/api/v2/lines/usage" => (200, USAGE_NOT_APPLICABLE.into()),
            "/api/lines" => (200, BARE_LINES.into()),
            _ => (404, r#"{"message":"Not found"}"#.into()),
        });
        assert_eq!((tier["id"].as_str(), tier["label"].as_str()), (Some("ai_agent"), Some("AI Agent (dedicated)")), "{tier}");
        assert!(tier["unavailable"].as_array().unwrap().iter().any(|restriction| restriction["feature"] == PROACTIVE_OUTBOUND), "{tier}");
    }

    #[test]
    fn an_assigned_line_with_hourly_or_daily_limits_is_a_paid_plan() {
        let tier = tier_heard(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, ROW.into()),
            "/api/v2/lines/state" => (200, STATE_ASSIGNED.into()),
            "/api/v2/lines/usage" => (200, USAGE_LIMITED.into()),
            "/api/lines" => (200, BARE_LINES.into()),
            _ => (404, "{}".into()),
        });
        assert_eq!(tier["id"], "paid", "{tier}");
        // Either limit alone says the same.
        let daily = json!({ "enabled": true, "lines": [{ "phone": "+15550000002", "state": "ok", "hourly": { "limit": null }, "daily": { "limit": 100 } }] });
        assert_eq!(usage_in(&daily, None), Some(LineKind::DedicatedOutbound));
    }

    #[test]
    fn a_shared_line_is_the_free_plan_whatever_its_usage_says() {
        let tier = tier_heard(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, ROW.into()),
            "/api/v2/lines/state" => (200, STATE_SHARED.into()),
            "/api/v2/lines/usage" => (200, USAGE_NOT_APPLICABLE.into()),
            "/api/lines" => (200, BARE_LINES.into()),
            _ => (404, "{}".into()),
        });
        assert_eq!(tier["id"], "free", "{tier}");
        // Usage never makes a shared line dedicated.
        let shared: Value = serde_json::from_str(STATE_SHARED).unwrap();
        let limited: Value = serde_json::from_str(USAGE_LIMITED).unwrap();
        assert_eq!(line_kind(Some(&shared), Some(&limited), &[], None), Some(LineKind::Shared));
    }

    #[test]
    fn an_assigned_line_without_usage_is_a_dedicated_line_and_no_guess() {
        let tier = tier_heard(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, ROW.into()),
            "/api/v2/lines/state" => (200, STATE_ASSIGNED.into()),
            "/api/lines" => (200, BARE_LINES.into()),
            _ => (404, r#"{"message":"Not found"}"#.into()),
        });
        assert_eq!(tier["id"], "dedicated", "{tier}");
        let assigned: Value = serde_json::from_str(STATE_ASSIGNED).unwrap();
        // Usage off, or a state it does not know: still only dedicated.
        for usage in [json!({ "enabled": false, "lines": [{ "phone": "+15550000002", "state": "not_applicable" }] }), json!({ "enabled": true, "lines": [{ "phone": "+15550000002", "state": "ok" }] })] {
            assert_eq!(line_kind(Some(&assigned), Some(&usage), &[], None), Some(LineKind::Dedicated), "{usage}");
        }
        // A line in its grace period is still the account's own.
        let grace = json!({ "data": [{ "sendblue_number": "+15550000002", "assignment": "grace_period" }] });
        assert_eq!(lines_in(&grace, None), Some(LineKind::Dedicated));
        // A line that says it writes first is not asked of its usage.
        let outbound = json!({ "data": [{ "sendblue_number": "+15550000002", "assignment": "assigned", "outbound_enabled": true }] });
        let not_applicable: Value = serde_json::from_str(USAGE_NOT_APPLICABLE).unwrap();
        assert_eq!(line_kind(Some(&outbound), Some(&not_applicable), &[], None), Some(LineKind::DedicatedOutbound));
    }

    #[test]
    fn with_several_lines_our_from_number_is_the_one_read() {
        let state = json!({ "status": "OK", "data": [
            { "sendblue_number": "+15550000009", "status": "ONLINE", "assignment": "assigned" },
            { "sendblue_number": "+15550000002", "status": "ONLINE", "assignment": "assigned" },
        ] });
        let usage = json!({ "status": "OK", "enabled": true, "lines": [
            { "phone": "+15550000009", "state": "ok", "hourly": { "used": 1, "limit": 50 }, "daily": { "used": 1, "limit": 200 } },
            { "phone": "+1 (555) 000-0002", "state": "not_applicable", "hourly": { "used": null, "limit": null }, "daily": { "used": null, "limit": null } },
        ] });
        assert_eq!(line_kind(Some(&state), Some(&usage), &[], Some("+15550000002")), Some(LineKind::DedicatedInbound));
        // Not named: any line that writes first says the account may.
        assert_eq!(line_kind(Some(&state), Some(&usage), &[], None), Some(LineKind::DedicatedOutbound));
        // A line not listed: all of them, as if none were named.
        assert_eq!(line_kind(Some(&state), Some(&usage), &[], Some("+15550000777")), Some(LineKind::DedicatedOutbound));
        // Ours shared among the account's own: ours is read.
        let mixed = json!({ "data": [{ "sendblue_number": "+15550000009", "assignment": "assigned" }, { "number": "+15550000002", "assignment": "shared" }] });
        assert_eq!(lines_in(&mixed, Some("+15550000002")), Some(LineKind::Shared));
        assert_eq!(lines_in(&mixed, None), Some(LineKind::Dedicated));
        // End to end, through health, with the plugin's from_number.
        let tier = tier_heard(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, ROW.into()),
            "/api/v2/lines/state" => (200, r#"{"status":"OK","data":[{"sendblue_number":"+15550000009","assignment":"assigned"},{"sendblue_number":"+15550000002","assignment":"assigned"}]}"#.into()),
            "/api/v2/lines/usage" => (
                200,
                r#"{"status":"OK","enabled":true,"lines":[{"phone":"+15550000009","state":"ok","hourly":{"limit":50},"daily":{"limit":200}},{"phone":"+15550000002","state":"not_applicable","hourly":{"limit":null},"daily":{"limit":null}}]}"#.into(),
            ),
            _ => (404, "{}".into()),
        });
        assert_eq!(tier["id"], "ai_agent", "{tier}");
    }

    #[test]
    fn bare_numbers_from_the_old_lines_list_alone_say_nothing_of_the_plan() {
        let bare: Value = serde_json::from_str(BARE_LINES).unwrap();
        assert_eq!(lines_in(&bare, None), None);
        assert_eq!(lines_in(&bare, Some("+15550000002")), None);
        // Usage alone never says a line is dedicated.
        let not_applicable: Value = serde_json::from_str(USAGE_NOT_APPLICABLE).unwrap();
        let limited: Value = serde_json::from_str(USAGE_LIMITED).unwrap();
        assert_eq!(line_kind(None, Some(&not_applicable), &[Some(bare.clone()), None], None), None);
        assert_eq!(line_kind(None, Some(&limited), &[Some(bare), None], None), None);
        let tier = tier_heard(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, ROW.into()),
            "/api/lines" => (200, BARE_LINES.into()),
            _ => (404, r#"{"message":"Not found"}"#.into()),
        });
        assert_eq!(tier["id"], pill_proto::tier::UNKNOWN_TIER, "{tier}");
        // Object rows in the old list still count when v2 says nothing.
        let old = json!({ "lines": [{ "number": "+15550000002", "type": "dedicated", "shared": false }] });
        assert_eq!(line_kind(None, Some(&not_applicable), &[Some(old), None], None), Some(LineKind::DedicatedInbound));
    }

    /// What Sendblue answered a cold send from the owner's AI Agent line.
    const INBOUND_ONLY_DECLINED: &str = r#"{"status":"DECLINED","error_code":402,"error_message":"INBOUND_ONLY_PLAN","error_key":"INBOUND_ONLY_PLAN","error_reason":"BillingRule","message_handle":null}"#;

    #[test]
    fn an_inbound_only_plan_decline_is_the_plans_refusal_learned_at_once() {
        let none = HeaderMap::new();
        let said: Value = serde_json::from_str(INBOUND_ONLY_DECLINED).unwrap();
        let feature = |fail: &Fail| fail.data.as_ref().and_then(|data| data["feature"].as_str()).map(str::to_owned);
        for status in [400, 402, 403, 200] {
            let refused = refusal(status, &none, &said).unwrap();
            assert_eq!((refused.code, feature(&refused).as_deref()), (code::REFUSED, Some(PROACTIVE_OUTBOUND)), "{status}: {refused:?}");
            assert!(refused.message.contains("INBOUND_ONLY_PLAN"), "{}", refused.message);
        }
        for words in ["inbound_only_plan", "inbound_only", "inbound only plan"] {
            assert_eq!(refused_feature(words), Some(PROACTIVE_OUTBOUND), "{words}");
        }
        assert!(inbound_only_declined(&said));
        assert!(inbound_only_declined(&json!({ "error_message": "inbound only" })));
        assert!(!inbound_only_declined(&json!({ "error_reason": "BillingRule", "error_message": "new contact limit" })));

        // Sent: refused, the plan learned, the host told once.
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, _) = fake_sendblue(|_, path, _| match path {
            "/api/send-message" => (400, INBOUND_ONLY_DECLINED.into()),
            _ => (404, "{}".into()),
        });
        let tape = Tape::default();
        let mut plugin = plugin_at(&base);
        plugin.out = Arc::new(Mutex::new(tape.clone()));
        locked(&plugin.memory).last_health = Some(("ok".into(), None));
        assert!(locked(&plugin.memory).tier().is_unknown());
        let to = || Send::to(Target { kind: Address::Phone, address: "+15550000001".into() }, vec![Part::text("hello")]);
        let refused = runtime.block_on(plugin.send(to())).unwrap_err();
        assert_eq!((refused.code, feature(&refused).as_deref()), (code::REFUSED, Some(PROACTIVE_OUTBOUND)), "{refused:?}");
        assert!(refused.message.contains("AI Agent (dedicated)"), "{}", refused.message);
        assert!(refused.message.contains("AI Agent plan only replies to contacts who messaged your line first"), "{}", refused.message);
        assert_eq!(locked(&plugin.memory).tier().id, "ai_agent");
        let changes = tape.health_changes();
        assert_eq!(changes.len(), 1, "{changes:?}");
        assert_eq!((changes[0]["state"].as_str(), changes[0]["tier"]["id"].as_str()), (Some("ok"), Some("ai_agent")), "{changes:?}");
        // Again: refused the same, nothing new to tell.
        let again = runtime.block_on(plugin.send(to())).unwrap_err();
        assert!(again.message.contains("AI Agent (dedicated)"), "{}", again.message);
        assert_eq!(tape.health_changes().len(), 1);
        // A later health check that names no plan keeps what was learned.
        let (base, _) = fake_sendblue(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, ROW.into()),
            "/api/v2/lines/state" => (200, STATE_ASSIGNED.into()),
            "/api/lines" => (200, BARE_LINES.into()),
            _ => (404, "{}".into()),
        });
        *locked(&plugin.config) = Arc::new(Config { base, ..(*plugin.config()).clone() });
        let health = runtime.block_on(plugin.health());
        assert_eq!(health["tier"]["id"], "ai_agent", "{health}");
    }

    /// Declines on send, and the lines as one health check reads them.
    fn declining(method: &str, path: &str, _: &Value) -> (u16, String) {
        match (method, path) {
            ("POST", "/api/send-message") => (400, INBOUND_ONLY_DECLINED.into()),
            (_, "/api/v2/messages?limit=1") => (200, ROW.into()),
            (_, "/api/lines") => (200, BARE_LINES.into()),
            _ => (404, "{}".into()),
        }
    }

    fn declined_send(runtime: &tokio::runtime::Runtime, plugin: &Plugin) -> Fail {
        let to = Send::to(Target { kind: Address::Phone, address: "+15550000001".into() }, vec![Part::text("hello")]);
        runtime.block_on(plugin.send(to)).unwrap_err()
    }

    #[test]
    fn a_plan_only_a_decline_implied_yields_to_lines_that_say_otherwise() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        // Upgraded after the decline: the line now has limits, so it writes first.
        let (base, _) = fake_sendblue(|method, path, body| match path {
            "/api/v2/lines/state" => (200, STATE_ASSIGNED.into()),
            "/api/v2/lines/usage" => (200, USAGE_LIMITED.into()),
            _ => declining(method, path, body),
        });
        let plugin = plugin_at(&base);
        let refused = declined_send(&runtime, &plugin);
        assert_eq!(refused.code, code::REFUSED, "{refused:?}");
        // Said once, then the plan explains it.
        assert!(refused.message.starts_with("Sendblue refused the message (inbound-only plan): INBOUND_ONLY_PLAN (this line is on the AI Agent (dedicated) plan: "), "{}", refused.message);
        assert!(locked(&plugin.memory).plan_from_decline);
        assert_eq!(locked(&plugin.memory).tier().id, "ai_agent");
        let health = runtime.block_on(plugin.health());
        assert_eq!(health["tier"]["id"], "paid", "{health}");
        assert!(!locked(&plugin.memory).plan_from_decline && locked(&plugin.memory).named_plan.is_none());
        // Declined again: learned again.
        declined_send(&runtime, &plugin);
        assert_eq!(locked(&plugin.memory).tier().id, "ai_agent");

        // A shared line is the Free plan, whatever a decline implied.
        let (base, _) = fake_sendblue(|method, path, body| match path {
            "/api/v2/lines/state" => (200, STATE_SHARED.into()),
            "/api/v2/lines/usage" => (200, USAGE_NOT_APPLICABLE.into()),
            _ => declining(method, path, body),
        });
        let plugin = plugin_at(&base);
        declined_send(&runtime, &plugin);
        assert_eq!(runtime.block_on(plugin.health())["tier"]["id"], "free");

        // Lines that agree, or say nothing of outbound, keep it.
        let (base, _) = fake_sendblue(|method, path, body| match path {
            "/api/v2/lines/state" => (200, STATE_ASSIGNED.into()),
            _ => declining(method, path, body),
        });
        let plugin = plugin_at(&base);
        declined_send(&runtime, &plugin);
        assert_eq!(runtime.block_on(plugin.health())["tier"]["id"], "ai_agent");
        assert!(locked(&plugin.memory).plan_from_decline);

        // A plan Sendblue named outright, then confirmed by a decline, is
        // still named outright: lines never undo it.
        let (base, _) = fake_sendblue(|method, path, body| match path {
            "/api/v2/lines/state" => (200, STATE_ASSIGNED.into()),
            "/api/v2/lines/usage" => (200, USAGE_LIMITED.into()),
            _ => declining(method, path, body),
        });
        let plugin = plugin_at(&base);
        locked(&plugin.memory).adopt_plan("ai_agent".into());
        declined_send(&runtime, &plugin);
        assert!(!locked(&plugin.memory).plan_from_decline);
        assert_eq!(runtime.block_on(plugin.health())["tier"]["id"], "ai_agent");
    }

    #[test]
    fn only_a_refusal_for_the_plan_teaches_the_plan() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        // The key refused, its body naming the plan anyway: no plan learned.
        let (base, _) = fake_sendblue(|_, path, _| match path {
            "/api/send-message" => (401, INBOUND_ONLY_DECLINED.into()),
            _ => (404, "{}".into()),
        });
        let plugin = plugin_at(&base);
        let refused = declined_send(&runtime, &plugin);
        assert_eq!(refused.code, code::AUTH_FAILED, "{refused:?}");
        assert!(locked(&plugin.memory).tier().is_unknown());
        assert!(!locked(&plugin.memory).plan_from_decline);
    }

    #[test]
    fn a_new_from_number_forgets_a_plan_only_a_decline_implied() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let plugin = plugin_at("http://127.0.0.1:9");
        let configure = |line: &str| -> Configure {
            serde_json::from_value(json!({
                "channel": "sendblue",
                "settings": { "base_url": "http://127.0.0.1:9", "from_number": line },
                "secrets": { "api_key_id": "id", "api_secret": "secret" },
                "data_dir": "",
            }))
            .unwrap()
        };
        plugin.learn_plan(INBOUND_ONLY.into(), true);
        locked(&plugin.memory).lines = Some(LineKind::Dedicated);
        // The same line again (in another form): nothing forgotten.
        runtime.block_on(plugin.configure(configure("+1 (555) 000-0002"))).unwrap();
        assert_eq!(locked(&plugin.memory).tier().id, "ai_agent");
        let seq = locked(&plugin.memory).plan_seq;
        // Another line on the same key: its lines and the implied plan go.
        runtime.block_on(plugin.configure(configure("+15550000003"))).unwrap();
        {
            let memory = locked(&plugin.memory);
            assert!(memory.tier().is_unknown(), "{:?}", memory.tier());
            assert!(memory.lines.is_none() && !memory.plan_from_decline && memory.plan_seq > seq);
        }
        // A plan Sendblue named is the account's: kept across lines.
        plugin.learn_plan("blue_ocean".into(), false);
        runtime.block_on(plugin.configure(configure("+15550000004"))).unwrap();
        assert_eq!(locked(&plugin.memory).tier().id, "blue_ocean");
    }

    /// Sendblue's typing-v2 answer from a line on older firmware: a 503
    /// whose `error_message` says the firmware does not yet support it.
    const TYPING_V2_OLD_FIRMWARE: &str =
        r#"{"status":"ERROR","error_message":"Worker firmware 1.4.2 does not yet support typing-v2 (state, max_duration_ms). Update the worker, or send the typing indicator without them."}"#;

    /// A full start answered 503 is asked again bare, and only a bare start
    /// that goes makes it the line's way (old firmware's typing-v2 503); a
    /// 503 both forms got is never remembered; the line away
    /// (`worker_unavailable`) is that typing's failure alone, never retried
    /// bare. A new line or account tries the full start again.
    #[test]
    fn only_old_firmware_turns_typing_bare_and_a_new_line_tries_the_full_start_again() {
        use std::sync::atomic::Ordering;
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let typing = |plugin: &Plugin| runtime.block_on(plugin.send(Send::to(Target { kind: Address::Phone, address: "+15550000001".into() }, vec![Part::of(PartKind::Typing)])));
        let posted = |asked: &Arc<Mutex<Vec<String>>>| -> Vec<Value> { locked(asked).iter().filter_map(|line| line.strip_prefix("posted ")).map(|body| serde_json::from_str(body).unwrap()).collect() };

        // The line away: one full start, refused, nothing learned.
        let (base, asked) = fake_sendblue(|_, path, _| match path {
            "/api/send-typing-indicator" => (503, r#"{"status":"ERROR","message":"worker_unavailable","detail":"The line is not currently connected."}"#.into()),
            _ => (404, "{}".into()),
        });
        let plugin = plugin_at(&base);
        assert!(typing(&plugin).is_err());
        let sent = posted(&asked);
        assert_eq!(sent.len(), 1, "no bare retry on worker_unavailable: {sent:?}");
        assert_eq!(sent[0]["state"], "start");
        assert!(!plugin.legacy_typing.load(Ordering::Relaxed), "worker_unavailable is not old firmware");
        assert!(typing(&plugin).is_err());
        let sent = posted(&asked);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[1]["state"], "start", "still the full start: {sent:?}");

        // Sendblue busy: the bare start is tried, fails too, and nothing is
        // learned; the next typing asks the full start first again.
        let (base, asked) = fake_sendblue(|_, path, _| match path {
            "/api/send-typing-indicator" => (503, r#"{"status":"ERROR","message":"service_unavailable"}"#.into()),
            _ => (404, "{}".into()),
        });
        let plugin = plugin_at(&base);
        assert!(typing(&plugin).is_err());
        assert!(!plugin.legacy_typing.load(Ordering::Relaxed), "a 503 both forms got is not old firmware");
        assert!(typing(&plugin).is_err());
        let sent = posted(&asked);
        assert_eq!(sent.len(), 4, "full then bare, twice: {sent:?}");
        assert!(sent[0].get("state").is_some() && sent[1].get("state").is_none() && sent[2].get("state").is_some() && sent[3].get("state").is_none(), "{sent:?}");
        assert!(!plugin.legacy_typing.load(Ordering::Relaxed));

        // Old firmware (Sendblue's typing-v2 503): the bare start at once,
        // and from then on.
        let (base, asked) = fake_sendblue(|_, path, body| match path {
            "/api/send-typing-indicator" if body.get("state").is_some() => (503, TYPING_V2_OLD_FIRMWARE.into()),
            "/api/send-typing-indicator" => (200, r#"{"status":"OK"}"#.into()),
            _ => (404, "{}".into()),
        });
        let plugin = plugin_at(&base);
        typing(&plugin).unwrap();
        assert!(plugin.legacy_typing.load(Ordering::Relaxed));
        typing(&plugin).unwrap();
        let sent = posted(&asked);
        assert_eq!(sent.len(), 3, "{sent:?}");
        assert!(sent[0].get("state").is_some() && sent[1].get("state").is_none() && sent[2].get("state").is_none(), "{sent:?}");

        // Another line: the full start is tried again.
        let configure = |line: &str| -> Configure {
            serde_json::from_value(json!({
                "channel": "sendblue",
                "settings": { "base_url": base, "from_number": line },
                "secrets": { "api_key_id": "id", "api_secret": "secret" },
                "data_dir": "",
            }))
            .unwrap()
        };
        runtime.block_on(plugin.configure(configure("+15550000002"))).unwrap();
        assert!(plugin.legacy_typing.load(Ordering::Relaxed), "the same line keeps what it learned");
        runtime.block_on(plugin.configure(configure("+15550000009"))).unwrap();
        assert!(!plugin.legacy_typing.load(Ordering::Relaxed), "a new line tries the full start again");
        assert!(line_away(&json!({ "message": "WORKER_UNAVAILABLE" })));
        assert!(line_away(&json!({ "error_message": "The line is Not Currently Connected." })));
        assert!(!line_away(&serde_json::from_str(TYPING_V2_OLD_FIRMWARE).unwrap()));
        assert!(!line_away(&json!({ "message": "worker_version_unsupported" })));
        assert!(!line_away(&json!({})));
    }

    #[test]
    fn the_v2_lines_are_kept_when_the_older_probes_stall() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, _) = fake_sendblue(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, ROW.into()),
            "/api/v2/lines/state" => (200, STATE_ASSIGNED.into()),
            "/api/v2/lines/usage" => (200, USAGE_NOT_APPLICABLE.into()),
            // Past `PROBE_WAIT`, as a stalled legacy route.
            "/api/lines" | "/api/accounts/limits" => {
                std::thread::sleep(PROBE_WAIT + Duration::from_secs(3));
                (404, "{}".into())
            }
            _ => (404, "{}".into()),
        });
        let plugin = plugin_at(&base);
        let started = Instant::now();
        let health = runtime.block_on(plugin.health());
        let took = started.elapsed();
        assert_eq!(health["state"], "ok", "{health}");
        assert_eq!(health["tier"]["id"], "ai_agent", "{health}");
        assert!(took < PROBE_WAIT + Duration::from_secs(2), "health took {took:?}");
    }

    /// A plugin writing to a tape, to see what it told the host.
    fn taped(base: &str, line: Option<&str>) -> (Plugin, Arc<Mutex<Vec<u8>>>) {
        let tape = Arc::new(Mutex::new(Vec::new()));
        let plugin = Plugin::new(tape.clone());
        *locked(&plugin.config) = Arc::new(Config { base: base.to_owned(), key_id: "id".into(), secret: "secret".into(), line: line.map(str::to_owned), wait: Duration::from_secs(5), ..Config::default() });
        (plugin, tape)
    }

    fn check_configure(base: &str, dir: &Path, check_only: bool) -> Configure {
        serde_json::from_value(json!({
            "channel": "sendblue",
            "settings": { "base_url": base, "from_number": "+15550000002" },
            "secrets": { "api_key_id": "id", "api_secret": "secret" },
            "data_dir": dir.to_string_lossy(),
            "check_only": check_only,
        }))
        .unwrap()
    }

    #[test]
    fn a_check_starts_no_stream_writes_nothing_and_sends_nothing() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, asked) = fake_sendblue(|_, _, _| (200, r#"{"data":[]}"#.into()));
        let dir = std::env::temp_dir().join(format!("pill-sendblue-check-{}-{}", std::process::id(), now_ms()));
        let plugin = Arc::new(Plugin::new(Arc::new(Mutex::new(Vec::<u8>::new()))));
        runtime.block_on(async {
            plugin.configure(check_configure(&base, &dir, true)).await.unwrap();
            plugin.start_inbound();
            assert!(locked(&plugin.tasks).is_empty(), "no stream, no poll");
            let refused = plugin.send(Send::to(Target { kind: Address::Phone, address: "+15550000001".into() }, vec![Part::text("hi")])).await.unwrap_err();
            assert_eq!(refused.code, code::REFUSED);
            // Health still asks Sendblue.
            assert_eq!(plugin.health().await["state"], "ok");
            plugin.stop_inbound();
        });
        assert!(!dir.exists(), "nothing written under data_dir, not even the folder");
        let asked = locked(&asked).clone();
        assert!(asked.iter().all(|request| request.starts_with("GET ")), "nothing posted: {asked:?}");
        assert!(!asked.iter().any(|request| request.contains("/api/v2/events")), "no stream opened: {asked:?}");
        // Configured for real, it starts both.
        runtime.block_on(async {
            plugin.configure(check_configure(&base, &dir, false)).await.unwrap();
            plugin.start_inbound();
            assert_eq!(locked(&plugin.tasks).len(), 2);
            plugin.stop_inbound();
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn health_lists_each_line_once_with_a_plain_status_and_its_own_line() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, _) = fake_sendblue(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, ROW.into()),
            "/api/v2/lines/state" => (200, STATE_ASSIGNED.into()),
            "/api/lines" => (200, r#"{"lines":[{"phone":"+1 (555) 000-0002","label":"Main"},{"number":"+15550000003","shared":true,"status":"provisioning"},{"number":"not a number"}]}"#.into()),
            _ => (404, "{}".into()),
        });
        let health = runtime.block_on(plugin_at(&base).health());
        assert_eq!(health["state"], "ok", "{health}");
        assert_eq!(
            health["lines"],
            json!([
                { "address": "+15550000002", "kind": "phone", "label": "Main", "shared": false, "status": "active" },
                { "address": "+15550000003", "kind": "phone", "shared": true, "status": "pending" },
            ]),
            "{health}"
        );
        assert_eq!(health["own_address"], json!({ "kind": "phone", "address": "+15550000002" }), "the line set");
        assert!(health.get("error_kind").is_none(), "{health}");
        // No line set, two listed: none is its own.
        let (plugin, _) = taped(&base, None);
        let health = runtime.block_on(plugin.health());
        assert!(health.get("own_address").is_none(), "{health}");
        // One listed: that one.
        let (one, _) = fake_sendblue(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, ROW.into()),
            "/api/v2/lines/state" => (200, STATE_SHARED.into()),
            _ => (404, "{}".into()),
        });
        let (plugin, _) = taped(&one, None);
        let health = runtime.block_on(plugin.health());
        assert_eq!(health["own_address"]["address"], "+15550000002", "{health}");
        assert_eq!(health["lines"][0]["shared"], true, "{health}");
        assert_eq!(health["account_label"], "Sendblue Free (shared line)", "{health}");
        // A line set that the account does not list, and says which. On a
        // running channel only degraded (a shared line may be missing from
        // the listing; waits on the channel are not held); in a check, the
        // setting needs changing before it is kept.
        let (plugin, _) = taped(&base, Some("+15550000009"));
        let running = runtime.block_on(plugin.health());
        assert_eq!((running["state"].clone(), running["error_kind"].clone(), running["invalid"].clone()), (json!("degraded"), json!("invalid_settings"), json!(["from_number"])), "{running}");
        assert!(running["reason"].as_str().unwrap().contains("+15550000009") && !running["reason"].as_str().unwrap().contains("from_number"), "plain words: {running}");
        assert_eq!(running["detail"], "+15550000009 is not among the lines Sendblue listed: +15550000002, +15550000003", "{running}");
        assert_eq!(running["lines"].as_array().map(Vec::len), Some(2), "the lines are still said: {running}");
        let mut config = (*plugin.config()).clone();
        config.check_only = true;
        *locked(&plugin.config) = Arc::new(config);
        let checked = runtime.block_on(plugin.health());
        assert_eq!(checked["state"], "needs_setup", "{checked}");
        assert_eq!(checked["error_kind"], "invalid_settings", "{checked}");
        assert_eq!(checked["invalid"], json!(["from_number"]), "{checked}");
        // A listed line, running or checked: nothing to say.
        let (plugin, _) = taped(&base, Some("+15550000003"));
        let running = runtime.block_on(plugin.health());
        assert_eq!(running["state"], "ok", "{running}");
        assert!(running.get("error_kind").is_none() && running.get("invalid").is_none(), "{running}");
        // A listing that says nothing (every probe missed): no verdict on
        // the line either way.
        let (silent, _) = fake_sendblue(|_, path, _| match path {
            "/api/v2/messages?limit=1" => (200, ROW.into()),
            _ => (404, "{}".into()),
        });
        let (plugin, _) = taped(&silent, Some("+15550000009"));
        let running = runtime.block_on(plugin.health());
        assert_eq!(running["state"], "ok", "{running}");
    }

    #[test]
    fn a_troubled_health_says_its_kind_and_the_fields_it_is_about() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, _) = fake_sendblue(|_, _, _| (401, r#"{"message":"Unauthorized"}"#.into()));
        let health = runtime.block_on(plugin_at(&base).health());
        assert_eq!((health["state"].clone(), health["error_kind"].clone()), (json!("needs_setup"), json!("auth_failed")), "{health}");
        assert_eq!(health["invalid"], json!(["api_key_id", "api_secret"]), "{health}");
        assert!(health["detail"].as_str().unwrap().contains("401") && !health["detail"].as_str().unwrap().contains("secret\""), "{health}");
        let (base, _) = fake_sendblue(|_, _, _| (429, r#"{"message":"Too many requests"}"#.into()));
        let health = runtime.block_on(plugin_at(&base).health());
        assert_eq!((health["state"].clone(), health["error_kind"].clone()), (json!("failing"), json!("rate_limited")), "{health}");
        let (base, _) = fake_sendblue(|_, _, _| (502, r#"{"message":"bad gateway"}"#.into()));
        assert_eq!(runtime.block_on(plugin_at(&base).health())["error_kind"], "provider_error");
        assert_eq!(runtime.block_on(plugin_at("http://127.0.0.1:9").health())["error_kind"], "unreachable");
        // No keys: which are missing.
        let plugin = Plugin::new(Arc::new(Mutex::new(Vec::<u8>::new())));
        let health = runtime.block_on(plugin.health());
        assert_eq!((health["error_kind"].clone(), health["invalid"].clone()), (json!("missing_fields"), json!(["api_key_id", "api_secret"])), "{health}");
    }

    fn texted(phrase: &str, handle: &str, group: bool) -> Value {
        let mut row = json!({ "content": phrase, "from_number": "+15550000001", "to_number": "+15550000002", "message_handle": handle, "from_name": "Ana" });
        if group {
            row["message_type"] = json!("group");
            row["group_id"] = json!("g-1234");
        }
        row
    }

    #[test]
    fn the_phrase_texted_one_to_one_claims_the_line_and_is_swallowed_never_answered() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, asked) = fake_sendblue(|_, _, _| (200, r#"{"data":[]}"#.into()));
        let (plugin, tape) = taped(&base, Some("+15550000002"));
        let shown = plugin.pair_start().unwrap();
        assert_eq!((shown["show"]["kind"].clone(), shown["show"]["to"].clone()), (json!("code"), json!("+15550000002")), "{shown}");
        let phrase = shown["show"]["value"].as_str().unwrap().to_owned();
        assert!(phrase.starts_with("pill-") && !phrase.chars().any(|c| c.is_ascii_digit()), "{phrase}");
        let config = plugin.config();
        // Another message first: passed on, the phrase still holds.
        assert_eq!(plugin.read_rows(&config, &[texted("hello", "h-0", false)]).len(), 1);
        // The phrase, as a phone may write it: swallowed.
        let said = format!(" {}. ", phrase.to_uppercase());
        assert!(plugin.read_rows(&config, &[texted(&said, "h-1", false)]).is_empty(), "never passed on");
        // Read again (a poll's overlap, the host's backfill): still never given.
        assert!(plugin.read_rows(&config, &[texted(&said, "h-1", false)]).is_empty());
        let paired = runtime.block_on(plugin.pairing.finish(Duration::from_secs(1)));
        assert!(paired.paired && !paired.voided, "{paired:?}");
        assert_eq!(paired.member_address, Some(Target { kind: Address::Phone, address: "+15550000001".into() }));
        assert_eq!(paired.own_address, Some(Target { kind: Address::Phone, address: "+15550000002".into() }));
        assert_eq!(paired.label.as_deref(), Some("Ana"));
        // Nothing was told the host of it, and nothing went to Sendblue.
        let told = String::from_utf8(locked(&tape).clone()).unwrap();
        assert!(!told.contains(&phrase.to_uppercase()) && !told.contains("received"), "{told}");
        assert!(locked(&asked).iter().all(|request| !request.starts_with("POST")), "{:?}", locked(&asked));
        // Over: the phrase is an ordinary message now.
        assert_eq!(plugin.read_rows(&config, &[texted(&phrase, "h-2", false)]).len(), 1);
        // Through the protocol too.
        let finished = runtime.block_on(plugin.handle(method::PAIR_FINISH, json!({}))).unwrap();
        assert_eq!(finished["paired"], false, "nothing given out: at once");
    }

    #[test]
    fn the_phrase_in_a_group_is_void_and_a_waiting_finish_hears_why() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, asked) = fake_sendblue(|_, _, _| (200, r#"{"data":[]}"#.into()));
        let (plugin, _) = taped(&base, Some("+15550000002"));
        let phrase = plugin.pair_start().unwrap()["show"]["value"].as_str().unwrap().to_owned();
        let config = plugin.config();
        assert_eq!(plugin.read_rows(&config, &[texted(&phrase, "h-g", true)]).len(), 1, "passed on as any group message");
        let finished = runtime.block_on(plugin.handle(method::PAIR_FINISH, json!({}))).unwrap();
        assert_eq!((finished["paired"].clone(), finished["voided"].clone()), (json!(false), json!(true)), "{finished}");
        assert!(finished["reason"].as_str().unwrap().contains("group"), "{finished}");
        // Void: in private after, it claims nothing.
        assert_eq!(plugin.read_rows(&config, &[texted(&phrase, "h-p", false)]).len(), 1);
        // Cancelled: a phrase given out claims nothing.
        let phrase = plugin.pair_start().unwrap()["show"]["value"].as_str().unwrap().to_owned();
        runtime.block_on(plugin.handle(method::PAIR_CANCEL, json!({}))).unwrap();
        assert_eq!(plugin.read_rows(&config, &[texted(&phrase, "h-c", false)]).len(), 1);
        assert!(locked(&asked).iter().all(|request| !request.starts_with("POST")));
        // Not configured: nothing to pair.
        let bare = Plugin::new(Arc::new(Mutex::new(Vec::<u8>::new())));
        assert_eq!(bare.pair_start().unwrap_err().code, code::AUTH_FAILED);
    }

    /// What the fake Sendblue's message list answers in the restart test.
    static LISTED: Mutex<String> = Mutex::new(String::new());

    #[test]
    fn a_swallowed_claim_is_kept_with_the_cursor_and_never_given_after_a_restart() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, asked) = fake_sendblue(|_, path, _| if path.starts_with("/api/v2/messages") { (200, locked(&LISTED).clone()) } else { (404, "{}".into()) });
        let dir = std::env::temp_dir().join(format!("pill-sendblue-swallowed-{}-{}", std::process::id(), now_ms()));
        let before = Plugin::new(Arc::new(Mutex::new(Vec::<u8>::new())));
        runtime.block_on(before.configure(check_configure(&base, &dir, false))).unwrap();
        let phrase = before.pair_start().unwrap()["show"]["value"].as_str().unwrap().to_owned();
        let claim = texted(&phrase, "h-claim", false);
        assert!(before.read_rows(&before.config(), std::slice::from_ref(&claim)).is_empty(), "swallowed");
        assert!(runtime.block_on(before.pairing.finish(Duration::from_secs(1))).paired);
        // Kept beside the cursor, and nothing of an ordinary message.
        let written = std::fs::read_to_string(dir.join("inbound.json")).unwrap();
        assert!(written.contains("\"swallowed\"") && written.contains("h-claim") && !written.contains("seen"), "{written}");

        // The channel starts again (its own line was just kept): a new
        // process, the same folder, no phrase pending. Its first poll and
        // the host's backfill read the claim again: never given.
        *locked(&LISTED) = json!({ "data": [claim.clone(), texted("hello", "h-hello", false)] }).to_string();
        let tape = Arc::new(Mutex::new(Vec::new()));
        let after = Plugin::new(tape.clone());
        runtime.block_on(after.configure(check_configure(&base, &dir, false))).unwrap();
        assert!(!after.pairing.pending());
        assert_eq!(runtime.block_on(after.poll_once(&after.config())).unwrap(), 1, "only the hello");
        let told = String::from_utf8(locked(&tape).clone()).unwrap();
        assert!(told.contains("h-hello") && !told.contains("h-claim") && !told.contains(&phrase), "{told}");
        let backfilled = runtime.block_on(after.backfill(Backfill { since: 0 })).unwrap();
        assert!(!backfilled.to_string().contains("h-claim"), "{backfilled}");
        // Read straight, as any intake path does: still never given.
        assert!(after.read_rows(&after.config(), std::slice::from_ref(&claim)).is_empty());
        // Remembered for as long as a phrase holds, then let go.
        let kept = locked(&after.inbound).swallowed.clone();
        assert!(kept.contains("h-claim", now_ms()));
        assert!(!kept.contains("h-claim", now_ms() + pill_plugin::pairing::SWALLOWED_HOLDS_MS + 1_000));
        // Nothing was ever sent to Sendblue.
        assert!(locked(&asked).iter().all(|request| !request.starts_with("POST")), "{:?}", locked(&asked));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A location call's refusals in Sendblue's own words: a bad key is
    /// the key, an account policy is the policy, a 404 naming the line is
    /// a line not on the account (any other 404 no sharing), a fix wrapped
    /// in `data` is read; with no line, or in a check, nothing is asked.
    #[test]
    fn a_location_calls_refusals_say_what_sendblue_said() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (base, asked) = fake_sendblue(|method, path, body| {
            let who = path.trim_start_matches("/api/location/").split('?').next().unwrap_or_default().to_owned();
            let who = if method == "POST" { text_of(body, "number").unwrap_or_default() } else { who.replace("%2B", "+") };
            match who.as_str() {
                "+15550000015" => (401, r#"{"message":"Unauthorized"}"#.into()),
                "+15550000016" => (403, r#"{"status":"ERROR","message":"Location request blocked by account policy"}"#.into()),
                "+15550000017" => (404, r#"{"message":"The from_number is not registered"}"#.into()),
                "+15550000018" => (200, r#"{"data":{"state":"shared_with_fix","location":{"latitude":40.7128,"longitude":-74.006,"accuracy":5}}}"#.into()),
                "+15550000019" => (403, r#"{"message":"Invalid API key"}"#.into()),
                _ => (404, r#"{"message":"no location"}"#.into()),
            }
        });
        let plugin = plugin_at(&base);
        let read = |to: &str| runtime.block_on(plugin.location(LocationQuery { to: Target { kind: Address::Phone, address: to.into() }, conversation: None }));
        let ask = |to: &str| runtime.block_on(plugin.request_location(LocationRequest { to: Target { kind: Address::Phone, address: to.into() }, conversation: None }));
        for refused in [read("+15550000015").unwrap_err(), ask("+15550000015").unwrap_err(), read("+15550000019").unwrap_err(), ask("+15550000019").unwrap_err()] {
            assert_eq!((refused.code, refused.message.as_str()), (code::AUTH_FAILED, "Sendblue refused the key"));
        }
        for refused in [read("+15550000016").unwrap_err(), ask("+15550000016").unwrap_err()] {
            assert_eq!(refused.code, code::REFUSED, "{}", refused.message);
            assert!(refused.message.contains("blocked by account policy") && !refused.message.contains("key"), "{}", refused.message);
        }
        for refused in [read("+15550000017").unwrap_err(), ask("+15550000017").unwrap_err()] {
            assert_eq!(refused.code, code::REFUSED, "{}", refused.message);
            assert!(refused.message.contains("+15550000002 is not on this Sendblue account"), "{}", refused.message);
        }
        let none: LocationResult = serde_json::from_value(read("+15550000020").unwrap()).unwrap();
        assert_eq!((none.state, none.location), (LocationState::NotShared, None));
        let wrapped: LocationResult = serde_json::from_value(read("+15550000018").unwrap()).unwrap();
        assert_eq!(wrapped.state, LocationState::SharedWithFix);
        assert_eq!(wrapped.location, Some(LocationFix { latitude: 40.7128, longitude: -74.006, accuracy: Some(5.0), at: None }));
        // No line, or a check of keys: nothing is asked of Sendblue.
        let before = locked(&asked).len();
        let with = |config: Config| *locked(&plugin.config) = Arc::new(config);
        let config = Config { base: base.clone(), key_id: "id".into(), secret: "secret".into(), line: Some("+15550000002".into()), wait: Duration::from_secs(5), ..Config::default() };
        with(Config { line: None, ..config.clone() });
        for refused in [read("+15550000001").unwrap_err(), ask("+15550000001").unwrap_err()] {
            assert_eq!(refused.code, code::REFUSED, "{}", refused.message);
            assert!(refused.message.contains("from_number"), "{}", refused.message);
        }
        with(Config { check_only: true, ..config });
        let check = ask("+15550000001").unwrap_err();
        assert_eq!((check.code, check.message.as_str()), (code::REFUSED, "a check sends nothing"));
        assert_eq!(locked(&asked).len(), before, "nothing went to Sendblue");
    }
}
