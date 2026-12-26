//! `dev.pill.photon`: iMessage through Photon, a channel plugin like any
//! other. It speaks the channel protocol (spec 2) on its standard input and
//! output and reaches Photon only through the proxy its host gives it. No
//! webhook, ever: every way in is a connection this plugin opens itself.
//!
//! Photon runs two platforms, and the plugin speaks both (`api_mode`:
//! `auto`, `beta_v2` or `stable_v1`; `auto` takes a `pho_sk_`/`pho_ask_`
//! key or a `pho_prj_` project as Beta, anything else as Stable).
//!
//! Beta 2.0 (`https://api.photon.codes/v1`, `Authorization: Bearer`,
//! `Photon-Version: 2026-07-01`): events come over Photon's Socket.IO
//! endpoint, `wss://api.photon.codes/v1/projects/{id}/events/ws`, spoken
//! here as Engine.IO v4 and Socket.IO v4 over a WebSocket (open `0`, ping
//! `2`/pong `3`, connect `40`, `subscribe` with `startSeq` and its ack,
//! `delivery` events). The last handled `seq` is kept in `cursor.json`, so a
//! reconnect replays what it missed; the host's `backfill` (and a start with
//! a cursor) reads `GET /messages` too. Sends go to `POST /messages` with
//! Photon's own `Idempotency-Key`; files are uploaded first
//! (`POST /attachments`, `multipart/related`, streamed from disk) and
//! fetched by `fetch_media` from `/attachments/{id}/content`. Typing is a
//! `typing` message, read receipts `POST /spaces/{id}/read`. Tapbacks,
//! edits and unsend are Stable's for now: refused here as not supported.
//!
//! Stable 1.0 (Spectrum, `https://spectrum.photon.codes`, HTTP Basic
//! `projectId:projectSecret`): `POST /projects/{id}/imessage/tokens` gives a
//! line token (shared) or one per dedicated line, renewed at 80% of its
//! life. Messages go through Photon's iMessage service
//! (`imessage.spectrum.photon.codes`, or `<line>.imsg.photon.codes` for a
//! dedicated line), which speaks gRPC; this plugin speaks it as gRPC-Web
//! over HTTP/1.1 (`application/grpc-web+proto`, the published
//! `photon.imessage.v1` protos), so no HTTP/2 is needed. In:
//! `SubscribeMessageEvents` kept open, and `CatchUpEvents` from the last
//! handled sequence of each line. Out: texts, files, voice notes, replies,
//! tapbacks, edits, unsend, typing and read receipts.
//!
//! Plans: Free and Pro ride a shared line (1:1 only, the person texts
//! first), Business and Enterprise have dedicated lines (groups, sending
//! first, more than one line). The plan is read from Photon at `health`
//! (or set in `plan`) and reported as the tier; a restricted feature is
//! refused in words naming the plan it needs.
//!
//! The profile photo (`set_profile_photo`, Beta only): a dedicated line's
//! own picture (`GET /imessage/lines/{resourceId}/profile` for its
//! `version`, an upload slot from `POST .../profile-picture/uploads`, the
//! bytes posted to the presigned storage address with no Photon key, then
//! `PUT .../profile-picture` with `expectedVersion` and `uploadId`), else
//! the project's agent avatar (`/agent-profile/avatar`, the same three
//! steps); `DELETE` clears either. A shared line, a plan without it,
//! Photon's limit and Stable (Spectrum, which has no such API) are a skip
//! in words, never retried here and never a failure of the channel.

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
use pill_plugin::pairing::{CodePairing, MatchOutcome, Swallowed, PAIR_TTL};
use pill_plugin::card_text::{CardApp, CARD_APP_OFF};
use pill_plugin::protocol::{
    code, line_status, method, AccountLine, Backfill, CardLayout, CardPart, Configure, ConversationIn, Delete, DeliveryState, Edit, FetchMedia, Health, HealthState, InboundEvent, Part, PluginTier, ProfilePhotoResult, Received, Send, SetProfilePhoto, Status, Target,
    TierRestriction, Transport, Typing,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Digest;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite;

/// Photon Beta 2.0's API (paths start `/v1`).
const BETA_API: &str = "https://api.photon.codes";
/// Photon Stable 1.0's Spectrum API.
const STABLE_API: &str = "https://spectrum.photon.codes";
/// Stable's iMessage service for a shared line.
const STABLE_SHARED: &str = "https://imessage.spectrum.photon.codes";
/// The Beta API contract this plugin speaks.
const PHOTON_VERSION: &str = "2026-07-01";
/// The longest bubble.
const TEXT_MOST: usize = 3500;
const MEDIA_MOST: u64 = 100 << 20;
/// Message ids remembered to know a repeat, in memory only.
const SEEN_MOST: usize = 4096;
const CONVERSATIONS_MOST: usize = 4096;
/// The first wait before a stream is opened again; doubled each time it
/// fails, up to [`RETRY_MOST`].
const RETRY_FIRST: Duration = Duration::from_secs(1);
const RETRY_MOST: Duration = Duration::from_secs(60);
/// A stream open this long was steady: the next drop waits from the start.
const STEADY: Duration = Duration::from_secs(30);
/// A Stable stream that says nothing (its heartbeats included) this long
/// is dead.
const STREAM_IDLE: Duration = Duration::from_secs(90);
/// Engine.IO's own timing, until the server's open packet says its own.
const PING_INTERVAL: Duration = Duration::from_secs(25);
const PING_TIMEOUT: Duration = Duration::from_secs(20);
/// Streams that failed this many times in a row show in health.
const TROUBLE_AFTER: u32 = 3;
/// How long the subscribe acknowledgement is waited for.
const SUBSCRIBE_WAIT: Duration = Duration::from_secs(10);
/// The longest one event or frame may be.
const EVENT_MOST: usize = 4 << 20;
const WAIT: Duration = Duration::from_secs(20);
/// A download that sends nothing for this long is given up.
const IDLE: Duration = Duration::from_secs(60);
/// The longest one file's download takes, all told.
const MEDIA_WHOLE: Duration = Duration::from_secs(600);
const REDIRECTS_MOST: usize = 3;
/// How long a plan probe waits: a missing or slow endpoint never holds a
/// health check up for long.
const PROBE_WAIT: Duration = Duration::from_secs(5);
/// How long a `pair_finish` waits for the phrase, within the host's wait.
const PAIR_WAIT: Duration = Duration::from_secs(290);
/// The longest a health's `reason` is, in characters.
const REASON_MOST: usize = 240;
/// Backfill reads this much before `since`.
const OVERLAP_MS: i64 = 120_000;
const PAGE: usize = 100;
const PAGES_MOST: usize = 50;
/// Keys older than this are forgotten.
const JOURNAL_MS: i64 = 7 * 24 * 3600 * 1000;
/// A line token is renewed once this share of its life has passed.
const RENEW_AT: f64 = 0.8;
/// How often an attachment that is not ready yet is asked for again.
const NOT_READY_TRIES: u32 = 4;
/// Photon keeps a file at least this long, as far as the host is told.
const MEDIA_LIFE_MS: i64 = 30 * 24 * 3600 * 1000;
/// Why Beta refuses tapbacks, edits and unsend.
const BETA_LIMIT: &str = "Available on Photon Stable 1.0; not yet exposed on Photon Beta 2.0";
/// The largest profile picture sent to Photon.
const PHOTO_MOST: u64 = 10 << 20;
/// Why Stable sets no profile photo.
const STABLE_NO_PHOTO: &str = "Photon Stable 1.0 (Spectrum) has no API to set the line's picture: set it in Photon's dashboard, or move the project to Photon Beta 2.0";

const AUDIO: &[(&str, &str)] = &[("caf", "audio/x-caf"), ("m4a", "audio/mp4"), ("mp3", "audio/mpeg"), ("aac", "audio/aac"), ("amr", "audio/amr"), ("ogg", "audio/ogg"), ("opus", "audio/opus"), ("wav", "audio/wav")];
const IMAGE: &[(&str, &str)] =
    &[("jpg", "image/jpeg"), ("jpeg", "image/jpeg"), ("png", "image/png"), ("gif", "image/gif"), ("heic", "image/heic"), ("heif", "image/heif"), ("webp", "image/webp"), ("tif", "image/tiff"), ("tiff", "image/tiff"), ("bmp", "image/bmp")];
const OTHER: &[(&str, &str)] = &[
    ("mov", "video/quicktime"),
    ("mp4", "video/mp4"),
    ("m4v", "video/x-m4v"),
    ("pdf", "application/pdf"),
    ("zip", "application/zip"),
    ("usdz", "model/vnd.usdz+zip"),
    ("txt", "text/plain"),
    ("csv", "text/csv"),
    ("vcf", "text/vcard"),
    ("json", "application/json"),
    ("pkpass", "application/vnd.apple.pkpass"),
];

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

fn invalid(err: impl std::fmt::Display) -> Fail {
    fail(code::INVALID_PARAMS, err.to_string())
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
        // so a slow send never holds a backfill or a download. The streams
        // stop while it is configured, and start again after.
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

// --- what it is configured with -----------------------------------------------

/// Which of Photon's platforms the key is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Photon Beta 2.0: `api.photon.codes/v1`, a Bearer key.
    Beta,
    /// Photon Stable 1.0: Spectrum, a project secret.
    Stable,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Mode::Beta => "Photon Beta 2.0",
            Mode::Stable => "Photon Stable 1.0",
        }
    }
}

/// The platform `api_mode` names, or in `auto` the one the key and project
/// look like: a `pho_sk_`/`pho_ask_` key or a `pho_prj_` project is Beta's,
/// anything else Stable's.
fn mode_of(setting: Option<&str>, key: &str, project: &str) -> Result<Mode, String> {
    let setting = setting.map(|value| value.trim().to_ascii_lowercase()).unwrap_or_default();
    match setting.as_str() {
        "" | "auto" => {
            let beta = key.starts_with("pho_sk_") || key.starts_with("pho_ask_") || project.starts_with("pho_prj_");
            Ok(if beta { Mode::Beta } else { Mode::Stable })
        }
        "beta_v2" | "beta" | "v2" | "2" | "2.0" => Ok(Mode::Beta),
        "stable_v1" | "stable" | "spectrum" | "v1" | "1" | "1.0" => Ok(Mode::Stable),
        other => Err(format!("api_mode {other:?} is not auto, beta_v2 or stable_v1")),
    }
}

/// A Photon plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plan {
    Free,
    Pro,
    Business,
    Enterprise,
}

/// A plan's name as Photon or a member may write it: `free`, `Pro`,
/// `plan_business_monthly`, `ENTERPRISE`. None for a name not known.
fn plan_named(name: &str) -> Option<Plan> {
    let lower = name.trim().to_ascii_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).collect();
    let has = |names: &[&str]| words.iter().any(|word| names.contains(word));
    if has(&["enterprise", "custom"]) {
        Some(Plan::Enterprise)
    } else if has(&["business", "dedicated", "scale"]) {
        Some(Plan::Business)
    } else if has(&["pro", "starter", "growth", "team"]) {
        Some(Plan::Pro)
    } else if has(&["free", "trial", "hobby", "sandbox"]) {
        Some(Plan::Free)
    } else {
        None
    }
}

/// The `plan` setting: `auto` (or nothing) asks Photon; a plan's name is
/// taken as said.
fn plan_setting(setting: Option<&str>) -> Result<Option<Plan>, String> {
    match setting.map(str::trim).filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("auto")) {
        None => Ok(None),
        Some(name) => plan_named(name).map(Some).ok_or_else(|| format!("plan {name:?} is not auto, free, pro, business or enterprise")),
    }
}

#[derive(Clone)]
struct Config {
    mode: Mode,
    /// The Beta key or the Stable project secret.
    key: String,
    project: String,
    /// Our line, normalized: what it sends from when there are several.
    line: Option<String>,
    /// The plan the member set, if not `auto`.
    plan: Option<Plan>,
    /// The API: Beta's without its `/v1`, or Spectrum's.
    base: String,
    /// Stable's iMessage service, when not Photon's own (a test's stand-in).
    imessage: Option<String>,
    wait: Duration,
    /// The first wait before a stream is opened again.
    retry: Duration,
    /// How long a silent stream is given.
    idle: Duration,
    /// Only a check of what was pasted (`configure.check_only`): no stream,
    /// no catch-up, nothing written.
    check_only: bool,
    /// The iMessage app its cards open in (`card_app`): the member's own,
    /// or none, and cards go as links.
    card_app: Option<CardApp>,
}

impl Default for Config {
    fn default() -> Config {
        Config { mode: Mode::Beta, key: String::new(), project: String::new(), line: None, plan: None, base: BETA_API.into(), imessage: None, wait: WAIT, retry: RETRY_FIRST, idle: STREAM_IDLE, check_only: false, card_app: None }
    }
}

impl Config {
    fn ready(&self) -> bool {
        !self.key.is_empty() && !self.project.is_empty()
    }
}

/// An API address as the member may give it, made the base this plugin
/// joins paths to: no trailing `/`, and Beta's without its `/v1`.
fn normal_base(base: &str, mode: Mode) -> String {
    let base = base.trim().trim_end_matches('/');
    match mode {
        Mode::Beta => base.strip_suffix("/v1").unwrap_or(base).to_owned(),
        Mode::Stable => base.to_owned(),
    }
}

/// Whether text is safe in a URL's path: an id, never a path of its own.
fn path_safe(text: &str) -> bool {
    !text.is_empty() && text.len() <= 128 && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.')) && text != "." && text != ".."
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

/// A dedicated line, as Photon lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Line {
    id: String,
    phone: String,
    /// What Photon calls it, where it says.
    label: Option<String>,
    /// Its state as Photon says it, where it does.
    status: Option<String>,
}

/// What Photon said of the project's lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Lines {
    /// A shared line (Free, Pro) or dedicated ones (Business and up).
    shared: Option<bool>,
    /// How many people a shared line may be assigned (25 Free, 100 Pro).
    assignments: Option<u64>,
    /// The dedicated lines, once listed.
    dedicated: Option<Vec<Line>>,
}

impl Lines {
    /// The plan these lines are on, as far as they tell.
    fn plan(&self) -> Option<Plan> {
        match self.shared {
            Some(true) => Some(if self.assignments.is_some_and(|most| most > 25) { Plan::Pro } else { Plan::Free }),
            Some(false) => Some(if self.dedicated.as_ref().is_some_and(|lines| lines.len() > 50) { Plan::Enterprise } else { Plan::Business }),
            None if self.dedicated.as_ref().is_some_and(|lines| !lines.is_empty()) => Some(Plan::Business),
            None => None,
        }
    }

    fn several(&self) -> bool {
        self.dedicated.as_ref().is_some_and(|lines| lines.len() >= 2)
    }
}

/// A Beta conversation: its space and the agent user that sends in it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Space {
    id: String,
    sender: String,
}

struct Memory {
    seen: Recent,
    /// The plan Photon's API named, and what it said of the lines.
    plan: Option<Plan>,
    lines: Lines,
    /// Bumped whenever another account is configured, so a probe already
    /// in flight never writes the old one's plan.
    account_seq: u64,
    /// Beta: a 1:1's space by the person's address, and each space's agent.
    spaces: HashMap<String, Space>,
    senders: HashMap<String, String>,
    /// Beta: our agents' user ids, so our own sends are known.
    agents: HashSet<String>,
    /// Stable: which line each conversation came in on, by its key.
    routes: HashMap<String, String>,
    /// What last went wrong with the event stream, for `health`.
    stream_trouble: Option<String>,
}

impl Memory {
    fn new() -> Memory {
        Memory {
            seen: Recent::new(SEEN_MOST),
            plan: None,
            lines: Lines::default(),
            account_seq: 0,
            spaces: HashMap::new(),
            senders: HashMap::new(),
            agents: HashSet::new(),
            routes: HashMap::new(),
            stream_trouble: None,
        }
    }

    fn forget_account(&mut self) {
        let seq = self.account_seq + 1;
        *self = Memory::new();
        self.account_seq = seq;
    }

    /// The plan as best known: the member's setting, else what Photon
    /// named, else what its lines say.
    fn tier(&self, config: &Config) -> PluginTier {
        match (config.plan, self.plan.or_else(|| self.lines.plan())) {
            (Some(plan), _) => tier_for(Some(plan), config.mode, pill_proto::tier::source::CONFIG),
            (None, plan) => tier_for(plan, config.mode, pill_proto::tier::source::API),
        }
    }

    /// A space Photon no longer knows: never sent to again from memory.
    fn forget_space(&mut self, id: &str) {
        self.senders.remove(id);
        self.spaces.retain(|_, space| space.id != id);
    }

    fn space_seen(&mut self, peer: Option<String>, space: Space) {
        if self.senders.len() >= CONVERSATIONS_MOST {
            self.senders.clear();
            self.spaces.clear();
        }
        self.agents.insert(space.sender.clone());
        self.senders.insert(space.id.clone(), space.sender.clone());
        if let Some(peer) = peer {
            self.spaces.insert(peer, space);
        }
    }
}

// --- plans --------------------------------------------------------------------

fn features(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

/// What each plan allows on each platform, as every plugin says it
/// (`PluginTier`).
fn tier_for(plan: Option<Plan>, mode: Mode, source: &str) -> PluginTier {
    let Some(plan) = plan else { return PluginTier::unknown("Plan pending detection", &["direct_dm"]) };
    let (id, label) = match plan {
        Plan::Free => ("free", "Free — up to 25 shared assignments"),
        Plan::Pro => ("pro", "Pro — up to 100 shared assignments"),
        Plan::Business => ("business", "Business — dedicated line(s)"),
        Plan::Enterprise => ("enterprise", "Enterprise"),
    };
    let shared = matches!(plan, Plan::Free | Plan::Pro);
    let mut available = if shared { features(&["direct_dm", "media", "voice_note", "reply_to", "typing", "read_receipt"]) } else { features(&["direct_dm", "dedicated_line", "proactive_outbound", "group_reply", "group_create", "per_phone_routing", "media", "voice_note", "reply_to", "typing", "read_receipt"]) };
    let mut unavailable = Vec::new();
    if shared {
        let assignments = if plan == Plan::Free { "Free plan uses a shared iMessage pool (up to 25 assignments)" } else { "Pro plan uses a shared iMessage pool (up to 100 assignments)" };
        unavailable.extend([
            TierRestriction::new("group_reply", "Group replies", "Group messaging requires a Photon Business plan with a dedicated line"),
            TierRestriction::new("group_create", "Create group chats", "Group chats require a Photon Business plan with a dedicated line"),
            TierRestriction::new("dedicated_line", "Dedicated phone number", assignments),
            TierRestriction::new("per_phone_routing", "Per-phone routing", "Requires dedicated lines on Photon Business"),
            TierRestriction::new("proactive_outbound", "Proactive outbound messages", "On a shared line the person must text your agent first"),
        ]);
    }
    match mode {
        Mode::Stable => available.extend(features(&["reaction", "edit", "delete"])),
        Mode::Beta => unavailable.extend([TierRestriction::new("reaction", "Tapback reactions", BETA_LIMIT), TierRestriction::new("edit", "Edit sent messages", BETA_LIMIT), TierRestriction::new("delete", "Unsend messages", BETA_LIMIT)]),
    }
    PluginTier { id: id.into(), label: label.into(), source: source.into(), available, unavailable }
}

/// A refusal for the plan, said with the plan the line is on.
fn on_plan(refused: Fail, tier: &PluginTier) -> Fail {
    if refused.code != code::REFUSED || tier.is_unknown() || refused.message.contains(&tier.label) {
        return refused;
    }
    Fail { message: format!("{} (this project is on the {} plan)", refused.message, tier.label), ..refused }
}

// --- the journal of sends ---------------------------------------------------

/// One idempotency key: when it was first and last tried, Photon's id once
/// known, and a file already uploaded for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    first_at: i64,
    last_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<String>,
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
        if let Some(path) = &self.path {
            if let Err(err) = save_whole(path, &serde_json::to_vec(&self.entries).unwrap_or_default()) {
                log(&format!("sends.json could not be written: {err}; a resend after a restart is still Photon's to deduplicate"));
            }
        }
    }

    /// The entry for a key, made or refreshed for this try.
    fn touch(&mut self, key: &str, to: &str) -> Entry {
        let now = now_ms();
        let entry = self.entries.entry(key.to_owned()).or_insert_with(|| Entry { first_at: now, last_at: now, id: None, to: to.to_owned(), file: None });
        entry.last_at = now;
        entry.clone()
    }
}

/// Written whole, then moved into place.
fn save_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temporary = path.with_extension("json.tmp");
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::rename(&temporary, path)
}

// --- where the event streams were read to --------------------------------------

/// `cursor.json`: the last event handled, Beta's `seq` and each Stable
/// line's `sequence`, and when one was last handled. `account` names the
/// project and platform they belong to, so another one starts afresh.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Cursor {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    account: String,
    #[serde(default)]
    beta: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    stable: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_at: Option<i64>,
    /// The pairing claims swallowed lately, by their message's id: a
    /// re-read after a restart (the 120 s overlap, a catch-up, a backfill)
    /// never passes one on. Kept here, saved with the cursor.
    #[serde(default, skip_serializing_if = "Swallowed::is_empty")]
    swallowed: Swallowed,
}

fn account_of(config: &Config) -> String {
    digest(&format!("{:?}|{}", config.mode, config.project))[..16].to_owned()
}

#[derive(Default)]
struct Cursors {
    path: Option<PathBuf>,
    cursor: Cursor,
}

impl Cursors {
    fn load(path: PathBuf, account: &str) -> Cursors {
        let cursor = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<Cursor>(&bytes).unwrap_or_else(|err| {
                log(&format!("cursor.json is not readable ({err}); starting from now"));
                let _ = std::fs::rename(&path, path.with_extension("json.unreadable"));
                Cursor::default()
            }),
            Err(_) => Cursor::default(),
        };
        let mut cursor = if cursor.account == account { cursor } else { Cursor { account: account.to_owned(), ..Cursor::default() } };
        cursor.swallowed.prune(now_ms());
        Cursors { path: Some(path), cursor }
    }

    fn save(&self) {
        if let Some(path) = &self.path {
            if let Err(err) = save_whole(path, &serde_json::to_vec(&self.cursor).unwrap_or_default()) {
                log(&format!("cursor.json could not be written: {err}; after a restart the stream replays from further back"));
            }
        }
    }
}

// --- Stable's line tokens ------------------------------------------------------

/// One way to a Stable line: its iMessage service, token and number.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Route {
    /// `shared`, or the dedicated line's instance id.
    instance: String,
    url: String,
    token: String,
    phone: Option<String>,
}

const SHARED_INSTANCE: &str = "shared";

/// What `imessage/tokens` gave, and when.
#[derive(Clone, Debug)]
struct Tokens {
    routes: Vec<Route>,
    shared: bool,
    issued: Instant,
    life: Duration,
}

impl Tokens {
    /// Whether it is time to renew: [`RENEW_AT`] of its life has passed.
    fn due(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.issued) >= self.life.mul_f64(RENEW_AT)
    }
}

/// The tokens Spectrum gave, read: a shared line's one token, or one per
/// dedicated line with its number.
fn tokens_of(said: &Value, config: &Config, issued: Instant) -> Result<Tokens, String> {
    let data = said.get("data").filter(|data| data.is_object()).ok_or("Spectrum's tokens came back without their data")?;
    let life = Duration::from_secs(data.get("expiresIn").and_then(Value::as_u64).filter(|secs| *secs > 0).unwrap_or(3600));
    let url_for = |instance: &str| match &config.imessage {
        Some(url) => url.clone(),
        None if instance == SHARED_INSTANCE => STABLE_SHARED.to_owned(),
        None => format!("https://{instance}.imsg.photon.codes"),
    };
    match data.get("type").and_then(Value::as_str) {
        Some("shared") => {
            let token = data.get("token").and_then(Value::as_str).filter(|token| !token.is_empty()).ok_or("Spectrum gave a shared line no token")?;
            Ok(Tokens { routes: vec![Route { instance: SHARED_INSTANCE.into(), url: url_for(SHARED_INSTANCE), token: token.into(), phone: None }], shared: true, issued, life })
        }
        Some("dedicated") => {
            let auth = data.get("auth").and_then(Value::as_object).ok_or("Spectrum gave dedicated lines no tokens")?;
            let numbers = data.get("numbers").and_then(Value::as_object);
            let mut routes = Vec::new();
            for (instance, token) in auth {
                let Some(token) = token.as_str().filter(|token| !token.is_empty()) else { continue };
                // An instance id becomes a host name: nothing else gets in.
                if !instance.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') || instance.is_empty() || instance.len() > 63 {
                    log(&format!("a line id Photon gave is not a host name ({} bytes); skipped", instance.len()));
                    continue;
                }
                let phone = numbers.and_then(|numbers| numbers.get(instance)).and_then(Value::as_str).map(normal_address);
                routes.push(Route { instance: instance.clone(), url: url_for(instance), token: token.into(), phone });
            }
            Ok(Tokens { routes, shared: false, issued, life })
        }
        other => Err(format!("Spectrum's tokens are of a kind not known here ({other:?})")),
    }
}

/// The line a send goes through: the one a conversation came in on, else
/// the one `from_number` names, else the only one. With two or more and
/// none named, the member must say which.
fn pick_route<'a>(tokens: &'a Tokens, line: Option<&str>, known: Option<&str>) -> Result<&'a Route, Fail> {
    if let Some(known) = known {
        if let Some(route) = tokens.routes.iter().find(|route| route.instance == known) {
            return Ok(route);
        }
    }
    if let Some(line) = line {
        if let Some(route) = tokens.routes.iter().find(|route| route.phone.as_deref() == Some(line)) {
            return Ok(route);
        }
        if !tokens.shared {
            return Err(fail(code::REFUSED, format!("from_number {line} is not one of this project's dedicated Photon lines")));
        }
    }
    match tokens.routes.as_slice() {
        [only] => Ok(only),
        [] => Err(fail(code::PROVIDER, "Photon gave this project no iMessage line")),
        _ => Err(fail(code::REFUSED, many_lines())),
    }
}

fn many_lines() -> String {
    "this Photon project has two or more dedicated lines: set from_number to the line it sends from".into()
}

// --- the plugin -------------------------------------------------------------

struct Plugin {
    config: Mutex<Arc<Config>>,
    memory: Mutex<Memory>,
    /// Held across a send, so sends go one at a time, in order.
    journal: tokio::sync::Mutex<Journal>,
    out: Out,
    cursors: Mutex<Cursors>,
    /// Stable's tokens, renewed as they age.
    tokens: tokio::sync::Mutex<Option<Tokens>>,
    /// The streams, while it is configured.
    tasks: Mutex<Vec<JoinHandle<()>>>,
    /// The line claimed by a phrase the member texts to it.
    pairing: CodePairing,
    /// Each app card's latest session, by its first message's GUID, so a
    /// card changes in place (`cards.json`).
    cards: Mutex<CardSessions>,
}

/// A mini-app card's session, as Photon gives it after each send or
/// update (`MiniAppCardSession`): what the next update names.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct CardSession {
    message_guid: String,
    chat_guid: String,
    session_id: String,
    target_message_guid: String,
    at: i64,
}

impl CardSession {
    fn of(answer: &pb::Msg) -> Option<CardSession> {
        let session = answer.msg(2)?;
        let one = CardSession { message_guid: session.str(1)?, chat_guid: session.str(2)?, session_id: session.str(3)?, target_message_guid: session.str(4).unwrap_or_default(), at: now_ms() };
        Some(one)
    }

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        pb::string(&mut out, 1, &self.message_guid);
        pb::string(&mut out, 2, &self.chat_guid);
        pb::string(&mut out, 3, &self.session_id);
        if !self.target_message_guid.is_empty() {
            pb::string(&mut out, 4, &self.target_message_guid);
        }
        out
    }
}

/// The most card sessions kept: the newest.
const CARD_SESSIONS_MOST: usize = 1024;

/// Card sessions, kept in `cards.json` (written whole), the newest
/// [`CARD_SESSIONS_MOST`] by when each was last sent or changed.
#[derive(Default)]
struct CardSessions {
    path: Option<PathBuf>,
    by_card: BTreeMap<String, CardSession>,
}

impl CardSessions {
    fn load(path: PathBuf) -> CardSessions {
        let by_card = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        CardSessions { path: Some(path), by_card }
    }

    fn get(&self, card: &str) -> Option<CardSession> {
        self.by_card.get(card).cloned()
    }

    /// A card's newest session, under its first message's GUID.
    fn keep(&mut self, card: &str, session: CardSession) {
        self.by_card.insert(card.to_owned(), session);
        while self.by_card.len() > CARD_SESSIONS_MOST {
            let Some(oldest) = self.by_card.iter().min_by_key(|(_, one)| one.at).map(|(key, _)| key.clone()) else { break };
            self.by_card.remove(&oldest);
        }
        if let Some(path) = &self.path {
            if let Err(err) = save_whole(path, &serde_json::to_vec(&self.by_card).unwrap_or_default()) {
                log(&format!("cards.json could not be written: {err}; a card sent before may go again as a new one"));
            }
        }
    }
}

/// A mini-app card's request (`SendCustomizedMiniAppMessageRequest`, or
/// with a session `UpdateCustomizedMiniAppMessageRequest`): the line's
/// app, the page, the bubble (Apple's template slots, cleaned again),
/// live where asked, and the send's key.
fn mini_app_request(app: &CardApp, chat: Option<&str>, session: Option<&CardSession>, url: &str, layout: &CardLayout, live: bool, idem: Option<&str>) -> Vec<u8> {
    let mut out = Vec::new();
    match (session, chat) {
        (Some(session), _) => pb::message(&mut out, 1, &session.encode()),
        (None, Some(chat)) => pb::string(&mut out, 1, chat),
        (None, None) => {}
    }
    pb::string(&mut out, 2, &app.team_id);
    pb::string(&mut out, 3, &app.extension_bundle_id);
    pb::string(&mut out, 4, &app.app_name);
    pb::string(&mut out, 5, url);
    // `MiniAppLayout`: no picture (Photon takes JPEG bytes alone), so
    // no image title either; the words in Apple's slots.
    let mut shown = Vec::new();
    for (field, value) in [(5, &layout.caption), (3, &layout.subcaption), (6, &layout.trailing_caption), (7, &layout.trailing_subcaption), (8, &layout.summary)] {
        if let Some(value) = value {
            pb::string(&mut shown, field, &value.chars().take(1024).collect::<String>());
        }
    }
    pb::message(&mut out, 6, &shown);
    if let Some(store) = app.app_store_id {
        pb::uint(&mut out, 7, store);
    }
    if live {
        pb::boolean(&mut out, 8, true);
    }
    if let Some(idem) = idem {
        pb::string(&mut out, 100, idem);
    }
    out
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
        if !path_safe(id) {
            return Err(fail(code::INVALID_PARAMS, "a group with no id, or one that is not Photon's"));
        }
        Ok(Recipient::Group(id.to_owned()))
    }

    fn key(&self) -> String {
        match self {
            Recipient::Direct(address) => address.clone(),
            Recipient::Group(id) => format!("group:{id}"),
        }
    }

    fn is_group(&self) -> bool {
        matches!(self, Recipient::Group(_))
    }
}

/// One Photon message a send becomes.
#[derive(Debug)]
enum Unit {
    Text(String),
    Media { media: Media, voice: bool },
    Reaction { to: String, emoji: String },
}

#[derive(Debug)]
enum Media {
    /// A file the host put where this plugin may read it.
    Path { path: PathBuf, name: String, mime: String },
    Data { bytes: Vec<u8>, name: String, mime: String },
}

impl Media {
    fn name(&self) -> &str {
        match self {
            Media::Path { name, .. } | Media::Data { name, .. } => name,
        }
    }

    fn mime(&self) -> &str {
        match self {
            Media::Path { mime, .. } | Media::Data { mime, .. } => mime,
        }
    }

    /// Its length, and its bytes or an open file.
    fn open(&self) -> Result<(u64, Source), Fail> {
        match self {
            Media::Data { bytes, .. } => Ok((bytes.len() as u64, Source::Bytes(Bytes::from(bytes.clone())))),
            Media::Path { path, name, .. } => {
                let meta = std::fs::symlink_metadata(path).map_err(|err| fail(code::INVALID_PARAMS, format!("{}: {err}", path.display())))?;
                if !meta.file_type().is_file() {
                    return Err(fail(code::INVALID_PARAMS, format!("{} is not a plain file", path.display())));
                }
                if meta.len() > MEDIA_MOST {
                    return Err(fail(code::INVALID_PARAMS, format!("{name} is {} bytes, over Photon's {MEDIA_MOST}", meta.len())));
                }
                let file = open_read(path).map_err(|why| fail(code::INVALID_PARAMS, why))?;
                Ok((meta.len(), Source::File(file)))
            }
        }
    }
}

enum Source {
    Bytes(Bytes),
    File(std::fs::File),
}

/// What one try at a send came to.
enum Posted {
    Id(String),
    Uncertain(String),
}

/// What one Photon event or row is.
#[derive(Debug)]
enum Read {
    /// `key` is its conversation's; `space` the Beta conversation it names.
    Message { received: Box<Received>, key: String, space: Option<(Option<String>, Space)>, route: Option<String> },
    Status(Status),
    Typing(Typing),
    Nothing(String),
}

impl Plugin {
    fn new(out: Out) -> Plugin {
        Plugin {
            config: Mutex::new(Arc::new(Config::default())),
            memory: Mutex::new(Memory::new()),
            journal: tokio::sync::Mutex::default(),
            out,
            cursors: Mutex::default(),
            tokens: tokio::sync::Mutex::new(None),
            tasks: Mutex::default(),
            pairing: CodePairing::new(),
            cards: Mutex::default(),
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
            method::CONFIGURE => self.configure(serde_json::from_value(params).map_err(invalid)?).await,
            method::HEALTH => Ok(self.health().await),
            method::SEND => self.send(serde_json::from_value(params).map_err(invalid)?).await,
            method::EDIT => self.edit(serde_json::from_value(params).map_err(invalid)?).await,
            method::DELETE => self.delete(serde_json::from_value(params).map_err(invalid)?).await,
            method::RESOLVE => {
                let kind = params.pointer("/address/kind").and_then(Value::as_str).unwrap_or_default();
                match kind {
                    "phone" | "email" | "group_id" => Ok(json!({ "reachable": true })),
                    other => Ok(json!({ "reachable": false, "reason": format!("Photon reaches no {other} addresses") })),
                }
            }
            method::FETCH_MEDIA => self.fetch_media(serde_json::from_value(params).map_err(invalid)?).await,
            method::BACKFILL => self.backfill(serde_json::from_value(params).map_err(invalid)?).await,
            method::SET_PROFILE_PHOTO => self.set_profile_photo(serde_json::from_value(params).map_err(invalid)?).await,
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
        let secret = |name: &str| configure.secrets.get(name).and_then(Value::as_str).map(str::trim).unwrap_or_default().to_owned();
        let setting = |name: &str| configure.settings.get(name).and_then(Value::as_str).map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned);
        // A test may shorten the waits; none is a member's setting.
        let ms = |name: &str, or: Duration| configure.settings.get(name).and_then(|value| value.as_u64().or_else(|| value.as_str().and_then(|text| text.parse().ok()))).filter(|ms| *ms > 0).map_or(or, Duration::from_millis);
        let key = secret("api_key");
        let project = setting("project_id").unwrap_or_default();
        if !project.is_empty() && !path_safe(&project) {
            return Err(fail(code::INVALID_PARAMS, "project_id is not a Photon project id"));
        }
        let mode = mode_of(setting("api_mode").as_deref(), &key, &project).map_err(invalid)?;
        let plan = plan_setting(setting("plan").as_deref()).map_err(invalid)?;
        let own = configure.own_address.filter(|own| matches!(own.kind, Address::Phone | Address::Email)).map(|own| own.address);
        let base = normal_base(&setting("base_url").unwrap_or_else(|| (if mode == Mode::Beta { BETA_API } else { STABLE_API }).to_owned()), mode);
        parse(&base).map_err(|why| fail(code::INVALID_PARAMS, format!("base_url: {why}")))?;
        let imessage = setting("imessage_url").map(|url| url.trim_end_matches('/').to_owned());
        if let Some(url) = &imessage {
            parse(url).map_err(|why| fail(code::INVALID_PARAMS, format!("imessage_url: {why}")))?;
        }
        let config = Config {
            mode,
            key,
            project,
            line: setting("from_number").or(own).map(|line| normal_address(&line)).filter(|line| !line.is_empty()),
            plan,
            base,
            imessage,
            wait: ms("timeout_ms", WAIT),
            retry: ms("stream_retry_ms", RETRY_FIRST),
            idle: ms("stream_idle_ms", STREAM_IDLE),
            check_only: configure.check_only,
            card_app: CardApp::of_settings(setting, CARD_APP_OFF).map_err(|why| fail(code::INVALID_PARAMS, why))?,
        };
        // A phrase given out before is for what was configured then.
        self.pairing.cancel();
        let account = account_of(&config);
        let changed = {
            let mut current = locked(&self.config);
            let changed = current.key != config.key || current.project != config.project || current.mode != config.mode || current.base != config.base;
            *current = Arc::new(config);
            changed
        };
        if changed {
            locked(&self.memory).forget_account();
            *self.tokens.lock().await = None;
        }
        if configure.check_only {
            // Only a check: nothing kept is read or written.
            return Ok(json!({}));
        }
        if !configure.data_dir.is_empty() {
            let dir = PathBuf::from(&configure.data_dir);
            let _ = std::fs::create_dir_all(&dir);
            *self.journal.lock().await = Journal::load(dir.join("sends.json"));
            *locked(&self.cursors) = Cursors::load(dir.join("cursor.json"), &account);
            *locked(&self.cards) = CardSessions::load(dir.join("cards.json"));
        } else {
            let mut cursors = locked(&self.cursors);
            if cursors.cursor.account != account {
                cursors.cursor = Cursor { account, ..Cursor::default() };
            }
        }
        Ok(json!({}))
    }

    // --- health -------------------------------------------------------------

    async fn health(&self) -> Value {
        let config = self.config();
        if config.key.is_empty() {
            return Trouble::new(HealthState::NeedsSetup, "Photon's API key (or Stable project secret) is not set", "missing_fields", &["api_key"]).value();
        }
        if config.project.is_empty() {
            return Trouble::new(HealthState::NeedsSetup, "Photon's project ID is not set", "missing_fields", &["project_id"]).value();
        }
        let seq = locked(&self.memory).account_seq;
        let checked = match config.mode {
            Mode::Beta => self.beta_check(&config).await,
            Mode::Stable => self.stable_check(&config).await,
        };
        if let Err(trouble) = checked {
            return trouble.value();
        }
        let probed = tokio::time::timeout(PROBE_WAIT * 2, async {
            match config.mode {
                Mode::Beta => beta_plan(&config).await,
                Mode::Stable => self.stable_plan(&config).await,
            }
        })
        .await
        .unwrap_or_else(|_| {
            log("the plan probes did not answer in time");
            (None, Lines::default())
        });
        let mut memory = locked(&self.memory);
        if memory.account_seq == seq {
            if probed.0.is_some() {
                memory.plan = probed.0;
            }
            if probed.1 != Lines::default() {
                memory.lines = probed.1;
            }
        }
        if let Some(trouble) = line_trouble(&memory.lines, &config) {
            return trouble.value();
        }
        let mut health = local_health(&memory, &config);
        account_of_lines(&mut health, &memory.lines, &config);
        health
    }

    /// `pair_start`: a fresh phrase the member texts to the line, from
    /// their own phone. Nothing is ever sent by this plugin for it.
    fn pair_start(&self) -> Result<Value, Fail> {
        let config = self.config();
        if !config.ready() {
            return Err(fail(code::AUTH_FAILED, "Photon is not set up yet"));
        }
        let to = own_line(&locked(&self.memory).lines, &config, None);
        let show = self.pairing.start(to, PAIR_TTL).map_err(|why| fail(code::PROVIDER, why))?;
        Ok(json!({ "show": show }))
    }

    /// What is wrong with the event stream, kept for `health`; the host is
    /// told at once (`health_changed`) when it starts or stops being wrong,
    /// never waiting for its next check.
    fn set_trouble(&self, trouble: Option<String>) {
        let config = self.config();
        let health = {
            let mut memory = locked(&self.memory);
            let flipped = memory.stream_trouble.is_some() != trouble.is_some();
            memory.stream_trouble = trouble;
            if !flipped {
                return;
            }
            local_health(&memory, &config)
        };
        self.notify(method::HEALTH_CHANGED, health);
    }

    /// A stream that failed `failures` times in a row: after
    /// [`TROUBLE_AFTER`], health says so.
    fn failing(&self, failures: u32, why: &str) {
        if failures >= TROUBLE_AFTER {
            self.set_trouble(Some(format!("it failed {failures} times in a row ({why})")));
        }
    }

    // --- in -----------------------------------------------------------------

    fn start_inbound(self: &Arc<Self>) {
        let config = self.config();
        // A check opens no stream and reads nothing in.
        if !config.ready() || config.check_only {
            return;
        }
        let task = match config.mode {
            Mode::Beta => tokio::spawn(self.clone().beta_loop(config)),
            Mode::Stable => tokio::spawn(self.clone().stable_loop(config)),
        };
        locked(&self.tasks).push(task);
    }

    fn stop_inbound(&self) {
        let tasks: Vec<JoinHandle<()>> = locked(&self.tasks).drain(..).collect();
        for task in tasks {
            task.abort();
        }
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
            Read::Status(status) => {
                self.notify(method::STATUS, status);
                None
            }
            Read::Message { received, key, space, route } => {
                let config = self.config();
                let came_on = route.clone();
                // A pairing claim swallowed before (this process or one
                // before it): never passed on, whatever reads it again.
                let id = received.id.clone().unwrap_or_else(|| anonymous_key(&received));
                if locked(&self.cursors).cursor.swallowed.contains(&id, now_ms()) {
                    return None;
                }
                let mut memory = locked(&self.memory);
                if let Some((peer, space)) = space {
                    memory.space_seen(peer, space);
                }
                if let Some(route) = route {
                    if memory.routes.len() >= CONVERSATIONS_MOST {
                        memory.routes.clear();
                    }
                    memory.routes.insert(key, route);
                }
                // Marked seen first: a claim swallowed is never given later.
                if !memory.seen.insert(&id) {
                    return None;
                }
                if received.event != InboundEvent::Message {
                    return Some(*received);
                }
                let line = own_line(&memory.lines, &config, came_on.as_deref()).map(|phone| target_of(&phone));
                drop(memory);
                let text: Vec<&str> = received.parts.iter().filter(|part| part.kind == PartKind::Text).filter_map(|part| part.text.as_deref()).collect();
                if text.is_empty() {
                    return Some(*received);
                }
                let is_group = received.kind() == ConversationKind::Group;
                match self.pairing.try_match(&text.join(" "), is_group, received.from.clone(), line, received.from_name.clone()) {
                    // Claimed: swallowed, never passed on and never answered.
                    MatchOutcome::Claimed => {
                        log("the line was claimed by its pairing phrase");
                        let mut cursors = locked(&self.cursors);
                        let now = now_ms();
                        cursors.cursor.swallowed.prune(now);
                        cursors.cursor.swallowed.insert(&id, now);
                        cursors.save();
                        None
                    }
                    MatchOutcome::VoidedInGroup => {
                        log("the pairing phrase was posted in a group: it is void, and claims nothing");
                        Some(*received)
                    }
                    MatchOutcome::NotClaim => Some(*received),
                }
            }
        }
    }

    /// The host's `backfill`: from `since` less [`OVERLAP_MS`], new ones only.
    async fn backfill(&self, backfill: Backfill) -> Result<Value, Fail> {
        let config = self.config();
        if !config.ready() {
            return Err(fail(code::REFUSED, "Photon is not set up yet"));
        }
        let from = backfill.since.saturating_sub(OVERLAP_MS);
        let reads = match config.mode {
            Mode::Beta => self.beta_history(&config, from).await?,
            Mode::Stable => self.stable_history(&config, from).await?,
        };
        let mut received: Vec<Received> = reads.into_iter().filter_map(|read| self.take(read)).collect();
        received.sort_by_key(|one| one.at);
        Ok(json!({ "received": received }))
    }

    // --- files --------------------------------------------------------------

    /// A file fetched into the host's staging file, within [`MEDIA_WHOLE`]
    /// all told; what was written of one cut off is removed.
    async fn fetch_media(&self, fetch: FetchMedia) -> Result<Value, Fail> {
        let dest = PathBuf::from(&fetch.dest);
        match std::fs::symlink_metadata(&dest) {
            Ok(meta) if !meta.file_type().is_file() => return Err(fail(code::INVALID_PARAMS, format!("{} is not a plain file", dest.display()))),
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(fail(code::PROVIDER, format!("{}: {err}", dest.display()))),
        }
        let config = self.config();
        let fetched = tokio::time::timeout(MEDIA_WHOLE, async {
            match MediaRef::parse(&fetch.media_ref)? {
                MediaRef::Beta(id) => beta_download(&config, &id, &dest, fetch.max_bytes).await,
                MediaRef::Stable { instance, guid } => self.stable_download(&config, &instance, &guid, &dest, fetch.max_bytes).await,
            }
        })
        .await
        .unwrap_or_else(|_| Err(fail(code::PROVIDER, format!("the download took longer than {} s", MEDIA_WHOLE.as_secs()))));
        match fetched {
            Ok((size, mime)) => Ok(json!({ "size": size, "mime": mime })),
            Err(failed) => {
                if std::fs::symlink_metadata(&dest).is_ok_and(|meta| meta.file_type().is_file()) {
                    let _ = std::fs::remove_file(&dest);
                }
                Err(failed)
            }
        }
    }

    // --- out ----------------------------------------------------------------

    async fn send(&self, send: Send) -> Result<Value, Fail> {
        let config = self.config();
        if !config.ready() {
            return Err(fail(code::REFUSED, "Photon is not set up yet"));
        }
        let to = Recipient::of(&send.to, send.conversation.as_ref())?;
        let tier = locked(&self.memory).tier(&config);
        if to.is_group() {
            if let Some(refusal) = tier.refusal("group_reply") {
                return Err(fail(code::REFUSED, refusal));
            }
        }
        if send.parts.iter().any(|part| part.kind == PartKind::Typing) {
            return match config.mode {
                Mode::Beta => self.beta_typing(&config, &to).await,
                Mode::Stable => self.stable_simple(&config, &to, Simple::Typing).await,
            };
        }
        if send.parts.iter().any(|part| part.kind == PartKind::ReadReceipt) {
            return match config.mode {
                Mode::Beta => self.beta_read(&config, &to).await,
                Mode::Stable => self.stable_simple(&config, &to, Simple::Read).await,
            };
        }
        // A card goes alone (the host holds it to that), as a mini app.
        if let Some(card) = send.parts.iter().find(|part| part.kind == PartKind::Card) {
            let card = card.card.clone().ok_or_else(|| fail(code::INVALID_PARAMS, "a card part with no card"))?;
            return self.card(&config, &to, &card, send.idempotency_key.as_deref()).await.map_err(|refused| on_plan(refused, &tier));
        }
        let mut units = Vec::new();
        for part in &send.parts {
            match part.kind {
                PartKind::Text => units.extend(chunks(part.text.as_deref().unwrap_or_default(), TEXT_MOST).into_iter().map(Unit::Text)),
                PartKind::VoiceNote | PartKind::Image | PartKind::File => units.push(Unit::Media { media: media_of(part)?, voice: part.kind == PartKind::VoiceNote }),
                PartKind::Reaction => {
                    if config.mode == Mode::Beta {
                        return Err(fail(code::NOT_SUPPORTED, format!("tapback reactions are not on Photon Beta 2.0 yet: {BETA_LIMIT}")));
                    }
                    let to_id = part.to.clone().filter(|id| !id.trim().is_empty()).ok_or_else(|| fail(code::INVALID_PARAMS, "a reaction to no message (to)"))?;
                    let emoji = part.emoji.clone().filter(|emoji| !emoji.trim().is_empty()).ok_or_else(|| fail(code::INVALID_PARAMS, "a reaction with no emoji"))?;
                    units.push(Unit::Reaction { to: to_id, emoji });
                }
                other => return Err(fail(code::NOT_SUPPORTED, format!("Photon does not send {}", other.as_str()))),
            }
        }
        if units.is_empty() {
            return Err(fail(code::INVALID_PARAMS, "a message with nothing in it"));
        }
        let reply_to = send.reply_to.clone().filter(|id| !id.trim().is_empty());
        let mut journal = self.journal.lock().await;
        let mut last = String::new();
        let many = units.len() > 1;
        for (n, unit) in units.iter().enumerate() {
            let key = send.idempotency_key.as_deref().filter(|key| !key.is_empty()).map(|key| if many { format!("{key}#{n}") } else { key.to_owned() });
            let threaded = if n == 0 { reply_to.as_deref() } else { None };
            if let Some(id) = key.as_ref().and_then(|key| journal.entries.get(key)).and_then(|entry| entry.id.clone()) {
                last = id;
                continue;
            }
            let posted = match config.mode {
                Mode::Beta => self.beta_unit(&config, &mut journal, key.as_deref(), &to, unit, threaded).await,
                Mode::Stable => self.stable_unit(&config, &mut journal, key.as_deref(), &to, unit, threaded).await,
            }
            .map_err(|refused| on_plan(refused, &tier))?;
            match posted {
                Posted::Id(id) => {
                    if let Some(key) = &key {
                        if let Some(entry) = journal.entries.get_mut(key) {
                            entry.id = Some(id.clone());
                        }
                        journal.save();
                    }
                    last = id;
                }
                Posted::Uncertain(why) => {
                    log(&format!("a send may or may not have gone: {why}"));
                    if key.is_none() {
                        return Err(fail(code::PROVIDER, format!("Photon may or may not have sent it: {why}")));
                    }
                    // Photon knows the key: the host's next try with it
                    // never lands the message twice.
                    return Ok(json!({ "id": "", "state": "uncertain" }));
                }
            }
        }
        Ok(json!({ "id": last, "state": "accepted" }))
    }

    /// A Pill card as an iMessage mini app (Photon Stable): sent with the
    /// line's own card app (`card_app` `custom`), live,
    /// or, naming one sent before (`update_of`), changed in place through
    /// the session Photon gave for it. A change to a card whose session
    /// this plugin no longer has is refused: the bubble stays as it was,
    /// never a new message in its place. Refused as not supported on Beta
    /// or with no card app, so the hub sends the card's link instead.
    async fn card(&self, config: &Config, to: &Recipient, card: &CardPart, key: Option<&str>) -> Result<Value, Fail> {
        if config.mode == Mode::Beta {
            return Err(fail(code::NOT_SUPPORTED, format!("iMessage app cards are Photon Stable's: {BETA_LIMIT}")));
        }
        let Some(app) = &config.card_app else {
            return Err(fail(code::NOT_SUPPORTED, "no card app is set for this line (card_app): its cards go as links"));
        };
        let layout = card.sound().map_err(|why| fail(code::INVALID_PARAMS, why))?;
        let url = card.url.trim().to_owned();
        let idem = key.filter(|key| !key.is_empty()).map(idem_key);
        let original = card.update_of.as_deref().map(str::trim).filter(|id| !id.is_empty()).map(str::to_owned);
        let session = original.as_deref().and_then(|id| locked(&self.cards).get(id));
        if let (Some(id), None) = (&original, &session) {
            return Err(fail(code::REFUSED, format!("the card {id} can no longer be changed in place: this line keeps no session for it, so it stays as it was")));
        }
        let (rpc, build): (&str, Build) = match &session {
            Some(session) => {
                let (app, session, layout, url, idem) = (app.clone(), session.clone(), layout.clone(), url.clone(), idem.clone());
                ("MessageService/UpdateCustomizedMiniAppMessage", Box::new(move |_: &str| mini_app_request(&app, None, Some(&session), &url, &layout, true, idem.as_deref())))
            }
            None => {
                let (app, layout, url, idem, live) = (app.clone(), layout.clone(), url.clone(), idem.clone(), card.live);
                ("MessageService/SendCustomizedMiniAppMessage", Box::new(move |guid: &str| mini_app_request(&app, Some(guid), None, &url, &layout, live, idem.as_deref())))
            }
        };
        let answer = match self.stable_call(config, to, rpc, &*build, idem.as_deref()).await {
            Ok(answer) => answer,
            Err(Outcome::Duplicate(guid)) => {
                log("Photon already has this card's key: the earlier try went");
                // Its id where Photon or the hub names it; never an empty one.
                return Ok(match original.or(guid).filter(|id| !id.trim().is_empty()) {
                    Some(id) => json!({ "id": id, "state": "accepted" }),
                    None => json!({ "state": "accepted" }),
                });
            }
            Err(Outcome::Uncertain(why)) => {
                log(&format!("a card may or may not have gone: {why}"));
                if idem.is_none() {
                    return Err(fail(code::PROVIDER, format!("Photon may or may not have sent it: {why}")));
                }
                return Ok(json!({ "id": "", "state": "uncertain" }));
            }
            Err(Outcome::Fail(failed)) => return Err(failed),
        };
        let sent = answer.msg(1).and_then(|message| message.str(1)).unwrap_or_default();
        // Its first message's GUID names it from now on, however often it
        // changes: the hub names that in `update_of`.
        let id = original.filter(|_| session.is_some()).unwrap_or(sent);
        if let Some(next) = CardSession::of(&answer) {
            locked(&self.cards).keep(&id, next);
        }
        if id.is_empty() {
            return Ok(json!({ "id": "", "state": "uncertain" }));
        }
        Ok(json!({ "id": id, "state": "accepted" }))
    }

    async fn edit(&self, edit: Edit) -> Result<Value, Fail> {
        let config = self.config();
        if config.mode == Mode::Beta {
            return Err(fail(code::NOT_SUPPORTED, format!("editing a sent message is not on Photon Beta 2.0 yet: {BETA_LIMIT}")));
        }
        if edit.text.trim().is_empty() || edit.id.trim().is_empty() {
            return Err(fail(code::INVALID_PARAMS, "an edit needs the message and its new words"));
        }
        let to = Recipient::of(&edit.to, edit.conversation.as_ref())?;
        self.stable_simple(&config, &to, Simple::Edit { id: edit.id.trim().to_owned(), text: edit.text }).await.map(|_| json!({}))
    }

    async fn delete(&self, delete: Delete) -> Result<Value, Fail> {
        let config = self.config();
        if config.mode == Mode::Beta {
            return Err(fail(code::NOT_SUPPORTED, format!("unsending a message is not on Photon Beta 2.0 yet: {BETA_LIMIT}")));
        }
        if delete.id.trim().is_empty() {
            return Err(fail(code::INVALID_PARAMS, "a delete that names no message"));
        }
        let to = Recipient::of(&delete.to, delete.conversation.as_ref())?;
        self.stable_simple(&config, &to, Simple::Unsend { id: delete.id.trim().to_owned() }).await.map(|_| json!({}))
    }
}

/// Health from what is known, with no call to Photon: the plan, whether a
/// line must be named, and the event stream.
fn local_health(memory: &Memory, config: &Config) -> Value {
    let tier = memory.tier(config);
    if memory.lines.several() && config.line.is_none() {
        return health_of("degraded", Some(format!("{}; until then only conversations that came in on a line are answered", many_lines())), Some(tier));
    }
    if let Some(trouble) = &memory.stream_trouble {
        // Plain words for the member; what failed (a status, Photon's own
        // words) in `detail`.
        let mut health = health_of("degraded", Some(format!("{}'s event stream keeps failing: new messages may arrive late", config.mode.label())), Some(tier));
        health["detail"] = json!(trouble);
        return health;
    }
    health_of("ok", None, Some(tier))
}

/// The auth and setting names a refused key implicates.
const KEY_AND_PROJECT: &[&str] = &["api_key", "project_id"];

/// What is wrong, as `health` says it: its state, plain words, the kind of
/// trouble, the fields it is with, Photon's own words, and when to try
/// again.
#[derive(Debug)]
struct Trouble {
    state: HealthState,
    reason: String,
    kind: &'static str,
    invalid: &'static [&'static str],
    detail: Option<String>,
    retry_after_ms: Option<u64>,
}

impl Trouble {
    fn new(state: HealthState, reason: impl Into<String>, kind: &'static str, invalid: &'static [&'static str]) -> Trouble {
        Trouble { state, reason: reason.into(), kind, invalid, detail: None, retry_after_ms: None }
    }

    fn detail(mut self, detail: impl Into<String>) -> Trouble {
        let detail: String = detail.into().chars().take(REASON_MOST * 2).collect();
        self.detail = Some(detail).filter(|detail| !detail.trim().is_empty());
        self
    }

    fn retry(mut self, ms: Option<u64>) -> Trouble {
        self.retry_after_ms = ms;
        self
    }

    fn value(self) -> Value {
        let health = Health {
            state: self.state,
            reason: Some(self.reason.chars().take(REASON_MOST).collect()),
            error_kind: Some(self.kind.to_owned()),
            invalid: self.invalid.iter().map(|name| (*name).to_owned()).collect(),
            detail: self.detail,
            retry_after_ms: self.retry_after_ms,
            ..Health::default()
        };
        serde_json::to_value(health).unwrap_or_default()
    }
}

/// Why Spectrum's tokens were refused, as `health` says it.
fn stable_trouble(failed: Fail, config: &Config) -> Trouble {
    match failed.code {
        code::AUTH_FAILED => Trouble::new(HealthState::NeedsSetup, "Photon refused the project ID and secret", "auth_failed", KEY_AND_PROJECT).detail(failed.message),
        code::RATE_LIMITED => {
            let retry = failed.data.as_ref().and_then(|data| data.get("retry_after_ms")).and_then(Value::as_u64);
            Trouble::new(HealthState::Failing, "Photon asked to slow down: try again shortly", "rate_limited", &[]).detail(failed.message).retry(retry)
        }
        _ if failed.data.as_ref().is_some_and(|data| data["unreachable"] == true) => Trouble::new(HealthState::Failing, "Photon could not be reached", "unreachable", &[]).detail(failed.message),
        _ if failed.data.as_ref().is_some_and(|data| data["status"] == 404) => {
            Trouble::new(HealthState::NeedsSetup, format!("Photon has no project {} for this secret", config.project), "invalid_settings", &["project_id"]).detail(failed.message)
        }
        _ => Trouble::new(HealthState::Failing, "Photon could not hand out the line's tokens", "provider_error", &[]).detail(failed.message),
    }
}

/// The line the channel is on, as an address: the one `from_number`
/// names, else the line a conversation came in on, else the project's one
/// dedicated line. None on a shared line, or among several none named.
fn own_line(lines: &Lines, config: &Config, came_on: Option<&str>) -> Option<String> {
    if let Some(line) = &config.line {
        return Some(line.clone());
    }
    let dedicated: Vec<&Line> = lines.dedicated.iter().flatten().filter(|line| !line.phone.is_empty()).collect();
    if let Some(on) = came_on {
        if let Some(line) = dedicated.iter().find(|line| line.id == on) {
            return Some(line.phone.clone());
        }
    }
    match dedicated.as_slice() {
        [only] => Some(only.phone.clone()),
        _ => None,
    }
}

/// `from_number` names a line the project does not have: the sends would
/// all be refused.
fn line_trouble(lines: &Lines, config: &Config) -> Option<Trouble> {
    let line = config.line.as_ref().filter(|line| !line.contains('@'))?;
    if lines.shared != Some(false) {
        return None;
    }
    let phones: Vec<&str> = lines.dedicated.iter().flatten().map(|line| line.phone.as_str()).filter(|phone| !phone.is_empty()).collect();
    if phones.is_empty() || phones.contains(&line.as_str()) {
        return None;
    }
    Some(Trouble::new(HealthState::NeedsSetup, format!("{line} is not one of this project's dedicated Photon lines: pick one of them as the line it sends from"), "invalid_settings", &["from_number"]))
}

/// The account beside a health: its lines (each once), what it is called,
/// and its own line where there is one.
fn account_of_lines(health: &mut Value, lines: &Lines, config: &Config) {
    let mut listed: Vec<AccountLine> = Vec::new();
    for line in lines.dedicated.iter().flatten() {
        if line.phone.is_empty() || listed.iter().any(|seen| seen.address == line.phone) {
            continue;
        }
        listed.push(AccountLine { address: line.phone.clone(), kind: Address::Phone, label: line.label.clone(), shared: false, status: Some(line_status(line.status.as_deref())) });
    }
    if !listed.is_empty() {
        health["lines"] = serde_json::to_value(&listed).unwrap_or_default();
    }
    let label = match lines.shared {
        Some(true) => format!("{} (shared line)", config.mode.label()),
        _ => config.mode.label().to_owned(),
    };
    health["account_label"] = json!(label);
    if let Some(own) = own_line(lines, config, None) {
        health["own_address"] = serde_json::to_value(target_of(&own)).unwrap_or_default();
    }
}

fn health_of(state: &str, reason: Option<String>, tier: Option<PluginTier>) -> Value {
    let mut health = json!({ "state": state });
    if let Some(reason) = reason {
        health["reason"] = json!(reason);
    }
    if let Some(tier) = tier {
        health["tier"] = json!(tier);
    }
    health
}

/// A file Photon holds, as this plugin names it to the host.
#[derive(Debug, PartialEq, Eq)]
enum MediaRef {
    Beta(String),
    Stable { instance: String, guid: String },
}

impl MediaRef {
    fn parse(text: &str) -> Result<MediaRef, Fail> {
        let text = text.trim();
        if let Some(id) = text.strip_prefix("photon:beta:") {
            if path_safe(id) {
                return Ok(MediaRef::Beta(id.to_owned()));
            }
        }
        if let Some(rest) = text.strip_prefix("photon:stable:") {
            if let Some((instance, guid)) = rest.split_once(':') {
                if !instance.is_empty() && !guid.is_empty() {
                    return Ok(MediaRef::Stable { instance: instance.to_owned(), guid: guid.to_owned() });
                }
            }
        }
        Err(fail(code::INVALID_PARAMS, "not a file this plugin named"))
    }

    fn to_ref(&self) -> String {
        match self {
            MediaRef::Beta(id) => format!("photon:beta:{id}"),
            MediaRef::Stable { instance, guid } => format!("photon:stable:{instance}:{guid}"),
        }
    }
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
            return Err(fail(code::INVALID_PARAMS, format!("a file over Photon's {MEDIA_MOST} bytes")));
        }
        let bytes = pill_plugin::base64_decode(data).map_err(invalid)?;
        let name = named(&format!("file.{}", extension_of_mime(part.mime.as_deref()).unwrap_or("bin")));
        let mime = mime_for(&name);
        return Ok(Media::Data { bytes, name, mime });
    }
    if part.url.as_deref().is_some_and(|url| !url.is_empty()) {
        return Err(fail(code::NOT_SUPPORTED, "Photon takes files uploaded, not by address: give the file's path or data"));
    }
    Err(fail(code::INVALID_PARAMS, "a file with nothing to send: no path or data"))
}

// --- Photon Beta 2.0 ------------------------------------------------------------

/// How one opening of a stream ended.
#[derive(Debug)]
enum Ended {
    /// It was open, then closed, broke or went quiet; how many events came.
    Dropped { events: usize, why: String },
    /// Photon would not open it; `auth` when it refused the key.
    Refused { why: String, auth: bool },
    /// It never got as far as an answer.
    Failed(String),
}

/// An idempotency key as Photon takes it (`[\x21-\x7e]{1,255}`): the
/// host's own when it fits, else its digest.
fn idem_key(key: &str) -> String {
    if !key.is_empty() && key.len() <= 200 && key.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
        key.to_owned()
    } else {
        format!("pill-{}", &digest(key)[..48])
    }
}

/// One JSON request to Photon Beta, under `/v1/projects/{id}`.
async fn beta_api(config: &Config, method: &str, path: &str, body: Option<Value>, idem: Option<&str>) -> Result<(u16, HeaderMap, Value), Net> {
    let url = format!("{}/v1/projects/{}{path}", config.base, config.project);
    let bearer = format!("Bearer {}", config.key);
    let mut headers: Vec<(&str, &str)> = vec![("authorization", &bearer), ("photon-version", PHOTON_VERSION), ("accept", "application/json")];
    if let Some(key) = idem {
        headers.push(("idempotency-key", key));
    }
    let (body, length) = match body {
        Some(body) => {
            headers.push(("content-type", "application/json"));
            let bytes = Bytes::from(body.to_string());
            let length = bytes.len() as u64;
            (full(bytes), Some(length))
        }
        None => (empty(), None),
    };
    let response = request(method, &url, &headers, body, length, config.wait).await?;
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let said = read_json(response.into_body(), config.wait).await?;
    Ok((status, headers, said))
}

/// A problem document's words: its code and what it says.
fn problem_words(said: &Value) -> String {
    let detail = ["detail", "title", "message", "error"].iter().find_map(|key| text_of(said, key)).unwrap_or_else(|| if said.is_null() { String::new() } else { said.to_string() });
    let text = match text_of(said, "code") {
        Some(code) if !detail.contains(&code) => format!("{code}: {detail}"),
        _ => detail,
    };
    text.chars().take(240).collect()
}

/// `Retry-After` in milliseconds: seconds, or an HTTP date.
fn retry_after(headers: &HeaderMap) -> Option<u64> {
    let value = headers.get("retry-after")?.to_str().ok()?.trim();
    if let Ok(seconds) = value.parse::<f64>() {
        return Some((seconds.max(0.0) * 1000.0) as u64);
    }
    http_date(value).map(|at| u64::try_from(at - now_ms()).unwrap_or(0))
}

/// Why Photon Beta's answer is a refusal, in plan-aware words; none when it
/// took it.
fn beta_refusal(status: u16, headers: &HeaderMap, said: &Value) -> Option<Fail> {
    if (200..300).contains(&status) {
        return None;
    }
    let code_said = text_of(said, "code").unwrap_or_default();
    let words = problem_words(said);
    Some(match (status, code_said.as_str()) {
        (401, _) => fail(code::AUTH_FAILED, format!("Photon refused the API key ({words})")),
        (429, _) => Fail { code: code::RATE_LIMITED, message: format!("Photon's rate limit ({words})"), data: retry_after(headers).map(|ms| json!({ "retry_after_ms": ms })) },
        (_, "SHARED_LINE_GROUP_UNSUPPORTED") => fail(code::REFUSED, "Group messaging requires a Photon Business plan with a dedicated line; a shared line carries 1:1 conversations only"),
        (_, "SHARED_LINE_NOT_ASSIGNED") => fail(code::REFUSED, "this person is not assigned to the project's shared Photon line: add their number on Photon's iMessage page, and they text the line first"),
        (_, "SHARED_LINE_INBOUND_REQUIRED") => fail(code::REFUSED, "on a shared Photon line the person must text your agent first; a dedicated line (Business) may message first"),
        (_, "SPACE_REQUIRES_OWNED_AGENT") => fail(code::REFUSED, "Photon needs one of this project's own lines in the conversation"),
        (402, _) | (_, "BILLING_SUSPENDED") => fail(code::REFUSED, format!("Photon suspended this project's billing; settle it in Photon's dashboard ({words})")),
        (_, "RESOURCE_MISMATCH") => fail(code::REFUSED, format!("that line or conversation belongs to another Photon project ({words})")),
        (_, "SENDER_NOT_SENDABLE") => fail(code::REFUSED, format!("this Photon line cannot send right now: it may be unassigned, paused or restricted by Apple ({words})")),
        (_, "SPACE_NOT_SENDABLE") => fail(code::REFUSED, format!("Photon cannot send into that conversation right now ({words})")),
        (403, "INSUFFICIENT_SCOPE") => fail(code::AUTH_FAILED, format!("the Photon key lacks a permission it needs (project:read and project:write) ({words})")),
        (403, _) => fail(code::AUTH_FAILED, format!("Photon refused the key for this ({words})")),
        (_, "OPERATION_UNAVAILABLE" | "UNSUPPORTED_CONTENT") => fail(code::NOT_SUPPORTED, format!("Photon does not do this here ({words})")),
        (404, "SPACE_NOT_FOUND" | "USER_NOT_FOUND" | "SENDER_NOT_FOUND") => fail(code::UNREACHABLE, format!("Photon does not know that conversation ({words})")),
        (413, _) | (_, "MESSAGE_TOO_LONG" | "PAYLOAD_TOO_LARGE") => fail(code::REFUSED, format!("Photon refused it as too large ({words})")),
        _ => fail(code::PROVIDER, format!("Photon answered {status} ({words})")),
    })
}

/// The project as Photon Beta sees the key: set up, or why not.
async fn beta_check(config: &Config) -> Result<(), Trouble> {
    let said_as = |status: u16, said: &Value| format!("HTTP {status}: {}", problem_words(said));
    match beta_api(config, "GET", "", None, None).await {
        Ok((200..=299, _, _)) => Ok(()),
        Ok((401, _, said)) => Err(Trouble::new(HealthState::NeedsSetup, "Photon refused the API key for this project", "auth_failed", KEY_AND_PROJECT).detail(said_as(401, &said))),
        Ok((403, _, said)) => Err(Trouble::new(HealthState::NeedsSetup, "the Photon key may not read this project", "auth_failed", KEY_AND_PROJECT).detail(said_as(403, &said))),
        Ok((404, _, said)) => Err(Trouble::new(HealthState::NeedsSetup, format!("Photon has no project {} for this key", config.project), "invalid_settings", &["project_id"]).detail(said_as(404, &said))),
        Ok((429, headers, said)) => Err(Trouble::new(HealthState::Failing, "Photon asked to slow down: try again shortly", "rate_limited", &[]).detail(said_as(429, &said)).retry(retry_after(&headers))),
        Ok((status, _, said)) => Err(Trouble::new(HealthState::Failing, "Photon answered with an error", "provider_error", &[]).detail(said_as(status, &said))),
        Err(net) => Err(Trouble::new(HealthState::Failing, "Photon could not be reached", "unreachable", &[]).detail(net.words())),
    }
}

/// The project's plan and lines, best effort: its iMessage platform (shared
/// or dedicated, and a shared line's seats), its subscriptions and its
/// resources, asked at once. A probe that is refused or missing says
/// nothing and never fails the check.
async fn beta_plan(config: &Config) -> (Option<Plan>, Lines) {
    let probe = |path: &'static str| async move {
        match tokio::time::timeout(PROBE_WAIT, beta_api(config, "GET", path, None, None)).await {
            Ok(Ok((200..=299, _, said))) => Some(said),
            _ => None,
        }
    };
    let (platform, billing) = tokio::join!(probe("/platforms/imessage"), probe("/billing/subscriptions"));
    let mut lines = Lines::default();
    if let Some(platform) = &platform {
        match platform.get("mode").and_then(Value::as_str) {
            Some("shared") => {
                lines.shared = Some(true);
                lines.assignments = platform.get("maxUserAssignments").and_then(Value::as_u64);
            }
            Some("dedicated") => lines.shared = Some(false),
            _ => {}
        }
    }
    let mut plan = None;
    for subscription in billing.as_ref().and_then(|said| said.get("subscriptions")).and_then(Value::as_array).into_iter().flatten() {
        let entitlements: Vec<&Value> = subscription.get("entitlements").and_then(Value::as_array).into_iter().flatten().collect();
        // Only the messaging subscription says the iMessage plan: a voice
        // or analytics plan says nothing of it.
        let imessage = entitlements.iter().any(|entitlement| text_of(entitlement, "featureKey").is_some_and(|key| key.starts_with("imessage")));
        let messaging = text_of(subscription, "category").is_none_or(|category| matches!(category.as_str(), "messaging" | "imessage"));
        if plan.is_none() && (imessage || messaging) {
            plan = text_of(subscription, "planId").and_then(|id| plan_named(&id));
        }
        for entitlement in entitlements {
            if text_of(entitlement, "featureKey").as_deref() == Some("imessage_shared_lines.max_user_assignments") && lines.assignments.is_none() {
                lines.assignments = text_of(entitlement, "value").and_then(|value| value.parse().ok());
            }
        }
    }
    if lines.shared != Some(true) {
        if let Some(dedicated) = beta_lines(config).await {
            if lines.shared == Some(false) || !dedicated.is_empty() {
                lines.dedicated = Some(dedicated);
            }
        }
    }
    (plan, lines)
}

/// The project's dedicated iMessage lines: its active resources with the
/// `imessage` ability (a line's type is `cosmos_line`), every page of them.
/// None when Photon did not list them.
async fn beta_lines(config: &Config) -> Option<Vec<Line>> {
    beta_lines_listed(config).await.ok()
}

/// Why Photon did not list the project's lines: it refused (a 4xx: the
/// plan or the key lists none, as good as none), or it could not now (a
/// timeout, no answer, its limit, a 5xx, or a page it could not read),
/// which says nothing of what lines there are.
#[derive(Debug)]
enum Unlisted {
    Refused,
    NotNow(String),
}

/// [`beta_lines`], saying why Photon did not list them.
async fn beta_lines_listed(config: &Config) -> Result<Vec<Line>, Unlisted> {
    let mut lines = Vec::new();
    let mut token: Option<String> = None;
    for _ in 0..PAGES_MOST {
        let mut path = format!("/platforms/resources?ability=imessage&state=active&pageSize={PAGE}");
        if let Some(token) = &token {
            path.push_str(&format!("&pageToken={}", encoded(token)));
        }
        let said = match tokio::time::timeout(PROBE_WAIT, beta_api(config, "GET", &path, None, None)).await {
            Ok(Ok((200..=299, _, said))) => said,
            Ok(Ok((429, _, _))) => return Err(Unlisted::NotNow("Photon's limit (429)".into())),
            Ok(Ok((400..=499, _, _))) => return Err(Unlisted::Refused),
            Ok(Ok((status, _, said))) => return Err(Unlisted::NotNow(format!("Photon answered {status} ({})", problem_words(&said)))),
            Ok(Err(net)) => return Err(Unlisted::NotNow(net.words().to_owned())),
            Err(_) => return Err(Unlisted::NotNow(format!("no answer within {} s", PROBE_WAIT.as_secs()))),
        };
        let Some(rows) = said.get("resources").and_then(Value::as_array) else {
            return Err(Unlisted::NotNow("its list came back without its resources".into()));
        };
        for row in rows {
            let able = row.get("abilities").and_then(Value::as_array).is_none_or(|abilities| abilities.iter().any(|ability| ability.as_str() == Some("imessage")));
            if !able || text_of(row, "state").is_some_and(|state| state != "active") {
                continue;
            }
            let detail = row.get("detail").unwrap_or(&Value::Null);
            let phone = ["phoneNumber", "phone_number", "e164", "number", "phone"].iter().find_map(|key| text_of(detail, key)).map(|phone| normal_address(&phone)).unwrap_or_default();
            let label = ["name", "label", "displayName"].iter().find_map(|key| text_of(detail, key).or_else(|| text_of(row, key)));
            lines.push(Line { id: text_of(row, "id").unwrap_or_default(), phone, label, status: text_of(row, "state") });
        }
        token = text_of(&said, "nextPageToken");
        if token.is_none() {
            break;
        }
    }
    Ok(lines)
}

/// What a Beta event is: an inbound message, a change to one, a status of
/// ours, or a read receipt. `is_agent` knows our own agents' user ids.
fn beta_event(event: &Value, is_agent: &dyn Fn(&str) -> bool) -> Read {
    let kind = event.get("type").and_then(Value::as_str).unwrap_or_default();
    let object = event.pointer("/data/object").filter(|object| object.is_object());
    match (kind, object) {
        ("message.received", Some(object)) => beta_message(object, is_agent),
        ("message.dispatched" | "message.delivered" | "message.failed", Some(object)) => beta_status(object, kind),
        ("message.updated", Some(object)) => beta_change(object, InboundEvent::Edit, is_agent),
        ("message.deleted", Some(object)) => beta_change(object, InboundEvent::Unsend, is_agent),
        ("space.reads.updated", _) => {
            let read = event.pointer("/data/read").unwrap_or(&Value::Null);
            match (text_of(read, "userId"), text_of(read, "lastReadMessageId")) {
                (Some(user), _) if is_agent(&user) => Read::Nothing("our own read".into()),
                (_, Some(id)) => Read::Status(Status { id, state: DeliveryState::Read, error: None, transport: Some(Transport::Rich) }),
                _ => Read::Nothing("a read of no message".into()),
            }
        }
        _ => Read::Nothing(format!("a {kind} event")),
    }
}

/// Whether a Beta message is from one of our agents.
fn ours(object: &Value, is_agent: &dyn Fn(&str) -> bool) -> bool {
    let sent_by = object.get("sentBy").unwrap_or(&Value::Null);
    text_of(sent_by, "kind").as_deref() == Some("agent") || text_of(sent_by, "id").is_some_and(|id| is_agent(&id))
}

/// A Beta message's conversation, its key, and the space it names.
fn beta_conversation(object: &Value, from: &Target) -> (ConversationIn, String, Option<(Option<String>, Space)>) {
    let space = object.get("space").unwrap_or(&Value::Null);
    let space_id = text_of(space, "id").filter(|id| path_safe(id));
    let group = text_of(space, "kind").as_deref() == Some("group");
    let agent = object.get("receivedBy").and_then(|by| text_of(by, "id"));
    let (conversation, key) = match (&space_id, group) {
        (Some(id), true) => {
            let key = format!("group:{id}");
            (ConversationIn { kind: ConversationKind::Group, key: Some(key.clone()), name: text_of(space, "name"), participants: Vec::new() }, key)
        }
        _ => (ConversationIn { kind: ConversationKind::Direct, key: None, name: None, participants: Vec::new() }, from.address.clone()),
    };
    let seen = match (space_id, agent) {
        (Some(id), Some(sender)) => Some(((!group).then(|| from.address.clone()), Space { id, sender })),
        _ => None,
    };
    (conversation, key, seen)
}

fn beta_message(object: &Value, is_agent: &dyn Fn(&str) -> bool) -> Read {
    if text_of(object, "platform").is_some_and(|platform| platform != "imessage") {
        return Read::Nothing("not an iMessage".into());
    }
    if ours(object, is_agent) {
        return Read::Nothing("our own message".into());
    }
    // A message taken back (unsent) is never a new one.
    if object.get("deletedAt").is_some_and(|at| !at.is_null()) {
        return Read::Nothing("a message that was unsent".into());
    }
    let sent_by = object.get("sentBy").unwrap_or(&Value::Null);
    let Some(handle) = text_of(sent_by, "handle") else { return Read::Nothing("a message from no one".into()) };
    let from = target_of(&handle);
    let at = beta_time(object);
    let (conversation, key, space) = beta_conversation(object, &from);
    let content = object.get("content").unwrap_or(&Value::Null);
    let mut received = Received {
        from,
        parts: Vec::new(),
        at,
        id: text_of(object, "id"),
        thread_hint: (conversation.kind == ConversationKind::Group).then(|| key.clone()),
        conversation: Some(conversation.clone()),
        event: InboundEvent::Message,
        reply_to: text_of(object, "parentMessageId"),
        transport: Some(beta_transport(object)),
        from_name: sent_by.pointer("/metadata/displayName").and_then(Value::as_str).map(|name| name.trim().to_owned()).filter(|name| !name.is_empty()),
        from_handle: None,
        reply_to_text: None,
    };
    match text_of(content, "type").as_deref() {
        Some(kind @ ("typing" | "space.typing.update")) => {
            let field = if kind == "typing" { "active" } else { "typing" };
            let on = content.get(field).and_then(Value::as_bool).unwrap_or(true);
            return Read::Typing(Typing { conversation: Some(conversation), from: received.from, on, at });
        }
        Some("reaction") => {
            // A native reaction is named (`love`), an emoji reaction is one.
            let emoji = text_of(content, "reaction").map(|reaction| if text_of(content, "kind").as_deref() == Some("native") { native_emoji(&reaction) } else { reaction });
            received.event = InboundEvent::Reaction;
            received.parts = vec![Part { emoji, to: received.reply_to.take(), ..Part::of(PartKind::Reaction) }];
        }
        Some("message.read" | "message.delete" | "poll" | "poll.vote" | "profile") => return Read::Nothing("a message that carries nothing to read".into()),
        _ => received.parts = beta_parts(content, at),
    }
    if received.parts.is_empty() {
        return Read::Nothing("a message with nothing in it".into());
    }
    Read::Message { received: Box::new(received), key, space, route: None }
}

/// What a Beta message in came by: rich only where Photon says it is an
/// iMessage. One with no platform may be an SMS, which anyone can send in
/// someone's name.
fn beta_transport(object: &Value) -> Transport {
    if text_of(object, "platform").as_deref() == Some("imessage") { Transport::Rich } else { Transport::Basic }
}

/// When a Beta message was made, in ms.
fn beta_time(object: &Value) -> i64 {
    object.get("createdAt").and_then(time_value).or_else(|| object.pointer("/timestamps/receivedAt").and_then(time_value)).unwrap_or_else(now_ms)
}

/// A Beta message's content as parts: words, and each file by an opaque
/// reference its metadata is read for later.
fn beta_parts(content: &Value, at: i64) -> Vec<Part> {
    let file = |kind: PartKind| {
        text_of(content, "attachmentId").filter(|id| path_safe(id)).map(|id| Part { media_ref: Some(MediaRef::Beta(id).to_ref()), expires_at: Some(at + MEDIA_LIFE_MS), ..Part::of(kind) }).into_iter().collect::<Vec<_>>()
    };
    match text_of(content, "type").as_deref() {
        Some("text") => text_of(content, "text").map(Part::text).into_iter().collect(),
        Some("attachment") => file(PartKind::File),
        Some("voice") => file(PartKind::VoiceNote),
        Some("sticker") => file(PartKind::Image),
        Some("app") => ["fallbackText", "url"].iter().find_map(|key| text_of(content, key)).or_else(|| content.pointer("/layout/title").and_then(Value::as_str).map(str::to_owned)).map(Part::text).into_iter().collect(),
        Some("location.request") => vec![Part::text(text_of(content, "text").unwrap_or_else(|| "(asked for your location)".into()))],
        Some("group") => content.get("parts").and_then(Value::as_array).into_iter().flatten().flat_map(|part| beta_parts(part, at)).collect(),
        _ => Vec::new(),
    }
}

/// Our own Beta send, as Photon tells its fate.
fn beta_status(object: &Value, kind: &str) -> Read {
    if object.pointer("/sentBy/kind").and_then(Value::as_str).is_some_and(|by| by != "agent") {
        return Read::Nothing("a status of someone else's message".into());
    }
    let Some(id) = text_of(object, "id") else { return Read::Nothing("a status of no message".into()) };
    let state = match kind {
        "message.dispatched" => DeliveryState::Sent,
        "message.delivered" => DeliveryState::Delivered,
        _ => DeliveryState::Failed,
    };
    let error = (state == DeliveryState::Failed).then(|| {
        let failure = object.get("failure").unwrap_or(&Value::Null);
        let words = ["message", "detail", "reason"].iter().find_map(|key| text_of(failure, key)).unwrap_or_else(|| "Photon could not deliver it".into());
        match text_of(failure, "code") {
            Some(code) => format!("{words} ({code})"),
            None => words,
        }
    });
    Read::Status(Status { id, state, error, transport: Some(Transport::Rich) })
}

/// A message someone else changed (edited) or took back (deleted).
fn beta_change(object: &Value, event: InboundEvent, is_agent: &dyn Fn(&str) -> bool) -> Read {
    if text_of(object, "platform").is_some_and(|platform| platform != "imessage") {
        return Read::Nothing("not an iMessage".into());
    }
    if ours(object, is_agent) {
        return Read::Nothing("a change to our own message".into());
    }
    let (Some(id), Some(handle)) = (text_of(object, "id"), object.pointer("/sentBy/handle").and_then(Value::as_str)) else {
        return Read::Nothing("a change to no message".into());
    };
    let from = target_of(handle);
    let at = object.get("updatedAt").and_then(time_value).unwrap_or_else(|| beta_time(object));
    let (conversation, key, space) = beta_conversation(object, &from);
    let content = object.get("content").unwrap_or(&Value::Null);
    let mut received = Received::of(from, Vec::new(), at);
    received.conversation = Some(conversation);
    received.event = event;
    received.transport = Some(beta_transport(object));
    if event == InboundEvent::Edit {
        let text = text_of(content, "text").unwrap_or_default();
        received.id = Some(format!("{id}:edit:{}", &digest(&text)[..12]));
        received.parts = vec![Part { to: Some(id), ..Part::text(text) }];
    } else {
        received.id = Some(format!("{id}:unsend"));
    }
    Read::Message { received: Box::new(received), key, space, route: None }
}

/// The WebSocket address of the project's event stream, and the same as
/// HTTP, to connect by.
fn ws_urls(config: &Config) -> (String, String) {
    let http = format!("{}/v1/projects/{}/events/ws?EIO=4&transport=websocket", config.base, config.project);
    let ws = if let Some(rest) = http.strip_prefix("https://") { format!("wss://{rest}") } else { format!("ws://{}", http.trim_start_matches("http://")) };
    (ws, http)
}

impl Plugin {
    async fn beta_check(&self, config: &Config) -> Result<(), Trouble> {
        beta_check(config).await
    }

    /// Photon's Socket.IO stream, kept open: after a drop it is opened
    /// again with a growing, jittered wait, from the first again once a
    /// stream stayed open [`STEADY`], the most for a refused key. A start
    /// with a cursor first reads what came in while it was away.
    async fn beta_loop(self: Arc<Self>, config: Arc<Config>) {
        let last = locked(&self.cursors).cursor.last_at;
        if let Some(last) = last {
            match self.beta_history(&config, last.saturating_sub(OVERLAP_MS)).await {
                Ok(reads) => {
                    for read in reads {
                        if let Some(one) = self.take(read) {
                            self.notify(method::RECEIVED, one);
                        }
                    }
                }
                Err(failed) => log(&format!("what came in while it was away was not read: {}", failed.message)),
            }
        }
        let most = RETRY_MOST.max(config.retry);
        let mut wait = config.retry;
        let mut failures = 0u32;
        loop {
            let opened = Instant::now();
            match self.beta_once(&config).await {
                Ended::Dropped { events, why } => {
                    log(&format!("Photon's event stream ended after {events} events ({why}); opening it again"));
                    if events > 0 || opened.elapsed() >= STEADY {
                        wait = config.retry;
                        failures = 0;
                    } else {
                        failures += 1;
                        self.failing(failures, &why);
                    }
                }
                Ended::Refused { why, auth } => {
                    log(&format!("Photon refused its event stream: {why}"));
                    self.set_trouble(Some(why));
                    if auth {
                        wait = most;
                    }
                }
                Ended::Failed(why) => {
                    log(&format!("Photon's event stream did not open: {why}"));
                    failures += 1;
                    self.failing(failures, &why);
                }
            }
            tokio::time::sleep(jittered(wait)).await;
            wait = (wait * 2).min(most);
        }
    }

    /// One opening of the stream: Engine.IO's open, Socket.IO's connect,
    /// `subscribe` from the cursor, then deliveries until it ends.
    async fn beta_once(&self, config: &Config) -> Ended {
        use tungstenite::client::IntoClientRequest;
        let (ws_url, http_url) = ws_urls(config);
        let mut request = match ws_url.as_str().into_client_request() {
            Ok(request) => request,
            Err(err) => return Ended::Failed(err.to_string()),
        };
        match tungstenite::http::HeaderValue::from_str(&format!("Bearer {}", config.key)) {
            Ok(value) => {
                request.headers_mut().insert("authorization", value);
            }
            Err(_) => return Ended::Refused { why: "the API key is not one a header carries".into(), auth: true },
        }
        let target = match parse(&http_url) {
            Ok(target) => target,
            Err(why) => return Ended::Failed(why),
        };
        let io = match connect(&target, config.wait, true).await {
            Ok((io, _)) => io,
            Err(why) => return Ended::Failed(why),
        };
        let mut ws = match Ws::client(io, request, config.wait).await {
            Ok(ws) => ws,
            Err(WsFail::Status(status)) => return Ended::Refused { why: format!("Photon answered {status} to the stream's handshake"), auth: matches!(status, 401 | 403) },
            Err(WsFail::Other(why)) => return Ended::Failed(why),
        };
        let mut events = 0usize;
        let dropped = |events: usize, why: String| Ended::Dropped { events, why };
        // Engine.IO's open packet, with its timing.
        let opened = match ws.read(config.wait).await {
            Ok(Some(text)) => text,
            Ok(None) => return dropped(0, "Photon closed it before it opened".into()),
            Err(why) => return Ended::Failed(why),
        };
        let Packet::Open(info) = packet(&opened) else { return Ended::Failed("Photon's stream did not open as Engine.IO does".into()) };
        let ms = |key: &str, or: Duration| info.get(key).and_then(Value::as_u64).map_or(or, Duration::from_millis);
        let alive = ms("pingInterval", PING_INTERVAL) + ms("pingTimeout", PING_TIMEOUT);
        if let Err(why) = ws.send("40").await {
            return dropped(0, why);
        }
        let start = locked(&self.cursors).cursor.beta;
        let mut subscribed = false;
        let asked = Instant::now();
        loop {
            let wait = if subscribed { alive } else { SUBSCRIBE_WAIT.saturating_sub(asked.elapsed()).max(Duration::from_millis(1)) };
            let text = match ws.read(wait).await {
                Ok(Some(text)) => text,
                Ok(None) => return dropped(events, "Photon closed it".into()),
                Err(why) if !subscribed => return dropped(events, format!("no subscription in {} s ({why})", SUBSCRIBE_WAIT.as_secs())),
                Err(why) => return dropped(events, why),
            };
            match packet(&text) {
                Packet::Ping => {
                    if let Err(why) = ws.send("3").await {
                        return dropped(events, why);
                    }
                }
                Packet::Close | Packet::Disconnect => return dropped(events, "Photon closed it".into()),
                Packet::ConnectError(said) => return Ended::Refused { why: format!("Photon refused the connection ({})", problem_words(&said)), auth: true },
                Packet::Connect(_) => {
                    let subscribe = json!(["subscribe", { "startSeq": start, "apiVersion": PHOTON_VERSION }]);
                    if let Err(why) = ws.send(&format!("420{subscribe}")).await {
                        return dropped(events, why);
                    }
                }
                Packet::Ack { id: 0, data } => {
                    let ack = data.get(0).unwrap_or(&Value::Null);
                    if ack.get("ok").and_then(Value::as_bool) != Some(true) {
                        let error = ack.get("error").unwrap_or(&Value::Null);
                        let code_said = text_of(error, "code").unwrap_or_default();
                        let why = format!("Photon refused the subscription ({})", problem_words(error));
                        if error.get("retryable").and_then(Value::as_bool) == Some(true) {
                            return dropped(events, why);
                        }
                        return Ended::Refused { why, auth: !code_said.contains("api_version") };
                    }
                    subscribed = true;
                    self.set_trouble(None);
                    let initial = ack.get("startSeq").and_then(Value::as_u64);
                    let mut cursors = locked(&self.cursors);
                    let held = cursors.cursor.beta;
                    match initial {
                        // Never replaces a saved cursor with a higher one.
                        Some(initial) if held == 0 && initial > 0 => {
                            cursors.cursor.beta = initial;
                            cursors.save();
                        }
                        // Photon's log is behind the cursor (it was rebuilt):
                        // the cursor follows it, or every new event would be
                        // taken for one handled already.
                        Some(initial) if initial < held => {
                            log(&format!("Photon's event log starts at {initial}, before this cursor ({held}); the cursor follows Photon's"));
                            cursors.cursor.beta = initial;
                            cursors.save();
                        }
                        _ => {}
                    }
                }
                Packet::Event { data, .. } => match data.get(0).and_then(Value::as_str) {
                    Some("delivery") => {
                        events += 1;
                        let event = data.get(1).cloned().unwrap_or(Value::Null);
                        let seq = data.get(2).and_then(|meta| meta.get("seq")).and_then(Value::as_u64);
                        self.on_delivery(config, &event, seq).await;
                    }
                    Some("delivery_error") => {
                        let error = data.get(1).unwrap_or(&Value::Null);
                        log(&format!("Photon's stream said: {}", problem_words(error)));
                        if error.get("fatal").and_then(Value::as_bool) == Some(true) {
                            if error.get("retryable").and_then(Value::as_bool) == Some(false) {
                                return Ended::Refused { why: problem_words(error), auth: false };
                            }
                            return dropped(events, problem_words(error));
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }

    /// One delivery: handled, then its `seq` kept. A seq at or under the
    /// cursor was handled before.
    async fn on_delivery(&self, config: &Config, event: &Value, seq: Option<u64>) {
        if seq.is_some_and(|seq| seq <= locked(&self.cursors).cursor.beta) {
            return;
        }
        let read = {
            let memory = locked(&self.memory);
            beta_event(event, &|id| memory.agents.contains(id))
        };
        let read = enrich(config, read).await;
        if let Some(one) = self.take(read) {
            self.notify(method::RECEIVED, one);
        }
        if let Some(seq) = seq {
            let mut cursors = locked(&self.cursors);
            if seq > cursors.cursor.beta {
                cursors.cursor.beta = seq;
                cursors.cursor.last_at = Some(now_ms());
                cursors.save();
            }
        }
    }

    /// What came in since `from`, oldest first, from Photon's message list.
    async fn beta_history(&self, config: &Config, from: i64) -> Result<Vec<Read>, Fail> {
        let mut reads = Vec::new();
        let mut token: Option<String> = None;
        for _ in 0..PAGES_MOST {
            let mut path = format!("/messages?direction=received&platform=imessage&includeDeleted=false&createdSince={}&orderBy=created_at&order=asc&pageSize={PAGE}", encoded(&iso(from)));
            if let Some(token) = &token {
                path.push_str(&format!("&pageToken={}", encoded(token)));
            }
            let (status, headers, said) = beta_api(config, "GET", &path, None, None).await.map_err(|net| fail(code::PROVIDER, format!("Photon's message list: {}", net.words())))?;
            if let Some(refused) = beta_refusal(status, &headers, &said) {
                return Err(refused);
            }
            let items = said.get("items").and_then(Value::as_array).ok_or_else(|| fail(code::PROVIDER, "Photon's message list came back without its items"))?;
            for item in items {
                let read = {
                    let memory = locked(&self.memory);
                    beta_message(item, &|id| memory.agents.contains(id))
                };
                reads.push(enrich(config, read).await);
            }
            token = text_of(&said, "nextPageToken");
            if token.is_none() {
                return Ok(reads);
            }
        }
        log("the message list ran past 50 pages; the rest is left for the next backfill");
        Ok(reads)
    }

    /// The space a send goes to and the agent that sends in it: one seen
    /// already, one Photon lists with them, or (from a named line) a new one.
    async fn beta_space(&self, config: &Config, to: &Recipient) -> Result<Space, Fail> {
        let refused = |words: String| fail(code::REFUSED, words);
        match to {
            Recipient::Group(id) => {
                if let Some(sender) = locked(&self.memory).senders.get(id).cloned() {
                    return Ok(Space { id: id.clone(), sender });
                }
                match self.beta_line_agent(config).await? {
                    Some(sender) => Ok(Space { id: id.clone(), sender }),
                    None => Err(refused("no line of this project is known in that group yet: it answers a group once a message from it came in, or set from_number".into())),
                }
            }
            Recipient::Direct(peer) => {
                if let Some(space) = locked(&self.memory).spaces.get(peer).cloned() {
                    return Ok(space);
                }
                if let Some(space) = self.beta_find_space(config, peer).await? {
                    locked(&self.memory).space_seen(Some(peer.clone()), space.clone());
                    return Ok(space);
                }
                let agent = self.beta_line_agent(config).await?;
                let several = locked(&self.memory).lines.several();
                let Some(agent) = agent else {
                    return Err(refused(if several { many_lines() } else { format!("{peer} has not messaged this Photon line yet: on a shared line the person texts first (a dedicated line may message first)") }));
                };
                let peer_id = beta_user(config, peer).await?;
                let body = json!({ "platform": "imessage", "participantIds": [agent, peer_id.0] });
                let key = format!("pill-space-{}", &digest(&format!("{agent}|{}", peer_id.0))[..40]);
                let (status, headers, said) = beta_api(config, "POST", "/spaces", Some(body), Some(&key)).await.map_err(|net| fail(code::PROVIDER, format!("Photon could not open the conversation: {}", net.words())))?;
                if let Some(refusal) = beta_refusal(status, &headers, &said) {
                    return Err(refusal);
                }
                let id = text_of(&said, "id").filter(|id| path_safe(id)).ok_or_else(|| fail(code::PROVIDER, "Photon opened the conversation and gave no id"))?;
                let space = Space { id, sender: agent };
                locked(&self.memory).space_seen(Some(peer.clone()), space.clone());
                Ok(space)
            }
        }
    }

    /// A 1:1 with `peer` that Photon already has, and our agent in it.
    async fn beta_find_space(&self, config: &Config, peer: &str) -> Result<Option<Space>, Fail> {
        let path = format!("/spaces?platform=imessage&participantHandle={}&pageSize=20", encoded(peer));
        let (status, headers, said) = beta_api(config, "GET", &path, None, None).await.map_err(|net| fail(code::PROVIDER, format!("Photon's conversations: {}", net.words())))?;
        if let Some(refusal) = beta_refusal(status, &headers, &said) {
            return Err(refusal);
        }
        for space in said.get("items").and_then(Value::as_array).into_iter().flatten() {
            if text_of(space, "kind").is_some_and(|kind| kind != "direct") {
                continue;
            }
            let Some(id) = text_of(space, "id").filter(|id| path_safe(id)) else { continue };
            for user in space.get("participantIds").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter(|user| path_safe(user)) {
                let Ok(Ok((200..=299, _, said))) = tokio::time::timeout(PROBE_WAIT, beta_api(config, "GET", &format!("/users/{user}"), None, None)).await else { continue };
                if text_of(&said, "kind").as_deref() != Some("agent") {
                    continue;
                }
                if config.line.as_deref().is_some_and(|line| text_of(&said, "handle").map(|handle| normal_address(&handle)).as_deref() != Some(line)) {
                    continue;
                }
                return Ok(Some(Space { id, sender: user.to_owned() }));
            }
        }
        Ok(None)
    }

    /// `set_profile_photo` (spec 2, `profile_photo`): the picture the line
    /// shows its contacts, set from the file the host staged, or with no
    /// file cleared. Beta only: a dedicated line's own profile picture,
    /// else the project's agent avatar. A check, Stable, a picture of a
    /// kind Photon does not take, a shared line, a plan without it and
    /// Photon's limit are answered as a skip in words, never tried again.
    async fn set_profile_photo(&self, photo: SetProfilePhoto) -> Result<Value, Fail> {
        let config = self.config();
        let answer = |result: ProfilePhotoResult| Ok(serde_json::to_value(result).unwrap_or_default());
        if config.check_only {
            return answer(ProfilePhotoResult::skipped("only a check: nothing is changed at Photon"));
        }
        if !config.ready() {
            return Err(fail(code::REFUSED, "Photon is not set up: its API key or project ID is missing"));
        }
        if config.mode == Mode::Stable {
            return answer(ProfilePhotoResult::skipped(STABLE_NO_PHOTO));
        }
        let picture = if photo.is_clear() {
            None
        } else {
            match staged_photo(&photo)? {
                Ok(picture) => Some(picture),
                Err(skip) => return answer(skip),
            }
        };
        let result = match self.photo_line(&config).await? {
            Some(line) => line_photo(&config, &line, picture.as_ref()).await?,
            None => agent_photo(&config, picture.as_ref()).await?,
        };
        if let Some(why) = &result.skipped_reason {
            log(&format!("the profile photo was left as it was: {why}"));
        }
        answer(result)
    }

    /// The dedicated line whose picture is set: the one `from_number`
    /// names, else the project's only one. None on a shared line, with no
    /// line Photon lists (it refused to list them), or with several and
    /// none named: the project's agent avatar is set instead. Photon unable
    /// to list them now (a timeout, its limit, a 5xx) is an error: the
    /// agent avatar is never set in the line's place on a guess, and the
    /// host tries again later.
    async fn photo_line(&self, config: &Config) -> Result<Option<String>, Fail> {
        let (shared, known) = {
            let memory = locked(&self.memory);
            (memory.lines.shared, memory.lines.dedicated.clone())
        };
        if shared == Some(true) {
            return Ok(None);
        }
        let dedicated = match known {
            Some(lines) => lines,
            None => match beta_lines_listed(config).await {
                Ok(lines) => {
                    locked(&self.memory).lines.dedicated = Some(lines.clone());
                    lines
                }
                Err(Unlisted::Refused) => return Ok(None),
                Err(Unlisted::NotNow(why)) => return Err(fail(code::PROVIDER, format!("Photon could not list the project's lines, so its picture was left as it was: {why}"))),
            },
        };
        let line = match &config.line {
            Some(phone) => dedicated.iter().find(|line| &line.phone == phone),
            None => match dedicated.as_slice() {
                [only] => Some(only),
                _ => None,
            },
        };
        Ok(line.map(|line| line.id.clone()).filter(|id| path_safe(id)))
    }

    /// The agent user of the line it sends from: the one `from_number`
    /// names, else the project's only dedicated line. None on a shared
    /// line, or with two or more dedicated lines and none named.
    async fn beta_line_agent(&self, config: &Config) -> Result<Option<String>, Fail> {
        let line = match &config.line {
            Some(line) => line.clone(),
            None => {
                let (shared, known) = {
                    let memory = locked(&self.memory);
                    (memory.lines.shared, memory.lines.dedicated.clone())
                };
                if shared == Some(true) {
                    return Ok(None);
                }
                let dedicated = match known {
                    Some(lines) => lines,
                    None => match beta_lines(config).await {
                        Some(lines) => {
                            locked(&self.memory).lines.dedicated = Some(lines.clone());
                            lines
                        }
                        None => return Ok(None),
                    },
                };
                match dedicated.as_slice() {
                    [only] if !only.phone.is_empty() => only.phone.clone(),
                    _ => return Ok(None),
                }
            }
        };
        let line = &line;
        let (id, kind) = beta_user(config, line).await?;
        if kind.as_deref() != Some("agent") {
            return Err(fail(code::REFUSED, format!("from_number {line} is not one of this project's Photon lines")));
        }
        locked(&self.memory).agents.insert(id.clone());
        Ok(Some(id))
    }

    async fn beta_unit(&self, config: &Config, journal: &mut Journal, key: Option<&str>, to: &Recipient, unit: &Unit, reply_to: Option<&str>) -> Result<Posted, Fail> {
        let space = self.beta_space(config, to).await?;
        let entry = key.map(|key| journal.touch(key, &to.key()));
        let content = match unit {
            Unit::Text(text) => json!({ "type": "text", "format": "plain", "text": text }),
            Unit::Media { media, voice } => {
                let id = match entry.as_ref().and_then(|entry| entry.file.clone()) {
                    Some(id) => id,
                    None => {
                        let id = beta_upload(config, media, key.map(|key| idem_key(&format!("{key}:file"))).as_deref()).await?;
                        if let Some(key) = key {
                            if let Some(entry) = journal.entries.get_mut(key) {
                                entry.file = Some(id.clone());
                            }
                        }
                        id
                    }
                };
                json!({ "type": if *voice { "voice" } else { "attachment" }, "attachmentId": id })
            }
            Unit::Reaction { .. } => return Err(fail(code::NOT_SUPPORTED, format!("tapback reactions are not on Photon Beta 2.0 yet: {BETA_LIMIT}"))),
        };
        journal.save();
        let refused = |journal: &mut Journal, failed: Fail| {
            // Nothing went: the next try need not wait for a copy.
            if let Some(key) = key {
                if journal.entries.get(key).is_some_and(|entry| entry.file.is_none()) {
                    journal.entries.remove(key);
                    journal.save();
                }
            }
            Err(failed)
        };
        let mut threaded = reply_to;
        loop {
            let mut body = json!({ "spaceId": space.id, "senderId": space.sender, "content": content });
            if let Some(reply_to) = threaded {
                body["parentMessageId"] = json!(reply_to);
            }
            // The unthreaded copy is another request, so another key.
            let idem = key.map(|key| if threaded.is_none() && reply_to.is_some() { idem_key(&format!("{key}:unthreaded")) } else { idem_key(key) });
            let answered = beta_api(config, "POST", "/messages", Some(body), idem.as_deref()).await;
            return match answered {
                Err(Net::NotSent(why)) => refused(journal, fail(code::PROVIDER, format!("Photon could not be reached: {why}"))),
                Err(Net::Uncertain(why)) => Ok(Posted::Uncertain(why)),
                Ok((status, _, said)) if status >= 500 || text_of(&said, "code").as_deref() == Some("IDEMPOTENCY_REQUEST_IN_PROGRESS") => Ok(Posted::Uncertain(format!("Photon answered {status} ({})", problem_words(&said)))),
                Ok((404, _, said)) if threaded.is_some() && text_of(&said, "code").as_deref() == Some("MESSAGE_NOT_FOUND") => {
                    // The message it answers is gone: the words still go,
                    // only not threaded onto it.
                    log("the message a reply answers is not Photon's any more; sending it unthreaded");
                    threaded = None;
                    continue;
                }
                Ok((status, headers, said)) => match beta_refusal(status, &headers, &said) {
                    Some(failed) => {
                        if text_of(&said, "code").as_deref() == Some("SPACE_NOT_FOUND") {
                            locked(&self.memory).forget_space(&space.id);
                        }
                        refused(journal, failed)
                    }
                    None => match text_of(&said, "id") {
                        Some(id) => Ok(Posted::Id(id)),
                        None => Ok(Posted::Uncertain("Photon took it and gave no message id".into())),
                    },
                },
            };
        }
    }

    async fn beta_typing(&self, config: &Config, to: &Recipient) -> Result<Value, Fail> {
        let space = self.beta_space(config, to).await?;
        let body = json!({ "spaceId": space.id, "senderId": space.sender, "content": { "type": "typing", "active": true } });
        let (status, headers, said) = beta_api(config, "POST", "/messages", Some(body), None).await.map_err(|net| fail(code::PROVIDER, net.words()))?;
        match beta_refusal(status, &headers, &said) {
            Some(failed) => Err(failed),
            None => Ok(json!({ "id": "", "state": "accepted" })),
        }
    }

    async fn beta_read(&self, config: &Config, to: &Recipient) -> Result<Value, Fail> {
        let space = self.beta_space(config, to).await?;
        let path = format!("/spaces/{}/read?actorId={}", space.id, encoded(&space.sender));
        let (status, headers, said) = beta_api(config, "POST", &path, None, None).await.map_err(|net| fail(code::PROVIDER, net.words()))?;
        match beta_refusal(status, &headers, &said) {
            Some(failed) => Err(failed),
            None => Ok(json!({ "id": "", "state": "accepted" })),
        }
    }
}

/// A Photon user by handle, made if Photon has none yet: its id and kind.
async fn beta_user(config: &Config, handle: &str) -> Result<(String, Option<String>), Fail> {
    let (status, headers, said) = beta_api(config, "POST", "/users", Some(json!({ "handle": handle, "platform": "imessage" })), None).await.map_err(|net| fail(code::PROVIDER, format!("Photon's users: {}", net.words())))?;
    if let Some(refusal) = beta_refusal(status, &headers, &said) {
        return Err(refusal);
    }
    let id = text_of(&said, "id").filter(|id| path_safe(id)).ok_or_else(|| fail(code::PROVIDER, "Photon gave the user no id"))?;
    Ok((id, text_of(&said, "kind")))
}

/// The files a read names, described: Beta's messages name a file by id
/// only, so its type, name and size are read from its metadata, briefly.
async fn enrich(config: &Config, read: Read) -> Read {
    let Read::Message { mut received, key, space, route } = read else { return read };
    for part in &mut received.parts {
        let Some(Ok(MediaRef::Beta(id))) = part.media_ref.as_deref().map(MediaRef::parse) else { continue };
        if part.mime.is_some() {
            continue;
        }
        if let Ok(Ok((200..=299, _, said))) = tokio::time::timeout(PROBE_WAIT, beta_api(config, "GET", &format!("/attachments/{id}"), None, None)).await {
            part.mime = text_of(&said, "contentType").map(|mime| mime.to_ascii_lowercase());
            part.name = text_of(&said, "filename");
            part.size = said.get("sizeBytes").and_then(Value::as_u64);
            if part.kind == PartKind::File {
                part.kind = kind_of(part.mime.as_deref(), part.name.as_deref().unwrap_or_default());
            }
        }
    }
    Read::Message { received, key, space, route }
}

/// Uploads a file to Photon Beta (`multipart/related`: its metadata as
/// JSON, then its bytes, streamed from disk); its attachment id.
async fn beta_upload(config: &Config, media: &Media, idem: Option<&str>) -> Result<String, Fail> {
    let (length, source) = media.open()?;
    if length == 0 {
        return Err(fail(code::INVALID_PARAMS, format!("{} is empty", media.name())));
    }
    let boundary = format!("pill-{}", &digest(&format!("{}:{}:{}", now_ms(), std::process::id(), media.name()))[..32]);
    let meta = json!({ "contentType": media.mime(), "sizeBytes": length, "filename": filename(media.name()) });
    let head = Bytes::from(format!("--{boundary}\r\nContent-Type: application/json\r\n\r\n{meta}\r\n--{boundary}\r\nContent-Type: {}\r\n\r\n", media.mime()));
    let tail = Bytes::from(format!("\r\n--{boundary}--\r\n"));
    let body = FileBody { head: Some(head), source: Some(source), left: length, tail: Some(tail), buf: vec![0; 64 << 10] };
    let total = body.size_hint().exact().unwrap_or_default();
    let content_type = format!("multipart/related; boundary={boundary}");
    let bearer = format!("Bearer {}", config.key);
    let mut headers: Vec<(&str, &str)> = vec![("authorization", &bearer), ("photon-version", PHOTON_VERSION), ("content-type", &content_type), ("accept", "application/json")];
    if let Some(key) = idem {
        headers.push(("idempotency-key", key));
    }
    let url = format!("{}/v1/projects/{}/attachments", config.base, config.project);
    let wait = config.wait + Duration::from_secs(length >> 20);
    let answer = async {
        let response = request("POST", &url, &headers, body.boxed(), Some(total), wait).await?;
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let said = read_json(response.into_body(), config.wait).await?;
        Ok::<_, Net>((status, headers, said))
    };
    let (status, headers, said) = answer.await.map_err(|net| fail(code::PROVIDER, format!("the file could not be uploaded to Photon: {}", net.words())))?;
    if let Some(refusal) = beta_refusal(status, &headers, &said) {
        return Err(refusal);
    }
    text_of(&said, "id").filter(|id| path_safe(id)).ok_or_else(|| fail(code::PROVIDER, "Photon took the file and gave no attachment id"))
}

// --- the profile photo ---------------------------------------------------------------

/// A profile picture the host staged, read.
#[derive(Debug)]
struct Photo {
    bytes: Vec<u8>,
    mime: &'static str,
    name: String,
    /// Its SHA-256, in hex.
    sha: String,
}

/// The kinds of picture Photon takes for a profile, by their usual name.
fn photo_mime(mime: &str) -> Option<&'static str> {
    match mime.split(';').next().unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" | "image/pjpeg" => Some("image/jpeg"),
        "image/png" => Some("image/png"),
        "image/webp" => Some("image/webp"),
        _ => None,
    }
}

/// The picture the host staged: a plain file (never a link), of a kind
/// Photon takes, at most [`PHOTO_MOST`]. A kind it does not take, or one
/// too large, is a skip; a file that cannot be read, a failure.
fn staged_photo(photo: &SetProfilePhoto) -> Result<Result<Photo, ProfilePhotoResult>, Fail> {
    let path = Path::new(photo.path.as_deref().unwrap_or_default().trim());
    let named = photo.media_type.as_deref().map(str::trim).filter(|mime| !mime.is_empty()).map(str::to_owned).or_else(|| mime_of_name(&path.to_string_lossy()).map(str::to_owned));
    let Some(mime) = named.as_deref().and_then(photo_mime) else {
        return Ok(Err(ProfilePhotoResult::skipped(format!("Photon takes a JPEG, PNG or WebP profile picture, not {}", named.as_deref().unwrap_or("a file of no known kind")))));
    };
    let mut file = open_read(path).map_err(|why| fail(code::INVALID_PARAMS, why))?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(&mut file, PHOTO_MOST + 1), &mut bytes).map_err(|err| fail(code::INVALID_PARAMS, format!("{}: {err}", path.display())))?;
    if bytes.is_empty() {
        return Err(fail(code::INVALID_PARAMS, format!("{} is empty", path.display())));
    }
    if bytes.len() as u64 > PHOTO_MOST {
        return Ok(Err(ProfilePhotoResult::skipped(format!("the picture is over the {} MiB sent to Photon", PHOTO_MOST >> 20))));
    }
    let name = filename(&path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default());
    let sha = pill_plugin::hex(&sha2::Sha256::digest(&bytes));
    Ok(Ok(Photo { bytes, mime, name, sha }))
}

fn unreached(net: Net) -> Fail {
    fail(code::PROVIDER, format!("Photon could not be reached for the profile picture: {}", net.words()))
}

/// What Photon's answer to a profile picture call comes to: none when it
/// took it; a skip in words for a refusal of the plan or the line
/// (`conflict` says what a `409` means), or for its limit; a failure
/// otherwise. Nothing here is tried again.
fn photo_answer(status: u16, headers: &HeaderMap, said: &Value, conflict: &str) -> Result<Option<ProfilePhotoResult>, Fail> {
    if (200..300).contains(&status) {
        return Ok(None);
    }
    let words = problem_words(said);
    match status {
        401 => Err(fail(code::AUTH_FAILED, format!("Photon refused the API key ({words})"))),
        402 | 403 => Ok(Some(ProfilePhotoResult::skipped(format!("Photon does not let this project or its plan change the picture ({words})")))),
        409 => Ok(Some(ProfilePhotoResult::skipped(format!("{conflict} ({words})")))),
        429 | 503 => Ok(Some(ProfilePhotoResult::skipped(format!("Photon asked to slow down: the picture is sent again when it next changes ({words})")))),
        _ => Err(beta_refusal(status, headers, said).unwrap_or_else(|| fail(code::PROVIDER, format!("Photon answered {status} ({words})")))),
    }
}

/// The idempotency key of a profile picture's `PUT`: the picture's hash,
/// where it goes, and its upload, so a retry of the same one is taken once
/// and a later upload of the same picture is new.
fn photo_key(place: &str, picture: &Photo, upload: &str) -> String {
    idem_key(&format!("pill-photo-{place}-{}-{upload}", &picture.sha[..32]))
}

/// A dedicated line's own profile picture: its `version` read first (a
/// shared line answers `409`), then set from a new upload, or cleared.
async fn line_photo(config: &Config, line: &str, picture: Option<&Photo>) -> Result<ProfilePhotoResult, Fail> {
    let base = format!("/imessage/lines/{line}");
    let (status, headers, said) = beta_api(config, "GET", &format!("{base}/profile"), None, None).await.map_err(unreached)?;
    let shared = "this is a shared Photon line, whose picture is Photon's own: a dedicated line (Business) can show the assistant's";
    if let Some(skip) = photo_answer(status, &headers, &said, shared)? {
        return Ok(skip);
    }
    let Some(picture) = picture else {
        return photo_clear(config, &format!("{base}/profile-picture")).await;
    };
    let version = said.get("version").or_else(|| said.pointer("/profile/version")).filter(|version| !version.is_null()).cloned().ok_or_else(|| fail(code::PROVIDER, "Photon gave the line's profile no version"))?;
    let upload = match photo_upload(config, &format!("{base}/profile-picture/uploads"), picture).await? {
        Ok(upload) => upload,
        Err(skip) => return Ok(skip),
    };
    let key = photo_key("line", picture, &upload);
    let body = json!({ "expectedVersion": version, "uploadId": upload });
    let (status, headers, said) = beta_api(config, "PUT", &format!("{base}/profile-picture"), Some(body), Some(&key)).await.map_err(unreached)?;
    let changed = "the line's profile changed meanwhile: the picture is sent again when it next changes";
    Ok(photo_answer(status, &headers, &said, changed)?.unwrap_or_else(ProfilePhotoResult::applied))
}

/// The project's agent avatar, for a project with no dedicated line to
/// name: set from a new upload, or cleared.
async fn agent_photo(config: &Config, picture: Option<&Photo>) -> Result<ProfilePhotoResult, Fail> {
    let Some(picture) = picture else {
        return photo_clear(config, "/agent-profile/avatar").await;
    };
    let upload = match photo_upload(config, "/agent-profile/avatar/uploads", picture).await? {
        Ok(upload) => upload,
        Err(skip) => return Ok(skip),
    };
    let key = photo_key("agent", picture, &upload);
    let (status, headers, said) = beta_api(config, "PUT", "/agent-profile/avatar", Some(json!({ "uploadId": upload })), Some(&key)).await.map_err(unreached)?;
    Ok(photo_answer(status, &headers, &said, "the agent's profile changed meanwhile: the picture is sent again when it next changes")?.unwrap_or_else(ProfilePhotoResult::applied))
}

/// A picture taken off: `DELETE`, where one that is not there is cleared.
async fn photo_clear(config: &Config, path: &str) -> Result<ProfilePhotoResult, Fail> {
    let (status, headers, said) = beta_api(config, "DELETE", path, None, None).await.map_err(unreached)?;
    if status == 404 {
        return Ok(ProfilePhotoResult::applied());
    }
    Ok(photo_answer(status, &headers, &said, "Photon would not clear the picture now")?.unwrap_or_else(ProfilePhotoResult::applied))
}

/// An upload slot from Photon (`POST {path}`), then the picture posted to
/// its presigned storage address; the upload's id, or a skip.
async fn photo_upload(config: &Config, path: &str, picture: &Photo) -> Result<Result<String, ProfilePhotoResult>, Fail> {
    let asked = json!({ "contentType": picture.mime, "sizeBytes": picture.bytes.len(), "filename": picture.name });
    let (status, headers, said) = beta_api(config, "POST", path, Some(asked), None).await.map_err(unreached)?;
    if let Some(skip) = photo_answer(status, &headers, &said, "Photon would not take a picture upload now")? {
        return Ok(Err(skip));
    }
    let slot = said.get("upload").filter(|upload| upload.is_object()).unwrap_or(&said);
    let id = ["uploadId", "id"]
        .iter()
        .find_map(|key| text_of(slot, key))
        .filter(|id| id.len() <= 200 && id.bytes().all(|byte| byte.is_ascii_graphic()))
        .ok_or_else(|| fail(code::PROVIDER, "Photon gave the picture's upload no id"))?;
    let url = ["uploadUrl", "url"].iter().find_map(|key| text_of(slot, key)).ok_or_else(|| fail(code::PROVIDER, "Photon gave the picture's upload no address"))?;
    let fields = form_fields(slot.get("formFields").or_else(|| slot.get("fields")));
    storage_post(config, &url, &fields, picture).await?;
    Ok(Ok(id))
}

/// A presigned form's fields, in the order Photon gave them: an object,
/// or a list of `{name, value}` or `[name, value]`.
fn form_fields(fields: Option<&Value>) -> Vec<(String, String)> {
    let text = |value: &Value| match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(_) | Value::Bool(_) => Some(value.to_string()),
        _ => None,
    };
    let pairs: Vec<(String, String)> = match fields {
        Some(Value::Object(map)) => map.iter().filter_map(|(name, value)| Some((name.clone(), text(value)?))).collect(),
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(|one| match one {
                Value::Array(pair) if pair.len() == 2 => Some((pair[0].as_str()?.to_owned(), text(&pair[1])?)),
                Value::Object(_) => Some((text_of(one, "name")?, text(one.get("value")?)?)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    // A name that could break the form's headers is left out, as is a
    // `file` the picture itself is.
    pairs.into_iter().filter(|(name, value)| !name.is_empty() && name != "file" && !name.contains(['"', '\r', '\n']) && !value.contains(['\r', '\n'])).collect()
}

/// The picture posted to a presigned storage address as
/// `multipart/form-data`: the form's fields first, the file last, and no
/// Photon key (the address carries its own signature). Only over HTTPS,
/// unless Photon itself is spoken to over plain HTTP (a test's stand-in).
async fn storage_post(config: &Config, url: &str, fields: &[(String, String)], picture: &Photo) -> Result<(), Fail> {
    let target = parse(url).map_err(|why| fail(code::PROVIDER, format!("Photon gave the picture's upload an address that is not one: {why}")))?;
    if !target.https && config.base.starts_with("https://") {
        return Err(fail(code::PROVIDER, "Photon gave the picture's upload an address that is not HTTPS"));
    }
    let boundary = format!("pill-{}", &digest(&format!("{}:{}:{}", now_ms(), std::process::id(), picture.sha))[..32]);
    let mut body = Vec::with_capacity(picture.bytes.len() + 1024);
    for (name, value) in fields {
        body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n", picture.name, picture.mime).as_bytes());
    body.extend_from_slice(&picture.bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let content_type = format!("multipart/form-data; boundary={boundary}");
    let headers: Vec<(&str, &str)> = vec![("content-type", &content_type), ("accept", "*/*")];
    let length = body.len() as u64;
    let wait = config.wait + Duration::from_secs(length >> 20);
    let response = request("POST", url, &headers, full(Bytes::from(body)), Some(length), wait).await.map_err(|net| fail(code::PROVIDER, format!("the picture could not be uploaded: {}", net.words())))?;
    let status = response.status().as_u16();
    let said = read_json(response.into_body(), config.wait).await.unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        let words: String = said.as_str().map_or_else(|| said.to_string(), str::to_owned).chars().filter(|c| !c.is_control()).take(240).collect();
        return Err(fail(code::PROVIDER, format!("the picture's upload store answered {status} ({words})")));
    }
    Ok(())
}

/// A Beta attachment's bytes into the host's file: asked again while
/// Photon says it is not ready, redirects followed (the key only ever to
/// Photon's own address).
async fn beta_download(config: &Config, id: &str, dest: &Path, max_bytes: u64) -> Result<(u64, Option<String>), Fail> {
    let mut url = format!("{}/v1/projects/{}/attachments/{id}/content", config.base, config.project);
    let bearer = format!("Bearer {}", config.key);
    let mut hops = 0;
    let mut tries = 0;
    let response = loop {
        let target = parse(&url).map_err(invalid)?;
        let ours = parse(&config.base).is_ok_and(|base| base.origin() == target.origin());
        if !ours && !target.https {
            return Err(fail(code::INVALID_PARAMS, "only https files are fetched"));
        }
        let keyed = [("authorization", bearer.as_str()), ("photon-version", PHOTON_VERSION)];
        let headers: &[(&str, &str)] = if ours { &keyed } else { &[] };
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
            continue;
        }
        if status == 409 && tries < NOT_READY_TRIES {
            tries += 1;
            let wait = retry_after(response.headers()).unwrap_or(5_000).min(5_000);
            tokio::time::sleep(Duration::from_millis(wait)).await;
            continue;
        }
        if !(200..300).contains(&status) {
            let headers = response.headers().clone();
            let said = read_json(response.into_body(), config.wait).await.unwrap_or(Value::Null);
            return Err(match status {
                404 | 410 => fail(code::PROVIDER, format!("the file is gone ({status})")),
                _ => beta_refusal(status, &headers, &said).unwrap_or_else(|| fail(code::PROVIDER, format!("the file's address answered {status}"))),
            });
        }
        break response;
    };
    let declared = response.headers().get("content-length").and_then(|value| value.to_str().ok()).and_then(|value| value.trim().parse::<u64>().ok());
    if declared.is_some_and(|length| length > max_bytes) {
        return Err(fail(code::REFUSED, format!("the file is {} bytes, over the {max_bytes} allowed", declared.unwrap_or_default())));
    }
    let mime = response.headers().get("content-type").and_then(|value| value.to_str().ok()).and_then(|value| value.split(';').next()).map(|value| value.trim().to_ascii_lowercase()).filter(|value| !value.is_empty());
    let mut file = open_dest(dest).map_err(|why| fail(code::PROVIDER, why))?;
    let mut body = response.into_body();
    let mut size: u64 = 0;
    loop {
        let frame = match tokio::time::timeout(IDLE, body.frame()).await {
            Err(_) => return Err(fail(code::PROVIDER, "the download stalled")),
            Ok(None) => break,
            Ok(Some(Err(err))) => return Err(fail(code::PROVIDER, format!("the download broke off: {err}"))),
            Ok(Some(Ok(frame))) => frame,
        };
        let Ok(data) = frame.into_data() else { continue };
        size += data.len() as u64;
        if size > max_bytes {
            return Err(fail(code::REFUSED, format!("the file is over the {max_bytes} bytes allowed")));
        }
        file.write_all(&data).map_err(|err| fail(code::PROVIDER, format!("{}: {err}", dest.display())))?;
    }
    file.flush().map_err(|err| fail(code::PROVIDER, format!("{}: {err}", dest.display())))?;
    Ok((size, mime))
}

// --- Photon Stable 1.0 (Spectrum) -------------------------------------------------

/// One JSON request to Spectrum, with the project's Basic credentials.
async fn stable_api(config: &Config, method: &str, path: &str) -> Result<(u16, HeaderMap, Value), Net> {
    let url = format!("{}{path}", config.base);
    let basic = format!("Basic {}", pill_plugin::base64_encode(format!("{}:{}", config.project, config.key).as_bytes()));
    let headers = [("authorization", basic.as_str()), ("accept", "application/json")];
    let (body, length) = if method == "POST" { (full(Bytes::from_static(b"{}")), Some(2)) } else { (empty(), None) };
    let headers: Vec<(&str, &str)> = if method == "POST" { headers.iter().copied().chain([("content-type", "application/json")]).collect() } else { headers.to_vec() };
    let response = request(method, &url, &headers, body, length, config.wait).await?;
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let said = read_json(response.into_body(), config.wait).await?;
    Ok((status, headers, said))
}

/// The service and method of a `photon.imessage.v1` call.
const GRPC_PACKAGE: &str = "/photon.imessage.v1.";

/// Why a gRPC-Web call came to nothing.
#[derive(Debug)]
enum GrpcFail {
    /// Surely never sent.
    NotSent(String),
    /// Perhaps taken.
    Uncertain(String),
    /// The service's own status.
    Status(GrpcError),
}

/// A gRPC status with what Photon's service adds in its trailers:
/// `error-code` (`duplicateMessage`, `dailyLimitExceeded`, ...),
/// `x-retryable`, `retry-after` and `error-context-*`.
#[derive(Clone, Debug, Default, PartialEq)]
struct GrpcError {
    status: u32,
    message: String,
    code: Option<String>,
    retryable: Option<bool>,
    retry_after_ms: Option<u64>,
    context: Vec<(String, String)>,
}

impl GrpcError {
    fn new(status: u32, message: impl Into<String>) -> GrpcError {
        GrpcError { status, message: message.into(), ..GrpcError::default() }
    }

    fn is(&self, code: &str) -> bool {
        self.code.as_deref() == Some(code)
    }
}

impl GrpcFail {
    fn status(&self) -> Option<u32> {
        match self {
            GrpcFail::Status(error) => Some(error.status),
            _ => None,
        }
    }
}

/// A message in a gRPC-Web frame: no compression, its length, itself.
fn framed(message: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(message.len() + 5);
    out.push(0);
    out.extend_from_slice(&(message.len() as u32).to_be_bytes());
    out.extend_from_slice(message);
    out
}

/// The status a gRPC-Web trailer frame (or a trailers-only answer's
/// headers) carries, with Photon's own error fields.
fn grpc_status(lines: &str) -> GrpcError {
    let mut error = GrpcError::new(2, "");
    for line in lines.split(['\r', '\n']) {
        let Some((name, value)) = line.split_once(':') else { continue };
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
        match name.as_str() {
            "grpc-status" => error.status = value.parse().unwrap_or(2),
            "grpc-message" => error.message = percent_decoded(value),
            "error-code" => error.code = Some(value.to_owned()).filter(|code| !code.is_empty()),
            "x-retryable" => error.retryable = Some(value.eq_ignore_ascii_case("true")),
            "retry-after" => error.retry_after_ms = value.parse::<f64>().ok().filter(|secs| *secs >= 0.0).map(|secs| (secs * 1000.0) as u64),
            "error-context-retry-after-ms" | "error-context-retryafterms" => {
                if let Ok(ms) = value.parse() {
                    error.retry_after_ms = Some(ms);
                }
            }
            other => {
                if let Some(key) = other.strip_prefix("error-context-") {
                    if error.context.len() < 16 {
                        error.context.push((key.to_owned(), percent_decoded(value)));
                    }
                }
            }
        }
    }
    error
}

/// The same from a trailers-only answer's headers.
fn grpc_status_of(headers: &HeaderMap) -> Option<GrpcError> {
    headers.get("grpc-status")?;
    let lines: String = headers
        .iter()
        .filter(|(name, _)| {
            let name = name.as_str();
            name.starts_with("grpc-") || name.starts_with("error-") || name == "x-retryable" || name == "retry-after"
        })
        .filter_map(|(name, value)| value.to_str().ok().map(|value| format!("{name}: {value}\r\n")))
        .collect();
    Some(grpc_status(&lines))
}

/// A gRPC-Web answer, read a message at a time.
struct GrpcStream {
    body: Incoming,
    buf: Vec<u8>,
    done: bool,
}

impl GrpcStream {
    /// The next message; none once the call ended well.
    async fn next(&mut self, idle: Duration) -> Result<Option<Vec<u8>>, GrpcFail> {
        loop {
            if self.buf.len() >= 5 {
                let length = u32::from_be_bytes([self.buf[1], self.buf[2], self.buf[3], self.buf[4]]) as usize;
                if length > EVENT_MOST {
                    return Err(GrpcFail::Uncertain(format!("a frame longer than {EVENT_MOST} bytes")));
                }
                if self.buf.len() >= 5 + length {
                    let flag = self.buf[0];
                    let payload: Vec<u8> = self.buf[5..5 + length].to_vec();
                    self.buf.drain(..5 + length);
                    if flag & 0x80 != 0 {
                        self.done = true;
                        let error = grpc_status(&String::from_utf8_lossy(&payload));
                        return if error.status == 0 { Ok(None) } else { Err(GrpcFail::Status(error)) };
                    }
                    if flag & 0x01 != 0 {
                        return Err(GrpcFail::Status(GrpcError::new(12, "a compressed frame, which this plugin does not read")));
                    }
                    return Ok(Some(payload));
                }
            }
            if self.done {
                return Ok(None);
            }
            match tokio::time::timeout(idle, self.body.frame()).await {
                Err(_) => return Err(GrpcFail::Uncertain(format!("nothing came for {} s", idle.as_secs_f32()))),
                Ok(None) => {
                    self.done = true;
                    return Err(GrpcFail::Uncertain(if self.buf.is_empty() { "the answer ended without a status".into() } else { "the answer ended mid-frame".into() }));
                }
                Ok(Some(Err(err))) => return Err(GrpcFail::Uncertain(err.to_string())),
                Ok(Some(Ok(frame))) => {
                    if let Ok(data) = frame.into_data() {
                        self.buf.extend_from_slice(&data);
                    }
                }
            }
        }
    }
}

/// Opens a gRPC-Web call over HTTP/1.1 to a line's iMessage service.
async fn grpc_open(route: &Route, rpc: &str, body: ReqBody, length: u64, idem: Option<&str>, wait: Duration) -> Result<GrpcStream, GrpcFail> {
    let url = format!("{}{GRPC_PACKAGE}{rpc}", route.url);
    let bearer = format!("Bearer {}", route.token);
    let mut headers: Vec<(&str, &str)> = vec![("content-type", "application/grpc-web+proto"), ("accept", "application/grpc-web+proto"), ("x-grpc-web", "1"), ("authorization", &bearer)];
    if let Some(key) = idem {
        headers.push(("x-idempotency-key", key));
    }
    let response = request("POST", &url, &headers, body, Some(length), wait).await.map_err(|net| match net {
        Net::NotSent(why) => GrpcFail::NotSent(why),
        Net::Uncertain(why) => GrpcFail::Uncertain(why),
    })?;
    let status = response.status().as_u16();
    // Trailers-only: the status is in the headers.
    if let Some(error) = grpc_status_of(response.headers()) {
        if error.status != 0 {
            return Err(GrpcFail::Status(error));
        }
        return Ok(GrpcStream { body: response.into_body(), buf: Vec::new(), done: true });
    }
    match status {
        200..=299 => Ok(GrpcStream { body: response.into_body(), buf: Vec::new(), done: false }),
        401 => Err(GrpcFail::Status(GrpcError::new(16, "HTTP 401"))),
        403 => Err(GrpcFail::Status(GrpcError::new(7, "HTTP 403"))),
        429 => Err(GrpcFail::Status(GrpcError { retry_after_ms: retry_after(response.headers()), ..GrpcError::new(8, "HTTP 429") })),
        404 | 415 => Err(GrpcFail::Status(GrpcError::new(12, format!("HTTP {status}: the service does not take gRPC-Web here")))),
        500..=599 => Err(GrpcFail::Uncertain(format!("HTTP {status}"))),
        _ => Err(GrpcFail::Status(GrpcError::new(2, format!("HTTP {status}")))),
    }
}

/// One unary call: its answer message (empty for `google.protobuf.Empty`).
async fn grpc_unary(route: &Route, rpc: &str, message: &[u8], idem: Option<&str>, wait: Duration) -> Result<pb::Msg, GrpcFail> {
    let body = framed(message);
    let length = body.len() as u64;
    let mut stream = grpc_open(route, rpc, full(Bytes::from(body)), length, idem, wait).await?;
    let first = stream.next(wait).await?;
    if first.is_some() {
        // The trailer that ends it, whatever comes before.
        while stream.next(wait).await?.is_some() {}
    }
    pb::Msg::decode(&first.unwrap_or_default()).map_err(GrpcFail::Uncertain)
}

/// Photon's limits, by `error-code`, in plain words; the ones that pass
/// on their own soon say so.
fn limit_words(code: &str) -> Option<(&'static str, bool)> {
    Some(match code {
        "dailyLimitExceeded" => ("this Photon line reached its daily sending limit; sending resumes when the day's window resets", false),
        "newContactThrottled" => ("Photon limits how many new people a line may message first each day; try again tomorrow, or wait for them to text first", false),
        "recipientCoolingDown" => ("Photon is pausing messages to this person for a while (cooling down); try again later", false),
        "recipientLimitExceeded" => ("this person has had as many messages from the line as Photon allows for now", false),
        "sendReceiveRatioExceeded" => ("the line has sent far more than it received; Photon holds sends until people reply", false),
        "contentDuplicateExceeded" => ("the same words were sent too many times", false),
        "burstRateExceeded" => ("too many messages too fast", true),
        "uploadRateExceeded" => ("too many uploads too fast", true),
        _ => return None,
    })
}

/// A gRPC status refused, in plan-aware words. A `not found` carries
/// `data.not_found`, so a reply can be sent again unthreaded.
fn grpc_refusal(error: &GrpcError) -> Fail {
    let lower = error.message.to_ascii_lowercase();
    let about_plan = ["plan", "shared", "dedicated", "group", "upgrade", "business", "unsupported", "not supported"].iter().any(|word| lower.contains(word));
    let said = match (&error.code, error.message.is_empty()) {
        (Some(code), true) => code.clone(),
        (Some(code), false) => format!("{code}: {}", error.message),
        (None, true) => format!("gRPC status {}", error.status),
        (None, false) => error.message.clone(),
    };
    let code_said = error.code.as_deref().unwrap_or_default();
    if let Some((words, soon)) = limit_words(code_said) {
        let wait = error.retry_after_ms.or(soon.then_some(5_000));
        return Fail { code: code::RATE_LIMITED, message: format!("Photon's limit: {words}"), data: wait.map(|ms| json!({ "retry_after_ms": ms })) };
    }
    match (error.status, code_said) {
        (_, "recipientLocked") => fail(code::REFUSED, format!("Photon has locked messages to this person ({said})")),
        (_, "tokenExpired" | "tokenBlocked" | "unauthenticated") | (16, _) => fail(code::AUTH_FAILED, format!("Photon refused the line's token ({said})")),
        (_, "unauthorized") => fail(code::AUTH_FAILED, format!("Photon refused it ({said})")),
        (_, "chatNotFound" | "messageNotFound" | "addressNotFound" | "attachmentNotFound") | (5, _) => {
            Fail { code: code::UNREACHABLE, message: format!("Photon does not know that conversation or message ({said})"), data: Some(json!({ "not_found": true })) }
        }
        (_, "operationNotSupported") if about_plan => fail(code::REFUSED, format!("Photon's plan does not allow it ({said})")),
        (_, "operationNotSupported") | (12, _) => fail(code::NOT_SUPPORTED, format!("Photon does not do this here ({said})")),
        (7 | 9, _) if about_plan => fail(code::REFUSED, format!("Photon's plan does not allow it ({said})")),
        (7, _) => fail(code::AUTH_FAILED, format!("Photon refused it ({said})")),
        (8, _) => Fail { code: code::RATE_LIMITED, message: format!("Photon's limit ({said})"), data: Some(json!({ "retry_after_ms": error.retry_after_ms.unwrap_or(5_000) })) },
        (3 | 11, _) | (_, "invalidArgument") => fail(code::INVALID_PARAMS, format!("Photon refused it as invalid ({said})")),
        _ => fail(code::PROVIDER, format!("Photon failed it ({said})")),
    }
}

/// What a Stable call came to, for a send.
enum Outcome {
    Fail(Fail),
    Uncertain(String),
    /// Photon already has this key's message (`duplicateMessage`): the
    /// first try went. Its GUID, when Photon said it.
    Duplicate(Option<String>),
}

impl Outcome {
    /// A failure in words, for calls that are not sends.
    fn into_fail(self, what: &str) -> Fail {
        match self {
            Outcome::Fail(failed) => failed,
            Outcome::Uncertain(why) => fail(code::PROVIDER, format!("{what}: {why}")),
            Outcome::Duplicate(_) => fail(code::PROVIDER, format!("{what}: Photon says it was done before")),
        }
    }
}

/// A request's message, made for the chat GUID it goes to.
type Build = Box<dyn Fn(&str) -> Vec<u8> + std::marker::Send + Sync>;

/// A write that takes only the conversation: typing, read, edit, unsend.
enum Simple {
    Typing,
    Read,
    Edit { id: String, text: String },
    Unsend { id: String },
}

/// A conversation's chat GUID: `any;-;<address>` for a 1:1, `any;+;<id>`
/// for a group.
fn chat_guid(to: &Recipient) -> String {
    match to {
        Recipient::Direct(address) => format!("any;-;{address}"),
        Recipient::Group(id) => format!("any;+;{id}"),
    }
}

/// A chat GUID's kind and identifier: (group, identifier).
fn chat_of(guid: &str) -> Option<(bool, String)> {
    let mut parts = guid.splitn(3, ';');
    let _service = parts.next()?;
    let kind = parts.next()?;
    let id = parts.next()?.trim();
    if id.is_empty() {
        return None;
    }
    match kind {
        "-" => Some((false, id.to_owned())),
        "+" => Some((true, id.to_owned())),
        _ => None,
    }
}

/// A tapback's wire kind and, for any other emoji, the emoji.
fn reaction_kind(emoji: &str) -> (u64, Option<String>) {
    let emoji = emoji.trim();
    match emoji.trim_end_matches('\u{fe0f}').to_ascii_lowercase().as_str() {
        "❤" | "♥" | "love" | "heart" => (0, None),
        "👍" | "like" => (1, None),
        "👎" | "dislike" => (2, None),
        "😂" | "laugh" | "haha" => (3, None),
        "‼" | "!!" | "emphasize" => (4, None),
        "❓" | "?" | "question" => (5, None),
        _ => (6, Some(emoji.to_owned())),
    }
}

/// A native tapback's emoji from its name (`love`, `liked`, ...); any
/// other name as it is.
fn native_emoji(name: &str) -> String {
    match name.trim().to_ascii_lowercase().as_str() {
        "love" | "loved" | "heart" => "❤️".into(),
        "like" | "liked" | "thumbs_up" => "👍".into(),
        "dislike" | "disliked" | "thumbs_down" => "👎".into(),
        "laugh" | "laughed" | "haha" => "😂".into(),
        "emphasize" | "emphasized" | "emphasis" => "‼️".into(),
        "question" | "questioned" => "❓".into(),
        _ => name.trim().to_owned(),
    }
}

/// A tapback's emoji from its wire kind.
fn reaction_emoji(reaction: &pb::Msg) -> Option<String> {
    match reaction.uint(1).unwrap_or(0) {
        0 => Some("❤️".into()),
        1 => Some("👍".into()),
        2 => Some("👎".into()),
        3 => Some("😂".into()),
        4 => Some("‼️".into()),
        5 => Some("❓".into()),
        6 => reaction.str(2),
        _ => None,
    }
}

/// A `google.protobuf.Timestamp` in ms.
fn timestamp(stamp: Option<pb::Msg>) -> Option<i64> {
    let stamp = stamp?;
    let seconds = stamp.uint(1).map(|value| i64::try_from(value).unwrap_or(i64::MAX))?;
    let nanos = i64::try_from(stamp.uint(2).unwrap_or(0)).unwrap_or(0).clamp(0, 999_999_999);
    Some(seconds.saturating_mul(1000).saturating_add(nanos / 1_000_000))
}

/// Text Messages keeps for a message: no object-replacement placeholders.
fn clean_text(text: &str) -> String {
    text.replace('\u{fffc}', "").trim().to_owned()
}

/// A Stable message (`photon.imessage.v1.Message`) as what came in, on a
/// chat and a line.
fn stable_message(message: &pb::Msg, chat: &str, instance: &str) -> Read {
    if message.flag(21) {
        return Read::Nothing("our own message".into());
    }
    if message.uint(60).unwrap_or(0) != 0 || message.flag(42) {
        return Read::Nothing("a group or system change".into());
    }
    let Some((group, ident)) = chat_of(chat) else { return Read::Nothing("a message on no chat".into()) };
    let sender = message.msg(20);
    let address = sender.as_ref().and_then(|sender| sender.str(1)).or_else(|| (!group).then(|| ident.clone()));
    let Some(address) = address else { return Read::Nothing("a message from no one".into()) };
    let from = target_of(&address);
    let at = timestamp(message.msg(10)).unwrap_or_else(now_ms);
    let (conversation, key) = stable_conversation(group, &ident, &from);
    let mut received = Received {
        from,
        parts: Vec::new(),
        at,
        id: message.str(1),
        thread_hint: group.then(|| key.clone()),
        conversation: Some(conversation),
        event: InboundEvent::Message,
        reply_to: message.str(71),
        transport: Some(stable_transport(sender.as_ref())),
        from_name: None,
        from_handle: None,
        reply_to_text: None,
    };
    if let (Some(target), Some(reaction)) = (message.str(80), message.msg(82)) {
        if message.has(83) && !message.flag(83) {
            return Read::Nothing("a tapback taken back".into());
        }
        received.event = InboundEvent::Reaction;
        received.reply_to = None;
        received.parts = vec![Part { emoji: reaction_emoji(&reaction), to: Some(target), ..Part::of(PartKind::Reaction) }];
        return Read::Message { received: Box::new(received), key, space: None, route: Some(instance.to_owned()) };
    }
    let content = message.msg(2).unwrap_or_default();
    let text = content.str(1).map(|text| clean_text(&text)).unwrap_or_default();
    if !text.is_empty() {
        received.parts.push(Part::text(text));
    }
    let audio = message.flag(40);
    for file in content.msgs(2) {
        if file.flag(9) {
            continue;
        }
        let Some(guid) = file.str(1) else { continue };
        let name = file.str(3);
        let mime = file.str(4).map(|mime| mime.to_ascii_lowercase()).filter(|mime| mime.contains('/')).or_else(|| name.as_deref().and_then(mime_of_name).map(str::to_owned));
        let kind = if audio { PartKind::VoiceNote } else if file.flag(10) { PartKind::Image } else { kind_of(mime.as_deref(), name.as_deref().unwrap_or_default()) };
        let size = file.uint(6).filter(|size| *size > 0);
        received.parts.push(Part { media_ref: Some(MediaRef::Stable { instance: instance.to_owned(), guid }.to_ref()), mime, name, size, expires_at: Some(at + MEDIA_LIFE_MS), ..Part::of(kind) });
    }
    if received.parts.is_empty() {
        return Read::Nothing("a message with nothing in it".into());
    }
    Read::Message { received: Box::new(received), key, space: None, route: Some(instance.to_owned()) }
}

/// What came in by, from the `ChatServiceType` of who sent it (0 unspecified,
/// 1 iMessage, 2 SMS, 3 RCS): rich for iMessage alone. One that names none, or
/// one unknown here, may be an SMS, which anyone can send in someone's name.
fn stable_transport(sender: Option<&pb::Msg>) -> Transport {
    if sender.and_then(|sender| sender.uint(2)) == Some(1) { Transport::Rich } else { Transport::Basic }
}

fn stable_conversation(group: bool, ident: &str, from: &Target) -> (ConversationIn, String) {
    if group {
        let key = format!("group:{ident}");
        (ConversationIn { kind: ConversationKind::Group, key: Some(key.clone()), name: None, participants: Vec::new() }, key)
    } else {
        (ConversationIn { kind: ConversationKind::Direct, key: None, name: None, participants: Vec::new() }, from.address.clone())
    }
}

/// A Stable `MessageChangeEvent` as what came in: a message, an edit, an
/// unsend or a tapback from someone else, or a read of ours.
fn stable_event(event: &pb::Msg, instance: &str) -> Read {
    let chat = event.str(1).unwrap_or_default();
    if let Some(received) = event.msg(10) {
        return stable_message(&received.msg(1).unwrap_or_default(), &chat, instance);
    }
    if event.flag(4) {
        return Read::Nothing("our own change".into());
    }
    if let Some(read) = event.msg(12) {
        return match read.str(1) {
            Some(id) => Read::Status(Status { id, state: DeliveryState::Read, error: None, transport: Some(Transport::Rich) }),
            None => Read::Nothing("a read of no message".into()),
        };
    }
    let Some((group, ident)) = chat_of(&chat) else { return Read::Nothing("a change on no chat".into()) };
    let by = event.msg(3);
    let actor = by.as_ref().and_then(|actor| actor.str(1)).or_else(|| (!group).then(|| ident.clone()));
    let Some(actor) = actor else { return Read::Nothing("a change by no one".into()) };
    let from = target_of(&actor);
    let at = timestamp(event.msg(2)).unwrap_or_else(now_ms);
    let (conversation, key) = stable_conversation(group, &ident, &from);
    let mut received = Received::of(from, Vec::new(), at);
    received.conversation = Some(conversation);
    received.thread_hint = group.then(|| key.clone());
    received.transport = Some(stable_transport(by.as_ref()));
    if let Some(edited) = event.msg(11) {
        let Some(id) = edited.str(1) else { return Read::Nothing("an edit of no message".into()) };
        let text = edited.msg(2).and_then(|content| content.str(1)).map(|text| clean_text(&text)).unwrap_or_default();
        received.event = InboundEvent::Edit;
        received.id = Some(format!("{id}:edit:{}", &digest(&text)[..12]));
        received.parts = vec![Part { to: Some(id), ..Part::text(text) }];
    } else if let Some(unsent) = event.msg(13) {
        let Some(id) = unsent.str(1) else { return Read::Nothing("an unsend of no message".into()) };
        received.event = InboundEvent::Unsend;
        received.id = Some(format!("{id}:unsend"));
    } else if let Some(added) = event.msg(14) {
        let Some(id) = added.str(1) else { return Read::Nothing("a tapback on no message".into()) };
        let emoji = added.msg(3).and_then(|reaction| reaction_emoji(&reaction));
        received.event = InboundEvent::Reaction;
        received.id = Some(added.str(4).unwrap_or_else(|| format!("{id}:reaction:{}:{at}", emoji.clone().unwrap_or_default())));
        received.parts = vec![Part { emoji, to: Some(id), ..Part::of(PartKind::Reaction) }];
    } else {
        return Read::Nothing("a change this plugin does not pass on".into());
    }
    Read::Message { received: Box::new(received), key, space: None, route: Some(instance.to_owned()) }
}

/// The lines it listens on: every line of the project, as Beta's stream is
/// project-wide. `from_number` only picks the line a new conversation is
/// started from; a reply goes out on the line its conversation came in on.
fn listen_routes(tokens: &Tokens) -> Vec<Route> {
    tokens.routes.clone()
}

impl Plugin {
    /// Spectrum's line tokens: those held while young, else new ones.
    async fn stable_tokens(&self, config: &Config, force: bool) -> Result<Tokens, Fail> {
        let mut held = self.tokens.lock().await;
        if !force {
            if let Some(tokens) = held.as_ref().filter(|tokens| !tokens.due(Instant::now())) {
                return Ok(tokens.clone());
            }
        }
        let issued = Instant::now();
        let (status, headers, said) = stable_api(config, "POST", &format!("/projects/{}/imessage/tokens", config.project))
            .await
            .map_err(|net| Fail { code: code::PROVIDER, message: format!("Spectrum could not be reached: {}", net.words()), data: Some(json!({ "unreachable": true })) })?;
        match status {
            200..=299 => {}
            401 | 403 => return Err(fail(code::AUTH_FAILED, "Spectrum refused the project ID and secret")),
            429 => return Err(Fail { code: code::RATE_LIMITED, message: "Spectrum's rate limit".into(), data: retry_after(&headers).map(|ms| json!({ "retry_after_ms": ms })) }),
            _ => return Err(Fail { code: code::PROVIDER, message: format!("Spectrum answered {status} ({})", problem_words(&said)), data: Some(json!({ "status": status })) }),
        }
        let tokens = tokens_of(&said, config, issued).map_err(|why| fail(code::PROVIDER, why))?;
        *held = Some(tokens.clone());
        drop(held);
        let mut memory = locked(&self.memory);
        if tokens.shared {
            memory.lines.shared = Some(true);
        } else {
            memory.lines.shared = Some(false);
            memory.lines.dedicated = Some(tokens.routes.iter().map(|route| Line { id: route.instance.clone(), phone: route.phone.clone().unwrap_or_default(), label: None, status: None }).collect());
        }
        Ok(tokens)
    }

    async fn stable_check(&self, config: &Config) -> Result<(), Trouble> {
        match self.stable_tokens(config, false).await {
            Ok(_) => Ok(()),
            Err(failed) => Err(stable_trouble(failed, config)),
        }
    }

    /// The project's plan and lines from Spectrum, best effort.
    async fn stable_plan(&self, config: &Config) -> (Option<Plan>, Lines) {
        let probe = |path: String| async move {
            match tokio::time::timeout(PROBE_WAIT, stable_api(config, "GET", &path)).await {
                Ok(Ok((200..=299, _, said))) => said.get("data").cloned(),
                _ => None,
            }
        };
        let project = &config.project;
        let (billing, imessage, lines_said) = tokio::join!(probe(format!("/projects/{project}/billing/subscription")), probe(format!("/projects/{project}/imessage/")), probe(format!("/projects/{project}/lines/?platform=imessage")));
        let plan = billing.as_ref().and_then(|data| text_of(data, "tier")).and_then(|tier| plan_named(&tier));
        let mut lines = locked(&self.memory).lines.clone();
        match imessage.as_ref().and_then(|data| text_of(data, "type")).as_deref() {
            Some("shared") => lines.shared = Some(true),
            Some("dedicated") => lines.shared = Some(false),
            _ => {}
        }
        if let Some(rows) = lines_said.as_ref().and_then(|data| data.get("lines")).and_then(Value::as_array) {
            let dedicated: Vec<Line> = rows
                .iter()
                .filter(|row| text_of(row, "platform").as_deref() == Some("imessage"))
                .map(|row| Line {
                    id: text_of(row, "id").unwrap_or_default(),
                    phone: text_of(row, "phoneNumber").map(|phone| normal_address(&phone)).unwrap_or_default(),
                    label: ["name", "label", "displayName"].iter().find_map(|key| text_of(row, key)),
                    status: text_of(row, "status").or_else(|| text_of(row, "state")),
                })
                .collect();
            if lines.shared != Some(true) {
                lines.dedicated = Some(dedicated);
            }
        }
        (plan, lines)
    }

    /// The line a conversation's sends go through.
    async fn stable_route(&self, config: &Config, key: &str) -> Result<Route, Fail> {
        let known = locked(&self.memory).routes.get(key).cloned();
        let tokens = self.stable_tokens(config, false).await?;
        pick_route(&tokens, config.line.as_deref(), known.as_deref()).cloned()
    }

    /// One call about a conversation, on its line: a refused token is
    /// renewed once, and a 1:1 Photon does not know yet is made first.
    async fn stable_call(&self, config: &Config, to: &Recipient, rpc: &str, build: &(dyn Fn(&str) -> Vec<u8> + Sync), idem: Option<&str>) -> Result<pb::Msg, Outcome> {
        let mut route = self.stable_route(config, &to.key()).await.map_err(Outcome::Fail)?;
        let mut guid = chat_guid(to);
        let mut renewed = false;
        let mut created = false;
        let makes_chat = matches!(rpc, "MessageService/SendTextMessage" | "MessageService/SendAttachmentMessage" | "MessageService/SendCustomizedMiniAppMessage" | "ChatService/SetTyping" | "ChatService/MarkChatRead");
        loop {
            match grpc_unary(&route, rpc, &build(&guid), idem, config.wait).await {
                Ok(answer) => return Ok(answer),
                Err(failed) if failed.status() == Some(16) && !renewed => {
                    renewed = true;
                    let tokens = self.stable_tokens(config, true).await.map_err(Outcome::Fail)?;
                    route = pick_route(&tokens, config.line.as_deref(), Some(&route.instance)).map_err(Outcome::Fail)?.clone();
                }
                // A chat Photon does not know yet is made; a message it does
                // not know (a reply's target) is not a chat to make.
                Err(GrpcFail::Status(error)) if error.status == 5 && !error.is("messageNotFound") && !created && makes_chat => {
                    let Recipient::Direct(address) = to else { return Err(Outcome::Fail(fail(code::UNREACHABLE, "Photon does not know that group on this line"))) };
                    created = true;
                    let mut ask = Vec::new();
                    pb::string(&mut ask, 1, address);
                    pb::uint(&mut ask, 2, 1);
                    let answer = grpc_unary(&route, "ChatService/CreateChat", &ask, None, config.wait).await.map_err(stable_outcome)?;
                    guid = answer.msg(1).and_then(|chat| chat.str(1)).ok_or_else(|| Outcome::Fail(fail(code::PROVIDER, "Photon made the chat and gave no GUID")))?;
                }
                Err(failed) => return Err(stable_outcome(failed)),
            }
        }
    }

    async fn stable_unit(&self, config: &Config, journal: &mut Journal, key: Option<&str>, to: &Recipient, unit: &Unit, reply_to: Option<&str>) -> Result<Posted, Fail> {
        let entry = key.map(|key| journal.touch(key, &to.key()));
        journal.save();
        let idem = key.map(idem_key);
        let client_id = |message: &mut Vec<u8>| {
            if let Some(idem) = &idem {
                pb::string(message, 100, idem);
            }
        };
        let reply = |message: &mut Vec<u8>, field: u32, threaded: Option<&str>| {
            if let Some(reply_to) = threaded {
                let mut target = Vec::new();
                pb::string(&mut target, 1, reply_to);
                pb::message(message, field, &target);
            }
        };
        // A file is uploaded once, before any try at the message.
        let file = match unit {
            Unit::Media { media, .. } => Some(match entry.as_ref().and_then(|entry| entry.file.clone()) {
                Some(file) => file,
                None => {
                    let route = self.stable_route(config, &to.key()).await?;
                    let file = stable_upload(config, &route, media).await?;
                    if let Some(key) = key {
                        if let Some(entry) = journal.entries.get_mut(key) {
                            entry.file = Some(file.clone());
                        }
                        journal.save();
                    }
                    file
                }
            }),
            _ => None,
        };
        let mut threaded = reply_to;
        let result = loop {
            let result = match unit {
                Unit::Text(text) => {
                    let build = |guid: &str| {
                        let mut message = Vec::new();
                        pb::string(&mut message, 1, guid);
                        pb::string(&mut message, 2, text);
                        reply(&mut message, 3, threaded);
                        client_id(&mut message);
                        message
                    };
                    self.stable_call(config, to, "MessageService/SendTextMessage", &build, idem.as_deref()).await
                }
                Unit::Media { media, voice } => {
                    let file = file.clone().unwrap_or_default();
                    let build = |guid: &str| {
                        let mut message = Vec::new();
                        pb::string(&mut message, 1, guid);
                        let mut attachment = Vec::new();
                        pb::string(&mut attachment, 2, &file);
                        pb::string(&mut attachment, 3, &filename(media.name()));
                        pb::message(&mut message, 2, &attachment);
                        reply(&mut message, 3, threaded);
                        if *voice {
                            pb::boolean(&mut message, 5, true);
                        }
                        client_id(&mut message);
                        message
                    };
                    self.stable_call(config, to, "MessageService/SendAttachmentMessage", &build, idem.as_deref()).await
                }
                Unit::Reaction { to: target, emoji } => {
                    let (kind, custom) = reaction_kind(emoji);
                    let build = |guid: &str| {
                        let mut message = Vec::new();
                        let mut aim = Vec::new();
                        pb::string(&mut aim, 1, guid);
                        pb::string(&mut aim, 2, target);
                        pb::message(&mut message, 1, &aim);
                        let mut reaction = Vec::new();
                        pb::uint(&mut reaction, 1, kind);
                        if let Some(custom) = &custom {
                            pb::string(&mut reaction, 2, custom);
                        }
                        pb::message(&mut message, 2, &reaction);
                        pb::boolean(&mut message, 3, true);
                        client_id(&mut message);
                        message
                    };
                    self.stable_call(config, to, "MessageService/SetReaction", &build, idem.as_deref()).await
                }
            };
            match &result {
                Err(Outcome::Fail(failed)) if threaded.is_some() && failed.data.as_ref().is_some_and(|data| data["not_found"] == true) => {
                    // The message it answers is gone: the words still go,
                    // only not threaded onto it.
                    log("the message a reply answers is not Photon's any more; sending it unthreaded");
                    threaded = None;
                }
                _ => break result,
            }
        };
        match result {
            Ok(answer) => {
                let id = answer.msg(1).and_then(|message| message.str(1)).unwrap_or_default();
                if id.is_empty() && !matches!(unit, Unit::Reaction { .. }) {
                    return Ok(Posted::Uncertain("Photon took it and gave no message GUID".into()));
                }
                Ok(Posted::Id(id))
            }
            // The host tried this key before and that try went.
            Err(Outcome::Duplicate(guid)) => {
                log("Photon already has this send's key: the earlier try went");
                Ok(Posted::Id(guid.unwrap_or_default()))
            }
            Err(Outcome::Uncertain(why)) => Ok(Posted::Uncertain(why)),
            Err(Outcome::Fail(mut failed)) => {
                failed.data = failed.data.filter(|data| data.get("not_found").is_none());
                if let Some(key) = key {
                    if journal.entries.get(key).is_some_and(|entry| entry.file.is_none()) {
                        journal.entries.remove(key);
                        journal.save();
                    }
                }
                Err(failed)
            }
        }
    }

    /// Typing, a read receipt, an edit or an unsend, on Stable.
    async fn stable_simple(&self, config: &Config, to: &Recipient, simple: Simple) -> Result<Value, Fail> {
        let target = |guid: &str, id: &str| {
            let mut aim = Vec::new();
            pb::string(&mut aim, 1, guid);
            pb::string(&mut aim, 2, id);
            aim
        };
        let (rpc, build): (&str, Build) = match &simple {
            Simple::Typing => (
                "ChatService/SetTyping",
                Box::new(|guid: &str| {
                    let mut message = Vec::new();
                    pb::string(&mut message, 1, guid);
                    pb::boolean(&mut message, 2, true);
                    message
                }),
            ),
            Simple::Read => (
                "ChatService/MarkChatRead",
                Box::new(|guid: &str| {
                    let mut message = Vec::new();
                    pb::string(&mut message, 1, guid);
                    message
                }),
            ),
            Simple::Edit { id, text } => {
                let (id, text) = (id.clone(), text.clone());
                (
                    "MessageService/EditMessage",
                    Box::new(move |guid: &str| {
                        let mut message = Vec::new();
                        pb::message(&mut message, 1, &target(guid, &id));
                        pb::string(&mut message, 2, &text);
                        pb::string(&mut message, 3, &text);
                        message
                    }),
                )
            }
            Simple::Unsend { id } => {
                let id = id.clone();
                (
                    "MessageService/UnsendMessage",
                    Box::new(move |guid: &str| {
                        let mut message = Vec::new();
                        pb::message(&mut message, 1, &target(guid, &id));
                        message
                    }),
                )
            }
        };
        match self.stable_call(config, to, rpc, &*build, None).await {
            Ok(_) | Err(Outcome::Duplicate(_)) => Ok(json!({ "id": "", "state": "accepted" })),
            Err(Outcome::Fail(failed)) => Err(failed),
            Err(Outcome::Uncertain(why)) => Err(fail(code::PROVIDER, format!("Photon may or may not have done it: {why}"))),
        }
    }

    /// Each line's event stream, kept open; the lines are those Spectrum
    /// gave when it was configured.
    async fn stable_loop(self: Arc<Self>, config: Arc<Config>) {
        let most = RETRY_MOST.max(config.retry);
        let mut wait = config.retry;
        let routes = loop {
            match self.stable_tokens(&config, false).await {
                Ok(tokens) => break listen_routes(&tokens),
                Err(failed) => {
                    log(&format!("Photon's lines are not known yet: {}", failed.message));
                    self.set_trouble(Some(failed.message.clone()));
                    if failed.code == code::AUTH_FAILED {
                        wait = most;
                    }
                }
            }
            tokio::time::sleep(jittered(wait)).await;
            wait = (wait * 2).min(most);
        };
        let mut tasks = locked(&self.tasks);
        for route in routes {
            tasks.push(tokio::spawn(self.clone().stable_line_loop(config.clone(), route.instance)));
        }
    }

    async fn stable_line_loop(self: Arc<Self>, config: Arc<Config>, instance: String) {
        let most = RETRY_MOST.max(config.retry);
        let mut wait = config.retry;
        let mut failures = 0u32;
        loop {
            let opened = Instant::now();
            match self.stable_line_once(&config, &instance).await {
                Ended::Dropped { events, why } => {
                    log(&format!("Photon's event stream for line {instance} ended after {events} events ({why}); opening it again"));
                    if events > 0 || opened.elapsed() >= STEADY {
                        wait = config.retry;
                        failures = 0;
                    } else {
                        failures += 1;
                        self.failing(failures, &why);
                    }
                }
                Ended::Refused { why, auth } => {
                    log(&format!("Photon refused the event stream for line {instance}: {why}"));
                    self.set_trouble(Some(why));
                    if auth {
                        wait = most;
                    }
                }
                Ended::Failed(why) => {
                    log(&format!("Photon's event stream for line {instance} did not open: {why}"));
                    failures += 1;
                    self.failing(failures, &why);
                }
            }
            tokio::time::sleep(jittered(wait)).await;
            wait = (wait * 2).min(most);
        }
    }

    /// A line's cursor set to Photon's (`Some`) or dropped (`None`).
    fn reset_stable_cursor(&self, instance: &str, to: Option<u64>) {
        let mut cursors = locked(&self.cursors);
        match to {
            Some(to) => {
                cursors.cursor.stable.insert(instance.to_owned(), to);
            }
            None => {
                cursors.cursor.stable.remove(instance);
            }
        }
        cursors.save();
    }

    /// One opening of a line's stream: the live subscription first, then
    /// what was missed since the line's cursor, then live events past it. A
    /// cursor past Photon's log (a rebuilt line) is set back to Photon's
    /// head; one Photon will not replay from is dropped, and the stream goes
    /// live (the history read covers the gap).
    async fn stable_line_once(&self, config: &Config, instance: &str) -> Ended {
        let tokens = match self.stable_tokens(config, false).await {
            Ok(tokens) => tokens,
            Err(failed) => return if failed.code == code::AUTH_FAILED { Ended::Refused { why: failed.message, auth: true } } else { Ended::Failed(failed.message) },
        };
        let Some(route) = tokens.routes.iter().find(|route| route.instance == instance).cloned() else {
            return Ended::Refused { why: "the line is no longer the project's".into(), auth: false };
        };
        let opened = |failed: GrpcFail| match failed {
            GrpcFail::Status(error) if error.status == 16 => Ended::Refused { why: format!("Photon refused the line's token ({})", error.message), auth: true },
            GrpcFail::Status(error) => Ended::Refused { why: format!("gRPC {}: {}", error.status, error.code.as_deref().unwrap_or(&error.message)), auth: false },
            GrpcFail::NotSent(why) | GrpcFail::Uncertain(why) => Ended::Failed(why),
        };
        let empty_request = framed(&[]);
        let length = empty_request.len() as u64;
        let mut live = match grpc_open(&route, "MessageService/SubscribeMessageEvents", full(Bytes::from(empty_request)), length, None, config.wait).await {
            Ok(live) => live,
            Err(failed) => {
                if failed.status() == Some(16) {
                    let _ = self.stable_tokens(config, true).await;
                }
                return opened(failed);
            }
        };
        self.set_trouble(None);
        let cursor = locked(&self.cursors).cursor.stable.get(instance).copied();
        let mut head = cursor.unwrap_or(0);
        let mut events = 0usize;
        if let Some(after) = cursor {
            let mut ask = Vec::new();
            pb::uint(&mut ask, 1, after);
            let body = framed(&ask);
            let length = body.len() as u64;
            let mut catch = match grpc_open(&route, "EventService/CatchUpEvents", full(Bytes::from(body)), length, None, config.wait).await {
                Ok(catch) => Some(catch),
                Err(failed) if transient(&failed) => return opened(failed),
                // A refused token is renewed, as on the live stream; the
                // cursor is no reason for it.
                Err(failed) if failed.status() == Some(16) => {
                    let _ = self.stable_tokens(config, true).await;
                    return Ended::Dropped { events, why: format!("the token was refused while catching up ({failed:?}); renewed") };
                }
                Err(failed) => {
                    log(&format!("Photon will not replay line {instance} from {after} ({failed:?}); the cursor is dropped and the stream goes live"));
                    self.reset_stable_cursor(instance, None);
                    head = 0;
                    None
                }
            };
            while let Some(stream) = catch.as_mut() {
                match stream.next(config.idle).await {
                    Ok(Some(frame)) => {
                        let Ok(frame) = pb::Msg::decode(&frame) else { continue };
                        if let Some(done) = frame.msg(20) {
                            let server = done.uint(1).unwrap_or(0);
                            if server < after {
                                log(&format!("Photon's log for line {instance} ends at {server}, before this cursor ({after}): it was rebuilt; the cursor follows Photon's"));
                                self.reset_stable_cursor(instance, Some(server));
                            }
                            head = server;
                            break;
                        }
                        if let Some(event) = frame.msg(10) {
                            events += 1;
                            self.on_stable(config, instance, frame.uint(1), &event).await;
                        }
                    }
                    Ok(None) => break,
                    Err(failed) if transient(&failed) => return Ended::Dropped { events, why: format!("catching up: {failed:?}") },
                    Err(failed) if failed.status() == Some(16) => {
                        let _ = self.stable_tokens(config, true).await;
                        return Ended::Dropped { events, why: format!("the token was refused while catching up ({failed:?}); renewed") };
                    }
                    Err(failed) => {
                        log(&format!("Photon stopped replaying line {instance} ({failed:?}); the cursor is dropped and the stream goes live"));
                        self.reset_stable_cursor(instance, None);
                        head = 0;
                        break;
                    }
                }
            }
        }
        loop {
            match live.next(config.idle).await {
                Ok(Some(frame)) => {
                    let Ok(frame) = pb::Msg::decode(&frame) else { continue };
                    let Some(event) = frame.msg(10) else { continue };
                    let seq = frame.uint(1);
                    if seq.is_some_and(|seq| seq <= head) {
                        continue;
                    }
                    events += 1;
                    self.on_stable(config, instance, seq, &event).await;
                }
                Ok(None) => return Ended::Dropped { events, why: "Photon ended it".into() },
                Err(failed) if failed.status() == Some(16) => {
                    let _ = self.stable_tokens(config, true).await;
                    return Ended::Dropped { events, why: format!("the token was refused ({failed:?}); renewed") };
                }
                Err(failed) => return Ended::Dropped { events, why: format!("{failed:?}") },
            }
        }
    }

    async fn on_stable(&self, config: &Config, instance: &str, seq: Option<u64>, event: &pb::Msg) {
        let _ = config;
        if let Some(one) = self.take(stable_event(event, instance)) {
            self.notify(method::RECEIVED, one);
        }
        if let Some(seq) = seq {
            let mut cursors = locked(&self.cursors);
            let held = cursors.cursor.stable.get(instance).copied().unwrap_or(0);
            if seq > held {
                cursors.cursor.stable.insert(instance.to_owned(), seq);
                cursors.cursor.last_at = Some(now_ms());
                cursors.save();
            }
        }
    }

    /// What came in since `from`, on each line it listens on.
    async fn stable_history(&self, config: &Config, from: i64) -> Result<Vec<Read>, Fail> {
        let tokens = self.stable_tokens(config, false).await?;
        let mut reads = Vec::new();
        for route in listen_routes(&tokens) {
            let mut token: Option<String> = None;
            for _ in 0..PAGES_MOST {
                let mut ask = Vec::new();
                pb::uint(&mut ask, 1, PAGE as u64);
                if let Some(token) = &token {
                    pb::string(&mut ask, 2, token);
                }
                pb::boolean(&mut ask, 3, false);
                let mut after = Vec::new();
                pb::uint(&mut after, 1, (from / 1000).max(0) as u64);
                pb::message(&mut ask, 6, &after);
                let answer = grpc_unary(&route, "MessageService/ListRecentMessages", &ask, None, config.wait).await.map_err(|failed| stable_outcome(failed).into_fail("Photon's recent messages"))?;
                for message in answer.msgs(1) {
                    let chat = message.strs(92).into_iter().next().unwrap_or_default();
                    reads.push(stable_message(&message, &chat, &route.instance));
                }
                token = answer.str(2).filter(|token| !token.is_empty());
                if token.is_none() {
                    break;
                }
            }
        }
        Ok(reads)
    }

    /// A Stable attachment streamed into the host's file.
    async fn stable_download(&self, config: &Config, instance: &str, guid: &str, dest: &Path, max_bytes: u64) -> Result<(u64, Option<String>), Fail> {
        let tokens = self.stable_tokens(config, false).await?;
        let route = tokens.routes.iter().find(|route| route.instance == instance).ok_or_else(|| fail(code::PROVIDER, "the line that file came in on is no longer the project's"))?;
        let mut ask = Vec::new();
        pb::string(&mut ask, 1, guid);
        let body = framed(&ask);
        let length = body.len() as u64;
        let failed = |failed: GrpcFail| stable_outcome(failed).into_fail("the download broke off");
        let mut stream = grpc_open(route, "AttachmentService/DownloadAttachment", full(Bytes::from(body)), length, None, config.wait).await.map_err(failed)?;
        let mut file: Option<std::fs::File> = None;
        let mut mime = None;
        let mut size: u64 = 0;
        while let Some(frame) = stream.next(IDLE).await.map_err(failed)? {
            let frame = pb::Msg::decode(&frame).map_err(|why| fail(code::PROVIDER, why))?;
            if let Some(header) = frame.msg(1) {
                let info = header.msg(1).unwrap_or_default();
                mime = info.str(4).map(|mime| mime.to_ascii_lowercase());
                let total = info.uint(6).unwrap_or(0);
                if total > max_bytes {
                    return Err(fail(code::REFUSED, format!("the file is {total} bytes, over the {max_bytes} allowed")));
                }
                continue;
            }
            let Some(chunk) = frame.bytes(2) else { continue };
            size += chunk.len() as u64;
            if size > max_bytes {
                return Err(fail(code::REFUSED, format!("the file is over the {max_bytes} bytes allowed")));
            }
            if file.is_none() {
                file = Some(open_dest(dest).map_err(|why| fail(code::PROVIDER, why))?);
            }
            if let Some(file) = file.as_mut() {
                file.write_all(chunk).map_err(|err| fail(code::PROVIDER, format!("{}: {err}", dest.display())))?;
            }
        }
        let mut file = match file {
            Some(file) => file,
            None => open_dest(dest).map_err(|why| fail(code::PROVIDER, why))?,
        };
        file.flush().map_err(|err| fail(code::PROVIDER, format!("{}: {err}", dest.display())))?;
        Ok((size, mime))
    }
}

/// Whether a failure may pass if tried again: the network, or a status
/// Photon marks retryable (or one that usually is).
fn transient(failed: &GrpcFail) -> bool {
    match failed {
        GrpcFail::NotSent(_) | GrpcFail::Uncertain(_) => true,
        GrpcFail::Status(error) => error.retryable.unwrap_or(matches!(error.status, 1 | 4 | 8 | 14)),
    }
}

fn stable_outcome(failed: GrpcFail) -> Outcome {
    match failed {
        GrpcFail::NotSent(why) => Outcome::Fail(fail(code::PROVIDER, format!("Photon could not be reached: {why}"))),
        GrpcFail::Uncertain(why) => Outcome::Uncertain(why),
        GrpcFail::Status(error) if error.is("duplicateMessage") => {
            Outcome::Duplicate(error.context.iter().find(|(key, value)| key.contains("guid") && !value.is_empty()).map(|(_, value)| value.clone()))
        }
        // A limit refused it: nothing went.
        GrpcFail::Status(error) if error.status == 8 || error.code.as_deref().is_some_and(|code| limit_words(code).is_some()) => Outcome::Fail(grpc_refusal(&error)),
        GrpcFail::Status(error) if error.retryable == Some(true) => Outcome::Uncertain(format!("gRPC {} ({}), which Photon says may be tried again", error.status, error.code.as_deref().unwrap_or(&error.message))),
        GrpcFail::Status(error) if error.retryable.is_none() && matches!(error.status, 1 | 4 | 14) => Outcome::Uncertain(format!("gRPC {}: {}", error.status, error.message)),
        GrpcFail::Status(error) => Outcome::Fail(grpc_refusal(&error)),
    }
}

/// Uploads a file to a Stable line (`UploadAttachment`, its bytes streamed
/// from disk inside the one frame); its attachment GUID.
/// No idempotency key goes with it: Photon would refuse a repeat without
/// naming the file it kept, and a spare upload harms nothing.
async fn stable_upload(config: &Config, route: &Route, media: &Media) -> Result<String, Fail> {
    let (length, source) = media.open()?;
    if length == 0 {
        return Err(fail(code::INVALID_PARAMS, format!("{} is empty", media.name())));
    }
    let mut head = Vec::new();
    pb::string(&mut head, 1, &filename(media.name()));
    pb::tag(&mut head, 2, 2);
    pb::varint(&mut head, length);
    let message_length = head.len() as u64 + length;
    let mut frame = vec![0u8];
    frame.extend_from_slice(&u32::try_from(message_length).map_err(|_| fail(code::INVALID_PARAMS, "a file too large for one frame"))?.to_be_bytes());
    frame.extend_from_slice(&head);
    let body = FileBody { head: Some(Bytes::from(frame)), source: Some(source), left: length, tail: None, buf: vec![0; 64 << 10] };
    let total = body.size_hint().exact().unwrap_or_default();
    let wait = config.wait + Duration::from_secs(length >> 20);
    let mut stream = grpc_open(route, "AttachmentService/UploadAttachment", body.boxed(), total, None, wait).await.map_err(|failed| stable_outcome(failed).into_fail("the file could not be uploaded to Photon"))?;
    let answer = match stream.next(wait).await {
        Ok(Some(answer)) => answer,
        Ok(None) => return Err(fail(code::PROVIDER, "Photon took the file and gave no attachment")),
        Err(failed) => {
            return Err(stable_outcome(failed).into_fail("the file could not be uploaded to Photon"))
        }
    };
    let answer = pb::Msg::decode(&answer).map_err(|why| fail(code::PROVIDER, why))?;
    answer.msg(1).and_then(|info| info.str(1)).ok_or_else(|| fail(code::PROVIDER, "Photon took the file and gave no attachment GUID"))
}

/// Protocol Buffers, as much as `photon.imessage.v1` needs: varints and
/// length-delimited fields out; every wire type read back.
mod pb {
    pub fn varint(out: &mut Vec<u8>, mut value: u64) {
        while value >= 0x80 {
            out.push((value as u8) | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
    }

    pub fn tag(out: &mut Vec<u8>, field: u32, wire: u8) {
        varint(out, (u64::from(field) << 3) | u64::from(wire));
    }

    pub fn bytes(out: &mut Vec<u8>, field: u32, value: &[u8]) {
        tag(out, field, 2);
        varint(out, value.len() as u64);
        out.extend_from_slice(value);
    }

    pub fn string(out: &mut Vec<u8>, field: u32, value: &str) {
        bytes(out, field, value.as_bytes());
    }

    pub fn message(out: &mut Vec<u8>, field: u32, value: &[u8]) {
        bytes(out, field, value);
    }

    pub fn uint(out: &mut Vec<u8>, field: u32, value: u64) {
        tag(out, field, 0);
        varint(out, value);
    }

    pub fn boolean(out: &mut Vec<u8>, field: u32, value: bool) {
        uint(out, field, u64::from(value));
    }

    #[derive(Clone, Debug, PartialEq)]
    pub enum Value {
        Varint(u64),
        Len(Vec<u8>),
        Fixed64(u64),
        Fixed32(u32),
    }

    /// A message's fields, in the order they came.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Msg {
        pub fields: Vec<(u32, Value)>,
    }

    fn read_varint(bytes: &[u8], at: &mut usize) -> Result<u64, String> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *bytes.get(*at).ok_or("a varint cut short")?;
            *at += 1;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err("a varint longer than ten bytes".into())
    }

    impl Msg {
        pub fn decode(bytes: &[u8]) -> Result<Msg, String> {
            let mut fields = Vec::new();
            let mut at = 0;
            while at < bytes.len() {
                let key = read_varint(bytes, &mut at)?;
                let field = u32::try_from(key >> 3).map_err(|_| "a field number out of range")?;
                if field == 0 {
                    return Err("field number zero".into());
                }
                let value = match key & 7 {
                    0 => Value::Varint(read_varint(bytes, &mut at)?),
                    1 => {
                        let end = at.checked_add(8).filter(|end| *end <= bytes.len()).ok_or("a fixed64 cut short")?;
                        let value = u64::from_le_bytes(bytes[at..end].try_into().map_err(|_| "a fixed64")?);
                        at = end;
                        Value::Fixed64(value)
                    }
                    2 => {
                        let length = usize::try_from(read_varint(bytes, &mut at)?).map_err(|_| "a length out of range")?;
                        let end = at.checked_add(length).filter(|end| *end <= bytes.len()).ok_or("a field cut short")?;
                        let value = bytes[at..end].to_vec();
                        at = end;
                        Value::Len(value)
                    }
                    5 => {
                        let end = at.checked_add(4).filter(|end| *end <= bytes.len()).ok_or("a fixed32 cut short")?;
                        let value = u32::from_le_bytes(bytes[at..end].try_into().map_err(|_| "a fixed32")?);
                        at = end;
                        Value::Fixed32(value)
                    }
                    other => return Err(format!("wire type {other}, which this reader does not take")),
                };
                fields.push((field, value));
            }
            Ok(Msg { fields })
        }

        fn last(&self, field: u32) -> Option<&Value> {
            self.fields.iter().rev().find(|(number, _)| *number == field).map(|(_, value)| value)
        }

        pub fn has(&self, field: u32) -> bool {
            self.last(field).is_some()
        }

        pub fn uint(&self, field: u32) -> Option<u64> {
            match self.last(field)? {
                Value::Varint(value) | Value::Fixed64(value) => Some(*value),
                Value::Fixed32(value) => Some(u64::from(*value)),
                Value::Len(_) => None,
            }
        }

        pub fn flag(&self, field: u32) -> bool {
            self.uint(field).is_some_and(|value| value != 0)
        }

        pub fn bytes(&self, field: u32) -> Option<&[u8]> {
            match self.last(field)? {
                Value::Len(value) => Some(value),
                _ => None,
            }
        }

        pub fn str(&self, field: u32) -> Option<String> {
            self.bytes(field).map(|value| String::from_utf8_lossy(value).into_owned()).filter(|text| !text.is_empty())
        }

        pub fn msg(&self, field: u32) -> Option<Msg> {
            self.bytes(field).and_then(|value| Msg::decode(value).ok())
        }

        pub fn msgs(&self, field: u32) -> Vec<Msg> {
            self.fields.iter().filter(|(number, _)| *number == field).filter_map(|(_, value)| if let Value::Len(value) = value { Msg::decode(value).ok() } else { None }).collect()
        }

        pub fn strs(&self, field: u32) -> Vec<String> {
            self.fields.iter().filter(|(number, _)| *number == field).filter_map(|(_, value)| if let Value::Len(value) = value { Some(String::from_utf8_lossy(value).into_owned()) } else { None }).collect()
        }
    }
}

// --- Engine.IO and Socket.IO, as Photon Beta speaks them ---------------------------

/// One Engine.IO packet, and the Socket.IO packet a message carries.
#[derive(Debug, PartialEq)]
enum Packet {
    /// `0{...}`: the session, with its ping timing.
    Open(Value),
    Close,
    Ping,
    Pong,
    /// `40{...}`: the namespace connected.
    Connect(Value),
    Disconnect,
    /// `42[...]`, with its ack id when it asks for one.
    Event { id: Option<u64>, data: Value },
    /// `43<id>[...]`: an answer to an emit.
    Ack { id: u64, data: Value },
    /// `44{...}`.
    ConnectError(Value),
    Other,
}

fn packet(text: &str) -> Packet {
    // Every arm below matched an ASCII byte, so `text[1..]` is whole.
    match text.as_bytes().first() {
        Some(b'0') => Packet::Open(serde_json::from_str(&text[1..]).unwrap_or(Value::Null)),
        Some(b'1') => Packet::Close,
        Some(b'2') => Packet::Ping,
        Some(b'3') => Packet::Pong,
        Some(b'4') => socket_io(&text[1..]),
        _ => Packet::Other,
    }
}

fn socket_io(text: &str) -> Packet {
    let Some(kind) = text.as_bytes().first().copied() else { return Packet::Other };
    // A first character of more than one byte is no packet type: never a
    // slice through the middle of it.
    let Some(mut rest) = text.get(1..) else { return Packet::Other };
    // A namespace other than the default one names itself first.
    if rest.starts_with('/') {
        rest = rest.split_once(',').map_or("", |(_, after)| after);
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let id = rest[..digits].parse::<u64>().ok();
    let payload = &rest[digits..];
    let data = if payload.is_empty() { Value::Null } else { serde_json::from_str(payload).unwrap_or(Value::Null) };
    match kind {
        b'0' => Packet::Connect(data),
        b'1' => Packet::Disconnect,
        b'2' => Packet::Event { id, data },
        b'3' => id.map_or(Packet::Other, |id| Packet::Ack { id, data }),
        b'4' => Packet::ConnectError(data),
        _ => Packet::Other,
    }
}

// --- a WebSocket over the plugin's own connection ----------------------------------

/// The bytes between tungstenite and the connection: tungstenite reads and
/// writes here (a read with nothing in it would block), and the plugin moves
/// them to and from the socket itself, so the WebSocket rides the same
/// proxied TLS connection every other request does.
#[derive(Clone, Default)]
struct Pipe(Arc<Mutex<PipeBuf>>);

#[derive(Default)]
struct PipeBuf {
    inbound: VecDeque<u8>,
    outbound: Vec<u8>,
}

impl std::io::Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut pipe = locked(&self.0);
        if pipe.inbound.is_empty() {
            return Err(std::io::ErrorKind::WouldBlock.into());
        }
        let n = buf.len().min(pipe.inbound.len());
        for (slot, byte) in buf.iter_mut().zip(pipe.inbound.drain(..n)) {
            *slot = byte;
        }
        Ok(n)
    }
}

impl std::io::Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        locked(&self.0).outbound.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Writes what tungstenite wrote out to the connection.
async fn drain(io: &mut Box<dyn Io>, pipe: &Pipe) -> Result<(), String> {
    let out = std::mem::take(&mut locked(&pipe.0).outbound);
    if out.is_empty() {
        return Ok(());
    }
    io.write_all(&out).await.map_err(|err| err.to_string())?;
    io.flush().await.map_err(|err| err.to_string())
}

/// Reads what the connection has for tungstenite, within `wait`.
async fn fill(io: &mut Box<dyn Io>, pipe: &Pipe, wait: Duration) -> Result<(), String> {
    let mut buf = vec![0u8; 16 << 10];
    match tokio::time::timeout(wait, io.read(&mut buf)).await {
        Err(_) => Err(format!("nothing came for {} s", wait.as_secs_f32())),
        Ok(Err(err)) => Err(err.to_string()),
        Ok(Ok(0)) => Err("the connection closed".into()),
        Ok(Ok(n)) => {
            let mut pipe = locked(&pipe.0);
            if pipe.inbound.len() + n > 2 * EVENT_MOST {
                return Err(format!("more than {} bytes unread", 2 * EVENT_MOST));
            }
            pipe.inbound.extend(&buf[..n]);
            Ok(())
        }
    }
}

#[derive(Debug)]
enum WsFail {
    /// The server answered the handshake with this HTTP status.
    Status(u16),
    Other(String),
}

fn ws_config() -> tungstenite::protocol::WebSocketConfig {
    tungstenite::protocol::WebSocketConfig { max_message_size: Some(EVENT_MOST), max_frame_size: Some(EVENT_MOST), ..Default::default() }
}

/// A handshake driven to its end over the connection, within `wait`.
async fn handshake<R: tungstenite::handshake::HandshakeRole>(io: &mut Box<dyn Io>, pipe: &Pipe, mut attempt: Result<R::FinalResult, tungstenite::HandshakeError<R>>, wait: Duration) -> Result<R::FinalResult, WsFail> {
    let started = Instant::now();
    loop {
        match attempt {
            Ok(done) => {
                drain(io, pipe).await.map_err(WsFail::Other)?;
                return Ok(done);
            }
            Err(tungstenite::HandshakeError::Interrupted(mid)) => {
                drain(io, pipe).await.map_err(WsFail::Other)?;
                let left = wait.checked_sub(started.elapsed()).filter(|left| !left.is_zero()).ok_or_else(|| WsFail::Other("the WebSocket handshake took too long".into()))?;
                fill(io, pipe, left).await.map_err(WsFail::Other)?;
                attempt = mid.handshake();
            }
            Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Http(response))) => return Err(WsFail::Status(response.status().as_u16())),
            Err(tungstenite::HandshakeError::Failure(err)) => return Err(WsFail::Other(err.to_string())),
        }
    }
}

/// A WebSocket: text messages in and out.
struct Ws {
    io: Box<dyn Io>,
    pipe: Pipe,
    socket: tungstenite::WebSocket<Pipe>,
}

impl Ws {
    async fn client(mut io: Box<dyn Io>, request: tungstenite::handshake::client::Request, wait: Duration) -> Result<Ws, WsFail> {
        let pipe = Pipe::default();
        let attempt = tungstenite::client::client_with_config(request, pipe.clone(), Some(ws_config()));
        let (socket, _) = handshake(&mut io, &pipe, attempt, wait).await?;
        Ok(Ws { io, pipe, socket })
    }

    /// A test's stand-in server: the request's path and `Authorization`
    /// are kept in `seen`.
    #[cfg(test)]
    #[allow(clippy::result_large_err)] // tungstenite's callback answers with an HTTP response.
    async fn server(mut io: Box<dyn Io>, wait: Duration, seen: Arc<Mutex<Vec<(String, String)>>>) -> Result<Ws, WsFail> {
        let pipe = Pipe::default();
        let callback = move |request: &tungstenite::handshake::server::Request, response: tungstenite::handshake::server::Response| {
            let auth = request.headers().get("authorization").and_then(|value| value.to_str().ok()).unwrap_or_default().to_owned();
            locked(&seen).push((request.uri().to_string(), auth));
            Ok(response)
        };
        let attempt = tungstenite::accept_hdr_with_config(pipe.clone(), callback, Some(ws_config()));
        let socket = handshake(&mut io, &pipe, attempt, wait).await?;
        Ok(Ws { io, pipe, socket })
    }

    async fn flush(&mut self) -> Result<(), String> {
        let _ = self.socket.flush();
        drain(&mut self.io, &self.pipe).await
    }

    /// The next text message within `wait` (pings answered meanwhile); none
    /// once it closed.
    async fn read(&mut self, wait: Duration) -> Result<Option<String>, String> {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            match self.socket.read() {
                Ok(tungstenite::Message::Text(text)) => {
                    self.flush().await?;
                    return Ok(Some(text));
                }
                Ok(tungstenite::Message::Close(_)) => {
                    let _ = self.flush().await;
                    return Ok(None);
                }
                Ok(_) => self.flush().await?,
                Err(tungstenite::Error::Io(err)) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    self.flush().await?;
                    let left = deadline.checked_duration_since(tokio::time::Instant::now()).filter(|left| !left.is_zero()).ok_or_else(|| format!("nothing came for {} s", wait.as_secs_f32()))?;
                    fill(&mut self.io, &self.pipe, left).await?;
                }
                Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => return Ok(None),
                Err(err) => return Err(err.to_string()),
            }
        }
    }

    async fn send(&mut self, text: &str) -> Result<(), String> {
        match self.socket.send(tungstenite::Message::Text(text.to_owned())) {
            Ok(()) => {}
            Err(tungstenite::Error::Io(err)) if err.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(err) => return Err(err.to_string()),
        }
        self.flush().await
    }
}

// --- reading Photon's words --------------------------------------------------------

fn text_of(row: &Value, key: &str) -> Option<String> {
    match row.get(key)? {
        Value::String(text) if !text.trim().is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// The repeat key of a message with no id: who, when and what.
fn anonymous_key(received: &Received) -> String {
    let what = serde_json::to_string(&received.parts).unwrap_or_default();
    format!("anon:{}", &digest(&format!("{}|{}|{what}", received.from.address, received.at))[..32])
}

fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 3 <= bytes.len() && text.is_char_boundary(i + 3) {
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
    match mime {
        Some(mime) if mime.starts_with("audio/") => PartKind::VoiceNote,
        Some(mime) if mime.starts_with("image/") => PartKind::Image,
        Some(_) => PartKind::File,
        None if AUDIO.iter().any(|(known, _)| *known == ext) => PartKind::VoiceNote,
        None if IMAGE.iter().any(|(known, _)| *known == ext) => PartKind::Image,
        None => PartKind::File,
    }
}

/// An address as Photon's differ least: phones in E.164, emails lowercase.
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

/// A name safe in a multipart header or a file name.
fn filename(name: &str) -> String {
    let safe: String = name.chars().map(|c| if c == '"' || c == '\\' || c == '/' || c.is_control() { '_' } else { c }).collect();
    if safe.trim().is_empty() {
        "file".into()
    } else {
        safe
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

// --- time --------------------------------------------------------------------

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
    // A date no clock gives is refused, never multiplied past i64.
    if !(0..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) || !(0..=24).contains(&h) || !(0..=59).contains(&min) || !(0..=60).contains(&s) || offset.abs() > 24 * 60 {
        return None;
    }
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

// --- files on disk -------------------------------------------------------------

/// `O_NOFOLLOW`: an open that refuses a link where the name was.
#[cfg(any(target_os = "linux", target_os = "android"))]
const NO_FOLLOW: i32 = 0o400_000;
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly"))]
const NO_FOLLOW: i32 = 0x0100;

fn no_follow(options: &mut std::fs::OpenOptions) {
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(NO_FOLLOW);
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos", target_os = "ios", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly")))]
    let _ = options;
}

/// Opens a file the host gave to upload, refusing a link.
fn open_read(path: &Path) -> Result<std::fs::File, String> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    no_follow(&mut options);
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
    no_follow(&mut options);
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

/// A request body: its head, a file (or bytes) streamed a frame at a time,
/// its tail.
struct FileBody {
    head: Option<Bytes>,
    source: Option<Source>,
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
            match this.source.as_mut() {
                Some(Source::Bytes(bytes)) => {
                    let all = std::mem::take(bytes);
                    this.left = 0;
                    this.source = None;
                    return Poll::Ready(Some(Ok(Frame::data(all))));
                }
                Some(Source::File(file)) => {
                    // A bounded read from local disk per frame: never the
                    // whole file in memory.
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
                None => {}
            }
        }
        this.source = None;
        Poll::Ready(this.tail.take().map(|tail| Ok(Frame::data(tail))))
    }

    fn is_end_stream(&self) -> bool {
        self.head.is_none() && self.left == 0 && self.tail.is_none()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.head.as_ref().map_or(0, |head| head.len() as u64) + self.left + self.tail.as_ref().map_or(0, |tail| tail.len() as u64))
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
    full(Bytes::new())
}

fn full(bytes: Bytes) -> ReqBody {
    Full::new(bytes).map_err(|never| match never {}).boxed()
}

async fn read_json(body: Incoming, wait: Duration) -> Result<Value, Net> {
    let bytes = match tokio::time::timeout(wait, Limited::new(body, 4 << 20).collect()).await {
        Err(_) => return Err(Net::Uncertain(format!("Photon's answer did not finish in {} s", wait.as_secs()))),
        Ok(Err(err)) => return Err(Net::Uncertain(format!("Photon's answer broke off: {err}"))),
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

/// A connection to `target`: through `CONNECT` on the proxy for HTTPS (or
/// any `tunnel`, a WebSocket's), to the proxy itself for plain HTTP, or
/// straight when there is none. Whether the request names its whole URL.
async fn connect(target: &Url, wait: Duration, tunnel: bool) -> Result<(Box<dyn Io>, bool), String> {
    let proxy = proxy_of(target.https).map(|proxy| parse(&proxy)).transpose().map_err(|why| format!("the proxy: {why}"))?;
    let (dial_host, dial_port) = proxy.as_ref().map_or((target.host.clone(), target.port), |proxy| (proxy.host.clone(), proxy.port));
    let mut stream = tokio::time::timeout(wait, TcpStream::connect((dial_host.as_str(), dial_port)))
        .await
        .map_err(|_| format!("{dial_host}:{dial_port} did not answer"))?
        .map_err(|err| format!("{dial_host}:{dial_port}: {err}"))?;
    if !target.https && !(tunnel && proxy.is_some()) {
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
    if !target.https {
        return Ok((Box::new(stream), false));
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
/// request going out, a failure is `NotSent`; after, `Uncertain`.
async fn request(method: &str, url: &str, headers: &[(&str, &str)], body: ReqBody, length: Option<u64>, wait: Duration) -> Result<hyper::Response<Incoming>, Net> {
    let target = parse(url).map_err(Net::NotSent)?;
    let (io, absolute) = connect(&target, wait, false).await.map_err(Net::NotSent)?;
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
    use tokio::net::TcpListener;

    // --- stand-ins --------------------------------------------------------------

    /// What the plugin wrote on its standard output.
    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Captured {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            locked(&self.0).extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Captured {
        fn said(&self, name: &str) -> Vec<Value> {
            let text = String::from_utf8_lossy(&locked(&self.0)).into_owned();
            text.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()).filter(|line| line["method"] == name).map(|line| line["params"].clone()).collect()
        }
    }

    fn plugin() -> (Arc<Plugin>, Captured) {
        let captured = Captured::default();
        let out: Out = Arc::new(Mutex::new(Box::new(captured.clone())));
        (Arc::new(Plugin::new(out)), captured)
    }

    fn no_proxy() {
        for key in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
            std::env::remove_var(key);
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-photon-{name}-{}-{}", std::process::id(), now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    async fn configure(plugin: &Plugin, secrets: Value, settings: Value, dir: &Path) {
        let params = json!({ "channel": "imessage", "settings": settings, "secrets": secrets, "data_dir": dir.display().to_string() });
        plugin.handle(method::CONFIGURE, params).await.unwrap();
    }

    async fn eventually(what: &str, check: impl Fn() -> bool) {
        for _ in 0..200 {
            if check() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("{what} did not happen");
    }

    #[derive(Clone, Debug)]
    struct Req {
        method: String,
        path: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    impl Req {
        fn header(&self, name: &str) -> Option<&str> {
            self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
        }

        fn json(&self) -> Value {
            serde_json::from_slice(&self.body).unwrap_or(Value::Null)
        }

        /// The one gRPC-Web message the request carries.
        fn grpc(&self) -> pb::Msg {
            assert_eq!(self.body[0], 0, "an uncompressed frame");
            let length = u32::from_be_bytes([self.body[1], self.body[2], self.body[3], self.body[4]]) as usize;
            assert_eq!(self.body.len(), 5 + length, "one whole frame");
            pb::Msg::decode(&self.body[5..]).unwrap()
        }
    }

    struct Reply {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    fn reply(status: u16, body: Value) -> Reply {
        Reply { status, headers: vec![("content-type".into(), "application/json".into())], body: body.to_string().into_bytes() }
    }

    /// A gRPC-Web answer: its messages, then its trailer.
    fn grpc_reply(messages: &[Vec<u8>], status: u32, words: &str) -> Reply {
        grpc_reply_with(messages, status, words, &[])
    }

    /// The same, with Photon's own trailers (`error-code`, `x-retryable`).
    fn grpc_reply_with(messages: &[Vec<u8>], status: u32, words: &str, extra: &[(&str, &str)]) -> Reply {
        let mut body = Vec::new();
        for message in messages {
            body.extend(framed(message));
        }
        let mut trailer = format!("grpc-status: {status}\r\ngrpc-message: {}\r\n", encoded(words));
        for (name, value) in extra {
            trailer.push_str(&format!("{name}: {value}\r\n"));
        }
        body.push(0x80);
        body.extend_from_slice(&(trailer.len() as u32).to_be_bytes());
        body.extend_from_slice(trailer.as_bytes());
        Reply { status: 200, headers: vec![("content-type".into(), "application/grpc-web+proto".into())], body }
    }

    type Handler = Arc<dyn Fn(&Req) -> Reply + std::marker::Send + Sync>;

    struct Mock {
        url: String,
        seen: Arc<Mutex<Vec<Req>>>,
    }

    impl Mock {
        fn requests(&self, path: &str) -> Vec<Req> {
            locked(&self.seen).iter().filter(|req| req.path.starts_with(path)).cloned().collect()
        }
    }

    async fn read_request(stream: &mut TcpStream) -> Option<Req> {
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte).await.ok()? == 0 {
                return None;
            }
            head.push(byte[0]);
        }
        let text = String::from_utf8_lossy(&head).into_owned();
        let mut lines = text.split("\r\n");
        let mut first = lines.next()?.split_whitespace();
        let (method, path) = (first.next()?.to_owned(), first.next()?.to_owned());
        let headers: Vec<(String, String)> = lines.filter_map(|line| line.split_once(':')).map(|(key, value)| (key.trim().to_ascii_lowercase(), value.trim().to_owned())).collect();
        let length = headers.iter().find(|(key, _)| key == "content-length").and_then(|(_, value)| value.parse::<usize>().ok()).unwrap_or(0);
        let mut body = vec![0u8; length];
        stream.read_exact(&mut body).await.ok()?;
        Some(Req { method, path, headers, body })
    }

    /// An HTTP/1.1 stand-in for Photon: each request answered by `handler`,
    /// and kept.
    async fn mock(handler: Handler) -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<Req>>> = Arc::default();
        let kept = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let handler = handler.clone();
                let kept = kept.clone();
                tokio::spawn(async move {
                    let Some(req) = read_request(&mut stream).await else { return };
                    let answer = handler(&req);
                    locked(&kept).push(req);
                    let mut head = format!("HTTP/1.1 {} X\r\ncontent-length: {}\r\nconnection: close\r\n", answer.status, answer.body.len());
                    for (key, value) in &answer.headers {
                        head.push_str(&format!("{key}: {value}\r\n"));
                    }
                    head.push_str("\r\n");
                    let _ = stream.write_all(head.as_bytes()).await;
                    let _ = stream.write_all(&answer.body).await;
                    let _ = stream.flush().await;
                });
            }
        });
        Mock { url, seen }
    }

    fn send_of(value: Value) -> Send {
        serde_json::from_value(value).unwrap()
    }

    // --- what it is configured with -------------------------------------------

    #[test]
    fn auto_mode_reads_the_key_and_project_and_api_mode_overrides_it() {
        assert_eq!(mode_of(None, "pho_sk_abc", "anything"), Ok(Mode::Beta));
        assert_eq!(mode_of(Some("auto"), "pho_ask_abc", "proj"), Ok(Mode::Beta));
        assert_eq!(mode_of(Some(""), "secret", "pho_prj_01k9"), Ok(Mode::Beta));
        assert_eq!(mode_of(None, "a-spectrum-secret", "2f0c-uuid"), Ok(Mode::Stable));
        assert_eq!(mode_of(Some("stable_v1"), "pho_sk_abc", "pho_prj_x"), Ok(Mode::Stable));
        assert_eq!(mode_of(Some("BETA_V2"), "secret", "uuid"), Ok(Mode::Beta));
        assert!(mode_of(Some("v3"), "x", "y").is_err());
        assert_eq!(normal_base("https://api.photon.codes/v1/", Mode::Beta), "https://api.photon.codes");
        assert_eq!(normal_base("https://spectrum.photon.codes/", Mode::Stable), "https://spectrum.photon.codes");
    }

    #[tokio::test]
    async fn configure_picks_the_platform_and_its_default_address() {
        let (plugin, _) = plugin();
        let dir = scratch("configure");
        configure(&plugin, json!({ "api_key": "pho_sk_1" }), json!({ "project_id": "pho_prj_1" }), &dir).await;
        let config = plugin.config();
        assert_eq!((config.mode, config.base.as_str()), (Mode::Beta, BETA_API));
        configure(&plugin, json!({ "api_key": "secret" }), json!({ "project_id": "0b6f-1", "plan": "Business", "from_number": "+1 (555) 000-0009" }), &dir).await;
        let config = plugin.config();
        assert_eq!((config.mode, config.base.as_str(), config.plan, config.line.as_deref()), (Mode::Stable, STABLE_API, Some(Plan::Business), Some("+15550000009")));
        let bad = json!({ "channel": "c", "settings": { "project_id": "../etc" }, "secrets": { "api_key": "k" }, "data_dir": "" });
        assert_eq!(plugin.handle(method::CONFIGURE, bad).await.unwrap_err().code, code::INVALID_PARAMS);
        let bad = json!({ "channel": "c", "settings": { "project_id": "p1", "plan": "platinum" }, "secrets": { "api_key": "k" }, "data_dir": "" });
        assert_eq!(plugin.handle(method::CONFIGURE, bad).await.unwrap_err().code, code::INVALID_PARAMS);
    }

    #[test]
    fn the_manifest_is_valid_and_webhook_free() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/photon");
        let package = pill_plugin::manifest::Package::open(&dir).unwrap();
        let wrong = package.manifest.check(Some(&dir));
        assert!(wrong.is_empty(), "{wrong:?}");
        let manifest = &package.manifest;
        assert_eq!((manifest.id.as_str(), manifest.name.as_str(), manifest.spec), ("dev.pill.photon", "iMessage (Photon)", 2));
        assert_eq!(manifest.capabilities.inbound, Some(pill_plugin::manifest::Inbound::Socket));
        assert!(!manifest.permissions.public_webhook);
        assert!(!manifest.auth.iter().any(|field| field.kind == pill_plugin::manifest::AuthKind::WebhookSecret));
        assert!(!manifest.setup_note.clone().unwrap_or_default().to_lowercase().contains("webhook"));
    }

    // --- plans --------------------------------------------------------------------

    #[test]
    fn plans_are_named_loosely_and_the_setting_is_checked() {
        assert_eq!(plan_named("free"), Some(Plan::Free));
        assert_eq!(plan_named("plan_pro_monthly"), Some(Plan::Pro));
        assert_eq!(plan_named("Business"), Some(Plan::Business));
        assert_eq!(plan_named("ENTERPRISE"), Some(Plan::Enterprise));
        assert_eq!(plan_named("project"), None, "a word that only holds 'pro'");
        assert_eq!(plan_setting(Some("auto")), Ok(None));
        assert_eq!(plan_setting(None), Ok(None));
        assert_eq!(plan_setting(Some("pro")), Ok(Some(Plan::Pro)));
        assert!(plan_setting(Some("gold")).is_err());
    }

    fn unavailable(tier: &PluginTier) -> Vec<&str> {
        tier.unavailable.iter().map(|restriction| restriction.feature.as_str()).collect()
    }

    #[test]
    fn every_plan_says_what_it_allows_on_each_platform() {
        let free = tier_for(Some(Plan::Free), Mode::Beta, "api");
        assert_eq!((free.id.as_str(), free.label.as_str()), ("free", "Free — up to 25 shared assignments"));
        for feature in ["group_reply", "group_create", "dedicated_line", "per_phone_routing", "reaction", "edit", "delete"] {
            assert!(unavailable(&free).contains(&feature), "free on Beta lacks {feature}");
        }
        for feature in ["direct_dm", "media", "voice_note", "reply_to", "typing", "read_receipt"] {
            assert!(free.available.iter().any(|one| one == feature), "free has {feature}");
        }
        assert_eq!(free.restriction("reaction").unwrap().reason, BETA_LIMIT);
        assert!(free.refusal("group_reply").unwrap().contains("Business plan with a dedicated line"));
        let free_stable = tier_for(Some(Plan::Free), Mode::Stable, "api");
        assert!(free_stable.allows("reaction") && free_stable.allows("edit") && free_stable.allows("delete"));
        assert!(!free_stable.allows("group_create"));
        let pro = tier_for(Some(Plan::Pro), Mode::Stable, "config");
        assert_eq!((pro.id.as_str(), pro.label.as_str(), pro.source.as_str()), ("pro", "Pro — up to 100 shared assignments", "config"));
        assert!(!pro.allows("group_reply") && !pro.allows("dedicated_line"));
        let business = tier_for(Some(Plan::Business), Mode::Stable, "api");
        assert_eq!(business.label, "Business — dedicated line(s)");
        assert!(business.unavailable.is_empty());
        for feature in ["dedicated_line", "proactive_outbound", "group_reply", "group_create", "per_phone_routing", "reaction", "edit", "delete"] {
            assert!(business.available.iter().any(|one| one == feature), "business has {feature}");
        }
        let business_beta = tier_for(Some(Plan::Business), Mode::Beta, "api");
        assert_eq!(unavailable(&business_beta), vec!["reaction", "edit", "delete"]);
        assert!(business_beta.allows("group_create"));
        let enterprise = tier_for(Some(Plan::Enterprise), Mode::Stable, "api");
        assert_eq!((enterprise.id.as_str(), enterprise.label.as_str()), ("enterprise", "Enterprise"));
        let unknown = tier_for(None, Mode::Beta, "api");
        assert!(unknown.is_unknown());
        assert_eq!(unknown.label, "Plan pending detection");
        assert_eq!(unknown.available, vec!["direct_dm".to_owned()]);
    }

    #[test]
    fn lines_tell_the_plan_and_whether_a_line_must_be_named() {
        assert_eq!(Lines { shared: Some(true), assignments: Some(25), dedicated: None }.plan(), Some(Plan::Free));
        assert_eq!(Lines { shared: Some(true), assignments: Some(100), dedicated: None }.plan(), Some(Plan::Pro));
        let line = |n: usize| Line { id: format!("l{n}"), phone: format!("+1555000000{n}"), label: None, status: None };
        let two = Lines { shared: Some(false), assignments: None, dedicated: Some(vec![line(1), line(2)]) };
        assert_eq!(two.plan(), Some(Plan::Business));
        assert!(two.several());
        let many = Lines { shared: Some(false), assignments: None, dedicated: Some((0..51).map(line).collect()) };
        assert_eq!(many.plan(), Some(Plan::Enterprise));
        assert_eq!(Lines::default().plan(), None);
        let mut memory = Memory::new();
        memory.lines = two;
        let config = Config::default();
        assert_eq!(memory.tier(&config).id, "business");
        let config = Config { plan: Some(Plan::Free), ..Config::default() };
        assert_eq!(memory.tier(&config).source, "config", "the member's setting wins");
    }

    // --- Engine.IO, Socket.IO, protobuf, gRPC-Web ------------------------------------

    #[test]
    fn engine_io_and_socket_io_packets_are_read() {
        assert_eq!(packet(r#"0{"sid":"a","pingInterval":25000}"#), Packet::Open(json!({ "sid": "a", "pingInterval": 25000 })));
        assert_eq!(packet("2"), Packet::Ping);
        assert_eq!(packet("3"), Packet::Pong);
        assert_eq!(packet("1"), Packet::Close);
        assert_eq!(packet(r#"40{"sid":"x"}"#), Packet::Connect(json!({ "sid": "x" })));
        assert_eq!(packet("41"), Packet::Disconnect);
        assert_eq!(packet(r#"430[{"ok":true,"startSeq":7}]"#), Packet::Ack { id: 0, data: json!([{ "ok": true, "startSeq": 7 }]) });
        assert_eq!(packet(r#"42["delivery",{"type":"x"},{"seq":3}]"#), Packet::Event { id: None, data: json!(["delivery", { "type": "x" }, { "seq": 3 }]) });
        assert_eq!(packet(r#"42/admin,12["e"]"#), Packet::Event { id: Some(12), data: json!(["e"]) });
        assert_eq!(packet(r#"44{"message":"no"}"#), Packet::ConnectError(json!({ "message": "no" })));
        assert_eq!(packet("6"), Packet::Other);
        // A character of more than one byte never panics the stream.
        assert_eq!(packet("4é…"), Packet::Other);
        assert_eq!(packet("é"), Packet::Other);
        assert_eq!(packet("42é"), Packet::Event { id: None, data: Value::Null });
    }

    #[test]
    fn protobuf_goes_there_and_back() {
        let mut inner = Vec::new();
        pb::string(&mut inner, 1, "m-0");
        let mut message = Vec::new();
        pb::string(&mut message, 1, "any;-;+15550000001");
        pb::string(&mut message, 2, "héllo");
        pb::message(&mut message, 3, &inner);
        pb::uint(&mut message, 7, 300);
        pb::uint(&mut message, 8, u64::MAX);
        pb::boolean(&mut message, 9, true);
        pb::string(&mut message, 100, "key-1");
        pb::string(&mut message, 92, "a");
        pb::string(&mut message, 92, "b");
        let read = pb::Msg::decode(&message).unwrap();
        assert_eq!(read.str(1).as_deref(), Some("any;-;+15550000001"));
        assert_eq!(read.str(2).as_deref(), Some("héllo"));
        assert_eq!(read.msg(3).unwrap().str(1).as_deref(), Some("m-0"));
        assert_eq!((read.uint(7), read.uint(8)), (Some(300), Some(u64::MAX)));
        assert!(read.flag(9) && !read.flag(10) && !read.has(10));
        assert_eq!(read.str(100).as_deref(), Some("key-1"));
        assert_eq!(read.strs(92), vec!["a".to_owned(), "b".to_owned()]);
        assert!(pb::Msg::decode(&message[..message.len() - 1]).is_err(), "cut short");
        assert!(pb::Msg::decode(&[0x0b]).is_err(), "a wire type it does not take");
        // Fixed widths are read and skipped.
        let fixed = [0x09, 1, 0, 0, 0, 0, 0, 0, 0, 0x15, 2, 0, 0, 0];
        let read = pb::Msg::decode(&fixed).unwrap();
        assert_eq!((read.uint(1), read.uint(2)), (Some(1), Some(2)));
    }

    #[test]
    fn grpc_web_frames_and_trailers_are_read() {
        assert_eq!(framed(&[1, 2, 3]), vec![0, 0, 0, 0, 3, 1, 2, 3]);
        let error = grpc_status("grpc-status: 7\r\ngrpc-message: shared%20line\r\n");
        assert_eq!((error.status, error.message.as_str(), error.code.as_deref(), error.retryable), (7, "shared line", None, None));
        assert_eq!(grpc_status("Grpc-Status:0\r\n").status, 0);
        assert_eq!(grpc_status("nothing").status, 2);
        let error = grpc_status("grpc-status: 6\r\nerror-code: duplicateMessage\r\nx-retryable: false\r\nerror-context-message-guid: g-0\r\nretry-after: 2\r\n");
        assert_eq!((error.code.as_deref(), error.retryable, error.retry_after_ms), (Some("duplicateMessage"), Some(false), Some(2000)));
        assert_eq!(error.context, vec![("message-guid".to_owned(), "g-0".to_owned())]);
        let mut headers = HeaderMap::new();
        headers.insert("grpc-status", "8".parse().unwrap());
        headers.insert("error-code", "dailyLimitExceeded".parse().unwrap());
        headers.insert("x-retryable", "true".parse().unwrap());
        let error = grpc_status_of(&headers).unwrap();
        assert_eq!((error.status, error.code.as_deref(), error.retryable), (8, Some("dailyLimitExceeded"), Some(true)));
        assert!(grpc_status_of(&HeaderMap::new()).is_none());
        assert_eq!(chat_of("any;-;+15550000001"), Some((false, "+15550000001".into())));
        assert_eq!(chat_of("iMessage;+;chat42"), Some((true, "chat42".into())));
        assert_eq!(chat_of("nonsense"), None);
        assert_eq!(chat_guid(&Recipient::Group("chat42".into())), "any;+;chat42");
        assert_eq!(reaction_kind("❤️"), (0, None));
        assert_eq!(reaction_kind("👍"), (1, None));
        assert_eq!(reaction_kind("question"), (5, None));
        assert_eq!(reaction_kind("🎉"), (6, Some("🎉".into())));
    }

    #[test]
    fn photon_refusals_are_plan_aware() {
        let mut headers = HeaderMap::new();
        headers.insert("retry-after", "7".parse().unwrap());
        let limited = beta_refusal(429, &headers, &json!({ "code": "RATE_LIMITED", "title": "Too many" })).unwrap();
        assert_eq!((limited.code, limited.data), (code::RATE_LIMITED, Some(json!({ "retry_after_ms": 7000 }))));
        let none = HeaderMap::new();
        assert_eq!(beta_refusal(401, &none, &json!({ "code": "NOT_AUTHENTICATED" })).unwrap().code, code::AUTH_FAILED);
        let group = beta_refusal(422, &none, &json!({ "code": "SHARED_LINE_GROUP_UNSUPPORTED" })).unwrap();
        assert_eq!(group.code, code::REFUSED);
        assert!(group.message.contains("Business plan"));
        assert_eq!(beta_refusal(403, &none, &json!({ "code": "SHARED_LINE_INBOUND_REQUIRED" })).unwrap().code, code::REFUSED);
        assert!(beta_refusal(403, &none, &json!({ "code": "SHARED_LINE_NOT_ASSIGNED" })).unwrap().message.contains("assigned"));
        assert_eq!(beta_refusal(402, &none, &json!({ "code": "BILLING_SUSPENDED" })).unwrap().code, code::REFUSED);
        assert_eq!(beta_refusal(422, &none, &json!({ "code": "OPERATION_UNAVAILABLE" })).unwrap().code, code::NOT_SUPPORTED);
        assert!(beta_refusal(202, &none, &json!({})).is_none());
        assert_eq!(beta_refusal(403, &none, &json!({ "code": "RESOURCE_MISMATCH" })).unwrap().code, code::REFUSED);
        assert_eq!(beta_refusal(409, &none, &json!({ "code": "SENDER_NOT_SENDABLE" })).unwrap().code, code::REFUSED);
        assert_eq!(beta_refusal(409, &none, &json!({ "code": "SPACE_NOT_SENDABLE" })).unwrap().code, code::REFUSED);
        assert_eq!(grpc_refusal(&GrpcError::new(16, "expired")).code, code::AUTH_FAILED);
        assert_eq!(grpc_refusal(&GrpcError::new(9, "shared line does not support groups")).code, code::REFUSED);
        assert_eq!(grpc_refusal(&GrpcError::new(8, "slow down")).data, Some(json!({ "retry_after_ms": 5000 })));
        assert_eq!(grpc_refusal(&GrpcError::new(12, "")).code, code::NOT_SUPPORTED);
        // Photon's own codes, in plain words; a daily limit gives no made-up wait.
        let coded = |status: u32, code: &str| GrpcError { code: Some(code.into()), ..GrpcError::new(status, "") };
        let daily = grpc_refusal(&coded(8, "dailyLimitExceeded"));
        assert_eq!((daily.code, daily.data), (code::RATE_LIMITED, None));
        assert!(daily.message.contains("daily sending limit"));
        assert!(grpc_refusal(&coded(8, "newContactThrottled")).message.contains("new people"));
        assert!(grpc_refusal(&coded(9, "recipientCoolingDown")).message.contains("cooling down"));
        assert_eq!(grpc_refusal(&coded(8, "burstRateExceeded")).data, Some(json!({ "retry_after_ms": 5000 })));
        assert_eq!(grpc_refusal(&coded(7, "recipientLocked")).code, code::REFUSED);
        assert_eq!(grpc_refusal(&coded(5, "messageNotFound")).data, Some(json!({ "not_found": true })));
        // x-retryable chooses between "may have gone" and "did not go".
        let retryable = |status: u32, retryable: bool| GrpcFail::Status(GrpcError { retryable: Some(retryable), ..GrpcError::new(status, "") });
        assert!(matches!(stable_outcome(retryable(2, true)), Outcome::Uncertain(_)));
        assert!(matches!(stable_outcome(retryable(14, false)), Outcome::Fail(_)));
        assert!(matches!(stable_outcome(GrpcFail::Status(GrpcError::new(14, ""))), Outcome::Uncertain(_)));
        assert!(matches!(stable_outcome(GrpcFail::Status(coded(8, "dailyLimitExceeded"))), Outcome::Fail(Fail { code: code::RATE_LIMITED, .. })));
        let duplicate = GrpcError { context: vec![("message-guid".into(), "g-0".into())], ..coded(6, "duplicateMessage") };
        assert!(matches!(stable_outcome(GrpcFail::Status(duplicate)), Outcome::Duplicate(Some(guid)) if guid == "g-0"));
        assert!(!transient(&retryable(14, false)) && transient(&retryable(3, true)) && !transient(&GrpcFail::Status(GrpcError::new(11, ""))));
        let tier = tier_for(Some(Plan::Free), Mode::Stable, "api");
        assert!(on_plan(fail(code::REFUSED, "no groups"), &tier).message.contains("Free — up to 25"));
        assert_eq!(on_plan(fail(code::PROVIDER, "down"), &tier).message, "down");
    }

    // --- reading Beta -------------------------------------------------------------

    fn beta_object(content: Value) -> Value {
        json!({
            "id": "pho_msg_1", "platform": "imessage", "status": "received", "content": content,
            "createdAt": "2026-12-01T10:00:00Z", "parentMessageId": "pho_msg_0",
            "sentBy": { "id": "pho_usr_h", "kind": "human", "handle": "+1 555 000 0001", "metadata": { "displayName": "Ada" } },
            "receivedBy": { "id": "pho_usr_a", "kind": "agent", "handle": "+15550000002" },
            "space": { "id": "pho_spc_1", "kind": "direct" }
        })
    }

    fn received(read: Read) -> Received {
        match read {
            Read::Message { received, .. } => *received,
            other => panic!("not a message: {other:?}"),
        }
    }

    #[test]
    fn a_beta_message_is_read_with_its_files_by_reference() {
        let event = json!({ "type": "message.received", "data": { "object": beta_object(json!({ "type": "group", "parts": [
            { "type": "text", "format": "plain", "text": "look" },
            { "type": "attachment", "attachmentId": "pho_att_1" },
            { "type": "voice", "attachmentId": "pho_att_2" }
        ] })) } });
        let read = beta_event(&event, &|_| false);
        let Read::Message { received, key, space, .. } = read else { panic!() };
        assert_eq!(received.from, Target { kind: Address::Phone, address: "+15550000001".into() });
        assert_eq!(received.id.as_deref(), Some("pho_msg_1"));
        assert_eq!(received.reply_to.as_deref(), Some("pho_msg_0"));
        assert_eq!(received.from_name.as_deref(), Some("Ada"));
        assert_eq!(received.at, millis("2026-12-01T10:00:00Z").unwrap());
        let kinds: Vec<PartKind> = received.parts.iter().map(|part| part.kind).collect();
        assert_eq!(kinds, vec![PartKind::Text, PartKind::File, PartKind::VoiceNote]);
        assert_eq!(received.parts[1].media_ref.as_deref(), Some("photon:beta:pho_att_1"));
        assert_eq!(received.parts[1].url, None);
        assert_eq!(key, "+15550000001");
        assert_eq!(space, Some((Some("+15550000001".into()), Space { id: "pho_spc_1".into(), sender: "pho_usr_a".into() })));
        // A group is keyed by its space.
        let mut object = beta_object(json!({ "type": "text", "format": "plain", "text": "all" }));
        object["space"] = json!({ "id": "pho_spc_9", "kind": "group", "name": "Family" });
        let group = received_of(beta_message(&object, &|_| false));
        let talk = group.conversation.unwrap();
        assert_eq!((talk.kind, talk.key.as_deref(), talk.name.as_deref()), (ConversationKind::Group, Some("group:pho_spc_9"), Some("Family")));
        assert_eq!(MediaRef::parse("photon:beta:pho_att_1").unwrap(), MediaRef::Beta("pho_att_1".into()));
        assert!(MediaRef::parse("photon:beta:../x").is_err());
        assert!(MediaRef::parse("https://evil.example/x").is_err());
    }

    #[test]
    fn beta_typing_statuses_reads_edits_and_our_own() {
        let typing = beta_message(&beta_object(json!({ "type": "typing", "active": true })), &|_| false);
        assert!(matches!(typing, Read::Typing(Typing { on: true, .. })));
        let stopped = beta_message(&beta_object(json!({ "type": "space.typing.update", "typing": false })), &|_| false);
        assert!(matches!(stopped, Read::Typing(Typing { on: false, .. })));
        let native = received_of(beta_message(&beta_object(json!({ "type": "reaction", "kind": "native", "reaction": "love" })), &|_| false));
        assert_eq!((native.event, native.parts[0].emoji.as_deref(), native.parts[0].to.as_deref()), (InboundEvent::Reaction, Some("❤️"), Some("pho_msg_0")));
        let emoji = received_of(beta_message(&beta_object(json!({ "type": "reaction", "kind": "emoji", "reaction": "🎉" })), &|_| false));
        assert_eq!(emoji.parts[0].emoji.as_deref(), Some("🎉"));
        let mut unsent = beta_object(json!({ "type": "text", "format": "plain", "text": "oops" }));
        unsent["deletedAt"] = json!("2026-12-01T10:01:00Z");
        assert!(matches!(beta_message(&unsent, &|_| false), Read::Nothing(_)), "a message unsent is never a new one");
        let mut ours = beta_object(json!({ "type": "text", "format": "plain", "text": "x" }));
        ours["sentBy"] = json!({ "id": "pho_usr_a", "kind": "agent", "handle": "+15550000002" });
        assert!(matches!(beta_message(&ours, &|_| false), Read::Nothing(_)));
        let delivered = beta_event(&json!({ "type": "message.delivered", "data": { "object": ours.clone() } }), &|_| false);
        assert!(matches!(delivered, Read::Status(Status { state: DeliveryState::Delivered, ref id, .. }) if id == "pho_msg_1"));
        let mut failed = ours.clone();
        failed["failure"] = json!({ "code": "UNDELIVERABLE", "message": "not on iMessage" });
        match beta_event(&json!({ "type": "message.failed", "data": { "object": failed } }), &|_| false) {
            Read::Status(status) => assert_eq!((status.state, status.error.as_deref()), (DeliveryState::Failed, Some("not on iMessage (UNDELIVERABLE)"))),
            other => panic!("{other:?}"),
        }
        let read = json!({ "type": "space.reads.updated", "data": { "spaceId": "pho_spc_1", "read": { "userId": "pho_usr_h", "lastReadMessageId": "pho_msg_out", "readAt": "2026-12-01T10:00:00Z" } } });
        assert!(matches!(beta_event(&read, &|_| false), Read::Status(Status { state: DeliveryState::Read, .. })));
        assert!(matches!(beta_event(&read, &|id| id == "pho_usr_h"), Read::Nothing(_)), "our own read");
        let edited = received(beta_event(&json!({ "type": "message.updated", "data": { "object": beta_object(json!({ "type": "text", "format": "plain", "text": "fixed" })) } }), &|_| false));
        assert_eq!(edited.event, InboundEvent::Edit);
        assert!(edited.id.unwrap().starts_with("pho_msg_1:edit:"));
        assert_eq!(edited.parts[0].to.as_deref(), Some("pho_msg_1"));
        let unsent = received(beta_event(&json!({ "type": "message.deleted", "data": { "object": beta_object(json!({ "type": "text", "format": "plain", "text": "x" })) } }), &|_| false));
        assert_eq!((unsent.event, unsent.id.as_deref()), (InboundEvent::Unsend, Some("pho_msg_1:unsend")));
        assert!(matches!(beta_event(&json!({ "type": "webhook.ping" }), &|_| false), Read::Nothing(_)));
    }

    // --- reading Stable -----------------------------------------------------------

    fn stamp(seconds: u64) -> Vec<u8> {
        let mut out = Vec::new();
        pb::uint(&mut out, 1, seconds);
        out
    }

    fn address(text: &str, service: u64) -> Vec<u8> {
        let mut out = Vec::new();
        pb::string(&mut out, 1, text);
        pb::uint(&mut out, 2, service);
        out
    }

    fn stable_received(chat: &str, guid: &str, text: &str, extra: impl Fn(&mut Vec<u8>)) -> Vec<u8> {
        let mut content = Vec::new();
        pb::string(&mut content, 1, text);
        let mut message = Vec::new();
        pb::string(&mut message, 1, guid);
        pb::message(&mut message, 2, &content);
        pb::message(&mut message, 10, &stamp(1_764_583_200));
        pb::message(&mut message, 20, &address("+15550000001", 1));
        extra(&mut message);
        let mut received = Vec::new();
        pb::message(&mut received, 1, &message);
        let mut event = Vec::new();
        pb::string(&mut event, 1, chat);
        pb::message(&mut event, 10, &received);
        event
    }

    fn change(chat: &str, field: u32, inner: &[u8], from_me: bool) -> pb::Msg {
        let mut event = Vec::new();
        pb::string(&mut event, 1, chat);
        pb::message(&mut event, 2, &stamp(1_764_583_200));
        pb::message(&mut event, 3, &address("+15550000001", 1));
        pb::boolean(&mut event, 4, from_me);
        pb::message(&mut event, field, inner);
        pb::Msg::decode(&event).unwrap()
    }

    #[test]
    fn stable_messages_and_changes_are_read() {
        let event = stable_received("any;-;+15550000001", "m-1", "hi \u{fffc}", |message| {
            let mut file = Vec::new();
            pb::string(&mut file, 1, "att-1");
            pb::string(&mut file, 3, "IMG_1.HEIC");
            pb::string(&mut file, 4, "image/heic");
            pb::uint(&mut file, 6, 1234);
            let mut hidden = Vec::new();
            pb::string(&mut hidden, 1, "att-hidden");
            pb::boolean(&mut hidden, 9, true);
            let mut content = Vec::new();
            pb::string(&mut content, 1, "hi \u{fffc}");
            pb::message(&mut content, 2, &file);
            pb::message(&mut content, 2, &hidden);
            pb::message(message, 2, &content);
            pb::string(message, 71, "m-0");
        });
        let Read::Message { received, key, route, .. } = stable_event(&pb::Msg::decode(&event).unwrap(), "shared") else { panic!() };
        assert_eq!((received.id.as_deref(), key.as_str(), route.as_deref()), (Some("m-1"), "+15550000001", Some("shared")));
        assert_eq!(received.parts[0].text.as_deref(), Some("hi"));
        assert_eq!(received.parts.len(), 2, "the hidden file is left out");
        assert_eq!(received.parts[1].kind, PartKind::Image);
        assert_eq!(received.parts[1].media_ref.as_deref(), Some("photon:stable:shared:att-1"));
        assert_eq!(received.parts[1].size, Some(1234));
        assert_eq!(received.reply_to.as_deref(), Some("m-0"));
        assert_eq!(received.at, 1_764_583_200_000);
        assert_eq!(received.transport, Some(Transport::Rich));
        // A tapback message, a group, SMS and our own.
        let tapback = stable_received("any;+;chat42", "t-1", "Liked “hi”", |message| {
            pb::string(message, 80, "m-1");
            let mut reaction = Vec::new();
            pb::uint(&mut reaction, 1, 1);
            pb::message(message, 82, &reaction);
            pb::message(message, 20, &address("+15550000003", 2));
        });
        let tapback = received_of(stable_event(&pb::Msg::decode(&tapback).unwrap(), "line-1"));
        assert_eq!((tapback.event, tapback.parts[0].emoji.as_deref(), tapback.parts[0].to.as_deref()), (InboundEvent::Reaction, Some("👍"), Some("m-1")));
        assert_eq!(tapback.conversation.unwrap().key.as_deref(), Some("group:chat42"));
        assert_eq!(tapback.from.address, "+15550000003");
        assert_eq!(tapback.transport, Some(Transport::Basic));
        let ours = stable_received("any;-;+15550000001", "o-1", "mine", |message| pb::boolean(message, 21, true));
        assert!(matches!(stable_event(&pb::Msg::decode(&ours).unwrap(), "shared"), Read::Nothing(_)));
        // Changes by someone else.
        let mut edited = Vec::new();
        pb::string(&mut edited, 1, "m-1");
        let mut content = Vec::new();
        pb::string(&mut content, 1, "hi there");
        pb::message(&mut edited, 2, &content);
        let edit = received_of(stable_event(&change("any;-;+15550000001", 11, &edited, false), "shared"));
        assert_eq!((edit.event, edit.parts[0].text.as_deref(), edit.parts[0].to.as_deref()), (InboundEvent::Edit, Some("hi there"), Some("m-1")));
        let mut target = Vec::new();
        pb::string(&mut target, 1, "m-1");
        let unsend = received_of(stable_event(&change("any;-;+15550000001", 13, &target, false), "shared"));
        assert_eq!((unsend.event, unsend.id.as_deref()), (InboundEvent::Unsend, Some("m-1:unsend")));
        let mut added = target.clone();
        let mut reaction = Vec::new();
        pb::uint(&mut reaction, 1, 6);
        pb::string(&mut reaction, 2, "🎉");
        pb::message(&mut added, 3, &reaction);
        pb::string(&mut added, 4, "src-1");
        let react = received_of(stable_event(&change("any;-;+15550000001", 14, &added, false), "shared"));
        assert_eq!((react.event, react.id.as_deref(), react.parts[0].emoji.as_deref()), (InboundEvent::Reaction, Some("src-1"), Some("🎉")));
        assert!(matches!(stable_event(&change("any;-;+15550000001", 15, &added, false), "shared"), Read::Nothing(_)), "a tapback taken back");
        assert!(matches!(stable_event(&change("any;-;+15550000001", 12, &target, false), "shared"), Read::Status(Status { state: DeliveryState::Read, .. })));
        assert!(matches!(stable_event(&change("any;-;+15550000001", 14, &added, true), "shared"), Read::Nothing(_)), "our own tapback");
    }

    /// Rich says the sender is vouched for: an iMessage alone, never one
    /// whose service Photon left out or one unknown here.
    #[test]
    fn what_came_in_is_rich_only_as_an_imessage() {
        let read = |event: &[u8]| received_of(stable_event(&pb::Msg::decode(event).unwrap(), "shared")).transport;
        let changed = |by: Option<Vec<u8>>, field: u32| {
            let mut inner = Vec::new();
            pb::string(&mut inner, 1, "m-1");
            let mut event = Vec::new();
            pb::string(&mut event, 1, "iMessage;-;+15550000001");
            if let Some(by) = &by {
                pb::message(&mut event, 3, by);
            }
            pb::message(&mut event, field, &inner);
            read(&event)
        };
        for (service, transport) in [(1, Transport::Rich), (0, Transport::Basic), (2, Transport::Basic), (3, Transport::Basic), (9, Transport::Basic)] {
            let event = stable_received("any;-;+15550000001", "m-1", "hi", |message| pb::message(message, 20, &address("+15550000001", service)));
            assert_eq!(read(&event), Some(transport), "a message on service {service}");
            for change in [11, 13, 14] {
                assert_eq!(changed(Some(address("+15550000001", service)), change), Some(transport), "change {change} on service {service}");
            }
        }
        // No service, then no one named at all: the chat alone says who.
        let mut unsaid = Vec::new();
        pb::string(&mut unsaid, 1, "+15550000001");
        for by in [Some(unsaid), None] {
            for change in [11, 13, 14] {
                assert_eq!(changed(by.clone(), change), Some(Transport::Basic), "change {change} by {by:?}");
            }
            let mut content = Vec::new();
            pb::string(&mut content, 1, "hi");
            let mut message = Vec::new();
            pb::string(&mut message, 1, "m-1");
            pb::message(&mut message, 2, &content);
            if let Some(by) = &by {
                pb::message(&mut message, 20, by);
            }
            let listed = received_of(stable_message(&pb::Msg::decode(&message).unwrap(), "iMessage;-;+15550000001", "shared"));
            assert_eq!((listed.from.address.as_str(), listed.transport), ("+15550000001", Some(Transport::Basic)), "by {by:?}");
        }
        // Beta: by its platform, edits and unsends too.
        let text = json!({ "type": "text", "format": "plain", "text": "hi" });
        for kind in ["message.received", "message.updated", "message.deleted"] {
            let on = |platform: Option<&str>| {
                let mut object = beta_object(text.clone());
                match platform {
                    Some(platform) => object["platform"] = json!(platform),
                    None => drop(object.as_object_mut().unwrap().remove("platform")),
                }
                beta_event(&json!({ "type": kind, "data": { "object": object } }), &|_| false)
            };
            assert_eq!(received_of(on(Some("imessage"))).transport, Some(Transport::Rich), "{kind}");
            assert_eq!(received_of(on(None)).transport, Some(Transport::Basic), "{kind} with no platform");
            assert!(matches!(on(Some("sms")), Read::Nothing(_)), "{kind} by SMS");
        }
    }

    fn received_of(read: Read) -> Received {
        received(read)
    }

    // --- Stable tokens and lines ------------------------------------------------------

    #[test]
    fn tokens_renew_at_eighty_percent_of_their_life() {
        let life = Duration::from_secs(100);
        let at = |ago: u64| Tokens { routes: Vec::new(), shared: true, issued: Instant::now().checked_sub(Duration::from_secs(ago)).unwrap(), life };
        assert!(!at(0).due(Instant::now()));
        assert!(!at(79).due(Instant::now()));
        assert!(at(81).due(Instant::now()));
    }

    #[test]
    fn tokens_are_read_and_a_send_picks_its_line() {
        let config = Config::default();
        let shared = tokens_of(&json!({ "succeed": true, "data": { "type": "shared", "token": "t", "expiresIn": 3600 } }), &config, Instant::now()).unwrap();
        assert_eq!(shared.routes, vec![Route { instance: "shared".into(), url: STABLE_SHARED.into(), token: "t".into(), phone: None }]);
        assert_eq!(shared.life, Duration::from_secs(3600));
        assert_eq!(pick_route(&shared, None, None).unwrap().instance, "shared");
        let said = json!({ "succeed": true, "data": { "type": "dedicated", "expiresIn": 60,
            "auth": { "inst-a": "ta", "inst-b": "tb", "evil.host/x": "tx" }, "numbers": { "inst-a": "+15550000011", "inst-b": "+1 555 000 0012" } } });
        let dedicated = tokens_of(&said, &config, Instant::now()).unwrap();
        assert_eq!(dedicated.routes.len(), 2, "a line id that is no host name is skipped");
        assert_eq!(dedicated.routes[0].url, "https://inst-a.imsg.photon.codes");
        assert_eq!(pick_route(&dedicated, Some("+15550000012"), None).unwrap().instance, "inst-b");
        assert_eq!(pick_route(&dedicated, None, Some("inst-a")).unwrap().instance, "inst-a", "the line a conversation came in on");
        let ambiguous = pick_route(&dedicated, None, None).unwrap_err();
        assert_eq!(ambiguous.code, code::REFUSED);
        assert!(ambiguous.message.contains("from_number"));
        assert_eq!(pick_route(&dedicated, Some("+15559999999"), None).unwrap_err().code, code::REFUSED);
        assert_eq!(listen_routes(&dedicated).len(), 2, "every line is listened on, whatever from_number says");
        assert!(tokens_of(&json!({ "data": { "type": "other" } }), &config, Instant::now()).is_err());
    }

    // --- against stand-ins -------------------------------------------------------------

    fn beta_handler(plan: Arc<Mutex<&'static str>>) -> Handler {
        Arc::new(move |req: &Req| {
            let path = req.path.trim_start_matches("/v1/projects/pho_prj_test");
            match (req.method.as_str(), path) {
                ("GET", "") => reply(200, json!({ "id": "pho_prj_test" })),
                ("GET", "/platforms/imessage") => match *locked(&plan) {
                    "free" => reply(200, json!({ "mode": "shared", "maxUserAssignments": 25, "dedicatedLineAvailableNow": false })),
                    _ => reply(200, json!({ "mode": "dedicated", "dedicatedLineAvailableNow": true })),
                },
                ("GET", "/billing/subscriptions") => match *locked(&plan) {
                    "free" => reply(403, json!({ "code": "INSUFFICIENT_SCOPE" })),
                    // A voice plan never says the iMessage plan.
                    _ => reply(200, json!({ "subscriptions": [
                        { "id": "s0", "category": "voice", "planId": "plan_enterprise", "entitlements": [] },
                        { "id": "s1", "category": "messaging", "planId": "plan_business", "entitlements": [{ "featureKey": "imessage_dedicated_lines.can_purchase", "value": "true" }] }
                    ] })),
                },
                ("GET", path) if path.starts_with("/platforms/resources") => {
                    assert!(path.contains("ability=imessage") && path.contains("state=active"), "{path}");
                    let line = |n: u32| json!({ "id": format!("pho_res_{n}"), "type": "cosmos_line", "state": "active", "abilities": ["imessage", "sms"], "detail": { "phoneNumber": format!("+1555000000{n}") }, "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-01T00:00:00Z", "projectId": "pho_prj_test" });
                    match (*locked(&plan), path.contains("pageToken=p2")) {
                        ("one", _) => reply(200, json!({ "resources": [line(2)] })),
                        // Two lines, a page each.
                        (_, false) => reply(200, json!({ "resources": [line(2)], "nextPageToken": "p2" })),
                        (_, true) => reply(200, json!({ "resources": [line(3)] })),
                    }
                }
                ("GET", path) if path.starts_with("/spaces?") => {
                    if path.contains("participantHandle=%2B15550000001") {
                        reply(200, json!({ "items": [{ "id": "pho_spc_1", "kind": "direct", "participantIds": ["pho_usr_a", "pho_usr_h"] }] }))
                    } else {
                        reply(200, json!({ "items": [] }))
                    }
                }
                ("POST", "/users") => {
                    let handle = req.json()["handle"].as_str().unwrap_or_default().to_owned();
                    if handle == "+15550000002" {
                        reply(200, json!({ "id": "pho_usr_a", "kind": "agent", "handle": handle }))
                    } else {
                        reply(201, json!({ "id": "pho_usr_new", "kind": "human", "handle": handle }))
                    }
                }
                ("POST", "/spaces") => reply(201, json!({ "id": "pho_spc_new", "kind": "direct" })),
                ("GET", "/users/pho_usr_a") => reply(200, json!({ "id": "pho_usr_a", "kind": "agent", "handle": "+15550000002" })),
                ("GET", "/users/pho_usr_h") => reply(200, json!({ "id": "pho_usr_h", "kind": "human", "handle": "+15550000001" })),
                ("POST", "/attachments") => reply(201, json!({ "id": "pho_att_up", "contentType": "audio/mp4", "sizeBytes": 5 })),
                ("GET", "/attachments/pho_att_9") => reply(200, json!({ "id": "pho_att_9", "contentType": "image/jpeg", "filename": "photo.jpg", "sizeBytes": 5 })),
                ("GET", "/attachments/pho_att_9/content") => {
                    Reply { status: 200, headers: vec![("content-type".into(), "image/jpeg".into())], body: b"bytes".to_vec() }
                }
                ("POST", "/messages") => {
                    let body = req.json();
                    if body["parentMessageId"] == "pho_msg_gone" {
                        return reply(404, json!({ "code": "MESSAGE_NOT_FOUND", "status": 404 }));
                    }
                    match body.pointer("/content/text").and_then(Value::as_str) {
                        Some("slow") => Reply { status: 429, headers: vec![("retry-after".into(), "3".into()), ("content-type".into(), "application/problem+json".into())], body: br#"{"code":"RATE_LIMITED","status":429}"#.to_vec() },
                        _ => reply(202, json!({ "id": format!("pho_msg_out_{}", req.header("idempotency-key").unwrap_or("none")), "status": "accepted" })),
                    }
                }
                ("POST", path) if path.starts_with("/spaces/pho_spc_1/read") => Reply { status: 204, headers: Vec::new(), body: Vec::new() },
                ("GET", path) if path.starts_with("/messages?") => {
                    assert!(path.contains("includeDeleted=false"), "{path}");
                    let mut unsent = beta_object(json!({ "type": "text", "format": "plain", "text": "never mind" }));
                    unsent["id"] = json!("pho_msg_unsent");
                    unsent["deletedAt"] = json!("2026-12-01T10:01:00Z");
                    reply(200, json!({ "items": [beta_object(json!({ "type": "attachment", "attachmentId": "pho_att_9" })), unsent] }))
                }
                _ => reply(404, json!({ "code": "NOT_FOUND", "detail": path })),
            }
        })
    }

    async fn beta_plugin(name: &str, settings: Value) -> (Arc<Plugin>, Captured, Mock, Arc<Mutex<&'static str>>, PathBuf) {
        no_proxy();
        let plan = Arc::new(Mutex::new("business"));
        let mock = mock(beta_handler(plan.clone())).await;
        let (plugin, out) = plugin();
        let dir = scratch(name);
        let mut all = json!({ "project_id": "pho_prj_test", "base_url": format!("{}/v1", mock.url), "timeout_ms": 3000 });
        for (key, value) in settings.as_object().cloned().unwrap_or_default() {
            all[key] = value;
        }
        configure(&plugin, json!({ "api_key": "pho_sk_test" }), all, &dir).await;
        (plugin, out, mock, plan, dir)
    }

    #[tokio::test]
    async fn beta_sends_carry_photons_idempotency_key_and_never_repeat() {
        let (plugin, _, mock, _, _) = beta_plugin("beta-send", json!({})).await;
        let send = send_of(json!({ "to": { "kind": "phone", "address": "+15550000001" }, "parts": [{ "kind": "text", "text": "hello" }], "reply_to": "pho_msg_0", "idempotency_key": "k1" }));
        let sent = plugin.send(send.clone()).await.unwrap();
        assert_eq!(sent, json!({ "id": "pho_msg_out_k1", "state": "accepted" }));
        let posted = mock.requests("/v1/projects/pho_prj_test/messages");
        assert_eq!(posted.len(), 1);
        let req = &posted[0];
        assert_eq!(req.header("authorization"), Some("Bearer pho_sk_test"));
        assert_eq!(req.header("photon-version"), Some(PHOTON_VERSION));
        assert_eq!(req.header("idempotency-key"), Some("k1"));
        assert_eq!(req.json(), json!({ "spaceId": "pho_spc_1", "senderId": "pho_usr_a", "parentMessageId": "pho_msg_0", "content": { "type": "text", "format": "plain", "text": "hello" } }));
        // The same key again: answered from the journal, never sent twice.
        assert_eq!(plugin.send(send).await.unwrap()["id"], "pho_msg_out_k1");
        assert_eq!(mock.requests("/v1/projects/pho_prj_test/messages").len(), 1);
        // The space was found once and remembered.
        assert_eq!(mock.requests("/v1/projects/pho_prj_test/spaces?").len(), 1);
        // A voice note is uploaded (multipart/related, streamed), then sent.
        let voice = send_of(json!({ "to": { "kind": "phone", "address": "+15550000001" }, "parts": [{ "kind": "voice_note", "data": pill_plugin::base64_encode(b"audio"), "mime": "audio/mp4", "name": "note.m4a" }], "idempotency_key": "k2" }));
        assert_eq!(plugin.send(voice).await.unwrap()["state"], "accepted");
        let upload = &mock.requests("/v1/projects/pho_prj_test/attachments")[0];
        assert!(upload.header("content-type").unwrap().starts_with("multipart/related; boundary="));
        assert_eq!(upload.header("idempotency-key"), Some("k2:file"));
        let text = String::from_utf8_lossy(&upload.body);
        assert!(text.contains(r#""contentType":"audio/mp4""#) && text.contains(r#""sizeBytes":5"#) && text.contains("\r\n\r\naudio\r\n--"), "{text}");
        let sent = mock.requests("/v1/projects/pho_prj_test/messages").last().unwrap().json();
        assert_eq!(sent["content"], json!({ "type": "voice", "attachmentId": "pho_att_up" }));
        // Photon's rate limit, with when to try again.
        let slow = send_of(json!({ "to": { "kind": "phone", "address": "+15550000001" }, "parts": [{ "kind": "text", "text": "slow" }], "idempotency_key": "k3" }));
        let limited = plugin.send(slow).await.unwrap_err();
        assert_eq!((limited.code, limited.data), (code::RATE_LIMITED, Some(json!({ "retry_after_ms": 3000 }))));
        // Typing and read receipts.
        let typing = send_of(json!({ "to": { "kind": "phone", "address": "+15550000001" }, "parts": [{ "kind": "typing" }] }));
        plugin.send(typing).await.unwrap();
        assert_eq!(mock.requests("/v1/projects/pho_prj_test/messages").last().unwrap().json()["content"], json!({ "type": "typing", "active": true }));
        let read = send_of(json!({ "to": { "kind": "phone", "address": "+15550000001" }, "parts": [{ "kind": "read_receipt" }] }));
        plugin.send(read).await.unwrap();
        assert_eq!(mock.requests("/v1/projects/pho_prj_test/spaces/pho_spc_1/read")[0].path, "/v1/projects/pho_prj_test/spaces/pho_spc_1/read?actorId=pho_usr_a");
    }

    #[tokio::test]
    async fn beta_refuses_tapbacks_edits_and_unsend_as_stables_and_groups_on_a_shared_plan() {
        let (plugin, _, mock, _, _) = beta_plugin("beta-refuse", json!({ "plan": "free" })).await;
        let before = locked(&mock.seen).len();
        let reaction = send_of(json!({ "to": { "kind": "phone", "address": "+15550000001" }, "parts": [{ "kind": "reaction", "emoji": "👍", "to": "pho_msg_1" }] }));
        let refused = plugin.send(reaction).await.unwrap_err();
        assert_eq!(refused.code, code::NOT_SUPPORTED);
        assert!(refused.message.contains("Photon Stable 1.0"));
        let edit = json!({ "to": { "kind": "phone", "address": "+15550000001" }, "id": "pho_msg_out", "text": "fixed" });
        assert_eq!(plugin.handle(method::EDIT, edit).await.unwrap_err().code, code::NOT_SUPPORTED);
        let delete = json!({ "to": { "kind": "phone", "address": "+15550000001" }, "id": "pho_msg_out" });
        assert_eq!(plugin.handle(method::DELETE, delete).await.unwrap_err().code, code::NOT_SUPPORTED);
        let group = send_of(json!({ "to": { "kind": "group_id", "address": "group:pho_spc_9" }, "parts": [{ "kind": "text", "text": "all" }] }));
        let refused = plugin.send(group).await.unwrap_err();
        assert_eq!(refused.code, code::REFUSED);
        assert!(refused.message.contains("Free — up to 25 shared assignments") && refused.message.contains("Business"), "{}", refused.message);
        assert_eq!(locked(&mock.seen).len(), before, "nothing was asked of Photon");
    }

    #[tokio::test]
    async fn beta_health_reads_the_plan_and_wants_a_line_named_among_several() {
        let (plugin, _, _, plan, dir) = beta_plugin("beta-health", json!({})).await;
        let health = plugin.health().await;
        assert_eq!(health["state"], "degraded", "{health}");
        assert!(health["reason"].as_str().unwrap().contains("from_number"));
        assert_eq!(health["tier"]["id"], "business");
        assert!(health["tier"]["unavailable"].as_array().unwrap().iter().any(|one| one["feature"] == "reaction"));
        configure(&plugin, json!({ "api_key": "pho_sk_test" }), json!({ "project_id": "pho_prj_test", "base_url": plugin.config().base.clone(), "from_number": "+15550000002" }), &dir).await;
        assert_eq!(plugin.health().await["state"], "ok");
        *locked(&plan) = "free";
        configure(&plugin, json!({ "api_key": "pho_sk_other" }), json!({ "project_id": "pho_prj_test", "base_url": plugin.config().base.clone() }), &dir).await;
        let health = plugin.health().await;
        assert_eq!((health["state"].as_str(), health["tier"]["id"].as_str()), (Some("ok"), Some("free")), "{health}");
        // No key: needs setup, and Photon is never asked.
        let (bare, _) = super::tests::plugin();
        assert_eq!(bare.health().await["state"], "needs_setup");
    }

    #[tokio::test]
    async fn beta_files_are_fetched_by_reference_never_through_a_link() {
        let (plugin, _, _, _, dir) = beta_plugin("beta-fetch", json!({})).await;
        let dest = dir.join("staged");
        let fetched = plugin.fetch_media(FetchMedia { media_ref: "photon:beta:pho_att_9".into(), dest: dest.display().to_string(), max_bytes: 100 }).await.unwrap();
        assert_eq!(fetched, json!({ "size": 5, "mime": "image/jpeg" }));
        assert_eq!(std::fs::read(&dest).unwrap(), b"bytes");
        let too_small = plugin.fetch_media(FetchMedia { media_ref: "photon:beta:pho_att_9".into(), dest: dest.display().to_string(), max_bytes: 2 }).await.unwrap_err();
        assert_eq!(too_small.code, code::REFUSED);
        #[cfg(unix)]
        {
            let target = dir.join("elsewhere");
            std::fs::write(&target, b"keep").unwrap();
            let link = dir.join("link");
            std::os::unix::fs::symlink(&target, &link).unwrap();
            let refused = plugin.fetch_media(FetchMedia { media_ref: "photon:beta:pho_att_9".into(), dest: link.display().to_string(), max_bytes: 100 }).await.unwrap_err();
            assert_eq!(refused.code, code::INVALID_PARAMS);
            assert_eq!(std::fs::read(&target).unwrap(), b"keep", "a link is never followed");
        }
        // Backfill reads the message list, and describes its files.
        let filled = plugin.backfill(Backfill { since: 0 }).await.unwrap();
        let part = &filled["received"][0]["parts"][0];
        assert_eq!((part["kind"].as_str(), part["mime"].as_str(), part["name"].as_str()), (Some("image"), Some("image/jpeg"), Some("photo.jpg")), "{filled}");
        assert_eq!(filled["received"].as_array().unwrap().len(), 1, "a message unsent is left out: {filled}");
        assert_eq!(plugin.backfill(Backfill { since: 0 }).await.unwrap()["received"], json!([]), "a repeat is given once");
    }

    #[tokio::test]
    async fn the_beta_stream_subscribes_from_its_cursor_and_resumes_after_a_drop() {
        no_proxy();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
        let subscribes: Arc<Mutex<Vec<Value>>> = Arc::default();
        let (server_seen, server_subscribes) = (seen.clone(), subscribes.clone());
        tokio::spawn(async move {
            let mut round = 0;
            while let Ok((stream, _)) = listener.accept().await {
                round += 1;
                let mut ws = Ws::server(Box::new(stream), Duration::from_secs(5), server_seen.clone()).await.unwrap();
                ws.send(r#"0{"sid":"s1","upgrades":[],"pingInterval":25000,"pingTimeout":20000,"maxPayload":1000000}"#).await.unwrap();
                assert_eq!(ws.read(Duration::from_secs(5)).await.unwrap().as_deref(), Some("40"));
                ws.send(r#"40{"sid":"n1"}"#).await.unwrap();
                let subscribe = ws.read(Duration::from_secs(5)).await.unwrap().unwrap();
                let Packet::Event { id: Some(0), data } = packet(&subscribe) else { panic!("{subscribe}") };
                // A fresh subscription starts at Photon's head (5); a resumed
                // one where it was asked to.
                let start = data[1]["startSeq"].as_u64().unwrap_or(0);
                locked(&server_subscribes).push(data);
                let ack = json!([{ "ok": true, "projectId": "pho_prj_test", "apiVersion": "2026-07-01", "connectionId": "c", "startSeq": if start == 0 { 5 } else { start } }]);
                ws.send(&format!("430{ack}")).await.unwrap();
                ws.send("2").await.unwrap();
                assert_eq!(ws.read(Duration::from_secs(5)).await.unwrap().as_deref(), Some("3"), "a ping is answered");
                if round == 1 {
                    let event = json!(["delivery", { "id": "evt_1", "type": "message.received", "apiVersion": "2026-07-01", "data": { "object": beta_object(json!({ "type": "text", "format": "plain", "text": "hi" })) } }, { "seq": 6, "replyExpected": false }]);
                    ws.send(&format!("42{event}")).await.unwrap();
                    // A replay at or under the cursor is handled once.
                    let again = json!(["delivery", { "id": "evt_1", "type": "message.received", "data": { "object": beta_object(json!({ "type": "text", "format": "plain", "text": "hi" })) } }, { "seq": 6 }]);
                    ws.send(&format!("42{again}")).await.unwrap();
                    ws.send("41").await.unwrap();
                } else {
                    // Held open until the test ends.
                    let _ = ws.read(Duration::from_secs(30)).await;
                }
            }
        });
        let (plugin, out) = plugin();
        let dir = scratch("beta-stream");
        configure(&plugin, json!({ "api_key": "pho_sk_test" }), json!({ "project_id": "pho_prj_test", "base_url": url, "stream_retry_ms": 50, "timeout_ms": 3000 }), &dir).await;
        plugin.start_inbound();
        eventually("the second subscription", || locked(&subscribes).len() >= 2).await;
        plugin.stop_inbound();
        let received = out.said(method::RECEIVED);
        assert_eq!(received.len(), 1, "{received:?}");
        assert_eq!((received[0]["id"].as_str(), received[0]["parts"][0]["text"].as_str()), (Some("pho_msg_1"), Some("hi")));
        let subscribes = locked(&subscribes).clone();
        assert_eq!(subscribes[0], json!(["subscribe", { "startSeq": 0, "apiVersion": PHOTON_VERSION }]));
        assert_eq!(subscribes[1], json!(["subscribe", { "startSeq": 6, "apiVersion": PHOTON_VERSION }]), "resumed from the delivery it handled");
        let (path, auth) = locked(&seen)[0].clone();
        assert_eq!(path, "/v1/projects/pho_prj_test/events/ws?EIO=4&transport=websocket");
        assert_eq!(auth, "Bearer pho_sk_test");
        let cursor: Cursor = serde_json::from_slice(&std::fs::read(dir.join("cursor.json")).unwrap()).unwrap();
        assert_eq!(cursor.beta, 6);
        assert!(cursor.last_at.is_some());
    }

    // --- Stable against a stand-in -----------------------------------------------------

    fn message_response(guid: &str) -> Vec<u8> {
        let mut message = Vec::new();
        pb::string(&mut message, 1, guid);
        let mut response = Vec::new();
        pb::message(&mut response, 1, &message);
        response
    }

    /// How the Stable stand-in behaves.
    #[derive(Clone)]
    struct Stand {
        /// How long its tokens live, in seconds.
        life: u64,
        /// Two dedicated lines (`inst-a`, `inst-b`) instead of a shared one.
        dedicated: bool,
        /// Where its event log ends for a catch-up; none refuses the replay
        /// with `refuse` (11, out of range, unless set).
        head: Option<u64>,
        refuse: u32,
        /// The live event's sequence and message GUID.
        live: (u64, &'static str),
    }

    impl Stand {
        fn life(life: u64) -> Stand {
            Stand { life, dedicated: false, head: Some(11), refuse: 11, live: (11, "m-1") }
        }
    }

    fn stable_handler(tokens: Arc<Mutex<u32>>, stand: Stand) -> Handler {
        let life = stand.life;
        Arc::new(move |req: &Req| {
            if req.path == "/projects/proj-1/imessage/tokens" {
                assert_eq!(req.header("authorization"), Some(format!("Basic {}", pill_plugin::base64_encode(b"proj-1:spectrum-secret")).as_str()));
                let mut count = locked(&tokens);
                *count += 1;
                if stand.dedicated {
                    return reply(200, json!({ "succeed": true, "data": { "type": "dedicated", "expiresIn": life,
                        "auth": { "inst-a": format!("ta-{count}"), "inst-b": format!("tb-{count}") }, "numbers": { "inst-a": "+15550000011", "inst-b": "+15550000012" } } }));
                }
                return reply(200, json!({ "succeed": true, "data": { "type": "shared", "token": format!("tok-{count}"), "expiresIn": life } }));
            }
            if req.path == "/projects/proj-1/billing/subscription" {
                return reply(200, json!({ "succeed": true, "data": { "tier": "pro", "status": "active", "cancel_at_period_end": false, "subscription_id": null, "customer_id": null } }));
            }
            if req.path == "/projects/proj-1/imessage/" {
                return reply(200, json!({ "succeed": true, "data": { "type": "shared" } }));
            }
            let Some(rpc) = req.path.strip_prefix("/photon.imessage.v1.") else { return reply(404, json!({})) };
            assert_eq!(req.header("content-type"), Some("application/grpc-web+proto"));
            let auth = req.header("authorization").unwrap_or_default().to_owned();
            let ask = req.grpc();
            match rpc {
                "MessageService/SendTextMessage" => {
                    if ask.str(2).as_deref() == Some("expired") && auth == "Bearer tok-1" {
                        return Reply { status: 200, headers: vec![("grpc-status".into(), "16".into()), ("grpc-message".into(), "token%20expired".into())], body: Vec::new() };
                    }
                    if ask.str(1).as_deref() == Some("any;-;+15550000004") {
                        return grpc_reply(&[], 5, "no such chat");
                    }
                    // An earlier try with this key went.
                    if ask.str(2).as_deref() == Some("dup") {
                        return grpc_reply_with(&[], 6, "duplicate", &[("error-code", "duplicateMessage"), ("x-retryable", "false"), ("error-context-message-guid", "g-first")]);
                    }
                    if ask.str(2).as_deref() == Some("dup-head") {
                        return Reply { status: 200, headers: vec![("grpc-status".into(), "6".into()), ("error-code".into(), "duplicateMessage".into()), ("x-retryable".into(), "false".into())], body: Vec::new() };
                    }
                    if ask.str(2).as_deref() == Some("daily") {
                        return grpc_reply_with(&[], 8, "limit", &[("error-code", "dailyLimitExceeded"), ("x-retryable", "false")]);
                    }
                    if ask.msg(3).and_then(|target| target.str(1)).as_deref() == Some("m-gone") {
                        return grpc_reply_with(&[], 5, "no such message", &[("error-code", "messageNotFound")]);
                    }
                    grpc_reply(&[message_response("g-1")], 0, "")
                }
                "ChatService/CreateChat" => {
                    let mut chat = Vec::new();
                    pb::string(&mut chat, 1, "iMessage;-;+15550000004");
                    let mut response = Vec::new();
                    pb::message(&mut response, 1, &chat);
                    grpc_reply(&[response], 0, "")
                }
                "MessageService/SetReaction" => grpc_reply(&[message_response("r-1")], 0, ""),
                "MessageService/EditMessage" => grpc_reply(&[message_response("m-1")], 0, ""),
                "MessageService/UnsendMessage" | "ChatService/SetTyping" | "ChatService/MarkChatRead" => grpc_reply(&[Vec::new()], 0, ""),
                "AttachmentService/UploadAttachment" => {
                    assert_eq!((ask.str(1).as_deref(), ask.bytes(2)), (Some("note.m4a"), Some(&b"audio"[..])));
                    let mut info = Vec::new();
                    pb::string(&mut info, 1, "att-up");
                    let mut response = Vec::new();
                    pb::message(&mut response, 1, &info);
                    grpc_reply(&[response], 0, "")
                }
                "MessageService/SendAttachmentMessage" => grpc_reply(&[message_response("g-2")], 0, ""),
                // A mini-app card: its message, and its session to update.
                "MessageService/SendCustomizedMiniAppMessage" | "MessageService/UpdateCustomizedMiniAppMessage" => {
                    let update = rpc.ends_with("UpdateCustomizedMiniAppMessage");
                    let mut response = message_response(if update { "card-2" } else { "card-1" });
                    let mut session = Vec::new();
                    pb::string(&mut session, 1, if update { "card-2" } else { "card-1" });
                    pb::string(&mut session, 2, "any;-;+15550000001");
                    pb::string(&mut session, 3, "sess-1");
                    pb::string(&mut session, 4, "card-1");
                    pb::message(&mut response, 2, &session);
                    grpc_reply(&[response], 0, "")
                }
                "AttachmentService/DownloadAttachment" => {
                    let mut info = Vec::new();
                    pb::string(&mut info, 4, "image/png");
                    pb::uint(&mut info, 6, 5);
                    let mut header = Vec::new();
                    pb::message(&mut header, 1, &info);
                    let mut first = Vec::new();
                    pb::message(&mut first, 1, &header);
                    let mut chunk = Vec::new();
                    pb::bytes(&mut chunk, 2, b"hel");
                    let mut rest = Vec::new();
                    pb::bytes(&mut rest, 2, b"lo");
                    grpc_reply(&[first, chunk, rest], 0, "")
                }
                "MessageService/SubscribeMessageEvents" => {
                    let mut frame = Vec::new();
                    pb::uint(&mut frame, 1, stand.live.0);
                    pb::message(&mut frame, 10, &stable_received("any;-;+15550000001", stand.live.1, "yo", |_| {}));
                    let mut heartbeat = Vec::new();
                    pb::message(&mut heartbeat, 99, &[]);
                    grpc_reply(&[heartbeat, frame], 0, "")
                }
                "EventService/CatchUpEvents" => match stand.head {
                    Some(head) => {
                        let mut complete = Vec::new();
                        pb::uint(&mut complete, 1, head);
                        let mut frame = Vec::new();
                        pb::message(&mut frame, 20, &complete);
                        grpc_reply(&[frame], 0, "")
                    }
                    None if stand.refuse == 16 => grpc_reply_with(&[], 16, "token expired", &[]),
                    None => grpc_reply_with(&[], stand.refuse, "cursor past retention", &[("x-retryable", "false")]),
                },
                "MessageService/ListRecentMessages" => grpc_reply(&[Vec::new()], 0, ""),
                other => grpc_reply(&[], 12, &format!("{other} is not here")),
            }
        })
    }

    async fn stable_plugin(name: &str, stand: Stand, settings: Value) -> (Arc<Plugin>, Captured, Mock, Arc<Mutex<u32>>, PathBuf) {
        no_proxy();
        let tokens = Arc::new(Mutex::new(0));
        let mock = mock(stable_handler(tokens.clone(), stand)).await;
        let (plugin, out) = plugin();
        let dir = scratch(name);
        let mut all = json!({ "project_id": "proj-1", "base_url": mock.url, "imessage_url": mock.url, "timeout_ms": 3000, "stream_retry_ms": 50 });
        for (key, value) in settings.as_object().cloned().unwrap_or_default() {
            all[key] = value;
        }
        configure(&plugin, json!({ "api_key": "spectrum-secret" }), all, &dir).await;
        assert_eq!(plugin.config().mode, Mode::Stable);
        (plugin, out, mock, tokens, dir)
    }

    #[tokio::test]
    async fn stable_speaks_grpc_web_for_every_feature() {
        let (plugin, _, mock, tokens, dir) = stable_plugin("stable-send", Stand::life(3600), json!({})).await;
        let to = json!({ "kind": "phone", "address": "+15550000001" });
        let sent = plugin.send(send_of(json!({ "to": to, "parts": [{ "kind": "text", "text": "hello" }], "reply_to": "m-0", "idempotency_key": "s1" }))).await.unwrap();
        assert_eq!(sent, json!({ "id": "g-1", "state": "accepted" }));
        let req = mock.requests("/photon.imessage.v1.MessageService/SendTextMessage").remove(0);
        assert_eq!((req.header("authorization"), req.header("x-idempotency-key"), req.header("x-grpc-web")), (Some("Bearer tok-1"), Some("s1"), Some("1")));
        let ask = req.grpc();
        assert_eq!((ask.str(1).as_deref(), ask.str(2).as_deref(), ask.str(100).as_deref()), (Some("any;-;+15550000001"), Some("hello"), Some("s1")));
        assert_eq!(ask.msg(3).unwrap().str(1).as_deref(), Some("m-0"));
        // A tapback, an edit, an unsend, typing and a read receipt.
        let reacted = plugin.send(send_of(json!({ "to": to, "parts": [{ "kind": "reaction", "emoji": "👍", "to": "m-1" }] }))).await.unwrap();
        assert_eq!(reacted["state"], "accepted");
        let ask = mock.requests("/photon.imessage.v1.MessageService/SetReaction").remove(0).grpc();
        assert_eq!(ask.msg(1).unwrap().str(2).as_deref(), Some("m-1"));
        assert_eq!((ask.msg(2).unwrap().uint(1), ask.flag(3)), (Some(1), true));
        plugin.handle(method::EDIT, json!({ "to": to, "id": "g-1", "text": "hello again" })).await.unwrap();
        let ask = mock.requests("/photon.imessage.v1.MessageService/EditMessage").remove(0).grpc();
        assert_eq!((ask.msg(1).unwrap().str(2).as_deref(), ask.str(2).as_deref()), (Some("g-1"), Some("hello again")));
        plugin.handle(method::DELETE, json!({ "to": to, "id": "g-1" })).await.unwrap();
        assert_eq!(mock.requests("/photon.imessage.v1.MessageService/UnsendMessage").remove(0).grpc().msg(1).unwrap().str(2).as_deref(), Some("g-1"));
        plugin.send(send_of(json!({ "to": to, "parts": [{ "kind": "typing" }] }))).await.unwrap();
        assert!(mock.requests("/photon.imessage.v1.ChatService/SetTyping").remove(0).grpc().flag(2));
        plugin.send(send_of(json!({ "to": to, "parts": [{ "kind": "read_receipt" }] }))).await.unwrap();
        assert_eq!(mock.requests("/photon.imessage.v1.ChatService/MarkChatRead").len(), 1);
        // A voice note: uploaded in one streamed frame, then sent as audio.
        let voice = send_of(json!({ "to": to, "parts": [{ "kind": "voice_note", "data": pill_plugin::base64_encode(b"audio"), "mime": "audio/mp4", "name": "note.m4a" }], "idempotency_key": "s2" }));
        assert_eq!(plugin.send(voice).await.unwrap()["id"], "g-2");
        let ask = mock.requests("/photon.imessage.v1.MessageService/SendAttachmentMessage").remove(0).grpc();
        assert_eq!((ask.msg(2).unwrap().str(2).as_deref(), ask.flag(5)), (Some("att-up"), true));
        // A 1:1 Photon does not know yet is made first.
        let fresh = send_of(json!({ "to": { "kind": "phone", "address": "+15550000004" }, "parts": [{ "kind": "text", "text": "hi" }] }));
        plugin.send(fresh).await.unwrap();
        assert_eq!(mock.requests("/photon.imessage.v1.ChatService/CreateChat").len(), 1);
        assert_eq!(mock.requests("/photon.imessage.v1.MessageService/SendTextMessage").last().unwrap().grpc().str(1).as_deref(), Some("iMessage;-;+15550000004"));
        // A file streamed down into the host's file.
        let dest = dir.join("staged");
        let fetched = plugin.fetch_media(FetchMedia { media_ref: "photon:stable:shared:att-9".into(), dest: dest.display().to_string(), max_bytes: 100 }).await.unwrap();
        assert_eq!(fetched, json!({ "size": 5, "mime": "image/png" }));
        assert_eq!(std::fs::read(&dest).unwrap(), b"hello");
        assert_eq!(*locked(&tokens), 1, "one token while it is young");
    }

    /// A Pill card as a live mini app (PC-4): the line's own card app, the
    /// page, the bubble cleaned again, live; then changed in place through
    /// the session Photon gave, named by its first GUID, even after a
    /// restart; refused as not supported with no card app set (the default)
    /// or with `card_app` off, so the hub sends the link.
    #[tokio::test]
    async fn a_card_goes_as_a_live_mini_app_and_changes_in_place() {
        let own = json!({ "card_app": "custom", "card_app_name": "Pill Cards", "card_extension_bundle_id": "dev.pill.cards.MessagesExtension", "card_team_id": "ABCDE12345", "card_app_store_id": "1234567890" });
        let (plugin, _, mock, _, dir) = stable_plugin("stable-card", Stand::life(3600), own.clone()).await;
        let to = json!({ "kind": "phone", "address": "+15550000001" });
        let card = |update_of: Option<&str>, caption: &str| json!({ "kind": "card", "card": { "url": "https://pill.link/c/hub/tok", "id": "crd_01J00000000000000000000001", "live": true, "update_of": update_of,
            "layout": { "caption": caption, "subcaption": "Closes at 5 pm today", "summary": "Gold price", "image_url": "https://pill.link/c/hub/tok/og.png" } } });
        let sent = plugin.send(send_of(json!({ "to": to, "parts": [card(None, "Gold 2,345.10")], "idempotency_key": "c1" }))).await.unwrap();
        assert_eq!(sent, json!({ "id": "card-1", "state": "accepted" }));
        let ask = mock.requests("/photon.imessage.v1.MessageService/SendCustomizedMiniAppMessage").remove(0).grpc();
        assert_eq!((ask.str(1).as_deref(), ask.str(2).as_deref(), ask.str(3).as_deref(), ask.str(4).as_deref()), (Some("any;-;+15550000001"), Some("ABCDE12345"), Some("dev.pill.cards.MessagesExtension"), Some("Pill Cards")));
        assert_eq!((ask.str(5).as_deref(), ask.uint(7), ask.flag(8), ask.str(100).as_deref()), (Some("https://pill.link/c/hub/tok"), Some(1_234_567_890), true, Some("c1")));
        let layout = ask.msg(6).unwrap();
        assert_eq!((layout.str(5).as_deref(), layout.str(3).as_deref(), layout.str(8).as_deref()), (Some("Gold 2,345.10"), Some("Closes"), Some("Gold price")), "cleaned of the time and day word");
        assert!(!layout.has(4) && !layout.has(1), "no picture: Photon takes JPEG bytes alone");

        let changed = plugin.send(send_of(json!({ "to": to, "parts": [card(Some("card-1"), "Gold 2,350.00")] }))).await.unwrap();
        assert_eq!(changed, json!({ "id": "card-1", "state": "accepted" }), "still named by its first GUID");
        let ask = mock.requests("/photon.imessage.v1.MessageService/UpdateCustomizedMiniAppMessage").remove(0).grpc();
        let session = ask.msg(1).unwrap();
        assert_eq!((session.str(1).as_deref(), session.str(3).as_deref(), session.str(4).as_deref()), (Some("card-1"), Some("sess-1"), Some("card-1")));
        assert_eq!(ask.msg(6).unwrap().str(5).as_deref(), Some("Gold 2,350.00"));
        // Its newest session survives a restart.
        let kept: BTreeMap<String, CardSession> = serde_json::from_slice(&std::fs::read(dir.join("cards.json")).unwrap()).unwrap();
        assert_eq!(kept["card-1"].message_guid, "card-2");
        assert_eq!(CardSessions::load(dir.join("cards.json")).get("card-1").map(|one| one.session_id), Some("sess-1".to_owned()));
        // A change to one this plugin has no session for (P2-A): refused,
        // the bubble left as it was, never a new card in its place.
        let refused = plugin.send(send_of(json!({ "to": to, "parts": [card(Some("card-unknown"), "Gold")] }))).await.unwrap_err();
        assert_eq!(refused.code, code::REFUSED);
        assert!(refused.message.contains("can no longer be changed in place"), "{}", refused.message);
        assert_eq!(mock.requests("/photon.imessage.v1.MessageService/SendCustomizedMiniAppMessage").len(), 1, "nothing new was sent");
        assert_eq!(mock.requests("/photon.imessage.v1.MessageService/UpdateCustomizedMiniAppMessage").len(), 1, "nor updated");

        // Its App Store id is optional.
        let mut unlisted = own.clone();
        unlisted.as_object_mut().unwrap().remove("card_app_store_id");
        let (plugin, _, mock, _, _) = stable_plugin("stable-card-unlisted", Stand::life(3600), unlisted).await;
        plugin.send(send_of(json!({ "to": to, "parts": [card(None, "Gold")] }))).await.unwrap();
        let ask = mock.requests("/photon.imessage.v1.MessageService/SendCustomizedMiniAppMessage").remove(0).grpc();
        assert_eq!((ask.str(3).as_deref(), ask.str(4).as_deref(), ask.uint(7)), (Some("dev.pill.cards.MessagesExtension"), Some("Pill Cards"), None));
        // No card app set (the default), or off: not supported, nothing
        // sent, so the hub sends the link.
        assert_eq!(Config::default().card_app, None);
        for (name, settings) in [("stable-card-default", json!({})), ("stable-card-off", json!({ "card_app": "off" }))] {
            let (plugin, _, mock, _, _) = stable_plugin(name, Stand::life(3600), settings).await;
            assert_eq!(plugin.config().card_app, None, "{name}");
            let refused = plugin.send(send_of(json!({ "to": to, "parts": [card(None, "Gold")] }))).await.unwrap_err();
            assert_eq!(refused.code, code::NOT_SUPPORTED, "{name}");
            assert!(mock.requests("/photon.imessage.v1.MessageService/SendCustomizedMiniAppMessage").is_empty(), "{name}");
        }
    }

    #[tokio::test]
    async fn stable_tokens_renew_at_eighty_percent_and_when_refused() {
        let (plugin, _, mock, tokens, _) = stable_plugin("stable-renew", Stand::life(1), json!({})).await;
        let to = json!({ "kind": "phone", "address": "+15550000001" });
        // The first token is refused as expired: renewed once, sent again.
        let sent = plugin.send(send_of(json!({ "to": to, "parts": [{ "kind": "text", "text": "expired" }] }))).await.unwrap();
        assert_eq!(sent["id"], "g-1");
        assert_eq!(*locked(&tokens), 2);
        assert_eq!(mock.requests("/photon.imessage.v1.MessageService/SendTextMessage").last().unwrap().header("authorization"), Some("Bearer tok-2"));
        // A token one second long is renewed once 0.8 s have passed.
        tokio::time::sleep(Duration::from_millis(850)).await;
        plugin.send(send_of(json!({ "to": to, "parts": [{ "kind": "text", "text": "later" }] }))).await.unwrap();
        assert_eq!(*locked(&tokens), 3);
    }

    #[tokio::test]
    async fn stable_health_reads_the_plan_and_groups_are_refused_on_a_shared_one() {
        let (plugin, _, mock, _, _) = stable_plugin("stable-health", Stand::life(3600), json!({})).await;
        let health = plugin.health().await;
        assert_eq!((health["state"].as_str(), health["tier"]["id"].as_str()), (Some("ok"), Some("pro")), "{health}");
        assert!(health["tier"]["available"].as_array().unwrap().contains(&json!("reaction")));
        let before = locked(&mock.seen).len();
        let refused = plugin.send(send_of(json!({ "to": { "kind": "group_id", "address": "group:chat42" }, "parts": [{ "kind": "text", "text": "all" }] }))).await.unwrap_err();
        assert_eq!(refused.code, code::REFUSED);
        assert!(refused.message.contains("Pro — up to 100 shared assignments"));
        assert_eq!(locked(&mock.seen).len(), before);
    }

    #[tokio::test]
    async fn the_stable_stream_takes_messages_keeps_each_lines_cursor_and_catches_up() {
        let (plugin, out, mock, _, dir) = stable_plugin("stable-stream", Stand::life(3600), json!({})).await;
        plugin.start_inbound();
        eventually("a catch-up from the cursor", || !mock.requests("/photon.imessage.v1.EventService/CatchUpEvents").is_empty()).await;
        plugin.stop_inbound();
        let received = out.said(method::RECEIVED);
        assert_eq!(received.len(), 1, "the replayed event is given once: {received:?}");
        assert_eq!((received[0]["id"].as_str(), received[0]["parts"][0]["text"].as_str()), (Some("m-1"), Some("yo")));
        let catch_up = mock.requests("/photon.imessage.v1.EventService/CatchUpEvents").remove(0).grpc();
        assert_eq!(catch_up.uint(1), Some(11), "from the last sequence handled");
        let cursor: Cursor = serde_json::from_slice(&std::fs::read(dir.join("cursor.json")).unwrap()).unwrap();
        assert_eq!(cursor.stable.get("shared"), Some(&11));
        // The conversation remembers its line, for the reply.
        assert_eq!(locked(&plugin.memory).routes.get("+15550000001").map(String::as_str), Some("shared"));
    }

    #[test]
    fn the_journal_and_cursor_survive_a_restart_and_another_project_starts_afresh() {
        let dir = scratch("files");
        let mut journal = Journal::load(dir.join("sends.json"));
        journal.touch("k", "+15550000001");
        journal.entries.get_mut("k").unwrap().id = Some("pho_msg_1".into());
        journal.save();
        assert_eq!(Journal::load(dir.join("sends.json")).entries["k"].id.as_deref(), Some("pho_msg_1"));
        std::fs::write(dir.join("sends.json"), b"not json").unwrap();
        assert!(Journal::load(dir.join("sends.json")).entries.is_empty());
        assert!(dir.join("sends.json.unreadable").exists());
        let mut cursors = Cursors::load(dir.join("cursor.json"), "acct-a");
        cursors.cursor.beta = 42;
        cursors.save();
        assert_eq!(Cursors::load(dir.join("cursor.json"), "acct-a").cursor.beta, 42);
        assert_eq!(Cursors::load(dir.join("cursor.json"), "acct-b").cursor.beta, 0, "another project's cursor is not this one's");
        assert_eq!(idem_key("k1"), "k1");
        assert!(idem_key("has space").starts_with("pill-"));
    }

    #[test]
    fn text_is_cut_into_bubbles_and_addresses_are_normal() {
        assert_eq!(chunks("hello world", 8), vec!["hello", "world"]);
        assert_eq!(chunks("short", 3500), vec!["short"]);
        assert_eq!(normal_address("+1 (555) 000-0001"), "+15550000001");
        assert_eq!(normal_address("Someone@Example.com"), "someone@example.com");
        assert_eq!(iso(millis("2026-12-01T10:00:00.5Z").unwrap()), "2026-12-01T10:00:00.500Z");
        assert_eq!(http_date("Tue, 08 Dec 2026 10:00:00 GMT"), millis("2026-12-08T10:00:00Z"));
        assert_eq!(joined("https://a.example/x/y", "/z"), "https://a.example/z");
        assert_eq!(filename("a/b\"c"), "a_b_c");
        // Dates no clock gives never overflow a debug build.
        assert_eq!(millis("99999999999999-01-01T00:00:00Z"), None);
        assert_eq!(millis("2026-12-01T10:00:00+9999"), None);
        assert_eq!(millis("2026-13-01T10:00:00Z"), None);
        let mut stamp = Vec::new();
        pb::uint(&mut stamp, 1, u64::MAX);
        pb::uint(&mut stamp, 2, u64::MAX);
        assert_eq!(timestamp(pb::Msg::decode(&stamp).ok()), Some(i64::MAX));
    }

    // --- Step 4: review regressions ------------------------------------------------

    #[tokio::test]
    async fn beta_with_one_dedicated_line_messages_first_from_it_and_two_need_a_named_line() {
        let (plugin, _, mock, plan, _) = beta_plugin("beta-one-line", json!({})).await;
        *locked(&plan) = "one";
        let fresh = send_of(json!({ "to": { "kind": "phone", "address": "+15550000005" }, "parts": [{ "kind": "text", "text": "hello first" }], "idempotency_key": "f1" }));
        assert_eq!(plugin.send(fresh).await.unwrap()["state"], "accepted");
        let users: Vec<Value> = mock.requests("/v1/projects/pho_prj_test/users").iter().map(Req::json).collect();
        assert!(users.contains(&json!({ "handle": "+15550000002", "platform": "imessage" })), "the only line's agent: {users:?}");
        assert!(users.contains(&json!({ "handle": "+15550000005", "platform": "imessage" })));
        assert_eq!(mock.requests("/v1/projects/pho_prj_test/spaces")[..].iter().filter(|req| req.method == "POST").count(), 1);
        let sent = mock.requests("/v1/projects/pho_prj_test/messages").last().unwrap().json();
        assert_eq!((sent["spaceId"].as_str(), sent["senderId"].as_str()), (Some("pho_spc_new"), Some("pho_usr_a")));
        // With two dedicated lines and none named: refused in words, and
        // health says to name one.
        let (plugin, _, _, _, _) = beta_plugin("beta-two-lines", json!({})).await;
        let fresh = send_of(json!({ "to": { "kind": "phone", "address": "+15550000006" }, "parts": [{ "kind": "text", "text": "hi" }] }));
        let refused = plugin.send(fresh).await.unwrap_err();
        assert_eq!(refused.code, code::REFUSED);
        assert!(refused.message.contains("two or more dedicated lines"), "{}", refused.message);
        let health = plugin.health().await;
        assert_eq!((health["state"].as_str(), health["tier"]["id"].as_str()), (Some("degraded"), Some("business")), "{health}");
        assert_eq!(locked(&plugin.memory).lines.dedicated.as_ref().map(Vec::len), Some(2), "both pages of lines");
    }

    #[tokio::test]
    async fn beta_replies_to_a_gone_message_unthreaded() {
        let (plugin, _, mock, _, _) = beta_plugin("beta-reply-gone", json!({})).await;
        let send = send_of(json!({ "to": { "kind": "phone", "address": "+15550000001" }, "parts": [{ "kind": "text", "text": "still here" }], "reply_to": "pho_msg_gone", "idempotency_key": "k9" }));
        assert_eq!(plugin.send(send).await.unwrap(), json!({ "id": "pho_msg_out_k9:unthreaded", "state": "accepted" }));
        let posts = mock.requests("/v1/projects/pho_prj_test/messages");
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[0].json()["parentMessageId"], "pho_msg_gone");
        assert!(posts[1].json().get("parentMessageId").is_none());
        assert_eq!(posts[1].header("idempotency-key"), Some("k9:unthreaded"));
        // A space Photon no longer knows is forgotten.
        let mut memory = locked(&plugin.memory);
        memory.forget_space("pho_spc_1");
        assert!(!memory.spaces.contains_key("+15550000001") && !memory.senders.contains_key("pho_spc_1"));
    }

    #[tokio::test]
    async fn the_beta_cursor_follows_photons_log_when_it_is_behind() {
        no_proxy();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let subscribes: Arc<Mutex<Vec<Value>>> = Arc::default();
        let server_subscribes = subscribes.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let Ok(mut ws) = Ws::server(Box::new(stream), Duration::from_secs(5), Arc::default()).await else { continue };
                let _ = ws.send(r#"0{"sid":"s1","pingInterval":25000,"pingTimeout":20000}"#).await;
                let _ = ws.read(Duration::from_secs(5)).await;
                let _ = ws.send(r#"40{"sid":"n1"}"#).await;
                let Ok(Some(subscribe)) = ws.read(Duration::from_secs(5)).await else { continue };
                if let Packet::Event { data, .. } = packet(&subscribe) {
                    locked(&server_subscribes).push(data);
                }
                // The log was rebuilt: it starts at 5, under the cursor (50).
                let _ = ws.send(r#"430[{"ok":true,"startSeq":5}]"#).await;
                let event = json!(["delivery", { "type": "message.received", "data": { "object": beta_object(json!({ "type": "text", "format": "plain", "text": "after the rebuild" })) } }, { "seq": 6 }]);
                let _ = ws.send(&format!("42{event}")).await;
                let _ = ws.read(Duration::from_secs(30)).await;
            }
        });
        let (plugin, out) = plugin();
        let dir = scratch("beta-behind");
        configure(&plugin, json!({ "api_key": "pho_sk_test" }), json!({ "project_id": "pho_prj_test", "base_url": url, "stream_retry_ms": 50, "timeout_ms": 3000 }), &dir).await;
        locked(&plugin.cursors).cursor.beta = 50;
        plugin.start_inbound();
        eventually("the event after the rebuild", || !out.said(method::RECEIVED).is_empty()).await;
        plugin.stop_inbound();
        assert_eq!(locked(&subscribes)[0][1]["startSeq"], 50);
        assert_eq!(out.said(method::RECEIVED)[0]["parts"][0]["text"], "after the rebuild");
        assert_eq!(locked(&plugin.cursors).cursor.beta, 6, "set back to Photon's, then on");
    }

    #[test]
    fn stream_trouble_is_pushed_when_it_starts_and_stops() {
        let (plugin, out) = plugin();
        plugin.failing(2, "no answer");
        assert!(out.said(method::HEALTH_CHANGED).is_empty(), "two in a row are not yet trouble");
        plugin.failing(3, "no answer");
        let changed = out.said(method::HEALTH_CHANGED);
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0]["state"], "degraded");
        assert!(changed[0]["detail"].as_str().unwrap().contains("3 times in a row"), "what failed is in the detail");
        assert!(!changed[0]["reason"].as_str().unwrap().contains('('), "the reason is plain words: {}", changed[0]);
        plugin.set_trouble(Some("still".into()));
        assert_eq!(out.said(method::HEALTH_CHANGED).len(), 1, "no flip, no push");
        plugin.set_trouble(None);
        let changed = out.said(method::HEALTH_CHANGED);
        assert_eq!((changed.len(), changed[1]["state"].as_str()), (2, Some("ok")));
    }

    #[tokio::test]
    async fn stable_takes_duplicate_message_as_the_earlier_send_that_went() {
        let (plugin, _, mock, _, _) = stable_plugin("stable-dup", Stand::life(3600), json!({})).await;
        let to = json!({ "kind": "phone", "address": "+15550000001" });
        // A trailer frame (0x80) saying duplicateMessage.
        let again = plugin.send(send_of(json!({ "to": to, "parts": [{ "kind": "text", "text": "dup" }], "idempotency_key": "u1" }))).await.unwrap();
        assert_eq!(again, json!({ "id": "g-first", "state": "accepted" }));
        // The same in a trailers-only answer's headers.
        let again = plugin.send(send_of(json!({ "to": to, "parts": [{ "kind": "text", "text": "dup-head" }], "idempotency_key": "u2" }))).await.unwrap();
        assert_eq!(again["state"], "accepted");
        assert_eq!(mock.requests("/photon.imessage.v1.ChatService/CreateChat").len(), 0);
        // A daily limit is a limit, in words, with no made-up wait.
        let limited = plugin.send(send_of(json!({ "to": to, "parts": [{ "kind": "text", "text": "daily" }], "idempotency_key": "u3" }))).await.unwrap_err();
        assert_eq!((limited.code, limited.data), (code::RATE_LIMITED, None));
        assert!(limited.message.contains("daily sending limit"));
        // A reply to a message Photon no longer knows goes unthreaded, and
        // no chat is made for it.
        let sent = plugin.send(send_of(json!({ "to": to, "parts": [{ "kind": "text", "text": "still here" }], "reply_to": "m-gone", "idempotency_key": "u4" }))).await.unwrap();
        assert_eq!(sent["id"], "g-1");
        let texts = mock.requests("/photon.imessage.v1.MessageService/SendTextMessage");
        let last_two: Vec<bool> = texts[texts.len() - 2..].iter().map(|req| req.grpc().has(3)).collect();
        assert_eq!(last_two, vec![true, false]);
        assert_eq!(mock.requests("/photon.imessage.v1.ChatService/CreateChat").len(), 0);
    }

    #[tokio::test]
    async fn stable_listens_on_every_line_even_with_from_number_set() {
        let stand = Stand { dedicated: true, ..Stand::life(3600) };
        let (plugin, out, mock, _, _) = stable_plugin("stable-lines", stand, json!({ "from_number": "+15550000011" })).await;
        plugin.start_inbound();
        eventually("both lines subscribed", || {
            let auths: HashSet<String> = mock.requests("/photon.imessage.v1.MessageService/SubscribeMessageEvents").iter().filter_map(|req| req.header("authorization").map(str::to_owned)).collect();
            auths.contains("Bearer ta-1") && auths.contains("Bearer tb-1")
        })
        .await;
        eventually("the message", || !out.said(method::RECEIVED).is_empty()).await;
        plugin.stop_inbound();
        assert_eq!(out.said(method::RECEIVED).len(), 1, "the same message seen on two lines is given once");
        // A new conversation goes out on the named line; a known one on its own.
        let tokens = plugin.stable_tokens(&plugin.config(), false).await.unwrap();
        assert_eq!(pick_route(&tokens, Some("+15550000011"), None).unwrap().instance, "inst-a");
        assert_eq!(pick_route(&tokens, Some("+15550000011"), Some("inst-b")).unwrap().instance, "inst-b");
    }

    #[tokio::test]
    async fn a_stable_cursor_past_photons_log_is_set_back_and_events_flow() {
        let stand = Stand { head: Some(3), live: (5, "m-5"), ..Stand::life(3600) };
        let (plugin, out, mock, _, _) = stable_plugin("stable-behind", stand, json!({})).await;
        locked(&plugin.cursors).cursor.stable.insert("shared".into(), 11);
        plugin.start_inbound();
        eventually("the event after the rebuild", || !out.said(method::RECEIVED).is_empty()).await;
        plugin.stop_inbound();
        assert_eq!(mock.requests("/photon.imessage.v1.EventService/CatchUpEvents")[0].grpc().uint(1), Some(11));
        let received = out.said(method::RECEIVED);
        assert_eq!((received.len(), received[0]["id"].as_str()), (1, Some("m-5")));
        let held = locked(&plugin.cursors).cursor.stable.get("shared").copied();
        assert!(matches!(held, Some(3 | 5)), "set back to Photon's head, never left at 11: {held:?}");
    }

    #[tokio::test]
    async fn a_stable_replay_photon_refuses_drops_the_cursor_and_goes_live() {
        let stand = Stand { head: None, live: (5, "m-5"), ..Stand::life(3600) };
        let (plugin, out, mock, _, _) = stable_plugin("stable-refused-replay", stand, json!({})).await;
        locked(&plugin.cursors).cursor.stable.insert("shared".into(), 11);
        plugin.start_inbound();
        eventually("the live event", || !out.said(method::RECEIVED).is_empty()).await;
        plugin.stop_inbound();
        assert_eq!(mock.requests("/photon.imessage.v1.EventService/CatchUpEvents")[0].grpc().uint(1), Some(11));
        assert_eq!(out.said(method::RECEIVED)[0]["id"], "m-5");
    }

    #[tokio::test]
    async fn a_refused_token_while_catching_up_is_renewed_and_the_cursor_kept() {
        let stand = Stand { head: None, refuse: 16, ..Stand::life(3600) };
        let (plugin, out, mock, tokens, _) = stable_plugin("stable-catch-16", stand, json!({})).await;
        locked(&plugin.cursors).cursor.stable.insert("shared".into(), 11);
        plugin.start_inbound();
        eventually("a second catch-up with a renewed token", || mock.requests("/photon.imessage.v1.EventService/CatchUpEvents").len() >= 2 && *locked(&tokens) >= 2).await;
        plugin.stop_inbound();
        assert_eq!(locked(&plugin.cursors).cursor.stable.get("shared"), Some(&11), "a refused token is no reason to drop the cursor");
        let asked: Vec<Option<u64>> = mock.requests("/photon.imessage.v1.EventService/CatchUpEvents").iter().map(|req| req.grpc().uint(1)).collect();
        assert!(asked.iter().all(|after| *after == Some(11)), "{asked:?}");
        assert!(out.said(method::RECEIVED).is_empty());
    }

    // --- checks, lines and pairing ----------------------------------------------

    /// A delivery of a Beta message saying `text`, in a 1:1 or a group.
    fn delivery(id: &str, text: &str, group: bool) -> Value {
        let mut object = beta_object(json!({ "type": "text", "format": "plain", "text": text }));
        object["id"] = json!(id);
        if group {
            object["space"] = json!({ "id": "pho_spc_9", "kind": "group" });
        }
        json!({ "id": format!("evt_{id}"), "type": "message.received", "data": { "object": object } })
    }

    fn posts(mock: &Mock) -> usize {
        locked(&mock.seen).iter().filter(|req| req.method == "POST").count()
    }

    #[tokio::test]
    async fn a_check_only_configure_probes_for_real_and_opens_no_stream_and_writes_nothing() {
        no_proxy();
        let plan = Arc::new(Mutex::new("one"));
        let mock = mock(beta_handler(plan)).await;
        let (plugin, out) = plugin();
        let dir = scratch("check-only");
        let params = json!({ "channel": "imessage", "settings": { "project_id": "pho_prj_test", "base_url": format!("{}/v1", mock.url), "timeout_ms": 3000 }, "secrets": { "api_key": "pho_sk_test" }, "data_dir": dir.display().to_string(), "check_only": true });
        plugin.handle(method::CONFIGURE, params).await.unwrap();
        assert!(plugin.config().check_only);
        plugin.start_inbound();
        assert!(locked(&plugin.tasks).is_empty(), "no stream, no catch-up");
        let health = plugin.health().await;
        assert_eq!(health["state"], "ok", "{health}");
        assert!(!mock.requests("/v1/projects/pho_prj_test").is_empty(), "Photon was asked for real");
        assert_eq!(health["own_address"], json!({ "kind": "phone", "address": "+15550000002" }), "{health}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing written");
        assert_eq!(posts(&mock), 0, "nothing sent");
        assert!(out.said(method::RECEIVED).is_empty());
    }

    #[tokio::test]
    async fn health_lists_the_lines_names_the_account_and_its_own_line() {
        // One dedicated line: listed, active, and the channel's own.
        let (one, _, _, plan, _) = beta_plugin("lines-one", json!({})).await;
        *locked(&plan) = "one";
        let health = one.health().await;
        assert_eq!(health["lines"], json!([{ "address": "+15550000002", "kind": "phone", "shared": false, "status": "active" }]), "{health}");
        assert_eq!(health["own_address"], json!({ "kind": "phone", "address": "+15550000002" }));
        assert_eq!(health["account_label"], "Photon Beta 2.0");
        // Two lines, a page each: both listed once, none its own.
        let (two, _, _, _, _) = beta_plugin("lines-two", json!({})).await;
        let health = two.health().await;
        assert_eq!(health["lines"].as_array().unwrap().len(), 2, "{health}");
        assert!(health.get("own_address").is_none(), "{health}");
        // A from_number that is not one of them: the setting is wrong.
        let (wrong, _, _, _, _) = beta_plugin("lines-wrong", json!({ "from_number": "+15550000009" })).await;
        let health = wrong.health().await;
        assert_eq!((health["state"].as_str(), health["error_kind"].as_str()), (Some("needs_setup"), Some("invalid_settings")), "{health}");
        assert_eq!(health["invalid"], json!(["from_number"]));
        // A shared line says so.
        let (shared, _, _, plan, _) = beta_plugin("lines-shared", json!({})).await;
        *locked(&plan) = "free";
        let health = shared.health().await;
        assert_eq!(health["account_label"], "Photon Beta 2.0 (shared line)", "{health}");
        assert!(health.get("lines").is_none());
        // Line states read as one of four.
        assert_eq!((line_status(Some("ACTIVE")).as_str(), line_status(Some("provisioning")).as_str(), line_status(Some("suspended")).as_str(), line_status(None).as_str()), ("active", "pending", "suspended", "unknown"));
    }

    #[tokio::test]
    async fn a_refused_key_is_auth_failed_naming_the_key_and_the_project() {
        no_proxy();
        let mock = mock(Arc::new(|_req: &Req| reply(401, json!({ "code": "UNAUTHENTICATED", "detail": "bad key" })))).await;
        let (refused, _) = plugin();
        let dir = scratch("refused");
        configure(&refused, json!({ "api_key": "pho_sk_bad" }), json!({ "project_id": "pho_prj_test", "base_url": format!("{}/v1", mock.url), "timeout_ms": 3000 }), &dir).await;
        let health = refused.health().await;
        assert_eq!((health["state"].as_str(), health["error_kind"].as_str()), (Some("needs_setup"), Some("auth_failed")), "{health}");
        assert_eq!(health["invalid"], json!(["api_key", "project_id"]));
        assert!(health["detail"].as_str().unwrap().contains("401"), "{health}");
        assert!(!health["reason"].as_str().unwrap().contains("pho_sk_bad"), "never the key");
        // No key at all: the field is named, and Photon is never asked.
        let (bare, _) = plugin();
        let health = bare.health().await;
        assert_eq!((health["error_kind"].as_str(), health["invalid"].clone()), (Some("missing_fields"), json!(["api_key"])));
    }

    #[tokio::test]
    async fn the_phrase_in_a_one_to_one_claims_the_line_and_is_swallowed_with_nothing_sent() {
        let (plugin, out, mock, plan, _) = beta_plugin("pair-direct", json!({})).await;
        *locked(&plan) = "one";
        plugin.health().await;
        let shown = plugin.handle(method::PAIR_START, json!({})).await.unwrap();
        let phrase = shown["show"]["value"].as_str().unwrap().to_owned();
        assert_eq!(shown["show"]["kind"], "code");
        assert_eq!(shown["show"]["to"], "+15550000002", "{shown}");
        assert!(!phrase.chars().any(|c| c.is_ascii_digit()), "never an OTP");
        let before = posts(&mock);
        let config = plugin.config();
        // Another message passes on as ever.
        plugin.on_delivery(&config, &delivery("pho_msg_a", "hello", false), Some(1)).await;
        assert_eq!(out.said(method::RECEIVED).len(), 1);
        plugin.on_delivery(&config, &delivery("pho_msg_b", &format!(" {} ", phrase.to_uppercase()), false), Some(2)).await;
        assert_eq!(out.said(method::RECEIVED).len(), 1, "the claim is swallowed");
        let paired = plugin.handle(method::PAIR_FINISH, json!({})).await.unwrap();
        assert_eq!(paired["paired"], true, "{paired}");
        assert_eq!(paired["member_address"], json!({ "kind": "phone", "address": "+15550000001" }));
        assert_eq!(paired["own_address"], json!({ "kind": "phone", "address": "+15550000002" }));
        assert_eq!(paired["label"], "Ada");
        // Replayed (a backfill, a reconnect): never given later either.
        plugin.on_delivery(&config, &delivery("pho_msg_b", &phrase, false), None).await;
        assert_eq!(out.said(method::RECEIVED).len(), 1);
        assert_eq!(posts(&mock), before, "nothing was sent back");
    }

    /// The claim's own_address, written by the hub, restarts the channel:
    /// the new process reads the last 120 s again, with no phrase pending.
    /// The claim it swallowed is kept beside its cursor and never passed
    /// on, from a re-read, a backfill or the stream.
    #[tokio::test]
    async fn a_swallowed_claim_read_again_after_a_restart_is_never_passed_on() {
        let (plugin, out, mock, plan, dir) = beta_plugin("pair-restart", json!({})).await;
        *locked(&plan) = "one";
        plugin.health().await;
        let shown = plugin.handle(method::PAIR_START, json!({})).await.unwrap();
        let phrase = shown["show"]["value"].as_str().unwrap().to_owned();
        let config = plugin.config();
        let before = posts(&mock);
        plugin.on_delivery(&config, &delivery("pho_msg_claim", &phrase, false), Some(1)).await;
        assert!(out.said(method::RECEIVED).is_empty(), "swallowed");
        assert!(plugin.handle(method::PAIR_FINISH, json!({})).await.unwrap()["paired"].as_bool().unwrap());
        let saved: Cursor = serde_json::from_slice(&std::fs::read(dir.join("cursor.json")).unwrap()).unwrap();
        assert!(saved.swallowed.contains("pho_msg_claim", now_ms()), "kept beside the cursor: {saved:?}");
        // A new process on the same folder, no phrase pending.
        let (again, again_out) = super::tests::plugin();
        configure(&again, json!({ "api_key": "pho_sk_test" }), json!({ "project_id": "pho_prj_test", "base_url": format!("{}/v1", mock.url), "timeout_ms": 3000 }), &dir).await;
        let config = again.config();
        // Read again with no seq (a history re-read, a backfill): dropped.
        again.on_delivery(&config, &delivery("pho_msg_claim", &phrase, false), None).await;
        assert!(again_out.said(method::RECEIVED).is_empty(), "the swallowed claim is never passed on after a restart");
        // Anything else still passes.
        again.on_delivery(&config, &delivery("pho_msg_next", "hello again", false), None).await;
        assert_eq!(again_out.said(method::RECEIVED).len(), 1);
        assert_eq!(posts(&mock), before, "nothing was ever sent back");
    }

    #[tokio::test]
    async fn the_phrase_in_a_group_is_void_and_a_waiting_finish_hears_why() {
        let (plugin, out, mock, _, _) = beta_plugin("pair-group", json!({ "from_number": "+15550000002" })).await;
        let shown = plugin.handle(method::PAIR_START, json!({})).await.unwrap();
        let phrase = shown["show"]["value"].as_str().unwrap().to_owned();
        let before = posts(&mock);
        let waiting = tokio::spawn({
            let plugin = plugin.clone();
            async move { plugin.handle(method::PAIR_FINISH, json!({})).await.unwrap() }
        });
        tokio::task::yield_now().await;
        let config = plugin.config();
        plugin.on_delivery(&config, &delivery("pho_msg_g", &phrase, true), Some(1)).await;
        let finished = tokio::time::timeout(Duration::from_secs(5), waiting).await.unwrap().unwrap();
        assert_eq!((finished["paired"].as_bool(), finished["voided"].as_bool()), (Some(false), Some(true)), "{finished}");
        assert!(finished["reason"].as_str().unwrap().contains("group chat"));
        assert_eq!(out.said(method::RECEIVED).len(), 1, "passed on as a message, claiming nothing");
        // Void: the same phrase in private claims nothing after.
        plugin.on_delivery(&config, &delivery("pho_msg_h", &phrase, false), Some(2)).await;
        assert_eq!(out.said(method::RECEIVED).len(), 2);
        // Cancelled: nothing waits, and a reconfigure voids a phrase too.
        let shown = plugin.handle(method::PAIR_START, json!({})).await.unwrap();
        plugin.handle(method::PAIR_CANCEL, json!({})).await.unwrap();
        plugin.on_delivery(&config, &delivery("pho_msg_i", shown["show"]["value"].as_str().unwrap(), false), Some(3)).await;
        assert_eq!(out.said(method::RECEIVED).len(), 3);
        assert_eq!(plugin.handle(method::PAIR_FINISH, json!({})).await.unwrap()["paired"], false);
        assert_eq!(posts(&mock), before, "nothing was sent back");
    }

    // --- the profile photo ----------------------------------------------------------

    /// A stand-in Photon for profile pictures: `scenario` picks the
    /// project's lines and how Photon answers, and the presigned storage
    /// address is the stand-in's own `/s3/bucket`.
    fn photo_handler(scenario: &'static str) -> Handler {
        Arc::new(move |req: &Req| {
            let path = req.path.trim_start_matches("/v1/projects/pho_prj_test");
            let storage = format!("http://{}/s3/bucket", req.header("host").unwrap_or_default());
            let slot = |id: &str| json!({ "uploadId": id, "uploadUrl": storage, "formFields": { "key": format!("uploads/{id}"), "policy": "cG9saWN5", "x-amz-signature": "sig" }, "expiresAt": "2026-12-21T00:10:00Z" });
            match (req.method.as_str(), path) {
                ("GET", path) if path.starts_with("/platforms/resources") => match scenario {
                    "project" | "limited" => reply(200, json!({ "resources": [] })),
                    "unlisted" => reply(503, json!({ "code": "UNAVAILABLE", "detail": "try again soon" })),
                    "unlistable" => reply(403, json!({ "code": "FORBIDDEN", "detail": "this plan lists no resources" })),
                    _ => reply(200, json!({ "resources": [{ "id": "pho_res_2", "type": "cosmos_line", "state": "active", "abilities": ["imessage"], "detail": { "phoneNumber": "+15550000002" } }] })),
                },
                ("GET", "/imessage/lines/pho_res_2/profile") => match scenario {
                    "shared" => reply(409, json!({ "code": "SHARED_LINE_PROFILE_UNSUPPORTED", "detail": "a shared line's profile is Photon's" })),
                    _ => reply(200, json!({ "resourceId": "pho_res_2", "version": 7, "displayName": "Pill" })),
                },
                ("POST", "/imessage/lines/pho_res_2/profile-picture/uploads") => reply(201, slot("pho_upl_line")),
                ("PUT", "/imessage/lines/pho_res_2/profile-picture") => reply(202, json!({ "version": 8, "status": "processing" })),
                ("DELETE", "/imessage/lines/pho_res_2/profile-picture") => Reply { status: 204, headers: Vec::new(), body: Vec::new() },
                ("POST", "/agent-profile/avatar/uploads") => reply(201, slot("pho_upl_agent")),
                ("PUT", "/agent-profile/avatar") => match scenario {
                    "limited" => Reply { status: 429, headers: vec![("retry-after".into(), "600".into()), ("content-type".into(), "application/problem+json".into())], body: br#"{"code":"RATE_LIMITED","status":429}"#.to_vec() },
                    _ => reply(200, json!({ "avatarUrl": "https://cdn.photon.codes/a.jpg" })),
                },
                ("DELETE", "/agent-profile/avatar") => Reply { status: 204, headers: Vec::new(), body: Vec::new() },
                ("POST", "/s3/bucket") => Reply { status: 204, headers: Vec::new(), body: Vec::new() },
                _ => reply(404, json!({ "code": "NOT_FOUND", "detail": path })),
            }
        })
    }

    async fn photo_plugin(name: &str, scenario: &'static str, settings: Value) -> (Arc<Plugin>, Mock, PathBuf) {
        no_proxy();
        let mock = mock(photo_handler(scenario)).await;
        let (plugin, _) = plugin();
        let dir = scratch(name);
        let mut all = json!({ "project_id": "pho_prj_test", "base_url": format!("{}/v1", mock.url), "timeout_ms": 3000 });
        for (key, value) in settings.as_object().cloned().unwrap_or_default() {
            all[key] = value;
        }
        configure(&plugin, json!({ "api_key": "pho_sk_test" }), all, &dir).await;
        (plugin, mock, dir)
    }

    const JPEG: &[u8] = b"\xff\xd8\xff\xe0 a small jpeg \xff\xd9";

    fn staged(dir: &Path, mime: &str) -> Value {
        let path = dir.join("profile-ab12.jpg");
        std::fs::write(&path, JPEG).unwrap();
        json!({ "path": path.display().to_string(), "media_type": mime, "sha256": format!("sha256:{}", pill_plugin::hex(&sha2::Sha256::digest(JPEG))), "assistant_name": "Pill-E" })
    }

    /// What the plugin asked of Photon, past finding its lines.
    fn asked(mock: &Mock) -> Vec<(String, String)> {
        locked(&mock.seen).iter().filter(|req| !req.path.contains("/platforms/resources")).map(|req| (req.method.clone(), req.path.trim_start_matches("/v1/projects/pho_prj_test").to_owned())).collect()
    }

    fn asked_pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(method, path)| (method.to_string(), path.to_string())).collect()
    }

    /// The presigned form: its fields first, in order, the file last, and
    /// never Photon's key.
    fn assert_storage_form(req: &Req, upload: &str) {
        assert_eq!(req.header("authorization"), None, "the storage address never sees Photon's key");
        assert_eq!(req.header("photon-version"), None);
        let content_type = req.header("content-type").unwrap();
        assert!(content_type.starts_with("multipart/form-data; boundary="), "{content_type}");
        let boundary = content_type.split("boundary=").nth(1).unwrap();
        let body = &req.body;
        let at = |needle: &str| body.windows(needle.len()).position(|window| window == needle.as_bytes()).unwrap_or_else(|| panic!("{needle} is not in the form"));
        let (key, policy, signature, file) = (at(r#"name="key""#), at(r#"name="policy""#), at(r#"name="x-amz-signature""#), at(r#"name="file"; filename="profile-ab12.jpg""#));
        assert!(key < file && policy < file && signature < file, "every field comes before the file");
        assert!(at(&format!("uploads/{upload}")) < file);
        assert!(at("Content-Type: image/jpeg\r\n\r\n") > file);
        let end = format!("\r\n--{boundary}--\r\n");
        assert!(body.ends_with(end.as_bytes()), "the file is the last part");
        let bytes_at = body.windows(JPEG.len()).position(|window| window == JPEG).unwrap();
        assert_eq!(bytes_at + JPEG.len() + end.len(), body.len(), "the picture's bytes close the form");
    }

    #[tokio::test]
    async fn a_dedicated_lines_picture_is_uploaded_to_storage_then_set_at_its_version() {
        let (plugin, mock, dir) = photo_plugin("photo-line", "line", json!({})).await;
        let photo = staged(&dir, "image/jpeg");
        let answer = plugin.handle(method::SET_PROFILE_PHOTO, photo.clone()).await.unwrap();
        assert_eq!(answer, json!({ "applied": true }));
        assert_eq!(
            asked(&mock),
            asked_pairs(&[
                ("GET", "/imessage/lines/pho_res_2/profile"),
                ("POST", "/imessage/lines/pho_res_2/profile-picture/uploads"),
                ("POST", "/s3/bucket"),
                ("PUT", "/imessage/lines/pho_res_2/profile-picture"),
            ])
        );
        let slot = &mock.requests("/v1/projects/pho_prj_test/imessage/lines/pho_res_2/profile-picture/uploads")[0];
        assert_eq!(slot.header("authorization"), Some("Bearer pho_sk_test"));
        assert_eq!(slot.json(), json!({ "contentType": "image/jpeg", "sizeBytes": JPEG.len(), "filename": "profile-ab12.jpg" }));
        assert_storage_form(&mock.requests("/s3/bucket")[0], "pho_upl_line");
        let put = mock.requests("/v1/projects/pho_prj_test/imessage/lines/pho_res_2/profile-picture").into_iter().find(|req| req.method == "PUT").unwrap();
        assert_eq!(put.header("authorization"), Some("Bearer pho_sk_test"));
        assert_eq!(put.json(), json!({ "expectedVersion": 7, "uploadId": "pho_upl_line" }));
        let sha = pill_plugin::hex(&sha2::Sha256::digest(JPEG));
        let key = put.header("idempotency-key").unwrap();
        assert_eq!(key, format!("pill-photo-line-{}-pho_upl_line", &sha[..32]), "the key is the picture's hash, its place and its upload");
        // The same picture's key is the same for the same upload.
        assert_eq!(key, photo_key("line", &Photo { bytes: JPEG.to_vec(), mime: "image/jpeg", name: "x".into(), sha }, "pho_upl_line"));
        // The lines were listed once, and remembered.
        plugin.handle(method::SET_PROFILE_PHOTO, photo).await.unwrap();
        assert_eq!(mock.requests("/v1/projects/pho_prj_test/platforms/resources").len(), 1);
    }

    #[tokio::test]
    async fn a_dedicated_lines_picture_is_cleared_with_delete() {
        let (plugin, mock, _) = photo_plugin("photo-line-clear", "line", json!({})).await;
        let answer = plugin.handle(method::SET_PROFILE_PHOTO, json!({ "assistant_name": "Pill-E" })).await.unwrap();
        assert_eq!(answer, json!({ "applied": true }));
        assert_eq!(asked(&mock), asked_pairs(&[("GET", "/imessage/lines/pho_res_2/profile"), ("DELETE", "/imessage/lines/pho_res_2/profile-picture")]));
        assert!(mock.requests("/s3").is_empty());
    }

    #[tokio::test]
    async fn a_shared_line_is_skipped_in_words_and_nothing_is_uploaded() {
        let (plugin, mock, dir) = photo_plugin("photo-shared", "shared", json!({})).await;
        let answer = plugin.handle(method::SET_PROFILE_PHOTO, staged(&dir, "image/jpeg")).await.unwrap();
        assert_eq!(answer["applied"], false);
        assert!(answer["skipped_reason"].as_str().unwrap().contains("shared Photon line"), "{answer}");
        assert_eq!(asked(&mock), asked_pairs(&[("GET", "/imessage/lines/pho_res_2/profile")]), "no upload, no retry");
        // Cleared on a shared line: skipped the same way, nothing deleted.
        let answer = plugin.handle(method::SET_PROFILE_PHOTO, json!({})).await.unwrap();
        assert_eq!(answer["applied"], false);
        assert!(!asked(&mock).iter().any(|(method, _)| method == "DELETE"));
    }

    #[tokio::test]
    async fn with_no_dedicated_line_the_projects_agent_avatar_is_set_and_cleared() {
        let (plugin, mock, dir) = photo_plugin("photo-agent", "project", json!({})).await;
        let answer = plugin.handle(method::SET_PROFILE_PHOTO, staged(&dir, "image/jpeg")).await.unwrap();
        assert_eq!(answer, json!({ "applied": true }));
        assert_eq!(asked(&mock), asked_pairs(&[("POST", "/agent-profile/avatar/uploads"), ("POST", "/s3/bucket"), ("PUT", "/agent-profile/avatar")]));
        assert_storage_form(&mock.requests("/s3/bucket")[0], "pho_upl_agent");
        let put = mock.requests("/v1/projects/pho_prj_test/agent-profile/avatar").into_iter().find(|req| req.method == "PUT").unwrap();
        assert_eq!(put.json(), json!({ "uploadId": "pho_upl_agent" }));
        assert!(put.header("idempotency-key").unwrap().starts_with("pill-photo-agent-"));
        let answer = plugin.handle(method::SET_PROFILE_PHOTO, json!({})).await.unwrap();
        assert_eq!(answer, json!({ "applied": true }));
        assert_eq!(asked(&mock).last().unwrap(), &("DELETE".to_owned(), "/agent-profile/avatar".to_owned()));
    }

    /// Photon unable to list the project's lines now (a 5xx) says nothing
    /// of which picture to set: an error, so the host tries again later,
    /// and never the agent avatar in the line's place. One that refuses to
    /// list any (a 4xx) is as good as none: the agent avatar is set.
    #[tokio::test]
    async fn lines_photon_could_not_list_now_set_no_picture_in_their_place() {
        let (plugin, mock, dir) = photo_plugin("photo-unlisted", "unlisted", json!({})).await;
        let failed = plugin.handle(method::SET_PROFILE_PHOTO, staged(&dir, "image/jpeg")).await.unwrap_err();
        assert_eq!(failed.code, code::PROVIDER, "{failed:?}");
        assert!(failed.message.contains("could not list the project's lines") && failed.message.contains("503"), "{}", failed.message);
        assert!(asked(&mock).is_empty(), "nothing set, the agent avatar least of all: {:?}", asked(&mock));
        let cleared = plugin.handle(method::SET_PROFILE_PHOTO, json!({})).await.unwrap_err();
        assert_eq!(cleared.code, code::PROVIDER);
        assert!(asked(&mock).is_empty(), "nothing cleared either");

        let (plugin, mock, dir) = photo_plugin("photo-unlistable", "unlistable", json!({})).await;
        let answer = plugin.handle(method::SET_PROFILE_PHOTO, staged(&dir, "image/jpeg")).await.unwrap();
        assert_eq!(answer, json!({ "applied": true }));
        assert_eq!(asked(&mock), asked_pairs(&[("POST", "/agent-profile/avatar/uploads"), ("POST", "/s3/bucket"), ("PUT", "/agent-profile/avatar")]));
    }

    #[tokio::test]
    async fn photons_limit_is_a_skip_and_never_tried_again() {
        let (plugin, mock, dir) = photo_plugin("photo-limited", "limited", json!({})).await;
        let answer = plugin.handle(method::SET_PROFILE_PHOTO, staged(&dir, "image/jpeg")).await.unwrap();
        assert_eq!(answer["applied"], false);
        assert!(answer["skipped_reason"].as_str().unwrap().contains("slow down"), "{answer}");
        assert_eq!(asked(&mock).iter().filter(|(method, _)| method == "PUT").count(), 1, "one PUT, no retry");
    }

    #[tokio::test]
    async fn a_picture_photon_does_not_take_is_skipped_before_anything_is_asked() {
        let (plugin, mock, dir) = photo_plugin("photo-gif", "line", json!({})).await;
        let answer = plugin.handle(method::SET_PROFILE_PHOTO, staged(&dir, "image/gif")).await.unwrap();
        assert_eq!(answer["applied"], false);
        assert!(answer["skipped_reason"].as_str().unwrap().contains("JPEG, PNG or WebP"), "{answer}");
        assert!(locked(&mock.seen).is_empty());
        // WebP and PNG are taken.
        assert_eq!(photo_mime("image/webp"), Some("image/webp"));
        assert_eq!(photo_mime("IMAGE/PNG; q=1"), Some("image/png"));
        assert_eq!(photo_mime("image/jpg"), Some("image/jpeg"));
        assert_eq!(photo_mime("image/heic"), None);
        // A file that is not there is a failure, not a skip.
        let missing = json!({ "path": dir.join("gone.jpg").display().to_string(), "media_type": "image/jpeg" });
        assert_eq!(plugin.handle(method::SET_PROFILE_PHOTO, missing).await.unwrap_err().code, code::INVALID_PARAMS);
    }

    #[tokio::test]
    async fn stable_and_a_check_set_no_picture_and_ask_photon_nothing() {
        no_proxy();
        let mock = mock(photo_handler("line")).await;
        let (plugin, _) = plugin();
        let dir = scratch("photo-stable");
        configure(&plugin, json!({ "api_key": "secret" }), json!({ "project_id": "0b6f-1", "api_mode": "stable_v1", "base_url": mock.url }), &dir).await;
        let answer = plugin.handle(method::SET_PROFILE_PHOTO, staged(&dir, "image/jpeg")).await.unwrap();
        assert_eq!(answer, json!({ "applied": false, "skipped_reason": STABLE_NO_PHOTO }));
        let check = json!({ "channel": "imessage", "settings": { "project_id": "pho_prj_test", "base_url": format!("{}/v1", mock.url) }, "secrets": { "api_key": "pho_sk_test" }, "data_dir": "", "check_only": true });
        plugin.handle(method::CONFIGURE, check).await.unwrap();
        let answer = plugin.handle(method::SET_PROFILE_PHOTO, staged(&dir, "image/jpeg")).await.unwrap();
        assert_eq!(answer["applied"], false);
        assert!(locked(&mock.seen).is_empty(), "nothing was asked of Photon");
    }

    #[test]
    fn a_presigned_forms_fields_keep_their_order_and_never_break_the_form() {
        let listed = json!([{ "name": "key", "value": "a" }, ["policy", "b"], { "name": "bad\"name", "value": "c" }, { "name": "file", "value": "x" }, { "name": "x", "value": "line\r\nbreak" }]);
        assert_eq!(form_fields(Some(&listed)), vec![("key".to_owned(), "a".to_owned()), ("policy".to_owned(), "b".to_owned())]);
        assert_eq!(form_fields(Some(&json!({ "acl": "private", "n": 3 }))), vec![("acl".to_owned(), "private".to_owned()), ("n".to_owned(), "3".to_owned())]);
        assert!(form_fields(None).is_empty());
    }

    #[test]
    fn the_manifest_sets_the_profile_photo() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/photon");
        let package = pill_plugin::manifest::Package::open(&dir).unwrap();
        assert!(package.manifest.capabilities.profile_photo);
    }
}
