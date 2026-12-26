//! `dev.pill.linq`: iMessage (with RCS and SMS fallback) through Linq's
//! Partner API v3, a channel plugin like any other. It speaks the channel
//! protocol (spec 2) on its standard input and output and reaches Linq only
//! through the proxy its host gives it, with `Authorization: Bearer`.
//!
//! In: no webhooks, ever, and no public address. The plugin polls Linq's
//! REST API itself: `GET /v3/chats` (from our line, cursor-paginated) tells
//! which chats moved since the last look (`updated_at`), and only those are
//! read (`GET /v3/chats/{chatId}/messages`). New inbound messages become
//! `received`, our own sends become `status` (never `received`), and new
//! tapbacks on recent messages become `reaction` events. What was seen is
//! kept in `state/cursor.json` (a bounded set of seen ids, a high-water
//! mark, each chat's `updated_at` and last message time, and the
//! handle-to-chat cache), written whole and moved into place. The poll is
//! adaptive: every ~2.5 s while a conversation moved in the last two
//! minutes, 8 s after that, 15 s once quiet for ten; it keeps under a
//! per-minute request budget and honours `429` / `1007` with `Retry-After`
//! plus jitter, so a Free Sandbox line never thrashes. A line with
//! Zero-Day Retention returns inbound messages with no parts over REST:
//! health turns degraded and says to turn it off.
//!
//! Out: a 1:1 goes into its existing chat (`POST /v3/chats/{chatId}/messages`,
//! the chat found in the cache or by `GET /v3/chats?to=`), else opens one
//! (`POST /v3/chats` with the first message); a group goes into its chat by
//! id. Each send carries Linq's own `idempotency_key` (hashed when longer
//! than 255), and a journal (`state/sends.json`) keeps the id each key got
//! and the attachments it uploaded, so a retry after an uncertain answer
//! never lands twice. Files are pre-uploaded (`POST /v3/attachments`, then
//! the bytes streamed from disk with `PUT` to the presigned address); voice
//! notes go as native voice memos (`POST /v3/chats/{chatId}/voicememo`);
//! tapbacks and custom emoji through `POST /v3/messages/{id}/reactions`;
//! typing (1:1 and groups) through `/v3/chats/{chatId}/typing`; read
//! receipts (1:1 only) through `/v3/chats/{chatId}/read`; edits through
//! `PATCH /v3/messages/{id}`.
//!
//! The line's picture: `set_profile_photo` puts the assistant's picture on
//! the configured line's contact card (iMessage Name and Photo Sharing).
//! The picture is pre-uploaded as a file is, and its CDN address set with
//! `PATCH /v3/contact_card?phone_number=`; a line with no card yet gets
//! one (`POST /v3/contact_card`, named for the assistant), and one made
//! meanwhile (`409`, `2014`) is patched once more. Clearing patches the
//! picture away, where Linq takes it. A line that is not iMessage (`2011`)
//! or Linq's card limit (three a line every ten minutes: `429`, `503`,
//! `4004`) is a skip, said and never retried here.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};
use hyper::HeaderMap;
use hyper_util::rt::TokioIo;
use pill_plugin::manifest::{Address, ConversationKind, PartKind};
use pill_plugin::pairing::{CodePairing, MatchOutcome, PAIR_TTL, Swallowed};
use pill_plugin::protocol::{code, line_status, method, AccountLine, Backfill, Configure, ConversationIn, DeliveryState, Edit, FetchMedia, Health, HealthState, InboundEvent, Part, PluginTier, ProfilePhotoResult, Received, Send, SetProfilePhoto, Status, Target, TierRestriction, Transport};
use pill_proto::tier::source;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Digest;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

const LINQ: &str = "https://api.linqapp.com/api/partner/v3";
/// The longest text part Linq takes.
const TEXT_MOST: usize = 10_000;
/// The largest pre-uploaded file.
const MEDIA_MOST: u64 = 100 << 20;
/// The largest voice memo.
const VOICE_MOST: u64 = 10 << 20;
/// The most parts one Linq message holds.
const PARTS_MOST: usize = 100;
/// The longest idempotency key Linq takes.
const KEY_MOST: usize = 255;
/// Ids remembered to know a repeat, kept in `state/cursor.json`.
const SEEN_MOST: usize = 4096;
const CHATS_MOST: usize = 4096;
const HANDLES_MOST: usize = 4096;
/// The poll's steps: while a conversation moved in the last
/// [`ACTIVE_FOR`], after that until [`IDLE_FOR`], and once quiet.
const ACTIVE_POLL: Duration = Duration::from_millis(2500);
const IDLE_POLL: Duration = Duration::from_secs(8);
const QUIET_POLL: Duration = Duration::from_secs(15);
const ACTIVE_FOR: Duration = Duration::from_secs(120);
const IDLE_FOR: Duration = Duration::from_secs(600);
/// Poll requests a minute at most, a light steady load; a backfill takes at
/// most half of it. (Linq's 30 a minute is per sender and recipient, of
/// messages, not of requests.)
const BUDGET_PER_MINUTE: usize = 24;
const MINUTE: Duration = Duration::from_secs(60);
/// A failure with no `Retry-After`: waited from this, doubling, up to the most.
const BACKOFF_FIRST: Duration = Duration::from_secs(2);
const BACKOFF_MOST: Duration = Duration::from_secs(120);
const CHAT_PAGE: usize = 100;
const CHAT_PAGES_MOST: usize = 3;
const MESSAGE_PAGE: usize = 50;
const MESSAGE_PAGES_MOST: usize = 4;
/// Chats read in one poll; the rest wait for the next.
const CHATS_PER_TICK: usize = 8;
/// Chats a backfill reads at most, and the longest it reads for (the host
/// gives it 120 s), and the longest it waits for the request budget.
const BACKFILL_CHATS_MOST: usize = 25;
const BACKFILL_WHOLE: Duration = Duration::from_secs(60);
const BACKFILL_BUDGET_WAIT: Duration = Duration::from_secs(10);
/// A chat whose messages failed to read waits this long, doubling, before
/// it is read again; one Linq says is gone (`2001`, `2013`) is passed over
/// after this many tries.
const CHAT_RETRY_FIRST: Duration = Duration::from_secs(5);
const CHAT_RETRY_MOST: Duration = Duration::from_secs(300);
const CHAT_GONE_TRIES: u32 = 3;
/// Any other failure: passed over after this many tries, until it moves again.
const CHAT_FAIL_TRIES: u32 = 5;
/// Polls in a row that failed before health says so.
const POLL_FAILS_SHOWN: u32 = 2;
/// Empty inbound messages in a row before Zero-Day Retention is believed.
const ZDR_EMPTIES: u32 = 2;
/// What a refusal taught of the plan, or of the line, holds this long.
const LEARNED_FOR: Duration = Duration::from_secs(15 * 60);
const RESTRICTED_FOR: Duration = Duration::from_secs(30 * 60);
/// Each chat is read this far before what was last seen in it.
const OVERLAP_MS: i64 = 120_000;
/// A new cursor's floor: this far before the first poll.
const FRESH_SLACK_MS: i64 = 60_000;
/// After an uncertain voice memo, how long its copy may still turn up.
const SETTLE_MS: i64 = 120_000;
const SKEW_MS: i64 = 5_000;
/// Keys older than this are forgotten.
const JOURNAL_MS: i64 = 7 * 24 * 3600 * 1000;
const REDIRECTS_MOST: usize = 3;
const WAIT: Duration = Duration::from_secs(20);
/// How long a health probe waits.
const PROBE_WAIT: Duration = Duration::from_secs(5);
/// How long `pair_finish` waits for the phrase, within the host's wait.
const PAIR_WAIT: Duration = Duration::from_secs(290);
/// The longest a health's `reason` is, in characters.
const REASON_MOST: usize = 240;
/// A download that sends nothing for this long is given up.
const IDLE: Duration = Duration::from_secs(60);
const MEDIA_WHOLE: Duration = Duration::from_secs(600);

const ZDR_NOTE: &str = "Linq returns this line's inbound messages with no content: Zero-Day Retention is on. This channel reads messages by polling, without webhooks, so it cannot see them; ask Linq to turn Zero-Day Retention off for the line.";

const AUDIO: &[(&str, &str)] = &[("caf", "audio/x-caf"), ("m4a", "audio/x-m4a"), ("mp3", "audio/mpeg"), ("aac", "audio/aac"), ("amr", "audio/amr"), ("wav", "audio/x-wav"), ("aiff", "audio/x-aiff"), ("aif", "audio/x-aiff")];
const IMAGE: &[(&str, &str)] =
    &[("jpg", "image/jpeg"), ("jpeg", "image/jpeg"), ("png", "image/png"), ("gif", "image/gif"), ("heic", "image/heic"), ("heif", "image/heif"), ("webp", "image/webp"), ("tif", "image/tiff"), ("tiff", "image/tiff"), ("bmp", "image/bmp")];
const OTHER: &[(&str, &str)] = &[
    ("mov", "video/quicktime"),
    ("mp4", "video/mp4"),
    ("m4v", "video/x-m4v"),
    ("3gp", "video/3gpp"),
    ("pdf", "application/pdf"),
    ("zip", "application/zip"),
    ("txt", "text/plain"),
    ("csv", "text/csv"),
    ("vcf", "text/vcard"),
    ("ics", "text/calendar"),
    ("json", "application/json"),
    ("docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
    ("xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
    ("pptx", "application/vnd.openxmlformats-officedocument.presentationml.presentation"),
    ("pkpass", "application/vnd.apple.pkpass"),
];

/// Standard tapbacks: Linq's name and the emoji it is shown as.
const TAPBACKS: &[(&str, &str)] = &[("love", "❤️"), ("like", "👍"), ("dislike", "👎"), ("laugh", "😂"), ("emphasize", "‼️"), ("question", "❓")];

type Out = Arc<Mutex<Box<dyn std::io::Write + std::marker::Send>>>;

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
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
    let out: Out = Arc::new(Mutex::new(Box::new(std::io::stdout())));
    let plugin = Arc::new(Plugin::new(out));
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let id = message.get("id").cloned();
        let name = message.get("method").and_then(Value::as_str).unwrap_or_default().to_owned();
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        // `configure` before anything else, `stop` last; the rest at once,
        // so a slow send never holds a backfill or a download. The poll
        // stops while it is configured, and starts again after.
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

// --- configuration and memory ---------------------------------------------------

#[derive(Clone)]
struct Config {
    /// Linq's address, ending in `/v3`.
    base: String,
    token: String,
    /// Our line, normalized: what it sends from, and the line whose chats
    /// it reads.
    line: Option<String>,
    /// The plan the member named; `None` for `auto`.
    plan: Option<String>,
    wait: Duration,
    active: Duration,
    idle: Duration,
    quiet: Duration,
    per_minute: usize,
    /// Only a check of what was pasted (`channel.check`): no poll, no state
    /// written, nothing sent.
    check_only: bool,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            base: LINQ.to_owned(),
            token: String::new(),
            line: None,
            plan: None,
            wait: WAIT,
            active: ACTIVE_POLL,
            idle: IDLE_POLL,
            quiet: QUIET_POLL,
            per_minute: BUDGET_PER_MINUTE,
            check_only: false,
        }
    }
}

#[derive(Default)]
struct Memory {
    /// The plan found out from Linq's answers, when it could be.
    detected: Option<PluginTier>,
    /// Restrictions Linq's refusals taught (`2008`, `2011`), each with when:
    /// they hold for [`LEARNED_FOR`].
    learned: Vec<(TierRestriction, Instant)>,
    /// The account's first line, when none is configured.
    line: Option<String>,
    /// What Linq says of our line's reputation, when it needs a word.
    reputation: Option<String>,
    /// The configured line is not one of the account's, or it has none.
    line_note: Option<String>,
    /// The configured line is not one of the account's lines: it needs
    /// setting up (`from_number`), not only a word.
    line_unlisted: bool,
    /// Inbound messages come back with no content: Zero-Day Retention.
    zdr: bool,
    /// Empty inbound messages seen in a row.
    zdr_empties: u32,
    /// The line was refused for its reputation or for being unpublished,
    /// and when: rechecked by `health`, and let go after [`RESTRICTED_FOR`].
    restricted: Option<(String, Instant)>,
    /// The last poll's failure and how many polls in a row failed.
    poll_failure: Option<(String, u32)>,
    /// Chats whose messages failed to read: tries, and when to try again.
    chat_failures: HashMap<String, (u32, Instant)>,
    last_health: Option<(HealthState, Option<String>, PluginTier)>,
    /// When a conversation last moved, for the poll's pace.
    active_at: Option<Instant>,
}

impl Memory {
    /// The plan as best known: the member's, else the one found out, else
    /// pending; with what Linq's refusals taught lately on top. A plan the
    /// member names as having everything (Business, Enterprise) is taken at
    /// its word: nothing is held back here, and Linq's own refusal still
    /// says so if it disagrees.
    fn tier(&self, plan: Option<&str>) -> PluginTier {
        let named = plan.and_then(|plan| named_tier(plan, source::CONFIG));
        if let Some(tier) = named.as_ref().filter(|tier| tier.unavailable.is_empty()) {
            return tier.clone();
        }
        let base = named.or_else(|| self.detected.clone()).unwrap_or_else(pending_tier);
        with_learned(base, &self.learned_at(Instant::now()))
    }

    fn learned_at(&self, now: Instant) -> Vec<TierRestriction> {
        self.learned.iter().filter(|(_, at)| now.saturating_duration_since(*at) < LEARNED_FOR).map(|(restriction, _)| restriction.clone()).collect()
    }

    fn restricted_now(&self) -> Option<&str> {
        self.restricted.as_ref().filter(|(_, at)| at.elapsed() < RESTRICTED_FOR).map(|(note, _)| note.as_str())
    }

    /// Another account's token: nothing known of the old one is kept.
    fn forget_account(&mut self) {
        *self = Memory { active_at: self.active_at, ..Memory::default() };
    }

    fn learn(&mut self, restriction: TierRestriction) {
        let now = Instant::now();
        self.learned.retain(|(known, at)| known.feature != restriction.feature && now.saturating_duration_since(*at) < LEARNED_FOR);
        self.learned.push((restriction, now));
    }
}

/// What a request is for: a poll waits for the budget, and a rate limit on
/// it holds every poll; a backfill waits a little; a send and a probe never
/// wait, and their rate limits hold only their own conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    Poll,
    Backfill,
    Send,
    Probe,
}

/// The requests of the last minute, and a poll rate limit's end.
#[derive(Default)]
struct Budget {
    window: VecDeque<Instant>,
    until: Option<Instant>,
    backoff: Option<Duration>,
}

impl Budget {
    fn trim(&mut self, now: Instant) {
        while self.window.front().is_some_and(|at| now.saturating_duration_since(*at) >= MINUTE) {
            self.window.pop_front();
        }
    }

    fn record(&mut self, now: Instant) {
        self.trim(now);
        self.window.push_back(now);
    }

    /// How long a poll request waits: out a rate limit, or until the oldest
    /// request of a full minute is a minute old.
    fn wait(&mut self, now: Instant, per_minute: usize) -> Option<Duration> {
        if let Some(left) = self.limited_for(now) {
            return Some(left);
        }
        self.trim(now);
        if self.window.len() >= per_minute.max(1) {
            return self.window.front().map(|oldest| (*oldest + MINUTE).saturating_duration_since(now).max(Duration::from_millis(10)));
        }
        None
    }

    /// Linq said to wait: `Retry-After` when it said, else a doubling wait;
    /// either with up to a quarter more.
    fn limited(&mut self, now: Instant, retry: Option<Duration>) {
        let wait = match retry {
            Some(retry) => {
                self.backoff = None;
                retry
            }
            None => {
                let next = self.backoff.map_or(BACKOFF_FIRST, |last| (last * 2).min(BACKOFF_MOST));
                self.backoff = Some(next);
                next
            }
        };
        self.until = Some(now + spread(wait, 4));
    }

    fn ok(&mut self) {
        self.backoff = None;
    }

    fn limited_for(&self, now: Instant) -> Option<Duration> {
        self.until.filter(|until| *until > now).map(|until| until - now)
    }
}

/// Where a chat is read from: just before the newest message read of it,
/// else where the poll that first left it would have read from, else the
/// listing's own reach.
fn read_from(mark: Option<&Mark>, due: Option<i64>, stop_below: i64) -> i64 {
    mark.and_then(|mark| mark.last_at).map(|at| at - OVERLAP_MS).or(due).unwrap_or(stop_below)
}

/// The poll's step for how long since a conversation moved.
fn interval_for(config: &Config, since_active: Option<Duration>) -> Duration {
    match since_active {
        Some(since) if since < ACTIVE_FOR => config.active,
        Some(since) if since < IDLE_FOR => config.idle,
        _ => config.quiet,
    }
}

/// A wait with up to `1/divisor` more, so lines that wait together do not
/// all come back at once.
fn spread(wait: Duration, divisor: u128) -> Duration {
    let room = u64::try_from(wait.as_millis() / divisor.max(1)).unwrap_or(u64::MAX);
    if room == 0 {
        return wait;
    }
    let noise = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| u64::from(since.subsec_nanos()));
    wait + Duration::from_millis(noise % (room + 1))
}

// --- the journal of sends ---------------------------------------------------

/// One idempotency key: when it was first and last tried, Linq's message id
/// once known, the chat it went to, and the files it uploaded (never
/// uploaded twice).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Entry {
    first_at: i64,
    last_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chat: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    attachments: Vec<String>,
    #[serde(default)]
    voice: bool,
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

    fn save(&mut self) {
        let horizon = now_ms() - JOURNAL_MS;
        self.entries.retain(|_, entry| entry.last_at >= horizon);
        let Some(path) = &self.path else { return };
        if let Err(err) = write_whole(path, &serde_json::to_vec(&self.entries).unwrap_or_default()) {
            log(&format!("sends.json could not be written: {err}; a resend after a restart may not be recognised"));
        }
    }

    fn claimed(&self) -> HashSet<String> {
        self.entries.values().filter_map(|entry| entry.id.clone()).filter(|id| !id.is_empty()).collect()
    }
}

/// Written to a temporary file (never through a link), synced, then moved
/// into place.
fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temporary = path.with_extension("json.tmp");
    let _ = std::fs::remove_file(&temporary);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(NO_FOLLOW).mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::rename(&temporary, path)
}

// --- the cursor ------------------------------------------------------------------

/// `state/cursor.json`: what was seen, bounded; how far chats were listed;
/// each chat as last read; which chat each 1:1 handle is; and the line
/// those chats are on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Cursor {
    /// The configured line the chats and handles are of: another line's
    /// chat ids are never sent into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    line: Option<String>,
    /// The newest chat `updated_at` read through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    high_water: Option<i64>,
    /// Nothing from before this is given: the first poll, less slack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    floor: Option<i64>,
    #[serde(default)]
    chats: BTreeMap<String, Mark>,
    #[serde(default)]
    handles: BTreeMap<String, String>,
    /// Message ids, reaction keys and status keys, oldest first.
    #[serde(default)]
    seen: VecDeque<String>,
    /// Chats that moved and are not read yet (more than a poll reads, or
    /// waiting out a failure): read by id, so the listing never has to
    /// reach back for them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    due: BTreeMap<String, Due>,
    /// The ids of messages swallowed as pairing claims, with when: kept
    /// with the cursor, so a claim read again after a restart (a poll's
    /// overlap, a backfill) is never passed on.
    #[serde(default, skip_serializing_if = "Swallowed::is_empty")]
    swallowed: Swallowed,
}

/// A chat to read by id, and from when: what the poll that first left it
/// would have read from, so a chat never read before is read from there,
/// however far the listing has moved on since.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Due {
    #[serde(flatten)]
    chat: ChatInfo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    since: Option<i64>,
}

/// One chat as last read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Mark {
    updated_at: i64,
    /// The newest message time read in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_at: Option<i64>,
    #[serde(default)]
    group: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    service: Option<String>,
    /// Linq's chat health: `HEALTHY`, `AT_RISK`, `CRITICAL` or `OPTED_OUT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    health: Option<String>,
}

#[derive(Default)]
struct Inbound {
    path: Option<PathBuf>,
    cursor: Cursor,
    seen: HashSet<String>,
    /// Changed since it was last written.
    dirty: bool,
    /// Times `cursor.json` was written.
    writes: u64,
}

impl Inbound {
    fn load(path: PathBuf) -> Inbound {
        let cursor: Cursor = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|err| {
                log(&format!("cursor.json is not readable ({err}); starting from now"));
                let _ = std::fs::rename(&path, path.with_extension("json.unreadable"));
                Cursor::default()
            }),
            Err(_) => Cursor::default(),
        };
        let seen = cursor.seen.iter().cloned().collect();
        Inbound { path: Some(path), cursor, seen, dirty: false, writes: 0 }
    }

    /// The chats and handles are another line's: forgotten.
    fn on_line(&mut self, line: Option<&str>) {
        if self.cursor.line.as_deref() == line {
            return;
        }
        if !self.cursor.chats.is_empty() || !self.cursor.handles.is_empty() {
            log("the line it sends from changed; its chats are read afresh");
        }
        // Read afresh from now: another line's history is not news. The
        // seen ids are kept.
        self.cursor.line = line.map(str::to_owned);
        self.cursor.chats.clear();
        self.cursor.handles.clear();
        self.cursor.due.clear();
        self.cursor.high_water = None;
        self.cursor.floor = Some(now_ms().saturating_sub(FRESH_SLACK_MS));
        self.dirty = true;
    }

    /// A chat to read by id on a later poll, from `since`: the earliest
    /// `since` it was left with, and the newest of the chat.
    fn defer(&mut self, chat: &ChatInfo, since: i64) {
        let kept = self.cursor.due.get(&chat.id);
        let since = kept.and_then(|kept| kept.since).map_or(since, |kept| kept.min(since));
        let chat = match kept {
            Some(kept) if kept.chat.updated_at > chat.updated_at => kept.chat.clone(),
            _ => chat.clone(),
        };
        let due = Due { chat, since: Some(since) };
        if self.cursor.due.get(&due.chat.id) != Some(&due) {
            self.cursor.due.insert(due.chat.id.clone(), due);
            self.dirty = true;
        }
        while self.cursor.due.len() > CHATS_MOST {
            self.cursor.due.pop_first();
        }
    }

    fn undefer(&mut self, chat: &str) {
        if self.cursor.due.remove(chat).is_some() {
            self.dirty = true;
        }
    }

    /// A chat's mark changed by `change`; dirty only when it did change.
    fn update_mark(&mut self, chat: &str, change: impl FnOnce(&mut Mark)) {
        let before = self.cursor.chats.get(chat);
        let mut mark = before.cloned().unwrap_or_default();
        change(&mut mark);
        if before != Some(&mark) {
            self.cursor.chats.insert(chat.to_owned(), mark);
            self.dirty = true;
        }
    }

    fn set_high_water(&mut self, high: i64) {
        if self.cursor.high_water != Some(high) {
            self.cursor.high_water = Some(high);
            self.dirty = true;
        }
    }

    /// Whether `key` is new; remembered, the oldest forgotten past
    /// [`SEEN_MOST`].
    fn see(&mut self, key: &str) -> bool {
        if key.is_empty() || !self.seen.insert(key.to_owned()) {
            return false;
        }
        self.cursor.seen.push_back(key.to_owned());
        self.dirty = true;
        while self.cursor.seen.len() > SEEN_MOST {
            if let Some(old) = self.cursor.seen.pop_front() {
                self.seen.remove(&old);
            }
        }
        true
    }

    fn remember_handle(&mut self, handle: &str, chat: &str) {
        let handle = normal_address(handle);
        if handle.is_empty() {
            return;
        }
        if self.cursor.handles.get(&handle).map(String::as_str) == Some(chat) {
            return;
        }
        self.cursor.handles.insert(handle, chat.to_owned());
        self.dirty = true;
        while self.cursor.handles.len() > HANDLES_MOST {
            self.cursor.handles.pop_first();
        }
    }

    fn forget_handle(&mut self, handle: &str) {
        if self.cursor.handles.remove(&normal_address(handle)).is_some() {
            self.dirty = true;
        }
    }

    /// At most [`CHATS_MOST`] chats: the least recently updated go.
    fn bound(&mut self) {
        let over = self.cursor.chats.len().saturating_sub(CHATS_MOST);
        if over == 0 {
            return;
        }
        let mut by_age: Vec<(i64, String)> = self.cursor.chats.iter().map(|(id, mark)| (mark.updated_at, id.clone())).collect();
        by_age.sort();
        for (_, id) in by_age.into_iter().take(over) {
            self.cursor.chats.remove(&id);
        }
        self.dirty = true;
    }
}

// --- the plugin -------------------------------------------------------------

struct Plugin {
    config: Mutex<Arc<Config>>,
    memory: Mutex<Memory>,
    /// Held across a send, so sends go one at a time, in order.
    journal: tokio::sync::Mutex<Journal>,
    out: Out,
    inbound: Mutex<Inbound>,
    /// Held while `cursor.json` is written.
    saving: Mutex<()>,
    /// Polls never overlap.
    polling: tokio::sync::Mutex<()>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    /// Wakes the poll at once (after a send).
    wake: Notify,
    budget: Mutex<Budget>,
    /// Conversations Linq rate limited on a send, by their key, and until
    /// when: only that conversation waits.
    holds: Mutex<HashMap<String, Instant>>,
    /// Claiming the line by a phrase the member texts to it. The ids of
    /// the messages it swallowed are kept in the cursor
    /// (`Cursor::swallowed`).
    pairing: CodePairing,
}

/// Whom a send is for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Recipient {
    Direct(String),
    Group(String),
}

impl Recipient {
    fn of(to: &Target, conversation: Option<&pill_plugin::protocol::ConversationRef>) -> Result<Recipient, Fail> {
        let group = conversation.is_some_and(|conversation| conversation.kind == ConversationKind::Group) || to.kind == Address::GroupId;
        if !group {
            let address = normal_address(&to.address);
            if address.is_empty() {
                return Err(fail(code::INVALID_PARAMS, "a send to no one"));
            }
            return Ok(Recipient::Direct(address));
        }
        let raw = conversation.filter(|conversation| conversation.kind == ConversationKind::Group).map_or(to.address.as_str(), |conversation| conversation.key.as_str()).trim();
        let id = raw.strip_prefix("group:").unwrap_or(raw).trim();
        Ok(Recipient::Group(path_id(id)?.to_owned()))
    }

    fn key(&self) -> String {
        match self {
            Recipient::Direct(address) => address.clone(),
            Recipient::Group(id) => format!("group:{id}"),
        }
    }
}

/// One Linq request a send becomes.
#[derive(Debug)]
enum Unit {
    /// One message: text and files, in order, never two texts in a row.
    Message(Vec<OutPart>),
    /// A native voice memo.
    Voice(Media),
    Reaction { to: String, emoji: String, remove: bool },
}

#[derive(Debug)]
enum OutPart {
    Text(String),
    Media(Media),
}

#[derive(Debug)]
enum Media {
    /// An https address Linq fetches itself (10 MB at most).
    Url(String),
    /// A file the host put where this plugin may read it.
    Path { path: PathBuf, name: String, mime: String },
    Data { bytes: Vec<u8>, name: String, mime: String },
}

impl Unit {
    /// The files it uploads, in order.
    fn uploads(&self) -> Vec<&Media> {
        match self {
            Unit::Message(parts) => parts
                .iter()
                .filter_map(|part| match part {
                    OutPart::Media(media) if !matches!(media, Media::Url(_)) => Some(media),
                    _ => None,
                })
                .collect(),
            Unit::Voice(media) if !matches!(media, Media::Url(_)) => vec![media],
            _ => Vec::new(),
        }
    }

    /// The tier feature it needs, for a refusal Linq gives for the plan.
    fn feature(&self, to: &Recipient) -> &'static str {
        match (self, to) {
            (Unit::Reaction { .. }, _) => "reaction",
            (Unit::Voice(_), _) => "voice_note",
            (_, Recipient::Group(_)) => "group_reply",
            (Unit::Message(parts), _) if parts.iter().any(|part| matches!(part, OutPart::Media(_))) => "media",
            _ => "direct_dm",
        }
    }
}

enum Outcome {
    Accepted(String),
    Uncertain,
}

/// What one post to Linq came to.
enum Posted {
    Id { id: String, chat: Option<String> },
    Uncertain(String),
    Failed(Fail),
}

impl Plugin {
    fn new(out: Out) -> Plugin {
        Plugin {
            config: Mutex::new(Arc::new(Config::default())),
            memory: Mutex::default(),
            journal: tokio::sync::Mutex::default(),
            out,
            inbound: Mutex::default(),
            saving: Mutex::new(()),
            polling: tokio::sync::Mutex::new(()),
            tasks: Mutex::default(),
            wake: Notify::new(),
            budget: Mutex::default(),
            holds: Mutex::default(),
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
        let bad = |err: serde_json::Error| fail(code::INVALID_PARAMS, err.to_string());
        match name {
            method::CONFIGURE => self.configure(serde_json::from_value(params).map_err(bad)?).await,
            method::HEALTH => Ok(self.health().await),
            method::SEND => self.send(serde_json::from_value(params).map_err(bad)?).await,
            method::EDIT => self.edit(serde_json::from_value(params).map_err(bad)?).await,
            method::RESOLVE => {
                // Linq reaches any number or address, by iMessage, RCS or
                // SMS; the host has already checked the address's form.
                let kind = params.pointer("/address/kind").and_then(Value::as_str).unwrap_or_default();
                match kind {
                    "phone" | "email" | "group_id" => Ok(json!({ "reachable": true })),
                    other => Ok(json!({ "reachable": false, "reason": format!("Linq reaches no {other} addresses") })),
                }
            }
            method::FETCH_MEDIA => self.fetch_media(serde_json::from_value(params).map_err(bad)?).await,
            method::BACKFILL => self.backfill(serde_json::from_value(params).map_err(bad)?).await,
            method::SET_PROFILE_PHOTO => {
                let photo: SetProfilePhoto = serde_json::from_value(params).map_err(bad)?;
                let result = self.set_profile_photo(photo).await?;
                Ok(serde_json::to_value(result).unwrap_or_default())
            }
            method::PAIR_START => self.pair_start().await,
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
        let secret = |name: &str| configure.secrets.get(name).and_then(Value::as_str).map(str::trim).unwrap_or_default().to_owned();
        let setting = |name: &str| configure.settings.get(name).and_then(Value::as_str).map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned);
        // A test may shorten the waits and widen the budget; none is a
        // member's setting.
        let number = |name: &str| configure.settings.get(name).and_then(|value| value.as_u64().or_else(|| value.as_str().and_then(|text| text.parse().ok()))).filter(|n| *n > 0);
        let ms = |name: &str, or: Duration| number(name).map_or(or, Duration::from_millis);
        let own = configure.own_address.filter(|own| own.kind == Address::Phone).map(|own| own.address);
        let base = setting("base_url").unwrap_or_else(|| LINQ.to_owned());
        let base = base.trim_end_matches('/');
        let base = if base.ends_with("/v3") { base.to_owned() } else { format!("{base}/v3") };
        parse(&base).map_err(|why| invalid_setting("base_url", format!("base_url: {why}")))?;
        let plan = setting("plan").map(|plan| normal_plan(&plan)).filter(|plan| !plan.is_empty() && plan != "auto");
        if let Some(plan) = &plan {
            if named_tier(plan, source::CONFIG).is_none() {
                return Err(invalid_setting("plan", format!("plan {plan:?} is not one of auto, sandbox, hobby, business or enterprise")));
            }
        }
        let config = Config {
            base,
            token: secret("api_token"),
            line: setting("from_number").or(own).map(|line| normal_address(&line)).filter(|line| line.starts_with('+')),
            plan,
            wait: ms("timeout_ms", WAIT),
            active: ms("poll_active_ms", ACTIVE_POLL),
            idle: ms("poll_idle_ms", IDLE_POLL),
            quiet: ms("poll_quiet_ms", QUIET_POLL),
            per_minute: number("poll_budget_per_minute").map_or(BUDGET_PER_MINUTE, |n| usize::try_from(n).unwrap_or(usize::MAX)),
            check_only: configure.check_only,
        };
        let check_only = config.check_only;
        let line = config.line.clone();
        let account_changed = {
            let mut current = locked(&self.config);
            let changed = current.token != config.token;
            *current = Arc::new(config);
            changed
        };
        {
            let mut memory = locked(&self.memory);
            if account_changed {
                memory.forget_account();
            }
            // What refusals taught was of the settings before.
            memory.learned.clear();
            memory.restricted = None;
        }
        locked(&self.holds).clear();
        // A phrase given out under the settings before claims nothing now.
        self.pairing.cancel();
        // A check writes nothing: no journal, no cursor.
        if check_only {
            return Ok(json!({}));
        }
        if !configure.data_dir.is_empty() {
            let dir = PathBuf::from(&configure.data_dir).join("state");
            std::fs::create_dir_all(&dir).map_err(|err| fail(code::PROVIDER, format!("{}: {err}", dir.display())))?;
            *self.journal.lock().await = Journal::load(dir.join("sends.json"));
            let path = dir.join("cursor.json");
            if locked(&self.inbound).path.as_ref() != Some(&path) {
                *locked(&self.inbound) = Inbound::load(path);
            }
        }
        // Another line: its chats are other chats, never sent into.
        let moved = {
            let mut inbound = locked(&self.inbound);
            let before = inbound.cursor.line.clone();
            inbound.on_line(line.as_deref());
            before != line
        };
        if moved {
            locked(&self.memory).chat_failures.clear();
            self.save_inbound();
        }
        Ok(json!({}))
    }

    /// Our line: the configured one, else the account's first.
    fn line(&self, config: &Config) -> Option<String> {
        config.line.clone().or_else(|| locked(&self.memory).line.clone())
    }

    fn tier(&self, config: &Config) -> PluginTier {
        locked(&self.memory).tier(config.plan.as_deref())
    }

    async fn health(&self) -> Value {
        let config = self.config();
        if config.token.is_empty() {
            let health = Health { error_kind: Some("missing_fields".into()), invalid: vec!["api_token".into()], ..Health::of(HealthState::NeedsSetup, Some("Linq's API token is not set".into())) };
            return self.said_health(health);
        }
        let probing = Config { wait: config.wait.min(PROBE_WAIT), ..(*config).clone() };
        let numbers = match self.call(&probing, "GET", "/phone_numbers", None, &[], Use::Probe).await {
            Err(net) => {
                let health = Health { error_kind: Some("unreachable".into()), detail: Some(net.words().to_owned()), ..Health::of(HealthState::Failing, Some("Linq could not be reached. Check the connection and try again.".into())) };
                return self.said_health(health);
            }
            Ok((status @ (401 | 403), _, said)) => {
                let health = Health {
                    error_kind: Some("auth_failed".into()),
                    invalid: vec!["api_token".into()],
                    detail: Some(format!("Linq answered {status}: {}", words(&said))),
                    ..Health::of(HealthState::NeedsSetup, Some("Linq refused the API token".into()))
                };
                return self.said_health(health);
            }
            Ok((429, headers, said)) => {
                let wait = retry_after(&headers, &said).unwrap_or(60_000);
                let tier = self.tier(&config);
                let health = Health {
                    tier: Some(tier),
                    error_kind: Some("rate_limited".into()),
                    retry_after_ms: Some(wait),
                    detail: Some(format!("Linq answered 429: {}", words(&said))),
                    ..Health::of(HealthState::Degraded, Some(format!("Linq is rate limiting this account; reads resume in {} s", wait.div_ceil(1000))))
                };
                return self.said_health(health);
            }
            Ok((status, _, said)) if !(200..300).contains(&status) => {
                let health = Health { error_kind: Some("provider_error".into()), detail: Some(format!("Linq answered {status}: {}", words(&said))), ..Health::of(HealthState::Failing, Some("Linq answered with an error. Try again shortly.".into())) };
                return self.said_health(health);
            }
            Ok((_, _, said)) => said,
        };
        let from = self.line(&config).or_else(|| first_line(&numbers));
        let query = from.as_ref().map_or_else(String::new, |line| format!("&from={}", encoded(line)));
        let chats = match self.call(&probing, "GET", &format!("/chats?limit=1{query}"), None, &[], Use::Probe).await {
            Ok((200..=299, _, said)) => Some(said),
            _ => None,
        };
        let detected = detect_tier(&numbers, chats.as_ref());
        let lines: Vec<String> = lines_of(&numbers).into_iter().filter_map(|row| text_of(row, "phone_number")).map(|number| normal_address(&number)).collect();
        let not_a_line = config.line.as_ref().is_some_and(|line| !lines.is_empty() && !lines.contains(line));
        let line_note = match &config.line {
            _ if lines.is_empty() => Some("The Linq account has no lines yet: add one in the Linq dashboard.".to_owned()),
            Some(line) if !lines.contains(line) => Some(format!("from_number {line} is not a line on this Linq account (its lines: {}); set it to one of them.", lines.join(", "))),
            _ => None,
        };
        // A line Linq lists as active and in good standing is no longer
        // restricted.
        let line_fine = from.as_deref().and_then(|line| line_row(&numbers, line)).is_some_and(line_healthy);
        {
            let mut memory = locked(&self.memory);
            if config.line.is_none() {
                memory.line = first_line(&numbers);
            }
            memory.reputation = reputation_note(&numbers, from.as_deref());
            memory.line_note = line_note;
            memory.line_unlisted = not_a_line;
            if line_fine {
                memory.restricted = None;
            }
            if detected.is_some() {
                memory.detected = detected;
            }
        }
        let (state, reason, tier) = {
            let memory = locked(&self.memory);
            let (state, reason) = standing(&memory);
            (state, reason, memory.tier(config.plan.as_deref()))
        };
        let account = account_lines(&numbers, &tier);
        // Our own line: the one set, else the account's only one.
        let own = match (&config.line, account.as_slice()) {
            (Some(line), _) if !not_a_line => Some(line.clone()),
            (None, [only]) => Some(only.address.clone()),
            _ => None,
        };
        let detail = {
            let memory = locked(&self.memory);
            let failed = failure_detail(&memory);
            // Every word kept where the reason is cut short.
            failed.or_else(|| reason.clone().filter(|reason| reason.chars().count() > REASON_MOST))
        };
        let health = Health {
            tier: Some(tier.clone()),
            account_label: (tier.id != "unknown").then(|| format!("Linq {}", tier.label)),
            own_address: own.map(|address| Target { kind: Address::Phone, address }),
            lines: account,
            detail,
            ..with_line_trouble(Health::of(state, reason.map(|reason| plain(&reason))), not_a_line)
        };
        self.said_health(health)
    }

    /// A health answer, remembered for a later `health_changed`.
    fn said_health(&self, health: Health) -> Value {
        if let Some(tier) = &health.tier {
            locked(&self.memory).last_health = Some((health.state, health.reason.clone(), tier.clone()));
        }
        json!(health)
    }

    /// `pair_start`: a fresh phrase the member texts to the line from their
    /// own phone. Nothing is ever sent from the line for it.
    async fn pair_start(&self) -> Result<Value, Fail> {
        let config = self.config();
        if config.token.is_empty() {
            return Err(fail(code::AUTH_FAILED, "Linq's API token is not set"));
        }
        let to = self.line(&config);
        let show = self.pairing.start(to, PAIR_TTL).map_err(|why| fail(code::PROVIDER, why))?;
        Ok(json!({ "show": show }))
    }

    /// Whether a message in is the pairing phrase: claimed (swallowed, and
    /// remembered so a backfill never gives it), voided in a group, or
    /// nothing to do with pairing. `line`: the line it came to.
    fn is_claim(&self, message: &Received, line: Option<&str>) -> bool {
        let now = now_ms();
        // Swallowed before, by this process or one before a restart.
        if message.id.as_deref().is_some_and(|id| locked(&self.inbound).cursor.swallowed.contains(id, now)) {
            return true;
        }
        let Some(text) = claim_text(message) else { return false };
        let own = line.map(|line| Target { kind: Address::Phone, address: line.to_owned() });
        let group = message.kind() == ConversationKind::Group;
        match self.pairing.try_match(&text, group, message.from.clone(), own, message.from_name.clone()) {
            MatchOutcome::Claimed => {
                if let Some(id) = &message.id {
                    let mut inbound = locked(&self.inbound);
                    inbound.cursor.swallowed.insert(id, now);
                    inbound.dirty = true;
                }
                // Kept at once: pairing writes the line's own address, which
                // starts the channel again and reads this span again.
                self.save_inbound();
                log("the line was claimed by its pairing phrase; the message is not passed on");
                true
            }
            MatchOutcome::VoidedInGroup => {
                log("the pairing phrase was sent in a group chat: it is void, and claims nothing");
                false
            }
            MatchOutcome::NotClaim => false,
        }
    }

    /// Tells the host when what it was last told changed: the line degraded
    /// (Zero-Day Retention, a restriction) or a refusal taught the plan.
    fn health_changed(&self) {
        let config = self.config();
        let now = {
            let memory = locked(&self.memory);
            let (state, reason) = standing(&memory);
            (state, reason, memory.tier(config.plan.as_deref()))
        };
        let changed = {
            let mut memory = locked(&self.memory);
            if memory.last_health.as_ref() == Some(&now) {
                false
            } else {
                memory.last_health = Some(now.clone());
                true
            }
        };
        if changed {
            let (state, reason, tier) = now;
            let (unlisted, detail) = {
                let memory = locked(&self.memory);
                (memory.line_unlisted, failure_detail(&memory))
            };
            self.notify(method::HEALTH_CHANGED, Health { tier: Some(tier), detail, ..with_line_trouble(Health::of(state, reason), unlisted) });
        }
    }

    /// What a refusal teaches: the plan's restrictions, or a line Linq
    /// will not send from.
    fn learn(&self, failed: &Fail, feature: &str) {
        let taught = {
            let mut memory = locked(&self.memory);
            match linq_code_of(failed) {
                Some(2008) => {
                    memory.learn(TierRestriction::new("proactive_outbound", "Message contacts first", "Linq refused a first message to this contact: a Sandbox line reaches only contacts who texted it first or are allowlisted, and a Hobby line up to 20 contacts"));
                    true
                }
                Some(2011) => {
                    memory.learn(TierRestriction::new(feature, feature_label(feature), &format!("Linq says this is not available for this account or plan: {}", failed.message)));
                    true
                }
                Some(2027) => {
                    memory.restricted = Some(("Linq restricts this line from sending because of its reputation.".into(), Instant::now()));
                    true
                }
                Some(2033) => {
                    memory.restricted = Some(("This phone number is unpublished, so Linq rejects sends from it.".into(), Instant::now()));
                    true
                }
                _ => false,
            }
        };
        if taught {
            self.health_changed();
        }
    }

    /// A conversation Linq rate limited on a send waits out its own hold;
    /// every other conversation, and the poll, go on.
    fn rate_check(&self, key: &str) -> Result<(), Fail> {
        let now = Instant::now();
        let mut holds = locked(&self.holds);
        holds.retain(|_, until| *until > now);
        match holds.get(key) {
            Some(until) => Err(rate_limited(u64::try_from((*until - now).as_millis()).unwrap_or(u64::MAX).max(1), None)),
            None => Ok(()),
        }
    }

    /// A send's rate limit, held for its conversation only.
    fn hold(&self, key: &str, failed: &Fail) {
        if failed.code != code::RATE_LIMITED {
            return;
        }
        let ms = failed.data.as_ref().and_then(|data| data.get("retry_after_ms")).and_then(Value::as_u64).unwrap_or(60_000);
        let now = Instant::now();
        let mut holds = locked(&self.holds);
        holds.retain(|_, until| *until > now);
        if holds.len() >= HANDLES_MOST {
            holds.clear();
        }
        holds.insert(key.to_owned(), now + spread(Duration::from_millis(ms), 4));
    }

    /// One request to Linq, counted in the budget. A poll waits for the
    /// budget; a backfill waits at most [`BACKFILL_BUDGET_WAIT`]. A rate
    /// limit on either holds the poll; on a send, only its conversation
    /// (see [`Plugin::hold`]).
    async fn call(&self, config: &Config, method: &str, path: &str, body: Option<Value>, extra: &[(&str, &str)], purpose: Use) -> Result<(u16, HeaderMap, Value), Net> {
        let reading = matches!(purpose, Use::Poll | Use::Backfill);
        if reading {
            // A backfill takes at most half the minute's requests: the poll
            // always has the rest.
            let cap = if purpose == Use::Backfill { (config.per_minute / 2).max(1) } else { config.per_minute };
            loop {
                let wait = locked(&self.budget).wait(Instant::now(), cap);
                match wait {
                    Some(wait) if purpose == Use::Backfill && wait > BACKFILL_BUDGET_WAIT => return Err(Net::NotSent(format!("Linq's request budget is spent for {} s", wait.as_secs()))),
                    Some(wait) => tokio::time::sleep(wait).await,
                    None => break,
                }
            }
        }
        locked(&self.budget).record(Instant::now());
        let answered = api(config, method, path, body, extra).await?;
        if reading {
            let mut budget = locked(&self.budget);
            if answered.0 == 429 || linq_code(&answered.2) == Some(1007) {
                let retry = retry_after(&answered.1, &answered.2).map(Duration::from_millis);
                budget.limited(Instant::now(), retry);
            } else if (200..300).contains(&answered.0) {
                budget.ok();
            }
        }
        Ok(answered)
    }

    // --- in -----------------------------------------------------------------

    fn start_inbound(self: &Arc<Self>) {
        let config = self.config();
        if config.token.is_empty() || config.check_only {
            return;
        }
        locked(&self.memory).active_at = Some(Instant::now());
        let poll = tokio::spawn(self.clone().poll_loop(config));
        locked(&self.tasks).push(poll);
    }

    fn stop_inbound(&self) {
        let tasks: Vec<JoinHandle<()>> = locked(&self.tasks).drain(..).collect();
        if tasks.is_empty() {
            return;
        }
        for task in tasks {
            task.abort();
        }
        self.save_inbound();
    }

    /// `cursor.json` written whole, only when something in it changed.
    fn save_inbound(&self) {
        let _saving = locked(&self.saving);
        let (path, cursor) = {
            let mut inbound = locked(&self.inbound);
            // Claims swallowed past their hold are let go.
            if inbound.cursor.swallowed.prune(now_ms()) {
                inbound.dirty = true;
            }
            let Some(path) = inbound.path.clone().filter(|_| inbound.dirty) else { return };
            inbound.dirty = false;
            (path, inbound.cursor.clone())
        };
        match write_whole(&path, &serde_json::to_vec(&cursor).unwrap_or_default()) {
            Ok(()) => locked(&self.inbound).writes += 1,
            Err(err) => {
                log(&format!("cursor.json could not be written: {err}; after a restart recent messages may be read again"));
                locked(&self.inbound).dirty = true;
            }
        }
    }

    /// Polls Linq while it is configured, at the pace activity sets.
    async fn poll_loop(self: Arc<Self>, config: Arc<Config>) {
        let mut backoff: Option<Duration> = None;
        loop {
            let polled = self.poll_once(&config).await;
            self.polled(&polled);
            match polled {
                Ok(moved) => {
                    backoff = None;
                    if moved {
                        locked(&self.memory).active_at = Some(Instant::now());
                    }
                }
                Err(failed) => {
                    log(&format!("a poll of Linq failed: {}", failed.message));
                    backoff = match failed.code {
                        // Its wait is already in the budget.
                        code::RATE_LIMITED => None,
                        code::AUTH_FAILED => Some(MINUTE),
                        _ => Some(backoff.map_or(BACKOFF_FIRST, |last| (last * 2).min(BACKOFF_MOST))),
                    };
                }
            }
            let wait = self.next_wait(&config, Instant::now()).max(backoff.unwrap_or_default());
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = self.wake.notified() => {}
            }
        }
    }

    /// A poll's outcome kept for health: failures in a row are shown once
    /// there are [`POLL_FAILS_SHOWN`]; a rate limit is not a failure.
    fn polled(&self, polled: &Result<bool, Fail>) {
        let shown = {
            let mut memory = locked(&self.memory);
            let before = memory.poll_failure.as_ref().is_some_and(|(_, times)| *times >= POLL_FAILS_SHOWN);
            match polled {
                Ok(_) => memory.poll_failure = None,
                Err(failed) if failed.code == code::RATE_LIMITED => {}
                Err(failed) => {
                    let times = memory.poll_failure.as_ref().map_or(0, |(_, times)| *times) + 1;
                    memory.poll_failure = Some((failed.message.clone(), times));
                }
            }
            before != memory.poll_failure.as_ref().is_some_and(|(_, times)| *times >= POLL_FAILS_SHOWN)
        };
        if shown {
            self.health_changed();
        }
    }

    fn next_wait(&self, config: &Config, now: Instant) -> Duration {
        let since = locked(&self.memory).active_at.map(|at| now.saturating_duration_since(at));
        let mut wait = interval_for(config, since);
        let budget = locked(&self.budget);
        if let Some(left) = budget.limited_for(now) {
            wait = wait.max(left);
        }
        spread(wait, 10)
    }

    /// One look: the chats that moved, then what is new in each. Whether a
    /// conversation moved. One chat that cannot be read never holds the
    /// others: it waits out its own retry, and one Linq says is gone is
    /// passed over after [`CHAT_GONE_TRIES`]. Only a rate limit or a refused
    /// token ends the look early, keeping what was read before it.
    async fn poll_once(&self, config: &Config) -> Result<bool, Fail> {
        let _one = self.polling.lock().await;
        let started = now_ms();
        let (high_water, floor) = {
            let mut inbound = locked(&self.inbound);
            let floor = match inbound.cursor.floor {
                Some(floor) => floor,
                None => {
                    inbound.cursor.floor = Some(started - FRESH_SLACK_MS);
                    inbound.dirty = true;
                    started - FRESH_SLACK_MS
                }
            };
            (inbound.cursor.high_water, floor)
        };
        let line = self.line(config);
        let stop_below = high_water.map_or(floor, |high| high - OVERLAP_MS);
        let listed = self.list_chats(config, line.as_deref(), None, stop_below, Use::Poll).await?;
        // Each with what was read of it and where to read it from.
        let mut changed: Vec<(ChatInfo, Option<Mark>, i64)> = Vec::new();
        let mut top = high_water.unwrap_or(i64::MIN);
        {
            let mut inbound = locked(&self.inbound);
            for chat in &listed.rows {
                top = top.max(chat.updated_at);
                if !chat.group {
                    if let [only] = chat.participants.as_slice() {
                        inbound.remember_handle(&only.address, &chat.id);
                    }
                }
                let mark = inbound.cursor.chats.get(&chat.id).cloned();
                // A chat left to read is read, never marked read here.
                let due = inbound.cursor.due.get(&chat.id).map(|due| due.since);
                let newer = due.is_some()
                    || match &mark {
                        Some(mark) => chat.updated_at > mark.updated_at,
                        None => chat.updated_at >= stop_below,
                    };
                if newer {
                    let since = read_from(mark.as_ref(), due.flatten(), stop_below);
                    changed.push((chat.clone(), mark, since));
                } else {
                    let known = mark.is_some();
                    inbound.update_mark(&chat.id, |mark| {
                        if !known {
                            mark.updated_at = chat.updated_at;
                            mark.last_at = Some(chat.updated_at);
                        }
                        chat.mark_onto(mark);
                    });
                }
            }
        }
        // Cut short: the listing goes on from the newest chat next time; the
        // chats past its pages are read when they move again.
        if listed.truncated {
            if let Some(oldest) = listed.rows.iter().map(|chat| chat.updated_at).min() {
                log(&format!("the chat list ran past {CHAT_PAGES_MOST} pages; chats that moved before {oldest} and after {stop_below} are read when they move again"));
            }
        }
        // Chats left from earlier polls, read by id: those not listed this
        // time, still newer than what was read of them.
        {
            let mut inbound = locked(&self.inbound);
            let due: Vec<Due> = inbound.cursor.due.values().cloned().collect();
            for Due { chat, since } in due {
                if changed.iter().any(|(listed, _, _)| listed.id == chat.id) {
                    continue;
                }
                let mark = inbound.cursor.chats.get(&chat.id).cloned();
                if mark.as_ref().is_none_or(|mark| chat.updated_at > mark.updated_at) {
                    let since = read_from(mark.as_ref(), since, stop_below);
                    changed.push((chat, mark, since));
                } else {
                    inbound.undefer(&chat.id);
                }
            }
        }
        let moved = !changed.is_empty();
        let ready_at = Instant::now();
        let (ready, waiting): (Vec<_>, Vec<_>) = {
            let memory = locked(&self.memory);
            changed.into_iter().partition(|(chat, _, _)| memory.chat_failures.get(&chat.id).is_none_or(|(_, again)| *again <= ready_at))
        };
        let (this_tick, later) = ready.split_at(ready.len().min(CHATS_PER_TICK));
        // Chats not read this time are read by id later.
        let mut unfinished: Vec<(ChatInfo, i64)> = later.iter().chain(waiting.iter()).map(|(chat, _, since)| (chat.clone(), *since)).collect();
        let mut contents: Vec<bool> = Vec::new();
        let mut stopped: Option<Fail> = None;
        for (n, (chat, mark, since)) in this_tick.iter().enumerate() {
            let first = mark.is_none();
            let since = *since;
            let read = match self.list_messages(config, &chat.id, Some(since), Use::Poll).await {
                Ok(read) => {
                    locked(&self.memory).chat_failures.remove(&chat.id);
                    read
                }
                Err(failed) if matches!(failed.code, code::RATE_LIMITED | code::AUTH_FAILED) => {
                    unfinished.extend(this_tick[n..].iter().map(|(chat, _, since)| (chat.clone(), *since)));
                    stopped = Some(failed);
                    break;
                }
                Err(failed) => {
                    if self.chat_failed(chat, &failed) {
                        locked(&self.inbound).undefer(&chat.id);
                    } else {
                        unfinished.push((chat.clone(), since));
                    }
                    continue;
                }
            };
            let mut newest = mark.as_ref().and_then(|mark| mark.last_at);
            let mut received = Vec::new();
            let mut statuses = Vec::new();
            {
                let mut inbound = locked(&self.inbound);
                for row in &read.rows {
                    let at = time_of(row);
                    let recent = at.is_none_or(|at| at >= since);
                    if let Some(at) = at.filter(|_| recent) {
                        newest = Some(newest.map_or(at, |newest| newest.max(at)));
                    }
                    for (key, reaction) in reactions_of(row, chat) {
                        // A chat read for the first time gives only the
                        // reactions on its recent messages.
                        if inbound.see(&key) && (recent || !first) {
                            received.push(reaction);
                        }
                    }
                    if !recent {
                        continue;
                    }
                    match read_message(row, chat) {
                        Read::Message(message) => {
                            if inbound.see(message.id.as_deref().unwrap_or_default()) {
                                received.push(*message);
                                contents.push(false);
                            }
                        }
                        Read::Empty { id } => {
                            if inbound.see(&format!("{id}:empty")) {
                                contents.push(true);
                            }
                        }
                        Read::Ours { id, state: Some(state), transport } => {
                            if inbound.see(&format!("{id}:s:{}", state_name(state))) {
                                statuses.push(Status { id, state, error: None, transport });
                            }
                        }
                        Read::Ours { .. } | Read::Skip => {}
                    }
                }
                // Cut short: marked read to the newest, so the next poll
                // costs a page; the span not reached is said and left.
                if read.truncated {
                    let oldest = read.rows.iter().filter_map(time_of).min().unwrap_or(since);
                    log(&format!("chat {} ran past {MESSAGE_PAGES_MOST} pages; its messages from {since} to {oldest} are not read", chat.id));
                }
                inbound.update_mark(&chat.id, |mark| {
                    mark.updated_at = chat.updated_at;
                    mark.last_at = newest.or(Some(chat.updated_at));
                    chat.mark_onto(mark);
                });
                inbound.undefer(&chat.id);
            }
            for message in received {
                if self.is_claim(&message, line.as_deref()) {
                    continue;
                }
                self.notify(method::RECEIVED, &message);
            }
            for status in statuses {
                self.notify(method::STATUS, &status);
            }
        }
        {
            let mut inbound = locked(&self.inbound);
            for (chat, since) in &unfinished {
                inbound.defer(chat, *since);
            }
            if top > i64::MIN {
                inbound.set_high_water(top);
            }
            inbound.bound();
        }
        self.save_inbound();
        self.observe_contents(&contents);
        match stopped {
            Some(failed) => Err(failed),
            None => Ok(moved),
        }
    }

    /// A chat whose messages failed to read waits, doubling; one Linq says
    /// is gone (`2001`, `2013`) is passed over after [`CHAT_GONE_TRIES`],
    /// any other after [`CHAT_FAIL_TRIES`], until it moves again. Whether
    /// it was passed over.
    fn chat_failed(&self, chat: &ChatInfo, failed: &Fail) -> bool {
        let tries = {
            let mut memory = locked(&self.memory);
            let entry = memory.chat_failures.entry(chat.id.clone()).or_insert((0, Instant::now()));
            entry.0 += 1;
            entry.1 = Instant::now() + (CHAT_RETRY_FIRST * 2u32.pow((entry.0 - 1).min(8))).min(CHAT_RETRY_MOST);
            entry.0
        };
        log(&format!("chat {} could not be read (try {tries}): {}", chat.id, failed.message));
        let gone = matches!(linq_code_of(failed), Some(2001 | 2013));
        if tries < if gone { CHAT_GONE_TRIES } else { CHAT_FAIL_TRIES } {
            return false;
        }
        log(&format!("chat {} failed {tries} times; it is passed over until it moves again", chat.id));
        locked(&self.memory).chat_failures.remove(&chat.id);
        locked(&self.inbound).update_mark(&chat.id, |mark| {
            mark.updated_at = chat.updated_at;
            mark.last_at = mark.last_at.or(Some(chat.updated_at));
            chat.mark_onto(mark);
        });
        true
    }

    /// What inbound messages held, in order (`true`: nothing): Zero-Day
    /// Retention is believed after [`ZDR_EMPTIES`] empty in a row, and let
    /// go at the first with content.
    fn observe_contents(&self, contents: &[bool]) {
        if contents.is_empty() {
            return;
        }
        let changed = {
            let mut memory = locked(&self.memory);
            let before = memory.zdr;
            for empty in contents {
                if *empty {
                    memory.zdr_empties = memory.zdr_empties.saturating_add(1);
                    if memory.zdr_empties >= ZDR_EMPTIES {
                        memory.zdr = true;
                    }
                } else {
                    memory.zdr_empties = 0;
                    memory.zdr = false;
                }
            }
            before != memory.zdr
        };
        if changed {
            log(if locked(&self.memory).zdr { "inbound messages come back empty: Zero-Day Retention is on for this line" } else { "inbound messages have content again" });
            self.health_changed();
        }
    }

    /// Chats, newest first as Linq lists them, read until a page ends before
    /// `stop_below` (or [`CHAT_PAGES_MOST`] pages: then cut short).
    async fn list_chats(&self, config: &Config, line: Option<&str>, to: Option<&str>, stop_below: i64, purpose: Use) -> Result<Listed<ChatInfo>, Fail> {
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        let mut truncated = false;
        for page in 0..CHAT_PAGES_MOST {
            let mut query = vec![("limit", CHAT_PAGE.to_string())];
            if let Some(line) = line {
                query.push(("from", line.to_owned()));
            }
            if let Some(to) = to {
                query.push(("to", to.to_owned()));
            }
            if let Some(cursor) = &cursor {
                query.push(("cursor", cursor.clone()));
            }
            let path = format!("/chats?{}", query.iter().map(|(name, value)| format!("{name}={}", encoded(value))).collect::<Vec<_>>().join("&"));
            let (status, headers, said) = self.call(config, "GET", &path, None, &[], purpose).await.map_err(|net| fail(code::PROVIDER, format!("Linq's chat list: {}", net.words())))?;
            if let Some(refused) = refusal(status, &headers, &said) {
                return Err(refused);
            }
            let page_rows = said.get("chats").and_then(Value::as_array).ok_or_else(|| fail(code::PROVIDER, "Linq's chat list came back without its chats"))?;
            let chats: Vec<ChatInfo> = page_rows.iter().filter_map(chat_of).collect();
            let more = chats.last().is_some_and(|chat| chat.updated_at >= stop_below);
            rows.extend(chats);
            cursor = said.get("next_cursor").and_then(Value::as_str).filter(|next| !next.is_empty()).map(str::to_owned);
            if cursor.is_none() || !more {
                break;
            }
            truncated = page + 1 == CHAT_PAGES_MOST;
        }
        Ok(Listed { rows, truncated })
    }

    /// A chat's messages back to `since` (one page when `None`), oldest
    /// first; cut short after [`MESSAGE_PAGES_MOST`] pages.
    async fn list_messages(&self, config: &Config, chat: &str, since: Option<i64>, purpose: Use) -> Result<Listed<Value>, Fail> {
        let chat = path_id(chat)?;
        let mut rows: Vec<Value> = Vec::new();
        let mut cursor: Option<String> = None;
        let mut truncated = false;
        for page in 0..MESSAGE_PAGES_MOST {
            let mut path = format!("/chats/{chat}/messages?limit={MESSAGE_PAGE}");
            if let Some(cursor) = &cursor {
                path.push_str(&format!("&cursor={}", encoded(cursor)));
            }
            let (status, headers, said) = self.call(config, "GET", &path, None, &[], purpose).await.map_err(|net| fail(code::PROVIDER, format!("Linq's messages: {}", net.words())))?;
            if let Some(refused) = refusal(status, &headers, &said) {
                return Err(refused);
            }
            let page_rows = said.get("messages").and_then(Value::as_array).ok_or_else(|| fail(code::PROVIDER, "Linq's message list came back without its messages"))?;
            let reached = since.is_none_or(|since| page_rows.iter().any(|row| time_of(row).is_some_and(|at| at < since))) || page_rows.len() < MESSAGE_PAGE;
            rows.extend(page_rows.iter().filter(|row| row.is_object()).cloned());
            cursor = said.get("next_cursor").and_then(Value::as_str).filter(|next| !next.is_empty()).map(str::to_owned);
            if cursor.is_none() || reached {
                break;
            }
            truncated = page + 1 == MESSAGE_PAGES_MOST;
        }
        rows.sort_by_key(|row| time_of(row).unwrap_or(i64::MAX));
        Ok(Listed { rows, truncated })
    }

    /// What came in since `since` (less the overlap), from the chats that
    /// moved since then: the host's record knows a repeat by its id. A chat
    /// already read through with nothing since `since` is not asked again;
    /// one that fails is passed over; the whole stays within
    /// [`BACKFILL_WHOLE`] and never waits long on the budget, nor holds the
    /// poll back.
    async fn backfill(&self, backfill: Backfill) -> Result<Value, Fail> {
        let config = self.config();
        if config.token.is_empty() {
            return Ok(json!({ "received": [] }));
        }
        let began = Instant::now();
        let since = backfill.since.saturating_sub(OVERLAP_MS);
        let line = self.line(&config);
        let listed = self.list_chats(&config, line.as_deref(), None, since, Use::Backfill).await?;
        let mut out: Vec<Received> = Vec::new();
        let mut asked = 0;
        for chat in listed.rows.iter().filter(|chat| chat.updated_at >= since) {
            if asked >= BACKFILL_CHATS_MOST || began.elapsed() >= BACKFILL_WHOLE {
                log("the backfill stopped short of every chat; the poll reads the rest");
                break;
            }
            let covered = locked(&self.inbound).cursor.chats.get(&chat.id).is_some_and(|mark| chat.updated_at <= mark.updated_at && mark.last_at.is_some_and(|at| at < since));
            if covered {
                continue;
            }
            asked += 1;
            let rows = match self.list_messages(&config, &chat.id, Some(since), Use::Backfill).await {
                Ok(listed) => listed.rows,
                Err(failed) if matches!(failed.code, code::RATE_LIMITED | code::AUTH_FAILED) => {
                    if out.is_empty() {
                        return Err(failed);
                    }
                    break;
                }
                Err(failed) => {
                    log(&format!("the backfill passed over chat {}: {}", chat.id, failed.message));
                    continue;
                }
            };
            // Not marked seen: the host knows a repeat by its id, and the
            // poll still gives what a backfill cut off by the host's wait
            // never handed over.
            for row in rows.iter().filter(|row| time_of(row).is_none_or(|at| at >= since)) {
                if let Read::Message(message) = read_message(row, chat) {
                    // A pairing claim is never given, here or by the poll.
                    if self.is_claim(&message, line.as_deref()) {
                        continue;
                    }
                    out.push(*message);
                }
            }
        }
        out.sort_by_key(|message| message.at);
        Ok(json!({ "received": out }))
    }
    /// A file fetched into the host's staging file, within [`MEDIA_WHOLE`].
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
        // `linq:<message>:<attachment>`: the message read again for a fresh
        // presigned address (Linq's expire in an hour).
        let mut url = match fetch.media_ref.trim().strip_prefix("linq:") {
            Some(reference) => {
                let (message, attachment) = reference.split_once(':').ok_or_else(|| fail(code::INVALID_PARAMS, "a media_ref with no attachment"))?;
                let message = path_id(message)?;
                let (status, headers, said) = self.call(&config, "GET", &format!("/messages/{message}"), None, &[], Use::Probe).await.map_err(|net| fail(code::PROVIDER, format!("Linq's message: {}", net.words())))?;
                if let Some(refused) = refusal(status, &headers, &said) {
                    return Err(refused);
                }
                let row = said.get("message").filter(|row| row.is_object()).unwrap_or(&said);
                media_url(row, attachment).ok_or_else(|| fail(code::PROVIDER, "the file is gone from Linq (a Zero-Day Retention file downloads once)"))?
            }
            None => fetch.media_ref.trim().to_owned(),
        };
        media_allowed(&config, &url)?;
        let mut hops = 0;
        let response = loop {
            let target = parse(&url).map_err(|why| fail(code::INVALID_PARAMS, why))?;
            // The token goes to Linq's own API only, never a CDN.
            let ours = parse(&config.base).is_ok_and(|base| base.origin() == target.origin());
            let bearer = format!("Bearer {}", config.token);
            let keys = [("authorization", bearer.as_str())];
            let headers: &[(&str, &str)] = if ours && header_safe(&bearer) { &keys } else { &[] };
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
            let why = if matches!(status, 403 | 404 | 410) { format!("the file is gone ({status}); Linq's links last an hour, and a Zero-Day Retention file downloads once") } else { format!("the file's address answered {status}") };
            return Err(fail(code::PROVIDER, why));
        }
        let declared = response.headers().get("content-length").and_then(|value| value.to_str().ok()).and_then(|value| value.trim().parse::<u64>().ok());
        if let Some(length) = declared.filter(|length| *length > fetch.max_bytes) {
            return Err(fail(code::REFUSED, format!("the file is {length} bytes, over the {} allowed", fetch.max_bytes)));
        }
        let mime = response.headers().get("content-type").and_then(|value| value.to_str().ok()).and_then(|value| value.split(';').next()).map(|value| value.trim().to_ascii_lowercase()).filter(|value| !value.is_empty());
        let mut file = open_dest(&dest).map_err(|why| fail(code::PROVIDER, why))?;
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
        let config = self.config();
        if config.token.is_empty() {
            return Err(fail(code::REFUSED, "Linq's API token is not set"));
        }
        let to = Recipient::of(&send.to, send.conversation.as_ref())?;
        let held = to.key();
        self.rate_check(&held)?;
        if let Some(part) = send.parts.iter().find(|part| part.kind == PartKind::Typing) {
            let stop = part.text.as_deref().map(|text| text.trim().to_ascii_lowercase()).is_some_and(|text| matches!(text.as_str(), "stop" | "off" | "false" | "0"));
            return self.typing(&config, &to, stop).await.map_err(|failed| self.refused(failed, "typing", &config, &held));
        }
        if send.parts.iter().any(|part| part.kind == PartKind::ReadReceipt) {
            return self.mark_read(&config, &to).await.map_err(|failed| self.refused(failed, "read_receipt", &config, &held));
        }
        let units = units_of(&send.parts)?;
        if units.is_empty() {
            return Err(fail(code::INVALID_PARAMS, "a message with nothing in it"));
        }
        if matches!(to, Recipient::Group(_)) && units.iter().any(|unit| !matches!(unit, Unit::Reaction { .. })) {
            if let Some(why) = self.tier(&config).refusal("group_reply") {
                return Err(fail(code::REFUSED, why));
            }
        }
        let reply_to = send.reply_to.clone().filter(|id| !id.trim().is_empty());
        let mut journal = self.journal.lock().await;
        locked(&self.memory).active_at = Some(Instant::now());
        let many = units.len() > 1;
        let mut last = String::new();
        for (n, unit) in units.iter().enumerate() {
            let key = send.idempotency_key.as_deref().filter(|key| !key.is_empty()).map(|key| if many { format!("{key}#{n}") } else { key.to_owned() });
            let threaded = if n == 0 { reply_to.as_deref() } else { None };
            match self.unit(&config, &mut journal, key, &to, unit, threaded).await {
                Ok(Outcome::Accepted(id)) => {
                    if !id.is_empty() {
                        last = id;
                    }
                }
                // What follows waits for the host's next try, in order.
                Ok(Outcome::Uncertain) => {
                    self.wake.notify_one();
                    return Ok(json!({ "id": "", "state": "uncertain" }));
                }
                Err(failed) => return Err(self.refused(failed, unit.feature(&to), &config, &held)),
            }
        }
        self.wake.notify_one();
        Ok(json!({ "id": last, "state": "accepted" }))
    }

    /// A refusal, learnt from (a rate limit held for its conversation, `held`)
    /// and said with the plan the line is on.
    fn refused(&self, failed: Fail, feature: &str, config: &Config, held: &str) -> Fail {
        self.hold(held, &failed);
        self.learn(&failed, feature);
        on_plan(failed, &self.tier(config))
    }

    /// One Linq request, once per key.
    async fn unit(&self, config: &Config, journal: &mut Journal, key: Option<String>, to: &Recipient, unit: &Unit, reply_to: Option<&str>) -> Result<Outcome, Fail> {
        if let Unit::Reaction { to: message, emoji, remove } = unit {
            let message = path_id(message)?;
            self.done(config, "POST", &format!("/messages/{message}/reactions"), Some(reaction_body(emoji, *remove))).await?;
            return Ok(Outcome::Accepted(String::new()));
        }
        let voice = matches!(unit, Unit::Voice(_));
        let before = key.as_ref().and_then(|key| journal.entries.get(key).cloned());
        if let Some(id) = before.as_ref().and_then(|entry| entry.id.clone()) {
            return Ok(Outcome::Accepted(id));
        }
        // A voice memo has no key of its own at Linq: an uncertain one is
        // looked for in its chat before it is sent again.
        if let (true, Some(entry)) = (voice, &before) {
            if let Some(chat) = entry.chat.clone() {
                match self.find_voice(config, &chat, entry, &journal.claimed()).await {
                    Ok(Some(id)) => {
                        if let Some(entry) = key.as_ref().and_then(|key| journal.entries.get_mut(key)) {
                            entry.id = Some(id.clone());
                        }
                        journal.save();
                        return Ok(Outcome::Accepted(id));
                    }
                    Ok(None) if now_ms() - entry.last_at < SETTLE_MS => return Ok(Outcome::Uncertain),
                    Ok(None) => {}
                    Err(failed) => {
                        log(&format!("could not look for an earlier voice memo: {}", failed.message));
                        return Ok(Outcome::Uncertain);
                    }
                }
            }
        }
        let mut attachments = before.as_ref().map(|entry| entry.attachments.clone()).unwrap_or_default();
        for (n, media) in unit.uploads().into_iter().enumerate() {
            if n >= attachments.len() {
                attachments.push(self.upload(config, media, if voice { VOICE_MOST } else { MEDIA_MOST }).await?);
            }
        }
        let now = now_ms();
        let linq = key.as_deref().map(linq_key);
        if let Some(key) = &key {
            let entry = Entry {
                first_at: before.as_ref().map_or(now, |entry| entry.first_at),
                last_at: now,
                id: None,
                to: to.key(),
                chat: before.as_ref().and_then(|entry| entry.chat.clone()),
                attachments: attachments.clone(),
                voice,
            };
            journal.entries.insert(key.clone(), entry);
            journal.save();
        }
        let mut posted = self.post(config, to, unit, &attachments, reply_to, linq.as_deref()).await;
        if reply_to.is_some() && matches!(&posted, Posted::Failed(failed) if matches!(linq_code_of(failed), Some(2016 | 2017))) {
            // No inline reply on SMS or RCS (or here): once more without
            // it. The first surely did not go.
            log("Linq refused the inline reply here; sending it without the thread");
            posted = self.post(config, to, unit, &attachments, None, linq.as_deref()).await;
        }
        match posted {
            Posted::Id { id, chat } => {
                if let Some(entry) = key.as_ref().and_then(|key| journal.entries.get_mut(key)) {
                    entry.id = Some(id.clone());
                    entry.chat = chat.or(entry.chat.take());
                    journal.save();
                }
                Ok(Outcome::Accepted(id))
            }
            Posted::Uncertain(why) => {
                log(&format!("a send may or may not have gone: {why}"));
                let Some(key) = &key else {
                    return Err(fail(code::PROVIDER, format!("Linq may or may not have sent it: {why}")));
                };
                let chat = match to {
                    Recipient::Group(id) => Some(id.clone()),
                    Recipient::Direct(handle) => locked(&self.inbound).cursor.handles.get(handle).cloned(),
                };
                if let Some(entry) = journal.entries.get_mut(key) {
                    entry.chat = entry.chat.take().or(chat);
                }
                journal.save();
                Ok(Outcome::Uncertain)
            }
            Posted::Failed(failed) => {
                // Nothing went: the next try need not wait for a copy.
                if let Some(key) = &key {
                    match before {
                        Some(before) => {
                            journal.entries.insert(key.clone(), Entry { attachments, ..before });
                        }
                        None if !attachments.is_empty() => {
                            journal.entries.insert(key.clone(), Entry { first_at: now, last_at: now, to: to.key(), attachments, voice, ..Entry::default() });
                        }
                        None => {
                            journal.entries.remove(key);
                        }
                    }
                    journal.save();
                }
                Err(failed)
            }
        }
    }

    async fn post(&self, config: &Config, to: &Recipient, unit: &Unit, attachments: &[String], reply_to: Option<&str>, key: Option<&str>) -> Posted {
        let mut uploaded = attachments.iter();
        let mut message = match unit {
            Unit::Message(parts) => {
                let parts: Vec<Value> = parts
                    .iter()
                    .map(|part| match part {
                        OutPart::Text(text) => json!({ "type": "text", "value": text }),
                        OutPart::Media(Media::Url(url)) => json!({ "type": "media", "url": url }),
                        OutPart::Media(_) => json!({ "type": "media", "attachment_id": uploaded.next() }),
                    })
                    .collect();
                json!({ "parts": parts })
            }
            Unit::Voice(media) => {
                let part = match media {
                    Media::Url(url) => json!({ "type": "media", "url": url }),
                    _ => json!({ "type": "media", "attachment_id": attachments.first() }),
                };
                json!({ "parts": [part] })
            }
            Unit::Reaction { .. } => return Posted::Failed(fail(code::INVALID_PARAMS, "a reaction is not posted as a message")),
        };
        if let Some(key) = key {
            message["idempotency_key"] = json!(key);
        }
        let chat = match to {
            Recipient::Group(id) => Some(id.clone()),
            Recipient::Direct(handle) => match self.chat_for(config, handle).await {
                Ok(chat) => chat,
                Err(failed) => return Posted::Failed(failed),
            },
        };
        let Some(chat) = chat else {
            // No chat with them yet: the first message opens one (a voice
            // memo cannot open a chat, so its audio goes as a file).
            let Recipient::Direct(handle) = to else { return Posted::Failed(fail(code::INVALID_PARAMS, "a group with no id")) };
            return self.create_chat(config, handle, message).await;
        };
        let posted = match unit {
            Unit::Voice(media) => {
                let body = match media {
                    Media::Url(url) => json!({ "voice_memo_url": url }),
                    _ => json!({ "attachment_id": attachments.first() }),
                };
                let extra: Vec<(&str, &str)> = key.filter(|key| header_safe(key)).map(|key| ("idempotency-key", key)).into_iter().collect();
                self.posted(config, "POST", &format!("/chats/{chat}/voicememo"), body, &extra, &chat).await
            }
            _ => {
                if let Some(id) = reply_to {
                    message["reply_to"] = json!({ "message_id": id, "part_index": 0 });
                }
                self.posted(config, "POST", &format!("/chats/{chat}/messages"), json!({ "message": message.clone() }), &[], &chat).await
            }
        };
        // A 1:1 chat Linq no longer has: forgotten, and opened anew.
        if let (Recipient::Direct(handle), Posted::Failed(failed)) = (to, &posted) {
            if matches!(linq_code_of(failed), Some(2001 | 2013)) {
                locked(&self.inbound).forget_handle(handle);
                if let Some(object) = message.as_object_mut() {
                    object.remove("reply_to");
                }
                return self.create_chat(config, handle, message).await;
            }
        }
        posted
    }

    async fn create_chat(&self, config: &Config, handle: &str, message: Value) -> Posted {
        let Some(line) = self.line_or_discover(config).await else {
            return Posted::Failed(fail(code::REFUSED, "there is no line to send from: set from_number, or add a line to the Linq account"));
        };
        let body = json!({ "from": line, "to": [handle], "message": message });
        let posted = match self.posted(config, "POST", "/chats", body, &[], "").await {
            // Linq refuses a link in the first message of a new chat.
            Posted::Failed(failed) if linq_code_of(&failed) == Some(1005) => {
                let words = failed.data.as_ref().and_then(|data| data.get("linq_message")).and_then(Value::as_str).unwrap_or_default().to_ascii_lowercase();
                let link = ["link", "url", "http"].iter().any(|word| words.contains(word));
                let message = if link { format!("Linq refuses a link in the first message to someone new; send a message without a link first, then the link ({})", failed.message) } else { format!("Linq refused the first message to them: {}", failed.message) };
                Posted::Failed(Fail { code: code::REFUSED, message, data: failed.data })
            }
            posted => posted,
        };
        if let Posted::Id { chat: Some(chat), .. } = &posted {
            locked(&self.inbound).remember_handle(handle, chat);
        }
        posted
    }

    async fn line_or_discover(&self, config: &Config) -> Option<String> {
        if let Some(line) = self.line(config) {
            return Some(line);
        }
        let (status, _, said) = self.call(config, "GET", "/phone_numbers", None, &[], Use::Send).await.ok()?;
        if !(200..300).contains(&status) {
            return None;
        }
        let line = first_line(&said)?;
        locked(&self.memory).line = Some(line.clone());
        Some(line)
    }

    /// The 1:1 chat with `handle`: the cache, else Linq's chats with them.
    async fn chat_for(&self, config: &Config, handle: &str) -> Result<Option<String>, Fail> {
        if let Some(chat) = locked(&self.inbound).cursor.handles.get(handle).cloned() {
            return Ok(Some(chat));
        }
        let line = self.line(config);
        let chats = self.list_chats(config, line.as_deref(), Some(handle), i64::MAX, Use::Send).await?.rows;
        let found = chats.iter().filter(|chat| !chat.group && chat.participants.iter().any(|one| one.address == handle)).max_by_key(|chat| chat.updated_at).map(|chat| chat.id.clone());
        if let Some(chat) = &found {
            locked(&self.inbound).remember_handle(handle, chat);
        }
        Ok(found)
    }

    /// A send's answer: its id, uncertain, or refused.
    async fn posted(&self, config: &Config, method: &str, path: &str, body: Value, extra: &[(&str, &str)], chat: &str) -> Posted {
        let (status, headers, said) = match self.call(config, method, path, Some(body), extra, Use::Send).await {
            Ok(answered) => answered,
            Err(Net::NotSent(why)) => return Posted::Failed(fail(code::PROVIDER, format!("Linq could not be reached: {why}"))),
            Err(Net::Uncertain(why)) => return Posted::Uncertain(why),
        };
        if status >= 500 {
            return Posted::Uncertain(format!("Linq answered {status}: {}", words(&said)));
        }
        if let Some(refused) = refusal(status, &headers, &said) {
            return Posted::Failed(refused);
        }
        match id_of(&said) {
            Some(id) => Posted::Id { id, chat: chat_id_of(&said).or_else(|| Some(chat.to_owned()).filter(|chat| !chat.is_empty())) },
            // Also what a body lost mid-read looks like.
            None => Posted::Uncertain("Linq took it and gave no message id".into()),
        }
    }

    /// A request whose answer is only yes or no.
    async fn done(&self, config: &Config, method: &str, path: &str, body: Option<Value>) -> Result<(), Fail> {
        let (status, headers, said) = self.call(config, method, path, body, &[], Use::Send).await.map_err(|net| fail(code::PROVIDER, format!("Linq: {}", net.words())))?;
        match refusal(status, &headers, &said) {
            Some(refused) => Err(refused),
            None => Ok(()),
        }
    }

    async fn typing(&self, config: &Config, to: &Recipient, stop: bool) -> Result<Value, Fail> {
        let chat = match to {
            Recipient::Group(id) => Some(id.clone()),
            Recipient::Direct(handle) => self.chat_for(config, handle).await?,
        };
        let Some(chat) = chat else {
            return Err(fail(code::NOT_SUPPORTED, "Linq shows typing only in a chat that exists: send them a message first"));
        };
        let chat = path_id(&chat)?;
        self.done(config, if stop { "DELETE" } else { "POST" }, &format!("/chats/{chat}/typing"), None).await?;
        Ok(json!({ "id": "", "state": "accepted" }))
    }

    async fn mark_read(&self, config: &Config, to: &Recipient) -> Result<Value, Fail> {
        let Recipient::Direct(handle) = to else {
            return Err(fail(code::NOT_SUPPORTED, "Linq sends read receipts in 1:1 chats only"));
        };
        let Some(chat) = self.chat_for(config, handle).await? else {
            return Err(fail(code::NOT_SUPPORTED, "there is no chat with them to mark read yet"));
        };
        let chat = path_id(&chat)?;
        self.done(config, "POST", &format!("/chats/{chat}/read"), None).await?;
        Ok(json!({ "id": "", "state": "accepted" }))
    }

    /// A voice memo an earlier, uncertain attempt sent: ours, with audio, in
    /// its chat since it was first tried, and not another key's.
    async fn find_voice(&self, config: &Config, chat: &str, entry: &Entry, claimed: &HashSet<String>) -> Result<Option<String>, Fail> {
        let rows = self.list_messages(config, chat, Some(entry.first_at - SKEW_MS), Use::Send).await?.rows;
        Ok(rows.iter().find_map(|row| {
            let id = text_of(row, "id")?;
            let ours = flag(row, "is_from_me");
            let after = time_of(row).is_some_and(|at| at >= entry.first_at - SKEW_MS);
            let audio = row.get("parts").and_then(Value::as_array).is_some_and(|parts| parts.iter().any(|part| text_of(part, "mime_type").is_some_and(|mime| mime.starts_with("audio/"))));
            (ours && after && audio && !claimed.contains(&id)).then_some(id)
        }))
    }

    /// Uploads a file: Linq's presigned address asked for, then the bytes
    /// put there, streamed from disk. Its `attachment_id`.
    async fn upload(&self, config: &Config, media: &Media, most: u64) -> Result<String, Fail> {
        self.upload_kept(config, media, most).await.map(|(attachment, _)| attachment)
    }

    /// As [`Plugin::upload`], with the CDN address Linq gave for it, if any.
    async fn upload_kept(&self, config: &Config, media: &Media, most: u64) -> Result<(String, Option<String>), Fail> {
        let (name, mime, size) = match media {
            Media::Url(url) => return Err(fail(code::INVALID_PARAMS, format!("{url} is sent by address, not uploaded"))),
            Media::Data { bytes, name, mime } => (name, mime, bytes.len() as u64),
            Media::Path { path, name, mime } => {
                let meta = std::fs::symlink_metadata(path).map_err(|err| fail(code::INVALID_PARAMS, format!("{}: {err}", path.display())))?;
                if !meta.file_type().is_file() {
                    return Err(fail(code::INVALID_PARAMS, format!("{} is not a plain file", path.display())));
                }
                (name, mime, meta.len())
            }
        };
        if size == 0 {
            return Err(fail(code::INVALID_PARAMS, format!("{name} is empty")));
        }
        if size > most {
            return Err(fail(code::INVALID_PARAMS, format!("{name} is {size} bytes, over Linq's {most}")));
        }
        let content_type = linq_mime(mime);
        let asked = json!({ "filename": filename(name), "content_type": content_type, "size_bytes": size });
        let (status, headers, said) = self.call(config, "POST", "/attachments", Some(asked), &[], Use::Send).await.map_err(|net| fail(code::PROVIDER, format!("Linq's upload address: {}", net.words())))?;
        if let Some(refused) = refusal(status, &headers, &said) {
            return Err(refused);
        }
        let attachment = text_of(&said, "attachment_id").ok_or_else(|| fail(code::PROVIDER, "Linq gave no attachment_id"))?;
        let upload_url = text_of(&said, "upload_url").ok_or_else(|| fail(code::PROVIDER, "Linq gave no upload_url"))?;
        let download_url = text_of(&said, "download_url");
        media_allowed(config, &upload_url).map_err(|_| fail(code::PROVIDER, "Linq's upload address is not https"))?;
        let mut put: Vec<(String, String)> = Vec::new();
        if let Some(Value::Object(required)) = said.get("required_headers") {
            for (name, value) in required {
                let value = match value {
                    Value::String(text) => text.clone(),
                    Value::Number(n) => n.to_string(),
                    _ => continue,
                };
                let lower = name.to_ascii_lowercase();
                if lower == "content-length" {
                    if value.trim() != size.to_string() {
                        return Err(fail(code::PROVIDER, format!("Linq expects {value} bytes and the file is {size}")));
                    }
                    continue;
                }
                if lower == "host" || !token_safe(&lower) || !header_safe(&value) {
                    continue;
                }
                put.push((lower, value));
            }
        }
        if !put.iter().any(|(name, _)| name == "content-type") {
            put.push(("content-type".into(), content_type.clone()));
        }
        let body: ReqBody = match media {
            Media::Data { bytes, .. } => Full::new(Bytes::from(bytes.clone())).map_err(|never| match never {}).boxed(),
            Media::Path { path, .. } => {
                let file = open_source(path).map_err(|why| fail(code::INVALID_PARAMS, why))?;
                FileBody { file: Some(file), left: size, buf: vec![0; 64 << 10] }.boxed()
            }
            Media::Url(_) => unreachable!("refused above"),
        };
        let headers: Vec<(&str, &str)> = put.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        let wait = config.wait + Duration::from_secs(size >> 20);
        let response = request("PUT", &upload_url, &headers, body, Some(size), wait).await.map_err(|net| fail(code::PROVIDER, format!("the file could not be uploaded to Linq: {}", net.words())))?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(fail(code::PROVIDER, format!("Linq's storage refused the upload ({status})")));
        }
        Ok((attachment, download_url))
    }

    // --- the line's picture ---------------------------------------------------

    /// The assistant's picture on the configured line's contact card, or
    /// with no `path` taken off it. Linq's refusals that no retry mends (a
    /// line that is not iMessage, its card limit) are skips; nothing here
    /// tries again, and nothing counts against the channel's health.
    async fn set_profile_photo(&self, photo: SetProfilePhoto) -> Result<ProfilePhotoResult, Fail> {
        let config = self.config();
        if config.check_only {
            return Ok(ProfilePhotoResult::skipped("a check sets no profile photo"));
        }
        if config.token.is_empty() {
            return Err(fail(code::AUTH_FAILED, "no Linq API token is set"));
        }
        let Some(line) = config.line.clone() else {
            return Ok(ProfilePhotoResult::skipped("no line is set (from_number): Linq's contact card is a line's, so set the line first"));
        };
        let card = format!("/contact_card?phone_number={}", encoded(&line));
        if photo.is_clear() {
            let (status, headers, said) = self.call(&config, "PATCH", &card, Some(json!({ "image_url": Value::Null })), &[], Use::Send).await.map_err(|net| fail(code::PROVIDER, format!("Linq's contact card: {}", net.words())))?;
            if status == 404 || linq_code(&said) == Some(2012) {
                return Ok(ProfilePhotoResult::applied());
            }
            // A card Linq will not take a picture off (it refuses the empty
            // one as a bad request) is left as it is: a skip.
            if status == 400 {
                let words = said.pointer("/error/message").or_else(|| said.get("message")).and_then(Value::as_str).unwrap_or("it refused an empty picture");
                return Ok(ProfilePhotoResult::skipped(format!("Linq did not take the contact card's picture off ({words}); change it in the Linq dashboard")));
            }
            let result = card_outcome(status, &headers, &said)?;
            // Linq keeps a field left empty: a picture still there was not
            // taken off.
            if result.applied && text_of(&said, "image_url").is_some() {
                return Ok(ProfilePhotoResult::skipped("Linq kept the contact card's picture: it takes none off; change it in the Linq dashboard"));
            }
            return Ok(result);
        }
        let path = PathBuf::from(photo.path.as_deref().unwrap_or_default());
        let mime = photo.media_type.as_deref().map(linq_mime).or_else(|| mime_of_name(&path.to_string_lossy()).map(str::to_owned)).unwrap_or_default();
        let extension = match mime.as_str() {
            "image/jpeg" => "jpg",
            "image/png" => "png",
            other => return Ok(ProfilePhotoResult::skipped(format!("Linq's contact card takes a JPEG or PNG picture, not {}", if other.is_empty() { "this one" } else { other }))),
        };
        let media = Media::Path { path, name: format!("assistant.{extension}"), mime };
        let (attachment, download_url) = match self.upload_kept(&config, &media, VOICE_MOST).await {
            Ok(uploaded) => uploaded,
            Err(failed) => return card_skip(failed),
        };
        let image_url = match download_url {
            Some(url) => url,
            None => {
                let attachment = path_id(&attachment)?;
                let (status, headers, said) = self.call(&config, "GET", &format!("/attachments/{attachment}"), None, &[], Use::Send).await.map_err(|net| fail(code::PROVIDER, format!("Linq's uploaded picture: {}", net.words())))?;
                if let Some(refused) = refusal(status, &headers, &said) {
                    return card_skip(refused);
                }
                text_of(&said, "download_url").ok_or_else(|| fail(code::PROVIDER, "Linq gave no address for the uploaded picture"))?
            }
        };
        let patch = json!({ "image_url": image_url });
        let (status, headers, said) = self.call(&config, "PATCH", &card, Some(patch.clone()), &[], Use::Send).await.map_err(|net| fail(code::PROVIDER, format!("Linq's contact card: {}", net.words())))?;
        if status != 404 && linq_code(&said) != Some(2012) {
            return card_outcome(status, &headers, &said);
        }
        // No card on the line yet: one is made, named for the assistant.
        let first_name = photo.assistant_name.as_deref().map(str::trim).filter(|name| !name.is_empty()).unwrap_or("Pill").chars().take(100).collect::<String>();
        let made = json!({ "phone_number": line, "first_name": first_name, "image_url": image_url });
        let (status, headers, said) = self.call(&config, "POST", "/contact_card", Some(made), &[], Use::Send).await.map_err(|net| fail(code::PROVIDER, format!("Linq's contact card: {}", net.words())))?;
        if status != 409 && linq_code(&said) != Some(2014) {
            return card_outcome(status, &headers, &said);
        }
        // One was made meanwhile: patched once more, and no more.
        let (status, headers, said) = self.call(&config, "PATCH", &card, Some(patch), &[], Use::Send).await.map_err(|net| fail(code::PROVIDER, format!("Linq's contact card: {}", net.words())))?;
        card_outcome(status, &headers, &said)
    }

    async fn edit(&self, edit: Edit) -> Result<Value, Fail> {
        let config = self.config();
        if config.token.is_empty() {
            return Err(fail(code::REFUSED, "Linq's API token is not set"));
        }
        let id = path_id(edit.id.trim())?;
        let text = edit.text.trim();
        if text.is_empty() {
            return Err(fail(code::INVALID_PARAMS, "an edit with no words"));
        }
        if text.chars().count() > TEXT_MOST {
            return Err(fail(code::INVALID_PARAMS, format!("an edit over Linq's {TEXT_MOST} characters")));
        }
        // Held as a send to the same conversation is.
        let held = Recipient::of(&edit.to, edit.conversation.as_ref()).map_or_else(|_| format!("edit:{id}"), |to| to.key());
        self.rate_check(&held)?;
        let body = json!({ "part_index": 0, "text": text });
        let (status, headers, said) = self.call(&config, "PATCH", &format!("/messages/{id}"), Some(body), &[], Use::Send).await.map_err(|net| fail(code::PROVIDER, format!("Linq: {}", net.words())))?;
        if let Some(refused) = refusal(status, &headers, &said) {
            if matches!(status, 400 | 409 | 422) && refused.code != code::RATE_LIMITED && edit_window(&words(&said)) {
                return Err(Fail { code: code::REFUSED, message: format!("Linq edits a message only within 15 minutes of sending it, and at most 5 times ({})", words(&said)), data: refused.data });
            }
            return Err(self.refused(refused, "edit", &config, &held));
        }
        Ok(json!({}))
    }
}

/// A send's parts as Linq requests, in order: texts (split at
/// [`TEXT_MOST`], two in a row joined) and files in one message; each
/// voice note and reaction its own.
fn units_of(parts: &[Part]) -> Result<Vec<Unit>, Fail> {
    let mut units = Vec::new();
    let mut current: Vec<OutPart> = Vec::new();
    fn flush(units: &mut Vec<Unit>, current: &mut Vec<OutPart>) {
        if !current.is_empty() {
            units.push(Unit::Message(std::mem::take(current)));
        }
    }
    for part in parts {
        match part.kind {
            PartKind::Text => {
                for chunk in chunks(part.text.as_deref().unwrap_or_default(), TEXT_MOST) {
                    match current.last_mut() {
                        Some(OutPart::Text(before)) if before.chars().count() + 2 + chunk.chars().count() <= TEXT_MOST => {
                            before.push_str("\n\n");
                            before.push_str(&chunk);
                        }
                        Some(OutPart::Text(_)) => {
                            flush(&mut units, &mut current);
                            current.push(OutPart::Text(chunk));
                        }
                        _ => {
                            if current.len() >= PARTS_MOST {
                                flush(&mut units, &mut current);
                            }
                            current.push(OutPart::Text(chunk));
                        }
                    }
                }
            }
            PartKind::Image | PartKind::File => {
                let media = media_of(part)?;
                if current.len() >= PARTS_MOST {
                    flush(&mut units, &mut current);
                }
                current.push(OutPart::Media(media));
            }
            PartKind::VoiceNote => {
                flush(&mut units, &mut current);
                units.push(Unit::Voice(media_of(part)?));
            }
            PartKind::Reaction => {
                flush(&mut units, &mut current);
                let to = part.to.clone().map(|to| to.trim().to_owned()).filter(|to| !to.is_empty()).ok_or_else(|| fail(code::INVALID_PARAMS, "a reaction to no message (to)"))?;
                let emoji = part.emoji.clone().map(|emoji| emoji.trim().to_owned()).filter(|emoji| !emoji.is_empty()).ok_or_else(|| fail(code::INVALID_PARAMS, "a reaction with no emoji"))?;
                let remove = part.text.as_deref().is_some_and(|text| matches!(text.trim().to_ascii_lowercase().as_str(), "remove" | "removed" | "off"));
                units.push(Unit::Reaction { to, emoji, remove });
            }
            other => return Err(fail(code::NOT_SUPPORTED, format!("Linq does not send {}", other.as_str()))),
        }
    }
    flush(&mut units, &mut current);
    Ok(units)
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
            return Err(fail(code::INVALID_PARAMS, format!("a file over Linq's {MEDIA_MOST} bytes")));
        }
        let bytes = pill_plugin::base64_decode(data).map_err(|why| fail(code::INVALID_PARAMS, why))?;
        let name = named(&format!("file.{}", extension_of_mime(part.mime.as_deref()).unwrap_or("bin")));
        let mime = mime_for(&name);
        return Ok(Media::Data { bytes, name, mime });
    }
    if let Some(url) = part.url.as_deref().map(str::trim).filter(|url| !url.is_empty()) {
        if !url.to_ascii_lowercase().starts_with("https://") {
            return Err(fail(code::INVALID_PARAMS, "Linq fetches files by https address only"));
        }
        return Ok(Media::Url(url.to_owned()));
    }
    Err(fail(code::INVALID_PARAMS, "a file with nothing to send: no path, data or url"))
}

/// The type Linq names a file by: its own names for the audio it renamed.
fn linq_mime(mime: &str) -> String {
    let mime = mime.trim().to_ascii_lowercase();
    match mime.as_str() {
        "audio/mp4" | "audio/m4a" => "audio/x-m4a".into(),
        "audio/mp3" => "audio/mpeg".into(),
        "audio/wav" | "audio/wave" => "audio/x-wav".into(),
        "audio/aiff" => "audio/x-aiff".into(),
        "audio/caf" => "audio/x-caf".into(),
        "image/jpg" => "image/jpeg".into(),
        _ => mime,
    }
}

/// A name Linq takes: no quotes, slashes or control characters, 255 at most.
fn filename(name: &str) -> String {
    let safe: String = name.chars().map(|c| if c == '"' || c == '\\' || c == '/' || c.is_control() { '_' } else { c }).take(255).collect();
    if safe.trim().is_empty() {
        "file".into()
    } else {
        safe
    }
}

/// A key Linq takes: as it is up to 255 visible characters, else a digest.
fn linq_key(key: &str) -> String {
    if key.len() <= KEY_MOST && header_safe(key) {
        key.to_owned()
    } else {
        format!("pill-{}", pill_plugin::hex(&sha2::Sha256::digest(key.as_bytes())))
    }
}

/// A Linq id that may go in a path: letters, digits, `-` and `_`.
fn path_id(id: &str) -> Result<&str, Fail> {
    let id = id.trim();
    if id.is_empty() || id.len() > 128 || !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_') {
        return Err(fail(code::INVALID_PARAMS, format!("{id:?} is not a Linq id")));
    }
    Ok(id)
}

/// A tapback by its emoji or name, else a custom emoji.
fn reaction_body(emoji: &str, remove: bool) -> Value {
    let operation = if remove { "remove" } else { "add" };
    match tapback_of(emoji) {
        Some(kind) => json!({ "operation": operation, "type": kind }),
        None => json!({ "operation": operation, "type": "custom", "custom_emoji": emoji }),
    }
}

fn tapback_of(emoji: &str) -> Option<&'static str> {
    let bare: String = emoji.trim().chars().filter(|c| *c != '\u{fe0f}').collect();
    let lower = bare.to_ascii_lowercase();
    TAPBACKS.iter().find(|(name, shown)| *name == lower || shown.chars().filter(|c| *c != '\u{fe0f}').collect::<String>() == bare).map(|(name, _)| *name).or(match bare.as_str() {
        "♥" | "😍" => Some("love"),
        "!!" | "❗" => Some("emphasize"),
        "?" | "❔" => Some("question"),
        "haha" => Some("laugh"),
        _ => None,
    })
}

// --- reading what Linq says ---------------------------------------------------

/// A chat as listed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ChatInfo {
    id: String,
    group: bool,
    name: Option<String>,
    /// Everyone but us, still in it.
    participants: Vec<Target>,
    updated_at: i64,
    service: Option<String>,
    health: Option<String>,
}

impl ChatInfo {
    fn mark_onto(&self, mark: &mut Mark) {
        mark.group = self.group;
        mark.service = self.service.clone();
        mark.health = self.health.clone();
    }
}

fn chat_of(row: &Value) -> Option<ChatInfo> {
    let id = text_of(row, "id")?;
    path_id(&id).ok()?;
    let handles = row.get("handles").and_then(Value::as_array).cloned().unwrap_or_default();
    let participants: Vec<Target> = handles
        .iter()
        .filter(|handle| !flag(handle, "is_me"))
        .filter(|handle| text_of(handle, "status").is_none_or(|status| status.eq_ignore_ascii_case("active")))
        .filter_map(|handle| text_of(handle, "handle"))
        .map(|handle| target_of(&handle))
        .collect();
    let group = row.get("is_group").and_then(Value::as_bool).unwrap_or(participants.len() > 1);
    Some(ChatInfo {
        id,
        group,
        name: text_of(row, "display_name"),
        participants,
        updated_at: ["updated_at", "created_at"].iter().find_map(|key| row.get(*key).and_then(time_value)).unwrap_or(0),
        service: text_of(row, "service"),
        health: row.pointer("/health_status/status").and_then(Value::as_str).map(str::to_owned),
    })
}

/// Rows listed, and whether the listing was cut short.
struct Listed<T> {
    rows: Vec<T>,
    truncated: bool,
}

/// What one listed message is.
#[derive(Debug)]
enum Read {
    Message(Box<Received>),
    /// Inbound with no content: Zero-Day Retention, perhaps.
    Empty { id: String },
    /// Our own send, and how it stands.
    Ours { id: String, state: Option<DeliveryState>, transport: Option<Transport> },
    Skip,
}

fn read_message(row: &Value, chat: &ChatInfo) -> Read {
    let Some(id) = text_of(row, "id") else { return Read::Skip };
    let ours = flag(row, "is_from_me") || flag(row, "from_me") || text_of(row, "direction").is_some_and(|direction| direction.eq_ignore_ascii_case("outbound")) || row.pointer("/from_handle/is_me").and_then(Value::as_bool) == Some(true);
    if ours {
        let state = text_of(row, "delivery_status").and_then(|status| delivery_state(&status));
        let transport = transport_of(text_of(row, "service").or_else(|| chat.service.clone()).as_deref());
        return Read::Ours { id, state, transport };
    }
    let Some(from) = row.pointer("/from_handle/handle").and_then(Value::as_str).map(str::to_owned).or_else(|| text_of(row, "from")).filter(|from| !from.trim().is_empty()) else {
        return Read::Skip;
    };
    let raw = row.get("parts").and_then(Value::as_array).map_or(0, Vec::len);
    let parts = parts_of(row, &id);
    if parts.is_empty() {
        // Linq says outright when a line keeps no content; parts that are
        // there and unreadable (an app card) are not that.
        let kept = row.get("zero_retention") == Some(&Value::Bool(false));
        return if (raw == 0 && !kept) || flag(row, "zero_retention") { Read::Empty { id } } else { Read::Skip };
    }
    let at = time_of(row).unwrap_or_else(now_ms);
    let mut received = Received::of(target_of(&from), parts, at);
    received.id = Some(id);
    received.transport = Some(inbound_transport(text_of(row, "service").as_deref()));
    received.reply_to = row.pointer("/reply_to/message_id").and_then(Value::as_str).filter(|id| !id.is_empty()).map(str::to_owned);
    received.from_name = row.pointer("/from_handle/display_name").and_then(Value::as_str).map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned);
    in_conversation(&mut received, chat);
    Read::Message(Box::new(received))
}

fn in_conversation(received: &mut Received, chat: &ChatInfo) {
    if chat.group {
        received.conversation = Some(ConversationIn { kind: ConversationKind::Group, key: Some(chat.id.clone()), name: chat.name.clone(), participants: chat.participants.clone() });
        received.thread_hint = Some(format!("group:{}", chat.id));
    }
}

/// A message's parts as pill's: text, links as text, files by an opaque
/// `linq:<message>:<attachment>` reference; the rest left out.
fn parts_of(row: &Value, id: &str) -> Vec<Part> {
    let mut out = Vec::new();
    for part in row.get("parts").and_then(Value::as_array).into_iter().flatten() {
        match text_of(part, "type").as_deref() {
            Some("text" | "link") => {
                if let Some(value) = part.get("value").and_then(Value::as_str).filter(|value| !value.trim().is_empty()) {
                    out.push(Part::text(value));
                }
            }
            Some("media") => {
                let name = text_of(part, "filename").or_else(|| text_of(part, "url").and_then(|url| name_of_url(&url))).unwrap_or_else(|| "file".into());
                let mime = text_of(part, "mime_type").map(|mime| mime.to_ascii_lowercase());
                let reference = match (text_of(part, "id"), text_of(part, "url")) {
                    (Some(attachment), _) if path_id(&attachment).is_ok() => format!("linq:{id}:{attachment}"),
                    (_, Some(url)) => url,
                    _ => continue,
                };
                let mut media = Part::of(kind_of(mime.as_deref(), &name));
                media.media_ref = Some(reference);
                media.name = Some(name);
                media.mime = mime;
                media.size = part.get("size_bytes").and_then(Value::as_u64);
                out.push(media);
            }
            _ => {}
        }
    }
    out
}

/// The address of a message's attachment, by its id.
fn media_url(row: &Value, attachment: &str) -> Option<String> {
    row.get("parts").and_then(Value::as_array)?.iter().find(|part| text_of(part, "id").as_deref() == Some(attachment)).and_then(|part| text_of(part, "url"))
}

/// Others' tapbacks on a message, each with its own key.
fn reactions_of(row: &Value, chat: &ChatInfo) -> Vec<(String, Received)> {
    let Some(id) = text_of(row, "id") else { return Vec::new() };
    let on = inbound_transport(text_of(row, "service").as_deref());
    let mut out = Vec::new();
    for (index, part) in row.get("parts").and_then(Value::as_array).into_iter().flatten().enumerate() {
        for reaction in part.get("reactions").and_then(Value::as_array).into_iter().flatten() {
            if flag(reaction, "is_me") {
                continue;
            }
            let kind = text_of(reaction, "type").unwrap_or_default().to_ascii_lowercase();
            let emoji = match kind.as_str() {
                "custom" => text_of(reaction, "custom_emoji"),
                // A sticker is a picture, not an emoji.
                "sticker" => None,
                other => TAPBACKS.iter().find(|(name, _)| *name == other).map(|(_, shown)| (*shown).to_owned()),
            };
            let (Some(emoji), Some(handle)) = (emoji, reaction.pointer("/handle/handle").and_then(Value::as_str)) else { continue };
            let key = match text_of(reaction, "id") {
                Some(reaction) => format!("{id}:r:{reaction}:{kind}:{emoji}"),
                None => format!("{id}:r:{}:{kind}:{emoji}:{index}", normal_address(handle)),
            };
            let mut part = Part::of(PartKind::Reaction);
            part.to = Some(id.clone());
            part.emoji = Some(emoji);
            let mut received = Received::of(target_of(handle), vec![part], now_ms());
            received.event = InboundEvent::Reaction;
            received.id = Some(key.clone());
            // Rich only on a message that is, from someone Linq does not say
            // is reached by another service: it may leave theirs out.
            received.transport = Some(match reaction.pointer("/handle/service") {
                None | Some(Value::Null) => on,
                Some(by) => if on == Transport::Rich { inbound_transport(by.as_str()) } else { on },
            });
            in_conversation(&mut received, chat);
            out.push((key, received));
        }
    }
    out
}

fn delivery_state(status: &str) -> Option<DeliveryState> {
    match status.to_ascii_lowercase().as_str() {
        "sent" => Some(DeliveryState::Sent),
        "delivered" | "received" => Some(DeliveryState::Delivered),
        "read" => Some(DeliveryState::Read),
        "failed" => Some(DeliveryState::Failed),
        _ => None,
    }
}

fn state_name(state: DeliveryState) -> &'static str {
    match state {
        DeliveryState::Queued => "queued",
        DeliveryState::Sent => "sent",
        DeliveryState::Delivered => "delivered",
        DeliveryState::Read => "read",
        DeliveryState::Failed => "failed",
    }
}

/// iMessage and RCS are rich; SMS is basic.
fn transport_of(service: Option<&str>) -> Option<Transport> {
    match service?.trim().to_ascii_lowercase().as_str() {
        "imessage" | "rcs" => Some(Transport::Rich),
        "sms" | "mms" => Some(Transport::Basic),
        _ => None,
    }
}

/// What a message or a reaction in came by, by its own `service`, never its
/// chat's (Linq: the two can differ). One Linq does not name, or names
/// unknown here, may be an SMS, which anyone can send in someone's name.
fn inbound_transport(service: Option<&str>) -> Transport {
    transport_of(service).unwrap_or(Transport::Basic)
}

fn id_of(said: &Value) -> Option<String> {
    ["/message/id", "/chat/message/id", "/voice_memo/id", "/id"].iter().find_map(|pointer| said.pointer(pointer).and_then(Value::as_str)).filter(|id| !id.is_empty()).map(str::to_owned)
}

fn chat_id_of(said: &Value) -> Option<String> {
    ["/chat_id", "/chat/id", "/voice_memo/chat/id", "/message/chat_id"].iter().find_map(|pointer| said.pointer(pointer).and_then(Value::as_str)).filter(|id| path_id(id).is_ok()).map(str::to_owned)
}

fn text_of(row: &Value, key: &str) -> Option<String> {
    match row.get(key)? {
        Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_owned()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn flag(row: &Value, key: &str) -> bool {
    row.get(key).is_some_and(|value| value.as_bool() == Some(true) || value.as_str().is_some_and(|text| text.eq_ignore_ascii_case("true")))
}

fn name_of_url(url: &str) -> Option<String> {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let path = path.split_once("://").map_or(path, |(_, rest)| rest);
    let last = path.split_once('/').map(|(_, path)| path)?.rsplit('/').next()?;
    Some(last.to_owned()).filter(|name| !name.trim().is_empty())
}

fn extension(name: &str) -> String {
    name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default()
}

fn mime_of_name(name: &str) -> Option<&'static str> {
    let ext = extension(name);
    AUDIO.iter().chain(IMAGE).chain(OTHER).find(|(known, _)| *known == ext).map(|(_, mime)| *mime)
}

fn extension_of_mime(mime: Option<&str>) -> Option<&'static str> {
    let mime = linq_mime(mime?);
    AUDIO.iter().chain(IMAGE).chain(OTHER).find(|(_, known)| *known == mime).map(|(ext, _)| *ext)
}

/// Audio is a voice note (Linq delivers voice memos as audio), images are
/// images, the rest files.
fn kind_of(mime: Option<&str>, name: &str) -> PartKind {
    let ext = extension(name);
    match mime {
        Some(mime) if mime.starts_with("audio/") => PartKind::VoiceNote,
        Some(mime) if mime.starts_with("image/") => PartKind::Image,
        Some(_) => PartKind::File,
        None if AUDIO.iter().any(|(known, _)| *known == ext) => PartKind::VoiceNote,
        None if IMAGE.iter().any(|(known, _)| *known == ext) => PartKind::Image,
        None => PartKind::File,
    }
}

/// An address as Linq's differ least: phones in E.164, emails lowercase.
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

/// Text in parts of at most `most` characters, split where a paragraph, a
/// line or a word ends when one is in the second half.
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

// --- Linq's refusals ---------------------------------------------------------

/// Linq's error code: `error.code` in its envelope.
fn linq_code(said: &Value) -> Option<i64> {
    let code = said.pointer("/error/code").or_else(|| said.get("code"))?;
    code.as_i64().or_else(|| code.as_str().and_then(|text| text.trim().parse().ok()))
}

fn linq_code_of(failed: &Fail) -> Option<i64> {
    failed.data.as_ref()?.get("linq_code")?.as_i64()
}

fn words(said: &Value) -> String {
    let text = said
        .pointer("/error/message")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| text_of(said, "message"))
        .or_else(|| text_of(said, "error"))
        .or_else(|| said.as_str().map(str::to_owned))
        .unwrap_or_else(|| said.to_string());
    text.chars().take(200).collect()
}

/// `Retry-After` (seconds) or the body's `retry_after`, in ms, an hour at most.
fn retry_after(headers: &HeaderMap, said: &Value) -> Option<u64> {
    let header = headers.get("retry-after").and_then(|value| value.to_str().ok()).and_then(|value| value.trim().parse::<f64>().ok());
    let body = said.pointer("/error/retry_after").or_else(|| said.get("retry_after")).and_then(Value::as_f64);
    header.or(body).filter(|seconds| seconds.is_finite() && *seconds >= 0.0).map(|seconds| (seconds.min(3600.0) * 1000.0) as u64)
}

/// A setting refused at `configure`, naming it (`data.invalid`) for the
/// host's check.
fn invalid_setting(name: &str, message: String) -> Fail {
    Fail { code: code::INVALID_PARAMS, message, data: Some(json!({ "invalid": [name] })) }
}

/// Plain words for a health's `reason`: one line, at most [`REASON_MOST`]
/// characters.
fn plain(words: &str) -> String {
    let line: String = words.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if line.chars().count() <= REASON_MOST {
        return line;
    }
    let mut cut: String = line.chars().take(REASON_MOST - 1).collect();
    cut.push('…');
    cut
}

/// The words of a message that may be a pairing phrase: a message of
/// text alone.
fn claim_text(message: &Received) -> Option<String> {
    if message.event != InboundEvent::Message || message.parts.is_empty() || message.parts.iter().any(|part| part.kind != PartKind::Text) {
        return None;
    }
    let text: Vec<&str> = message.parts.iter().filter_map(|part| part.text.as_deref()).collect();
    Some(text.join(" ")).filter(|text| !text.trim().is_empty())
}

/// The account's lines as Linq lists them: each once, E.164, shared on a
/// plan with a shared line (Sandbox, Hobby), with its state.
fn account_lines(numbers: &Value, tier: &PluginTier) -> Vec<AccountLine> {
    let shared_plan = matches!(tier.id.as_str(), "sandbox" | "hobby");
    let mut out: Vec<AccountLine> = Vec::new();
    for row in lines_of(numbers) {
        let Some(address) = text_of(row, "phone_number").map(|number| normal_address(&number)).filter(|number| number.starts_with('+')) else { continue };
        if out.iter().any(|line| line.address == address) {
            continue;
        }
        let said = text_of(row, "line_status").or_else(|| text_of(row, "status"));
        let reputation = row.pointer("/reputation/state").and_then(Value::as_str).map(str::to_ascii_uppercase);
        let status = match (said.as_deref().map(str::to_ascii_lowercase).as_deref(), reputation.as_deref()) {
            (Some("flagged"), _) | (_, Some("DELIVERY_LIMITED")) => "suspended".to_owned(),
            (said, _) => line_status(said),
        };
        let label = ["display_name", "name", "label", "nickname"].iter().find_map(|key| text_of(row, key));
        let shared = flag(row, "shared") || flag(row, "is_shared") || shared_plan;
        out.push(AccountLine { address, kind: Address::Phone, label, shared, status: Some(status) });
    }
    out
}

fn rate_limited(ms: u64, linq: Option<i64>) -> Fail {
    Fail { code: code::RATE_LIMITED, message: format!("Linq's rate limit: try again in {} s", ms.div_ceil(1000)), data: Some(json!({ "retry_after_ms": ms, "linq_code": linq.unwrap_or(1007) })) }
}

/// Why Linq's answer is a refusal; none when it took it.
fn refusal(status: u16, headers: &HeaderMap, said: &Value) -> Option<Fail> {
    if (200..300).contains(&status) && said.get("success") != Some(&Value::Bool(false)) {
        return None;
    }
    let linq = linq_code(said);
    let reason = words(said);
    let (code, message) = match (linq, status) {
        (Some(1007), _) | (_, 429) => return Some(rate_limited(retry_after(headers, said).unwrap_or(60_000), linq)),
        (Some(2008), _) => (code::REFUSED, format!("Linq does not let this line message them: a Sandbox line reaches only contacts who texted it first or are allowlisted, and a Hobby line up to 20 contacts ({reason})")),
        (Some(2011), _) => (code::REFUSED, format!("This feature is not available on your Linq account or plan ({reason})")),
        (Some(2016), _) => (code::NOT_SUPPORTED, format!("Linq does this in 1:1 chats only, not in group chats ({reason})")),
        (Some(2017), _) => (code::NOT_SUPPORTED, format!("Linq cannot do this on the chat's current service, SMS or RCS ({reason})")),
        (Some(2024), _) => (code::UNREACHABLE, "They opted out of messages from this line (they texted STOP); Linq refuses every send to them until they message you again".to_owned()),
        (Some(2026), _) => (code::UNREACHABLE, "They are on this Linq account's blocklist".to_owned()),
        (Some(2027), _) => (code::REFUSED, "Linq restricts this line from sending because of its reputation; send from another line or wait for it to recover".to_owned()),
        (Some(2032), _) => (code::REFUSED, format!("This line's plan has no international SMS or RCS, so it cannot text them outside the US and Canada ({reason})")),
        (Some(2033), _) => (code::REFUSED, "This phone number is unpublished, so Linq refuses sends from it; publish it in the Linq dashboard".to_owned()),
        (Some(2004), _) | (_, 401) => (code::AUTH_FAILED, "Linq refused the API token".to_owned()),
        (_, 403) => (code::REFUSED, format!("Linq refused it: {reason}")),
        _ => (code::PROVIDER, format!("Linq answered {status}: {reason}")),
    };
    // Linq's own words, when it gave some, kept apart from the rest of
    // its answer (a `doc_url` is not the error's words).
    let said_words = said.pointer("/error/message").or_else(|| said.get("message")).and_then(Value::as_str);
    let data = linq.map(|linq| match said_words {
        Some(words) => json!({ "linq_code": linq, "linq_message": words }),
        None => json!({ "linq_code": linq }),
    });
    Some(Fail { code, message, data })
}

/// What Linq's answer to a contact card call means: set, a skip no retry
/// here mends (not iMessage, its card limit), or a failure.
fn card_outcome(status: u16, headers: &HeaderMap, said: &Value) -> Result<ProfilePhotoResult, Fail> {
    let linq = linq_code(said);
    if status == 503 || linq == Some(4004) {
        return Ok(ProfilePhotoResult::skipped("Linq's contact card limit was reached (three changes a line every ten minutes); it is set again when the picture changes"));
    }
    match refusal(status, headers, said) {
        None => Ok(ProfilePhotoResult::applied()),
        Some(refused) => card_skip(refused),
    }
}

/// A refusal that is a skip for a contact card, else the failure.
fn card_skip(failed: Fail) -> Result<ProfilePhotoResult, Fail> {
    match (failed.code, linq_code_of(&failed)) {
        (code::RATE_LIMITED, _) | (_, Some(4004)) => Ok(ProfilePhotoResult::skipped("Linq's contact card limit was reached (three changes a line every ten minutes); it is set again when the picture changes")),
        (_, Some(2011)) => Ok(ProfilePhotoResult::skipped("Linq sets contact cards on iMessage lines only, and this line is not one")),
        (code::REFUSED, _) => Ok(ProfilePhotoResult::skipped(failed.message)),
        _ => Err(failed),
    }
}

/// Whether Linq's words say an edit is out of its window or its count.
fn edit_window(words: &str) -> bool {
    let words = words.to_ascii_lowercase();
    ["15 min", "minute", "5 times", "five times", "edit limit", "too many edits", "maximum", "window", "expired", "no longer", "cannot be edited", "can't be edited"].iter().any(|phrase| words.contains(phrase))
}

// --- plans and health -----------------------------------------------------------

/// What every plan has.
const CORE: &[&str] = &["direct_dm", "media", "voice_note", "reaction", "reply_to", "typing", "read_receipt", "edit", "sms_rcs_fallback"];
const PAID: &[&str] = &["direct_dm", "dedicated_line", "proactive_outbound", "group_reply", "group_create", "media", "voice_note", "reaction", "reply_to", "typing", "read_receipt", "edit", "sms_rcs_fallback"];

fn features(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

fn pending_tier() -> PluginTier {
    PluginTier::unknown("Plan pending detection", &["direct_dm"])
}

fn group_restrictions() -> [TierRestriction; 2] {
    [
        TierRestriction::new("group_reply", "Group messaging", "Group messaging requires Linq Business plan"),
        TierRestriction::new("group_create", "Create group chats", "Group chats require Linq Business plan"),
    ]
}

fn sandbox_tier(source: &str) -> PluginTier {
    let mut unavailable = vec![TierRestriction::new("proactive_outbound", "Message contacts first", "Sandbox requires contacts to text first or be allowlisted")];
    unavailable.extend(group_restrictions());
    unavailable.push(TierRestriction::new("dedicated_line", "Dedicated phone number", "Sandbox uses a temporary shared number"));
    PluginTier { id: "sandbox".into(), label: "Free Sandbox — 7-day trial".into(), source: source.into(), available: features(CORE), unavailable }
}

fn hobby_tier(source: &str) -> PluginTier {
    let mut unavailable = group_restrictions().to_vec();
    unavailable.push(TierRestriction::new("dedicated_line", "Dedicated phone number", "Hobby uses a shared line with up to 20 contacts; dedicated numbers require Business"));
    PluginTier { id: "hobby".into(), label: "Hobby — Free".into(), source: source.into(), available: features(CORE), unavailable }
}

fn paid_tier(id: &str, label: &str, source: &str) -> PluginTier {
    PluginTier { id: id.into(), label: label.into(), source: source.into(), available: features(PAID), unavailable: Vec::new() }
}

/// A plan's name in one form: `Free Sandbox`, `free-sandbox` and
/// `FREE_SANDBOX` are all `free_sandbox`.
fn normal_plan(plan: &str) -> String {
    plan.trim().to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join("_")
}

/// A plan by its name, or none for a name not known.
fn named_tier(plan: &str, source: &str) -> Option<PluginTier> {
    Some(match normal_plan(plan).as_str() {
        "sandbox" | "free_sandbox" | "trial" | "free_trial" | "sandbox_trial" => sandbox_tier(source),
        "hobby" | "hobby_free" | "free" => hobby_tier(source),
        "business" | "business_dedicated" | "dedicated" | "paid" | "pro" => paid_tier("business", "Business — Dedicated", source),
        "enterprise" => paid_tier("enterprise", "Enterprise", source),
        _ => return None,
    })
}

/// The plan as Linq's answers tell it: a plan named in them (Linq's API
/// names none today), else several lines on the account, which only
/// Business and Enterprise have. Else nothing is known.
fn detect_tier(numbers: &Value, chats: Option<&Value>) -> Option<PluginTier> {
    if let Some(plan) = [Some(numbers), chats].into_iter().flatten().find_map(|said| plan_in(said, 0)) {
        if let Some(tier) = named_tier(&plan, source::API) {
            return Some(tier);
        }
    }
    (lines_of(numbers).len() >= 2).then(|| paid_tier("business", "Business — Dedicated", source::API))
}

/// A plan named near the top of an answer.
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
    ["data", "account", "partner", "subscription"].iter().filter_map(|key| map.get(*key)).find_map(|inner| plan_in(inner, depth + 1))
}

fn lines_of(numbers: &Value) -> Vec<&Value> {
    let rows = match numbers {
        Value::Array(rows) => Some(rows),
        Value::Object(map) => map.get("phone_numbers").and_then(Value::as_array),
        _ => None,
    };
    rows.into_iter().flatten().filter(|row| text_of(row, "phone_number").is_some()).collect()
}

fn first_line(numbers: &Value) -> Option<String> {
    lines_of(numbers).first().and_then(|row| text_of(row, "phone_number")).map(|line| normal_address(&line)).filter(|line| line.starts_with('+'))
}

/// Our line's row in Linq's list of lines.
fn line_row<'a>(numbers: &'a Value, line: &str) -> Option<&'a Value> {
    lines_of(numbers).into_iter().find(|row| text_of(row, "phone_number").is_some_and(|number| normal_address(&number) == line))
}

/// Whether Linq lists a line as active and in good standing.
fn line_healthy(row: &Value) -> bool {
    let state = row.pointer("/reputation/state").and_then(Value::as_str).unwrap_or("HEALTHY").to_ascii_uppercase();
    let flagged = text_of(row, "line_status").is_some_and(|status| status.eq_ignore_ascii_case("FLAGGED"));
    let said = row.pointer("/reputation/state").is_some();
    said && !flagged && matches!(state.as_str(), "HEALTHY" | "WATCH")
}

/// A word on our line's standing, when Linq says it needs one: flagged,
/// `NEEDS_ATTENTION` or `DELIVERY_LIMITED`. Every line when none is ours.
fn reputation_note(numbers: &Value, line: Option<&str>) -> Option<String> {
    let notes: Vec<String> = lines_of(numbers)
        .into_iter()
        .filter(|row| line.is_none_or(|line| text_of(row, "phone_number").is_some_and(|number| normal_address(&number) == line)))
        .filter_map(|row| {
            let number = text_of(row, "phone_number").unwrap_or_default();
            let state = row.pointer("/reputation/state").and_then(Value::as_str).unwrap_or("HEALTHY").to_ascii_uppercase();
            let reasons = row.pointer("/reputation/reason_codes").and_then(Value::as_array).map(|codes| codes.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).filter(|codes| !codes.is_empty());
            let because = reasons.map_or_else(String::new, |reasons| format!(" ({reasons})"));
            let flagged = text_of(row, "line_status").is_some_and(|status| status.eq_ignore_ascii_case("FLAGGED"));
            match state.as_str() {
                "DELIVERY_LIMITED" => Some(format!("Linq reports {number}'s outbound messages are not being delivered (DELIVERY_LIMITED{because}); pause new conversations on it.")),
                "NEEDS_ATTENTION" => Some(format!("Linq flags {number}'s reputation as NEEDS_ATTENTION{because}; slow down new conversations.")),
                _ if flagged => Some(format!("Linq has flagged {number}; it may be limited.")),
                _ => None,
            }
        })
        .collect();
    (!notes.is_empty()).then(|| notes.join(" "))
}

/// The plugin's standing apart from reaching Linq: degraded while
/// something a member should fix is wrong.
fn standing(memory: &Memory) -> (HealthState, Option<String>) {
    // Plain words for the member: what Linq answered (a status, its own
    // words) is the health's `detail` ([`failure_detail`]).
    let failing = memory.poll_failure.as_ref().filter(|(_, times)| *times >= POLL_FAILS_SHOWN).map(|(_, times)| format!("Reading new messages from Linq failed {times} times in a row."));
    let notes: Vec<&str> = [memory.zdr.then_some(ZDR_NOTE), memory.restricted_now(), memory.reputation.as_deref(), memory.line_note.as_deref(), failing.as_deref()].into_iter().flatten().collect();
    if notes.is_empty() {
        (HealthState::Ok, None)
    } else if memory.line_unlisted {
        // A line that is not the account's is set up again, not waited out.
        (HealthState::NeedsSetup, Some(notes.join(" ")))
    } else {
        (HealthState::Degraded, Some(notes.join(" ")))
    }
}

/// What the polls failing in a row last said, raw (Linq's status and
/// words), once they are shown.
fn failure_detail(memory: &Memory) -> Option<String> {
    memory.poll_failure.as_ref().filter(|(_, times)| *times >= POLL_FAILS_SHOWN).map(|(why, _)| why.clone())
}

/// A health with what a configured line that is not the account's means:
/// it needs setting up, the setting named. The state and the kind agree.
fn with_line_trouble(health: Health, unlisted: bool) -> Health {
    if !unlisted {
        return health;
    }
    Health { state: HealthState::NeedsSetup, error_kind: Some("invalid_settings".into()), invalid: vec!["from_number".into()], ..health }
}

fn with_learned(mut tier: PluginTier, learned: &[TierRestriction]) -> PluginTier {
    for restriction in learned {
        if tier.restriction(&restriction.feature).is_none() {
            tier.available.retain(|feature| *feature != restriction.feature);
            tier.unavailable.push(restriction.clone());
        }
    }
    tier
}

fn feature_label(feature: &str) -> &'static str {
    match feature {
        "group_reply" => "Group messaging",
        "group_create" => "Create group chats",
        "voice_note" => "Voice memos",
        "media" => "Photos and files",
        "reaction" => "Reactions",
        "typing" => "Typing indicators",
        "read_receipt" => "Read receipts",
        "edit" => "Editing messages",
        "proactive_outbound" => "Message contacts first",
        _ => "Messaging",
    }
}

/// A refusal for the plan, said with the plan the line is on.
fn on_plan(refused: Fail, tier: &PluginTier) -> Fail {
    let about_plan = matches!(linq_code_of(&refused), Some(2008 | 2011 | 2032));
    if refused.code != code::REFUSED || !about_plan || tier.is_unknown() {
        return refused;
    }
    Fail { message: format!("{} (this line is on the {} plan)", refused.message, tier.label), ..refused }
}

// --- time --------------------------------------------------------------------

fn time_of(row: &Value) -> Option<i64> {
    ["created_at", "sent_at", "updated_at"].iter().find_map(|key| row.get(*key).and_then(time_value))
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
    let (y, m) = if m <= 2 { (y - 1, m + 12) } else { (y, m) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m - 3) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 24 + h) * 60 + min) * 60_000 + s * 1000 + ms - offset * 60_000)
}

// --- files ---------------------------------------------------------------------

/// A file streamed from disk, a bounded read per frame.
struct FileBody {
    file: Option<std::fs::File>,
    left: u64,
    buf: Vec<u8>,
}

impl Body for FileBody {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, std::io::Error>>> {
        let this = self.get_mut();
        if this.left == 0 {
            this.file = None;
            return Poll::Ready(None);
        }
        let Some(file) = this.file.as_mut() else { return Poll::Ready(None) };
        use std::io::Read as _;
        let want = this.buf.len().min(usize::try_from(this.left).unwrap_or(usize::MAX));
        match file.read(&mut this.buf[..want]) {
            Err(err) => Poll::Ready(Some(Err(err))),
            Ok(0) => Poll::Ready(Some(Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "the file shrank while it was sent")))),
            Ok(n) => {
                this.left -= n as u64;
                Poll::Ready(Some(Ok(Frame::data(Bytes::copy_from_slice(&this.buf[..n])))))
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        self.left == 0
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.left)
    }
}

/// `O_NOFOLLOW`: an open that refuses a link where the name was.
#[cfg(any(target_os = "linux", target_os = "android"))]
const NO_FOLLOW: i32 = 0o400_000;
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly"))]
const NO_FOLLOW: i32 = 0x0100;
#[cfg(all(unix, not(any(target_os = "linux", target_os = "android", target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly"))))]
const NO_FOLLOW: i32 = 0;

/// Opens a file to upload, refusing a link.
fn open_source(path: &Path) -> Result<std::fs::File, String> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(NO_FOLLOW);
    }
    let file = options.open(path).map_err(|err| format!("{}: {err}", path.display()))?;
    if !file.metadata().map_err(|err| err.to_string())?.file_type().is_file() {
        return Err(format!("{} is not a plain file", path.display()));
    }
    Ok(file)
}

/// Opens the host's file for writing, refusing a link. Nothing is cut
/// until the file opened is known to be the plain file the name is.
fn open_dest(dest: &Path) -> Result<std::fs::File, String> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true);
    #[cfg(unix)]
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
    file.set_len(0).map_err(|err| format!("{}: {err}", dest.display()))?;
    Ok(file)
}

/// Only https files, or files at Linq's own configured address.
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

/// Whether text may go in a header as it is: visible ASCII and spaces.
fn header_safe(value: &str) -> bool {
    !value.is_empty() && value.len() <= 4096 && value.bytes().all(|byte| (0x20..0x7f).contains(&byte))
}

/// Whether a header name is an HTTP token.
fn token_safe(name: &str) -> bool {
    !name.is_empty() && name.len() <= 128 && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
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

/// One JSON request to Linq's API: its status, headers and body.
async fn api(config: &Config, method: &str, path: &str, body: Option<Value>, extra: &[(&str, &str)]) -> Result<(u16, HeaderMap, Value), Net> {
    let url = format!("{}{path}", config.base);
    let bearer = format!("Bearer {}", config.token);
    if !header_safe(&bearer) {
        return Err(Net::NotSent("the API token has characters a header cannot carry".into()));
    }
    let mut headers: Vec<(&str, &str)> = vec![("authorization", bearer.as_str()), ("accept", "application/json")];
    let (body, length) = match body {
        Some(body) => {
            headers.push(("content-type", "application/json"));
            let bytes = Bytes::from(body.to_string());
            let length = bytes.len() as u64;
            (Full::new(bytes).map_err(|never| match never {}).boxed(), Some(length))
        }
        None => (empty(), None),
    };
    headers.extend_from_slice(extra);
    let response = request(method, &url, &headers, body, length, config.wait).await?;
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let said = read_json(response.into_body(), config.wait).await?;
    Ok((status, headers, said))
}

async fn read_json(body: Incoming, wait: Duration) -> Result<Value, Net> {
    let bytes = match tokio::time::timeout(wait, Limited::new(body, 8 << 20).collect()).await {
        Err(_) => return Err(Net::Uncertain(format!("Linq's answer did not finish in {} s", wait.as_secs()))),
        Ok(Err(err)) => return Err(Net::Uncertain(format!("Linq's answer broke off: {err}"))),
        Ok(Ok(collected)) => collected.to_bytes(),
    };
    if bytes.is_empty() {
        return Ok(Value::Null);
    }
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

fn proxy_of(target: &Url) -> Option<String> {
    // The tests' own server on this machine is reached straight.
    if cfg!(test) && matches!(target.host.as_str(), "127.0.0.1" | "localhost") {
        return None;
    }
    let keys: &[&str] = if target.https { &["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"] } else { &["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] };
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
    let proxy = proxy_of(target).map(|proxy| parse(&proxy)).transpose().map_err(|why| format!("the proxy: {why}"))?;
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
    static TLS: std::sync::OnceLock<Result<Arc<tokio_rustls::rustls::ClientConfig>, String>> = std::sync::OnceLock::new();
    let tls = TLS
        .get_or_init(|| {
            use tokio_rustls::rustls;
            let mut roots = rustls::RootCertStore::empty();
            if roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs).0 == 0 {
                roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            }
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let config = rustls::ClientConfig::builder_with_provider(provider)
                .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
                .map_err(|err| err.to_string())?
                .with_root_certificates(roots)
                .with_no_client_auth();
            Ok(Arc::new(config))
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
/// request going out, a failure is `NotSent`; after, `Uncertain`.
async fn request(method: &str, url: &str, headers: &[(&str, &str)], body: ReqBody, length: Option<u64>, wait: Duration) -> Result<hyper::Response<Incoming>, Net> {
    let target = parse(url).map_err(Net::NotSent)?;
    let (io, absolute) = connect(&target, wait).await.map_err(Net::NotSent)?;
    let uri = if absolute { url.to_owned() } else { target.path.clone() };
    let host = if target.port == if target.https { 443 } else { 80 } { target.host.clone() } else { format!("{}:{}", target.host, target.port) };
    let mut builder = hyper::Request::builder().method(method).uri(uri).header("host", host);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    if let Some(length) = length {
        builder = builder.header("content-length", length);
    }
    let request = builder.body(body).map_err(|err| Net::NotSent(err.to_string()))?;
    let (mut sender, connection) = hyper::client::conn::http1::handshake::<_, ReqBody>(TokioIo::new(io)).await.map_err(|err| Net::NotSent(err.to_string()))?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    match tokio::time::timeout(wait, sender.send_request(request)).await {
        Err(_) => Err(Net::Uncertain(format!("no answer in {} s", wait.as_secs_f32()))),
        Ok(Err(err)) => Err(Net::Uncertain(err.to_string())),
        Ok(Ok(response)) => Ok(response),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // --- a loopback Linq --------------------------------------------------------

    #[derive(Clone, Debug)]
    struct Hit {
        method: String,
        path: String,
        body: String,
        headers: Vec<(String, String)>,
    }

    impl Hit {
        fn json(&self) -> Value {
            serde_json::from_str(&self.body).unwrap_or(Value::Null)
        }

        fn header(&self, name: &str) -> Option<&str> {
            self.headers.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
        }

        fn is(&self, method: &str, path: &str) -> bool {
            self.method == method && (self.path == path || self.path.starts_with(&format!("{path}?")))
        }
    }

    /// Status, body (a JSON string is sent raw) and extra headers.
    type Answer = (u16, Value, Vec<(&'static str, String)>);
    type Route = Arc<dyn Fn(&Hit) -> Answer + std::marker::Send + Sync>;

    struct Mock {
        base: String,
        hits: Arc<Mutex<Vec<Hit>>>,
    }

    impl Mock {
        fn hits(&self) -> Vec<Hit> {
            locked(&self.hits).clone()
        }

        fn to(&self, method: &str, path: &str) -> Vec<Hit> {
            self.hits().into_iter().filter(|hit| hit.is(method, path)).collect()
        }
    }

    fn ok(body: Value) -> Answer {
        (200, body, Vec::new())
    }

    fn linq_error(status: u16, code: i64, message: &str) -> Answer {
        (status, json!({ "success": false, "error": { "status": status, "code": code, "message": message } }), Vec::new())
    }

    async fn mock(route: impl Fn(&Hit) -> Answer + std::marker::Send + Sync + 'static) -> Mock {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let hits: Arc<Mutex<Vec<Hit>>> = Arc::default();
        let route: Route = Arc::new(route);
        let served = hits.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve(stream, served.clone(), route.clone()));
            }
        });
        Mock { base, hits }
    }

    async fn serve(mut stream: TcpStream, hits: Arc<Mutex<Vec<Hit>>>, route: Route) {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 16384];
        let head_end = loop {
            if let Some(at) = buf.windows(4).position(|window| window == b"\r\n\r\n") {
                break at + 4;
            }
            match stream.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
        let mut lines = head.split("\r\n");
        let mut first = lines.next().unwrap_or_default().split_whitespace();
        let (method, path) = (first.next().unwrap_or_default().to_owned(), first.next().unwrap_or_default().to_owned());
        let headers: Vec<(String, String)> = lines.filter_map(|line| line.split_once(':')).map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned())).collect();
        let length: usize = headers.iter().find(|(name, _)| name == "content-length").and_then(|(_, value)| value.parse().ok()).unwrap_or(0);
        while buf.len() < head_end + length {
            match stream.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
        let hit = Hit { method, path, body: String::from_utf8_lossy(&buf[head_end..head_end + length]).into_owned(), headers };
        locked(&hits).push(hit.clone());
        let (status, body, extra) = route(&hit);
        let text = match &body {
            Value::Null => String::new(),
            Value::String(raw) => raw.clone(),
            other => other.to_string(),
        };
        let text = if status == 204 { String::new() } else { text };
        let mut response = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n", text.len());
        for (name, value) in extra {
            response.push_str(&format!("{name}: {value}\r\n"));
        }
        response.push_str("\r\n");
        response.push_str(&text);
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;
    }

    // --- the plugin under test --------------------------------------------------

    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Captured {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            locked(&self.0).extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Captured {
        /// The params of every notification of this method.
        fn said(&self, name: &str) -> Vec<Value> {
            let text = String::from_utf8_lossy(&locked(&self.0)).into_owned();
            text.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()).filter(|message| message["method"] == name).map(|message| message["params"].clone()).collect()
        }
    }

    fn scratch() -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("pill-linq-test-{}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    async fn configured(plugin: &Plugin, mock: &Mock, dir: &Path, settings: Value) {
        let mut all = json!({ "base_url": mock.base, "from_number": "+15550000001", "timeout_ms": 5000, "poll_budget_per_minute": 1000 });
        if let (Some(all), Some(more)) = (all.as_object_mut(), settings.as_object()) {
            for (name, value) in more {
                all.insert(name.clone(), value.clone());
            }
        }
        let mut secrets = serde_json::Map::new();
        secrets.insert("api_token".into(), json!("tok_test"));
        let configure = Configure { channel: "linq".into(), settings: all, secrets, own_address: None, webhook_url: None, data_dir: dir.display().to_string(), protocol: None, check_only: false };
        plugin.configure(configure).await.unwrap();
    }

    async fn linq(mock: &Mock, settings: Value) -> (Plugin, Captured, PathBuf) {
        let captured = Captured::default();
        let plugin = Plugin::new(Arc::new(Mutex::new(Box::new(captured.clone()))));
        let dir = scratch();
        configured(&plugin, mock, &dir, settings).await;
        (plugin, captured, dir)
    }

    fn send_to(address: &str, parts: Vec<Part>) -> Send {
        let kind = if address.starts_with("group:") { Address::GroupId } else if address.contains('@') { Address::Email } else { Address::Phone };
        Send::to(Target { kind, address: address.into() }, parts)
    }

    fn file(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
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

    fn chat_row(id: &str, others: &[&str], group: bool, updated: i64) -> Value {
        let mut handles = vec![json!({ "id": "h-me", "handle": "+15550000001", "service": "iMessage", "is_me": true, "joined_at": iso(0) })];
        handles.extend(others.iter().enumerate().map(|(n, handle)| json!({ "id": format!("h-{n}"), "handle": handle, "service": "iMessage", "is_me": false, "status": "active", "joined_at": iso(0) })));
        json!({ "id": id, "display_name": if group { json!("Team") } else { Value::Null }, "service": "iMessage", "handles": handles, "is_archived": false, "is_group": group, "created_at": iso(0), "updated_at": iso(updated), "health_status": { "status": "HEALTHY", "doc_url": "https://docs.linqapp.com", "updated_at": iso(0) } })
    }

    fn text_row(id: &str, chat: &str, from: &str, ours: bool, text: &str, at: i64) -> Value {
        json!({ "id": id, "chat_id": chat, "is_from_me": ours, "is_delivered": true, "is_read": false, "delivery_status": if ours { "delivered" } else { "received" }, "service": "iMessage", "from_handle": { "id": "h", "handle": from, "service": "iMessage", "is_me": ours, "joined_at": iso(0) }, "parts": [{ "type": "text", "value": text, "reactions": [] }], "created_at": iso(at), "updated_at": iso(at) })
    }

    // --- plans ------------------------------------------------------------------

    #[test]
    fn each_plan_carries_its_exact_feature_keys() {
        let sandbox = named_tier("Free Sandbox", source::CONFIG).unwrap();
        assert_eq!(sandbox.id, "sandbox");
        assert_eq!(sandbox.available, features(&["direct_dm", "media", "voice_note", "reaction", "reply_to", "typing", "read_receipt", "edit", "sms_rcs_fallback"]));
        let off: Vec<&str> = sandbox.unavailable.iter().map(|r| r.feature.as_str()).collect();
        assert_eq!(off, ["proactive_outbound", "group_reply", "group_create", "dedicated_line"]);
        assert_eq!(sandbox.restriction("proactive_outbound").unwrap().reason, "Sandbox requires contacts to text first or be allowlisted");
        assert_eq!(sandbox.restriction("group_reply").unwrap().reason, "Group messaging requires Linq Business plan");
        assert_eq!(sandbox.restriction("group_create").unwrap().reason, "Group chats require Linq Business plan");
        assert_eq!(sandbox.restriction("dedicated_line").unwrap().reason, "Sandbox uses a temporary shared number");

        let hobby = named_tier("hobby", source::CONFIG).unwrap();
        assert_eq!((hobby.id.as_str(), hobby.label.as_str()), ("hobby", "Hobby — Free"));
        let off: Vec<&str> = hobby.unavailable.iter().map(|r| r.feature.as_str()).collect();
        assert_eq!(off, ["group_reply", "group_create", "dedicated_line"]);
        assert!(hobby.allows("proactive_outbound") && hobby.available.contains(&"edit".to_owned()));
        assert!(hobby.restriction("dedicated_line").unwrap().reason.contains("up to 20 contacts"));

        for (plan, id, label) in [("business", "business", "Business — Dedicated"), ("Enterprise", "enterprise", "Enterprise")] {
            let tier = named_tier(plan, source::API).unwrap();
            assert_eq!((tier.id.as_str(), tier.label.as_str(), tier.source.as_str()), (id, label, "api"));
            assert!(tier.unavailable.is_empty());
            assert_eq!(tier.available, features(PAID));
        }
        let unknown = pending_tier();
        assert!(unknown.is_unknown() && unknown.available == ["direct_dm"] && unknown.label == "Plan pending detection");
        assert!(named_tier("platinum", source::CONFIG).is_none());
    }

    #[tokio::test]
    async fn health_detects_the_plan_from_linq_or_the_setting() {
        let line = |number: &str| json!({ "id": format!("pn-{number}"), "phone_number": number, "line_status": "ACTIVE", "reputation": { "state": "HEALTHY", "reason_codes": [], "status": "HEALTHY", "doc_url": "x" } });
        let numbers = Arc::new(Mutex::new(json!({ "phone_numbers": [line("+15550000001")] })));
        let shown = numbers.clone();
        let mock = mock(move |hit| {
            if hit.is("GET", "/v3/phone_numbers") {
                assert_eq!(hit.header("authorization"), Some("Bearer tok_test"));
                return ok(locked(&shown).clone());
            }
            ok(json!({ "chats": [], "next_cursor": null }))
        })
        .await;
        // One line, no plan named: pending.
        let (plugin, _, dir) = linq(&mock, json!({})).await;
        let health = plugin.health().await;
        assert_eq!(health["state"], "ok");
        assert_eq!(health["tier"]["id"], "unknown");
        assert_eq!(health["tier"]["available"], json!(["direct_dm"]));
        // Several lines: Business.
        *locked(&numbers) = json!({ "phone_numbers": [line("+15550000001"), line("+15550000002")] });
        let health = plugin.health().await;
        assert_eq!((health["tier"]["id"].clone(), health["tier"]["source"].clone()), (json!("business"), json!("api")));
        // A plan named in the answer wins.
        *locked(&numbers) = json!({ "phone_numbers": [line("+15550000001")], "plan": "Enterprise" });
        assert_eq!(plugin.health().await["tier"]["id"], "enterprise");
        // The member's setting wins over everything.
        for (plan, id) in [("sandbox", "sandbox"), ("hobby", "hobby"), ("business", "business"), ("enterprise", "enterprise")] {
            configured(&plugin, &mock, &dir, json!({ "plan": plan })).await;
            let health = plugin.health().await;
            assert_eq!((health["tier"]["id"].clone(), health["tier"]["source"].clone()), (json!(id), json!("config")), "{plan}");
        }
        let captured = Captured::default();
        let bad = Plugin::new(Arc::new(Mutex::new(Box::new(captured))));
        let mut secrets = serde_json::Map::new();
        secrets.insert("api_token".into(), json!("t"));
        let refused = bad.configure(Configure { channel: "c".into(), settings: json!({ "plan": "gold" }), secrets, own_address: None, webhook_url: None, data_dir: String::new(), protocol: None, check_only: false }).await.unwrap_err();
        assert_eq!(refused.code, code::INVALID_PARAMS);
        assert_eq!(refused.data, Some(json!({ "invalid": ["plan"] })), "the setting is named for the check");
    }

    #[tokio::test]
    async fn health_needs_a_token_and_says_a_refused_one() {
        let mock = mock(|_| linq_error(401, 2004, "unauthorized")).await;
        let captured = Captured::default();
        let plugin = Plugin::new(Arc::new(Mutex::new(Box::new(captured))));
        assert_eq!(plugin.health().await["state"], "needs_setup");
        let (plugin, _, _) = linq(&mock, json!({})).await;
        let health = plugin.health().await;
        assert_eq!(health["state"], "needs_setup");
        assert!(health["reason"].as_str().unwrap().contains("refused the API token"));
        assert_eq!(health["error_kind"], "auth_failed");
        assert_eq!(health["invalid"], json!(["api_token"]));
        assert!(health["detail"].as_str().unwrap().contains("401"), "{health}");
        assert!(!health.to_string().contains("tok_test"), "never the token");
    }

    #[tokio::test]
    async fn a_rate_limited_probe_says_when_to_try_again() {
        let mock = mock(|_| (429, json!({ "error": { "code": 1007, "message": "slow down" } }), vec![("retry-after", "7".to_owned())])).await;
        let (plugin, _, _) = linq(&mock, json!({})).await;
        let health = plugin.health().await;
        assert_eq!(health["error_kind"], "rate_limited");
        assert_eq!(health["retry_after_ms"], 7000);
    }

    #[tokio::test]
    async fn a_check_only_configure_starts_no_poll_and_writes_nothing_and_still_probes() {
        let mock = mock(|hit| {
            if hit.is("GET", "/v3/phone_numbers") {
                return ok(json!({ "phone_numbers": [{ "id": "p", "phone_number": "+15550000001", "line_status": "ACTIVE" }] }));
            }
            ok(json!({ "chats": [], "next_cursor": null }))
        })
        .await;
        let captured = Captured::default();
        let plugin = Arc::new(Plugin::new(Arc::new(Mutex::new(Box::new(captured.clone())))));
        let dir = scratch();
        let mut secrets = serde_json::Map::new();
        secrets.insert("api_token".into(), json!("tok_test"));
        let settings = json!({ "base_url": mock.base, "timeout_ms": 5000 });
        plugin.configure(Configure { channel: "linq".into(), settings, secrets, own_address: None, webhook_url: None, data_dir: dir.display().to_string(), protocol: None, check_only: true }).await.unwrap();
        plugin.start_inbound();
        assert!(locked(&plugin.tasks).is_empty(), "no poll");
        let health = plugin.health().await;
        assert_eq!(health["state"], "ok");
        assert_eq!(mock.to("GET", "/v3/phone_numbers").len(), 1, "a real probe");
        assert_eq!(health["own_address"], json!({ "kind": "phone", "address": "+15550000001" }), "the account's only line");
        assert!(mock.hits().iter().all(|hit| hit.method == "GET"), "nothing sent");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing written");
    }

    #[tokio::test]
    async fn health_lists_the_accounts_lines_once_with_their_state() {
        let mock = mock(|hit| {
            if hit.is("GET", "/v3/phone_numbers") {
                return ok(json!({ "phone_numbers": [
                    { "id": "a", "phone_number": "+1 (555) 000-0001", "line_status": "ACTIVE", "reputation": { "state": "HEALTHY" } },
                    { "id": "b", "phone_number": "+15550000002", "line_status": "FLAGGED" },
                    { "id": "c", "phone_number": "+15550000003", "line_status": "PROVISIONING", "display_name": "Support" },
                    { "id": "d", "phone_number": "+15550000001", "line_status": "ACTIVE" }
                ] }));
            }
            ok(json!({ "chats": [], "next_cursor": null }))
        })
        .await;
        let (plugin, _, _) = linq(&mock, json!({ "plan": "hobby" })).await;
        let health = plugin.health().await;
        let lines = health["lines"].as_array().unwrap();
        assert_eq!(lines.len(), 3, "each line once: {health}");
        assert_eq!(lines[0], json!({ "address": "+15550000001", "kind": "phone", "shared": true, "status": "active" }));
        assert_eq!(lines[1]["status"], "suspended");
        assert_eq!((lines[2]["status"].clone(), lines[2]["label"].clone()), (json!("pending"), json!("Support")));
        assert_eq!(health["own_address"], json!({ "kind": "phone", "address": "+15550000001" }));
        assert_eq!(health["account_label"], "Linq Hobby — Free");
        assert!(health.get("error_kind").is_none(), "{health}");
        // A line that is not the account's is named.
        configured(&plugin, &mock, &scratch(), json!({ "from_number": "+15550000099" })).await;
        let health = plugin.health().await;
        assert_eq!(health["error_kind"], "invalid_settings");
        assert_eq!(health["invalid"], json!(["from_number"]));
        assert!(health.get("own_address").is_none(), "{health}");
        // Business: lines of its own, not shared.
        configured(&plugin, &mock, &scratch(), json!({ "plan": "business" })).await;
        assert_eq!(plugin.health().await["lines"][0]["shared"], false);
    }

    #[tokio::test]
    async fn the_pairing_phrase_texted_one_to_one_claims_the_line_and_is_never_passed_on_or_answered() {
        let (mock, world) = world().await;
        let (plugin, captured, _) = linq(&mock, json!({})).await;
        let shown = plugin.pair_start().await.unwrap();
        let phrase = shown["show"]["value"].as_str().unwrap().to_owned();
        assert_eq!(shown["show"]["kind"], "code");
        assert_eq!(shown["show"]["to"], "+15550000001");
        assert!(!phrase.chars().any(|c| c.is_ascii_digit()), "{phrase}");
        let now = now_ms();
        *locked(&world.chats) = vec![chat_row("c-1", &["+15550000002"], false, now)];
        locked(&world.messages).insert(
            "c-1".into(),
            vec![text_row("m-hi", "c-1", "+15550000002", false, "hello", now - 200), text_row("m-claim", "c-1", "+15550000002", false, &format!(" {} ", phrase.to_uppercase()), now - 100)],
        );
        plugin.poll_once(&plugin.config()).await.unwrap();
        let received: Vec<Value> = captured.said(method::RECEIVED).iter().map(|one| one["id"].clone()).collect();
        assert_eq!(received, vec![json!("m-hi")], "the claim is swallowed");
        let paired = plugin.pairing.finish(Duration::from_secs(1)).await;
        assert!(paired.paired);
        assert_eq!(paired.member_address, Some(Target { kind: Address::Phone, address: "+15550000002".into() }));
        assert_eq!(paired.own_address, Some(Target { kind: Address::Phone, address: "+15550000001".into() }));
        // Never answered: nothing but reads went to Linq.
        assert!(mock.hits().iter().all(|hit| hit.method == "GET"), "{:?}", mock.hits());
        // A backfill never gives it either.
        let back = plugin.backfill(Backfill { since: now - 60_000 }).await.unwrap();
        let ids: Vec<Value> = back["received"].as_array().unwrap().iter().map(|one| one["id"].clone()).collect();
        assert_eq!(ids, vec![json!("m-hi")]);
    }

    /// Pairing writes the line's own address, which starts the channel
    /// again: the new process reads the same span again (the poll's
    /// overlap, the host's backfill). The claim it swallowed was kept with
    /// the cursor, so it is never given, and nothing is sent.
    #[tokio::test]
    async fn a_swallowed_claim_read_again_after_a_restart_is_never_passed_on() {
        let (mock, world) = world().await;
        let (plugin, captured, dir) = linq(&mock, json!({})).await;
        let phrase = plugin.pair_start().await.unwrap()["show"]["value"].as_str().unwrap().to_owned();
        let now = now_ms();
        *locked(&world.chats) = vec![chat_row("c-1", &["+15550000002"], false, now)];
        locked(&world.messages).insert("c-1".into(), vec![text_row("m-claim", "c-1", "+15550000002", false, &phrase, now - 100)]);
        plugin.poll_once(&plugin.config()).await.unwrap();
        assert!(captured.said(method::RECEIVED).is_empty(), "swallowed");
        assert!(plugin.pairing.finish(Duration::from_secs(1)).await.paired);
        // Kept beside the cursor, with when.
        let saved: Value = serde_json::from_slice(&std::fs::read(dir.join("state/cursor.json")).unwrap()).unwrap();
        assert_eq!(saved["swallowed"][0][0], "m-claim", "{saved}");
        // Started again on the same folder, nothing pending, everything
        // else forgotten: the poll reads the chat afresh, and the host's
        // backfill reaches back over it.
        {
            let mut inbound = Inbound::load(dir.join("state/cursor.json"));
            inbound.cursor.seen.clear();
            inbound.seen.clear();
            inbound.cursor.chats.clear();
            inbound.cursor.high_water = None;
            inbound.cursor.floor = Some(now - 60_000);
            std::fs::write(dir.join("state/cursor.json"), serde_json::to_vec(&inbound.cursor).unwrap()).unwrap();
        }
        let again = Captured::default();
        let restarted = Plugin::new(Arc::new(Mutex::new(Box::new(again.clone()))));
        configured(&restarted, &mock, &dir, json!({})).await;
        restarted.poll_once(&restarted.config()).await.unwrap();
        let back = restarted.backfill(Backfill { since: now - 60_000 }).await.unwrap();
        assert!(again.said(method::RECEIVED).is_empty(), "the poll never gives it: {:?}", again.said(method::RECEIVED));
        assert_eq!(back["received"], json!([]), "nor a backfill");
        assert!(!restarted.pairing.finish(Duration::from_millis(10)).await.paired, "and it claims nothing again");
        assert!(mock.hits().iter().all(|hit| hit.method == "GET"), "nothing sent: {:?}", mock.hits());
        // Past its hold it is let go when the cursor is next written.
        locked(&restarted.inbound).cursor.swallowed = {
            let mut old = Swallowed::default();
            old.insert("m-claim", now - pill_plugin::pairing::SWALLOWED_HOLDS_MS - 1_000);
            old
        };
        restarted.save_inbound();
        let saved: Value = serde_json::from_slice(&std::fs::read(dir.join("state/cursor.json")).unwrap()).unwrap();
        assert!(saved.get("swallowed").is_none(), "{saved}");
    }

    #[tokio::test]
    async fn the_pairing_phrase_in_a_group_is_void_and_claims_nothing() {
        let (mock, world) = world().await;
        let (plugin, captured, _) = linq(&mock, json!({})).await;
        let phrase = plugin.pair_start().await.unwrap()["show"]["value"].as_str().unwrap().to_owned();
        let now = now_ms();
        *locked(&world.chats) = vec![chat_row("c-grp", &["+15550000002", "+15550000003"], true, now)];
        locked(&world.messages).insert("c-grp".into(), vec![text_row("m-g", "c-grp", "+15550000003", false, &phrase, now - 100)]);
        plugin.poll_once(&plugin.config()).await.unwrap();
        assert_eq!(captured.said(method::RECEIVED).len(), 1, "passed on as any group message");
        let paired = plugin.pairing.finish(Duration::from_secs(1)).await;
        assert!(!paired.paired && paired.voided, "{paired:?}");
        assert!(paired.reason.unwrap().contains("group"));
        assert!(mock.hits().iter().all(|hit| hit.method == "GET"), "nothing sent");
        // Cancelled pairing: a later phrase claims nothing once cancelled.
        let phrase = plugin.pair_start().await.unwrap()["show"]["value"].as_str().unwrap().to_owned();
        plugin.handle(method::PAIR_CANCEL, json!({})).await.unwrap();
        let finished = plugin.handle(method::PAIR_FINISH, json!({})).await.unwrap();
        assert_eq!(finished, json!({ "paired": false }));
        let mut late = Received::of(Target { kind: Address::Phone, address: "+15550000002".into() }, vec![Part::text(phrase)], now_ms());
        late.id = Some("m-late".into());
        assert!(!plugin.is_claim(&late, Some("+15550000001")));
    }

    #[tokio::test]
    async fn a_line_with_poor_reputation_is_degraded() {
        let mock = mock(|hit| {
            if hit.is("GET", "/v3/phone_numbers") {
                return ok(json!({ "phone_numbers": [{ "id": "p", "phone_number": "+15550000001", "line_status": "ACTIVE", "reputation": { "state": "DELIVERY_LIMITED", "reason_codes": ["low_engagement"], "status": "CRITICAL", "doc_url": "x" } }] }));
            }
            ok(json!({ "chats": [] }))
        })
        .await;
        let (plugin, _, _) = linq(&mock, json!({})).await;
        let health = plugin.health().await;
        assert_eq!(health["state"], "degraded");
        let reason = health["reason"].as_str().unwrap();
        assert!(reason.contains("DELIVERY_LIMITED") && reason.contains("low_engagement"), "{reason}");
    }

    // --- in -----------------------------------------------------------------------

    /// A Linq with one chat whose rows the test changes.
    struct World {
        chats: Arc<Mutex<Vec<Value>>>,
        messages: Arc<Mutex<BTreeMap<String, Vec<Value>>>>,
        /// Chats Linq says were left (`2013`).
        broken: Arc<Mutex<HashSet<String>>>,
    }

    async fn world() -> (Mock, World) {
        let chats: Arc<Mutex<Vec<Value>>> = Arc::default();
        let messages: Arc<Mutex<BTreeMap<String, Vec<Value>>>> = Arc::default();
        let broken: Arc<Mutex<HashSet<String>>> = Arc::default();
        let (c, m, b) = (chats.clone(), messages.clone(), broken.clone());
        let mock = mock(move |hit| {
            if hit.is("GET", "/v3/chats") {
                return ok(json!({ "chats": locked(&c).clone(), "next_cursor": null }));
            }
            if hit.method == "GET" && hit.path.starts_with("/v3/chats/") && hit.path.contains("/messages") {
                let chat = hit.path.trim_start_matches("/v3/chats/").split('/').next().unwrap_or_default().to_owned();
                if locked(&b).contains(&chat) {
                    return linq_error(409, 2013, "cannot interact with a chat you have left");
                }
                let mut rows = locked(&m).get(&chat).cloned().unwrap_or_default();
                rows.reverse();
                return ok(json!({ "messages": rows, "next_cursor": null }));
            }
            if hit.is("GET", "/v3/phone_numbers") {
                return ok(json!({ "phone_numbers": [{ "id": "p", "phone_number": "+15550000001" }] }));
            }
            (404, json!({ "error": { "code": 2001, "message": "not found" } }), Vec::new())
        })
        .await;
        (mock, World { chats, messages, broken })
    }

    #[tokio::test]
    async fn the_poll_gives_each_inbound_message_once_and_our_sends_as_statuses() {
        let (mock, world) = world().await;
        let now = now_ms();
        *locked(&world.chats) = vec![chat_row("c-1", &["+15550000002"], false, now)];
        locked(&world.messages).insert(
            "c-1".into(),
            vec![
                text_row("m-old", "c-1", "+15550000002", false, "from before setup", now - 600_000),
                text_row("m-1", "c-1", "+15550000002", false, "hello", now - 1000),
                text_row("m-2", "c-1", "+15550000001", true, "hi back", now - 500),
            ],
        );
        let (plugin, captured, dir) = linq(&mock, json!({})).await;
        let config = plugin.config();
        assert!(plugin.poll_once(&config).await.unwrap(), "the chat moved");
        let received = captured.said(method::RECEIVED);
        assert_eq!(received.len(), 1, "{received:?}");
        assert_eq!((received[0]["id"].clone(), received[0]["parts"][0]["text"].clone()), (json!("m-1"), json!("hello")));
        assert_eq!(received[0]["from"], json!({ "kind": "phone", "address": "+15550000002" }));
        assert_eq!(received[0]["transport"], "rich");
        assert!(received[0].get("conversation").is_none(), "a 1:1 names no conversation");
        let statuses = captured.said(method::STATUS);
        assert_eq!(statuses, vec![json!({ "id": "m-2", "state": "delivered", "transport": "rich" })]);
        // Nothing moved: the messages are not read again.
        let reads = mock.to("GET", "/v3/chats/c-1/messages").len();
        assert!(!plugin.poll_once(&config).await.unwrap());
        assert_eq!(mock.to("GET", "/v3/chats/c-1/messages").len(), reads);
        // A new message, and a restart in between: only it is given.
        drop(plugin);
        assert!(dir.join("state/cursor.json").exists());
        let later = now_ms();
        locked(&world.messages).get_mut("c-1").unwrap().push(text_row("m-3", "c-1", "+15550000002", false, "again", later));
        *locked(&world.chats) = vec![chat_row("c-1", &["+15550000002"], false, later)];
        let captured = Captured::default();
        let plugin = Plugin::new(Arc::new(Mutex::new(Box::new(captured.clone()))));
        configured(&plugin, &mock, &dir, json!({})).await;
        plugin.poll_once(&plugin.config()).await.unwrap();
        let received: Vec<Value> = captured.said(method::RECEIVED).iter().map(|one| one["id"].clone()).collect();
        assert_eq!(received, vec![json!("m-3")]);
        assert!(captured.said(method::STATUS).is_empty(), "a status is given once");
        // The 1:1 chat is remembered for its handle.
        assert_eq!(locked(&plugin.inbound).cursor.handles.get("+15550000002"), Some(&"c-1".to_owned()));
    }

    #[tokio::test]
    async fn a_group_message_names_its_group_and_sms_is_basic() {
        let (mock, world) = world().await;
        let now = now_ms();
        *locked(&world.chats) = vec![chat_row("c-grp", &["+15550000002", "+15550000003"], true, now)];
        let mut row = text_row("m-g", "c-grp", "+15550000003", false, "team!", now - 100);
        row["service"] = json!("SMS");
        row["reply_to"] = json!({ "message_id": "m-before", "part_index": 0 });
        locked(&world.messages).insert("c-grp".into(), vec![row]);
        let (plugin, captured, _) = linq(&mock, json!({})).await;
        plugin.poll_once(&plugin.config()).await.unwrap();
        let received = captured.said(method::RECEIVED);
        assert_eq!(received.len(), 1);
        assert_eq!(received[0]["conversation"]["kind"], "group");
        assert_eq!(received[0]["conversation"]["key"], "c-grp");
        assert_eq!(received[0]["conversation"]["name"], "Team");
        assert_eq!(received[0]["conversation"]["participants"].as_array().unwrap().len(), 2);
        assert_eq!(received[0]["transport"], "basic");
        assert_eq!(received[0]["reply_to"], "m-before");
    }

    #[tokio::test]
    async fn media_and_voice_memos_come_in_by_reference_and_fetch_into_the_hosts_file() {
        let (mock, world) = world().await;
        let now = now_ms();
        *locked(&world.chats) = vec![chat_row("c-1", &["+15550000002"], false, now)];
        let base = mock.base.clone();
        let row = json!({ "id": "m-9", "chat_id": "c-1", "is_from_me": false, "delivery_status": "received", "from_handle": { "handle": "+15550000002" }, "created_at": iso(now - 10), "updated_at": iso(now - 10),
            "parts": [
                { "type": "media", "id": "att-9", "url": format!("{base}/files/att-9.jpg"), "filename": "photo.jpeg", "mime_type": "image/jpeg", "size_bytes": 9, "reactions": [] },
                { "type": "media", "id": "att-10", "url": format!("{base}/files/memo.m4a"), "filename": "Audio Message.m4a", "mime_type": "audio/x-m4a", "size_bytes": 5, "reactions": [] }
            ] });
        locked(&world.messages).insert("c-1".into(), vec![row.clone()]);
        let (plugin, captured, dir) = linq(&mock, json!({})).await;
        plugin.poll_once(&plugin.config()).await.unwrap();
        let received = captured.said(method::RECEIVED);
        let parts = received[0]["parts"].as_array().unwrap();
        assert_eq!((parts[0]["kind"].clone(), parts[0]["media_ref"].clone()), (json!("image"), json!("linq:m-9:att-9")));
        assert_eq!((parts[1]["kind"].clone(), parts[1]["mime"].clone()), (json!("voice_note"), json!("audio/x-m4a")));
        // `fetch_media` reads the message again for a fresh link, and
        // streams the file into the host's.
        let files = mock_files(row).await;
        configured(&plugin, &files, &dir, json!({})).await;
        let dest = dir.join("photo.bin");
        let fetched = plugin.fetch_media(FetchMedia { media_ref: "linq:m-9:att-9".into(), dest: dest.display().to_string(), max_bytes: 1000 }).await.unwrap();
        assert_eq!(fetched["size"], 9);
        assert_eq!(std::fs::read(&dest).unwrap(), b"JPEGBYTES");
        assert!(files.to("GET", "/files/att-9.jpg")[0].header("authorization").is_some(), "the token goes to Linq's own address only (here the same)");
        let small = plugin.fetch_media(FetchMedia { media_ref: "linq:m-9:att-9".into(), dest: dest.display().to_string(), max_bytes: 4 }).await.unwrap_err();
        assert_eq!(small.code, code::REFUSED);
        // A link where the file goes is never followed.
        #[cfg(unix)]
        {
            let target = dir.join("elsewhere");
            std::fs::write(&target, b"keep").unwrap();
            let link = dir.join("link.bin");
            std::os::unix::fs::symlink(&target, &link).unwrap();
            let refused = plugin.fetch_media(FetchMedia { media_ref: "linq:m-9:att-9".into(), dest: link.display().to_string(), max_bytes: 1000 }).await.unwrap_err();
            assert_eq!(refused.code, code::INVALID_PARAMS);
            assert_eq!(std::fs::read(&target).unwrap(), b"keep");
        }
    }

    async fn mock_files(row: Value) -> Mock {
        let row = Arc::new(Mutex::new(row));
        let mock = mock(move |hit| {
            if hit.is("GET", "/v3/messages/m-9") {
                let mut row = locked(&row).clone();
                // The link Linq gives is on this same server.
                let base = format!("http://{}", hit.header("host").unwrap_or_default());
                row["parts"][0]["url"] = json!(format!("{base}/files/att-9.jpg"));
                return ok(row);
            }
            if hit.is("GET", "/files/att-9.jpg") {
                return (200, json!("JPEGBYTES"), vec![("content-type", "image/jpeg".into())]);
            }
            (404, Value::Null, Vec::new())
        })
        .await;
        mock
    }

    #[tokio::test]
    async fn zero_day_retention_is_believed_after_two_empty_messages_and_let_go_at_the_next_with_content() {
        let (mock, world) = world().await;
        let now = now_ms();
        let empty = |id: &str, at: i64| {
            let mut row = text_row(id, "c-1", "+15550000002", false, "", at);
            row["parts"] = json!([]);
            row
        };
        *locked(&world.chats) = vec![chat_row("c-1", &["+15550000002"], false, now)];
        locked(&world.messages).insert("c-1".into(), vec![empty("m-z1", now - 20)]);
        let (plugin, captured, _) = linq(&mock, json!({})).await;
        plugin.poll_once(&plugin.config()).await.unwrap();
        assert!(captured.said(method::RECEIVED).is_empty(), "nothing to give");
        assert!(captured.said(method::HEALTH_CHANGED).is_empty(), "one empty message is not enough");
        assert_eq!(plugin.health().await["state"], "ok");
        // A second: believed.
        locked(&world.messages).get_mut("c-1").unwrap().push(empty("m-z2", now - 10));
        *locked(&world.chats) = vec![chat_row("c-1", &["+15550000002"], false, now + 1)];
        plugin.poll_once(&plugin.config()).await.unwrap();
        let changed = captured.said(method::HEALTH_CHANGED);
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0]["state"], "degraded");
        let health = plugin.health().await;
        assert_eq!(health["state"], "degraded");
        assert!(health["reason"].as_str().unwrap().contains("Zero-Day Retention"));
        // A message with content: let go, and said.
        locked(&world.messages).get_mut("c-1").unwrap().push(text_row("m-ok", "c-1", "+15550000002", false, "back", now));
        *locked(&world.chats) = vec![chat_row("c-1", &["+15550000002"], false, now + 2)];
        plugin.poll_once(&plugin.config()).await.unwrap();
        assert_eq!(captured.said(method::HEALTH_CHANGED).last().unwrap()["state"], "ok");
        assert_eq!(plugin.health().await["state"], "ok");
        assert_eq!(captured.said(method::RECEIVED).len(), 1);
        // `parts: null` reads as empty; a line that says it keeps content
        // and an unreadable part do not.
        let chat = chat_of(&chat_row("c-1", &["+1"], false, now)).unwrap();
        let mut null = text_row("m-n", "c-1", "+1", false, "", now);
        null["parts"] = Value::Null;
        assert!(matches!(read_message(&null, &chat), Read::Empty { .. }));
        null["zero_retention"] = json!(false);
        assert!(matches!(read_message(&null, &chat), Read::Skip));
        let mut card = text_row("m-c", "c-1", "+1", false, "", now);
        card["parts"] = json!([{ "type": "imessage_app" }]);
        assert!(matches!(read_message(&card, &chat), Read::Skip));
    }

    /// Rich says the sender is vouched for: a message by its own service and
    /// never its chat's, a tapback by the message it is on and by who reacted
    /// where Linq says theirs. None said, or one unknown here, is basic.
    #[test]
    fn what_came_in_is_rich_only_on_a_service_that_vouches_for_its_sender() {
        // The chat says iMessage throughout.
        let chat = chat_of(&chat_row("c-1", &["+15550000002"], false, 0)).unwrap();
        let services = [
            (Some(json!("iMessage")), Transport::Rich),
            (Some(json!(" RCS ")), Transport::Rich),
            (Some(json!("SMS")), Transport::Basic),
            (Some(json!("MMS")), Transport::Basic),
            (Some(json!("satellite")), Transport::Basic),
            (Some(Value::Null), Transport::Basic),
            (None, Transport::Basic),
        ];
        let say = |at: &mut Value, service: &Option<Value>| match service {
            Some(service) => at["service"] = service.clone(),
            None => drop(at.as_object_mut().unwrap().remove("service")),
        };
        for (on, by_message) in &services {
            let mut row = text_row("m-1", "c-1", "+15550000002", false, "run this", 1_000);
            say(&mut row, on);
            let Read::Message(read) = read_message(&row, &chat) else { panic!("{row}") };
            assert_eq!(read.transport, Some(*by_message), "{row}");
            row["parts"] = json!([{ "type": "media", "id": "att-1", "url": "https://cdn.example.com/memo.m4a", "filename": "memo.m4a", "mime_type": "audio/x-m4a" }]);
            let Read::Message(read) = read_message(&row, &chat) else { panic!("{row}") };
            assert_eq!(read.transport, Some(*by_message), "a voice memo: {row}");
            for (by, by_handle) in &services {
                let mut handle = json!({ "handle": "+15550000002" });
                say(&mut handle, by);
                row["parts"] = json!([{ "type": "text", "value": "hi", "reactions": [{ "is_me": false, "type": "like", "handle": handle }] }]);
                let reacted = reactions_of(&row, &chat).remove(0).1;
                // Linq may leave out whose service it was: the message's then.
                let unsaid = matches!(by, None | Some(Value::Null));
                let rich = *by_message == Transport::Rich && (unsaid || *by_handle == Transport::Rich);
                assert_eq!(reacted.transport, Some(if rich { Transport::Rich } else { Transport::Basic }), "{row}");
            }
        }
        // Our own send still falls back to its chat's.
        let mut ours = text_row("m-2", "c-1", "+15550000001", true, "hi", 1_000);
        say(&mut ours, &None);
        assert!(matches!(read_message(&ours, &chat), Read::Ours { transport: Some(Transport::Rich), .. }));
    }

    #[tokio::test]
    async fn new_tapbacks_come_in_once_as_reactions() {
        let (mock, world) = world().await;
        let now = now_ms();
        *locked(&world.chats) = vec![chat_row("c-1", &["+15550000002"], false, now)];
        let mut ours = text_row("m-out", "c-1", "+15550000001", true, "dinner?", now - 50);
        ours["parts"][0]["reactions"] = json!([
            { "id": "r-1", "is_me": false, "type": "love", "handle": { "handle": "+15550000002" } },
            { "id": "r-2", "is_me": false, "type": "custom", "custom_emoji": "🔥", "handle": { "handle": "+15550000002" } },
            { "id": "r-3", "is_me": true, "type": "like", "handle": { "handle": "+15550000001" } }
        ]);
        locked(&world.messages).insert("c-1".into(), vec![ours]);
        let (plugin, captured, _) = linq(&mock, json!({})).await;
        plugin.poll_once(&plugin.config()).await.unwrap();
        let reactions = captured.said(method::RECEIVED);
        assert_eq!(reactions.len(), 2, "{reactions:?}");
        assert!(reactions.iter().all(|one| one["event"] == "reaction" && one["parts"][0]["to"] == "m-out"));
        let emoji: Vec<Value> = reactions.iter().map(|one| one["parts"][0]["emoji"].clone()).collect();
        assert_eq!(emoji, vec![json!("❤️"), json!("🔥")]);
        // On an iMessage, from handles whose service Linq left out.
        assert!(reactions.iter().all(|one| one["transport"] == "rich"), "{reactions:?}");
        *locked(&world.chats) = vec![chat_row("c-1", &["+15550000002"], false, now + 1)];
        plugin.poll_once(&plugin.config()).await.unwrap();
        assert_eq!(captured.said(method::RECEIVED).len(), 2, "never again");
    }

    #[tokio::test]
    async fn backfill_gives_what_came_in_since() {
        let (mock, world) = world().await;
        let now = now_ms();
        *locked(&world.chats) = vec![chat_row("c-1", &["+15550000002"], false, now)];
        locked(&world.messages).insert("c-1".into(), vec![text_row("m-a", "c-1", "+15550000002", false, "a", now - 3_600_000), text_row("m-b", "c-1", "+15550000002", false, "b", now - 1000), text_row("m-c", "c-1", "+15550000001", true, "c", now - 500)]);
        let (plugin, _, _) = linq(&mock, json!({})).await;
        let answer = plugin.backfill(Backfill { since: now - 60_000 }).await.unwrap();
        let ids: Vec<Value> = answer["received"].as_array().unwrap().iter().map(|one| one["id"].clone()).collect();
        assert_eq!(ids, vec![json!("m-b")]);
    }

    // --- the pace -------------------------------------------------------------------

    #[test]
    fn the_poll_quickens_with_activity_and_slows_when_idle() {
        let config = Config::default();
        assert_eq!(interval_for(&config, Some(Duration::from_secs(30))), Duration::from_millis(2500));
        assert_eq!(interval_for(&config, Some(Duration::from_secs(300))), Duration::from_secs(8));
        assert_eq!(interval_for(&config, Some(Duration::from_secs(1200))), Duration::from_secs(15));
        assert_eq!(interval_for(&config, None), Duration::from_secs(15));
    }

    #[test]
    fn the_budget_keeps_polls_under_a_minutes_share_and_backs_off() {
        let start = Instant::now();
        let mut budget = Budget::default();
        for n in 0..3 {
            budget.record(start + Duration::from_secs(n));
        }
        let wait = budget.wait(start + Duration::from_secs(3), 3).unwrap();
        assert!(wait <= Duration::from_secs(57) && wait >= Duration::from_secs(56), "{wait:?}");
        assert!(budget.wait(start + Duration::from_secs(61), 3).is_none());
        // Without Retry-After, the wait doubles.
        budget.limited(start, None);
        let first = budget.limited_for(start).unwrap();
        budget.limited(start, None);
        let second = budget.limited_for(start).unwrap();
        assert!(first >= BACKOFF_FIRST && second >= BACKOFF_FIRST * 2 && second <= BACKOFF_FIRST * 2 + BACKOFF_FIRST / 2, "{first:?} {second:?}");
        // With it, its wait and at most a quarter more.
        budget.limited(start, Some(Duration::from_secs(40)));
        let told = budget.limited_for(start).unwrap();
        assert!(told >= Duration::from_secs(40) && told <= Duration::from_secs(50), "{told:?}");
        assert_eq!(budget.wait(start, 100), Some(told));
    }

    #[tokio::test]
    async fn a_429_on_a_poll_holds_the_poll_and_not_the_sends() {
        let mock = mock(|hit| {
            if hit.is("GET", "/v3/chats") {
                return (429, json!({ "success": false, "error": { "status": 429, "code": 1007, "message": "Rate limited. Try again in 7 seconds.", "retry_after": 7 } }), vec![("retry-after", "7".into())]);
            }
            (202, json!({ "chat_id": "c-grp", "message": { "id": "m-1" } }), Vec::new())
        })
        .await;
        // Every poll step at 100ms, so only the 7s the 429 told can make the
        // wait reach 7s (the 15s quiet step would on its own).
        let (plugin, _, _) = linq(&mock, json!({ "poll_active_ms": 100, "poll_idle_ms": 100, "poll_quiet_ms": 100 })).await;
        let config = plugin.config();
        // Measured from before the poll, so a stalled test runner cannot eat
        // into the 7s it was told.
        let before_poll = Instant::now();
        let failed = plugin.poll_once(&config).await.unwrap_err();
        assert_eq!(failed.code, code::RATE_LIMITED);
        assert_eq!(failed.data.as_ref().unwrap()["retry_after_ms"], 7000);
        let wait = plugin.next_wait(&config, before_poll);
        assert!(wait >= Duration::from_secs(7), "{wait:?}");
        // Retry-After's 7s and at most a quarter more, not the 60s fallback.
        assert!(locked(&plugin.budget).limited_for(Instant::now()).is_none_or(|left| left <= Duration::from_millis(8750)));
        assert_eq!(plugin.send(send_to("group:c-grp", vec![Part::text("hi")])).await.unwrap()["id"], "m-1");
    }

    #[tokio::test]
    async fn a_429_on_one_recipient_holds_only_that_recipient() {
        let (mock, world) = world().await;
        let now = now_ms();
        *locked(&world.chats) = vec![chat_row("c-in", &["+15550000009"], false, now)];
        locked(&world.messages).insert("c-in".into(), vec![text_row("m-in", "c-in", "+15550000009", false, "still here", now - 10)]);
        let sends = mock_sends().await;
        let (plugin, captured, dir) = linq(&sends, json!({})).await;
        let limited = plugin.send(send_to("group:c-a", vec![Part::text("to a")])).await.unwrap_err();
        assert_eq!(limited.code, code::RATE_LIMITED);
        assert_eq!(limited.data.as_ref().unwrap()["retry_after_ms"], 30_000);
        // A again: held here, Linq not asked.
        let again = plugin.send(send_to("group:c-a", vec![Part::text("to a")])).await.unwrap_err();
        assert_eq!(again.code, code::RATE_LIMITED);
        assert_eq!(sends.to("POST", "/v3/chats/c-a/messages").len(), 1);
        // B goes.
        assert_eq!(plugin.send(send_to("group:c-b", vec![Part::text("to b")])).await.unwrap()["id"], "m-b");
        assert_eq!(sends.to("POST", "/v3/chats/c-b/messages").len(), 1);
        // The poll is not held.
        assert!(locked(&plugin.budget).limited_for(Instant::now()).is_none());
        assert!(plugin.next_wait(&plugin.config(), Instant::now()) < Duration::from_secs(20));
        configured(&plugin, &mock, &dir, json!({})).await;
        plugin.poll_once(&plugin.config()).await.unwrap();
        assert_eq!(captured.said(method::RECEIVED).len(), 1);
    }

    async fn mock_sends() -> Mock {
        mock(|hit| {
            if hit.is("POST", "/v3/chats/c-a/messages") {
                return (429, json!({ "success": false, "error": { "status": 429, "code": 1007, "message": "Rate limited", "retry_after": 30 } }), vec![("retry-after", "30".into())]);
            }
            if hit.is("POST", "/v3/chats/c-b/messages") {
                return (202, json!({ "chat_id": "c-b", "message": { "id": "m-b" } }), Vec::new());
            }
            (404, Value::Null, Vec::new())
        })
        .await
    }

    #[tokio::test]
    async fn one_chat_that_cannot_be_read_never_holds_the_others() {
        let (mock, world) = world().await;
        let now = now_ms();
        *locked(&world.chats) = vec![chat_row("c-gone", &["+15550000003"], false, now - 5), chat_row("c-ok", &["+15550000002"], false, now)];
        locked(&world.messages).insert("c-ok".into(), vec![text_row("m-ok", "c-ok", "+15550000002", false, "made it", now - 10)]);
        locked(&world.broken).insert("c-gone".into());
        let (plugin, captured, dir) = linq(&mock, json!({})).await;
        let before_poll = Instant::now();
        assert!(plugin.poll_once(&plugin.config()).await.unwrap());
        let received: Vec<Value> = captured.said(method::RECEIVED).iter().map(|one| one["id"].clone()).collect();
        assert_eq!(received, vec![json!("m-ok")]);
        // Saved; the listing goes on from the newest, and the chat that
        // failed is kept to read by id.
        let saved: Cursor = serde_json::from_slice(&std::fs::read(dir.join("state/cursor.json")).unwrap()).unwrap();
        assert!(saved.chats.contains_key("c-ok") && !saved.chats.contains_key("c-gone"));
        assert_eq!(saved.high_water, Some(now), "never pinned below the failing chat");
        assert!(saved.due.contains_key("c-gone"));
        let (tries, again) = locked(&plugin.memory).chat_failures.get("c-gone").copied().unwrap();
        assert_eq!(tries, 1);
        assert!(again >= before_poll + CHAT_RETRY_FIRST, "it waits at least its first retry");
        // While it waits out its retry, it is not asked. The retry is pushed
        // out so a stalled test runner cannot let it fall due between polls.
        for (_, again) in locked(&plugin.memory).chat_failures.values_mut() {
            *again = Instant::now() + CHAT_RETRY_MOST;
        }
        let asked = mock.to("GET", "/v3/chats/c-gone/messages").len();
        plugin.poll_once(&plugin.config()).await.unwrap();
        assert_eq!(mock.to("GET", "/v3/chats/c-gone/messages").len(), asked);
        // Out of the listing's reach now: still tried by id when due, and
        // passed over after its tries until it moves again.
        *locked(&world.chats) = vec![chat_row("c-ok", &["+15550000002"], false, now)];
        for _ in 1..CHAT_GONE_TRIES {
            for (_, again) in locked(&plugin.memory).chat_failures.values_mut() {
                *again = Instant::now();
            }
            plugin.poll_once(&plugin.config()).await.unwrap();
        }
        assert_eq!(mock.to("GET", "/v3/chats/c-gone/messages").len(), asked + CHAT_GONE_TRIES as usize - 1);
        assert!(locked(&plugin.inbound).cursor.chats.contains_key("c-gone"));
        assert!(locked(&plugin.inbound).cursor.due.is_empty());
        plugin.poll_once(&plugin.config()).await.unwrap();
        assert_eq!(mock.to("GET", "/v3/chats/c-gone/messages").len(), asked + CHAT_GONE_TRIES as usize - 1, "not asked again");
        assert_eq!(locked(&plugin.inbound).cursor.high_water, Some(now));
        // Any other failure is passed over too, after more tries.
        let chat = chat_of(&chat_row("c-flaky", &["+1"], false, now)).unwrap();
        let errored = fail(code::PROVIDER, "Linq answered 500");
        let passed: Vec<bool> = (0..CHAT_FAIL_TRIES).map(|_| plugin.chat_failed(&chat, &errored)).collect();
        assert_eq!(passed.iter().filter(|passed| **passed).count(), 1);
        assert!(passed[CHAT_FAIL_TRIES as usize - 1]);
    }

    #[tokio::test]
    async fn an_unchanged_poll_never_rewrites_the_cursor() {
        let (mock, world) = world().await;
        let now = now_ms();
        *locked(&world.chats) = vec![chat_row("c-1", &["+15550000002"], false, now)];
        locked(&world.messages).insert("c-1".into(), vec![text_row("m-1", "c-1", "+15550000002", false, "hi", now - 10)]);
        let (plugin, _, dir) = linq(&mock, json!({})).await;
        plugin.poll_once(&plugin.config()).await.unwrap();
        let writes = locked(&plugin.inbound).writes;
        assert!(writes >= 1);
        let written = std::fs::read(dir.join("state/cursor.json")).unwrap();
        for _ in 0..3 {
            plugin.poll_once(&plugin.config()).await.unwrap();
        }
        assert_eq!(locked(&plugin.inbound).writes, writes, "nothing changed, nothing written");
        assert_eq!(std::fs::read(dir.join("state/cursor.json")).unwrap(), written);
        *locked(&world.chats) = vec![chat_row("c-1", &["+15550000002"], false, now + 1)];
        plugin.poll_once(&plugin.config()).await.unwrap();
        assert_eq!(locked(&plugin.inbound).writes, writes + 1);
    }

    #[tokio::test]
    async fn a_cut_short_message_read_marks_the_newest_so_the_next_poll_costs_a_page() {
        let now = now_ms();
        let updated = Arc::new(std::sync::atomic::AtomicI64::new(now));
        let shown = updated.clone();
        let mock = mock(move |hit| {
            if hit.is("GET", "/v3/chats") {
                return ok(json!({ "chats": [chat_row("c-busy", &["+15550000002"], false, shown.load(Ordering::SeqCst))], "next_cursor": null }));
            }
            if hit.is("GET", "/v3/chats/c-busy/messages") {
                // Every page full, newest first, 3 s apart: more than the
                // pages read back to where the chat was last read.
                let page: i64 = hit.path.split("cursor=").nth(1).and_then(|cursor| cursor.parse().ok()).unwrap_or(0);
                let rows: Vec<Value> = (0..MESSAGE_PAGE as i64)
                    .map(|n| {
                        let k = page * MESSAGE_PAGE as i64 + n;
                        text_row(&format!("m-{k}"), "c-busy", "+15550000002", false, "x", now - 10 - k * 3000)
                    })
                    .collect();
                return ok(json!({ "messages": rows, "next_cursor": (page + 1).to_string() }));
            }
            (404, Value::Null, Vec::new())
        })
        .await;
        let (plugin, captured, _) = linq(&mock, json!({})).await;
        // Last read ten minutes ago.
        locked(&plugin.inbound).cursor.chats.insert("c-busy".into(), Mark { updated_at: now - 600_000, last_at: Some(now - 600_000), ..Mark::default() });
        plugin.poll_once(&plugin.config()).await.unwrap();
        assert_eq!(mock.to("GET", "/v3/chats/c-busy/messages").len(), MESSAGE_PAGES_MOST, "cut short");
        assert_eq!(captured.said(method::RECEIVED).len(), MESSAGE_PAGES_MOST * MESSAGE_PAGE);
        assert_eq!(locked(&plugin.inbound).cursor.chats["c-busy"].last_at, Some(now - 10), "marked to the newest");
        // It moves again: one page reaches back to what was read.
        updated.store(now + 1, Ordering::SeqCst);
        plugin.poll_once(&plugin.config()).await.unwrap();
        assert_eq!(mock.to("GET", "/v3/chats/c-busy/messages").len(), MESSAGE_PAGES_MOST + 1, "one page, not four");
        assert_eq!(captured.said(method::RECEIVED).len(), MESSAGE_PAGES_MOST * MESSAGE_PAGE, "nothing again");
    }

    #[tokio::test]
    async fn a_cut_short_chat_list_never_pins_the_high_water_mark() {
        let now = now_ms();
        let mock = mock(move |hit| {
            if hit.is("GET", "/v3/chats") {
                // Every page full of chats that moved, newest first.
                let page: i64 = hit.path.split("cursor=").nth(1).and_then(|cursor| cursor.parse().ok()).unwrap_or(0);
                let chats: Vec<Value> = (0..CHAT_PAGE as i64)
                    .map(|n| {
                        let k = page * CHAT_PAGE as i64 + n;
                        let handle = format!("+1555{k:07}");
                        chat_row(&format!("c-{k}"), &[handle.as_str()], false, now - k)
                    })
                    .collect();
                return ok(json!({ "chats": chats, "next_cursor": (page + 1).to_string() }));
            }
            ok(json!({ "messages": [], "next_cursor": null }))
        })
        .await;
        let (plugin, _, _) = linq(&mock, json!({})).await;
        plugin.poll_once(&plugin.config()).await.unwrap();
        assert_eq!(mock.to("GET", "/v3/chats").len(), CHAT_PAGES_MOST, "cut short");
        let listed = CHAT_PAGES_MOST * CHAT_PAGE;
        {
            let inbound = locked(&plugin.inbound);
            assert_eq!(inbound.cursor.high_water, Some(now), "the newest chat, not below the oldest listed");
            // What a poll did not read is kept to read by id.
            assert_eq!(inbound.cursor.due.len(), listed - CHATS_PER_TICK);
        }
        plugin.poll_once(&plugin.config()).await.unwrap();
        assert_eq!(locked(&plugin.inbound).cursor.due.len(), listed - 2 * CHATS_PER_TICK);
        assert_eq!(locked(&plugin.inbound).cursor.high_water, Some(now));
    }

    #[tokio::test]
    async fn a_backfill_skips_chats_read_through_before_since() {
        let (mock, world) = world().await;
        let now = now_ms();
        // c-old moved lately (a read receipt), its last message long ago.
        *locked(&world.chats) = vec![chat_row("c-old", &["+15550000002"], false, now - 100_000), chat_row("c-new", &["+15550000003"], false, now)];
        locked(&world.messages).insert("c-old".into(), vec![text_row("m-old", "c-old", "+15550000002", false, "old", now - 1_000_000)]);
        locked(&world.messages).insert("c-new".into(), vec![text_row("m-new", "c-new", "+15550000003", false, "new", now - 10)]);
        let (plugin, captured, _) = linq(&mock, json!({})).await;
        locked(&plugin.inbound).cursor.chats.insert("c-old".into(), Mark { updated_at: now - 100_000, last_at: Some(now - 1_000_000), ..Mark::default() });
        let answer = plugin.backfill(Backfill { since: now - 500_000 + OVERLAP_MS }).await.unwrap();
        let ids: Vec<Value> = answer["received"].as_array().unwrap().iter().map(|one| one["id"].clone()).collect();
        assert_eq!(ids, vec![json!("m-new")]);
        assert!(mock.to("GET", "/v3/chats/c-old/messages").is_empty(), "read through already: not asked");
        // A backfill marks nothing seen: the poll still gives it.
        plugin.poll_once(&plugin.config()).await.unwrap();
        assert!(captured.said(method::RECEIVED).iter().any(|one| one["id"] == "m-new"));
        // A chat that fails is passed over; the rest still come back.
        locked(&world.broken).insert("c-new".into());
        let answer = plugin.backfill(Backfill { since: now - 1_100_000 }).await.unwrap();
        let ids: Vec<Value> = answer["received"].as_array().unwrap().iter().map(|one| one["id"].clone()).collect();
        assert_eq!(ids, vec![json!("m-old")]);
    }

    #[tokio::test]
    async fn a_backfill_takes_at_most_half_the_minutes_requests() {
        let (mock, world) = world().await;
        let now = now_ms();
        *locked(&world.chats) = (0..6)
            .map(|n| {
                let handle = format!("+155500000{n:02}");
                chat_row(&format!("c-{n}"), &[handle.as_str()], false, now - n)
            })
            .collect();
        let (plugin, _, _) = linq(&mock, json!({ "poll_budget_per_minute": 8 })).await;
        plugin.backfill(Backfill { since: now - 60_000 }).await.unwrap();
        // The list and three chats: four, half of eight; the rest wait.
        assert_eq!(mock.hits().len(), 4, "{:?}", mock.hits().iter().map(|hit| hit.path.clone()).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn another_line_forgets_the_old_lines_chats_and_reads_from_now() {
        let (mock, world) = world().await;
        let now = now_ms();
        *locked(&world.chats) = vec![chat_row("c-1", &["+15550000002"], false, now)];
        locked(&world.messages).insert("c-1".into(), vec![text_row("m-1", "c-1", "+15550000002", false, "hi", now - 10)]);
        let (plugin, _, dir) = linq(&mock, json!({ "from_number": "+15550000001" })).await;
        plugin.poll_once(&plugin.config()).await.unwrap();
        assert_eq!(locked(&plugin.inbound).cursor.handles.get("+15550000002"), Some(&"c-1".to_owned()));
        // The same line again: kept.
        configured(&plugin, &mock, &dir, json!({ "from_number": "+15550000001" })).await;
        assert!(!locked(&plugin.inbound).cursor.handles.is_empty());
        // An old cursor, days back: another line starts from now, not there.
        locked(&plugin.inbound).cursor.floor = Some(now - 5 * 86_400_000);
        locked(&plugin.inbound).cursor.high_water = Some(now - 5 * 86_400_000);
        configured(&plugin, &mock, &dir, json!({ "from_number": "+15550000077" })).await;
        let inbound = locked(&plugin.inbound);
        assert!(inbound.cursor.handles.is_empty() && inbound.cursor.chats.is_empty());
        assert_eq!(inbound.cursor.line.as_deref(), Some("+15550000077"));
        assert_eq!(inbound.cursor.high_water, None);
        assert!(inbound.cursor.floor.is_some_and(|floor| floor >= now - FRESH_SLACK_MS - 1000), "{:?}", inbound.cursor.floor);
        assert!(inbound.seen.contains("m-1"));
        drop(inbound);
        let saved: Cursor = serde_json::from_slice(&std::fs::read(dir.join("state/cursor.json")).unwrap()).unwrap();
        assert!(saved.handles.is_empty() && saved.line.as_deref() == Some("+15550000077") && saved.high_water.is_none());
    }

    #[tokio::test]
    async fn a_first_message_linq_refuses_says_why() {
        let wording = Arc::new(Mutex::new("first outbound message cannot contain a URL"));
        let said = wording.clone();
        let mock = mock(move |hit| {
            if hit.is("GET", "/v3/chats") {
                return ok(json!({ "chats": [] }));
            }
            if hit.is("POST", "/v3/chats") {
                let words = *locked(&said);
                if words.is_empty() {
                    // No words of its own: only a link to its docs.
                    return (400, json!({ "success": false, "error": { "status": 400, "code": 1005, "doc_url": "https://docs.linqapp.com/channel/imessage/error/codes/1xxx/1005/" } }), Vec::new());
                }
                return linq_error(400, 1005, words);
            }
            (404, Value::Null, Vec::new())
        })
        .await;
        let (plugin, _, _) = linq(&mock, json!({})).await;
        let refused = plugin.send(send_to("+15550000002", vec![Part::text("see https://example.com")])).await.unwrap_err();
        assert_eq!(refused.code, code::REFUSED);
        assert!(refused.message.contains("without a link first"), "{}", refused.message);
        *locked(&wording) = "subject must not be empty";
        let refused = plugin.send(send_to("+15550000003", vec![Part::text("hello")])).await.unwrap_err();
        assert_eq!(refused.code, code::REFUSED);
        assert!(!refused.message.contains("link") && refused.message.contains("subject must not be empty"), "{}", refused.message);
        *locked(&wording) = "";
        let refused = plugin.send(send_to("+15550000004", vec![Part::text("hello")])).await.unwrap_err();
        assert_eq!(refused.code, code::REFUSED);
        assert!(!refused.message.contains("without a link first"), "a doc_url is not a link refusal: {}", refused.message);
    }

    #[tokio::test]
    async fn a_first_contact_chat_left_to_read_is_read_from_where_it_was_left() {
        // Left because eight newer chats moved with it, or because its first
        // read failed; then still listed, or only kept to read by id.
        for (listed_again, failed_first) in [(true, false), (false, false), (true, true), (false, true)] {
            let (mock, world) = world().await;
            let now = now_ms();
            let late = now - 11 * 60_000;
            let others = if failed_first { 1 } else { CHATS_PER_TICK as i64 };
            let mut chats: Vec<Value> = (0..others)
                .map(|n| {
                    let handle = format!("+155500001{n:02}");
                    chat_row(&format!("c-{n}"), &[handle.as_str()], false, now - n)
                })
                .collect();
            chats.push(chat_row("c-late", &["+15550000099"], false, late));
            *locked(&world.chats) = chats.clone();
            locked(&world.messages).insert("c-late".into(), vec![text_row("m-late", "c-late", "+15550000099", false, "first time", late)]);
            if failed_first {
                locked(&world.broken).insert("c-late".into());
            }
            let (plugin, captured, _) = linq(&mock, json!({})).await;
            {
                let mut inbound = locked(&plugin.inbound);
                inbound.cursor.floor = Some(now - 30 * 60_000);
                inbound.cursor.high_water = Some(now - 20 * 60_000);
            }
            plugin.poll_once(&plugin.config()).await.unwrap();
            let case = format!("listed again {listed_again}, failed first {failed_first}");
            assert!(captured.said(method::RECEIVED).is_empty(), "{case}");
            {
                let inbound = locked(&plugin.inbound);
                assert_eq!(inbound.cursor.due.get("c-late").and_then(|due| due.since), Some(now - 20 * 60_000 - OVERLAP_MS), "{case}");
                assert_eq!(inbound.cursor.high_water, Some(now), "{case}: the listing moved on, well past the chat left");
            }
            // The next poll reaches back to where it was left.
            locked(&world.broken).clear();
            for (_, again) in locked(&plugin.memory).chat_failures.values_mut() {
                *again = Instant::now();
            }
            if !listed_again {
                chats.pop();
                *locked(&world.chats) = chats;
            }
            plugin.poll_once(&plugin.config()).await.unwrap();
            let received: Vec<Value> = captured.said(method::RECEIVED).iter().map(|one| one["id"].clone()).collect();
            assert_eq!(received, vec![json!("m-late")], "{case}");
            let inbound = locked(&plugin.inbound);
            assert!(inbound.cursor.due.is_empty() && inbound.cursor.chats.contains_key("c-late"), "{case}");
        }
    }

    #[test]
    fn a_chat_left_again_keeps_the_earliest_since_and_the_newest_chat() {
        let mut inbound = Inbound::default();
        let chat = |updated_at: i64| chat_of(&chat_row("c-1", &["+1"], false, updated_at)).unwrap();
        inbound.defer(&chat(100_000), 5_000);
        inbound.defer(&chat(200_000), 9_000);
        inbound.defer(&chat(150_000), 3_000);
        let due = &inbound.cursor.due["c-1"];
        assert_eq!((due.since, due.chat.updated_at), (Some(3_000), 200_000));
        // An entry from before `since` was kept reads as one with none.
        let old: Due = serde_json::from_value(serde_json::to_value(chat(1)).unwrap()).unwrap();
        assert_eq!(old.since, None);
    }

    #[tokio::test]
    async fn health_says_a_line_not_on_the_account_and_polls_that_keep_failing() {
        let mock = mock(|hit| {
            if hit.is("GET", "/v3/phone_numbers") {
                return ok(json!({ "phone_numbers": [{ "id": "p", "phone_number": "+15550000001", "line_status": "ACTIVE", "reputation": { "state": "HEALTHY", "reason_codes": [], "status": "HEALTHY", "doc_url": "x" } }] }));
            }
            ok(json!({ "chats": [] }))
        })
        .await;
        let (plugin, captured, dir) = linq(&mock, json!({ "from_number": "+15550000099" })).await;
        let health = plugin.health().await;
        // Needs setting up, the setting named: the state agrees with the kind.
        assert_eq!((health["state"].clone(), health["error_kind"].clone(), health["invalid"].clone()), (json!("needs_setup"), json!("invalid_settings"), json!(["from_number"])), "{health}");
        assert!(health["reason"].as_str().unwrap().contains("+15550000099 is not a line"), "{health}");
        // Told the same way when it changes by itself.
        locked(&plugin.memory).last_health = None;
        plugin.health_changed();
        let told = captured.said(method::HEALTH_CHANGED).last().unwrap().clone();
        assert_eq!((told["state"].clone(), told["error_kind"].clone()), (json!("needs_setup"), json!("invalid_settings")), "{told}");
        configured(&plugin, &mock, &dir, json!({})).await;
        let health = plugin.health().await;
        assert_eq!(health["state"], "ok");
        assert!(health.get("error_kind").is_none() && health.get("invalid").is_none(), "{health}");
        // Polls failing in a row show; one that works clears it.
        plugin.polled(&Err(fail(code::PROVIDER, "Linq answered 500")));
        assert_eq!(plugin.health().await["state"], "ok", "one failure is not shown");
        plugin.polled(&Err(fail(code::PROVIDER, "Linq answered 500")));
        assert_eq!(captured.said(method::HEALTH_CHANGED).last().unwrap()["state"], "degraded");
        let health = plugin.health().await;
        let reason = health["reason"].as_str().unwrap();
        assert!(reason.contains("failed 2 times") && !reason.contains("500"), "plain words, no status: {health}");
        assert!(health["detail"].as_str().unwrap().contains("Linq answered 500"), "what Linq said is the detail: {health}");
        plugin.polled(&Ok(false));
        assert_eq!(captured.said(method::HEALTH_CHANGED).last().unwrap()["state"], "ok");
        // A restriction Linq gave is let go once the line is listed healthy.
        locked(&plugin.memory).restricted = Some(("restricted".into(), Instant::now()));
        assert_eq!(plugin.health().await["state"], "ok");
        assert!(locked(&plugin.memory).restricted.is_none());
    }

    #[test]
    fn learned_restrictions_expire_and_a_named_full_plan_holds_nothing_back() {
        let mut memory = Memory::default();
        memory.learn(TierRestriction::new("group_reply", "Group messaging", "Linq said no"));
        assert!(!memory.tier(None).allows("group_reply"));
        assert!(memory.tier(Some("business")).allows("group_reply"), "the member says Business");
        assert!(!memory.tier(Some("sandbox")).allows("group_reply"));
        assert_eq!(memory.learned_at(Instant::now()).len(), 1);
        assert!(memory.learned_at(Instant::now() + LEARNED_FOR + Duration::from_secs(1)).is_empty(), "expired");
    }

    // --- out --------------------------------------------------------------------------

    /// A Linq that takes sends: chats and messages made, attachments stored.
    async fn taking(chats: Vec<Value>) -> Mock {
        let made = Arc::new(AtomicUsize::new(0));
        let chats = Arc::new(chats);
        mock(move |hit| {
            let n = made.fetch_add(1, Ordering::SeqCst);
            let base = format!("http://{}", hit.header("host").unwrap_or_default());
            match (hit.method.as_str(), hit.path.split('?').next().unwrap_or_default()) {
                ("GET", "/v3/chats") => ok(json!({ "chats": chats.as_ref().clone(), "next_cursor": null })),
                ("POST", "/v3/chats") => (201, json!({ "chat": { "id": "c-new", "is_group": false, "handles": [], "message": { "id": format!("m-{n}") } } }), Vec::new()),
                ("POST", "/v3/attachments") => ok(json!({ "attachment_id": format!("att-{n}"), "upload_url": format!("{base}/upload/att-{n}"), "download_url": format!("{base}/cdn/att-{n}"), "http_method": "PUT", "expires_at": iso(now_ms()), "required_headers": { "Content-Type": hit.json()["content_type"], "Content-Length": hit.json()["size_bytes"].to_string() } })),
                ("PUT", path) if path.starts_with("/upload/") => (200, Value::Null, Vec::new()),
                ("POST", path) if path.ends_with("/voicememo") => (202, json!({ "voice_memo": { "id": format!("vm-{n}"), "chat": { "id": path.split('/').nth(3) } } }), Vec::new()),
                ("POST", path) if path.ends_with("/messages") => (202, json!({ "chat_id": path.split('/').nth(3), "message": { "id": format!("m-{n}"), "service": "iMessage" } }), Vec::new()),
                ("POST" | "DELETE", path) if path.ends_with("/typing") || path.ends_with("/read") || path.ends_with("/reactions") => (204, Value::Null, Vec::new()),
                ("PATCH", path) if path.starts_with("/v3/messages/") => ok(json!({ "id": "m-1" })),
                _ => (404, json!({ "error": { "code": 2001, "message": "not found" } }), Vec::new()),
            }
        })
        .await
    }

    #[tokio::test]
    async fn a_first_one_to_one_opens_a_chat_and_the_next_goes_into_it() {
        let mock = taking(Vec::new()).await;
        let (plugin, _, _) = linq(&mock, json!({})).await;
        let mut first = send_to("+1 (555) 000-0002", vec![Part::text("Hello there")]);
        first.idempotency_key = Some("turn-1".into());
        let sent = plugin.send(first).await.unwrap();
        assert_eq!(sent["state"], "accepted");
        let opened = &mock.to("POST", "/v3/chats")[0];
        let body = opened.json();
        assert_eq!(body["from"], "+15550000001");
        assert_eq!(body["to"], json!(["+15550000002"]));
        assert_eq!(body["message"]["parts"], json!([{ "type": "text", "value": "Hello there" }]));
        assert_eq!(body["message"]["idempotency_key"], "turn-1");
        assert!(mock.to("GET", "/v3/chats")[0].path.contains("to=%2B15550000002"), "an existing chat was looked for first");
        // Into the chat it opened, threaded.
        let mut next = send_to("+15550000002", vec![Part::text("second")]);
        next.reply_to = Some("m-earlier".into());
        plugin.send(next).await.unwrap();
        let posted = &mock.to("POST", "/v3/chats/c-new/messages")[0];
        assert_eq!(posted.json()["message"]["reply_to"], json!({ "message_id": "m-earlier", "part_index": 0 }));
        assert_eq!(mock.to("GET", "/v3/chats").len(), 1, "the chat is cached");
    }

    #[tokio::test]
    async fn an_existing_chat_is_found_and_a_group_goes_by_its_id() {
        let mock = taking(vec![chat_row("c-1", &["+15550000002"], false, now_ms()), chat_row("c-g", &["+15550000002", "+15550000003"], true, now_ms())]).await;
        let (plugin, _, dir) = linq(&mock, json!({})).await;
        plugin.send(send_to("+15550000002", vec![Part::text("hey")])).await.unwrap();
        assert_eq!(mock.to("POST", "/v3/chats/c-1/messages").len(), 1);
        assert!(mock.to("POST", "/v3/chats").is_empty());
        let sent = plugin.send(send_to("group:c-grp", vec![Part::text("team")])).await.unwrap();
        assert!(sent["id"].as_str().unwrap().starts_with("m-"));
        assert_eq!(mock.to("POST", "/v3/chats/c-grp/messages").len(), 1);
        // On a plan without groups, refused before Linq is asked.
        configured(&plugin, &mock, &dir, json!({ "plan": "sandbox" })).await;
        let refused = plugin.send(send_to("group:c-grp", vec![Part::text("team")])).await.unwrap_err();
        assert_eq!(refused.code, code::REFUSED);
        assert!(refused.message.contains("Group messaging requires Linq Business plan"), "{}", refused.message);
        assert_eq!(mock.to("POST", "/v3/chats/c-grp/messages").len(), 1);
    }

    #[test]
    fn texts_join_files_split_them_and_long_text_is_cut() {
        let mut image = Part::of(PartKind::Image);
        image.url = Some("https://example.com/a.png".into());
        let units = units_of(&[Part::text("one"), Part::text("two"), image, Part::text("three")]).unwrap();
        let [Unit::Message(parts)] = units.as_slice() else { panic!("{units:?}") };
        assert!(matches!(&parts[0], OutPart::Text(text) if text == "one\n\ntwo"));
        assert!(matches!(&parts[1], OutPart::Media(Media::Url(_))));
        assert!(matches!(&parts[2], OutPart::Text(text) if text == "three"));
        let long = "word ".repeat(4000);
        let units = units_of(&[Part::text(long)]).unwrap();
        assert_eq!(units.len(), 2, "two messages, never two texts in a row");
        let mut voice = Part::of(PartKind::VoiceNote);
        voice.url = Some("https://example.com/v.m4a".into());
        let units = units_of(&[Part::text("listen"), voice]).unwrap();
        assert!(matches!(units.as_slice(), [Unit::Message(_), Unit::Voice(_)]));
        let mut insecure = Part::of(PartKind::File);
        insecure.url = Some("http://example.com/a.pdf".into());
        assert_eq!(units_of(&[insecure]).unwrap_err().code, code::INVALID_PARAMS);
    }

    #[test]
    fn a_long_idempotency_key_is_hashed_within_linqs_limit() {
        assert_eq!(linq_key("turn-1#0"), "turn-1#0");
        let long = "k".repeat(300);
        let key = linq_key(&long);
        assert!(key.len() <= KEY_MOST && key.starts_with("pill-"));
        assert_eq!(key, linq_key(&long), "the same key each time");
        assert_ne!(linq_key("bad\nkey"), "bad\nkey");
    }

    #[tokio::test]
    async fn an_uncertain_send_is_sent_again_with_the_same_key_and_lands_once() {
        let tries = Arc::new(AtomicUsize::new(0));
        let counted = tries.clone();
        let mock = mock(move |hit| {
            if hit.is("POST", "/v3/chats/c-grp/messages") {
                return match counted.fetch_add(1, Ordering::SeqCst) {
                    0 => (503, json!({ "error": { "code": 4004, "message": "temporarily unavailable" } }), Vec::new()),
                    _ => (202, json!({ "chat_id": "c-grp", "message": { "id": "m-once" } }), Vec::new()),
                };
            }
            (404, Value::Null, Vec::new())
        })
        .await;
        let (plugin, _, dir) = linq(&mock, json!({})).await;
        let keyed = || {
            let mut send = send_to("group:c-grp", vec![Part::text("once")]);
            send.idempotency_key = Some(format!("long-{}", "x".repeat(300)));
            send
        };
        assert_eq!(plugin.send(keyed()).await.unwrap()["state"], "uncertain");
        let again = plugin.send(keyed()).await.unwrap();
        assert_eq!((again["id"].clone(), again["state"].clone()), (json!("m-once"), json!("accepted")));
        let posts = mock.to("POST", "/v3/chats/c-grp/messages");
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[0].json()["message"]["idempotency_key"], posts[1].json()["message"]["idempotency_key"]);
        // Known now: never posted a third time, even after a restart.
        let captured = Captured::default();
        let restarted = Plugin::new(Arc::new(Mutex::new(Box::new(captured))));
        configured(&restarted, &mock, &dir, json!({})).await;
        assert_eq!(restarted.send(keyed()).await.unwrap()["id"], "m-once");
        assert_eq!(mock.to("POST", "/v3/chats/c-grp/messages").len(), 2);
        // Without a key an uncertain send is the host's to judge.
        tries.store(0, Ordering::SeqCst);
        assert_eq!(plugin.send(send_to("group:c-grp", vec![Part::text("x")])).await.unwrap_err().code, code::PROVIDER);
    }

    #[tokio::test]
    async fn files_are_uploaded_to_the_presigned_address_and_sent_by_id() {
        let mock = taking(Vec::new()).await;
        let (plugin, _, dir) = linq(&mock, json!({})).await;
        let path = file(&dir, "chart.png", b"PNGDATA");
        let mut image = Part::of(PartKind::Image);
        image.path = Some(path.display().to_string());
        let mut send = send_to("group:c-grp", vec![Part::text("look"), image]);
        send.idempotency_key = Some("files-1".into());
        plugin.send(send).await.unwrap();
        let asked = mock.to("POST", "/v3/attachments")[0].json();
        assert_eq!(asked, json!({ "filename": "chart.png", "content_type": "image/png", "size_bytes": 7 }));
        let put = &mock.hits().into_iter().find(|hit| hit.method == "PUT").unwrap();
        assert_eq!(put.body, "PNGDATA");
        assert_eq!(put.header("content-type"), Some("image/png"));
        assert_eq!(put.header("content-length"), Some("7"));
        assert!(put.header("authorization").is_none(), "the token never goes to storage");
        let message = mock.to("POST", "/v3/chats/c-grp/messages")[0].json();
        let attachment = message["message"]["parts"][1]["attachment_id"].as_str().unwrap().to_owned();
        assert!(attachment.starts_with("att-"));
        assert_eq!(message["message"]["parts"][0], json!({ "type": "text", "value": "look" }));
        // A link where a file is sent from is never read.
        #[cfg(unix)]
        {
            let link = dir.join("link.png");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            let mut image = Part::of(PartKind::Image);
            image.path = Some(link.display().to_string());
            assert_eq!(plugin.send(send_to("group:c-grp", vec![image])).await.unwrap_err().code, code::INVALID_PARAMS);
        }
    }

    #[tokio::test]
    async fn a_voice_note_is_a_native_voice_memo() {
        let mock = taking(Vec::new()).await;
        let (plugin, _, dir) = linq(&mock, json!({})).await;
        let path = file(&dir, "memo.m4a", b"AUDIO");
        let mut voice = Part::of(PartKind::VoiceNote);
        voice.path = Some(path.display().to_string());
        voice.mime = Some("audio/mp4".into());
        let mut send = send_to("group:c-grp", vec![voice]);
        send.idempotency_key = Some("voice-1".into());
        let sent = plugin.send(send).await.unwrap();
        assert!(sent["id"].as_str().unwrap().starts_with("vm-"));
        assert_eq!(mock.to("POST", "/v3/attachments")[0].json()["content_type"], "audio/x-m4a");
        let memo = &mock.to("POST", "/v3/chats/c-grp/voicememo")[0];
        assert!(memo.json()["attachment_id"].as_str().unwrap().starts_with("att-"));
        assert_eq!(memo.header("idempotency-key"), Some("voice-1"));
        // Over Linq's 10 MB for a voice memo: refused before any upload.
        let big = dir.join("big.m4a");
        std::fs::File::create(&big).unwrap().set_len(VOICE_MOST + 1).unwrap();
        let mut voice = Part::of(PartKind::VoiceNote);
        voice.path = Some(big.display().to_string());
        assert_eq!(plugin.send(send_to("group:c-grp", vec![voice])).await.unwrap_err().code, code::INVALID_PARAMS);
        assert_eq!(mock.to("POST", "/v3/attachments").len(), 1);
    }

    #[tokio::test]
    async fn an_inline_reply_refused_on_sms_is_sent_once_more_without_it() {
        let mock = mock(|hit| {
            if hit.is("POST", "/v3/chats/c-grp/messages") {
                if hit.json()["message"].get("reply_to").is_some() {
                    return linq_error(409, 2017, "inline replies require iMessage");
                }
                return (202, json!({ "chat_id": "c-grp", "message": { "id": "m-plain" } }), Vec::new());
            }
            (404, Value::Null, Vec::new())
        })
        .await;
        let (plugin, _, _) = linq(&mock, json!({})).await;
        let mut send = send_to("group:c-grp", vec![Part::text("re")]);
        send.reply_to = Some("m-0".into());
        assert_eq!(plugin.send(send).await.unwrap()["id"], "m-plain");
        let posts = mock.to("POST", "/v3/chats/c-grp/messages");
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[0].json()["message"]["reply_to"]["message_id"], "m-0");
        assert!(posts[1].json()["message"].get("reply_to").is_none());
    }

    #[tokio::test]
    async fn tapbacks_custom_emoji_and_removal_go_to_the_message() {
        let mock = taking(Vec::new()).await;
        let (plugin, _, _) = linq(&mock, json!({})).await;
        let react = |emoji: &str, remove: bool| {
            let mut part = Part::of(PartKind::Reaction);
            part.to = Some("m-5".into());
            part.emoji = Some(emoji.into());
            if remove {
                part.text = Some("remove".into());
            }
            send_to("+15550000002", vec![part])
        };
        plugin.send(react("❤️", false)).await.unwrap();
        plugin.send(react("🔥", false)).await.unwrap();
        plugin.send(react("👍", true)).await.unwrap();
        plugin.send(react("question", false)).await.unwrap();
        let bodies: Vec<Value> = mock.to("POST", "/v3/messages/m-5/reactions").iter().map(Hit::json).collect();
        assert_eq!(
            bodies,
            vec![
                json!({ "operation": "add", "type": "love" }),
                json!({ "operation": "add", "type": "custom", "custom_emoji": "🔥" }),
                json!({ "operation": "remove", "type": "like" }),
                json!({ "operation": "add", "type": "question" }),
            ]
        );
        let mut bad = Part::of(PartKind::Reaction);
        bad.to = Some("../chats".into());
        bad.emoji = Some("👍".into());
        assert_eq!(plugin.send(send_to("+15550000002", vec![bad])).await.unwrap_err().code, code::INVALID_PARAMS);
    }

    #[tokio::test]
    async fn typing_shows_in_one_to_one_and_groups_and_read_receipts_only_one_to_one() {
        let mock = taking(vec![chat_row("c-1", &["+15550000002"], false, now_ms())]).await;
        let (plugin, _, _) = linq(&mock, json!({})).await;
        let typing = |to: &str, stop: bool| {
            let mut part = Part::of(PartKind::Typing);
            if stop {
                part.text = Some("stop".into());
            }
            send_to(to, vec![part])
        };
        plugin.send(typing("+15550000002", false)).await.unwrap();
        plugin.send(typing("group:c-grp", false)).await.unwrap();
        plugin.send(typing("group:c-grp", true)).await.unwrap();
        assert_eq!(mock.to("POST", "/v3/chats/c-1/typing").len(), 1);
        assert_eq!(mock.to("POST", "/v3/chats/c-grp/typing").len(), 1);
        assert_eq!(mock.to("DELETE", "/v3/chats/c-grp/typing").len(), 1);
        plugin.send(send_to("+15550000002", vec![Part::of(PartKind::ReadReceipt)])).await.unwrap();
        assert_eq!(mock.to("POST", "/v3/chats/c-1/read").len(), 1);
        let group = plugin.send(send_to("group:c-grp", vec![Part::of(PartKind::ReadReceipt)])).await.unwrap_err();
        assert_eq!(group.code, code::NOT_SUPPORTED);
        assert!(mock.to("POST", "/v3/chats/c-grp/read").is_empty());
    }

    #[tokio::test]
    async fn an_edit_patches_the_message_and_says_linqs_window() {
        let late = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let refuse = late.clone();
        let mock = mock(move |hit| {
            if hit.is("PATCH", "/v3/messages/m-1") {
                if refuse.load(Ordering::SeqCst) {
                    return linq_error(400, 1005, "message can no longer be edited: edits are allowed within 15 minutes");
                }
                return ok(json!({ "id": "m-1" }));
            }
            (404, Value::Null, Vec::new())
        })
        .await;
        let (plugin, _, _) = linq(&mock, json!({})).await;
        let edit = || Edit { to: Target { kind: Address::Phone, address: "+15550000002".into() }, conversation: None, id: "m-1".into(), text: "fixed".into(), buttons: Vec::new() };
        assert_eq!(plugin.edit(edit()).await.unwrap(), json!({}));
        assert_eq!(mock.to("PATCH", "/v3/messages/m-1")[0].json(), json!({ "part_index": 0, "text": "fixed" }));
        late.store(true, Ordering::SeqCst);
        let refused = plugin.edit(edit()).await.unwrap_err();
        assert_eq!(refused.code, code::REFUSED);
        assert!(refused.message.contains("15 minutes") && refused.message.contains("5 times"), "{}", refused.message);
        let wrong = plugin.edit(Edit { id: "m-1/../x".into(), ..edit() }).await.unwrap_err();
        assert_eq!(wrong.code, code::INVALID_PARAMS);
    }

    // --- refusals -------------------------------------------------------------------

    #[test]
    fn linqs_error_codes_become_the_protocols() {
        let none = HeaderMap::new();
        let said = |code: i64| json!({ "success": false, "error": { "status": 403, "code": code, "message": "words" } });
        let of = |status: u16, code: i64| refusal(status, &none, &said(code)).unwrap();
        assert_eq!(of(403, 2008).code, code::REFUSED);
        assert!(of(403, 2008).message.contains("texted it first") && of(403, 2008).message.contains("up to 20 contacts"));
        assert_eq!(of(403, 2011).code, code::REFUSED);
        assert_eq!(of(409, 2016).code, code::NOT_SUPPORTED);
        assert_eq!(of(409, 2017).code, code::NOT_SUPPORTED);
        assert_eq!(of(403, 2024).code, code::UNREACHABLE);
        assert!(of(403, 2024).message.contains("opted out"));
        assert_eq!(of(403, 2027).code, code::REFUSED);
        assert!(of(403, 2027).message.contains("reputation"));
        assert_eq!(of(403, 2032).code, code::REFUSED);
        assert!(of(403, 2032).message.contains("international"));
        assert_eq!(of(403, 2033).code, code::REFUSED);
        assert!(of(403, 2033).message.contains("unpublished"));
        assert_eq!(linq_code_of(&of(403, 2033)), Some(2033));
        assert_eq!(of(401, 2004).code, code::AUTH_FAILED);
        assert_eq!(of(400, 1004).code, code::PROVIDER);
        let mut headers = HeaderMap::new();
        headers.insert("retry-after", "45".parse().unwrap());
        let limited = refusal(429, &headers, &json!({ "error": { "code": 1007, "message": "Rate limited" } })).unwrap();
        assert_eq!(limited.code, code::RATE_LIMITED);
        assert_eq!(limited.data.unwrap()["retry_after_ms"], 45_000);
        let from_body = refusal(429, &none, &json!({ "error": { "code": 1007, "retry_after": 12 } })).unwrap();
        assert_eq!(from_body.data.unwrap()["retry_after_ms"], 12_000);
        assert!(refusal(202, &none, &json!({ "message": { "id": "m" } })).is_none());
        // A plan refusal names the plan the line is on.
        let named = on_plan(of(403, 2008), &named_tier("hobby", source::CONFIG).unwrap());
        assert!(named.message.contains("Hobby — Free"), "{}", named.message);
        assert_eq!(on_plan(of(403, 2027), &named_tier("hobby", source::CONFIG).unwrap()).message, of(403, 2027).message);
    }

    #[tokio::test]
    async fn refusals_teach_the_plan_and_the_lines_standing() {
        let code_for = Arc::new(std::sync::atomic::AtomicI64::new(2011));
        let shown = code_for.clone();
        let mock = mock(move |hit| {
            if hit.is("POST", "/v3/chats/c-grp/messages") {
                return linq_error(403, shown.load(Ordering::SeqCst), "not available");
            }
            ok(json!({ "phone_numbers": [{ "phone_number": "+15550000001" }] }))
        })
        .await;
        let (plugin, captured, _) = linq(&mock, json!({})).await;
        let refused = plugin.send(send_to("group:c-grp", vec![Part::text("hi")])).await.unwrap_err();
        assert_eq!(refused.code, code::REFUSED);
        let tier = plugin.tier(&plugin.config());
        assert!(!tier.allows("group_reply"), "{tier:?}");
        assert!(captured.said(method::HEALTH_CHANGED).iter().any(|health| health["tier"]["unavailable"][0]["feature"] == "group_reply"));
        // Now refused here, before Linq is asked.
        let posts = mock.to("POST", "/v3/chats/c-grp/messages").len();
        assert_eq!(plugin.send(send_to("group:c-grp", vec![Part::text("hi")])).await.unwrap_err().code, code::REFUSED);
        assert_eq!(mock.to("POST", "/v3/chats/c-grp/messages").len(), posts);
        // A restricted line degrades health.
        let (plugin, captured, _) = linq(&mock, json!({})).await;
        code_for.store(2027, Ordering::SeqCst);
        assert_eq!(plugin.send(send_to("group:c-grp", vec![Part::text("hi")])).await.unwrap_err().code, code::REFUSED);
        assert_eq!(captured.said(method::HEALTH_CHANGED).last().unwrap()["state"], "degraded");
        assert_eq!(plugin.health().await["state"], "degraded");
        // An opted-out recipient is unreachable.
        code_for.store(2024, Ordering::SeqCst);
        assert_eq!(plugin.send(send_to("group:c-grp", vec![Part::text("hi")])).await.unwrap_err().code, code::UNREACHABLE);
    }

    // --- the rest ---------------------------------------------------------------------

    #[test]
    fn the_cursor_is_written_whole_bounded_and_read_back() {
        let dir = scratch();
        let path = dir.join("cursor.json");
        let mut inbound = Inbound::load(path.clone());
        for n in 0..(SEEN_MOST + 10) {
            assert!(inbound.see(&format!("m-{n}")));
        }
        assert!(!inbound.see("m-4000") && inbound.see("m-0"), "the oldest are forgotten");
        inbound.remember_handle("+1 555 000 0002", "c-1");
        inbound.cursor.high_water = Some(42);
        write_whole(&path, &serde_json::to_vec(&inbound.cursor).unwrap()).unwrap();
        let back = Inbound::load(path.clone());
        assert_eq!(back.cursor, inbound.cursor);
        assert_eq!(back.cursor.handles.get("+15550000002"), Some(&"c-1".to_owned()));
        assert!(back.seen.contains("m-0") && back.cursor.seen.len() == SEEN_MOST);
        std::fs::write(&path, b"{not json").unwrap();
        assert_eq!(Inbound::load(path.clone()).cursor, Cursor::default());
        assert!(path.with_extension("json.unreadable").exists());
    }

    #[test]
    fn ids_in_paths_are_only_ids() {
        assert!(path_id("550e8400-e29b-41d4-a716-446655440000").is_ok());
        for bad in ["", "../x", "a/b", "a?b", "a b", "%2e%2e"] {
            assert!(path_id(bad).is_err(), "{bad}");
        }
        assert!(chat_of(&json!({ "id": "../../x", "updated_at": iso(0) })).is_none());
        assert_eq!(normal_address("Someone@Example.com"), "someone@example.com");
        assert_eq!(normal_address("+1 (555) 000-0002"), "+15550000002");
        assert_eq!(millis(&iso(1_765_554_080_932)), Some(1_765_554_080_932));
    }

    #[test]
    fn the_shipped_manifest_is_sound_and_takes_no_webhooks() {
        use pill_plugin::manifest::{Inbound as InboundKind, Package};
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/linq");
        let package = Package::open(&dir).unwrap();
        let manifest = &package.manifest;
        assert_eq!(manifest.check(Some(&dir)), Vec::<String>::new());
        assert_eq!((manifest.id.as_str(), manifest.name.as_str(), manifest.spec), ("dev.pill.linq", "iMessage (Linq)", 2));
        assert_eq!(manifest.capabilities.inbound, Some(InboundKind::Poll));
        assert!(manifest.capabilities.backfill);
        assert!(manifest.webhook_secret().is_none() && !manifest.permissions.public_webhook);
        assert!(!manifest.setup_note.as_deref().unwrap_or_default().to_ascii_lowercase().contains("webhook"));
        assert_eq!(manifest.auth.iter().map(|field| field.name.as_str()).collect::<Vec<_>>(), ["api_token"]);
        assert_eq!(manifest.capabilities.limits.text_length, Some(TEXT_MOST as u32));
        assert_eq!(manifest.capabilities.limits.media_bytes, Some(MEDIA_MOST));
        assert!(manifest.permissions.allows("api.linqapp.com") && manifest.permissions.allows("uploads.linqapp.com") && manifest.permissions.allows("s3.us-east-1.amazonaws.com"));
        assert_eq!(manifest.address_ok(Address::GroupId, "group:550e8400-e29b-41d4-a716-446655440000"), Ok(()));
    }

    // --- the line's picture -----------------------------------------------------

    /// A Linq whose uploads work and whose contact card answers as `card`
    /// says, by method and by how many card calls came before.
    async fn mock_card(card: impl Fn(&str, usize) -> Answer + std::marker::Send + Sync + 'static) -> Mock {
        let calls = Arc::new(AtomicUsize::new(0));
        mock(move |hit| {
            if hit.is("POST", "/v3/attachments") {
                let base = hit.header("host").map(|host| format!("http://{host}")).unwrap_or_default();
                return ok(json!({ "attachment_id": "att-1", "upload_url": format!("{base}/upload/att-1"), "download_url": "https://cdn.linqapp.com/attachments/partners/p/att-1/assistant.jpg", "required_headers": { "Content-Type": hit.json()["content_type"] } }));
            }
            if hit.is("PUT", "/upload/att-1") {
                return (200, Value::Null, Vec::new());
            }
            if hit.path.starts_with("/v3/contact_card") {
                return card(&hit.method, calls.fetch_add(1, Ordering::SeqCst));
            }
            (404, Value::Null, Vec::new())
        })
        .await
    }

    fn card_calls(mock: &Mock) -> Vec<Hit> {
        mock.hits().into_iter().filter(|hit| hit.path.starts_with("/v3/contact_card")).collect()
    }

    fn picture(dir: &Path) -> SetProfilePhoto {
        let path = file(dir, "profile-ab.jpg", b"\xff\xd8\xff\xe0 a jpeg");
        SetProfilePhoto { path: Some(path.display().to_string()), media_type: Some("image/jpeg".into()), sha256: Some(format!("sha256:{}", "a".repeat(64))), assistant_name: Some("Juniper".into()) }
    }

    const CARD: &str = "/v3/contact_card?phone_number=%2B15550000001";
    const CDN: &str = "https://cdn.linqapp.com/attachments/partners/p/att-1/assistant.jpg";

    #[tokio::test]
    async fn the_picture_is_uploaded_then_patched_onto_the_lines_contact_card() {
        let mock = mock_card(|_, _| ok(json!({ "phone_number": "+15550000001", "first_name": "Pill", "image_url": CDN, "is_active": true }))).await;
        let (plugin, _, dir) = linq(&mock, json!({})).await;
        let answer = plugin.handle(method::SET_PROFILE_PHOTO, serde_json::to_value(picture(&dir)).unwrap()).await.unwrap();
        assert_eq!(answer, json!({ "applied": true }));
        let uploads = mock.to("POST", "/v3/attachments");
        assert_eq!(uploads.len(), 1);
        assert_eq!((uploads[0].json()["filename"].clone(), uploads[0].json()["content_type"].clone()), (json!("assistant.jpg"), json!("image/jpeg")));
        assert!(mock.to("PUT", "/upload/att-1")[0].body.ends_with(" a jpeg"), "the staged file's bytes are put");
        let calls = card_calls(&mock);
        assert_eq!(calls.len(), 1, "{calls:?}");
        assert_eq!((calls[0].method.as_str(), calls[0].path.as_str()), ("PATCH", CARD));
        assert_eq!(calls[0].json(), json!({ "image_url": CDN }), "the name is left as it is");
        assert_eq!(calls[0].header("authorization"), Some("Bearer tok_test"));
    }

    #[tokio::test]
    async fn a_line_with_no_card_gets_one_named_for_the_assistant() {
        let mock = mock_card(|method, _| match method {
            "PATCH" => linq_error(404, 2012, "Contact card not found"),
            _ => (201, json!({ "phone_number": "+15550000001", "first_name": "Juniper", "image_url": CDN, "is_active": false }), Vec::new()),
        })
        .await;
        let (plugin, _, dir) = linq(&mock, json!({})).await;
        assert_eq!(plugin.set_profile_photo(picture(&dir)).await.unwrap(), ProfilePhotoResult::applied());
        let calls = card_calls(&mock);
        assert_eq!(calls.iter().map(|hit| hit.method.as_str()).collect::<Vec<_>>(), ["PATCH", "POST"]);
        assert_eq!(calls[1].path, "/v3/contact_card");
        assert_eq!(calls[1].json(), json!({ "phone_number": "+15550000001", "first_name": "Juniper", "image_url": CDN }));
        // No name: `Pill`.
        let mock = mock_card(|method, _| if method == "PATCH" { (404, json!({}), Vec::new()) } else { ok(json!({})) }).await;
        let (plugin, _, dir) = linq(&mock, json!({})).await;
        let unnamed = SetProfilePhoto { assistant_name: None, ..picture(&dir) };
        assert!(plugin.set_profile_photo(unnamed).await.unwrap().applied);
        assert_eq!(card_calls(&mock)[1].json()["first_name"], "Pill");
    }

    #[tokio::test]
    async fn a_card_made_meanwhile_is_patched_once_more_and_no_more() {
        let mock = mock_card(|method, n| match (method, n) {
            ("PATCH", 0) => linq_error(404, 2012, "Contact card not found"),
            ("POST", _) => linq_error(409, 2014, "Contact card already exists"),
            _ => ok(json!({ "image_url": CDN, "is_active": true })),
        })
        .await;
        let (plugin, _, dir) = linq(&mock, json!({})).await;
        assert!(plugin.set_profile_photo(picture(&dir)).await.unwrap().applied);
        assert_eq!(card_calls(&mock).iter().map(|hit| hit.method.as_str()).collect::<Vec<_>>(), ["PATCH", "POST", "PATCH"]);
        // Still refused after that: no loop.
        let mock = mock_card(|method, _| if method == "PATCH" { linq_error(404, 2012, "gone") } else { linq_error(409, 2014, "exists") }).await;
        let (plugin, _, dir) = linq(&mock, json!({})).await;
        assert!(plugin.set_profile_photo(picture(&dir)).await.is_err());
        assert_eq!(card_calls(&mock).len(), 3);
    }

    #[tokio::test]
    async fn a_line_that_is_not_imessage_is_a_skip_and_health_is_untouched() {
        let mock = mock_card(|_, _| linq_error(403, 2011, "Contact cards are only supported on iMessage lines")).await;
        let (plugin, captured, dir) = linq(&mock, json!({})).await;
        let before = captured.said(method::HEALTH_CHANGED).len();
        let result = plugin.set_profile_photo(picture(&dir)).await.unwrap();
        assert!(!result.applied);
        assert!(result.skipped_reason.unwrap().contains("iMessage lines only"));
        assert_eq!(card_calls(&mock).len(), 1);
        assert_eq!(captured.said(method::HEALTH_CHANGED).len(), before, "a skip says nothing of health");
    }

    #[tokio::test]
    async fn the_card_limit_is_a_skip_after_one_call_never_a_spin() {
        for answer in [
            (429, json!({ "success": false, "error": { "status": 429, "code": 1007, "message": "Rate limited" } }), vec![("retry-after", "600".to_owned())]),
            linq_error(503, 4004, "Upstream write rate limited"),
        ] {
            let answer = Arc::new(answer);
            let mock = mock_card(move |_, _| (*answer).clone()).await;
            let (plugin, _, dir) = linq(&mock, json!({})).await;
            let started = Instant::now();
            let result = plugin.set_profile_photo(picture(&dir)).await.unwrap();
            assert!(!result.applied);
            assert!(result.skipped_reason.unwrap().contains("limit"));
            assert_eq!(card_calls(&mock).len(), 1, "exactly one call");
            assert!(started.elapsed() < Duration::from_secs(5), "never waits out the limit");
        }
    }

    #[tokio::test]
    async fn a_refused_token_fails() {
        let mock = mock_card(|_, _| linq_error(401, 2004, "Unauthorized")).await;
        let (plugin, _, dir) = linq(&mock, json!({})).await;
        assert_eq!(plugin.set_profile_photo(picture(&dir)).await.unwrap_err().code, code::AUTH_FAILED);
    }

    #[tokio::test]
    async fn clearing_patches_the_picture_away_and_says_when_linq_kept_it() {
        let mock = mock_card(|_, _| ok(json!({ "phone_number": "+15550000001", "first_name": "Pill", "is_active": true }))).await;
        let (plugin, _, _) = linq(&mock, json!({})).await;
        assert_eq!(plugin.set_profile_photo(SetProfilePhoto::default()).await.unwrap(), ProfilePhotoResult::applied());
        let calls = card_calls(&mock);
        assert_eq!((calls.len(), calls[0].method.as_str(), calls[0].path.as_str()), (1, "PATCH", CARD));
        assert_eq!(calls[0].json(), json!({ "image_url": null }));
        assert!(mock.to("POST", "/v3/attachments").is_empty(), "nothing is uploaded to clear");
        // Kept: a skip, not a lie.
        let mock = mock_card(|_, _| ok(json!({ "first_name": "Pill", "image_url": CDN, "is_active": true }))).await;
        let (plugin, _, _) = linq(&mock, json!({})).await;
        let kept = plugin.set_profile_photo(SetProfilePhoto::default()).await.unwrap();
        assert!(!kept.applied && kept.skipped_reason.is_some());
        // No card: nothing to clear.
        let mock = mock_card(|_, _| linq_error(404, 2012, "Contact card not found")).await;
        let (plugin, _, _) = linq(&mock, json!({})).await;
        assert!(plugin.set_profile_photo(SetProfilePhoto::default()).await.unwrap().applied);
        // An empty picture refused as a bad request: a skip, asked once.
        let mock = mock_card(|_, _| linq_error(400, 1001, "image_url must be a string")).await;
        let (plugin, _, _) = linq(&mock, json!({})).await;
        let refused = plugin.set_profile_photo(SetProfilePhoto::default()).await.unwrap();
        assert!(!refused.applied, "{refused:?}");
        assert!(refused.skipped_reason.as_deref().unwrap().contains("image_url must be a string"), "{refused:?}");
        assert_eq!(card_calls(&mock).len(), 1, "never tried again by itself");
    }

    #[tokio::test]
    async fn no_line_a_check_or_a_picture_linq_does_not_take_is_a_skip_with_no_call() {
        let mock = mock_card(|_, _| ok(json!({}))).await;
        // No line: the configured one is taken away.
        let (plugin, _, dir) = linq(&mock, json!({ "from_number": "" })).await;
        let no_line = plugin.set_profile_photo(picture(&dir)).await.unwrap();
        assert!(!no_line.applied && no_line.skipped_reason.unwrap().contains("from_number"));
        // A check.
        let (plugin, _, dir) = linq(&mock, json!({})).await;
        let mut secrets = serde_json::Map::new();
        secrets.insert("api_token".into(), json!("tok_test"));
        let settings = json!({ "base_url": mock.base, "from_number": "+15550000001", "timeout_ms": 5000 });
        plugin.configure(Configure { channel: "linq".into(), settings, secrets, own_address: None, webhook_url: None, data_dir: dir.display().to_string(), protocol: None, check_only: true }).await.unwrap();
        assert!(!plugin.set_profile_photo(picture(&dir)).await.unwrap().applied);
        // A WebP.
        let (plugin, _, dir) = linq(&mock, json!({})).await;
        let webp = SetProfilePhoto { media_type: Some("image/webp".into()), ..picture(&dir) };
        let skipped = plugin.set_profile_photo(webp).await.unwrap();
        assert!(!skipped.applied && skipped.skipped_reason.unwrap().contains("JPEG or PNG"));
        assert!(mock.hits().iter().all(|hit| !hit.path.starts_with("/v3/contact_card") && hit.path != "/v3/attachments"), "{:?}", mock.hits());
    }

    #[test]
    fn the_manifest_says_it_sets_profile_photos() {
        let manifest = pill_plugin::manifest::Package::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/linq")).unwrap().manifest;
        assert!(manifest.capabilities.profile_photo);
    }
}
